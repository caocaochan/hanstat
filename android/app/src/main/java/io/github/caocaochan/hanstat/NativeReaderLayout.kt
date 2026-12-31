package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import io.github.caocaochan.hanstat.readerbridge.TextAlign
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import java.util.Locale
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ForkJoinPool
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReferenceArray
import kotlin.math.ceil
import kotlin.math.min

internal class PlacedRubyRun(
    val baseEnd: Int,
    val generated: Boolean,
    val chars: Array<String>,
    val positions: FloatArray,
    /** Null for horizontal; for vertical: 0 = upright, 1 = OpenType 'vert', 2 = rotate 90° CW. */
    val modes: ByteArray?,
    /** True for Pinyin / Latin readings (drawn in proportional Latin typeface with Locale.US). */
    val pinyin: Boolean = false,
)

internal class PlacedRubyLine(
    val fontSize: Float,
    val typeface: Typeface,
    val language: BookLanguage,
    val vertical: Boolean,
    val runs: Array<PlacedRubyRun>,
)

internal class VerticalGlyphPlan(
    val typeface: Typeface,
    val language: BookLanguage,
    val font: ReaderFont,
    val count: Int,
    val starts: IntArray,
    val ends: IntArray,
    val midYs: FloatArray,
    /**
     * Low nibble: 0 = upright, 1 = OpenType 'vert', 2 = rotate 90° CW, 3 = altForm, 4 = tate-chu-yoko.
     * Bit 0x10: takesEmphasis (precomputed via NativeTypeset.takesEmphasis).
     */
    val modes: ByteArray,
    val altTexts: Array<String?>?,
    val tcySizes: FloatArray?,
    val runIndices: IntArray?,
) {
    companion object {
        const val MODE_MASK = 0x0F
        const val MODE_UPRIGHT = 0
        const val MODE_VERT = 1
        const val MODE_ROTATE_90 = 2
        const val MODE_ALT_FORM = 3
        const val MODE_TCY = 4
        const val MODE_CORNER_TR = 5
        const val MODE_INK_CENTER = 6
        const val FLAG_TAKES_EMPHASIS = 0x10
    }
}

internal data class NativeRubyRun(
    val baseStart: Int,
    val baseEnd: Int,
    val reading: String,
    val generated: Boolean = false,
)

private data class ParagraphRuby(
    val start: Int,
    val end: Int,
    val reading: String,
    val generated: Boolean,
)

/** Part of a line set in its own look (the book's inline CSS); [start]/[end] index the line's text. */
internal data class NativeStyleRun(
    val start: Int,
    val end: Int,
    val fontSize: Float,
    val bold: Boolean,
    val italic: Boolean,
    val alpha: Float,
    val letterSpacing: Float,
    val colorArgb: Int? = null,
    val backgroundArgb: Int? = null,
    val underline: Boolean = false,
    val underlineWavy: Boolean = false,
    val overline: Boolean = false,
    val strike: Boolean = false,
    val emphasis: String = "",
    val emphasisColorArgb: Int? = null,
    /** 0 = language default (under for Chinese, over for JA/KO), 1 = explicit under, -1 = explicit over. */
    val emphasisUnder: Int = 0,
    val emphasisLeft: Boolean = false,
    val valign: Int = 0,
    val family: Int = 0,
    val combine: Boolean = false,
    val smallCaps: Boolean = false,
    val syntheticSmallCaps: Boolean = false,
)

internal data class NativeTextLine(
    val text: String,
    val utf16Start: Int,
    val utf16End: Int,
    val x: Float,
    val y: Float,
    val baseline: Float,
    val width: Float,
    val height: Float,
    val fontSize: Float,
    val bold: Boolean,
    val muted: Boolean,
    val vertical: Boolean,
    val ruby: List<NativeRubyRun>,
    /** Cumulative advances from line start (size = text.length + 1) along reading axis. */
    val charOffsets: FloatArray,
    /**
     * Squeezed punctuation (CLREQ 6.3.2.2): the line is drawn in pieces starting at these indices,
     * piece k at `x + charOffsets[start] - squeezeShift[k]`. Null: drawn whole.
     */
    val squeezeStarts: IntArray? = null,
    val squeezeShift: FloatArray? = null,
    /** Uniform justification gap in px per piece for batched CJK/Hangul `drawText`, or null. */
    val pieceGaps: FloatArray? = null,
    val italic: Boolean = false,
    /** The book's CSS opacity for this line's text. */
    val alpha: Float = 1f,
    /** CSS letter-spacing, a multiple of [fontSize] (Paint.letterSpacing). */
    val letterSpacing: Float = 0f,
    /** Inline runs in other looks, covering the whole line in order; null: one look. */
    val runs: List<NativeStyleRun>? = null,
    val colorArgb: Int? = null,
    val underline: Boolean = false,
    val underlineWavy: Boolean = false,
    val overline: Boolean = false,
    val strike: Boolean = false,
    val emphasis: String = "",
    val emphasisColorArgb: Int? = null,
    val emphasisUnder: Int = 0,
    val emphasisLeft: Boolean = false,
    val valign: Int = 0,
    val family: Int = 0,
    /**
     * Vertical-mode per-UTF-16-unit glyph center offset from cell top (`naturalCell * 0.5f - sqT`)
     * when vertical punctuation squeeze, CJK–Latin spacing, or justification adjusted the column.
     * Null when every glyph sits centered in `[charOffsets[i], charOffsets[i + len]]`.
     */
    val verticalCenterOffsets: FloatArray? = null,
    /** Vertical mode: local UTF-16 units of Latin set sideways (turned a quarter clockwise). */
    val verticalSideways: BooleanArray? = null,
    /** Vertical mode: local `start, end` pairs set across in one upright cell (tate-chu-yoko). */
    val verticalAcross: IntArray? = null,
    /** Latin mode: composer inserted a visual trailing hyphen at line end (not in [text]). */
    val hyphenated: Boolean = false,
    /** CSS `font-variant: small-caps` / `font-variant-caps: small-caps`. */
    val smallCaps: Boolean = false,
    /** True when smallCaps is requested on a font lacking OpenType `smcp` (render lowercase as 0.78× uppercase). */
    val syntheticSmallCaps: Boolean = false,
) {
    @Volatile
    var cachedPlacedRuby: PlacedRubyLine? = null

    @Volatile
    var cachedVerticalPlan: VerticalGlyphPlan? = null

    /** Draws [text] (horizontal lines) at [x], [baseline], in pieces when punctuation/justification adjusted positions. */
    fun drawHorizontal(canvas: android.graphics.Canvas, paint: Paint) {
        drawHorizontalRange(canvas, paint, 0, text.length, baseline)
    }

    /**
     * Draws horizontal slice `[rangeStart, rangeEnd)` at [baselineY], respecting any punctuation
     * squeeze, CJK–Latin gap, or justification piece offsets within that slice.
     */
    fun drawHorizontalRange(
        canvas: android.graphics.Canvas,
        paint: Paint,
        rangeStart: Int,
        rangeEnd: Int,
        baselineY: Float = baseline,
    ) {
        if (rangeEnd <= rangeStart) return
        val starts = squeezeStarts
        val shifts = squeezeShift
        val gaps = pieceGaps
        if (starts == null || shifts == null) {
            canvas.drawText(text, rangeStart, rangeEnd, x + charOffsets[rangeStart], baselineY, paint)
            return
        }
        val baseLs = paint.letterSpacing
        var lsChanged = false
        for (k in starts.indices) {
            val ps = starts[k]
            val pe = if (k + 1 < starts.size) starts[k + 1] else text.length
            if (pe <= rangeStart) continue
            if (ps >= rangeEnd) break
            val s = maxOf(ps, rangeStart)
            val e = minOf(pe, rangeEnd)
            if (e > s) {
                val shift = if (s == ps) shifts[k] else 0f
                val gap = if (gaps != null && e - s > 1) gaps[k] else 0f
                if (gap != 0f) {
                    val textSize = paint.textSize
                    if (textSize > 0f) {
                        paint.letterSpacing = baseLs + gap / textSize
                        lsChanged = true
                    }
                } else if (lsChanged) {
                    paint.letterSpacing = baseLs
                    lsChanged = false
                }
                canvas.drawText(text, s, e, x + charOffsets[s] - shift, baselineY, paint)
            }
        }
        if (lsChanged) {
            paint.letterSpacing = baseLs
        }
    }
}

internal data class NativeDecoration(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
    val isRule: Boolean,
    /** A rule's line width in px; 0: the reader's hairline. */
    val thickness: Float = 0f,
    /** A rule the book fades (CSS opacity): drawn in the text colour at this alpha; NaN: border colour. */
    val inkAlpha: Float = Float.NaN,
)

/** A CSS block box (background fill, borders, border-radius) behind paragraph lines. */
internal data class NativeBlockBox(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
    val backgroundArgb: Int? = null,
    val borderColorArgb: Int? = null,
    val borderTop: Float = 0f,
    val borderRight: Float = 0f,
    val borderBottom: Float = 0f,
    val borderLeft: Float = 0f,
    val radius: Float = 0f,
    val boxId: Int = 0,
)

internal data class NativeDropCap(
    val text: String,
    val x: Float,
    val baseline: Float,
    val fontSize: Float,
    val bold: Boolean,
    val italic: Boolean,
    val family: Int,
    val colorArgb: Int?,
    val alpha: Float,
)

internal data class NativePageImage(
    val bitmap: Bitmap,
    val dest: RectF,
    val offset: Int,
    val filterInvert: Boolean = false,
)

internal data class NativePage(
    val lines: List<NativeTextLine>,
    val decorations: List<NativeDecoration>,
    val images: List<NativePageImage>,
    val startOffset: Int,
    val endOffset: Int,
    val boxes: List<NativeBlockBox> = emptyList(),
    val dropCaps: List<NativeDropCap> = emptyList(),
)

