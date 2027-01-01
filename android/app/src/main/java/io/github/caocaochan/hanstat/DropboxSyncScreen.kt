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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
    dictionaries: Int,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val config = model.config
    val busy = model.busyMessage
    val conflicts = model.pendingConflicts
    val leftPlaces = model.leftPlaces
    val localIds = remember(localBooks) { localBooks.mapTo(hashSetOf()) { it.id } }
    val downloadable = remember(model.remoteBooks, localIds) {
        model.remoteBooks.filter { it.id !in localIds }
    }
    var showBooks by rememberSaveable { mutableStateOf(false) }
    var confirmSignOut by remember { mutableStateOf(false) }

    if (confirmSignOut) {
        AlertDialog(
            onDismissRequest = { confirmSignOut = false },
            title = { Text("Sign out of Dropbox?") },
            text = {
                Text("This phone no longer syncs with Dropbox. Nothing is deleted, here or there.")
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

    PagedLazyColumn(
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            if (!config.connected) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .pageGroup()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(16.dp))
                        .padding(18.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        "Dropbox",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = p.text,
                    )
                    Text(
                        "Syncs all your devices, also when your computer is off. 夜读 only sees its own folder in your Dropbox.",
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
                        .pageGroup()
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
                                config.accountLabel.ifEmpty { "Dropbox" },
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = p.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .tile(
                                    if (model.authExpired) p.peach.copy(alpha = 0.14f)
                                    else p.green.copy(alpha = 0.14f),
                                    RoundedCornerShape(999.dp),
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
                                if (model.authExpired) "Signed out" else "Connected",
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
                                Text("Sign in again")
                            }
                        } else {
                            Button(
                                onClick = { model.syncNow(manual = true, appDark = p.dark) },
                                enabled = busy == null,
                                modifier = Modifier.weight(1f),
                            ) {
                                Symbol(Glyph.Sync, if (busy == null) p.onAccent else p.muted, 16)
                                Spacer(Modifier.width(6.dp))
                                Text(if (busy != null) "Syncing…" else "Sync now")
                            }
                        }
                        OutlinedButton(onClick = { confirmSignOut = true }) {
                            Symbol(Glyph.SignOut, p.accentText, 16)
                            Spacer(Modifier.width(6.dp))
                            Text("Sign out")
                        }
                    }

                    HorizontalDivider(color = p.border.soft(0.6f))

                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("Sync by itself", style = MaterialTheme.typography.bodyLarge, color = p.text)
                            Text(
                                "When you open 夜读, and after you read",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                        YeduSwitch(
                            checked = config.autoSync,
                            onCheckedChange = model::setAutoSync,
                        )
                    }
                }
            }
        }

        if (config.connected || busy != null || model.message != null) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val job = model.job
                    when {
                        job != null -> SyncRunning(job)
                        busy != null -> Text(busy, style = MaterialTheme.typography.bodyMedium, color = p.text)
                        model.message != null -> OperationStatus(model.message!!.first, failed = model.message!!.second)
                    }
                    if (job == null && config.connected) SyncLast(model.last)
                    model.askSpace?.let { ask ->
                        SyncAsk("Your dictionaries need ${syncSize(ask.need.toLong())} in Dropbox, and ${syncSize(ask.free.toLong())} are free. Upload them?") {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Button(onClick = { model.answerSpace(true) }) { Text("Upload them") }
                                OutlinedButton(onClick = { model.answerSpace(false) }) { Text("Don’t sync them") }
                            }
                        }
                    }
                }
            }
        }

        if (conflicts.isNotEmpty()) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Read on both devices (${conflicts.size}): where do you want to continue?",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = p.peach,
                    )
                    for (c in conflicts) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .pageGroup()
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.surface)
                                .border(1.dp, p.peach.soft(0.5f), RoundedCornerShape(14.dp))
                                .padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(c.bookTitle, style = MaterialTheme.typography.titleSmall, color = p.text)
                            Text(
                                "This phone: chapter ${c.phoneChapter} · ${c.deviceName}: chapter ${c.cloudChapter}",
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
                                    Text("This phone")
                                }
                                Button(onClick = { model.resolveConflict(c.bookId, useCloud = true, deviceName = c.deviceName) }) {
                                    Text("Other device")
                                }
                            }
                        }
                    }
                }
            }
        }

        if (leftPlaces.isNotEmpty()) {
            val hereLabel = if (BuildConfig.EREADER_BUILD) "This e-reader" else "This phone"
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Moved by another device (${leftPlaces.size})",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = p.peach,
                    )
                    for (left in leftPlaces) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .pageGroup()
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.surface)
                                .border(1.dp, p.peach.soft(0.5f), RoundedCornerShape(14.dp))
                                .padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                "《${left.title}》: now at chapter ${left.chapter}, from ${left.device}. $hereLabel was at chapter ${left.place.position.spine.toInt() + 1}.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = p.text,
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                Button(onClick = { model.goBackToLeftPlace(left.bookId) }) {
                                    Text("Go back")
                                }
                                OutlinedButton(onClick = { model.dismissLeftPlace(left.bookId) }) {
                                    Text("Dismiss")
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
                        .pageGroup()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surface)
                        .border(1.dp, p.border, RoundedCornerShape(16.dp))
                        .padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    SyncChoices(prefs, model::updatePrefs, installedDictionaries(dictionaries), syncing = model.job != null || busy != null)
                }
            }

            item {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .pageGroup()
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
                                "Books in Dropbox",
                                style = MaterialTheme.typography.titleSmall,
                                fontWeight = FontWeight.SemiBold,
                                color = p.text,
                            )
                            Text(
                                if (downloadable.isEmpty()) {
                                    if (config.prefs.bookFiles) "All books sync by themselves"
                                    else "Turn on Books above, or upload single ones"
                                } else {
                                    if (downloadable.size == 1) "1 book is only in Dropbox" else "${downloadable.size} books are only in Dropbox"
                                },
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                        Spacer(Modifier.width(8.dp))
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                if (showBooks) "Hide" else "Show",
                                style = MaterialTheme.typography.labelMedium,
                                color = p.accent,
                            )
                            Symbol(if (showBooks) Glyph.Collapse else Glyph.Expand, p.accent, 16)
                        }
                    }
                    if (showBooks) {
                        if (downloadable.isNotEmpty()) {
                            Text("Only in Dropbox", style = MaterialTheme.typography.labelMedium, color = p.muted)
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
                                    ) {
                                        Symbol(Glyph.Download, if (busy == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                                        Spacer(Modifier.width(6.dp))
                                        Text("Download")
                                    }
                                }
                            }
                            HorizontalDivider(color = p.border.soft(0.5f))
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
                                        ) {
                                            Symbol(Glyph.Upload, if (busy == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                                            Spacer(Modifier.width(6.dp))
                                            Text("Upload")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        item { CopySyncReport(localBooks.size) }
    }
}
