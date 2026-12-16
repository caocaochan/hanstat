package io.github.caocaochan.hanstat

import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import java.util.Locale
import kotlin.math.min

/**
 * East Asian typography for the Android native Canvas reader (CLREQ / JLREQ / KLREQ).
 *
 * The rules (optimal line breaking, kinsoku, paired marks, Korean Auto / Syllables / Words breaks,
 * punctuation squeeze, optical margins, CJK–Latin spacing, justification, ruby bases kept whole)
 * are the shared Rust composer `hanstat_reading_core::typeset`, also the desktop reader's. This
 * side measures the cells with the paragraph's Paints (punctuation ink probes, skipping pairs
 * Android 15+ already compressed while shaping), makes one native call per paragraph, and turns
 * the result into cumulative offsets and draw pieces for horizontal lines (with inline CSS styled
 * runs) and vertical (`vertical-rl`) columns with upright (tate-chu-yoko) runs.
 */
/**
 * Plain JNI entry points into the shared composer (`crates/android-reader/src/typeset.rs`):
 * primitive arrays in, one array out. A UniFFI call per paragraph costs several JNA structures
 * and buffer round trips, which made chapter layout 3–4× slower than composing in Kotlin.
 */
internal object NativeTypeset {
    init {
        System.loadLibrary("hanstat_android_reader")
    }

    /**
     * Returns `[lineCount, (start, end, next, x0, width) per line, (x, sqL, sqR, space, gap) per
     * cell]`. [korean]: -1 none, 0 Auto, 1 Syllables, 2 Words. [flags]: 1 squeeze, 2 Latin gap,
     * 4 justify, 8 Japanese (a full stop keeps its blank mid-line). [align]: 0 start, 1 centre, 2 end. [keep]: cell `start, end` pairs.
     */
    @JvmStatic
    external fun compose(
        cps: IntArray,
        widths: FloatArray,
        ems: FloatArray,
        punct: FloatArray,
        keep: IntArray,
        width: Float,
        indent: Float,
        em: Float,
        korean: Int,
        flags: Int,
        align: Int,
    ): FloatArray

    /** `start, end, kind` UTF-16 triples: kind 0 set across (tate-chu-yoko), 1 sideways. */
    @JvmStatic
    external fun verticalRuns(text: String): IntArray

    /** Canonical vertical presentation form code point for [cp], or `0` if none. */
    @JvmStatic
    external fun verticalPunctForm(cp: Int, includeStops: Boolean): Int

    /** True for corner CJK punctuation (`，、。：；`) skipped when the font centres them. */
    @JvmStatic
    external fun isCornerVerticalPunct(cp: Int): Boolean

    /** True when [cp] should receive CSS `text-emphasis` marks (skips spaces & punctuation). */
    @JvmStatic
    external fun takesEmphasis(cp: Int): Boolean
}

internal object EastAsianTypography {
    const val OPEN_PUNCT = "「『（《【〔〈‘“［｛〖〘"
    const val CLOSE_PUNCT = "」』）》】〕〉’”］｝〗〙。，、；：．！？"

    private const val FLAG_OPEN = 4
    private const val FLAG_CLOSE = 8

    private val bmpFlags = ByteArray(65536).apply {
        fun mark(s: String, bit: Int) {
            for (c in s) this[c.code] = (this[c.code].toInt() or bit).toByte()
        }
        mark(OPEN_PUNCT, FLAG_OPEN)
        mark(CLOSE_PUNCT, FLAG_CLOSE)
    }

