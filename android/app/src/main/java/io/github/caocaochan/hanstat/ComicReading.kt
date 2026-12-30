package io.github.caocaochan.hanstat

import android.app.ActivityManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapRegionDecoder
import android.graphics.Rect
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.core.content.edit
import androidx.core.graphics.createBitmap
import androidx.core.graphics.scale
import io.github.caocaochan.hanstat.readerbridge.ComicBubble
import io.github.caocaochan.hanstat.readerbridge.ComicEntry
import io.github.caocaochan.hanstat.readerbridge.ComicFrame
import io.github.caocaochan.hanstat.readerbridge.ComicGroup
import io.github.caocaochan.hanstat.readerbridge.ComicRect
import io.github.caocaochan.hanstat.readerbridge.ComicSheet
import io.github.caocaochan.hanstat.readerbridge.ComicSize
import io.github.caocaochan.hanstat.readerbridge.ComicStrip
import io.github.caocaochan.hanstat.readerbridge.ComicText
import io.github.caocaochan.hanstat.readerbridge.ComicView
import io.github.caocaochan.hanstat.readerbridge.HighlightSpan
import io.github.caocaochan.hanstat.readerbridge.OpenComic
import io.github.caocaochan.hanstat.readerbridge.comicFrameAt
import io.github.caocaochan.hanstat.readerbridge.comicGroups
import io.github.caocaochan.hanstat.readerbridge.comicLanguage
import io.github.caocaochan.hanstat.readerbridge.comicSheet
import io.github.caocaochan.hanstat.readerbridge.comicViewFitted
import io.github.caocaochan.hanstat.readerbridge.comicViewMoved
import io.github.caocaochan.hanstat.readerbridge.comicViewOn
import io.github.caocaochan.hanstat.readerbridge.comicViewTowards
import io.github.caocaochan.hanstat.readerbridge.comicViewZoomed
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Pages kept ready after and before those on the screen. */
private val AHEAD = if (BuildConfig.EREADER_BUILD) 1 else 2
private const val BEHIND = 1
private val PICTURE_BYTES = (if (BuildConfig.EREADER_BUILD) 64L else 128L) shl 20

/** Rows of a decoded picture in one bitmap of a long page. */
private const val TILE = 1024
private const val TURN_MS = 160

/** The way to a panel and back. */
internal const val FLIGHT_MS = 200

/** A panel that would not grow by this much is not worth the way. */
internal const val GROWN = 1.1f

/** No text is read during a turn or a scroll, nor right after. */
private const val QUIET_MS = 300L

/** How every comic is shown, unless the comic has its own. */
internal data class ComicReaderSettings(
    val fit: String = "page",
    val stripZoom: Float = 1f,
    val words: Boolean = true,
    val language: String? = null,
    /** E-Ink only, -5 to 5. */
    val contrast: Int = 0,
)

internal class ComicReaderSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("comic_reader", Context.MODE_PRIVATE)

    fun load() = ComicReaderSettings(
        fit = prefs.getString("fit", null) ?: "page",
        stripZoom = prefs.getFloat("strip_zoom", 1f).coerceIn(0.25f, 4f),
        words = prefs.getBoolean("words", true),
        language = prefs.getString("language", null),
        contrast = prefs.getInt("contrast", 0).coerceIn(-5, 5),
    )

    fun save(s: ComicReaderSettings) = prefs.edit {
        putString("fit", s.fit)
        putFloat("strip_zoom", s.stripZoom)
        putBoolean("words", s.words)
        putString("language", s.language)
        putInt("contrast", s.contrast)
    }
}

/** A page and where it is on the screen. */
internal class PlacedPage(val page: Int, val x0: Float, val y0: Float, val x1: Float, val y1: Float) {
    fun contains(at: Offset) = at.x in x0..x1 && at.y in y0..y1
}

/** A page's picture as it is drawn: one bitmap, or many for a long page. */
@Stable
internal class ComicPicture(val width: Int, val height: Int, val sample: Int, val rows: Int) {
    /** By number from the top, each [rows] picture rows high but the last. */
    val tiles = mutableStateMapOf<Int, Bitmap>()
    val count: Int get() = (height + rows - 1) / rows
}

/** Marked words of a page, in picture pixels. */
internal class ComicMark(val mark: VocabularyMark, val vertical: Boolean, val rects: List<ComicRect>)

internal class ComicWords(val text: ComicText, val bubbles: List<ComicBubble>, val marks: List<ComicMark> = emptyList())

/** Finds the words to mark in a comic, as the book reader's settings say. */
internal class ComicHighlighter(private val model: OfflineLibraryModel, context: Context) {
    private val prefs = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    private suspend fun spans(text: String, language: BookLanguage): List<HighlightSpan> {
        val mode = loadVocabHighlightMode(prefs).takeIf { it != VocabularyHighlightMode.Off } ?: VocabularyHighlightMode.Unknown
        val shown = loadVocabAnkiMarks(prefs)
        return model.highlightComic(text, language, mode).filter {
            mode != VocabularyHighlightMode.Anki || VocabularyMark.entries.getOrNull(it.status.toInt()) in shown
        }
    }

