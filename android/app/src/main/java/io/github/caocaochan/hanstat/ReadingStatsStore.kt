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
)

internal data class TodayReadingSummary(
    val secondsToday: Int = 0,
    val charsToday: Int = 0,
    val streakDays: Int = 0,
    val longestStreakDays: Int = 0,
) {
    val minutesToday: Int get() = secondsToday / 60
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
) {
    val minutes: Int get() = seconds / 60
}

internal data class BookReadingTotals(
    val seconds: Int = 0,
    val chars: Int = 0,
    val pageTurns: Int = 0,
    val sessions: Int = 0,
)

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

/** SQLite-backed reading session tracker with stable UUID session IDs for idempotent sync. */
internal class ReadingStatsStore(context: Context, name: String = "reading_stats.db") :
    SQLiteOpenHelper(context.applicationContext, name, null, 1) {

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
                page_turns INTEGER NOT NULL
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_day_lang ON sessions(korean, day_epoch)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_sessions_book ON sessions(book_id)")
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    fun upsertSession(session: ReadingSessionRecord) {
        if (session.seconds <= 0 && session.chars <= 0 && session.pageTurns <= 0) return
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
        }
        writableDatabase.insertWithOnConflict("sessions", null, values, SQLiteDatabase.CONFLICT_REPLACE)
    }

    /** Idempotently merges synced sessions inside one SQLite transaction. */
    fun mergeSessions(sessions: List<ReadingSessionRecord>): Int {
        if (sessions.isEmpty()) return 0
        val db = writableDatabase
        var applied = 0
        db.beginTransaction()
        try {
            for (session in sessions) {
                if (session.seconds <= 0 && session.chars <= 0 && session.pageTurns <= 0) continue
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

    fun todaySummary(todayEpoch: Long = LocalDate.now().toEpochDay()): TodayReadingSummary {
        var secondsToday = 0
        var charsToday = 0
        val daySeconds = HashMap<Long, Int>()
        readableDatabase.rawQuery(
            "SELECT day_epoch, SUM(seconds), SUM(chars) FROM sessions GROUP BY day_epoch",
            null,
        ).use { cursor ->
            while (cursor.moveToNext()) {
                val day = cursor.getLong(0)
                val secs = cursor.getInt(1)
                val chars = cursor.getInt(2)
                daySeconds[day] = secs
                if (day == todayEpoch) {
                    secondsToday = secs
                    charsToday = chars
                }
            }
        }
        val (current, longest) = computeStreaks(daySeconds, todayEpoch)
        return TodayReadingSummary(secondsToday, charsToday, current, longest)
    }

    fun dailyTotals(korean: Boolean, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> {
        val result = LinkedHashMap<Long, DailyReading>()
        val booksByDay = HashMap<Long, MutableList<BookDayReading>>()
        readableDatabase.rawQuery(
            """
            SELECT day_epoch, book_id, MAX(book_title), SUM(seconds), SUM(chars), SUM(page_turns)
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
                booksByDay.getOrPut(day, ::mutableListOf).add(BookDayReading(bookId, title, secs, chars))
                val prev = result[day] ?: DailyReading(day)
                result[day] = prev.copy(
                    seconds = prev.seconds + secs,
                    chars = prev.chars + chars,
                    pageTurns = prev.pageTurns + turns,
                )
            }
        }
        for ((day, list) in booksByDay) {
            result[day]?.let { result[day] = it.copy(books = list) }
        }
        return result
    }

    fun bookTotals(bookId: String): BookReadingTotals {
        readableDatabase.rawQuery(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(chars), 0), COALESCE(SUM(page_turns), 0), COUNT(*) FROM sessions WHERE book_id = ?",
            arrayOf(bookId),
        ).use { cursor ->
            if (!cursor.moveToFirst()) return BookReadingTotals()
            return BookReadingTotals(cursor.getInt(0), cursor.getInt(1), cursor.getInt(2), cursor.getInt(3))
        }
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
            "SELECT id, book_id, book_title, korean, day_epoch, started_ms, ended_ms, seconds, chars, page_turns FROM sessions ORDER BY started_ms ASC",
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
