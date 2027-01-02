package io.github.caocaochan.hanstat

import android.content.Context
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.NativeReadingTimer
import io.github.caocaochan.hanstat.readerbridge.langDefaultSpeed
import io.github.caocaochan.hanstat.readerbridge.statsGoalProgress
import io.github.caocaochan.hanstat.readerbridge.statsSpeedCpm
import java.time.Instant
import java.time.ZoneId
import org.json.JSONArray
import org.json.JSONObject

/** As on desktop, all enabled targets must be reached. A disabled goal never earns a goal day. */
internal fun dailyGoalProgress(seconds: Int, chars: Int, goalMinutes: Int, goalChars: Int = 0): Float =
    statsGoalProgress(
        seconds.coerceAtLeast(0).toULong(),
        chars.coerceAtLeast(0).toULong(),
        goalMinutes.coerceAtLeast(0).toUInt(),
        goalChars.coerceAtLeast(0).toULong(),
    )

/** A dated daily goal change so past days keep the goal that was active on that date. */
internal data class GoalHistoryEntry(
    val fromDay: Long,
    val minutes: Int,
    val chars: Int,
    val updatedAt: Long = 0L,
)

/**
 * Reading timer, goals, listening, and speed settings matching desktop
 * `src/reading_stats.rs::TrackerSettings` and `2026.12.09.01`.
 */
