package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

private const val SearchBatch = 60

private data class SearchHit(val position: ReaderPosition, val excerpt: String)
private data class SearchResults(val bookId: String, val term: String, val requested: Int, val hits: List<SearchHit>)

@Composable
internal fun ReaderContents(book: LibraryBook, currentChapter: Int, onOpen: (Int) -> Unit) {
    LazyColumn(
        Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(start = 22.dp, end = 22.dp, bottom = 22.dp),
        verticalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        item { SectionHeading("Contents") }
        items(book.chapters.size) { index ->
            ActionRow(book.chapters[index].title, if (index == currentChapter) "Current chapter" else null) { onOpen(index) }
        }
    }
}

@Composable
internal fun ReaderFind(book: LibraryBook, query: String, onQuery: (String) -> Unit, onResult: (ReaderPosition, Int) -> Unit) {
    val p = LocalYedu.current
    val performance = remember { ReaderPerformance() }
    DisposableEffect(performance) { onDispose { performance.cancel() } }
    val term = query.trim()
    var requested by rememberSaveable(book.id, term) { mutableIntStateOf(SearchBatch) }
    val results by produceState<SearchResults?>(null, book, term, requested) {
        if (term.isEmpty()) {
            value = null
        } else {
            value = withContext(Dispatchers.Default) {
                SearchResults(book.id, term, requested, book.find(term, requested + 1))
            }
        }
    }
    val current = results?.takeIf { it.bookId == book.id && it.term == term }
    val trace = performance.pendingId.takeIf { current != null }
    val statusModifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    LazyColumn(
        Modifier.fillMaxWidth().drawWithContent {
            drawContent()
            trace?.let(performance::finish)
        },
        contentPadding = PaddingValues(start = 22.dp, end = 22.dp, bottom = 22.dp),
        verticalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        item { SectionHeading("Find in book") }
        item {
            OutlinedTextField(
                query,
                {
                    if (it.isBlank()) performance.cancel()
                    else if (it.trim() != term) performance.begin("Yedu.reader.search")
                    onQuery(it)
                },
                Modifier.fillMaxWidth(), singleLine = true, label = { Text("Search text") },
            )
        }
        if (term.isNotEmpty()) {
            if (current == null) item { Text("Searching…", statusModifier, color = p.muted) }
            else if (current.hits.isEmpty()) item { Text("No matches", statusModifier, color = p.muted) }
            else {
                items(
                    current.hits.take(current.requested),
                    key = { hit -> "${hit.position.chapter}/${hit.position.offset}" },
                ) { hit ->
                    ActionRow(book.chapters[hit.position.chapter].title, hit.excerpt) { onResult(hit.position, term.length) }
                }
                if (current.hits.size > current.requested) item {
                    if (current.requested < requested) Text("Finding more matches…", statusModifier, color = p.muted)
                    else TextButton(onClick = { requested += SearchBatch }) { Text("Show more matches") }
                }
            }
        }
    }
}

private suspend fun LibraryBook.find(term: String, limit: Int): List<SearchHit> {
    val job = currentCoroutineContext()
    return buildList {
        for ((chapter, entry) in chapters.withIndex()) {
            job.ensureActive()
            entry.forEachParagraph { _, start, paragraph ->
                if (size < limit) {
                    job.ensureActive()
                    var found = paragraph.indexOf(term, ignoreCase = true)
                    while (found >= 0 && size < limit) {
                        val excerptStart = (found - 18).coerceAtLeast(0)
                        val excerptEnd = (found + term.length + 36).coerceAtMost(paragraph.length)
                        add(SearchHit(ReaderPosition(chapter, start + found), paragraph.substring(excerptStart, excerptEnd)))
                        found = paragraph.indexOf(term, startIndex = found + term.length, ignoreCase = true)
                    }
                }
            }
            if (size == limit) break
        }
    }
}
