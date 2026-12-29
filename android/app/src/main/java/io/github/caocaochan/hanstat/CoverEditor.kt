package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.LruCache
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import io.github.caocaochan.hanstat.readerbridge.BookPictures
import io.github.caocaochan.hanstat.readerbridge.ComicEntry
import io.github.caocaochan.hanstat.readerbridge.CoverPicture
import io.github.caocaochan.hanstat.readerbridge.CoverView
import io.github.caocaochan.hanstat.readerbridge.OpenComic
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.coverPlain
import io.github.caocaochan.hanstat.readerbridge.coverSame
import io.github.caocaochan.hanstat.readerbridge.coverShows
import io.github.caocaochan.hanstat.readerbridge.coverThumb
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

// Which picture is the cover, and which part of it (docs/book-covers-plan.md). Nothing is written
// before it is saved. The desktop's twin is src/desktop/cover_panel.rs.

/** What was changed, to say once; [undo] takes it back. */
internal class Edited(val text: String, val undo: (() -> Unit)?)

internal data class BookSeries(val name: String, val tenths: Int?)

/** What to change about a book. `null` stays as it is; [cover] is a mark as JSON. */
internal data class BookEdit(
    val title: String? = null,
    val author: String? = null,
    val series: BookSeries? = null,
    val cover: String? = null,
) {
    val said: String
        get() = when {
            title == null && author == null && series == null -> "Cover changed"
            title != null && author == null && series == null && cover == null -> "Book renamed"
            title == null && author == null && cover == null -> "Series updated"
            else -> "Book updated"
        }
}

/** Whose cover it is. */
internal sealed interface CoverOf {
    /** [reached] is the section read up to; `null` when the book was read to its end. */
    class Book(val book: ImportedBook, val reached: Int?) : CoverOf
    class Comic(val comic: ComicEntry, val store: ComicStore) : CoverOf
}

internal sealed interface CoverTile {
    data object Original : CoverTile
    data object Card : CoverTile
    /** The picture brought in, or chosen before. */
    data object Mine : CoverTile
    data class Inside(val index: Int) : CoverTile
    /** The pictures past the reading place. */
    data object Later : CoverTile
}

/** Where a picture is from. [Kept] has a name already. */
private sealed interface From {
    class Kept(val name: String) : From
    class Inside(val index: Int) : From
    data object Outside : From
}

internal class CoverEditor(private val context: Context, private val scope: CoroutineScope, private val of: CoverOf, private val before: String?) {
    class Picture internal constructor(val native: CoverPicture, val image: ImageBitmap, view: CoverView, whole: Boolean, private val origin: Any) {
        var view by mutableStateOf(view)
        var whole by mutableStateOf(whole)
        val fits = native.fits()
        val isWide = image.width > image.height
        val edge = Color(0xFF000000L or native.edge().toLong())
        internal val inside get() = (origin as? From.Inside)?.index
        internal val name get() = (origin as? From.Kept)?.name
    }

    private val files = context.filesDir.path

    /** `null` with [card] off is the original. */
    var picture by mutableStateOf<Picture?>(null)
        private set
    var card by mutableStateOf(before?.let(::coverShows)?.card == true)
        private set
    private var mine by mutableStateOf<Picture?>(null)
    var own by mutableStateOf<ImageBitmap?>(null)
        private set
    private var all by mutableStateOf(0)
    private var reached by mutableStateOf(0)
    private var showLater by mutableStateOf(false)
    var opening by mutableStateOf(true)
        private set
    /** Per cent of a packed comic that is unpacked. */
    var unpacked by mutableStateOf<Int?>(null)
        private set
    private var isLost by mutableStateOf(false)
    var reading by mutableStateOf(false)
        private set
    /** What went wrong. */
    var said by mutableStateOf<String?>(null)
        private set
    var wentOnline by mutableStateOf(false)

    val isComic get() = of is CoverOf.Comic
    /** The comic's file is not there. */
    val isOutOfReach get() = isComic && isLost
    val later get() = all - reached
    val isBlurry get() = picture?.let { it.native.isBlurry(it.view, it.whole) } == true