internal data class ReadingTrackerSettings(
    /** Daily time goal in minutes (0 = disabled, max 600). */
    val dailyGoalMinutes: Int = 25,
    /** Daily character/syllable goal (0 = disabled, max 200,000). */
    val dailyGoalChars: Int = 0,
    /** Minutes without interaction before the reading timer pauses (`0` = off, max `60`). */
    val idleMinutes: Int = 10,
    /** Local hour (0..23) when a new reading day begins (default 04:00, matching desktop). */
    val dayStartHour: Int = 4,
    /** First day of the week (`0 = Monday .. 6 = Sunday`, matching desktop). */
    val weekStartDay: Int = 0,
    /** Start timing automatically when a book opens; false = start manually. */
    val autoStartTimer: Boolean = true,
    /** Count Read Aloud listening time/chars toward daily goals and reading totals. */
    val goalListening: Boolean = false,
    /** Include completed Read Aloud sentences (chars & audio duration at playback speed) in reading speed. */
    val speedAudio: Boolean = false,
    /** Show the reading session summary popup when stopping tracking or leaving the reader after > 5 min. */
    val sessionSummaryPopup: Boolean = true,
    /** Max gap in minutes to merge consecutive sessions of the same book (`0` = off, default `15`, max `120`). */
    val sessionMergeGapMinutes: Int = 15,
    /** Optional break reminders during reading. */
    val remindOn: Boolean = false,
    /** Speak reminders aloud when a mascot is enabled. */
    val remindAloud: Boolean = true,
    /** Selected reminder cat icon set (`ginger`, `tuxedo`, `calico`). */
    val remindCat: String = "ginger",
    val remindEyesOn: Boolean = true,
    val remindEyesMins: Int = 20,
    val remindPostureOn: Boolean = true,
    val remindPostureMins: Int = 30,
    val remindWaterOn: Boolean = true,
    val remindWaterMins: Int = 60,
    /** Optional manual Chinese reading speed in chars/min (0 = use 30-day measured speed). */
    val manualChineseCpm: Int = 0,
    /** Optional manual Korean reading speed in syllables/min (0 = use 30-day measured speed). */
    val manualKoreanCpm: Int = 0,
    /** Optional manual Japanese reading speed in chars/min (0 = use 30-day measured speed). */
    val manualJapaneseCpm: Int = 0,
    /** Optional manual English reading speed in words/min (0 = use 30-day measured speed). */
    val manualEnglishWpm: Int = 0,
    /** Optional manual German reading speed in words/min (0 = use 30-day measured speed). */
    val manualGermanWpm: Int = 0,
    /** Optional manual French reading speed in words/min (0 = use 30-day measured speed). */
    val manualFrenchWpm: Int = 0,
    /** Optional manual Spanish reading speed in words/min (0 = use 30-day measured speed). */
    val manualSpanishWpm: Int = 0,
    /** Optional manual Indonesian reading speed in words/min (0 = use 30-day measured speed). */
    val manualIndonesianWpm: Int = 0,
    /** Historical dated goal changes (`fromDay` epoch day ascending). */
    val goalHistory: List<GoalHistoryEntry> = emptyList(),
) {
    fun manualCpm(language: BookLanguage): Int = when (language) {
        BookLanguage.Korean -> manualKoreanCpm
        BookLanguage.Japanese -> manualJapaneseCpm
        BookLanguage.English -> manualEnglishWpm
        BookLanguage.German -> manualGermanWpm
        BookLanguage.French -> manualFrenchWpm
        BookLanguage.Spanish -> manualSpanishWpm
        BookLanguage.Indonesian -> manualIndonesianWpm
        BookLanguage.Simplified, BookLanguage.Traditional -> manualChineseCpm
    }

    fun fallbackSpeed(language: BookLanguage): Int =
        langDefaultSpeed(language.tag.substringBefore('-')).toInt().coerceAtLeast(30)

    /** Returns `(goalMinutes, goalChars)` active on [dayEpoch], respecting historical goal changes. */
    fun goalForDay(dayEpoch: Long): Pair<Int, Int> {
        if (goalHistory.isEmpty()) return dailyGoalMinutes to dailyGoalChars
        val match = goalHistory.lastOrNull { it.fromDay <= dayEpoch }
        return if (match != null) match.minutes to match.chars else dailyGoalMinutes to dailyGoalChars
    }

    /** Record a dated goal change effective [todayEpoch] when minutes or chars changed from [previous]. */
    fun withRecordedGoalChange(todayEpoch: Long, previous: ReadingTrackerSettings): ReadingTrackerSettings {
        if (dailyGoalMinutes == previous.dailyGoalMinutes && dailyGoalChars == previous.dailyGoalChars) {
            return copy(goalHistory = previous.goalHistory)
        }
        val base = previous.goalHistory.toMutableList()
        if (base.isEmpty()) {
            base += GoalHistoryEntry(0L, previous.dailyGoalMinutes, previous.dailyGoalChars)
        }
        val existingIdx = base.indexOfLast { it.fromDay == todayEpoch }
        val prior = base.getOrNull(existingIdx)?.updatedAt ?: 0L
        val entry = GoalHistoryEntry(todayEpoch, dailyGoalMinutes, dailyGoalChars, maxOf(System.currentTimeMillis(), prior + 1))
        if (existingIdx >= 0) base[existingIdx] = entry else base += entry
        return copy(goalHistory = base.sortedBy { it.fromDay })
    }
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

internal fun ReadingTrackerSettings.syncSpeeds(): JSONObject {
    val speeds = JSONObject()
    val cleared = JSONArray()
    fun record(key: String, value: Int) {
        if (value > 0) speeds.put(key, value) else cleared.put(key)
    }
    record("zh", manualChineseCpm)
    record("ko", manualKoreanCpm)
    record("ja", manualJapaneseCpm)
    record("en", manualEnglishWpm)
    record("de", manualGermanWpm)
    record("fr", manualFrenchWpm)
    record("es", manualSpanishWpm)
    record("id", manualIndonesianWpm)
    return JSONObject().put("speeds", speeds).put("cleared_speeds", cleared)
}

internal fun ReadingTrackerSettings.withSyncedSpeeds(incoming: JSONObject): ReadingTrackerSettings {
    // All-auto snapshots omit speeds entirely. Missing tags in older snapshots are untouched.
    val speeds = incoming.optJSONObject("speeds") ?: JSONObject()
    val cleared = incoming.optJSONArray("cleared_speeds") ?: JSONArray()
    fun sp(key: String, fallback: Int): Int {
        val current = if ((0 until cleared.length()).any { cleared.optString(it) == key }) 0 else fallback
        return speeds.optInt(key, current).coerceIn(0, 5_000)
    }
    return copy(
        manualChineseCpm = sp("zh", manualChineseCpm),
        manualKoreanCpm = sp("ko", manualKoreanCpm),
        manualJapaneseCpm = sp("ja", manualJapaneseCpm),
        manualEnglishWpm = sp("en", manualEnglishWpm),
        manualGermanWpm = sp("de", manualGermanWpm),
        manualFrenchWpm = sp("fr", manualFrenchWpm),
        manualSpanishWpm = sp("es", manualSpanishWpm),
        manualIndonesianWpm = sp("id", manualIndonesianWpm),
    )
}

internal class ReadingTrackerSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun load(): ReadingTrackerSettings {
        val rawHistory = prefs.getString("tracker_goal_history", null)
        val history = runCatching {
            if (rawHistory.isNullOrBlank()) emptyList()
            else {
                val arr = JSONArray(rawHistory)
                buildList(arr.length()) {
                    for (i in 0 until arr.length()) {
                        val o = arr.optJSONObject(i) ?: continue
                        add(
                            GoalHistoryEntry(
                                fromDay = o.optLong("fromDay", 0L),
                                minutes = o.optInt("minutes", 0).coerceIn(0, 600),
                                chars = o.optInt("chars", 0).coerceIn(0, 200_000),
                                updatedAt = o.optLong("updatedAt", 0L).coerceAtLeast(0L),
                            ),
                        )
                    }
                }.sortedBy { it.fromDay }
            }
        }.getOrDefault(emptyList())
        return ReadingTrackerSettings(
            dailyGoalMinutes = prefs.getInt("reading_goal_minutes", 25).coerceIn(0, 600),
            dailyGoalChars = prefs.getInt("reading_goal_chars", 0).coerceIn(0, 200_000),
            idleMinutes = prefs.getInt("tracker_idle_minutes", 10).coerceIn(0, 60),
            dayStartHour = prefs.getInt("tracker_day_start_hour", 4).coerceIn(0, 23),
            weekStartDay = prefs.getInt("tracker_week_start_day", 0).coerceIn(0, 6),
            autoStartTimer = prefs.getBoolean("tracker_auto_start", true),
            goalListening = prefs.getBoolean("tracker_goal_listening", false),
            speedAudio = prefs.getBoolean("tracker_speed_audio", false),
            sessionSummaryPopup = prefs.getBoolean("tracker_session_summary_popup", true),
            sessionMergeGapMinutes = prefs.getInt("tracker_session_merge_gap_minutes", 15).coerceIn(0, 120),
            remindOn = prefs.getBoolean("remind_on", false),
            remindAloud = prefs.getBoolean("remind_aloud", true),
            remindCat = canonicalReminderCatId(prefs.getString("remind_cat", null)),
            remindEyesOn = prefs.getBoolean("remind_eyes_on", true),
            remindEyesMins = prefs.getInt("remind_eyes_mins", 20).coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES),
            remindPostureOn = prefs.getBoolean("remind_posture_on", true),
            remindPostureMins = prefs.getInt("remind_posture_mins", 30).coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES),
            remindWaterOn = prefs.getBoolean("remind_water_on", true),
            remindWaterMins = prefs.getInt("remind_water_mins", 60).coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES),
            manualChineseCpm = prefs.getInt("manual_cpm_zh", 0).coerceIn(0, 5_000),
            manualKoreanCpm = prefs.getInt("manual_cpm_ko", 0).coerceIn(0, 5_000),
            manualJapaneseCpm = prefs.getInt("manual_cpm_ja", 0).coerceIn(0, 5_000),
            manualEnglishWpm = prefs.getInt("manual_wpm_en", 0).coerceIn(0, 5_000),
            manualGermanWpm = prefs.getInt("manual_wpm_de", 0).coerceIn(0, 5_000),
            manualFrenchWpm = prefs.getInt("manual_wpm_fr", 0).coerceIn(0, 5_000),
            manualSpanishWpm = prefs.getInt("manual_wpm_es", 0).coerceIn(0, 5_000),
            manualIndonesianWpm = prefs.getInt("manual_wpm_id", 0).coerceIn(0, 5_000),
            goalHistory = history,
        )
    }

    fun save(settings: ReadingTrackerSettings) {
        val histJson = JSONArray().apply {
            settings.goalHistory.sortedBy { it.fromDay }.forEach { e ->
                put(
                    JSONObject()
                        .put("fromDay", e.fromDay)
                        .put("minutes", e.minutes.coerceIn(0, 600))
                        .put("chars", e.chars.coerceIn(0, 200_000))
                        .put("updatedAt", e.updatedAt),
                )
            }
        }.toString()
        prefs.edit {
            putInt("reading_goal_minutes", settings.dailyGoalMinutes.coerceIn(0, 600))
            putInt("reading_goal_chars", settings.dailyGoalChars.coerceIn(0, 200_000))
            putInt("tracker_idle_minutes", settings.idleMinutes.coerceIn(0, 60))
            putInt("tracker_day_start_hour", settings.dayStartHour.coerceIn(0, 23))
            putInt("tracker_week_start_day", settings.weekStartDay.coerceIn(0, 6))
            putBoolean("tracker_auto_start", settings.autoStartTimer)
            putBoolean("tracker_goal_listening", settings.goalListening)
            putBoolean("tracker_speed_audio", settings.speedAudio)
            putBoolean("tracker_session_summary_popup", settings.sessionSummaryPopup)
            putInt("tracker_session_merge_gap_minutes", settings.sessionMergeGapMinutes.coerceIn(0, 120))
            putBoolean("remind_on", settings.remindOn)
            putBoolean("remind_aloud", settings.remindAloud)
            putString("remind_cat", canonicalReminderCatId(settings.remindCat))
            putBoolean("remind_eyes_on", settings.remindEyesOn)
            putInt("remind_eyes_mins", settings.remindEyesMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES))
            putBoolean("remind_posture_on", settings.remindPostureOn)
            putInt("remind_posture_mins", settings.remindPostureMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES))
            putBoolean("remind_water_on", settings.remindWaterOn)
            putInt("remind_water_mins", settings.remindWaterMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES))
            putInt("manual_cpm_zh", settings.manualChineseCpm.coerceIn(0, 5_000))
            putInt("manual_cpm_ko", settings.manualKoreanCpm.coerceIn(0, 5_000))
            putInt("manual_cpm_ja", settings.manualJapaneseCpm.coerceIn(0, 5_000))
            putInt("manual_wpm_en", settings.manualEnglishWpm.coerceIn(0, 5_000))
            putInt("manual_wpm_de", settings.manualGermanWpm.coerceIn(0, 5_000))
            putInt("manual_wpm_fr", settings.manualFrenchWpm.coerceIn(0, 5_000))
            putInt("manual_wpm_es", settings.manualSpanishWpm.coerceIn(0, 5_000))
            putInt("manual_wpm_id", settings.manualIndonesianWpm.coerceIn(0, 5_000))
            putString("tracker_goal_history", histJson)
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
    // Subtract wall-clock hours. An elapsed-hour shift moves a 04:00 boundary on DST days.
    val shifted = zoned.toLocalDateTime().minusHours(dayStartHour.coerceIn(0, 23).toLong())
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
    if (chars <= 0) return null
    return statsSpeedCpm(chars.toULong(), seconds, minSeconds)?.toInt()
}

