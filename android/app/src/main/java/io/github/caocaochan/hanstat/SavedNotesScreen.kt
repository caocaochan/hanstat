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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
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
) {
    val p = LocalYedu.current
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    val chinese = language.dictCode == "zh"
    var query by rememberSaveable { mutableStateOf("") }
    var notedOnly by rememberSaveable { mutableStateOf(false) }
    var page by rememberSaveable(language, query, notedOnly) { mutableIntStateOf(0) }
    var revision by remember { mutableIntStateOf(0) }
    var loaded by remember(language) { mutableStateOf<List<NotedBook>?>(null) }
    var unreadable by remember { mutableIntStateOf(0) }
    var editing by remember { mutableStateOf<NoteRow?>(null) }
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
    val pageSize = if (BuildConfig.EREADER_BUILD) 12 else 8
    val pages = if (LocalEInkSettings.current.paginatedLists && shown != null) (shown.size + pageSize - 1) / pageSize else 1
    val at = page.coerceIn(0, (pages - 1).coerceAtLeast(0))
    val visible = if (pages > 1) shown.orEmpty().drop(at * pageSize).take(pageSize) else shown.orEmpty()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item(key = "head") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    if (shown == null) "Notes & passages" else "Notes & passages · ${shown.size}",
                    style = MaterialTheme.typography.titleLarge,
                )
                AnalysisSearch("Search notes, passages and books", query) { query = it }
                FilterChip(notedOnly, { notedOnly = !notedOnly }, { Text("Only with a note") })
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
                NoteCard(row, { onOpen(row.book, row.item) }) { editing = row }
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
                Column(
                    Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    row.item.passage?.let { Text(it, color = p.muted, maxLines = 6, overflow = TextOverflow.Ellipsis) }
                    OutlinedTextField(note, { note = it }, Modifier.fillMaxWidth(), minLines = 3, label = { Text("Private note") })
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
                            true -> { editing = null; revision++ }
                            false -> error = "This passage was removed meanwhile."
                            null -> error = "Couldn’t save changes. Try again."
                        }
                    }
                }) { Text("Save note") }
            },
            dismissButton = { TextButton({ editing = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun NoteCard(row: NoteRow, onOpen: () -> Unit, onEdit: () -> Unit) {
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
    }
}
