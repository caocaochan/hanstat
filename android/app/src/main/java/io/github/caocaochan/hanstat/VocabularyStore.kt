package io.github.caocaochan.hanstat

import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.VocabSnapshotInput
import io.github.caocaochan.hanstat.readerbridge.foldChineseT2s
import io.github.caocaochan.hanstat.readerbridge.syncMergeReadBooksJson
import java.io.File
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

internal data class ImportedWordList(
    val id: String,
    val name: String,
    val korean: Boolean,
    val enabled: Boolean,
    val words: List<String>,
)

internal data class ReadBookRecord(
    val bookId: String,
    val title: String,
    val korean: Boolean,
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
    val markedKnownZh: List<String> = emptyList(),
    val markedUnknownZh: List<String> = emptyList(),
    val namesZh: List<String> = emptyList(),
    val markedKnownKo: List<String> = emptyList(),
    val markedUnknownKo: List<String> = emptyList(),
    val namesKo: List<String> = emptyList(),
    val wordLists: List<ImportedWordList> = emptyList(),
    val readBooks: List<ReadBookRecord> = emptyList(),
    val acrossZh: List<String> = emptyList(),
    val acrossKo: List<String> = emptyList(),
    val takenBackZh: List<String> = emptyList(),
    val takenBackKo: List<String> = emptyList(),
    val matchScriptVariants: Boolean = true,
    val matchKoreanForms: Boolean = true,
) {
    fun levelsFor(kind: CurriculumKind): Set<Int> = when (kind) {
        CurriculumKind.HSK2025 -> hsk2025Levels
        CurriculumKind.HSK2021 -> hsk2021Levels
        CurriculumKind.HSK2 -> hsk2Levels
        CurriculumKind.TOCFL -> tocflLevels
        CurriculumKind.KOREAN -> koreanLevels
        CurriculumKind.JLPT -> jlptLevels
    }

    fun learnedWords(korean: Boolean): List<String> = buildList {
        readBooks.filter { it.korean == korean }.forEach { addAll(it.words) }
        addAll(if (korean) acrossKo else acrossZh)
    }

    fun toSnapshotInput(anki: AnkiCardSnapshot, skipHapax: Boolean = false): VocabSnapshotInput = VocabSnapshotInput(
        hsk2025Levels = hsk2025Levels.sorted().map(Int::toByte).toByteArray(),
        hsk2021Levels = hsk2021Levels.sorted().map(Int::toByte).toByteArray(),
        hsk2Levels = hsk2Levels.sorted().map(Int::toByte).toByteArray(),
        tocflLevels = tocflLevels.sorted().map(Int::toByte).toByteArray(),
        koreanLevels = koreanLevels.sorted().map(Int::toByte).toByteArray(),
        markedKnownZh = markedKnownZh,
        markedUnknownZh = markedUnknownZh,
        listWordsZh = wordLists.filter { !it.korean && it.enabled }.flatMap { it.words },
        namesZh = namesZh,
        markedKnownKo = markedKnownKo,
        markedUnknownKo = markedUnknownKo,
        listWordsKo = wordLists.filter { it.korean && it.enabled }.flatMap { it.words },
        namesKo = namesKo,
        learnedReadingZh = learnedWords(korean = false),
        learnedReadingKo = learnedWords(korean = true),
        takenBackZh = takenBackZh,
        takenBackKo = takenBackKo,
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

    fun setWordKnown(word: String, korean: Boolean, known: Boolean): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val cur = load()
        val key = if (!korean && cur.matchScriptVariants) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (!korean && cur.matchScriptVariants) foldChineseT2s(candidate) == key else candidate == clean
        }
        val updated = if (korean) {
            if (known) {
                cur.copy(
                    markedKnownKo = (cur.markedKnownKo.filterNot(matches) + clean),
                    markedUnknownKo = cur.markedUnknownKo.filterNot(matches),
                )
            } else {
                cur.copy(
                    markedKnownKo = cur.markedKnownKo.filterNot(matches),
                    markedUnknownKo = (cur.markedUnknownKo.filterNot(matches) + clean),
                )
            }
        } else {
            if (known) {
                cur.copy(
                    markedKnownZh = (cur.markedKnownZh.filterNot(matches) + clean),
                    markedUnknownZh = cur.markedUnknownZh.filterNot(matches),
                )
            } else {
                cur.copy(
                    markedKnownZh = cur.markedKnownZh.filterNot(matches),
                    markedUnknownZh = (cur.markedUnknownZh.filterNot(matches) + clean),
                )
            }
        }
        save(updated)
        updated
    }

    fun restoreMarkedUnknown(word: String, korean: Boolean): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val cur = load()
        val key = if (!korean && cur.matchScriptVariants) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (!korean && cur.matchScriptVariants) foldChineseT2s(candidate) == key else candidate == clean
        }
        val updated = if (korean) {
            cur.copy(markedUnknownKo = cur.markedUnknownKo.filterNot(matches))
        } else {
            cur.copy(markedUnknownZh = cur.markedUnknownZh.filterNot(matches))
        }
        save(updated)
        updated
    }

    fun clearManualMarks(korean: Boolean): VocabularyState = synchronized(lock) {
        val cur = load()
        val updated = if (korean) {
            cur.copy(markedKnownKo = emptyList(), markedUnknownKo = emptyList())
        } else {
            cur.copy(markedKnownZh = emptyList(), markedUnknownZh = emptyList())
        }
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
        }
        save(updated)
        updated
    }

    fun addWordList(name: String, korean: Boolean, words: List<String>): VocabularyState = synchronized(lock) {
        val cleanName = name.trim().ifEmpty { "Imported list" }
        val cleanWords = words.map(String::trim).filter(String::isNotEmpty).distinct()
        val cur = load()
        val entry = ImportedWordList(
            id = UUID.randomUUID().toString(),
            name = cleanName,
            korean = korean,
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

    fun addNames(names: Collection<String>, korean: Boolean): VocabularyState = synchronized(lock) {
        val clean = names.map(String::trim).filter(String::isNotEmpty)
        if (clean.isEmpty()) return load()
        val cur = load()
        val updated = if (korean) {
            cur.copy(namesKo = (cur.namesKo + clean).distinct().sorted())
        } else {
            cur.copy(namesZh = (cur.namesZh + clean).distinct().sorted())
        }
        save(updated)
        updated
    }

    fun removeName(name: String, korean: Boolean): VocabularyState = synchronized(lock) {
        val cur = load()
        val updated = if (korean) {
            cur.copy(namesKo = cur.namesKo.filterNot { it == name })
        } else {
            cur.copy(namesZh = cur.namesZh.filterNot { it == name })
        }
        save(updated)
        updated
    }

    fun clearAllNames(korean: Boolean): VocabularyState = synchronized(lock) {
        val cur = load()
        val updated = if (korean) {
            cur.copy(namesKo = emptyList())
        } else {
            cur.copy(namesZh = emptyList())
        }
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
        val nextBooks = cur.readBooks.filterNot { it.bookId == record.bookId } + record
        val updated = if (record.korean) {
            cur.copy(readBooks = nextBooks, acrossKo = acrossWords.distinct())
        } else {
            cur.copy(readBooks = nextBooks, acrossZh = acrossWords.distinct())
        }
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
        korean: Boolean,
        acrossWords: List<String>,
    ): VocabularyState = synchronized(lock) {
        val cur = load()
        val nextBooks = cur.readBooks.filterNot { it.bookId == bookId }
        val updated = if (korean) {
            cur.copy(readBooks = nextBooks, acrossKo = acrossWords.distinct())
        } else {
            cur.copy(readBooks = nextBooks, acrossZh = acrossWords.distinct())
        }
        save(updated)
        updated
    }

    fun setTakenBack(word: String, korean: Boolean, takenBack: Boolean): VocabularyState = synchronized(lock) {
        val clean = word.trim()
        if (clean.isEmpty()) return load()
        val cur = load()
        val key = if (!korean && cur.matchScriptVariants) foldChineseT2s(clean) else clean
        val matches: (String) -> Boolean = { candidate ->
            if (!korean && cur.matchScriptVariants) foldChineseT2s(candidate) == key else candidate == clean
        }
        val updated = if (korean) {
            val next = if (takenBack) cur.takenBackKo.filterNot(matches) + clean else cur.takenBackKo.filterNot(matches)
            cur.copy(takenBackKo = next)
        } else {
            val next = if (takenBack) cur.takenBackZh.filterNot(matches) + clean else cur.takenBackZh.filterNot(matches)
            cur.copy(takenBackZh = next)
        }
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
        across: (List<ReadBookRecord>, Boolean, VocabularyState) -> List<String>,
    ): VocabularyState? = synchronized(lock) {
        val cur = load()
        val dropped = cur.readBooks.filter(superseded)
        if (dropped.isEmpty()) return null
        val books = cur.readBooks - dropped.toSet()
        var updated = cur.copy(readBooks = books)
        if (dropped.any { !it.korean }) {
            updated = updated.copy(acrossZh = across(books.filter { !it.korean }, false, updated).distinct())
        }
        if (dropped.any { it.korean }) {
            updated = updated.copy(acrossKo = across(books.filter { it.korean }, true, updated).distinct())
        }
        save(updated)
        updated
    }

    /**
     * Read books and taken-back words from another device (desktop `lan::ReadBookSync::merge`): a book
     * not here is added; for one marked on both the later mark wins, keeping the other's reading dates
     * if it has none. Taken-back words are a union. [across] recomputes the across-books words for the
     * merged books of a language. Returns null when nothing changed.
     */
    fun mergeReadBooks(
        incoming: List<ReadBookRecord>,
        takenBackZh: Collection<String>,
        takenBackKo: Collection<String>,
        across: (List<ReadBookRecord>, Boolean, VocabularyState) -> List<String>,
    ): VocabularyState? = synchronized(lock) {
        val cur = load()
        fun toWire(list: List<ReadBookRecord>) = JSONArray(
            list.map {
                LanReadBook(
                    id = it.bookId,
                    korean = it.korean,
                    title = it.title,
                    read = it.markedAt,
                    percent = it.percent,
                    minCount = it.minCount,
                    words = it.words,
                    noWords = it.noWords,
                    started = it.started,
                    finished = it.finished,
                    han = it.han,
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
                ReadBookRecord(
                    bookId = o.getString("id"),
                    title = o.optString("title", ""),
                    korean = o.optBoolean("korean", false),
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
        val tbZh = union(cur.takenBackZh, takenBackZh)
        val tbKo = union(cur.takenBackKo, takenBackKo)
        if (!res.changed && tbZh == cur.takenBackZh && tbKo == cur.takenBackKo) return null
        var updated = cur.copy(readBooks = books, takenBackZh = tbZh, takenBackKo = tbKo)
        if (res.changed) {
            updated = updated.copy(
                acrossZh = across(books.filter { !it.korean }, false, updated).distinct(),
                acrossKo = across(books.filter { it.korean }, true, updated).distinct(),
            )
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
        lists: List<ImportedWordList>,
    ): VocabularyState = synchronized(lock) {
        val cur = load()
        val mergedUnknownZh = (cur.markedUnknownZh + unknownZh).map(String::trim).filter(String::isNotEmpty).distinct()
        val mergedUnknownKo = (cur.markedUnknownKo + unknownKo).map(String::trim).filter(String::isNotEmpty).distinct()
        val mergedMarkedZh = (cur.markedKnownZh + markedZh)
            .map(String::trim)
            .filter { it.isNotEmpty() && it !in mergedUnknownZh }
            .distinct()
        val mergedMarkedKo = (cur.markedKnownKo + markedKo)
            .map(String::trim)
            .filter { it.isNotEmpty() && it !in mergedUnknownKo }
            .distinct()
        val existingByName = cur.wordLists.associateBy { it.name to it.korean }.toMutableMap()
        lists.forEach { incoming ->
            val key = incoming.name to incoming.korean
            val existing = existingByName[key]
            existingByName[key] = if (existing == null) {
                incoming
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
            markedKnownZh = mergedMarkedZh,
            markedUnknownZh = mergedUnknownZh,
            namesZh = (cur.namesZh + namesZh).map(String::trim).filter(String::isNotEmpty).distinct().sorted(),
            markedKnownKo = mergedMarkedKo,
            markedUnknownKo = mergedUnknownKo,
            namesKo = (cur.namesKo + namesKo).map(String::trim).filter(String::isNotEmpty).distinct().sorted(),
            wordLists = existingByName.values.toList(),
        )
        save(updated)
        updated
    }

    private fun serializeState(state: VocabularyState): JSONObject = JSONObject().apply {
        put("version", 1)
        put("hsk2025", JSONArray(state.hsk2025Levels.sorted()))
        put("hsk2021", JSONArray(state.hsk2021Levels.sorted()))
        put("hsk2", JSONArray(state.hsk2Levels.sorted()))
        put("tocfl", JSONArray(state.tocflLevels.sorted()))
        put("koreanLevels", JSONArray(state.koreanLevels.sorted()))
        put("jlptLevels", JSONArray(state.jlptLevels.sorted()))
        put("markedKnownZh", JSONArray(state.markedKnownZh))
        put("markedUnknownZh", JSONArray(state.markedUnknownZh))
        put("namesZh", JSONArray(state.namesZh))
        put("markedKnownKo", JSONArray(state.markedKnownKo))
        put("markedUnknownKo", JSONArray(state.markedUnknownKo))
        put("namesKo", JSONArray(state.namesKo))
        put("matchScriptVariants", state.matchScriptVariants)
        put("matchKoreanForms", state.matchKoreanForms)
        put("acrossZh", JSONArray(state.acrossZh))
        put("acrossKo", JSONArray(state.acrossKo))
        put("takenBackZh", JSONArray(state.takenBackZh))
        put("takenBackKo", JSONArray(state.takenBackKo))
        put("readBooks", JSONArray().apply {
            state.readBooks.forEach { book ->
                put(JSONObject().apply {
                    put("bookId", book.bookId)
                    put("title", book.title)
                    put("korean", book.korean)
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
                    put("korean", list.korean)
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

        fun stringList(key: String): List<String> {
            val arr = json.optJSONArray(key) ?: return emptyList()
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
                    val wordsArr = obj.optJSONArray("words")
                    val words = buildList {
                        if (wordsArr != null) {
                            for (j in 0 until wordsArr.length()) {
                                val w = wordsArr.optString(j).trim()
                                if (w.isNotEmpty()) add(w)
                            }
                        }
                    }
                    add(
                        ImportedWordList(
                            id = obj.optString("id").ifBlank { UUID.randomUUID().toString() },
                            name = obj.optString("name").ifBlank { "Imported list" },
                            korean = obj.optBoolean("korean", false),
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
                    val wordsArr = obj.optJSONArray("words")
                    val words = buildList {
                        if (wordsArr != null) {
                            for (j in 0 until wordsArr.length()) {
                                val w = wordsArr.optString(j).trim()
                                if (w.isNotEmpty()) add(w)
                            }
                        }
                    }
                    add(
                        ReadBookRecord(
                            bookId = bookId,
                            title = obj.optString("title").ifBlank { "Untitled" },
                            korean = obj.optBoolean("korean", false),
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

        return VocabularyState(
            hsk2025Levels = intSet("hsk2025"),
            hsk2021Levels = intSet("hsk2021"),
            hsk2Levels = intSet("hsk2"),
            tocflLevels = intSet("tocfl"),
            koreanLevels = intSet("koreanLevels"),
            jlptLevels = intSet("jlptLevels"),
            markedKnownZh = stringList("markedKnownZh"),
            markedUnknownZh = stringList("markedUnknownZh"),
            namesZh = stringList("namesZh"),
            markedKnownKo = stringList("markedKnownKo"),
            markedUnknownKo = stringList("markedUnknownKo"),
            namesKo = stringList("namesKo"),
            wordLists = wordLists,
            readBooks = readBooks,
            acrossZh = stringList("acrossZh"),
            acrossKo = stringList("acrossKo"),
            takenBackZh = stringList("takenBackZh"),
            takenBackKo = stringList("takenBackKo"),
            matchScriptVariants = json.optBoolean("matchScriptVariants", true),
            matchKoreanForms = json.optBoolean("matchKoreanForms", true),
        )
    }
}