    suspend fun marks(found: ComicWords, language: BookLanguage): List<ComicMark> = try {
        found.bubbles.flatMapIndexed { i, bubble ->
            spans(bubble.text, language).mapNotNull { span ->
                val mark = VocabularyMark.entries.getOrNull(span.status.toInt()) ?: return@mapNotNull null
                ComicMark(mark, bubble.vertical, found.text.rects(i.toUInt(), span.start, span.end))
            }
        }
    } catch (e: CancellationException) {
        throw e
    } catch (_: Exception) {
        emptyList()
    }
}

/** A picture to have ready, [width] pixels wide on the screen; [from] to [to] is the part shown. */
private class Want(val page: Int, val width: Int, val from: Float, val to: Float, val shown: Boolean)

/** Decodes pages off the main thread, the most urgent first (docs/comics-plan.md §5.2). */
private class ComicPictures(
    private val book: OpenComic,
    private val scope: CoroutineScope,
    private val onSize: (Int, ComicSize) -> Unit,
    private val onPicture: (Int, ComicPicture?) -> Unit,
    private val onBroken: (Int, String) -> Unit,
) {
    private class Held(val picture: ComicPicture, val whole: Boolean) {
        var regions: BitmapRegionDecoder? = null
        val sizes = HashMap<Int, Int>()
        val bytes: Long get() = sizes.values.sumOf { it.toLong() }
    }

    private sealed interface Task {
        val page: Int
        class Open(override val page: Int, val width: Int) : Task
        class Tile(override val page: Int, val held: Held, val tile: Int) : Task
    }

    private val threads = Dispatchers.Default.limitedParallelism(2)
    private val held = HashMap<Int, Held>()
    private val broken = HashSet<Int>()
    private val busy = HashSet<Int>()
    private var wants = emptyList<Want>()

    fun want(next: List<Want>) {
        synchronized(held) {
            wants = next
            val pages = next.mapTo(HashSet()) { it.page }
            for (page in held.keys.filter { it !in pages && it !in busy }) drop(page)
            for (want in next) {
                // Only the tiles near the screen.
                val h = held[want.page]?.takeIf { it.picture.count > 1 } ?: continue
                val near = tiles(h.picture, want, around = 2)
                for (tile in h.sizes.keys.filter { it !in near }) {
                    h.sizes.remove(tile)
                    scope.launch { h.picture.tiles.remove(tile) }
                }
            }
        }
        repeat(2) { scope.launch(threads) { work() } }
    }

    private fun drop(page: Int) {
        val gone = held.remove(page) ?: return
        gone.regions?.recycle()
        scope.launch { onPicture(page, null) }
    }

    private fun tiles(p: ComicPicture, want: Want, around: Int): IntRange {
        val at = { part: Float -> (part * p.height / p.rows).toInt() }
        return max(0, at(want.from) - around)..min(p.count - 1, at(want.to) + around)
    }

    private fun next(): Task? = synchronized(held) {
        for (want in wants) {
            if (want.page in busy || want.page in broken) continue
            if (!want.shown && held.values.sumOf { it.bytes } > PICTURE_BYTES) return null
            val h = held[want.page]
            if (h == null || !h.whole && h.picture.width / h.picture.sample < want.width) {
                busy += want.page
                return Task.Open(want.page, want.width)
            }
            val tile = tiles(h.picture, want, around = if (want.shown) 1 else 0).firstOrNull { it !in h.sizes }
            if (tile != null) {
                busy += want.page
                return Task.Tile(want.page, h, tile)
            }
        }
        null
    }

    private fun work() {
        while (true) {
            val task = next() ?: return
            try {
                when (task) {
                    is Task.Open -> open(task.page, task.width)
                    is Task.Tile -> tile(task)
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                fail(task.page, bookError(e))
            } catch (_: OutOfMemoryError) {
                fail(task.page, "This picture is too large.")
            } finally {
                synchronized(held) { busy -= task.page }
            }
        }
    }

    private fun fail(page: Int, why: String) {
        synchronized(held) { broken += page }
        scope.launch { onBroken(page, why) }
    }

    private fun put(page: Int, picture: ComicPicture, whole: Boolean, tiles: List<Bitmap>, regions: BitmapRegionDecoder?) {
        val next = Held(picture, whole)
        next.regions = regions
        tiles.forEachIndexed { i, tile -> next.sizes[i] = tile.allocationByteCount }
        synchronized(held) {
            held.put(page, next)?.regions?.recycle()
        }
        scope.launch {
            tiles.forEachIndexed { i, tile -> picture.tiles[i] = tile }
            onPicture(page, picture)
        }
    }

    private fun options(sample: Int, software: Boolean) = BitmapFactory.Options().apply {
        inSampleSize = sample
        inPreferredConfig = if (software) Bitmap.Config.ARGB_8888 else Bitmap.Config.HARDWARE
    }

    private fun Bitmap.onCard(): Bitmap = copy(Bitmap.Config.HARDWARE, false)?.also { recycle() } ?: this

    private fun open(page: Int, width: Int) {
        val bytes = book.page(page.toUInt())
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val (w, h) = bounds.outWidth to bounds.outHeight
        if (w <= 0 || h <= 0) return ours(page, width)
        scope.launch { onSize(page, ComicSize(w.toUInt(), h.toUInt())) }
        var sample = 1
        while (w / (sample * 2) >= width) sample *= 2
        // A page larger than any screen needs it: less sharp when zoomed in far.
        while ((w / sample).toLong() * min(h / sample, 4096) * 4 > PICTURE_BYTES / 2) sample *= 2
        val whole = sample == 1 || w / sample < width
        if (h / sample > 4096) {
            val regions = runCatching {
                if (Build.VERSION.SDK_INT >= 31) BitmapRegionDecoder.newInstance(bytes, 0, bytes.size)
                else @Suppress("DEPRECATION") BitmapRegionDecoder.newInstance(bytes, 0, bytes.size, false)
            }.getOrNull()
            if (regions != null) return put(page, ComicPicture(w, h, sample, TILE * sample), whole, emptyList(), regions)
            val software = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options(sample, true)) ?: return ours(page, width)
            return cut(page, w, h, sample, whole, software)
        }
        // Far more pixels than the screen shows would shimmer and cost memory.
        val spare = w.toFloat() / sample / width > 1.25f
        val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options(sample, spare)) ?: return ours(page, width)
        if (!spare) return put(page, ComicPicture(w, h, sample, h), whole, listOf(decoded), null)
        val small = decoded.scale(width, max(1, (h.toLong() * width / w).toInt()))
        if (small !== decoded) decoded.recycle()
        val picture = ComicPicture(width, h * width / w, 1, max(1, h * width / w))
        put(page, picture, false, listOf(small.onCard()), null)
    }

    /** A format this Android cannot read. */
    private fun ours(page: Int, width: Int) {
        val pixels = book.pixels(page.toUInt())
        val (w, h) = pixels.width.toInt() to pixels.height.toInt()
        scope.launch { onSize(page, ComicSize(pixels.width, pixels.height)) }
        var bitmap = createBitmap(w, h)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels.rgba))
        val whole = w <= width * 1.25f
        if (!whole) {
            val small = bitmap.scale(width, max(1, (h.toLong() * width / w).toInt()))
            bitmap.recycle()
            bitmap = small
        }
        cut(page, bitmap.width, bitmap.height, 1, whole, bitmap)
    }

    private fun cut(page: Int, w: Int, h: Int, sample: Int, whole: Boolean, software: Bitmap) {
        if (software.height <= 4096) {
            return put(page, ComicPicture(w, h, sample, h), whole, listOf(software.onCard()), null)
        }
        val tiles = (0 until software.height step TILE).map { top ->
            Bitmap.createBitmap(software, 0, top, software.width, min(TILE, software.height - top)).onCard()
        }
        software.recycle()
        put(page, ComicPicture(w, h, sample, TILE * sample), whole, tiles, null)
    }

    private fun tile(task: Task.Tile) {
        val picture = task.held.picture
        val regions = task.held.regions ?: return fail(task.page, "This picture is damaged.")
        val top = task.tile * picture.rows
        val part = Rect(0, top, picture.width, min(picture.height, top + picture.rows))
        val bitmap = regions.decodeRegion(part, options(picture.sample, false)) ?: return fail(task.page, "This picture is damaged.")
        synchronized(held) { task.held.sizes[task.tile] = bitmap.allocationByteCount }
        scope.launch { picture.tiles[task.tile] = bitmap }
    }

    fun close() = synchronized(held) {
        wants = emptyList()
        for (h in held.values) {
            quietly { h.regions?.recycle() }
        }
        held.clear()
    }
}

