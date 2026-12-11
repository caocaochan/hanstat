package io.github.caocaochan.hanstat

import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import java.util.Locale
import kotlin.math.min
import kotlin.math.pow

/**
 * Print-grade East Asian typography engine for the Android native Canvas reader
 * (CLREQ / JLREQ / KLREQ), matching desktop `src/desktop/typography.rs`:
 *
 * - Optimal backward dynamic-programming paragraph composer (Knuth–Plass-style `planLines`),
 *   balancing gentle punctuation compression vs. inter-character stretch, penalizing consecutive
 *   Korean mid-word breaks, and eliminating 1-character orphan final lines across the whole paragraph.
 * - Full East Asian kinsoku line-breaking (`NO_START`, `NO_END`, unbreakable paired marks `——` /
 *   `……` / `──`, ASCII word/hyphen rules, and KLREQ §7.1 Korean Auto / Syllables / Words modes).
 * - Font-measured optical punctuation compression (CLREQ §6.3.2.2 & KLREQ §7.3.3), respecting
 *   Android 15+ shaper-compressed pairs so punctuation is never double-squeezed.
 * - Optical line-start opening bracket alignment on wrapped continuation lines and optical
 *   right-margin closing-mark alignment on justified Chinese lines (CLREQ §6.3.2.4).
 * - Quarter-em CJK–Latin/digit spacing (CLREQ §6.3.3) dropped cleanly at line start.
 * - Full East Asian justification (`MAX_GAP = 0.125em`, never stretching inside Latin words or
 *   squeezed punctuation pairs) and KLREQ §7.2 Korean justification.
 * - Supports both horizontal lines (including inline CSS styled runs) and vertical (`vertical-rl`)
 *   columns with vertical-axis punctuation squeeze and justification.
 */
internal object EastAsianTypography {
    /** Characters that may not start a line or vertical column (CLREQ / JLREQ / KLREQ 避头). */
    const val NO_START =
        "、。，．,.：:；;？?！!）)］]｝}〕〉》」』】〙〗〟’”｠»ヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖ々〻‐゠–〜～・…‥％%℃°′″"

    /** Characters that may not end a line or vertical column (CLREQ / JLREQ / KLREQ 避尾). */
    const val NO_END = "（(［[｛{〔〈《「『【〘〖〝‘“｟«"

    const val OPEN_PUNCT = "「『（《【〔〈‘“［｛〖〘"
    const val CLOSE_PUNCT = "」』）》】〕〉’”］｝〗〙。，、；：．！？"
    const val KO_OPEN = "（｛［〔《「『〈【‘“([{"
    const val KO_CLOSE = "）｝］〕》」』〉】’”)]}"
    const val KO_MIDDLE = "·:;：；"

    /** Maximum extra justification spacing per legal gap, in ems. */
    private const val MAX_GAP = 0.125f

    /** Korean mid-word break penalties in `planLines` (Auto mode). */
    private const val MID_WORD = 0.5
    private const val MID_WORD_AGAIN = 1.5

    /** Pre-computed lookup bitmasks for O(1) BMP character classification (zero allocations). */
    private const val FLAG_NO_START = 1
    private const val FLAG_NO_END = 2
    private const val FLAG_OPEN = 4
    private const val FLAG_CLOSE = 8
    private const val FLAG_KO_OPEN = 16
    private const val FLAG_KO_CLOSE = 32
    private const val FLAG_KO_MIDDLE = 64
    private const val FLAG_PAIRED = 128

    private val bmpFlags = ByteArray(65536).apply {
        fun mark(s: String, bit: Int) {
            for (c in s) this[c.code] = (this[c.code].toInt() or bit).toByte()
        }
        mark(NO_START, FLAG_NO_START)
        mark(NO_END, FLAG_NO_END)
        mark(OPEN_PUNCT, FLAG_OPEN)
        mark(CLOSE_PUNCT, FLAG_CLOSE)
        mark(KO_OPEN, FLAG_KO_OPEN)
        mark(KO_CLOSE, FLAG_KO_CLOSE)
        mark(KO_MIDDLE, FLAG_KO_MIDDLE)
        mark("—…‥─―⋯", FLAG_PAIRED)
    }

