package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.isComicId
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

internal fun android.graphics.Bitmap.asImage(): ImageBitmap = asImageBitmap()

internal fun progressText(size: Float, weight: FontWeight? = null, family: FontFamily = Inter) =
    TextStyle(fontFamily = family, fontSize = size.sp, lineHeight = (size * 1.36f).sp, fontWeight = weight)

/** Whether [text] is in Chinese, Japanese or Korean, which the literary font is for. */
internal fun hasEastAsian(text: String) = text.codePoints().anyMatch {
    it in 0x1100..0x11FF || it in 0x2E80..0xD7FF || it in 0xF900..0xFAFF || it in 0xFF00..0xFFEF || it in 0x20000..0x3FFFF
}

/** Text of a page. */
@Composable
internal fun Say(
    text: String, size: Float, color: Color, modifier: Modifier = Modifier, weight: FontWeight? = null,
    lines: Int = Int.MAX_VALUE, align: TextAlign? = null, literary: Boolean = false,
) = Text(text, modifier, color = color, style = progressText(size, weight, if (literary && hasEastAsian(text)) LocalChineseUiFont.current ?: FontFamily.Serif else Inter),
    maxLines = lines, softWrap = lines > 1, overflow = TextOverflow.Ellipsis, textAlign = align)

internal fun Modifier.says(text: String) = if (text.isEmpty()) this else semantics { contentDescription = text }

/** A line or a part that is chosen, tinted a little beyond its edges. */
@Composable
internal fun Modifier.chosen(on: Boolean): Modifier {
    if (!on) return this
    val p = LocalYedu.current
    val color = if (p.isEInk) p.text else mix(p.accent, p.base, TINT)
    val style = if (p.isEInk) Stroke(with(LocalDensity.current) { 1.5.dp.toPx() }) else Fill
    return drawBehind { val out = 6.dp.toPx(); drawRoundRect(color, Offset(-out, 0f), Size(size.width + 2 * out, size.height), CornerRadius(7.dp.toPx()), style) }
}
internal const val TINT = .13f

@Composable
internal fun Icon(name: String, color: Color, size: Int, filled: Boolean = false, modifier: Modifier = Modifier) =
    Symbol(Glyph.named(name), color, size, filled, modifier)

@Composable
internal fun Hairline(modifier: Modifier = Modifier) = Box(modifier.fillMaxWidth().height(1.dp).background(LocalYedu.current.let { if (it.isEInk) it.border else it.surface }))

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Flow(gap: Dp, line: Dp, modifier: Modifier = Modifier, content: @Composable FlowRowScope.() -> Unit) =
    FlowRow(modifier.fillMaxWidth(), Arrangement.spacedBy(gap), Arrangement.spacedBy(line), content = content)

@Composable
internal fun Pair2(a: String, b: String) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    val p = LocalYedu.current
    Say(a, 15f, p.text, Modifier.weight(1f).semantics { heading() }, FontWeight.Medium)
    if (b.isNotEmpty()) Say(b, 13.5f, p.muted)
}

/** The choices of [items] below what opened them. */
@Composable
internal fun Choices(items: List<JSONObject>, open: Boolean, x: ProgressPanel, close: () -> Unit) {
    val p = LocalYedu.current
    DropdownMenu(open, close, containerColor = p.mantle, shape = RoundedCornerShape(12.dp), modifier = Modifier.heightIn(max = 420.dp).widthIn(min = 180.dp)) {
        items.forEach { c ->
            val label = c.str("label").let { if (it.length > 56) it.take(55) + "…" else it }
            DropdownMenuItem(
                text = { Say(label, 15f, if (c.yes("danger")) p.red else if (c.yes("on")) p.accentText else p.text) },
                trailingIcon = if (c.yes("on")) ({ Icon("tick", p.accentText, 17) }) else null,
                enabled = !c.yes("off"),
                onClick = { if (!c.yes("stay")) close(); x.activate(c) },
                modifier = Modifier.semantics { selected = c.yes("on") },
            )
        }
    }
}

/**
 * Whatever does something when pressed. One with nothing to do is drawn the same
 * and is no button for a screen reader either.
 */
@Composable
internal fun Press(
    b: JSONObject, x: ProgressPanel, modifier: Modifier = Modifier, say: String = "", quiet: Boolean = false,
    content: @Composable () -> Unit,
) {
    val menu = (b.opt("menu") as? JSONArray)?.values()?.filterIsInstance<JSONObject>()
    var open by remember { mutableStateOf(false) }
    val acts = b.acts()
    val words = say.ifEmpty { b.str("say") }
    val act = { if (menu != null) open = true else x.activate(b) }
    Box(modifier
        .then(if (!acts) Modifier else if (quiet) Modifier.clickable(remember { MutableInteractionSource() }, null, role = Role.Button) { act() }
            else Modifier.clip(RoundedCornerShape(7.dp)).clickable(role = Role.Button) { act() })
        .then(if (words.isEmpty()) Modifier else Modifier.clearAndSetSemantics {
            contentDescription = words
            if (acts) { role = Role.Button; onClick { act(); true } }
            if (b.has("on") && (acts || b.yes("on"))) selected = b.yes("on")
        })) {
        content()
        if (menu != null) Choices(menu, open, x) { open = false }
    }
}

private fun JSONObject.label() = str("label")

/** A link: its words in the accent colour, with an arrow when it leads on. */
@Composable
internal fun Go(b: JSONObject?, x: ProgressPanel, modifier: Modifier = Modifier, arrow: Boolean = true) {
    if (b == null || b.label().isEmpty() || !b.acts()) return
    val p = LocalYedu.current
    Press(b, x, modifier) {
        Row(Modifier.heightIn(min = 36.dp).padding(horizontal = 2.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
            Say(b.label(), 14.5f, if (b.yes("danger")) p.red else p.accentText, weight = FontWeight.Medium, lines = 2)
            if (arrow) Icon(if (b.opt("menu") is JSONArray) "down" else "right", p.accentText, 13)
        }
    }
}

@Composable
internal fun Primary(b: JSONObject?, x: ProgressPanel, modifier: Modifier = Modifier) {
    if (b == null || b.label().isEmpty()) return
    val p = LocalYedu.current
    val off = b.yes("off")
    val back = if (off) mix(p.border, p.base, .8f) else if (b.yes("danger")) p.red else p.accent
    Press(b, x, modifier.semantics { if (off) disabled() }) {
        Box(Modifier.fillMaxWidth().heightIn(min = 44.dp).then(if (off) Modifier.tile(back, RoundedCornerShape(8.dp)) else Modifier.background(back, RoundedCornerShape(8.dp))).padding(horizontal = 6.dp, vertical = 8.dp), Alignment.Center) {
            Say(b.label(), 15f, if (off && p.isEInk) p.muted.copy(alpha = .45f) else if (off) p.muted else p.onAccent, weight = FontWeight.SemiBold, lines = 2, align = TextAlign.Center)
        }
    }
}

@Composable
internal fun Outline(b: JSONObject?, x: ProgressPanel, modifier: Modifier = Modifier) {
    if (b == null || b.label().isEmpty()) return
    val p = LocalYedu.current
    val color = if (b.yes("danger")) p.red else p.accentText
    Press(b, x, modifier) {
        Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).border(1.dp, if (b.yes("danger")) p.red else p.border, RoundedCornerShape(8.dp)).padding(horizontal = 14.dp, vertical = 8.dp),
            Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
            if (b.str("icon").isNotEmpty()) Icon(b.str("icon"), p.accentText, 18)
            Say(b.label(), 15f, if (b.yes("off")) p.muted else color, weight = FontWeight.Medium, lines = 2, align = TextAlign.Center)
            if (b.opt("menu") is JSONArray) Icon("down", p.muted, 13)
        }
    }
}

