package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.NumberFormat
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale

/** A book on the running-total chart: its dot sits where half its characters had been read. */
private data class RunBook(val id: String, val title: String, val chars: Long, val halfDay: Long, val firstDay: Long, val lastDay: Long)

/**
 * Desktop Library Stats › "Characters read over time": the running total of characters
 * read from the first reading day to today (at least 7 days), a dot per book at the day
 * half its characters had been read, its title beside it where there is room (most
 * characters first, as on desktop); a title opens its book.
 */
@Composable
internal fun CharactersOverTime(
    all: Map<Long, DailyReading>,
    goalListening: Boolean,
    language: BookLanguage,
    today: LocalDate,
    locale: Locale,
    onOpenBookById: ((String) -> Boolean)?,
) {
    val p = LocalYedu.current
    val end = today.toEpochDay()
    val read = remember(all, goalListening, end) {
        all.mapValues { (_, d) ->
            if (!goalListening) d else d.copy(chars = d.chars + d.listenChars,
                books = d.books.map { b -> b.copy(chars = b.chars + b.listenChars) })
        }.filter { (day, rec) -> day <= end && rec.chars > 0 }
    }
    if (read.isEmpty()) return
    val first = minOf(read.keys.min(), end - 6)
    val running = remember(read, first, end) {
        var sum = 0L
        LongArray((end - first + 1).toInt()) { i -> sum += read[first + i]?.chars ?: 0; sum }
    }
    val books = remember(read, language) {
        val perBook = LinkedHashMap<String, MutableList<Pair<Long, Int>>>()
        val titles = HashMap<String, String>()
        read.toSortedMap().forEach { (day, rec) ->
            rec.books.filter { it.chars > 0 }.forEach {
                perBook.getOrPut(it.bookId, ::mutableListOf).add(day to it.chars)
                titles[it.bookId] = it.bookTitle
            }
        }
        perBook.map { (id, days) ->
            val total = days.sumOf { it.second.toLong() }
            var cum = 0L
            val half = days.first { cum += it.second; cum * 2 >= total }.first
            val raw = titles[id].orEmpty()
            val label = io.github.caocaochan.hanstat.readerbridge.statsShortBookTitle(raw, language.dictCode)
            RunBook(id, label, total, half, days.first().first, days.last().first)
        }.sortedByDescending { it.chars }
    }
    val total = running.last()
    val measurer = rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall.copy(color = p.text)
    val axisStyle = TextStyle(fontSize = 10.sp, color = p.muted)
    val number = NumberFormat.getIntegerInstance(locale)
    // Title boxes of the last drawing, for taps.
    val hits = remember { ArrayList<Pair<Rect, String>>() }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        val unit = language.countUnitPlural
        val heading = when {
            language == BookLanguage.Korean -> "Syllables read over time"
            language.isLatin -> "Words read over time"
            else -> "Characters read over time"
        }
        SectionHeading(heading)
        Text(
            "All time · ${number.format(total)} $unit since ${LocalDate.ofEpochDay(read.keys.min()).format(DateTimeFormatter.ofPattern("d MMM yyyy", locale))}",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        Canvas(
            Modifier.fillMaxWidth().height(220.dp).pointerInput(onOpenBookById, books) {
                detectTapGestures { at ->
                    val hit = hits.firstOrNull { it.first.inflate(8.dp.toPx()).contains(at) } ?: return@detectTapGestures
                    val _ = onOpenBookById?.invoke(hit.second)
                }
            },
        ) {
            val axisH = 18.dp.toPx()
            val top = 8.dp.toPx()
            val (yTopVal, yTickVals) = niceNumericTicks(total.toDouble().coerceAtLeast(1.0))
            val yTickLabels = yTickVals.map { formatCompactCount(it.toLong()) }
            val leftPad = ((yTickLabels.maxOfOrNull { measurer.measure(it, axisStyle, maxLines = 1).size.width } ?: 0) + 8.dp.toPx())
                .coerceAtLeast(28.dp.toPx())
            val plot = Rect(leftPad, top, size.width, size.height - axisH)
            val span = (end - first).coerceAtLeast(1).toFloat()
            val max = yTopVal.toFloat().coerceAtLeast(1f)
            fun x(day: Long) = plot.left + (day - first) / span * plot.width
            fun y(v: Long) = plot.bottom - (v / max).coerceIn(0f, 1f) * plot.height
            // Horizontal gridlines and Y-axis tick labels.
            yTickVals.forEachIndexed { idx, tv ->
                val gy = plot.bottom - (tv.toFloat() / max).coerceIn(0f, 1f) * plot.height
                drawLine(p.border.copy(alpha = 0.45f), Offset(plot.left, gy), Offset(plot.right, gy), 1.dp.toPx())
                val m = measurer.measure(yTickLabels[idx], axisStyle, maxLines = 1)
                drawText(
                    m,
                    topLeft = Offset(
                        (plot.left - 5.dp.toPx() - m.size.width).coerceAtLeast(0f),
                        (gy - m.size.height / 2f).coerceIn(0f, plot.bottom - m.size.height),
                    ),
                )
            }
            // Curve with a light fill.
            val line = Path()
            running.forEachIndexed { i, v ->
                val px = x(first + i)
                if (i == 0) line.moveTo(px, y(v)) else line.lineTo(px, y(v))
            }
            val fill = Path().apply {
                addPath(line)
                lineTo(plot.right, plot.bottom)
                lineTo(plot.left, plot.bottom)
                close()
            }
            drawPath(fill, p.accent.tint(0.14f))
            drawPath(line, p.accent, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round))
            drawLine(p.border, Offset(plot.left, plot.bottom), Offset(plot.right, plot.bottom), 1.dp.toPx())
            // Date labels: as many as fit, days or months by span.
            val room = (plot.width / 72.dp.toPx()).toInt().coerceAtLeast(2)
            val days = end - first
            val ticks: List<Pair<Long, String>> = if (days / 30 >= room - 1) {
                val months = ((days / 30) / (room - 1) + 1).toInt().coerceAtLeast(1)
                val fmt = DateTimeFormatter.ofPattern("MMM yy", locale)
                generateSequence(LocalDate.ofEpochDay(first).withDayOfMonth(1).plusMonths(1)) { it.plusMonths(months.toLong()) }
                    .takeWhile { it.toEpochDay() <= end }
                    .map { it.toEpochDay() to fmt.format(it) }
                    .toList()
            } else {
                val step = ((days + room - 1) / room).coerceAtLeast(1)
                val fmt = DateTimeFormatter.ofPattern("d MMM", locale)
                generateSequence(first) { it + step }.takeWhile { it <= end }
                    .map { it to fmt.format(LocalDate.ofEpochDay(it)) }.toList()
            }
            ticks.forEach { (d, label) ->
                val m = measurer.measure(label, axisStyle)
                val lx = (x(d) - m.size.width / 2f).coerceIn(plot.left, size.width - m.size.width)
                drawText(m, topLeft = Offset(lx, plot.bottom + 3.dp.toPx()))
            }
            // Dots, then titles where they fit clear of each other and of the curve.
            hits.clear()
            val placed = ArrayList<Rect>()
            val gap = 6.dp.toPx()
            books.forEach { b ->
                val dot = Offset(x(b.halfDay), y(running[(b.halfDay - first).toInt().coerceIn(0, running.lastIndex)]))
                drawCircle(p.peach, 4.dp.toPx(), dot)
                val m = measurer.measure(b.title, labelStyle)
                val w = m.size.width.toFloat()
                val h = m.size.height.toFloat()
                // The curve only rises: above-left clears it if its bottom is above the curve at its right edge.
                val candidates = listOf(
                    Offset(dot.x - w - gap, dot.y - h - gap),
                    Offset(dot.x - w - gap, dot.y + gap),
                    Offset(dot.x - w / 2f, dot.y - h - 3 * gap),
                    Offset(dot.x + gap, dot.y + gap),
                    Offset(dot.x - w - gap, dot.y - 2 * h - gap),
                )
                val spot = candidates.map { Rect(it, Size(w, h)) }.firstOrNull { r ->
                    r.left >= plot.left && r.right <= size.width && r.top >= 0f && r.bottom <= plot.bottom &&
                        placed.none { it.overlaps(r) } && clearOfCurve(r, plot, span, running, ::y)
                } ?: return@forEach
                placed += spot
                hits += spot to b.id
                drawLine(p.muted, dot, Offset(spot.center.x.coerceIn(spot.left, spot.right), if (spot.bottom < dot.y) spot.bottom else spot.top), 1.dp.toPx())
                drawText(m, topLeft = spot.topLeft)
            }
        }
        BookStrip(books, first, end, onOpenBookById)
    }
}

