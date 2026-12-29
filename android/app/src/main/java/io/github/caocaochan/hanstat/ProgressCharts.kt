package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

/** The colour of a named part. On e-ink all are ink: a part is told by its pattern ([toneSlot]), a line by its dashes. */
internal fun YeduPalette.tone(name: String, other: Color = lavender): Color {
    if (isEInk) return text
    return when (name) {
        "accent" -> accent; "blue" -> sapphire; "lavender" -> lavender; "yellow" -> yellow; "green" -> green
        "red" -> red; "teal" -> teal; "peach" -> peach; "muted" -> muted; "none" -> border; else -> other
    }
}

/** The same colour where it is read as text. */
internal fun YeduPalette.ink(name: String, other: Color = text): Color = when (name) {
    "accent" -> accentText; "blue" -> if (dark) sapphire else blueText; "yellow" -> yellow; "green" -> green; "red" -> red
    "teal" -> tealText; "peach" -> peach; "lavender" -> if (dark) lavender else accentText; "muted" -> muted; else -> other
}
internal fun mix(a: Color, b: Color, t: Float) = lerp(b, a, t)

private fun JSONObject.frac(k: String) = (num(k) ?: 0.0).toFloat().coerceIn(0f, 1f)
private fun JSONArray.at(i: Int) = optDouble(i, 0.0).toFloat()

/** The room the longest of these texts takes. */
@Composable
private fun widest(all: List<String>, size: Float): Dp {
    val measure = rememberTextMeasurer()
    val style = progressText(size)
    val density = LocalDensity.current
    return remember(all, size, density) { with(density) { (all.maxOfOrNull { measure.measure(it, style, maxLines = 1).size.width } ?: 0).toDp() } }
}

/** Values beside a chart, each at its height. */
@Composable
private fun Ticks(ticks: List<JSONObject>, high: Dp, wide: Dp) {
    val p = LocalYedu.current
    Layout({ ticks.forEach { Say(it.str("label"), 12.5f, p.muted, lines = 1, align = TextAlign.End) } }, Modifier.width(wide).height(high)) { m, c ->
        val all = m.map { it.measure(Constraints(maxWidth = c.maxWidth)) }
        layout(c.maxWidth, c.maxHeight) {
            all.forEachIndexed { i, one -> one.place(c.maxWidth - one.width, ((1 - ticks[i].frac("at")) * c.maxHeight - one.height / 2f).roundToInt()) }
        }
    }
}
@Composable
internal fun BarsBlock(v: JSONObject, x: ProgressPanel, wide: Boolean = false, high: Dp = 100.dp) {
    val p = LocalYedu.current
    val bars = v.parts("bars")
    val ticks = v.parts("ticks")
    // Show value labels above bars whenever bar count fits cleanly (<= 8 on phones, <= 12 on wide).
    val few = !v.yes("quiet") && bars.size <= if (wide) 12 else 8
    val step = max(1, (bars.size + 11) / 12)
    val side = widest(ticks.map { it.str("label") }, 12.5f)
    val head = if (few) 18.dp else 0.dp
    val longest = widest(bars.map { it.str("label") }, 13f) + 4.dp
    BoxWithConstraints(Modifier.fillMaxWidth()) {
    // Every bar has its name while the names have room.
    val step = max(step, if (longest.value <= 0f) 1 else kotlin.math.ceil(longest / ((maxWidth - side) / max(1, bars.size))).toInt())
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (v.str("unit").isNotEmpty()) Say(v.str("unit"), 12.5f, p.muted, Modifier.align(Alignment.End))
        Row(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            if (ticks.isNotEmpty()) { Box(Modifier.padding(top = head)) { Ticks(ticks, high, side) }; Spacer(Modifier.width(8.dp)) }
            Row(Modifier.weight(1f).drawBehind {
                val top = head.toPx()
                ticks.forEach { gridLine(p, top + (1 - it.frac("at")) * high.toPx()) }
            }) {
                val selectedBarIndices = remember(bars) {
                    buildList { for (idx in bars.indices) if (bars[idx].yes("on")) add(idx) }
                }
                val eink = p.isEInk
                bars.forEachIndexed { i, b ->
                    val on = b.yes("on")
                    // On e-ink the chosen bar is the filled one, or the framed one where the bars have patterns.
                    val toned = b.str("tone").isNotEmpty()
                    val hollow = eink && !toned && !on && selectedBarIndices.isNotEmpty()
                    val pattern = if (eink && toned) patternBrush(toneSlot(b.str("tone"))) else null
                    val color = b.str("tone").takeIf(String::isNotEmpty)?.let { p.tone(it) } ?: if (on) p.accent else p.tone("lavender")
                    val value = b.str("value").ifEmpty { b.str("state") }
                    val state = b.str("state").isNotEmpty()
                    Press(b, x, Modifier.weight(1f), b.str("say").ifEmpty { listOf(b.str("label"), value).filter(String::isNotEmpty).joinToString(", ") }, quiet = step > 1) {
                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            Box(Modifier.fillMaxWidth().height(high + head)
                                .then(if (!on) Modifier else if (!eink) Modifier.background(mix(p.accent, p.base, .16f), RoundedCornerShape(6.dp)) else Modifier.inkEdge(RoundedCornerShape(6.dp), toned))
                                .drawBehind {
                                    if (state) return@drawBehind
                                    val w = minOf(size.width * .54f, 38.dp.toPx())
                                    if (b.frac("n") == 0f && !few) return@drawBehind
                                    val h = max(2.dp.toPx(), b.frac("n") * high.toPx())
                                    val r = minOf(4.dp.toPx(), w / 2, h / 2)
                                    val at = Offset((size.width - w) / 2, size.height - h)
                                    if (pattern != null) drawRect(pattern, at, Size(w, h))
                                    else if (hollow) drawRect(p.base, at, Size(w, h))
                                    if (hollow || pattern != null) inkFrame(at, Size(w, h), 1.dp.toPx(), p.text)
                                    else if (eink) drawRect(p.text, at, Size(w, h))
                                    else drawRoundRect(color, at, Size(w, h), CornerRadius(r))
                                }, contentAlignment = Alignment.BottomCenter) {
                                val words = if (few || bars.size <= 12 && (state || b.frac("n") == 0f)) value else ""
                                if (words.isNotEmpty()) Say(words, if (wide) 12.5f else 10.5f, if (state) p.muted else p.text,
                                    Modifier.padding(bottom = if (state) 3.dp else (b.frac("n") * high.value + 3).dp).wrapContentWidth(unbounded = true), lines = 1)
                            }
                            val nearSelected = selectedBarIndices.any { k -> k != i && kotlin.math.abs(k - i) < step }
                            val told = on || (bars.size - 1 - i) % step == 0 && !nearSelected
                            Say(if (told) b.str("label") else "", 13f, if (on) p.accentText else p.muted, Modifier.padding(top = 5.dp).wrapContentWidth(unbounded = true),
                                weight = if (on) FontWeight.SemiBold else null, lines = 1)
                        }
                    }
                }
            }
        }
    }
    }
}

