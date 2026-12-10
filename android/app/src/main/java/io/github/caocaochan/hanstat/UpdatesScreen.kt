package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import androidx.core.content.FileProvider
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.DigestOutputStream
import java.security.MessageDigest

private const val REPO = "caocaochan/hanstat"
private val APK = if (BuildConfig.EREADER_BUILD) "yedu-ereader.apk" else "hanstat-android.apk"
// Releases carry one APK per ABI (see .github/workflows/ci.yml); arm64-v8a keeps the old single-APK name.
private val apkForAbi = if (BuildConfig.EREADER_BUILD) {
    mapOf(
        "arm64-v8a" to "yedu-ereader.apk",
        "armeabi-v7a" to "yedu-ereader-armeabi-v7a.apk",
    )
} else {
    mapOf(
        "arm64-v8a" to "hanstat-android.apk",
        "armeabi-v7a" to "hanstat-android-armeabi-v7a.apk",
        "x86_64" to "hanstat-android-x86_64.apk",
    )
}
private const val MAX_APK = 256L * 1024 * 1024
private val releaseTag = Regex("20[0-9]{2}\\.[0-9]{2}\\.[0-9]{2}\\.[0-9]{2}")
private val releaseHosts = setOf("api.github.com", "github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com")

internal data class AndroidRelease(val tag: String, val code: Long, val url: URI, val size: Long, val sha256: ByteArray)

private sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data object Downloading : UpdateState
    data object Current : UpdateState
    data object NoApk : UpdateState
    data class Available(val release: AndroidRelease) : UpdateState
    data class VerifyComplete(val file: File) : UpdateState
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
    if (BuildConfig.DEBUG || BuildConfig.PERFORMANCE_BENCHMARK) return null
    if (!isAutoUpdateCheckEnabled(context)) return null
    return try {
        withContext(Dispatchers.IO) { latestRelease() }?.takeIf { it.code > BuildConfig.VERSION_CODE }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        null
    }
}

/** Asks once per start whether to install [release]; Update opens the Updates screen. */
@Composable
internal fun StartupUpdatePrompt(release: AndroidRelease, onUpdate: () -> Unit, onLater: () -> Unit) {
    AlertDialog(
        onDismissRequest = onLater,
        title = { Text("Update available") },
        text = { Text("夜读 ${release.tag} is available. You have ${BuildConfig.VERSION_NAME}.") },
        confirmButton = { Button(onUpdate) { Text("Update") } },
        dismissButton = { TextButton(onLater) { Text("Later") } },
    )
}

