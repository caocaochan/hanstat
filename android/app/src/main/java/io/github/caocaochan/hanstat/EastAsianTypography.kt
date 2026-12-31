package io.github.caocaochan.hanstat

import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.text.TextRunShaper
import android.os.Build
import java.util.Locale
import kotlin.math.min

/**
 * East Asian typography for the Android native Canvas reader (CLREQ / JLREQ / KLREQ / UAX #50).
 *
 * The rules (optimal line breaking, kinsoku, paired marks, Korean Auto / Syllables / Words breaks,
 * punctuation squeeze including centered two-sided marks, optical margins, CJK–Latin spacing,
 * tiered justification, ruby bases kept whole) are the shared Rust composer
 * `hanstat_reading_core::typeset`, also the desktop reader's.
 */
internal object NativeTypeset {
    init {
        System.loadLibrary("hanstat_android_reader")
    }

    /**
     * Returns `[lineCount, (start, end, next, x0, width) per line, (x, sqL, sqR, space, gap) per
     * cell]`. [punctL]/[punctR]: squeezable blank room on start (left/top) and end (right/bottom)
     * sides of each cell. [korean]: -1 none, 0 Auto, 1 Syllables, 2 Words. [flags]: 1 squeeze,
     * 2 Latin gap, 4 justify, 8 Japanese. [align]: 0 start, 1 centre, 2 end. [keep]: cell `start, end` pairs.
     */
    @JvmStatic
    external fun compose(
        cps: IntArray,
        widths: FloatArray,
        ems: FloatArray,
        punctL: FloatArray,
        punctR: FloatArray,
        keep: IntArray,
        width: Float,
        indent: Float,
        em: Float,
        korean: Int,
        flags: Int,
        align: Int,
    ): FloatArray

    /**
     * Shared Knuth–Plass Latin paragraph composer (English, German, French) with `hypher`
     * hyphenation, optical margin hanging, French narrow no-break punctuation spacing, and
     * German inward guillemets.
     *
     * [langCode]: 0 = En, 1 = De, 2 = Fr. [hyphenMode]: 0 = Auto, 1 = Manual, 2 = Off.
     * [flags]: bit 0 = justify, bit 1 = optical margins, bit 2 = fr-CA locale.
     * Returns `[lineCount, (start, end, next, x0, width, hyphenated) per line, (x, sqL, sqR, space, gap) per cell]`.
     */
    @JvmStatic
    external fun composeLatin(
        cps: IntArray,
        widths: FloatArray,
        ems: FloatArray,
        width: Float,
        indent: Float,
        em: Float,
        hyphenW: Float,
        langCode: Int,
        hyphenMode: Int,
        flags: Int,
        align: Int,
    ): FloatArray

    /** `start, end, kind` UTF-16 triples: kind 0 set across (tate-chu-yoko), 1 sideways. */
    @JvmStatic
    external fun verticalRuns(text: String): IntArray

    /**
     * Canonical vertical presentation form code point for [cp], or `0` if none.
     * [scriptLang]: 0 = ZhHans, 1 = ZhHant, 2 = Ja, 3 = Ko.
     */
    @JvmStatic
    external fun verticalPunctForm(cp: Int, scriptLang: Int, includeStops: Boolean): Int

    /** UAX #50 `Vertical_Orientation` (`vo`) for [cp]: 0 = U, 1 = R, 2 = Tu, 3 = Tr. */
    @JvmStatic
    external fun verticalOrientation(cp: Int): Int

    /** True for corner CJK stops/commas (`，、。`) skipped when the font centres them. */
    @JvmStatic
    external fun isCornerVerticalPunct(cp: Int): Boolean

    /** True when [cp] should receive CSS `text-emphasis` marks (skips spaces & punctuation). */
    @JvmStatic
    external fun takesEmphasis(cp: Int): Boolean

    /** Shared first-line paragraph indent in ems (JLREQ §3.5.1, CLREQ §6.2.1, KLREQ §7.2.3). */
    @JvmStatic
    external fun paraIndentEm(
        scriptLang: Int,
        align: Int,
        ownIndent: Boolean,
        indentEm: Float,
        hasIndents: Boolean,
        firstCp: Int,
        koIndent: Int,
        prevIsBodyPara: Boolean,
    ): Float
}