    private var rightToLeft = false
    private var asked = 0
    @Volatile private var closed = false
    private var bytesOf: ((Int) -> ByteArray?)? = null
    private var letGo: (() -> Unit)? = null
    private val thumbs = object : LruCache<Int, ImageBitmap>(24 shl 20) {
        override fun sizeOf(key: Int, value: ImageBitmap) = value.width * value.height * 4
    }
    private val making = Semaphore(2)

    init {
        scope.launch {
            val chosen = before?.let(::coverShows)
            chosen?.picture?.let { name ->
                val kept = withContext(Dispatchers.IO) {
                    runCatching { CoverPicture.kept(files, name).let { shown(it, it.view(chosen.frame), chosen.whole, From.Kept(name)) } }.getOrNull()
                }
                if (kept != null) {
                    // Unless the user was quicker.
                    if (asked == 0) picture = kept
                    if (mine == null) mine = kept
                }
            }
        }
        scope.launch {
            try {
                withContext(Dispatchers.IO) { open() }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                isLost = true
            }
            opening = false
            if (closed) release()
        }
    }

    private fun open() {
        when (of) {
            is CoverOf.Book -> {
                own = decodeSampledCover(of.book.ownCover.path, 720)
                val reader: ReaderBook = of.book.open()
                val found = BookPictures(reader)
                letGo = { found.close(); reader.close() }
                rightToLeft = found.rightToLeft()
                val chapters = found.chapters()
                bytesOf = { found.bytes(it.toUInt()) }
                reached = of.reached?.let { last -> chapters.count { it.toInt() <= last } } ?: chapters.size
                all = chapters.size
            }
            is CoverOf.Comic -> {
                val comic = of.comic
                rightToLeft = comic.rightToLeft
                fun first() = of.store.shelf.firstPageCover(comic.id)?.let { decodeSampledCover(it, 720) }
                own = first()
                val open: OpenComic = of.store.open(comic) { done, total ->
                    if (total > 0u) unpacked = (done * 100u / total).toInt()
                    !closed
                }
                letGo = { open.close() }
                unpacked = null
                if (own == null) own = first()
                bytesOf = { open.page(it.toUInt()) }
                val pages = open.pages().toInt()
                reached = if (comic.finished != null) pages else (comic.page.toInt() + 1).coerceAtMost(pages)
                all = pages
            }
        }
    }

    private fun shown(native: CoverPicture, view: CoverView, whole: Boolean, from: From): Picture {
        val bytes = native.jpeg()
        val options = BitmapFactory.Options()
        // The screen needs no more than this.
        while (maxOf(native.width(), native.height()).toInt() / options.inSampleSize.coerceAtLeast(1) > 2400) {
            options.inSampleSize = options.inSampleSize.coerceAtLeast(1) * 2
        }
        val image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: throw IOException("The picture cannot be shown.")
        return Picture(native, image.asImageBitmap(), view, whole, from)
    }

    fun tiles(): List<CoverTile> = buildList {
        add(CoverTile.Original)
        // Without a cover the original is the title card.
        if (own != null || card) add(CoverTile.Card)
        if (mine != null) add(CoverTile.Mine)
        repeat(if (showLater) all else reached) { add(CoverTile.Inside(it)) }
        if (!showLater && later > 0) add(CoverTile.Later)
    }

    fun isPicked(tile: CoverTile): Boolean = when (tile) {
        CoverTile.Original -> picture == null && !card
        CoverTile.Card -> picture == null && card
        CoverTile.Mine -> picture != null && picture?.inside == null
        is CoverTile.Inside -> picture?.inside == tile.index
        CoverTile.Later -> false
    }

    val mineImage get() = mine?.image

    fun choose(tile: CoverTile) {
        if (isPicked(tile)) return
        if (tile == CoverTile.Later) {
            showLater = true
            return
        }
        asked++
        said = null
        reading = false
        when (tile) {
            CoverTile.Original, CoverTile.Card -> {
                picture = null
                card = tile == CoverTile.Card
            }
            CoverTile.Mine -> picture = mine
            is CoverTile.Inside -> show(From.Inside(tile.index)) { bytesOf?.invoke(tile.index) ?: throw IOException("This page can't be read.") }
            CoverTile.Later -> Unit
        }
    }

