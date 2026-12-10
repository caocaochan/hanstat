package io.github.caocaochan.hanstat

import android.content.Context
import android.util.LruCache
import io.github.caocaochan.hanstat.readerbridge.DictInfo
import io.github.caocaochan.hanstat.readerbridge.DictLookupGroup
import io.github.caocaochan.hanstat.readerbridge.DictionaryEngine
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossRef
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import java.io.File
import java.io.InputStream

internal data class InstalledDictionary(
    val id: String,
    val title: String,
    val revision: String,
    val author: String,
    val sourceLanguage: String,
    val enabled: Boolean,
    val position: Int,
    val termCount: Int,
    val freqCount: Int,
    val maxLen: Int,
    val bytes: Long = 0L,
) {
    val languageLabel: String
        get() = when {
            sourceLanguage.equals("ko", ignoreCase = true) -> "Korean"
            sourceLanguage.startsWith("zh", ignoreCase = true) -> "Chinese"
            sourceLanguage.equals("ja", ignoreCase = true) -> "Japanese"
            sourceLanguage.isNotBlank() -> sourceLanguage
            else -> inferDictionaryLanguageFromTitle(title)
        }
}

private fun inferDictionaryLanguageFromTitle(title: String): String {
    val lower = title.lowercase()
    if (title.any { it in '\uAC00'..'\uD7AF' || it in '\u1100'..'\u11FF' || it in '\u3130'..'\u318F' } ||
        lower.contains("krdict") || lower.contains("korean") || lower.contains("nikl")
    ) {
        return "Korean"
    }
    if (title.any { it in '\u3040'..'\u30FF' } || lower.contains("jmdict") || lower.contains("japanese")) {
        return "Japanese"
    }
    // Older Yomitan Chinese dictionaries (e.g. CC-CEDICT, MoeDict) often omit sourceLanguage;
    // match desktop `src/dict/store.rs` which defaults unspecified non-Korean dicts to Chinese.
    return "Chinese"
}

/** One-click starter dictionaries matching desktop `src/dict/jobs.rs`. */
internal data class DefaultDictionarySpec(
    val id: String,
    val title: String,
    val languageLabel: String,
    val subtitle: String,
    val url: String,
    val matchTokens: List<String>,
)

internal val DefaultDictionaries: List<DefaultDictionarySpec> = listOf(
    DefaultDictionarySpec(
        id = "cc-cedict",
        title = "CC-CEDICT",
        languageLabel = "Chinese",
        subtitle = "Chinese–English · MarvNC (CC BY-SA 4.0)",
        url = "https://github.com/MarvNC/cc-cedict-yomitan/releases/latest/download/CC-CEDICT.zip",
        matchTokens = listOf("cc-cedict", "cedict"),
    ),
    DefaultDictionarySpec(
        id = "krdict-en",
        title = "KRDICT EN",
        languageLabel = "Korean",
        subtitle = "Korean–English with examples · Lyroxide v2.0.0",
        url = "https://github.com/Lyroxide/yomitan-ko-dic/releases/download/2.0.0/KO-EN.KRDICT.261203.zip",
        matchTokens = listOf("krdict", "한국어기초사전"),
    ),
    DefaultDictionarySpec(
        id = "ko-ipa",
        title = "Korean Pronunciation",
        languageLabel = "Korean",
        subtitle = "Korean IPA pronunciations · Lyroxide v2.0.0",
        url = "https://github.com/Lyroxide/yomitan-ko-dic/releases/download/2.0.0/IPA.Korean.Pronunciation.261203.zip",
        matchTokens = listOf("pronunciation", "발음", "ipa"),
    ),
)

internal fun isDefaultDictionaryInstalled(
    spec: DefaultDictionarySpec,
    installed: List<InstalledDictionary>,
): Boolean = installed.any { dict ->
    val lower = dict.title.lowercase()
    spec.matchTokens.any { token -> lower.contains(token) }
}

internal data class DictionarySense(
    val dictionaryId: String,
    val dictionaryTitle: String,
    val reading: String,
    val tags: String,
    /** Plain lines, for Anki and text uses. */
    val glosses: List<String>,
    val score: Int,
    /** The glossary with its look, for the popup. */
    val lines: List<GlossLine> = emptyList(),
    /** All of [lines], when the lookup sent only some: past the popup's first senses, or closed folds. */
    val loadLines: (() -> List<GlossLine>)? = null,
)

internal data class DictionaryFreqBadge(
    val dictionaryTitle: String,
    val display: String,
    val value: Int,
)

internal data class DictionaryLookupGroup(
    val term: String,
    /** Korean: endings taken off and irregular changes undone, outermost first. */
    val trace: List<String> = emptyList(),
    val matchedLength: Int,
    val readings: List<String>,
    val freqs: List<DictionaryFreqBadge>,
    val senses: List<DictionarySense>,
    /** The book's word, which no dictionary has whole (desktop `Group::unlisted`). */
    val unlisted: Boolean = false,
    /** Its other written forms (Traditional / Simplified) the dictionaries name. */
    val forms: List<String> = emptyList(),
)

