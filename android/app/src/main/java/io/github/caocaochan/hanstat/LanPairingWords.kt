package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.syncDanmeiApplySuggestion
import io.github.caocaochan.hanstat.readerbridge.syncDanmeiClosestWord
import io.github.caocaochan.hanstat.readerbridge.syncDanmeiSplitTokens
import io.github.caocaochan.hanstat.readerbridge.syncDanmeiSuggestions
import io.github.caocaochan.hanstat.readerbridge.syncDanmeiWords
import io.github.caocaochan.hanstat.readerbridge.syncParseDanmeiCode

/**
 * 256 short (3–6 letter) danmei-themed words for manual LAN pairing codes (3 words = 24 bits).
 * Backed directly by `hanstat_reading_core::lan` via UniFFI.
 */
internal object LanPairingWords {
    val WORDS: List<String> by lazy { syncDanmeiWords() }

    sealed interface ParseResult {
        data class Valid(val canonical: String, val words: List<String>) : ParseResult
        data class Invalid(val message: String) : ParseResult
    }

    /** Parse a user-entered 3-word danmei code into canonical `word1-word2-word3`. */
    fun parse(input: String): ParseResult = try {
        val canonical = syncParseDanmeiCode(input)
        ParseResult.Valid(canonical, canonical.split('-'))
    } catch (e: Exception) {
        ParseResult.Invalid(e.message ?: "Enter all 3 words from the pairing code on desktop.")
    }

    fun splitTokens(input: String): List<String> = syncDanmeiSplitTokens(input)

    /**
     * Suggest matching words for the word currently being typed at the end of [input].
     * Returns empty once 3 complete valid words are already entered.
     */
    fun suggestionsForInput(input: String, limit: Int = 5): List<String> =
        syncDanmeiSuggestions(input, limit.coerceAtLeast(0).toUInt())

    /** Replace the active trailing partial word with [chosen] and append a space if more words remain. */
    fun applySuggestion(input: String, chosen: String): String =
        syncDanmeiApplySuggestion(input, chosen)

    fun closestWord(word: String): String? = syncDanmeiClosestWord(word)
}