    fun isOpenPunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_OPEN) != 0
    fun isClosePunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_CLOSE) != 0

    /** Cached single-glyph ink probe per (typeface, fakeBold, locale, char). */
    private data class ProbeKey(
        val typeface: Typeface?,
        val bold: Boolean,
        val locale: Locale?,
        val ch: Char,
    )

    /**
     * `cellRatio`: natural single-glyph advance / textSize.
     * `roomRatio`: squeezable blank / textSize (0f if not squeezable).
     */
    internal class GlyphMetrics(val cellRatio: Float, val roomRatio: Float)

    private val probeCache = HashMap<ProbeKey, GlyphMetrics>()
    private val probeBounds = Rect()

    internal fun probePunct(paint: Paint, ch: Char, open: Boolean): GlyphMetrics {
        val key = ProbeKey(paint.typeface, paint.isFakeBoldText, paint.textLocale, ch)
        synchronized(probeCache) {
            probeCache[key]?.let { return it }
        }
        val probe = Paint(paint).apply {
            textSize = 200f
            letterSpacing = 0f
        }
        val s = ch.toString()
        val cell = probe.measureText(s)
        val roomRatio = synchronized(probeBounds) {
            probe.getTextBounds(s, 0, 1, probeBounds)
            if (probeBounds.isEmpty) {
                0f
            } else {
                kotlin.math.abs(
                    io.github.caocaochan.hanstat.readerbridge.typesetProbePunctRoom(
                        open,
                        cell,
                        200f,
                        probeBounds.left.toFloat(),
                        probeBounds.right.toFloat(),
                    ),
                ) / 200f
            }
        }
        val m = GlyphMetrics(cell / 200f, roomRatio)
        synchronized(probeCache) {
            if (probeCache.size > 1024) probeCache.clear()
            probeCache[key] = m
        }
        return m
    }

    /** The shared composer's answer for one paragraph: lines and per-cell fits. */
    private class Composed(val lineCount: Int, val lines: IntArray, val fits: FloatArray)

    /**
     * Compose [n] measured cells natively. [punct]: squeezable blank, positive for an opening
     * mark, negative for a closing one. [keep]: cell ranges never broken inside.
     */
    private fun compose(
        n: Int,
        cps: IntArray,
        ws: FloatArray,
        ems: FloatArray,
        punct: FloatArray,
        keep: List<IntRange>,
        width: Float,
        indent: Float,
        em: Float,
        korean: Int,
        squeezePunct: Boolean,
        latinGap: Boolean,
        justify: Boolean,
        japanese: Boolean = false,
    ): Composed {
        val keepArr = IntArray(keep.size * 2)
        keep.forEachIndexed { k, r ->
            keepArr[k * 2] = r.first
            keepArr[k * 2 + 1] = r.last + 1
        }
        val flags = (if (squeezePunct) 1 else 0) or
            (if (latinGap) 2 else 0) or
            (if (justify) 4 else 0) or
            (if (japanese) 8 else 0)
        val out = NativeTypeset.compose(
            cps.copyOf(n), ws.copyOf(n), ems.copyOf(n), punct.copyOf(n), keepArr,
            width, indent, em, korean, flags, 0,
        )
        val lineCount = out[0].toInt()
        val lines = IntArray(lineCount * 3)
        for (l in 0 until lineCount) {
            lines[l * 3] = out[1 + l * 5].toInt()
            lines[l * 3 + 1] = out[2 + l * 5].toInt()
            lines[l * 3 + 2] = out[3 + l * 5].toInt()
        }
        return Composed(lineCount, lines, out.copyOfRange(1 + lineCount * 5, out.size))
    }

    /** UTF-16 ranges (ruby bases) to cell ranges; one-cell ranges dropped. */
    private fun keepCells(keep: List<IntRange>?, n: Int, uStart: IntArray): List<IntRange> {
        if (keep.isNullOrEmpty()) return emptyList()
        fun cellAt(u: Int): Int {
            var lo = 0
            var hi = n
            while (lo < hi) {
                val mid = (lo + hi) ushr 1
                if (uStart[mid] < u) lo = mid + 1 else hi = mid
            }
            return lo
        }
        return keep.mapNotNull { r ->
            val s = cellAt(r.first)
            val e = cellAt(r.last + 1)
            if (e - s > 1) s until e else null
        }
    }

    private fun koBreaks(korean: Boolean, koBreaks: KoreanLineBreaks): Int =
        if (!korean) -1 else when (koBreaks) {
            KoreanLineBreaks.Auto -> 0
            KoreanLineBreaks.Syllables -> 1
            KoreanLineBreaks.Words -> 2
        }

    /**
     * One composed horizontal line returned by [composeHorizontal].
     *
     * [offsets] has length `(utf16End - utf16Start) + 1` and stores exact cumulative visible cell
     * positions so highlights, selection, ruby, links, decorations, and tap hit-testing align
     * cleanly with both punctuation squeeze and justification.
     */
    internal class ComposedLine(
        val utf16Start: Int,
        val utf16End: Int,
        val width: Float,
        val offsets: FloatArray,
        val squeezeStarts: IntArray?,
        val squeezeShift: FloatArray?,
        val pieceGaps: FloatArray? = null,
    )

    private fun isBatchableJustifyChar(cp: Int): Boolean =
        (cp in 0x4E00..0x9FFF) || (cp in 0x3400..0x4DBF) || (cp in 0xAC00..0xD7A3)

    /**
     * Compose a horizontal paragraph. Supports plain paragraphs (`piecePaints == null`) and
     * paragraphs with inline CSS styled runs (`piecePaints` gives the `Paint` per UTF-16 unit).
     * [keep]: UTF-16 ranges (ruby bases) kept on one line unless longer than half of it.
     */
    fun composeHorizontal(
        paragraph: String,
        rawWidths: FloatArray,
        basePaint: Paint,
        em: Float,
        availWidth: Float,
        firstLineIndent: Float,
        korean: Boolean,
        squeezePunct: Boolean,
        latinGap: Boolean,
        justify: Boolean,
        koBreaks: KoreanLineBreaks,
        piecePaints: Array<Paint>? = null,
        styleBoundaries: BooleanArray? = null,
        keep: List<IntRange>? = null,
        japanese: Boolean = false,
    ): List<ComposedLine> {
        val len = paragraph.length
        if (len == 0) return emptyList()

        // 1. Measure one cell per code point.
        val uStart = IntArray(len)
        val uEnd = IntArray(len)
        val cps = IntArray(len)
        val ws = FloatArray(len)
        val ems = FloatArray(len)
        val punct = FloatArray(len)
        var n = 0
        var ui = 0
        while (ui < len) {
            val cp = paragraph.codePointAt(ui)
            val clen = Character.charCount(cp)
            val end = (ui + clen).coerceAtMost(len)
            var w = 0f
            for (k in ui until end) w += rawWidths[k]
            if (cp == '\n'.code) {
                w = 0f
            } else if (cp == 0x3000 && w <= 0f) {
                w = em
            }
            val p = piecePaints?.get(ui) ?: basePaint
            uStart[n] = ui
            uEnd[n] = end
            cps[n] = cp
            ws[n] = w
            ems[n] = p.textSize
            if (squeezePunct && clen == 1) {
                val open = isOpenPunct(cp)
                if (open || isClosePunct(cp)) {
                    val m = probePunct(p, cp.toChar(), open)
                    // Skip pairs Android 15+ already compressed during shaping.
                    if (m.roomRatio > 0f && w >= m.cellRatio * p.textSize * 0.95f) {
                        val room = m.roomRatio * p.textSize
                        punct[n] = if (open) room else -room
                    }
                }
            }
            n++
            ui = end
        }

        // 2. Break, squeeze, space and justify (shared with the desktop).
        val c = compose(
            n, cps, ws, ems, punct, keepCells(keep, n, uStart),
            width = availWidth.coerceAtLeast(em * 2f),
            indent = firstLineIndent,
            em = em,
            korean = koBreaks(korean, koBreaks),
            squeezePunct = squeezePunct,
            latinGap = latinGap,
            justify = justify,
            japanese = japanese,
        )

        // 3. Offsets and draw pieces per line.
        val out = ArrayList<ComposedLine>(c.lineCount)
        for (lineNo in 0 until c.lineCount) {
            val start = c.lines[lineNo * 3]
            val end = c.lines[lineNo * 3 + 1]
            val count = end - start
            if (count <= 0) continue
            val f = c.fits
            val lSqL = FloatArray(count) { f[(start + it) * 5 + 1] }
            val lSqR = FloatArray(count) { f[(start + it) * 5 + 2] }
            val lSpace = FloatArray(count) { f[(start + it) * 5 + 3] }
            val gaps = FloatArray(count) { f[(start + it) * 5 + 4] }

            // Build UTF-16 cumulative charOffsets and draw pieces `(squeezeStarts, squeezeShift)`.
            val lineUStart = uStart[start]
            val lineUEnd = uEnd[end - 1]
            val lineULen = lineUEnd - lineUStart
            val offsets = FloatArray(lineULen + 1)

            var needsPieces = false
            for (i in 0 until count) {
                if (lSqL[i] != 0f || lSqR[i] != 0f || lSpace[i] != 0f || gaps[i] != 0f) {
                    needsPieces = true
                    break
                }
            }

            var startsArr: IntArray? = null
            var shiftsArr: FloatArray? = null
            var gapsArr: FloatArray? = null
            if (needsPieces) {
                val pStarts = IntArray(count + 1)
                val pShifts = FloatArray(count + 1)
                val pGaps = FloatArray(count + 1)
                var pCount = 0
                pStarts[0] = 0
                pShifts[0] = lSqL[0]
                pGaps[0] = 0f
                pCount = 1
                var pieceAtomCount = 1
                var anyPieceGap = false

                var acc = 0f
                for (i in 0 until count) {
                    val localU = uStart[start + i] - lineUStart
                    val localUEnd = uEnd[start + i] - lineUStart
                    if (i > 0) {
                        val prevGap = gaps[i - 1]
                        val hardBreak = lSqR[i - 1] != 0f || lSpace[i] != 0f || lSqL[i] != 0f ||
                            (styleBoundaries != null && styleBoundaries[uStart[start + i]])
                        val canBatchGap = !hardBreak && prevGap != 0f &&
                            isBatchableJustifyChar(cps[start + i - 1]) &&
                            isBatchableJustifyChar(cps[start + i]) &&
                            (pieceAtomCount == 1 || kotlin.math.abs(prevGap - pGaps[pCount - 1]) < 0.01f)
                        val zeroGapAfterBatched = !hardBreak && prevGap == 0f && pieceAtomCount > 1 && pGaps[pCount - 1] != 0f
                        if (canBatchGap) {
                            if (pieceAtomCount == 1) {
                                pGaps[pCount - 1] = prevGap
                                anyPieceGap = true
                            }
                            pieceAtomCount++
                        } else if (hardBreak || prevGap != 0f || zeroGapAfterBatched) {
                            pStarts[pCount] = localU
                            pShifts[pCount] = lSqL[i]
                            pGaps[pCount] = 0f
                            pCount++
                            pieceAtomCount = 1
                        } else {
                            pieceAtomCount++
                        }
                    }
                    // Trailing space before next atom (`lSpace[i+1]`) is accounted as advance after atom `i`,
                    // keeping `offsets[localU]` right at atom `i`'s visible cell start!
                    val nextLeading = if (i + 1 < count) lSpace[i + 1] else 0f
                    val adv = (ws[start + i] - lSqL[i] - lSqR[i] + gaps[i] + nextLeading).coerceAtLeast(0f)
                    acc += adv
                    for (u in localU + 1..localUEnd) offsets[u] = acc
                }
                startsArr = pStarts.copyOf(pCount)
                shiftsArr = pShifts.copyOf(pCount)
                if (anyPieceGap) gapsArr = pGaps.copyOf(pCount)
            } else {
                var acc = 0f
                for (i in 0 until count) {
                    val localU = uStart[start + i] - lineUStart
                    val localUEnd = uEnd[start + i] - lineUStart
                    acc += ws[start + i].coerceAtLeast(0f)
                    for (u in localU + 1..localUEnd) offsets[u] = acc
                }
            }

            out.add(
                ComposedLine(
                    utf16Start = lineUStart,
                    utf16End = lineUEnd,
                    width = offsets[lineULen],
                    offsets = offsets,
                    squeezeStarts = startsArr,
                    squeezeShift = shiftsArr,
                    pieceGaps = gapsArr,
                ),
            )
        }
        return out
    }

    /**
     * One composed vertical (`vertical-rl`) column returned by [composeVertical].
     *
     * [offsets] stores cumulative vertical cell positions from column top (size = `utf16Len + 1`).
     * [centerOffsets] (when non-null) stores `naturalCell * 0.5f - sqT` per local UTF-16 start index
     * so `drawVerticalLine` paints each glyph at `top + centerOffsets[i]` without shifting squeezed
     * or justified glyphs out of their ink bounds. [sideways] (when non-null) marks local UTF-16
     * units of Latin set sideways; [across] holds local `start, end` pairs set across in one
     * upright cell by the shared rule (the book's own `text-combine-upright` runs come as style runs).
     */
    internal class ComposedVerticalColumn(
        val utf16Start: Int,
        val utf16End: Int,
        val height: Float,
        val offsets: FloatArray,
        val centerOffsets: FloatArray?,
        val sideways: BooleanArray? = null,
        val across: IntArray? = null,
    )

    /**
     * Compose a vertical (`vertical-rl`) paragraph into columns with the same composer:
     * vertical-axis punctuation squeeze (CLREQ §6.3.2), CJK–Latin quarter-em spacing,
     * justification, and `text-combine-upright` (tate-chu-yoko) runs as one upright cell.
     */
    fun composeVertical(
        paragraph: String,
        basePaint: Paint,
        em: Float,
        availHeight: Float,
        firstColIndent: Float,
        korean: Boolean,
        squeezePunct: Boolean,
        latinGap: Boolean,
        justify: Boolean,
        combineRanges: List<IntRange>? = null,
        koBreaks: KoreanLineBreaks = KoreanLineBreaks.Auto,
        keep: List<IntRange>? = null,
        japanese: Boolean = false,
    ): List<ComposedVerticalColumn> {
        val len = paragraph.length
        if (len == 0) return emptyList()

        // Runs set across (two half-width digits, `!?`) or sideways (Latin), the desktop's rule.
        val runs = NativeTypeset.verticalRuns(paragraph)
        val autoAcross = ArrayList<IntRange>()
        val sidewaysAt = BooleanArray(len)
        var anySideways = false
        for (r in 0 until runs.size / 3) {
            val rs = runs[r * 3]
            val re = runs[r * 3 + 1]
            val across = runs[r * 3 + 2] == 0
            if (combineRanges?.any { it.first < re && rs <= it.last } == true) continue
            if (across) {
                autoAcross.add(rs until re)
            } else {
                for (u in rs until re) sidewaysAt[u] = true
                anySideways = true
            }
        }
        val allAcross = if (autoAcross.isEmpty()) combineRanges else combineRanges.orEmpty() + autoAcross

        // 1. Measure one cell per code point (an upright run is one cell).
        val uStart = IntArray(len)
        val uEnd = IntArray(len)
        val cps = IntArray(len)
        val ws = FloatArray(len)
        val ems = FloatArray(len) { em }
        val punct = FloatArray(len)
        var n = 0
        var ui = 0
        while (ui < len) {
            val combine = allAcross?.firstOrNull { it.first == ui }
            if (combine != null && combine.last + 1 <= len) {
                uStart[n] = ui
                uEnd[n] = combine.last + 1
                cps[n] = 0x4E00 // breaks and gaps as an ideograph
                ws[n] = em * 1.04f
                n++
                ui = combine.last + 1
                continue
            }
            val cp = paragraph.codePointAt(ui)
            val clen = Character.charCount(cp)
            val end = (ui + clen).coerceAtMost(len)
            val sideways = sidewaysAt[ui]
            val cellH = when {
                cp == '\n'.code -> 0f
                // Sideways Latin at the letters' own advances.
                sideways -> basePaint.measureText(paragraph, ui, end)
                cp == ' '.code -> em * 0.5f
                else -> em * 1.04f
            }
            uStart[n] = ui
            uEnd[n] = end
            // A lone upright letter or digit breaks and spaces as an ideograph.
            cps[n] = if (!sideways && cp in 0x21..0x7E && Character.isLetterOrDigit(cp)) 0x4E00 else cp
            ws[n] = cellH
            if (squeezePunct && clen == 1 && !korean && !sideways) {
                val open = isOpenPunct(cp)
                if (open || isClosePunct(cp)) {
                    val room = verticalPunctRoom(basePaint, cp.toChar(), open, cellH)
                    if (room > 0f) punct[n] = if (open) room else -room
                }
            }
            n++
            ui = end
        }

        // 2. Break, squeeze, space and justify along the column.
        val c = compose(
            n, cps, ws, ems, punct, keepCells(keep, n, uStart),
            width = availHeight.coerceAtLeast(em * 2f),
            indent = firstColIndent,
            em = em,
            korean = koBreaks(korean, koBreaks),
            squeezePunct = squeezePunct && !korean,
            latinGap = latinGap,
            justify = justify,
            japanese = japanese,
        )

        // 3. Offsets and glyph centres per column.
        val out = ArrayList<ComposedVerticalColumn>(c.lineCount)
        for (colNo in 0 until c.lineCount) {
            val start = c.lines[colNo * 3]
            val end = c.lines[colNo * 3 + 1]
            val count = end - start
            if (count <= 0) continue
            val f = c.fits
            val cSqT = FloatArray(count) { f[(start + it) * 5 + 1] }
            val cSqB = FloatArray(count) { f[(start + it) * 5 + 2] }
            val cSpace = FloatArray(count) { f[(start + it) * 5 + 3] }
            val gaps = FloatArray(count) { f[(start + it) * 5 + 4] }

            val colUStart = uStart[start]
            val colUEnd = uEnd[end - 1]
            val colULen = colUEnd - colUStart
            val offsets = FloatArray(colULen + 1)
            var hasAdjust = false
            for (i in 0 until count) {
                if (cSqT[i] != 0f || cSqB[i] != 0f || cSpace[i] != 0f || gaps[i] != 0f) {
                    hasAdjust = true
                    break
                }
            }
            val centers = if (hasAdjust) FloatArray(colULen) else null

            var acc = 0f
            for (i in 0 until count) {
                val localU = uStart[start + i] - colUStart
                val localUEnd = uEnd[start + i] - colUStart
                val cellH = ws[start + i]
                if (centers != null) {
                    centers[localU] = cellH * 0.5f - cSqT[i]
                }
                val nextLeading = if (i + 1 < count) cSpace[i + 1] else 0f
                val adv = (cellH - cSqT[i] - cSqB[i] + gaps[i] + nextLeading).coerceAtLeast(0f)
                acc += adv
                for (u in localU + 1..localUEnd) offsets[u] = acc
            }

            val colSideways = if (anySideways) {
                BooleanArray(colULen) { sidewaysAt[colUStart + it] }.takeIf { a -> a.any { it } }
            } else null
            val colAcross = autoAcross
                .filter { it.first >= colUStart && it.last < colUEnd }
                .flatMap { listOf(it.first - colUStart, it.last + 1 - colUStart) }
                .takeIf { it.isNotEmpty() }
                ?.toIntArray()
            out.add(
                ComposedVerticalColumn(
                    utf16Start = colUStart,
                    utf16End = colUEnd,
                    height = offsets[colULen],
                    offsets = offsets,
                    centerOffsets = centers,
                    sideways = colSideways,
                    across = colAcross,
                ),
            )
        }
        return out
    }

    /**
     * Vertical-axis squeezable blank room for a punctuation mark in `vertical-rl` mode.
     * - Upright full-height marks (`！`, `？`, `．`) occupy the full vertical cell and must NOT
     *   be squeezed vertically.
     * - Corner punctuation (`，`, `。`, `、`, `：`, `；`) sits in the upper half (or compact center
     *   for `︰`), leaving the bottom ~42% blank.
     * - Vertical brackets (`「」『』（）《》【】〔〕〈〉［］｛｝〖〗〘〙` and curly quotes mapped to
     *   `﹁﹂﹃﹄`) have ink in the bottom half (opening) or top half (closing).
     */
    private val verticalFormCache = java.util.WeakHashMap<Typeface, HashMap<String, Boolean>>()

    private val centredCache = HashMap<ProbeKey, Boolean>()

    /**
     * Whether the font (by the paint's locale) centres [ch] in its em box, as Taiwan and Hong
     * Kong fonts set 、。，：；. A centred mark stands the same in vertical text, and is not
     * swapped for the presentation form, which Android's CJK fonts do not localise (the corner
     * form in every region).
     */
    private fun inkCentred(paint: Paint, ch: Char): Boolean {
        val key = ProbeKey(paint.typeface, paint.isFakeBoldText, paint.textLocale, ch)
        synchronized(centredCache) { centredCache[key]?.let { return it } }
        val probe = Paint(paint).apply {
            textSize = 200f
            letterSpacing = 0f
        }
        val s = ch.toString()
        val b = Rect()
        probe.getTextBounds(s, 0, 1, b)
        val fm = probe.fontMetrics
        val cx = (b.left + b.right) * 0.5f / probe.measureText(s)
        val cy = ((b.top + b.bottom) * 0.5f - fm.ascent) / (fm.descent - fm.ascent)
        val centred = !b.isEmpty && cx in 0.3f..0.7f && cy in 0.3f..0.7f
        synchronized(centredCache) {
            if (centredCache.size > 1024) centredCache.clear()
            centredCache[key] = centred
        }
        return centred
    }

    /**
     * The vertical presentation form drawn for [cp] in vertical text, when the font has it:
     * brackets and quotes turned, the dash and ellipsis upright, and 、。，：； in the corner
     * unless the font centres them ([inkCentred]): as the desktop's `vert` feature, the mark
     * follows the font's region.
     */
    internal fun verticalForm(cp: Int, paint: Paint): String? {
        if (NativeTypeset.isCornerVerticalPunct(cp) && inkCentred(paint, cp.toChar())) {
            return null
        }
        val mapped = NativeTypeset.verticalPunctForm(cp, includeStops = true)
        if (mapped == 0) return null
        val form = String(Character.toChars(mapped))
        val tf = paint.typeface ?: return form.takeIf { paint.hasGlyph(it) }
        val has = synchronized(verticalFormCache) {
            verticalFormCache.getOrPut(tf) { HashMap(32) }.getOrPut(form) { paint.hasGlyph(form) }
        }
        return if (has) form else null
    }

    private val verticalRoomCache = HashMap<ProbeKey, Float>()

    /**
     * The blank a mark leaves in its vertical cell ([cellH] high), as the reader draws it
     * ([verticalForm], the em box centred in the cell): above the ink for an opening bracket,
     * below it for a closing mark; 0 unless the ink keeps to one half.
     */
    private fun verticalPunctRoom(paint: Paint, ch: Char, open: Boolean, cellH: Float): Float {
        val key = ProbeKey(paint.typeface, paint.isFakeBoldText, paint.textLocale, ch)
        val share = synchronized(verticalRoomCache) { verticalRoomCache[key] } ?: run {
            val probe = Paint(paint).apply {
                textSize = 200f
                letterSpacing = 0f
            }
            val s = verticalForm(ch.code, probe) ?: ch.toString()
            val cell = 200f * cellH / paint.textSize.coerceAtLeast(1f)
            val fm = probe.fontMetrics
            val baseline = cell * 0.5f - (fm.ascent + fm.descent) * 0.5f
            val bounds = Rect()
            probe.getTextBounds(s, 0, s.length, bounds)
            val top = (baseline + bounds.top) / cell
            val bottom = (baseline + bounds.bottom) / cell
            val blank = when {
                bounds.isEmpty -> 0f
                open && top >= 0.42f -> min(top, 0.5f)
                !open && bottom <= 0.58f -> min(1f - bottom, 0.5f)
                else -> 0f
            }
            val v = if (blank * cell > 200f * 0.2f) blank else 0f
            synchronized(verticalRoomCache) {
                if (verticalRoomCache.size > 1024) verticalRoomCache.clear()
                verticalRoomCache[key] = v
            }
            v
        }
        return share * cellH
    }

}