    /** A picture from outside: from a file or the clipboard. */
    fun take(uri: Uri) {
        asked++
        said = null
        show(From.Outside) {
            context.contentResolver.openInputStream(uri)?.use { from ->
                val bytes = java.io.ByteArrayOutputStream()
                val part = ByteArray(64 * 1024)
                while (true) {
                    val count = from.read(part)
                    if (count < 0) break
                    bytes.write(part, 0, count)
                    if (bytes.size() > LargestPicture) throw IOException("This picture is too large.")
                }
                bytes.toByteArray()
            } ?: throw IOException("nothing is there")
        }
    }

    fun complain(text: String) {
        said = text
    }

    private fun show(from: From, bytes: () -> ByteArray) {
        reading = true
        val mineToo = from is From.Outside
        val turn = asked
        scope.launch {
            val new = withContext(Dispatchers.IO) {
                runCatching { CoverPicture.read(bytes()).let { shown(it, it.start(rightToLeft), false, from) } }.getOrNull()
            }
            if (asked != turn) return@launch
            reading = false
            if (new == null) {
                said = "夜读 can't read this picture."
                return@launch
            }
            if (mineToo) mine = new
            picture = new
            card = false
        }
    }

    // ------------------------------------------------------- the part that is shown

    private fun look(change: (CoverView) -> CoverView) {
        val p = picture?.takeUnless { it.whole } ?: return
        p.view = p.native.within(change(p.view))
    }

    fun zoom(by: Float) = look { it.copy(zoom = it.zoom * by) }

    /** By shares of what is shown. */
    fun move(x: Float, y: Float) = look {
        val frame = checkNotNull(picture).native.frame(it)
        it.copy(x = it.x + x * frame.w.toFloat() / 1e4f, y = it.y + y * frame.h.toFloat() / 1e4f)
    }

    fun reset() = look { checkNotNull(picture).native.start(rightToLeft) }

    // ------------------------------------------------------------------- thumbnails

    fun thumbHere(index: Int): ImageBitmap? = thumbs.get(index)

    /** Stops when the tile that asked is gone. */
    suspend fun thumb(index: Int, width: Int): ImageBitmap? = thumbs.get(index) ?: making.withPermit {
        withContext(Dispatchers.IO) {
            if (closed) return@withContext null
            runCatching {
                bytesOf?.invoke(index)?.let { coverThumb(it, width.toUInt()) }
                    ?.let { BitmapFactory.decodeByteArray(it, 0, it.size, BitmapFactory.Options().apply { inPreferredConfig = Bitmap.Config.RGB_565 }) }
                    ?.asImageBitmap()?.also { thumbs.put(index, it) }
            }.getOrNull()
        }
    }

    // ----------------------------------------------------------------------- saving

    /** The mark to save, which keeps the picture. `null` when nothing changed. */
    suspend fun choice(): String? = withContext(Dispatchers.IO) {
        val p = picture
        val mark = if (p == null) coverPlain(card) else p.native.choice(files, p.name, p.view, p.whole)
        mark.takeUnless { coverSame(before, it) }
    }

    fun close() {
        closed = true
        if (!opening) release()
    }

    private fun release() {
        val last = letGo ?: return
        letGo = null
        // A thumbnail may still be read from it.
        scope.launch(Dispatchers.IO) { runCatching(last) }
    }

    private companion object {
        const val LargestPicture = 64 shl 20
    }
}

/** Longest title and author, in characters. */
private const val LongestName = 250

/** *Edit book*: cover, title, author, series and volume. The book file is never changed. */
internal class BookEditor(private val context: Context, val book: ImportedBook, private val model: OfflineLibraryModel, private val scope: CoroutineScope) {
    var title by mutableStateOf(book.title)
        private set
    var author by mutableStateOf(book.author)
    var series by mutableStateOf(book.series)
        private set
    var volume by mutableStateOf(book.seriesIndexTenths?.let(::formatSeriesIndexTenths).orEmpty())
        private set
    /** Else it follows the title. */
    var seriesByHand by mutableStateOf(!model.isSeriesFromTitle(book))
        private set
    private var seriesChanged = false