/**
 * Desktop's book strip under the chart: a bar per book from its first to its last day,
 * packed into rows without overlapping inclusive date ranges, shades
 * alternating along a row; a bar opens its book.
 */
@Composable
private fun BookStrip(books: List<RunBook>, first: Long, end: Long, onOpenBookById: ((String) -> Boolean)?) {
    val p = LocalYedu.current
    val rows = remember(books) {
        val spans = books.map { b ->
            io.github.caocaochan.hanstat.readerbridge.DaySpan(b.firstDay.toInt(), b.lastDay.toInt())
        }
        io.github.caocaochan.hanstat.readerbridge.statsPackInclusiveSpans(spans).mapNotNull { entry ->
            books.getOrNull(entry.index.toInt())?.let { it to entry.row.toInt() }
        }
    }
    val count = (rows.maxOfOrNull { it.second } ?: return) + 1
    val hits = remember { ArrayList<Pair<Rect, String>>() }
    Canvas(
        Modifier.fillMaxWidth().height((count * 12).dp).pointerInput(onOpenBookById, books) {
            detectTapGestures { at ->
                (hits.firstOrNull { it.first.contains(at) } ?: hits.firstOrNull { it.first.inflate(6.dp.toPx()).contains(at) })?.let { val _ = onOpenBookById?.invoke(it.second) }
            }
        },
    ) {
        hits.clear()
        val span = (end - first).coerceAtLeast(1).toFloat()
        fun x(day: Long) = (day - first) / span * size.width
        val h = 8.dp.toPx()
        val seen = IntArray(count)
        rows.forEach { (b, k) ->
            // Centred on its days, half a day either side.
            val half = size.width / span / 2f
            val left = (x(b.firstDay) - half).coerceIn(0f, size.width - 4.dp.toPx())
            val right = maxOf(x(b.lastDay) + half, left + 4.dp.toPx()).coerceAtMost(size.width)
            val rect = Rect(left, k * 12.dp.toPx(), right, k * 12.dp.toPx() + h)
            val even = seen[k]++ % 2 == 0
            val shade = if (even) p.accent else p.mauve
            if (p.isEInk && !even) inkFrame(rect.topLeft, rect.size, 1.dp.toPx(), p.text)
            else drawRoundRect(shade.soft(0.8f), rect.topLeft, rect.size, androidx.compose.ui.geometry.CornerRadius(3.dp.toPx()))
            hits += rect to b.id
        }
    }
}

