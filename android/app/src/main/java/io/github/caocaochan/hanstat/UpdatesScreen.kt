package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

private sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data class Downloading(val bytes: Long, val total: Long) : UpdateState
    data object Current : UpdateState
    data object NoApk : UpdateState
    data class Available(val release: AndroidRelease) : UpdateState
    data class Ready(val file: File) : UpdateState
    data object Installing : UpdateState
    data class Failed(val message: String) : UpdateState
}

private const val PREF_AUTO_UPDATE = "auto_update_check"

internal fun isAutoUpdateCheckEnabled(context: Context): Boolean =
    context.getSharedPreferences("updates", Context.MODE_PRIVATE).getBoolean(PREF_AUTO_UPDATE, true)

internal fun setAutoUpdateCheckEnabled(context: Context, enabled: Boolean) {
    context.getSharedPreferences("updates", Context.MODE_PRIVATE).edit().putBoolean(PREF_AUTO_UPDATE, enabled).apply()
}

/**
 * The newer release on GitHub, or null (none, same or older, a test build,
 * auto-check disabled, or the check failed). Used by the start-up prompt; failures stay quiet.
 */
internal suspend fun startupUpdateCheck(context: Context): AndroidRelease? {
    if (!canUpdate(context) || BuildConfig.PERFORMANCE_BENCHMARK) return null
    if (!isAutoUpdateCheckEnabled(context)) return null
    return try {
        AppUpdate.latest(context)?.takeIf { it.code > BuildConfig.VERSION_CODE }.also { AppUpdate.cleanUp(context, it) }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        null
    }
}

/** Development builds come from Android Studio or ADB, except in a test of the updates themselves. */
private fun canUpdate(context: Context) = !BuildConfig.DEBUG || AppUpdate.testServer(context) != null

private fun megabytes(bytes: Long) = "%.1f MB".format(bytes / 1e6)

/** Asks once per start whether to install [release]; Update opens the Updates screen. */
@Composable
internal fun StartupUpdatePrompt(release: AndroidRelease, onUpdate: () -> Unit, onLater: () -> Unit) {
    val context = LocalContext.current
    val ready = remember(release) { AppUpdate.isReady(context, release) }
    AlertDialog(
        onDismissRequest = onLater,
        title = { Text(if (ready) "Update ready" else "Update available") },
        text = {
            Text(
                "夜读 ${release.tag} is available. You have ${BuildConfig.VERSION_NAME}. " +
                    if (ready) "It is downloaded already. 夜读 closes to install it." else "The download is ${megabytes(release.downloadSize)}.",
            )
        },
        confirmButton = { Button(onUpdate) { Text("Update") } },
        dismissButton = { TextButton(onLater) { Text("Later") } },
    )
}

/**
 * [initial]: a release the start-up prompt found; it is downloaded and installed at once.
 * [beforeInstall] saves what must not be lost: Android ends the app while it installs.
 */
