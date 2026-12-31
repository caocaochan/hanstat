package io.github.caocaochan.hanstat

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.backupExport
import io.github.caocaochan.hanstat.readerbridge.backupStage
import io.github.caocaochan.hanstat.readerbridge.backupProfileJson
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun BackupSettings(model: OfflineLibraryModel) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var selected by remember { mutableStateOf(listOf(true, false, false, false, false)) }
    val hasReview by produceState(model.review.enabled, model.review.enabled) {
        value = model.review.enabled || withContext(Dispatchers.IO) {
            runCatching {
                JSONObject(io.github.caocaochan.hanstat.readerbridge.reviewStorageSummaryJson(context.filesDir.path))
                    .optBoolean("exists", false)
            }.getOrDefault(false)
        }
    }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var prepared by remember { mutableStateOf<File?>(null) }
    var manifest by remember { mutableStateOf<JSONObject?>(null) }
    var confirmReplace by remember { mutableStateOf(false) }
    DisposableEffect(Unit) { onDispose { prepared?.deleteRecursively() } }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri: Uri? ->
        if (uri != null) {
            busy = true
            scope.launch {
                message = runCatching {
                    val portable = backupProfileJson(model.backupProfileJson())
                    val books = model.books.toList()
                    withContext(Dispatchers.IO) {
                        val temp = Files.createTempDirectory(context.cacheDir.toPath(), "backup-export-").toFile()
                        try {
                            val sources = JSONArray()
                            fun add(path: String, kind: String, source: File) { sources.put(JSONObject().put("path", path).put("scope", kind).put("source", source.path)) }
                            fun collect(dir: File, prefix: String, kind: String) {
                                dir.listFiles().orEmpty().sortedBy { it.name }.forEach { f ->
                                    if (Files.isSymbolicLink(f.toPath())) return@forEach
                                    if (f.isDirectory) collect(f, "$prefix/${f.name}", kind)
                                    else if (f.isFile) add("$prefix/${f.name}", kind, f)
                                }
                            }
                            val data = File(temp, "profile.json").apply { writeText(portable) }
                            add("profile.json", "profile", data)
                            add(ProgressBackup, "profile", File(temp, ProgressBackup).also(model.history::writeBackup))
                            collect(File(context.filesDir, CoverPictures), "covers", "profile")
                            model.syncedAnalysisDir.listFiles().orEmpty()
                                .filter { it.isFile && it.name.endsWith(".zst") && it.name.length == 68 }
                                .sortedBy { it.name }
                                .forEach { add("analysis/${it.name}", "profile", it) }
                            model.comicStore.writeBackup(temp)?.let { add(it.name, "profile", it) }
                            val reviewBackup = File(temp, "review.db.zst")
                            if (io.github.caocaochan.hanstat.readerbridge.reviewBackupExport(context.filesDir.path, reviewBackup.path)) {
                                add("review.db.zst", "profile", reviewBackup)
                            }
                            if (selected[0]) books.forEach { add("books/${it.id}/${it.filename}", "books", it.document) }
                            if (selected[1]) {
                                collect(File(context.filesDir, "fonts"), "fonts", "fonts_and_backgrounds")
                                collect(File(context.filesDir, "vn-backgrounds"), "vn-backgrounds", "fonts_and_backgrounds")
                            }
                            if (selected[2]) collect(File(context.filesDir, "audio"), "audio", "audio")
                            if (selected[3]) collect(File(context.filesDir, "dictionaries"), "dictionaries", "dictionaries")
                            if (selected[4]) collect(File(context.filesDir, "review-media"), "review-media", "review_media")
                            val archive = File(temp, "export.yedubak")
                            backupExport(archive.path, "android", sources.toString())
                            requireNotNull(context.contentResolver.openOutputStream(uri)).use { output -> archive.inputStream().use { it.copyTo(output) } }
                            "Backup created."
                        } finally { temp.deleteRecursively() }
                    }
                }.getOrElse { it.told ?: "Backup failed." }
                busy = false
            }
        }
    }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            busy = true
            scope.launch {
                message = runCatching {
                    val result = withContext(Dispatchers.IO) {
                        val temp = Files.createTempDirectory(context.cacheDir.toPath(), "backup-restore-").toFile()
                        try {
                            val archive = File(temp, "input.yedubak")
                            requireNotNull(context.contentResolver.openInputStream(uri)).use { input -> archive.outputStream().use { input.copyTo(it) } }
                            val stage = File(temp, "verified")
                            val summary = JSONObject(backupStage(archive.path, stage.path))
                            backupProfileJson(File(stage, "profile.json").readText())
                            temp to summary
                        } catch (e: Exception) { temp.deleteRecursively(); throw e }
                    }
                    prepared?.deleteRecursively()
                    prepared = result.first
                    manifest = result.second
                    "All backup checksums verified."
                }.getOrElse { it.told ?: "Could not inspect backup." }
                busy = false
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Backup and restore", style = MaterialTheme.typography.titleMedium)
        Text("Profile & Data is always included. Sign-in tokens and API keys are excluded.")
        listOf("Books", "Custom fonts & VN backgrounds", "Generated audio", "Dictionaries", "Card pictures and audio").forEachIndexed { index, label ->
            if (index == 4 && !hasReview) return@forEachIndexed
            Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) { Checkbox(selected[index], { selected = selected.mapIndexed { i, v -> if (i == index) it else v } }, enabled = !busy); Text(label) }
        }
        OutlinedButton({ exporter.launch("夜读.yedubak") }, enabled = !busy) {
            Symbol(Glyph.SaveFile, LocalContentColor.current, 16)
            Spacer(Modifier.width(6.dp))
            Text("Create backup")
        }
        OutlinedButton({ importer.launch(arrayOf("*/*")) }, enabled = !busy) {
            Symbol(Glyph.Folder, LocalContentColor.current, 16)
            Spacer(Modifier.width(6.dp))
            Text("Inspect backup…")
        }
        manifest?.let { m ->
            val filesArr = m.optJSONArray("files") ?: JSONArray()
            val scopeLabels = listOf(
                "profile" to "Profile & Data",
                "books" to "Books",
                "fonts_and_backgrounds" to "Fonts & VN backgrounds",
                "audio" to "Generated audio",
                "dictionaries" to "Dictionaries",
                "review_media" to "Card pictures and audio",
            )
            val summaryLines = scopeLabels.mapNotNull { (key, label) ->
                var count = 0
                var bytes = 0L
                for (i in 0 until filesArr.length()) {
                    val item = filesArr.getJSONObject(i)
                    if (item.optString("scope") == key) {
                        count++
                        bytes += item.optLong("bytes", 0L)
                    }
                }
                if (count > 0) "$label: $count (${formatStorageBytes(bytes)})" else null
            }
            Text("${m.getString("device")} · ${filesArr.length()} files · ${formatStorageBytes(m.getLong("total_bytes"))}")
            if (summaryLines.isNotEmpty()) {
                Text(summaryLines.joinToString(" · "), style = MaterialTheme.typography.bodySmall)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ scope.launch {
                    busy = true
                    message = runCatching {
                        model.mergeBackupProfile(File(requireNotNull(prepared), "verified"))
                        prepared?.deleteRecursively(); prepared = null; manifest = null
                        "Merged backup into current profile."
                    }.getOrElse { it.told ?: "Restore failed." }
                    busy = false
                } }, enabled = !busy) { Text("Merge into current profile") }
                OutlinedButton(
                    onClick = { confirmReplace = true },
                    enabled = !busy,
                    colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
                ) { Text("Replace local profile") }
            }
            TextButton(
                onClick = {
                    prepared?.deleteRecursively()
                    prepared = null
                    manifest = null
                    message = null
                },
                enabled = !busy,
            ) { Text("Cancel") }
        }
        if (confirmReplace && manifest != null && prepared != null) {
            AlertDialog(
                onDismissRequest = { confirmReplace = false },
                title = { Text("Replace local profile?") },
                text = {
                    Text(
                        "Your current local profile data and books will be replaced with this verified backup. " +
                            "An automatic rollback backup will be saved first under backups/. " +
                            "Sign-in tokens and API keys are preserved.",
                    )
                },
                confirmButton = {
                    Button(
                        onClick = {
                            confirmReplace = false
                            scope.launch {
                                busy = true
                                message = runCatching {
                                    val rollback = model.replaceBackupProfile(
                                        File(requireNotNull(prepared), "verified"),
                                        requireNotNull(manifest),
                                    )
                                    prepared?.deleteRecursively(); prepared = null; manifest = null
                                    "Replaced local profile. Automatic rollback saved to $rollback."
                                }.getOrElse { it.told ?: "Replace restore failed." }
                                busy = false
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                    ) { Text("Replace profile") }
                },
                dismissButton = {
                    TextButton(onClick = { confirmReplace = false }) { Text("Cancel") }
                },
            )
        }
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        message?.let { Text(it) }
    }
}

