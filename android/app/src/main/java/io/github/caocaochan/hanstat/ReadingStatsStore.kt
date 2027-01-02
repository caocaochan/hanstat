package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import io.github.caocaochan.hanstat.readerbridge.statsComputeStreaks
import io.github.caocaochan.hanstat.readerbridge.statsMergeSessionsJson
import io.github.caocaochan.hanstat.readerbridge.statsSplitProportional
import io.github.caocaochan.hanstat.readerbridge.syncMergeLookupsJson
import java.time.LocalDate
import kotlin.math.roundToLong
import org.json.JSONArray

/** What of the time and the characters was read in comics, whose ids begin like this in reading time. */
private const val COMIC_SUMS =
    "SUM(CASE WHEN book_id LIKE 'comic:%' THEN seconds ELSE 0 END), SUM(CASE WHEN book_id LIKE 'comic:%' THEN chars ELSE 0 END)"

internal data class ReadingSessionRecord(
    val id: String,
    val bookId: String,
    val bookTitle: String,
    val korean: Boolean,
    val dayEpoch: Long,
    val startedMs: Long,
    val endedMs: Long,
    val seconds: Int,
    val chars: Int,
    val pageTurns: Int,
    val listenSeconds: Int = 0,
    val listenChars: Int = 0,
    val audioSeconds: Double = 0.0,
    val audioChars: Int = 0,
    val lang: String = if (korean) "ko" else "zh",
    val startProgress: Float? = null,
    val endProgress: Float? = null,
)

internal data class TodayReadingSummary(
    val secondsToday: Int = 0,
    val charsToday: Int = 0,
    val streakDays: Int = 0,
    val longestStreakDays: Int = 0,
    val listenSecondsToday: Int = 0,
    val listenCharsToday: Int = 0,
    val audioSecondsToday: Double = 0.0,
    val audioCharsToday: Int = 0,
    /** Of [secondsToday] and [charsToday], what was read in comics. Speed is about books. */
    val comicSecondsToday: Int = 0,
    val comicCharsToday: Int = 0,
) {
    val minutesToday: Int get() = secondsToday / 60

    fun effectiveSeconds(goalListening: Boolean): Int =
        if (goalListening) secondsToday + listenSecondsToday else secondsToday

    fun effectiveChars(goalListening: Boolean): Int =
        if (goalListening) charsToday + listenCharsToday else charsToday

    fun speedCpm(speedAudio: Boolean): Int? = if (speedAudio) {
        computeSpeedCpm(charsToday - comicCharsToday + audioCharsToday, secondsToday - comicSecondsToday + audioSecondsToday)
    } else {
        computeSpeedCpm(charsToday - comicCharsToday, (secondsToday - comicSecondsToday).toDouble())
    }
}

internal data class BookDayReading(
    val bookId: String,
    val bookTitle: String,
    val seconds: Int,
    val chars: Int,
    val listenSeconds: Int = 0,
    val listenChars: Int = 0,
)

internal data class DailyReading(
    val dayEpoch: Long,
    val seconds: Int = 0,
    val chars: Int = 0,
    val pageTurns: Int = 0,
    val books: List<BookDayReading> = emptyList(),
    val listenSeconds: Int = 0,
    val listenChars: Int = 0,
    val audioSeconds: Double = 0.0,
    val audioChars: Int = 0,
    val manualChars: Int = 0,
) {
    val minutes: Int get() = seconds / 60
}

internal data class AllTimeReadingTotals(
    val seconds: Int = 0,
    val chars: Int = 0,
    val listenSeconds: Int = 0,
    val listenChars: Int = 0,
    val readingDays: Int = 0,
) {
    fun effectiveSeconds(goalListening: Boolean): Int =
        if (goalListening) seconds + listenSeconds else seconds

    fun effectiveChars(goalListening: Boolean): Int =
        if (goalListening) chars + listenChars else chars
}

internal data class BookReadingTotals(
    val seconds: Int = 0,
    val chars: Int = 0,
    val pageTurns: Int = 0,
    val sessions: Int = 0,
    val listenSeconds: Int = 0,
    val listenChars: Int = 0,
    val audioSeconds: Double = 0.0,
    val audioChars: Int = 0,
    val firstDayEpoch: Long? = null,
    val lastDayEpoch: Long? = null,
    val daysRead: Int = 0,
) {
    fun effectiveSeconds(goalListening: Boolean): Int =
        if (goalListening) seconds + listenSeconds else seconds

    fun effectiveChars(goalListening: Boolean): Int =
        if (goalListening) chars + listenChars else chars

    fun speedCpm(speedAudio: Boolean): Int? = if (speedAudio) {
        computeSpeedCpm(chars + audioChars, seconds.toDouble() + audioSeconds)
    } else {
        computeSpeedCpm(chars, seconds.toDouble())
    }
}

internal data class LanguageReadingTotals(
    val seconds: Int = 0,
    val chars: Int = 0,
    val listenSeconds: Int = 0,
    val listenChars: Int = 0,
    val audioSeconds: Double = 0.0,
    val audioChars: Int = 0,
    val measuredCpm30d: Int? = null,
    /** Of [seconds] and [chars], what was read in comics. Speed is about books. */
    val comicSeconds: Int = 0,
    val comicChars: Int = 0,
) {
    fun effectiveSeconds(goalListening: Boolean): Int =
        if (goalListening) seconds + listenSeconds else seconds

    fun effectiveChars(goalListening: Boolean): Int =
        if (goalListening) chars + listenChars else chars

    fun speedCpm(speedAudio: Boolean): Int? = if (speedAudio) {
        computeSpeedCpm(chars - comicChars + audioChars, seconds - comicSeconds + audioSeconds)
    } else {
        computeSpeedCpm(chars - comicChars, (seconds - comicSeconds).toDouble())
    }
}

/** Counts Han, Hangul syllables, Kana+Kanji, or Latin words via `hanstat_reading_core::stats::count_chars`. */
internal fun countReadingChars(text: String, language: BookLanguage): Int =
    io.github.caocaochan.hanstat.readerbridge.statsCountCharsLang(text, language.dictCode).toInt()

internal const val DayReadStreakSeconds = 60

internal data class LookedUpWord(
    val key: String,
    val word: String,
    val book: String,
    val lang: String,
    val count: Int,
    val firstS: Long,
    val lastS: Long,
)

/** The desktop's lookup key: delegates to shared `hanstat_reading_core::lan::lookup_key_lang`. */
internal fun lookupKey(word: String, langCode: String): String =
    io.github.caocaochan.hanstat.readerbridge.syncLookupKey(word, normalizeVocabLang(langCode))

internal fun lookupKey(word: String, language: BookLanguage): String =
    io.github.caocaochan.hanstat.readerbridge.syncLookupKey(word, language.dictCode)

