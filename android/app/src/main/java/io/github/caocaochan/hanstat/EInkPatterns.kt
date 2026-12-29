package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

/** [PartBar] slot of what belongs to no level: left empty on e-ink. */
internal const val NO_LEVEL = -1

/** Slots with a pattern of their own. */
internal const val PATTERN_SLOTS = 8

private const val TILE = 8

/** Whether a slot's pattern has ink at a cell. Neighbouring slots differ in both direction and darkness. */
internal fun patternInk(slot: Int, x: Int, y: Int): Boolean = if (slot < 0) false else when (slot % PATTERN_SLOTS) {
    0 -> true
    1 -> (x + y) % 4 == 0
    2 -> y % 4 < 2
    3 -> x % 4 == 0
    4 -> (x / 2 + y / 2) % 2 == 0
    5 -> x % 4 == 1 && y % 4 == 1
    6 -> x % 4 != 0 && y % 4 != 0
    else -> (x - y + TILE) % TILE < 2
}

/**
 * One repeat of a slot's pattern. E-ink shows grey as dots and leaves traces of it, so parts of a bar are told
 * apart by patterns of pure ink and paper; whole pixels keep their edges free of grey, too.
 */
internal fun patternTile(slot: Int, cell: Int, ink: Color, paper: Color): Bitmap {
    val side = TILE * cell
    val (on, off) = ink.toArgb() to paper.toArgb()
    val pixels = IntArray(side * side) { if (patternInk(slot, it % side / cell, it / side / cell)) on else off }
    return Bitmap.createBitmap(pixels, side, side, Bitmap.Config.ARGB_8888)
}

/** The pattern of a slot, to draw with. */
@Composable
internal fun patternBrush(slot: Int): Brush {
    val p = LocalYedu.current
    val cell = with(LocalDensity.current) { 1.dp.toPx() }.roundToInt().coerceAtLeast(1)
    return remember(slot, cell, p) {
        ShaderBrush(ImageShader(patternTile(slot, cell, p.text, p.base).asImageBitmap(), TileMode.Repeated, TileMode.Repeated))
    }
}

/** The colour of a bar's part; on e-ink the pattern of its slot. */
@Composable
internal fun Modifier.partFill(slot: Int, color: Color): Modifier {
    if (!LocalYedu.current.isEInk) return background(color)
    val brush = patternBrush(slot)
    return drawBehind { drawRect(brush) }
}

/** A faint wash of a colour behind something. E-ink has no faint colours, so there it is left out. */
internal fun Color.tint(alpha: Float) = if (BuildConfig.EREADER_BUILD) Color.Transparent else copy(alpha = alpha)

/** A softened line or text, at full strength on e-ink. */
internal fun Color.soft(alpha: Float) = if (BuildConfig.EREADER_BUILD) this else copy(alpha = alpha)

/** A shape known by its shade alone; on e-ink by its outline. */
@Composable
internal fun Modifier.tile(color: Color, shape: Shape = RectangleShape): Modifier {
    val p = LocalYedu.current
    return if (p.isEInk) background(p.base, shape).border(1.dp, p.border, shape) else background(color, shape)
}

/** An outline that only e-ink needs, where neither shade nor shadow sets a thing apart. */
@Composable
internal fun Modifier.inkEdge(shape: Shape, on: Boolean = true): Modifier {
    val p = LocalYedu.current
    return if (on && p.isEInk) border(1.5.dp, p.border, shape) else this
}

/** A strip along the lower edge with the pattern of a state, for e-ink; the character above stays on plain paper. */
@Composable
internal fun BoxScope.StateStrip(slot: Int) {
    val p = LocalYedu.current
    Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth()) {
        Box(Modifier.fillMaxWidth().height(1.dp).background(p.text))
        Box(Modifier.fillMaxWidth().height(6.dp).partFill(slot, p.text))
    }
}

/** How far a value goes, as a bar along the lower edge, for e-ink. */
internal fun Modifier.levelBar(part: Float, ink: Color) = drawBehind {
    val high = 5.dp.toPx().roundToInt().toFloat()
    if (part > 0f) drawRect(ink, Offset(0f, size.height - high), Size((size.width * part.coerceAtMost(1f)).roundToInt().toFloat(), high))
}

/** The slot of a named colour of Progress. Names that share a chart differ. */
internal fun toneSlot(name: String) = when (name) {
    "accent" -> 0; "green" -> 1; "blue" -> 2; "red" -> 3; "yellow" -> 4; "", "lavender" -> 5; "teal" -> 6; "none" -> NO_LEVEL; else -> 7
}

/** Lines of one chart by their dashes, in dp; the first is whole. */
private val DASHES = listOf(null, floatArrayOf(9f, 4f), floatArrayOf(2f, 3f), floatArrayOf(9f, 3f, 2f, 3f), floatArrayOf(5f, 3f), floatArrayOf(9f, 3f, 2f, 3f, 2f, 3f))

internal fun Density.dashes(slot: Int): PathEffect? =
    DASHES[slot.mod(DASHES.size)]?.let { d -> PathEffect.dashPathEffect(FloatArray(d.size) { d[it].dp.toPx() }) }

/** The sample of a dashed line beside its name. */
@Composable
internal fun DashSwatch(slot: Int) {
    val p = LocalYedu.current
    Canvas(Modifier.size(34.dp, 14.dp).background(p.base)) {
        drawLine(p.text, Offset(0f, size.height / 2), Offset(size.width, size.height / 2), 2.4.dp.toPx(), pathEffect = dashes(slot))
    }
}

