@file:OptIn(ExperimentalMaterial3Api::class)

package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

// The picture whose parts are asked. The desktop's twin is src/desktop/views/review/covers.rs.

private val COVER = Color(0xFFFADC95)
private val EDGE = Color(0xFF8F6B1E)
private val INK = Color(0xFF2A2118)

@Composable
internal fun CoverPage(e: CardEditor, pick: CardPickers) {
    val p = LocalYedu.current
    val d = e.drawing ?: return
    var details by remember { mutableStateOf(false) }
    BoxWithConstraints(Modifier.fillMaxSize()) { val short = maxHeight < 480.dp; Column(Modifier.fillMaxSize()) {
        EditBar(e, "Picture card", if (!e.state.isNew) "Save" else if (d.cards > 1) "Add ${d.cards}" else "Add", d.undo)
        EditSaid(e)
        Stage(e, d, Modifier.weight(1f).fillMaxWidth())
        // A phone lying on its side: the picture needs the height more.
        if (!short) Text(
            "Draw over what you want to be asked.\nEach number is one card. Two fingers zoom.", Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 10.dp),
            color = p.muted, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center,
        )
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 12.dp).clip(RoundedCornerShape(18.dp)).background(p.base)
                .border(if (p.isEInk) 1.5.dp else 1.dp, p.border, RoundedCornerShape(18.dp)).padding(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            listOf(Glyph.SelectMask to "Select and move", Glyph.Rectangle to "Rectangle", Glyph.Ellipse to "Ellipse", Glyph.Polygon to "Corner by corner").forEachIndexed { i, (glyph, name) ->
                val on = d.tool == i
                Box(
                    Modifier.size(48.dp).clip(RoundedCornerShape(12.dp)).background(if (!on) Color.Transparent else if (p.isEInk) p.text else p.accent.copy(alpha = 0.2f))
                        .clickable { e.draw { it.chooseTool(i.toUInt()) } }.semantics { contentDescription = name; selected = on },
                    contentAlignment = Alignment.Center,
                ) { Symbol(glyph, if (!on) p.text else if (p.isEInk) p.base else p.accentText, 22) }
            }
            // Closes the polygon that is being drawn, else removes what is selected.
            if (d.corners.size > 2) GlyphButton(Glyph.CloseShape, "Close the shape") { e.draw { it.closeShape() } }
            GlyphButton(Glyph.Delete, "Remove the selected part", enabled = d.selected != null || d.corners.isNotEmpty()) { e.draw { it.deleteCover() } }
            Spacer(Modifier.weight(1f))
            Row(
                Modifier.clip(RoundedCornerShape(12.dp)).clickable { details = true }.heightIn(min = 48.dp).padding(horizontal = 12.dp),
                Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
            ) {
                Symbol(Glyph.Controls, p.text, 19)
                Text("Details", color = p.text, style = MaterialTheme.typography.labelLarge, maxLines = 1)
            }
        }
    } }
    if (details) Details(e, d, pick) { details = false }
}