/** SQLite-backed reading session tracker with stable UUID session IDs for idempotent sync. */
internal class ReadingStatsStore(context: Context, name: String = "reading_stats.db") :
    SQLiteOpenHelper(context.applicationContext, name, null, 8) {

    @Volatile private var lookupCountsLoaded = false
    private val lookupCountCache = java.util.concurrent.ConcurrentHashMap<String, Int>()

    /** Preload all lookup counts into memory on a background thread so popup opens do zero SQLite I/O. */
    fun warmLookupCounts() {
        if (lookupCountsLoaded) return
        val fresh = HashMap<String, Int>()
        readableDatabase.rawQuery("SELECT key, count FROM lookups", null).use { c ->
            while (c.moveToNext()) {
                fresh[c.getString(0)] = c.getInt(1)
            }
        }
        lookupCountCache.putAll(fresh)
        lookupCountsLoaded = true
    }

    /** Non-blocking in-memory count once warmed; falls back to SQLite only if called before warm. */
    fun cachedLookupCount(key: String): Int {
        if (key.isEmpty()) return 0
        if (lookupCountsLoaded) return lookupCountCache[key] ?: 0
        return lookupCountCache[key] ?: (lookupOf(key)?.count ?: 0).also {
            if (it > 0) lookupCountCache[key] = it
        }
    }

    override fun onConfigure(db: SQLiteDatabase) {
        super.onConfigure(db)
        db.enableWriteAheadLogging()
    }

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY NOT NULL,
                book_id TEXT NOT NULL,
                book_title TEXT NOT NULL,
                korean INTEGER NOT NULL,
                day_epoch INTEGER NOT NULL,
                started_ms INTEGER NOT NULL,
                ended_ms INTEGER NOT NULL,
                seconds INTEGER NOT NULL,
                chars INTEGER NOT NULL,
                page_turns INTEGER NOT NULL,
                listen_secs INTEGER NOT NULL DEFAULT 0,
                listen_chars INTEGER NOT NULL DEFAULT 0,
                audio_secs REAL NOT NULL DEFAULT 0.0,
                audio_chars INTEGER NOT NULL DEFAULT 0,
                lang TEXT NOT NULL DEFAULT '',
                start_progress REAL,
                end_progress REAL
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_day_lang ON sessions(korean, day_epoch)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_lang_day ON sessions(lang, day_epoch)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_book ON sessions(book_id)")
        createLookups(db)
        createLookupRemoved(db)
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) createLookups(db)
        if (oldVersion < 3) addAudioColumns(db)
        if (oldVersion < 4) addLangColumn(db)
        if (oldVersion < 5) upgradeToV5(db)
        if (oldVersion < 6) createLookupRemoved(db)
        if (oldVersion < 7) addProgressColumns(db)
        if (oldVersion < 8) upgradeToV8(db)
    }

    private fun upgradeToV8(db: SQLiteDatabase) {
        db.execSQL("UPDATE sessions SET lang = CASE WHEN korean != 0 THEN 'ko' ELSE 'zh' END WHERE lang = ''")
        db.execSQL("UPDATE lookups SET lang = CASE WHEN korean != 0 THEN 'ko' ELSE 'zh' END WHERE lang = ''")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_lookups_lang_count ON lookups(lang, count DESC, last_s DESC)")
    }

    private fun addProgressColumns(db: SQLiteDatabase) {
        val existing = HashSet<String>()
        db.rawQuery("PRAGMA table_info(sessions)", null).use { c ->
            val nameIdx = c.getColumnIndex("name")
            while (c.moveToNext()) if (nameIdx >= 0) existing.add(c.getString(nameIdx))
        }
        if ("start_progress" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN start_progress REAL")
        if ("end_progress" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN end_progress REAL")
    }

    private fun createLookupRemoved(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS lookup_removed (
                key TEXT PRIMARY KEY NOT NULL,
                deleted_at INTEGER NOT NULL
            )
            """.trimIndent(),
        )
    }

    private fun upgradeToV5(db: SQLiteDatabase) {
        val lookupCols = HashSet<String>()
        db.rawQuery("PRAGMA table_info(lookups)", null).use { c ->
            val nameIdx = c.getColumnIndex("name")
            while (c.moveToNext()) if (nameIdx >= 0) lookupCols.add(c.getString(nameIdx))
        }
        if ("lang" !in lookupCols) {
            db.execSQL("ALTER TABLE lookups ADD COLUMN lang TEXT NOT NULL DEFAULT ''")
        }
        db.execSQL("UPDATE sessions SET lang = CASE WHEN korean != 0 THEN 'ko' ELSE 'zh' END WHERE lang = ''")
        db.execSQL("UPDATE lookups SET lang = CASE WHEN korean != 0 THEN 'ko' ELSE 'zh' END WHERE lang = ''")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_lang_day ON sessions(lang, day_epoch)")
    }

    private fun addLangColumn(db: SQLiteDatabase) {
        val existing = HashSet<String>()
        db.rawQuery("PRAGMA table_info(sessions)", null).use { c ->
            val nameIdx = c.getColumnIndex("name")
            while (c.moveToNext()) if (nameIdx >= 0) existing.add(c.getString(nameIdx))
        }
        if ("lang" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN lang TEXT NOT NULL DEFAULT ''")
    }

    private fun addAudioColumns(db: SQLiteDatabase) {
        val existing = HashSet<String>()
        db.rawQuery("PRAGMA table_info(sessions)", null).use { c ->
            val nameIdx = c.getColumnIndex("name")
            while (c.moveToNext()) if (nameIdx >= 0) existing.add(c.getString(nameIdx))
        }
        if ("listen_secs" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN listen_secs INTEGER NOT NULL DEFAULT 0")
        if ("listen_chars" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN listen_chars INTEGER NOT NULL DEFAULT 0")
        if ("audio_secs" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN audio_secs REAL NOT NULL DEFAULT 0.0")
        if ("audio_chars" !in existing) db.execSQL("ALTER TABLE sessions ADD COLUMN audio_chars INTEGER NOT NULL DEFAULT 0")
    }

    /** Words looked up in the reader, as the desktop keeps them: one row per word folded to Simplified (Korean keyed apart). */
    private fun createLookups(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS lookups (
                key TEXT PRIMARY KEY NOT NULL,
                word TEXT NOT NULL,
                book TEXT NOT NULL,
                korean INTEGER NOT NULL,
                count INTEGER NOT NULL,
                first_s INTEGER NOT NULL,
                last_s INTEGER NOT NULL,
                lang TEXT NOT NULL DEFAULT ''
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_lookups_lang_count ON lookups(lang, count DESC, last_s DESC)")
    }

    /** Count one lookup of [word] (as shown) under [key] (see [lookupKey]). */
    fun recordLookup(key: String, word: String, book: String, langCode: String, nowS: Long = System.currentTimeMillis() / 1000) {
        if (key.isEmpty()) return
        val code = normalizeVocabLang(langCode)
        val db = writableDatabase
        db.beginTransaction()
        try {
            val updated = db.compileStatement(
                "UPDATE lookups SET count = count + 1, last_s = ?, word = ?, book = ?, lang = ?, korean = ? WHERE key = ?",
            ).apply {
                bindLong(1, nowS); bindString(2, word); bindString(3, book)
                bindString(4, code); bindLong(5, if (code == "ko") 1L else 0L); bindString(6, key)
            }.executeUpdateDelete()
            if (updated == 0) {
                db.insert("lookups", null, ContentValues().apply {
                    put("key", key); put("word", word); put("book", book)
                    put("korean", if (code == "ko") 1 else 0); put("lang", code); put("count", 1)
                    put("first_s", nowS); put("last_s", nowS)
                })
            }
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        lookupCountCache.compute(key) { _, prev -> (prev ?: 0) + 1 }
    }

    fun lookupOf(key: String): LookedUpWord? =
        readableDatabase.rawQuery(
            "SELECT key, word, book, korean, count, first_s, last_s, lang FROM lookups WHERE key = ?", arrayOf(key),
        ).use { c -> if (c.moveToFirst()) c.toLookedUp() else null }

    /** Every looked-up word of one language, most looked up first. */
    fun lookups(langCode: String): List<LookedUpWord> {
        val code = normalizeVocabLang(langCode)
        val (where, args) = when (code) {
            "zh" -> "(lang = 'zh' OR (lang = '' AND korean = 0))" to emptyArray<String>()
            "ko" -> "(lang = 'ko' OR (lang = '' AND korean = 1))" to emptyArray<String>()
            else -> "lang = ?" to arrayOf(code)
        }
        return readableDatabase.rawQuery(
            "SELECT key, word, book, korean, count, first_s, last_s, lang FROM lookups WHERE $where ORDER BY count DESC, last_s DESC",
            args,
        ).use { c -> buildList { while (c.moveToNext()) add(c.toLookedUp()) } }
    }

    /** Every looked-up word across all languages (LAN & Dropbox sync). */
    fun allLookups(): List<LookedUpWord> =
        readableDatabase.rawQuery(
            "SELECT key, word, book, korean, count, first_s, last_s, lang FROM lookups ORDER BY count DESC, last_s DESC", null,
        ).use { c -> buildList { while (c.moveToNext()) add(c.toLookedUp()) } }

    /**
     * Lookups from another device, merged per word as the desktop does (`reading_stats::merge_lookups`):
     * the larger count, the earliest first and the latest last lookup, so a repeated sync changes nothing.
     */
    fun mergeLookups(incoming: List<LanLookup>, incomingRemoved: Map<String, Long> = emptyMap()): Int {
        var removedCount = 0
        if (incomingRemoved.isNotEmpty()) {
            removedCount = mergeLookupRemoved(incomingRemoved)
        }
        val effectiveRemoved = lookupRemovedMap()
        val filteredIncoming = incoming.filter { l ->
            val lCode = normalizeVocabLang(l.lang ?: if (l.korean) "ko" else "zh")
            val key = lookupKey(l.word, lCode)
            val delMs = effectiveRemoved[key] ?: 0L
            delMs == 0L || l.last * 1000L > delMs
        }
        if (filteredIncoming.isEmpty()) return removedCount
        val existingByKey = LinkedHashMap<String, LookedUpWord>()
        val existingWire = JSONArray()
        val candidateKeys = LinkedHashSet<String>()
        for (l in filteredIncoming) {
            val lCode = normalizeVocabLang(l.lang ?: if (l.korean) "ko" else "zh")
            val key = lookupKey(l.word, lCode)
            if (key.isNotEmpty() && l.count > 0) candidateKeys.add(key)
        }
        val keyList = candidateKeys.toList()
        for (chunkStart in keyList.indices step 400) {
            val chunk = keyList.subList(chunkStart, minOf(chunkStart + 400, keyList.size))
            val placeholders = chunk.joinToString(",") { "?" }
            readableDatabase.rawQuery(
                "SELECT key, word, book, korean, count, first_s, last_s, lang FROM lookups WHERE key IN ($placeholders)",
                chunk.toTypedArray(),
            ).use { c ->
                while (c.moveToNext()) {
                    val cur = c.toLookedUp()
                    if (existingByKey.putIfAbsent(cur.key, cur) == null) {
                        existingWire.put(
                            LanLookup(
                                word = cur.word,
                                korean = cur.lang == "ko",
                                count = cur.count,
                                first = cur.firstS,
                                last = cur.lastS,
                                book = cur.book,
                                lang = cur.lang,
                            ).json(),
                        )
                    }
                }
            }
        }
        val incomingWire = JSONArray(filteredIncoming.map(LanLookup::json))
        val res = syncMergeLookupsJson(existingWire.toString(), incomingWire.toString())
        if (!res.changed) return removedCount
        val mergedArr = JSONArray(res.json)
        val db = writableDatabase
        var changed = removedCount
        db.beginTransaction()
        try {
            for (i in 0 until mergedArr.length()) {
                val o = mergedArr.getJSONObject(i)
                val word = o.optString("word")
                val rawLang = if (o.isNull("lang") || !o.has("lang")) null else o.optString("lang").takeIf { it.isNotBlank() }
                val lang = normalizeVocabLang(rawLang ?: if (o.optBoolean("korean", false)) "ko" else "zh")
                val key = lookupKey(word, lang)
                if (key.isEmpty()) continue
                val next = LookedUpWord(
                    key = key,
                    word = word,
                    book = o.optString("book", ""),
                    lang = lang,
                    count = o.optInt("count", 0),
                    firstS = o.optLong("first", 0L),
                    lastS = o.optLong("last", 0L),
                )
                if (next == existingByKey[key]) continue
                db.insertWithOnConflict("lookups", null, ContentValues().apply {
                    put("key", key); put("word", next.word); put("book", next.book)
                    put("korean", if (next.lang == "ko") 1 else 0); put("lang", next.lang); put("count", next.count)
                    put("first_s", next.firstS); put("last_s", next.lastS)
                }, SQLiteDatabase.CONFLICT_REPLACE)
                lookupCountCache[key] = next.count
                changed++
            }
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        return changed
    }

    fun forgetLookup(key: String, nowMs: Long = System.currentTimeMillis()) {
        val db = writableDatabase
        val prevLastMs = lookupOf(key)?.lastS?.times(1000L) ?: 0L
        val delMs = maxOf(nowMs, prevLastMs + 1000L)
        db.delete("lookups", "key = ?", arrayOf(key))
        db.insertWithOnConflict("lookup_removed", null, ContentValues().apply {
            put("key", key)
            put("deleted_at", delMs)
        }, SQLiteDatabase.CONFLICT_REPLACE)
        lookupCountCache.remove(key)
    }

    fun lookupRemovedMap(): Map<String, Long> {
        val out = LinkedHashMap<String, Long>()
        readableDatabase.rawQuery("SELECT key, deleted_at FROM lookup_removed", null).use { c ->
            while (c.moveToNext()) {
                val ts = c.getLong(1)
                if (ts > 0L) out[c.getString(0)] = ts
            }
        }
        return out
    }

    fun mergeLookupRemoved(incoming: Map<String, Long>): Int {
        if (incoming.isEmpty()) return 0
        val db = writableDatabase
        var pruned = 0
        val existing = lookupRemovedMap()
        db.beginTransaction()
        try {
            for ((key, ts) in incoming) {
                if (key.isBlank() || ts <= 0L) continue
                val curTs = existing[key] ?: 0L
                val bestTs = maxOf(curTs, ts)
                if (bestTs > curTs) {
                    db.insertWithOnConflict("lookup_removed", null, ContentValues().apply {
                        put("key", key)
                        put("deleted_at", bestTs)
                    }, SQLiteDatabase.CONFLICT_REPLACE)
                }
                val curLookup = lookupOf(key)
                if (curLookup != null && curLookup.lastS * 1000L <= bestTs) {
                    db.delete("lookups", "key = ?", arrayOf(key))
                    lookupCountCache.remove(key)
                    pruned++
                }
            }
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        return pruned
    }

    private fun android.database.Cursor.toLookedUp(): LookedUpWord {
        val ko = getInt(3) != 0
        val rawLang = if (columnCount > 7) getString(7) else ""
        val lang = normalizeVocabLang(rawLang.ifBlank { if (ko) "ko" else "zh" })
        return LookedUpWord(
            key = getString(0), word = getString(1), book = getString(2), lang = lang,
            count = getInt(4), firstS = getLong(5), lastS = getLong(6),
        )
    }

    fun upsertSession(session: ReadingSessionRecord) {
        if (session.seconds <= 0 && session.chars <= 0 && session.pageTurns <= 0 &&
            session.listenSeconds <= 0 && session.listenChars <= 0 && session.audioChars <= 0) return
        val values = ContentValues().apply {
            put("id", session.id)
            put("book_id", session.bookId)
            put("book_title", session.bookTitle)
            put("korean", if (session.korean) 1 else 0)
            put("day_epoch", session.dayEpoch)
            put("started_ms", session.startedMs)
            put("ended_ms", session.endedMs)
            put("seconds", session.seconds.coerceAtLeast(0))
            put("chars", session.chars.coerceAtLeast(0))
            put("page_turns", session.pageTurns.coerceAtLeast(0))
            put("listen_secs", session.listenSeconds.coerceAtLeast(0))
            put("listen_chars", session.listenChars.coerceAtLeast(0))
            put("audio_secs", session.audioSeconds.coerceAtLeast(0.0))
            put("audio_chars", session.audioChars.coerceAtLeast(0))
            put("lang", session.lang.ifBlank { if (session.korean) "ko" else "zh" })
            val sp = session.startProgress?.takeIf { it.isFinite() }?.coerceIn(0f, 1f)
            val ep = session.endProgress?.takeIf { it.isFinite() }?.coerceIn(0f, 1f)
            if (sp != null) put("start_progress", sp.toDouble()) else putNull("start_progress")
            if (ep != null) put("end_progress", ep.toDouble()) else putNull("end_progress")
        }
        writableDatabase.insertWithOnConflict("sessions", null, values, SQLiteDatabase.CONFLICT_REPLACE)
    }

    /** Upsert a live reading session, splitting across [dayStartHour] boundaries when a session spans multiple logical days. */
    fun upsertSessionSplit(
        session: ReadingSessionRecord,
        dayStartHour: Int,
        zone: java.time.ZoneId = java.time.ZoneId.systemDefault(),
    ): List<ReadingSessionRecord> {
        val parts = splitSessionAcrossDayBoundary(session, dayStartHour, zone)
        for (part in parts) upsertSession(part)
        return parts
    }

    /** Removes a live session with its parts on later days. Returns the ids of all of them. */
    fun deleteSession(sessionId: String): List<String> {
        val which = "id = ? OR id LIKE ?"
        val args = arrayOf(sessionId, "${sessionId}_d%")
        val parts = readableDatabase.rawQuery("SELECT id FROM sessions WHERE $which", args).use { rows ->
            buildList { while (rows.moveToNext()) add(rows.getString(0)) }
        }
        writableDatabase.delete("sessions", which, args)
        return (parts + sessionId).distinct()
    }

    /** Delete only the exact session rows named in [sessionIds] (without LIKE-expanding split days). */
    fun deleteSessionsExact(sessionIds: Collection<String>): Boolean {
        if (sessionIds.isEmpty()) return false
        var changed = false
        val db = writableDatabase
        db.beginTransaction()
        try {
            for (sid in sessionIds) {
                if (sid.isBlank()) continue
                if (db.delete("sessions", "id = ?", arrayOf(sid)) > 0) {
                    changed = true
                }
            }
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        return changed
    }

    fun resetBookStats(bookId: String) {
        writableDatabase.delete("sessions", "book_id = ?", arrayOf(bookId))
    }

    /** Latest recorded session timestamp (Unix ms) for [bookId], or 0 if none. */
    fun maxBookSessionEndMs(bookId: String): Long {
        readableDatabase.rawQuery(
            "SELECT COALESCE(MAX(MAX(ended_ms, started_ms)), 0) FROM sessions WHERE book_id = ?",
            arrayOf(bookId),
        ).use { cursor ->
            return if (cursor.moveToFirst()) cursor.getLong(0).coerceAtLeast(0L) else 0L
        }
    }

    fun resetAllStats() {
        writableDatabase.delete("sessions", null, null)
    }

    /** Copies everything, also what is still in the write-ahead log beside the database file. */
    fun copyTo(dest: java.io.File) {
        val db = writableDatabase
        val busy = db.rawQuery("PRAGMA wal_checkpoint(TRUNCATE)", null).use { !it.moveToFirst() || it.getInt(0) != 0 }
        if (busy) throw java.io.IOException("The reading stats are in use. Try again in a moment.")
        java.io.File(db.path).copyTo(dest, overwrite = true)
    }

    /** [resetAllStats] for a restored backup that replaces this profile: the lookups go too. */
    fun resetForReplace() {
        val db = writableDatabase
        db.beginTransaction()
        try {
            for (table in listOf("sessions", "lookups", "lookup_removed")) db.delete(table, null, null)
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        lookupCountCache.clear()
    }

    /** Delete sessions for [bookId] whose end (or start) timestamp is at or before [cutoffMs]. */
    fun pruneBookSessionsBefore(bookId: String, cutoffMs: Long): Boolean {
        if (cutoffMs <= 0L) return false
        val stmt = writableDatabase.compileStatement(
            "DELETE FROM sessions WHERE book_id = ? AND MAX(ended_ms, started_ms) <= ?",
        )
        return stmt.use {
            it.bindString(1, bookId)
            it.bindLong(2, cutoffMs)
            it.executeUpdateDelete() > 0
        }
    }

    /** Delete all sessions across every book whose end (or start) timestamp is at or before [cutoffMs]. */
    fun pruneAllSessionsBefore(cutoffMs: Long): Boolean {
        if (cutoffMs <= 0L) return false
        val stmt = writableDatabase.compileStatement(
            "DELETE FROM sessions WHERE MAX(ended_ms, started_ms) <= ?",
        )
        return stmt.use {
            it.bindLong(1, cutoffMs)
            it.executeUpdateDelete() > 0
        }
    }

    fun allTimeTotals(): AllTimeReadingTotals {
        readableDatabase.rawQuery(
            """
            SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0),
                   COALESCE(SUM(listen_secs), 0), COALESCE(SUM(listen_chars), 0),
                   COUNT(DISTINCT CASE WHEN seconds > 0 OR listen_secs > 0 OR chars > 0 THEN day_epoch END)
            FROM sessions
            """.trimIndent(),
            null,
        ).use { cursor ->
            if (!cursor.moveToFirst()) return AllTimeReadingTotals()
            return AllTimeReadingTotals(
                seconds = cursor.getInt(0),
                chars = cursor.getInt(1),
                listenSeconds = cursor.getInt(2),
                listenChars = cursor.getInt(3),
                readingDays = cursor.getInt(4),
            )
        }
    }

    /** Idempotently and monotonically merges synced sessions inside one SQLite transaction via `hanstat_reading_core::stats`. */
    fun mergeSessions(sessions: List<ReadingSessionRecord>): Int {
        if (sessions.isEmpty()) return 0
        val db = writableDatabase
        val existingById = LinkedHashMap<String, ReadingSessionRecord>()
        val existingWire = JSONArray()
        val incomingWire = JSONArray()
        fun toWire(s: ReadingSessionRecord) = LanSyncSession(
            id = s.id,
            bookId = s.bookId,
            bookTitle = s.bookTitle,
            korean = s.lang == "ko" || (s.lang.isBlank() && s.korean),
            dayEpoch = s.dayEpoch,
            startedSecs = s.startedMs.coerceAtLeast(0L),
            endedSecs = s.endedMs.coerceAtLeast(0L),
            readSecs = s.seconds.coerceAtLeast(0),
            readChars = s.chars.coerceAtLeast(0).toLong(),
            listenSecs = s.listenSeconds.coerceAtLeast(0),
            listenChars = s.listenChars.coerceAtLeast(0).toLong(),
            pageTurns = s.pageTurns.coerceAtLeast(0),
            audioSecsMs = (s.audioSeconds.coerceAtLeast(0.0) * 1000.0).roundToLong(),
            audioChars = s.audioChars.coerceAtLeast(0).toLong(),
            lang = normalizeVocabLang(s.lang.ifBlank { if (s.korean) "ko" else "zh" }),
            startProgressBps = s.startProgress?.takeIf { it.isFinite() }?.let { (it.coerceIn(0f, 1f) * 10_000f).roundToLong().toInt().coerceIn(0, 10_000) },
            endProgressBps = s.endProgress?.takeIf { it.isFinite() }?.let { (it.coerceIn(0f, 1f) * 10_000f).roundToLong().toInt().coerceIn(0, 10_000) },
        ).json()
        val sessionIds = LinkedHashSet<String>(sessions.size)
        for (session in sessions) {
            incomingWire.put(toWire(session))
            sessionIds.add(session.id)
        }
        val idList = sessionIds.toList()
        for (chunkStart in idList.indices step 400) {
            val chunk = idList.subList(chunkStart, minOf(chunkStart + 400, idList.size))
            val placeholders = chunk.joinToString(",") { "?" }
            db.rawQuery(
                "SELECT id, book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars, lang, start_progress, end_progress FROM sessions WHERE id IN ($placeholders)",
                chunk.toTypedArray(),
            ).use { c ->
                while (c.moveToNext()) {
                    val id = c.getString(0)
                    val ko = c.getInt(3) != 0
                    val rowLang = c.getString(14).ifBlank { if (ko) "ko" else "zh" }
                    val sp = if (c.isNull(15)) null else c.getDouble(15).toFloat().takeIf { it.isFinite() }?.coerceIn(0f, 1f)
                    val ep = if (c.isNull(16)) null else c.getDouble(16).toFloat().takeIf { it.isFinite() }?.coerceIn(0f, 1f)
                    val rec = ReadingSessionRecord(
                        id = id,
                        bookId = c.getString(1),
                        bookTitle = c.getString(2),
                        korean = rowLang == "ko",
                        dayEpoch = c.getLong(4),
                        startedMs = c.getLong(5),
                        endedMs = c.getLong(6),
                        seconds = c.getInt(7),
                        chars = c.getInt(8),
                        pageTurns = c.getInt(9),
                        listenSeconds = c.getInt(10),
                        listenChars = c.getInt(11),
                        audioSeconds = c.getDouble(12),
                        audioChars = c.getInt(13),
                        lang = rowLang,
                        startProgress = sp,
                        endProgress = ep,
                    )
                    if (existingById.putIfAbsent(id, rec) == null) {
                        existingWire.put(toWire(rec))
                    }
                }
            }
        }
        val res = statsMergeSessionsJson(existingWire.toString(), incomingWire.toString(), null)
        if (!res.changed) return 0
        val mergedArr = JSONArray(res.json)
        var applied = 0
        db.beginTransaction()
        try {
            for (i in 0 until mergedArr.length()) {
                val o = mergedArr.getJSONObject(i)
                val id = o.getString("id")
                val rawLang = if (o.isNull("lang") || !o.has("lang")) null else o.optString("lang").takeIf { it.isNotBlank() }
                val mergedLang = normalizeVocabLang(rawLang ?: if (o.optBoolean("korean", false)) "ko" else "zh")
                val sp = if (o.isNull("start_progress_bps") || !o.has("start_progress_bps")) null else {
                    o.optInt("start_progress_bps", -1).takeIf { it in 0..10_000 }?.let { it / 10_000f }
                }
                val ep = if (o.isNull("end_progress_bps") || !o.has("end_progress_bps")) null else {
                    o.optInt("end_progress_bps", -1).takeIf { it in 0..10_000 }?.let { it / 10_000f }
                }
                val next = ReadingSessionRecord(
                    id = id,
                    bookId = o.getString("book_id"),
                    bookTitle = o.optString("book_title", ""),
                    korean = mergedLang == "ko",
                    dayEpoch = o.getLong("day_epoch"),
                    startedMs = o.getLong("started_secs"),
                    endedMs = o.getLong("ended_secs"),
                    seconds = o.optInt("read_secs", 0),
                    chars = o.optLong("read_chars", 0L).toInt(),
                    pageTurns = o.optInt("page_turns", 0),
                    listenSeconds = o.optInt("listen_secs", 0),
                    listenChars = o.optLong("listen_chars", 0L).toInt(),
                    audioSeconds = o.optLong("audio_secs_ms", 0L) / 1000.0,
                    audioChars = o.optLong("audio_chars", 0L).toInt(),
                    lang = mergedLang,
                    startProgress = sp,
                    endProgress = ep,
                )
                val prev = existingById[id]
                val changed = prev == null ||
                    next.bookTitle != prev.bookTitle ||
                    next.lang != prev.lang ||
                    next.startedMs != prev.startedMs ||
                    next.endedMs != prev.endedMs ||
                    next.seconds != prev.seconds ||
                    next.chars != prev.chars ||
                    next.pageTurns != prev.pageTurns ||
                    next.listenSeconds != prev.listenSeconds ||
                    next.listenChars != prev.listenChars ||
                    next.audioSeconds > prev.audioSeconds + 0.05 ||
                    next.audioChars != prev.audioChars ||
                    next.startProgress != prev.startProgress ||
                    next.endProgress != prev.endProgress
                if (!changed) continue
                val values = ContentValues().apply {
                    put("id", next.id)
                    put("book_id", next.bookId)
                    put("book_title", next.bookTitle)
                    put("korean", if (next.lang == "ko") 1 else 0)
                    put("lang", next.lang)
                    put("day_epoch", next.dayEpoch)
                    put("started_ms", next.startedMs)
                    put("ended_ms", next.endedMs)
                    put("seconds", next.seconds)
                    put("chars", next.chars)
                    put("page_turns", next.pageTurns)
                    put("listen_secs", next.listenSeconds)
                    put("listen_chars", next.listenChars)
                    put("audio_secs", next.audioSeconds)
                    put("audio_chars", next.audioChars)
                    if (next.startProgress != null) put("start_progress", next.startProgress.toDouble()) else putNull("start_progress")
                    if (next.endProgress != null) put("end_progress", next.endProgress.toDouble()) else putNull("end_progress")
                }
                db.insertWithOnConflict("sessions", null, values, SQLiteDatabase.CONFLICT_REPLACE)
                applied++
            }
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        return applied
    }

    fun renameBook(bookId: String, title: String) {
        val clean = title.trim()
        if (clean.isEmpty()) return
        val values = ContentValues().apply { put("book_title", clean) }
        writableDatabase.update("sessions", values, "book_id = ?", arrayOf(bookId))
    }

    fun todaySummary(
        todayEpoch: Long = LocalDate.now().toEpochDay(),
        goalListening: Boolean = false,
    ): TodayReadingSummary = todaySummaryForLang(null, todayEpoch, goalListening)

    fun todaySummaryForLang(
        langCode: String?,
        todayEpoch: Long = LocalDate.now().toEpochDay(),
        goalListening: Boolean = false,
    ): TodayReadingSummary {
        var secondsToday = 0
        var charsToday = 0
        var listenSecondsToday = 0
        var listenCharsToday = 0
        var audioSecondsToday = 0.0
        var audioCharsToday = 0
        var comicSecondsToday = 0
        var comicCharsToday = 0
        val daySeconds = HashMap<Long, Int>()
        val (whereClause, args) = if (langCode == null) {
            "" to null
        } else {
            val (clause, a) = sessionLangClause(langCode)
            "WHERE $clause " to a
        }
        readableDatabase.rawQuery(
            "SELECT day_epoch, SUM(seconds), SUM(chars), SUM(listen_secs), SUM(listen_chars), SUM(audio_secs), SUM(audio_chars), $COMIC_SUMS FROM sessions ${whereClause}GROUP BY day_epoch",
            args,
        ).use { cursor ->
            while (cursor.moveToNext()) {
                val day = cursor.getLong(0)
                val secs = cursor.getInt(1)
                val chars = cursor.getInt(2)
                val lSecs = cursor.getInt(3)
                val lChars = cursor.getInt(4)
                val aSecs = cursor.getDouble(5)
                val aChars = cursor.getInt(6)
                daySeconds[day] = if (goalListening) secs + lSecs else secs
                if (day == todayEpoch) {
                    secondsToday = secs
                    charsToday = chars
                    listenSecondsToday = lSecs
                    listenCharsToday = lChars
                    audioSecondsToday = aSecs
                    audioCharsToday = aChars
                    comicSecondsToday = cursor.getInt(7)
                    comicCharsToday = cursor.getInt(8)
                }
            }
        }
        val (current, longest) = computeStreaks(daySeconds, todayEpoch)
        return TodayReadingSummary(
            secondsToday = secondsToday,
            charsToday = charsToday,
            streakDays = current,
            longestStreakDays = longest,
            listenSecondsToday = listenSecondsToday,
            listenCharsToday = listenCharsToday,
            audioSecondsToday = audioSecondsToday,
            audioCharsToday = audioCharsToday,
            comicSecondsToday = comicSecondsToday,
            comicCharsToday = comicCharsToday,
        )
    }

    private fun sessionLangClause(langCode: String): Pair<String, Array<String>> {
        val code = normalizeVocabLang(langCode)
        return "lang = ?" to arrayOf(code)
    }

    /** Single-query 30-day measured reading speeds across all languages. */
    fun measuredSpeedsByLang(
        speedAudio: Boolean,
        todayEpoch: Long = LocalDate.now().toEpochDay(),
    ): Map<String, Int?> {
        val cutoff = todayEpoch - 29L
        val out = LinkedHashMap<String, Int?>()
        for (code in BookLanguage.supportedCodes) out[code] = null
        readableDatabase.rawQuery(
            "SELECT lang, COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(audio_secs), 0.0), COALESCE(SUM(audio_chars), 0) FROM sessions WHERE day_epoch >= ? AND book_id NOT LIKE 'comic:%' GROUP BY lang",
            arrayOf(cutoff.toString()),
        ).use { c ->
            while (c.moveToNext()) {
                val code = normalizeVocabLang(c.getString(0))
                val secs = c.getInt(1).toDouble() + if (speedAudio) c.getDouble(3) else 0.0
                val chars = c.getInt(2) + if (speedAudio) c.getInt(4) else 0
                out[code] = computeSpeedCpm(chars, secs, minSeconds = 60.0)
            }
        }
        return out
    }

    fun measuredSpeedCpm(
        langCode: String,
        speedAudio: Boolean,
        todayEpoch: Long = LocalDate.now().toEpochDay(),
    ): Int? {
        val cutoff = todayEpoch - 29L
        val (langWhere, langArgs) = sessionLangClause(langCode)
        readableDatabase.rawQuery(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(audio_secs), 0.0), COALESCE(SUM(audio_chars), 0) FROM sessions WHERE $langWhere AND day_epoch >= ? AND book_id NOT LIKE 'comic:%'",
            langArgs + cutoff.toString(),
        ).use { c ->
            if (!c.moveToFirst()) return null
            val secs = c.getInt(0).toDouble() + if (speedAudio) c.getDouble(2) else 0.0
            val chars = c.getInt(1) + if (speedAudio) c.getInt(3) else 0
            return computeSpeedCpm(chars, secs, minSeconds = 60.0)
        }
    }

    fun languageTotals(
        langCode: String,
        speedAudio: Boolean,
        todayEpoch: Long = LocalDate.now().toEpochDay(),
    ): LanguageReadingTotals {
        val measured = measuredSpeedCpm(langCode, speedAudio, todayEpoch)
        val (langWhere, langArgs) = sessionLangClause(langCode)
        readableDatabase.rawQuery(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(listen_secs), 0), COALESCE(SUM(listen_chars), 0), COALESCE(SUM(audio_secs), 0.0), COALESCE(SUM(audio_chars), 0), $COMIC_SUMS FROM sessions WHERE $langWhere",
            langArgs,
        ).use { c ->
            if (!c.moveToFirst()) return LanguageReadingTotals(measuredCpm30d = measured)
            return LanguageReadingTotals(
                seconds = c.getInt(0),
                chars = c.getInt(1),
                listenSeconds = c.getInt(2),
                listenChars = c.getInt(3),
                audioSeconds = c.getDouble(4),
                audioChars = c.getInt(5),
                measuredCpm30d = measured,
                comicSeconds = c.getInt(6),
                comicChars = c.getInt(7),
            )
        }
    }

    fun dailyTotalsForLang(langCode: String?, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> {
        val result = LinkedHashMap<Long, DailyReading>()
        val booksByDay = HashMap<Long, MutableList<BookDayReading>>()
        val (langWhere, langArgs) = if (langCode == null) {
            "" to emptyArray<String>()
        } else {
            val (clause, args) = sessionLangClause(langCode)
            "$clause AND " to args
        }
        readableDatabase.rawQuery(
            """
            SELECT day_epoch, book_id, MAX(book_title), SUM(seconds), SUM(chars), SUM(page_turns),
                   SUM(listen_secs), SUM(listen_chars), SUM(audio_secs), SUM(audio_chars)
            FROM sessions
            WHERE ${langWhere}day_epoch >= ? AND day_epoch <= ?
            GROUP BY day_epoch, book_id
            ORDER BY day_epoch ASC, SUM(seconds) DESC
            """.trimIndent(),
            langArgs + arrayOf(startEpoch.toString(), endEpoch.toString()),
        ).use { cursor ->
            while (cursor.moveToNext()) {
                val day = cursor.getLong(0)
                val bookId = cursor.getString(1)
                val title = cursor.getString(2)
                val secs = cursor.getInt(3)
                val chars = cursor.getInt(4)
                val turns = cursor.getInt(5)
                val listenSecs = cursor.getInt(6)
                val listenChars = cursor.getInt(7)
                val audioSecs = cursor.getDouble(8)
                val audioChars = cursor.getInt(9)
                booksByDay.getOrPut(day, ::mutableListOf).add(BookDayReading(bookId, title, secs, chars, listenSecs, listenChars))
                val prev = result[day] ?: DailyReading(day)
                result[day] = prev.copy(
                    seconds = prev.seconds + secs,
                    chars = prev.chars + chars,
                    pageTurns = prev.pageTurns + turns,
                    listenSeconds = prev.listenSeconds + listenSecs,
                    listenChars = prev.listenChars + listenChars,
                    audioSeconds = prev.audioSeconds + audioSecs,
                    audioChars = prev.audioChars + audioChars,
                )
            }
        }
        for ((day, list) in booksByDay) {
            result[day]?.let { result[day] = it.copy(books = list) }
        }
        return result
    }

    /** Combined daily totals across all languages, for the Home year heatmap. */
    fun combinedDailyTotals(startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> =
        dailyTotalsForLang(null, startEpoch, endEpoch)

    fun bookTotals(bookId: String): BookReadingTotals {
        readableDatabase.rawQuery(
            """
            SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(page_turns), 0), COUNT(*),
                   COALESCE(SUM(listen_secs), 0), COALESCE(SUM(listen_chars), 0),
                   COALESCE(SUM(audio_secs), 0.0), COALESCE(SUM(audio_chars), 0),
                   MIN(day_epoch), MAX(day_epoch), COUNT(DISTINCT day_epoch)
            FROM sessions WHERE book_id = ?
            """.trimIndent(),
            arrayOf(bookId),
        ).use { cursor ->
            if (!cursor.moveToFirst()) return BookReadingTotals()
            val count = cursor.getInt(3)
            return BookReadingTotals(
                seconds = cursor.getInt(0),
                chars = cursor.getInt(1),
                pageTurns = cursor.getInt(2),
                sessions = count,
                listenSeconds = cursor.getInt(4),
                listenChars = cursor.getInt(5),
                audioSeconds = cursor.getDouble(6),
                audioChars = cursor.getInt(7),
                firstDayEpoch = if (count > 0 && !cursor.isNull(8)) cursor.getLong(8) else null,
                lastDayEpoch = if (count > 0 && !cursor.isNull(9)) cursor.getLong(9) else null,
                daysRead = cursor.getInt(10),
            )
        }
    }

    /** Move every session of [oldId] to [newId] (a rebuilt edition of the same book). */
    fun rekeyBook(oldId: String, newId: String) {
        writableDatabase.execSQL("UPDATE sessions SET book_id = ? WHERE book_id = ?", arrayOf(newId, oldId))
        writableDatabase.execSQL("UPDATE lookups SET book = ? WHERE book = ?", arrayOf(newId, oldId))
    }

    fun allBookSeconds(): Map<String, Int> {
        val out = LinkedHashMap<String, Int>()
        readableDatabase.rawQuery(
            "SELECT book_id, COALESCE(SUM(seconds), 0) FROM sessions GROUP BY book_id",
            null,
        ).use { cursor ->
            while (cursor.moveToNext()) {
                val secs = cursor.getInt(1)
                if (secs > 0) out[cursor.getString(0)] = secs
            }
        }
        return out
    }

    fun historyBookIds(): Set<String> = readableDatabase.rawQuery("SELECT DISTINCT book_id FROM sessions", null).use { rows ->
        buildSet { while (rows.moveToNext()) add(rows.getString(0)) }
    }

    fun allSessions(): List<ReadingSessionRecord> {
        val out = mutableListOf<ReadingSessionRecord>()
        readableDatabase.rawQuery(
            "SELECT id, book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars, lang, start_progress, end_progress FROM sessions ORDER BY started_ms ASC",
            null,
        ).use { cursor ->
            while (cursor.moveToNext()) {
                out.add(cursor.toSessionRecord())
            }
        }
        return out
    }

    /** Every recorded reading session for [bookId], ordered chronologically. */
    fun bookSessions(bookId: String): List<ReadingSessionRecord> {
        val out = mutableListOf<ReadingSessionRecord>()
        readableDatabase.rawQuery(
            "SELECT id, book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars, lang, start_progress, end_progress FROM sessions WHERE book_id = ? ORDER BY started_ms ASC",
            arrayOf(bookId),
        ).use { cursor ->
            while (cursor.moveToNext()) {
                out.add(cursor.toSessionRecord())
            }
        }
        return out
    }

    /** Total `(effectiveSeconds, effectiveChars)` on [dayEpoch] for [langCode] (used by past session inspection). */
    fun dayEffectiveTotalsForLang(dayEpoch: Long, langCode: String, goalListening: Boolean): Pair<Int, Int> {
        val (langWhere, langArgs) = sessionLangClause(langCode)
        readableDatabase.rawQuery(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(listen_secs), 0), COALESCE(SUM(listen_chars), 0) FROM sessions WHERE $langWhere AND day_epoch = ?",
            langArgs + dayEpoch.toString(),
        ).use { c ->
            if (!c.moveToFirst()) return 0 to 0
            val secs = c.getInt(0) + if (goalListening) c.getInt(2) else 0
            val chars = c.getInt(1) + if (goalListening) c.getInt(3) else 0
            return secs to chars
        }
    }

    private fun android.database.Cursor.toSessionRecord(): ReadingSessionRecord {
        val isKo = getInt(3) != 0
        val rawLang = getString(14).orEmpty()
        val sp = if (columnCount > 15 && !isNull(15)) getDouble(15).toFloat().takeIf { it.isFinite() }?.coerceIn(0f, 1f) else null
        val ep = if (columnCount > 16 && !isNull(16)) getDouble(16).toFloat().takeIf { it.isFinite() }?.coerceIn(0f, 1f) else null
        return ReadingSessionRecord(
            id = getString(0),
            bookId = getString(1),
            bookTitle = getString(2),
            korean = isKo,
            dayEpoch = getLong(4),
            startedMs = getLong(5),
            endedMs = getLong(6),
            seconds = getInt(7),
            chars = getInt(8),
            pageTurns = getInt(9),
            listenSeconds = getInt(10),
            listenChars = getInt(11),
            audioSeconds = getDouble(12),
            audioChars = getInt(13),
            lang = rawLang.ifBlank { if (isKo) "ko" else "zh" },
            startProgress = sp,
            endProgress = ep,
        )
    }
}

internal fun computeStreaks(daySeconds: Map<Long, Int>, todayEpoch: Long): Pair<Int, Int> {
    if (daySeconds.isEmpty()) return 0 to 0
    val epochs = ArrayList<Long>(daySeconds.size)
    val secs = ArrayList<UInt>(daySeconds.size)
    for ((day, s) in daySeconds) {
        epochs.add(day)
        secs.add(s.coerceAtLeast(0).toUInt())
    }
    val summary = statsComputeStreaks(epochs, secs, todayEpoch)
    return summary.current.toInt() to summary.longest.toInt()
}

internal fun splitSessionAcrossDayBoundary(
    session: ReadingSessionRecord,
    dayStartHour: Int,
    zone: java.time.ZoneId = java.time.ZoneId.systemDefault(),
): List<ReadingSessionRecord> {
    val startMs = session.startedMs
    val endMs = session.endedMs
    val hour = dayStartHour.coerceIn(0, 23).toLong()
    fun dayFor(ms: Long): Long =
        localReadingDayEpoch(hour.toInt(), ms, zone)
    fun boundaryMs(dayEpoch: Long): Long =
        java.time.LocalDate.ofEpochDay(dayEpoch).atTime(hour.toInt(), 0).atZone(zone).toInstant().toEpochMilli()

    if (startMs <= 0L || endMs <= startMs) return listOf(session)
    val startDay = dayFor(startMs)
    val endDay = dayFor(endMs)
    if (endDay <= startDay) return listOf(session.copy(dayEpoch = startDay))

    // Cap to 7 days in case of huge clock jump so we never generate runaway slices.
    val lastDay = minOf(endDay, startDay + 6L)
    val slices = mutableListOf<Triple<Long, Long, Long>>() // (dayEpoch, sliceStart, sliceEnd)
    var curStart = startMs
    for (day in startDay..lastDay) {
        val nextBoundary = if (day == lastDay) endMs else boundaryMs(day + 1L).coerceAtMost(endMs)
        if (nextBoundary > curStart) {
            slices += Triple(day, curStart, nextBoundary)
            curStart = nextBoundary
        }
    }
    if (slices.size <= 1) return listOf(session.copy(dayEpoch = startDay))

    val weights = slices.map { (it.third - it.second).coerceAtLeast(1L).toULong() }
    val totalSpan = weights.sumOf { it.toDouble() }
    fun splitInt(total: Int): List<Int> =
        statsSplitProportional(total.coerceAtLeast(0).toULong(), weights).map { it.toInt() }
    val secsList = splitInt(session.seconds)
    val charsList = splitInt(session.chars)
    val turnsList = splitInt(session.pageTurns)
    val listenSecsList = splitInt(session.listenSeconds)
    val listenCharsList = splitInt(session.listenChars)
    val audioCharsList = splitInt(session.audioChars)

    return slices.mapIndexed { idx, (day, sStart, sEnd) ->
        val frac = (sEnd - sStart).coerceAtLeast(1L).toDouble() / totalSpan
        session.copy(
            id = if (idx == 0) session.id else "${session.id}_d$day",
            dayEpoch = day,
            startedMs = sStart,
            endedMs = sEnd,
            seconds = secsList[idx],
            chars = charsList[idx],
            pageTurns = turnsList[idx],
            listenSeconds = listenSecsList[idx],
            listenChars = listenCharsList[idx],
            audioSeconds = session.audioSeconds * frac,
            audioChars = audioCharsList[idx],
            startProgress = if (idx == 0) session.startProgress else null,
            endProgress = if (idx == slices.lastIndex) session.endProgress else null,
        )
    }
}