    /** What the file says, where that is known. */
    var fileTitle by mutableStateOf(book.fileTitle ?: book.title.takeIf { model.getBookMetaTs("title", book.id) == 0L })
        private set
    var fileAuthor by mutableStateOf(book.fileAuthor ?: book.author.takeIf { model.getBookMetaTs("author", book.id) == 0L })
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var saving by mutableStateOf(false)
        private set

    val cover = CoverEditor(
        context, scope,
        CoverOf.Book(book, if (book.read) null else model.currentPlace(book.id)?.position?.spine?.toInt() ?: 0),
        model.coverMark(book.id),
    )

    init {
        // Renamed on another device before this app knew what the file says.
        if (fileTitle == null || fileAuthor == null) scope.launch {
            val info = withContext(Dispatchers.IO) { runCatching { book.open().use { it.info() } }.getOrNull() } ?: return@launch
            if (fileTitle == null) fileTitle = info.title.ifBlank { File(book.filename).nameWithoutExtension }
            if (fileAuthor == null) fileAuthor = info.author
        }
    }

    fun nameIt(text: String) {
        title = text
        error = null
        if (!seriesByHand) follow(text)
    }

    private fun follow(text: String): Boolean {
        val found = detectSeriesFromTitle(text.trim())
        series = found?.series.orEmpty()
        volume = found?.indexTenths?.let(::formatSeriesIndexTenths).orEmpty()
        return found != null
    }

    fun typeSeries(name: String = series, number: String = volume) {
        series = name
        volume = number
        seriesByHand = true
        seriesChanged = true
        error = null
    }

    fun seriesFromTitle() {
        if (detectSeriesFromTitle(title.trim()) == null) {
            error = "The title names no series."
            return
        }
        follow(title)
        typeSeries()
    }

    fun knownAuthors(): List<String> =
        model.books.map { it.author } + model.comics.list?.comics.orEmpty().map { it.author }

    fun knownSeries(): List<String> = model.books.map { it.series }

    fun close() {
        cover.close()
        if (model.bookEditor === this) model.bookEditor = null
    }

    fun save() {
        if (saving || cover.reading) return
        val names = listOf(title, author, series).map(String::trim)
        val number = parseSeriesIndexTenths(volume)
        error = when {
            names[0].isEmpty() -> "Enter a title."
            names.any { it.length > LongestName } -> "At most $LongestName characters."
            seriesChanged && names[2].isNotEmpty() && volume.isNotBlank() && number == null -> "The volume is a number, such as 1 or 2.5."
            else -> null
        }
        if (error != null) return
        saving = true
        scope.launch {
            val chosen = try {
                cover.choice()
            } catch (failure: Exception) {
                if (failure is CancellationException) throw failure
                saving = false
                error = "The cover can't be saved: ${bookError(failure)}"
                return@launch
            }
            val typed = BookSeries(names[2], number.takeIf { names[2].isNotEmpty() })
            model.editBook(
                book.id,
                BookEdit(
                    title = names[0].takeIf { it != book.title },
                    author = names[1].takeIf { it != book.author },
                    series = typed.takeIf { seriesChanged && it != BookSeries(book.series, book.seriesIndexTenths) },
                    cover = chosen,
                ),
            )
            close()
        }
    }
}

/** The cover of a comic, from its details. */
internal class ComicCoverEditor(context: Context, val comic: ComicEntry, private val tab: ComicsTab, store: ComicStore, private val scope: CoroutineScope) {
    val cover = CoverEditor(context, scope, CoverOf.Comic(comic, store), comic.chosen)
    var saving by mutableStateOf(false)
        private set

    fun close() {
        cover.close()
        if (tab.coverEditor === this) tab.coverEditor = null
    }

    fun save() {
        if (saving || cover.reading) return
        saving = true
        scope.launch {
            try {
                cover.choice()?.let { tab.setCover(comic, it) }
                close()
            } catch (failure: Exception) {
                if (failure is CancellationException) throw failure
                saving = false
                cover.complain("The cover can't be saved: ${bookError(failure)}")
            }
        }
    }
}