@Composable
internal fun UpdatesScreen(initial: AndroidRelease? = null, beforeInstall: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val p = LocalYedu.current
    var status by remember { mutableStateOf<UpdateState>(initial?.let { UpdateState.Available(it) } ?: UpdateState.Idle) }
    val current = status
    val canUpdate = remember { canUpdate(context) }
    val blocked = AppUpdate.installsBlocked(context)
    val install: (File) -> Unit = { file ->
        scope.launch {
            try {
                if (AppUpdate.mayInstall(context)) {
                    status = UpdateState.Installing
                    ReadAloudEngine.stop()
                    beforeInstall()
                    AppUpdate.install(context, file)
                } else {
                    status = UpdateState.Ready(file)
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                status = UpdateState.Failed(failure.localizedMessage ?: "Android installer is unavailable.")
            }
        }
    }
    val download: (AndroidRelease) -> Unit = { release ->
        status = UpdateState.Downloading(0, release.downloadSize)
        scope.launch {
            try {
                val file = AppUpdate.get(context, release) { bytes, total ->
                    withContext(Dispatchers.Main) { status = UpdateState.Downloading(bytes, total) }
                }
                status = UpdateState.Ready(file)
                // The tap that started this was for the update. But not while a book is being read aloud.
                if (!ReadAloudEngine.state.value.playing) install(file)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                status = UpdateState.Failed(failure.localizedMessage ?: "Download failed.")
            }
        }
    }
    val answer by AppUpdate.answer.collectAsState()
    LaunchedEffect(answer) {
        when (val given = answer) {
            null -> return@LaunchedEffect
            is AppUpdate.InstallAnswer.Failed -> status = UpdateState.Failed(given.message)
            // Said no to Android's question: the file is still there.
            AppUpdate.InstallAnswer.Cancelled -> if (status == UpdateState.Installing) status = UpdateState.Idle
        }
        AppUpdate.answer.value = null
    }
    LaunchedEffect(initial) {
        if (initial != null && canUpdate && !blocked && status is UpdateState.Available) download(initial)
    }
    val check = {
        status = UpdateState.Checking
        scope.launch {
            try {
                val release = AppUpdate.latest(context)
                status = when {
                    release == null -> UpdateState.NoApk
                    release.code <= BuildConfig.VERSION_CODE -> UpdateState.Current
                    else -> UpdateState.Available(release)
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                status = UpdateState.Failed(failure.localizedMessage ?: "Update check failed.")
            }
        }
        Unit
    }
    PagedColumn(
        modifier = Modifier.fillMaxSize(),
        inner = Modifier.padding(22.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        SectionHeading("夜读 for Android")
        Text("Version ${BuildConfig.VERSION_NAME}", color = p.muted)
        when (current) {
            UpdateState.Idle -> Button(check) { Text("Check for updates") }
            UpdateState.Checking -> UpdateProgress("Checking GitHub Releases…")
            is UpdateState.Downloading -> {
                androidx.compose.material3.LinearProgressIndicator(
                    progress = { current.bytes.toFloat() / current.total.coerceAtLeast(1) },
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(if (current.bytes == current.total) "Putting the update together…"
                    else "${megabytes(current.bytes)} of ${megabytes(current.total)}")
            }
            UpdateState.Current -> {
                Text("You’re up to date.")
                TextButton(check) { Text("Check again") }
            }
            UpdateState.NoApk -> {
                Text("The latest GitHub release hasn’t published an Android APK.")
                TextButton(check) { Text("Check again") }
            }
            is UpdateState.Failed -> {
                Text(current.message, color = p.red)
                TextButton(check) { Text("Check again") }
            }
            is UpdateState.Available -> {
                Text("Version ${current.release.tag} is available.")
                if (!canUpdate) {
                    Text("Development builds are updated through Android Studio or ADB.", color = p.muted)
                } else if (blocked) {
                    Text(
                        "This device only lets app stores install apps, so 夜读 can’t update itself. Android’s Advanced Protection " +
                            "does this, or the organisation that manages the device. Your books and settings are not affected.",
                        color = p.muted,
                    )
                } else {
                    val ready = remember(current.release) { AppUpdate.isReady(context, current.release) }
                    Text(
                        if (ready) "It is downloaded already." else "The download is ${megabytes(current.release.downloadSize)}.",
                        color = p.muted,
                    )
                    Text("夜读 closes while Android installs the update.", color = p.muted)
                    Button(onClick = { download(current.release) }) { Text("Update") }
                }
            }
            is UpdateState.Ready -> {
                Text("The update is ready to install.")
                Text("Android may ask you to allow installs from 夜读 first. 夜读 closes while the update is installed.", color = p.muted)
                Button(onClick = { install(current.file) }) { Text("Install update") }
            }
            UpdateState.Installing -> UpdateProgress("Android is installing the update. 夜读 closes for it.")
        }
        var autoUpdate by rememberSaveable { mutableStateOf(isAutoUpdateCheckEnabled(context)) }
        AnalysisCheckRow(
            "Check for updates automatically",
            "Ask on start-up when there is a newer release on GitHub. Small updates are downloaded before, but not over a metered connection",
            autoUpdate,
        ) { enabled ->
            autoUpdate = enabled
            setAutoUpdateCheckEnabled(context, enabled)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = {
                quietly {
                    context.startActivity(
                        Intent(
                            Intent.ACTION_VIEW,
                            Uri.parse(io.github.caocaochan.hanstat.readerbridge.updateReleasesPageUrl()),
                        ),
                    )
                }
            }) { Text("GitHub Releases") }
        }
        HorizontalDivider(color = p.border)
        ChangelogSection()
        HorizontalDivider(color = p.border)
        LicenceNoticeSection()
    }
}

@Composable
private fun LicenceNoticeSection() {
    val p = LocalYedu.current
    var expanded by rememberSaveable { mutableStateOf(false) }
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Licence & acknowledgements", style = MaterialTheme.typography.titleSmall)
            TextButton(onClick = { expanded = !expanded }) {
                Text(if (expanded) "Hide" else "Show")
            }
        }
        Text(
            "夜读 (Yedu) is open-source software. Built with Rust, Jetpack Compose, and open linguistic resources.",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        if (expanded) {
            val notices = listOf(
                "• Catppuccin palette — MIT Licence",
                "• fsrs (fsrs-rs 7.0.0) — BSD-3-Clause (Open Spaced Repetition)",
                "• ts-fsrs (6.0.1) — MIT Licence (Open Spaced Repetition)",
                "• RaTeX (ratex-svg) — MIT Licence; KaTeX fonts — SIL OFL 1.1",
                "• Make Me a Hanzi stroke data — Arphic Public License",
                "• KanjiVG stroke data — CC BY-SA 3.0 (Ulrich Apel)",
                "• Characters-zh.txt (from jieba) — MIT; Characters-ja.txt (KANJIDIC2 / EDRDG) — CC BY-SA 4.0",
                "• Jieba-rs & LTP (Language Technology Platform) — MIT / Apache-2.0",
                "• Kiwi Korean Morphological Analyzer — LGPL-2.1",
                "• OpenCC character conversion tables — Apache-2.0",
                "• PaddleOCR models and ppocr — Apache-2.0",
                "• PP-OCRv6_manga (Kellenok), trained with the Manga109-s data set — Apache-2.0",
                "• ONNX Runtime (Microsoft) — MIT Licence",
                "• rars and sevenz-rust2 — Apache-2.0",
                "• jxl-oxide — MIT Licence or Apache-2.0",
                "• rav1d (VideoLAN, dav1d authors) — BSD 2-Clause",
                "• avif-parse (Mozilla) — MPL-2.0",
                "• CC-CEDICT — CC BY-SA 4.0 (MDBG)",
                "• KRDICT (National Institute of Korean Language) — CC BY-SA 2.0 KR",
                "• 두루책방 (Enuma / Duru) graded readers — CC BY 4.0",
                "• AndroidX, Jetpack Compose, Media3, CameraX, ZXing — Apache-2.0",
            )
            notices.forEach { line ->
                Text(line, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

internal data class ChangelogSectionEntry(val heading: String, val items: List<String>)

internal data class ChangelogRelease(
    val version: String,
    val date: String,
    val sections: List<ChangelogSectionEntry>,
)

/** Parses `CHANGELOG.md` headings via shared `hanstat_reading_core::update::parse_changelog`. */
internal fun parseChangelogMarkdown(markdown: String): List<ChangelogRelease> =
    io.github.caocaochan.hanstat.readerbridge.updateParseChangelog(markdown).map { r ->
        ChangelogRelease(
            version = r.version,
            date = r.date,
            sections = r.sections.map { s -> ChangelogSectionEntry(s.heading, s.items) },
        )
    }

/** Returns releases newer than [previousVersion] (up to [maxCount]), or empty if none / same version. */
internal fun releasesSince(
    all: List<ChangelogRelease>,
    previousVersion: String?,
    currentVersion: String,
    maxCount: Int = 5,
): List<ChangelogRelease> {
    val prev = normalizeVersionTag(previousVersion ?: return emptyList())
    val curr = normalizeVersionTag(currentVersion)
    if (prev.isEmpty() || curr.isEmpty() || prev == curr) return emptyList()
    val cmp = io.github.caocaochan.hanstat.readerbridge.updateCompareVersions(prev, curr)
    if (cmp != null) {
        if (cmp >= 0) return emptyList()
        return all.filter { rel ->
            val v = normalizeVersionTag(rel.version)
            val afterPrev = io.github.caocaochan.hanstat.readerbridge.updateCompareVersions(prev, v)
            val upToCurr = io.github.caocaochan.hanstat.readerbridge.updateCompareVersions(v, curr)
            afterPrev != null && upToCurr != null && afterPrev < 0 && upToCurr <= 0
        }.take(maxCount)
    }
    val newer = mutableListOf<ChangelogRelease>()
    for (release in all) {
        if (normalizeVersionTag(release.version) == prev) break
        newer += release
        if (newer.size >= maxCount) break
    }
    return newer
}

internal fun normalizeVersionTag(raw: String): String =
    io.github.caocaochan.hanstat.readerbridge.updateNormalizeVersionTag(raw)

internal fun loadBundledChangelog(context: Context): List<ChangelogRelease> = runCatching {
    context.assets.open("CHANGELOG.md").bufferedReader(Charsets.UTF_8).use {
        parseChangelogMarkdown(it.readText())
    }
}.getOrDefault(emptyList())

/** Checks if the app was upgraded since the last recorded run and returns the new releases to display. */
internal fun checkUpgradeWhatsNew(context: Context): List<ChangelogRelease> {
    val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
    val current = normalizeVersionTag(BuildConfig.VERSION_NAME)
    val previous = prefs.getString("last_seen_version", null)
    if (previous == null) {
        prefs.edit().putString("last_seen_version", current).apply()
        return emptyList()
    }
    if (normalizeVersionTag(previous) == current) return emptyList()
    val releases = loadBundledChangelog(context)
    return releasesSince(releases, previous, current)
}

internal fun markWhatsNewSeen(context: Context) {
    val current = normalizeVersionTag(BuildConfig.VERSION_NAME)
    context.getSharedPreferences("updates", Context.MODE_PRIVATE)
        .edit()
        .putString("last_seen_version", current)
        .apply()
}

@Composable
internal fun WhatsNewDialog(
    releases: List<ChangelogRelease>,
    onDismiss: () -> Unit,
) {
    val p = LocalYedu.current
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("What's New in 夜读") },
        text = {
            PagedColumn(
                modifier = Modifier.heightIn(max = 420.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                releases.forEach { release ->
                    ChangelogReleaseBlock(release)
                }
            }
        },
        confirmButton = { Button(onClick = onDismiss) { Text("Got it") } },
    )
}

@Composable
private fun ChangelogSection() {
    val context = LocalContext.current
    val p = LocalYedu.current
    var showAll by rememberSaveable { mutableStateOf(false) }
    val releases by produceState<List<ChangelogRelease>?>(null) {
        value = withContext(Dispatchers.IO) { loadBundledChangelog(context) }
    }
    SectionHeading("What's New & Changelog")
    val list = releases
    when {
        list == null -> Text("Loading changelog…", color = p.muted)
        list.isEmpty() -> Text("No changelog bundled in this build.", color = p.muted)
        else -> {
            val shown = if (showAll) list.take(25) else list.take(5)
            shown.forEach { release ->
                Column(
                    Modifier
                        .fillMaxWidth()
                        .pageGroup()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.mantle)
                        .border(1.dp, p.border, RoundedCornerShape(12.dp))
                        .padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ChangelogReleaseBlock(release)
                }
            }
            if (list.size > 5) {
                TextButton(onClick = { showAll = !showAll }) {
                    Text(if (showAll) "Show fewer releases" else "Show more releases (${list.size} total)")
                }
            }
        }
    }
}

@Composable
private fun ChangelogReleaseBlock(release: ChangelogRelease) {
    val p = LocalYedu.current
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("v${release.version}", style = MaterialTheme.typography.titleMedium, color = p.accentText)
            if (release.date.isNotBlank()) {
                Text(release.date, style = MaterialTheme.typography.labelMedium, color = p.muted)
            }
        }
        release.sections.forEach { sec ->
            Text(sec.heading, style = MaterialTheme.typography.labelLarge, color = p.tealText)
            sec.items.forEach { raw ->
                Text(
                    formatInlineMarkdown(raw),
                    style = MaterialTheme.typography.bodySmall,
                    color = p.text,
                )
            }
        }
    }
}

private fun formatInlineMarkdown(text: String) = buildAnnotatedString {
    append("• ")
    var i = 0
    while (i < text.length) {
        if (text.startsWith("**", i)) {
            val end = text.indexOf("**", i + 2)
            if (end > i + 2) {
                withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) {
                    append(text.substring(i + 2, end).replace("`", ""))
                }
                i = end + 2
                continue
            }
        }
        if (text[i] == '`') {
            val end = text.indexOf('`', i + 1)
            if (end > i + 1) {
                append(text.substring(i + 1, end))
                i = end + 1
                continue
            }
        }
        append(text[i])
        i++
    }
}

@Composable
private fun UpdateProgress(label: String) {
    CircularProgressIndicator()
    Text(label, color = LocalYedu.current.muted)
}
