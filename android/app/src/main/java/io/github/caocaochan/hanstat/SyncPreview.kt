package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

private enum class SharedData(val label: String) {
    Files("Book files"),
    Shelf("Shelf metadata"),
    Positions("Reading positions"),
    Direction("Reading direction"),
    Typography("Typography and spacing"),
    Theme("Active reader theme"),
    BookSettings("Per-book language and encoding");

    val isPerBook get() = this == Files || this == Shelf || this == Positions || this == BookSettings
}

private data class SyncSelection(
    val books: Set<String>,
    val data: Set<SharedData>,
    val uploads: Set<String> = emptySet(),
) {
    val hasChanges get() = data.any { !it.isPerBook || books.isNotEmpty() } || uploads.any { it in books }

    fun includes(book: LibraryBook?, category: SharedData) =
        book != null && book.id in books && category in data
}

private val SelectionSaver = mapSaver(
    save = { selection: SyncSelection ->
        mapOf(
            "books" to ArrayList(selection.books),
            "data" to ArrayList(selection.data.map { it.name }),
            "uploads" to ArrayList(selection.uploads),
        )
    },
    restore = { values ->
        fun strings(key: String) = (values[key] as List<*>).filterIsInstance<String>().toSet()
        SyncSelection(strings("books"), strings("data").map(SharedData::valueOf).toSet(), strings("uploads"))
    },
)

private enum class LanStep { Scan, Denied, Expired, Review, Conflict, Transfer, Interrupted, Done }
private enum class LanSample { Regular, Conflict, Interrupted }
private enum class PositionChoice(val label: String) {
    Phone("Use phone position"), Peer("Use desktop position"), Both("Keep both for now"),
}

