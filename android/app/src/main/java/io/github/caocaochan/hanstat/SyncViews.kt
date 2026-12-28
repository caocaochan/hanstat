package io.github.caocaochan.hanstat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.SyncChoice
import io.github.caocaochan.hanstat.readerbridge.SyncChoiceState
import io.github.caocaochan.hanstat.readerbridge.syncChoiceParts
import io.github.caocaochan.hanstat.readerbridge.syncChoiceSetPart
import io.github.caocaochan.hanstat.readerbridge.syncChoiceStates
import io.github.caocaochan.hanstat.readerbridge.syncChoiceToggle
import io.github.caocaochan.hanstat.readerbridge.syncChoices
import io.github.caocaochan.hanstat.readerbridge.syncReportText
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** The list both apps share, with names, explanations and groups. */
private val choices: List<SyncChoice> by lazy(::syncChoices)

/** What an e-reader doesn't have. */
private val hidden = if (BuildConfig.EREADER_BUILD) listOf("theme", "custom_themes", "app_appearance") else emptyList()

/** A running sync: what it does, how far it is, and Cancel. */
@Composable
internal fun SyncRunning(job: SyncJob) {
    val p = LocalYedu.current
    SyncProgressBar(job)
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(job.text, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = p.text)
        TextButton(onClick = { SyncJobs.cancel(job.key) }) { Text("Cancel") }
    }
}

/** How the last sync went, and what was left out. */
@Composable
internal fun SyncLast(result: SyncResult?) {
    val p = LocalYedu.current
    if (result == null) {
        Text("Not synced yet.", style = MaterialTheme.typography.bodyMedium, color = p.muted)
        return
    }
    Text(
        "${syncAge(result.atMs)} · ${result.text}",
        style = MaterialTheme.typography.bodyMedium,
        color = if (result.ok) p.muted else p.red,
    )
    if (!result.ok && result.lastGoodMs > 0L) {
        Text(
            "The last one that worked was ${syncAge(result.lastGoodMs).lowercase()}.",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
    }
    SyncProblems(result.problems)
}

@Composable
internal fun SyncProblems(problems: List<String>) {
    if (problems.isEmpty()) return
    var all by rememberSaveable(problems.size) { mutableStateOf(false) }
    SyncAsk(if (problems.size == 1) "1 thing was left out or failed:" else "${problems.size} things were left out or failed:") {
        for (problem in if (all) problems else problems.take(4)) {
            Text("• $problem", style = MaterialTheme.typography.bodySmall)
        }
        if (!all && problems.size > 4) {
            TextButton(onClick = { all = true }) { Text("Show all ${problems.size}") }
        }
    }
}

/** Something to decide or to know, set off from the rest. */
@Composable
internal fun SyncAsk(text: String, content: @Composable ColumnScope.() -> Unit = {}) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.yellow.copy(alpha = 0.10f))
            .border(1.dp, p.yellow.copy(alpha = 0.55f), shape)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(text, style = MaterialTheme.typography.bodyMedium, color = p.text)
        content()
    }
}

