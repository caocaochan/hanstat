package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import java.time.LocalDate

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

/** Counts Chinese Han characters or Korean Hangul syllables, matching desktop's `tree::counted`. */
internal fun countReadingChars(text: String, korean: Boolean): Int {
    var count = 0
    var i = 0
    while (i < text.length) {
        val cp = text.codePointAt(i)
        if (korean) {
            if (cp in 0xAC00..0xD7A3 || cp in 0x1100..0x1112) count++
        } else {
            if (cp in 0x4E00..0x9FFF || cp in 0x3400..0x4DBF || cp in 0xF900..0xFAFF ||
                cp in 0x20000..0x323AF) {
                count++
            }
        }
        i += Character.charCount(cp)
    }
    return count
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

/** The desktop's lookup key: Chinese folded to Simplified, Korean apart. */
internal fun lookupKey(word: String, korean: Boolean): String {
    val w = word.trim()
    if (w.isEmpty()) return ""
    return if (korean) "\u0000ko:$w" else io.github.caocaochan.hanstat.readerbridge.foldChineseT2s(w)
}

/** SQLite-backed reading session tracker with stable UUID session IDs for idempotent sync. */
internal class ReadingStatsStore(context: Context, name: String = "reading_stats.db") :
    SQLiteOpenHelper(context.applicationContext, name, null, 3) {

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
                audio_chars INTEGER NOT NULL DEFAULT 0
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
        val db = writableDatabase
        var changed = 0
        db.beginTransaction()
        try {
            for (l in incoming) {
                val key = lookupKey(l.word, l.korean)
                if (key.isEmpty() || l.count <= 0) continue
                val cur = lookupOf(key)
                val newer = cur == null || l.last > cur.lastS
                val first = when {
                    cur == null || cur.firstS == 0L -> l.first
                    l.first == 0L -> cur.firstS
                    else -> minOf(cur.firstS, l.first)
                }
                val next = LookedUpWord(
                    key = key,
                    word = if (newer) l.word else cur!!.word,
                    book = if (newer) l.book else cur!!.book,
                    korean = l.korean,
                    count = maxOf(cur?.count ?: 0, l.count),
                    firstS = first,
                    lastS = maxOf(cur?.lastS ?: 0L, l.last),
                )
                if (next == cur) continue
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

    /** Idempotently and monotonically merges synced sessions inside one SQLite transaction. */
    fun mergeSessions(sessions: List<ReadingSessionRecord>): Int {
        if (sessions.isEmpty()) return 0
        val db = writableDatabase
        var applied = 0
        db.beginTransaction()
        try {
            for (session in sessions) {
                if (session.seconds <= 0 && session.chars <= 0 && session.pageTurns <= 0 &&
                    session.listenSeconds <= 0 && session.listenChars <= 0 && session.audioChars <= 0) continue
                val existing = db.rawQuery(
                    "SELECT book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars FROM sessions WHERE id = ?",
                    arrayOf(session.id),
                ).use { c ->
                    if (c.moveToFirst()) {
                        ReadingSessionRecord(
                            id = session.id,
                            bookId = session.bookId,
                            bookTitle = c.getString(0),
                            korean = c.getInt(1) != 0,
                            dayEpoch = c.getLong(2),
                            startedMs = c.getLong(3),
                            endedMs = c.getLong(4),
                            seconds = c.getInt(5),
                            chars = c.getInt(6),
                            pageTurns = c.getInt(7),
                            listenSeconds = c.getInt(8),
                            listenChars = c.getInt(9),
                            audioSeconds = c.getDouble(10),
                            audioChars = c.getInt(11),
                        )
                    } else null
                }
                if (existing == null) {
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
                    }
                    db.insertWithOnConflict("sessions", null, values, SQLiteDatabase.CONFLICT_REPLACE)
                    applied++
                } else {
                    val mergedTitle = existing.bookTitle.ifBlank { session.bookTitle }
                    val mergedKorean = existing.korean || session.korean
                    val mergedStart = when {
                        existing.startedMs <= 0L -> session.startedMs
                        session.startedMs <= 0L -> existing.startedMs
                        else -> minOf(existing.startedMs, session.startedMs)
                    }
                    val mergedEnd = maxOf(existing.endedMs, session.endedMs)
                    val mergedSecs = maxOf(existing.seconds, session.seconds.coerceAtLeast(0))
                    val mergedChars = maxOf(existing.chars, session.chars.coerceAtLeast(0))
                    val mergedTurns = maxOf(existing.pageTurns, session.pageTurns.coerceAtLeast(0))
                    val mergedListenSecs = maxOf(existing.listenSeconds, session.listenSeconds.coerceAtLeast(0))
                    val mergedListenChars = maxOf(existing.listenChars, session.listenChars.coerceAtLeast(0))
                    val mergedAudioSecs = maxOf(existing.audioSeconds, session.audioSeconds.coerceAtLeast(0.0))
                    val mergedAudioChars = maxOf(existing.audioChars, session.audioChars.coerceAtLeast(0))
                    val changed = mergedTitle != existing.bookTitle ||
                        mergedKorean != existing.korean ||
                        mergedStart != existing.startedMs ||
                        mergedEnd != existing.endedMs ||
                        mergedSecs != existing.seconds ||
                        mergedChars != existing.chars ||
                        mergedTurns != existing.pageTurns ||
                        mergedListenSecs != existing.listenSeconds ||
                        mergedListenChars != existing.listenChars ||
                        mergedAudioSecs > existing.audioSeconds + 0.05 ||
                        mergedAudioChars != existing.audioChars
                    if (changed) {
                        val values = ContentValues().apply {
                            put("book_title", mergedTitle)
                            put("korean", if (mergedKorean) 1 else 0)
                            put("started_ms", mergedStart)
                            put("ended_ms", mergedEnd)
                            put("seconds", mergedSecs)
                            put("chars", mergedChars)
                            put("page_turns", mergedTurns)
                            put("listen_secs", mergedListenSecs)
                            put("listen_chars", mergedListenChars)
                            put("audio_secs", mergedAudioSecs)
                            put("audio_chars", mergedAudioChars)
                        }
                        db.update("sessions", values, "id = ?", arrayOf(session.id))
                        applied++
                    }
                }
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

    fun dailyTotals(korean: Boolean, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> {
        val result = LinkedHashMap<Long, DailyReading>()
        val booksByDay = HashMap<Long, MutableList<BookDayReading>>()
        readableDatabase.rawQuery(
            """
            SELECT day_epoch, book_id, MAX(book_title), SUM(seconds), SUM(chars), SUM(page_turns),
                   SUM(listen_secs), SUM(listen_chars), SUM(audio_secs), SUM(audio_chars)
            FROM sessions
            WHERE korean = ? AND day_epoch >= ? AND day_epoch <= ?
            GROUP BY day_epoch, book_id
            ORDER BY day_epoch ASC, SUM(seconds) DESC
            """.trimIndent(),
            arrayOf(if (korean) "1" else "0", startEpoch.toString(), endEpoch.toString()),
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
                booksByDay.getOrPut(day, ::mutableListOf).add(BookDayReading(bookId, title, secs, chars))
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
    fun combinedDailyTotals(startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> {
        val result = LinkedHashMap<Long, DailyReading>()
        readableDatabase.rawQuery(
            """
            SELECT day_epoch, SUM(seconds), SUM(chars), SUM(page_turns),
                   SUM(listen_secs), SUM(listen_chars), SUM(audio_secs), SUM(audio_chars)
            FROM sessions
            WHERE day_epoch >= ? AND day_epoch <= ?
            GROUP BY day_epoch
            ORDER BY day_epoch ASC
            """.trimIndent(),
            arrayOf(startEpoch.toString(), endEpoch.toString()),
        ).use { cursor ->
            while (cursor.moveToNext()) {
                val day = cursor.getLong(0)
                result[day] = DailyReading(
                    dayEpoch = day,
                    seconds = cursor.getInt(1),
                    chars = cursor.getInt(2),
                    pageTurns = cursor.getInt(3),
                    listenSeconds = cursor.getInt(4),
                    listenChars = cursor.getInt(5),
                    audioSeconds = cursor.getDouble(6),
                    audioChars = cursor.getInt(7),
                )
            }
        }
        return result
    }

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
            "SELECT id, book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns, listen_secs, listen_chars, audio_secs, audio_chars FROM sessions ORDER BY started_ms ASC",
            null,
        ).use { cursor ->
            while (cursor.moveToNext()) {
                out.add(
                    ReadingSessionRecord(
                        id = cursor.getString(0),
                        bookId = cursor.getString(1),
                        bookTitle = cursor.getString(2),
                        korean = cursor.getInt(3) != 0,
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
                    ),
                )
            }
        }
        return out
    }
}

internal fun computeStreaks(daySeconds: Map<Long, Int>, todayEpoch: Long): Pair<Int, Int> {
    val activeDays = daySeconds.entries
        .filter { it.value >= DayReadStreakSeconds && it.key <= todayEpoch }
        .map { it.key }
        .sorted()
    if (activeDays.isEmpty()) return 0 to 0
    var longest = 0
    var run = 0
    var prev: Long? = null
    for (day in activeDays) {
        run = if (prev != null && day == prev + 1L) run + 1 else 1
        if (run > longest) longest = run
        prev = day
    }
    var current = 0
    var cursor = if ((daySeconds[todayEpoch] ?: 0) >= DayReadStreakSeconds) todayEpoch else todayEpoch - 1L
    while ((daySeconds[cursor] ?: 0) >= DayReadStreakSeconds) {
        current++
        cursor--
    }
    return current to longest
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

    val totalSpan = slices.sumOf { (it.third - it.second).coerceAtLeast(1L) }.toDouble()
    fun splitInt(total: Int): List<Int> {
        if (total <= 0) return List(slices.size) { 0 }
        val out = IntArray(slices.size)
        var assigned = 0
        for (i in 0 until slices.lastIndex) {
            val frac = (slices[i].third - slices[i].second).coerceAtLeast(1L).toDouble() / totalSpan
            val v = (total * frac).toInt().coerceAtMost(total - assigned)
            out[i] = v
            assigned += v
        }
        out[slices.lastIndex] = (total - assigned).coerceAtLeast(0)
        return out.toList()
    }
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
