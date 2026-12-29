package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Locale
import kotlin.math.max
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

// Review > Statistics: remembered, streak, time, heatmap, coming up, true retention,
// characters, answers by hour, and prediction fit. Every chart has a table toggle (Glyph.Table).
// The desktop's twin is src/desktop/views/review/statistics.rs.

internal data class KeptStat(val known: Int, val all: Int) {
    val part: Double? get() = if (all > 0) known.toDouble() / all.toDouble() else null
    fun pct(): String = part?.let { "%.1f%%".format(Locale.ENGLISH, it * 100.0) } ?: "—"
    companion object {
        fun of(o: JSONObject?) = KeptStat(o?.optInt("known") ?: 0, o?.optInt("all") ?: 0)
    }
}

internal class CharactersStat(o: JSONObject) {
    val all = o.str("all")
    val how = o.values("how").filterIsInstance<Number>().map { it.toInt() }
    val counts = o.values("counts").filterIsInstance<Number>().map { it.toInt() }.let { if (it.size == 4) it else listOf(0, 0, 0, 0) }
    val begun get() = counts[1] + counts[2] + counts[3]
}

internal class ReviewStatistics(o: JSONObject) {
    val day = o.optInt("day")
    val target = o.optDouble("target", 0.9)
    val remembered = KeptStat.of(o.obj("remembered"))
    val streak = o.optInt("streak")
    val best = o.optInt("best")
    val weekMs = o.optLong("week_ms")
    val weekAnswers = o.optInt("week_answers")
    val pace = o.num("pace")?.toInt()
    val states = o.values("states").filterIsInstance<Number>().map { it.toInt() }.let { if (it.size == 6) it else List(6) { 0 } }
    val matured = o.optInt("matured")
    val calendar = o.parts("calendar").map { CalendarDay(it.optInt("day"), it.optInt("count"), it.optInt("level")) }
    val coming = o.values("coming").filterIsInstance<Number>().map { it.toInt() }
    val comingMean = o.optInt("coming_mean")
    val retention: List<List<KeptStat>> = o.values("retention").filterIsInstance<JSONArray>().map { row ->
        List(row.length()) { KeptStat.of(row.optJSONObject(it)) }
    }
    val hours = o.parts("hours").map { KeptStat.of(it) }
    val characters = o.obj("characters")?.let(::CharactersStat)
}

internal data class PredictionBand(val from: Int, val to: Int, val said: Double, val was: KeptStat)

internal class ReviewPrediction(o: JSONObject) {
    val bands = o.parts("bands").map {
        PredictionBand(it.optInt("from"), it.optInt("to"), it.optDouble("said"), KeptStat.of(it.obj("was")))
    }
    val answers = o.optInt("answers")
    val off = o.optDouble("off")
}

internal class ReviewStats(private val tab: ReviewTab, private val scope: CoroutineScope) {
    var deck by mutableStateOf<Long?>(null)
    var lang by mutableStateOf<String?>(null)
    var stats by mutableStateOf<ReviewStatistics?>(null)
        private set
    var prediction by mutableStateOf<ReviewPrediction?>(null)
        private set
    var offeredLangs by mutableStateOf<List<Pair<String, String>>>(emptyList())
        private set
    var loading by mutableStateOf(false)
        private set
    var predLoading by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    private var turn = 0
    private var job: Job? = null
    private var predJob: Job? = null

    fun reset() {
        job?.cancel()
        predJob?.cancel()
        stats = null
        prediction = null
        loading = false
        predLoading = false
        problem = null
    }