@Composable
internal fun SyncPreview(books: List<LibraryBook>) {
    val p = LocalYedu.current
    val defaults = SyncSelection(books.map { it.id }.toSet(), SharedData.entries.toSet() - SharedData.Theme)
    var selection by rememberSaveable(stateSaver = SelectionSaver) { mutableStateOf(defaults) }
    var step by rememberSaveable { mutableStateOf(LanStep.Scan) }
    var sample by rememberSaveable { mutableStateOf(LanSample.Regular) }
    var scenarios by rememberSaveable { mutableStateOf(false) }
    var choice by rememberSaveable { mutableStateOf<PositionChoice?>(null) }
    var progress by rememberSaveable { mutableIntStateOf(0) }
    val conflictBook = books.firstOrNull().takeIf { sample == LanSample.Conflict }
    val needsConflictChoice = selection.includes(conflictBook, SharedData.Positions)
    fun startTransfer() {
        progress = 0
        step = LanStep.Transfer
    }

    BackHandler(enabled = step != LanStep.Scan) {
        step = when (step) {
            LanStep.Conflict, LanStep.Transfer, LanStep.Interrupted -> LanStep.Review
            else -> LanStep.Scan
        }
    }

    PreviewPanel {
        when (step) {
            LanStep.Scan -> {
                Text("Open Sync with Android on your desktop and point this phone at its QR code.", color = p.muted)
                ScannerPreview()
                Button(onClick = { sample = LanSample.Regular; choice = null; step = LanStep.Review }) {
                    Text("Use sample desktop")
                }
                TextButton(onClick = { scenarios = !scenarios }) {
                    Text(if (scenarios) "Hide preview scenarios" else "Preview other scenarios")
                }
                if (scenarios) {
                    ActionRow("Camera access denied", glyph = Glyph.Warning) { step = LanStep.Denied }
                    ActionRow("Expired QR code", glyph = Glyph.Time) { step = LanStep.Expired }
                    ActionRow("Conflicting reading positions", glyph = Glyph.Sync) {
                        sample = LanSample.Conflict
                        choice = null
                        step = LanStep.Review
                    }
                    ActionRow("Interrupted transfer", glyph = Glyph.Error) {
                        sample = LanSample.Interrupted
                        step = LanStep.Review
                    }
                }
            }
            LanStep.Denied, LanStep.Expired -> {
                val denied = step == LanStep.Denied
                SectionHeading(if (denied) "Camera access needed" else "QR code expired")
                Text(
                    if (denied) "Allow camera access to scan the QR code on your desktop."
                    else "Open Sync with Android on your desktop to get a new code.",
                    color = p.muted,
                )
                Button(onClick = { step = LanStep.Scan }) { Text("Return to scanner") }
            }
            LanStep.Review -> {
                SectionHeading("Review changes")
                Text("Pairing with Yedu Desktop", color = p.muted)
                SyncSelectionPanel(books, selection, { selection = it })
                Button(
                    onClick = {
                        if (needsConflictChoice && choice == null) step = LanStep.Conflict else startTransfer()
                    },
                    enabled = selection.hasChanges,
                ) { Text("Sync selected") }
                TextButton(onClick = { step = LanStep.Scan }) { Text("Cancel") }
            }
            LanStep.Conflict -> {
                SectionHeading("Choose a reading position")
                Text(conflictBook?.title.orEmpty(), style = MaterialTheme.typography.titleMedium)
                val chapters = conflictBook?.chapters.orEmpty()
                ActionRow(PositionChoice.Phone.label, chapters.getOrNull(1)?.title, Glyph.Reader) {
                    choice = PositionChoice.Phone
                    startTransfer()
                }
                ActionRow(PositionChoice.Peer.label, chapters.getOrNull(2)?.title, Glyph.LocalLink) {
                    choice = PositionChoice.Peer
                    startTransfer()
                }
                ActionRow(PositionChoice.Both.label, "Decide later on either device", Glyph.Sync) {
                    choice = PositionChoice.Both
                    startTransfer()
                }
                TextButton(onClick = { step = LanStep.Review }) { Text("Back to review") }
            }
            LanStep.Transfer -> {
                val interrupted = sample == LanSample.Interrupted
                TransferPreview("Syncing with desktop", progress, { progress = it }, stopAt = if (interrupted) 6 else 10) {
                    step = if (interrupted) LanStep.Interrupted else LanStep.Done
                }
                TextButton(onClick = { step = LanStep.Review }) { Text("Cancel transfer") }
            }
            LanStep.Interrupted -> {
                SectionHeading("Connection lost")
                Text("Reconnect to the same network to retry the sample transfer.", color = p.muted)
                Button(onClick = { sample = LanSample.Regular; startTransfer() }) { Text("Retry") }
                TextButton(onClick = { step = LanStep.Review }) { Text("Back to review") }
            }
            LanStep.Done -> {
                Symbol(Glyph.Confirm, p.teal, 35)
                SectionHeading("Sync complete")
                SyncResult(selection)
                if (needsConflictChoice && choice == PositionChoice.Both) {
                    Text("Both positions for ${conflictBook?.title} are available to review later.", color = p.muted)
                }
                Button(onClick = {
                    selection = defaults
                    choice = null
                    step = LanStep.Scan
                }) { Text("Sync another device") }
            }
        }
    }
}

private enum class DropboxState { Disconnected, Connected, Syncing, Expired, Download, DownloadInterrupted, Conflict }

