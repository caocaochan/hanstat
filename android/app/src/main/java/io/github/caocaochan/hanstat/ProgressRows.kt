package io.github.caocaochan.hanstat

import android.graphics.BitmapFactory
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

internal fun JSONObject.strings(key: String) = optJSONArray(key)?.let { a -> List(a.length()) { a.optString(it) } }.orEmpty()
@Composable internal fun seriesColors() = LocalYedu.current.let { listOf(it.green, it.teal, it.mauve, it.blue, it.peach, it.yellow) }

/** What the rows of a page need from around them. */
internal class RowHost(
    val cover: (String) -> File? = { null },
    /** Values typed into the page, applied together with the next action. */
    val typed: MutableMap<String, String> = mutableMapOf(),
    /** The picture a recap describes, as it will be saved. */
    val picture: android.graphics.Bitmap? = null,
    val activate: (JSONObject) -> Unit,
)

@Composable
internal fun CoverImage(file: File?) {
    val existing = file?.takeIf { it.isFile }
    val key = existing?.let { it.path + it.lastModified() }
    val image by produceState(key?.let(progressCovers::get), key) {
        if (key != null && existing != null && value == null) value = withContext(Dispatchers.IO) {
            decodeSampledCover(existing.path, 320)?.also { progressCovers.put(key, it) }
        }
    }
    val shape = Modifier.size(44.dp, 64.dp).clip(RoundedCornerShape(4.dp)).tile(LocalYedu.current.border, RoundedCornerShape(4.dp))
    image?.let { Image(it, null, shape, contentScale = ContentScale.Crop) } ?: Box(shape)
}

