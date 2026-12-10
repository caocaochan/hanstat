package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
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

internal fun dailyGoalProgress(seconds: Int, chars: Int, goalMinutes: Int, goalChars: Int = 0): Float {
    val timeProg = if (goalMinutes > 0) (seconds.toFloat() / (goalMinutes * 60f)).coerceIn(0f, 1f) else 0f
    val charProg = if (goalChars > 0) (chars.toFloat() / goalChars.toFloat()).coerceIn(0f, 1f) else 0f
    return maxOf(timeProg, charProg)
}

internal fun dailyGoalMet(record: DailyReading?, goalMinutes: Int, goalChars: Int = 0): Boolean {
    if (record == null) return false
    val timeMet = goalMinutes > 0 && record.seconds >= goalMinutes * 60
    val charMet = goalChars > 0 && record.chars >= goalChars
    return timeMet || charMet
}

@Composable
internal fun ActivityPreview(
    goal: Int,
    statsVersion: Int,
    loadDailyTotals: suspend (Boolean, Long, Long) -> Map<Long, DailyReading>,
    onOpenBookById: ((String) -> Boolean)? = null,
    readBooks: List<ReadBookRecord> = emptyList(),
    charGoal: Int = 0,
) {
    val p = LocalYedu.current
    val locale = LocalConfiguration.current.locales[0]
    val today = LocalDate.now()
    var group by rememberSaveable { mutableStateOf("Chinese") }
    var period by rememberSaveable { mutableStateOf(ActivityPeriod.Week) }
    var metric by rememberSaveable { mutableStateOf(ActivityChartMetric.Time) }
    var selectedDay by rememberSaveable { mutableLongStateOf(today.toEpochDay()) }
    val day = LocalDate.ofEpochDay(selectedDay)
    val monday = day.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
    val month = YearMonth.from(day)
    val monthTitle = DateTimeFormatter.ofPattern("LLLL yyyy", locale)
    val dateTitle = DateTimeFormatter.ofPattern("d MMM", locale)
    val fullDayTitle = DateTimeFormatter.ofPattern("EEE, d MMM yyyy", locale)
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
    val korean = group == "Korean"
    val allTime by produceState(emptyMap<Long, DailyReading>(), korean, statsVersion) {
        value = loadDailyTotals(korean, 0L, today.toEpochDay())
    }
    val days = when (period) {
        ActivityPeriod.Day -> listOf(day)
        ActivityPeriod.Week -> (0L..6L).map(monday::plusDays)
        ActivityPeriod.Month -> (1..month.lengthOfMonth()).map(month::atDay)
        ActivityPeriod.Year -> List(day.lengthOfYear()) { LocalDate.ofYearDay(day.year, it + 1) }
        ActivityPeriod.AllTime -> {
            val firstEpoch = allTime.keys.minOrNull() ?: today.toEpochDay()
            val spanDays = (today.toEpochDay() - firstEpoch).coerceIn(0L, 3650L)
            (0L..spanDays).map { LocalDate.ofEpochDay(firstEpoch + it) }
        }
    }
    val startEpoch = days.first().toEpochDay()
    val endEpoch = days.last().toEpochDay()
    val totals by produceState(emptyMap<Long, DailyReading>(), korean, startEpoch, endEpoch, statsVersion) {
        value = if (period == ActivityPeriod.AllTime) allTime else loadDailyTotals(korean, startEpoch, endEpoch)
    }
    val minutesOf: (LocalDate) -> Int = { d -> totals[d.toEpochDay()]?.minutes ?: 0 }
    val charsOf: (LocalDate) -> Int = { d -> totals[d.toEpochDay()]?.chars ?: 0 }
    val metricValueOf: (LocalDate) -> Int = if (metric == ActivityChartMetric.Time) minutesOf else charsOf
    val totalSeconds = days.sumOf { totals[it.toEpochDay()]?.seconds ?: 0 }
    val total = totalSeconds / 60
    val totalChars = days.sumOf { totals[it.toEpochDay()]?.chars ?: 0 }
    val numberFormat = NumberFormat.getIntegerInstance(locale)
    val timeLabel = when {
        totalSeconds in 1..59 -> "${totalSeconds} s"
        total < 60 -> "$total min"
        else -> "${total / 60} h ${total % 60} min"
    }
    val periodSpeed = if (totalSeconds >= 60 && totalChars > 0) ((totalChars * 60.0) / totalSeconds).toInt() else null
    PreviewPanel {
        // Language, metric, and period on tidy rows so nothing wraps awkwardly.
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("Chinese", "Korean").forEach { option ->
                FilterChip(group == option, { group = option }, { Text(option) })
            }
            ActivityChartMetric.entries.forEach { option ->
                FilterChip(metric == option, { metric = option }, { Text(option.label) })
            }
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            ActivityPeriod.entries.forEach { option ->
                FilterChip(period == option, { period = option }, { Text(option.title) })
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
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Metric(timeLabel, "Time reading", Modifier.weight(1f))
            Metric(numberFormat.format(totalChars), "Characters", Modifier.weight(1f))
            if (periodSpeed != null && (period == ActivityPeriod.AllTime || period == ActivityPeriod.Day)) {
                Metric("$periodSpeed/m", "Reading speed", Modifier.weight(1f))
            } else if (hasGoal) {
                Metric(
                    days.count { d -> !d.isAfter(today) && dailyGoalMet(totals[d.toEpochDay()], goal, charGoal) }.toString(),
                    "Goal days",
                    Modifier.weight(1f),
                )
            } else {
                Metric(
                    days.count { d -> !d.isAfter(today) && heatLevel(totals[d.toEpochDay()]) > 0 }.toString(),
                    "Reading days",
                    Modifier.weight(1f),
                )
            }
        }
        when (period) {
            ActivityPeriod.Day -> Unit
            ActivityPeriod.Week -> ActivityWeek(days, day, today, metricValueOf, metric == ActivityChartMetric.Characters, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Month -> ActivityMonth(days, day, today, metricValueOf, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Year -> {
                ActivityYearHeatmap(days, today, goal, charGoal, { d -> totals[d.toEpochDay()] }, dateTitle) {
                    selectedDay = it.toEpochDay()
                    period = ActivityPeriod.Week
                }
                // Months as a compact 3-column grid (a long list pushed the year off screen).
                days.groupBy { it.month }.entries.chunked(3).forEach { row ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { (name, dates) ->
                            val future = dates.first().isAfter(today)
                            val sub = if (metric == ActivityChartMetric.Characters) {
                                formatCompactCount(dates.sumOf(charsOf).toLong()) + " ch"
                            } else {
                                val minutes = dates.sumOf(minutesOf)
                                if (minutes < 60) "$minutes min" else "${minutes / 60} h ${minutes % 60} min"
                            }
                            Column(
                                Modifier.weight(1f).clip(RoundedCornerShape(10.dp))
                                    .background(LocalYedu.current.surface.copy(alpha = if (future) .35f else .8f))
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
                val activeDays = allTime.values.count { heatLevel(it) > 0 }
                Text(
                    "$activeDays active reading day${if (activeDays == 1) "" else "s"} recorded",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        if (period == ActivityPeriod.Day || period == ActivityPeriod.Week || period == ActivityPeriod.Month) {
            val dayRecord = totals[day.toEpochDay()]
            val seconds = dayRecord?.seconds ?: 0
            val minutes = seconds / 60
            val chars = dayRecord?.chars ?: 0
            SectionHeading(day.format(DateTimeFormatter.ofPattern("EEEE, d MMMM", locale)))
            val summaryText = if (seconds == 0 && chars == 0) {
                "No reading recorded on this day"
            } else {
                val timePart = when {
                    goal > 0 && seconds < 60 -> "$seconds s of $goal min"
                    goal > 0 -> "$minutes of $goal min"
                    seconds < 60 -> "$seconds s"
                    else -> "$minutes min"
                }
                val charPart = if (charGoal > 0) {
                    "${numberFormat.format(chars)} of ${numberFormat.format(charGoal)} characters"
                } else {
                    "${numberFormat.format(chars)} characters"
                }
                "$timePart · $charPart"
            }
            Text(summaryText, color = p.muted)
            if (hasGoal) {
                ProgressLine(dailyGoalProgress(seconds, chars, goal, charGoal), p.teal, Modifier.fillMaxWidth())
            }
            dayRecord?.books?.forEach { entry ->
                val entryTime = if (entry.seconds < 60) "${entry.seconds} s" else "${entry.seconds / 60} min"
                val detail = "$entryTime · ${numberFormat.format(entry.chars)} characters"
                val canOpen = onOpenBookById != null
                ActionRow(
                    title = entry.bookTitle,
                    detail = detail,
                    showChevron = canOpen,
                    onClick = if (canOpen) { { onOpenBookById.invoke(entry.bookId) } } else null,
                )
            }
        }
        CharactersOverTime(allTime, readBooks, korean, today, locale, onOpenBookById)
        val booksRead = remember(allTime) { aggregateBooksReadInReader(allTime) }
        if (booksRead.isNotEmpty()) {
            SectionHeading("Books read in the reader")
            booksRead.take(25).forEach { b ->
                val speedPart = if (b.seconds >= 60 && b.chars > 0) " · ${((b.chars * 60.0) / b.seconds).toInt()}/m" else ""
                val detail = "${formatReadingDuration(b.seconds)} · ${numberFormat.format(b.chars)} chars$speedPart"
                val canOpen = onOpenBookById != null
                ActionRow(
                    title = b.bookTitle,
                    detail = detail,
                    showChevron = canOpen,
                    onClick = if (canOpen) { { onOpenBookById.invoke(b.bookId) } } else null,
                )
            }
        }
    }
}

internal data class ReaderBookAggregate(val bookId: String, val bookTitle: String, val seconds: Int, val chars: Int)

internal fun aggregateBooksReadInReader(allTime: Map<Long, DailyReading>): List<ReaderBookAggregate> {
    val byId = LinkedHashMap<String, Triple<String, Int, Int>>()
    allTime.values.forEach { day ->
        day.books.forEach { b ->
            val prev = byId[b.bookId]
            val title = b.bookTitle.ifBlank { prev?.first ?: b.bookId }
            byId[b.bookId] = Triple(title, (prev?.second ?: 0) + b.seconds, (prev?.third ?: 0) + b.chars)
        }
    }
    return byId.entries
        .map { (id, v) -> ReaderBookAggregate(id, v.first, v.second, v.third) }
        .filter { it.seconds > 0 || it.chars > 0 }
        .sortedByDescending { it.seconds }
}

/** Desktop's shade steps (`library_reading::day_level`): none, <15, <30, <60, 60+ min. */
private fun heatLevel(record: DailyReading?): Int {
    val minutes = (record?.seconds ?: 0) / 60
    return when {
        record == null || (minutes < 1 && record.chars == 0) -> 0
        minutes < 15 -> 1
        minutes < 30 -> 2
        minutes < 60 -> 3
        else -> 4
    }
}

/**
 * The whole year as small day squares, a column per week (Monday on top), like
 * the desktop Home activity. Goal days get a ring. Tapping a day opens its week.
 */
@Composable
private fun ActivityYearHeatmap(
    days: List<LocalDate>,
    today: LocalDate,
    goal: Int,
    charGoal: Int,
    recordOf: (LocalDate) -> DailyReading?,
    dateTitle: DateTimeFormatter,
    onDay: (LocalDate) -> Unit,
) {
    val p = LocalYedu.current
    val first = days.first()
    val lead = first.dayOfWeek.value - 1
    val weeks = (lead + days.size + 6) / 7
    val shades = listOf(p.border.copy(alpha = .55f), p.teal.copy(alpha = .28f), p.teal.copy(alpha = .5f), p.teal.copy(alpha = .75f), p.teal)
    val hasGoal = goal > 0 || charGoal > 0
    val goalDays = if (hasGoal) days.count { d -> !d.isAfter(today) && dailyGoalMet(recordOf(d), goal, charGoal) } else 0
    val active = days.count { !it.isAfter(today) && heatLevel(recordOf(it)) > 0 }
    val heatmapSummary = if (hasGoal) "$active reading days · $goalDays goal days" else "$active reading days"
    val measurer = rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted)
    val locale = LocalConfiguration.current.locales[0]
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
            val top = labelHeight.toPx()
            val radius = CornerRadius(c * .22f)
            // Month names over the week column holding each month's first day.
            days.forEachIndexed { i, day ->
                if (day.dayOfMonth != 1) return@forEachIndexed
                val x = ((i + lead) / 7) * (c + g)
                val name = day.month.getDisplayName(TextStyle.SHORT, locale)
                val layout = measurer.measure(name, labelStyle)
                if (x + layout.size.width <= size.width) drawText(layout, topLeft = Offset(x, 0f))
            }
            days.forEachIndexed { i, day ->
                val slot = i + lead
                val topLeft = Offset((slot / 7) * (c + g), top + (slot % 7) * (c + g))
                val record = recordOf(day)
                val future = day.isAfter(today)
                drawRoundRect(
                    if (future) shades[0].copy(alpha = .2f) else shades[heatLevel(record)],
                    topLeft, Size(c, c), radius,
                )
                if (!future && dailyGoalMet(record, goal, charGoal)) {
                    drawRoundRect(p.accent, topLeft, Size(c, c), radius, style = Stroke(width = 1.2.dp.toPx()))
                }
                if (day == today) {
                    drawRoundRect(p.text, topLeft, Size(c, c), radius, style = Stroke(width = 1.dp.toPx()))
                }
            }
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(heatmapSummary, Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodySmall)
        Text("Less", color = p.muted, style = MaterialTheme.typography.bodySmall)
        shades.forEach { shade -> Box(Modifier.size(10.dp).background(shade, RoundedCornerShape(2.dp))) }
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
                Modifier.weight(1f).activityDay(day, selected, today, v, locale, onDay),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Box(Modifier.fillMaxWidth().height(126.dp), contentAlignment = Alignment.BottomCenter) {
                    Box(
                        Modifier.height(heightDp.dp).fillMaxWidth()
                            .background(if (day == selected) p.teal else p.accent.copy(alpha = .46f), RoundedCornerShape(6.dp)),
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
    minutesOf: (LocalDate) -> Int,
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
                val minutes = day?.let(minutesOf) ?: 0
                val background = when {
                    day == selected -> p.teal.copy(alpha = .35f)
                    minutes > 0 -> p.accent.copy(alpha = .15f)
                    else -> Color.Transparent
                }
                Box(
                    Modifier.weight(1f).height(42.dp).background(background, RoundedCornerShape(7.dp))
                        .then(if (day == null) Modifier else Modifier.activityDay(day, selected, today, minutes, locale, onDay)),
                    contentAlignment = Alignment.Center,
                ) {
                    if (day != null) Text(day.dayOfMonth.toString(), color = if (day > today) p.muted else p.text)
                }
            }
        }
    }
}

private fun Modifier.activityDay(
    day: LocalDate, current: LocalDate, today: LocalDate, minutes: Int, locale: Locale, onDay: (LocalDate) -> Unit,
) = clickable(enabled = day <= today, role = Role.Button) { onDay(day) }.semantics {
    contentDescription = "${day.format(DateTimeFormatter.ofPattern("EEEE, d MMMM", locale))}, $minutes minutes"
    selected = day == current
}