    fun refresh() {
        val desk = tab.desk ?: return
        val myTurn = ++turn
        val d = deck
        val l = lang
        loading = true
        predLoading = true
        prediction = null
        job?.cancel()
        predJob?.cancel()

        job = scope.launch {
            val timed = android.util.Log.isLoggable("Review", android.util.Log.DEBUG)
            val since = if (timed) System.nanoTime() else 0L
            val res = withContext(Dispatchers.IO) {
                runCatching {
                    val s = ReviewStatistics(JSONObject(desk.statistics(d, l)))
                    val off = OfferedFilters.of(JSONObject(desk.offeredFilters()))
                    s to off.langs
                }
            }
            if (timed) android.util.Log.d("Review", "statistics: %.1f ms".format(Locale.ENGLISH, (System.nanoTime() - since) / 1e6))
            if (turn != myTurn) return@launch
            loading = false
            res.onSuccess { (s, langs) ->
                problem = null
                stats = s
                offeredLangs = langs
            }.onFailure { problem = tab.said(it) }
        }

        predJob = scope.launch {
            val timed = android.util.Log.isLoggable("Review", android.util.Log.DEBUG)
            val since = if (timed) System.nanoTime() else 0L
            val res = withContext(Dispatchers.IO) {
                runCatching { ReviewPrediction(JSONObject(desk.prediction(d, l))) }
            }
            if (timed) android.util.Log.d("Review", "prediction: %.1f ms".format(Locale.ENGLISH, (System.nanoTime() - since) / 1e6))
            if (turn != myTurn) return@launch
            predLoading = false
            res.onSuccess { prediction = it }
        }
    }
}

private fun formatDuration(ms: Long): String {
    val mins = (ms + 30_000) / 60_000
    if (ms > 0 && mins == 0L) return "1 min"
    val h = mins / 60
    val m = mins % 60
    return when {
        h == 0L -> "$m min"
        m == 0L -> "$h h"
        else -> "$h h $m min"
    }
}

@Composable
internal fun ReviewStatsPage(tab: ReviewTab) {
    val st = tab.stats
    val p = LocalYedu.current
    var showScope by remember { mutableStateOf(false) }

    LaunchedEffect(tab.desk) { if (st.stats == null && !st.loading) st.refresh() }

    val deckLabel = st.deck?.let { tab.deckName(it).ifEmpty { "Deck" } } ?: "All decks"
    val langLabel = st.lang?.let { code -> st.offeredLangs.firstOrNull { it.first == code }?.second ?: code } ?: "All languages"

    PagedColumn(
        modifier = Modifier.fillMaxSize(),
        inner = Modifier.padding(start = 20.dp, end = 20.dp, top = 6.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // Scope filter chips
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            ScopeChip(deckLabel, Modifier.weight(1f)) { showScope = true }
            ScopeChip(langLabel, Modifier.weight(1f)) { showScope = true }
        }

        if (st.problem != null) {
            YeduCard {
                Text("Could not load statistics", style = MaterialTheme.typography.titleMedium)
                Text(st.problem.orEmpty(), color = p.muted)
                ReviewButton("Try again") { st.refresh() }
            }
            return@PagedColumn
        }

        val s = st.stats
        if (s == null) {
            YeduCard { Text("Reading your review history…", color = p.muted) }
            return@PagedColumn
        }

        // 2x2 summary tiles
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            StatTile(
                "Remembered", s.remembered.pct(),
                "target: ${(s.target * 100).roundToInt()}%", Modifier.weight(1f),
                glyph = Glyph.Accuracy,
            )
            StatTile(
                "Streak", if (s.streak == 0) "0 days" else many(s.streak, "day"),
                "best: ${formatCount(s.best)}", Modifier.weight(1f),
                glyph = Glyph.Streak,
            )
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            val sec = when {
                s.pace != null -> "%.1f s per card".format(Locale.ENGLISH, s.pace / 1000.0)
                s.weekAnswers > 0 -> "%.1f s per card".format(Locale.ENGLISH, s.weekMs.toDouble() / s.weekAnswers / 1000.0)
                else -> "no answers yet"
            }
            StatTile("Time this week", formatDuration(s.weekMs), sec, Modifier.weight(1f), glyph = Glyph.Time)
            val maturedSub = when {
                s.matured > 0 -> "+${formatCount(s.matured)} this month"
                s.matured < 0 -> "−${formatCount(-s.matured)} this month"
                else -> "no change this month"
            }
            StatTile("Mature cards", formatCount(s.states[3]), maturedSub, Modifier.weight(1f), glyph = Glyph.Learned)
        }

        StatsActivityCard(tab, s)
        ComingUpCard(s)
        TrueRetentionCard(s)
        s.characters?.let { CharactersCard(it) }
        HoursCard(s)
        PredictionCard(st.predLoading, st.prediction)
    }

    if (showScope) StatsScopeSheet(tab, st) { showScope = false }
}

