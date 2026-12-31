package io.github.caocaochan.hanstat

import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.LangVocabInput
import io.github.caocaochan.hanstat.readerbridge.VocabSnapshotInput
import io.github.caocaochan.hanstat.readerbridge.foldChineseT2s
import io.github.caocaochan.hanstat.readerbridge.syncMergeReadBooksJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeVocabularyJson
import java.io.File
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

internal val ALL_VOCAB_LANGS = BookLanguage.supportedCodes

internal fun normalizeVocabLang(code: String?): String = when (code?.lowercase()?.substringBefore('-')?.substringBefore('_')) {
    "ko", "kor" -> "ko"
    "ja", "jpn" -> "ja"
    "en", "eng" -> "en"
    "de", "deu", "ger" -> "de"
    "fr", "fra", "fre" -> "fr"
    "es", "spa" -> "es"
    "id", "ind", "in" -> "id"
    else -> "zh"
}

internal data class ImportedWordList(
    val id: String,
    val name: String,
    val lang: String,
    val enabled: Boolean,
    val words: List<String>,
    val updatedAt: Long = 0L,
    val wordAdded: Map<String, Long> = emptyMap(),
    val wordRemoved: Map<String, Long> = emptyMap(),
)

internal data class ReadBookRecord(
    val bookId: String,
    val title: String,
    val lang: String,
    val minCount: Int,
    val percent: Int,
    val words: List<String>,
    val markedAt: Long,
    /** Optional reading dates (epoch days), for Stats › Characters read over time (desktop `ReadBook.started`/`finished`). */
    val started: Long? = null,
    val finished: Long? = null,
    /** The book's characters when it was marked: a dated book spreads those the reader didn't time over its days. */
    val han: Long = 0,
    /** True when the user marked the book read without adding words to learned-from-reading vocabulary. */
    val noWords: Boolean = false,
)

internal data class VocabularyState(
    val hsk2025Levels: Set<Int> = emptySet(),
    val hsk2021Levels: Set<Int> = emptySet(),
    val hsk2Levels: Set<Int> = emptySet(),
    val tocflLevels: Set<Int> = emptySet(),
    val koreanLevels: Set<Int> = emptySet(),
    val jlptLevels: Set<Int> = emptySet(),
    val cefrEnLevels: Set<Int> = emptySet(),
    val cefrDeLevels: Set<Int> = emptySet(),
    val cefrFrLevels: Set<Int> = emptySet(),
    val cefrEsLevels: Set<Int> = emptySet(),
    val cefrIdLevels: Set<Int> = emptySet(),
    val markedKnownByLang: Map<String, List<String>> = emptyMap(),
    val markedUnknownByLang: Map<String, List<String>> = emptyMap(),
    val namesByLang: Map<String, List<String>> = emptyMap(),
    val wordLists: List<ImportedWordList> = emptyList(),
    val readBooks: List<ReadBookRecord> = emptyList(),
    val acrossByLang: Map<String, List<String>> = emptyMap(),
    val takenBackByLang: Map<String, List<String>> = emptyMap(),
    val matchScriptVariants: Boolean = true,
    /** Every form of a known word is known; off, each form is a word of its own in the reader. */
    val matchWordForms: Boolean = true,
    // LWW sync metadata so unchecked levels, removed words, Unknown->Known promotions,
    // deleted lists, and removed names/taken-back words propagate reliably across devices.
    val levelStates: Map<String, Long> = emptyMap(),
    val wordStates: Map<String, Map<String, LanVocabWordMark>> = emptyMap(),
    val nameStates: Map<String, Map<String, Long>> = emptyMap(),
    val takenBackStates: Map<String, Map<String, Long>> = emptyMap(),
    val deletedLists: Map<String, Long> = emptyMap(),
) {
    fun markedKnown(lang: String): List<String> = markedKnownByLang[normalizeVocabLang(lang)].orEmpty()
    fun markedUnknown(lang: String): List<String> = markedUnknownByLang[normalizeVocabLang(lang)].orEmpty()
    fun names(lang: String): List<String> = namesByLang[normalizeVocabLang(lang)].orEmpty()
    fun across(lang: String): List<String> = acrossByLang[normalizeVocabLang(lang)].orEmpty()
    fun takenBack(lang: String): List<String> = takenBackByLang[normalizeVocabLang(lang)].orEmpty()

    fun levelsFor(kind: CurriculumKind): Set<Int> = when (kind) {
        CurriculumKind.HSK2025 -> hsk2025Levels
        CurriculumKind.HSK2021 -> hsk2021Levels
        CurriculumKind.HSK2 -> hsk2Levels
        CurriculumKind.TOCFL -> tocflLevels
        CurriculumKind.KOREAN -> koreanLevels
        CurriculumKind.JLPT -> jlptLevels
        CurriculumKind.CEFR_EN -> cefrEnLevels
        CurriculumKind.CEFR_DE -> cefrDeLevels
        CurriculumKind.CEFR_FR -> cefrFrLevels
        CurriculumKind.CEFR_ES -> cefrEsLevels
        CurriculumKind.CEFR_ID -> cefrIdLevels
    }

    fun levelsForLang(lang: String): Set<Int> = when (normalizeVocabLang(lang)) {
        "ko" -> koreanLevels
        "ja" -> jlptLevels
        "en" -> cefrEnLevels
        "de" -> cefrDeLevels
        "fr" -> cefrFrLevels
        "es" -> cefrEsLevels
        "id" -> cefrIdLevels
        else -> emptySet()
    }

    fun learnedWords(lang: String): List<String> {
        val code = normalizeVocabLang(lang)
        return buildList {
            readBooks.filter { it.lang == code }.forEach { addAll(it.words) }
            addAll(across(code))
        }
    }

    fun toSnapshotInput(
        anki: AnkiCardSnapshot,
        skipHapax: Boolean = false,
        syncedAnki: Map<String, AnkiStatusWords> = emptyMap(),
    ): VocabSnapshotInput = VocabSnapshotInput(
        hsk2025Levels = hsk2025Levels.sorted().map(Int::toByte).toByteArray(),
        hsk2021Levels = hsk2021Levels.sorted().map(Int::toByte).toByteArray(),
        hsk2Levels = hsk2Levels.sorted().map(Int::toByte).toByteArray(),
        tocflLevels = tocflLevels.sorted().map(Int::toByte).toByteArray(),
        perLang = ALL_VOCAB_LANGS.map { code ->
            val cards = anki[code]
            val synced = syncedAnki[code] ?: AnkiStatusWords()
            LangVocabInput(
                lang = code,
                curriculumLevels = levelsForLang(code).sorted().map(Int::toByte).toByteArray(),
                markedKnown = markedKnown(code),
                markedUnknown = markedUnknown(code),
                listWords = wordLists.filter { it.lang == code && it.enabled }.flatMap { it.words },
                names = names(code),
                learnedReading = learnedWords(code),
                takenBack = takenBack(code),
                ankiNew = cards.newWords,
                ankiLearning = cards.learningWords,
                ankiYoung = cards.youngWords,
                ankiMature = cards.matureWords,
                syncedAnkiNew = synced.newWords,
                syncedAnkiLearning = synced.learningWords,
                syncedAnkiYoung = synced.youngWords,
                syncedAnkiMature = synced.matureWords,
            )
        },
        matchScriptVariants = matchScriptVariants,
        matchWordForms = matchWordForms,
        skipHapax = skipHapax,
    )

    companion object {
        /** Stands in until the saved one is loaded. It says nothing about the words of the user. */
        val NotLoaded = VocabularyState()
    }
}

