package io.github.caocaochan.hanstat

import android.content.Context
import androidx.core.content.edit
import java.time.Instant
import java.time.ZoneId

/**
 * Reading timer, goals, listening, and speed settings matching desktop
 * `src/reading_stats.rs::TrackerSettings` and `2026.12.09.01`.
 */
internal data class ReadingTrackerSettings(
    /** Daily time goal in minutes (0 = disabled, max 600). */
    val dailyGoalMinutes: Int = 25,
    /** Daily character/syllable goal (0 = disabled, max 200,000). */
    val dailyGoalChars: Int = 0,
    /** Minutes without interaction before the reading timer pauses (1..60). */
    val idleMinutes: Int = 3,
    /** Local hour (0..23) when a new reading day begins (default 04:00, matching desktop). */
    val dayStartHour: Int = 4,
    /** Start timing automatically when a book opens; false = start manually. */
    val autoStartTimer: Boolean = true,
    /** Count Read Aloud listening time/chars toward daily goals and reading totals. */
    val goalListening: Boolean = false,
    /** Include completed Read Aloud sentences (chars & audio duration at playback speed) in reading speed. */
    val speedAudio: Boolean = false,
    /** Optional manual Chinese reading speed in chars/min (0 = use 30-day measured speed). */
    val manualChineseCpm: Int = 0,
    /** Optional manual Korean reading speed in syllables/min (0 = use 30-day measured speed). */
    val manualKoreanCpm: Int = 0,
) {
    fun manualCpm(korean: Boolean): Int = if (korean) manualKoreanCpm else manualChineseCpm
}

/**
 * Customizable reader bottom-bar items matching desktop `src/reader/mod.rs::BottomBarSettings`.
 */
internal data class ReaderBottomBarSettings(
    val pageNumber: Boolean = true,
    val goalBar: Boolean = true,
    val sessionTime: Boolean = false,
    val sessionChars: Boolean = false,
    val sessionSpeed: Boolean = false,
    val chapterTimeLeft: Boolean = false,
    val bookTimeLeft: Boolean = false,
    val chapterChars: Boolean = false,
    val bookChars: Boolean = false,
    val chapterPercent: Boolean = false,
    val bookPercent: Boolean = false,
)

internal class ReadingTrackerSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun load(): ReadingTrackerSettings = ReadingTrackerSettings(
        dailyGoalMinutes = prefs.getInt("reading_goal_minutes", 25).coerceIn(0, 600),
        dailyGoalChars = prefs.getInt("reading_goal_chars", 0).coerceIn(0, 200_000),
        idleMinutes = prefs.getInt("tracker_idle_minutes", 3).coerceIn(1, 60),
        dayStartHour = prefs.getInt("tracker_day_start_hour", 4).coerceIn(0, 23),
        autoStartTimer = prefs.getBoolean("tracker_auto_start", true),
        goalListening = prefs.getBoolean("tracker_goal_listening", false),
        speedAudio = prefs.getBoolean("tracker_speed_audio", false),
        manualChineseCpm = prefs.getInt("manual_cpm_zh", 0).coerceIn(0, 5_000),
        manualKoreanCpm = prefs.getInt("manual_cpm_ko", 0).coerceIn(0, 5_000),
    )

    fun save(settings: ReadingTrackerSettings) {
        prefs.edit {
            putInt("reading_goal_minutes", settings.dailyGoalMinutes.coerceIn(0, 600))
            putInt("reading_goal_chars", settings.dailyGoalChars.coerceIn(0, 200_000))
            putInt("tracker_idle_minutes", settings.idleMinutes.coerceIn(1, 60))
            putInt("tracker_day_start_hour", settings.dayStartHour.coerceIn(0, 23))
            putBoolean("tracker_auto_start", settings.autoStartTimer)
            putBoolean("tracker_goal_listening", settings.goalListening)
            putBoolean("tracker_speed_audio", settings.speedAudio)
            putInt("manual_cpm_zh", settings.manualChineseCpm.coerceIn(0, 5_000))
            putInt("manual_cpm_ko", settings.manualKoreanCpm.coerceIn(0, 5_000))
        }
    }

    fun loadBottomBar(): ReaderBottomBarSettings = ReaderBottomBarSettings(
        pageNumber = prefs.getBoolean("bar_page_number", true),
        goalBar = prefs.getBoolean("bar_goal_bar", true),
        sessionTime = prefs.getBoolean("bar_session_time", false),
        sessionChars = prefs.getBoolean("bar_session_chars", false),
        sessionSpeed = prefs.getBoolean("bar_session_speed", false),
        chapterTimeLeft = prefs.getBoolean("bar_chapter_time_left", false),
        bookTimeLeft = prefs.getBoolean("bar_book_time_left", false),
        chapterChars = prefs.getBoolean("bar_chapter_chars", false),
        bookChars = prefs.getBoolean("bar_book_chars", false),
        chapterPercent = prefs.getBoolean("bar_chapter_percent", false),
        bookPercent = prefs.getBoolean("bar_book_percent", false),
    )

    fun saveBottomBar(bar: ReaderBottomBarSettings) {
        prefs.edit {
            putBoolean("bar_page_number", bar.pageNumber)
            putBoolean("bar_goal_bar", bar.goalBar)
            putBoolean("bar_session_time", bar.sessionTime)
            putBoolean("bar_session_chars", bar.sessionChars)
            putBoolean("bar_session_speed", bar.sessionSpeed)
            putBoolean("bar_chapter_time_left", bar.chapterTimeLeft)
            putBoolean("bar_book_time_left", bar.bookTimeLeft)
            putBoolean("bar_chapter_chars", bar.chapterChars)
            putBoolean("bar_book_chars", bar.bookChars)
            putBoolean("bar_chapter_percent", bar.chapterPercent)
            putBoolean("bar_book_percent", bar.bookPercent)
        }
    }
}

/**
 * Logical reading day epoch matching desktop `reading_stats::local_day(now, day_start_hour)`:
 * times before [dayStartHour]:00 belong to the previous calendar day.
 */
internal fun localReadingDayEpoch(
    dayStartHour: Int = 4,
    nowMs: Long = System.currentTimeMillis(),
    zone: ZoneId = ZoneId.systemDefault(),
): Long {
    val zoned = Instant.ofEpochMilli(nowMs).atZone(zone)
    val shifted = zoned.minusHours(dayStartHour.coerceIn(0, 23).toLong())
    return shifted.toLocalDate().toEpochDay()
}

internal fun formatMinutesShort(seconds: Int): String {
    val s = seconds.coerceAtLeast(0)
    return when {
        s < 60 -> "<1m"
        s < 3600 -> "${(s + 30) / 60}m"
        else -> "${s / 3600}h ${((s % 3600) + 30) / 60}m"
    }
}

internal fun computeSpeedCpm(chars: Int, seconds: Double, minSeconds: Double = 15.0): Int? {
    if (chars <= 0 || seconds < minSeconds) return null
    return ((chars.toDouble() * 60.0) / seconds).toInt().takeIf { it > 0 }
}