@Composable
internal fun LinesBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val high = (v.num("high") ?: 100.0).toFloat().coerceAtLeast(108f).dp
    val series = v.parts("series")
    val ticks = v.parts("ticks")
    val stops = v.parts("stops")
    val xs = v.parts("xs")
    val side = widest(ticks.map { it.str("label") }, 12.5f)
    val eink = LocalYeduSurface.current.eink
    val parsedSeries = remember(series, p, eink) {
        series.mapIndexed { i, s ->
            val dim = s.obj("button")?.let { !it.yes("on") } == true
            val color = p.tone(s.str("tone")).copy(alpha = if (dim && !eink) .35f else 1f)
            val rawParts = s.values("parts").filterIsInstance<JSONArray>().map { a -> a.values().filterIsInstance<JSONArray>() }
                .ifEmpty { listOf(s.values("points").filterIsInstance<JSONArray>()) }
            val parts = rawParts.map { part ->
                val xsArr = FloatArray(part.size) { part[it].at(0) }
                val ysArr = FloatArray(part.size) { part[it].at(1) }
                xsArr to ysArr
            }
            val rawBand = s.values("band").filterIsInstance<JSONArray>()
            val band = if (rawBand.size > 1) {
                Triple(
                    FloatArray(rawBand.size) { rawBand[it].at(0) },
                    FloatArray(rawBand.size) { rawBand[it].at(1) },
                    FloatArray(rawBand.size) { rawBand[it].at(2) },
                )
            } else null
            val rawDots = s.values("dots").filterIsInstance<JSONArray>()
            val dots = if (rawDots.isNotEmpty()) {
                FloatArray(rawDots.size) { rawDots[it].at(0) } to FloatArray(rawDots.size) { rawDots[it].at(1) }
            } else null
            // On e-ink each line has dashes of its own.
            val dashKind = if (eink) i else if (s.yes("dash")) 1 else 0
            object {
                val color = color
                val parts = parts
                val band = band
                val dots = dots
                val dashKind = dashKind
                // Its place in the legend is empty then; in colour it is drawn faintly.
                val hidden = dim && eink
                val step = s.yes("step")
                val area = s.yes("area")
                val dotLast = s.str("dot") == "last"
            }
        }
    }
    val parsedTicks = remember(ticks) { FloatArray(ticks.size) { ticks[it].frac("at") } }
    val activeStopIdx = remember(stops) { stops.indexOfFirst { it.yes("on") } }
    val activeStopReach = remember(stops, activeStopIdx) {
        if (activeStopIdx >= 0 && stops[activeStopIdx].num("y") == null) reach(stops, activeStopIdx) else null
    }
    val activeStopXY = remember(stops, activeStopIdx) {
        if (activeStopIdx >= 0) stops[activeStopIdx].num("y")?.let { y -> stops[activeStopIdx].frac("x") to y.toFloat().coerceIn(0f, 1f) } else null
    }
    val bandInk = if (eink) patternBrush(toneSlot("lavender")) else null
    val scratchPath = remember { Path() }
    val scratchFill = remember { Path() }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (v.str("title").isNotEmpty()) Say(v.str("title"), 13.5f, p.muted)
        if (v.yes("legend")) LegendBlock(series.map { s -> json("label" to s.str("label"), "tone" to s.str("tone").ifEmpty { "lavender" }, "band" to (s.values("band").size > 1), "button" to s.opt("button")).also { if (s.obj("button") != null) it.put("on", s.obj("button")!!.yes("on")) } }, x, lines = true)
        Row(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            if (ticks.isNotEmpty()) { Ticks(ticks, high, side); Spacer(Modifier.width(8.dp)) }
            Column(Modifier.weight(1f)) {
                Box(Modifier.fillMaxWidth().height(high)) {
                    val words = v.str("empty")
                    Canvas(Modifier.fillMaxSize()) {
                        val gridStroke = 1.dp.toPx()
                        for (t in parsedTicks) gridLine(p, (1f - t) * size.height)
                        if (activeStopReach != null) {
                            val (a, z) = activeStopReach
                            if (eink) inkFrame(Offset(a * size.width, 0f), Size((z - a) * size.width, size.height), 1.dp.toPx(), p.text)
                            else drawRoundRect(mix(p.accent, p.base, .16f), Offset(a * size.width, 0f), Size((z - a) * size.width, size.height), CornerRadius(6.dp.toPx()))
                        }
                        val strokeW = 2.4.dp.toPx()
                        val dash1 = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx()))
                        val dotR = 3.dp.toPx()
                        val lastR = 5.dp.toPx()
                        val lastInnerR = 3.dp.toPx()
                        // All bands first: on e-ink they are opaque and would hide the lines.
                        for (s in parsedSeries) {
                            if (s.hidden) continue
                            val color = s.color
                            s.band?.let { (bx, byLo, byHi) ->
                                scratchPath.reset()
                                for (k in bx.indices) {
                                    val px = bx[k] * size.width
                                    val py = (1f - byHi[k]) * size.height
                                    if (k == 0) scratchPath.moveTo(px, py) else scratchPath.lineTo(px, py)
                                }
                                for (k in bx.lastIndex downTo 0) {
                                    scratchPath.lineTo(bx[k] * size.width, (1f - byLo[k]) * size.height)
                                }
                                scratchPath.close()
                                if (bandInk != null) drawPath(scratchPath, bandInk) else drawPath(scratchPath, color.copy(alpha = .16f))
                            }
                        }
                        for (s in parsedSeries) {
                            if (s.hidden) continue
                            val color = s.color
                            val dash = if (eink) dashes(s.dashKind) else if (s.dashKind == 1) dash1 else null
                            val lineStyle = Stroke(strokeW, cap = if (eink) StrokeCap.Butt else StrokeCap.Round, join = StrokeJoin.Round, pathEffect = dash)
                            var lastNonEmptyIdx = -1
                            for (pi in s.parts.indices) {
                                val (pxs, pys) = s.parts[pi]
                                if (pxs.isEmpty()) continue
                                lastNonEmptyIdx = pi
                                scratchPath.reset()
                                for (k in pxs.indices) {
                                    val px = pxs[k] * size.width
                                    val py = (1f - pys[k]) * size.height
                                    if (k == 0) scratchPath.moveTo(px, py) else {
                                        if (s.step) scratchPath.lineTo(px, (1f - pys[k - 1]) * size.height)
                                        scratchPath.lineTo(px, py)
                                    }
                                }
                                if (s.area && !eink) {
                                    scratchFill.reset()
                                    scratchFill.addPath(scratchPath)
                                    scratchFill.lineTo(pxs[pxs.lastIndex] * size.width, size.height)
                                    scratchFill.lineTo(pxs[0] * size.width, size.height)
                                    scratchFill.close()
                                    drawPath(scratchFill, color.copy(alpha = .12f))
                                }
                                if (pxs.size == 1) drawCircle(color, strokeW, Offset(pxs[0] * size.width, (1f - pys[0]) * size.height))
                                else drawPath(scratchPath, color, style = lineStyle)
                            }
                            s.dots?.let { (dxs, dys) ->
                                for (k in dxs.indices) {
                                    drawCircle(color, dotR, Offset(dxs[k] * size.width, (1f - dys[k]) * size.height))
                                }
                            }
                            if (s.dotLast && lastNonEmptyIdx >= 0) {
                                val (pxs, pys) = s.parts[lastNonEmptyIdx]
                                val lastPt = Offset(pxs[pxs.lastIndex] * size.width, (1f - pys[pys.lastIndex]) * size.height)
                                drawCircle(color, lastR, lastPt)
                                drawCircle(p.base, lastInnerR, lastPt)
                            }
                        }
                        if (activeStopXY != null) {
                            val at = activeStopXY.first * size.width
                            drawLine(if (eink) p.text else mix(p.text, p.base, .4f), Offset(at, 0f), Offset(at, size.height), gridStroke)
                            val o = Offset(at, (1f - activeStopXY.second) * size.height)
                            drawCircle(p.base, 6.dp.toPx(), o); drawCircle(p.accent, 4.5.dp.toPx(), o)
                        }
                    }
                    if (words.isNotEmpty()) Say(words, 14f, p.muted, Modifier.align(Alignment.Center), align = TextAlign.Center)
                    if (stops.isNotEmpty()) Layout({ stops.forEach { s -> Press(s, x, Modifier.fillMaxSize(), s.str("say"), quiet = true) {} } }, Modifier.fillMaxSize()) { m, c ->
                        val all = m.mapIndexed { i, one ->
                            val (a, z) = reach(stops, i)
                            one.measure(Constraints.fixed(max(1, ((z - a) * c.maxWidth).roundToInt()), c.maxHeight)) to (a * c.maxWidth).roundToInt()
                        }
                        layout(c.maxWidth, c.maxHeight) { all.forEach { it.first.place(it.second, 0) } }
                    }
                }
                if (xs.isNotEmpty()) Along(xs)
            }
        }
    }
}
/** From half way to the stop before to half way to the next. */
private fun reach(stops: List<JSONObject>, i: Int): Pair<Float, Float> {
    val at = stops[i].frac("x")
    val a = if (i > 0) (stops[i - 1].frac("x") + at) / 2 else if (stops.size > 1) max(0f, at - (stops[1].frac("x") - at) / 2) else 0f
    val z = if (i + 1 < stops.size) (stops[i + 1].frac("x") + at) / 2 else if (stops.size > 1) minOf(1f, at + (at - stops[i - 1].frac("x")) / 2) else 1f
    return a to max(a, z)
}

