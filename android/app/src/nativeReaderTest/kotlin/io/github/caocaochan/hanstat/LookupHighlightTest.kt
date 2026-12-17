package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LookupHighlightTest {
    private fun group(term: String, matchedLength: Int) = DictionaryLookupGroup(
        term = term,
        matchedLength = matchedLength,
        readings = emptyList(),
        freqs = emptyList(),
        senses = emptyList(),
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
}