/** A few choices beside each other. */
@Composable
internal fun Pills(items: List<JSONObject>, x: ProgressPanel, wrap: Boolean = false, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val isSegmented = !wrap && items.size in 2..4 && items.count { it.yes("on") } == 1
    if (isSegmented) {
        val trackShape = RoundedCornerShape(if (surface.eink) 10.dp else 11.dp)
        val pillShape = RoundedCornerShape(if (surface.eink) 7.dp else 8.dp)
        Row(
            modifier = modifier
                .clip(trackShape)
                .background(if (surface.eink) p.base else p.crust)
                .border(
                    if (surface.eink) 1.5.dp else 1.dp,
                    if (surface.eink) p.border else p.border.soft(0.45f),
                    trackShape,
                )
                .padding(3.dp),
            horizontalArrangement = Arrangement.spacedBy(3.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            items.forEach { b ->
                val on = b.yes("on")
                val bg = when {
                    on && surface.eink -> p.text
                    on -> p.base
                    else -> Color.Transparent
                }
                val ink = when {
                    on && surface.eink -> p.onAccent
                    on -> p.accentText
                    else -> p.muted
                }
                Press(b, x, Modifier.semantics { selected = on }) {
                    Row(
                        Modifier
                            .heightIn(min = 32.dp)
                            .clip(pillShape)
                            .background(bg)
                            .then(
                                if (on && !surface.eink) Modifier.border(1.dp, p.border.soft(if (p.dark) 0.5f else 0.7f), pillShape)
                                else Modifier
                            )
                            .padding(horizontal = 12.dp, vertical = 5.dp),
                        Arrangement.spacedBy(5.dp),
                        Alignment.CenterVertically,
                    ) {
                        if (b.str("icon").isNotEmpty()) Icon(b.str("icon"), ink, 15)
                        Say(b.label(), 13.5f, ink, weight = if (on) FontWeight.SemiBold else FontWeight.Medium, lines = 1)
                    }
                }
            }
        }
        return
    }
    @Composable
    fun one(b: JSONObject) {
        val on = b.yes("on")
        val chipShape = if (p.isEInk) RoundedCornerShape(8.dp) else CircleShape
        val bg = when {
            on && p.isEInk -> p.text
            on -> p.accent.copy(alpha = if (p.dark) 0.16f else 0.14f)
            p.isEInk -> Color.Transparent
            else -> p.mantle.copy(alpha = if (p.dark) 0.55f else 0.7f)
        }
        val edge = when {
            on && p.isEInk -> p.text
            on -> p.accent.soft(if (p.dark) 0.55f else 0.5f)
            p.isEInk -> p.border
            else -> p.border.soft(0.65f)
        }
        Press(b, x, Modifier.semantics { selected = on }) {
            Row(
                Modifier
                    .heightIn(min = 34.dp)
                    .background(bg, chipShape)
                    .border(1.dp, edge, chipShape)
                    .padding(horizontal = 13.dp, vertical = 6.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterVertically,
            ) {
                val ink = if (on) (if (p.isEInk) p.onAccent else p.accentText) else p.muted
                if (b.str("icon").isNotEmpty()) Icon(b.str("icon"), ink, 16)
                Say(b.label(), 13.5f, ink, weight = if (on) FontWeight.SemiBold else FontWeight.Medium, lines = 1)
            }
        }
    }
    if (wrap) Flow(8.dp, 8.dp, modifier) { items.forEach { one(it) } }
    else Row(modifier, Arrangement.spacedBy(6.dp)) { items.forEach { one(it) } }
}

/** The heading between the arrows that turn to the time before and after. */
@Composable
private fun Turns(v: JSONObject, x: ProgressPanel, content: @Composable () -> Unit) {
    if (!v.has("prev") && !v.has("next")) return content()
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) { content(); Turn(v.obj("prev"), "left", x); Turn(v.obj("next"), "right", x) }
}
@Composable
internal fun Turn(b: JSONObject?, icon: String, x: ProgressPanel) {
    val p = LocalYedu.current
    val on = b?.acts() == true
    Press(b ?: JSONObject(), x, Modifier, b?.label().orEmpty().ifEmpty { if (icon == "left") "Previous" else "Next" }) {
        Box(Modifier.size(40.dp), Alignment.Center) { Icon(icon, if (on) p.text else p.border, 18) }
    }
}

internal val progressCovers = object : android.util.LruCache<String, ImageBitmap>(8 * 1024 * 1024) {
    override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
}

/** [most], or as small as the longest word needs to stay in one piece within [room]. */
@Composable
private fun coverTitleSize(title: String, most: Float, room: Dp): Float {
    if (hasEastAsian(title)) return most
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    return remember(title, most, room, density) {
        val longest = title.split(Regex("(?<=-)|\\s+")).maxOf { measurer.measure(it, progressText(most), softWrap = false, maxLines = 1).size.width + 1 }
        (most * minOf(1f, with(density) { room.toPx() } / longest)).coerceAtLeast(4f)
    }
}

/** A cover, or the title of a book without one on a plain board. */
@Composable
internal fun BookCover(id: String, wide: Dp, x: ProgressPanel, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val book = remember(id, x.page) { x.host.book(id) }
    val file: File? = book?.cover
    val key = file?.let { it.path + it.lastModified() }
    val art by produceState(key?.let(progressCovers::get), key) {
        if (key != null && value == null) value = withContext(Dispatchers.IO) { decodeSampledCover(file.path, 320)?.also { progressCovers.put(key, it) } }
    }
    val shape = RoundedCornerShape(if (wide < 40.dp) 4.dp else 6.dp)
    Box(modifier.width(wide).aspectRatio(2f / 3f).clip(shape).background(if (p.isEInk) p.base else mix(p.accent, p.mantle, .25f)).then(if (p.isEInk) Modifier.border(1.dp, p.border, shape) else Modifier)) {
        val image = art
        if (image != null) Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop,
            colorFilter = if (LocalEInkSettings.current.grayscaleImages) EInkComposeGrayscaleFilter else null)
        else if (book != null) {
            val pad = if (wide < 40.dp) 3.dp else 4.dp
            Say(book.title, coverTitleSize(book.title, if (wide < 40.dp) 9f else 12f, wide - pad * 2), p.text, Modifier.align(Alignment.Center).padding(pad), lines = 4, align = TextAlign.Center, literary = true)
        }
        else Icon("book", p.muted, 16, modifier = Modifier.align(Alignment.Center))
    }
}

@Composable
private fun Lead(v: JSONObject, x: ProgressPanel, plain: Boolean) {
    val p = LocalYedu.current
    val mark = v.str("mark")
    when {
        v.str("cover").isNotEmpty() -> BookCover(v.str("cover"), 32.dp, x)
        v.str("emblem").isNotEmpty() -> Emblem(v.str("emblem"), 42.dp, v)
        v.str("glyph").isNotEmpty() -> Box(Modifier.size(40.dp).tile(p.surface, RoundedCornerShape(9.dp)), Alignment.Center) { Icon(v.str("glyph"), p.accentText, 21) }
        v.str("icon").isNotEmpty() -> Box(Modifier.size(38.dp).tile(p.surface, CircleShape), Alignment.Center) { Icon(v.str("icon"), if (v.str("tone").isEmpty()) p.text.soft(.8f) else p.ink(v.str("tone")), 19) }
        mark.isNotEmpty() -> {
            val n = mark.codePointCount(0, mark.length)
            Box(Modifier.size(40.dp).tile(p.surface, RoundedCornerShape(8.dp)), Alignment.Center) {
                Say(if (n in 3..4) mark.substring(0, mark.offsetByCodePoints(0, 2)) + "\n" + mark.substring(mark.offsetByCodePoints(0, 2)) else mark,
                    if (n == 1) 23f else if (n == 2) 17f else 13.5f, p.text, align = TextAlign.Center, literary = true, lines = 2)
            }
        }
        else -> if (!plain) Unit
    }
}