internal class VocabularyStore(context: Context) {
    private val dir = File(context.filesDir, "vocabulary")
    private val file = File(dir, "state.json")
    private val lock = Any()

    private var cachedState: VocabularyState? = null
    private var cachedStamp: Long = -1L
    private var cachedLen: Long = -1L

    /** There is a file that can't be read. The next [save] keeps it beside the new one. */
    private var unreadable = false

    fun load(): VocabularyState = synchronized(lock) {
        if (!file.isFile) {
            cachedState = VocabularyState()
            cachedStamp = -1L
            cachedLen = -1L
            return cachedState!!
        }
        val stamp = file.lastModified()
        val len = file.length()
        cachedState?.let { hit ->
            if (stamp == cachedStamp && len == cachedLen) return hit
        }
        val parsed = runCatching { parseState(JSONObject(file.readText(Charsets.UTF_8))) }.getOrElse {
            android.util.Log.w("Vocabulary", "The word file can't be read", it)
            unreadable = true
            return VocabularyState.NotLoaded
        }
        unreadable = false
        cachedState = parsed
        cachedStamp = stamp
        cachedLen = len
        return parsed
    }

    fun save(state: VocabularyState) = synchronized(lock) {
        dir.mkdirs()
        val payload = serializeState(state).toString()
        val tmp = File(dir, "state.json.tmp")
        java.io.FileOutputStream(tmp).use {
            it.write(payload.toByteArray(Charsets.UTF_8))
            // Before it takes the place of the old one, which is complete.
            it.fd.sync()
        }
        if (unreadable) {
            val kept = File(dir, "state.json.unreadable-${System.currentTimeMillis()}")
            if (!file.renameTo(kept)) throw java.io.IOException("The word file can't be read or kept, so nothing was saved.")
            unreadable = false
        }
        if (!tmp.renameTo(file)) {
            file.writeText(payload, Charsets.UTF_8)
            tmp.delete()
        }
        cachedState = state
        cachedStamp = file.lastModified()
        cachedLen = file.length()
    }

    fun clearAll() = save(VocabularyState())

    private fun levelStateKey(kind: CurriculumKind, level: Int): String = when (kind) {
        CurriculumKind.HSK2025 -> "hsk2025:$level"
        CurriculumKind.HSK2021 -> "hsk2021:$level"
        CurriculumKind.HSK2 -> "hsk2:$level"
        CurriculumKind.TOCFL -> "tocfl:$level"
        CurriculumKind.KOREAN -> "ko:$level"
        CurriculumKind.JLPT -> "ja:$level"
        CurriculumKind.CEFR_EN -> "en:$level"
        CurriculumKind.CEFR_DE -> "de:$level"
        CurriculumKind.CEFR_FR -> "fr:$level"
        CurriculumKind.CEFR_ES -> "es:$level"
        CurriculumKind.CEFR_ID -> "id:$level"
    }

    private fun nextWordMark(cur: VocabularyState, code: String, word: String, status: String, nowMs: Long): Map<String, Map<String, LanVocabWordMark>> {
        val prevMap = cur.wordStates[code].orEmpty()
        val prevAt = prevMap[word]?.at ?: 0L
        val ts = maxOf(nowMs, prevAt + 1L)
        return cur.wordStates + (code to (prevMap + (word to LanVocabWordMark(status, ts))))
    }

    private fun nextSigned(
        outer: Map<String, Map<String, Long>>,
        code: String,
        words: Collection<String>,
        positive: Boolean,
        nowMs: Long,
    ): Map<String, Map<String, Long>> {
        if (words.isEmpty()) return outer
        val prevMap = outer[code].orEmpty().toMutableMap()
        for (w in words) {
            val prevAbs = kotlin.math.abs(prevMap[w] ?: 0L)
            val ts = maxOf(nowMs, prevAbs + 1L)
            prevMap[w] = if (positive) ts else -ts
        }
        return outer + (code to prevMap)
    }