/** [initial]: a release the start-up prompt found; its download starts at once. */
@Composable
internal fun UpdatesScreen(initial: AndroidRelease? = null) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val p = LocalYedu.current
    var status by remember { mutableStateOf<UpdateState>(initial?.let { UpdateState.Available(it) } ?: UpdateState.Idle) }
    val current = status
    val download: (AndroidRelease) -> Unit = { release ->
        status = UpdateState.Downloading
        scope.launch {
            try {
                val file = withContext(Dispatchers.IO) { downloadUpdate(context, release) }
                status = UpdateState.VerifyComplete(file)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                status = UpdateState.Failed(failure.localizedMessage ?: "Download failed.")
            }
        }
    }
    LaunchedEffect(initial) {
        if (initial != null && !BuildConfig.DEBUG && status is UpdateState.Available) download(initial)
    }
    val check = {
        status = UpdateState.Checking
        scope.launch {
            try {
                val release = withContext(Dispatchers.IO) { latestRelease() }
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
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(22.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        SectionHeading("夜读 for Android")
        Text("Version ${BuildConfig.VERSION_NAME}", color = p.muted)
        when (current) {
            UpdateState.Idle -> Button(check) { Text("Check for updates") }
            UpdateState.Checking -> UpdateProgress("Checking GitHub Releases…")
            UpdateState.Downloading -> UpdateProgress("Downloading and verifying…")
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
                if (BuildConfig.DEBUG) {
                    Text("Development builds are updated through Android Studio or ADB.", color = p.muted)
                } else Button(onClick = { download(current.release) }) { Text("Download update") }
            }
            is UpdateState.VerifyComplete -> {
                Text("Update verified and ready to install.")
                Text("Android may ask you to allow installs from 夜读 before showing the installation confirmation.", color = p.muted)
                Button(onClick = {
                    try {
                        openInstaller(context, current.file)
                    } catch (failure: Exception) {
                        status = UpdateState.Failed(failure.localizedMessage ?: "Android installer is unavailable.")
                    }
                }) { Text("Install update") }
            }
        }
        var autoUpdate by rememberSaveable { mutableStateOf(isAutoUpdateCheckEnabled(context)) }
        AnalysisCheckRow(
            "Check for updates automatically",
            "Ask on start-up when a newer signed release is published on GitHub",
            autoUpdate,
        ) { enabled ->
            autoUpdate = enabled
            setAutoUpdateCheckEnabled(context, enabled)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = {
                runCatching {
                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/$REPO/releases")))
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
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(12.dp))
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
                "• Phosphor Icons — MIT Licence",
                "• Jieba-rs & LTP (Language Technology Platform) — MIT / Apache-2.0",
                "• Kiwi Korean Morphological Analyzer — LGPL-2.1",
                "• OpenCC character conversion tables — Apache-2.0",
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

/** Parses `CHANGELOG.md` headings (`## [version] - date`, `### Section`, `- bullet`) into structured releases. */
internal fun parseChangelogMarkdown(markdown: String): List<ChangelogRelease> {
    val headerRe = Regex("""^##\s+\[([^\]]+)\](?:\s*-\s*(.+))?$""")
    val sectionRe = Regex("""^###\s+(.+)$""")
    val releases = mutableListOf<ChangelogRelease>()
    var curVer: String? = null
    var curDate = ""
    var curSections = mutableListOf<ChangelogSectionEntry>()
    var curSecHeading: String? = null
    var curItems = mutableListOf<String>()

    fun flushSection() {
        val h = curSecHeading
        if (h != null && curItems.isNotEmpty()) {
            curSections += ChangelogSectionEntry(h, curItems.toList())
        }
        curSecHeading = null
        curItems = mutableListOf()
    }

    fun flushRelease() {
        flushSection()
        val v = curVer
        if (v != null && curSections.isNotEmpty()) {
            releases += ChangelogRelease(v, curDate, curSections.toList())
        }
        curVer = null
        curDate = ""
        curSections = mutableListOf()
    }

    for (rawLine in markdown.lineSequence()) {
        val line = rawLine.trimEnd()
        val hm = headerRe.matchEntire(line)
        if (hm != null) {
            flushRelease()
            curVer = hm.groupValues[1].trim()
            curDate = hm.groupValues[2].trim()
            continue
        }
        if (curVer == null) continue
        val sm = sectionRe.matchEntire(line)
        if (sm != null) {
            flushSection()
            curSecHeading = sm.groupValues[1].trim()
            continue
        }
        val trimmed = line.trimStart()
        if (trimmed.startsWith("- ") || trimmed.startsWith("* ")) {
            val indent = line.length - trimmed.length
            val text = trimmed.drop(2).trim()
            if (text.isNotEmpty()) {
                if (curSecHeading == null) curSecHeading = "Changes"
                if (indent >= 2 && curItems.isNotEmpty()) {
                    curItems[curItems.lastIndex] = curItems.last() + "\n  • " + text
                } else {
                    curItems += text
                }
            }
        }
    }
    flushRelease()
    return releases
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
    val newer = mutableListOf<ChangelogRelease>()
    for (release in all) {
        if (normalizeVersionTag(release.version) == prev) break
        newer += release
        if (newer.size >= maxCount) break
    }
    return newer
}

internal fun normalizeVersionTag(raw: String): String =
    raw.trim().removePrefix("v").substringBefore('-')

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
            Column(
                Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState()),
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

private suspend fun latestRelease(): AndroidRelease? {
    val buffer = ByteArrayOutputStream()
    request(URI("https://api.github.com/repos/$REPO/releases/latest"), "application/vnd.github+json").useConnection { connection ->
        connection.inputStream.use { input -> copyLimited(input, buffer, 1024 * 1024L) }
    }
    val result = JSONObject(buffer.toString(Charsets.UTF_8.name()))
    val tag = result.getString("tag_name")
    check(releaseTag.matches(tag)) { "GitHub returned an unsupported release tag." }
    val files = result.getJSONArray("assets")
    val uploaded = (0 until files.length()).map { files.getJSONObject(it) }
        .filter { it.optString("state") == "uploaded" }
        .associateBy { it.optString("name") }
    // The device's preferred ABI first (a 64-bit phone lists arm64-v8a before armeabi-v7a).
    for (name in Build.SUPPORTED_ABIS.mapNotNull { apkForAbi[it] }.distinct()) {
        val item = uploaded[name] ?: continue
        val url = URI(item.getString("browser_download_url"))
        check(url == URI("https://github.com/$REPO/releases/download/$tag/$name")) { "Unexpected Android download URL." }
        val size = item.getLong("size")
        check(size in 1..MAX_APK) { "Unexpected Android APK size." }
        val sha = item.getString("digest")
        check(sha.matches(Regex("sha256:[0-9a-f]{64}"))) { "GitHub did not provide an APK checksum." }
        return AndroidRelease(tag, tag.replace(".", "").toLong(), url, size,
            sha.removePrefix("sha256:").chunked(2).map { it.toInt(16).toByte() }.toByteArray())
    }
    return null
}

private suspend fun downloadUpdate(context: Context, release: AndroidRelease): File {
    val directory = File(context.cacheDir, "apk-updates").apply { mkdirs() }
    val temporary = File.createTempFile("download-", ".apk", directory)
    val digest = MessageDigest.getInstance("SHA-256")
    try {
        request(release.url, "application/octet-stream").useConnection { connection ->
            connection.inputStream.use { input ->
                DigestOutputStream(temporary.outputStream().buffered(), digest).use { output ->
                    check(copyLimited(input, output, release.size) == release.size) { "The APK download was incomplete." }
                }
            }
        }
        check(MessageDigest.isEqual(release.sha256, digest.digest())) { "APK checksum verification failed." }
        verifyPackage(context, temporary, release.code)
        val file = File(directory, APK)
        Files.move(temporary.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
        return file
    } finally {
        temporary.delete()
    }
}

@Suppress("DEPRECATION") // Both flag overloads return the same signing information for this API level.
private fun verifyPackage(context: Context, file: File, expectedCode: Long) {
    val manager = context.packageManager
    val flags = PackageManager.GET_SIGNING_CERTIFICATES
    val candidate = manager.getPackageArchiveInfo(file.absolutePath, flags)
        ?: error("Android could not read the update package.")
    val installed = manager.getPackageInfo(context.packageName, flags)
    check(candidate.packageName == installed.packageName) { "The download is for a different app." }
    check(candidate.longVersionCode == expectedCode && expectedCode > installed.longVersionCode) { "The download is not the expected newer version." }
    val currentSigners = installed.signingInfo?.apkContentsSigners.orEmpty().toSet()
    val updateSigners = candidate.signingInfo?.apkContentsSigners.orEmpty().toSet()
    check(currentSigners.isNotEmpty() && currentSigners == updateSigners) { "The APK was signed with a different key." }
}

private fun openInstaller(context: Context, file: File) {
    if (!context.packageManager.canRequestPackageInstalls()) {
        context.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", context.packageName, null)))
        return
    }
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", file)
    context.startActivity(Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, "application/vnd.android.package-archive")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    })
}

private fun request(original: URI, accept: String): HttpURLConnection {
    var url = original
    repeat(5) {
        check(url.scheme == "https" && url.host in releaseHosts && url.userInfo == null && url.port == -1) { "Unexpected GitHub network destination." }
        val connection = url.toURL().openConnection() as HttpURLConnection
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 12_000
        connection.readTimeout = 18_000
        connection.setRequestProperty("Accept", accept)
        connection.setRequestProperty("User-Agent", "Yedu-Android")
        try {
            when (val code = connection.responseCode) {
                200 -> return connection
                301, 302, 303, 307, 308 -> url = url.resolve(connection.getHeaderField("Location") ?: error("GitHub redirected without a destination."))
                else -> throw IOException("GitHub returned HTTP $code.")
            }
        } catch (failure: Exception) {
            connection.disconnect()
            throw failure
        }
        connection.disconnect()
    }
    error("GitHub redirected too many times.")
}

private inline fun <T> HttpURLConnection.useConnection(block: (HttpURLConnection) -> T): T =
    try { block(this) } finally { disconnect() }

private suspend fun copyLimited(input: java.io.InputStream, output: java.io.OutputStream, limit: Long): Long {
    val buffer = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
        currentCoroutineContext().ensureActive()
        val count = input.read(buffer)
        if (count < 0) return total
        total += count
        check(total <= limit) { "GitHub sent more data than expected." }
        output.write(buffer, 0, count)
    }
}