/** One line of a list. */
@Composable
internal fun Item(v: JSONObject, last: Boolean, x: ProgressPanel, line: Boolean = true, chain: Boolean = false) {
    val p = LocalYedu.current
    val rawButton = if (v.acts()) v else v.obj("button") ?: JSONObject()
    val plain = v.yes("plain")
    val cover = v.str("cover")
    val book = if (cover.isEmpty()) null else remember(cover, x.page) { x.host.book(cover) }
    val removed = cover.isNotEmpty() && book == null && !isComicId(cover)
    val b = if (removed && rawButton.str("action") in setOf("open", "book")) JSONObject() else rawButton
    val savedTitle = v.str("saved_title")
    val title = v.str("title").ifEmpty {
        if (cover.isNotEmpty()) {
            book?.title ?: if (savedTitle.isNotEmpty()) "$savedTitle (not in Library)" else "Removed book"
        } else ""
    }
    val sub = v.str("sub").ifEmpty { if (cover.isEmpty() || book == null || v.has("sub")) "" else if (book.read) "Finished" else "${book.progress}% read" }
    val lead = listOf("cover", "emblem", "glyph", "icon", "mark").any { v.str(it).isNotEmpty() }
    val value = v.str("value")
    val bar = v.num("bar")
    // Large text has no room for a value beside the title.
    val large = LocalDensity.current.fontScale >= 1.3f
    val tall = if (sub.isEmpty()) 52.dp else if (chain) 60.dp else if (v.str("glyph").isNotEmpty()) 72.dp else 76.dp
    Press(b, x, Modifier.chosen(v.yes("on")).fillMaxWidth(), v.str("say").ifEmpty { listOf(title, sub, value).filter(String::isNotEmpty).joinToString(", ") }) {
        Column {
            Row(Modifier.fillMaxWidth().heightIn(min = tall).padding(vertical = 7.dp), Arrangement.spacedBy(if (cover.isNotEmpty()) 16.dp else 12.dp), Alignment.CenterVertically) {
                if (lead) Lead(v, x, plain)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (cover.isNotEmpty() && !plain) 2.dp else 5.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        if (cover.isNotEmpty() && !plain) Say(title, 17.5f, p.text, Modifier.weight(1f), lines = 2, literary = true)
                        else if (v.yes("hanzi")) Say(title, 19f, p.text, Modifier.weight(1f), lines = 2, literary = true)
                        else Say(title, 14.5f, p.text, Modifier.weight(1f), FontWeight.Medium, lines = 3)
                        if (value.isNotEmpty() && !large) Say(value, 14.5f, if (cover.isNotEmpty() && !plain) p.text else p.ink(v.str("tone")), Modifier.widthIn(max = 150.dp), weight = FontWeight.Medium, align = TextAlign.End, lines = 2)
                    }
                    if (value.isNotEmpty() && large) Say(value, 14.5f, if (cover.isNotEmpty() && !plain) p.text else p.ink(v.str("tone")), weight = FontWeight.Medium)
                    if (sub.isNotEmpty() || bar != null) Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
                        Say(sub, 13f, p.muted, Modifier.weight(1f), lines = 3)
                        if (bar != null) Track(bar.toFloat(), p.tone(v.str("tone"), p.accent), Modifier.width(84.dp), 5.dp)
                    }
                }
                // The steps of a chain are read along their line, without arrows.
                val menu = b.opt("menu") is JSONArray
                if (b.acts() && (!chain || menu)) {
                    // Beside the first line where there is a second.
                    val one = with(LocalDensity.current) { (14.5f * 1.36f).sp.toDp() }
                    val below = if (sub.isEmpty() && bar == null || v.str("glyph").isNotEmpty()) 0.dp else with(LocalDensity.current) { (13f * 1.36f).sp.toDp() } + 5.dp
                    Box(Modifier.padding(bottom = below).height(one), Alignment.Center) { Icon(if (menu) "more" else "right", p.muted, 14) }
                }
            }
            if (line && !last && !chain) Hairline()
        }
    }
}

@Composable
private fun Facts(facts: List<JSONObject>, x: ProgressPanel, plain: Boolean = false) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth()) {
        facts.forEach { f ->
            Hairline()
            Press(f, x, Modifier.fillMaxWidth()) {
                Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(vertical = 6.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    if (f.str("icon").isNotEmpty()) Icon(f.str("icon"), if (f.str("tone") == "green") p.green else p.tone("lavender"), 18)
                    Say(f.label(), 14.5f, if (plain) p.text else p.muted, Modifier.weight(1f), if (plain) FontWeight.Medium else null)
                    Say(f.opt("value")?.takeIf { it != JSONObject.NULL }?.toString().orEmpty(), 14.5f, p.ink(f.str("tone"), if (plain) p.muted else p.text), Modifier.widthIn(max = 210.dp), weight = FontWeight.Medium, align = TextAlign.End)
                    if (f.acts()) Icon("right", p.muted, 13)
                }
            }
        }
    }
}