internal data class LaidOutChapter(
    val pages: List<NativePage>,
    val pagesPerView: Int,
    val pageWidth: Float,
    val pageHeight: Float,
    val columnGap: Float,
    val marginLeft: Float,
    val marginTop: Float,
    val vertical: Boolean,
    val continuous: Boolean = false,
    val contentHeight: Float = pageHeight,
) {
    fun scrollYForOffset(offset: Int, viewportHeight: Float, footerHeight: Float = 0f): Float {
        val page = pages.firstOrNull() ?: return 0f
        val maxY = (contentHeight + footerHeight - viewportHeight).coerceAtLeast(0f)
        if (offset <= 0 || page.lines.isEmpty()) return 0f
        if (offset == Int.MAX_VALUE) return maxY
        val lines = page.lines
        var low = 0
        var high = lines.lastIndex
        var best = 0
        while (low <= high) {
            val mid = (low + high) ushr 1
            val line = lines[mid]
            if (line.utf16Start <= offset) {
                best = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        return lines[best].y.coerceIn(0f, maxY)
    }

    fun topVisibleOffset(scrollY: Float): Int {
        val lines = pages.firstOrNull()?.lines ?: return 0
        if (lines.isEmpty()) return 0
        if (scrollY <= 0f) {
            return lines.firstOrNull { it.utf16End > it.utf16Start }?.utf16Start ?: 0
        }
        var low = 0
        var high = lines.lastIndex
        var ans = lines.lastIndex
        while (low <= high) {
            val mid = (low + high) ushr 1
            val line = lines[mid]
            if (line.y + line.height * 0.5f >= scrollY) {
                ans = mid
                high = mid - 1
            } else {
                low = mid + 1
            }
        }
        for (i in ans..lines.lastIndex) {
            if (lines[i].utf16End > lines[i].utf16Start) return lines[i].utf16Start
        }
        return lines.lastOrNull { it.utf16End > it.utf16Start }?.utf16Start ?: 0
    }

    fun bottomVisibleOffset(scrollY: Float, viewportHeight: Float): Int {
        val lines = pages.firstOrNull()?.lines ?: return 0
        if (lines.isEmpty()) return 0
        val limit = scrollY + viewportHeight
        var low = 0
        var high = lines.lastIndex
        var ans = -1
        while (low <= high) {
            val mid = (low + high) ushr 1
            if (lines[mid].y < limit) {
                ans = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        for (i in ans downTo 0) {
            if (lines[i].utf16End > lines[i].utf16Start) return lines[i].utf16End
        }
        return lines.firstOrNull { it.utf16End > it.utf16Start }?.utf16End ?: 0
    }

    fun firstVisibleLineIndex(scrollY: Float, padPx: Float = 64f): Int {
        val lines = pages.firstOrNull()?.lines ?: return -1
        if (lines.isEmpty()) return -1
        val minY = scrollY - padPx
        var low = 0
        var high = lines.lastIndex
        var first = lines.size
        while (low <= high) {
            val mid = (low + high) ushr 1
            if (lines[mid].y + lines[mid].height >= minY) {
                first = mid
                high = mid - 1
            } else {
                low = mid + 1
            }
        }
        return if (first >= lines.size) -1 else first
    }

    fun lastVisibleLineIndex(firstIndex: Int, scrollY: Float, viewportHeight: Float, padPx: Float = 64f): Int {
        val lines = pages.firstOrNull()?.lines ?: return -1
        if (firstIndex < 0 || firstIndex >= lines.size) return -1
        val maxY = scrollY + viewportHeight + padPx
        var low = firstIndex
        var high = lines.lastIndex
        var last = firstIndex - 1
        while (low <= high) {
            val mid = (low + high) ushr 1
            if (lines[mid].y <= maxY) {
                last = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        return last
    }

    fun visibleLineRange(scrollY: Float, viewportHeight: Float, padPx: Float = 64f): IntRange {
        val first = firstVisibleLineIndex(scrollY, padPx)
        if (first < 0) return IntRange.EMPTY
        val last = lastVisibleLineIndex(first, scrollY, viewportHeight, padPx)
        return if (last < first) IntRange.EMPTY else first..last
    }
    fun pageIndexForOffset(offset: Int): Int {
        if (pages.isEmpty()) return 0
        if (offset <= 0) return 0
        var low = 0
        var high = pages.lastIndex
        var result = 0
        while (low <= high) {
            val mid = (low + high) ushr 1
            if (pages[mid].startOffset <= offset) {
                result = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        return result
    }

    fun readerPageForOffset(offset: Int): ReaderPage {
        val pageIndex = pageIndexForOffset(offset)
        val first = pageIndex - (pageIndex % pagesPerView)
        val last = min(first + pagesPerView - 1, pages.lastIndex)
        val previous = pages.getOrNull(first - pagesPerView)?.startOffset
        val next = pages.getOrNull(last + 1)?.startOffset
        return ReaderPage(
            firstIndex = first,
            lastIndex = last,
            count = pages.size,
            start = pages[first].startOffset,
            previous = previous,
            next = next,
        )
    }

    fun textBetween(start: Int, end: Int): String {
        if (end <= start || pages.isEmpty()) return ""
        val sb = StringBuilder()
        var lastEnd = -1
        var pIdx = pageIndexForOffset(start)
        while (pIdx > 0 && pages[pIdx - 1].endOffset > start) pIdx--
        while (pIdx < pages.size) {
            val page = pages[pIdx++]
            if (page.endOffset <= start) continue
            if (page.startOffset >= end && page.lines.isEmpty()) break
            for (line in page.lines) {
                if (line.utf16End <= start) continue
                if (line.utf16Start >= end) return sb.toString()
                val from = (start - line.utf16Start).coerceIn(0, line.text.length)
                val to = (end - line.utf16Start).coerceIn(from, line.text.length)
                if (to > from) {
                    if (lastEnd >= 0 && line.utf16Start > lastEnd) sb.append("\n\n")
                    sb.append(line.text, from, to)
                    lastEnd = line.utf16Start + to
                }
            }
        }
        return sb.toString()
    }
}

internal object NativeReaderLayoutEngine {
    private data class CacheKey(
        val chapterRef: Int,
        val title: String,
        val paragraphCount: Int,
        val language: BookLanguage,
        val hasFullPageBitmap: Boolean,
        val widthPx: Int,
        val heightPx: Int,
        val fontSize: Float,
        val vertical: Boolean,
        val spread: Boolean,
        val continuousScroll: Boolean,
        val showRuby: Boolean,
        val font: ReaderFont,
        /** The chosen family + kai + weights for this script. */
        val fontFamily: String,
        val lineSpacing: Float,
        val paragraphSpacing: Float,
        val marginH: Int,
        val marginV: Int,
        val maxLineWidthDp: Int,
        val fontScale: Float,
        val squeezePunct: Boolean,
        val latinGap: Boolean,
        val koBreaks: KoreanLineBreaks,
        val koIndent: KoreanParagraphIndent,
        val furiganaMode: JapaneseFuriganaMode,
        val knownJaVersion: Int,
        val latinHyphenation: LatinHyphenationMode,
        val latinOpticalMargins: Boolean,
        val forceSpread: Boolean,
    )

    private val cache = LinkedHashMap<CacheKey, LaidOutChapter>(8, 0.75f, true)
    /** Layouts being made; whoever needs one of them waits for it. Guarded by [cache]. */
    private val making = HashMap<CacheKey, CompletableFuture<LaidOutChapter>>()

    /** The reader's typeface: the family chosen for the book's script, else the system's. */
    fun typefaceFor(font: ReaderFont, bold: Boolean, language: BookLanguage): Typeface =
        ReaderTypefaces.typeface(font, bold, language)

    private val italicCache = HashMap<Typeface, Typeface>()
    private val smcpSupportCache = java.util.concurrent.ConcurrentHashMap<Typeface, Boolean>()

    /** True when [typeface] ships native OpenType `smcp` small-cap glyphs (probes lowercase `'h'` height). */
    fun supportsSmallCaps(typeface: Typeface): Boolean = smcpSupportCache.getOrPut(typeface) {
        val probe = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            this.typeface = typeface
            textSize = 200f
        }
        val plain = android.graphics.Rect()
        val smcp = android.graphics.Rect()
        probe.getTextBounds("h", 0, 1, plain)
        probe.fontFeatureSettings = "'smcp' 1"
        probe.getTextBounds("h", 0, 1, smcp)
        plain.height() > 0 && smcp.height() > 0 && smcp.height() < plain.height() * 0.90f
    }

    /** 1:1 UTF-16 length-preserving CSS `text-transform` (`1` upper, `2` lower, `3` capitalize, `4` full-width). */
    private fun applyTextTransform1to1(text: String, mode: Int, start: Int = 0, end: Int = text.length): String {
        if (mode == 0 || end <= start) return text
        val sb = StringBuilder(text)
        var wordStart = true
        for (i in start until end) {
            val c = sb[i]
            val out = when (mode) {
                1 -> c.uppercaseChar()
                2 -> c.lowercaseChar()
                3 -> {
                    val isWord = c.isLetterOrDigit()
                    val r = if (isWord && wordStart) c.uppercaseChar() else c
                    wordStart = !isWord
                    r
                }
                4 -> when (c.code) {
                    0x20 -> '\u3000'
                    in 0x21..0x7E -> (c.code + 0xFEE0).toChar()
                    else -> c
                }
                else -> c
            }
            sb.setCharAt(i, out)
        }
        return sb.toString()
    }

    private fun effectiveLatinLangCode(bookLanguage: BookLanguage, elemLang: String?): Int {
        if (elemLang.isNullOrBlank()) return EastAsianTypography.latinLangCode(bookLanguage)
        val primary = elemLang.trim().lowercase(Locale.ROOT).substringBefore('-').substringBefore('_')
        return when (primary) {
            "en" -> 0
            "de" -> 1
            "fr" -> 2
            "es" -> 3
            "id" -> 4
            else -> -1
        }
    }

    /** As [typefaceFor]; italic is the font's own or slanted by the system when it has none. */
    fun typefaceFor(font: ReaderFont, bold: Boolean, italic: Boolean, language: BookLanguage, cssFamily: Int = 0): Typeface {
        val base = ReaderTypefaces.typefaceForCssFamily(cssFamily, font, bold, language)
        if (!italic) return base
        return synchronized(italicCache) {
            italicCache.getOrPut(base) { Typeface.create(base, base.weight.coerceIn(1, 1000), true) }
        }
    }

    private fun cacheKey(
        language: BookLanguage,
        chapter: ReaderChapter,
        fullPageBitmap: Bitmap?,
        widthPx: Int,
        heightPx: Int,
        fontScale: Float,
        layout: ReaderLayout,
        knownJaVersion: Int = 0,
    ) = CacheKey(
        chapterRef = System.identityHashCode(chapter),
        title = chapter.title,
        paragraphCount = chapter.paragraphs.size,
        language = language,
        hasFullPageBitmap = fullPageBitmap != null,
        widthPx = widthPx,
        heightPx = heightPx,
        fontSize = layout.fontSize,
        vertical = layout.vertical,
        spread = layout.spread,
        continuousScroll = layout.continuousScroll,
        showRuby = layout.showRuby,
        font = layout.font,
        fontFamily = ReaderTypefaces.key(layout.font, language),
        lineSpacing = layout.effectiveLineSpacing,
        paragraphSpacing = if (layout.bookDefaultParagraphSpacing) -1f else layout.effectiveParagraphSpacing,
        marginH = layout.effectiveMarginH,
        marginV = layout.effectiveMarginV,
        maxLineWidthDp = layout.effectiveMaxLineWidthDp,
        fontScale = fontScale,
        squeezePunct = layout.squeezePunct,
        latinGap = layout.latinGap,
        koBreaks = layout.koBreaks,
        koIndent = layout.koIndent,
        furiganaMode = if (language == BookLanguage.Japanese) layout.furiganaMode else JapaneseFuriganaMode.Off,
        knownJaVersion = if (language == BookLanguage.Japanese && layout.furiganaMode == JapaneseFuriganaMode.UnknownOnly) knownJaVersion else 0,
        latinHyphenation = if (language.isLatin) layout.latinHyphenation else LatinHyphenationMode.Auto,
        latinOpticalMargins = if (language.isLatin) layout.latinOpticalMargins else true,
        forceSpread = layout.forceSpread,
    )

    fun cachedLayout(
        language: BookLanguage,
        chapter: ReaderChapter,
        fullPageBitmap: Bitmap?,
        widthPx: Int,
        heightPx: Int,
        fontScale: Float,
        layout: ReaderLayout,
        knownJaVersion: Int = 0,
    ): LaidOutChapter? {
        val key = cacheKey(language, chapter, fullPageBitmap, widthPx, heightPx, fontScale, layout, knownJaVersion)
        return synchronized(cache) { cache[key] }
    }

    fun layout(
        language: BookLanguage,
        chapter: ReaderChapter,
        fullPageBitmap: Bitmap?,
        widthPx: Int,
        heightPx: Int,
        density: Float,
        fontScale: Float,
        layout: ReaderLayout,
        knownJapaneseWords: List<String> = emptyList(),
        knownJaVersion: Int = 0,
        vocabMatcher: VocabMatcher? = null,
    ): LaidOutChapter {
        val key = cacheKey(language, chapter, fullPageBitmap, widthPx, heightPx, fontScale, layout, knownJaVersion)
        val mine = CompletableFuture<LaidOutChapter>()
        val other = synchronized(cache) {
            cache[key]?.let { return it }
            making.putIfAbsent(key, mine)
        }
        if (other != null) runCatching { other.join() }.onSuccess { return it }
        try {
            val built = computeLayout(language, chapter, fullPageBitmap, widthPx, heightPx, density, fontScale, layout, knownJapaneseWords, vocabMatcher)
            StartSteps.mark("layout")
            val maxEntries = if (BuildConfig.EREADER_BUILD) 2 else 8
            synchronized(cache) {
                cache[key] = built
                while (cache.size > maxEntries) {
                    val oldest = cache.keys.firstOrNull() ?: break
                    cache.remove(oldest)
                }
            }
            mine.complete(built)
            return built
        } catch (failure: Throwable) {
            mine.completeExceptionally(failure)
            throw failure
        } finally {
            synchronized(cache) { making.remove(key, mine) }
        }
    }

    private fun resolveBookRuby(paragraph: String, bookRuby: List<ReaderRuby>): List<ParagraphRuby> {
        if (bookRuby.isEmpty()) return emptyList()
        val out = ArrayList<ParagraphRuby>(bookRuby.size)
        for (r in bookRuby) {
            val off = r.offset ?: paragraph.indexOf(r.base).takeIf { it >= 0 }
            if (off != null && off + r.base.length <= paragraph.length) {
                out.add(ParagraphRuby(off, off + r.base.length, r.reading, r.generated))
            }
        }
        return out
    }

    /**
     * Generates Japanese furigana for an entire chapter in a single FFI call (using [vocabMatcher]
     * directly when available), returning paragraph-indexed lists of generated [ParagraphRuby] spans.
     */
    private fun batchGenerateChapterFurigana(
        language: BookLanguage,
        chapter: ReaderChapter,
        layout: ReaderLayout,
        knownJapaneseWords: List<String>,
        vocabMatcher: VocabMatcher?,
    ): Map<Int, List<ParagraphRuby>> {
        if (!layout.showRuby || language != BookLanguage.Japanese || layout.furiganaMode == JapaneseFuriganaMode.Off) {
            return emptyMap()
        }
        if (chapter.paragraphs.isEmpty()) return emptyMap()
        val loaded = runCatching { io.github.caocaochan.hanstat.readerbridge.sudachiModelLoaded() }.getOrDefault(false)
        if (!loaded) return emptyMap()
        val bookRubyParas = ArrayList<UInt>()
        val bookRubyStarts = ArrayList<UInt>()
        val bookRubyEnds = ArrayList<UInt>()
        for ((pIdx, list) in chapter.rubyByParagraph) {
            val para = chapter.paragraphs.getOrNull(pIdx) ?: continue
            for (r in resolveBookRuby(para, list)) {
                bookRubyParas.add(pIdx.toUInt())
                bookRubyStarts.add(r.start.toUInt())
                bookRubyEnds.add(r.end.toUInt())
            }
        }
        val spans = runCatching {
            io.github.caocaochan.hanstat.readerbridge.japaneseGenerateFuriganaChapterUtf16(
                paragraphs = chapter.paragraphs,
                matcher = if (layout.furiganaMode == JapaneseFuriganaMode.UnknownOnly) vocabMatcher else null,
                knownWords = if (layout.furiganaMode == JapaneseFuriganaMode.UnknownOnly && vocabMatcher == null) knownJapaneseWords else emptyList(),
                mode = layout.furiganaMode.prefValue,
                bookRubyParas = bookRubyParas,
                bookRubyStarts = bookRubyStarts,
                bookRubyEnds = bookRubyEnds,
            )
        }.getOrDefault(emptyList())
        if (spans.isEmpty()) return emptyMap()
        val grouped = HashMap<Int, ArrayList<ParagraphRuby>>()
        for (sp in spans) {
            val pi = sp.paraIndex.toInt()
            val para = chapter.paragraphs.getOrNull(pi) ?: continue
            val s = sp.start.toInt()
            val e = sp.end.toInt()
            if (s in 0 until e && e <= para.length && sp.reading.isNotEmpty()) {
                grouped.getOrPut(pi) { ArrayList() }.add(ParagraphRuby(s, e, sp.reading, generated = true))
            }
        }
        return grouped
    }

    private fun mergeParagraphReadings(
        paragraph: String,
        bookRuby: List<ReaderRuby>,
        generatedRuby: List<ParagraphRuby>?,
        layout: ReaderLayout,
    ): List<ParagraphRuby> {
        if (!layout.showRuby) return emptyList()
        val bookRuns = resolveBookRuby(paragraph, bookRuby)
        if (generatedRuby.isNullOrEmpty()) return bookRuns
        if (bookRuns.isEmpty()) return generatedRuby
        val merged = ArrayList<ParagraphRuby>(bookRuns.size + generatedRuby.size)
        merged.addAll(bookRuns)
        merged.addAll(generatedRuby)
        merged.sortBy { it.start }
        return merged
    }

    private fun computeLayout(
        language: BookLanguage,
        chapter: ReaderChapter,
        fullPageBitmap: Bitmap?,
        widthPx: Int,
        heightPx: Int,
        density: Float,
        fontScale: Float,
        layout: ReaderLayout,
        knownJapaneseWords: List<String>,
        vocabMatcher: VocabMatcher? = null,
    ): LaidOutChapter {
        val marginH = layout.effectiveMarginH * density
        val marginV = layout.effectiveMarginV * density
        val bodyPx = (layout.fontSize.toInt() * fontScale * density).coerceAtLeast(12f)
        val availW = (widthPx - 2f * marginH).coerceAtLeast(1f)
        val availH = (heightPx - 2f * marginV).coerceAtLeast(1f)

        val illustrationOnly = fullPageBitmap != null && chapter.paragraphs.isEmpty()
        if (illustrationOnly) {
            val dest = fitCenterRect(fullPageBitmap.width, fullPageBitmap.height, availW, availH, 0f, 0f)
            val page = NativePage(
                lines = emptyList(),
                decorations = emptyList(),
                images = listOf(NativePageImage(fullPageBitmap, dest, 0)),
                startOffset = 0,
                endOffset = 0,
            )
            return LaidOutChapter(
                pages = listOf(page),
                pagesPerView = 1,
                pageWidth = availW,
                pageHeight = availH,
                columnGap = 0f,
                marginLeft = marginH,
                marginTop = marginV,
                vertical = layout.vertical,
                continuous = layout.continuousScroll && !layout.vertical,
                contentHeight = dest.bottom.coerceAtLeast(availH * 0.5f),
            )
        }

        val continuous = layout.continuousScroll && !layout.vertical
        val widthDp = widthPx / density
        val spreadMinDp = maxOf(720f, ceil(32f * layout.fontSize * fontScale) + 48f + 2f * layout.effectiveMarginH)
        val useSpread = layout.spread && !layout.vertical && !continuous && (layout.forceSpread || widthDp >= spreadMinDp)
        val pagesPerView = if (useSpread) 2 else 1
        val maxContentW = when {
            layout.effectiveMaxLineWidthDp > 0 && !useSpread -> layout.effectiveMaxLineWidthDp * density
            useSpread -> 86f * 16f * density
            else -> 46f * 16f * density
        }
        val contentW = min(availW, maxContentW)
        val marginLeft = ((widthPx - contentW) / 2f).coerceAtLeast(marginH)
        val columnGap = if (useSpread) (if (layout.forceSpread && widthDp < spreadMinDp) 24f else 48f) * density else 0f
        val pageWidth = ((contentW - columnGap) / pagesPerView).coerceAtLeast(1f)
        val pageHeight = availH

        val generatedRubyByPara = batchGenerateChapterFurigana(language, chapter, layout, knownJapaneseWords, vocabMatcher)
        return if (layout.vertical) {
            // Keep enough top margin in vertical mode so the floating top-right timer icon
            // never crowds the top character of the first column.
            val vertMarginTop = maxOf(marginV, 38f * density)
            val vertAvailH = (heightPx - vertMarginTop - marginV).coerceAtLeast(1f)
            layoutVertical(language, chapter, pageWidth, vertAvailH, marginLeft, vertMarginTop, bodyPx, layout, generatedRubyByPara)
        } else {
            layoutHorizontal(language, chapter, pagesPerView, pageWidth, pageHeight, columnGap, marginLeft, marginV, bodyPx, layout, continuous, generatedRubyByPara)
        }
    }

    /** Paints by look, for one thread. */
    private class LookPaints(private val make: (TextStyleLook) -> Paint) {
        private val made = HashMap<TextStyleLook, Paint>()

        fun of(look: TextStyleLook): Paint = made.getOrPut(look) { make(look) }
    }

    /** A paragraph broken into lines, before they get their places on pages. */
    private class ComposedParagraph(
        val displayText: String,
        val lines: List<EastAsianTypography.ComposedLine>,
        val ruby: Array<MutableList<NativeRubyRun>>,
        val pieces: List<StyledSpan>?,
        val lineHeight: Float,
        val hasBox: Boolean,
        val insetL: Float,
        val insetR: Float,
        val leftEdge: Float,
        val availLineW: Float,
        val indent: Float,
        val trailing: Float,
        val dropCapText: String? = null,
        val dropCapOffset: Int = 0,
        val dropCapLines: Int = 0,
        val dropCapFontSize: Float = 0f,
        val dropCapAdvance: Float = 0f,
    )

    /** Fewer characters are done before other threads have started. */
    private const val CHARS_FOR_THREADS = 1_500

    /**
     * Calls [compose] for every paragraph that is not blank: most of the time a layout takes goes
     * here. The result is null for blank ones. An e-reader uses up to three of its cores for a chapter
     * that is worth it, for 40 % less time. A phone's fast cores would lose as much: Android measures
     * text under one lock, which the slow cores then hold.
     */
    private fun composeParagraphs(
        chapter: ReaderChapter,
        paints: LookPaints,
        newPaints: () -> LookPaints,
        compose: (index: Int, paragraph: String, afterBody: Boolean, paints: LookPaints) -> ComposedParagraph,
    ): Array<ComposedParagraph?> {
        val texts = chapter.paragraphs
        val styles = chapter.source?.paragraphStyles.orEmpty()
        val rules = chapter.source?.rules.orEmpty()
        // Whether body text comes before a paragraph (Korean indents ask) needs the ones before it.
        val afterBody = BooleanArray(texts.size)
        var body = false
        var rule = 0
        chapter.forEachParagraph { index, start, paragraph ->
            while (rule < rules.size && rules[rule].offset <= start) {
                rule++
                body = false
            }
            val style = styles[index]
            if (!isBlankParagraph(paragraph, style)) {
                afterBody[index] = body
                if (style?.heading == true) body = false else if (style?.quote != true && style?.readerGap != false) body = true
            }
        }
        val out = AtomicReferenceArray<ComposedParagraph>(texts.size)
        val next = AtomicInteger()
        fun work(own: LookPaints) {
            while (true) {
                val index = next.getAndIncrement()
                val paragraph = texts.getOrNull(index) ?: return
                if (!isBlankParagraph(paragraph, styles[index])) out.set(index, compose(index, paragraph, afterBody[index], own))
            }
        }
        val threads = if (!BuildConfig.EREADER_BUILD || texts.sumOf { it.length } < CHARS_FOR_THREADS) 1
            else minOf(3, Runtime.getRuntime().availableProcessors() - 1, texts.size)
        // So that the others find the typeface made.
        paints.of(TextStyleLook.Plain)
        repeat(threads - 1) { ForkJoinPool.commonPool().execute { val _ = runCatching { work(newPaints()) } } }
        work(paints)
        // What another thread has begun and not finished may sit on a core that is asleep or far
        // slower: doing it again here takes less time than waiting, and gives the same lines.
        return Array(texts.size) { index ->
            out.get(index) ?: texts[index].takeUnless { isBlankParagraph(it, styles[index]) }
                ?.let { compose(index, it, afterBody[index], paints) }
        }
    }

    private fun layoutHorizontal(
        language: BookLanguage,
        chapter: ReaderChapter,
        pagesPerView: Int,
        pageWidth: Float,
        pageHeight: Float,
        columnGap: Float,
        marginLeft: Float,
        marginTop: Float,
        bodyPx: Float,
        layout: ReaderLayout,
        continuous: Boolean = false,
        generatedRubyByPara: Map<Int, List<ParagraphRuby>> = emptyMap(),
    ): LaidOutChapter {
        val locale = Locale.forLanguageTag(language.tag)
        // One Paint per look the book's CSS asks for (size, weight, slant, letter spacing).
        fun newPaints() = LookPaints { look ->
            val tf = typefaceFor(layout.font, look.bold, look.italic, language, look.family)
            val valignScale = if (look.valign != 0 && look.scale >= 0.9f) 0.72f else 1f
            Paint(Paint.ANTI_ALIAS_FLAG).apply {
                textSize = (bodyPx * look.scale * valignScale).coerceAtLeast(8f)
                typeface = tf
                textLocale = locale
                letterSpacing = look.letterSpacing
                fontFeatureSettings = if (look.smallCaps && supportsSmallCaps(tf)) "'smcp' 1" else null
            }
        }
        val paints = newPaints()
        val titlePx = bodyPx * 0.78f
        val titlePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = titlePx
            typeface = typefaceFor(layout.font, bold = false, language)
            textLocale = locale
        }

        val baseLineHeight = bodyPx * layout.effectiveLineSpacing
        val paraGap = if (layout.bookDefaultParagraphSpacing) 0f else bodyPx * layout.effectiveParagraphSpacing
        val scriptCode = EastAsianTypography.scriptLangCode(language)
        val koIndentCode = when (layout.koIndent) {
            KoreanParagraphIndent.None -> 0
            KoreanParagraphIndent.AfterHeading -> 1
            KoreanParagraphIndent.EveryParagraph -> 2
        }

        val pages = mutableListOf<NativePage>()
        var lines = mutableListOf<NativeTextLine>()
        var decorations = mutableListOf<NativeDecoration>()
        var images = mutableListOf<NativePageImage>()
        var boxes = mutableListOf<NativeBlockBox>()
        var dropCaps = mutableListOf<NativeDropCap>()
        var y = 0f
        var maxOffsetSeen = 0
        // The reader's paragraph spacing owed after the last text paragraph.
        var pendingGap = 0f
        // The book's space before the next block counts at the top of a page only at the chapter's
        // start and after a forced page break, not where text ran over onto a new page.
        var marginsAtTop = true
        // The book's space that collapsed onto a folded blank paragraph, owed to the next block.
        var carriedBook = 0f
        // Strict CSS line grid: tracks whether a heading, rule, illustration, box, or ruby line
        // moved `y` off the body line-height pitch so the next body paragraph snaps back cleanly.
        var offgrid = false
        var lastBodyBottom = 0f

        fun flushPage(forceNextOffset: Int? = null) {
            if (lines.isEmpty() && decorations.isEmpty() && images.isEmpty() && boxes.isEmpty() && dropCaps.isEmpty()) return
            val start = lines.firstOrNull()?.utf16Start
                ?: images.firstOrNull()?.offset
                ?: forceNextOffset
                ?: maxOffsetSeen
            val end = lines.lastOrNull()?.utf16End ?: start
            pages.add(NativePage(lines, decorations, images, start, end, boxes, dropCaps))
            lines = mutableListOf()
            decorations = mutableListOf()
            images = mutableListOf()
            boxes = mutableListOf()
            dropCaps = mutableListOf()
            y = 0f
            marginsAtTop = false
            offgrid = false
            lastBodyBottom = 0f
        }

        /** Moves [y] down by the space owed before a block: the book's ([book]) or the reader's gap. */
        fun spaceBefore(book: Float) {
            val owed = maxOf(book, carriedBook)
            if (y > 0f) {
                y += maxOf(pendingGap, owed)
            } else if (marginsAtTop) {
                y += owed
            }
            pendingGap = 0f
            carriedBook = 0f
        }

        /**
         * Snaps [y] onto the body text line grid (`baseLineHeight`) after an off-grid element
         * (heading, rule, illustration, block box, ruby line), or rounds book-default gaps >= 0.5
         * lines to whole grid multiples — matching desktop's CSS line grid so facing spread pages
         * align cleanly.
         */
        fun snapToGrid(isBody: Boolean) {
            // Only snap to a strict line grid in facing two-page spreads (`pagesPerView > 1`)
            // where cross-page baseline alignment matters; single-page views keep smooth,
            // uniform spacing after headings without unexpected ~1-line snap jumps.
            if (pagesPerView <= 1 || !isBody || baseLineHeight <= 0f) return
            if (offgrid) {
                if (y > 0f) {
                    val k = ceil((y / baseLineHeight - 1e-3f).toDouble()).toFloat()
                    y = maxOf(y, k * baseLineHeight)
                }
                offgrid = false
            } else if (layout.bookDefaultParagraphSpacing && y > lastBodyBottom) {
                val gap = y - lastBodyBottom
                if (gap >= baseLineHeight * 0.5f - 0.01f) {
                    val snapped = kotlin.math.round(gap / baseLineHeight).coerceAtLeast(1f) * baseLineHeight
                    y = lastBodyBottom + snapped
                }
            }
        }

        val imported = chapter.source
        val illustrations = imported?.illustrations.orEmpty()
        val rules = imported?.rules.orEmpty()
        val tables = imported?.tables.orEmpty()
        val styles = imported?.paragraphStyles.orEmpty()
        val hasChapterIndents = styles.values.any { it.ownIndent && kotlin.math.abs(it.indentEm) > 0.05f } ||
            chapter.paragraphs.any { it.startsWith('\u3000') }
        var imageCursor = 0
        var ruleCursor = 0
        var tableCursor = 0

        /** Side insets in px (em + percentage), at most 45% of the page together. */
        fun insets(start: Float, end: Float, startPct: Float = 0f, endPct: Float = 0f): Pair<Float, Float> {
            val l = (start * bodyPx + startPct * pageWidth).coerceAtLeast(0f)
            val r = (end * bodyPx + endPct * pageWidth).coerceAtLeast(0f)
            val limit = pageWidth * 0.45f
            return if (l + r <= limit) l to r else (l * limit / (l + r)) to (r * limit / (l + r))
        }

        fun emitIllustration(art: ChapterIllustration, keepExtraH: Float = 0f) {
            val bmp = art.bitmap
            if (bmp.width <= 0 || bmp.height <= 0) return
            val bookSpace = maxOf(art.spaceBefore * bodyPx, art.spaceBeforePct * pageWidth).coerceAtMost(pageHeight * 0.45f)
            val defaultMaxH = when {
                art.inline -> bodyPx * 1.45f
                art.fitPage -> pageHeight * (if (continuous) 0.85f else 0.92f)
                else -> pageHeight * 0.68f
            }
            val cssMaxW = when {
                art.width > 0f -> (art.width * bodyPx).coerceAtMost(pageWidth)
                art.widthPct > 0f -> (art.widthPct * pageWidth).coerceIn(bodyPx, pageWidth)
                else -> pageWidth
            }.let { w ->
                if (art.maxWidthPct > 0f) min(w, (art.maxWidthPct * pageWidth).coerceAtLeast(bodyPx)) else w
            }
            val cssMaxH = when {
                art.height > 0f -> (art.height * bodyPx).coerceAtMost(pageHeight * 0.92f)
                art.heightPct > 0f -> (art.heightPct * pageHeight).coerceIn(bodyPx, pageHeight * 0.92f)
                else -> defaultMaxH
            }
            val fitted = fitSize(bmp.width, bmp.height, cssMaxW, cssMaxH)
            val pad = if (art.inline) bodyPx * 0.25f else bodyPx * 0.35f
            val preGap = maxOf(bookSpace, carriedBook).let {
                if (y > 0f) maxOf(pendingGap, it) else if (marginsAtTop) it else 0f
            }
            val totalNeed = preGap + pad + fitted.second + keepExtraH
            if (!continuous && y > 0f && y + totalNeed > pageHeight) {
                flushPage(art.offset)
            }
            spaceBefore(bookSpace)
            val top = if (y == 0f) 0f else y + pad
            val left = when {
                art.floatSide == 1 -> 0f
                art.floatSide == 2 -> (pageWidth - fitted.first).coerceAtLeast(0f)
                art.align == TextAlign.START -> 0f
                art.align == TextAlign.END -> (pageWidth - fitted.first).coerceAtLeast(0f)
                else -> (pageWidth - fitted.first) / 2f
            }
            val dest = RectF(left, top, left + fitted.first, top + fitted.second)
            val imgOffset = maxOf(art.offset, maxOffsetSeen + if (lines.isEmpty() && pages.isNotEmpty()) 1 else 0)
            images.add(NativePageImage(bmp, dest, imgOffset, filterInvert = art.filterInvert))
            maxOffsetSeen = maxOf(maxOffsetSeen, imgOffset)
            y = dest.bottom + pad
            marginsAtTop = false
            offgrid = true
            if (!continuous && y >= pageHeight - bodyPx * 0.5f && keepExtraH <= 0f) {
                flushPage()
            }
        }

        fun emitIllustrationsWithin(endOffset: Int) {
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset < endOffset) {
                emitIllustration(illustrations[imageCursor++])
            }
        }

        fun emitRule(rule: RuleLayout) {
            val book = maxOf(rule.spaceBefore * bodyPx, rule.spaceBeforePct * pageWidth)
            val thickness = rule.thickness * bodyPx
            val gap = maxOf(book, carriedBook).let { if (y > 0f) maxOf(pendingGap, it) else if (marginsAtTop) it else 0f }
            if (!continuous && y > 0f && y + gap + thickness > pageHeight) flushPage()
            spaceBefore(book)
            val (insetL, insetR) = insets(rule.insetStart, rule.insetEnd, rule.insetStartPct, rule.insetEndPct)
            val avail = (pageWidth - insetL - insetR).coerceAtLeast(1f)
            val width = when {
                rule.width > 0f -> rule.width * bodyPx
                rule.widthPct > 0f -> rule.widthPct * pageWidth
                else -> avail
            }.coerceAtMost(avail)
            val left = insetL + (avail - width) / 2f
            val midY = y + thickness / 2f
            decorations.add(
                NativeDecoration(
                    left, midY, left + width, midY, isRule = true,
                    thickness = thickness,
                    inkAlpha = if (rule.opacity < 0.999f) rule.opacity else Float.NaN,
                ),
            )
            y += thickness
            marginsAtTop = false
            offgrid = true
        }

        fun emitTable(tbl: TableLayout) {
            if (tbl.rows.isEmpty()) return
            val book = maxOf(tbl.spaceBefore * bodyPx, tbl.spaceBeforePct * pageWidth)
            val (insetL, insetR) = insets(tbl.insetStart, tbl.insetEnd, tbl.insetStartPct, tbl.insetEndPct)
            val tableLeft = insetL
            val tableWidth = (pageWidth - insetL - insetR).coerceAtLeast(bodyPx * 6f)
            val numCols = tbl.rows.maxOfOrNull { row -> row.cells.sumOf { it.colspan.coerceAtLeast(1) } } ?: 1
            val cellSize = (bodyPx * 0.90f).coerceAtLeast(10f)
            val cellLineH = cellSize * 1.32f
            val cellPadH = (bodyPx * 0.38f).coerceAtLeast(4f)
            val cellPadV = (bodyPx * 0.28f).coerceAtLeast(3f)

            // Estimate proportional column widths from single-colspan cell widths.
            val colMaxW = FloatArray(numCols) { bodyPx * 2.5f }
            val measurePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                textSize = cellSize
                typeface = typefaceFor(layout.font, bold = false, language)
                textLocale = locale
            }
            for (row in tbl.rows) {
                var col = 0
                for (cell in row.cells) {
                    val span = cell.colspan.coerceAtLeast(1)
                    if (span == 1 && col < numCols) {
                        val w = measurePaint.measureText(cell.text) + cellPadH * 2f
                        if (w > colMaxW[col]) colMaxW[col] = w
                    }
                    col += span
                }
            }
            val totalEst = colMaxW.sum().coerceAtLeast(1f)
            val minColW = (tableWidth / numCols * 0.45f).coerceAtLeast(bodyPx * 2f)
            val colWidths = FloatArray(numCols) { c ->
                (tableWidth * (colMaxW[c] / totalEst)).coerceAtLeast(minColW)
            }
            val normScale = tableWidth / colWidths.sum().coerceAtLeast(1f)
            for (c in 0 until numCols) colWidths[c] *= normScale

            fun wrapCell(text: String, maxW: Float, p: Paint): List<Pair<Int, Int>> {
                if (text.isEmpty()) return emptyList()
                val out = ArrayList<Pair<Int, Int>>()
                var pos = 0
                while (pos < text.length) {
                    val nl = text.indexOf('\n', pos)
                    val segEnd = if (nl >= 0) nl else text.length
                    var s = pos
                    while (s < segEnd) {
                        val count = p.breakText(text, s, segEnd, true, maxW, null).coerceAtLeast(1)
                        var e = s + count
                        if (e < segEnd && !text[e].isWhitespace()) {
                            val sp = text.lastIndexOf(' ', e - 1)
                            if (sp > s) e = sp + 1
                        }
                        val trimE = if (e > s && text[e - 1] == ' ' && e < segEnd) e - 1 else e
                        out.add(s to trimE.coerceAtLeast(s + 1))
                        s = e
                        while (s < segEnd && text[s] == ' ') s++
                    }
                    pos = if (nl >= 0) nl + 1 else text.length
                }
                return out
            }

            fun emitTableRow(row: TableRowLayout, isFirstOnPage: Boolean) {
                val cellLinesList = ArrayList<List<Pair<Int, Int>>>(row.cells.size)
                val cellWidthsList = FloatArray(row.cells.size)
                val cellLeftsList = FloatArray(row.cells.size)
                var col = 0
                var cx = tableLeft
                var maxLines = 1
                for (ci in row.cells.indices) {
                    val cell = row.cells[ci]
                    val span = cell.colspan.coerceAtLeast(1)
                    var cw = 0f
                    for (k in 0 until span) {
                        if (col + k < numCols) cw += colWidths[col + k]
                    }
                    cellLeftsList[ci] = cx
                    cellWidthsList[ci] = cw
                    val cBold = cell.isHeader || cell.look.bold
                    val cPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                        textSize = (cellSize * cell.look.scale).coerceAtLeast(9f)
                        typeface = typefaceFor(layout.font, cBold, cell.look.italic, language, cell.look.family)
                        textLocale = locale
                    }
                    val wrapped = wrapCell(cell.text, (cw - cellPadH * 2f).coerceAtLeast(cellSize), cPaint)
                    cellLinesList.add(wrapped)
                    if (wrapped.size > maxLines) maxLines = wrapped.size
                    cx += cw
                    col += span
                }
                val rowH = maxLines * cellLineH + cellPadV * 2f
                val rowTop = y
                val rowBottom = y + rowH
                if (isFirstOnPage) {
                    decorations.add(NativeDecoration(tableLeft, rowTop, tableLeft + tableWidth, rowTop, isRule = true, thickness = 0.75f))
                }
                decorations.add(NativeDecoration(tableLeft, rowBottom, tableLeft + tableWidth, rowBottom, isRule = true, thickness = 0.75f))
                decorations.add(NativeDecoration(tableLeft, rowTop, tableLeft, rowBottom, isRule = true, thickness = 0.75f))
                decorations.add(NativeDecoration(tableLeft + tableWidth, rowTop, tableLeft + tableWidth, rowBottom, isRule = true, thickness = 0.75f))

                for (ci in row.cells.indices) {
                    val cell = row.cells[ci]
                    val cl = cellLeftsList[ci]
                    val cw = cellWidthsList[ci]
                    if (ci > 0) {
                        decorations.add(NativeDecoration(cl, rowTop, cl, rowBottom, isRule = true, thickness = 0.75f))
                    }
                    if (cell.background != null) {
                        boxes.add(NativeBlockBox(cl, rowTop, cl + cw, rowBottom, backgroundArgb = cell.background))
                    }
                    val cBold = cell.isHeader || cell.look.bold
                    val cFs = (cellSize * cell.look.scale).coerceAtLeast(9f)
                    val cPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                        textSize = cFs
                        typeface = typefaceFor(layout.font, cBold, cell.look.italic, language, cell.look.family)
                        textLocale = locale
                    }
                    val fm = cPaint.fontMetrics
                    val baseOff = ((cellLineH - (fm.descent - fm.ascent)) / 2f).coerceAtLeast(0f) - fm.ascent
                    val wrapped = cellLinesList[ci]
                    for (li in wrapped.indices) {
                        val (s, e) = wrapped[li]
                        val sub = cell.text.substring(s, e)
                        val widths = FloatArray(sub.length)
                        cPaint.getTextWidths(sub, widths)
                        val offs = cumulativeOffsets(widths)
                        val lw = offs.lastOrNull() ?: 0f
                        val availCW = (cw - cellPadH * 2f).coerceAtLeast(1f)
                        val lx = cl + cellPadH + when (cell.align) {
                            TextAlign.CENTER -> ((availCW - lw) / 2f).coerceAtLeast(0f)
                            TextAlign.END -> (availCW - lw).coerceAtLeast(0f)
                            TextAlign.START -> 0f
                        }
                        val ly = rowTop + cellPadV + li * cellLineH
                        val uStart = if (cell.utf16End > cell.utf16Start) (cell.utf16Start + s).coerceAtMost(cell.utf16End) else 0
                        val uEnd = if (cell.utf16End > cell.utf16Start) (cell.utf16Start + e).coerceAtMost(cell.utf16End) else 0
                        lines.add(
                            NativeTextLine(
                                text = sub,
                                utf16Start = uStart,
                                utf16End = uEnd,
                                x = lx,
                                y = ly,
                                baseline = ly + baseOff,
                                width = lw,
                                height = cellLineH,
                                fontSize = cFs,
                                bold = cBold,
                                muted = false,
                                vertical = false,
                                ruby = emptyList(),
                                charOffsets = offs,
                                italic = cell.look.italic,
                                alpha = cell.look.opacity,
                                colorArgb = cell.look.color,
                                family = cell.look.family,
                            ),
                        )
                        if (uEnd > maxOffsetSeen) maxOffsetSeen = uEnd
                    }
                }
                y = rowBottom
                marginsAtTop = false
                offgrid = true
            }

            spaceBefore(book)
            val headerRows = tbl.rows.takeWhile { it.isHeaderRow }
            var firstOnPage = true
            for (ri in tbl.rows.indices) {
                val row = tbl.rows[ri]
                val estRowH = cellLineH * 1.6f + cellPadV * 2f
                if (!continuous && y > 0f && y + estRowH > pageHeight) {
                    flushPage(tbl.offset)
                    firstOnPage = true
                    if (!row.isHeaderRow && headerRows.isNotEmpty()) {
                        for (hr in headerRows) {
                            emitTableRow(hr, firstOnPage)
                            firstOnPage = false
                        }
                    }
                }
                emitTableRow(row, firstOnPage)
                firstOnPage = false
            }
            y += bodyPx * 0.35f
            pendingGap = 0f
        }

        // Fixture chapters (no native source) show their chapter title header.
        if (imported == null || chapter.paragraphs.isEmpty()) {
            val fm = titlePaint.fontMetrics
            val h = titlePx * 1.45f
            val widths = FloatArray(chapter.title.length)
            titlePaint.getTextWidths(chapter.title, widths)
            val offsets = cumulativeOffsets(widths)
            lines.add(
                NativeTextLine(
                    text = chapter.title,
                    utf16Start = 0,
                    utf16End = 0, // header is non-selectable metadata
                    x = 0f,
                    y = 0f,
                    baseline = -fm.ascent,
                    width = offsets.last(),
                    height = h,
                    fontSize = titlePx,
                    bold = false,
                    muted = true,
                    vertical = false,
                    ruby = emptyList(),
                    charOffsets = offsets,
                ),
            )
            y += h + bodyPx * 0.65f
            offgrid = true
        }

        // How a paragraph breaks into lines does not depend on where on the page it lands.
        fun compose(index: Int, paragraph: String, afterBody: Boolean, paints: LookPaints): ComposedParagraph {
            val style = styles[index]
            val isHeading = style?.heading == true
            val isQuote = style?.quote == true
            val align = style?.align ?: TextAlign.START
            val look = style?.look ?: TextStyleLook.Plain
            val readerGap = style?.readerGap != false
            val paint = paints.of(look)
            val fontSize = paint.textSize
            // Text paragraphs keep the reader's line spacing; headings and other blocks take the book's.
            val lineFactor = when {
                style != null && style.lineHeight > 0f && !readerGap -> style.lineHeight.coerceIn(1f, 3f)
                isHeading -> 1.45f
                else -> layout.effectiveLineSpacing
            }
            val lineHeight = fontSize * lineFactor
            val hasBox = style != null && (style.background != null || style.borderTop > 0f || style.borderRight > 0f || style.borderBottom > 0f || style.borderLeft > 0f)
            // Only add horizontal box padding when the block actually has a background or side
            // borders; a top-only divider rule (e.g. `.note { border-top: 1px solid }`) stays flush.
            val hasSideFrame = style != null && (style.background != null || style.borderLeft > 0f || style.borderRight > 0f)
            val boxPadH = if (hasSideFrame) bodyPx * 0.45f else 0f
            val listExtraEm = if (style != null && style.listDepth > 1) (style.listDepth - 1) * 1.2f else 0f
            val (insetL, insetR) = insets(
                (style?.insetStart ?: 0f) + listExtraEm,
                style?.insetEnd ?: 0f,
                style?.insetStartPct ?: 0f,
                style?.insetEndPct ?: 0f,
            )
            val quoteLeft = if (isQuote) bodyPx * 1.6f else 0f
            val leftEdge = insetL + quoteLeft + boxPadH
            val availLineW = (pageWidth - leftEdge - insetR - boxPadH).coerceAtLeast(fontSize * 2f)
            val alignCode = when (align) {
                TextAlign.CENTER -> 1
                TextAlign.END -> 2
                TextAlign.START -> 0
            }
            val firstCp = if (paragraph.isNotEmpty()) paragraph.codePointAt(0) else 0
            val rawFirstIndent = if (isHeading || isQuote || style?.listItem == true) {
                0f
            } else {
                NativeTypeset.paraIndentEm(
                    scriptLang = scriptCode,
                    align = alignCode,
                    ownIndent = style?.ownIndent == true,
                    indentEm = style?.indentEm ?: 0f,
                    hasIndents = hasChapterIndents,
                    firstCp = firstCp,
                    koIndent = koIndentCode,
                    prevIsBodyPara = afterBody,
                ) * fontSize + (style?.indentPct ?: 0f) * availLineW
            }
            // Clamp negative hanging indent against available left inset so poems never clip off-page.
            val firstIndent = if (rawFirstIndent < 0f) rawFirstIndent.coerceAtLeast(-leftEdge) else rawFirstIndent
            // CSS letter spacing also follows the last character; centring goes by the ink.
            val trailing = (look.letterSpacing * fontSize).coerceAtLeast(0f)

            // Apply 1:1 length-preserving CSS `text-transform` on the display copy.
            val spans = style?.runs.orEmpty().filter { it.end > it.start && it.start >= 0 && it.end <= paragraph.length }
            var displayParagraph = applyTextTransform1to1(paragraph, look.textTransform)
            for (sp in spans) {
                if (sp.look.textTransform != 0 && sp.look.textTransform != look.textTransform) {
                    displayParagraph = applyTextTransform1to1(displayParagraph, sp.look.textTransform, sp.start, sp.end)
                }
            }

            // Detect floated or ::first-letter drop cap.
            val useDropCap = style != null && style.dropCapChars > 0 && style.dropCapLines >= 2 &&
                align == TextAlign.START && !isHeading && displayParagraph.length > style.dropCapChars &&
                availLineW > fontSize * 6f
            val dcLen = if (useDropCap) style.dropCapChars.coerceAtMost(displayParagraph.length - 1) else 0
            val dcLines = if (useDropCap) style.dropCapLines.coerceIn(2, 5) else 0
            val dcText = if (useDropCap) displayParagraph.substring(0, dcLen) else null
            val dcFontSize = if (useDropCap) lineHeight * (dcLines - 0.15f) else 0f
            val dcAdvance = if (useDropCap && dcText != null) {
                val dcPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                    textSize = dcFontSize
                    typeface = typefaceFor(layout.font, look.bold, look.italic, language, look.family)
                    textLocale = locale
                }
                (dcPaint.measureText(dcText) + bodyPx * 0.25f).coerceAtMost(availLineW * 0.45f)
            } else 0f

            val bodyText = if (useDropCap) displayParagraph.substring(dcLen) else displayParagraph
            val readings = mergeParagraphReadings(
                paragraph = paragraph,
                bookRuby = chapter.rubyByParagraph[index].orEmpty(),
                generatedRuby = generatedRubyByPara[index],
                layout = layout,
            ).mapNotNull { r ->
                if (!useDropCap) r
                else {
                    val ns = (r.start - dcLen).coerceAtLeast(0)
                    val ne = r.end - dcLen
                    if (ne > ns) ParagraphRuby(ns, ne, r.reading, r.generated) else null
                }
            }

            // Inline runs in other looks: the paragraph cut into (start, end, look) pieces, measured once.
            val shiftedSpans = if (!useDropCap) spans else spans.mapNotNull { sp ->
                val ns = (sp.start - dcLen).coerceAtLeast(0)
                val ne = sp.end - dcLen
                if (ne > ns) StyledSpan(ns, ne, sp.look) else null
            }
            val pieces: List<StyledSpan>? = if (shiftedSpans.isEmpty()) null else buildList {
                var at = 0
                for (span in shiftedSpans.sortedBy { it.start }) {
                    if (span.start < at) continue
                    if (span.start > at) add(StyledSpan(at, span.start, look))
                    add(span)
                    at = span.end
                }
                if (at < bodyText.length) add(StyledSpan(at, bodyText.length, look))
            }
            fun measureRangeWidths(text: String, start: Int, end: Int, l: TextStyleLook, out: FloatArray) {
                val p = paints.of(l)
                val synthSc = l.smallCaps && !supportsSmallCaps(p.typeface)
                if (!synthSc) {
                    val w = FloatArray(end - start)
                    p.getTextWidths(text, start, end, w)
                    w.copyInto(out, start)
                } else {
                    val smallP = Paint(p).apply { textSize = p.textSize * 0.78f }
                    val buf = CharArray(1)
                    val w1 = FloatArray(1)
                    for (k in start until end) {
                        val c = text[k]
                        if (c in 'a'..'z') {
                            buf[0] = c.uppercaseChar()
                            smallP.getTextWidths(buf, 0, 1, w1)
                            out[k] = w1[0]
                        } else {
                            buf[0] = c
                            p.getTextWidths(buf, 0, 1, w1)
                            out[k] = w1[0]
                        }
                    }
                }
            }
            val allWidths: FloatArray? = pieces?.let { list ->
                FloatArray(bodyText.length).also { out ->
                    for (piece in list) {
                        measureRangeWidths(bodyText, piece.start, piece.end, piece.look, out)
                    }
                }
            }
            val piecePaints: Array<Paint>? = pieces?.let { list ->
                Array(bodyText.length) { paint }.also { arr ->
                    for (piece in list) {
                        val p = paints.of(piece.look)
                        for (k in piece.start until piece.end) arr[k] = p
                    }
                }
            }
            val styleBoundaries: BooleanArray? = pieces?.let { list ->
                BooleanArray(bodyText.length).also { b ->
                    for (piece in list) {
                        if (piece.start in 1 until bodyText.length) b[piece.start] = true
                    }
                }
            }
            val rawWidths = allWidths ?: FloatArray(bodyText.length).also { out ->
                measureRangeWidths(bodyText, 0, bodyText.length, look, out)
            }
            val effectiveIndent = if (useDropCap) 0f else firstIndent
            val justifyParagraph = (style?.justify != false) && align == TextAlign.START && !isHeading
            val effectiveKoBreaks = when (style?.wordBreak) {
                1 -> KoreanLineBreaks.Words
                2 -> KoreanLineBreaks.Syllables
                else -> layout.koBreaks
            }
            val keepRanges = buildList<IntRange> {
                for (r in readings) {
                    if (r.end > r.start) add(r.start until r.end)
                }
                // KLREQ §7.1.4 #6: bind sup/sub to its preceding base character.
                for (span in shiftedSpans) {
                    if (span.look.valign != 0 && span.start > 0 && span.end <= bodyText.length) {
                        val prevStart = Character.offsetByCodePoints(bodyText, span.start, -1)
                        add(prevStart until span.end)
                    }
                }
            }
            val effLatinLang = effectiveLatinLangCode(language, style?.lang)

            // Compose the paragraph with optimal Knuth–Plass backward DP, pre-wrap optical
            // punctuation squeeze, CJK–Latin quarter-em spacing, and full East Asian / Korean
            // justification (matching desktop `src/desktop/typography.rs`).
            val composedLines: List<EastAsianTypography.ComposedLine> = if (!useDropCap) {
                EastAsianTypography.composeHorizontal(
                    paragraph = bodyText,
                    rawWidths = rawWidths,
                    basePaint = paint,
                    em = fontSize,
                    availWidth = availLineW,
                    firstLineIndent = effectiveIndent,
                    korean = language == BookLanguage.Korean,
                    squeezePunct = layout.squeezePunct,
                    latinGap = layout.latinGap,
                    justify = justifyParagraph,
                    koBreaks = effectiveKoBreaks,
                    piecePaints = piecePaints,
                    styleBoundaries = styleBoundaries,
                    keep = keepRanges,
                    japanese = language == BookLanguage.Japanese,
                    latinLang = effLatinLang,
                    latinHyphenMode = layout.latinHyphenation.code,
                    latinOpticalMargins = layout.latinOpticalMargins,
                )
            } else {
                // Shorten the first `dcLines` lines beside the drop cap, then re-flow any remainder at full width.
                val narrowW = (availLineW - dcAdvance).coerceAtLeast(fontSize * 3f)
                val firstPass = EastAsianTypography.composeHorizontal(
                    paragraph = bodyText,
                    rawWidths = rawWidths,
                    basePaint = paint,
                    em = fontSize,
                    availWidth = narrowW,
                    firstLineIndent = 0f,
                    korean = language == BookLanguage.Korean,
                    squeezePunct = layout.squeezePunct,
                    latinGap = layout.latinGap,
                    justify = justifyParagraph,
                    koBreaks = effectiveKoBreaks,
                    piecePaints = piecePaints,
                    styleBoundaries = styleBoundaries,
                    keep = keepRanges,
                    japanese = language == BookLanguage.Japanese,
                    latinLang = effLatinLang,
                    latinHyphenMode = layout.latinHyphenation.code,
                    latinOpticalMargins = layout.latinOpticalMargins,
                )
                if (firstPass.size <= dcLines) {
                    firstPass
                } else {
                    val head = firstPass.subList(0, dcLines)
                    val splitAt = head.last().utf16End
                    val tailText = bodyText.substring(splitAt)
                    val tailWidths = rawWidths.copyOfRange(splitAt, bodyText.length)
                    val tailPaints = piecePaints?.copyOfRange(splitAt, bodyText.length)
                    val tailBounds = styleBoundaries?.copyOfRange(splitAt, bodyText.length)
                    val tailKeep = keepRanges.mapNotNull { r ->
                        val ns = (r.first - splitAt).coerceAtLeast(0)
                        val ne = r.last + 1 - splitAt
                        if (ne > ns) ns until ne else null
                    }
                    val tail = EastAsianTypography.composeHorizontal(
                        paragraph = tailText,
                        rawWidths = tailWidths,
                        basePaint = paint,
                        em = fontSize,
                        availWidth = availLineW,
                        firstLineIndent = 0f,
                        korean = language == BookLanguage.Korean,
                        squeezePunct = layout.squeezePunct,
                        latinGap = layout.latinGap,
                        justify = justifyParagraph,
                        koBreaks = effectiveKoBreaks,
                        piecePaints = tailPaints,
                        styleBoundaries = tailBounds,
                        keep = tailKeep,
                        japanese = language == BookLanguage.Japanese,
                        latinLang = effLatinLang,
                        latinHyphenMode = layout.latinHyphenation.code,
                        latinOpticalMargins = layout.latinOpticalMargins,
                    ).map { cl ->
                        EastAsianTypography.ComposedLine(
                            utf16Start = cl.utf16Start + splitAt,
                            utf16End = cl.utf16End + splitAt,
                            width = cl.width,
                            offsets = cl.offsets,
                            squeezeStarts = cl.squeezeStarts,
                            squeezeShift = cl.squeezeShift,
                            pieceGaps = cl.pieceGaps,
                            x0 = cl.x0,
                            hyphenated = cl.hyphenated,
                        )
                    }
                    head + tail
                }
            }

            // Pre-split any ruby whose base wraps across multiple lines (JLREQ §3.3.7).
            val rubyByLine = Array<MutableList<NativeRubyRun>>(composedLines.size) { ArrayList() }
            if (readings.isNotEmpty() && composedLines.isNotEmpty()) {
                for (pr in readings) {
                    val rs = pr.start
                    val re = pr.end
                    val rt = pr.reading
                    val gen = pr.generated
                    val hits = ArrayList<Triple<Int, Int, Float>>()
                    val spansPerLine = ArrayList<Pair<Int, Int>>()
                    for (li in composedLines.indices) {
                        val cl = composedLines[li]
                        if (re > cl.utf16Start && rs < cl.utf16End) {
                            val bs = (rs - cl.utf16Start).coerceAtLeast(0)
                            val be = (re - cl.utf16Start).coerceAtMost(cl.utf16End - cl.utf16Start)
                            val w = (cl.offsets[be] - cl.offsets[bs]).coerceAtLeast(1f)
                            hits.add(Triple(li, bs, w))
                            spansPerLine.add(bs to be)
                        }
                    }
                    if (hits.size == 1) {
                        val li = hits[0].first
                        val (bs, be) = spansPerLine[0]
                        rubyByLine[li].add(NativeRubyRun(bs, be, rt, gen))
                    } else if (hits.size > 1) {
                        val parts = io.github.caocaochan.hanstat.readerbridge.typesetSplitRuby(
                            rt,
                            hits.map { it.third },
                        )
                        for (hi in hits.indices) {
                            val part = parts.getOrNull(hi).orEmpty()
                            if (part.isNotEmpty()) {
                                val li = hits[hi].first
                                val (bs, be) = spansPerLine[hi]
                                rubyByLine[li].add(NativeRubyRun(bs, be, part, gen))
                            }
                        }
                    }
                }
            }
            return ComposedParagraph(
                displayText = bodyText,
                lines = composedLines, ruby = rubyByLine, pieces = pieces, lineHeight = lineHeight, hasBox = hasBox,
                insetL = insetL, insetR = insetR, leftEdge = leftEdge, availLineW = availLineW,
                indent = effectiveIndent, trailing = trailing,
                dropCapText = dcText, dropCapOffset = dcLen, dropCapLines = dcLines,
                dropCapFontSize = dcFontSize, dropCapAdvance = dcAdvance,
            )
        }
        val composed = composeParagraphs(chapter, paints, ::newPaints, ::compose)

        chapter.forEachParagraph { index, start, paragraph ->
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset <= start) {
                val art = illustrations[imageCursor++]
                // Look ahead for a following caption sharing the same CSS `break-inside: avoid` group.
                val keepExtra = if (art.keepGroup > 0 && styles[index]?.keepGroup == art.keepGroup) {
                    val nextC = composed[index]
                    if (nextC != null) nextC.lines.size * nextC.lineHeight + bodyPx * 0.5f else 0f
                } else 0f
                emitIllustration(art, keepExtra)
            }
            while (ruleCursor < rules.size && rules[ruleCursor].offset <= start) {
                emitRule(rules[ruleCursor++])
            }
            while (tableCursor < tables.size && tables[tableCursor].offset <= start) {
                emitTable(tables[tableCursor++])
            }
            if (tables.any { it.endOffset > it.offset && start in it.offset until it.endOffset }) {
                return@forEachParagraph
            }
            val style = styles[index]
            if (style?.breakBefore == true && (lines.isNotEmpty() || images.isNotEmpty())) {
                if (continuous) {
                    y += bodyPx * 1.4f
                    pendingGap = 0f
                } else {
                    flushPage(start)
                    marginsAtTop = true
                }
            }
            if (isBlankParagraph(paragraph, style)) {
                val nbspGap = if (layout.bookDefaultParagraphSpacing && paragraph.any { it == '\u00A0' }) bodyPx else 0f
                carriedBook = maxOf(
                    carriedBook,
                    nbspGap,
                    style?.spaceBefore?.times(bodyPx) ?: 0f,
                    style?.spaceBeforePct?.times(pageWidth) ?: 0f,
                )
                emitIllustrationsWithin(start + paragraph.length)
                return@forEachParagraph
            }
            val isHeading = style?.heading == true
            val isQuote = style?.quote == true
            val align = style?.align ?: TextAlign.START
            val look = style?.look ?: TextStyleLook.Plain
            val readerGap = style?.readerGap != false
            val paint = paints.of(look)
            val fm = paint.fontMetrics
            val fontSize = paint.textSize
            val lineSyntheticSc = look.smallCaps && !supportsSmallCaps(paint.typeface)
            val done = requireNotNull(composed[index])
            // Its lines are in the page from here on.
            composed[index] = null
            val displayText = done.displayText
            val composedLines = done.lines
            val rubyByLine = done.ruby
            val pieces = done.pieces
            val lineHeight = done.lineHeight
            val hasBox = done.hasBox
            val hasTopFrame = style != null && (style.background != null || style.borderTop > 0f)
            val hasBottomFrame = style != null && (style.background != null || style.borderBottom > 0f)
            val boxPadTop = if (hasTopFrame) (style.padTop * bodyPx).coerceAtLeast(bodyPx * 0.35f) else 0f
            val boxPadBottom = if (hasBottomFrame) (style.padBottom * bodyPx).coerceAtLeast(bodyPx * 0.35f) else 0f
            val insetL = done.insetL
            val insetR = done.insetR
            val leftEdge = done.leftEdge
            val availLineW = done.availLineW
            val effectiveIndent = done.indent
            val trailing = done.trailing
            val dcShift = done.dropCapOffset
            val dcLines = done.dropCapLines
            val dcAdvance = done.dropCapAdvance

            // Build PendingLines so heading break-after:avoid & page-bottom orphan avoidance can inspect height.
            data class PendingLine(
                val text: String,
                val localStart: Int,
                val localEnd: Int,
                val x: Float,
                val width: Float,
                val offsets: FloatArray,
                val ruby: List<NativeRubyRun>,
                val lineH: Float,
                val baselineOffset: Float,
                val squeezeStarts: IntArray?,
                val squeezeShift: FloatArray?,
                val pieceGaps: FloatArray?,
                val runs: List<NativeStyleRun>?,
                val hyphenated: Boolean,
            )

            val pending = ArrayList<PendingLine>(composedLines.size)
            for (lineIdx in composedLines.indices) {
                val cl = composedLines[lineIdx]
                val cursor = cl.utf16Start
                val lineEnd = cl.utf16End
                val lineText = displayText.substring(cursor, lineEnd)
                val indentNow = if (lineIdx == 0) effectiveIndent else 0f
                val dcOffsetX = if (dcShift > 0 && lineIdx < dcLines) dcAdvance else 0f
                var sizeRatio = 1f
                val lineRuns: List<NativeStyleRun>? = pieces?.mapNotNull { piece ->
                    val s = maxOf(piece.start, cursor)
                    val e = minOf(piece.end, lineEnd)
                    if (e <= s) return@mapNotNull null
                    val p = paints.of(piece.look)
                    sizeRatio = maxOf(sizeRatio, p.textSize / fontSize)
                    NativeStyleRun(
                        start = s - cursor,
                        end = e - cursor,
                        fontSize = p.textSize,
                        bold = piece.look.bold,
                        italic = piece.look.italic,
                        alpha = piece.look.opacity,
                        letterSpacing = piece.look.letterSpacing,
                        colorArgb = piece.look.color,
                        backgroundArgb = piece.look.background,
                        underline = piece.look.underline,
                        underlineWavy = piece.look.underlineWavy,
                        overline = piece.look.overline,
                        strike = piece.look.strike,
                        emphasis = piece.look.emphasis,
                        emphasisColorArgb = piece.look.emphasisColor,
                        emphasisUnder = piece.look.emphasisUnder,
                        emphasisLeft = piece.look.emphasisLeft,
                        valign = piece.look.valign,
                        family = piece.look.family,
                        combine = piece.look.combine,
                        smallCaps = piece.look.smallCaps,
                        syntheticSmallCaps = piece.look.smallCaps && !supportsSmallCaps(p.typeface),
                    )
                }
                val lineW = cl.width
                val inkW = if (lineEnd == displayText.length) (lineW - trailing).coerceAtLeast(0f) else lineW
                val lineRuby = rubyByLine[lineIdx]
                // JLREQ §2.4.2 Note 4 & CLREQ §5.6.1: keep line spacing constant; do not inject
                // extra per-line top padding for ruby or emphasis marks.
                val ownH = lineHeight * sizeRatio
                val totalH = ownH
                val x = leftEdge + dcOffsetX + when (align) {
                    TextAlign.CENTER -> ((availLineW - inkW) / 2f).coerceAtLeast(0f)
                    TextAlign.END -> (availLineW - inkW).coerceAtLeast(0f)
                    TextAlign.START -> if (language.isLatin) cl.x0 else indentNow
                }
                val ascent = fm.ascent * sizeRatio
                val descent = fm.descent * sizeRatio
                val baselineOffset = ((ownH - (descent - ascent)) / 2f).coerceAtLeast(0f) - ascent
                pending.add(
                    PendingLine(
                        text = lineText,
                        localStart = cursor + dcShift,
                        localEnd = lineEnd + dcShift,
                        x = x,
                        width = lineW,
                        offsets = cl.offsets,
                        ruby = lineRuby,
                        lineH = totalH,
                        baselineOffset = baselineOffset,
                        squeezeStarts = cl.squeezeStarts,
                        squeezeShift = cl.squeezeShift,
                        pieceGaps = cl.pieceGaps,
                        runs = lineRuns,
                        hyphenated = cl.hyphenated,
                    ),
                )
            }

            val isBody = readerGap && !isHeading && !isQuote && !hasBox && dcShift == 0 &&
                align == TextAlign.START &&
                kotlin.math.abs(lineHeight - baseLineHeight) < 0.5f &&
                kotlin.math.abs(look.scale - 1f) < 0.01f

            val book = maxOf(carriedBook, if (style != null) maxOf(style.spaceBefore * bodyPx, style.spaceBeforePct * pageWidth) else 0f)
            if (!continuous && isHeading && y > 0f) {
                // CLREQ §7.1.3: keep a heading with the start of its following paragraph. Match the
                // orphan-avoidance requirement of the next paragraph (2 lines for multi-line body
                // paragraphs, 1 line for single-line paragraphs) so orphan avoidance cannot push
                // the body to the next page and strand the heading alone.
                var nextNeed = baseLineHeight
                var nextGap = if (readerGap) paraGap else 0f
                for (ni in (index + 1) until composed.size) {
                    val nextDone = composed[ni] ?: continue
                    val nextStyle = styles[ni]
                    val nextBook = if (nextStyle != null) maxOf(nextStyle.spaceBefore * bodyPx, nextStyle.spaceBeforePct * pageWidth) else 0f
                    nextGap = maxOf(nextGap, nextBook)
                    val nextHasTop = nextStyle != null && (nextStyle.background != null || nextStyle.borderTop > 0f)
                    val nextPadTop = if (nextHasTop) (nextStyle.padTop * bodyPx).coerceAtLeast(bodyPx * 0.35f) else 0f
                    val needLines = if (nextStyle?.heading == true) 1 else minOf(nextDone.lines.size, 2).coerceAtLeast(1)
                    nextNeed = nextPadTop + needLines * nextDone.lineHeight
                    break
                }
                val headingTotal = maxOf(pendingGap, book) + boxPadTop +
                    pending.sumOf { it.lineH.toDouble() }.toFloat() + boxPadBottom + nextGap + nextNeed
                if (y + headingTotal > pageHeight) flushPage(start)
            } else if (!continuous && dcShift > 0 && y > 0f) {
                val dcNeed = maxOf(pendingGap, book) + boxPadTop + dcLines * lineHeight
                if (y + dcNeed > pageHeight) flushPage(start)
            } else if (!continuous && style != null && style.keepGroup > 0 && y > 0f) {
                val paraTotal = maxOf(pendingGap, book) + boxPadTop +
                    pending.sumOf { it.lineH.toDouble() }.toFloat() + boxPadBottom
                if (paraTotal <= pageHeight * 0.90f && y + paraTotal > pageHeight) flushPage(start)
            } else if (!continuous && pending.size >= 2 && y > pageHeight * 0.65f) {
                // Orphan avoidance: don't leave a lone first line of a multi-line paragraph at page bottom.
                val firstTwoH = maxOf(pendingGap, book) + boxPadTop + pending[0].lineH + pending[1].lineH
                if (y + firstTwoH > pageHeight) flushPage(start)
            }
            val sameBoxAsPrev = hasBox && style != null && style.boxId > 0 &&
                boxes.lastOrNull()?.boxId == style.boxId
            spaceBefore(book)
            snapToGrid(isBody)
            if (hasBox && !sameBoxAsPrev) y += boxPadTop

            var quoteTopOnPage = Float.NaN
            var quoteBottomOnPage = Float.NaN
            var boxTopOnPage = Float.NaN
            var boxBottomOnPage = Float.NaN
            fun commitQuoteBar() {
                if (isQuote && !quoteTopOnPage.isNaN() && quoteBottomOnPage > quoteTopOnPage) {
                    val barX = insetL + bodyPx * 0.65f
                    decorations.add(NativeDecoration(barX, quoteTopOnPage, barX + bodyPx * 0.12f, quoteBottomOnPage, isRule = false))
                }
                quoteTopOnPage = Float.NaN
                quoteBottomOnPage = Float.NaN
            }
            fun commitBlockBox() {
                if (hasBox && style != null && !boxTopOnPage.isNaN() && boxBottomOnPage > boxTopOnPage) {
                    val newTop = (boxTopOnPage - boxPadTop).coerceAtLeast(0f)
                    val newBottom = boxBottomOnPage + boxPadBottom
                    val newLeft = insetL
                    val newRight = (pageWidth - insetR).coerceAtLeast(insetL + bodyPx)
                    val prev = boxes.lastOrNull()
                    if (style.boxId > 0 && prev != null && prev.boxId == style.boxId) {
                        boxes[boxes.lastIndex] = prev.copy(
                            left = minOf(prev.left, newLeft),
                            right = maxOf(prev.right, newRight),
                            bottom = maxOf(prev.bottom, newBottom),
                            borderBottom = style.borderBottom * bodyPx,
                        )
                    } else {
                        boxes.add(
                            NativeBlockBox(
                                left = newLeft,
                                top = newTop,
                                right = newRight,
                                bottom = newBottom,
                                backgroundArgb = style.background,
                                borderColorArgb = style.borderColor,
                                borderTop = style.borderTop * bodyPx,
                                borderRight = style.borderRight * bodyPx,
                                borderBottom = style.borderBottom * bodyPx,
                                borderLeft = style.borderLeft * bodyPx,
                                radius = style.borderRadius * bodyPx,
                                boxId = style.boxId,
                            ),
                        )
                    }
                }
                boxTopOnPage = Float.NaN
                boxBottomOnPage = Float.NaN
            }

            for (li in pending.indices) {
                val pl = pending[li]
                // Widow avoidance: if breaking after `pl` would leave only the final line alone
                // on the next page (for a >=3-line paragraph with at least 1 line already placed),
                // push `pl` to the next page too so the next page starts with 2 lines.
                val wouldWidow = !continuous && y > 0f && li == pending.size - 2 && pending.size >= 3 &&
                    y + pl.lineH <= pageHeight && y + pl.lineH + pending[li + 1].lineH > pageHeight
                // `latinreq` §5.5 recto/verso hyphen avoidance: don't turn the page on a hyphenated
                // Latin line when pulling it to the next page still leaves at least 2 lines here.
                val wouldEndPageHyphenated = !continuous && language.isLatin && pl.hyphenated &&
                    li >= 2 && li + 1 < pending.size &&
                    y + pl.lineH <= pageHeight && y + pl.lineH + pending[li + 1].lineH > pageHeight
                if (!continuous && y > 0f && (y + pl.lineH > pageHeight || wouldWidow || wouldEndPageHyphenated)) {
                    commitQuoteBar()
                    commitBlockBox()
                    flushPage(start + pl.localStart)
                }
                val lineY = y
                if (li == 0 && done.dropCapText != null) {
                    val dcBaseline = lineY + dcLines * lineHeight - lineHeight * 0.20f
                    dropCaps.add(
                        NativeDropCap(
                            text = done.dropCapText,
                            x = leftEdge,
                            baseline = dcBaseline,
                            fontSize = done.dropCapFontSize,
                            bold = look.bold,
                            italic = look.italic,
                            family = look.family,
                            colorArgb = look.color,
                            alpha = look.opacity,
                        ),
                    )
                }
                lines.add(
                    NativeTextLine(
                        text = pl.text,
                        utf16Start = start + pl.localStart,
                        utf16End = start + pl.localEnd,
                        x = pl.x,
                        y = lineY,
                        baseline = lineY + pl.baselineOffset,
                        width = pl.width,
                        height = pl.lineH,
                        fontSize = fontSize,
                        bold = look.bold,
                        muted = isQuote,
                        vertical = false,
                        ruby = pl.ruby,
                        charOffsets = pl.offsets,
                        squeezeStarts = pl.squeezeStarts,
                        squeezeShift = pl.squeezeShift,
                        pieceGaps = pl.pieceGaps,
                        italic = look.italic,
                        alpha = look.opacity,
                        letterSpacing = look.letterSpacing,
                        runs = pl.runs,
                        colorArgb = look.color,
                        underline = look.underline,
                        underlineWavy = look.underlineWavy,
                        overline = look.overline,
                        strike = look.strike,
                        emphasis = look.emphasis,
                        emphasisColorArgb = look.emphasisColor,
                        emphasisUnder = look.emphasisUnder,
                        emphasisLeft = look.emphasisLeft,
                        valign = look.valign,
                        family = look.family,
                        hyphenated = pl.hyphenated,
                        smallCaps = look.smallCaps,
                        syntheticSmallCaps = lineSyntheticSc,
                    ),
                )
                if (isQuote) {
                    if (quoteTopOnPage.isNaN()) quoteTopOnPage = lineY + pl.lineH * 0.1f
                    quoteBottomOnPage = lineY + pl.lineH * 0.9f
                }
                if (hasBox) {
                    if (boxTopOnPage.isNaN()) boxTopOnPage = lineY
                    boxBottomOnPage = lineY + pl.lineH
                }
                maxOffsetSeen = maxOf(maxOffsetSeen, start + pl.localEnd)
                y += pl.lineH
                if (!isBody || kotlin.math.abs(pl.lineH - baseLineHeight) > 0.5f) {
                    offgrid = true
                } else if (!offgrid) {
                    lastBodyBottom = y
                }
                marginsAtTop = false
            }
            if (done.dropCapText != null && pending.size < dcLines) {
                y += (dcLines - pending.size) * lineHeight
                offgrid = true
            }
            commitQuoteBar()
            commitBlockBox()
            val nextSameBox = hasBox && style != null && style.boxId > 0 &&
                styles[index + 1]?.boxId == style.boxId
            if (hasBox && !nextSameBox) {
                y += boxPadBottom
                offgrid = true
            }
            if (style?.breakAfter == true && !continuous) {
                flushPage(start + paragraph.length)
                marginsAtTop = true
                pendingGap = 0f
            } else {
                pendingGap = if (readerGap) paraGap else 0f
            }

            val endOffset = start + paragraph.length
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset < endOffset) {
                emitIllustration(illustrations[imageCursor++])
            }
        }

        while (imageCursor < illustrations.size) {
            emitIllustration(illustrations[imageCursor++])
        }
        while (ruleCursor < rules.size) {
            emitRule(rules[ruleCursor++])
        }
        while (tableCursor < tables.size) {
            emitTable(tables[tableCursor++])
        }
        val finalContentHeight = y + pendingGap
        flushPage()

        if (pages.isEmpty()) {
            pages.add(NativePage(emptyList(), emptyList(), emptyList(), 0, 0))
        }
        return LaidOutChapter(
            pages = pages,
            pagesPerView = pagesPerView,
            pageWidth = pageWidth,
            pageHeight = pageHeight,
            columnGap = columnGap,
            marginLeft = marginLeft,
            marginTop = marginTop,
            vertical = false,
            continuous = continuous,
            contentHeight = if (continuous) finalContentHeight else pageHeight,
        )
    }

    private fun layoutVertical(
        language: BookLanguage,
        chapter: ReaderChapter,
        pageWidth: Float,
        pageHeight: Float,
        marginLeft: Float,
        marginTop: Float,
        bodyPx: Float,
        layout: ReaderLayout,
        generatedRubyByPara: Map<Int, List<ParagraphRuby>> = emptyMap(),
    ): LaidOutChapter {
        val locale = Locale.forLanguageTag(language.tag)
        val paints = HashMap<TextStyleLook, Paint>()
        fun paintFor(look: TextStyleLook): Paint = paints.getOrPut(look) {
            Paint(Paint.ANTI_ALIAS_FLAG).apply {
                textSize = (bodyPx * look.scale).coerceAtLeast(8f)
                typeface = typefaceFor(layout.font, look.bold, look.italic, language, look.family)
                textLocale = locale
            }
        }
        val colStride = bodyPx * layout.effectiveLineSpacing
        val paraGap = if (layout.bookDefaultParagraphSpacing) 0f else bodyPx * layout.effectiveParagraphSpacing
        val imported = chapter.source
        val illustrations = imported?.illustrations.orEmpty()
        val rules = imported?.rules.orEmpty()
        val styles = imported?.paragraphStyles.orEmpty()
        val hasRuby = layout.showRuby && (chapter.rubyByParagraph.values.any { it.isNotEmpty() } || generatedRubyByPara.isNotEmpty())
        val hasEmphasis = styles.values.any { st ->
            st.look.emphasis.isNotEmpty() || st.runs.any { it.look.emphasis.isNotEmpty() }
        }
        val rubyBand = if (hasRuby || hasEmphasis) bodyPx * 0.40f else 0f
        val colGridPitch = colStride + rubyBand
        val scriptCode = EastAsianTypography.scriptLangCode(language)
        val koIndentCode = when (layout.koIndent) {
            KoreanParagraphIndent.None -> 0
            KoreanParagraphIndent.AfterHeading -> 1
            KoreanParagraphIndent.EveryParagraph -> 2
        }
        val hasChapterIndents = styles.values.any { it.ownIndent && kotlin.math.abs(it.indentEm) > 0.05f } ||
            chapter.paragraphs.any { it.startsWith('\u3000') }
        var koParagraphSeen = false
        var koAfterHeading = true

        val pages = mutableListOf<NativePage>()
        var lines = mutableListOf<NativeTextLine>()
        var decorations = mutableListOf<NativeDecoration>()
        var images = mutableListOf<NativePageImage>()
        var boxes = mutableListOf<NativeBlockBox>()
        var colRight = pageWidth
        var maxOffsetSeen = 0
        var pendingGap = 0f
        var marginsAtTop = true
        var carriedBook = 0f
        var offgrid = false
        var lastBodyLeft = pageWidth

        fun flushPage(forceNextOffset: Int? = null) {
            if (lines.isEmpty() && decorations.isEmpty() && images.isEmpty() && boxes.isEmpty()) return
            val start = lines.firstOrNull()?.utf16Start
                ?: images.firstOrNull()?.offset
                ?: forceNextOffset
                ?: maxOffsetSeen
            val end = lines.lastOrNull()?.utf16End ?: start
            pages.add(NativePage(lines, decorations, images, start, end, boxes))
            lines = mutableListOf()
            decorations = mutableListOf()
            images = mutableListOf()
            boxes = mutableListOf()
            colRight = pageWidth
            marginsAtTop = false
            offgrid = false
            lastBodyLeft = pageWidth
        }

        fun snapVerticalGrid(isBody: Boolean) {
            // Vertical layout is single-page (`pagesPerView = 1`): skip aggressive `ceil` grid
            // snapping after headings so subheadings keep uniform spacing without 1-column holes.
            if (isBody) offgrid = false
        }

        var imageCursor = 0
        var ruleCursor = 0

        fun emitIllustration(art: ChapterIllustration) {
            val bmp = art.bitmap
            if (bmp.width <= 0 || bmp.height <= 0) return
            if (colRight < pageWidth) colRight -= pendingGap
            pendingGap = 0f
            val defaultMaxW = pageWidth * if (art.fitPage) 0.92f else 0.68f
            val cssMaxW = when {
                art.width > 0f -> (art.width * bodyPx).coerceAtMost(pageWidth)
                art.widthPct > 0f -> (art.widthPct * pageWidth).coerceIn(bodyPx, pageWidth)
                else -> defaultMaxW
            }
            val cssMaxH = when {
                art.height > 0f -> (art.height * bodyPx).coerceAtMost(pageHeight)
                art.heightPct > 0f -> (art.heightPct * pageHeight).coerceIn(bodyPx, pageHeight)
                else -> pageHeight
            }
            val fitted = fitSize(bmp.width, bmp.height, cssMaxW, cssMaxH)
            val pad = bodyPx * 0.5f
            if (colRight < pageWidth && colRight - pad - fitted.first < 0f) flushPage(art.offset)
            val right = if (colRight == pageWidth) pageWidth else colRight - pad
            val left = (right - fitted.first).coerceAtLeast(0f)
            val top = (pageHeight - fitted.second) / 2f
            val dest = RectF(left, top, left + fitted.first, top + fitted.second)
            val imgOffset = maxOf(art.offset, maxOffsetSeen + if (lines.isEmpty() && pages.isNotEmpty()) 1 else 0)
            images.add(NativePageImage(bmp, dest, imgOffset))
            maxOffsetSeen = maxOf(maxOffsetSeen, imgOffset)
            colRight = left - pad
            offgrid = true
            if (colRight < colStride) flushPage()
        }

        fun emitRule(rule: RuleLayout) {
            val book = maxOf(carriedBook, maxOf((rule.spaceBefore * bodyPx).coerceAtMost(bodyPx * 4f), rule.spaceBeforePct * pageWidth))
            carriedBook = 0f
            val gap = if (colRight < pageWidth) maxOf(pendingGap, book) else if (marginsAtTop) book else 0f
            pendingGap = 0f
            val thickness = rule.thickness * bodyPx
            if (colRight < pageWidth && colRight - gap - thickness < 0f) flushPage()
            val x = colRight - (if (colRight < pageWidth || marginsAtTop) gap else 0f) - thickness / 2f
            val length = when {
                rule.width > 0f -> rule.width * bodyPx
                rule.widthPct > 0f -> rule.widthPct * pageHeight
                else -> pageHeight
            }.coerceAtMost(pageHeight)
            val top = (pageHeight - length) / 2f
            decorations.add(
                NativeDecoration(
                    x, top, x, top + length, isRule = true,
                    thickness = thickness,
                    inkAlpha = if (rule.opacity < 0.999f) rule.opacity else Float.NaN,
                ),
            )
            colRight = x - thickness / 2f
            marginsAtTop = false
            offgrid = true
            koAfterHeading = true
        }

        chapter.forEachParagraph { index, start, paragraph ->
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset <= start) {
                emitIllustration(illustrations[imageCursor++])
            }
            while (ruleCursor < rules.size && rules[ruleCursor].offset <= start) {
                emitRule(rules[ruleCursor++])
            }
            val style = styles[index]
            if (style?.breakBefore == true && (lines.isNotEmpty() || images.isNotEmpty())) {
                flushPage(start)
                marginsAtTop = true
            }
            if (isBlankParagraph(paragraph, style)) {
                if (style != null) carriedBook = maxOf(carriedBook, maxOf((style.spaceBefore * bodyPx).coerceAtMost(bodyPx * 4f), style.spaceBeforePct * pageWidth))
                while (imageCursor < illustrations.size && illustrations[imageCursor].offset < start + paragraph.length) {
                    emitIllustration(illustrations[imageCursor++])
                }
                return@forEachParagraph
            }
            val isHeading = style?.heading == true
            val isQuote = style?.quote == true
            val align = style?.align ?: TextAlign.START
            val look = style?.look ?: TextStyleLook.Plain
            val fontSize = (bodyPx * look.scale).coerceAtLeast(8f)
            val readerGap = style?.readerGap != false
            val step = (if (isHeading || !readerGap) fontSize * 1.45f else colStride * look.scale) + rubyBand
            val isBody = readerGap && !isHeading && !isQuote && align == TextAlign.START &&
                kotlin.math.abs(step - colGridPitch) < 0.5f && kotlin.math.abs(look.scale - 1f) < 0.01f
            val book = maxOf(
                carriedBook,
                maxOf(((style?.spaceBefore ?: 0f) * bodyPx).coerceAtMost(bodyPx * 4f), (style?.spaceBeforePct ?: 0f) * pageWidth),
            )
            if (colRight < pageWidth) colRight -= maxOf(pendingGap, book) else if (marginsAtTop) colRight -= book
            pendingGap = 0f
            carriedBook = 0f
            snapVerticalGrid(isBody)
            val alignCode = when (align) {
                TextAlign.CENTER -> 1
                TextAlign.END -> 2
                TextAlign.START -> 0
            }
            val firstCp = if (paragraph.isNotEmpty()) paragraph.codePointAt(0) else 0
            val firstIndent = if (isHeading || isQuote || style?.listItem == true) {
                0f
            } else {
                NativeTypeset.paraIndentEm(
                    scriptLang = scriptCode,
                    align = alignCode,
                    ownIndent = style?.ownIndent == true,
                    indentEm = style?.indentEm ?: 0f,
                    hasIndents = hasChapterIndents,
                    firstCp = firstCp,
                    koIndent = koIndentCode,
                    prevIsBodyPara = koParagraphSeen && !koAfterHeading,
                ) * fontSize
            }
            if (isHeading) {
                koAfterHeading = true
            } else if (!isQuote && readerGap) {
                koParagraphSeen = true
                koAfterHeading = false
            }
            val hasBox = style != null && (style.background != null || style.borderTop > 0f || style.borderRight > 0f || style.borderBottom > 0f || style.borderLeft > 0f)
            // Logical CSS borders in `vertical-rl`: borderTop = block-start (physical right),
            // borderBottom = block-end (physical left), borderLeft = inline-start (physical top),
            // borderRight = inline-end (physical bottom).
            val hasInlineFrame = style != null && (style.background != null || style.borderLeft > 0f || style.borderRight > 0f)
            val hasBlockStartFrame = style != null && (style.background != null || style.borderTop > 0f)
            val hasBlockEndFrame = style != null && (style.background != null || style.borderBottom > 0f)
            val boxPadV = if (hasInlineFrame) bodyPx * 0.45f else 0f
            val boxPadRight = if (hasBlockStartFrame) (style.padTop * bodyPx).coerceAtLeast(bodyPx * 0.35f) else 0f
            val boxPadLeft = if (hasBlockEndFrame) (style.padBottom * bodyPx).coerceAtLeast(bodyPx * 0.35f) else 0f
            val topPadBase = (if (isQuote) bodyPx * 1.2f else 0f) +
                ((style?.insetStart ?: 0f) * bodyPx).coerceAtMost(pageHeight * 0.3f)
            val bottomPadBase = ((style?.insetEnd ?: 0f) * bodyPx).coerceAtMost(pageHeight * 0.3f)
            val topPad = topPadBase + boxPadV
            val bottomPad = bottomPadBase + boxPadV

            val readings = mergeParagraphReadings(
                paragraph = paragraph,
                bookRuby = chapter.rubyByParagraph[index].orEmpty(),
                generatedRuby = generatedRubyByPara[index],
                layout = layout,
            )

            val spans = style?.runs.orEmpty().filter { it.end > it.start && it.start >= 0 && it.end <= paragraph.length }
            val pieces: List<StyledSpan>? = if (spans.isEmpty()) null else buildList {
                var at = 0
                for (span in spans.sortedBy { it.start }) {
                    if (span.start < at) continue
                    if (span.start > at) add(StyledSpan(at, span.start, look))
                    add(span)
                    at = span.end
                }
                if (at < paragraph.length) add(StyledSpan(at, paragraph.length, look))
            }
            val piecePaints: Array<Paint>? = pieces?.let { list ->
                Array(paragraph.length) { paintFor(look) }.also { arr ->
                    for (piece in list) {
                        val p = paintFor(piece.look)
                        for (k in piece.start until piece.end) arr[k] = p
                    }
                }
            }
            val combineRanges = pieces?.mapNotNull { piece ->
                if (piece.look.combine && piece.end - piece.start in 1..4) piece.start until piece.end else null
            }?.takeIf { it.isNotEmpty() }
            val effectiveKoBreaks = when (style?.wordBreak) {
                1 -> KoreanLineBreaks.Words
                2 -> KoreanLineBreaks.Syllables
                else -> layout.koBreaks
            }
            val keepRanges = buildList<IntRange> {
                for (r in readings) {
                    if (r.end > r.start) add(r.start until r.end)
                }
                for (span in spans) {
                    if (span.look.valign != 0 && span.start > 0 && span.end <= paragraph.length) {
                        val prevStart = Character.offsetByCodePoints(paragraph, span.start, -1)
                        add(prevStart until span.end)
                    }
                }
            }

            val availColH = (pageHeight - topPad - bottomPad).coerceAtLeast(fontSize)
            val composedCols = EastAsianTypography.composeVertical(
                paragraph = paragraph,
                basePaint = paintFor(look),
                em = fontSize,
                availHeight = availColH,
                firstColIndent = firstIndent.coerceAtLeast(-topPad),
                language = language,
                squeezePunct = layout.squeezePunct,
                latinGap = layout.latinGap,
                justify = align == TextAlign.START && !isHeading,
                combineRanges = combineRanges,
                koBreaks = effectiveKoBreaks,
                keep = keepRanges,
                piecePaints = piecePaints,
            )

            // Pre-split any ruby whose base wraps across multiple columns (JLREQ §3.3.7).
            val rubyByCol = Array<MutableList<NativeRubyRun>>(composedCols.size) { ArrayList() }
            if (readings.isNotEmpty() && composedCols.isNotEmpty()) {
                for (pr in readings) {
                    val rs = pr.start
                    val re = pr.end
                    val rt = pr.reading
                    val gen = pr.generated
                    val hits = ArrayList<Triple<Int, Int, Float>>()
                    val spansPerCol = ArrayList<Pair<Int, Int>>()
                    for (ci in composedCols.indices) {
                        val cc = composedCols[ci]
                        if (re > cc.utf16Start && rs < cc.utf16End) {
                            val bs = (rs - cc.utf16Start).coerceAtLeast(0)
                            val be = (re - cc.utf16Start).coerceAtMost(cc.utf16End - cc.utf16Start)
                            val h = (cc.offsets[be] - cc.offsets[bs]).coerceAtLeast(1f)
                            hits.add(Triple(ci, bs, h))
                            spansPerCol.add(bs to be)
                        }
                    }
                    if (hits.size == 1) {
                        val ci = hits[0].first
                        val (bs, be) = spansPerCol[0]
                        rubyByCol[ci].add(NativeRubyRun(bs, be, rt, gen))
                    } else if (hits.size > 1) {
                        val parts = io.github.caocaochan.hanstat.readerbridge.typesetSplitRuby(
                            rt,
                            hits.map { it.third },
                        )
                        for (hi in hits.indices) {
                            val part = parts.getOrNull(hi).orEmpty()
                            if (part.isNotEmpty()) {
                                val ci = hits[hi].first
                                val (bs, be) = spansPerCol[hi]
                                rubyByCol[ci].add(NativeRubyRun(bs, be, part, gen))
                            }
                        }
                    }
                }
            }

            // Vertical pagination: heading keep-with-next (CLREQ §7.1.3) and orphan avoidance.
            if (isHeading && colRight < pageWidth) {
                var nextColsNeeded = 1
                var nextGap = if (readerGap) paraGap else 0f
                for (ni in (index + 1) until chapter.paragraphs.size) {
                    val np = chapter.paragraphs[ni]
                    val ns = styles[ni]
                    if (isBlankParagraph(np, ns)) continue
                    val nBook = if (ns != null) maxOf((ns.spaceBefore * bodyPx).coerceAtMost(bodyPx * 4f), ns.spaceBeforePct * pageWidth) else 0f
                    nextGap = maxOf(nextGap, nBook)
                    if (ns?.heading != true) {
                        val nFont = (bodyPx * (ns?.look?.scale ?: 1f)).coerceAtLeast(8f)
                        val estColChars = (pageHeight / (nFont * 1.04f)).coerceAtLeast(1f)
                        if (np.length > estColChars * 0.85f) nextColsNeeded = 2
                    }
                    break
                }
                val headingTotal = boxPadRight + composedCols.size * step + boxPadLeft + nextGap + nextColsNeeded * colGridPitch
                if (colRight - headingTotal < 0f) flushPage(start)
            } else if (composedCols.size >= 2 && colRight < pageWidth * 0.35f) {
                if (colRight - boxPadRight - step * 2f < 0f) flushPage(start)
            }

            if (hasBox) colRight -= boxPadRight
            var boxRightOnPage = Float.NaN
            var boxLeftOnPage = Float.NaN
            var boxStartEmitted = false
            fun commitVerticalBox() {
                if (hasBox && !boxRightOnPage.isNaN() && boxRightOnPage > boxLeftOnPage) {
                    val topOnlyDivider = hasBlockStartFrame && !hasBlockEndFrame && !hasInlineFrame
                    boxes.add(
                        NativeBlockBox(
                            left = (boxLeftOnPage - boxPadLeft).coerceAtLeast(0f),
                            top = topPadBase,
                            right = (boxRightOnPage + boxPadRight).coerceAtMost(pageWidth),
                            bottom = (pageHeight - bottomPadBase).coerceAtLeast(topPadBase + bodyPx),
                            backgroundArgb = style.background,
                            borderColorArgb = style.borderColor,
                            borderTop = style.borderLeft * bodyPx,
                            borderRight = if (topOnlyDivider && boxStartEmitted) 0f else style.borderTop * bodyPx,
                            borderBottom = style.borderRight * bodyPx,
                            borderLeft = style.borderBottom * bodyPx,
                            radius = style.borderRadius * bodyPx,
                        ),
                    )
                    boxStartEmitted = true
                }
                boxRightOnPage = Float.NaN
                boxLeftOnPage = Float.NaN
            }

            for (colIdx in composedCols.indices) {
                val cc = composedCols[colIdx]
                val wouldWidow = colRight < pageWidth && colIdx == composedCols.size - 2 &&
                    composedCols.size >= 3 && colRight - step >= 0f && colRight - step * 2f < 0f
                if (colRight < pageWidth && (colRight - step < 0f || wouldWidow)) {
                    commitVerticalBox()
                    flushPage(start + cc.utf16Start)
                    if (hasBox) colRight -= boxPadRight
                }
                val colStart = cc.utf16Start
                val cursor = cc.utf16End
                val colY = cc.height
                val colText = paragraph.substring(colStart, cursor)
                val colTopBase = (topPad + if (colIdx == 0) firstIndent else 0f).coerceAtLeast(0f)
                val colRuby = rubyByCol[colIdx]
                val colRuns = pieces?.mapNotNull { piece ->
                    val s = maxOf(piece.start, colStart)
                    val e = minOf(piece.end, cursor)
                    if (e <= s) return@mapNotNull null
                    NativeStyleRun(
                        start = s - colStart,
                        end = e - colStart,
                        fontSize = (bodyPx * piece.look.scale).coerceAtLeast(8f),
                        bold = piece.look.bold,
                        italic = piece.look.italic,
                        alpha = piece.look.opacity,
                        letterSpacing = piece.look.letterSpacing,
                        colorArgb = piece.look.color,
                        backgroundArgb = piece.look.background,
                        underline = piece.look.underline,
                        underlineWavy = piece.look.underlineWavy,
                        strike = piece.look.strike,
                        emphasis = piece.look.emphasis,
                        emphasisColorArgb = piece.look.emphasisColor,
                        emphasisUnder = piece.look.emphasisUnder,
                        emphasisLeft = piece.look.emphasisLeft,
                        valign = piece.look.valign,
                        family = piece.look.family,
                        combine = piece.look.combine,
                        smallCaps = piece.look.smallCaps,
                    )
                }
                val startY = when (align) {
                    TextAlign.CENTER -> topPad + ((pageHeight - topPad - bottomPad - colY) * 0.5f).coerceAtLeast(0f)
                    TextAlign.END -> (pageHeight - bottomPad - colY).coerceAtLeast(topPad)
                    TextAlign.START -> colTopBase
                }
                val centerX = colRight - rubyBand - fontSize * 0.55f
                lines.add(
                    NativeTextLine(
                        text = colText,
                        utf16Start = start + colStart,
                        utf16End = start + cursor,
                        x = centerX,
                        y = startY,
                        baseline = centerX,
                        width = fontSize,
                        height = colY,
                        fontSize = fontSize,
                        bold = look.bold,
                        muted = isQuote,
                        vertical = true,
                        ruby = colRuby,
                        charOffsets = cc.offsets,
                        italic = look.italic,
                        alpha = look.opacity,
                        runs = colRuns,
                        colorArgb = look.color,
                        underline = look.underline,
                        underlineWavy = look.underlineWavy,
                        strike = look.strike,
                        emphasis = look.emphasis,
                        emphasisColorArgb = look.emphasisColor,
                        emphasisUnder = look.emphasisUnder,
                        emphasisLeft = look.emphasisLeft,
                        valign = look.valign,
                        family = look.family,
                        verticalCenterOffsets = cc.centerOffsets,
                        verticalSideways = cc.sideways,
                        verticalAcross = cc.across,
                    ),
                )
                if (hasBox) {
                    if (boxRightOnPage.isNaN()) boxRightOnPage = colRight
                    boxLeftOnPage = colRight - step
                }
                maxOffsetSeen = maxOf(maxOffsetSeen, start + cursor)
                colRight -= step
                if (!isBody) {
                    offgrid = true
                } else if (!offgrid) {
                    lastBodyLeft = colRight
                }
                marginsAtTop = false
            }
            commitVerticalBox()
            if (hasBox) {
                colRight -= boxPadLeft
                offgrid = true
            }
            if (style?.breakAfter == true) {
                flushPage(start + paragraph.length)
                marginsAtTop = true
                pendingGap = 0f
            } else {
                pendingGap = if (readerGap) paraGap else 0f
            }
            val endOffset = start + paragraph.length
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset < endOffset) {
                emitIllustration(illustrations[imageCursor++])
            }
        }

        while (imageCursor < illustrations.size) emitIllustration(illustrations[imageCursor++])
        while (ruleCursor < rules.size) emitRule(rules[ruleCursor++])
        flushPage()
        if (pages.isEmpty()) pages.add(NativePage(emptyList(), emptyList(), emptyList(), 0, 0))

        return LaidOutChapter(
            pages = pages,
            pagesPerView = 1,
            pageWidth = pageWidth,
            pageHeight = pageHeight,
            columnGap = 0f,
            marginLeft = marginLeft,
            marginTop = marginTop,
            vertical = true,
        )
    }

    /**
     * A blank text paragraph (only spaces, often U+3000: the blank lines books put between paragraphs)
     * takes no room, as on the desktop: the reader's paragraph spacing stands in for it.
     */
    private fun isBlankParagraph(paragraph: String, style: ParagraphLayout?): Boolean =
        style?.readerGap != false && paragraph.all { it.isWhitespace() || it == '\u3000' || it == '\u00A0' }

    private fun cumulativeOffsets(widths: FloatArray): FloatArray {
        val out = FloatArray(widths.size + 1)
        var acc = 0f
        for (i in widths.indices) {
            acc += widths[i]
            out[i + 1] = acc
        }
        return out
    }

    private fun fitSize(srcW: Int, srcH: Int, maxW: Float, maxH: Float): Pair<Float, Float> {
        val scale = min(maxW / srcW.coerceAtLeast(1), maxH / srcH.coerceAtLeast(1))
        return (srcW * scale) to (srcH * scale)
    }

    private fun fitCenterRect(srcW: Int, srcH: Int, maxW: Float, maxH: Float, ox: Float, oy: Float): RectF {
        val (w, h) = fitSize(srcW, srcH, maxW, maxH)
        val left = ox + (maxW - w) / 2f
        val top = oy + (maxH - h) / 2f
        return RectF(left, top, left + w, top + h)
    }
}