/**
 * A comic being read: its pages, where they are, their text and what is prepared next. Used on the
 * main thread. Where pages are is worked out by `hanstat_comics::pages`, as on the desktop.
 */
@Stable
internal class ComicReading(
    comic: ComicEntry,
    /** The volume after this one. */
    val next: ComicEntry?,
    private val book: OpenComic,
    private val store: ComicStore,
    private val ocr: ComicOcrStore,
    private val settingsStore: ComicReaderSettingsStore,
    private val context: Context,
    /** Outlives the reader, to save the place. */
    private val saving: CoroutineScope,
    private val density: Float,
    private val highlight: ComicHighlighter,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    var settings by mutableStateOf(settingsStore.load())
        private set
    var comic by mutableStateOf(comic)
        private set
    var language by mutableStateOf(BookLanguage.fromTag(comic.language ?: settings.language))
        private set

    /** [language] is only what the last comic was in. */
    private var guessed = comic.language == null
    private var directionChosen = false

    /** The text came with the comic. Known a moment after the first page. */
    var hasGivenText by mutableStateOf(false)
        private set

    var sizes by mutableStateOf(book.sizes())
        private set
    private var groups by mutableStateOf(emptyList<ComicGroup>())
    private var strip by mutableStateOf(ComicStrip(emptyList()))
    private val sheets = HashMap<Int, ComicSheet>()
    private val fits = HashMap<Int, ComicView>()

    /** The screen in pixels. */
    var area by mutableStateOf(Size.Zero)
        private set
    var page by mutableIntStateOf(comic.page.toInt().coerceIn(0, max(0, sizes.size - 1)))
        private set

    /** How far down the strip the top of the screen is, in columns. */
    private var y by mutableDoubleStateOf(0.0)
    private var stripX by mutableFloatStateOf(0f)

    /** Where the pages are once they were moved or zoomed. */
    private var view by mutableStateOf<ComicView?>(null)

    /** Zoomed in on a panel, until the next tap, and what that comes back to. */
    private class Near(val stripZoom: Float, val view: ComicView?, val stripX: Float, val y: Double) {
        /** A strip was scrolled since: back out from where it is now. */
        var moved = false
    }

    private var near by mutableStateOf<Near?>(null)
    val nearPanel: Boolean get() = near != null
    private var flight: Job? = null

    /** The panels of pages, in picture pixels. */
    private val frames = HashMap<Int, List<ComicRect>>()
    private val framesAsked = Channel<Unit>(Channel.CONFLATED)

    /** The pages are this far from their place while they are turned. */
    val shift = Animatable(0f)
    private var back = false

    val pictures = mutableStateMapOf<Int, ComicPicture>()
    val words = mutableStateMapOf<Int, ComicWords>()
    val broken = mutableStateMapOf<Int, String>()
    var reading by mutableStateOf<Int?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    /** Why the place or a setting of this comic could not be saved. */
    var unsaved by mutableStateOf<String?>(null)
        private set

    /** Pages whose text must be read, without anything to read it. */
    private val untold = mutableStateMapOf<Int, Unit>()

    /** A bubble chosen in the list: page and number. */
    var selected by mutableStateOf<Pair<Int, Int>?>(null)

    private val decoder = ComicPictures(
        book, scope,
        onSize = ::learned,
        onPicture = { page, picture -> if (picture == null) pictures.remove(page) else pictures[page] = picture },
        onBroken = { page, why -> broken[page] = why },
    )
    private var quietUntil = 0L
    private var epoch = 0
    private val textAsked = Channel<Unit>(Channel.CONFLATED)
    private val textFailed = HashSet<Int>()
    private var saveJob: Job? = null
    private var measuring: Job? = null
    private var closed = false
    private var started = false
    private var settled: Job? = null

    val mode: ComicMode get() = ComicMode.of(comic.mode)
    val isStrip: Boolean get() = mode == ComicMode.Strip
    val rightToLeft: Boolean get() = comic.rightToLeft && !isStrip
    val count: Int get() = sizes.size

    init {
        arrange()
        y = strip.at(page.toUInt(), comic.offset)
    }

    /** On the main thread, once. */
    fun start() {
        started = true
        arrange()
        scope.launch { readTexts() }
        scope.launch { findPanels() }
    }

    /** Pages in pairs or in a strip again. The place on the screen stays. */
    private fun arrange() {
        val place = if (isStrip && y > 0.0) strip.place(y) else null
        groups = comicGroups(sizes, mode == ComicMode.Spread, comic.shift)
        strip = ComicStrip(sizes)
        place?.let { y = strip.at(it.page, it.offset) }
        sheets.clear()
        fits.clear()
        if (mode != ComicMode.Single && sizes.any { it.width == 0u } && started && measuring == null) {
            measuring = scope.launch { measure() }
        }
    }

    private suspend fun measure() {
        var first = 0
        while (first < sizes.size) {
            val found = withContext(Dispatchers.IO) { book.measure(first.toUInt(), sizes, 250u) }
            sizes = sizes.mapIndexed { i, old -> found.getOrNull(i - first)?.takeIf { old.width == 0u } ?: old }
            first += found.size
            arrange()
            moved(save = false)
        }
        withContext(Dispatchers.IO) { book.keepSizes(sizes) }
    }

    private fun learned(page: Int, size: ComicSize) {
        if (sizes.getOrNull(page)?.width != 0u) return
        sizes = sizes.toMutableList().also { it[page] = size }
        arrange()
        moved(save = false)
    }

    fun resize(to: Size) {
        if (to == area || to.width <= 0f) return
        leavePanel()
        area = to
        fits.clear()
        view = null
        moved(save = false)
    }

    // ----- where pages are

    /** A strip's width in pixels. */
    val column: Float
        get() = min(max(area.height * 0.75f, 480 * density), area.width) * settings.stripZoom

    val group: Int get() = groups.indexOfLast { it.first.toInt() <= page }.coerceAtLeast(0)

    private fun pagesOf(group: Int): IntRange {
        val g = groups.getOrNull(group) ?: return IntRange.EMPTY
        return g.first.toInt() until (g.first + g.count).toInt()
    }

    private fun sheet(group: Int) = sheets.getOrPut(group) { comicSheet(sizes.slice(pagesOf(group)), rightToLeft) }

    private fun frame(group: Int): ComicFrame {
        val s = sheet(group)
        return ComicFrame(s.width, s.height, area.width, area.height)
    }

    private fun fitted(group: Int) = fits.getOrPut(group) { comicViewFitted(frame(group), settings.fit, rightToLeft) }

    private fun placesOf(group: Int, dx: Float): List<PlacedPage> {
        if (group !in groups.indices) return emptyList()
        val v = view?.takeIf { group == this.group } ?: fitted(group)
        val first = pagesOf(group).first
        return sheet(group).pages.mapIndexed { i, r ->
            PlacedPage(first + i, r.x0 * v.scale + v.x + dx, r.y0 * v.scale + v.y, r.x1 * v.scale + v.x + dx, r.y1 * v.scale + v.y)
        }
    }

    private val stripLeft: Float
        get() {
            val free = area.width - column
            return if (free >= 0f) free / 2f else stripX.coerceIn(free, 0f)
        }

    val shown: IntRange
        get() {
            if (!isStrip) return pagesOf(group)
            if (count == 0 || column <= 0f) return IntRange.EMPTY
            return strip.place(y).page.toInt()..strip.place(y + (area.height - 1) / column).page.toInt()
        }

    /** The pages to draw, with those that come or go. */
    fun places(): List<PlacedPage> {
        if (area.width <= 0f || count == 0) return emptyList()
        if (isStrip) {
            return shown.map { page ->
                val top = ((strip.top(page.toUInt()) - y) * column).toFloat()
                val end = ((strip.top(page.toUInt() + 1u) - y) * column).toFloat()
                PlacedPage(page, stripLeft, top, stripLeft + column, end)
            }
        }
        val away = shift.value
        val here = placesOf(group, away)
        return when {
            away > 0f -> placesOf(beside(right = false), away - area.width) + here
            away < 0f -> placesOf(beside(right = true), away + area.width) + here
            else -> here
        }
    }

    /** The group on a side of the screen. */
    private fun beside(right: Boolean) = group + if (right != rightToLeft) 1 else -1

    fun canTurn(right: Boolean) = !isStrip && beside(right) in groups.indices

    fun scaleOf(at: PlacedPage): Float = (at.x1 - at.x0) / max(1u, sizes[at.page].width).toInt()

    /** The bubble and character under a finger. */
    fun textAt(at: Offset): Triple<Int, Int, Int>? {
        if (shift.value != 0f || flight?.isActive == true) return null
        val place = places().firstOrNull { it.contains(at) } ?: return null
        val text = words[place.page]?.text ?: return null
        val scale = scaleOf(place)
        val spot = text.at((at.x - place.x0) / scale, (at.y - place.y0) / scale, 8 * density / scale) ?: return null
        return Triple(place.page, spot.bubble.toInt(), spot.offset.toInt())
    }

    // ----- panels

    private suspend fun findPanels() {
        for (asked in framesAsked) while (!closed) {
            val shown = shown
            val page = (shown + (shown.last + 1 until count).take(AHEAD)).firstOrNull { it !in frames } ?: break
            val wait = quietUntil - SystemClock.uptimeMillis()
            if (page !in shown && wait > 0) {
                delay(wait)
                continue
            }
            frames[page] = withContext(Dispatchers.Default) { runCatching { book.frames(page.toUInt()) }.getOrDefault(emptyList()) }
        }
    }

    /** What is on the screen, of the pages shown or of a strip whose column is 1 wide. */
    private fun now(): ComicView =
        if (isStrip) ComicView(column, stripLeft, (-y * column).toFloat()) else view ?: fitted(group)

    private fun wholeFrame(): ComicFrame =
        if (isStrip) ComicFrame(1f, strip.height().toFloat(), area.width, area.height) else frame(group)

    private fun put(to: ComicView) {
        if (isStrip) {
            settings = settings.copy(stripZoom = settings.stripZoom * to.scale / column)
            stripX = to.x
            y = limited(-to.y.toDouble() / to.scale)
        } else view = to
    }

    /** The panel a bubble is in, for a card. */
    fun cardPicture(page: Int, bubble: Int): CardPicture? {
        val text = words[page]?.bubbles?.getOrNull(bubble)?.rect ?: return null
        return CardPicture { withContext(Dispatchers.Default) { book.cardPicture(page.toUInt(), text) } }
    }

    /** Where the panel under a finger fills the screen; `null` when it is no larger there. */
    fun panelAt(at: Offset): ComicView? {
        if (shift.value != 0f || flight?.isActive == true) return null
        val place = places().firstOrNull { it.contains(at) } ?: return null
        val scale = scaleOf(place)
        val r = comicFrameAt(frames[place.page] ?: return null, (at.x - place.x0) / scale, (at.y - place.y0) / scale) ?: return null
        val from = now()
        val x = { v: Float -> (place.x0 + v * scale - from.x) / from.scale }
        val down = { v: Float -> (place.y0 + v * scale - from.y) / from.scale }
        val most = if (isStrip) column / settings.stripZoom * 4f else fitted(group).scale * 6f
        val to = comicViewOn(ComicRect(x(r.x0), down(r.y0), x(r.x1), down(r.y1)), wholeFrame(), most)
        return to.takeIf { it.scale >= from.scale * GROWN }
    }

    /** Goes to a panel, from [panelAt]. */
    suspend fun approach(to: ComicView, animate: Boolean) {
        val from = now()
        near = Near(settings.stripZoom, view, stripX, y)
        if (animate) {
            if (!isStrip) {
                // The sharper picture is made on the way.
                view = to
                moved(save = false)
                view = from
            }
            if (!fly(from, to)) return
        }
        put(to)
        moved()
    }

    /** Back to where the reader was before. */
    suspend fun withdraw(animate: Boolean) {
        val back = near ?: return
        flight?.cancel()
        val from = now()
        val scale = column / settings.stripZoom * back.stripZoom
        val to = when {
            !isStrip -> back.view ?: fitted(group)
            back.moved -> comicViewZoomed(from, wholeFrame(), area.width / 2, area.height / 2, scale)
            else -> comicViewMoved(ComicView(scale, back.stripX, (-back.y * scale).toFloat()), wholeFrame(), 0f, 0f)
        }
        if (animate && !fly(from, to)) return
        near = null
        put(to)
        if (isStrip) {
            settings = settings.copy(stripZoom = back.stripZoom)
            if (!back.moved) y = back.y
        } else view = back.view
        moved()
    }

    /** Whole pages again, however they were zoomed; a strip to its normal width. */
    suspend fun resetZoom(animate: Boolean) {
        val back = near
        if (back == null && !zoomed) return
        if (back != null && !back.moved && (if (isStrip) back.stripZoom <= 1.01f else back.view == null)) return withdraw(animate)
        flight?.cancel()
        val from = now()
        val to = if (!isStrip) fitted(group) else {
            comicViewZoomed(from, wholeFrame(), area.width / 2, area.height / 2, column / settings.stripZoom)
        }
        if (animate && !fly(from, to)) return
        near = null
        put(to)
        if (isStrip) settings = settings.copy(stripZoom = 1f) else view = null
        moved()
        keepSettings()
    }

    /** `false` when another tap or a turn came first. */
    private suspend fun fly(from: ComicView, to: ComicView): Boolean = coroutineScope {
        val way = launch {
            animate(0f, 1f, animationSpec = tween(FLIGHT_MS, easing = FastOutSlowInEasing)) { value, _ -> put(comicViewTowards(from, to, value)) }
        }
        flight = way
        way.join()
        !way.isCancelled
    }

    /** Forgets the panel, before the pages change in another way. */
    private fun leavePanel() {
        flight?.cancel()
        val back = near ?: return
        near = null
        settings = settings.copy(stripZoom = back.stripZoom)
        view = back.view
    }

    // ----- moving

    /** After every move other pages are needed, and the place is new. */
    private fun moved(save: Boolean = true, sharpen: Boolean = true) {
        if (closed || area.width <= 0f) return
        quietUntil = SystemClock.uptimeMillis() + QUIET_MS
        val shown = shown
        if (isStrip && !shown.isEmpty()) page = shown.first
        selected = selected?.takeIf { it.first in shown }
        val low = memoryIsLow()
        val later = (shown.last + 1 until count).take(if (low) 1 else AHEAD)
        val earlier = (0 until max(0, shown.first)).reversed().take(BEHIND)
        val places = (if (isStrip) places() else placesOf(group, 0f)).associateBy { it.page }
        decoder.want((shown + if (back) earlier + later else later + earlier).map { page ->
            val at = places[page]
            val width = at?.let { it.x1 - it.x0 } ?: widthOf(page)
            val height = at?.let { max(1f, it.y1 - it.y0) } ?: 1f
            // What comes next in a strip is seen from its near end.
            val from = if (at != null) (-at.y0 / height).coerceIn(0f, 1f) else if (page < shown.first) 1f else 0f
            val to = if (at != null) ((area.height - at.y0) / height).coerceIn(0f, 1f) else from
            // While fingers zoom, the picture that is there will do.
            Want(page, if (sharpen || page !in pictures) max(1, width.toInt()) else 1, from, to, at != null)
        })
        textAsked.trySend(Unit)
        framesAsked.trySend(Unit)
        if (save) {
            saveJob?.cancel()
            saveJob = scope.launch {
                delay(800)
                savePlace()
            }
        }
    }

    private fun widthOf(page: Int): Float {
        if (isStrip) return column
        val group = groups.indexOfLast { it.first.toInt() <= page }
        return placesOf(group, 0f).firstOrNull { it.page == page }?.let { it.x1 - it.x0 } ?: area.width
    }

    private var lastMemCheckMs = 0L
    private var cachedLowMemory = false

    private fun memoryIsLow(): Boolean {
        val now = SystemClock.uptimeMillis()
        if (now - lastMemCheckMs < 2_000L) return cachedLowMemory
        lastMemCheckMs = now
        val info = ActivityManager.MemoryInfo()
        context.getSystemService(ActivityManager::class.java)?.getMemoryInfo(info)
        cachedLowMemory = info.lowMemory
        return cachedLowMemory
    }

    /** Goes to a page at once. */
    fun jump(to: Int) {
        val target = to.coerceIn(0, max(0, count - 1))
        if (target == page && !isStrip) return
        leavePanel()
        back = target < page
        page = target
        view = null
        if (isStrip) y = limited(strip.top(target.toUInt()))
        moved()
    }

    /** `false` when there is no page on that side. */
    suspend fun turn(right: Boolean, animate: Boolean): Boolean {
        if (!canTurn(right)) return false
        leavePanel()
        val from = shift.value
        val to = beside(right)
        back = to < group
        page = pagesOf(to).first
        view = null
        // The new pages are where the finger or the last turn left them.
        shift.snapTo(from + if (right) area.width else -area.width)
        moved()
        settle(animate)
        return true
    }

    /** Brings the pages to their place. */
    suspend fun settle(animate: Boolean) {
        if (animate) shift.animateTo(0f, tween(TURN_MS, easing = FastOutSlowInEasing)) else shift.snapTo(0f)
    }

    private fun limited(y: Double) = y.coerceIn(0.0, max(0.0, strip.height() - area.height / max(1f, column)))

    /** Moves pages with a finger. Returns what they could not follow. */
    fun drag(by: Offset): Offset {
        if (isStrip) {
            val before = y
            val left = stripLeft
            y = limited(y - by.y / column)
            stripX = (left + by.x).coerceIn(min(0f, area.width - column), 0f)
            back = y < before
            if (y != before) near?.moved = true
            moved()
            return Offset(by.x - (stripLeft - left), by.y - ((before - y) * column).toFloat())
        }
        val old = view ?: fitted(group)
        val new = comicViewMoved(old, frame(group), by.x, by.y)
        if (new != old) {
            view = new
            moved(save = false)
        }
        return Offset(by.x - (new.x - old.x), by.y - (new.y - old.y))
    }

    /** One screen on in a strip, with a little of the last one left. */
    fun page(back: Boolean): Boolean {
        val before = y
        drag(Offset(0f, area.height * if (back) 0.85f else -0.85f))
        return y != before
    }

    val zoomed: Boolean
        get() = if (isStrip) settings.stripZoom > 1.01f else view?.let { it.scale > fitted(group).scale * 1.01f } == true

    fun zoom(by: Float, at: Offset) {
        if (isStrip) {
            val old = column
            val left = stripLeft
            near?.moved = true
            settings = settings.copy(stripZoom = (settings.stripZoom * by).coerceIn(if (area.width > 600 * density) 0.5f else 1f, 4f))
            val grown = column / old
            y = limited(y + at.y / old - at.y / column)
            stripX = (at.x - (at.x - left) * grown).coerceIn(min(0f, area.width - column), 0f)
        } else {
            val old = view ?: fitted(group)
            val least = fitted(group).scale
            view = comicViewZoomed(old, frame(group), at.x, at.y, (old.scale * by).coerceIn(least, max(least * 6f, 3f)))
        }
        moved(save = false, sharpen = false)
        settled?.cancel()
        settled = scope.launch {
            delay(150)
            moved(save = false)
        }
    }

    /** In to what was tapped, or back out. */
    fun toggleZoom(at: Offset) {
        if (!zoomed) return zoom(2.2f, at)
        if (isStrip) zoom(1f / settings.stripZoom, at) else {
            view = null
            moved(save = false)
        }
        keepSettings()
    }

    fun keepSettings() = settingsStore.save(settings.copy(stripZoom = near?.stripZoom ?: settings.stripZoom))

    fun set(change: ComicReaderSettings) {
        val zoom = near?.stripZoom ?: change.stripZoom
        leavePanel()
        settings = change.copy(stripZoom = zoom)
        fits.clear()
        keepSettings()
        view = null
        moved(save = false)
    }

    /** Direction, mode and pairs belong to the comic. */
    fun change(to: ComicEntry) {
        val turned = to.rightToLeft != comic.rightToLeft
        val here = page
        leavePanel()
        comic = to
        view = null
        arrange()
        page = here
        if (isStrip) y = limited(strip.top(here.toUInt()))
        save { store.setReading(to) }
        if (turned) readAgain() else moved()
    }

    fun turnPages(rightToLeft: Boolean) {
        directionChosen = true
        change(comic.copy(rightToLeft = rightToLeft))
    }

    fun readIn(to: BookLanguage) {
        set(settings.copy(language = to.tag))
        isIn(to)
    }

    /**
     * The comic's language, from the user or its first text. One that turns out to be Japanese goes
     * from right to left, unless the user chose. `true` when pages are read again.
     */
    private fun isIn(found: BookLanguage): Boolean {
        guessed = false
        val turns = found == BookLanguage.Japanese && comic.language == null && !comic.rightToLeft && !directionChosen
        val again = found.dictCode != language.dictCode
        val marks = found != language
        language = found
        if (turns) {
            change(comic.copy(language = found.tag, rightToLeft = true))
            return true
        }
        comic = comic.copy(language = found.tag)
        val kept = comic
        save { store.setReading(kept) }
        if (again) readAgain() else if (marks) scope.launch { markAll() }
        return again
    }

    // ----- text

    private fun readAgain() {
        epoch++
        words.clear()
        untold.clear()
        textFailed.clear()
        problem = null
        selected = null
        moved(save = false)
    }

    /** The engine was downloaded. */
    fun engineReady() {
        untold.clear()
        textFailed.clear()
        problem = null
        textAsked.trySend(Unit)
    }

    /** The reader for every language, as Settings downloads it. */
    val downloadSize: String by lazy { "${ocr.downloadBytes().coerceAtLeast(1) / 1_000_000 + 1} MB" }

    /** Something has to be downloaded before words here can be looked up. */
    val needsEngine: Boolean get() = shown.any { it in untold }

    /** The visible pages, then two more and the last one, unless the phone should rest. */
    private fun textOrder(): List<Int> {
        val shown = shown.toList()
        if (shown.isEmpty() || BuildConfig.EREADER_BUILD) return shown
        val power = context.getSystemService(PowerManager::class.java)
        val rest = power != null && (power.isPowerSaveMode || power.currentThermalStatus >= PowerManager.THERMAL_STATUS_MODERATE)
        return if (rest) shown else shown + (shown.last() + 1 until count).take(2) + (0 until shown.first()).reversed().take(1)
    }

    private suspend fun readTexts() {
        hasGivenText = withContext(Dispatchers.IO) { book.hasGivenText() }
        if (closed) return
        if (hasGivenText && guessed) isIn(BookLanguage.Japanese)
        for (asked in textAsked) while (!closed) {
            val wait = quietUntil - SystemClock.uptimeMillis()
            if (wait > 0) {
                delay(wait)
                continue
            }
            val page = textOrder().firstOrNull { it !in words && it !in untold && it !in textFailed } ?: break
            val (at, lang, rtl) = Triple(epoch, language, comic.rightToLeft)
            reading = page
            val result = withContext(Dispatchers.Default) {
                runCatching { book.text(page.toUInt(), lang.dictCode, rtl, ocr.engine(lang.dictCode)) }
                    .mapCatching { text -> text?.let { ComicWords(it, it.bubbles()) } }
            }
            reading = null
            if (closed) return
            if (at != epoch) continue
            val why = result.exceptionOrNull()
            val found = result.getOrNull()
            if (why != null) {
                Log.w("YeduComics", "Text of page $page", why)
                textFailed += page
                if (page in shown) problem = bookError(why as? Exception ?: Exception(why))
            } else if (found == null) {
                untold[page] = Unit
            } else {
                problem = null
                words[page] = found
                if (!guessed || !guess()) mark(page)
            }
        }
    }

    /** Takes the language from the first text. `true` when pages are read again in it. */
    private fun guess(): Boolean {
        val tag = comicLanguage(words.values.flatMap { w -> w.bubbles.map { it.text } }) ?: return false
        return isIn(BookLanguage.fromTag(tag))
    }

    private suspend fun mark(page: Int) {
        val found = words[page] ?: return
        val marks = if (settings.words) highlight.marks(found, language) else emptyList()
        if (words[page] === found) words[page] = ComicWords(found.text, found.bubbles, marks)
    }

    /** Known words changed, or marks were turned on or off. */
    suspend fun markAll() {
        for (page in words.keys.sortedBy { if (it in shown) 0 else 1 }) mark(page)
    }

    /** Keeps the user's text for a bubble; `null` goes back to what was read. */
    fun correct(page: Int, bubble: ComicBubble, text: String?) {
        scope.launch {
            val result = withContext(Dispatchers.IO) { runCatching { book.correct(page.toUInt(), bubble.key, text) } }
            result.onFailure { problem = bookError(it as? Exception ?: Exception(it)) }
            // From the cache, so at once.
            val lang = language
            val fresh = withContext(Dispatchers.Default) {
                runCatching { book.text(page.toUInt(), lang.dictCode, comic.rightToLeft, null)?.let { ComicWords(it, it.bubbles()) } }
            }.getOrNull() ?: return@launch
            if (lang != language) return@launch
            words[page] = fresh
            mark(page)
        }
    }

    // ----- the place

    /** The page and how far down it the screen begins. */
    fun place(): Pair<Int, Float> {
        if (count == 0) return 0 to 0f
        if (isStrip) return strip.place(y).let { it.page.toInt() to it.offset }
        // A pair with the last page is the end.
        return (if (count - 1 in shown) count - 1 else page) to 0f
    }

    val atEnd: Boolean
        get() = if (isStrip) y >= limited(Double.MAX_VALUE) - 0.01 else group == groups.lastIndex

    fun savePlace() {
        if (area.width <= 0f || count == 0) return
        val (page, offset) = place()
        val end = atEnd
        val id = comic.id
        save { store.setPlace(id, page, offset, end) }
    }

    /** Goes on when the comic is closed. */
    private fun save(work: () -> Unit) {
        saving.launch(Dispatchers.IO) {
            try {
                work()
                unsaved = null
            } catch (failure: Exception) {
                Log.w("YeduComics", "Not saved", failure)
                unsaved = bookError(failure)
            }
        }
    }

    fun close() {
        if (closed) return
        savePlace()
        closed = true
        scope.cancel()
        decoder.close()
        saving.launch(Dispatchers.IO) {
            ocr.unload()
            book.close()
        }
    }
}

internal enum class ComicMode(val tag: String, val label: String) {
    Single("single", "One page"), Spread("spread", "Two pages"), Strip("strip", "Long strip");

    companion object {
        fun of(tag: String) = entries.firstOrNull { it.tag == tag } ?: Single
    }
}