@Composable
internal fun RowInput(row: JSONObject, host: RowHost) {
    val key = row.getString("input")
    val initial = row.optString("value")
    var text by remember(key, initial) { mutableStateOf(host.typed[key] ?: initial) }
    OutlinedTextField(text, { text = it; host.typed[key] = it }, Modifier.fillMaxWidth(),
        label = { Text(row.optString("label") + if (row.optString("kind") == "date") " · YYYY-MM-DD" else "") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(
            keyboardType = if (row.optString("kind") == "number") KeyboardType.Decimal else KeyboardType.Text,
            imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions { host.activate(JSONObject().put("patch", JSONObject().put("page", 0))) })
}

/** Lines or bars over time. A tap or drag reads one point, and "Open" drills into it. */
@Composable
internal fun RowPlot(row: JSONObject, activate: (JSONObject) -> Unit) {
    val p = LocalYedu.current
    val plot = row.getJSONObject("plot")
    val first = plot.optInt("first")
    val colors = seriesColors().let { c -> List(c.size) { c[(it + first) % c.size] } }
    val labels = plot.strings("labels")
    if (labels.isEmpty()) return
    var chosen by remember(plot, labels.size, plot.optString("range")) { mutableIntStateOf(labels.lastIndex) }
    val eink = p.isEInk
    val patterns = if (eink) List(6) { patternBrush((it + first) % 6) } else emptyList()
    val series = plot.objects("series").withIndex().filter { it.value.optBoolean("on", true) }
    val bars = plot.optBoolean("bars")
    val pick = plot.optJSONArray("picks")?.optJSONObject(chosen)
    val yTicks = plot.optJSONArray("ticks")?.let { arr -> List(arr.length()) { arr.optString(it) } }.orEmpty()
    val measurer = rememberTextMeasurer()
    val tickStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted)
    fun step(by: Int): Boolean { chosen = (chosen + by).coerceIn(0, labels.lastIndex); return true }
    Text(labels[chosen], fontWeight = FontWeight.Medium)
    Canvas(Modifier.fillMaxWidth().height(170.dp)
        .semantics {
            contentDescription = "Chart. " + plot.optString("range")
            stateDescription = labels[chosen]
            customActions = listOf(
                CustomAccessibilityAction("Previous point") { step(-1) },
                CustomAccessibilityAction("Next point") { step(1) })
        }
        .pointerInput(labels.size, yTicks) {
            detectTapGestures {
                val leftPx = if (yTicks.isNotEmpty()) 36.dp.toPx() else 0f
                val w = (size.width - leftPx).coerceAtLeast(1f)
                chosen = ((it.x - leftPx) * labels.size / w).toInt().coerceIn(0, labels.lastIndex)
            }
        }
        .pointerInput(labels.size, yTicks) {
            detectHorizontalDragGestures { change, _ ->
                change.consume()
                val leftPx = if (yTicks.isNotEmpty()) 36.dp.toPx() else 0f
                val w = (size.width - leftPx).coerceAtLeast(1f)
                chosen = ((change.position.x - leftPx) * labels.size / w).toInt().coerceIn(0, labels.lastIndex)
            }
        }) {
        val leftPad = if (yTicks.isNotEmpty()) {
            (yTicks.maxOfOrNull { measurer.measure(it, tickStyle, maxLines = 1).size.width } ?: 0) + 6.dp.toPx()
        } else 0f
        val plotW = (size.width - leftPad).coerceAtLeast(1f)
        val step = plotW / labels.size
        val pad = 8.dp.toPx()
        val h = size.height - pad * 2
        for (k in 0..4) {
            val gy = pad + h * k / 4
            gridLine(p, gy, left = leftPad, color = p.border, wide = Stroke.HairlineWidth)
            val tickLbl = yTicks.getOrNull(4 - k)
            if (!tickLbl.isNullOrEmpty()) {
                val m = measurer.measure(tickLbl, tickStyle, maxLines = 1)
                drawText(m, topLeft = Offset((leftPad - 5.dp.toPx() - m.size.width).coerceAtLeast(0f), (gy - m.size.height / 2f).coerceIn(0f, size.height - m.size.height)))
            }
        }
        // A whole pixel on e-ink; a hairline between two would be grey.
        val mark = (leftPad + step * (chosen + .5f)).let { if (eink) it.roundToInt() + .5f else it }
        drawLine(p.muted, Offset(mark, 0f), Offset(mark, size.height), if (eink) 1.dp.toPx().roundToInt().toFloat() else Stroke.HairlineWidth)
        series.forEachIndexed { slot, (k, s) ->
            val values = s.getJSONArray("values")
            var last: Offset? = null
            // Dashes run on from point to point only along one path.
            val path = if (eink && !bars) Path() else null
            for (j in 0 until values.length()) {
                if (values.isNull(j)) { last = null; continue }
                val at = Offset(leftPad + step * (j + .5f), pad + h * (1 - values.getDouble(j).toFloat()))
                if (bars) {
                    val each = (step * .76f / series.size).coerceIn(1f, 34.dp.toPx())
                    val high = (pad + h - at.y).coerceAtLeast(2.dp.toPx())
                    if (eink) Offset(at.x - each * series.size / 2 + each * slot, pad + h - high).let {
                        drawRect(patterns[k % 6], it, Size(each, high)); inkFrame(it, Size(each, high), 1.dp.toPx(), p.text)
                    } else drawRect(colors[k % 6], Offset(at.x - each * series.size / 2 + each * slot, pad + h - high), Size(each, high))
                    continue
                }
                if (path != null) { if (last == null) path.moveTo(at.x, at.y) else path.lineTo(at.x, at.y) }
                else last?.let { drawLine(colors[k % 6], it, at, 2.2.dp.toPx()) }
                val lone = last == null && (j + 1 >= values.length() || values.isNull(j + 1))
                if (j == chosen || lone) drawCircle(colors[k % 6], 4.dp.toPx(), at)
                last = at
            }
            if (path != null) drawPath(path, p.text, style = Stroke(2.2.dp.toPx(), pathEffect = dashes((k + first) % 6)))
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        listOf("start", "range", "end").forEach { Text(plot.optString(it), color = p.muted, style = MaterialTheme.typography.bodySmall) }
    }
    if (pick != null) TextButton({ activate(JSONObject().put("patch", pick)) }) { Text("Open this point") }
}

/** Characters or days. An outline is not recorded, an even surface is zero. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun RowGrid(row: JSONObject, activate: (JSONObject) -> Unit) {
    val p = LocalYedu.current
    val cells = row.objects("grid")
    val columns = row.optInt("columns")
    val side = row.optDouble("size", 34.0).toFloat()
    // Small squares are too small to tap, so the first tap names the cell.
    var chosen by remember(row.toString()) { mutableStateOf<Int?>(null) }
    val colors = seriesColors()
    @Composable fun cell(j: Int, c: JSONObject, modifier: Modifier) {
        if (c.optBoolean("blank")) return Box(modifier)
        val v = if (c.isNull("v")) null else c.getDouble("v").toFloat()
        val shape = RoundedCornerShape(4.dp)
        val share = (.25f + .75f * (v ?: 0f)).coerceAtMost(1f)
        // The same colours as the matrix.
        val part = c.optInt("part", 4).takeIf { it < 4 }?.let(colors::get)
        val fill = when {
            p.isEInk -> p.base
            part != null -> lerp(p.base, part, .32f)
            v == null -> p.base
            v <= 0 -> p.border
            else -> lerp(p.border, p.green, share)
        }
        Box(modifier.clip(shape).background(fill).then(if (p.isEInk && v != null && part == null) Modifier.levelBar(v, p.text) else Modifier)
            .then(when {
                chosen == j -> Modifier.border(2.dp, p.text, shape)
                c.optBoolean("mark") -> Modifier.border(2.dp, p.peach, shape)
                p.isEInk || v == null && part == null -> Modifier.border(1.dp, p.border, shape)
                else -> Modifier
            })
            .clickable(onClickLabel = c.optString("label")) {
                val opens = c.has("patch") || c.optString("word").isNotEmpty()
                if (opens && (side >= 30 || chosen == j)) activate(c) else chosen = j
            }
            .semantics { contentDescription = c.optString("label") },
            contentAlignment = Alignment.Center) {
            val ink = if (v != null && share > .6f && !p.isEInk) p.base else p.text
            val dated = row.optBoolean("calendar_month")
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(c.optString("t"), color = ink, fontWeight = if (c.optBoolean("now")) FontWeight.Bold else null,
                    style = if (side < 30) MaterialTheme.typography.labelSmall else if (dated) MaterialTheme.typography.bodyMedium else MaterialTheme.typography.titleMedium)
                if (dated) Text(if (c.isNull("s")) "" else c.getString("s"), color = ink, maxLines = 1, style = MaterialTheme.typography.labelSmall)
            }
            if (part != null && p.isEInk) StateStrip(c.optInt("part"))
            else if (part != null) Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(2.dp).background(part))
        }
    }
    if (columns == 0) FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        cells.forEachIndexed { j, c -> cell(j, c, Modifier.size(maxOf(side, 40f).dp)) }
    } else {
        // A year of weeks is wider than a phone.
        val wide = columns > 14
        Column(if (wide) Modifier.horizontalScroll(rememberScrollState()) else Modifier,
            verticalArrangement = Arrangement.spacedBy(4.dp)) {
            cells.chunked(columns).forEachIndexed { k, line ->
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    line.forEachIndexed { j, c ->
                        cell(k * columns + j, c, if (wide) Modifier.size(side.dp) else Modifier.weight(1f).heightIn(min = 40.dp))
                    }
                    if (!wide) repeat(columns - line.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
    chosen?.let { Text(cells[it].optString("label")) }
}

/** Every character at once. Only the lines in view are built, and a tap opens one. */
@Composable
internal fun RowMatrix(row: JSONObject, activate: (JSONObject) -> Unit) {
    val p = LocalYedu.current
    val cells = remember(row) { row.getJSONArray("matrix").let { a -> List(a.length()) { a.getJSONArray(it) } } }
    val colors = seriesColors()
    val shape = RoundedCornerShape(5.dp)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val side = 44.dp
        val n = (maxWidth / side).toInt().coerceAtLeast(4)
        val lines = (cells.size + n - 1) / n
        val paged = einkPaged() && lines > 7
        PagedLazyGrid(GridCells.Fixed(n), Modifier.fillMaxWidth().height(if (paged) side * 7 + PageBarHeight else side * lines.coerceAtMost(9))) {
            items(cells.size) { j ->
                val c = cells[j]
                val state = c.getInt(1)
                // The last state is a plain outline: nothing is recorded.
                val color = colors.getOrNull(state).takeIf { state < 4 }
                Box(Modifier.height(side).padding(2.dp).clip(shape)
                    .then(if (color != null && !p.isEInk) Modifier.background(lerp(p.base, color, .32f)) else Modifier.border(1.dp, p.border, shape))
                    .clickable { activate(JSONObject().put("patch", JSONObject().put("open", row.optString("opens") + c.getString(0)).put("page", 0))) }
                    .semantics { contentDescription = c.getString(2) },
                    contentAlignment = Alignment.Center) {
                    Text(c.getString(0), color = p.text, style = MaterialTheme.typography.titleMedium)
                    if (color != null && p.isEInk) StateStrip(state)
                    else if (color != null) Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(2.dp).background(color))
                }
            }
        }
    }
}

