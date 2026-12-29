package io.github.caocaochan.hanstat

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/** Everything recorded on one day. */
internal fun progressDay(day: Long) = progressStart(null, "tab" to "Calendar", "shown" to day, "day" to day)

/** How the vocabulary grew, or the history of one word. */
internal fun progressWords(word: String? = null) = progressStart(word, "tab" to "Vocabulary")

/** The first query of the Progress page: a word, a section, or where it was left. */
internal fun progressStart(word: String? = null, vararg place: Pair<String, Any>) = JSONObject().apply {
    if (word != null) put("word", word).put("tab", "Vocabulary")
    place.forEach { put(it.first, it.second) }
    if (length() == 0) put("restore", true)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun VocabularyHistoryRow(row: JSONObject, host: RowHost) {
    val activate = host.activate
    if (row.has("input")) return RowInput(row, host)
    if (row.has("cover")) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            CoverImage(host.cover(row.getString("cover")))
            val rest = remember(row) { JSONObject(row.toString()).apply { remove("cover") } }
            Box(Modifier.weight(1f)) { VocabularyHistoryRow(rest, host) }
        }
        return
    }
    val p = LocalYedu.current
    val colors = listOf(p.green, p.teal, p.mauve, p.blue, p.peach, p.yellow)
    val hit = row.has("patch") || row.optString("word").isNotEmpty()
    Column(
        Modifier.fillMaxWidth().then(if (hit) Modifier.clickable { activate(row) }.padding(vertical = 6.dp) else Modifier),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (row.has("label")) Text(row.getString("label"),
            color = if (hit) p.accentInk ?: p.accent else p.text,
            style = if (row.optBoolean("headline")) MaterialTheme.typography.titleLarge
                else if (row.optBoolean("strong")) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodyMedium)
        row.optJSONArray("bar")?.let { parts ->
            val picks = row.optJSONArray("picks")
            val patterns = if (p.isEInk) List(6) { patternBrush(it) } else emptyList()
            Canvas(Modifier.fillMaxWidth().height(if (picks == null) 10.dp else 16.dp).tile(p.border)
                .then(if (picks == null) Modifier else Modifier.pointerInput(row) {
                    // The buttons below open the same parts.
                    detectTapGestures { at ->
                        var left = at.x / size.width * row.getInt("max")
                        var i = 0
                        while (i < parts.length() && left >= parts.getInt(i)) left -= parts.getInt(i++)
                        picks.optJSONObject(i)?.let { activate(JSONObject().put("patch", it)) }
                    }
                })) {
                var x = 0f
                repeat(parts.length()) { i ->
                    val width = size.width * parts.getInt(i) / row.getInt("max")
                    if (patterns.isEmpty()) drawRect(colors[i % 6], Offset(x, 0f), Size(width, size.height))
                    else if (width > 0) { drawRect(patterns[i % 6], Offset(x, 0f), Size(width, size.height)); inkFrame(Offset(x, 0f), Size(width, size.height), 1.dp.toPx(), p.text) }
                    x += width
                }
            }
        }
        row.optJSONArray("heat")?.let { days ->
            val start = row.getInt("start")
            val measurer = androidx.compose.ui.text.rememberTextMeasurer()
            val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted)
            val monthFmt = java.time.format.DateTimeFormatter.ofPattern("MMM", java.util.Locale.ENGLISH)
            val monthHeaders = remember(start, days.length(), axisStyle) {
                buildList {
                    var lastMonth = -1
                    for (i in 0 until days.length()) {
                        val d = java.time.LocalDate.ofEpochDay((start + i).toLong())
                        if (d.monthValue != lastMonth) {
                            lastMonth = d.monthValue
                            add((i / 7) to measurer.measure(monthFmt.format(d), axisStyle, maxLines = 1))
                        }
                    }
                }
            }
            val startDow = (java.time.LocalDate.ofEpochDay(start.toLong()).dayOfWeek.value - 1).coerceIn(0, 6)
            val dayInitials = listOf("M", "T", "W", "T", "F", "S", "S")
            Canvas(Modifier.fillMaxWidth().height(122.dp)
                .semantics { contentDescription = "Reviews over the past year. Tap a day to inspect." }
                .pointerInput(start) {
                    detectTapGestures { point ->
                        val leftPx = 16.dp.toPx()
                        val topPx = 16.dp.toPx()
                        val w = ((size.width - leftPx) / 53f).coerceAtLeast(1f)
                        val h = ((size.height - topPx) / 7f).coerceAtLeast(1f)
                        val col = ((point.x - leftPx) / w).toInt()
                        val rowI = ((point.y - topPx) / h).toInt()
                        val index = col * 7 + rowI
                        if (col >= 0 && rowI in 0..6 && index in 0 until days.length()) activate(JSONObject().put("patch",
                            JSONObject().put("end", start + index).put("page", 0)))
                    }
                }) {
                val leftPx = 16.dp.toPx()
                val topPx = 16.dp.toPx()
                val w = (size.width - leftPx) / 53f
                val h = (size.height - topPx) / 7f
                var lastLabelRight = -1f
                monthHeaders.forEach { (col, m) ->
                    val lx = leftPx + col * w
                    if (lx >= lastLabelRight && lx + m.size.width <= size.width) {
                        drawText(m, topLeft = Offset(lx, 0f))
                        lastLabelRight = lx + m.size.width + 4.dp.toPx()
                    }
                }
                for (r in listOf(0, 2, 4)) {
                    val m = measurer.measure(dayInitials[(startDow + r) % 7], axisStyle, maxLines = 1)
                    drawText(m, topLeft = Offset(0f, topPx + r * h + (h - m.size.height) / 2f))
                }
                repeat(days.length()) { i ->
                    val n = days.getInt(i)
                    val tl = Offset(leftPx + (i / 7) * w, topPx + (i % 7) * h)
                    if (p.isEInk) heatMark(if (n == 0) 0 else (1 + n / 8).coerceAtMost(4), tl, Size(w * .85f, h * .85f), p.text)
                    else drawRect(if (n == 0) p.border else p.green.copy(alpha = (0.35f + n / 30f).coerceAtMost(1f)),
                        tl, Size(w * .85f, h * .85f))
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Fewer", color = p.muted, style = MaterialTheme.typography.labelSmall)
                listOf(0, 4, 12, 24, 30).forEachIndexed { idx, sample ->
                    val col = if (sample == 0) p.border else p.green.copy(alpha = (0.35f + sample / 30f).coerceAtMost(1f))
                    HeatSwatch(idx, col, 10.dp, 2.dp)
                }
                Text("More", color = p.muted, style = MaterialTheme.typography.labelSmall)
            }
        }
        if (row.has("calendar")) RowCalendar(row, activate)
        if (row.has("image")) RowImage(row, host)
        if (row.has("plot")) RowPlot(row, activate)
        if (row.has("grid")) RowGrid(row, activate)
        if (row.has("matrix")) RowMatrix(row, activate)
        if (row.has("table")) RowTable(row, activate)
        row.optJSONArray("covers")?.let { ids ->
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                ids.orEmptyStrings().forEach { CoverImage(host.cover(it)) }
            }
        }
        val buttons = row.objects("buttons").filter { it.optString("action") != "scan" }
        // The section switcher stays one line, so the page starts high up.
        if (row.optBoolean("nav")) {
            val scroll = rememberScrollState()
            // The chosen one is never out of sight.
            var chosen by remember { mutableStateOf(0 to 0) }
            LaunchedEffect(chosen, scroll.viewportSize, scroll.maxValue) {
                val (from, to) = chosen
                if (from < scroll.value || to > scroll.value + scroll.viewportSize) scroll.scrollTo(to - scroll.viewportSize * 3 / 4)
            }
            Row(Modifier.horizontalScroll(scroll), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                buttons.forEach { b ->
                    val on = b.optBoolean("on")
                    FilterChip(on, { activate(b) }, label = { Text(b.getString("label")) }, modifier = if (!on) Modifier else Modifier.onPlaced {
                        val x = it.positionInParent().x.toInt()
                        chosen = x to x + it.size.width
                    })
                }
            }
        }
        else if (buttons.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            buttons.forEachIndexed { index, b ->
                val label = b.getString("label")
                if (b.has("on")) FilterChip(b.getBoolean("on"), { activate(b) }, label = {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        val slot = (index + row.optInt("first")) % 6
                        // On paper of its own, as a chosen chip is black.
                        if (row.optBoolean("legend") && p.isEInk) Box(Modifier.background(p.base).padding(1.5.dp)) { if (row.optBoolean("lines")) DashSwatch(slot) else PartSwatch(slot, p.text) }
                        else if (row.optBoolean("legend")) Box(Modifier.size(10.dp).background(colors[(index + row.optInt("first")) % 6]))
                        Text(label)
                    }
                })
                else AssistChip({ activate(b) }, label = { Text(label) })
            }
        }
    }
}
