package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.PlaceFound
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.ReplacedPassage
import io.github.caocaochan.hanstat.readerbridge.ReplacedText
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Where the text of a replaced book is in its new file. */
internal sealed interface BookMove {
    /** For each old chapter, the new one with its text. */
    val chapters: List<Int?>

    /** The text is the same, or nearly. */
    val alike: Boolean

    fun place(old: ImportedPlace, new: ImportedBook): ImportedPlace

    fun items(all: List<ReaderSavedItem>): List<ReaderSavedItem>

    /** The two files were compared. */
    class Text(val text: ReplacedText) : BookMove {
        override val chapters by lazy { text.sameChapters().map { it?.toInt() } }
        override val alike = text.shared() >= 0.9f

        override fun place(old: ImportedPlace, new: ImportedBook): ImportedPlace {
            val to = text.place(old.position.spine, old.position.source)
            val finished = old.progress >= 100 && text.sameEnd()
            return old.copy(
                position = SourcePosition(to.spine, to.source),
                progress = if (finished) 100 else (to.progress * 100).toInt().coerceIn(0, 99),
                revision = newPlaceRevision(),
                base = null,
            )
        }

        override fun items(all: List<ReaderSavedItem>): List<ReaderSavedItem> =
            all.zip(text.passages(all.map { it.wanted() })) { item, to ->
                item.at(to.spine.toInt(), to.start.toInt(), to.end.toInt())
            }
    }

    /**
     * The new number of each old chapter (null: gone) is known, and with [moveText] where a start and
     * an end in the text of a new one are now.
     */
    class Chapters(
        count: Int,
        private val newCount: Int,
        remap: (Int) -> Int?,
        private val moveText: (spine: Int, start: Int, end: Int) -> Pair<Int, Int> = { _, start, end -> start to end },
        override val alike: Boolean = false,
    ) : BookMove {
        override val chapters = List(count, remap)

        /** The last chapter before [spine] that is still there. */
        private fun before(spine: Int) = (spine - 1 downTo 0).firstNotNullOfOrNull(chapters::getOrNull) ?: 0

        override fun place(old: ImportedPlace, new: ImportedBook): ImportedPlace {
            val (spine, source) = old.position.run { spine.toInt() to source.toInt() }
            val to = chapters.getOrNull(spine)
            return old.copy(
                position = SourcePosition(
                    (to ?: before(spine)).coerceIn(0, (newCount - 1).coerceAtLeast(0)).toUInt(),
                    (if (to != null) moveText(to, source, source).first else 0).toUInt(),
                ),
                revision = newPlaceRevision(),
                base = null,
            )
        }

        override fun items(all: List<ReaderSavedItem>): List<ReaderSavedItem> {
            // Those of a chapter that is gone stay apart, or they would count as one.
            var lost = 0
            return all.map { item ->
                val to = chapters.getOrNull(item.position.chapter)
                if (to == null) return@map item.at(before(item.position.chapter), lost, lost++)
                val (start, end) = moveText(to, item.position.offset, item.endOffset)
                item.at(to, start, end)
            }
        }
    }

    companion object {
        /** Compares the files. If one can't be read, the chapters keep their numbers. IO only. */
        fun between(old: ImportedBook, new: ImportedBook): BookMove = try {
            old.open().use { a -> new.open().use { b -> Text(ReplacedText.compare(a, b)) } }
        } catch (_: Exception) {
            byNumber(old.chapterCount, new.chapterCount)
        }

        fun byNumber(old: Int, new: Int) = Chapters(old, new, { it.takeIf { n -> n < new } }, alike = true)
    }
}

private fun ReaderSavedItem.wanted() =
    ReplacedPassage(position.chapter.toUInt(), position.offset.toUInt(), endOffset.toUInt(), passage)

private fun ReaderSavedItem.at(chapter: Int, start: Int, end: Int): ReaderSavedItem {
    val to = ReaderPosition(chapter, start)
    return if (to == position && end == endOffset) this
    else copy(position = to, endOffset = end, updatedAt = System.currentTimeMillis())
}

internal class NewBookFile(
    val id: String, val file: File, val name: String, val format: ImportFormat, val options: ImportOptions,
)