    fun setWordKnown(word: String, lang: String, known: Boolean): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val foldZh = code == "zh" && cur.matchScriptVariants
        val key = if (foldZh) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (foldZh) foldChineseT2s(candidate) == key else candidate == clean
        }
        val prevKnown = cur.markedKnown(code)
        val prevUnknown = cur.markedUnknown(code)
        val nextKnown = if (known) prevKnown.filterNot(matches) + clean else prevKnown.filterNot(matches)
        val nextUnknown = if (known) prevUnknown.filterNot(matches) else prevUnknown.filterNot(matches) + clean
        val status = if (known) "known" else "unknown"
        val updated = cur.copy(
            markedKnownByLang = cur.markedKnownByLang + (code to nextKnown),
            markedUnknownByLang = cur.markedUnknownByLang + (code to nextUnknown),
            wordStates = nextWordMark(cur, code, clean, status, nowMs),
        )
        save(updated)
        updated
    }

    /** Drops what was said about [word] by hand, so lists, books and Anki decide. */
    fun restoreMarkedUnknown(word: String, lang: String): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val foldZh = code == "zh" && cur.matchScriptVariants
        val key = if (foldZh) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (foldZh) foldChineseT2s(candidate) == key else candidate == clean
        }
        val updated = cur.copy(
            markedKnownByLang = cur.markedKnownByLang + (code to cur.markedKnown(code).filterNot(matches)),
            markedUnknownByLang = cur.markedUnknownByLang + (code to cur.markedUnknown(code).filterNot(matches)),
            wordStates = nextWordMark(cur, code, clean, "removed", nowMs),
        )
        save(updated)
        updated
    }

    fun clearManualMarks(lang: String): VocabularyState = synchronized(lock) {
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val prevMap = cur.wordStates[code].orEmpty().toMutableMap()
        (cur.markedKnown(code) + cur.markedUnknown(code)).forEach { w ->
            val prevAt = prevMap[w]?.at ?: 0L
            prevMap[w] = LanVocabWordMark("removed", maxOf(nowMs, prevAt + 1L))
        }
        val updated = cur.copy(
            markedKnownByLang = cur.markedKnownByLang - code,
            markedUnknownByLang = cur.markedUnknownByLang - code,
            wordStates = if (prevMap.isNotEmpty()) cur.wordStates + (code to prevMap) else cur.wordStates,
        )
        save(updated)
        updated
    }

    fun toggleLevel(kind: CurriculumKind, level: Int, enabled: Boolean): VocabularyState = synchronized(lock) {
        val cur = load()
        val nowMs = System.currentTimeMillis()
        fun Set<Int>.applyToggle() = if (enabled) this + level else this - level
        val lKey = levelStateKey(kind, level)
        val prevAbs = kotlin.math.abs(cur.levelStates[lKey] ?: 0L)
        val ts = maxOf(nowMs, prevAbs + 1L)
        val nextLevelStates = cur.levelStates + (lKey to if (enabled) ts else -ts)
        val updated = when (kind) {
            CurriculumKind.HSK2025 -> cur.copy(hsk2025Levels = cur.hsk2025Levels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.HSK2021 -> cur.copy(hsk2021Levels = cur.hsk2021Levels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.HSK2 -> cur.copy(hsk2Levels = cur.hsk2Levels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.TOCFL -> cur.copy(tocflLevels = cur.tocflLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.KOREAN -> cur.copy(koreanLevels = cur.koreanLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.JLPT -> cur.copy(jlptLevels = cur.jlptLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.CEFR_EN -> cur.copy(cefrEnLevels = cur.cefrEnLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.CEFR_DE -> cur.copy(cefrDeLevels = cur.cefrDeLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.CEFR_FR -> cur.copy(cefrFrLevels = cur.cefrFrLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.CEFR_ES -> cur.copy(cefrEsLevels = cur.cefrEsLevels.applyToggle(), levelStates = nextLevelStates)
            CurriculumKind.CEFR_ID -> cur.copy(cefrIdLevels = cur.cefrIdLevels.applyToggle(), levelStates = nextLevelStates)
        }
        save(updated)
        updated
    }

    fun setLevels(kind: CurriculumKind, levels: Set<Int>): VocabularyState = synchronized(lock) {
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val prev = cur.levelsFor(kind)
        val nextLevelStates = cur.levelStates.toMutableMap()
        for (lv in (prev + levels)) {
            val on = lv in levels
            if (on != (lv in prev)) {
                val lKey = levelStateKey(kind, lv)
                val prevAbs = kotlin.math.abs(nextLevelStates[lKey] ?: 0L)
                val ts = maxOf(nowMs, prevAbs + 1L)
                nextLevelStates[lKey] = if (on) ts else -ts
            }
        }
        val updated = when (kind) {
            CurriculumKind.HSK2025 -> cur.copy(hsk2025Levels = levels, levelStates = nextLevelStates)
            CurriculumKind.HSK2021 -> cur.copy(hsk2021Levels = levels, levelStates = nextLevelStates)
            CurriculumKind.HSK2 -> cur.copy(hsk2Levels = levels, levelStates = nextLevelStates)
            CurriculumKind.TOCFL -> cur.copy(tocflLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.KOREAN -> cur.copy(koreanLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.JLPT -> cur.copy(jlptLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.CEFR_EN -> cur.copy(cefrEnLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.CEFR_DE -> cur.copy(cefrDeLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.CEFR_FR -> cur.copy(cefrFrLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.CEFR_ES -> cur.copy(cefrEsLevels = levels, levelStates = nextLevelStates)
            CurriculumKind.CEFR_ID -> cur.copy(cefrIdLevels = levels, levelStates = nextLevelStates)
        }
        save(updated)
        updated
    }

    fun addWordList(name: String, lang: String, words: List<String>): VocabularyState = synchronized(lock) {
        val cleanName = name.trim().ifEmpty { "Imported list" }
        val cleanWords = words.map(String::trim).filter(String::isNotEmpty).distinct()
        val cur = load()
        val code = normalizeVocabLang(lang)
        val nowMs = System.currentTimeMillis()
        val listId = UUID.randomUUID().toString()
        val entry = ImportedWordList(
            id = listId,
            name = cleanName,
            lang = code,
            enabled = true,
            words = cleanWords,
            updatedAt = nowMs,
        )
        val updated = cur.copy(
            wordLists = cur.wordLists + entry,
            deletedLists = cur.deletedLists - "$code:$cleanName" - listId,
        )
        save(updated)
        updated
    }

    fun setWordListEnabled(id: String, enabled: Boolean): VocabularyState = synchronized(lock) {
        val cur = load()
        val updated = cur.copy(wordLists = cur.wordLists.map { if (it.id == id) it.copy(enabled = enabled) else it })
        save(updated)
        updated
    }

    fun removeWordList(id: String): VocabularyState = synchronized(lock) {
        val cur = load()
        val target = cur.wordLists.firstOrNull { it.id == id }
        val nowMs = System.currentTimeMillis()
        val nextDeleted = if (target != null) {
            val delTs = maxOf(nowMs, target.updatedAt + 1L)
            val m = cur.deletedLists.toMutableMap()
            val nameKey = "${target.lang}:${target.name}"
            m[nameKey] = maxOf(m[nameKey] ?: 0L, delTs)
            if (target.id.isNotBlank()) m[target.id] = maxOf(m[target.id] ?: 0L, delTs)
            m
        } else cur.deletedLists
        val updated = cur.copy(
            wordLists = cur.wordLists.filterNot { it.id == id },
            deletedLists = nextDeleted,
        )
        save(updated)
        updated
    }

    fun addNames(names: Collection<String>, lang: String): VocabularyState = synchronized(lock) {
        val clean = names.map(String::trim).filter(String::isNotEmpty)
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val updated = cur.copy(
            namesByLang = cur.namesByLang + (code to (cur.names(code) + clean).distinct().sorted()),
            nameStates = nextSigned(cur.nameStates, code, clean, positive = true, nowMs = nowMs),
        )
        save(updated)
        updated
    }

    fun removeName(name: String, lang: String): VocabularyState = removeNames(listOf(name), lang)

    fun removeNames(names: Collection<String>, lang: String): VocabularyState = synchronized(lock) {
        val target = names.map(String::trim).filter(String::isNotEmpty).toSet()
        if (target.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val updated = cur.copy(
            namesByLang = cur.namesByLang + (code to cur.names(code).filterNot { it in target }),
            nameStates = nextSigned(cur.nameStates, code, target, positive = false, nowMs = nowMs),
        )
        save(updated)
        updated
    }

    fun clearAllNames(lang: String): VocabularyState = synchronized(lock) {
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nowMs = System.currentTimeMillis()
        val prevNames = cur.names(code)
        val updated = cur.copy(
            namesByLang = cur.namesByLang - code,
            nameStates = nextSigned(cur.nameStates, code, prevNames, positive = false, nowMs = nowMs),
        )
        save(updated)
        updated
    }

    fun setMatchingRules(matchScriptVariants: Boolean, matchWordForms: Boolean): VocabularyState = synchronized(lock) {
        val updated = load().copy(
            matchScriptVariants = matchScriptVariants,
            matchWordForms = matchWordForms,
        )
        save(updated)
        updated
    }

    fun updateReadingDates(record: ReadBookRecord): VocabularyState = synchronized(lock) {
        val cur = load()
        val next = cur.copy(readBooks = cur.readBooks.map {
            if (it.bookId == record.bookId) it.copy(started = record.started, finished = record.finished,
                markedAt = record.markedAt, han = record.han) else it
        })
        save(next)
        next
    }

    fun recordReadBook(
        record: ReadBookRecord,
        acrossWords: List<String>,
    ): VocabularyState = synchronized(lock) {
        val cur = load()
        val code = normalizeVocabLang(record.lang)
        val normalized = record.copy(lang = code)
        val nextBooks = cur.readBooks.filterNot { it.bookId == normalized.bookId } + normalized
        val updated = cur.copy(
            readBooks = nextBooks,
            acrossByLang = cur.acrossByLang + (code to acrossWords.distinct()),
        )
        save(updated)
        updated
    }

    /** A rebuilt edition keeps the read mark and its word snapshot (new chapters add no known words). */
    fun rekeyReadBook(oldId: String, newId: String): VocabularyState = synchronized(lock) {
        val cur = load()
        if (cur.readBooks.none { it.bookId == oldId }) return cur
        val updated = cur.copy(
            readBooks = cur.readBooks.filterNot { it.bookId == newId }.map { if (it.bookId == oldId) it.copy(bookId = newId) else it },
        )
        save(updated)
        updated
    }

    fun removeReadBook(
        bookId: String,
        lang: String,
        acrossWords: List<String>,
    ): VocabularyState = synchronized(lock) {
        val code = normalizeVocabLang(lang)
        val cur = load()
        val nextBooks = cur.readBooks.filterNot { it.bookId == bookId }
        val updated = cur.copy(
            readBooks = nextBooks,
            acrossByLang = cur.acrossByLang + (code to acrossWords.distinct()),
        )
        save(updated)
        updated
    }

    /**
     * Re-applies `(percent, minCount)` across existing non-noWords read books (when [reselectWords]
     * returns a new word list for a book) and recomputes across-books words for every language.
     * Returns the updated [VocabularyState] if anything changed, or null when already up to date.
     */
    fun reapplyReadRule(
        percent: Int,
        minCount: Int,
        reselectWords: ((ReadBookRecord) -> List<String>?)?,
        across: (List<ReadBookRecord>, String, VocabularyState) -> List<String>,
        markTimeFor: (ReadBookRecord, Long) -> Long = { rb, nowMs ->
            maxOf(nowMs, ((rb.markedAt / 1000L) + 1L) * 1000L)
        },
    ): VocabularyState? = synchronized(lock) {
        val cur = load()
        val nowMs = System.currentTimeMillis()
        var changed = false
        val nextBooks = if (reselectWords != null) {
            cur.readBooks.map { rb ->
                if (rb.noWords) {
                    rb
                } else {
                    val selected = reselectWords(rb)
                    if (selected != null && (rb.percent != percent || rb.minCount != minCount || rb.words != selected)) {
                        changed = true
                        rb.copy(
                            percent = percent,
                            minCount = minCount,
                            words = selected,
                            markedAt = markTimeFor(rb, nowMs),
                        )
                    } else {
                        rb
                    }
                }
            }
        } else {
            cur.readBooks
        }
        var updated = cur.copy(readBooks = nextBooks)
        val langs = (nextBooks.map { it.lang } + cur.acrossByLang.keys).distinct()
        val nextAcross = cur.acrossByLang.toMutableMap()
        for (code in langs) {
            val fresh = across(nextBooks.filter { it.lang == code }, code, updated).distinct()
            val prev = cur.across(code)
            if (fresh != prev) {
                changed = true
                if (fresh.isEmpty()) nextAcross.remove(code) else nextAcross[code] = fresh
            }
        }
        if (!changed) return null
        updated = updated.copy(acrossByLang = nextAcross)
        save(updated)
        updated
    }

    fun setTakenBack(word: String, lang: String, takenBack: Boolean): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val foldZh = code == "zh" && cur.matchScriptVariants
        val key = if (foldZh) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (foldZh) foldChineseT2s(candidate) == key else candidate == clean
        }
        val prev = cur.takenBack(code)
        val next = if (takenBack) prev.filterNot(matches) + clean else prev.filterNot(matches)
        val nowMs = System.currentTimeMillis()
        val updated = cur.copy(
            takenBackByLang = cur.takenBackByLang + (code to next),
            takenBackStates = nextSigned(cur.takenBackStates, code, listOf(clean), positive = takenBack, nowMs = nowMs),
        )
        save(updated)
        updated
    }

    /**
     * Drops the read books [superseded] picks (read marks taken away on another device, see
     * [LanSyncTombstones.isReadUnmarked]); [across] recomputes the across-books words of each language
     * that lost one. Returns null when nothing was dropped.
     */
    fun pruneReadBooks(
        superseded: (ReadBookRecord) -> Boolean,
        across: (List<ReadBookRecord>, String, VocabularyState) -> List<String>,
    ): VocabularyState? = synchronized(lock) {
        val cur = load()
        val dropped = cur.readBooks.filter(superseded)
        if (dropped.isEmpty()) return null
        val books = cur.readBooks - dropped.toSet()
        var updated = cur.copy(readBooks = books)
        val nextAcross = updated.acrossByLang.toMutableMap()
        dropped.map { it.lang }.distinct().forEach { code ->
            nextAcross[code] = across(books.filter { it.lang == code }, code, updated).distinct()
        }
        updated = updated.copy(acrossByLang = nextAcross)
        save(updated)
        updated
    }

    /**
     * Read books and taken-back words from another device (desktop `lan::ReadBookSync::merge`): a book
     * not here is added; for one marked on both the later mark wins, keeping the other's reading dates
     * if it has none. Taken-back words are a union. [across] recomputes the across-books words for the
     * merged books of each language. Returns null when nothing changed.
     */
    fun mergeReadBooks(
        incoming: List<ReadBookRecord>,
        takenBackByLang: Map<String, Collection<String>>,
        across: (List<ReadBookRecord>, String, VocabularyState) -> List<String>,
    ): VocabularyState? = synchronized(lock) {
        val cur = load()
        fun toWire(list: List<ReadBookRecord>) = JSONArray(
            list.map {
                LanReadBook(
                    id = it.bookId,
                    korean = it.lang == "ko",
                    title = it.title,
                    read = it.markedAt,
                    percent = it.percent,
                    minCount = it.minCount,
                    words = it.words,
                    noWords = it.noWords,
                    started = it.started,
                    finished = it.finished,
                    han = it.han,
                    lang = it.lang,
                ).json()
            },
        ).toString()
        val res = syncMergeReadBooksJson(toWire(cur.readBooks), toWire(incoming))
        val books = if (res.changed) {
            val arr = JSONArray(res.json)
            List(arr.length()) { i ->
                val o = arr.getJSONObject(i)
                val wArr = o.optJSONArray("words")
                val words = if (wArr != null) List(wArr.length()) { j -> wArr.optString(j) } else emptyList()
                val rawLang = if (o.isNull("lang") || !o.has("lang")) null else o.optString("lang").takeIf { it.isNotBlank() }
                val lang = normalizeVocabLang(rawLang ?: if (o.optBoolean("korean", false)) "ko" else "zh")
                ReadBookRecord(
                    bookId = o.getString("id"),
                    title = o.optString("title", ""),
                    lang = lang,
                    minCount = o.optInt("min_count", 0),
                    percent = o.optInt("percent", 0),
                    words = words,
                    markedAt = o.optLong("read", 0L),
                    started = if (o.isNull("started") || !o.has("started")) null else o.getLong("started"),
                    finished = if (o.isNull("finished") || !o.has("finished")) null else o.getLong("finished"),
                    han = o.optLong("han", 0L),
                    noWords = o.optBoolean("no_words", false),
                )
            }
        } else {
            cur.readBooks
        }
        fun union(a: List<String>, b: Collection<String>) = (a + b).map(String::trim).filter(String::isNotEmpty).distinct()
        val nextTaken = cur.takenBackByLang.toMutableMap()
        var takenChanged = false
        takenBackByLang.forEach { (rawCode, incWords) ->
            if (incWords.isEmpty()) return@forEach
            val code = normalizeVocabLang(rawCode)
            val prev = nextTaken[code].orEmpty()
            val merged = union(prev, incWords)
            if (merged != prev) {
                nextTaken[code] = merged
                takenChanged = true
            }
        }
        if (!res.changed && !takenChanged) return null
        var updated = cur.copy(readBooks = books, takenBackByLang = nextTaken)
        if (res.changed) {
            val nextAcross = updated.acrossByLang.toMutableMap()
            val affectedLangs = (cur.readBooks.map { it.lang } + books.map { it.lang }).distinct()
            affectedLangs.forEach { code ->
                nextAcross[code] = across(books.filter { it.lang == code }, code, updated).distinct()
            }
            updated = updated.copy(acrossByLang = nextAcross)
        }
        save(updated)
        updated
    }

    fun mergeVocabulary(
        hsk2025: Collection<Int>,
        hsk2021: Collection<Int>,
        hsk2: Collection<Int>,
        tocfl: Collection<Int>,
        koreanLevels: Collection<Int>,
        markedZh: Collection<String>,
        unknownZh: Collection<String>,
        namesZh: Collection<String>,
        markedKo: Collection<String>,
        unknownKo: Collection<String>,
        namesKo: Collection<String>,
        langs: Map<String, LanVocabLangSync> = emptyMap(),
        lists: List<ImportedWordList>,
    ): VocabularyState = synchronized(lock) {
        val cur = load()
        val nextKnown = cur.markedKnownByLang.toMutableMap()
        val nextUnknown = cur.markedUnknownByLang.toMutableMap()
        val nextNames = cur.namesByLang.toMutableMap()
        fun mergeBucket(code: String, incMarked: Collection<String>, incUnknown: Collection<String>, incNames: Collection<String>) {
            val mergedUnknown = (nextUnknown[code].orEmpty() + incUnknown).map(String::trim).filter(String::isNotEmpty).distinct()
            val mergedKnown = (nextKnown[code].orEmpty() + incMarked)
                .map(String::trim)
                .filter { it.isNotEmpty() && it !in mergedUnknown }
                .distinct()
            val mergedNames = (nextNames[code].orEmpty() + incNames).map(String::trim).filter(String::isNotEmpty).distinct().sorted()
            if (mergedUnknown.isNotEmpty()) nextUnknown[code] = mergedUnknown else nextUnknown.remove(code)
            if (mergedKnown.isNotEmpty()) nextKnown[code] = mergedKnown else nextKnown.remove(code)
            if (mergedNames.isNotEmpty()) nextNames[code] = mergedNames else nextNames.remove(code)
        }
        mergeBucket("zh", markedZh, unknownZh, namesZh)
        mergeBucket("ko", markedKo, unknownKo, namesKo)
        var jlpt = cur.jlptLevels
        var cefrEn = cur.cefrEnLevels
        var cefrDe = cur.cefrDeLevels
        var cefrFr = cur.cefrFrLevels
        var cefrEs = cur.cefrEsLevels
        var cefrId = cur.cefrIdLevels
        langs.forEach { (rawCode, bucket) ->
            val code = normalizeVocabLang(rawCode)
            if (code == "zh" || code == "ko") return@forEach
            mergeBucket(code, bucket.marked, bucket.unknown, bucket.names)
            when (code) {
                "ja" -> jlpt = jlpt + bucket.levels
                "en" -> cefrEn = cefrEn + bucket.levels
                "de" -> cefrDe = cefrDe + bucket.levels
                "fr" -> cefrFr = cefrFr + bucket.levels
                "es" -> cefrEs = cefrEs + bucket.levels
                "id" -> cefrId = cefrId + bucket.levels
            }
        }
        val existingByName = cur.wordLists.associateBy { it.name to it.lang }.toMutableMap()
        lists.forEach { incoming ->
            val code = normalizeVocabLang(incoming.lang)
            val key = incoming.name to code
            val existing = existingByName[key]
            existingByName[key] = if (existing == null) {
                incoming.copy(lang = code)
            } else {
                existing.copy(words = (existing.words + incoming.words).distinct())
            }
        }
        val updated = cur.copy(
            hsk2025Levels = cur.hsk2025Levels + hsk2025,
            hsk2021Levels = cur.hsk2021Levels + hsk2021,
            hsk2Levels = cur.hsk2Levels + hsk2,
            tocflLevels = cur.tocflLevels + tocfl,
            koreanLevels = cur.koreanLevels + koreanLevels,
            jlptLevels = jlpt,
            cefrEnLevels = cefrEn,
            cefrDeLevels = cefrDe,
            cefrFrLevels = cefrFr,
            cefrEsLevels = cefrEs,
            cefrIdLevels = cefrId,
            markedKnownByLang = nextKnown,
            markedUnknownByLang = nextUnknown,
            namesByLang = nextNames,
            wordLists = existingByName.values.toList(),
        )
        save(updated)
        updated
    }

    /**
     * Full LWW + tombstone vocabulary merge via shared Rust `hanstat_reading_core::lan::VocabularyConfig::merge`.
     * Propagates unchecked curriculum levels, removed manual words, `Unknown -> Known` promotions,
     * deleted word lists, and removed names/taken-back words without resurrection.
     */
    fun mergeLanVocabularyConfig(incoming: LanVocabularyConfig): VocabularyState = synchronized(lock) {
        val cur = load()
        val localWire = toWireConfig(cur)
        val res = syncMergeVocabularyJson(localWire.json().toString(), incoming.json().toString())
        if (!res.changed) return cur
        val mergedWire = JSONObject().put("vocabulary", JSONObject(res.json)).readPortableSettings().vocabulary
            ?: return cur
        val enabledById = cur.wordLists.associate { it.id to it.enabled }
        val enabledByKey = cur.wordLists.associate { (it.lang to it.name) to it.enabled }
        val nextKnown = LinkedHashMap<String, List<String>>()
        val nextUnknown = LinkedHashMap<String, List<String>>()
        val nextNames = LinkedHashMap<String, List<String>>()
        val nextTakenBack = LinkedHashMap<String, List<String>>()
        if (mergedWire.markedZh.isNotEmpty()) nextKnown["zh"] = mergedWire.markedZh
        if (mergedWire.unknownZh.isNotEmpty()) nextUnknown["zh"] = mergedWire.unknownZh
        if (mergedWire.namesZh.isNotEmpty()) nextNames["zh"] = mergedWire.namesZh
        if (mergedWire.takenBackZh.isNotEmpty()) nextTakenBack["zh"] = mergedWire.takenBackZh
        if (mergedWire.markedKo.isNotEmpty()) nextKnown["ko"] = mergedWire.markedKo
        if (mergedWire.unknownKo.isNotEmpty()) nextUnknown["ko"] = mergedWire.unknownKo
        if (mergedWire.namesKo.isNotEmpty()) nextNames["ko"] = mergedWire.namesKo
        if (mergedWire.takenBackKo.isNotEmpty()) nextTakenBack["ko"] = mergedWire.takenBackKo
        var jlpt = emptySet<Int>()
        var cefrEn = emptySet<Int>()
        var cefrDe = emptySet<Int>()
        var cefrFr = emptySet<Int>()
        var cefrEs = emptySet<Int>()
        var cefrId = emptySet<Int>()
        mergedWire.langs.forEach { (rawCode, bucket) ->
            val code = normalizeVocabLang(rawCode)
            if (code == "zh" || code == "ko") return@forEach
            if (bucket.marked.isNotEmpty()) nextKnown[code] = bucket.marked
            if (bucket.unknown.isNotEmpty()) nextUnknown[code] = bucket.unknown
            if (bucket.names.isNotEmpty()) nextNames[code] = bucket.names
            if (bucket.takenBack.isNotEmpty()) nextTakenBack[code] = bucket.takenBack
            when (code) {
                "ja" -> jlpt = bucket.levels.toSet()
                "en" -> cefrEn = bucket.levels.toSet()
                "de" -> cefrDe = bucket.levels.toSet()
                "fr" -> cefrFr = bucket.levels.toSet()
                "es" -> cefrEs = bucket.levels.toSet()
                "id" -> cefrId = bucket.levels.toSet()
            }
        }
        val nextLists = mergedWire.lists.map { l ->
            val code = normalizeVocabLang(l.lang ?: if (l.korean) "ko" else "zh")
            val stableId = l.id.ifBlank { UUID.randomUUID().toString() }
            val enabled = enabledById[stableId] ?: enabledByKey[code to l.name] ?: true
            ImportedWordList(
                id = stableId,
                name = l.name,
                lang = code,
                enabled = enabled,
                words = l.words,
                updatedAt = l.updatedAt,
                wordAdded = l.wordAdded,
                wordRemoved = l.wordRemoved,
            )
        }
        val updated = cur.copy(
            hsk2025Levels = mergedWire.hsk2025.toSet(),
            hsk2021Levels = mergedWire.hsk2021.toSet(),
            hsk2Levels = mergedWire.hsk2.toSet(),
            tocflLevels = mergedWire.tocfl.toSet(),
            koreanLevels = mergedWire.koreanLevels.toSet(),
            jlptLevels = jlpt,
            cefrEnLevels = cefrEn,
            cefrDeLevels = cefrDe,
            cefrFrLevels = cefrFr,
            cefrEsLevels = cefrEs,
            cefrIdLevels = cefrId,
            markedKnownByLang = nextKnown,
            markedUnknownByLang = nextUnknown,
            namesByLang = nextNames,
            takenBackByLang = nextTakenBack,
            wordLists = nextLists,
            levelStates = mergedWire.levelStates,
            wordStates = mergedWire.wordStates,
            nameStates = mergedWire.nameStates,
            takenBackStates = mergedWire.takenBackStates,
            deletedLists = mergedWire.deletedLists,
        )
        save(updated)
        updated
    }

    internal fun toWireConfig(
        v: VocabularyState,
        lookups: List<LanLookup> = emptyList(),
        lookupRemoved: Map<String, Long> = emptyMap(),
    ): LanVocabularyConfig {
        val extraLangs = buildMap {
            fun putLang(code: String, levels: Set<Int>) {
                val bucket = LanVocabLangSync(
                    levels = levels.sorted(),
                    marked = v.markedKnown(code),
                    unknown = v.markedUnknown(code),
                    names = v.names(code),
                    takenBack = v.takenBack(code),
                )
                if (!bucket.isEmpty) put(code, bucket)
            }
            putLang("ja", v.jlptLevels)
            putLang("en", v.cefrEnLevels)
            putLang("de", v.cefrDeLevels)
            putLang("fr", v.cefrFrLevels)
            putLang("es", v.cefrEsLevels)
            putLang("id", v.cefrIdLevels)
        }
        return LanVocabularyConfig(
            hsk2025 = v.hsk2025Levels.sorted(),
            hsk2021 = v.hsk2021Levels.sorted(),
            hsk2 = v.hsk2Levels.sorted(),
            tocfl = v.tocflLevels.sorted(),
            koreanLevels = v.koreanLevels.sorted(),
            markedZh = v.markedKnown("zh"),
            unknownZh = v.markedUnknown("zh"),
            namesZh = v.names("zh"),
            markedKo = v.markedKnown("ko"),
            unknownKo = v.markedUnknown("ko"),
            namesKo = v.names("ko"),
            langs = extraLangs,
            lists = v.wordLists.take(MaxLanVocabLists).map {
                LanVocabularyListSync(
                    name = it.name,
                    korean = it.lang == "ko",
                    words = it.words,
                    lang = it.lang,
                    id = it.id,
                    updatedAt = it.updatedAt,
                    wordAdded = it.wordAdded,
                    wordRemoved = it.wordRemoved,
                )
            },
            readBooks = v.readBooks.take(MaxLanReadBooks).map {
                LanReadBook(
                    id = it.bookId,
                    korean = it.lang == "ko",
                    title = it.title,
                    read = it.markedAt / 1000,
                    percent = it.percent,
                    minCount = it.minCount,
                    words = it.words,
                    noWords = it.noWords || it.words.isEmpty(),
                    started = it.started,
                    finished = it.finished,
                    han = it.han,
                    lang = it.lang,
                )
            },
            takenBackZh = v.takenBack("zh"),
            takenBackKo = v.takenBack("ko"),
            lookups = lookups,
            levelStates = v.levelStates,
            wordStates = v.wordStates,
            nameStates = v.nameStates,
            takenBackStates = v.takenBackStates,
            deletedLists = v.deletedLists,
            lookupRemoved = lookupRemoved,
        )
    }

    private fun serializeState(state: VocabularyState): JSONObject = JSONObject().apply {
        put("version", 2)
        put("hsk2025", JSONArray(state.hsk2025Levels.sorted()))
        put("hsk2021", JSONArray(state.hsk2021Levels.sorted()))
        put("hsk2", JSONArray(state.hsk2Levels.sorted()))
        put("tocfl", JSONArray(state.tocflLevels.sorted()))
        put("koreanLevels", JSONArray(state.koreanLevels.sorted()))
        put("jlptLevels", JSONArray(state.jlptLevels.sorted()))
        put("cefrEnLevels", JSONArray(state.cefrEnLevels.sorted()))
        put("cefrDeLevels", JSONArray(state.cefrDeLevels.sorted()))
        put("cefrFrLevels", JSONArray(state.cefrFrLevels.sorted()))
        put("cefrEsLevels", JSONArray(state.cefrEsLevels.sorted()))
        put("cefrIdLevels", JSONArray(state.cefrIdLevels.sorted()))
        // Keep legacy Zh/Ko top-level keys written alongside per-lang maps.
        put("markedKnownZh", JSONArray(state.markedKnown("zh")))
        put("markedUnknownZh", JSONArray(state.markedUnknown("zh")))
        put("namesZh", JSONArray(state.names("zh")))
        put("markedKnownKo", JSONArray(state.markedKnown("ko")))
        put("markedUnknownKo", JSONArray(state.markedUnknown("ko")))
        put("namesKo", JSONArray(state.names("ko")))
        put("acrossZh", JSONArray(state.across("zh")))
        put("acrossKo", JSONArray(state.across("ko")))
        put("takenBackZh", JSONArray(state.takenBack("zh")))
        put("takenBackKo", JSONArray(state.takenBack("ko")))
        put("langs", JSONObject().apply {
            ALL_VOCAB_LANGS.forEach { code ->
                val mk = state.markedKnown(code)
                val mu = state.markedUnknown(code)
                val nm = state.names(code)
                val ac = state.across(code)
                val tb = state.takenBack(code)
                if (mk.isNotEmpty() || mu.isNotEmpty() || nm.isNotEmpty() || ac.isNotEmpty() || tb.isNotEmpty()) {
                    put(code, JSONObject().apply {
                        put("markedKnown", JSONArray(mk))
                        put("markedUnknown", JSONArray(mu))
                        put("names", JSONArray(nm))
                        put("across", JSONArray(ac))
                        put("takenBack", JSONArray(tb))
                    })
                }
            }
        })
        put("matchScriptVariants", state.matchScriptVariants)
        put("matchWordForms", state.matchWordForms)
        put("readBooks", JSONArray().apply {
            state.readBooks.forEach { book ->
                put(JSONObject().apply {
                    put("bookId", book.bookId)
                    put("title", book.title)
                    put("lang", book.lang)
                    put("korean", book.lang == "ko")
                    put("minCount", book.minCount)
                    put("percent", book.percent)
                    put("words", JSONArray(book.words))
                    put("markedAt", book.markedAt)
                    book.started?.let { put("started", it) }
                    book.finished?.let { put("finished", it) }
                    if (book.han > 0) put("han", book.han)
                    if (book.noWords) put("noWords", true)
                })
            }
        })
        put("wordLists", JSONArray().apply {
            state.wordLists.forEach { list ->
                put(JSONObject().apply {
                    put("id", list.id)
                    put("name", list.name)
                    put("lang", list.lang)
                    put("korean", list.lang == "ko")
                    put("enabled", list.enabled)
                    put("words", JSONArray(list.words))
                    if (list.updatedAt > 0L) put("updatedAt", list.updatedAt)
                    if (list.wordAdded.isNotEmpty()) {
                        put("wordAdded", JSONObject().apply { list.wordAdded.forEach { (w, t) -> if (t > 0L) put(w, t) } })
                    }
                    if (list.wordRemoved.isNotEmpty()) {
                        put("wordRemoved", JSONObject().apply { list.wordRemoved.forEach { (w, t) -> if (t > 0L) put(w, t) } })
                    }
                })
            }
        })
        if (state.levelStates.isNotEmpty()) {
            put("levelStates", JSONObject().apply { state.levelStates.forEach { (k, t) -> if (t != 0L) put(k, t) } })
        }
        if (state.wordStates.isNotEmpty()) {
            put("wordStates", JSONObject().apply {
                state.wordStates.forEach { (langTag, map) ->
                    if (map.isNotEmpty()) {
                        put(langTag, JSONObject().apply { map.forEach { (w, m) -> put(w, m.json()) } })
                    }
                }
            })
        }
        if (state.nameStates.isNotEmpty()) {
            put("nameStates", JSONObject().apply {
                state.nameStates.forEach { (langTag, map) ->
                    if (map.isNotEmpty()) {
                        put(langTag, JSONObject().apply { map.forEach { (w, t) -> if (t != 0L) put(w, t) } })
                    }
                }
            })
        }
        if (state.takenBackStates.isNotEmpty()) {
            put("takenBackStates", JSONObject().apply {
                state.takenBackStates.forEach { (langTag, map) ->
                    if (map.isNotEmpty()) {
                        put(langTag, JSONObject().apply { map.forEach { (w, t) -> if (t != 0L) put(w, t) } })
                    }
                }
            })
        }
        if (state.deletedLists.isNotEmpty()) {
            put("deletedLists", JSONObject().apply { state.deletedLists.forEach { (k, t) -> if (t > 0L) put(k, t) } })
        }
    }

    private fun parseState(json: JSONObject): VocabularyState {
        fun intSet(key: String): Set<Int> {
            val arr = json.optJSONArray(key) ?: return emptySet()
            return buildSet(arr.length()) {
                for (i in 0 until arr.length()) add(arr.optInt(i))
            }
        }

        fun stringListFrom(obj: JSONObject, key: String): List<String> {
            val arr = obj.optJSONArray(key) ?: return emptyList()
            return buildList(arr.length()) {
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i).trim()
                    if (v.isNotEmpty()) add(v)
                }
            }
        }

        val listsArr = json.optJSONArray("wordLists")
        val wordLists = if (listsArr != null) {
            buildList(listsArr.length()) {
                for (i in 0 until listsArr.length()) {
                    val obj = listsArr.optJSONObject(i) ?: continue
                    val words = stringListFrom(obj, "words")
                    val rawLang = obj.optString("lang").takeIf { it.isNotBlank() }
                    val lang = normalizeVocabLang(rawLang ?: if (obj.optBoolean("korean", false)) "ko" else "zh")
                    val wordAdded = LinkedHashMap<String, Long>()
                    obj.optJSONObject("wordAdded")?.let { m ->
                        m.keys().forEach { k -> val t = m.optLong(k, 0L); if (t > 0L) wordAdded[k] = t }
                    }
                    val wordRemoved = LinkedHashMap<String, Long>()
                    obj.optJSONObject("wordRemoved")?.let { m ->
                        m.keys().forEach { k -> val t = m.optLong(k, 0L); if (t > 0L) wordRemoved[k] = t }
                    }
                    add(
                        ImportedWordList(
                            id = obj.optString("id").ifBlank { UUID.randomUUID().toString() },
                            name = obj.optString("name").ifBlank { "Imported list" },
                            lang = lang,
                            enabled = obj.optBoolean("enabled", true),
                            words = words,
                            updatedAt = obj.optLong("updatedAt", 0L).coerceAtLeast(0L),
                            wordAdded = wordAdded,
                            wordRemoved = wordRemoved,
                        ),
                    )
                }
            }
        } else {
            emptyList()
        }

        val readBooksArr = json.optJSONArray("readBooks")
        val readBooks = if (readBooksArr != null) {
            buildList(readBooksArr.length()) {
                for (i in 0 until readBooksArr.length()) {
                    val obj = readBooksArr.optJSONObject(i) ?: continue
                    val bookId = obj.optString("bookId").trim()
                    if (bookId.isEmpty()) continue
                    val words = stringListFrom(obj, "words")
                    val rawLang = obj.optString("lang").takeIf { it.isNotBlank() }
                    val lang = normalizeVocabLang(rawLang ?: if (obj.optBoolean("korean", false)) "ko" else "zh")
                    add(
                        ReadBookRecord(
                            bookId = bookId,
                            title = obj.optString("title").ifBlank { "Untitled" },
                            lang = lang,
                            minCount = obj.optInt("minCount", 10).coerceIn(1, 50),
                            percent = obj.optInt("percent", 90).coerceIn(10, 100),
                            words = words,
                            markedAt = obj.optLong("markedAt", 0L),
                            started = if (obj.has("started")) obj.optLong("started") else null,
                            finished = if (obj.has("finished")) obj.optLong("finished") else null,
                            han = obj.optLong("han", 0L),
                            noWords = obj.optBoolean("noWords", false),
                        ),
                    )
                }
            }
        } else {
            emptyList()
        }

        val markedKnownByLang = LinkedHashMap<String, List<String>>()
        val markedUnknownByLang = LinkedHashMap<String, List<String>>()
        val namesByLang = LinkedHashMap<String, List<String>>()
        val acrossByLang = LinkedHashMap<String, List<String>>()
        val takenBackByLang = LinkedHashMap<String, List<String>>()

        // Load legacy Zh/Ko keys first so v1 files migrate seamlessly.
        stringListFrom(json, "markedKnownZh").takeIf { it.isNotEmpty() }?.let { markedKnownByLang["zh"] = it }
        stringListFrom(json, "markedUnknownZh").takeIf { it.isNotEmpty() }?.let { markedUnknownByLang["zh"] = it }
        stringListFrom(json, "namesZh").takeIf { it.isNotEmpty() }?.let { namesByLang["zh"] = it }
        stringListFrom(json, "acrossZh").takeIf { it.isNotEmpty() }?.let { acrossByLang["zh"] = it }
        stringListFrom(json, "takenBackZh").takeIf { it.isNotEmpty() }?.let { takenBackByLang["zh"] = it }
        stringListFrom(json, "markedKnownKo").takeIf { it.isNotEmpty() }?.let { markedKnownByLang["ko"] = it }
        stringListFrom(json, "markedUnknownKo").takeIf { it.isNotEmpty() }?.let { markedUnknownByLang["ko"] = it }
        stringListFrom(json, "namesKo").takeIf { it.isNotEmpty() }?.let { namesByLang["ko"] = it }
        stringListFrom(json, "acrossKo").takeIf { it.isNotEmpty() }?.let { acrossByLang["ko"] = it }
        stringListFrom(json, "takenBackKo").takeIf { it.isNotEmpty() }?.let { takenBackByLang["ko"] = it }

        json.optJSONObject("langs")?.let { langsObj ->
            langsObj.keys().forEach { rawCode ->
                val obj = langsObj.optJSONObject(rawCode) ?: return@forEach
                val code = normalizeVocabLang(rawCode)
                stringListFrom(obj, "markedKnown").takeIf { it.isNotEmpty() }?.let { markedKnownByLang[code] = it }
                stringListFrom(obj, "markedUnknown").takeIf { it.isNotEmpty() }?.let { markedUnknownByLang[code] = it }
                stringListFrom(obj, "names").takeIf { it.isNotEmpty() }?.let { namesByLang[code] = it }
                stringListFrom(obj, "across").takeIf { it.isNotEmpty() }?.let { acrossByLang[code] = it }
                stringListFrom(obj, "takenBack").takeIf { it.isNotEmpty() }?.let { takenBackByLang[code] = it }
            }
        }

        val levelStates = LinkedHashMap<String, Long>()
        json.optJSONObject("levelStates")?.let { m ->
            m.keys().forEach { k -> val t = m.optLong(k, 0L); if (t != 0L) levelStates[k] = t }
        }
        val wordStates = LinkedHashMap<String, Map<String, LanVocabWordMark>>()
        json.optJSONObject("wordStates")?.let { outer ->
            outer.keys().forEach { langTag ->
                val innerObj = outer.optJSONObject(langTag) ?: return@forEach
                val inner = LinkedHashMap<String, LanVocabWordMark>()
                innerObj.keys().forEach { w ->
                    val mo = innerObj.optJSONObject(w) ?: return@forEach
                    val st = mo.optString("status", "")
                    val at = mo.optLong("at", 0L)
                    if (st.isNotEmpty() && at > 0L) inner[w] = LanVocabWordMark(st, at)
                }
                if (inner.isNotEmpty()) wordStates[langTag] = inner
            }
        }
        val nameStates = LinkedHashMap<String, Map<String, Long>>()
        json.optJSONObject("nameStates")?.let { outer ->
            outer.keys().forEach { langTag ->
                val innerObj = outer.optJSONObject(langTag) ?: return@forEach
                val inner = LinkedHashMap<String, Long>()
                innerObj.keys().forEach { w -> val t = innerObj.optLong(w, 0L); if (t != 0L) inner[w] = t }
                if (inner.isNotEmpty()) nameStates[langTag] = inner
            }
        }
        val takenBackStates = LinkedHashMap<String, Map<String, Long>>()
        json.optJSONObject("takenBackStates")?.let { outer ->
            outer.keys().forEach { langTag ->
                val innerObj = outer.optJSONObject(langTag) ?: return@forEach
                val inner = LinkedHashMap<String, Long>()
                innerObj.keys().forEach { w -> val t = innerObj.optLong(w, 0L); if (t != 0L) inner[w] = t }
                if (inner.isNotEmpty()) takenBackStates[langTag] = inner
            }
        }
        val deletedLists = LinkedHashMap<String, Long>()
        json.optJSONObject("deletedLists")?.let { m ->
            m.keys().forEach { k -> val t = m.optLong(k, 0L); if (t > 0L) deletedLists[k] = t }
        }

        return VocabularyState(
            hsk2025Levels = intSet("hsk2025"),
            hsk2021Levels = intSet("hsk2021"),
            hsk2Levels = intSet("hsk2"),
            tocflLevels = intSet("tocfl"),
            koreanLevels = intSet("koreanLevels"),
            jlptLevels = intSet("jlptLevels"),
            cefrEnLevels = intSet("cefrEnLevels"),
            cefrDeLevels = intSet("cefrDeLevels"),
            cefrFrLevels = intSet("cefrFrLevels"),
            cefrEsLevels = intSet("cefrEsLevels"),
            cefrIdLevels = intSet("cefrIdLevels"),
            markedKnownByLang = markedKnownByLang,
            markedUnknownByLang = markedUnknownByLang,
            namesByLang = namesByLang,
            wordLists = wordLists,
            readBooks = readBooks,
            acrossByLang = acrossByLang,
            takenBackByLang = takenBackByLang,
            matchScriptVariants = json.optBoolean("matchScriptVariants", true),
            matchWordForms = json.optBoolean("matchWordForms", json.optBoolean("matchKoreanForms", true)),
            levelStates = levelStates,
            wordStates = wordStates,
            nameStates = nameStates,
            takenBackStates = takenBackStates,
            deletedLists = deletedLists,
        )
    }
}