/** Labels under a line. One that would touch the one before is left out. */
@Composable
private fun Along(xs: List<JSONObject>) {
    val p = LocalYedu.current
    Layout({ xs.forEach { Say(it.str("label"), 12.5f, p.muted, lines = 1) } }, Modifier.fillMaxWidth().padding(top = 6.dp)) { m, c ->
        val all = m.map { it.measure(Constraints()) }
        layout(c.maxWidth, all.maxOfOrNull { it.height } ?: 0) {
            var end = -1000
            // The last label says how far the chart goes, so it always stands.
            fun start(i: Int): Int { val at = xs[i].frac("at"); val w = all[i].width
                return (at * c.maxWidth - if (at < .02f) 0f else if (at > .98f) w.toFloat() else w / 2f).roundToInt().coerceIn(0, max(0, c.maxWidth - w)) }
            val last = if (all.isEmpty()) 0 else start(all.lastIndex)
            all.forEachIndexed { i, one ->
                val a = start(i)
                if (i == all.lastIndex || a > end && a + one.width + 6 < last) { one.place(a, 0); end = a + one.width + 6 }
            }
        }
    }
}

@Composable
internal fun LegendBlock(items: List<JSONObject>, x: ProgressPanel, lines: Boolean = false) {
    val p = LocalYedu.current
    @Composable
    fun one(i: Int, v: JSONObject, modifier: Modifier) {
        val b = v.obj("button")
        val off = v.opt("on") == false || b != null && v.opt("on") == null && !b.yes("on") && b.has("on")
        Press(b ?: JSONObject(), x, modifier, v.str("label")) {
            Row(Modifier.heightIn(min = if (items.all { it.obj("button") == null }) 22.dp else 34.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                if (!p.isEInk) Box(Modifier.size(9.dp).background(p.tone(v.str("tone")).copy(alpha = if (off) .35f else 1f), CircleShape))
                else if (off) PartSwatch(NO_LEVEL, p.text)
                else if (!lines) PartSwatch(toneSlot(v.str("tone")), p.text)
                else if (v.yes("band")) PartSwatch(toneSlot("lavender"), p.text)
                else DashSwatch(i)
                Say(v.str("label"), 13.5f, p.muted)
            }
        }
    }
    val longest = widest(items.map { it.str("label") }, 13.5f) + if (!p.isEInk) 0.dp else if (lines) 26.dp else 10.dp
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        // Even columns while the words fit them.
        if (items.size in 2..3 && (longest + 21.dp) * items.size <= maxWidth) Row(Modifier.widthIn(max = 420.dp).fillMaxWidth()) { items.forEachIndexed { i, v -> one(i, v, Modifier.weight(1f)) } }
        else Flow(gap = 18.dp, line = 2.dp) { items.forEachIndexed { i, v -> one(i, v, Modifier) } }
    }
}