internal object EastAsianTypography {
    const val OPEN_PUNCT = "「『（《【〔〈‘“［｛〖〘〝｟⦅"
    const val CLOSE_PUNCT = "」』）》】〕〉’”］｝〗〙〟｠⦆。，、；：．！？｡､"
    const val CENTERED_PUNCT = "・·‧•：；，。、"
    /** Marks that always stay 1 em in vertical mode (CLREQ §6.3.2.1, JLREQ §3.1.6). */
    private const val VERTICAL_FIXED_1EM = "：；！？．"

    private const val FLAG_OPEN = 4
    private const val FLAG_CLOSE = 8
    private const val FLAG_CENTERED = 16

    private val bmpFlags = ByteArray(65536).apply {
        fun mark(s: String, bit: Int) {
            for (c in s) this[c.code] = (this[c.code].toInt() or bit).toByte()
        }
        mark(OPEN_PUNCT, FLAG_OPEN)
        mark(CLOSE_PUNCT, FLAG_CLOSE)
        mark(CENTERED_PUNCT, FLAG_CENTERED)
    }

    fun isOpenPunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_OPEN) != 0
    fun isClosePunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_CLOSE) != 0
    fun isCenteredPunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_CENTERED) != 0

    fun scriptLangCode(language: BookLanguage): Int = when {
        language == BookLanguage.Simplified -> 0
        language == BookLanguage.Traditional -> 1
        language == BookLanguage.Japanese -> 2
        language == BookLanguage.Korean -> 3
        language.isLatin -> 4
        else -> 0
    }

    fun latinLangCode(language: BookLanguage): Int = when (language) {
        BookLanguage.English -> 0
        BookLanguage.German -> 1
        BookLanguage.French -> 2
        BookLanguage.Spanish -> 3
        BookLanguage.Indonesian -> 4
        else -> -1
    }

    /** Cached single-glyph ink probe per (typeface, fakeBold, locale, char). */
    private data class ProbeKey(
        val typeface: Typeface?,
        val bold: Boolean,
        val locale: Locale?,
        val ch: Char,
    )

    /**
     * `cellRatio`: natural single-glyph advance / textSize.
     * `leftRoomRatio` / `rightRoomRatio`: squeezable blank / textSize on start/end sides.
     */
    internal class GlyphMetrics(
        val cellRatio: Float,
        val leftRoomRatio: Float,
        val rightRoomRatio: Float,
    )

    private val probeCache = HashMap<ProbeKey, GlyphMetrics>()
    private val probeBounds = Rect()

    internal fun probePunct(paint: Paint, ch: Char): GlyphMetrics {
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
        var leftRatio = 0f
        var rightRatio = 0f
        synchronized(probeBounds) {
            probe.getTextBounds(s, 0, 1, probeBounds)
            if (!probeBounds.isEmpty) {
                val rooms = io.github.caocaochan.hanstat.readerbridge.typesetProbePunctRoom2d(
                    ch.code.toUInt(),
                    cell,
                    200f,
                    probeBounds.left.toFloat(),
                    probeBounds.right.toFloat(),
                )
                if (rooms.size >= 2) {
                    leftRatio = rooms[0] / 200f
                    rightRatio = rooms[1] / 200f
                }
            }
        }
        val m = GlyphMetrics(cell / 200f, leftRatio, rightRatio)
        synchronized(probeCache) {
            if (probeCache.size > 1024) probeCache.clear()
            probeCache[key] = m
        }
        return m
    }

    /** The shared composer's answer for one paragraph: lines and per-cell fits. */
    private class Composed(
        val lineCount: Int,
        val lines: IntArray,
        val fits: FloatArray,
        val lineX0: FloatArray? = null,
        val lineHyphenated: BooleanArray? = null,
    )

    private fun compose(
        n: Int,
        cps: IntArray,
        ws: FloatArray,
        ems: FloatArray,
        punctL: FloatArray,
        punctR: FloatArray,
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
            if (n == cps.size) cps else cps.copyOf(n),
            if (n == ws.size) ws else ws.copyOf(n),
            if (n == ems.size) ems else ems.copyOf(n),
            if (n == punctL.size) punctL else punctL.copyOf(n),
            if (n == punctR.size) punctR else punctR.copyOf(n),
            keepArr,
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

    /** UTF-16 ranges (ruby bases & sup/sub) to cell ranges; one-cell ranges dropped. */
    private fun keepCells(keep: List<IntRange>?, n: Int, uStart: IntArray, uEnd: IntArray): List<IntRange> {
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
            var s = cellAt(r.first)
            val e = cellAt(r.last + 1)
            // A picture before the first of them.
            while (s < e && uStart[s] == uEnd[s]) s++
            if (e - s > 1) s until e else null
        }
    }

    private fun koBreaks(korean: Boolean, koBreaks: KoreanLineBreaks): Int =
        if (!korean) -1 else when (koBreaks) {
            KoreanLineBreaks.Auto -> 0
            KoreanLineBreaks.Syllables -> 1
            KoreanLineBreaks.Words -> 2
        }

    /** A small picture that stands in the line before the character [at], [along] px of the line long. */
    internal class LinePicture(val at: Int, val width: Float, val height: Float, val along: Float, val art: ChapterIllustration)

    /** A [picture] and how far it is from where the line's first character begins. */
    internal class PlacedPicture(val picture: LinePicture, val from: Float)

    /** The code point pictures have for the composer (Rust `typeset::OBJECT`). */
    private const val OBJECT = 0xFFFC

    internal class ComposedLine(
        val utf16Start: Int,
        val utf16End: Int,
        val width: Float,
        val offsets: FloatArray,
        val squeezeStarts: IntArray?,
        val squeezeShift: FloatArray?,
        val pieceGaps: FloatArray? = null,
        val x0: Float = 0f,
        val hyphenated: Boolean = false,
        /** How much of the line is before its first character: pictures. */
        val lead: Float = 0f,
        val pictures: List<PlacedPicture> = emptyList(),
    )

    private fun isBatchableJustifyChar(cp: Int): Boolean =
        (cp in 0x4E00..0x9FFF) || (cp in 0x3400..0x4DBF) || (cp in 0xAC00..0xD7A3)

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
        latinLang: Int = -1,
        latinHyphenMode: Int = 0,
        latinOpticalMargins: Boolean = true,
        frCanadian: Boolean = false,
        /** In the order of the text. */
        pictures: List<LinePicture> = emptyList(),
    ): List<ComposedLine> {
        val len = paragraph.length
        if (len == 0) return emptyList()

        // 1. Measure one cell per code point; pictures have one too, of no characters.
        val most = len + pictures.size
        val uStart = IntArray(most)
        val uEnd = IntArray(most)
        val cps = IntArray(most)
        val ws = FloatArray(most)
        val ems = FloatArray(most)
        val punctL = FloatArray(most)
        val punctR = FloatArray(most)
        var n = 0
        var ui = 0
        var nextPicture = 0
        val pictureAt = HashMap<Int, LinePicture>()
        fun picturesAt(at: Int) {
            while (nextPicture < pictures.size && (pictures[nextPicture].at <= at || at >= len)) {
                uStart[n] = at
                uEnd[n] = at
                cps[n] = OBJECT
                ws[n] = pictures[nextPicture].along
                ems[n] = em
                pictureAt[n++] = pictures[nextPicture++]
            }
        }
        while (ui < len) {
            picturesAt(ui)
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
            if (squeezePunct && clen == 1 && (isOpenPunct(cp) || isClosePunct(cp) || isCenteredPunct(cp))) {
                val m = probePunct(p, cp.toChar())
                // Skip pairs Android 15+ already compressed during shaping.
                if ((m.leftRoomRatio > 0f || m.rightRoomRatio > 0f) && w >= m.cellRatio * p.textSize * 0.95f) {
                    punctL[n] = m.leftRoomRatio * p.textSize
                    punctR[n] = m.rightRoomRatio * p.textSize
                }
            }
            n++
            ui = end
        }
        picturesAt(len)

        // 2. Break, squeeze, space and justify (shared with the desktop).
        val c = if (latinLang >= 0) {
            val hyphenW = basePaint.measureText("-").coerceAtLeast(em * 0.25f)
            val lFlags = (if (justify) 1 else 0) or
                (if (latinOpticalMargins) 2 else 0) or
                (if (frCanadian) 4 else 0)
            val outArr = NativeTypeset.composeLatin(
                if (n == cps.size) cps else cps.copyOf(n),
                if (n == ws.size) ws else ws.copyOf(n),
                if (n == ems.size) ems else ems.copyOf(n),
                availWidth.coerceAtLeast(em * 2f),
                firstLineIndent,
                em,
                hyphenW,
                latinLang,
                latinHyphenMode,
                lFlags,
                0,
            )
            val lineCount = outArr[0].toInt()
            val lines = IntArray(lineCount * 3)
            val x0s = FloatArray(lineCount)
            val hyphs = BooleanArray(lineCount)
            for (l in 0 until lineCount) {
                val base = 1 + l * 6
                lines[l * 3] = outArr[base].toInt()
                lines[l * 3 + 1] = outArr[base + 1].toInt()
                lines[l * 3 + 2] = outArr[base + 2].toInt()
                x0s[l] = outArr[base + 3]
                hyphs[l] = outArr[base + 5] > 0.5f
            }
            Composed(
                lineCount = lineCount,
                lines = lines,
                fits = outArr.copyOfRange(1 + lineCount * 6, outArr.size),
                lineX0 = x0s,
                lineHyphenated = hyphs,
            )
        } else {
            compose(
                n, cps, ws, ems, punctL, punctR, keepCells(keep, n, uStart, uEnd),
                width = availWidth.coerceAtLeast(em * 2f),
                indent = firstLineIndent,
                em = em,
                korean = koBreaks(korean, koBreaks),
                squeezePunct = squeezePunct,
                latinGap = latinGap,
                justify = justify,
                japanese = japanese,
            )
        }

        // 3. Offsets and draw pieces per line.
        val out = ArrayList<ComposedLine>(c.lineCount)
        for (lineNo in 0 until c.lineCount) {
            val start = c.lines[lineNo * 3]
            val end = c.lines[lineNo * 3 + 1]
            val count = end - start
            if (count <= 0) continue
            val f = c.fits
            val lineUStart = uStart[start]
            val lineUEnd = uEnd[end - 1]
            val lineULen = lineUEnd - lineUStart
            val offsets = FloatArray(lineULen + 1)

            val placed = ArrayList<PlacedPicture>()
            var lead = 0f
            var needsPieces = pictureAt.isNotEmpty() && (start until end).any { it in pictureAt }
            for (i in 0 until count) {
                val fb = (start + i) * 5
                if (f[fb + 1] != 0f || f[fb + 2] != 0f || f[fb + 3] != 0f || f[fb + 4] != 0f) {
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
                var pieceAtomCount = 1
                var anyPieceGap = false
                var afterPicture = false

                var acc = 0f
                for (i in 0 until count) {
                    val fb = (start + i) * 5
                    val sqL = f[fb + 1]
                    val sqR = f[fb + 2]
                    val space = f[fb + 3]
                    val gap = f[fb + 4]
                    val localU = uStart[start + i] - lineUStart
                    val localUEnd = uEnd[start + i] - lineUStart
                    val picture = pictureAt[start + i]
                    if (picture != null) {
                        placed.add(PlacedPicture(picture, acc))
                        afterPicture = true
                    } else if (pCount == 0) {
                        pStarts[0] = 0
                        pShifts[0] = sqL
                        pGaps[0] = 0f
                        pCount = 1
                        afterPicture = false
                    } else {
                        val pfb = fb - 5
                        val prevGap = f[pfb + 4]
                        val hardBreak = afterPicture || f[pfb + 2] != 0f || space != 0f || sqL != 0f ||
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
                            pShifts[pCount] = sqL
                            pGaps[pCount] = 0f
                            pCount++
                            pieceAtomCount = 1
                        } else {
                            pieceAtomCount++
                        }
                        afterPicture = false
                    }
                    val nextLeading = if (i + 1 < count) f[fb + 8] else 0f
                    val adv = (ws[start + i] - sqL - sqR + gap + nextLeading).coerceAtLeast(0f)
                    acc += adv
                    if (picture == null) {
                        for (u in localU + 1..localUEnd) offsets[u] = acc - lead
                    } else if (localU == 0) {
                        lead = acc
                    } else {
                        // The character before it takes its place.
                        offsets[localU] = acc - lead
                    }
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
                    x0 = c.lineX0?.getOrNull(lineNo) ?: 0f,
                    hyphenated = c.lineHyphenated?.getOrNull(lineNo) ?: false,
                    lead = lead,
                    pictures = placed.map { PlacedPicture(it.picture, it.from - lead) },
                ),
            )
        }
        return out
    }

    internal class ComposedVerticalColumn(
        val utf16Start: Int,
        val utf16End: Int,
        val height: Float,
        val offsets: FloatArray,
        val centerOffsets: FloatArray?,
        val sideways: BooleanArray? = null,
        val across: IntArray? = null,
        /** How much of the column is above its first character: pictures. */
        val lead: Float = 0f,
        val pictures: List<PlacedPicture> = emptyList(),
    )

    /**
     * Compose a vertical (`vertical-rl`) paragraph into columns with the shared composer:
     * vertical-axis punctuation squeeze (CLREQ §6.3.2, JLREQ §3.1, KLREQ §7.3.3),
     * CJK–Latin quarter-em spacing, tiered justification, inline font sizes, and
     * `text-combine-upright` (tate-chu-yoko) runs as one upright cell.
     */
    fun composeVertical(
        paragraph: String,
        basePaint: Paint,
        em: Float,
        availHeight: Float,
        firstColIndent: Float,
        language: BookLanguage,
        squeezePunct: Boolean,
        latinGap: Boolean,
        justify: Boolean,
        combineRanges: List<IntRange>? = null,
        koBreaks: KoreanLineBreaks = KoreanLineBreaks.Auto,
        keep: List<IntRange>? = null,
        piecePaints: Array<Paint>? = null,
        /** In the order of the text. */
        pictures: List<LinePicture> = emptyList(),
    ): List<ComposedVerticalColumn> {
        val len = paragraph.length
        if (len == 0) return emptyList()
        val korean = language == BookLanguage.Korean
        val japanese = language == BookLanguage.Japanese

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

        val most = len + pictures.size
        val uStart = IntArray(most)
        val uEnd = IntArray(most)
        val cps = IntArray(most)
        val ws = FloatArray(most)
        val ems = FloatArray(most) { em }
        val punctL = FloatArray(most)
        val punctR = FloatArray(most)
        var n = 0
        var ui = 0
        var nextPicture = 0
        val pictureAt = HashMap<Int, LinePicture>()
        fun picturesAt(at: Int) {
            while (nextPicture < pictures.size && (pictures[nextPicture].at <= at || at >= len)) {
                uStart[n] = at
                uEnd[n] = at
                cps[n] = OBJECT
                ws[n] = pictures[nextPicture].along
                pictureAt[n++] = pictures[nextPicture++]
            }
        }
        while (ui < len) {
            picturesAt(ui)
            val cellPaint = piecePaints?.get(ui) ?: basePaint
            val cellEm = cellPaint.textSize
            val combine = allAcross?.firstOrNull { it.first == ui }
            if (combine != null && combine.last + 1 <= len) {
                uStart[n] = ui
                uEnd[n] = combine.last + 1
                cps[n] = 0x4E00
                ws[n] = cellEm * 1.04f
                ems[n] = cellEm
                n++
                ui = combine.last + 1
                continue
            }
            val cp = paragraph.codePointAt(ui)
            val clen = Character.charCount(cp)
            val end = (ui + clen).coerceAtMost(len)
            val sideways = sidewaysAt[ui]
            val fullwidthDecimalDot = cp == '．'.code &&
                ui > 0 && end < len &&
                paragraph[ui - 1] in '０'..'９' && paragraph[end] in '０'..'９'
            val stopAfterSideways = !sideways && ui > 0 && sidewaysAt[ui - 1] &&
                NativeTypeset.isCornerVerticalPunct(cp)
            val cellH = when {
                cp == '\n'.code -> 0f
                sideways -> cellPaint.measureText(paragraph, ui, end)
                // Keep vertical ASCII spaces proportional (~1/4 em) to match CLREQ §2.1.3 / §6.3.3
                // and avoid doubling gaps relative to automatic CJK–Latin spacing.
                cp == ' '.code -> cellPaint.measureText(" ").coerceIn(cellEm * 0.22f, cellEm * 0.28f)
                fullwidthDecimalDot -> cellEm * 0.65f
                stopAfterSideways -> cellEm * 1.18f
                // Seamless vertical dash joining: consecutive `——` / `――` / `──` overlap
                // slightly instead of showing a hairline gap between cells.
                cp == 0x2014 || cp == 0x2015 || cp == 0x2500 -> cellEm * 0.96f
                else -> cellEm * 1.04f
            }
            uStart[n] = ui
            uEnd[n] = end
            cps[n] = if (!sideways && cp in 0x21..0x7E && Character.isLetterOrDigit(cp)) 0x4E00 else cp
            ws[n] = cellH
            ems[n] = cellEm
            // CLREQ §6.3.2.1: `：；！？．` always take 1 em in vertical mode (never squeezed),
            // except a fullwidth decimal dot flanked by digits (`３．１４`) which stays tight.
            if (squeezePunct && clen == 1 && !sideways && !fullwidthDecimalDot && cp.toChar() !in VERTICAL_FIXED_1EM) {
                if (isOpenPunct(cp) || isClosePunct(cp) || isCenteredPunct(cp)) {
                    val (rl, rr) = verticalPunctRoom(cellPaint, cp.toChar(), cellH, language)
                    punctL[n] = if (stopAfterSideways) 0f else rl
                    punctR[n] = rr
                }
            }
            n++
            ui = end
        }
        picturesAt(len)

        val c = compose(
            n, cps, ws, ems, punctL, punctR, keepCells(keep, n, uStart, uEnd),
            width = availHeight.coerceAtLeast(em * 2f),
            indent = firstColIndent,
            em = em,
            korean = koBreaks(korean, koBreaks),
            squeezePunct = squeezePunct,
            latinGap = latinGap,
            justify = justify,
            japanese = japanese,
        )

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
            var lead = 0f
            val placed = ArrayList<PlacedPicture>()
            for (i in 0 until count) {
                val localU = uStart[start + i] - colUStart
                val localUEnd = uEnd[start + i] - colUStart
                val cellH = ws[start + i]
                val picture = pictureAt[start + i]
                if (picture != null) {
                    placed.add(PlacedPicture(picture, acc))
                } else if (centers != null) {
                    centers[localU] = cellH * 0.5f - cSqT[i]
                }
                val nextLeading = if (i + 1 < count) cSpace[i + 1] else 0f
                val adv = (cellH - cSqT[i] - cSqB[i] + gaps[i] + nextLeading).coerceAtLeast(0f)
                acc += adv
                if (picture == null) {
                    for (u in localU + 1..localUEnd) offsets[u] = acc - lead
                } else if (localU == 0) {
                    lead = acc
                } else {
                    offsets[localU] = acc - lead
                }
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
                    lead = lead,
                    pictures = placed.map { PlacedPicture(it.picture, it.from - lead) },
                ),
            )
        }
        return out
    }

    private val verticalFormCache = java.util.WeakHashMap<Typeface, HashMap<String, Boolean>>()
    private val primaryGlyphCache = java.util.WeakHashMap<Typeface, HashMap<String, Boolean>>()
    private val vertSubCache = HashMap<VertSubKey, Boolean>()
    private val centredCache = HashMap<ProbeKey, Boolean>()

    private data class VertSubKey(val typeface: Typeface?, val locale: Locale?, val cp: Int)

    /**
     * Probes whether the active font's OpenType `'vert' 1` table substitutes a vertical glyph
     * for [cp] (so we prefer the font's own vertical glyph over system-fallback U+FE10..U+FE19).
     */
    internal fun hasVertSubstitution(paint: Paint, cp: Int): Boolean {
        val key = VertSubKey(paint.typeface, paint.textLocale, cp)
        synchronized(vertSubCache) { vertSubCache[key]?.let { return it } }
        val probe = Paint(paint).apply {
            textSize = 200f
            letterSpacing = 0f
            fontFeatureSettings = null
        }
        val s = String(Character.toChars(cp))
        val bH = Rect()
        val bV = Rect()
        probe.getTextBounds(s, 0, s.length, bH)
        probe.fontFeatureSettings = "'vert' 1"
        probe.getTextBounds(s, 0, s.length, bV)
        val changed = !bV.isEmpty && (
            kotlin.math.abs(bV.width() - bH.width()) > 4 ||
                kotlin.math.abs(bV.height() - bH.height()) > 4 ||
                kotlin.math.abs(bV.left - bH.left) > 4 ||
                kotlin.math.abs(bV.top - bH.top) > 4
            )
        synchronized(vertSubCache) {
            if (vertSubCache.size > 1024) vertSubCache.clear()
            vertSubCache[key] = changed
        }
        return changed
    }

    /**
     * Whether the primary typeface (not a system fallback like Noto Sans CJK) directly contains
     * a glyph for [text]. Uses API 31+ `TextRunShaper` when available to avoid false positives
     * from `Paint.hasGlyph()`, which searches the entire system fallback chain.
     */
    internal fun primaryFontHasGlyph(paint: Paint, text: String): Boolean {
        val tf = paint.typeface ?: return paint.hasGlyph(text)
        synchronized(primaryGlyphCache) {
            primaryGlyphCache[tf]?.get(text)?.let { return it }
        }
        val result = if (!paint.hasGlyph(text)) {
            false
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            runCatching {
                val probe = Paint(paint).apply {
                    textSize = 64f
                    letterSpacing = 0f
                    fontFeatureSettings = null
                }
                val refHan = TextRunShaper.shapeTextRun("一", 0, 1, 0, 1, 0f, 0f, false, probe)
                val refLat = TextRunShaper.shapeTextRun("A", 0, 1, 0, 1, 0f, 0f, false, probe)
                val got = TextRunShaper.shapeTextRun(text, 0, text.length, 0, text.length, 0f, 0f, false, probe)
                if (got.glyphCount() <= 0) {
                    false
                } else {
                    val gotFont = got.getFont(0)
                    val matchesHan = refHan.glyphCount() > 0 && sameFontFace(gotFont, refHan.getFont(0))
                    val matchesLat = refLat.glyphCount() > 0 && sameFontFace(gotFont, refLat.getFont(0))
                    matchesHan || matchesLat
                }
            }.getOrElse { true }
        } else {
            true
        }
        synchronized(primaryGlyphCache) {
            primaryGlyphCache.getOrPut(tf) { HashMap(32) }[text] = result
        }
        return result
    }

    private fun sameFontFace(a: android.graphics.fonts.Font, b: android.graphics.fonts.Font): Boolean =
        a === b || (a.file != null && a.file == b.file && a.ttcIndex == b.ttcIndex)

    /**
     * Whether the font (by the paint's locale) centres [ch] in its em box, as Taiwan and Hong
     * Kong fonts set `、。，`. A centred mark stands the same in vertical text.
     */
    internal fun inkCentred(paint: Paint, ch: Char): Boolean {
        val key = ProbeKey(paint.typeface, paint.isFakeBoldText, paint.textLocale, ch)
        synchronized(centredCache) { centredCache[key]?.let { return it } }
        val probe = Paint(paint).apply {
            textSize = 200f
            letterSpacing = 0f
            fontFeatureSettings = null
        }
        val s = ch.toString()
        val b = Rect()
        probe.getTextBounds(s, 0, 1, b)
        val fm = probe.fontMetrics
        val cx = (b.left + b.right) * 0.5f / probe.measureText(s).coerceAtLeast(1f)
        val cy = ((b.top + b.bottom) * 0.5f - fm.ascent) / (fm.descent - fm.ascent).coerceAtLeast(1f)
        val centred = !b.isEmpty && cx in 0.3f..0.7f && cy in 0.3f..0.7f
        synchronized(centredCache) {
            if (centredCache.size > 1024) centredCache.clear()
            centredCache[key] = centred
        }
        return centred
    }

    /**
     * The vertical presentation form drawn for [cp] in vertical text, when the font has it
     * and the script uses it (UAX #50 §3.2.4, CLREQ, JLREQ, KLREQ).
     *
     * Prefers OpenType `'vert' 1` on the primary font before falling back to Unicode vertical
     * presentation forms (`U+FE10..U+FE19`), so Kaiti/Songti fonts never silently switch to
     * heavy system Noto Sans CJK punctuation.
     */
    internal fun verticalForm(cp: Int, paint: Paint, language: BookLanguage): String? {
        val isZhHansQuote = language == BookLanguage.Simplified &&
            (cp == '‘'.code || cp == '’'.code || cp == '“'.code || cp == '”'.code)
        val isCentredTradColon = language == BookLanguage.Traditional && (cp == '：'.code || cp == '；'.code)
        if ((NativeTypeset.isCornerVerticalPunct(cp) || isCentredTradColon) && inkCentred(paint, cp.toChar())) {
            return null
        }
        // Let the primary font's own OpenType `'vert' 1` table handle vertical punctuation/brackets
        // (except ZhHans curly quote -> corner-bracket substitution per UAX #50 §3.2.4).
        if (!isZhHansQuote && hasVertSubstitution(paint, cp)) {
            return null
        }
        val mapped = NativeTypeset.verticalPunctForm(cp, scriptLangCode(language), includeStops = true)
        if (mapped == 0) return null
        val form = String(Character.toChars(mapped))
        // For `U+FE10..U+FE19` (vertical stops/commas/colons/!/?), never fall back to a different
        // system sans-serif font; only use the presentation form if the primary font owns it.
        if (mapped in 0xFE10..0xFE19) {
            return if (primaryFontHasGlyph(paint, form)) form else null
        }
        val tf = paint.typeface ?: return form.takeIf { paint.hasGlyph(it) }
        val has = synchronized(verticalFormCache) {
            verticalFormCache.getOrPut(tf) { HashMap(32) }.getOrPut(form) { paint.hasGlyph(form) }
        }
        return if (has) form else null
    }

    private data class VertRoomKey(
        val typeface: Typeface?,
        val bold: Boolean,
        val locale: Locale?,
        val lang: BookLanguage,
        val ch: Char,
    )

    private val verticalRoomCache = HashMap<VertRoomKey, Pair<Float, Float>>()

    /**
     * The `(top, bottom)` blank ratios a mark leaves in its vertical cell ([cellH] high),
     * supporting opening brackets, closing marks, and symmetric centered marks (`・`, TW `，。、`).
     */
    private fun verticalPunctRoom(
        paint: Paint,
        ch: Char,
        cellH: Float,
        language: BookLanguage,
    ): Pair<Float, Float> {
        val key = VertRoomKey(paint.typeface, paint.isFakeBoldText, paint.textLocale, language, ch)
        val (topShare, botShare) = synchronized(verticalRoomCache) { verticalRoomCache[key] } ?: run {
            val probe = Paint(paint).apply {
                textSize = 200f
                letterSpacing = 0f
                fontFeatureSettings = "'vert' 1"
            }
            val vf = verticalForm(ch.code, probe, language)
            if (vf != null) probe.fontFeatureSettings = null
            val s = vf ?: ch.toString()
            val cell = 200f * cellH / paint.textSize.coerceAtLeast(1f)
            val fm = probe.fontMetrics
            val baseline = cell * 0.5f - (fm.ascent + fm.descent) * 0.5f
            val bounds = Rect()
            probe.getTextBounds(s, 0, s.length, bounds)
            val top = (baseline + bounds.top) / cell
            val bottom = (baseline + bounds.bottom) / cell
            val pair = when {
                bounds.isEmpty -> 0f to 0f
                isOpenPunct(ch.code) && top >= 0.42f -> {
                    val b = min(top, 0.5f)
                    if (b * cell > 200f * 0.2f) b to 0f else 0f to 0f
                }
                isClosePunct(ch.code) && bottom <= 0.58f -> {
                    val b = min(1f - bottom, 0.5f)
                    if (b * cell > 200f * 0.2f) 0f to b else 0f to 0f
                }
                isCenteredPunct(ch.code) -> {
                    val t = top.coerceAtLeast(0f)
                    val b = (1f - bottom).coerceAtLeast(0f)
                    if (t >= 0.18f && b >= 0.18f && (bottom - top) <= 0.64f) {
                        min(t, 0.25f) to min(b, 0.25f)
                    } else 0f to 0f
                }
                else -> 0f to 0f
            }
            synchronized(verticalRoomCache) {
                if (verticalRoomCache.size > 1024) verticalRoomCache.clear()
                verticalRoomCache[key] = pair
            }
            pair
        }
        return (topShare * cellH) to (botShare * cellH)
    }
}