/** One part of a page. [first] stands at its top. */
@Composable
internal fun Block(v: JSONObject, x: ProgressPanel, first: Boolean = false, wide: Boolean = false) {
    val p = LocalYedu.current
    when (v.str("t")) {
        "head" -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val size = if (v.yes("small")) 18f else 20f
            val choice = v.parts("choice")
            @Composable
            fun title() = Turns(v, x) {
                Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (v.str("icon").isNotEmpty()) Icon(v.str("icon"), p.ink(v.str("tone")), 23)
                    Say(v.str("title"), size, p.text, Modifier.semantics { heading() }, FontWeight.SemiBold)
                }
            }
            val go = v.obj("button")?.takeIf { it.acts() }
            if (choice.isEmpty() && go == null) title() else Beside({ title() }) { if (go != null) Go(go, x, arrow = false) else Pills(choice, x) }
            if (v.str("sub").isNotEmpty()) Say(v.str("sub"), 14f, p.muted)
        }
        "onward" -> Box(Modifier.fillMaxWidth(), Alignment.CenterEnd) { Go(v.obj("button"), x) }
        "top" -> Top(v, x)
        "split" -> SplitBlock(v.parts("parts"))
        "keys" -> Column(Modifier.fillMaxWidth()) {
            v.parts("parts").forEach { k ->
                Press(k, x, Modifier.fillMaxWidth(), k.label() + ", " + k.str("value")) {
                    Row(Modifier.fillMaxWidth().heightIn(min = 34.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        val on = k.opt("on") != false
                        if (p.isEInk) PartSwatch(if (on) toneSlot(k.str("tone")) else NO_LEVEL, p.text)
                        else Icon(if (on) "check" else "", if (on) p.tone(k.str("tone")) else p.muted, 18)
                        Say(k.label(), 14.5f, if (on) p.text else p.muted, Modifier.weight(1f))
                        Say(k.str("value"), 14.5f, if (on) p.ink(k.str("tone")) else p.muted, weight = FontWeight.Medium)
                    }
                }
            }
        }
        "bars" -> BarsBlock(v, x, wide)
        "table" -> TableBlock(v, x)
        "meter" -> {
            val tone = p.tone(v.str("tone"), p.accent)
            Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(7.dp)) {
                val words: @Composable () -> Unit = {
                    if (v.label().isNotEmpty() || v.str("value").isNotEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                        Say(v.label(), 14f, if (v.yes("under")) p.muted else p.text, Modifier.weight(1f), if (v.yes("under")) null else FontWeight.Medium)
                        Say(v.str("value"), 14f, if (v.yes("under")) p.muted else p.ink(v.str("tone"), p.accentText), weight = FontWeight.Medium)
                    }
                }
                if (!v.yes("under")) words()
                Track((v.num("n") ?: 0.0).toFloat(), tone, Modifier.fillMaxWidth())
                if (v.yes("under")) words()
            }
        }
        "meters" -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            var all = v.parts("items")
            val from = v.num("from")?.toInt(); val few = v.num("few")?.toInt()
            if (from != null && few != null) all = all.drop(from).take(few)
            all.forEach { m ->
                Press(m.obj("button") ?: JSONObject(), x, Modifier.fillMaxWidth(), m.str("say").ifEmpty { listOf(m.label(), m.str("note"), m.str("value")).filter(String::isNotEmpty).joinToString(", ") }) {
                    Row(Modifier.fillMaxWidth().padding(vertical = if (m.str("cover").isEmpty()) 6.dp else 2.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                        if (m.str("cover").isNotEmpty()) BookCover(m.str("cover"), 32.dp, x)
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp)) {
                                Say(m.label(), 14.5f, p.text, Modifier.weight(1f, m.str("note").isEmpty()), FontWeight.Medium, lines = 2)
                                if (m.str("note").isNotEmpty()) Say(m.str("note"), 14f, p.muted, Modifier.weight(1f), lines = 1)
                                Say(m.str("value"), 14.5f, p.ink(m.str("tone"), p.accentText), weight = FontWeight.Medium, lines = 1)
                            }
                            Track((m.num("n") ?: 0.0).toFloat(), p.tone(m.str("tone"), p.accent), Modifier.fillMaxWidth(), second = m.num("also")?.let { it.toFloat() to p.tone("yellow") })
                        }
                    }
                }
            }
        }
        "lines" -> LinesBlock(v, x)
        "legend" -> LegendBlock(v.parts("items"), x)
        "flow" -> FlowBlock(v.parts("items"), x, wide)
        "cells" -> CellsBlock(v, x)
        "heat" -> HeatBlock(v, x)
        "month" -> MonthBlock(v, x)
        "funnel" -> FunnelBlock(v.parts("rows"), x)
        "welcome" -> Column(Modifier.fillMaxWidth().padding(top = 38.dp, bottom = 14.dp), Arrangement.spacedBy(18.dp), Alignment.CenterHorizontally) {
            Box(Modifier.size(150.dp), Alignment.Center) {
                Box(Modifier.size(150.dp).background(p.surface.tint(.4f), CircleShape)); Box(Modifier.size(110.dp).tile(p.surface.copy(alpha = .8f), CircleShape))
                Icon("book", p.accentText, 66)
                Icon("star", p.tone("yellow"), 22, true, Modifier.align(Alignment.TopEnd).padding(top = 17.dp, end = 17.dp))
                Icon("star", p.tone("lavender"), 14, true, Modifier.align(Alignment.TopStart).padding(top = 33.dp, start = 14.dp))
            }
            Say(v.str("title"), 21.5f, p.text, Modifier.padding(top = 18.dp).semantics { heading() }, FontWeight.SemiBold, align = TextAlign.Center)
            Say(v.str("text"), 15f, p.muted, Modifier.widthIn(max = 330.dp), align = TextAlign.Center)
            Primary(v.obj("primary"), x, Modifier.padding(top = 12.dp).width(236.dp))
            Go(v.obj("secondary"), x, arrow = false)
        }
        "badges" -> Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            v.parts("items").take(if (wide) 5 else 3).forEach { b ->
                Press(b, x, Modifier.weight(1f), b.str("say").ifEmpty { b.label() + ", " + b.str("sub") }) {
                    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Emblem(b.str("emblem"), 96.dp, b)
                        Say(b.label(), 14.5f, p.text, weight = FontWeight.Medium, align = TextAlign.Center, lines = 2)
                        Say(b.str("sub"), 13f, p.ink(b.str("tone"), p.muted), align = TextAlign.Center, lines = 2)
                    }
                }
            }
        }
        "album" -> {
            val all = v.texts("covers")
            val lines: @Composable (TextAlign, Modifier) -> Unit = { to, m ->
                Column(m, Arrangement.spacedBy(if (wide) 3.dp else 8.dp), if (wide) Alignment.CenterHorizontally else Alignment.Start) {
                    v.texts("lines").forEachIndexed { i, s -> Say(s, if (i == 0) 15f else 14f, if (i == 0) p.text else p.muted, weight = if (i == 0) FontWeight.Medium else null, align = to) }
                    if (!wide) Go(v.obj("button"), x)
                }
            }
            if (wide) Column(Modifier.fillMaxWidth().background(p.mantle, RoundedCornerShape(12.dp)).padding(18.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) { all.forEach { BookCover(it, 78.dp, x) } }
                lines(TextAlign.Center, Modifier); Go(v.obj("button"), x)
            } else Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
                if (all.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) { all.take(3).forEach { BookCover(it, 56.dp, x) } }
                lines(TextAlign.Start, Modifier.weight(1f))
            }
        }
        "strip" -> StripBlock(v, x)
        "picture" -> PictureBlock(v, x, wide)
        "stack" -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            val two = v.parts("buttons")
            // On a phone a picture is mostly for sharing; both stand in one line.
            if (!wide && two.size == 2 && two[1].str("action") == "picture_share" && LocalDensity.current.fontScale < 1.3f)
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) { Outline(two[0], x, Modifier.weight(1f)); Primary(two[1], x, Modifier.weight(1f)) }
            else two.forEach { if (it.yes("primary")) Primary(it, x, Modifier.fillMaxWidth()) else Outline(it, x, Modifier.fillMaxWidth()) }
        }
        "tiles" -> Column(Modifier.fillMaxWidth()) {
            // A phone starts with a few rows, so that what is known of a character stays near it.
            val all = v.parts("items")
            val expanded = all.indexOfFirst { it.yes("on") } >= 32
            var whole by rememberSaveable(v.str("key"), x.language.dictCode) { mutableStateOf(expanded) }
            LaunchedEffect(expanded) { if (expanded) whole = true }
            val shown = if (wide || whole || all.size <= 40) all else all.take(32)
            Grid(shown, if (wide) 12 else 8, 5.dp) { t ->
            val tone = p.tone(t.str("tone"))
            Press(t, x, Modifier.fillMaxWidth(), t.str("say").ifEmpty { t.str("mark") }) {
                Box(Modifier.fillMaxWidth().aspectRatio(1f).background(if (p.isEInk) p.base else mix(tone, p.surface, .16f), RoundedCornerShape(6.dp))
                    .then(if (t.yes("on") || p.isEInk) Modifier.border(if (t.yes("on")) 1.6.dp else 1.dp, if (t.yes("on")) p.accent else tone, RoundedCornerShape(6.dp)) else Modifier), Alignment.Center) {
                    Say(t.str("mark"), 21f, p.text, literary = true, lines = 1)
                    if (p.isEInk && toneSlot(t.str("tone")) != NO_LEVEL) StateStrip(toneSlot(t.str("tone")))
                }
            }
            }
            if (shown.size < all.size) Box(Modifier.fillMaxWidth().padding(top = 6.dp), Alignment.CenterEnd) {
                Row(Modifier.clip(RoundedCornerShape(7.dp)).clickable(role = Role.Button) { whole = true }.heightIn(min = 40.dp).padding(horizontal = 2.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
                    Say("Show all ${all.size}", 14.5f, p.accentText, weight = FontWeight.Medium); Icon("down", p.accentText, 13)
                }
            }
        }
        "shelf" -> {
            val all = v.texts("covers")
            // The count is of all books, those whose covers stand here included.
            val total = maxOf(v.num("count")?.toInt() ?: 0, all.size)
            val shown = if (total <= 5) all else all.take(if (wide) 8 else 4)
            val more = total - shown.size
            Column(Modifier.fillMaxWidth()) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(if (shown.size > 4) 9.dp else 11.dp), Alignment.CenterVertically) {
                    shown.forEach { BookCover(it, 59.dp, x) }
                    if (more > 0) Press(v.obj("button") ?: JSONObject(), x, Modifier, "$more more books") {
                        Box(Modifier.size(59.dp, 88.dp).tile(p.surface, RoundedCornerShape(6.dp)), Alignment.Center) { Say("+$more", 16f, p.muted, weight = FontWeight.Medium, lines = 1) }
                    }
                }
            }
        }
        "covers" -> Grid(v.parts("items"), if (wide) 5 else 3, 14.dp) { c ->
            val id = c.str("cover")
            val live = x.host.books.firstOrNull { it.id == id }
            val saved = c.str("saved_title")
            val title = c.str("title").ifEmpty {
                live?.title ?: if (saved.isNotEmpty()) "$saved (not in Library)" else "Removed book"
            }
            Press(c.obj("button") ?: c, x, Modifier.fillMaxWidth(), title + ", " + c.str("value")) {
                Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    BookCover(id, 80.dp, x, if (c.yes("on")) Modifier.border(2.dp, p.accent, RoundedCornerShape(6.dp)) else Modifier)
                    Say(title, 14f, p.text, Modifier.padding(top = 5.dp), FontWeight.Medium, lines = 2, align = TextAlign.Center)
                    if (c.str("value").isNotEmpty()) Say(c.str("value"), 13.5f, p.ink(c.str("tone"), p.muted), weight = FontWeight.Medium, lines = 1, align = TextAlign.Center)
                }
            }
        }
        "shelves" -> Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp)) {
            v.parts("items").forEach { s ->
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Say(s.label(), 14.5f, p.ink(s.str("tone")), weight = FontWeight.Medium)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) { s.texts("covers").take(if (wide) 6 else 3).forEach { BookCover(it, 46.dp, x) } }
                    if (s.str("note").isNotEmpty()) Say(s.str("note"), 13f, p.ink(s.str("note_tone"), p.muted))
                }
            }
        }
        "twin" -> TwinBlock(v.parts("rows"), x)
        "dots" -> Column(Modifier.fillMaxWidth()) {
            val letters = v.parts("rows").any { !hasEastAsian(it.str("mark")) }
            val side = if (letters) 124.dp else if (v.parts("rows").all { it.str("mark").let { m -> m.codePointCount(0, m.length) } <= 3 }) 62.dp else 92.dp
            v.parts("rows").forEach { r ->
                Press(r.obj("button") ?: r, x, Modifier.chosen(r.yes("on")).fillMaxWidth(), r.str("say").ifEmpty { r.str("mark") + ", " + r.str("value") }) {
                    Row(Modifier.fillMaxWidth().heightIn(min = 42.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        Say(r.str("mark"), if (letters) 14.5f else 19f, p.text, Modifier.width(side), literary = true, lines = 1)
                        Row(Modifier.weight(1f), Arrangement.SpaceBetween) {
                            r.values("days").forEach { d -> Box(Modifier.size(12.dp).then(if (d == true) Modifier.background(p.accent, CircleShape) else if (p.isEInk) Modifier.border(1.dp, p.border, CircleShape) else Modifier.tile(p.surface, CircleShape))) }
                        }
                        Say(r.str("value"), 14f, p.muted, Modifier.widthIn(min = 72.dp), align = TextAlign.End)
                    }
                }
            }
        }
        "days" -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (v.label().isNotEmpty()) Say(v.label(), 13.5f, p.muted)
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp)) {
                v.parts("days").forEach { d ->
                    val on = d.yes("on")
                    Press(d, x, Modifier.weight(1f).widthIn(max = 62.dp), d.str("say").ifEmpty { d.label() }) {
                        Box(Modifier.fillMaxWidth().height(42.dp).then(if (on) Modifier.background(p.accent, RoundedCornerShape(8.dp)) else Modifier.tile(p.surface, RoundedCornerShape(8.dp))), Alignment.Center) { Say(d.label(), 14.5f, if (on) p.onAccent else p.muted, weight = FontWeight.Medium, lines = 1) }
                    }
                }
            }
        }
        "pair" -> Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
            v.parts("items").forEach { i -> Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Say(i.label(), 13.5f, p.muted); Say(i.str("value"), 20f, p.ink(i.str("tone")), weight = FontWeight.SemiBold)
            } }
        }
        "slider" -> SliderBlock(v, x)
        "fold" -> Press(v.obj("button") ?: JSONObject(), x, Modifier.fillMaxWidth(), v.label()) {
            Row(Modifier.fillMaxWidth().heightIn(min = 46.dp).semantics { stateDescription = if (v.yes("open")) "Expanded" else "Collapsed" }, Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Say(v.label(), 15f, p.text, weight = FontWeight.Medium); Icon(if (v.yes("open")) "up" else "down", p.muted, 15)
            }
        }
        "text" -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            if (v.str("title").isNotEmpty()) Say(v.str("title"), 15f, p.text, weight = FontWeight.Medium)
            v.texts("lines").forEach { Say(it, 14.5f, p.muted) }
        }
        "rows" -> Column(Modifier.fillMaxWidth()) {
            val rows = v.parts("rows")
            if (v.str("title").isNotEmpty()) Say(v.str("title"), 15f, p.text, Modifier.padding(bottom = 2.dp), FontWeight.Medium)
            rows.forEachIndexed { i, r ->
                if (v.yes("chain")) {
                    val color = p.border
                    Box(Modifier.drawBehind {
                        val at = 19.dp.toPx()
                        drawLine(color, Offset(at, if (i == 0) size.height / 2 else 0f), Offset(at, if (i == rows.lastIndex) size.height / 2 else size.height), 1.5.dp.toPx())
                    }) { Item(r, i == rows.lastIndex, x, chain = true) }
                } else Item(r, i == rows.lastIndex, x)
            }
        }
        "facts" -> Facts(v.parts("facts"), x, true)
        "choice" -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (v.label().isNotEmpty()) Say(v.label(), 13.5f, p.muted)
            // The unit of the chart below stands in the same line.
            val unit = v.str("note").takeIf { it.isNotEmpty() && it.length < 16 && v.obj("menu") == null && v.parts("buttons").size == 2 && LocalDensity.current.fontScale < 1.3f }
            if (unit != null) { Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) { Pills(v.parts("buttons"), x); Say(unit, 13f, p.muted, lines = 1) }; return@Column }
            val menu = v.obj("menu")?.takeIf { it.opt("menu") is JSONArray }
            if (menu != null && v.parts("buttons").size <= 2 && LocalDensity.current.fontScale < 1.3f) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(20.dp), Alignment.CenterVertically) {
                Pills(v.parts("buttons"), x); FieldBox(menu.label(), "down", Modifier.weight(1f), menu, x)
            } else {
                Pills(v.parts("buttons"), x, wrap = true)
                menu?.let { m -> FieldBox(m.label(), "down", Modifier.fillMaxWidth(), m, x) }
            }
            if (v.str("note").isNotEmpty()) Say(v.str("note"), 13.5f, p.muted)
        }
        "fields" -> {
            val all = v.parts("fields")
            BoxWithConstraints {
                // Two beside each other while their words fit.
                val each = if (all.size > 1 && (maxWidth < 330.dp || LocalDensity.current.fontScale >= 1.3f)) 1 else if (wide) 3 else 2
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    all.chunked(each).forEach { line -> Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.Bottom) { line.forEach { Field(it, x, Modifier.weight(1f)) } } }
                }
            }
        }
        "find" -> Find(v, x)
        "pick" -> Pick(v, x)
        "switch" -> SwitchBlock(v, x)
        "note", "result" -> {
            val tone = v.str("tone").ifEmpty { "accent" }
            Row(Modifier.fillMaxWidth().background(if (p.isEInk) p.base else mix(p.tone(tone), p.base, TINT), RoundedCornerShape(9.dp)).then(if (p.isEInk) Modifier.border(1.dp, p.border, RoundedCornerShape(9.dp)) else Modifier)
                .padding(horizontal = 15.dp, vertical = if (v.str("title").isEmpty()) 13.dp else 16.dp), Arrangement.spacedBy(11.dp), Alignment.CenterVertically) {
                if (v.str("icon").isNotEmpty()) Icon(v.str("icon"), p.ink(tone), 20)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(9.dp)) {
                    if (v.str("title").isNotEmpty()) Say(v.str("title"), 13.5f, p.ink(tone), weight = FontWeight.Medium)
                    if (v.str("text").isNotEmpty()) Say(v.str("text"), 14.5f, p.text, weight = if (v.str("t") == "result") FontWeight.Medium else null)
                    if (v.str("text").length > 40) Go(v.obj("button"), x)
                }
                if (v.str("text").length <= 40) Go(v.obj("button"), x)
            }
        }
        "foot" -> if (!(wide && v.yes("narrow"))) Column(Modifier.fillMaxWidth()) {
            if (!v.yes("bare")) Hairline(Modifier.padding(bottom = 8.dp))
            val choice = v.parts("choice")
            val go = v.obj("button")
            // A short text has room for its choices in the same line.
            val beside = choice.isNotEmpty() && go?.acts() != true && v.str("title").length + v.str("sub").length < 30 && LocalDensity.current.fontScale < 1.3f
            if (LocalDensity.current.fontScale >= 1.3f) {
                Say(listOf(v.str("title"), v.str("sub")).filter(String::isNotEmpty).joinToString(" · "), 14f, p.text)
                if (choice.isEmpty()) Go(go, x)
            } else Row(Modifier.fillMaxWidth().heightIn(min = 36.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                if (v.str("icon").isNotEmpty() && v.str("icon") != "calendar") Icon(v.str("icon"), p.text, 18)
                if (v.str("title").isNotEmpty()) Say(v.str("title"), 14.5f, p.text, if (v.str("sub").isEmpty()) Modifier.weight(1f) else Modifier, FontWeight.Medium)
                if (v.str("sub").isNotEmpty() || v.str("title").isEmpty()) Say(v.str("sub"), 14f, p.muted, Modifier.weight(1f))
                if (beside) Pills(choice, x) else if (choice.isEmpty()) Go(go, x)
            }
            if (choice.isNotEmpty() && !beside) Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) { Pills(choice, x); Go(go, x) }
        }
        "ends" -> Column {
            if (wide && !v.yes("even")) Hairline(Modifier.padding(top = 4.dp, bottom = 14.dp))
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
                val cancel = v.obj("cancel")
                if (cancel?.acts() == true) Outline(cancel, x, if (v.yes("even")) Modifier.weight(1f) else Modifier.widthIn(min = 100.dp).width(IntrinsicSize.Max))
                Primary(v.obj("go"), x, Modifier.weight(1f))
            }
        }
        "buttons" -> {
            val all = v.parts("buttons")
            if (all.size == 2 && all.sumOf { it.label().length } < 34) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) { all.forEach { if (it.yes("primary")) Primary(it, x, Modifier.weight(1f)) else Outline(it, x, Modifier.weight(1f)) } }
            else Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) { all.forEach { if (it.yes("primary")) Primary(it, x, Modifier.fillMaxWidth()) else Outline(it, x, Modifier.fillMaxWidth()) } }
        }
        "row" -> v.obj("row")?.let { LegacyRow(it, x) }
    }
}