/** What came in stands above the line, what went out below it. */
@Composable
internal fun FlowBlock(items: List<JSONObject>, x: ProgressPanel, wide: Boolean = false) {
    val p = LocalYedu.current
    val high = if (wide) 100.dp else 40.dp
    val edge = if (wide) 20f else 2f
    val up = items.maxOfOrNull { max(0f, (it.num("n") ?: 0.0).toFloat()) } ?: 0f
    val down = items.maxOfOrNull { max(0f, -(it.num("n") ?: 0.0).toFloat()) } ?: 0f
    val all = (up + down).coerceAtLeast(.01f)
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth()) {
            items.forEach { v ->
                val n = (v.num("n") ?: 0.0).toFloat()
                val color = p.tone(v.str("tone"))
                Press(v.obj("button") ?: v, x, Modifier.weight(1f), v.str("label") + ", " + v.str("value")) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        Box(Modifier.fillMaxWidth().height(high + (2 * edge).dp).drawBehind {
                            val room = edge.dp.toPx()
                            val zero = room + up / all * (size.height - 2 * room)
                            val w = minOf(size.width * .5f, 38.dp.toPx())
                            val h = max(2.dp.toPx(), kotlin.math.abs(n) / all * (size.height - 2 * room))
                            drawLine(p.border, Offset(0f, zero), Offset(size.width, zero), 1.dp.toPx())
                            drawRoundRect(color, Offset((size.width - w) / 2, if (n < 0) zero else zero - h), Size(w, h), CornerRadius(minOf(4.dp.toPx(), h / 2)))
                        }) {
                            if (!wide) return@Box
                            val zero = 20 + up / all * high.value
                            val h = max(2f, kotlin.math.abs(n) / all * high.value)
                            Say(v.str("value"), 13f, p.text, Modifier.align(Alignment.TopCenter).padding(top = (if (n < 0) zero + h + 2 else zero - h - 19).coerceAtLeast(0f).dp)
                                .wrapContentWidth(unbounded = true), lines = 1, weight = FontWeight.Medium)
                        }
                        Say(v.str("label"), 12.5f, p.muted, Modifier.padding(top = if (wide) 0.dp else 8.dp), lines = 2, align = TextAlign.Center)
                        if (!wide) Say(v.str("value"), 13.5f, p.ink(v.str("tone")), Modifier.padding(top = 1.dp), FontWeight.Medium, lines = 1)
                    }
                }
            }
        }
    }
}

