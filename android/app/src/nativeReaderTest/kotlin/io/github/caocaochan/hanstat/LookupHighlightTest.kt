package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LookupHighlightTest {
    private fun group(
        term: String,
        matchedLength: Int,
        extraSpansUtf16: List<Int> = emptyList(),
    ) = DictionaryLookupGroup(
        term = term,
        matchedLength = matchedLength,
        readings = emptyList(),
        freqs = emptyList(),
        senses = emptyList(),
        extraSpansUtf16 = extraSpansUtf16,
    )

    @Test
    fun highlightRangeCoversInflectedJapaneseAndKoreanWords() {
        val state = ReaderLookupState()
        val jaText = "座りますか？」"
        state.open(
            text = jaText,
            location = ReaderPosition(chapter = 2, offset = 100),
            endOffset = 100 + jaText.length,
            span = null,
            results = listOf(group(term = "座る", matchedLength = 4), group(term = "座り", matchedLength = 2)),
            perfId = null,
        )
        assertEquals(100 until 104, state.highlightRangeFor(2))

        val kanaText = "たべていた。"
        state.open(
            text = kanaText,
            location = ReaderPosition(chapter = 2, offset = 20),
            endOffset = 20 + kanaText.length,
            span = null,
            results = listOf(group(term = "食べる", matchedLength = 5)),
            perfId = null,
        )
        assertEquals(20 until 25, state.highlightRangeFor(2))

        val koText = "먹었어요."
        state.open(
            text = koText,
            location = ReaderPosition(chapter = 2, offset = 50),
            endOffset = 50 + koText.length,
            span = null,
            results = listOf(group(term = "먹다", matchedLength = 4)),
            perfId = null,
        )
        assertEquals(50 until 54, state.highlightRangeFor(2))
    }

    @Test
    fun highlightRangeConvertsCodePointsToUtf16AndSkipsLeadingWhitespace() {
        val state = ReaderLookupState()
        val extB = "\uD840\uDC00" // 1 Unicode code point, 2 UTF-16 code units
        val text = "${extB}りますか"
        state.open(
            text = text,
            location = ReaderPosition(chapter = 0, offset = 10),
            endOffset = 10 + text.length,
            span = null,
            results = listOf(group(term = "${extB}る", matchedLength = 4)),
            perfId = null,
        )
        // 2 UTF-16 units for extB + 3 UTF-16 units for ります = 5 UTF-16 units.
        assertEquals(10 until 15, state.highlightRangeFor(0))

        val padded = "　座りますか"
        state.open(
            text = padded,
            location = ReaderPosition(chapter = 0, offset = 30),
            endOffset = 30 + padded.length,
            span = null,
            results = listOf(group(term = "座る", matchedLength = 4)),
            perfId = null,
        )
        assertEquals(31 until 35, state.highlightRangeFor(0))
    }

    @Test
    fun latinContextExtraSpansAlignAccentedHyphenatedAndDiscontinuousHighlights() {
        val state = ReaderLookupState()

        // Accented French word tapped mid-word ("Médor" at sliceStart=40, extraSpans=[0, 5])
        val medorGroup = group(term = "Médor", matchedLength = 5, extraSpansUtf16 = listOf(0, 5))
        val medorSpans = resolveLatinHighlightRanges(medorGroup, sliceStart = 40, chapterLength = 200)
        assertEquals(listOf(40 until 45), medorSpans)
        state.open(
            text = "Médor",
            location = ReaderPosition(chapter = 1, offset = 40),
            endOffset = 45,
            span = null,
            results = listOf(medorGroup),
            perfId = null,
            resolvedHighlights = medorSpans,
        )
        assertEquals(listOf(40 until 45), state.highlightRangesFor(1))
        assertEquals(40 until 45, state.highlightRangeFor(1))

        // Hyphenated French word ("Yvonne, est-ce aussi", sliceStart=100, "est-ce" at 8..14)
        val estCeGroup = group(term = "être", matchedLength = 6, extraSpansUtf16 = listOf(8, 14))
        val estCeSpans = resolveLatinHighlightRanges(estCeGroup, sliceStart = 100, chapterLength = 300)
        assertEquals(listOf(108 until 114), estCeSpans)
        state.open(
            text = "est-ce",
            location = ReaderPosition(chapter = 1, offset = 108),
            endOffset = 114,
            span = null,
            results = listOf(estCeGroup),
            perfId = null,
            resolvedHighlights = estCeSpans,
        )
        assertEquals(listOf(108 until 114), state.highlightRangesFor(1))

        // Discontinuous German separable verb ("Er ruft mich an.", sliceStart=200, "ruft" 3..7 & "an" 13..15)
        val sepGroup = group(term = "anrufen", matchedLength = 2, extraSpansUtf16 = listOf(3, 7, 13, 15))
        val sepSpans = resolveLatinHighlightRanges(sepGroup, sliceStart = 200, chapterLength = 400)
        assertEquals(listOf(203 until 207, 213 until 215), sepSpans)
        state.open(
            text = "ruft",
            location = ReaderPosition(chapter = 1, offset = 203),
            endOffset = 207,
            span = null,
            results = listOf(sepGroup),
            perfId = null,
            resolvedHighlights = sepSpans,
        )
        assertEquals(listOf(203 until 207, 213 until 215), state.highlightRangesFor(1))
        assertEquals(emptyList<IntRange>(), state.highlightRangesFor(0))
    }

    @Test
    fun wordTokenRecognizesAccentedLatinWhileSeparatingPunctuationAndCjk() {
        for (ch in listOf('M', 'é', 'ç', 'ü', 'ß', 'ñ', 'œ', '0', '\u0301', '\u00AD')) {
            assertTrue("expected word token: $ch", NativePageView.isWordToken(ch.code))
            assertTrue("expected lookup char: $ch", NativePageView.isLookupChar(ch.code))
        }
        for (ch in listOf('-', '\'', '’', ' ', '.', ',', '?', '«', '»')) {
            assertFalse("expected non-word token: $ch", NativePageView.isWordToken(ch.code))
            assertFalse("expected non-lookup char: $ch", NativePageView.isLookupChar(ch.code))
        }
        for (ch in listOf('汉', '座', 'り', 'カ', 'ー', '々', '먹', '으', '로')) {
            assertFalse("CJK/Hangul should not walk back as word token: $ch", NativePageView.isWordToken(ch.code))
            assertTrue("CJK/Hangul should be lookup char: $ch", NativePageView.isLookupChar(ch.code))
        }
        for (ch in listOf('먹', '으', '로', 'ㄱ')) {
            assertTrue("expected Hangul: $ch", NativePageView.isHangul(ch.code))
        }
    }
}