/** A row of the plain layout, as it was before pages had their own. */
@Composable
internal fun LegacyRow(row: JSONObject, x: ProgressPanel) {
    val books = x.host.books
    VocabularyHistoryRow(row, RowHost({ id -> books.firstOrNull { it.id == id }?.cover }, x.typed, x.picture, x::activate))
}

/** Two parts beside each other, or the second below when they do not fit. */
@Composable
private fun Beside(a: @Composable () -> Unit, b: @Composable () -> Unit) =
    Flow(12.dp, 8.dp) { Box(Modifier.weight(1f, fill = true).align(Alignment.CenterVertically)) { a() }; Box(Modifier.align(Alignment.CenterVertically)) { b() } }

@Composable
private fun Top(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val titled = v.str("title").isNotEmpty()
    val choice = v.parts("choice")
    val hanzi = v.yes("hanzi")
    val roomy = LocalDensity.current.fontScale < 1.3f
    val note = v.str("note")
    val right = v.str("right")
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        if (titled) {
            val title: @Composable () -> Unit = { Say(v.str("title"), 17.5f, p.text, Modifier.semantics { heading() }, FontWeight.SemiBold) }
            if (choice.isEmpty()) title() else Beside(title) { Pills(choice, x) }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            when {
                v.str("cover").isNotEmpty() -> BookCover(v.str("cover"), 44.dp, x)
                v.str("emblem").isNotEmpty() -> Emblem(v.str("emblem"), 76.dp, v)
                v.str("icon").isNotEmpty() -> Box(Modifier.size(49.dp).tile(mix(p.accent, p.base, TINT), RoundedCornerShape(10.dp)), Alignment.Center) { Icon(v.str("icon"), p.ink(v.str("tone"), p.accentText), 24) }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (titled) 4.dp else 8.dp)) {
                val badge = v.obj("badge")?.takeIf { it.acts() }
                val tap = v.obj("tap")?.takeIf { it.acts() }
                val value: @Composable () -> Unit = {
                    val inner: @Composable () -> Unit = { Turns(v, x) { Say(v.str("value"), if (hanzi) 36f else if (titled) 31f else 27f, p.text, weight = if (hanzi) null else FontWeight.SemiBold, literary = hanzi) } }
                    if (tap != null) Press(tap, x, Modifier, tap.label()) { Box(Modifier.padding(horizontal = 4.dp, vertical = 2.dp)) { inner() } } else inner()
                }
                @Composable
                fun aside(modifier: Modifier) {
                    if (note.isNotEmpty() && right.isNotEmpty()) Column(modifier, Arrangement.spacedBy(4.dp), if (roomy) Alignment.End else Alignment.Start) {
                        Say(right, 14.5f, p.ink(v.str("tone")), weight = FontWeight.Medium, align = TextAlign.End); Say(note, 13f, p.muted, align = TextAlign.End)
                    } else if (right.isNotEmpty()) Say(right, 14.5f, p.ink(v.str("tone")), modifier, FontWeight.Medium, align = TextAlign.End)
                }
                val head: @Composable () -> Unit = {
                    if (roomy) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        if (note.isNotEmpty() && right.isEmpty()) { value(); Say(note, 15f, p.muted, Modifier.weight(1f)) } else Box(Modifier.weight(1f)) { value() }
                        if (choice.isNotEmpty() && !titled) Pills(choice, x)
                        aside(Modifier)
                        if (v.obj("button")?.acts() == true) Go(v.obj("button"), x, arrow = false)
                        if (badge != null) Press(badge, x, Modifier, badge.label()) { Box(Modifier.size(44.dp), Alignment.CenterEnd) { Icon(badge.str("icon"), p.accentText, 22, true) } }
                    } else Column {
                        value()
                        if (note.isNotEmpty() && right.isEmpty()) Say(note, 15f, p.muted)
                        if (choice.isNotEmpty() && !titled) Pills(choice, x, wrap = true)
                        aside(Modifier); Go(v.obj("button"), x, arrow = false)
                        if (badge != null) Go(badge, x, arrow = false)
                    }
                }
                head()
                if (v.str("sub").isNotEmpty()) Say(v.str("sub"), 14f, p.muted)
            }
        }
    }
}