@Composable
internal fun CellsBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val rows = v.parts("rows")
    val cols = v.texts("cols")
    val most = rows.maxOfOrNull { it.parts("cells").size } ?: 1
    // The first heading may name the rows.
    val named = cols.size == most + 1
    val wide = if (named) most else max(cols.size, most)
    val heads = if (named) cols.drop(1) else cols
    val side = widest(rows.map { it.str("label") }, 13f)
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        if (cols.isNotEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(5.dp)) {
            if (named) Say(cols[0], 12.5f, p.muted, Modifier.weight(1f), lines = 1, align = TextAlign.Center) else Spacer(Modifier.width(side + 4.dp))
            repeat(wide) { i -> Say(heads.getOrElse(i) { "" }, 12.5f, p.muted, Modifier.weight(1f), lines = 1, align = TextAlign.Center) }
        }
        rows.forEach { r ->
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
                if (named) Say(r.str("label"), 14f, p.text, Modifier.weight(1f), FontWeight.Medium, lines = 1, align = TextAlign.Center) else Say(r.str("label"), 13f, p.muted, Modifier.width(side + 4.dp), lines = 1)
                val cells = r.parts("cells")
                repeat(wide) { i ->
                    val c = cells.getOrNull(i)
                    if (c == null) { Spacer(Modifier.weight(1f)); return@repeat }
                    val n = c.num("n")?.toFloat()
                    val fill = if (n == null) mix(p.surface, p.mantle, .7f) else mix(p.accent, p.surface, .08f + .42f * n * n)
                    Press(c, x, Modifier.weight(1f), c.str("say").ifEmpty { r.str("label") + ", " + heads.getOrElse(i) { "" } + ": " + c.str("text") }) {
                        val shape = RoundedCornerShape(6.dp)
                        if (p.isEInk) Box(Modifier.fillMaxWidth().height(36.dp).clip(shape).levelBar(n ?: 0f, p.text)
                            .then(if (n == null && !c.yes("on")) Modifier else Modifier.border(if (c.yes("on")) 2.5.dp else 1.dp, p.text, shape)), Alignment.Center) {
                            Say(c.str("text"), 13f, p.text, lines = 1)
                        } else Box(Modifier.fillMaxWidth().height(36.dp).clip(shape).background(fill)
                            .then(if (c.yes("on")) Modifier.border(1.5.dp, p.tone("lavender"), RoundedCornerShape(6.dp)) else Modifier), Alignment.Center) {
                            Say(c.str("text"), 13f, if (n == null) p.muted else p.text, lines = 1)
                        }
                    }
                }
            }
        }
    }
}
internal val YeduPalette.isEInk get() = this == EInkLight || this == EInkDark

internal fun YeduPalette.heat(n: Int): Color {
    // There a level is a size ([heatMark]).
    if (isEInk) return text
    if (n <= 0) return surface.copy(alpha = if (dark) .52f else .58f)
    return accent.copy(alpha = (if (dark) listOf(.28f, .50f, .74f, 1f) else listOf(.24f, .45f, .70f, 1f))[n.coerceAtMost(4) - 1])
}