internal data class ReadingTimerTickResult(
    val seconds: Int,
    val trimmedNow: Boolean,
    val trimmedMs: Long,
    val idlePaused: Boolean,
    val idleElapsedMs: Long = 0L,
)

/**
 * Monotonic reading timer engine shared by [ReaderScreen] and JVM unit tests.
 * Uses Option A idle handling: when idle timeout elapses, pauses and rewinds ONLY
 * the exact milliseconds actually ticked since the last user interaction (never wall-clock
 * time across pauses/sleep/menus), matching desktop's `ReaderSessionTimer`.
 *
 * Because Android stops ticking on `ON_PAUSE` and calls [resumeClock] on `ON_RESUME`,
 * foreground ticks tolerate CPU-sleep / timer-throttling gaps shorter than `idleMinutes`
 * (e.g. Boox e-ink devices suspending the CPU between page turns) without dropping
 * active reading time.
 */
internal class ReadingTimerEngine(initialSeconds: Int = 0, nowMs: Long = 0L) {
    private val native = NativeReadingTimer(
        initialSeconds.coerceAtLeast(0).toUInt(),
        nowMs.coerceAtLeast(0L).toULong(),
    )

    val idlePaused: Boolean get() = native.idlePaused()

    val seconds: Int get() = native.seconds().toInt()