@Composable
private fun ScopeChip(label: String, modifier: Modifier, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier.height(38.dp).clip(shape).background(if (p.isEInk) p.base else p.surface)
            .border(1.dp, p.border, shape).clickable(onClick = onClick).padding(horizontal = 12.dp),
        Arrangement.SpaceBetween, Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Symbol(Glyph.Expand, p.muted, 14)
    }
}

@Composable
private fun StatTile(label: String, big: String, sub: String, modifier: Modifier, glyph: Glyph? = null) = YeduCard(modifier = modifier, contentPadding = PaddingValues(14.dp)) {
    val p = LocalYedu.current
    Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
        if (glyph != null) Symbol(glyph, p.muted, 14)
        Text(label, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    Text(big, fontSize = 22.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Text(sub, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun ChartHeader(title: String, subtitle: String?, asTable: Boolean, onToggle: () -> Unit) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
            if (!subtitle.isNullOrEmpty()) Text(subtitle, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        GlyphButton(if (asTable) Glyph.Progress else Glyph.Table, if (asTable) "Show chart" else "Show as table", onClick = onToggle)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StatsActivityCard(tab: ReviewTab, s: ReviewStatistics) {
    val p = LocalYedu.current
    var asTable by remember { mutableStateOf(false) }
    YeduCard {
        ChartHeader("Activity", "Tap a day to see its cards", asTable) { asTable = !asTable }
        if (asTable) {
            val active = s.calendar.filter { it.count > 0 }.asReversed().take(30)
            if (active.isEmpty()) Text("No activity yet.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            else {
                SimpleTableHeader(listOf("Day", "Type", "Cards"))
                for (d in active) {
                    SimpleTableRow(
                        listOf(reviewDate(d.day), if (d.day > s.day) "Coming up" else "Studied", formatCount(d.count)),
                        Modifier.clickable { tab.openDay(d.day) },
                    )
                }
            }
        } else {
            val fill = { d: CalendarDay -> if (d.day > s.day) p.blue.copy(alpha = listOf(0f, .16f, .32f, .5f, .72f)[d.level.coerceIn(0, 4)]) else p.heat(d.level) }
            val ws = tab.model.trackerSettings.weekStartDay.coerceIn(0, 6)
            val lead = s.calendar.firstOrNull()?.let { d ->
                val dow = java.time.LocalDate.ofEpochDay(d.day.toLong()).dayOfWeek.value - 1
                ((dow - ws) + 7) % 7
            } ?: 0
            val padded: List<CalendarDay?> = List(lead) { null } + s.calendar
            val weeks = padded.chunked(7)
            val square = 14.dp
            val gap = 3.dp
            val labelH = 16.dp
            val sideW = 16.dp
            val step = with(LocalDensity.current) { (square + gap).toPx() }
            val scroll = rememberScrollState()
            val measurer = rememberTextMeasurer()
            val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted, fontSize = 10.sp)
            val monthFmt = remember { java.time.format.DateTimeFormatter.ofPattern("MMM", Locale.ENGLISH) }
            val dayInitials = listOf("M", "T", "W", "T", "F", "S", "S")
            LaunchedEffect(weeks.size, scroll.maxValue) {
                val now = weeks.indexOfFirst { w -> w.any { it?.day == s.day } }
                scroll.scrollTo((((now + 5) * step).toInt() - scroll.viewportSize).coerceIn(0, scroll.maxValue))
            }
            Row(Modifier.fillMaxWidth()) {
                Column(Modifier.width(sideW).padding(top = labelH), verticalArrangement = Arrangement.spacedBy(gap)) {
                    repeat(7) { r ->
                        Box(Modifier.height(square), Alignment.CenterStart) {
                            if (r % 2 == 0) Text(dayInitials[(ws + r) % 7], style = axisStyle, maxLines = 1)
                        }
                    }
                }
                Box(Modifier.weight(1f).horizontalScroll(scroll)) {
                    Canvas(
                        Modifier.size((square + gap) * weeks.size - gap, labelH + (square + gap) * 7 - gap).pointerInput(weeks) {
                            detectTapGestures { at ->
                                val yOff = at.y - labelH.toPx()
                                if (yOff < 0f) return@detectTapGestures
                                weeks.getOrNull((at.x / step).toInt())?.getOrNull((yOff / step).toInt())?.let { if (it.count > 0) tab.openDay(it.day) }
                            }
                        },
                    ) {
                        val (side, round) = square.toPx() to CornerRadius(3.5.dp.toPx())
                        val topPx = labelH.toPx()
                        val line = 1.dp.toPx()
                        val eink = p.isEInk
                        var lastMRight = -1f
                        weeks.forEachIndexed { x, week ->
                            val firstOfMonth = week.filterNotNull().firstOrNull { java.time.LocalDate.ofEpochDay(it.day.toLong()).dayOfMonth == 1 }
                                ?: if (x == 0) week.filterNotNull().firstOrNull() else null
                            if (firstOfMonth != null) {
                                val m = measurer.measure(monthFmt.format(java.time.LocalDate.ofEpochDay(firstOfMonth.day.toLong())), axisStyle, maxLines = 1)
                                val lx = x * step
                                if (lx >= lastMRight && lx + m.size.width <= size.width) {
                                    drawText(m, topLeft = Offset(lx, 0f))
                                    lastMRight = lx + m.size.width + 4.dp.toPx()
                                }
                            }
                            week.forEachIndexed { y, d ->
                                if (d == null) return@forEachIndexed
                                val at = Offset(x * step, topPx + y * step)
                                if (eink) {
                                    // Days to come have a frame, today one around its cell.
                                    val ahead = d.day > s.day
                                    heatMark(if (ahead && d.level == 0) -1 else d.level, at, Size(side, side), p.text, if (ahead) line else 0f)
                                    if (d.day == s.day) (step - side).let { inkFrame(Offset(max(0f, at.x - it), max(0f, at.y - it)), Size(side + 2 * it, side + 2 * it), line, p.text) }
                                    return@forEachIndexed
                                }
                                drawRoundRect(fill(d), at, Size(side, side), round)
                                val edge = if (d.day == s.day) p.text else if (d.day > s.day) p.blue.copy(alpha = if (d.level == 0) .22f else .55f) else null
                                if (edge != null) drawRoundRect(edge, at + Offset(line / 2, line / 2), Size(side - line, side - line), round, Stroke(line))
                            }
                        }
                    }
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(5.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                val small = MaterialTheme.typography.bodySmall
                val shape = RoundedCornerShape(3.dp)
                Text("Less", color = p.muted, style = small)
                for (l in 0..4) HeatSwatch(l, p.heat(l), 11.dp, 3.dp)
                Text("More", color = p.muted, style = small)
                Spacer(Modifier.size(8.dp))
                Text("Coming up", color = p.muted, style = small)
                for (l in listOf(1, 3, 4)) HeatSwatch(l, fill(CalendarDay(Int.MAX_VALUE, 1, l)), 11.dp, 3.dp, ring = true, edge = p.blue.copy(alpha = .55f))
            }
        }
    }
}

@Composable
private fun ComingUpCard(s: ReviewStatistics) {
    val p = LocalYedu.current
    var asTable by remember { mutableStateOf(false) }
    var tapped by remember(s.coming) { mutableIntStateOf(-1) }
    val measurer = rememberTextMeasurer()
    val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted, fontSize = 10.sp)
    val sub = if (tapped in s.coming.indices) {
        val dayLbl = when (tapped) { 0 -> "Today"; 1 -> "Tomorrow"; else -> reviewDate(s.day + tapped) }
        "$dayLbl · ${many(s.coming[tapped], "card")}"
    } else {
        "${s.coming.size} days · about ${formatCount(s.comingMean)} cards a day"
    }
    YeduCard {
        ChartHeader("Coming up", sub, asTable) { asTable = !asTable }
        if (asTable) {
            SimpleTableHeader(listOf("Day", "Cards"))
            s.coming.forEachIndexed { i, n ->
                val label = when (i) { 0 -> "Today"; 1 -> "Tomorrow"; else -> reviewDate(s.day + i) }
                SimpleTableRow(listOf(label, formatCount(n)))
            }
        } else {
            val rawMax = s.coming.maxOrNull() ?: 0
            val (yTopVal, yTicks) = remember(rawMax) { niceNumericTicks(rawMax.coerceAtLeast(1).toDouble()) }
            val yTop = yTopVal.toFloat().coerceAtLeast(1f)
            val peakIdx = s.coming.indices.filter { s.coming[it] > 0 }.maxByOrNull { s.coming[it] }
            Canvas(
                Modifier.fillMaxWidth().height(132.dp)
                    .semantics { contentDescription = "Cards coming up over the next ${s.coming.size} days" }
                    .pointerInput(s.coming) {
                        detectTapGestures { at ->
                            val leftPx = 30.dp.toPx()
                            val n = s.coming.size.coerceAtLeast(1)
                            val w = (size.width - leftPx).coerceAtLeast(1f)
                            tapped = ((at.x - leftPx) / w * n).toInt().coerceIn(0, n - 1)
                        }
                    },
            ) {
                val leftPad = ((yTicks.maxOfOrNull { measurer.measure(formatCount(it.roundToInt()), axisStyle, maxLines = 1).size.width } ?: 0) + 6.dp.toPx())
                    .coerceAtLeast(26.dp.toPx())
                val topPad = 14.dp.toPx()
                val plotW = (size.width - leftPad).coerceAtLeast(1f)
                val plotH = (size.height - topPad).coerceAtLeast(1f)
                yTicks.forEach { tv ->
                    val gy = topPad + (1f - (tv.toFloat() / yTop).coerceIn(0f, 1f)) * plotH
                    drawLine(p.border.copy(alpha = 0.45f), Offset(leftPad, gy), Offset(size.width, gy), 1.dp.toPx())
                    val m = measurer.measure(formatCount(tv.roundToInt()), axisStyle, maxLines = 1)
                    drawText(m, topLeft = Offset((leftPad - 5.dp.toPx() - m.size.width).coerceAtLeast(0f), (gy - m.size.height / 2f).coerceIn(0f, size.height - m.size.height)))
                }
                val n = s.coming.size.coerceAtLeast(1)
                val gap = 3.dp.toPx()
                val bw = ((plotW - gap * (n - 1)) / n).coerceAtLeast(2f)
                val r = CornerRadius(3.dp.toPx())
                s.coming.forEachIndexed { i, v ->
                    val frac = if (v == 0) 0.02f else (v.toFloat() / yTop).coerceAtLeast(0.05f)
                    val h = plotH * frac
                    val bx = leftPad + i * (bw + gap)
                    val color = if (v == 0) p.border.soft(0.5f) else if (p.isEInk) p.text else if (i == tapped) p.teal else if (i == 0) p.accent else p.accent.copy(alpha = 0.72f)
                    drawRoundRect(color, Offset(bx, size.height - h), Size(bw, h), r)
                    val showVal = i == tapped || (tapped < 0 && i == peakIdx)
                    if (showVal && v > 0) {
                        val m = measurer.measure(formatCount(v), axisStyle.copy(color = p.text), maxLines = 1)
                        drawText(m, topLeft = Offset((bx + bw / 2f - m.size.width / 2f).coerceIn(leftPad, size.width - m.size.width), (size.height - h - m.size.height - 2.dp.toPx()).coerceAtLeast(0f)))
                    }
                }
            }
            Row(Modifier.fillMaxWidth().padding(start = 26.dp), Arrangement.SpaceBetween) {
                Text("Today", color = p.muted, style = MaterialTheme.typography.bodySmall)
                Text(reviewDate(s.day + (s.coming.size - 1).coerceAtLeast(0)), color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun TrueRetentionCard(s: ReviewStatistics) {
    val p = LocalYedu.current
    YeduCard {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Text("True retention", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
            Text("first answer of the day", color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        SimpleTableHeader(listOf("", "Today", "Week", "Month", "Year"))
        val names = listOf("Young", "Mature", "All")
        names.forEachIndexed { ri, name ->
            val row = s.retention.getOrNull(ri).orEmpty()
            val cells = listOf(name) + (0..3).map { ci -> row.getOrNull(ci)?.pct() ?: "—" }
            SimpleTableRow(cells, bold = ri == 2)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CharactersCard(ch: CharactersStat) {
    val p = LocalYedu.current
    var asTable by remember { mutableStateOf(false) }
    val codePoints = remember(ch.all) {
        buildList {
            var i = 0
            while (i < ch.all.length) {
                val cp = ch.all.codePointAt(i)
                add(String(Character.toChars(cp)))
                i += Character.charCount(cp)
            }
        }
    }
    val total = minOf(codePoints.size, ch.how.size)
    var shownCount by remember(ch) { mutableIntStateOf(120) }

    fun tileColors(how: Int): Pair<Color, Color> = when {
        p.isEInk -> if (how == 3) p.text to p.base else p.base to p.text
        how == 3 -> p.green.copy(alpha = if (p.dark) 0.34f else 0.25f) to p.green
        how == 2 -> p.teal.copy(alpha = if (p.dark) 0.30f else 0.22f) to p.teal
        how == 1 -> p.yellow.copy(alpha = if (p.dark) 0.30f else 0.22f) to p.yellow
        else -> p.surface to p.muted
    }

    // On e-ink a bar along the edge tells how far a character has come; a mature one is filled.
    fun Modifier.state(how: Int, shape: RoundedCornerShape) =
        if (p.isEInk) (if (how in 1..2) levelBar(how / 3f, p.text) else this).border(1.dp, p.border, shape) else this

    YeduCard {
        ChartHeader("Characters", "${formatCount(ch.begun)} of the ${formatCount(total)} most frequent", asTable) { asTable = !asTable }
        if (asTable) {
            SimpleTableHeader(listOf("State", "Characters", "Share"))
            for ((idx, label) in listOf(3 to "Mature", 2 to "Young", 1 to "Learning", 0 to "No card")) {
                val n = ch.counts[idx]
                val share = if (total > 0) "%.1f%%".format(Locale.ENGLISH, n * 100.0 / total) else "—"
                SimpleTableRow(listOf(label, formatCount(n), share))
            }
        } else {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((h, name) in listOf(3 to "Mature", 2 to "Young", 1 to "Learning", 0 to "No card")) {
                    val (bg, fg) = tileColors(h)
                    Text(
                        name, color = fg, style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.background(bg, RoundedCornerShape(6.dp)).clip(RoundedCornerShape(6.dp)).state(h, RoundedCornerShape(6.dp))
                            .padding(start = 7.dp, end = 7.dp, top = 2.dp, bottom = if (p.isEInk) 6.dp else 2.dp),
                    )
                }
            }
            val limit = minOf(total, shownCount)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                for (i in 0 until limit) {
                    val c = codePoints[i]
                    val (bg, fg) = tileColors(ch.how[i])
                    Box(
                        Modifier.size(26.dp).background(bg, RoundedCornerShape(5.dp))
                            .clip(RoundedCornerShape(5.dp)).state(ch.how[i], RoundedCornerShape(5.dp)),
                        contentAlignment = Alignment.Center,
                    ) { Text(c, color = fg, fontSize = 13.sp) }
                }
            }
            if (total > 120) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (limit < total) {
                        val nextStep = minOf(total - limit, 240)
                        TextButton({ shownCount = minOf(total, shownCount + 240) }) {
                            Text("Show $nextStep more (${formatCount(limit)} / ${formatCount(total)})")
                        }
                    }
                    if (limit > 120) {
                        TextButton({ shownCount = 120 }) {
                            Text("Show fewer")
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun HoursCard(s: ReviewStatistics) {
    val p = LocalYedu.current
    var asTable by remember { mutableStateOf(false) }
    var tapped by remember(s.hours) { mutableIntStateOf(-1) }
    val measurer = rememberTextMeasurer()
    val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted, fontSize = 10.sp)
    val sub = if (tapped in s.hours.indices) {
        val k = s.hours[tapped]
        val pct = k.part?.let { " · %.0f%%".format(Locale.ENGLISH, it * 100) }.orEmpty()
        "%02d:00 · ${many(k.all, "answer")}$pct".format(Locale.ENGLISH, tapped)
    } else "last year"
    YeduCard {
        ChartHeader("Answers by hour", sub, asTable) { asTable = !asTable }
        if (asTable) {
            SimpleTableHeader(listOf("Hour", "Answers", "Remembered"))
            s.hours.forEachIndexed { h, k ->
                if (k.all > 0) SimpleTableRow(listOf("%02d:00".format(Locale.ENGLISH, h), formatCount(k.all), k.pct()))
            }
        } else {
            val rawMax = s.hours.maxOfOrNull { it.all } ?: 0
            val (yTopVal, yTicks) = remember(rawMax) { niceNumericTicks(rawMax.coerceAtLeast(1).toDouble()) }
            val yTop = yTopVal.toFloat().coerceAtLeast(1f)
            val peakIdx = s.hours.indices.filter { s.hours[it].all > 0 }.maxByOrNull { s.hours[it].all }
            Canvas(
                Modifier.fillMaxWidth().height(118.dp)
                    .semantics { contentDescription = "Answers by hour of the day" }
                    .pointerInput(s.hours) {
                        detectTapGestures { at ->
                            val leftPx = 30.dp.toPx()
                            val n = s.hours.size.coerceAtLeast(1)
                            val w = (size.width - leftPx).coerceAtLeast(1f)
                            tapped = ((at.x - leftPx) / w * n).toInt().coerceIn(0, n - 1)
                        }
                    },
            ) {
                val leftPad = ((yTicks.maxOfOrNull { measurer.measure(formatCount(it.roundToInt()), axisStyle, maxLines = 1).size.width } ?: 0) + 6.dp.toPx())
                    .coerceAtLeast(26.dp.toPx())
                val topPad = 14.dp.toPx()
                val plotW = (size.width - leftPad).coerceAtLeast(1f)
                val plotH = (size.height - topPad).coerceAtLeast(1f)
                yTicks.forEach { tv ->
                    val gy = topPad + (1f - (tv.toFloat() / yTop).coerceIn(0f, 1f)) * plotH
                    drawLine(p.border.copy(alpha = 0.45f), Offset(leftPad, gy), Offset(size.width, gy), 1.dp.toPx())
                    val m = measurer.measure(formatCount(tv.roundToInt()), axisStyle, maxLines = 1)
                    drawText(m, topLeft = Offset((leftPad - 5.dp.toPx() - m.size.width).coerceAtLeast(0f), (gy - m.size.height / 2f).coerceIn(0f, size.height - m.size.height)))
                }
                val n = s.hours.size.coerceAtLeast(1)
                val gap = 3.dp.toPx()
                val bw = ((plotW - gap * (n - 1)) / n).coerceAtLeast(2f)
                val r = CornerRadius(3.dp.toPx())
                s.hours.forEachIndexed { i, k ->
                    val frac = if (k.all == 0) 0.02f else (k.all.toFloat() / yTop).coerceAtLeast(0.05f)
                    val h = plotH * frac
                    val bx = leftPad + i * (bw + gap)
                    val color = if (k.all == 0) p.border.soft(0.5f) else if (p.isEInk) p.text else if (i == tapped) p.accent else p.teal.copy(alpha = 0.78f)
                    drawRoundRect(color, Offset(bx, size.height - h), Size(bw, h), r)
                    val showVal = i == tapped || (tapped < 0 && i == peakIdx)
                    if (showVal && k.all > 0) {
                        val m = measurer.measure(formatCount(k.all), axisStyle.copy(color = p.text), maxLines = 1)
                        drawText(m, topLeft = Offset((bx + bw / 2f - m.size.width / 2f).coerceIn(leftPad, size.width - m.size.width), (size.height - h - m.size.height - 2.dp.toPx()).coerceAtLeast(0f)))
                    }
                }
            }
            Row(Modifier.fillMaxWidth().padding(start = 26.dp), Arrangement.SpaceBetween) {
                for (t in listOf("00:00", "06:00", "12:00", "18:00", "23:00")) Text(t, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun PredictionCard(loading: Boolean, pred: ReviewPrediction?) {
    val p = LocalYedu.current
    var asTable by remember { mutableStateOf(false) }
    val sub = when {
        loading -> "Checking your answers…"
        pred != null && pred.answers > 0 -> "${many(pred.answers, "repeat")} · off by %.1f%% on average".format(Locale.ENGLISH, pred.off)
        else -> "Not enough repeats yet"
    }
    YeduCard {
        ChartHeader("How well the prediction fits", sub, asTable) { asTable = !asTable }
        when {
            loading -> Text("Comparing predicted chances with your answers…", color = p.muted, style = MaterialTheme.typography.bodySmall)
            pred == null || pred.bands.isEmpty() -> Text("Answer more repeats to see how closely predictions match your memory.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            asTable -> {
                SimpleTableHeader(listOf("Chance", "Predicted", "Remembered", "Answers"))
                for (b in pred.bands) {
                    SimpleTableRow(listOf("${b.from}–${b.to}%", "%.1f%%".format(Locale.ENGLISH, b.said * 100), b.was.pct(), formatCount(b.was.all)))
                }
            }
            else -> {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (b in pred.bands) {
                        val actual = (b.was.part ?: 0.0).toFloat().coerceIn(0f, 1f)
                        val said = b.said.toFloat().coerceIn(0f, 1f)
                        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                            Text("${b.from}–${b.to}%", Modifier.width(56.dp), color = p.muted, style = MaterialTheme.typography.labelSmall)
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                Box(Modifier.fillMaxWidth().height(if (p.isEInk) 9.dp else 6.dp).clip(CircleShape).tile(p.surface, CircleShape)) {
                                    Box(Modifier.fillMaxHeight().fillMaxWidth(said).clip(CircleShape).partFill(1, p.blue.copy(alpha = 0.75f)).inkEdge(CircleShape))
                                }
                                Box(Modifier.fillMaxWidth().height(if (p.isEInk) 9.dp else 6.dp).clip(CircleShape).tile(p.surface, CircleShape)) {
                                    Box(Modifier.fillMaxHeight().fillMaxWidth(actual).clip(CircleShape).background(if (p.isEInk) p.text else p.green))
                                }
                            }
                            Text("${(actual * 100).roundToInt()}%", Modifier.width(38.dp), textAlign = TextAlign.End, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                        LegendDot(p.blue.copy(alpha = 0.75f), "Predicted", 1)
                        LegendDot(p.green, "Remembered", 0)
                    }
                }
            }
        }
    }
}

@Composable
private fun LegendDot(color: Color, label: String, slot: Int) = Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
    PartSwatch(slot, color)
    Text(label, color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun SimpleTableHeader(cols: List<String>) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        cols.forEachIndexed { i, c ->
            Text(c, Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.labelSmall, textAlign = if (i == 0) TextAlign.Start else TextAlign.End)
        }
    }
    HorizontalDivider(color = p.border.soft(0.5f))
}

@Composable
private fun SimpleTableRow(cols: List<String>, modifier: Modifier = Modifier, bold: Boolean = false) {
    val p = LocalYedu.current
    Row(modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        cols.forEachIndexed { i, c ->
            Text(
                c, Modifier.weight(1f),
                color = if (i == 0 || bold) p.text else p.text.soft(0.85f),
                fontWeight = if (bold) FontWeight.SemiBold else FontWeight.Normal,
                style = MaterialTheme.typography.bodySmall,
                textAlign = if (i == 0) TextAlign.Start else TextAlign.End,
            )
        }
    }
    HorizontalDivider(color = p.border.soft(0.25f))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun StatsScopeSheet(tab: ReviewTab, st: ReviewStats, close: () -> Unit) = YeduSheet(close) {
    val p = LocalYedu.current
    PagedColumn(
        modifier = Modifier.fillMaxWidth(),
        inner = Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        SheetTitle("Statistics for", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
        PartTitle("Deck")
        ScopeRow("All decks", st.deck == null, 0) { st.deck = null; st.refresh() }
        for (r in tab.summary?.decks.orEmpty()) {
            ScopeRow(r.name, st.deck == r.id, r.depth) { st.deck = r.id; st.refresh() }
        }
        if (st.offeredLangs.isNotEmpty()) {
            PartTitle("Language")
            ScopeRow("All languages", st.lang == null, 0) { st.lang = null; st.refresh() }
            for ((code, name) in st.offeredLangs) {
                ScopeRow(name, st.lang == code, 0) { st.lang = code; st.refresh() }
            }
        }
        ReviewButton("Done", Modifier.fillMaxWidth(), main = true, onClick = close)
    }
}

@Composable
private fun ScopeRow(label: String, on: Boolean, depth: Int, onClick: () -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick)
            .padding(start = (depth.coerceAtMost(5) * 14).dp, top = 9.dp, bottom = 9.dp),
        Arrangement.SpaceBetween, Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), color = if (on) p.accentText else p.text, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal)
        if (on) Symbol(Glyph.Confirm, p.accentText, 18)
    }
}