@Composable
internal fun HeatBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val cols = remember(v) { v.values("cols").filterIsInstance<JSONArray>() }
    val days = v.yes("days")
    val months = remember(v) { v.values("months").filterIsInstance<JSONArray>() }
    val maxRows = remember(cols) { cols.maxOfOrNull { it.length() } ?: 7 }
    val heatShades = remember(p) { Array(5) { p.heat(it) } }
    // Pre-extract grid cells once so scrolling renders a single Canvas instead of 371 Box composables.
    val grid = remember(cols, maxRows) {
        val nCols = cols.size
        val total = nCols * maxRows
        val levels = IntArray(total) { -2 } // -2 = spacer, -1 = outlined empty, 0..4 = heat level
        val selected = BooleanArray(total)
        val cells = arrayOfNulls<JSONObject>(total)
        for (cIdx in 0 until nCols) {
            val week = cols[cIdx]
            val rCount = minOf(week.length(), maxRows)
            for (rIdx in 0 until rCount) {
                val c = week.opt(rIdx) as? JSONObject ?: continue
                val flat = cIdx * maxRows + rIdx
                cells[flat] = c
                levels[flat] = c.num("n")?.toInt()?.coerceIn(0, 4) ?: -1
                selected[flat] = c.yes("on")
            }
        }
        Triple(levels, selected, cells)
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (v.str("title").isNotEmpty()) Pair2(v.str("title"), v.str("right"))
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val side = if (days) 22.dp else 0.dp
            val gap = 3.dp
            val room = (maxWidth - side) / max(1, cols.size)
            val one = (room - gap).coerceIn(11.dp, if (v.yes("big")) 26.dp else 20.dp)
            val low = if (v.yes("big") && !days) one * .72f else one
            val scroll = rememberScrollState(Int.MAX_VALUE)
            val totalW = if (cols.isEmpty()) 0.dp else one * cols.size + gap * (cols.size - 1)
            val totalH = if (maxRows <= 0) 0.dp else low * maxRows + gap * (maxRows - 1)
            Row {
                if (days) {
                    val ws = v.optInt("week_start", 0).coerceIn(0, 6)
                    val initials = listOf("M", "T", "W", "T", "F", "S", "S")
                    Column(Modifier.width(side).padding(top = if (months.isEmpty()) 0.dp else 20.dp)) {
                        repeat(7) { d -> Box(Modifier.height(one + gap), Alignment.CenterStart) { Say(if (d % 2 == 0) initials[(ws + d) % 7] else "", 12f, p.muted, lines = 1) } }
                    }
                }
                Column(Modifier.weight(1f).horizontalScroll(scroll)) {
                    if (months.isNotEmpty()) Layout({ months.forEach { Say(it.optString(1), 12f, p.muted, lines = 1) } }, Modifier.width((one + gap) * cols.size).height(20.dp)) { m, c ->
                        val all = m.map { it.measure(Constraints()) }
                        layout(c.maxWidth, c.maxHeight) {
                            var end = -1
                            all.forEachIndexed { i, t ->
                                val a = ((one + gap).toPx() * months[i].optInt(0)).roundToInt().coerceAtMost(max(0, c.maxWidth - t.width))
                                if (a > end) { t.place(a, 0); end = a + t.width + 8 }
                            }
                        }
                    }
                    Canvas(
                        Modifier
                            .size(totalW, totalH)
                            .semantics { contentDescription = v.str("title").ifEmpty { "Activity heatmap" } }
                            .pointerInput(grid, cols.size, maxRows, one, low, gap) {
                                val stepX = (one + gap).toPx()
                                val stepY = (low + gap).toPx()
                                detectTapGestures { offset ->
                                    if (stepX <= 0f || stepY <= 0f) return@detectTapGestures
                                    val cIdx = (offset.x / stepX).toInt()
                                    val rIdx = (offset.y / stepY).toInt()
                                    if (cIdx in 0 until cols.size && rIdx in 0 until maxRows) {
                                        val cell = grid.third[cIdx * maxRows + rIdx] ?: return@detectTapGestures
                                        if (cell.acts()) x.activate(cell)
                                    }
                                }
                            },
                    ) {
                        val cw = one.toPx()
                        val ch = low.toPx()
                        val g = gap.toPx()
                        val strideX = cw + g
                        val strideY = ch + g
                        val cellSize = Size(cw, ch)
                        val radius = CornerRadius(3.dp.toPx())
                        val borderStroke = Stroke(width = 1.dp.toPx())
                        val selectedStroke = Stroke(width = 2.dp.toPx())
                        val levels = grid.first
                        val selected = grid.second
                        val eink = p.isEInk
                        val nCols = cols.size
                        for (cIdx in 0 until nCols) {
                            val left = cIdx * strideX
                            val colBase = cIdx * maxRows
                            for (rIdx in 0 until maxRows) {
                                val flat = colBase + rIdx
                                val lvl = levels[flat]
                                if (lvl == -2) continue
                                val tl = Offset(left, rIdx * strideY)
                                if (eink) {
                                    heatMark(lvl, tl, cellSize, p.text, if (selected[flat]) 2.dp.toPx() else if (lvl == -1) 1.dp.toPx() else 0f)
                                    continue
                                }
                                if (lvl == -1) {
                                    drawRoundRect(p.border, tl, cellSize, radius, style = borderStroke)
                                } else {
                                    drawRoundRect(heatShades[lvl], tl, cellSize, radius)
                                }
                                if (selected[flat]) {
                                    drawRoundRect(p.text, tl, cellSize, radius, style = selectedStroke)
                                }
                            }
                        }
                    }
                }
            }
        }
        Scale(v)
    }
}
@Composable
private fun Scale(v: JSONObject) {
    val p = LocalYedu.current
    val ends = v.texts("ends")
    val scale = v.texts("scale")
    if (ends.size == 2) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Say(ends[0], 12.5f, p.muted)
        repeat(5) { HeatSwatch(it, p.heat(it), 12.dp, 3.dp) }
        Say(ends[1], 12.5f, p.muted)
    }
    if (scale.isNotEmpty()) Flow(gap = 14.dp, line = 4.dp) {
        scale.forEachIndexed { i, s -> Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            HeatSwatch(i, p.heat(i), 12.dp, 3.dp); Say(s, 12.5f, p.muted)
        } }
    }
}