    fun isNoStart(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_NO_START) != 0
    fun isNoEnd(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_NO_END) != 0
    fun isOpenPunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_OPEN) != 0
    fun isClosePunct(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_CLOSE) != 0
    fun isKoOpen(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_KO_OPEN) != 0
    fun isKoClose(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_KO_CLOSE) != 0
    fun isKoMiddle(cp: Int): Boolean = cp in 0..0xFFFF && (bmpFlags[cp].toInt() and FLAG_KO_MIDDLE) != 0
    fun isPaired(a: Int, b: Int): Boolean = a == b && a in 0..0xFFFF && (bmpFlags[a].toInt() and FLAG_PAIRED) != 0

    fun isHan(cp: Int): Boolean =
        cp in 0x4E00..0x9FFF ||
            cp in 0x3400..0x4DBF ||
            cp in 0xF900..0xFAFF ||
            cp in 0x20000..0x2A6DF ||
            cp in 0x2A700..0x2B73F ||
            cp in 0x2B740..0x2B81F ||
            cp in 0x2B820..0x2CEAF ||
            cp in 0x2CEB0..0x2EBEF ||
            cp in 0x30000..0x3134F ||
            cp in 0x2F800..0x2FA1F

    fun isHangulSyllable(cp: Int): Boolean = cp in 0xAC00..0xD7A3

    fun isHangul(cp: Int): Boolean =
        isHangulSyllable(cp) || cp in 0x1100..0x11FF || cp in 0x3130..0x318F ||
            cp in 0xA960..0xA97F || cp in 0xD7B0..0xD7FF

    fun isWide(cp: Int): Boolean =
        isHan(cp) ||
            isHangul(cp) ||
            cp in 0x3040..0x30FF ||
            cp in 0x31F0..0x31FF ||
            cp in 0x3000..0x303F ||
            cp in 0xFF00..0xFFEF ||
            cp in 0xFE30..0xFE4F

    fun isCjk(cp: Int): Boolean =
        isWide(cp) ||
            cp == 0x2014 || cp == 0x2026 ||
            cp == '“'.code || cp == '”'.code || cp == '‘'.code || cp == '’'.code

    fun isIdeograph(cp: Int): Boolean = isHan(cp) || cp in 0x3040..0x30FF

    fun isLatinAlnum(cp: Int): Boolean =
        Character.isLetterOrDigit(cp) && !isWide(cp) && !isHangul(cp)

    fun isKoLetter(cp: Int): Boolean = isHangulSyllable(cp) || isHan(cp)

    fun isWesternMark(cp: Int): Boolean =
        cp in 0x2018..0x201F || cp == 0x2026 || cp == 0x2014

    fun isAlnum(cp: Int): Boolean = Character.isLetterOrDigit(cp)

    private fun isMidWord(a: Int, b: Int): Boolean =
        isKoLetter(a) && isKoLetter(b) && (isHangulSyllable(a) || isHangulSyllable(b))

    private fun breakOk(a: Int, b: Int): Boolean {
        if (b == ' '.code) return false
        if (a == ' '.code || a == 0x3000) return true
        if (isNoStart(b) || isNoEnd(a)) return false
        if (isPaired(a, b)) return false
        if (isCjk(a) || isCjk(b)) return true
        return a == '-'.code && isAlnum(b)
    }

    private fun koBreakOk(a: Int, b: Int, allowSyllables: Boolean): Boolean {
        if (b == ' '.code) return false
        if (a == ' '.code || a == 0x3000) return true
        if (isNoStart(b) || isNoEnd(a) || b == '·'.code) return false
        if (isPaired(a, b)) return false
        if (isKoLetter(a) && isKoLetter(b)) return allowSyllables
        val cjkMarkA = isCjk(a) && !isWesternMark(a) && !isKoLetter(a)
        val cjkMarkB = isCjk(b) && !isWesternMark(b) && !isKoLetter(b)
        if (cjkMarkA || cjkMarkB) return true
        return a == '-'.code && isAlnum(b)
    }

    private fun isKoSpace(cps: IntArray, ws: FloatArray, i: Int): Boolean {
        if (i <= 0 || i + 1 >= cps.size) return false
        if (cps[i] != ' '.code || ws[i] <= 0f) return false
        val prev = cps[i - 1]
        val next = cps[i + 1]
        return (isAlnum(prev) || isKoLetter(prev)) && (isAlnum(next) || isKoLetter(next))
    }

    private fun isKoLetterGap(a: Int, b: Int): Boolean = !isPaired(a, b) && isMidWord(a, b)

    private fun gapOpens(
        cpA: Int,
        cpB: Int,
        sqRA: Float,
        sqLB: Float,
    ): Boolean {
        if (isPaired(cpA, cpB) || sqRA > 0f || sqLB > 0f) return false
        return cpA == ' '.code || isCjk(cpA) || isCjk(cpB)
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
            val raw = when {
                probeBounds.isEmpty || cell < 200f * 0.8f -> 0f
                open && probeBounds.left >= cell * 0.42f -> min(probeBounds.left.toFloat(), cell * 0.5f) / 200f
                !open && probeBounds.right <= cell * 0.58f -> min(cell - probeBounds.right, cell * 0.5f) / 200f
                else -> 0f
            }
            if (raw > 0.2f) raw else 0f
        }
        val m = GlyphMetrics(cell / 200f, roomRatio)
        synchronized(probeCache) {
            if (probeCache.size > 1024) probeCache.clear()
            probeCache[key] = m
        }
        return m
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
     * Compose a horizontal paragraph using Knuth–Plass-style backward DP, font-measured CLREQ/KLREQ
     * punctuation squeeze, CJK–Latin quarter-em spacing, optical margin alignment, and full
     * East Asian / Korean justification.
     *
     * Supports both plain paragraphs (`piecePaints == null`) and paragraphs containing inline CSS
     * styled runs (`piecePaints` provides the `Paint` and `styleId` per UTF-16 code unit).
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
    ): List<ComposedLine> {
        val len = paragraph.length
        if (len == 0) return emptyList()

        // 1. Build per-code-point atom arrays (primitive arrays -> zero boxing/GC churn).
        val maxAtoms = len
        val uStart = IntArray(maxAtoms)
        val uEnd = IntArray(maxAtoms)
        val cps = IntArray(maxAtoms)
        val ws = FloatArray(maxAtoms)
        val spaces = FloatArray(maxAtoms)
        val sqL = FloatArray(maxAtoms)
        val sqR = FloatArray(maxAtoms)
        // Punctuation class: 0 = none, 1 = opening, 2 = closing; punctRoom = squeezable blank px.
        val pKind = ByteArray(maxAtoms)
        val pRoom = FloatArray(maxAtoms)

        var n = 0
        var ui = 0
        var hasAnyCjk = false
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
            uStart[n] = ui
            uEnd[n] = end
            cps[n] = cp
            ws[n] = w
            if (!hasAnyCjk && isCjk(cp)) hasAnyCjk = true

            if (squeezePunct && clen == 1) {
                val open = isOpenPunct(cp)
                val close = !open && isClosePunct(cp)
                if ((open || close) && !(korean && isWesternMark(cp))) {
                    val p = piecePaints?.get(ui) ?: basePaint
                    val m = probePunct(p, cp.toChar(), open)
                    if (m.roomRatio > 0f) {
                        val naturalCell = m.cellRatio * p.textSize
                        // Skip pairs Android 15+ already compressed during shaping.
                        if (w >= naturalCell * 0.95f) {
                            pKind[n] = if (open) 1 else 2
                            pRoom[n] = m.roomRatio * p.textSize
                        }
                    }
                }
            }
            n++
            ui = end
        }

        // 2. Apply adjacent punctuation compression (CLREQ §6.3.2.2 / KLREQ §7.3.3).
        if (korean) {
            if (squeezePunct) {
                applyKoPunctuation(n, cps, spaces, sqL, sqR, pKind, pRoom, em)
            }
            // Desktop clears classes after KLREQ pass so Chinese compression doesn't touch Korean.
            for (i in 0 until n) {
                pKind[i] = 0
                pRoom[i] = 0f
            }
        } else if (squeezePunct) {
            for (i in 1 until n) {
                val ka = pKind[i - 1].toInt()
                val kb = pKind[i].toInt()
                if (ka == 0 || kb == 0) continue
                if (ka == 2 && sqR[i - 1] == 0f) {
                    sqR[i - 1] = pRoom[i - 1]
                } else if (kb == 1 && sqL[i] == 0f) {
                    sqL[i] = pRoom[i]
                }
            }
        }

        // 3. Apply quarter-em CJK–Latin/digit spacing (CLREQ §6.3.3); dropped at line start.
        if (latinGap && !korean) {
            for (i in 1 until n) {
                val a = cps[i - 1]
                val b = cps[i]
                if ((isIdeograph(a) && isLatinAlnum(b)) || (isLatinAlnum(a) && isIdeograph(b))) {
                    val p = piecePaints?.get(uStart[i]) ?: basePaint
                    spaces[i] += p.textSize * 0.25f
                }
            }
        }

        // Don't double-indent if the source paragraph already starts with an ideographic space.
        val effectiveIndent = if (n > 0 && cps[0] == 0x3000) 0f else firstLineIndent
        val effectiveJustify = justify && (korean || hasAnyCjk)

        // Map Android's 3 Korean line-break modes to DP parameters:
        // - Words: strict word breaks (allowSyllables = false)
        // - Auto: allow syllable fallback with KLREQ mid-word penalties (matches desktop)
        // - Syllables: free syllable breaks (zero mid-word penalty)
        val koAllowSyllables = koBreaks != KoreanLineBreaks.Words
        val koMidWordPenalty = if (koBreaks == KoreanLineBreaks.Auto) MID_WORD else 0.0
        val koMidWordAgainPenalty = if (koBreaks == KoreanLineBreaks.Auto) MID_WORD_AGAIN else 0.0

        // 4. Plan optimal line breaks with backward DP.
        val plan = planLines(
            n = n,
            cps = cps,
            ws = ws,
            spaces = spaces,
            sqL = sqL,
            sqR = sqR,
            pKind = pKind,
            pRoom = pRoom,
            width = availWidth.coerceAtLeast(em * 2f),
            indent = effectiveIndent,
            em = em,
            justify = effectiveJustify,
            korean = korean,
            koSyllables = koAllowSyllables,
            midWordPenalty = koMidWordPenalty,
            midWordAgainPenalty = koMidWordAgainPenalty,
        )

        // 5. Materialize each line with compression, optical margin alignment, and justification.
        val out = ArrayList<ComposedLine>(plan.size)
        for (lineNo in plan.indices) {
            val lp = plan[lineNo]
            val start = lp.start
            val end = lp.end
            val count = end - start
            if (count <= 0) continue

            val lastLine = lp.next >= n
            val forced = lp.end != lp.next
            val lineIndent = if (lineNo == 0) effectiveIndent else 0f
            val avail = (availWidth - lineIndent).coerceAtLeast(em)

            val lSqL = FloatArray(count) { sqL[start + it] }
            val lSqR = FloatArray(count) { sqR[start + it] }
            val lSpace = FloatArray(count) { if (it == 0) 0f else spaces[start + it] }

            // Optical line-start opening bracket alignment on wrapped continuation lines (CLREQ §6.3.2.4):
            // pull opening brackets flush with the left margin by removing their blank left half.
            var opticalLeadSaved = 0f
            if (squeezePunct && !korean && lineNo > 0 && pKind[start].toInt() == 1 && lSqL[0] == 0f) {
                val room = pRoom[start]
                lSqL[0] = room
                opticalLeadSaved = room
            }

            // Line compression when DP packed an extra character via gentle squeeze.
            val needShrink = (lp.shrink - opticalLeadSaved).coerceAtLeast(0f)
            if (needShrink > 0f) {
                if (korean && !koAllowSyllables) {
                    var room = 0f
                    for (i in 0 until count) {
                        if (isKoSpaceLocal(cps, ws, start, count, i)) room += ws[start + i]
                    }
                    if (room > 0f) {
                        val ratio = (needShrink / room).coerceAtMost(0.2f)
                        for (i in 0 until count) {
                            if (isKoSpaceLocal(cps, ws, start, count, i)) {
                                lSqR[i] = ws[start + i] * ratio
                            }
                        }
                    }
                } else {
                    compressLine(start, count, pKind, pRoom, lSqL, lSqR, lSpace, needShrink)
                }
            }

            // Trim trailing ASCII spaces from visible measurement (they hang outside the measure).
            var visibleLen = count
            while (visibleLen > 0 && cps[start + visibleLen - 1] == ' '.code) visibleLen--

            val justifyOk = !(lastLine || forced)

            // Optical right-margin alignment for justified Chinese lines (CLREQ §6.3.2.4):
            // gently trim half of a trailing closing mark's blank right side so ink aligns cleanly
            // with full-width ideographs on neighboring lines.
            if (squeezePunct && !korean && effectiveJustify && justifyOk && visibleLen > 2) {
                val lastLocal = visibleLen - 1
                val lastIdx = start + lastLocal
                if (pKind[lastIdx].toInt() == 2 && lSqR[lastLocal] == 0f) {
                    val trim = pRoom[lastIdx] * 0.5f
                    var curNatural = 0f
                    for (i in 0 until visibleLen) {
                        curNatural += lSpace[i] + ws[start + i] - lSqL[i] - lSqR[i]
                    }
                    var openGaps = 0
                    for (i in 0 until visibleLen - 1) {
                        if (gapOpens(cps[start + i], cps[start + i + 1], lSqR[i], lSqL[i + 1])) {
                            openGaps++
                        }
                    }
                    if (openGaps > 0 && (avail - (curNatural - trim)) <= openGaps * MAX_GAP * em) {
                        lSqR[lastLocal] = trim
                    }
                }
            }

            var natural = 0f
            for (i in 0 until visibleLen) {
                natural += lSpace[i] + ws[start + i] - lSqL[i] - lSqR[i]
            }

            // Full East Asian / Korean justification.
            val gaps = FloatArray(count)
            val room = avail - natural
            if (effectiveJustify && justifyOk && visibleLen > 1 && room > 0f) {
                if (korean) {
                    spreadKorean(cps, ws, start, visibleLen, koAllowSyllables, em, room, gaps)
                } else {
                    var openCount = 0
                    for (i in 0 until visibleLen - 1) {
                        if (gapOpens(cps[start + i], cps[start + i + 1], lSqR[i], lSqL[i + 1])) {
                            openCount++
                        }
                    }
                    if (openCount > 0) {
                        val each = room / openCount
                        if (each <= MAX_GAP * em) {
                            for (i in 0 until visibleLen - 1) {
                                if (gapOpens(cps[start + i], cps[start + i + 1], lSqR[i], lSqL[i + 1])) {
                                    gaps[i] = each
                                }
                            }
                        }
                    }
                }
            }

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
     * or justified glyphs out of their ink bounds.
     */
    internal class ComposedVerticalColumn(
        val utf16Start: Int,
        val utf16End: Int,
        val height: Float,
        val offsets: FloatArray,
        val centerOffsets: FloatArray?,
    )

    /**
     * Compose a vertical (`vertical-rl`) paragraph into kinsoku-respecting columns using the same
     * Knuth–Plass DP composer, vertical-axis punctuation squeeze (CLREQ §6.3.2), vertical CJK–Latin
     * quarter-em spacing, vertical justification, and `text-combine-upright` (tate-chu-yoko) runs.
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
    ): List<ComposedVerticalColumn> {
        val len = paragraph.length
        if (len == 0) return emptyList()

        // 1. Build per-unit vertical atoms (a tate-chu-yoko combine run is 1 upright cell).
        val maxAtoms = len
        val uStart = IntArray(maxAtoms)
        val uEnd = IntArray(maxAtoms)
        val cps = IntArray(maxAtoms)
        val ws = FloatArray(maxAtoms)
        val spaces = FloatArray(maxAtoms)
        val sqT = FloatArray(maxAtoms)
        val sqB = FloatArray(maxAtoms)
        val pKind = ByteArray(maxAtoms)
        val pRoom = FloatArray(maxAtoms)

        var n = 0
        var ui = 0
        var hasAnyCjk = false
        while (ui < len) {
            val combine = combineRanges?.firstOrNull { it.first == ui }
            if (combine != null && combine.last + 1 <= len) {
                val end = combine.last + 1
                uStart[n] = ui
                uEnd[n] = end
                cps[n] = 0x4E00 // Treat combined upright cell as an ideographic cell for breaks/gaps
                ws[n] = em * 1.04f
                hasAnyCjk = true
                n++
                ui = end
                continue
            }
            val cp = paragraph.codePointAt(ui)
            val clen = Character.charCount(cp)
            val end = (ui + clen).coerceAtMost(len)
            val cellH = when {
                cp == '\n'.code -> 0f
                cp in 0x20..0x7E -> em * 0.62f
                else -> em * 1.04f
            }
            uStart[n] = ui
            uEnd[n] = end
            cps[n] = cp
            ws[n] = cellH
            if (!hasAnyCjk && isCjk(cp)) hasAnyCjk = true

            if (squeezePunct && clen == 1 && !korean) {
                val open = isOpenPunct(cp)
                val close = !open && isClosePunct(cp)
                if (open || close) {
                    val room = verticalPunctRoom(basePaint, cp.toChar(), open, cellH)
                    if (room > 0f) {
                        pKind[n] = if (open) 1 else 2
                        pRoom[n] = room
                    }
                }
            }
            n++
            ui = end
        }

        // 2. Adjacent vertical punctuation squeeze (CLREQ §6.3.2.2 along the vertical axis).
        if (squeezePunct && !korean) {
            for (i in 1 until n) {
                val ka = pKind[i - 1].toInt()
                val kb = pKind[i].toInt()
                if (ka == 0 || kb == 0) continue
                if (ka == 2 && sqB[i - 1] == 0f) {
                    sqB[i - 1] = pRoom[i - 1]
                } else if (kb == 1 && sqT[i] == 0f) {
                    sqT[i] = pRoom[i]
                }
            }
        }

        // 3. Vertical CJK–Latin quarter-em spacing (CLREQ §6.3.3).
        if (latinGap && !korean) {
            for (i in 1 until n) {
                val a = cps[i - 1]
                val b = cps[i]
                if ((isIdeograph(a) && isLatinAlnum(b)) || (isLatinAlnum(a) && isIdeograph(b))) {
                    spaces[i] += em * 0.25f
                }
            }
        }

        val effectiveIndent = if (n > 0 && cps[0] == 0x3000) 0f else firstColIndent
        val effectiveJustify = justify && (korean || hasAnyCjk)

        // 4. Plan optimal columns with backward DP.
        val plan = planLines(
            n = n,
            cps = cps,
            ws = ws,
            spaces = spaces,
            sqL = sqT,
            sqR = sqB,
            pKind = pKind,
            pRoom = pRoom,
            width = availHeight.coerceAtLeast(em * 2f),
            indent = effectiveIndent,
            em = em,
            justify = effectiveJustify,
            korean = korean,
            koSyllables = true,
            midWordPenalty = MID_WORD,
            midWordAgainPenalty = MID_WORD_AGAIN,
        )

        // 5. Materialize each vertical column with optical alignment, squeeze, and justification.
        val out = ArrayList<ComposedVerticalColumn>(plan.size)
        for (colNo in plan.indices) {
            val lp = plan[colNo]
            val start = lp.start
            val end = lp.end
            val count = end - start
            if (count <= 0) continue

            val lastCol = lp.next >= n
            val forced = lp.end != lp.next
            val colIndent = if (colNo == 0) effectiveIndent else 0f
            val avail = (availHeight - colIndent).coerceAtLeast(em)

            val cSqT = FloatArray(count) { sqT[start + it] }
            val cSqB = FloatArray(count) { sqB[start + it] }
            val cSpace = FloatArray(count) { if (it == 0) 0f else spaces[start + it] }

            // Optical column-top opening bracket alignment on continuation columns.
            var opticalLeadSaved = 0f
            if (squeezePunct && !korean && colNo > 0 && pKind[start].toInt() == 1 && cSqT[0] == 0f) {
                val room = pRoom[start]
                cSqT[0] = room
                opticalLeadSaved = room
            }

            val needShrink = (lp.shrink - opticalLeadSaved).coerceAtLeast(0f)
            if (needShrink > 0f) {
                compressLine(start, count, pKind, pRoom, cSqT, cSqB, cSpace, needShrink)
            }

            var visibleLen = count
            while (visibleLen > 0 && cps[start + visibleLen - 1] == ' '.code) visibleLen--

            val justifyOk = !(lastCol || forced)

            // Optical column-bottom closing-mark alignment on justified columns.
            if (squeezePunct && !korean && effectiveJustify && justifyOk && visibleLen > 2) {
                val lastLocal = visibleLen - 1
                val lastIdx = start + lastLocal
                if (pKind[lastIdx].toInt() == 2 && cSqB[lastLocal] == 0f) {
                    val trim = pRoom[lastIdx] * 0.5f
                    var curNatural = 0f
                    for (i in 0 until visibleLen) {
                        curNatural += cSpace[i] + ws[start + i] - cSqT[i] - cSqB[i]
                    }
                    var openGaps = 0
                    for (i in 0 until visibleLen - 1) {
                        if (gapOpens(cps[start + i], cps[start + i + 1], cSqB[i], cSqT[i + 1])) {
                            openGaps++
                        }
                    }
                    if (openGaps > 0 && (avail - (curNatural - trim)) <= openGaps * MAX_GAP * em) {
                        cSqB[lastLocal] = trim
                    }
                }
            }

            var natural = 0f
            for (i in 0 until visibleLen) {
                natural += cSpace[i] + ws[start + i] - cSqT[i] - cSqB[i]
            }

            val gaps = FloatArray(count)
            val room = avail - natural
            if (effectiveJustify && justifyOk && visibleLen > 1 && room > 0f) {
                if (korean) {
                    spreadKorean(cps, ws, start, visibleLen, true, em, room, gaps)
                } else {
                    var openCount = 0
                    for (i in 0 until visibleLen - 1) {
                        if (gapOpens(cps[start + i], cps[start + i + 1], cSqB[i], cSqT[i + 1])) {
                            openCount++
                        }
                    }
                    if (openCount > 0) {
                        val each = room / openCount
                        if (each <= MAX_GAP * em) {
                            for (i in 0 until visibleLen - 1) {
                                if (gapOpens(cps[start + i], cps[start + i + 1], cSqB[i], cSqT[i + 1])) {
                                    gaps[i] = each
                                }
                            }
                        }
                    }
                }
            }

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

            out.add(
                ComposedVerticalColumn(
                    utf16Start = colUStart,
                    utf16End = colUEnd,
                    height = offsets[colULen],
                    offsets = offsets,
                    centerOffsets = centers,
                ),
            )
        }
        return out
    }

    /**
     * Vertical-axis squeezable blank room for a punctuation mark in `vertical-rl` mode.
     * - Rotated brackets (`「『（《【〔〈［｛〖〘` and their closers) rotate 90° CW, so their
     *   horizontal left/right blank maps directly to vertical top/bottom blank!
     * - Corner punctuation (`，。、：；`) is drawn in the upper-right of the vertical cell
     *   (`y - 0.24em`), leaving its bottom ~42% of the cell blank.
     */
    /**
     * Vertical-axis squeezable blank room for a punctuation mark in `vertical-rl` mode.
     * - Upright full-height marks (`！`, `？`, `．`) occupy the full vertical cell and must NOT
     *   be squeezed vertically.
     * - Corner punctuation (`，`, `。`, `、`, `：`, `；`) sits in the upper half (or compact center
     *   for `︰`), leaving the bottom ~42% blank.
     * - Vertical brackets (`「」『』（）《》【】〔〕〈〉［］｛｝〖〗〘〙` and curly quotes mapped to
     *   `﹁﹂﹃﹄`) have ink in the bottom half (opening) or top half (closing).
     */
    private fun verticalPunctRoom(paint: Paint, ch: Char, open: Boolean, cellH: Float): Float {
        if (ch == '！' || ch == '？' || ch == '．') return 0f
        if (ch == '，' || ch == '。' || ch == '、' || ch == '：' || ch == '；') {
            return cellH * 0.42f
        }
        if ((ch == '“' || ch == '”' || ch == '‘' || ch == '’') && paint.hasGlyph("﹁")) {
            return cellH * 0.42f
        }
        val m = probePunct(paint, ch, open)
        if (m.roomRatio > 0f) {
            return (m.roomRatio * paint.textSize).coerceAtMost(cellH * 0.48f)
        }
        return 0f
    }

    /** KLREQ §7.3.3 Korean punctuation spacing and squeezing (port of desktop `apply_ko_punctuation`). */
    private fun applyKoPunctuation(
        n: Int,
        cps: IntArray,
        spaces: FloatArray,
        sqL: FloatArray,
        sqR: FloatArray,
        pKind: ByteArray,
        pRoom: FloatArray,
        em: Float,
    ) {
        for (i in 1 until n) {
            val a = cps[i - 1]
            val b = cps[i]
            if (Character.isWhitespace(a) || Character.isWhitespace(b)) continue
            val closing = isKoClose(a)
            val opening = isKoOpen(b)
            if (!closing && !opening) continue
            val after = if (pKind[i - 1].toInt() == 2) pRoom[i - 1] else 0f
            val before = if (pKind[i].toInt() == 1) pRoom[i] else 0f
            when {
                (closing && opening) || (closing && isKoMiddle(b)) || (isKoMiddle(a) && opening) -> {
                    sqR[i - 1] = after
                    sqL[i] = before
                    spaces[i] = em * if (closing && opening) 0.5f else 0.25f
                }
                opening && isKoOpen(a) -> {
                    sqL[i] = before
                }
                closing && isKoClose(b) -> {
                    sqR[i - 1] = after
                }
                opening && i + 1 < n && isKoOpen(cps[i + 1]) -> {
                    spaces[i] = (em * 0.5f - before).coerceAtLeast(0f)
                }
                closing && i >= 2 && isKoClose(cps[i - 2]) -> {
                    spaces[i] = (em * 0.5f - after).coerceAtLeast(0f)
                }
            }
        }
    }

    private fun isKoSpaceLocal(cps: IntArray, ws: FloatArray, start: Int, count: Int, i: Int): Boolean {
        if (i <= 0 || i + 1 >= count) return false
        val idx = start + i
        if (cps[idx] != ' '.code || ws[idx] <= 0f) return false
        val prev = cps[idx - 1]
        val next = cps[idx + 1]
        return (isAlnum(prev) || isKoLetter(prev)) && (isAlnum(next) || isKoLetter(next))
    }

    /** Compress punctuation whitespace first (right to left), then CJK–Latin gaps down to 50%. */
    private fun compressLine(
        start: Int,
        count: Int,
        pKind: ByteArray,
        pRoom: FloatArray,
        lSqL: FloatArray,
        lSqR: FloatArray,
        lSpace: FloatArray,
        needIn: Float,
    ) {
        var need = needIn
        for (i in count - 1 downTo 0) {
            val idx = start + i
            val kind = pKind[idx].toInt()
            val room = when {
                kind == 1 && lSqL[i] == 0f -> pRoom[idx]
                kind == 2 && lSqR[i] == 0f -> pRoom[idx]
                else -> 0f
            }
            if (room > 0f) {
                val take = min(need, room)
                if (kind == 1) lSqL[i] += take else lSqR[i] += take
                need -= take
                if (need <= 0f) return
            }
        }
        var totalSpace = 0f
        for (i in 1 until count) totalSpace += lSpace[i]
        if (totalSpace > 0f) {
            val scale = (1f - need / totalSpace).coerceAtLeast(0.5f)
            for (i in 1 until count) lSpace[i] *= scale
        }
    }

    /** KLREQ §7.2 Korean justification (port of desktop `spread_korean`). */
    private fun spreadKorean(
        cps: IntArray,
        ws: FloatArray,
        start: Int,
        visibleLen: Int,
        syllables: Boolean,
        em: Float,
        room: Float,
        gaps: FloatArray,
    ) {
        var left = room
        val cap = if (syllables) 0.5f else 1.0f
        var spaceRoom = 0f
        for (i in 0 until visibleLen) {
            if (isKoSpaceLocal(cps, ws, start, visibleLen, i)) {
                spaceRoom += ws[start + i] * cap
            }
        }
        if (spaceRoom > 0f) {
            val k = (left / spaceRoom).coerceAtMost(1f)
            for (i in 0 until visibleLen) {
                if (isKoSpaceLocal(cps, ws, start, visibleLen, i)) {
                    gaps[i] = ws[start + i] * cap * k
                }
            }
            left -= spaceRoom * k
        }
        if (left > 0.01f) {
            var count = 0
            for (i in 0 until visibleLen - 1) {
                if (isKoLetterGap(cps[start + i], cps[start + i + 1])) count++
            }
            if (count > 0) {
                val maxEach = if (syllables) MAX_GAP * em else 0.03f * em
                val each = (left / count).coerceAtMost(maxEach)
                for (i in 0 until visibleLen - 1) {
                    if (isKoLetterGap(cps[start + i], cps[start + i + 1])) {
                        gaps[i] += each
                    }
                }
            }
        }
    }

    private class LinePlan(
        val start: Int,
        val end: Int,
        val next: Int,
        val shrink: Float,
    )

    /**
     * Optimal backward DP line composer (CLREQ / KLREQ), direct port of desktop
     * `src/desktop/typography.rs::plan_lines`.
     */
    private fun planLines(
        n: Int,
        cps: IntArray,
        ws: FloatArray,
        spaces: FloatArray,
        sqL: FloatArray,
        sqR: FloatArray,
        pKind: ByteArray,
        pRoom: FloatArray,
        width: Float,
        indent: Float,
        em: Float,
        justify: Boolean,
        korean: Boolean,
        koSyllables: Boolean,
        midWordPenalty: Double,
        midWordAgainPenalty: Double,
    ): List<LinePlan> {
        val sumNatural = DoubleArray(n + 1)
        val sumMin = DoubleArray(n + 1)
        val sumGaps = IntArray(n + 1)
        val sumStretch = DoubleArray(n + 1)
        val sumLetters = IntArray(n + 1)
        val sumVisible = IntArray(n + 1)

        var mNatural = 0.0
        var mMin = 0.0
        var mGaps = 0
        var mStretch = 0.0
        var mLetters = 0
        var mVisible = 0

        for (i in 0 until n) {
            val adv = (spaces[i] + ws[i] - sqL[i] - sqR[i]).toDouble()
            if (cps[i] != ' '.code) mVisible = i + 1
            mNatural += adv
            if (!korean) {
                val room = when {
                    pKind[i].toInt() == 1 && sqL[i] == 0f -> pRoom[i]
                    pKind[i].toInt() == 2 && sqR[i] == 0f -> pRoom[i]
                    else -> 0f
                }
                mMin += adv - (room + spaces[i] * 0.5f).toDouble()
                if (i > 0 && gapOpens(cps[i - 1], cps[i], sqR[i - 1], sqL[i])) mGaps++
                if (isAlnum(cps[i])) mLetters++
            } else {
                val space = isKoSpace(cps, ws, i)
                mMin += adv - if (justify && !koSyllables && space) ws[i].toDouble() * 0.2 else 0.0
                if (space) {
                    mStretch += ws[i].toDouble() * if (koSyllables) 0.5 else 1.0
                }
                if (i > 0 && isKoLetterGap(cps[i - 1], cps[i])) mGaps++
                if (isHangulSyllable(cps[i])) mLetters++
            }
            sumNatural[i + 1] = mNatural
            sumMin[i + 1] = mMin
            sumGaps[i + 1] = mGaps
            sumStretch[i + 1] = mStretch
            sumLetters[i + 1] = mLetters
            sumVisible[i + 1] = mVisible
        }

        fun measure(i: Int): Float = width - if (i == 0) indent else 0f
        fun visible(i: Int, j: Int): Int = maxOf(sumVisible[j], i)
        fun natural(i: Int, j: Int): Float =
            (sumNatural[visible(i, j)] - sumNatural[i]).toFloat() - spaces[i]
        fun canBreakAt(a: Int, b: Int): Boolean =
            if (korean) koBreakOk(a, b, koSyllables) else breakOk(a, b)

        val lines = ArrayList<LinePlan>()
        var start = 0
        while (start < n) {
            var end = start
            while (end < n && cps[end] != '\n'.code) end++
            val next = end + if (end < n) 1 else 0
            if (start == end || natural(start, end) <= measure(start) + 0.01f) {
                lines.add(LinePlan(start, end, next, 0f))
                start = next
                continue
            }

            val breaks = IntArray(end - start + 2)
            var bLen = 0
            breaks[bLen++] = start
            for (i in start + 1 until end) {
                if (canBreakAt(cps[i - 1], cps[i])) breaks[bLen++] = i
            }
            breaks[bLen++] = end

            val cost = DoubleArray(bLen)
            val choices = IntArray(bLen) { -1 }

            for (k in bLen - 2 downTo 0) {
                val i = breaks[k]
                val avail = measure(i)
                val leadingGap = spaces[i] * if (korean) 1.0f else 0.5f

                // Binary search: count of candidates in breaks[k+1..bLen-1] that fit with max compression.
                var lo = k + 1
                var hi = bLen
                while (lo < hi) {
                    val mid = (lo + hi) ushr 1
                    val j = breaks[mid]
                    val minW = (sumMin[visible(i, j)] - sumMin[i]).toFloat() - leadingGap
                    if (minW <= avail + 0.01f) lo = mid + 1 else hi = mid
                }
                val lastFit = lo - 1

                var best = Double.POSITIVE_INFINITY
                val firstTry = maxOf(k + 1, lastFit - 7)
                for (b in lastFit downTo firstTry) {
                    val j = breaks[b]
                    val room = avail - natural(i, j)
                    val vis = visible(i, j)
                    val gaps = (sumGaps[vis] - sumGaps[i + 1]).coerceAtLeast(0)
                    val stretch = if (!korean) {
                        gaps * em * MAX_GAP
                    } else {
                        (sumStretch[vis] - sumStretch[i]).toFloat() +
                            gaps * em * if (koSyllables) MAX_GAP else 0.03f
                    }
                    val badness: Double = when {
                        j == end && i != start && (sumLetters[j] - sumLetters[i]) == 1 && (justify || korean) -> {
                            // Avoid a lonely 1-character orphan on the final line of a paragraph.
                            100.0
                        }
                        room < -0.01f -> {
                            // Prefer gentle punctuation compression over stretching the whole line.
                            0.35 * (room / em).toDouble().pow(2)
                        }
                        j == end || !justify -> 0.0
                        room <= stretch + 0.01f -> {
                            val floor = if (korean) 0.01f else em * MAX_GAP
                            (room / maxOf(stretch, floor)).toDouble().pow(2)
                        }
                        else -> 2.0 + (room / em).toDouble().pow(2)
                    }
                    val words: Double = if (korean && midWordPenalty > 0.0) {
                        val inI = i > start && i < end && isMidWord(cps[i - 1], cps[i])
                        val inJ = j > start && j < end && isMidWord(cps[j - 1], cps[j])
                        when {
                            inI && inJ -> midWordPenalty + midWordAgainPenalty
                            inJ -> midWordPenalty
                            else -> 0.0
                        }
                    } else {
                        0.0
                    }
                    val score = cost[b] + 1.0 + badness + words
                    if (score < best) {
                        best = score
                        choices[k] = b
                    }
                    if (!justify && !korean) break
                }
                cost[k] = if (best.isFinite()) best else cost[k + 1] + 1000.0
            }

            var i = start
            while (i < end) {
                // partitionPoint for breaks[k] >= i
                var lo = 0
                var hi = bLen
                while (lo < hi) {
                    val mid = (lo + hi) ushr 1
                    if (breaks[mid] < i) lo = mid + 1 else hi = mid
                }
                val k = lo
                val j = if (k < bLen && breaks[k] == i && choices[k] >= 0) {
                    breaks[choices[k]]
                } else {
                    // Emergency break for an unbreakable token wider than the measure.
                    var jj = i + 1
                    while (jj < end && (isPaired(cps[jj - 1], cps[jj]) || natural(i, jj + 1) <= measure(i) + 0.01f)) {
                        jj++
                    }
                    var llo = 0
                    var lhi = bLen
                    while (llo < lhi) {
                        val mid = (llo + lhi) ushr 1
                        if (breaks[mid] <= jj) llo = mid + 1 else lhi = mid
                    }
                    if (llo > 0 && breaks[llo - 1] > i) breaks[llo - 1] else jj
                }
                val shrink = (natural(i, j) - measure(i)).coerceAtLeast(0f)
                val lineNext = if (j == end) next else j
                lines.add(LinePlan(i, j, lineNext, shrink))
                i = j
            }
            start = next
        }
        return lines
    }
}
