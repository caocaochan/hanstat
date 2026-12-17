package io.github.caocaochan.hanstat

import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.LangVocabInput
import io.github.caocaochan.hanstat.readerbridge.VocabSnapshotInput
import io.github.caocaochan.hanstat.readerbridge.foldChineseT2s
import io.github.caocaochan.hanstat.readerbridge.syncMergeReadBooksJson
import java.io.File
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

private val ALL_VOCAB_LANGS = listOf("zh", "ko", "ja", "en", "de", "fr", "es")

internal fun normalizeVocabLang(code: String?): String = when (code?.lowercase()?.substringBefore('-')?.substringBefore('_')) {
    "ko", "kor" -> "ko"
    "ja", "jpn" -> "ja"
    "en", "eng" -> "en"
    "de", "deu", "ger" -> "de"
    "fr", "fra", "fre" -> "fr"
    "es", "spa" -> "es"
    else -> "zh"
}

internal data class ImportedWordList(
    val id: String,
    val name: String,
    val lang: String,
    val enabled: Boolean,
    val words: List<String>,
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
    val markedKnownByLang: Map<String, List<String>> = emptyMap(),
    val markedUnknownByLang: Map<String, List<String>> = emptyMap(),
    val namesByLang: Map<String, List<String>> = emptyMap(),
    val wordLists: List<ImportedWordList> = emptyList(),
    val readBooks: List<ReadBookRecord> = emptyList(),
    val acrossByLang: Map<String, List<String>> = emptyMap(),
    val takenBackByLang: Map<String, List<String>> = emptyMap(),
    val matchScriptVariants: Boolean = true,
    val matchKoreanForms: Boolean = true,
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
    }

    fun levelsForLang(lang: String): Set<Int> = when (normalizeVocabLang(lang)) {
        "ko" -> koreanLevels
        "ja" -> jlptLevels
        "en" -> cefrEnLevels
        "de" -> cefrDeLevels
        "fr" -> cefrFrLevels
        "es" -> cefrEsLevels
        else -> emptySet()
    }

    fun learnedWords(lang: String): List<String> {
        val code = normalizeVocabLang(lang)
        return buildList {
            readBooks.filter { it.lang == code }.forEach { addAll(it.words) }
            addAll(across(code))
        }
    }

    fun toSnapshotInput(anki: AnkiCardSnapshot, skipHapax: Boolean = false): VocabSnapshotInput = VocabSnapshotInput(
        hsk2025Levels = hsk2025Levels.sorted().map(Int::toByte).toByteArray(),
        hsk2021Levels = hsk2021Levels.sorted().map(Int::toByte).toByteArray(),
        hsk2Levels = hsk2Levels.sorted().map(Int::toByte).toByteArray(),
        tocflLevels = tocflLevels.sorted().map(Int::toByte).toByteArray(),
        perLang = ALL_VOCAB_LANGS.map { code ->
            LangVocabInput(
                lang = code,
                curriculumLevels = levelsForLang(code).sorted().map(Int::toByte).toByteArray(),
                markedKnown = markedKnown(code),
                markedUnknown = markedUnknown(code),
                listWords = wordLists.filter { it.lang == code && it.enabled }.flatMap { it.words },
                names = names(code),
                learnedReading = learnedWords(code),
                takenBack = takenBack(code),
            )
        },
        matchScriptVariants = matchScriptVariants,
        matchKoreanForms = matchKoreanForms,
        ankiNew = anki.newWords,
        ankiLearning = anki.learningWords,
        ankiYoung = anki.youngWords,
        ankiMature = anki.matureWords,
        skipHapax = skipHapax,
    )
}

internal class VocabularyStore(context: Context) {
    private val dir = File(context.filesDir, "vocabulary")
    private val file = File(dir, "state.json")
    private val lock = Any()