@Composable
internal fun MonthBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val items = v.values("items").map { it as? JSONObject }
    val ws = v.optInt("week_start", 0).coerceIn(0, 6)
    val initials = listOf("M", "T", "W", "T", "F", "S", "S")
    Column(Modifier.fillMaxWidth().widthIn(max = 560.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
            repeat(7) { i -> Say(initials[(ws + i) % 7], 13f, p.muted, Modifier.weight(1f), align = TextAlign.Center) }
        }
        items.chunked(7).forEach { week ->
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
                repeat(7) { i ->
                    val c = week.getOrNull(i)
                    if (c == null) { Spacer(Modifier.weight(1f)); return@repeat }
                    val n = c.num("n")?.toInt()
                    val shape = RoundedCornerShape(7.dp)
                    val strong = n != null && n >= 3 && !p.isEInk
                    val on = c.yes("on")
                    val color = when { on -> p.onAccent; c.obj("patch") == null -> p.muted.copy(alpha = if (p.isEInk) 1f else .7f); strong -> p.onAccent; else -> p.text }
                    Press(c, x, Modifier.weight(1f), c.str("say")) {
                        Box(Modifier.fillMaxWidth().height(43.dp).clip(shape)
                            .then(if (p.isEInk) Modifier.background(if (on) p.text else p.base).levelBar((n ?: 0) / 4f, if (on) p.base else p.text).then(if (on || n == null) Modifier else Modifier.border(1.dp, p.border, shape))
                                else if (on) Modifier.background(p.accent) else if (n != null) Modifier.background(p.heat(n)) else if (c.obj("patch") != null) Modifier.border(1.dp, p.border.copy(alpha = .7f), shape) else Modifier), Alignment.Center) {
                            if (c.yes("ring")) Box(Modifier.size(30.dp).border(1.8.dp, if (on || (n ?: 0) >= 4 && !p.isEInk) p.onAccent else p.tone("lavender"), CircleShape))
                            Say(c.str("label"), 14f, color, lines = 1, weight = if (c.yes("now") || c.yes("on")) FontWeight.SemiBold else null)
                        }
                    }
                }
            }
        }
        // On e-ink the outline is that of a day with a record.
        val note = v.str("note").let { if (p.isEInk) it.replace("Outline = no record", "Bar = how much  ·  No outline = no record") else it }
        if (note.isNotEmpty()) Say(note, 13f, p.muted, Modifier.padding(top = 4.dp))
    }
}

@Composable
internal fun FunnelBlock(rows: List<JSONObject>, x: ProgressPanel) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth()) {
        rows.forEach { r ->
            val b = r.obj("button") ?: r
            Press(b, x, Modifier.fillMaxWidth(), r.str("say").ifEmpty { r.str("label") + ", " + r.str("value") }) {
                Row(Modifier.fillMaxWidth().heightIn(min = 32.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Say(r.str("label"), 14f, p.text, Modifier.width(92.dp), FontWeight.Medium, lines = 2)
                    Track(r.frac("n"), p.tone(r.str("tone"), p.accent), Modifier.weight(1f), 17.dp, 4.dp, bare = true)
                    Say(r.str("value"), 14f, p.text, Modifier.widthIn(min = 44.dp), weight = FontWeight.Medium, align = TextAlign.End, lines = 1)
                }
            }
        }
    }
}

/** A bar on its track. */
@Composable
internal fun Track(n: Float, color: Color, modifier: Modifier, high: Dp = 8.dp, round: Dp = high / 2, second: Pair<Float, Color>? = null, bare: Boolean = false, slot: Int = 0, secondSlot: Int = 4) {
    val p = LocalYedu.current
    if (p.isEInk) {
        val (fill, also) = patternBrush(slot) to patternBrush(secondSlot)
        return Canvas(modifier.height(max(high.value, 7f).dp)) {
            val line = 1.dp.toPx().roundToInt().coerceAtLeast(1).toFloat()
            fun part(to: Float, brush: Brush) {
                val w = (to.coerceIn(0f, 1f) * size.width).roundToInt().toFloat()
                if (w <= 0f) return
                drawRect(brush, size = Size(w, size.height))
                inkFrame(Offset.Zero, Size(max(w, line), size.height), line, p.text)
            }
            if (!bare) inkFrame(Offset.Zero, size, line, p.text)
            second?.let { part(n + it.first, also) }
            if (n > 0) part(n, fill)
        }
    }
    val back = p.surface
    Canvas(modifier.height(high)) {
        val r = CornerRadius(round.toPx())
        if (!bare) drawRoundRect(back, cornerRadius = r)
        val a = n.coerceIn(0f, 1f) * size.width
        second?.let { val w = (n + it.first).coerceIn(0f, 1f) * size.width; if (w > 0) drawRoundRect(it.second, size = Size(max(w, size.height), size.height), cornerRadius = r) }
        if (n > 0) drawRoundRect(color, size = Size(max(a, minOf(size.height, size.width)), size.height), cornerRadius = r)
    }
}

@Composable
internal fun SplitBlock(parts: List<JSONObject>) {
    val p = LocalYedu.current
    val some = parts.filter { (it.num("n") ?: 0.0) > 0 }
    if (p.isEInk) return PartBar {
        some.forEachIndexed { i, v ->
            PartBarPart((v.num("n") ?: 0.0).toFloat().coerceAtLeast(.004f), if (v.opt("on") == false) NO_LEVEL else toneSlot(v.str("tone")), p.text, i == some.lastIndex, Modifier.says(v.str("say")))
        }
    }
    Row(Modifier.fillMaxWidth().height(15.dp), Arrangement.spacedBy(2.dp)) {
        if (some.isEmpty()) Box(Modifier.fillMaxSize().background(p.surface, RoundedCornerShape(4.dp)))
        some.forEach { v ->
            Box(Modifier.weight((v.num("n") ?: 0.0).toFloat().coerceAtLeast(.004f)).fillMaxHeight()
                .background(p.tone(v.str("tone")).copy(alpha = if (v.opt("on") == false) .3f else 1f), RoundedCornerShape(4.dp)).says(v.str("say")))
        }
    }
}

