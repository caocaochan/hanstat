package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import io.github.caocaochan.hanstat.readerbridge.statsComputeStreaks
import io.github.caocaochan.hanstat.readerbridge.statsCountChars
import io.github.caocaochan.hanstat.readerbridge.statsMergeSessionsJson
import io.github.caocaochan.hanstat.readerbridge.statsSplitProportional
import io.github.caocaochan.hanstat.readerbridge.syncMergeLookupsJson
import java.time.LocalDate
import kotlin.math.roundToLong
import org.json.JSONArray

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
) {
    val minutesToday: Int get() = secondsToday / 60

    fun effectiveSeconds(goalListening: Boolean): Int =
        if (goalListening) secondsToday + listenSecondsToday else secondsToday

    fun effectiveChars(goalListening: Boolean): Int =
        if (goalListening) charsToday + listenCharsToday else charsToday

    fun speedCpm(speedAudio: Boolean): Int? = if (speedAudio) {
        computeSpeedCpm(charsToday + audioCharsToday, secondsToday.toDouble() + audioSecondsToday)
    } else {
        computeSpeedCpm(charsToday, secondsToday.toDouble())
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

/** Counts Chinese Han, Korean Hangul, or Japanese chars via `hanstat_reading_core::stats::count_chars`. */
internal fun countReadingChars(text: String, korean: Boolean): Int =
    statsCountChars(text, korean).toInt()

internal fun countReadingChars(text: String, language: BookLanguage): Int {
    val code = when (language) {
        BookLanguage.Korean -> "ko"
        BookLanguage.Japanese -> "ja"
        else -> "zh"
    }
    return io.github.caocaochan.hanstat.readerbridge.statsCountCharsLang(text, code).toInt()
}

internal const val DayReadStreakSeconds = 60

internal data class LookedUpWord(
    val key: String,
    val word: String,
    val book: String,
    val korean: Boolean,
    val count: Int,
    val firstS: Long,
    val lastS: Long,
)

/** The desktop's lookup key: delegates to shared `hanstat_reading_core::lan::lookup_key_lang`. */
internal fun lookupKey(word: String, korean: Boolean): String =
    io.github.caocaochan.hanstat.readerbridge.syncLookupKey(word, if (korean) "ko" else "zh")

internal fun lookupKey(word: String, language: BookLanguage): String {
    val code = when (language) {
        BookLanguage.Korean -> "ko"
        BookLanguage.Japanese -> "ja"
        else -> "zh"
    }
    return io.github.caocaochan.hanstat.readerbridge.syncLookupKey(word, code)
}

/** SQLite-backed reading session tracker with stable UUID session IDs for idempotent sync. */
internal class ReadingStatsStore(context: Context, name: String = "reading_stats.db") :
    SQLiteOpenHelper(context.applicationContext, name, null, 4) {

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
                lang TEXT NOT NULL DEFAULT ''
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_day_lang ON sessions(korean, day_epoch)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_book ON sessions(book_id)")
        createLookups(db)
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) createLookups(db)
        if (oldVersion < 3) addAudioColumns(db)
        if (oldVersion < 4) addLangColumn(db)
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
                last_s INTEGER NOT NULL
            )
            """.trimIndent(),
        )
    }

    /** Count one lookup of [word] (as shown) under [key] (see [lookupKey]). */
    fun recordLookup(key: String, word: String, book: String, korean: Boolean, nowS: Long = System.currentTimeMillis() / 1000) {
        if (key.isEmpty()) return
        val db = writableDatabase
        db.beginTransaction()
        try {
            val updated = db.compileStatement(
                "UPDATE lookups SET count = count + 1, last_s = ?, word = ?, book = ? WHERE key = ?",
            ).apply {
                bindLong(1, nowS); bindString(2, word); bindString(3, book); bindString(4, key)
            }.executeUpdateDelete()
            if (updated == 0) {
                db.insert("lookups", null, ContentValues().apply {
                    put("key", key); put("word", word); put("book", book)
                    put("korean", if (korean) 1 else 0); put("count", 1)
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
            "SELECT key, word, book, korean, count, first_s, last_s FROM lookups WHERE key = ?", arrayOf(key),
        ).use { c -> if (c.moveToFirst()) c.toLookedUp() else null }

    /** Every looked-up word of one language, most looked up first. */
    fun lookups(korean: Boolean): List<LookedUpWord> =
        readableDatabase.rawQuery(
            "SELECT key, word, book, korean, count, first_s, last_s FROM lookups WHERE korean = ? ORDER BY count DESC, last_s DESC",
            arrayOf(if (korean) "1" else "0"),
        ).use { c -> buildList { while (c.moveToNext()) add(c.toLookedUp()) } }

    /** Every looked-up word, both languages (LAN sync). */
    fun allLookups(): List<LookedUpWord> =
        readableDatabase.rawQuery(
            "SELECT key, word, book, korean, count, first_s, last_s FROM lookups ORDER BY count DESC, last_s DESC", null,
        ).use { c -> buildList { while (c.moveToNext()) add(c.toLookedUp()) } }

    /**
     * Lookups from another device, merged per word as the desktop does (`reading_stats::merge_lookups`):
     * the larger count, the earliest first and the latest last lookup, so a repeated sync changes nothing.
     */
    fun mergeLookups(incoming: List<LanLookup>): Int {
        if (incoming.isEmpty()) return 0
        val existingByKey = LinkedHashMap<String, LookedUpWord>()
        val existingWire = JSONArray()
        for (l in incoming) {
            val key = lookupKey(l.word, l.korean)
            if (key.isEmpty() || l.count <= 0 || key in existingByKey) continue
            lookupOf(key)?.let { cur ->
                existingByKey[key] = cur
                existingWire.put(
                    LanLookup(
                        word = cur.word,
                        korean = cur.korean,
                        count = cur.count,
                        first = cur.firstS,
                        last = cur.lastS,
                        book = cur.book,
                    ).json(),
                )
            }
        }
        val incomingWire = JSONArray(incoming.map(LanLookup::json))
        val res = syncMergeLookupsJson(existingWire.toString(), incomingWire.toString())
        if (!res.changed) return 0
        val mergedArr = JSONArray(res.json)
        val db = writableDatabase
        var changed = 0
        db.beginTransaction()
        try {
            for (i in 0 until mergedArr.length()) {
                val o = mergedArr.getJSONObject(i)
                val word = o.optString("word")
                val korean = o.optBoolean("korean", false)
                val key = lookupKey(word, korean)
                if (key.isEmpty()) continue
                val next = LookedUpWord(
                    key = key,
                    word = word,
                    book = o.optString("book", ""),
                    korean = korean,
                    count = o.optInt("count", 0),
                    firstS = o.optLong("first", 0L),
                    lastS = o.optLong("last", 0L),
                )
                if (next == existingByKey[key]) continue
                db.insertWithOnConflict("lookups", null, ContentValues().apply {
                    put("key", key); put("word", next.word); put("book", next.book)
                    put("korean", if (next.korean) 1 else 0); put("count", next.count)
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

    fun forgetLookup(key: String) {
        writableDatabase.delete("lookups", "key = ?", arrayOf(key))
        lookupCountCache.remove(key)
    }

    private fun android.database.Cursor.toLookedUp() = LookedUpWord(
        key = getString(0), word = getString(1), book = getString(2), korean = getInt(3) != 0,
        count = getInt(4), firstS = getLong(5), lastS = getLong(6),
    )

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

    fun deleteSession(sessionId: String) {
        writableDatabase.delete("sessions", "id = ? OR id LIKE ?", arrayOf(sessionId, "${sessionId}_d%"))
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
            korean = s.korean,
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
        ).json()
        for (session in sessions) {
            incomingWire.put(toWire(session))
            if (session.id in existingById) continue
            db.rawQuery(
                "SELECT book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars FROM sessions WHERE id = ?",
                arrayOf(session.id),
            ).use { c ->
                if (c.moveToFirst()) {
                    val rec = ReadingSessionRecord(
                        id = session.id,
                        bookId = c.getString(0),
                        bookTitle = c.getString(1),
                        korean = c.getInt(2) != 0,
                        dayEpoch = c.getLong(3),
                        startedMs = c.getLong(4),
                        endedMs = c.getLong(5),
                        seconds = c.getInt(6),
                        chars = c.getInt(7),
                        pageTurns = c.getInt(8),
                        listenSeconds = c.getInt(9),
                        listenChars = c.getInt(10),
                        audioSeconds = c.getDouble(11),
                        audioChars = c.getInt(12),
                    )
                    existingById[session.id] = rec
                    existingWire.put(toWire(rec))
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
                val next = ReadingSessionRecord(
                    id = id,
                    bookId = o.getString("book_id"),
                    bookTitle = o.optString("book_title", ""),
                    korean = o.optBoolean("korean", false),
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
                )
                val prev = existingById[id]
                val changed = prev == null ||
                    next.bookTitle != prev.bookTitle ||
                    next.korean != prev.korean ||
                    next.startedMs != prev.startedMs ||
                    next.endedMs != prev.endedMs ||
                    next.seconds != prev.seconds ||
                    next.chars != prev.chars ||
                    next.pageTurns != prev.pageTurns ||
                    next.listenSeconds != prev.listenSeconds ||
                    next.listenChars != prev.listenChars ||
                    next.audioSeconds > prev.audioSeconds + 0.05 ||
                    next.audioChars != prev.audioChars
                if (!changed) continue
                val values = ContentValues().apply {
                    put("id", next.id)
                    put("book_id", next.bookId)
                    put("book_title", next.bookTitle)
                    put("korean", if (next.korean) 1 else 0)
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

    fun todaySummary(
        todayEpoch: Long = LocalDate.now().toEpochDay(),
        goalListening: Boolean = false,
    ): TodayReadingSummary {
        var secondsToday = 0
        var charsToday = 0
        var listenSecondsToday = 0
        var listenCharsToday = 0
        var audioSecondsToday = 0.0
        var audioCharsToday = 0
        val daySeconds = HashMap<Long, Int>()
        readableDatabase.rawQuery(
            "SELECT day_epoch, SUM(seconds), SUM(chars), SUM(listen_secs), SUM(listen_chars), SUM(audio_secs), SUM(audio_chars) FROM sessions GROUP BY day_epoch",
            null,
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
        )
    }

    fun measuredSpeedCpm(
        korean: Boolean,
        speedAudio: Boolean,
        todayEpoch: Long = LocalDate.now().toEpochDay(),
    ): Int? {
        val cutoff = todayEpoch - 29L
        readableDatabase.rawQuery(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(audio_secs), 0.0), COALESCE(SUM(audio_chars), 0) FROM sessions WHERE korean = ? AND day_epoch >= ?",
            arrayOf(if (korean) "1" else "0", cutoff.toString()),
        ).use { c ->
            if (!c.moveToFirst()) return null
            val secs = c.getInt(0).toDouble() + if (speedAudio) c.getDouble(2) else 0.0
            val chars = c.getInt(1) + if (speedAudio) c.getInt(3) else 0
            return computeSpeedCpm(chars, secs, minSeconds = 60.0)
        }
    }

    fun languageTotals(
        korean: Boolean,
        speedAudio: Boolean,
        todayEpoch: Long = LocalDate.now().toEpochDay(),
    ): LanguageReadingTotals {
        val measured = measuredSpeedCpm(korean, speedAudio, todayEpoch)
        readableDatabase.rawQuery(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(listen_secs), 0), COALESCE(SUM(listen_chars), 0), COALESCE(SUM(audio_secs), 0.0), COALESCE(SUM(audio_chars), 0) FROM sessions WHERE korean = ?",
            arrayOf(if (korean) "1" else "0"),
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
            )
        }
    }

    fun dailyTotals(korean: Boolean?, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> =
        dailyTotalsForLang(
            when (korean) {
                null -> null
                true -> "ko"
                false -> "zh"
            },
            startEpoch,
            endEpoch,
        )

    fun dailyTotalsForLang(langCode: String?, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> {
        val result = LinkedHashMap<Long, DailyReading>()
        val booksByDay = HashMap<Long, MutableList<BookDayReading>>()
        val langWhere = when (langCode) {
            null -> ""
            "ja" -> "lang = 'ja' AND "
            "ko" -> "(lang = 'ko' OR (lang = '' AND korean = 1)) AND "
            else -> "(lang = 'zh' OR (lang = '' AND korean = 0)) AND "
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
            arrayOf(startEpoch.toString(), endEpoch.toString()),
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

    /** Combined daily totals across all languages (Chinese + Korean), for the Home year heatmap. */
    fun combinedDailyTotals(startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> =
        dailyTotals(null, startEpoch, endEpoch)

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

    fun allSessions(): List<ReadingSessionRecord> {
        val out = mutableListOf<ReadingSessionRecord>()
        readableDatabase.rawQuery(
            "SELECT id, book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars, lang FROM sessions ORDER BY started_ms ASC",
            null,
        ).use { cursor ->
            while (cursor.moveToNext()) {
                val isKo = cursor.getInt(3) != 0
                val rawLang = cursor.getString(14).orEmpty()
                out.add(
                    ReadingSessionRecord(
                        id = cursor.getString(0),
                        bookId = cursor.getString(1),
                        bookTitle = cursor.getString(2),
                        korean = isKo,
                        dayEpoch = cursor.getLong(4),
                        startedMs = cursor.getLong(5),
                        endedMs = cursor.getLong(6),
                        seconds = cursor.getInt(7),
                        chars = cursor.getInt(8),
                        pageTurns = cursor.getInt(9),
                        listenSeconds = cursor.getInt(10),
                        listenChars = cursor.getInt(11),
                        audioSeconds = cursor.getDouble(12),
                        audioChars = cursor.getInt(13),
                        lang = rawLang.ifBlank { if (isKo) "ko" else "zh" },
                    ),
                )
            }
        }
        return out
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
        java.time.Instant.ofEpochMilli(ms).atZone(zone).minusHours(hour).toLocalDate().toEpochDay()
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
        )
    }
}
