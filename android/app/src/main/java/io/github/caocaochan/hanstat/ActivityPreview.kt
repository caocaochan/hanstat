package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters
import java.util.Locale

private enum class ActivityPeriod(val title: String) { Week("Week"), Month("Month"), Year("Year") }

@Composable
internal fun ActivityPreview(goal: Int) {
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
    val total = days.sumOf { activityMinutes(it, today, group) }
    PreviewPanel {
        AnalysisChoices("Reading language", listOf("Chinese", "Korean"), group) { group = it }
        AnalysisChoices("Period", ActivityPeriod.entries.map { it.title }, period.title) { label ->
            period = ActivityPeriod.entries.first { it.title == label }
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
            Metric(if (total < 60) "$total min" else "${total / 60} h ${total % 60} min", "Time reading", Modifier.weight(1f))
            Metric(days.count { activityMinutes(it, today, group) >= goal }.toString(), "Goal days", Modifier.weight(1f))
        }
        when (period) {
            ActivityPeriod.Week -> ActivityWeek(days, day, today, group, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Month -> ActivityMonth(days, day, today, group, locale) { selectedDay = it.toEpochDay() }
            ActivityPeriod.Year -> {
                days.groupBy { it.month }.forEach { (name, dates) ->
                    val minutes = dates.sumOf { activityMinutes(it, today, group) }
                    ActionRow(name.getDisplayName(TextStyle.FULL, locale), "$minutes min") {
                        selectedDay = minOf(dates.first(), today).toEpochDay()
                        period = ActivityPeriod.Month
                    }
                }
            }
        }
        if (period != ActivityPeriod.Year) {
            val minutes = activityMinutes(day, today, group)
            SectionHeading(day.format(DateTimeFormatter.ofPattern("EEEE, d MMMM", locale)))
            Text(if (minutes == 0) "No sample reading on this day" else "$minutes of $goal min", color = p.muted)
            ProgressLine(minutes.toFloat() / goal, p.teal, Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun ActivityWeek(days: List<LocalDate>, selected: LocalDate, today: LocalDate, group: String, locale: Locale, onDay: (LocalDate) -> Unit) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        days.forEach { day ->
            val minutes = activityMinutes(day, today, group)
            Column(
                Modifier.weight(1f).activityDay(day, selected, today, minutes, locale, onDay),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Box(Modifier.fillMaxWidth().height(126.dp), contentAlignment = Alignment.BottomCenter) {
                    Box(
                        Modifier.height((minutes * 3 + 4).dp).fillMaxWidth()
                            .background(if (day == selected) p.teal else p.accent.copy(alpha = .46f), RoundedCornerShape(6.dp)),
                    )
                }
                Text(day.dayOfWeek.getDisplayName(TextStyle.NARROW, locale), color = p.muted)
            }
        }
    }
}

@Composable
private fun ActivityMonth(days: List<LocalDate>, selected: LocalDate, today: LocalDate, group: String, locale: Locale, onDay: (LocalDate) -> Unit) {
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
                val minutes = day?.let { activityMinutes(it, today, group) } ?: 0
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

private val SampleWeek = listOf(18, 30, 17, 28, 21, 14, 0)
private fun activityMinutes(day: LocalDate, today: LocalDate, group: String): Int {
    val ago = ChronoUnit.DAYS.between(day, today)
    if (ago < 0 || ago >= 90) return 0
    val sample = SampleWeek[(ago % SampleWeek.size).toInt()]
    return if (group == "Korean") sample / 2 else sample
}