@Composable
internal fun DropboxPreview(books: List<LibraryBook>) {
    val p = LocalYedu.current
    val defaults = SyncSelection(books.map { it.id }.toSet(), setOf(SharedData.Shelf, SharedData.Positions))
    var selection by rememberSaveable(stateSaver = SelectionSaver) { mutableStateOf(defaults) }
    var state by rememberSaveable { mutableStateOf(DropboxState.Disconnected) }
    var synced by rememberSaveable { mutableStateOf(false) }
    var progress by rememberSaveable { mutableIntStateOf(0) }
    var downloaded by rememberSaveable { mutableStateOf<String?>(null) }
    var interrupted by rememberSaveable { mutableStateOf(false) }
    var choice by rememberSaveable { mutableStateOf<PositionChoice?>(null) }
    val book = books.firstOrNull { it.id in selection.books }
    val reviewing = state in setOf(DropboxState.Syncing, DropboxState.Download, DropboxState.DownloadInterrupted, DropboxState.Conflict)
    BackHandler(enabled = reviewing) { state = DropboxState.Connected }
    PreviewPanel {
        when (state) {
            DropboxState.Disconnected, DropboxState.Expired -> {
                val expired = state == DropboxState.Expired
                SectionHeading(if (expired) "Reconnect Dropbox" else "Connect Dropbox")
                Text(
                    if (expired) "The sample authorization expired. Reconnect to resume sync."
                    else "Share selected books, settings, and reading positions across devices.",
                    color = p.muted,
                )
                Button(onClick = { state = DropboxState.Connected }) {
                    Text(if (expired) "Reconnect sample account" else "Use sample account")
                }
            }
            DropboxState.Connected -> {
                SectionHeading("Sample Dropbox account")
                Text(if (synced) "Last sync · Completed in this preview" else "Last sync · Never", color = p.muted)
                Button(
                    onClick = { progress = 0; state = DropboxState.Syncing },
                    enabled = selection.hasChanges,
                ) { Text("Sync now") }
                if (book != null) {
                    if (book.id == downloaded) Text("Sample download complete · ${book.title}", color = p.tealText)
                    else ActionRow("Download sample book", book.title, Glyph.Download) {
                        interrupted = false
                        progress = 0
                        state = DropboxState.Download
                    }
                    if (selection.includes(book, SharedData.Positions)) {
                        choice?.let { Text("Sample position conflict · ${it.label}", color = p.muted) }
                        ActionRow("Review a sample position conflict", book.title, Glyph.Sync) { state = DropboxState.Conflict }
                    }
                }
                SyncSelectionPanel(books, selection, { selection = it }, individualUploads = true)
                ActionRow("Disconnect", "Books and settings stay on this phone", Glyph.SignOut) {
                    synced = false
                    state = DropboxState.Disconnected
                }
                ActionRow("Preview expired authorization", glyph = Glyph.Warning) { state = DropboxState.Expired }
                if (book != null) ActionRow("Preview an interrupted book download", glyph = Glyph.Error) {
                    interrupted = true
                    progress = 0
                    state = DropboxState.Download
                }
            }
            DropboxState.Syncing -> {
                TransferPreview("Syncing with Dropbox", progress, { progress = it }) {
                    synced = true
                    state = DropboxState.Connected
                }
                TextButton(onClick = { state = DropboxState.Connected }) { Text("Cancel sync") }
            }
            DropboxState.Download -> {
                TransferPreview("Downloading ${book?.title.orEmpty()}", progress, { progress = it }, stopAt = if (interrupted) 6 else 10) {
                    if (interrupted) {
                        state = DropboxState.DownloadInterrupted
                    } else {
                        downloaded = book?.id
                        state = DropboxState.Connected
                    }
                }
                TextButton(onClick = { state = DropboxState.Connected }) { Text("Cancel download") }
            }
            DropboxState.DownloadInterrupted -> {
                SectionHeading("Book download interrupted")
                Text("The sample book can be downloaded again.", color = p.muted)
                Button(onClick = { interrupted = false; progress = 0; state = DropboxState.Download }) { Text("Retry download") }
                TextButton(onClick = { state = DropboxState.Connected }) { Text("Cancel") }
            }
            DropboxState.Conflict -> {
                SectionHeading("Choose a reading position")
                Text(book?.title.orEmpty(), style = MaterialTheme.typography.titleMedium)
                val chapters = book?.chapters.orEmpty()
                ActionRow(PositionChoice.Phone.label, chapters.firstOrNull()?.title, Glyph.Reader) {
                    choice = PositionChoice.Phone
                    state = DropboxState.Connected
                }
                ActionRow(PositionChoice.Peer.label, chapters.getOrNull(1)?.title, Glyph.Cloud) {
                    choice = PositionChoice.Peer
                    state = DropboxState.Connected
                }
                ActionRow(PositionChoice.Both.label, "Review both sample positions later", Glyph.Sync) {
                    choice = PositionChoice.Both
                    state = DropboxState.Connected
                }
                TextButton(onClick = { state = DropboxState.Connected }) { Text("Back to sync settings") }
            }
        }
    }
}