/** A line of a chart's grid; dotted on e-ink, so that the curve stands out. */
internal fun DrawScope.gridLine(p: YeduPalette, y: Float, left: Float = 0f, color: Color = p.border.copy(alpha = .55f), wide: Float = 1.dp.toPx()) =
    if (BuildConfig.EREADER_BUILD) drawLine(
        p.border, Offset(left, y.roundToInt() + .5f), Offset(size.width, y.roundToInt() + .5f), 1.dp.toPx().roundToInt().coerceAtLeast(1).toFloat(),
        pathEffect = PathEffect.dashPathEffect(floatArrayOf(1.dp.toPx(), 4.dp.toPx())),
    ) else drawLine(color, Offset(left, y), Offset(size.width, y), wide)

/** A frame in whole pixels. */
internal fun DrawScope.inkFrame(at: Offset, area: Size, thick: Float, ink: Color) {
    val (l, t) = at.x.roundToInt().toFloat() to at.y.roundToInt().toFloat()
    val (r, b) = (at.x + area.width).roundToInt().toFloat() to (at.y + area.height).roundToInt().toFloat()
    val w = thick.roundToInt().coerceAtLeast(1).toFloat()
    drawRect(ink, Offset(l, t), Size(r - l, w))
    drawRect(ink, Offset(l, b - w), Size(r - l, w))
    drawRect(ink, Offset(l, t), Size(w, b - t))
    drawRect(ink, Offset(r - w, t), Size(w, b - t))
}

/** How much of its cell each step of a heat map fills. */
private val MARKS = floatArrayOf(.16f, .4f, .6f, .8f, 1f)

/** A cell of a heat map on e-ink: a square that grows with the level, in whole pixels. -1 is empty; [ring] is the width of a frame around it. [hole] is the paper's colour for a day that met its goal: a dot in the square, which keeps its size. */
internal fun DrawScope.heatMark(level: Int, at: Offset, area: Size, ink: Color, ring: Float = 0f, hole: Color? = null) {
    var l = at.x.roundToInt()
    var t = at.y.roundToInt()
    var r = (at.x + area.width).roundToInt()
    var b = (at.y + area.height).roundToInt()
    if (ring > 0f) {
        inkFrame(at, area, ring, ink)
        val inner = ring.roundToInt().coerceAtLeast(1) + 1.dp.toPx().roundToInt().coerceAtLeast(1)
        l += inner; t += inner; r -= inner; b -= inner
    }
    if (level < 0 || r <= l || b <= t) return
    val share = MARKS[level.coerceIn(0, 4)]
    // An even rest leaves the same room on both sides.
    fun side(all: Int): Int { val n = (all * share).roundToInt().coerceIn(1, all); return if ((all - n) % 2 == 0) n else (n + 1).coerceAtMost(all) }
    val (w, h) = side(r - l) to side(b - t)
    val (x, y) = l + (r - l - w) / 2 to t + (b - t - h) / 2
    drawRect(ink, Offset(x.toFloat(), y.toFloat()), Size(w.toFloat(), h.toFloat()))
    if (hole == null || minOf(w, h) < 4) return
    val dot = (minOf(w, h) * .25f).roundToInt().coerceAtLeast(2).let { if ((minOf(w, h) - it) % 2 == 0) it else it + 1 }
    drawRect(hole, Offset((x + (w - dot) / 2).toFloat(), (y + (h - dot) / 2).toFloat()), Size(dot.toFloat(), dot.toFloat()))
}

/** A step of a heat map in its legend. */
@Composable
internal fun HeatSwatch(level: Int, color: Color, size: Dp, round: Dp, ring: Boolean = false, edge: Color? = null, goal: Boolean = false) {
    val p = LocalYedu.current
    if (p.isEInk) Canvas(Modifier.size(14.dp)) { heatMark(level, Offset.Zero, this.size, p.text, if (ring) 1.dp.toPx() else 0f, if (goal) p.base else null) }
    else Box(Modifier.size(size).background(color, RoundedCornerShape(round)).then(if (edge == null) Modifier else Modifier.border(1.dp, edge, RoundedCornerShape(round))))
}

/** A bar cut into [PartBarPart]s. */
@Composable
internal fun PartBar(content: @Composable RowScope.() -> Unit) {
    val p = LocalYedu.current
    if (p.isEInk) Row(Modifier.fillMaxWidth().height(20.dp).border(1.dp, p.text).padding(1.dp), content = content)
    else Row(Modifier.fillMaxWidth().height(12.dp).clip(RoundedCornerShape(6.dp)), content = content)
}

@Composable
internal fun RowScope.PartBarPart(weight: Float, slot: Int, color: Color, last: Boolean, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val line = with(LocalDensity.current) { 1.dp.toPx() }.roundToInt().coerceAtLeast(1).toFloat()
    val edge = if (!p.isEInk || last) Modifier else Modifier.drawBehind {
        // Paper on both sides of the line, so that it also shows beside a black part.
        drawRect(p.base, Offset(size.width - 3 * line, 0f), Size(3 * line, size.height))
        drawRect(p.text, Offset(size.width - 2 * line, 0f), Size(line, size.height))
    }
    Box(modifier.weight(weight).fillMaxSize().partFill(slot, color).then(edge))
}

/** The sample of a part beside its name. */
@Composable
internal fun PartSwatch(slot: Int, color: Color) {
    val p = LocalYedu.current
    if (p.isEInk) Box(Modifier.size(18.dp).border(1.dp, p.text).padding(1.dp).partFill(slot, color))
    else Box(Modifier.size(8.dp).clip(RoundedCornerShape(4.dp)).background(color))
}