@Composable
private fun Stage(e: CardEditor, d: EditDrawing, modifier: Modifier) = BoxWithConstraints(modifier.clipToBounds()) {
    val p = LocalYedu.current
    val measurer = rememberTextMeasurer()
    val pad = with(androidx.compose.ui.platform.LocalDensity.current) { 16.dp.toPx() }
    val room = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat())
    val w = minOf(room.width - 2 * pad, (room.height - 2 * pad) * d.wide).coerceAtLeast(40f)
    val base = Size(w, w / d.wide)
    // Zoomed with two fingers, around where the picture is.
    var zoom by remember(d.wide) { mutableFloatStateOf(1f) }
    var middle by remember(d.wide) { mutableStateOf(Offset.Zero) }
    val size = Size(base.width * zoom, base.height * zoom)
    val origin = Offset((room.width - size.width) / 2, (room.height - size.height) / 2) + middle
    val place by rememberUpdatedState(origin to size)
    val picture = e.state.picture?.media?.firstOrNull { !it.sound && it.file != null }
    val dots = (w * 2).roundToInt().let { if (picture == null || picture.svg || picture.width == 0) it else minOf(it, picture.width) }
    val shown = picture?.file?.let { cardImage(it, picture.svg, dots, false).value.image }
    fun part(at: Offset): Offset = place.let { (o, s) -> Offset((at.x - o.x) / s.width, (at.y - o.y) / s.height) }
    val limits by rememberUpdatedState(room to base)
    val gestures = Modifier.pointerInput(e) {
        val near = 20.dp.toPx()
        awaitEachGesture {
            val down = awaitFirstDown()
            down.consume()
            var drawing = false
            var zooming = false
            fun begin() { drawing = true; part(down.position).let { at -> e.draw { it.press(at.x, at.y, near / place.second.height) } } }
            while (true) {
                val event = awaitPointerEvent()
                val up = event.changes.none { it.pressed }
                if (!drawing && event.changes.count { it.pressed } >= 2) zooming = true
                if (zooming) {
                    if (event.changes.count { it.pressed } >= 2) {
                        val (space, whole) = limits
                        val center = event.calculateCentroid(useCurrent = false)
                        val (o, s) = place
                        val next = (zoom * event.calculateZoom()).coerceIn(1f, 8f)
                        val by = next / zoom
                        // What is between the fingers stays there.
                        val to = center + (o - center) * by + event.calculatePan()
                        val now = Size(s.width * by, s.height * by)
                        val free = Offset(maxOf(0f, (now.width - space.width) / 2 + near), maxOf(0f, (now.height - space.height) / 2 + near))
                        val moved = to - Offset((space.width - now.width) / 2, (space.height - now.height) / 2)
                        zoom = next
                        middle = if (next <= 1f || whole.width <= 0f) Offset.Zero else Offset(moved.x.coerceIn(-free.x, free.x), moved.y.coerceIn(-free.y, free.y))
                    }
                } else {
                    val change = event.changes.firstOrNull { it.id == down.id }
                    if (change != null) {
                        if (!drawing && (change.position - down.position).getDistance() > viewConfiguration.touchSlop) begin()
                        if (drawing && change.pressed && change.positionChanged()) part(change.position).let { at -> e.draw { it.drag(at.x, at.y) } }
                        if (!change.pressed) {
                            if (!drawing) begin()
                            e.draw { it.release() }
                            event.changes.forEach { it.consume() }
                            // The other fingers do nothing more.
                            var rest = event.changes.any { it.pressed }
                            while (rest) rest = awaitPointerEvent().changes.onEach { it.consume() }.any { it.pressed }
                            break
                        }
                    }
                }
                event.changes.forEach { it.consume() }
                if (up) break
            }
        }
    }
    Canvas(Modifier.fillMaxSize().then(gestures).semantics { contentDescription = "The picture with ${many(d.covers.size, "covered part")}" }) {
        fun at(x: Pair<Float, Float>) = Offset(origin.x + x.first * size.width, origin.y + x.second * size.height)
        fun path(points: List<Pair<Float, Float>>, closed: Boolean) = Path().apply {
            points.forEachIndexed { i, x -> at(x).let { if (i == 0) moveTo(it.x, it.y) else lineTo(it.x, it.y) } }
            if (closed) close()
        }
        fun ring(x: Pair<Float, Float>) {
            drawCircle(Color.White, 7.dp.toPx(), at(x))
            drawCircle(p.accent, 7.dp.toPx(), at(x), style = Stroke(2.5.dp.toPx()))
        }
        if (shown != null) drawImage(shown, dstOffset = IntOffset(origin.x.roundToInt(), origin.y.roundToInt()), dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()))
        else if (p.isEInk) inkFrame(origin, size, 1.dp.toPx(), p.text)
        else drawRect(p.surface, origin, size)
        d.covers.forEachIndexed { i, c ->
            val outline = path(c.outline, true)
            val on = d.selected == i
            drawPath(outline, if (p.isEInk) Color.White else COVER.copy(alpha = 0.86f))
            drawPath(outline, if (on) p.accent else EDGE, style = Stroke((if (on) 3.dp else 1.3.dp).toPx()))
            val b = outline.getBounds()
            val fs = minOf(b.height * 0.6f, b.width * 0.8f, 24.sp.toPx())
            if (fs >= 5.dp.toPx()) {
                val made = measurer.measure("${c.number}", TextStyle(color = INK, fontSize = fs.toSp(), fontWeight = FontWeight.SemiBold))
                drawText(made, topLeft = b.center - Offset(made.size.width / 2f, made.size.height / 2f))
            }
        }
        if (d.corners.size > 1) drawPath(path(d.corners, false), p.accent, style = Stroke(2.5.dp.toPx()))
        d.corners.forEach(::ring)
        d.handles.forEach(::ring)
    }
}

@Composable
private fun Details(e: CardEditor, d: EditDrawing, pick: CardPickers, close: () -> Unit) {
    val p = LocalYedu.current
    val s = e.state
    YeduSheet(close, whole = true) {
        PagedColumn(
            modifier = Modifier,
            inner = Modifier.padding(horizontal = 20.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (s.isNew) DeckButton(e)
            val (title, extra) = s.fields.firstOrNull { it.name == "Header" } to s.fields.firstOrNull { it.name == "Back Extra" }
            title?.let { FieldBox(e, it) }
            Text("WHILE ASKING", Modifier.padding(top = 4.dp), style = kickerStyle(), color = p.accentText)
            ChoiceRow(d.all, "Cover everything", "The other parts stay hidden, too") { e.draw { it.coverAll(true) } }
            ChoiceRow(!d.all, "Cover only the asked part", null) { e.draw { it.coverAll(false) } }
            extra?.let { FieldBox(e, it) }
            for (f in s.fields) if (f != title && f != extra && f.role != "picture" && (f.text.isNotBlank() || f.media.isNotEmpty())) FieldBox(e, f)
            TagsBox(e)
            ReviewButton("Another picture", Modifier.fillMaxWidth(), Glyph.Picture) { close(); pick.picture(EditTarget(s.picture?.at)) }
        }
    }
}