internal class YomitanDictionaryStore(
    context: Context,
    dirName: String = "dictionaries",
) : AutoCloseable {
    private val appContext = context.applicationContext
    private val rootDir = File(appContext.filesDir, dirName)
    private val lock = Any()
    private var engine: DictionaryEngine? = null
    private val lookupCache = LruCache<String, List<DictionaryLookupGroup>>(128)
    private val linesCache = LruCache<GlossRef, List<GlossLine>>(256)

    private fun openEngine(): DictionaryEngine {
        synchronized(lock) {
            engine?.let { return it }
            return DictionaryEngine.open(rootDir.path).also { engine = it }
        }
    }

    private fun clearCache() {
        synchronized(lookupCache) { lookupCache.evictAll() }
        synchronized(linesCache) { linesCache.evictAll() }
    }

    fun list(): List<InstalledDictionary> = openEngine().list().map { it.toModel() }

    fun setEnabled(id: String, enabled: Boolean): List<InstalledDictionary> {
        clearCache()
        return openEngine().setEnabled(id, enabled).map { it.toModel() }
    }

    fun move(id: String, delta: Int): List<InstalledDictionary> {
        clearCache()
        return openEngine().moveDictionary(id, delta).map { it.toModel() }
    }

    fun remove(id: String): List<InstalledDictionary> {
        clearCache()
        return openEngine().remove(id).map { it.toModel() }
    }

    fun applySyncedConfig(orderedTitles: List<String>, enabledTitles: List<String>?): List<InstalledDictionary> {
        clearCache()
        return openEngine().applySyncedConfig(orderedTitles, enabledTitles).map { it.toModel() }
    }

    fun importZip(stream: InputStream): InstalledDictionary {
        val temp = File.createTempFile("yomitan-import-", ".zip", appContext.cacheDir)
        try {
            temp.outputStream().buffered(256 * 1024).use { out ->
                stream.copyTo(out, 256 * 1024)
            }
            return importZipFile(temp)
        } finally {
            temp.delete()
        }
    }

    fun importZipFd(fd: Int): InstalledDictionary {
        clearCache()
        return openEngine().importZipFd(fd).toModel()
    }

    fun importZipFile(zipFile: File): InstalledDictionary {
        clearCache()
        return openEngine().importZip(zipFile.path).toModel()
    }

    fun cachedLookup(rawText: String): List<DictionaryLookupGroup>? {
        val key = rawText.trim()
        if (key.isEmpty()) return emptyList()
        return synchronized(lookupCache) { lookupCache.get(key) }
    }

    /**
     * Look up [rawText]. With [matcher] (the reader's word cut), Chinese
     * words written apart (说了梦话) and doubled forms (高高兴兴) are found
     * too, as on the desktop.
     */
    fun lookup(rawText: String, matcher: VocabMatcher? = null): List<DictionaryLookupGroup> {
        val key = rawText.trim()
        if (key.isEmpty()) return emptyList()
        synchronized(lookupCache) {
            lookupCache.get(key)?.let { return it }
        }
        val engine = openEngine()
        val raw = if (matcher == null) engine.lookup(key) else engine.lookupInBook(key, matcher)
        val results = raw.map { it.toModel() }
        synchronized(lookupCache) { lookupCache.put(key, results) }
        return results
    }

    /** The styled lines of a sense the lookup left for later (about 0.1–0.5 ms). */
    fun glossLines(ref: GlossRef): List<GlossLine> {
        synchronized(linesCache) { linesCache.get(ref)?.let { return it } }
        val lines = runCatching { openEngine().glossLines(ref) }.getOrDefault(emptyList())
        synchronized(linesCache) { linesCache.put(ref, lines) }
        return lines
    }

    override fun close() {
        clearCache()
        synchronized(lock) {
            engine?.destroy()
            engine = null
        }
    }

    private fun DictInfo.toModel() = InstalledDictionary(
        id = id,
        title = title,
        revision = revision,
        author = author,
        sourceLanguage = sourceLanguage,
        enabled = enabled,
        position = position.toInt(),
        termCount = termCount.toInt(),
        freqCount = freqCount.toInt(),
        maxLen = maxLen.toInt(),
        bytes = bytes.toLong(),
    )

    private fun DictLookupGroup.toModel() = DictionaryLookupGroup(
        term = term,
        trace = trace,
        matchedLength = matchedLength.toInt(),
        readings = readings,
        freqs = freqs.map { DictionaryFreqBadge(it.dictionaryTitle, it.display, it.value) },
        senses = senses.map {
            DictionarySense(
                it.dictionaryId, it.dictionaryTitle, it.reading, it.tags, it.glosses, it.score, it.lines,
                it.deferred?.let { ref -> { glossLines(ref) } },
            )
        },
        forms = forms,
    )
}
