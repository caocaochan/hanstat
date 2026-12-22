package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DropboxSyncScreen(
    model: DropboxSyncModel,
    localBooks: List<ImportedBook>,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val config = model.config
    val busy = model.busyMessage
    val conflicts = model.pendingConflicts
    val localIds = remember(localBooks) { localBooks.mapTo(hashSetOf()) { it.id } }
    val downloadable = remember(model.remoteBooks, localIds) {
        model.remoteBooks.filter { it.id !in localIds }
    }
    var showOptions by rememberSaveable { mutableStateOf(false) }
    var showBooks by rememberSaveable { mutableStateOf(false) }
    var confirmSignOut by remember { mutableStateOf(false) }

    if (confirmSignOut) {
        AlertDialog(
            onDismissRequest = { confirmSignOut = false },
            title = { Text("Sign out of Dropbox?") },
            text = {
                Text("Cloud sync on this phone will stop. Your local books, vocabulary, and reading history stay untouched.")
            },
            confirmButton = {
                Button(onClick = {
                    confirmSignOut = false
                    model.signOut()
                }) { Text("Sign out") }
            },
            dismissButton = {
                TextButton(onClick = { confirmSignOut = false }) { Text("Cancel") }
            },
        )
    }

    LazyColumn(
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            if (!config.connected) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(16.dp))
                        .padding(18.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        "Dropbox Cloud Sync",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = p.text,
                    )
                    Text(
                        "Keep book files, audio, reading positions, sessions, vocabulary, saved notes, LastingTales, and settings automatically in sync across devices even when your PC is off. Uses a private Dropbox App Folder — 夜读 only accesses its own folder.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = p.muted,
                    )
                    Spacer(Modifier.height(2.dp))
                    Button(
                        onClick = { model.beginSignIn(context) },
                        enabled = busy == null,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("Sign in with Dropbox")
                    }
                }
            } else {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(16.dp))
                        .padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(
                                config.accountLabel.ifEmpty { "Dropbox App Folder" },
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = p.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                if (config.lastSyncMs > 0L) "Last synced ${formatDropboxSyncAge(config.lastSyncMs)}" else "Not synced yet",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(
                                    if (model.authExpired) p.peach.copy(alpha = 0.14f)
                                    else p.green.copy(alpha = 0.14f),
                                )
                                .padding(horizontal = 10.dp, vertical = 4.dp),
                        ) {
                            Box(
                                Modifier
                                    .size(8.dp)
                                    .clip(CircleShape)
                                    .background(if (model.authExpired) p.peach else p.green),
                            )
                            Text(
                                if (model.authExpired) "Auth expired" else "Connected",
                                style = MaterialTheme.typography.labelMedium,
                                color = if (model.authExpired) p.peach else p.green,
                            )
                        }
                    }

                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (model.authExpired) {
                            Button(
                                onClick = { model.beginSignIn(context) },
                                enabled = busy == null,
                                modifier = Modifier.weight(1f),
                            ) {
                                Text("Reconnect Dropbox")
                            }
                        } else {
                            Button(
                                onClick = { model.syncNow(manual = true, appDark = p.dark) },
                                enabled = busy == null,
                                modifier = Modifier.weight(1f),
                            ) {
                                Text(if (busy != null) "Syncing…" else "Sync now")
                            }
                        }
                        OutlinedButton(onClick = { confirmSignOut = true }) {
                            Text("Sign out")
                        }
                    }

                    HorizontalDivider(color = p.border.copy(alpha = 0.6f))

                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("Auto-sync", style = MaterialTheme.typography.bodyLarge, color = p.text)
                            Text(
                                "Sync when returning to the app and after reading edits",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                        Switch(
                            checked = config.autoSync,
                            onCheckedChange = model::setAutoSync,
                        )
                    }
                }
            }
        }

        if (busy != null) {
            item {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(12.dp))
                        .padding(14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    Text(busy, style = MaterialTheme.typography.bodyMedium, color = p.text)
                }
            }
        }

        model.errorMessage?.let { err ->
            item {
                OperationStatus(err, failed = true)
            }
        }

        model.warningMessage?.let { warn ->
            item {
                OperationStatus(warn, failed = false)
            }
        }

        model.statusMessage?.let { status ->
            if (model.errorMessage == null && busy == null) {
                item {
                    OperationStatus(status, failed = false)
                }
            }
        }

        if (conflicts.isNotEmpty()) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Reading position conflicts (${conflicts.size})",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = p.peach,
                    )
                    for (c in conflicts) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.surface)
                                .border(1.dp, p.peach.copy(alpha = 0.5f), RoundedCornerShape(14.dp))
                                .padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(c.bookTitle, style = MaterialTheme.typography.titleSmall, color = p.text)
                            Text(
                                "This phone Ch ${c.phoneChapter} · ${c.deviceName} Ch ${c.cloudChapter}",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                            if (c.cloudExcerpt.isNotBlank()) {
                                Text(
                                    "“${c.cloudExcerpt}”",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = p.muted,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                OutlinedButton(onClick = { model.resolveConflict(c.bookId, useCloud = false, deviceName = c.deviceName) }) {
                                    Text("Keep phone")
                                }
                                Button(onClick = { model.resolveConflict(c.bookId, useCloud = true, deviceName = c.deviceName) }) {
                                    Text("Use cloud")
                                }
                            }
                        }
                    }
                }
            }
        }

        if (config.connected) {
            item {
                val prefs = config.prefs
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(16.dp))
                        .padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clickable { showOptions = !showOptions },
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            "Sync options",
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = p.text,
                        )
                        Text(
                            if (showOptions) "Hide" else "Show",
                            style = MaterialTheme.typography.labelMedium,
                            color = p.accent,
                        )
                    }
                    if (showOptions) {
                        Text("Library & reading", style = MaterialTheme.typography.labelMedium, color = p.muted)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            SyncOptionChip("Book files", prefs.bookFiles) { model.updatePrefs { it.copy(bookFiles = !it.bookFiles) } }
                            SyncOptionChip("Audio", prefs.audio) { model.updatePrefs { it.copy(audio = !it.audio) } }
                            SyncOptionChip("Positions", prefs.places) { model.updatePrefs { it.copy(places = !it.places) } }
                            SyncOptionChip("Sessions", prefs.sessions) { model.updatePrefs { it.copy(sessions = !it.sessions) } }
                            SyncOptionChip("Saved notes", prefs.savedItems) { model.updatePrefs { it.copy(savedItems = !it.savedItems) } }
                            SyncOptionChip("Shelf metadata", prefs.shelf) { model.updatePrefs { it.copy(shelf = !it.shelf) } }
                            SyncOptionChip("Hidden recent", prefs.hiddenRecent) { model.updatePrefs { it.copy(hiddenRecent = !it.hiddenRecent) } }
                            SyncOptionChip("Catalogues", prefs.catalogues) { model.updatePrefs { it.copy(catalogues = !it.catalogues) } }
                        }
                        Text("Study & settings", style = MaterialTheme.typography.labelMedium, color = p.muted)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            SyncOptionChip("Vocabulary", prefs.vocabulary) { model.updatePrefs { it.copy(vocabulary = !it.vocabulary) } }
                            SyncOptionChip("Saved words", prefs.savedWords) { model.updatePrefs { it.copy(savedWords = !it.savedWords) } }
                            SyncOptionChip("Reading plan", prefs.readingPlan) { model.updatePrefs { it.copy(readingPlan = !it.readingPlan) } }
                            SyncOptionChip("Analysis overrides", prefs.analysisOverrides) { model.updatePrefs { it.copy(analysisOverrides = !it.analysisOverrides) } }
                            SyncOptionChip("Languages", prefs.studiedLanguages) { model.updatePrefs { it.copy(studiedLanguages = !it.studiedLanguages) } }
                            SyncOptionChip("LastingTales", prefs.lastingtales) { model.updatePrefs { it.copy(lastingtales = !it.lastingtales) } }
                            SyncOptionChip("Direction", prefs.direction) { model.updatePrefs { it.copy(direction = !it.direction) } }
                            SyncOptionChip("Typography", prefs.typography) { model.updatePrefs { it.copy(typography = !it.typography) } }
                            SyncOptionChip("Reader prefs", prefs.readerPrefs) { model.updatePrefs { it.copy(readerPrefs = !it.readerPrefs) } }
                            if (!BuildConfig.EREADER_BUILD) {
                                SyncOptionChip("Reader theme", prefs.theme) { model.updatePrefs { it.copy(theme = !it.theme) } }
                                SyncOptionChip("Custom themes", prefs.customThemes) { model.updatePrefs { it.copy(customThemes = !it.customThemes) } }
                            }
                            SyncOptionChip("Dict order", prefs.dictOrder) { model.updatePrefs { it.copy(dictOrder = !it.dictOrder) } }
                            SyncOptionChip("Dict enabled", prefs.dictEnabled) { model.updatePrefs { it.copy(dictEnabled = !it.dictEnabled) } }
                            SyncOptionChip("Popup settings", prefs.popupSettings) { model.updatePrefs { it.copy(popupSettings = !it.popupSettings) } }
                            SyncOptionChip("Anki config", prefs.ankiSettings) { model.updatePrefs { it.copy(ankiSettings = !it.ankiSettings) } }
                            SyncOptionChip("Goals & timer", prefs.tracker) { model.updatePrefs { it.copy(tracker = !it.tracker) } }
                            listOf(1 to "Progress goals", 2 to "Reading history", 4 to "Word history", 8 to "Anki history").forEach { (bit, title) ->
                                SyncOptionChip(title, (prefs.progress and bit) != 0) { model.updatePrefs { it.copy(progress = it.progress xor bit) } }
                            }
                            Text("History can be large and reveal reading positions, lookups or Anki words. Reading needs Sessions. Word history needs Sessions, Vocabulary and Saved words. Anki history needs Vocabulary.", style = MaterialTheme.typography.bodySmall)
                            SyncOptionChip("Goal history", prefs.goalHistory) { model.updatePrefs { it.copy(goalHistory = !it.goalHistory) } }
                            SyncOptionChip("Reading speeds", prefs.readingSpeeds) { model.updatePrefs { it.copy(readingSpeeds = !it.readingSpeeds) } }
                            SyncOptionChip("Custom columns", prefs.customColumns) { model.updatePrefs { it.copy(customColumns = !it.customColumns) } }
                            SyncOptionChip("Skip hapax", prefs.skipHapax) { model.updatePrefs { it.copy(skipHapax = !it.skipHapax) } }
                            SyncOptionChip("TTS prefs", prefs.ttsPrefs) { model.updatePrefs { it.copy(ttsPrefs = !it.ttsPrefs) } }
                            SyncOptionChip("Style ratings", prefs.bookStyleRatings) { model.updatePrefs { it.copy(bookStyleRatings = !it.bookStyleRatings) } }
                            SyncOptionChip("User dict", prefs.userDictOverrides) { model.updatePrefs { it.copy(userDictOverrides = !it.userDictOverrides) } }
                        }
                        Text("Optional (opt-in)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            SyncOptionChip("Layout across devices", prefs.syncLayoutAcrossFormFactors) {
                                model.updatePrefs { it.copy(syncLayoutAcrossFormFactors = !it.syncLayoutAcrossFormFactors) }
                            }
                            if (!BuildConfig.EREADER_BUILD) {
                                SyncOptionChip("App theme", prefs.appAppearance) { model.updatePrefs { it.copy(appAppearance = !it.appAppearance) } }
                            }
                            SyncOptionChip("Mascot & sound", prefs.mascotSound) { model.updatePrefs { it.copy(mascotSound = !it.mascotSound) } }
                            SyncOptionChip("Column layout", prefs.columnLayout) { model.updatePrefs { it.copy(columnLayout = !it.columnLayout) } }
                            SyncOptionChip("Shortcuts", prefs.shortcuts) { model.updatePrefs { it.copy(shortcuts = !it.shortcuts) } }
                            SyncOptionChip("Custom fonts", prefs.customFonts) { model.updatePrefs { it.copy(customFonts = !it.customFonts) } }
                            SyncOptionChip("VN backgrounds", prefs.vnBackgrounds) { model.updatePrefs { it.copy(vnBackgrounds = !it.vnBackgrounds) } }
                            SyncOptionChip("Dict bundles", prefs.dictBundles) { model.updatePrefs { it.copy(dictBundles = !it.dictBundles) } }
                        }
                    }
                }
            }

            item {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(16.dp))
                        .padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clickable { showBooks = !showBooks },
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                "Cloud books",
                                style = MaterialTheme.typography.titleSmall,
                                fontWeight = FontWeight.SemiBold,
                                color = p.text,
                            )
                            Text(
                                if (downloadable.isEmpty()) {
                                    if (config.prefs.bookFiles) "All books sync automatically with Dropbox"
                                    else "Enable Book files above or upload individual books"
                                } else {
                                    "${downloadable.size} book(s) available on Dropbox"
                                },
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                        Spacer(Modifier.width(8.dp))
                        Text(
                            if (showBooks) "Hide" else "Show",
                            style = MaterialTheme.typography.labelMedium,
                            color = p.accent,
                        )
                    }
                    if (showBooks) {
                        if (downloadable.isNotEmpty()) {
                            Text("Available on Dropbox", style = MaterialTheme.typography.labelMedium, color = p.muted)
                            for (entry in downloadable) {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Column(Modifier.weight(1f)) {
                                        Text(
                                            entry.title,
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = p.text,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        Text(
                                            "From ${entry.deviceName}",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = p.muted,
                                        )
                                    }
                                    Spacer(Modifier.width(8.dp))
                                    OutlinedButton(
                                        onClick = { model.downloadCloudBook(entry) },
                                        enabled = busy == null,
                                    ) { Text("Download") }
                                }
                            }
                            HorizontalDivider(color = p.border.copy(alpha = 0.5f))
                        }
                        Text("On this phone", style = MaterialTheme.typography.labelMedium, color = p.muted)
                        if (localBooks.isEmpty()) {
                            Text("No imported books yet.", style = MaterialTheme.typography.bodySmall, color = p.muted)
                        } else {
                            for (book in localBooks) {
                                val inCloud = book.id in model.cloudFileIds || book.id in config.uploadedBookIds
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(
                                        book.title,
                                        modifier = Modifier.weight(1f),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = p.text,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Spacer(Modifier.width(8.dp))
                                    if (inCloud) {
                                        Text("In Dropbox", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    } else {
                                        OutlinedButton(
                                            onClick = { model.uploadBook(book) },
                                            enabled = busy == null,
                                        ) { Text("Upload") }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun formatDropboxSyncAge(lastSyncMs: Long): String {
    val diffSec = ((System.currentTimeMillis() - lastSyncMs) / 1000L).coerceAtLeast(0L)
    return when {
        diffSec <= 45 -> "just now"
        diffSec < 3600 -> "${diffSec / 60}m ago"
        diffSec < 86_400 -> "${diffSec / 3600}h ago"
        else -> "${diffSec / 86_400}d ago"
    }
}
