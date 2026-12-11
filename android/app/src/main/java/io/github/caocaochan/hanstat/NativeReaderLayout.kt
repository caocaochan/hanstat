package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import io.github.caocaochan.hanstat.readerbridge.TextAlign
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.min

internal data class NativeRubyRun(
    val baseStart: Int,
    val baseEnd: Int,
    val reading: String,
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
    val strike: Boolean = false,
    val emphasis: String = "",
    val emphasisColorArgb: Int? = null,
    val emphasisUnder: Boolean = false,
    val valign: Int = 0,
    val family: Int = 0,
    val combine: Boolean = false,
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
    val strike: Boolean = false,
    val emphasis: String = "",
    val emphasisColorArgb: Int? = null,
    val emphasisUnder: Boolean = false,
    val valign: Int = 0,
    val family: Int = 0,
    /**
     * Vertical-mode per-UTF-16-unit glyph center offset from cell top (`naturalCell * 0.5f - sqT`)
     * when vertical punctuation squeeze, CJK–Latin spacing, or justification adjusted the column.
     * Null when every glyph sits centered in `[charOffsets[i], charOffsets[i + len]]`.
     */
    val verticalCenterOffsets: FloatArray? = null,
) {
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

private const val SQUEEZE_OPEN = "（｛［〔《「『〈【‘“〖〘"
private const val SQUEEZE_CLOSE = "」』）》】〕〉’”］｝〗〙。，、；：．！？"

/**
 * Punctuation squeeze as the desktop reader does it (`src/reader/layout.rs` `punct_class` and the
 * CLREQ 6.3.2.2 pass): a mark is squeezable when the font draws its ink in one half of the cell
 * (closing marks to the left, opening to the right; Traditional fonts centre 。，, so they don't
 * squeeze), and of two adjacent squeezable marks the first's trailing (closing) or the second's
 * leading (opening) blank goes. Chinese only; Korean keeps its proportional marks. Pairs the
 * platform already compressed while shaping (Android 15+) are left alone, so this only acts where
 * the system doesn't.
 */
internal object PunctuationSqueeze {
    private data class Key(val typeface: Typeface?, val bold: Boolean, val locale: Locale?, val ch: Char)

    /** Blank that can go, as a fraction of the font size; NaN = none. Keyed by locale too: a font's
     *  Traditional forms centre 。， where its Simplified ones sit them in a corner. */
    private val rooms = HashMap<Key, Float>()
    private val bounds = android.graphics.Rect()

    private fun room(paint: Paint, ch: Char, open: Boolean): Float {
        val key = Key(paint.typeface, paint.isFakeBoldText, paint.textLocale, ch)
        val fraction = synchronized(rooms) { rooms[key] } ?: run {
            val probe = Paint(paint).apply { textSize = 200f }
            val cell = probe.measureText(ch.toString())
            probe.getTextBounds(ch.toString(), 0, 1, bounds)
            val f = when {
                bounds.isEmpty || cell < 200f * 0.8f -> Float.NaN
                open && bounds.left >= cell * 0.42f -> min(bounds.left.toFloat(), cell * 0.5f) / 200f
                !open && bounds.right <= cell * 0.58f -> min(cell - bounds.right, cell * 0.5f) / 200f
                else -> Float.NaN
            }.let { if (it.isNaN() || it <= 0.2f) Float.NaN else it }
            synchronized(rooms) { rooms[key] = f }
            f
        }
        return if (fraction.isNaN()) 0f else fraction * paint.textSize
    }

    /**
     * Adjusts [widths] (per UTF-16 unit, from `getTextWidths`) for CLREQ/KLREQ punctuation squeeze
     * and CLREQ 6.3.3 quarter-em Latin/digit spacing, returning the draw pieces `(starts, shifts)`
     * for [NativeTextLine], or null when nothing changed.
     */
    fun apply(
        text: String,
        widths: FloatArray,
        paint: Paint,
        korean: Boolean = false,
        squeezePunct: Boolean = true,
        latinGap: Boolean = false,
        squeezeLineStart: Boolean = false,
        squeezeLineEnd: Boolean = false,
    ): Pair<IntArray, FloatArray>? {
        if (text.length < 2) return null
        var left: FloatArray? = null
        var right: FloatArray? = null
        var extraGap: FloatArray? = null
        if (squeezePunct) {
            if (korean) {
                // Line-start opening punctuation push-in (CLREQ 6.3.2.1): trim leading half-cell blank.
                if (squeezeLineStart && text.isNotEmpty() && text[0] in SQUEEZE_OPEN) {
                    val room0 = room(paint, text[0], true)
                    if (room0 > 0f && widths[0] >= paint.measureText(text[0].toString()) * 0.95f) {
                        val l = left ?: FloatArray(text.length).also { left = it }
                        l[0] = room0
                    }
                }
                // Line-end closing punctuation trim (CLREQ 6.3.2.1) on wrapped non-final lines.
                val lastIdx = text.lastIndex
                if (squeezeLineEnd && lastIdx >= 0 && text[lastIdx] in SQUEEZE_CLOSE) {
                    val roomLast = room(paint, text[lastIdx], false)
                    if (roomLast > 0f && widths[lastIdx] >= paint.measureText(text[lastIdx].toString()) * 0.95f) {
                        val r = right ?: FloatArray(text.length).also { right = it }
                        if (r[lastIdx] == 0f) r[lastIdx] = roomLast
                    }
                }
                for (i in 1 until text.length) {
                    val a = text[i - 1]
                    val b = text[i]
                    val aBracket = a in SQUEEZE_OPEN || a in SQUEEZE_CLOSE
                    val bBracket = b in SQUEEZE_OPEN || b in SQUEEZE_CLOSE
                    if (!(aBracket && bBracket) && a != '·' && b != '·') continue
                    val aOpen = a in SQUEEZE_OPEN
                    val aClose = a in SQUEEZE_CLOSE
                    val bOpen = b in SQUEEZE_OPEN
                    val roomA = if (aClose || aOpen) room(paint, a, aOpen) else 0f
                    val roomB = if (bOpen) room(paint, b, true) else 0f
                    if (roomA > 0f && aClose && widths[i - 1] >= paint.measureText(a.toString()) * 0.95f) {
                        val r = right ?: FloatArray(text.length).also { right = it }
                        if (r[i - 1] == 0f) r[i - 1] = roomA
                    } else if (roomB > 0f && bOpen && widths[i] >= paint.measureText(b.toString()) * 0.95f) {
                        val l = left ?: FloatArray(text.length).also { left = it }
                        if (l[i] == 0f) l[i] = roomB
                    }
                }
            } else {
                // Line-start opening punctuation push-in (CLREQ 6.3.2.1): trim leading half-cell blank.
                if (squeezeLineStart && text.isNotEmpty() && text[0] in SQUEEZE_OPEN) {
                    val room0 = room(paint, text[0], true)
                    if (room0 > 0f && widths[0] >= paint.measureText(text[0].toString()) * 0.95f) {
                        val l = left ?: FloatArray(text.length).also { left = it }
                        l[0] = room0
                    }
                }
                // Line-end closing punctuation trim (CLREQ 6.3.2.1) on wrapped non-final lines.
                val lastIdx = text.lastIndex
                if (squeezeLineEnd && lastIdx >= 0 && text[lastIdx] in SQUEEZE_CLOSE) {
                    val roomLast = room(paint, text[lastIdx], false)
                    if (roomLast > 0f && widths[lastIdx] >= paint.measureText(text[lastIdx].toString()) * 0.95f) {
                        val r = right ?: FloatArray(text.length).also { right = it }
                        if (r[lastIdx] == 0f) r[lastIdx] = roomLast
                    }
                }
                for (i in 1 until text.length) {
                    val a = text[i - 1]
                    val b = text[i]
                    val aClose = a in SQUEEZE_CLOSE
                    val aOpen = !aClose && a in SQUEEZE_OPEN
                    val bClose = b in SQUEEZE_CLOSE
                    val bOpen = !bClose && b in SQUEEZE_OPEN
                    if (!(aClose || aOpen) || !(bClose || bOpen)) continue
                    val roomA = room(paint, a, aOpen)
                    val roomB = room(paint, b, bOpen)
                    if (roomA <= 0f || roomB <= 0f) continue
                    // Android 15+ already compresses such pairs when shaping (seen on the Pixel, Android 17:
                    // 。」 measure half a cell each): leave those as the system draws them.
                    if (widths[i - 1] < paint.measureText(a.toString()) * 0.95f || widths[i] < paint.measureText(b.toString()) * 0.95f) continue
                    val l = left ?: FloatArray(text.length).also { left = it }
                    val r = right ?: FloatArray(text.length).also { right = it }
                    if (aClose && r[i - 1] == 0f) {
                        r[i - 1] = roomA
                    } else if (bOpen && l[i] == 0f) {
                        l[i] = roomB
                    }
                }
            }
        }
        if (latinGap) {
            val gap = paint.textSize * 0.25f
            for (i in 1 until text.length) {
                val a = text[i - 1]
                val b = text[i]
                if ((isCjkIdeographOrHangul(a) && isAsciiLatinOrDigit(b)) ||
                    (isAsciiLatinOrDigit(a) && isCjkIdeographOrHangul(b))
                ) {
                    val g = extraGap ?: FloatArray(text.length).also { extraGap = it }
                    g[i - 1] += gap
                }
            }
        }
        if (left == null && right == null && extraGap == null) return null
        val l = left ?: FloatArray(text.length)
        val r = right ?: FloatArray(text.length)
        val g = extraGap ?: FloatArray(text.length)
        val starts = ArrayList<Int>()
        val shifts = ArrayList<Float>()
        starts += 0; shifts += 0f
        for (i in text.indices) {
            widths[i] = (widths[i] - l[i] - r[i] + g[i]).coerceAtLeast(0f)
            if (i > 0 && (l[i] > 0f || r[i - 1] > 0f || g[i - 1] > 0f)) {
                if (starts.last() == i) shifts[shifts.lastIndex] = l[i] else { starts += i; shifts += l[i] }
            }
        }
        if (l[0] > 0f) shifts[0] = l[0]
        return starts.toIntArray() to shifts.toFloatArray()
    }

    private fun isCjkIdeographOrHangul(c: Char): Boolean {
        val code = c.code
        return code in 0x4E00..0x9FFF || code in 0x3400..0x4DBF || code in 0xAC00..0xD7A3
    }

    private fun isAsciiLatinOrDigit(c: Char): Boolean =
        c in 'A'..'Z' || c in 'a'..'z' || c in '0'..'9'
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
)

internal data class NativePageImage(
    val bitmap: Bitmap,
    val dest: RectF,
    val offset: Int,
)

internal data class NativePage(
    val lines: List<NativeTextLine>,
    val decorations: List<NativeDecoration>,
    val images: List<NativePageImage>,
    val startOffset: Int,
    val endOffset: Int,
    val boxes: List<NativeBlockBox> = emptyList(),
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
        if (end <= start) return ""
        val sb = StringBuilder()
        var lastEnd = -1
        for (page in pages) {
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
        val fontWeightBoost: Boolean,
    )

    @Volatile
    var einkFontWeightBoost: Boolean = false

    private val cache = LinkedHashMap<CacheKey, LaidOutChapter>(8, 0.75f, true)
    private val boostedCache = HashMap<Pair<Typeface, Boolean>, Typeface>()

    private fun maybeBoost(base: Typeface, bold: Boolean, italic: Boolean): Typeface {
        if (!einkFontWeightBoost || bold) return base
        return synchronized(boostedCache) {
            boostedCache.getOrPut(base to italic) { Typeface.create(base, 550, italic) }
        }
    }

    /** The reader's typeface: the family chosen for the book's script, else the system's. */
    fun typefaceFor(font: ReaderFont, bold: Boolean, language: BookLanguage): Typeface =
        maybeBoost(ReaderTypefaces.typeface(font, bold, language), bold, italic = false)

    private val italicCache = HashMap<Typeface, Typeface>()

    /** As [typefaceFor]; italic is the font's own or slanted by the system when it has none. */
    fun typefaceFor(font: ReaderFont, bold: Boolean, italic: Boolean, language: BookLanguage, cssFamily: Int = 0): Typeface {
        val base = ReaderTypefaces.typefaceForCssFamily(cssFamily, font, bold, language)
        if (!italic) return maybeBoost(base, bold, italic = false)
        if (einkFontWeightBoost && !bold) return maybeBoost(base, bold = false, italic = true)
        return synchronized(italicCache) {
            italicCache.getOrPut(base) { Typeface.create(base, if (bold) Typeface.BOLD_ITALIC else Typeface.ITALIC) }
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
        fontWeightBoost = einkFontWeightBoost,
    )

    fun cachedLayout(
        language: BookLanguage,
        chapter: ReaderChapter,
        fullPageBitmap: Bitmap?,
        widthPx: Int,
        heightPx: Int,
        fontScale: Float,
        layout: ReaderLayout,
    ): LaidOutChapter? {
        val key = cacheKey(language, chapter, fullPageBitmap, widthPx, heightPx, fontScale, layout)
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
    ): LaidOutChapter {
        val key = cacheKey(language, chapter, fullPageBitmap, widthPx, heightPx, fontScale, layout)
        synchronized(cache) {
            cache[key]?.let { return it }
        }
        val built = computeLayout(language, chapter, fullPageBitmap, widthPx, heightPx, density, fontScale, layout)
        val maxEntries = if (BuildConfig.EREADER_BUILD) 2 else 8
        synchronized(cache) {
            cache[key] = built
            while (cache.size > maxEntries) {
                val oldest = cache.keys.firstOrNull() ?: break
                cache.remove(oldest)
            }
        }
        return built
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
                vertical = false,
                continuous = layout.continuousScroll && !layout.vertical,
                contentHeight = dest.bottom.coerceAtLeast(availH * 0.5f),
            )
        }

        val continuous = layout.continuousScroll && !layout.vertical
        val widthDp = widthPx / density
        val spreadMinDp = maxOf(720f, ceil(32f * layout.fontSize * fontScale) + 48f + 2f * layout.effectiveMarginH)
        val useSpread = layout.spread && !layout.vertical && !continuous && widthDp >= spreadMinDp
        val pagesPerView = if (useSpread) 2 else 1
        val maxContentW = when {
            layout.effectiveMaxLineWidthDp > 0 && !useSpread -> layout.effectiveMaxLineWidthDp * density
            useSpread -> 86f * 16f * density
            else -> 46f * 16f * density
        }
        val contentW = min(availW, maxContentW)
        val marginLeft = ((widthPx - contentW) / 2f).coerceAtLeast(marginH)
        val columnGap = if (useSpread) 48f * density else 0f
        val pageWidth = ((contentW - columnGap) / pagesPerView).coerceAtLeast(1f)
        val pageHeight = availH

        return if (layout.vertical) {
            layoutVertical(language, chapter, pageWidth, pageHeight, marginLeft, marginV, bodyPx, layout)
        } else {
            layoutHorizontal(language, chapter, pagesPerView, pageWidth, pageHeight, columnGap, marginLeft, marginV, bodyPx, layout, continuous)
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
    ): LaidOutChapter {
        val locale = Locale.forLanguageTag(language.tag)
        // One Paint per look the book's CSS asks for (size, weight, slant, letter spacing).
        val paints = HashMap<TextStyleLook, Paint>()
        fun paintFor(look: TextStyleLook): Paint = paints.getOrPut(look) {
            Paint(Paint.ANTI_ALIAS_FLAG).apply {
                textSize = (bodyPx * look.scale).coerceAtLeast(8f)
                typeface = typefaceFor(layout.font, look.bold, look.italic, language, look.family)
                textLocale = locale
                letterSpacing = look.letterSpacing
            }
        }
        val titlePx = bodyPx * 0.78f
        val titlePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = titlePx
            typeface = typefaceFor(layout.font, bold = false, language)
            textLocale = locale
        }

        val baseLineHeight = bodyPx * layout.effectiveLineSpacing
        val paraGap = if (layout.bookDefaultParagraphSpacing) 0f else bodyPx * layout.effectiveParagraphSpacing
        val rubyExtra = bodyPx * 0.34f

        val pages = mutableListOf<NativePage>()
        var lines = mutableListOf<NativeTextLine>()
        var decorations = mutableListOf<NativeDecoration>()
        var images = mutableListOf<NativePageImage>()
        var boxes = mutableListOf<NativeBlockBox>()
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
        var koParagraphSeen = false
        var koAfterHeading = true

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
            if (!isBody || baseLineHeight <= 0f) return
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
        val styles = imported?.paragraphStyles.orEmpty()
        var imageCursor = 0
        var ruleCursor = 0

        fun emitIllustration(art: ChapterIllustration) {
            val bmp = art.bitmap
            if (bmp.width <= 0 || bmp.height <= 0) return
            if (y > 0f) y += pendingGap
            pendingGap = 0f
            val defaultMaxH = pageHeight * if (art.fitPage) (if (continuous) 0.85f else 0.92f) else 0.68f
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
            val pad = bodyPx * 0.5f
            if (!continuous && y > 0f && y + pad + fitted.second > pageHeight) {
                flushPage(art.offset)
            }
            val top = if (y == 0f) 0f else y + pad
            val left = when (art.floatSide) {
                1 -> 0f
                2 -> (pageWidth - fitted.first).coerceAtLeast(0f)
                else -> (pageWidth - fitted.first) / 2f
            }
            val dest = RectF(left, top, left + fitted.first, top + fitted.second)
            val imgOffset = maxOf(art.offset, maxOffsetSeen + if (lines.isEmpty() && pages.isNotEmpty()) 1 else 0)
            images.add(NativePageImage(bmp, dest, imgOffset))
            maxOffsetSeen = maxOf(maxOffsetSeen, imgOffset)
            y = dest.bottom + pad
            marginsAtTop = false
            offgrid = true
            if (!continuous && y >= pageHeight - bodyPx * 0.5f) {
                flushPage()
            }
        }

        fun emitIllustrationsWithin(endOffset: Int) {
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset < endOffset) {
                emitIllustration(illustrations[imageCursor++])
            }
        }

        /** Side insets in px, at most 40% of the page together. */
        fun insets(start: Float, end: Float): Pair<Float, Float> {
            val l = start.coerceAtLeast(0f) * bodyPx
            val r = end.coerceAtLeast(0f) * bodyPx
            val limit = pageWidth * 0.4f
            return if (l + r <= limit) l to r else (l * limit / (l + r)) to (r * limit / (l + r))
        }

        fun emitRule(rule: RuleLayout) {
            val book = maxOf(rule.spaceBefore * bodyPx, rule.spaceBeforePct * pageWidth)
            val thickness = rule.thickness * bodyPx
            val gap = maxOf(book, carriedBook).let { if (y > 0f) maxOf(pendingGap, it) else if (marginsAtTop) it else 0f }
            if (!continuous && y > 0f && y + gap + thickness > pageHeight) flushPage()
            spaceBefore(book)
            val (insetL, insetR) = insets(rule.insetStart, rule.insetEnd)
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

        chapter.forEachParagraph { index, start, paragraph ->
            while (imageCursor < illustrations.size && illustrations[imageCursor].offset <= start) {
                emitIllustration(illustrations[imageCursor++])
            }
            while (ruleCursor < rules.size && rules[ruleCursor].offset <= start) {
                emitRule(rules[ruleCursor++])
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
                if (style != null) carriedBook = maxOf(carriedBook, style.spaceBefore * bodyPx, style.spaceBeforePct * pageWidth)
                emitIllustrationsWithin(start + paragraph.length)
                return@forEachParagraph
            }
            val isHeading = style?.heading == true
            val isQuote = style?.quote == true
            val align = style?.align ?: TextAlign.START
            val indent = if (style != null) style.indent else true
            val look = style?.look ?: TextStyleLook.Plain
            val readerGap = style?.readerGap != false
            val paint = paintFor(look)
            val fm = paint.fontMetrics
            val fontSize = paint.textSize
            // Text paragraphs keep the reader's line spacing; headings and other blocks take the book's.
            val lineFactor = when {
                style != null && style.lineHeight > 0f && !readerGap -> style.lineHeight.coerceIn(1f, 3f)
                isHeading -> 1.45f
                else -> layout.effectiveLineSpacing
            }
            val lineHeight = fontSize * lineFactor
            val hasBox = style != null && (style.background != null || style.borderTop > 0f || style.borderRight > 0f || style.borderBottom > 0f || style.borderLeft > 0f)
            val boxPadH = if (hasBox) bodyPx * 0.45f else 0f
            val boxPadTop = if (hasBox) (style.padTop * bodyPx).coerceAtLeast(bodyPx * 0.3f) else 0f
            val boxPadBottom = if (hasBox) (style.padBottom * bodyPx).coerceAtLeast(bodyPx * 0.3f) else 0f
            val (insetL, insetR) = insets(style?.insetStart ?: 0f, style?.insetEnd ?: 0f)
            val quoteLeft = if (isQuote) bodyPx * 1.6f else 0f
            val leftEdge = insetL + quoteLeft + boxPadH
            val availLineW = (pageWidth - leftEdge - insetR - boxPadH).coerceAtLeast(fontSize * 2f)
            val firstIndent = when {
                isHeading || isQuote || align != TextAlign.START -> 0f
                language == BookLanguage.Korean && style?.indent == false -> when (layout.koIndent) {
                    KoreanParagraphIndent.None -> 0f
                    KoreanParagraphIndent.EveryParagraph -> fontSize
                    KoreanParagraphIndent.AfterHeading -> if (koParagraphSeen && !koAfterHeading) fontSize else 0f
                }
                indent -> if (language == BookLanguage.Korean) fontSize else bodyPx * 2f
                else -> 0f
            }
            if (isHeading) {
                koAfterHeading = true
            } else if (!isQuote && readerGap) {
                koParagraphSeen = true
                koAfterHeading = false
            }
            // CSS letter spacing also follows the last character; centring goes by the ink.
            val trailing = (look.letterSpacing * fontSize).coerceAtLeast(0f)

            val readings = if (layout.showRuby) {
                chapter.rubyByParagraph[index].orEmpty().mapNotNull { r ->
                    val off = r.offset ?: paragraph.indexOf(r.base).takeIf { it >= 0 }
                    if (off != null) Triple(off, off + r.base.length, r.reading) else null
                }
            } else emptyList()

            // Inline runs in other looks: the paragraph cut into (start, end, look) pieces, measured once.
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
            val allWidths: FloatArray? = pieces?.let { list ->
                FloatArray(paragraph.length).also { out ->
                    for (piece in list) {
                        val w = FloatArray(piece.end - piece.start)
                        paintFor(piece.look).getTextWidths(paragraph, piece.start, piece.end, w)
                        w.copyInto(out, piece.start)
                    }
                }
            }
            val piecePaints: Array<Paint>? = pieces?.let { list ->
                Array(paragraph.length) { paint }.also { arr ->
                    for (piece in list) {
                        val p = paintFor(piece.look)
                        for (k in piece.start until piece.end) arr[k] = p
                    }
                }
            }
            val styleBoundaries: BooleanArray? = pieces?.let { list ->
                BooleanArray(paragraph.length).also { b ->
                    for (piece in list) {
                        if (piece.start in 1 until paragraph.length) b[piece.start] = true
                    }
                }
            }
            val rawWidths = allWidths ?: FloatArray(paragraph.length).also { paint.getTextWidths(paragraph, it) }
            val effectiveIndent = if (paragraph.startsWith('\u3000')) 0f else firstIndent
            val justifyParagraph = align == TextAlign.START && !isHeading

            // Compose the paragraph with optimal Knuth–Plass backward DP, pre-wrap optical
            // punctuation squeeze, CJK–Latin quarter-em spacing, and full East Asian / Korean
            // justification (matching desktop `src/desktop/typography.rs`).
            val composedLines = EastAsianTypography.composeHorizontal(
                paragraph = paragraph,
                rawWidths = rawWidths,
                basePaint = paint,
                em = fontSize,
                availWidth = availLineW,
                firstLineIndent = effectiveIndent,
                korean = language == BookLanguage.Korean,
                squeezePunct = layout.squeezePunct,
                latinGap = layout.latinGap,
                justify = justifyParagraph,
                koBreaks = layout.koBreaks,
                piecePaints = piecePaints,
                styleBoundaries = styleBoundaries,
            )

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
            )

            val pending = ArrayList<PendingLine>(composedLines.size)
            for (lineIdx in composedLines.indices) {
                val cl = composedLines[lineIdx]
                val cursor = cl.utf16Start
                val lineEnd = cl.utf16End
                val lineText = paragraph.substring(cursor, lineEnd)
                val indentNow = if (lineIdx == 0) effectiveIndent else 0f
                var sizeRatio = 1f
                val lineRuns: List<NativeStyleRun>? = pieces?.mapNotNull { piece ->
                    val s = maxOf(piece.start, cursor)
                    val e = minOf(piece.end, lineEnd)
                    if (e <= s) return@mapNotNull null
                    val p = paintFor(piece.look)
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
                        strike = piece.look.strike,
                        emphasis = piece.look.emphasis,
                        emphasisColorArgb = piece.look.emphasisColor,
                        emphasisUnder = piece.look.emphasisUnder,
                        valign = piece.look.valign,
                        family = piece.look.family,
                        combine = piece.look.combine,
                    )
                }
                val lineW = cl.width
                val inkW = if (lineEnd == paragraph.length) (lineW - trailing).coerceAtLeast(0f) else lineW
                val lineRuby = if (readings.isEmpty()) emptyList() else readings.mapNotNull { (rs, re, rt) ->
                    if (re > cursor && rs < lineEnd) {
                        NativeRubyRun(
                            baseStart = (rs - cursor).coerceAtLeast(0),
                            baseEnd = (re - cursor).coerceAtMost(lineText.length),
                            reading = rt,
                        )
                    } else null
                }
                val topPad = if (lineRuby.isNotEmpty() || look.emphasis.isNotEmpty() || lineRuns?.any { it.emphasis.isNotEmpty() } == true) rubyExtra else 0f
                val ownH = lineHeight * sizeRatio
                val totalH = ownH + topPad
                val x = leftEdge + when (align) {
                    TextAlign.CENTER -> ((availLineW - inkW) / 2f).coerceAtLeast(0f)
                    TextAlign.END -> (availLineW - inkW).coerceAtLeast(0f)
                    TextAlign.START -> indentNow
                }
                val ascent = fm.ascent * sizeRatio
                val descent = fm.descent * sizeRatio
                val baselineOffset = topPad + ((ownH - (descent - ascent)) / 2f).coerceAtLeast(0f) - ascent
                pending.add(
                    PendingLine(
                        text = lineText,
                        localStart = cursor,
                        localEnd = lineEnd,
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
                    ),
                )
            }

            val isBody = readerGap && !isHeading && !isQuote && !hasBox &&
                align == TextAlign.START &&
                kotlin.math.abs(lineHeight - baseLineHeight) < 0.5f &&
                kotlin.math.abs(look.scale - 1f) < 0.01f

            val book = maxOf(carriedBook, if (style != null) maxOf(style.spaceBefore * bodyPx, style.spaceBeforePct * pageWidth) else 0f)
            if (!continuous && isHeading && y > 0f) {
                val headingTotal = maxOf(pendingGap, book) + pending.sumOf { it.lineH.toDouble() }.toFloat() + bodyPx * 0.6f + baseLineHeight
                if (y + headingTotal > pageHeight) flushPage(start)
            } else if (!continuous && pending.size >= 2 && y > pageHeight * 0.65f) {
                // Orphan avoidance: don't leave a lone first line of a multi-line paragraph at page bottom.
                val firstTwoH = maxOf(pendingGap, book) + boxPadTop + pending[0].lineH + pending[1].lineH
                if (y + firstTwoH > pageHeight) flushPage(start)
            }
            spaceBefore(book)
            snapToGrid(isBody)
            if (hasBox) y += boxPadTop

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
                if (hasBox && !boxTopOnPage.isNaN() && boxBottomOnPage > boxTopOnPage) {
                    boxes.add(
                        NativeBlockBox(
                            left = insetL,
                            top = (boxTopOnPage - boxPadTop).coerceAtLeast(0f),
                            right = (pageWidth - insetR).coerceAtLeast(insetL + bodyPx),
                            bottom = boxBottomOnPage + boxPadBottom,
                            backgroundArgb = style.background,
                            borderColorArgb = style.borderColor,
                            borderTop = style.borderTop * bodyPx,
                            borderRight = style.borderRight * bodyPx,
                            borderBottom = style.borderBottom * bodyPx,
                            borderLeft = style.borderLeft * bodyPx,
                            radius = style.borderRadius * bodyPx,
                        ),
                    )
                }
                boxTopOnPage = Float.NaN
                boxBottomOnPage = Float.NaN
            }

            for (pl in pending) {
                if (!continuous && y > 0f && y + pl.lineH > pageHeight) {
                    commitQuoteBar()
                    commitBlockBox()
                    flushPage(start + pl.localStart)
                }
                val lineY = y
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
                        strike = look.strike,
                        emphasis = look.emphasis,
                        emphasisColorArgb = look.emphasisColor,
                        emphasisUnder = look.emphasisUnder,
                        valign = look.valign,
                        family = look.family,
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
            commitQuoteBar()
            commitBlockBox()
            if (hasBox) {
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
        val hasRuby = layout.showRuby && chapter.rubyByParagraph.values.any { it.isNotEmpty() }
        val rubyBand = if (hasRuby) bodyPx * 0.36f else 0f
        val colGridPitch = colStride + rubyBand

        val pages = mutableListOf<NativePage>()
        var lines = mutableListOf<NativeTextLine>()
        var decorations = mutableListOf<NativeDecoration>()
        var images = mutableListOf<NativePageImage>()
        var colRight = pageWidth
        var maxOffsetSeen = 0
        var pendingGap = 0f
        var marginsAtTop = true
        var carriedBook = 0f
        var offgrid = false
        var lastBodyLeft = pageWidth

        fun flushPage(forceNextOffset: Int? = null) {
            if (lines.isEmpty() && decorations.isEmpty() && images.isEmpty()) return
            val start = lines.firstOrNull()?.utf16Start
                ?: images.firstOrNull()?.offset
                ?: forceNextOffset
                ?: maxOffsetSeen
            val end = lines.lastOrNull()?.utf16End ?: start
            pages.add(NativePage(lines, decorations, images, start, end))
            lines = mutableListOf()
            decorations = mutableListOf()
            images = mutableListOf()
            colRight = pageWidth
            marginsAtTop = false
            offgrid = false
            lastBodyLeft = pageWidth
        }

        fun snapVerticalGrid(isBody: Boolean) {
            if (!isBody || colGridPitch <= 0f) return
            if (offgrid) {
                val used = pageWidth - colRight
                if (used > 0f) {
                    val k = ceil((used / colGridPitch - 1e-3f).toDouble()).toFloat()
                    colRight = min(colRight, pageWidth - k * colGridPitch)
                }
                offgrid = false
            } else if (layout.bookDefaultParagraphSpacing && colRight < lastBodyLeft) {
                val gap = lastBodyLeft - colRight
                if (gap >= colGridPitch * 0.5f - 0.01f) {
                    val snapped = kotlin.math.round(gap / colGridPitch).coerceAtLeast(1f) * colGridPitch
                    colRight = lastBodyLeft - snapped
                }
            }
        }

        val imported = chapter.source
        val illustrations = imported?.illustrations.orEmpty()
        val rules = imported?.rules.orEmpty()
        val styles = imported?.paragraphStyles.orEmpty()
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
            val indent = if (style != null) style.indent else true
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
            val rawFirstIndent = if (indent && !isHeading && !isQuote && align == TextAlign.START) bodyPx * 2f else 0f
            val firstIndent = if (paragraph.startsWith('\u3000')) 0f else rawFirstIndent
            val topPad = (if (isQuote) bodyPx * 1.2f else 0f) +
                ((style?.insetStart ?: 0f) * bodyPx).coerceAtMost(pageHeight * 0.3f)
            val bottomPad = ((style?.insetEnd ?: 0f) * bodyPx).coerceAtMost(pageHeight * 0.3f)

            val readings = if (layout.showRuby) {
                chapter.rubyByParagraph[index].orEmpty().mapNotNull { r ->
                    val off = r.offset ?: paragraph.indexOf(r.base).takeIf { it >= 0 }
                    if (off != null) Triple(off, off + r.base.length, r.reading) else null
                }
            } else emptyList()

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
            val combineRanges = pieces?.mapNotNull { piece ->
                if (piece.look.combine && piece.end - piece.start in 1..4) piece.start until piece.end else null
            }?.takeIf { it.isNotEmpty() }

            val availColH = (pageHeight - topPad - bottomPad).coerceAtLeast(fontSize)
            val composedCols = EastAsianTypography.composeVertical(
                paragraph = paragraph,
                basePaint = paintFor(look),
                em = fontSize,
                availHeight = availColH,
                firstColIndent = firstIndent,
                korean = language == BookLanguage.Korean,
                squeezePunct = layout.squeezePunct,
                latinGap = layout.latinGap,
                justify = align == TextAlign.START && !isHeading,
                combineRanges = combineRanges,
            )

            for (colIdx in composedCols.indices) {
                val cc = composedCols[colIdx]
                if (colRight < pageWidth && colRight - step < 0f) {
                    flushPage(start + cc.utf16Start)
                }
                val colStart = cc.utf16Start
                val cursor = cc.utf16End
                val colY = cc.height
                val colText = paragraph.substring(colStart, cursor)
                val colTopBase = topPad + if (colIdx == 0) firstIndent else 0f
                val colRuby = if (readings.isEmpty()) emptyList() else readings.mapNotNull { (rs, re, rt) ->
                    if (re > colStart && rs < cursor) {
                        NativeRubyRun(
                            baseStart = (rs - colStart).coerceAtLeast(0),
                            baseEnd = (re - colStart).coerceAtMost(colText.length),
                            reading = rt,
                        )
                    } else null
                }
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
                        strike = piece.look.strike,
                        emphasis = piece.look.emphasis,
                        emphasisColorArgb = piece.look.emphasisColor,
                        emphasisUnder = piece.look.emphasisUnder,
                        valign = piece.look.valign,
                        family = piece.look.family,
                        combine = piece.look.combine,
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
                        strike = look.strike,
                        emphasis = look.emphasis,
                        emphasisColorArgb = look.emphasisColor,
                        emphasisUnder = look.emphasisUnder,
                        valign = look.valign,
                        family = look.family,
                        verticalCenterOffsets = cc.centerOffsets,
                    ),
                )
                maxOffsetSeen = maxOf(maxOffsetSeen, start + cursor)
                colRight -= step
                if (!isBody) {
                    offgrid = true
                } else if (!offgrid) {
                    lastBodyLeft = colRight
                }
                marginsAtTop = false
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