    fun load(): VocabularyState = synchronized(lock) {
        if (!file.isFile) return VocabularyState()
        val raw = runCatching { file.readText(Charsets.UTF_8) }.getOrNull() ?: return VocabularyState()
        return runCatching { parseState(JSONObject(raw)) }.getOrDefault(VocabularyState())
    }

    fun save(state: VocabularyState) = synchronized(lock) {
        dir.mkdirs()
        val tmp = File(dir, "state.json.tmp")
        tmp.writeText(serializeState(state).toString(), Charsets.UTF_8)
        if (!tmp.renameTo(file)) {
            file.writeText(serializeState(state).toString(), Charsets.UTF_8)
            tmp.delete()
        }
    }

    fun setWordKnown(word: String, lang: String, known: Boolean): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val foldZh = code == "zh" && cur.matchScriptVariants
        val key = if (foldZh) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (foldZh) foldChineseT2s(candidate) == key else candidate == clean
        }
        val prevKnown = cur.markedKnown(code)
        val prevUnknown = cur.markedUnknown(code)
        val nextKnown = if (known) prevKnown.filterNot(matches) + clean else prevKnown.filterNot(matches)
        val nextUnknown = if (known) prevUnknown.filterNot(matches) else prevUnknown.filterNot(matches) + clean
        val updated = cur.copy(
            markedKnownByLang = cur.markedKnownByLang + (code to nextKnown),
            markedUnknownByLang = cur.markedUnknownByLang + (code to nextUnknown),
        )
        save(updated)
        updated
    }

    fun restoreMarkedUnknown(word: String, lang: String): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val foldZh = code == "zh" && cur.matchScriptVariants
        val key = if (foldZh) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (foldZh) foldChineseT2s(candidate) == key else candidate == clean
        }
        val updated = cur.copy(
            markedUnknownByLang = cur.markedUnknownByLang + (code to cur.markedUnknown(code).filterNot(matches)),
        )
        save(updated)
        updated
    }

    fun clearManualMarks(lang: String): VocabularyState = synchronized(lock) {
        val code = normalizeVocabLang(lang)
        val cur = load()
        val updated = cur.copy(
            markedKnownByLang = cur.markedKnownByLang - code,
            markedUnknownByLang = cur.markedUnknownByLang - code,
        )
        save(updated)
        updated
    }

    fun toggleLevel(kind: CurriculumKind, level: Int, enabled: Boolean): VocabularyState = synchronized(lock) {
        val cur = load()
        fun Set<Int>.applyToggle() = if (enabled) this + level else this - level
        val updated = when (kind) {
            CurriculumKind.HSK2025 -> cur.copy(hsk2025Levels = cur.hsk2025Levels.applyToggle())
            CurriculumKind.HSK2021 -> cur.copy(hsk2021Levels = cur.hsk2021Levels.applyToggle())
            CurriculumKind.HSK2 -> cur.copy(hsk2Levels = cur.hsk2Levels.applyToggle())
            CurriculumKind.TOCFL -> cur.copy(tocflLevels = cur.tocflLevels.applyToggle())
            CurriculumKind.KOREAN -> cur.copy(koreanLevels = cur.koreanLevels.applyToggle())
            CurriculumKind.JLPT -> cur.copy(jlptLevels = cur.jlptLevels.applyToggle())
            CurriculumKind.CEFR_EN -> cur.copy(cefrEnLevels = cur.cefrEnLevels.applyToggle())
            CurriculumKind.CEFR_DE -> cur.copy(cefrDeLevels = cur.cefrDeLevels.applyToggle())
            CurriculumKind.CEFR_FR -> cur.copy(cefrFrLevels = cur.cefrFrLevels.applyToggle())
            CurriculumKind.CEFR_ES -> cur.copy(cefrEsLevels = cur.cefrEsLevels.applyToggle())
        }
        save(updated)
        updated
    }

    fun setLevels(kind: CurriculumKind, levels: Set<Int>): VocabularyState = synchronized(lock) {
        val cur = load()
        val updated = when (kind) {
            CurriculumKind.HSK2025 -> cur.copy(hsk2025Levels = levels)
            CurriculumKind.HSK2021 -> cur.copy(hsk2021Levels = levels)
            CurriculumKind.HSK2 -> cur.copy(hsk2Levels = levels)
            CurriculumKind.TOCFL -> cur.copy(tocflLevels = levels)
            CurriculumKind.KOREAN -> cur.copy(koreanLevels = levels)
            CurriculumKind.JLPT -> cur.copy(jlptLevels = levels)
            CurriculumKind.CEFR_EN -> cur.copy(cefrEnLevels = levels)
            CurriculumKind.CEFR_DE -> cur.copy(cefrDeLevels = levels)
            CurriculumKind.CEFR_FR -> cur.copy(cefrFrLevels = levels)
            CurriculumKind.CEFR_ES -> cur.copy(cefrEsLevels = levels)
        }
        save(updated)
        updated
    }

    fun addWordList(name: String, lang: String, words: List<String>): VocabularyState = synchronized(lock) {
        val cleanName = name.trim().ifEmpty { "Imported list" }
        val cleanWords = words.map(String::trim).filter(String::isNotEmpty).distinct()
        val cur = load()
        val entry = ImportedWordList(
            id = UUID.randomUUID().toString(),
            name = cleanName,
            lang = normalizeVocabLang(lang),
            enabled = true,
            words = cleanWords,
        )
        val updated = cur.copy(wordLists = cur.wordLists + entry)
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
        val updated = cur.copy(wordLists = cur.wordLists.filterNot { it.id == id })
        save(updated)
        updated
    }

    fun addNames(names: Collection<String>, lang: String): VocabularyState = synchronized(lock) {
        val clean = names.map(String::trim).filter(String::isNotEmpty)
        if (clean.isEmpty()) return load()
        val code = normalizeVocabLang(lang)
        val cur = load()
        val updated = cur.copy(namesByLang = cur.namesByLang + (code to (cur.names(code) + clean).distinct().sorted()))
        save(updated)
        updated
    }

    fun removeName(name: String, lang: String): VocabularyState = synchronized(lock) {
        val code = normalizeVocabLang(lang)
        val cur = load()
        val updated = cur.copy(namesByLang = cur.namesByLang + (code to cur.names(code).filterNot { it == name }))
        save(updated)
        updated
    }

    fun clearAllNames(lang: String): VocabularyState = synchronized(lock) {
        val code = normalizeVocabLang(lang)
        val cur = load()
        val updated = cur.copy(namesByLang = cur.namesByLang - code)
        save(updated)
        updated
    }

    fun setMatchingRules(matchScriptVariants: Boolean, matchKoreanForms: Boolean): VocabularyState = synchronized(lock) {
        val updated = load().copy(
            matchScriptVariants = matchScriptVariants,
            matchKoreanForms = matchKoreanForms,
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
        val updated = cur.copy(takenBackByLang = cur.takenBackByLang + (code to next))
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
            markedKnownByLang = nextKnown,
            markedUnknownByLang = nextUnknown,
            namesByLang = nextNames,
            wordLists = existingByName.values.toList(),
        )
        save(updated)
        updated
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
        put("matchKoreanForms", state.matchKoreanForms)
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
                })
            }
        })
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
                    add(
                        ImportedWordList(
                            id = obj.optString("id").ifBlank { UUID.randomUUID().toString() },
                            name = obj.optString("name").ifBlank { "Imported list" },
                            lang = lang,
                            enabled = obj.optBoolean("enabled", true),
                            words = words,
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
            markedKnownByLang = markedKnownByLang,
            markedUnknownByLang = markedUnknownByLang,
            namesByLang = namesByLang,
            wordLists = wordLists,
            readBooks = readBooks,
            acrossByLang = acrossByLang,
            takenBackByLang = takenBackByLang,
            matchScriptVariants = json.optBoolean("matchScriptVariants", true),
            matchKoreanForms = json.optBoolean("matchKoreanForms", true),
        )
    }
}