    fun noteInteraction(nowMs: Long) {
        native.noteInteraction(nowMs.coerceAtLeast(0L).toULong())
    }

    /**
     * Records user interaction while the foreground timer loop is actively running:
     * catches up any CPU-throttled reading time (or applies Option A idle trim if
     * `idleMinutes` elapsed), then clears idle state for continued reading.
     */
    fun noteInteractionWhileRunning(nowMs: Long, idleMinutes: Int): ReadingTimerTickResult {
        val res = native.noteInteractionWhileRunning(
            nowMs.coerceAtLeast(0L).toULong(),
            idleMinutes.coerceIn(0, 60).toUInt(),
        )
        return ReadingTimerTickResult(
            seconds = res.seconds.toInt(),
            trimmedNow = res.trimmedNow,
            trimmedMs = res.trimmedMs.toLong(),
            idlePaused = res.idlePaused,
            idleElapsedMs = res.idleElapsedMs.toLong(),
        )
    }

    /** Called when the active timer loop starts/resumes (e.g. closing a sheet, unpausing, ON_RESUME). */
    fun resumeClock(nowMs: Long) {
        native.resumeClock(nowMs.coerceAtLeast(0L).toULong())
    }

    fun reset(nowMs: Long) {
        native.reset(nowMs.coerceAtLeast(0L).toULong())
    }

    fun restoreSeconds(savedSeconds: Int, nowMs: Long) {
        native.restoreSeconds(
            savedSeconds.coerceAtLeast(0).toUInt(),
            nowMs.coerceAtLeast(0L).toULong(),
        )
    }

    fun tick(nowMs: Long, idleMinutes: Int): ReadingTimerTickResult {
        val res = native.tick(
            nowMs.coerceAtLeast(0L).toULong(),
            idleMinutes.coerceIn(0, 60).toUInt(),
        )
        return ReadingTimerTickResult(
            seconds = res.seconds.toInt(),
            trimmedNow = res.trimmedNow,
            trimmedMs = res.trimmedMs.toLong(),
            idlePaused = res.idlePaused,
            idleElapsedMs = res.idleElapsedMs.toLong(),
        )
    }
}