/** Whether a label box stays off the running-total curve (which never falls). */
private fun clearOfCurve(r: Rect, plot: Rect, span: Float, running: LongArray, y: (Long) -> Float): Boolean {
    fun curveAt(px: Float): Float {
        val i = ((px - plot.left) / plot.width * span).toInt().coerceIn(0, running.lastIndex)
        return y(running[i])
    }
    return r.bottom <= curveAt(r.right) || r.top >= curveAt(r.left)
}

/**
 * Desktop `run_books`: a book marked read with dates spreads the characters the reader
 * didn't time (its characters when marked, less those timed) evenly over its days. A start
 * alone runs to the day it was marked; a finish alone is one day.
 */
internal fun withDatedBooks(
    timed: Map<Long, DailyReading>,
    dated: List<ReadBookRecord>,
    dayStartHour: Int = 4,
    goalListening: Boolean = false,
    today: Long = localReadingDayEpoch(dayStartHour),
): Map<Long, DailyReading> {
    if (dated.isEmpty()) return timed
    val totals = HashMap<String, Long>()
    for (day in timed.values) for (book in day.books) {
        val counted = book.chars.toLong() + if (goalListening) book.listenChars else 0
        totals[book.bookId] = (totals[book.bookId] ?: 0L) + counted
    }
    val out = timed.toMutableMap()
    for (b in dated.distinctBy { it.bookId }) {
        if (b.han !in 1L..Int.MAX_VALUE.toLong() || (b.finished == null && b.markedAt <= 0L)) continue
        val last = b.finished ?: localReadingDayEpoch(dayStartHour, b.markedAt)
        val first = b.started ?: last
        if (first < LocalDate.of(1900, 1, 1).toEpochDay() || last > today || first > last) continue
        val alreadyTimed = totals[b.bookId] ?: 0L
        val rest = b.han - alreadyTimed
        if (rest <= 0) continue
        val firstInt = first.toInt()
        val lastInt = last.toInt()
        val extraU64 = rest.toULong()
        for (day in first..last) {
            val d = day.toInt()
            val share = (
                io.github.caocaochan.hanstat.readerbridge.statsDatedBookThrough(firstInt, lastInt, extraU64, d + 1) -
                    io.github.caocaochan.hanstat.readerbridge.statsDatedBookThrough(firstInt, lastInt, extraU64, d)
                ).toInt()
            if (share == 0) break
            val prev = out[day] ?: DailyReading(day)
            val list = prev.books.toMutableList()
            val at = list.indexOfFirst { it.bookId == b.bookId }
            if (at >= 0) list[at] = list[at].copy(chars = list[at].chars + share)
            else list += BookDayReading(b.bookId, b.title, 0, share)
            out[day] = prev.copy(chars = prev.chars + share, manualChars = prev.manualChars + share, books = list)
        }
    }
    return out
}