@Composable
private fun Grid(items: List<JSONObject>, each: Int, gap: Dp, one: @Composable (JSONObject) -> Unit) = Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(gap)) {
    items.chunked(each).forEach { line -> Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(gap)) { repeat(each) { i -> Box(Modifier.weight(1f)) { line.getOrNull(i)?.let { one(it) } } } } }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SliderBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val key = v.str("key")
    val min = (v.num("min") ?: 0.0).toFloat(); val max = (v.num("max") ?: 1.0).toFloat().coerceAtLeast(min + 1)
    val serverAt = (v.num("at") ?: 0.0).toFloat().coerceIn(min, max)
    var at by remember(key) { mutableFloatStateOf(serverAt) }
    var held by remember(key) { mutableStateOf(false) }
    LaunchedEffect(serverAt, min, max, held) { if (!held) at = serverAt }
    val send = {
        val last = v.opt("last")
        x.adjust(key, if (at.roundToInt() >= max.roundToInt() && last != null && last != JSONObject.NULL) last.toString() else at.roundToInt().toString())
    }
    LaunchedEffect(at, held) { if (held) { delay(160); send() } }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) { Say(v.label(), 14.5f, p.text, Modifier.weight(1f), FontWeight.Medium); Say(v.str("value"), 14.5f, p.accentText, weight = FontWeight.Medium) }
        val state = remember(min, max) { SliderState(at, trackRange = min..max) }
        LaunchedEffect(at, state) { if (state.value != at) state.value = at }
        if (BuildConfig.EREADER_BUILD) YeduSlider(state, { at = it; held = true }, Modifier.semantics { contentDescription = v.label(); stateDescription = v.str("value") }) { held = false; send() }
        else Slider(state, onValueChange = { at = it; held = true }, onValueChangeFinished = { held = false; send() }, modifier = Modifier.fillMaxWidth().height(40.dp).semantics { contentDescription = v.label(); stateDescription = v.str("value") },
            thumb = { Box(Modifier.size(20.dp), Alignment.Center) { Box(Modifier.size(15.dp).background(p.accent, CircleShape)) } },
            track = {
                // From edge to edge, past the half of the knob that Material leaves at each end.
                val back = if (p.isEInk) p.border else p.surface
                Canvas(Modifier.fillMaxWidth().height(5.dp)) {
                    val out = 10.dp.toPx(); val r = CornerRadius(size.height / 2)
                    drawRoundRect(back, Offset(-out, 0f), Size(size.width + 2 * out, size.height), r)
                    drawRoundRect(p.accent, Offset(-out, 0f), Size(out + (at - min) / (max - min) * size.width, size.height), r)
                }
            })
    }
}