/** What to sync. [dictionaries] is how many there are, with their size. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SyncChoices(
    prefs: LanPeerSyncPrefs,
    onChange: ((LanPeerSyncPrefs) -> LanPeerSyncPrefs) -> Unit,
    dictionaries: String? = null,
    startOpen: Boolean = false,
    syncing: Boolean = false,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val reviewPrefs = remember(context) { context.getSharedPreferences("review", Context.MODE_PRIVATE) }
    var reviewOn by remember(reviewPrefs) { mutableStateOf(reviewPrefs.getBoolean("enabled", false)) }
    DisposableEffect(reviewPrefs) {
        val listener = android.content.SharedPreferences.OnSharedPreferenceChangeListener { sp, key ->
            if (key == "enabled") reviewOn = sp.getBoolean("enabled", false)
        }
        reviewPrefs.registerOnSharedPreferenceChangeListener(listener)
        reviewOn = reviewPrefs.getBoolean("enabled", false)
        onDispose { reviewPrefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    val reviewMedia by produceState<String?>(null, reviewOn) {
        if (!reviewOn) return@produceState
        value = withContext(Dispatchers.IO) {
            runCatching {
                val o = JSONObject(io.github.caocaochan.hanstat.readerbridge.reviewStorageSummaryJson(context.filesDir.path))
                val files = o.optInt("media_files", 0)
                val bytes = o.optLong("media_bytes", 0L)
                if (files > 0) "$files, ${syncSize(bytes)}" else null
            }.getOrNull()
        }
    }
    val effectiveHidden = remember(reviewOn) {
        if (reviewOn) hidden else hidden + listOf("review_cards", "review_media")
    }
    val json = remember(prefs) { prefs.json().toString() }
    val states = remember(json, effectiveHidden) { syncChoiceStates(json, effectiveHidden) }
    val on = remember(json) { syncChoiceParts(json).toSet() }
    val shown = remember(effectiveHidden) { choices.filter { c -> c.parts.any { it.key !in effectiveHidden } } }
    var open by rememberSaveable { mutableStateOf(startOpen) }
    var more by rememberSaveable { mutableStateOf(false) }
    fun change(with: (String) -> String) =
        onChange { LanPeerSyncPrefs.fromJson(JSONObject(with(it.json().toString()))) }

    Row(
        Modifier.fillMaxWidth().clickable { open = !open },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text("What to sync", style = MaterialTheme.typography.titleSmall, color = p.text)
        TextButton(onClick = { open = !open }) { Text(if (open) "Done" else "Change") }
    }
    if (!open) {
        Text(
            shown.filter { states[it.id] != SyncChoiceState.OFF }.joinToString(" · ") { it.name },
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        return
    }
    if (syncing) {
        SyncAsk("Changes apply to the next sync. Cancel the running sync to apply them now.")
    }
    for ((group, inGroup) in shown.groupBy { it.group }) {
        Text(group, style = MaterialTheme.typography.labelMedium, color = p.muted)
        for (choice in inGroup) {
            val state = states[choice.id]
            val flip = { change { syncChoiceToggle(it, choice.id, effectiveHidden) } }
            Row(
                Modifier.fillMaxWidth().clickable(onClick = flip),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    val name = when {
                        choice.id == "dictionaries" && dictionaries != null -> "${choice.name} ($dictionaries)"
                        choice.id == "review_media" && reviewMedia != null -> "${choice.name} ($reviewMedia)"
                        else -> choice.name
                    }
                    Text(
                        if (state == SyncChoiceState.SOME) "$name: some" else name,
                        style = MaterialTheme.typography.bodyMedium,
                        color = p.text,
                    )
                    Text(choice.about, style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
                YeduSwitch(checked = state == SyncChoiceState.ON, onCheckedChange = { flip() })
            }
        }
    }
    TextButton(onClick = { more = !more }) { Text(if (more) "Fewer choices" else "More choices") }
    if (more) {
        for (choice in shown.filter { it.parts.size > 1 }) {
            Text(choice.name, style = MaterialTheme.typography.labelMedium, color = p.muted)
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                for (part in choice.parts.filter { it.key !in effectiveHidden }) {
                    val isOn = part.key in on
                    SyncOptionChip(part.name, isOn) { change { syncChoiceSetPart(it, part.key, !isOn) } }
                }
            }
        }
    }
}

/** How many dictionaries are here and how large they are, such as "18, 640 MB". */
@Composable
internal fun installedDictionaries(count: Int): String? {
    val context = LocalContext.current
    val bytes by produceState<Long?>(null, count) {
        value = withContext(Dispatchers.IO) {
            File(context.filesDir, "dictionaries").listFiles().orEmpty().filter { File(it, "meta.json").isFile }
                .sumOf { dir -> dir.listFiles().orEmpty().sumOf(File::length) }
        }
    }
    return bytes?.takeIf { count > 0 }?.let { "$count, ${syncSize(it)}" }
}