@Composable
internal fun StripBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val items = v.parts("items")
    Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Row(Modifier.fillMaxWidth().height(19.dp), Arrangement.spacedBy(2.dp)) {
            items.forEach { c -> Press(c, x, Modifier.weight(1f), c.str("say"), quiet = true) {
                val n = c.num("n")?.toInt() ?: 0
                // On e-ink as high as its level, over a line for none.
                if (p.isEInk) Canvas(Modifier.fillMaxSize()) { val h = max(1.dp.toPx(), size.height * n / 4f).roundToInt().toFloat(); drawRect(p.text, Offset(0f, size.height - h), Size(size.width, h)) }
                else Box(Modifier.fillMaxSize().background(p.heat(n), RoundedCornerShape(2.dp)))
            } }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) { Say(v.str("from"), 12.5f, p.muted); Say(v.str("to"), 12.5f, p.muted) }
    }
}

@Composable
internal fun TableBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val cols = v.texts("cols")
    val rows = v.parts("rows")
    // Text decides the width of its column, as far as the screen allows.
    val each = List(cols.size) { i -> widest(listOf(cols[i]) + rows.take(60).map { it.texts("cells").getOrElse(i) { "" } }, 14f) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val sum = each.fold(0.dp) { a, b -> a + b } + 14.dp * max(0, cols.size - 1)
        val spare = maxWidth - sum
        // Even columns while every text fits its own.
        val part = maxWidth / max(1, cols.size)
        val even = cols.size > 1 && each.drop(1).all { it + 14.dp <= part } && each[0] <= part
        val first = if (even) maxWidth - part * (cols.size - 1) else if (spare > 0.dp) each[0] + spare else max(96f, (each.firstOrNull() ?: 0.dp).value.coerceAtMost(150f)).dp
        val scroll = rememberScrollState()
        Column(if (spare < 0.dp) Modifier.horizontalScroll(scroll) else Modifier.fillMaxWidth()) {
            @Composable
            fun line(cells: List<String>, head: Boolean, on: Boolean) = Row(Modifier.heightIn(min = if (head) 34.dp else 40.dp), Arrangement.spacedBy(if (even) 0.dp else 14.dp), Alignment.CenterVertically) {
                cells.forEachIndexed { i, c ->
                    Say(c, if (head) 13.5f else 14f, if (head) p.muted else if (on) p.accentText else if (i == 0) p.text else p.text,
                        Modifier.width(if (i == 0) first else if (even) part else each.getOrElse(i) { 60.dp }), if (head) null else FontWeight.Medium, align = if (i == 0) TextAlign.Start else TextAlign.End, lines = 2)
                }
            }
            line(cols, true, false)
            rows.forEach { r ->
                Hairline()
                Press(r, x, Modifier.chosen(r.yes("on")).fillMaxWidth(), r.texts("cells").mapIndexed { i, c -> if (i == 0) c else cols.getOrElse(i) { "" } + " " + c }.joinToString(", ")) {
                    Box { line(r.texts("cells"), false, r.yes("on")) }
                }
            }
        }
    }
}

/** Two bars to a row, on one scale. */
@Composable
internal fun TwinBlock(rows: List<JSONObject>, x: ProgressPanel) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth()) {
        rows.forEach { r ->
            Press(r.obj("button") ?: r, x, Modifier.chosen(r.yes("on") && rows.size > 1).fillMaxWidth(), r.str("say").ifEmpty { r.str("label") + ", " + r.parts("bars").joinToString { it.str("value") } }) {
                Row(Modifier.fillMaxWidth().padding(vertical = 9.dp),
                    Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    Say(r.str("label"), 14f, p.text, Modifier.width(92.dp), FontWeight.Medium, lines = 2)
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(0.dp)) {
                        r.parts("bars").forEach { b ->
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Track(b.frac("n"), p.tone(b.str("tone")), Modifier.weight(1f), if (p.isEInk) 11.dp else 7.dp, slot = toneSlot(b.str("tone")))
                                Say(b.str("value"), 12.5f, p.ink(b.str("tone")), Modifier.widthIn(min = 48.dp), FontWeight.Medium, lines = 1, align = TextAlign.End)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun PictureBlock(v: JSONObject, x: ProgressPanel, wide: Boolean = false) {
    val p = LocalYedu.current
    val picture = x.picture
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val shape = RoundedCornerShape(10.dp)
        if (picture != null) androidx.compose.foundation.Image(remember(picture) { androidx.compose.ui.graphics.painter.BitmapPainter(picture.asImage()) },
            v.str("say").ifEmpty { "Preview of the picture" }, Modifier.width(if (wide) 320.dp else 204.dp).aspectRatio(picture.width / picture.height.toFloat()).clip(shape).border(1.dp, p.border, shape))
        else Box(Modifier.width(if (wide) 320.dp else 204.dp).aspectRatio(.8f).clip(shape).background(p.mantle).inkEdge(shape), Alignment.Center) { Say("Drawing the picture…", 14f, p.muted) }
        if (v.str("caption").isNotEmpty()) Say(v.str("caption"), 13f, p.muted, align = TextAlign.Center)
    }
}