/** A switch as small as its line; the whole line is what is pressed. */
@Composable
private fun Toggle(on: Boolean, able: Boolean) {
    val p = LocalYedu.current
    val back = if (on) p.accent else if (p.isEInk) p.base else p.border
    Box(Modifier.size(38.dp, 22.dp).background(if (able) back else back.copy(alpha = .4f), CircleShape).then(if (p.isEInk) Modifier.border(1.4.dp, p.text, CircleShape) else Modifier).padding(3.dp), if (on) Alignment.CenterEnd else Alignment.CenterStart) {
        Box(Modifier.size(16.dp).background(if (on) p.onAccent else if (p.isEInk) p.text else p.tone("lavender"), CircleShape))
    }
}

@Composable
private fun SwitchBlock(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val b = v.obj("button") ?: JSONObject()
    Column {
        Press(b, x, Modifier.fillMaxWidth(), quiet = true) {
            Row(Modifier.fillMaxWidth().heightIn(min = if (v.str("glyph").isEmpty()) 44.dp else 70.dp).padding(vertical = 5.dp).semantics(mergeDescendants = true) { role = Role.Switch; stateDescription = if (b.yes("on")) "On" else "Off" },
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                if (v.str("glyph").isNotEmpty()) Box(Modifier.size(40.dp).tile(p.surface, RoundedCornerShape(9.dp)), Alignment.Center) { Icon(v.str("glyph"), p.accentText, 21) }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    Say(v.label(), 14.5f, p.text, weight = FontWeight.Medium)
                    if (v.str("sub").isNotEmpty()) Say(v.str("sub"), 13f, p.muted)
                }
                Toggle(b.yes("on"), b.acts())
            }
        }
        if (v.yes("line")) Hairline()
    }
}

@Composable
private fun FieldBox(text: String, icon: String, modifier: Modifier, b: JSONObject, x: ProgressPanel, say: String = "") {
    val p = LocalYedu.current
    Press(b, x, modifier, say) {
        Row(Modifier.fillMaxWidth().height(44.dp).border(1.dp, p.border, RoundedCornerShape(8.dp)).padding(horizontal = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            if (b.str("icon").isNotEmpty()) Icon(b.str("icon"), p.muted, 17)
            Say(text, 14.5f, p.text, Modifier.weight(1f), lines = 1); Icon(icon, p.muted, 14)
        }
    }
}

private val DAY = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Field(f: JSONObject, x: ProgressPanel, modifier: Modifier) {
    val p = LocalYedu.current
    val key = f.str("key")
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (f.label().isNotEmpty()) Say(f.label(), 13.5f, p.muted, lines = 3)
        if (f.opt("menu") is JSONArray) { FieldBox(f.str("value"), "down", Modifier.fillMaxWidth(), f, x, f.label() + ", " + f.str("value")); return }
        val shown = x.fields[key] ?: f.str("value")
        if (f.str("kind") == "date") {
            var open by remember { mutableStateOf(false) }
            val day = runCatching { LocalDate.parse(shown) }.getOrNull()
            Row(Modifier.fillMaxWidth().height(44.dp).border(1.dp, p.border, RoundedCornerShape(8.dp)).clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button) { open = true }
                .semantics(mergeDescendants = true) { contentDescription = f.label() }.padding(horizontal = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Say(day?.format(DAY) ?: shown.ifEmpty { "Choose a date" }, 14.5f, if (shown.isEmpty()) p.muted else p.text, Modifier.weight(1f), lines = 1); Icon("calendar", p.muted, 17)
            }
            if (open) {
                val state = rememberDatePickerState(initialSelectedDateMillis = (day ?: LocalDate.now()).atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli())
                fun set(to: String) { open = false; x.fields[key] = to; x.adjust(key, to, f.obj("with")) }
                DatePickerDialog({ open = false }, modifier = Modifier.inkEdge(androidx.compose.material3.DatePickerDefaults.shape), confirmButton = { NoDim(); androidx.compose.material3.TextButton({ state.selectedDateMillis?.let { set(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString()) } }) { Text("Choose") } },
                    dismissButton = { Row { if (shown.isNotEmpty()) androidx.compose.material3.TextButton({ set("") }) { Text("Clear") }; androidx.compose.material3.TextButton({ open = false }) { Text("Cancel") } } }) { DatePicker(state) }
            }
            return
        }
        Typed(key, shown, f.label(), x, f.str("kind") == "number", f.str("unit"), "pencil", f.obj("with"))
    }
}

