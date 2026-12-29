package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.text.NumberFormat
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.TemporalAdjusters
import java.util.Locale

private enum class ActivityPeriod(val title: String) {
    Day("Day"),
    Week("Week"),
    Month("Month"),
    Year("Year"),
    AllTime("All time"),
}

private enum class ActivityChartMetric(val label: String) {
    Time("Time"),
    Characters("Characters"),
}

internal fun dailyGoalMet(
    record: DailyReading?,
    goalMinutes: Int,
    goalChars: Int = 0,
    goalListening: Boolean = false,
): Boolean {
    if (record == null) return false
    val secs = if (goalListening) record.seconds + record.listenSeconds else record.seconds
    val chars = (if (goalListening) record.chars + record.listenChars else record.chars) - record.manualChars
    return io.github.caocaochan.hanstat.readerbridge.statsGoalMet(
        secs.coerceAtLeast(0).toULong(),
        chars.coerceAtLeast(0).toULong(),
        goalMinutes.coerceAtLeast(0).toUInt(),
        goalChars.coerceAtLeast(0).toULong(),
    )
}

internal data class DailySpeedPoint(
    val dayEpoch: Long,
    val cpm: Int,
    val seconds: Int,
    val chars: Int,
)

/** Computes per-day reading speed (CPM) for days with at least 60 s of reading and > 0 characters. */
internal fun computeDailySpeedPoints(
    allTime: Map<Long, DailyReading>,
    speedAudio: Boolean = false,
): List<DailySpeedPoint> = allTime.entries
    .sortedBy { it.key }
    .mapNotNull { (dayEpoch, rec) ->
        val secs = rec.seconds.toDouble() + if (speedAudio) rec.audioSeconds else 0.0
        val chars = rec.chars + if (speedAudio) rec.audioChars else 0
        if (secs < 60.0 || chars <= 0) return@mapNotNull null
        val cpm = ((chars * 60.0) / secs).toInt().coerceAtLeast(1)
        DailySpeedPoint(dayEpoch, cpm, secs.toInt(), chars)
    }

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun ActivityPreview(
    goal: Int,
    statsVersion: Int,
    loadDailyTotals: suspend (String, Long, Long) -> Map<Long, DailyReading>,
    language: BookLanguage = BookLanguage.Simplified,
    onOpenBookById: ((String) -> Boolean)? = null,
    onOpenBookInReaderById: ((String) -> Boolean)? = null,
    onWholeDay: ((Long) -> Unit)? = null,
    readBooks: List<ReadBookRecord> = emptyList(),
    startedBooks: List<StartedBook> = emptyList(),
    dayStartHour: Int = 4,
    charGoal: Int = 0,
    goalListening: Boolean = false,
    speedAudio: Boolean = false,
    goalForDay: (Long) -> Pair<Int, Int> = { goal to charGoal },
    libraryBookIds: Set<String>? = null,
    syncActive: Boolean = false,
    onDeleteBookStats: ((String) -> Unit)? = null,
) {
    val p = LocalYedu.current
    val locale = LocalConfiguration.current.locales[0]
    val today = LocalDate.ofEpochDay(localReadingDayEpoch(dayStartHour))
    var period by rememberSaveable { mutableStateOf(ActivityPeriod.Week) }
    var metric by rememberSaveable { mutableStateOf(ActivityChartMetric.Time) }
    var selectedDay by rememberSaveable { mutableLongStateOf(today.toEpochDay()) }
    val day = LocalDate.ofEpochDay(selectedDay)
    val monday = day.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
    val month = YearMonth.from(day)
    val monthTitle = remember(locale) { DateTimeFormatter.ofPattern("LLLL yyyy", locale) }
    val dateTitle = remember(locale) { DateTimeFormatter.ofPattern("d MMM", locale) }
    val fullDayTitle = remember(locale) { DateTimeFormatter.ofPattern("EEE, d MMM yyyy", locale) }
    val currentPeriod = when (period) {
        ActivityPeriod.Day -> day == today
        ActivityPeriod.Week -> !monday.plusDays(7).isBefore(today.plusDays(1))
        ActivityPeriod.Month -> month == YearMonth.from(today)
        ActivityPeriod.Year -> day.year == today.year
        ActivityPeriod.AllTime -> true
    }
    fun move(step: Long) {
        val next = when (period) {
            ActivityPeriod.Day -> day.plusDays(step)
            ActivityPeriod.Week -> day.plusWeeks(step)
            ActivityPeriod.Month -> day.plusMonths(step)
            ActivityPeriod.Year -> day.plusYears(step)
            ActivityPeriod.AllTime -> today
        }
        selectedDay = minOf(next, today).toEpochDay()
    }
    val langCode = language.dictCode
    val allTime by produceState(emptyMap<Long, DailyReading>(), langCode, statsVersion, today) {
        value = loadDailyTotals(langCode, 0L, today.toEpochDay())
    }
    // Subtract the entire book's timed history before selecting a period.
    val totals = remember(allTime, readBooks, langCode, dayStartHour, goalListening, today) {
        val matchingBooks = readBooks.filter { it.lang == langCode }
        withDatedBooks(allTime, matchingBooks, dayStartHour, goalListening, today.toEpochDay())
    }
    val days = when (period) {
        ActivityPeriod.Day -> listOf(day)
        ActivityPeriod.Week -> (0L..6L).map(monday::plusDays)
        ActivityPeriod.Month -> (1..month.lengthOfMonth()).map(month::atDay)
        ActivityPeriod.Year -> List(day.lengthOfYear()) { LocalDate.ofYearDay(day.year, it + 1) }
        ActivityPeriod.AllTime -> totals.keys.sorted().map(LocalDate::ofEpochDay)
    }
    val minutesOf: (LocalDate) -> Int = { d ->
        val r = totals[d.toEpochDay()]
        if (r == null) 0 else (if (goalListening) r.seconds + r.listenSeconds else r.seconds) / 60
    }
    val charsOf: (LocalDate) -> Int = { d ->
        val r = totals[d.toEpochDay()]
        if (r == null) 0 else if (goalListening) r.chars + r.listenChars else r.chars
    }
    val metricValueOf: (LocalDate) -> Int = if (metric == ActivityChartMetric.Time) minutesOf else charsOf
    val totalSeconds = days.sumOf {
        val r = totals[it.toEpochDay()]
        if (r == null) 0 else if (goalListening) r.seconds + r.listenSeconds else r.seconds
    }
    val totalReadSeconds = days.sumOf { totals[it.toEpochDay()]?.seconds ?: 0 }
    val totalListenSeconds = days.sumOf { totals[it.toEpochDay()]?.listenSeconds ?: 0 }
    val manualChars = days.sumOf { totals[it.toEpochDay()]?.manualChars ?: 0 }
    val totalReadChars = days.sumOf { allTime[it.toEpochDay()]?.chars ?: 0 }
    val totalListenChars = days.sumOf { totals[it.toEpochDay()]?.listenChars ?: 0 }
    val totalAudioSeconds = days.sumOf { totals[it.toEpochDay()]?.audioSeconds ?: 0.0 }
    val totalAudioChars = days.sumOf { totals[it.toEpochDay()]?.audioChars ?: 0 }
    val total = totalSeconds / 60
    val totalChars = manualChars + totalReadChars + (if (goalListening) totalListenChars else 0)
    val numberFormat = NumberFormat.getIntegerInstance(locale)
    val timeLabel = when {
        totalSeconds in 1..59 -> "${totalSeconds} s"
        total < 60 -> "$total min"
        else -> "${total / 60} h ${total % 60} min"
    }
    val speedSeconds = totalReadSeconds.toDouble() + if (speedAudio) totalAudioSeconds else 0.0
    val speedChars = totalReadChars + if (speedAudio) totalAudioChars else 0
    val periodSpeed = if (speedSeconds >= 60.0 && speedChars > 0) ((speedChars * 60.0) / speedSeconds).toInt() else null
    PreviewPanel {
        // Metric and period on tidy single-line scrollable rows (language lives in the Top App Bar).
        ChipRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            ActivityChartMetric.entries.forEach { option ->
                val label = if (option == ActivityChartMetric.Characters) {
                    language.countUnitPlural.replaceFirstChar { it.uppercase() }
                } else {
                    option.label
                }
                FilterChip(metric == option, { metric = option }, { Text(label, maxLines = 1) })
            }
        }
        ChipRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            ActivityPeriod.entries.forEach { option ->
                FilterChip(period == option, { period = option }, { Text(option.title, maxLines = 1) })
            }
        }
        if (period != ActivityPeriod.AllTime) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                GlyphButton(Glyph.Previous, "Previous ${period.title.lowercase()}") { move(-1) }
                val label = when (period) {
                    ActivityPeriod.Day -> fullDayTitle.format(day)
                    ActivityPeriod.Week -> "${dateTitle.format(monday)} – ${dateTitle.format(monday.plusDays(6))}"
                    ActivityPeriod.Month -> monthTitle.format(day)
                    ActivityPeriod.Year -> day.year.toString()
                    ActivityPeriod.AllTime -> "All time"
                }
                Text(label, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                if (!currentPeriod) {
                    TextButton(onClick = { selectedDay = today.toEpochDay() }) { Text("Today") }
                }
                GlyphButton(Glyph.Next, "Next ${period.title.lowercase()}", enabled = !currentPeriod) { move(1) }
            }
        }
        val hasGoal = goal > 0 || charGoal > 0
        val dayEpochSet = remember(days) { days.mapTo(HashSet()) { it.toEpochDay() } }
        val periodTotals = remember(totals, period, dayEpochSet) {
            if (period == ActivityPeriod.AllTime) totals
            else totals.filterKeys { it in dayEpochSet }
        }
        val periodReadMap = remember(allTime, period, dayEpochSet) {
            if (period == ActivityPeriod.AllTime) allTime
            else allTime.filterKeys { it in dayEpochSet }
        }
        val readOnlySpeed = if (totalReadSeconds >= 60 && totalReadChars > 0) ((totalReadChars * 60.0) / totalReadSeconds).toInt() else null
        val audioOnlySpeed = if (totalAudioSeconds >= 60.0 && totalAudioChars > 0) ((totalAudioChars * 60.0) / totalAudioSeconds).toInt() else null
        val periodFinishedBooks = remember(readBooks, langCode, dayStartHour, period, dayEpochSet) {
            readBooks.filter { b ->
                b.lang == langCode && (period == ActivityPeriod.AllTime || run {
                    val ep = b.finished ?: b.markedAt.takeIf { it > 0L }?.let { localReadingDayEpoch(dayStartHour, it) }
                    ep != null && ep in dayEpochSet
                })
            }
        }
        val (curStreak, longestStreak) = remember(totals, goalListening, today) {
            val active = HashMap<Long, Int>()
            totals.forEach { (ep, r) ->
                val secs = if (goalListening) r.seconds + r.listenSeconds else r.seconds
                if (secs > 0) active[ep] = secs
            }
            computeStreaks(active, today.toEpochDay())
        }
        val goalStreak = remember(totals, goalListening, goalForDay, today) {
            if (!hasGoal) 0
            else {
                var cur = today
                var run = 0
                if (!dailyGoalMet(totals[cur.toEpochDay()], goalForDay(cur.toEpochDay()).first, goalForDay(cur.toEpochDay()).second, goalListening)) {
                    cur = cur.minusDays(1)
                }
                while (run < 3660) {
                    val (gMin, gChar) = goalForDay(cur.toEpochDay())
                    if (dailyGoalMet(totals[cur.toEpochDay()], gMin, gChar, goalListening)) {
                        run++
                        cur = cur.minusDays(1)
                    } else break
                }
                run
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Metric(timeLabel, "Time reading", Modifier.weight(1f))
            Metric(numberFormat.format(totalChars), language.countUnitPlural.replaceFirstChar { it.uppercase() }, Modifier.weight(1f))
            Metric(periodFinishedBooks.size.toString(), "Finished", Modifier.weight(1f), p.tealText)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            val speedText = when {
                readOnlySpeed != null && audioOnlySpeed != null -> "$readOnlySpeed / $audioOnlySpeed"
                periodSpeed != null -> "$periodSpeed/m"
                else -> "—"
            }
            val speedCaption = if (readOnlySpeed != null && audioOnlySpeed != null) "Read / Audio /m" else "Reading speed"
            Metric(speedText, speedCaption, Modifier.weight(1f), p.accentText)
            Metric("${curStreak}d (best ${longestStreak}d)", "Streak", Modifier.weight(1f))
            if (hasGoal) {
                Metric("${goalStreak}d", "Goal streak", Modifier.weight(1f), p.peach)
            } else {
                Metric(
                    days.count { d -> !d.isAfter(today) && heatLevel(totals[d.toEpochDay()], goalListening) > 0 }.toString(),
                    "Reading days",
                    Modifier.weight(1f),
                )
            }
        }
        if (manualChars > 0) {
            Text("${numberFormat.format(manualChars)} from marked books. Time, speed and goals use reader sessions.",
                color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        if (totalListenSeconds > 0 || totalAudioSeconds >= 1.0) {
            ListeningVsReadingCard(
                readSeconds = totalReadSeconds,
                readChars = totalReadChars,
                listenSeconds = totalListenSeconds,
                listenChars = totalListenChars,
                audioFollowSeconds = totalAudioSeconds.toInt(),
                numberFormat = numberFormat,
            )
        }
        when (period) {
            ActivityPeriod.Day -> {
                val rVal = if (metric == ActivityChartMetric.Characters) totalReadChars else totalReadSeconds / 60
                val lVal = if (metric == ActivityChartMetric.Characters) totalListenChars else totalListenSeconds / 60
                val maxDay = maxOf(rVal, lVal, 1)
                if (rVal > 0 || lVal > 0) {
                    YeduCard(verticalSpacing = 8.dp) {
                        Text("Day breakdown (Read vs Listen)", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.Bottom) {
                            listOf("Reading" to rVal to p.accent, "Listening" to lVal to p.teal).forEach { (pair, col) ->
                                val (lbl, v) = pair
                                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    Text(if (metric == ActivityChartMetric.Characters) formatCompactCount(v.toLong()) else "${v}m", style = MaterialTheme.typography.labelSmall, color = p.muted)
                                    Box(
                                        Modifier
                                            .fillMaxWidth()
                                            .height((72f * (v.toFloat() / maxDay.toFloat())).coerceAtLeast(4f).dp)
                                            .clip(RoundedCornerShape(topStart = 6.dp, topEnd = 6.dp))
                                            .background(col),
                                    )
                                    Text(lbl, style = MaterialTheme.typography.labelSmall, color = p.text)
                                }
                            }
                        }
                    }
                }
            }
            ActivityPeriod.Week -> ActivityWeek(days, day, today, metricValueOf, metric == ActivityChartMetric.Characters, language, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Month -> ActivityMonth(days, day, today, metricValueOf, metric == ActivityChartMetric.Characters, language, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Year -> {
                val months = remember(days, totals, metric, goalListening) {
                    days.groupBy { it.month }.entries.map { (m, dates) ->
                        Triple(m, dates, dates.sumOf(metricValueOf))
                    }
                }
                val maxMonthVal = months.maxOfOrNull { it.third }?.coerceAtLeast(1) ?: 1
                YeduCard(verticalSpacing = 8.dp) {
                    Text("${day.year} monthly breakdown (tap a month)", style = MaterialTheme.typography.titleSmall)
                    Row(Modifier.fillMaxWidth().height(110.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.Bottom) {
                        months.forEach { (m, dates, v) ->
                            val future = dates.first().isAfter(today)
                            val frac = (v.toFloat() / maxMonthVal.toFloat()).coerceIn(0f, 1f)
                            Column(
                                Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable(enabled = !future, role = Role.Button) {
                                        selectedDay = minOf(dates.first(), today).toEpochDay()
                                        period = ActivityPeriod.Month
                                    },
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.Bottom,
                            ) {
                                Box(
                                    Modifier
                                        .fillMaxWidth()
                                        .height((76f * frac).coerceAtLeast(if (v > 0) 4f else 2f).dp)
                                        .clip(RoundedCornerShape(topStart = 4.dp, topEnd = 4.dp))
                                        .background(if (v > 0) p.accent else p.border.soft(0.35f)),
                                )
                                Text(
                                    m.getDisplayName(TextStyle.NARROW, locale),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = if (future) p.muted.copy(alpha = 0.5f) else p.muted,
                                )
                            }
                        }
                    }
                }
                ActivityYearHeatmap(days, today, goal, charGoal, { d -> totals[d.toEpochDay()] }, dateTitle, goalListening, goalForDay) {
                    selectedDay = it.toEpochDay()
                    period = ActivityPeriod.Week
                }
                // Months as a compact 3-column grid (a long list pushed the year off screen).
                days.groupBy { it.month }.entries.chunked(3).forEach { row ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { (name, dates) ->
                            val future = dates.first().isAfter(today)
                            val sub = if (metric == ActivityChartMetric.Characters) {
                                formatCompactCount(dates.sumOf(charsOf).toLong()) + if (language.isLatin) " w" else " ch"
                            } else {
                                val minutes = dates.sumOf(minutesOf)
                                if (minutes < 60) "$minutes min" else "${minutes / 60} h ${minutes % 60} min"
                            }
                            Column(
                                Modifier.weight(1f).clip(RoundedCornerShape(10.dp))
                                    .tile(LocalYedu.current.surface.copy(alpha = if (future) .35f else .8f), RoundedCornerShape(10.dp))
                                    .clickable(enabled = !future, role = Role.Button) {
                                        selectedDay = minOf(dates.first(), today).toEpochDay()
                                        period = ActivityPeriod.Month
                                    }
                                    .padding(horizontal = 10.dp, vertical = 8.dp),
                            ) {
                                Text(
                                    name.getDisplayName(TextStyle.SHORT, locale),
                                    style = MaterialTheme.typography.titleSmall,
                                    color = if (future) LocalYedu.current.muted else LocalYedu.current.text,
                                )
                                Text(sub, color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
            ActivityPeriod.AllTime -> {
                val activeDays = totals.values.count { heatLevel(it, goalListening) > 0 }
                Text(
                    "$activeDays active reading day${if (activeDays == 1) "" else "s"} recorded",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
                val byYear = remember(totals, metric, goalListening) {
                    totals.entries
                        .groupBy { LocalDate.ofEpochDay(it.key).year }
                        .entries
                        .sortedBy { it.key }
                        .map { (yr, list) ->
                            val v = list.sumOf { (_, r) ->
                                if (metric == ActivityChartMetric.Characters) {
                                    if (goalListening) r.chars + r.listenChars else r.chars
                                } else {
                                    (if (goalListening) r.seconds + r.listenSeconds else r.seconds) / 60
                                }
                            }
                            yr to v
                        }
                }
                if (byYear.isNotEmpty()) {
                    val maxYr = byYear.maxOf { it.second }.coerceAtLeast(1)
                    YeduCard(verticalSpacing = 8.dp) {
                        Text("All-time by year (tap a year)", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                        Row(Modifier.fillMaxWidth().height(110.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
                            byYear.forEach { (yr, v) ->
                                val frac = (v.toFloat() / maxYr.toFloat()).coerceIn(0f, 1f)
                                Column(
                                    Modifier
                                        .weight(1f)
                                        .clip(RoundedCornerShape(6.dp))
                                        .clickable(role = Role.Button) {
                                            selectedDay = minOf(LocalDate.of(yr, 1, 1), today).toEpochDay()
                                            period = ActivityPeriod.Year
                                        },
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.Bottom,
                                ) {
                                    Text(
                                        if (metric == ActivityChartMetric.Characters) formatCompactCount(v.toLong()) else "${v / 60}h",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = p.muted,
                                        maxLines = 1,
                                    )
                                    Box(
                                        Modifier
                                            .fillMaxWidth()
                                            .height((68f * frac).coerceAtLeast(if (v > 0) 4f else 2f).dp)
                                            .clip(RoundedCornerShape(topStart = 5.dp, topEnd = 5.dp))
                                            .background(p.accent),
                                    )
                                    Text(yr.toString(), style = MaterialTheme.typography.labelSmall, color = p.text)
                                }
                            }
                        }
                    }
                }
            }
        }
        if (period != ActivityPeriod.Year) {
            val rolling52 = remember(today) {
                val start = today.minusWeeks(51).let { d -> d.minusDays((d.dayOfWeek.value - 1).toLong()) }
                val n = (java.time.temporal.ChronoUnit.DAYS.between(start, today).toInt() + 1).coerceAtLeast(1)
                List(n) { start.plusDays(it.toLong()) }
            }
            YeduCard(verticalSpacing = 8.dp) {
                Text("52-week reading calendar", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                ActivityYearHeatmap(rolling52, today, goal, charGoal, { d -> totals[d.toEpochDay()] }, dateTitle, goalListening, goalForDay) {
                    selectedDay = it.toEpochDay()
                    period = ActivityPeriod.Day
                }
            }
        }
        if (period == ActivityPeriod.Day || period == ActivityPeriod.Week || period == ActivityPeriod.Month) {
            val dayRecord = totals[day.toEpochDay()]
            val seconds = if (dayRecord == null) 0 else if (goalListening) dayRecord.seconds + dayRecord.listenSeconds else dayRecord.seconds
            val minutes = seconds / 60
            val chars = if (dayRecord == null) 0 else if (goalListening) dayRecord.chars + dayRecord.listenChars else dayRecord.chars
            val (dayGoal, dayCharGoal) = goalForDay(day.toEpochDay())
            val dayHasGoal = dayGoal > 0 || dayCharGoal > 0
            SectionHeading(day.format(DateTimeFormatter.ofPattern("EEEE, d MMMM", locale)), if (onWholeDay == null) null else "Whole day") {
                onWholeDay?.invoke(day.toEpochDay())
            }
            val summaryText = if (seconds == 0 && chars == 0) {
                "No reading recorded on this day"
            } else {
                val timePart = when {
                    dayGoal > 0 && seconds < 60 -> "$seconds s of $dayGoal min"
                    dayGoal > 0 -> "$minutes of $dayGoal min"
                    seconds < 60 -> "$seconds s"
                    else -> "$minutes min"
                }
                val unit = language.countUnitPlural
                val charPart = if (dayCharGoal > 0) {
                    "${numberFormat.format(chars)} of ${numberFormat.format(dayCharGoal)} $unit"
                } else {
                    "${numberFormat.format(chars)} $unit"
                }
                "$timePart · $charPart"
            }
            Text(summaryText, color = p.muted)
            if (dayHasGoal) {
                ProgressLine(dailyGoalProgress(seconds, chars - (dayRecord?.manualChars ?: 0), dayGoal, dayCharGoal), p.teal, Modifier.fillMaxWidth())
            }
            dayRecord?.books?.forEach { entry ->
                val secs = entry.seconds + if (goalListening) entry.listenSeconds else 0
                val count = entry.chars + if (goalListening) entry.listenChars else 0
                val entryTime = if (secs < 60) "$secs s" else "${secs / 60} min"
                val detail = "$entryTime · ${numberFormat.format(count)} ${language.countUnitPlural}"
                val inLibrary = libraryBookIds == null || entry.bookId in libraryBookIds
                val canOpen = onOpenBookById != null && inLibrary
                ActionRow(
                    title = entry.bookTitle,
                    detail = detail,
                    glyph = Glyph.Reader,
                    showChevron = canOpen,
                    onClick = if (canOpen) { { onOpenBookById.invoke(entry.bookId) } } else null,
                )
            }
        }
        CharactersOverTime(periodTotals, goalListening, language, today, locale, onOpenBookById)
        val speedPoints = remember(allTime, speedAudio, period, day) {
            val allPts = computeDailySpeedPoints(allTime, speedAudio)
            when (period) {
                ActivityPeriod.Week -> {
                    val start = day.minusDays((day.dayOfWeek.value - 1).toLong()).toEpochDay()
                    val end = start + 6
                    allPts.filter { it.dayEpoch in start..end }
                }
                ActivityPeriod.Month -> {
                    val start = day.withDayOfMonth(1).toEpochDay()
                    val end = day.withDayOfMonth(day.lengthOfMonth()).toEpochDay()
                    allPts.filter { it.dayEpoch in start..end }
                }
                ActivityPeriod.Year -> {
                    val start = day.withDayOfYear(1).toEpochDay()
                    val end = day.withDayOfYear(day.lengthOfYear()).toEpochDay()
                    allPts.filter { it.dayEpoch in start..end }
                }
                ActivityPeriod.Day, ActivityPeriod.AllTime -> allPts
            }
        }
        if (speedPoints.isNotEmpty()) {
            ReadingSpeedOverTime(speedPoints, language, locale)
        }
        val booksRead = remember(periodReadMap, goalListening) {
            aggregateBooksReadInReader(periodReadMap, goalListening = goalListening)
        }
        val readById = remember(periodFinishedBooks) { periodFinishedBooks.associateBy { it.bookId } }
        val markedOnlyInPeriod = remember(periodFinishedBooks, booksRead) {
            val seen = booksRead.mapTo(HashSet()) { it.bookId }
            periodFinishedBooks.filter { it.bookId !in seen }
        }
        val startedById = remember(startedBooks) { startedBooks.associate { it.bookId to it.day } }
        val startedOnlyInPeriod = remember(startedBooks, readBooks, booksRead, period, dayEpochSet) {
            val seen = booksRead.mapTo(HashSet()) { it.bookId } + readBooks.map { it.bookId }
            startedBooks.filter { it.bookId !in seen && (period == ActivityPeriod.AllTime || it.day in dayEpochSet) }
        }
        var confirmDeleteBookStats by remember { mutableStateOf<ReaderBookAggregate?>(null) }
        if (booksRead.isNotEmpty() || markedOnlyInPeriod.isNotEmpty() || startedOnlyInPeriod.isNotEmpty()) {
            SectionHeading("Books read (${booksRead.size + markedOnlyInPeriod.size + startedOnlyInPeriod.size})")
            val compact = BuildConfig.EREADER_BUILD
            booksRead.forEach { b ->
                val rb = readById[b.bookId]
                val speedPart = if (b.seconds >= 60 && b.chars > 0) " · ${((b.chars * 60.0) / b.seconds).toInt()}/m" else ""
                val datePart = buildList {
                    // A mark in another period has its own dates.
                    (if (rb != null) rb.started else startedById[b.bookId].takeIf { readBooks.none { it.bookId == b.bookId } })?.let { add("started ${dateTitle.format(LocalDate.ofEpochDay(it))}") }
                    rb?.finished?.let { add("finished ${dateTitle.format(LocalDate.ofEpochDay(it))}") }
                    if (rb != null) add("Read")
                }.joinToString(" · ")
                val detail = listOfNotNull(
                    "${formatReadingDuration(b.seconds)} · ${numberFormat.format(b.chars)} ${language.countUnitShort}$speedPart",
                    datePart.takeIf(String::isNotBlank),
                ).joinToString(" · ")
                val inLibrary = libraryBookIds == null || b.bookId in libraryBookIds
                val canOpen = onOpenBookById != null && inLibrary
                var menuOpen by remember(b.bookId) { mutableStateOf(false) }
                val baseMod = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(if (compact) 8.dp else 12.dp))
                val interactiveMod = when {
                    onDeleteBookStats != null -> baseMod.combinedClickable(
                        role = Role.Button,
                        onClick = { if (canOpen) onOpenBookById.invoke(b.bookId) },
                        onLongClick = { menuOpen = true },
                    )
                    canOpen -> baseMod.clickable(role = Role.Button) { onOpenBookById.invoke(b.bookId) }
                    else -> baseMod
                }
                Row(
                    interactiveMod.padding(
                        horizontal = if (compact) 10.dp else 14.dp,
                        vertical = if (compact) 6.dp else 13.dp,
                    ),
                    horizontalArrangement = Arrangement.spacedBy(if (compact) 10.dp else 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Symbol(
                        if (rb != null) Glyph.Complete else Glyph.Reader,
                        if (rb != null) p.tealText else p.accent,
                        if (compact) 18 else 20,
                    )
                    Column(
                        Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(if (compact) 1.dp else 3.dp),
                    ) {
                        Text(
                            b.bookTitle,
                            style = MaterialTheme.typography.titleSmall,
                            fontFamily = if (language.isChinese) LocalChineseUiFont.current else null,
                        )
                        Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    if (onDeleteBookStats != null) {
                        Box {
                            Box(
                                Modifier
                                    .size(if (compact) 28.dp else 32.dp)
                                    .clip(RoundedCornerShape(16.dp))
                                    .clickable(
                                        role = Role.Button,
                                        onClickLabel = "More options for ${b.bookTitle}",
                                    ) { menuOpen = true },
                                contentAlignment = Alignment.Center,
                            ) {
                                Symbol(Glyph.More, p.muted, if (compact) 16 else 18)
                            }
                            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                                if (canOpen) {
                                    DropdownMenuItem(
                                        text = { Text("Open in Reader") },
                                        leadingIcon = { Symbol(Glyph.Reader, p.text, 18) },
                                        onClick = {
                                            menuOpen = false
                                            (onOpenBookInReaderById ?: onOpenBookById).invoke(b.bookId)
                                        },
                                    )
                                    HorizontalDivider(color = p.border.soft(0.6f))
                                }
                                DropdownMenuItem(
                                    text = { Text("Delete reading stats…", color = p.red) },
                                    leadingIcon = { Symbol(Glyph.Delete, p.red, 18) },
                                    onClick = {
                                        menuOpen = false
                                        confirmDeleteBookStats = b
                                    },
                                )
                            }
                        }
                    } else if (canOpen) {
                        Symbol(Glyph.Next, p.muted, if (compact) 15 else 17)
                    }
                }
            }
            markedOnlyInPeriod.forEach { rb ->
                val inLibrary = libraryBookIds == null || rb.bookId in libraryBookIds
                val canOpen = onOpenBookById != null && inLibrary
                val sub = buildList {
                    add("Marked read")
                    if (rb.han > 0L) add("${numberFormat.format(rb.han)} ${language.countUnitShort}")
                    rb.started?.let { add("started ${dateTitle.format(LocalDate.ofEpochDay(it))}") }
                    rb.finished?.let { add("finished ${dateTitle.format(LocalDate.ofEpochDay(it))}") }
                }.joinToString(" · ")
                ActionRow(
                    title = rb.title.ifBlank { rb.bookId },
                    detail = sub,
                    glyph = Glyph.Complete,
                    showChevron = canOpen,
                    onClick = if (canOpen) { { onOpenBookById.invoke(rb.bookId) } } else null,
                )
            }
        }
        startedOnlyInPeriod.forEach { b ->
            ActionRow(
                title = b.title,
                detail = "started ${dateTitle.format(LocalDate.ofEpochDay(b.day))}",
                glyph = Glyph.Reader,
                showChevron = onOpenBookById != null,
                onClick = onOpenBookById?.let { open -> { open(b.bookId) } },
            )
        }
        confirmDeleteBookStats?.let { target ->
            val inLibrary = libraryBookIds != null && target.bookId in libraryBookIds
            val statsNote = "${formatReadingDuration(target.seconds)} · ${numberFormat.format(target.chars)} ${language.countUnitShort}"
            val body = buildString {
                append("Delete all reading stats ($statsNote) for “${target.bookTitle}”? ")
                if (inLibrary) {
                    append("The book stays in your library and its saved page resets to the start.")
                } else {
                    append("This permanently removes its reader sessions.")
                }
                if (readBooks.any { it.bookId == target.bookId }) {
                    append(" The read mark stays. Unmark the book separately to remove its backfilled reading.")
                }
                if (syncActive) {
                    append(" This will also remove its reading stats on synced devices.")
                }
            }
            AlertDialog(
                onDismissRequest = { confirmDeleteBookStats = null },
                title = { Text("Delete reading stats?") },
                text = { Text(body) },
                confirmButton = {
                    TextButton(onClick = {
                        val id = target.bookId
                        confirmDeleteBookStats = null
                        onDeleteBookStats?.invoke(id)
                    }) { Text("Delete", color = p.red) }
                },
                dismissButton = {
                    TextButton(onClick = { confirmDeleteBookStats = null }) { Text("Cancel") }
                },
            )
        }
    }
}

internal data class ReaderBookAggregate(val bookId: String, val bookTitle: String, val seconds: Int, val chars: Int)

internal fun aggregateBooksReadInReader(
    allTime: Map<Long, DailyReading>,
    goalListening: Boolean = false,
): List<ReaderBookAggregate> {
    val byId = LinkedHashMap<String, Triple<String, Int, Int>>()
    allTime.values.forEach { day ->
        day.books.forEach { b ->
            val prev = byId[b.bookId]
            val title = b.bookTitle.ifBlank { prev?.first ?: b.bookId }
            val secs = b.seconds + if (goalListening) b.listenSeconds else 0
            val chars = b.chars + if (goalListening) b.listenChars else 0
            byId[b.bookId] = Triple(title, (prev?.second ?: 0) + secs, (prev?.third ?: 0) + chars)
        }
    }
    return byId.entries
        .map { (id, v) -> ReaderBookAggregate(id, v.first, v.second, v.third) }
        .filter { it.seconds > 0 || it.chars > 0 }
        .sortedByDescending { it.seconds }
}

@Composable
private fun ListeningVsReadingCard(
    readSeconds: Int,
    readChars: Int,
    listenSeconds: Int,
    listenChars: Int,
    audioFollowSeconds: Int,
    numberFormat: NumberFormat,
) {
    val p = LocalYedu.current
    val combinedSecs = (readSeconds + listenSeconds).coerceAtLeast(1)
    val readFrac = (readSeconds.toFloat() / combinedSecs).coerceIn(0f, 1f)
    val listenFrac = (listenSeconds.toFloat() / combinedSecs).coerceIn(0f, 1f)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Reading vs listening", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        if (p.isEInk) PartBar {
            if (readFrac > 0f) PartBarPart(readFrac, 0, p.teal, listenFrac <= 0f)
            if (listenFrac > 0f) PartBarPart(listenFrac, 1, p.accent, true)
        } else Row(Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(4.dp)).background(p.border.copy(alpha = 0.4f))) {
            if (readFrac > 0f) Box(Modifier.weight(readFrac).height(8.dp).background(p.teal))
            if (listenFrac > 0f) Box(Modifier.weight(listenFrac).height(8.dp).background(p.accent))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (p.isEInk) PartSwatch(0, p.text)
                    Text("Reading", style = MaterialTheme.typography.labelSmall, color = p.tealText)
                }
                Text(
                    "${formatReadingDuration(readSeconds)} · ${numberFormat.format(readChars)} ch",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.text,
                )
            }
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (p.isEInk) PartSwatch(1, p.text)
                    Text("Listening", style = MaterialTheme.typography.labelSmall, color = p.accentText)
                }
                val listenDetail = if (listenSeconds > 0) {
                    "${formatReadingDuration(listenSeconds)} · ${numberFormat.format(listenChars)} ch"
                } else {
                    "${formatReadingDuration(audioFollowSeconds)} read-along"
                }
                Text(listenDetail, style = MaterialTheme.typography.bodySmall, color = p.text)
            }
        }
    }
}

@Composable
private fun ReadingSpeedOverTime(
    points: List<DailySpeedPoint>,
    language: BookLanguage,
    locale: Locale,
) {
    val p = LocalYedu.current
    val recent = remember(points) { points.takeLast(30) }
    val avgCpm = remember(recent) {
        val totalSecs = recent.sumOf { it.seconds.toLong() }.coerceAtLeast(1L)
        val totalChars = recent.sumOf { it.chars.toLong() }
        ((totalChars * 60.0) / totalSecs.toDouble()).toInt().coerceAtLeast(1)
    }
    val peakCpm = remember(recent) { recent.maxOf { it.cpm } }
    val dateFmt = remember(locale) { DateTimeFormatter.ofPattern("d MMM", locale) }
    val firstDate = dateFmt.format(LocalDate.ofEpochDay(recent.first().dayEpoch))
    val lastDate = dateFmt.format(LocalDate.ofEpochDay(recent.last().dayEpoch))

    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("Reading speed over time", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
            Text("Avg $avgCpm · Peak $peakCpm ${language.speedUnitShort}", style = MaterialTheme.typography.labelSmall, color = p.tealText)
        }
        val maxY = (peakCpm * 1.15f).coerceAtLeast(100f)
        Canvas(
            Modifier
                .fillMaxWidth()
                .height(92.dp)
                .semantics { contentDescription = "Reading speed chart: average $avgCpm ${language.countUnitPlural} per minute, peak $peakCpm" },
        ) {
            val padY = 8.dp.toPx()
            val usableH = (size.height - padY * 2f).coerceAtLeast(1f)
            // Average horizontal reference line
            val avgY = padY + usableH * (1f - (avgCpm / maxY).coerceIn(0f, 1f))
            drawLine(
                color = p.border,
                start = Offset(0f, avgY),
                end = Offset(size.width, avgY),
                strokeWidth = 1.dp.toPx(),
            )
            if (recent.size == 1) {
                val y = padY + usableH * (1f - (recent[0].cpm / maxY).coerceIn(0f, 1f))
                drawCircle(p.teal, radius = 4.dp.toPx(), center = Offset(size.width / 2f, y))
            } else {
                val span = (recent.last().dayEpoch - recent.first().dayEpoch).coerceAtLeast(1)
                var prev: Offset? = null
                recent.forEach { pt ->
                    val x = (pt.dayEpoch - recent.first().dayEpoch).toFloat() / span * size.width
                    val y = padY + usableH * (1f - (pt.cpm / maxY).coerceIn(0f, 1f))
                    val cur = Offset(x, y)
                    prev?.let { from ->
                        drawLine(p.teal, from, cur, strokeWidth = 2.dp.toPx())
                    }
                    drawCircle(p.accent, radius = 2.6.dp.toPx(), center = cur)
                    prev = cur
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(firstDate, style = MaterialTheme.typography.labelSmall, color = p.muted)
            Text("${recent.size} timed day${if (recent.size == 1) "" else "s"}", style = MaterialTheme.typography.labelSmall, color = p.muted)
            Text(lastDate, style = MaterialTheme.typography.labelSmall, color = p.muted)
        }
    }
}

/** Shared shade steps (`reading_core::stats::heatmap_level`): none, <15, <35, <75, 75+ min. */
internal fun heatLevel(record: DailyReading?, goalListening: Boolean = false): Int {
    if (record == null) return 0
    val secs = if (goalListening) record.seconds + record.listenSeconds else record.seconds
    val chars = if (goalListening) record.chars + record.listenChars else record.chars
    return io.github.caocaochan.hanstat.readerbridge.statsHeatmapLevel(
        secs.coerceAtLeast(0).toULong(),
        chars.coerceAtLeast(0).toULong(),
    ).toInt()
}

/**
 * The whole year as small day squares, a column per week (Monday on top), like
 * the desktop Home activity. Goal days get a ring. Tapping a day opens its week.
 */
@Composable
internal fun ActivityYearHeatmap(
    days: List<LocalDate>,
    today: LocalDate,
    goal: Int,
    charGoal: Int,
    recordOf: (LocalDate) -> DailyReading?,
    dateTitle: DateTimeFormatter,
    goalListening: Boolean = false,
    goalForDay: (Long) -> Pair<Int, Int> = { goal to charGoal },
    onDay: (LocalDate) -> Unit,
) {
    val p = LocalYedu.current
    val first = days.first()
    val lead = first.dayOfWeek.value - 1
    val weeks = (lead + days.size + 6) / 7
    val shades = remember(p) {
        listOf(p.border.copy(alpha = .55f), p.teal.copy(alpha = .28f), p.teal.copy(alpha = .5f), p.teal.copy(alpha = .75f), p.teal)
    }
    val futureShade = remember(shades) { shades[0].copy(alpha = .2f) }
    val hasGoal = goal > 0 || charGoal > 0
    val precomputed = remember(days, today, goal, charGoal, recordOf, goalListening, goalForDay) {
        val n = days.size
        val levels = IntArray(n)
        val goalMet = BooleanArray(n)
        val isFuture = BooleanArray(n)
        var todayIdx = -1
        var activeCount = 0
        var goalCount = 0
        for (i in 0 until n) {
            val d = days[i]
            if (d == today) todayIdx = i
            val future = d.isAfter(today)
            isFuture[i] = future
            if (!future) {
                val rec = recordOf(d)
                val lvl = heatLevel(rec, goalListening).coerceIn(0, 4)
                levels[i] = lvl
                if (lvl > 0) activeCount++
                if (hasGoal) {
                    val (gMin, gChar) = goalForDay(d.toEpochDay())
                    if (dailyGoalMet(rec, gMin, gChar, goalListening)) {
                        goalMet[i] = true
                        goalCount++
                    }
                }
            }
        }
        object {
            val levels = levels
            val goalMet = goalMet
            val isFuture = isFuture
            val todayIdx = todayIdx
            val active = activeCount
            val goalDays = goalCount
        }
    }
    val heatmapSummary = if (hasGoal) "${precomputed.active} reading days · ${precomputed.goalDays} goal days" else "${precomputed.active} reading days"
    val measurer = rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted)
    val locale = LocalConfiguration.current.locales[0]
    val monthLayouts = remember(days, locale, labelStyle) {
        buildList {
            days.forEachIndexed { i, day ->
                if (day.dayOfMonth == 1) {
                    val col = (i + lead) / 7
                    val name = day.month.getDisplayName(TextStyle.SHORT, locale)
                    add(col to measurer.measure(name, labelStyle))
                }
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val gap = 2.dp
        val cell = (maxWidth - gap * (weeks - 1)) / weeks
        val labelHeight = 16.dp
        Canvas(
            Modifier.fillMaxWidth().height(labelHeight + cell * 7 + gap * 6)
                .semantics { contentDescription = "Year heatmap: $heatmapSummary" }
                .pointerInput(days.first(), weeks) {
                    detectTapGestures { offset ->
                        val step = (cell + gap).toPx()
                        val col = (offset.x / step).toInt()
                        val y = offset.y - labelHeight.toPx()
                        if (y < 0) return@detectTapGestures
                        val row = (y / step).toInt().coerceIn(0, 6)
                        val index = col * 7 + row - lead
                        val day = days.getOrNull(index) ?: return@detectTapGestures
                        if (!day.isAfter(today)) onDay(day)
                    }
                },
        ) {
            val c = cell.toPx()
            val g = gap.toPx()
            val stride = c + g
            val top = labelHeight.toPx()
            val cellSize = Size(c, c)
            val radius = CornerRadius(c * .22f)
            val goalStroke = Stroke(width = 1.2.dp.toPx())
            val todayStroke = Stroke(width = 1.dp.toPx())
            val eink = p.isEInk
            val line = .8.dp.toPx()
            // Month names over the week column holding each month's first day (pre-measured outside onDraw).
            for ((col, layout) in monthLayouts) {
                val x = col * stride
                if (x + layout.size.width <= size.width) drawText(layout, topLeft = Offset(x, 0f))
            }
            val levels = precomputed.levels
            val goalMet = precomputed.goalMet
            val isFuture = precomputed.isFuture
            val todayIdx = precomputed.todayIdx
            for (i in levels.indices) {
                val slot = i + lead
                val topLeft = Offset((slot / 7) * stride, top + (slot % 7) * stride)
                if (eink) {
                    if (!isFuture[i]) heatMark(levels[i], topLeft, cellSize, p.text, hole = if (goalMet[i]) p.base else null)
                    // Around the cell, which keeps its size.
                    if (i == todayIdx) inkFrame(topLeft - Offset(g, g), Size(c + 2 * g, c + 2 * g), line, p.text)
                    continue
                }
                drawRoundRect(
                    if (isFuture[i]) futureShade else shades[levels[i]],
                    topLeft, cellSize, radius,
                )
                if (goalMet[i]) {
                    drawRoundRect(p.accent, topLeft, cellSize, radius, style = goalStroke)
                }
                if (i == todayIdx) {
                    drawRoundRect(p.text, topLeft, cellSize, radius, style = todayStroke)
                }
            }
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(heatmapSummary, Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodySmall)
        Text("Less", color = p.muted, style = MaterialTheme.typography.bodySmall)
        shades.forEachIndexed { i, shade -> HeatSwatch(i, shade, 10.dp, 2.dp) }
        Text("More", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun ActivityWeek(
    days: List<LocalDate>,
    selected: LocalDate,
    today: LocalDate,
    valueOf: (LocalDate) -> Int,
    asChars: Boolean,
    language: BookLanguage,
    locale: Locale,
    onDay: (LocalDate) -> Unit,
) {
    val p = LocalYedu.current
    val floor = if (asChars) 500 else 30
    val maxVal = days.maxOfOrNull(valueOf)?.coerceAtLeast(floor) ?: floor
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        days.forEach { day ->
            val v = valueOf(day)
            val heightDp = if (v <= 0) 4 else ((v.toFloat() / maxVal) * 116f).toInt().coerceIn(8, 120)
            Column(
                Modifier.weight(1f).activityDay(day, selected, today, v, asChars, language, locale, onDay),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Box(Modifier.fillMaxWidth().height(126.dp), contentAlignment = Alignment.BottomCenter) {
                    Box(
                        Modifier.height(heightDp.dp).fillMaxWidth()
                            .then(if (day == selected) Modifier.background(p.teal, RoundedCornerShape(6.dp)) else Modifier.tile(p.accent.copy(alpha = .46f), RoundedCornerShape(6.dp))),
                    )
                }
                Text(day.dayOfWeek.getDisplayName(TextStyle.NARROW, locale), color = p.muted)
            }
        }
    }
}

@Composable
private fun ActivityMonth(
    days: List<LocalDate>,
    selected: LocalDate,
    today: LocalDate,
    valueOf: (LocalDate) -> Int,
    asChars: Boolean,
    language: BookLanguage,
    locale: Locale,
    onDay: (LocalDate) -> Unit,
) {
    val p = LocalYedu.current
    val aligned = List(days.first().dayOfWeek.value - 1) { null } + days
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        DayOfWeek.entries.forEach { weekday ->
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Text(weekday.getDisplayName(TextStyle.NARROW, locale), color = p.muted)
            }
        }
    }
    aligned.chunked(7).forEach { week ->
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            repeat(7) { index ->
                val day = week.getOrNull(index)
                val value = day?.let(valueOf) ?: 0
                val background = when {
                    p.isEInk -> if (day != null && day == selected) p.text else Color.Transparent
                    day == selected -> p.teal.copy(alpha = .35f)
                    value > 0 -> p.accent.copy(alpha = .15f)
                    else -> Color.Transparent
                }
                Box(
                    Modifier.weight(1f).height(42.dp).background(background, RoundedCornerShape(7.dp)).inkEdge(RoundedCornerShape(7.dp), value > 0)
                        .then(if (day == null) Modifier else Modifier.activityDay(day, selected, today, value, asChars, language, locale, onDay)),
                    contentAlignment = Alignment.Center,
                ) {
                    if (day != null) Text(day.dayOfMonth.toString(), color = if (p.isEInk && day == selected) p.base else if (day > today) p.muted else p.text)
                }
            }
        }
    }
}

private fun Modifier.activityDay(
    day: LocalDate,
    current: LocalDate,
    today: LocalDate,
    value: Int,
    asChars: Boolean,
    language: BookLanguage,
    locale: Locale,
    onDay: (LocalDate) -> Unit,
) = clickable(enabled = day <= today, role = Role.Button) { onDay(day) }.semantics {
    val unit = if (!asChars) "minutes" else language.countUnitPlural
    contentDescription = "${day.format(DateTimeFormatter.ofPattern("EEEE, d MMMM", locale))}, $value $unit"
    selected = day == current
}