/** Numbers side by side. The names stay while the numbers scroll. A title sorts, a line opens its details. */
@Composable
internal fun RowTable(row: JSONObject, activate: (JSONObject) -> Unit) {
    val p = LocalYedu.current
    val table = row.getJSONObject("table")
    val columns = table.objects("columns")
    val rows = table.objects("rows")
    val tall = with(androidx.compose.ui.platform.LocalDensity.current) { 52.sp.toDp() }
    val small = MaterialTheme.typography.bodySmall
    @Composable fun colHeader(c: JSONObject, alignEnd: Boolean, modifier: Modifier = Modifier) {
        val color = if (c.has("on")) p.text else p.muted
        val glyph = if (!c.has("on")) null else if (c.getBoolean("on")) Glyph.ArrowDown else Glyph.ArrowUp
        Row(
            modifier,
            horizontalArrangement = if (alignEnd) Arrangement.spacedBy(3.dp, Alignment.End) else Arrangement.spacedBy(3.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(c.optString("label"), style = small, textAlign = if (alignEnd) TextAlign.End else TextAlign.Start, maxLines = 3, color = color, fontWeight = FontWeight.Medium)
            if (glyph != null) Symbol(glyph, color, 12)
        }
    }
    @Composable fun line(r: JSONObject, width: Modifier = Modifier, content: @Composable () -> Unit) = Box(
        width.height(tall).then(if (r.optBoolean("on")) Modifier.background(p.border) else Modifier)
            .then(if (r.has("patch")) Modifier.clickable { activate(r) } else Modifier),
        contentAlignment = Alignment.CenterStart) { content() }
    // A comparison of texts shares the width evenly, and its lines grow with the text.
    if (table.optBoolean("even")) {
        Column(Modifier.fillMaxWidth()) {
            Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                columns.forEachIndexed { i, c -> colHeader(c, i > 0, Modifier.weight(1f)) }
            }
            rows.forEach {
                HorizontalDivider(color = p.border)
                Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    it.strings("cells").forEachIndexed { i, cell ->
                        Text(cell, Modifier.weight(1f), style = small, textAlign = if (i > 0) TextAlign.End else TextAlign.Start, color = p.text)
                    }
                }
            }
        }
        return
    }
    Row(Modifier.fillMaxWidth()) {
        Column(Modifier.weight(1f)) {
            line(columns[0], Modifier.fillMaxWidth()) { colHeader(columns[0], false) }
            rows.forEach { r ->
                HorizontalDivider(color = p.border)
                line(r, Modifier.fillMaxWidth()) {
                    Text(r.strings("cells")[0], Modifier.padding(end = 6.dp), style = small,
                        color = if (r.has("patch")) p.accentInk ?: p.accent else p.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        Column(Modifier.weight(1.35f).horizontalScroll(rememberScrollState())) {
            val wide = 86.dp
            Row {
                columns.drop(1).forEach { c ->
                    line(c) { colHeader(c, true, Modifier.width(wide)) }
                }
            }
            rows.forEach { r ->
                HorizontalDivider(Modifier.width(wide * (columns.size - 1)), color = p.border)
                line(r) { Row { r.strings("cells").drop(1).forEach { Text(it, Modifier.width(wide), style = small, textAlign = TextAlign.End, maxLines = 2) } } }
            }
        }
    }
}

internal fun JSONArray?.orEmptyStrings() = this?.let { a -> List(a.length()) { a.optString(it) } }.orEmpty()