/** A box to type in. The page answers after a short rest, on Done and when it is left. */
@Composable
private fun Typed(key: String, shown: String, label: String, x: ProgressPanel, number: Boolean, unit: String, icon: String, with: JSONObject? = null, hint: String = "", done: (() -> Unit)? = null) {
    val p = LocalYedu.current
    val focus = LocalFocusManager.current
    var typing by remember(key) { mutableStateOf(false) }
    androidx.compose.runtime.DisposableEffect(key) { onDispose { if (x.typing == key) x.typing = null } }
    LaunchedEffect(shown, typing) { if (typing) { delay(if (number) 700 else 450); x.adjust(key, shown, with.takeIf { x.query.str(key) != shown }) } }
    val box = remember(key) { TextFieldState(shown) }
    // What is typed is in `fields` at once. The rest comes from the page: "Clear", or a corrected number.
    LaunchedEffect(box, shown) { if (box.text.toString() != shown) box.setTextAndPlaceCursorAtEnd(shown) }
    val search = icon == "search"
    Row(Modifier.fillMaxWidth().height(if (search) 46.dp else 44.dp)
        .border(if (typing) 1.6.dp else 1.dp, if (typing) p.accent else p.border, RoundedCornerShape(8.dp)).padding(horizontal = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        if (search) Icon("search", p.muted, 19)
        Box(Modifier.weight(1f)) {
            BasicTextField(box, Modifier.fillMaxWidth().semantics { contentDescription = label }.onFocusChanged {
                if (it.isFocused) { typing = true; x.typing = key }
                else if (typing) { typing = false; if (x.typing == key) x.typing = null; x.adjust(key, shown, with.takeIf { x.query.str(key) != shown }) }
            }, inputTransformation = { val text = asCharSequence().toString().replace("\n", ""); x.fields[key] = text; x.pending[key] = text },
                lineLimits = TextFieldLineLimits.SingleLine, textStyle = progressText(14.5f).copy(color = p.text), cursorBrush = SolidColor(p.accent),
                // Beside the text, not in it: Delete would only step back over a unit the cursor is behind.
                decorator = { text ->
                    Row {
                        Box((if (unit.isEmpty()) Modifier.weight(1f) else Modifier.width(IntrinsicSize.Max)).alignByBaseline()) { text() }
                        if (unit.isNotEmpty() && shown.isNotEmpty()) Say(" $unit", 14.5f, p.text, Modifier.alignByBaseline(), lines = 1)
                    }
                },
                keyboardOptions = KeyboardOptions(keyboardType = if (number) KeyboardType.Decimal else KeyboardType.Text, imeAction = if (search) ImeAction.Search else ImeAction.Done),
                onKeyboardAction = { focus.clearFocus(); done?.invoke() })
            if (shown.isEmpty() && hint.isNotEmpty()) Say(hint, 14.5f, p.muted, Modifier.clearAndSetSemantics {}, lines = 1)
        }
        if (unit.isNotEmpty() && shown.isEmpty()) Say(unit, 13.5f, p.muted, lines = 1)
        if (!search) Icon(icon, p.muted, 15)
        else if (shown.isNotEmpty()) {
            val clear = { x.fields[key] = ""; x.adjust(key, "") }
            Box(Modifier.size(36.dp).clip(CircleShape).clickable(role = Role.Button, onClick = clear)
                .clearAndSetSemantics { contentDescription = "Clear"; role = Role.Button; onClick { clear(); true } }, Alignment.Center) {
                Symbol(Glyph.Close, p.muted, 16)
            }
        }
    }
}

@Composable
private fun Find(v: JSONObject, x: ProgressPanel) {
    val key = v.str("key")
    Typed(key, x.fields[key] ?: v.str("value"), v.label(), x, false, "", "search", hint = v.label())
}

/** The choice of one book or several. */
internal fun bookChoices(x: ProgressPanel, key: String, chosen: List<String>, many: Boolean, first: JSONObject?): List<JSONObject> {
    val code = x.language.dictCode
    val shown = x.host.books.filter { (it.id in chosen || it.lastRead != null) && (it.lang.isEmpty() || it.lang == code) }
        .sortedByDescending { it.lastRead ?: 0 }
    fun patch(to: Any?) = json(key to to, "ov_at" to null)
    return listOfNotNull(first?.put("patch", patch(if (many) JSONArray() else null))) + shown.map { b ->
        val on = b.id in chosen
        json("label" to b.title, "on" to on, "stay" to many, "patch" to patch(if (many) JSONArray(if (on) chosen - b.id else chosen + b.id) else b.id))
    }
}

@Composable
private fun Pick(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val b = if (v.opt("menu") is JSONArray) v else v.copy {
        val chosen = v.texts("books")
        put("menu", JSONArray(bookChoices(x, v.str("key"), chosen, v.yes("many"), json("label" to "All books", "on" to chosen.isEmpty()))))
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (v.label().isNotEmpty()) Say(v.label(), 13.5f, p.muted)
        FieldBox(v.str("value"), "down", Modifier.fillMaxWidth(), b, x, v.label() + ", " + v.str("value"))
        // Another part of the page may open this list too.
        if (x.menu == v.str("key") && x.menu.isNotEmpty()) Box { Choices(b.parts("menu"), true, x) { x.menu = "" } }
    }
}

/** The tinted card of a goal, and the plain ones beside a page. */
@Composable
internal fun Card(tint: Boolean, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Column(modifier.fillMaxWidth().pageGroup().background(if (tint && !p.isEInk) mix(p.accent, p.base, .155f) else p.mantle, shape)
        .border(1.dp, if (tint && !p.isEInk) mix(p.accent, p.base, .38f) else p.border.copy(alpha = if (p.isEInk) 1f else .6f), shape).padding(15.dp), content = content)
}

@Composable
internal fun SideCard(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    Card(false) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
                if (v.str("icon").isNotEmpty()) Icon(v.str("icon"), p.accentText, 18)
                Say(v.str("title"), 15f, p.text, Modifier.semantics { heading() }, FontWeight.Medium)
            }
            if (v.str("value").isNotEmpty()) Say(v.str("value"), 22f, p.text, weight = FontWeight.SemiBold, literary = v.yes("hanzi"))
            if (v.str("sub").isNotEmpty()) Say(v.str("sub"), 14f, p.muted)
            v.num("bar")?.let { Track(it.toFloat(), p.accent, Modifier.fillMaxWidth()) }
            if (v.parts("facts").isNotEmpty()) Facts(v.parts("facts"), x)
            Primary(v.obj("primary"), x, Modifier.fillMaxWidth().padding(top = 2.dp))
            v.obj("secondary")?.takeIf { it.acts() }?.let { Box(Modifier.fillMaxWidth(), Alignment.Center) { Go(it, x, arrow = it.opt("menu") is JSONArray) } }
        }
    }
}

/** The side card of the calendar as a phone shows it: the day at a glance and the way into it. */
@Composable
internal fun DayCard(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    val facts = v.parts("facts")
    val met = facts.firstOrNull { it.str("tone") == "green" }
    Card(false) {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                Say(v.str("title"), 16f, p.text, Modifier.weight(1f).semantics { heading() }, FontWeight.Medium); Go(v.obj("primary"), x)
            }
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Say(v.str("value"), 27f, p.text, Modifier.weight(1f), FontWeight.SemiBold)
                if (met != null) { Icon("check", p.green, 18); Say("Goal met", 14.5f, p.green, weight = FontWeight.Medium) }
            }
            val rest = facts.filter { it !== met }.joinToString(" · ") { it.opt("value")?.toString().orEmpty() + " " + it.label().lowercase() }
            Say(listOf(if (met == null) v.str("sub") else "", rest).filter(String::isNotEmpty).joinToString("\n"), 14f, p.muted)
        }
    }
}

@Composable
internal fun GoalCard(x: ProgressPanel) {
    val p = LocalYedu.current
    val goals = x.goals
    val card = goals?.parts("rows")?.firstOrNull { it.str("id").isNotEmpty() && it.str("id") == goals.str("selected") }?.obj("card")
    Card(true) {
        if (card == null) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) { Icon("target", p.accentText, 19); Say("Reading goal", 16f, p.text, weight = FontWeight.Medium) }
            Say(if (goals == null) "Loading goals…" else "Choose minutes a week, a book to finish or words to learn. Your progress then shows here.", 14f, p.muted)
            if (goals != null) Primary(json("label" to "Set a goal", "patch" to json("tab" to "New goal")), x, Modifier.fillMaxWidth())
        } else Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                Icon("target", p.accentText, 19)
                Say(card.str("title"), 16f, p.text, Modifier.weight(1f), FontWeight.Medium, lines = 2)
                Say(card.str("percent"), 15f, p.accentText, weight = FontWeight.Medium)
            }
            Track((card.num("n") ?: 0.0).toFloat(), p.accent, Modifier.fillMaxWidth(), 8.dp)
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                Say(card.str("left").ifEmpty { card.str("value") }, 14f, p.text.soft(.85f), Modifier.weight(1f)); Go(card.obj("button"), x)
            }
        }
    }
}

@Composable
internal fun MilestoneCard(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    Card(false) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon("trophy", p.tone("yellow"), 24)
            Column(Modifier.weight(1f)) { Say(v.str("title"), 13.5f, p.muted); Say(v.str("value"), 16f, p.text, weight = FontWeight.Medium); if (v.str("sub").isNotEmpty()) Say(v.str("sub"), 13.5f, p.muted) }
            Go(v.obj("button"), x)
        }
    }
}

@Composable
internal fun Links(v: JSONObject, x: ProgressPanel) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth()) {
        if (v.str("title").isNotEmpty()) Say(v.str("title"), 17.5f, p.text, Modifier.padding(bottom = 4.dp).semantics { heading() }, FontWeight.SemiBold)
        val all = v.parts("items")
        all.forEachIndexed { i, l ->
            val b = l.obj("button") ?: l
            Press(b, x, Modifier.fillMaxWidth(), l.str("title")) {
                Column {
                    Row(Modifier.fillMaxWidth().heightIn(min = 50.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        if (l.str("icon").isNotEmpty()) Icon(l.str("icon"), if (b.yes("danger")) p.red else p.accentText, 19)
                        Say(l.str("title"), 15f, if (b.yes("danger")) p.red else p.text, Modifier.weight(1f)); Icon(if (b.opt("menu") is JSONArray) "down" else "right", p.muted, 14)
                    }
                    if (i < all.lastIndex) Hairline()
                }
            }
        }
    }
}