internal fun syncSize(bytes: Long): String = when {
    bytes < 1_000_000L -> "${(bytes + 999L) / 1000L} KB"
    bytes < 10_000_000L -> "%.1f MB".format(bytes / 1e6)
    bytes < 1_000_000_000L -> "%.0f MB".format(bytes / 1e6)
    else -> "%.1f GB".format(bytes / 1e9)
}

internal fun syncAge(atMs: Long): String {
    val s = ((System.currentTimeMillis() - atMs) / 1000L).coerceAtLeast(0L)
    return when {
        s < 60L -> "Just now"
        s < 3600L -> "${s / 60L} min ago"
        s < 86_400L -> "${s / 3600L} h ago"
        s < 172_800L -> "1 day ago"
        else -> "${s / 86_400L} days ago"
    }
}

/** For a bug report: versions, choices, counts and errors, without book titles. */
@Composable
internal fun CopySyncReport(books: Int, peerErrors: Map<String, String> = emptyMap()) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    OutlinedButton(onClick = {
        scope.launch {
            val text = withContext(Dispatchers.IO) { syncReport(context.applicationContext, books, peerErrors) }
            context.getSystemService(ClipboardManager::class.java)
                .setPrimaryClip(ClipData.newPlainText("Sync report", text))
            // Newer Androids show what was copied.
            if (Build.VERSION.SDK_INT < 33) Toast.makeText(context, "Copied the sync report", Toast.LENGTH_SHORT).show()
        }
    }) { Text("Copy sync report") }
}

internal fun syncReport(
    context: Context,
    books: Int,
    peerErrors: Map<String, String> = emptyMap(),
): String {
    fun last(key: String): Any = SyncResults.all[key]?.let {
        JSONObject().put("at", it.atMs).put("ok", it.ok).put("text", it.text).put("problems", JSONArray(it.problems))
            .put("failures", it.failures).put("last_good", it.lastGoodMs)
    } ?: JSONObject.NULL
    SyncResults.load(context)
    val links = JSONArray()
    LanPeerStore(context).list().forEachIndexed { i, d ->
        links.put(
            JSONObject().put("name", d.desktopName).put("alias", "Computer ${i + 1}").put("app", d.app)
                .put("wire", d.wire).put("auto", d.autoSync).put("prefs", d.prefs.json()).put("result", last(d.desktopId))
                .put("active", SyncJobs.of(d.desktopId)?.text.orEmpty())
                .put("error", peerErrors[d.desktopId].orEmpty()),
        )
    }
    val dropbox = DropboxSyncStore(context).load()
    if (dropbox.connected) {
        links.put(
            JSONObject().put("name", dropbox.accountLabel).put("alias", "Dropbox").put("auto", dropbox.autoSync)
                .put("prefs", dropbox.prefs.json()).put("result", last(SyncJob.DropboxKey))
                .put("active", SyncJobs.of(SyncJob.DropboxKey)?.text.orEmpty()),
        )
    }
    val folders = File(context.filesDir, "dictionaries").listFiles().orEmpty().filter { File(it, "meta.json").isFile }
    val titles = folders.mapNotNull { runCatching { JSONObject(File(it, "meta.json").readText()).getString("title") }.getOrNull() }
    val megabytes = folders.sumOf { it.listFiles().orEmpty().sumOf(File::length) } / 1_000_000L
    val counts = JSONArray().put(JSONArray().put("Books").put(books))
        .put(JSONArray().put("Dictionaries").put(titles.size)).put(JSONArray().put("Dictionaries, MB").put(megabytes))
        .put(JSONArray().put("Free space, MB").put(context.filesDir.usableSpace / 1_000_000L))
    val report = JSONObject().put("app", BuildConfig.VERSION_NAME)
        .put("system", "Android ${Build.VERSION.RELEASE}, ${Build.MANUFACTURER} ${Build.MODEL}")
        .put("counts", counts).put("links", links).put("dictionaries", JSONArray(titles))
    return syncReportText(report.toString(), System.currentTimeMillis().toULong())
}