/** *Replace file* of [book], while it is open. */
internal class BookReplacement(
    private val context: Context,
    val book: ImportedBook,
    private val place: ImportedPlace?,
) {
    class Found(
        val file: NewBookFile,
        val move: BookMove,
        val language: BookLanguage,
        val chapters: Int,
        /** The chapter, and how its text was found. Without: the new file's own book was read later. */
        val place: Pair<String, PlaceFound?>?,
        /** Notes and bookmarks whose text was found, and all of them. */
        val notes: Pair<Int, Int>,
        /** The title of the new file's own book in the Library. */
        val inLibrary: String?,
    ) {
        val text get() = (move as? BookMove.Text)?.text
        val otherBook get() = text?.otherBook() == true
    }

    var found by mutableStateOf<Found?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    /** Take the known words from the new file. */
    var updateWords by mutableStateOf(false)

    /** A copy to compare, deleted with this. */
    @Volatile
    var temporary: File? = null
    private var closed = false

    suspend fun compare(library: List<ImportedBook>, file: suspend () -> NewBookFile) {
        try {
            val result = withContext(Dispatchers.IO) { compared(library, file()) }
            if (!closed) found = result
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            error = bookError(e)
        } finally {
            if (closed || error != null) temporary?.delete()
        }
    }

    private suspend fun compared(library: List<ImportedBook>, file: NewBookFile): Found {
        if (file.id == book.id) throw java.io.IOException("This is already the book’s file.")
        return ReaderBook.open(file.file.path, file.options.encoding.native, file.options.language.native).use { new ->
            val info = new.info()
            val count = info.chapterCount.toInt()
            val old = runCatching { book.open() }.getOrNull()
            val move = old?.use { BookMove.Text(ReplacedText.compare(it, new)) } ?: BookMove.byNumber(book.chapterCount, count)
            val text = (move as? BookMove.Text)?.text
            val items = ReaderSavedItems.readBookSavedItems(context, book.positionKey)
            val own = library.firstOrNull { it.id == file.id }
            val there = own?.let { PrivateLibrary(context).place(it) }
            val at = place?.let { p ->
                val to = text?.place(p.position.spine, p.position.source)
                val moved = to?.let { p.copy(position = SourcePosition(it.spine, it.source)) } ?: p
                val theirs = there?.takeIf { it.position != moved.position && moved.orLater(it).position == it.position }
                val spine = theirs?.position?.spine ?: to?.spine
                    ?: p.position.spine.coerceAtMost((count - 1).coerceAtLeast(0).toUInt())
                val label = info.contents.lastOrNull { it.spine <= spine }?.label?.trim().orEmpty()
                label.ifEmpty { "Chapter ${spine + 1u}" } to if (theirs != null) null else to?.found ?: PlaceFound.ROUGH
            }
            Found(
                file, move, file.options.language.language ?: info.bookLanguage(), count, at,
                notes = (text?.passages(items.map { it.wanted() })?.count { it.found } ?: 0) to items.size,
                inLibrary = own?.title,
            )
        }
    }

    fun close() {
        closed = true
        temporary?.delete()
    }
}

/** Picks another file for a book. */
internal val LocalReplaceFile = staticCompositionLocalOf<((ImportedBook) -> Unit)?> { null }

@Composable
internal fun ReplaceFileItem(book: ImportedBook, onDismiss: () -> Unit) {
    val replace = LocalReplaceFile.current ?: return
    DropdownMenuItem(
        text = { Text("Replace file…") },
        leadingIcon = { Symbol(Glyph.Refresh, LocalYedu.current.text, 18) },
        onClick = { onDismiss(); replace(book) },
    )
}

/** What the dialog says about the two files, one fact a line. */
private fun facts(open: BookReplacement, found: BookReplacement.Found): List<String> = buildList {
    val (old, new) = open.book to found.file
    add(
        "New file: ${new.name}, ${found.chapters} chapters (was ${old.chapterCount})" +
            if (new.format != old.format) ", ${new.format.name} instead of ${old.format.name}" else "",
    )
    // 100% only when nothing is missing.
    add(found.text?.let { "${(it.shared() * 100).toInt()}% of the old text is in the new file" }
        ?: "The old file can’t be read, so the texts can’t be compared")
    if (found.language != old.language) add("Language: ${found.language.label} instead of ${old.language.label}")
    found.place?.let { (chapter, how) ->
        add(
            when (how) {
                null -> "Your place: $chapter, where you last read the other book"
                PlaceFound.SAME -> "Your place: $chapter, at the same text"
                PlaceFound.NEAR -> "Your place: $chapter, at nearly the same spot"
                PlaceFound.ROUGH -> "Your place: about $chapter"
            },
        )
    }
    val (kept, all) = found.notes
    if (all > 0) add(
        if (all == 1 && kept == 1) "Notes and bookmarks: 1 found"
        else if (kept == all) "Notes and bookmarks: all $all found"
        else "Notes and bookmarks: $kept of $all found, the others go to the nearest spot",
    )
}

@Composable
internal fun ReplaceFileDialog(model: OfflineLibraryModel) {
    val open = model.replacement ?: return
    val p = LocalYedu.current
    val found = open.found
    AlertDialog(
        onDismissRequest = model::cancelReplacement,
        title = { Text("Replace file") },
        text = {
            PagedColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(open.book.title, color = p.text)
                open.error?.let { Text(it, color = p.red) }
                if (found == null && open.error == null) Text("Comparing the texts…")
                if (found != null) {
                    if (found.otherBook) Text("This looks like a different book.", color = p.red)
                    facts(open, found).forEach { Text(it) }
                    found.inLibrary?.let {
                        Text("This file is already in your Library as “$it”. The two books become one, with the history of both.")
                    }
                    Text("Reading time, dates, read mark, series, your title and cover, and custom fields stay. 夜读’s copy of the old file is deleted.")
                    // Marked as read, and its words count as known.
                    if (model.vocabulary.readBooks.any { it.bookId == open.book.id && !it.noWords }) Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp)
                            .toggleable(open.updateWords, role = Role.Switch) { open.updateWords = it },
                        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                    ) {
                        Text("Update the known words from the new file", Modifier.weight(1f), p.text)
                        YeduSwitch(open.updateWords, null)
                    }
                }
            }
        },
        confirmButton = {
            if (found != null) Button(model::confirmReplacement) {
                Text(if (found.inLibrary != null) "Combine" else "Replace")
            }
        },
        dismissButton = { TextButton(model::cancelReplacement) { Text(if (open.error != null) "Close" else "Cancel") } },
    )
}
