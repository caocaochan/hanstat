package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import java.io.IOException
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONException

private class NotedBook(val book: ImportedBook, val items: List<ReaderSavedItem>)

private class NoteRow(val book: ImportedBook, val item: ReaderSavedItem, val first: Boolean)

/** Traditional and Simplified are the same to a search in Chinese. */
private fun searchable(text: String, chinese: Boolean): String =
    text.lowercase().let { if (chinese) foldChineseS2t(it) else it }

private fun day(ms: Long): String =
    if (ms <= 0L) "" else Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).toLocalDate().toString()

/** Vocabulary › Notes: the saved passages and notes of every book in one language. */
@Composable
internal fun SavedNotesScreen(
    books: List<ImportedBook>,
    language: BookLanguage,
    onOpen: (ImportedBook, ReaderSavedItem) -> Unit,
    onChanged: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    val snackbar = LocalYeduSnackbar.current
    val chinese = language.dictCode == "zh"
    var query by rememberSaveable { mutableStateOf("") }
    var notedOnly by rememberSaveable { mutableStateOf(false) }
    var page by rememberSaveable(language, query, notedOnly) { mutableIntStateOf(0) }
    var revision by remember { mutableIntStateOf(0) }
    var loaded by remember(language) { mutableStateOf<List<NotedBook>?>(null) }
    var unreadable by remember { mutableIntStateOf(0) }
    var editing by remember { mutableStateOf<NoteRow?>(null) }
    var deleting by remember { mutableStateOf<NoteRow?>(null) }
    // A sync may have brought new ones meanwhile.
    LifecycleResumeEffect(Unit) {
        revision++
        onPauseOrDispose {}
    }
    LaunchedEffect(books, language, revision) {
        val inLanguage = books.filter { it.language.dictCode == language.dictCode }
        val (found, failed) = ReaderSavedItems.readAll(context, inLanguage.map { it.positionKey })
        unreadable = failed
        loaded = inLanguage.mapNotNull { book ->
            // A bookmark without a note only marks a place.
            val items = found[book.positionKey].orEmpty().filter { it.passage != null || it.note.isNotBlank() }
            if (items.isEmpty()) null else NotedBook(book, items.sortedByDescending { it.updatedAt })
        }.sortedByDescending { it.items.first().updatedAt }
    }
    var rows by remember(language) { mutableStateOf<List<NoteRow>?>(null) }
    LaunchedEffect(loaded, query, notedOnly) {
        val from = loaded ?: return@LaunchedEffect
        rows = withContext(Dispatchers.Default) {
            val term = searchable(query.trim(), chinese)
            fun found(text: String) = searchable(text, chinese).contains(term)
            from.flatMap { entry ->
                val whole = term.isEmpty() || found(entry.book.title)
                entry.items.filter {
                    (!notedOnly || it.note.isNotBlank()) &&
                        (whole || found(it.note) || found(it.passage.orEmpty()) || found(entry.book.chapterTitle(it.position.chapter)))
                }.mapIndexed { i, item -> NoteRow(entry.book, item, i == 0) }
            }
        }
    }

    val shown = rows
    val pageSize = 8
    val pages = if (!BuildConfig.EREADER_BUILD && LocalEInkSettings.current.paginatedLists && shown != null) (shown.size + pageSize - 1) / pageSize else 1
    val at = page.coerceIn(0, (pages - 1).coerceAtLeast(0))
    val visible = if (pages > 1) shown.orEmpty().drop(at * pageSize).take(pageSize) else shown.orEmpty()
    PagedLazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item(key = "head") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    if (shown == null) "Notes & passages" else "Notes & passages · ${shown.size}",
                    style = MaterialTheme.typography.titleLarge,
                )
                AnalysisSearch("Search notes, passages and books", query) { query = it }
                FilterChip(notedOnly, { notedOnly = !notedOnly }, { Text("Only with a note") }, showCheckmark = true)
                if (unreadable > 0) {
                    Text("Couldn’t read the notes of $unreadable ${if (unreadable == 1) "book" else "books"}.", color = p.red)
                }
                when {
                    shown == null -> Text("Loading…", color = p.muted)
                    shown.isNotEmpty() -> Unit
                    query.isBlank() && !notedOnly ->
                        Text("Nothing saved yet. Select text in the reader to save a passage or add a note.", color = p.muted)
                    else -> Text("No notes or passages match.", color = p.muted)
                }
                EInkPagerBar(at, pages, shown.orEmpty().size, { page = it }, itemLabel = "saved")
            }
        }
        visible.forEachIndexed { i, row ->
            if (row.first || i == 0) {
                item(key = "book/${row.book.id}") {
                    Text(row.book.title, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.titleSmall, color = p.text)
                }
            }
            item(key = "${row.book.id}/${row.item.id}") {
                NoteCard(
                    row = row,
                    onOpen = { onOpen(row.book, row.item) },
                    onEdit = { editing = row },
                    onDelete = { deleting = row },
                )
            }
        }
    }

    editing?.let { row ->
        var note by rememberSaveable(row.item.id) { mutableStateOf(row.item.note) }
        var error by remember(row.item.id) { mutableStateOf<String?>(null) }
        AlertDialog(
            onDismissRequest = { editing = null },
            title = { Text(if (row.item.note.isBlank()) "Add note" else "Edit note") },
            text = {
                PagedColumn(
                    modifier = Modifier.heightIn(max = 420.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    row.item.passage?.let { Text(it, color = p.muted, maxLines = 6, overflow = TextOverflow.Ellipsis) }
                    OutlinedTextField(note, { note = it }, Modifier.fillMaxWidth(), minLines = 3, label = { Text("Private note") })
                    // The note being written stays, for “Cancel”.
                    TextButton({ deleting = row }) {
                        Text(
                            if (row.item.passage == null) "Delete bookmark" else "Delete saved passage",
                            color = p.red,
                        )
                    }
                    error?.let { Text(it, color = p.red) }
                }
            },
            confirmButton = {
                TextButton({
                    scope.launch {
                        val saved = try {
                            ReaderSavedItems.setNote(context, row.book.positionKey, row.item.id, note.trim())
                        } catch (_: IOException) {
                            null
                        } catch (_: JSONException) {
                            null
                        }
                        when (saved) {
                            true -> {
                                editing = null
                                revision++
                                onChanged()
                                snackbar?.showSnackbar("Saved private note")
                            }
                            false -> error = "This passage was deleted meanwhile."
                            null -> error = "Couldn’t save changes. Try again."
                        }
                    }
                }) { Text("Save note") }
            },
            dismissButton = { TextButton({ editing = null }) { Text("Cancel") } },
        )
    }

    deleting?.let { row ->
        val isBookmark = row.item.passage == null
        val hasNote = row.item.note.isNotBlank()
        var error by remember(row.item.id) { mutableStateOf<String?>(null) }
        var busy by remember(row.item.id) { mutableStateOf(false) }
        AlertDialog(
            onDismissRequest = { if (!busy) deleting = null },
            title = { Text(if (isBookmark) "Delete bookmark?" else "Delete saved passage?") },
            text = {
                PagedColumn(
                    modifier = Modifier.heightIn(max = 420.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    row.item.passage?.let {
                        Text(it, color = p.muted, maxLines = 4, overflow = TextOverflow.Ellipsis)
                    }
                    if (hasNote) {
                        Text(
                            if (isBookmark) {
                                "This bookmark has a private note attached. You can clear only the note, or delete the bookmark and its note."
                            } else {
                                "The attached note will be deleted too."
                            },
                            color = p.muted,
                        )
                        Text(
                            row.item.note,
                            style = MaterialTheme.typography.bodyMedium,
                            color = p.accentText,
                            maxLines = 4,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (isBookmark && hasNote) {
                        OutlinedButton(
                            enabled = !busy,
                            onClick = {
                                busy = true
                                error = null
                                scope.launch {
                                    val cleared = try {
                                        ReaderSavedItems.setNote(context, row.book.positionKey, row.item.id, "")
                                    } catch (_: IOException) {
                                        null
                                    } catch (_: JSONException) {
                                        null
                                    }
                                    busy = false
                                    if (cleared != null) {
                                        deleting = null
                                        editing = null
                                        revision++
                                        onChanged()
                                        snackbar?.showSnackbar("Cleared bookmark note")
                                    } else {
                                        error = "Couldn’t save changes. Try again."
                                    }
                                }
                            },
                        ) { Text("Clear note only") }
                    }
                    error?.let { Text(it, color = p.red) }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = !busy,
                    onClick = {
                        busy = true
                        error = null
                        scope.launch {
                            val removed = try {
                                ReaderSavedItems.remove(context, row.book.positionKey, row.item.id)
                            } catch (_: IOException) {
                                null
                            } catch (_: JSONException) {
                                null
                            }
                            busy = false
                            if (removed != null) {
                                deleting = null
                                editing = null
                                revision++
                                onChanged()
                                snackbar?.showSnackbar(if (isBookmark) "Deleted bookmark" else "Deleted saved passage")
                            } else {
                                error = "Couldn’t delete it. Try again."
                            }
                        }
                    },
                ) { Text(if (isBookmark) "Delete bookmark" else "Delete passage", color = p.red) }
            },
            dismissButton = {
                TextButton(enabled = !busy, onClick = { deleting = null }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun NoteCard(row: NoteRow, onOpen: () -> Unit, onEdit: () -> Unit, onDelete: () -> Unit) {
    val p = LocalYedu.current
    val item = row.item
    val maker = LocalCardMaker.current
    val scope = rememberCoroutineScope()
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.mantle)
            .clickable(onClickLabel = "Open in reader", onClick = onOpen)
            .padding(start = 14.dp, top = 10.dp, bottom = 10.dp, end = 4.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                listOf(row.book.chapterTitle(item.position.chapter), if (item.passage == null) item.label else "", day(item.updatedAt))
                    .filter(String::isNotEmpty).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall, color = p.muted,
            )
            item.passage?.let {
                Text(it.replace('\n', ' '), color = p.text, maxLines = 4, overflow = TextOverflow.Ellipsis)
            }
            if (item.note.isNotBlank()) Text(item.note, style = MaterialTheme.typography.bodyMedium, color = p.accentText)
        }
        if (maker != null && (!item.passage.isNullOrBlank() || item.note.isNotBlank())) {
            GlyphButton(Glyph.AddCard, "Make a card") {
                val text = (item.passage ?: item.note).trim()
                val ctx = AnkiCardContext(
                    word = text,
                    language = row.book.language,
                    bookTitle = row.book.title,
                    cloze = AnkiSentenceCloze(body = text),
                    typedDefinition = if (item.passage != null) item.note else "",
                    bookId = row.book.id,
                    chapterSpine = item.position.chapter,
                    offset = item.position.offset,
                )
                scope.launch {
                    val goes = maker.where(row.book.language) ?: return@launch
                    maker.passage(ctx, goes)
                }
            }
        }
        GlyphButton(Glyph.Edit, if (item.note.isBlank()) "Add note" else "Edit note", onClick = onEdit)
        GlyphButton(Glyph.Delete, if (item.passage == null) "Delete bookmark" else "Delete saved passage", onClick = onDelete)
    }
}
