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
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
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

private enum class ActivityPeriod(val title: String) { Week("Week"), Month("Month"), Year("Year") }

@Composable
internal fun ActivityPreview(
    goal: Int,
    statsVersion: Int,
    loadDailyTotals: suspend (Boolean, Long, Long) -> Map<Long, DailyReading>,
    onOpenBookById: ((String) -> Boolean)? = null,
    readBooks: List<ReadBookRecord> = emptyList(),
) {
    val p = LocalYedu.current
    val locale = LocalConfiguration.current.locales[0]
    val today = LocalDate.now()
    var group by rememberSaveable { mutableStateOf("Chinese") }
    var period by rememberSaveable { mutableStateOf(ActivityPeriod.Week) }
    var selectedDay by rememberSaveable { mutableLongStateOf(today.toEpochDay()) }
    val day = LocalDate.ofEpochDay(selectedDay)
    val monday = day.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
    val month = YearMonth.from(day)
    val monthTitle = DateTimeFormatter.ofPattern("LLLL yyyy", locale)
    val dateTitle = DateTimeFormatter.ofPattern("d MMM", locale)
    val currentPeriod = when (period) {
        ActivityPeriod.Week -> !monday.plusDays(7).isBefore(today.plusDays(1))
        ActivityPeriod.Month -> month == YearMonth.from(today)
        ActivityPeriod.Year -> day.year == today.year
    }
    fun move(step: Long) {
        val next = when (period) {
            ActivityPeriod.Week -> day.plusWeeks(step)
            ActivityPeriod.Month -> day.plusMonths(step)
            ActivityPeriod.Year -> day.plusYears(step)
        }
        selectedDay = minOf(next, today).toEpochDay()
    }
    val days = when (period) {
        ActivityPeriod.Week -> (0L..6L).map(monday::plusDays)
        ActivityPeriod.Month -> (1..month.lengthOfMonth()).map(month::atDay)
        ActivityPeriod.Year -> List(day.lengthOfYear()) { LocalDate.ofYearDay(day.year, it + 1) }
    }
    val korean = group == "Korean"
    val startEpoch = days.first().toEpochDay()
    val endEpoch = days.last().toEpochDay()
    val totals by produceState(emptyMap<Long, DailyReading>(), korean, startEpoch, endEpoch, statsVersion) {
        value = loadDailyTotals(korean, startEpoch, endEpoch)
    }
    val minutesOf: (LocalDate) -> Int = { d -> totals[d.toEpochDay()]?.minutes ?: 0 }
    val totalSeconds = days.sumOf { totals[it.toEpochDay()]?.seconds ?: 0 }
    val total = totalSeconds / 60
    val totalChars = days.sumOf { totals[it.toEpochDay()]?.chars ?: 0 }
    val numberFormat = NumberFormat.getIntegerInstance(locale)
    val timeLabel = when {
        totalSeconds in 1..59 -> "${totalSeconds} s"
        total < 60 -> "$total min"
        else -> "${total / 60} h ${total % 60} min"
    }
    PreviewPanel {
        // Language and period on their own rows, so neither wraps oddly.
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("Chinese", "Korean").forEach { option ->
                FilterChip(group == option, { group = option }, { Text(option) })
            }
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            ActivityPeriod.entries.forEach { option ->
                FilterChip(period == option, { period = option }, { Text(option.title) })
            }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Previous, "Previous ${period.title.lowercase()}") { move(-1) }
            val label = when (period) {
                ActivityPeriod.Week -> "${dateTitle.format(monday)} – ${dateTitle.format(monday.plusDays(6))}"
                ActivityPeriod.Month -> monthTitle.format(day)
                ActivityPeriod.Year -> day.year.toString()
            }
            Text(label, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            GlyphButton(Glyph.Next, "Next ${period.title.lowercase()}", enabled = !currentPeriod) { move(1) }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Metric(timeLabel, "Time reading", Modifier.weight(1f))
            Metric(numberFormat.format(totalChars), "Characters", Modifier.weight(1f))
            Metric(days.count { minutesOf(it) >= goal }.toString(), "Goal days", Modifier.weight(1f))
        }
        when (period) {
            ActivityPeriod.Week -> ActivityWeek(days, day, today, minutesOf, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Month -> ActivityMonth(days, day, today, minutesOf, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Year -> {
                ActivityYearHeatmap(days, today, goal, { d -> totals[d.toEpochDay()] }, dateTitle) {
                    selectedDay = it.toEpochDay()
                    period = ActivityPeriod.Week
                }
                // Months as a compact 3-column grid (a long list pushed the year off screen).
                days.groupBy { it.month }.entries.chunked(3).forEach { row ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { (name, dates) ->
                            val minutes = dates.sumOf(minutesOf)
                            val future = dates.first().isAfter(today)
                            val time = if (minutes < 60) "$minutes min" else "${minutes / 60} h ${minutes % 60} min"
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
                                Text(time, color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        }
        if (period != ActivityPeriod.Year) {
            val dayRecord = totals[day.toEpochDay()]
            val seconds = dayRecord?.seconds ?: 0
            val minutes = seconds / 60
            SectionHeading(day.format(DateTimeFormatter.ofPattern("EEEE, d MMMM", locale)))
            val summaryText = when {
                seconds == 0 -> "No reading recorded on this day"
                seconds < 60 -> "$seconds s of $goal min · ${numberFormat.format(dayRecord?.chars ?: 0)} characters"
                else -> "$minutes of $goal min · ${numberFormat.format(dayRecord?.chars ?: 0)} characters"
            }
            Text(summaryText, color = p.muted)
            ProgressLine((seconds.toFloat() / (goal * 60f)).coerceIn(0f, 1f), p.teal, Modifier.fillMaxWidth())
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
        val allTime by produceState(emptyMap<Long, DailyReading>(), korean, statsVersion) {
            value = loadDailyTotals(korean, 0L, today.toEpochDay())
        }
        CharactersOverTime(allTime, readBooks, korean, today, locale, onOpenBookById)
    }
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
    recordOf: (LocalDate) -> DailyReading?,
    dateTitle: DateTimeFormatter,
    onDay: (LocalDate) -> Unit,
) {
    val p = LocalYedu.current
    val first = days.first()
    val lead = first.dayOfWeek.value - 1
    val weeks = (lead + days.size + 6) / 7
    val shades = listOf(p.border.copy(alpha = .55f), p.teal.copy(alpha = .28f), p.teal.copy(alpha = .5f), p.teal.copy(alpha = .75f), p.teal)
    val goalDays = days.count { (recordOf(it)?.seconds ?: 0) >= goal * 60 }
    val active = days.count { heatLevel(recordOf(it)) > 0 }
    val measurer = rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted)
    val locale = LocalConfiguration.current.locales[0]
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val gap = 2.dp
        val cell = (maxWidth - gap * (weeks - 1)) / weeks
        val labelHeight = 16.dp
        Canvas(
            Modifier.fillMaxWidth().height(labelHeight + cell * 7 + gap * 6)
                .semantics { contentDescription = "Year heatmap: $active reading days, $goalDays goal days" }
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
                if (!future && (record?.seconds ?: 0) >= goal * 60 && goal > 0) {
                    drawRoundRect(p.accent, topLeft, Size(c, c), radius, style = Stroke(width = 1.2.dp.toPx()))
                }
                if (day == today) {
                    drawRoundRect(p.text, topLeft, Size(c, c), radius, style = Stroke(width = 1.dp.toPx()))
                }
            }
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("$active reading days · $goalDays goal days", Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodySmall)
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
    minutesOf: (LocalDate) -> Int,
    locale: Locale,
    onDay: (LocalDate) -> Unit,
) {
    val p = LocalYedu.current
    val maxMinutes = days.maxOfOrNull(minutesOf)?.coerceAtLeast(30) ?: 30
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        days.forEach { day ->
            val minutes = minutesOf(day)
            val heightDp = if (minutes <= 0) 4 else ((minutes.toFloat() / maxMinutes) * 116f).toInt().coerceIn(8, 120)
            Column(
                Modifier.weight(1f).activityDay(day, selected, today, minutes, locale, onDay),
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