@Composable
private fun SyncSelectionPanel(
    books: List<LibraryBook>,
    selection: SyncSelection,
    onChange: (SyncSelection) -> Unit,
    individualUploads: Boolean = false,
) {
    var picker by rememberSaveable { mutableStateOf<SyncBookChoice?>(null) }
    val selectedBooks = books.filter { it.id in selection.books }
    val chooseBook: (LibraryBook, Boolean) -> Unit = { book, checked ->
        onChange(selection.copy(books = selection.books.withSelection(book.id, checked)))
    }
    val chooseUpload: (LibraryBook, Boolean) -> Unit = { book, checked ->
        onChange(selection.copy(uploads = selection.uploads.withSelection(book.id, checked)))
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        SectionHeading("Books to sync")
        if (books.size > 8) {
            ActionRow("Select books", "${selectedBooks.size} selected", Glyph.Library) { picker = SyncBookChoice.Share }
        } else books.forEach { book ->
            SyncCheckbox(book.title, book.id in selection.books) { chooseBook(book, it) }
        }
        SectionHeading("What to sync")
        SharedData.entries.forEach { category ->
            if ((!individualUploads || category != SharedData.Files) && (!BuildConfig.EREADER_BUILD || category != SharedData.Theme)) {
                SyncCheckbox(category.label, category in selection.data) { checked ->
                    onChange(selection.copy(data = selection.data.withSelection(category, checked)))
                }
            }
        }
        if (individualUploads && selection.books.isNotEmpty()) {
            SectionHeading("Upload book files")
            if (selectedBooks.size > 8) {
                val count = selectedBooks.count { it.id in selection.uploads }
                ActionRow("Select uploads", "$count selected", Glyph.Upload) { picker = SyncBookChoice.Upload }
            } else selectedBooks.forEach { book ->
                SyncCheckbox(book.title, book.id in selection.uploads) { chooseUpload(book, it) }
            }
        }
    }
    picker?.let { mode ->
        val upload = mode == SyncBookChoice.Upload
        val available = if (upload) selectedBooks else books
        val checked = if (upload) selection.uploads else selection.books
        val toggle = if (upload) chooseUpload else chooseBook
        PreviewBookPicker(if (upload) "Select uploads" else "Select books to sync", available, { picker = null }) { book ->
            SyncCheckbox(book.title, book.id in checked) { toggle(book, it) }
        }
    }
}

private enum class SyncBookChoice { Share, Upload }

private fun <T> Set<T>.withSelection(item: T, checked: Boolean) = if (checked) this + item else this - item

@Composable
private fun SyncCheckbox(label: String, checked: Boolean, onCheckedChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().toggleable(checked, role = Role.Checkbox, onValueChange = onCheckedChange).padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, onCheckedChange = null)
        Text(label)
    }
}

@Composable
private fun SyncResult(selection: SyncSelection) {
    val p = LocalYedu.current
    val names = SharedData.entries.filter { it in selection.data && (!it.isPerBook || selection.books.isNotEmpty()) }
    val bookCount = selection.books.size
    if (names.any { it.isPerBook }) {
        Text("$bookCount ${if (bookCount == 1) "book" else "books"} selected", color = p.muted)
    }
    names.forEach { Text(it.label, color = p.muted) }
}

@Composable
private fun TransferPreview(
    title: String, progress: Int, onProgress: (Int) -> Unit, stopAt: Int = 10, onComplete: () -> Unit,
) {
    LaunchedEffect(Unit) {
        for (next in progress + 1..stopAt) {
            delay(120)
            onProgress(next)
        }
        onComplete()
    }
    SectionHeading(title)
    LinearProgressIndicator(progress = { progress / 10f }, modifier = Modifier.fillMaxWidth())
}

@Composable
private fun ScannerPreview() {
    val p = LocalYedu.current
    Box(
        Modifier.widthIn(max = 400.dp).fillMaxWidth().aspectRatio(1.13f).background(p.crust, RoundedCornerShape(22.dp)),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.fillMaxSize(0.62f)) {
            val inset = 6.dp.toPx()
            val extent = 26.dp.toPx()
            for (x in listOf(inset, size.width - inset)) {
                for (y in listOf(inset, size.height - inset)) {
                    val start = Offset(x, y)
                    drawLine(p.accent, start, Offset(x + if (x == inset) extent else -extent, y), 3.dp.toPx(), StrokeCap.Round)
                    drawLine(p.accent, start, Offset(x, y + if (y == inset) extent else -extent), 3.dp.toPx(), StrokeCap.Round)
                }
            }
        }
        Text("Camera preview", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}
