package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.ReviewMark
import io.github.caocaochan.hanstat.readerbridge.ReviewPart
import io.github.caocaochan.hanstat.readerbridge.reviewCompare
import io.github.caocaochan.hanstat.readerbridge.reviewEms
import io.github.caocaochan.hanstat.readerbridge.reviewWordSizeFor
import androidx.compose.ui.platform.LocalContext
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

// Draws a card's blocks in the user's theme. The computer's twin is
// src/desktop/views/review/card.rs: sizes and rules are the same in both.

/** The widest a card gets, and from where on pictures go beside the text. */
private const val Widest = 760f
private const val Beside = 496f

/** How long a question stands before its answer is made ready, in milliseconds. */
private const val AnswerAhead = 250L

/** What the user opened, uncovered and typed on one card. */
internal class CardState(answered: Boolean = false) {
    var answered by mutableStateOf(answered)
    var uncovered by mutableStateOf(false)
    var typed by mutableStateOf("")
    val pages = mutableStateMapOf<String, Int>()
    val folds = mutableStateMapOf<String, Boolean>()
    val seen = mutableStateMapOf<String, Boolean>()
    /** The word in the popup: a line, and the places in it. */
    var marked by mutableStateOf<Pair<String, List<IntRange>>?>(null)
}

internal class CardActions(
    val play: (Int) -> Unit = {},
    val link: (String) -> Unit = {},
    val enlarge: (ShownPicture) -> Unit = {},
    /** Enter in the field of a card to type on. */
    val entered: () -> Unit = {},
    /** A word was tapped, `at` this place in a line, and where the line stands on the screen. */
    val look: ((text: String, at: Int, place: Rect) -> Unit)? = null,
    /** A tap on text with nothing to look up. */
    val beside: () -> Unit = {},
)

/** Resolved font, weight, and size for one card part. */
private data class PartStyle(
    val family: FontFamily?,
    val boldFamily: FontFamily?,
    val weight: FontWeight,
    val sizeSp: Float,
    val customFont: Boolean,
    val readerOpts: Boolean,
    val fromDeck: Boolean,
)

/** What every part of one card needs. */
private class Hand(
    /** The side that is drawn. The answer is made ready while the question is still on screen. */
    val answered: Boolean,
    val card: ShownCard, val state: CardState, val act: CardActions, val popup: PopupSettings, val font: ReaderFont,
    val typo: ResolvedCardTypographyData,
    val highlightPart: CardPart?,
    val highlightDeckScope: Boolean,
    val onSelectPart: ((CardPart) -> Unit)?,
    val p: YeduPalette, val density: Density, val measurer: TextMeasurer,
) {
    /** The user's text size: `dp` of the computer's sizes. */
    val scale = density.fontScale
    fun sz(v: Float): Dp = (v * scale).dp
    private val language = card.language ?: BookLanguage.English
    private val script = CardScriptKey.of(card.language)
    val locale = LocaleList(language.tag)
    val reader = FontFamily(NativeReaderLayoutEngine.typefaceFor(font, false, language))
    val readerBold = FontFamily(NativeReaderLayoutEngine.typefaceFor(font, true, language))
    val quiet = p.muted
    val box = p.surface.copy(alpha = 0.45f)

    private val partStyles: Map<CardPart, PartStyle> = CardPart.entries.associateWith { part ->
        val rp = typo.part(part)
        val defaultWeight = if (part == CardPart.Reading) FontWeight.Medium else FontWeight.Normal
        val autoUsesReader = part.autoUsesReaderFont(script)
        val (fam, boldFam, customFont, readerOpts) = when (val choice = rp.font) {
            CardFontChoice.Auto -> if (autoUsesReader) {
                PartQuad(reader, readerBold, false, true)
            } else {
                PartQuad(null, null, false, false)
            }
            CardFontChoice.Reader -> PartQuad(reader, readerBold, true, true)
            CardFontChoice.Ui -> PartQuad(null, null, true, false)
            is CardFontChoice.Family -> {
                val tf = ReaderTypefaces.typefaceForFamily(choice.name, rp.weight, bold = false, fallbackSerif = font == ReaderFont.Serif)
                val tfBold = ReaderTypefaces.typefaceForFamily(choice.name, rp.weight, bold = true, fallbackSerif = font == ReaderFont.Serif)
                if (tf != null) {
                    PartQuad(FontFamily(tf), tfBold?.let(::FontFamily) ?: FontFamily(tf), true, true)
                } else if (autoUsesReader) {
                    PartQuad(reader, readerBold, false, true)
                } else {
                    PartQuad(null, null, false, false)
                }
            }
        }
        val weight = rp.weight?.let { FontWeight(it.coerceIn(100, 900)) } ?: defaultWeight
        PartStyle(fam, boldFam, weight, rp.size, customFont, readerOpts, rp.fromDeck)
    }

    fun part(p: CardPart): PartStyle = partStyles[p]!!

    /** In pixels. */
    fun across(x: ShownPicture, room: Float, tall: Float) = with(density) { sz(io.github.caocaochan.hanstat.across(x, room, tall)).toPx().roundToInt() }
}

private data class PartQuad<A, B, C, D>(val a: A, val b: B, val c: C, val d: D)

@Composable
internal fun ReviewCardView(
    card: ShownCard, state: CardState, act: CardActions, modifier: Modifier = Modifier,
    popup: PopupSettings = PopupSettings(), font: ReaderFont = ReaderFont.Serif,
    typography: ResolvedCardTypographyData? = null,
    highlightPart: CardPart? = null,
    highlightDeckScope: Boolean = false,
    onSelectPart: ((CardPart) -> Unit)? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer(64)
    val fonts = ReaderTypefaces.version
    val resolvedTypo = typography ?: remember(card.language, CardTypographyStore.version) {
        CardTypographyStore.prefs(context).resolve(CardScriptKey.of(card.language), emptyList())
    }
    val hands = remember(card, state, act, popup, font, resolvedTypo, highlightPart, highlightDeckScope, onSelectPart, p, density, measurer, fonts) {
        List(2) { Hand(it == 1, card, state, act, popup, font, resolvedTypo, highlightPart, highlightDeckScope, onSelectPart, p, density, measurer) }
    }
    var ahead by remember(state) { mutableStateOf(false) }
    LaunchedEffect(state) {
        delay(AnswerAhead)
        ahead = true
    }
    BoxWithConstraints(modifier.widthIn(max = hands[0].sz(Widest)).fillMaxWidth()) {
        val wide = maxWidth.value / hands[0].scale
        SideEffect {
            val room = wide - 2 * edge(wide)
            val h = hands[1]
            CardArt.width = { x, beside -> h.across(x, if (beside && room >= Beside) sideOf(room) else room, tallest(listOf(x), beside)) }
        }
        if (!state.answered) Side(hands[0], wide)
        // Measured, but neither drawn nor known to a screen reader before it is asked for.
        if (state.answered || ahead) Box(
            Modifier.layout { what, limits ->
                val made = what.measure(limits)
                if (state.answered) layout(made.width, made.height) { made.place(0, 0) } else layout(0, 0) {}
            },
        ) { Side(hands[1], wide) }
    }
}

private fun edge(wide: Float) = if (wide < 560f) 18f else 32f
/** Of pictures beside the text. */
private fun sideOf(room: Float) = minOf(room * 0.36f, 250f)

@Composable
private fun Side(h: Hand, wide: Float) {
    val edge = edge(wide)
    val shape = RoundedCornerShape(h.sz(16f))
    val frame = if (!h.answered) Modifier.padding(horizontal = h.sz(edge))
    else Modifier.clip(shape).background(h.p.base).border(1.dp, h.p.border, shape).padding(horizontal = h.sz(edge), vertical = h.sz(if (wide < 560f) 18f else 24f))
    Box(frame.fillMaxWidth()) {
        Blocks(h, if (h.answered) h.card.answer else h.card.question, wide - 2 * edge, if (h.answered) "a" else "q")
    }
}

@Composable
private fun Blocks(h: Hand, blocks: List<CardBlock>, room: Float, key: String) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(h.sz(14f))) {
        blocks.forEachIndexed { i, b -> Block(h, b, room, "$key.$i") }
    }
}

@Composable
private fun PartZone(h: Hand, part: CardPart, content: @Composable () -> Unit) {
    val activePart = h.highlightPart
    if (activePart == null && h.onSelectPart == null) {
        content()
        return
    }
    val active = activePart == part
    val accent = if (h.p.isEInk) h.p.text else if (h.highlightDeckScope) h.p.teal else h.p.accent
    val bg = when {
        !active -> Color.Transparent
        h.p.isEInk -> h.p.base
        else -> accent.copy(alpha = if (h.p.dark) 0.14f else 0.10f)
    }
    val shape = RoundedCornerShape(10.dp)
    val ps = h.part(part)
    val effSp = (ps.sizeSp * h.typo.scale).roundToInt()
    val badgeText = if (ps.fromDeck) "${part.shortLabel} · ${effSp}sp · Deck" else "${part.shortLabel} · ${effSp}sp"
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(bg)
            .then(if (active) Modifier.border(if (h.p.isEInk) 1.5.dp else 1.dp, accent.copy(alpha = if (h.p.isEInk) 1f else 0.7f), shape) else Modifier)
            .clickable(enabled = h.onSelectPart != null) { h.onSelectPart?.invoke(part) }
            .padding(4.dp),
    ) {
        if (active) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
                Text(
                    badgeText,
                    Modifier
                        .clip(CircleShape)
                        .background(accent)
                        .padding(horizontal = 7.dp, vertical = 1.dp),
                    color = if (h.p.isEInk) h.p.base else if (h.p.dark) h.p.crust else h.p.onAccent,
                    fontSize = 10.sp,
                    lineHeight = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
        content()
    }
}

@Composable
private fun Block(h: Hand, b: CardBlock, room: Float, key: String): Unit = when (b) {
    is CardBlock.Word -> Word(h, b, room)
    is CardBlock.Words -> {
        val part = when (b.style) {
            CardStyle.Sentence -> CardPart.Sentence
            CardStyle.Lead, CardStyle.Body -> CardPart.Meaning
            CardStyle.Quiet -> CardPart.Notes
        }
        PartZone(h, part) { Lines(h, b.lines, look(h, b.style), room) }
    }
    is CardBlock.Pictures -> Pictures(h, b.pictures, room, false)
    is CardBlock.Split -> if (room < Beside) Column(verticalArrangement = Arrangement.spacedBy(h.sz(14f))) {
        Pictures(h, b.pictures, room, true)
        Blocks(h, b.blocks, room, key)
    } else {
        val side = sideOf(room)
        Row(horizontalArrangement = Arrangement.spacedBy(h.sz(24f))) {
            Box(Modifier.weight(1f)) { Blocks(h, b.blocks, room - side - 24f, key) }
            Box(Modifier.width(h.sz(side))) { Pictures(h, b.pictures, side, true) }
        }
    }
    is CardBlock.Pages -> Pages(h, b.pages, room, key)
    is CardBlock.Folds -> Folds(h, b.folds, room, key)
    is CardBlock.Gloss -> PartZone(h, CardPart.Dictionary) { Gloss(h, b, key) }
    is CardBlock.Table -> Table(h, b.rows, room)
    CardBlock.Type -> Typed(h)
    CardBlock.Rule -> Spacer(Modifier.padding(vertical = h.sz(4f)).fillMaxWidth().height(1.dp).background(h.p.border))
}

// ---------------------------------------------------------------- text

/** How lines are written: [size] and [line] height in parts of it. */
private data class Look(
    val size: Float, val line: Float, val color: Color, val weight: FontWeight = FontWeight.Normal,
    val family: FontFamily? = null, val boldFamily: FontFamily? = null,
    val customFont: Boolean = false,
    /** In the reader's font for the card's language. */
    val reader: Boolean = false, val fill: Boolean = true,
)

private fun look(h: Hand, style: CardStyle): Look {
    val up = if (!h.answered && h.typo.largerQuestion) 1.2f else 1f
    val (part, mult, line, color) = when (style) {
        CardStyle.Lead -> Quad(CardPart.Meaning, up, 1.42f, h.p.text)
        CardStyle.Body -> Quad(CardPart.Meaning, 0.85f, 1.5f, h.p.text)
        CardStyle.Sentence -> Quad(CardPart.Sentence, up, 1.6f, h.p.text)
        CardStyle.Quiet -> Quad(CardPart.Notes, 1f, 1.5f, androidx.compose.ui.graphics.lerp(h.p.text, h.p.muted, 0.6f))
    }
    val ps = h.part(part)
    return Look(
        size = (ps.sizeSp * mult * h.typo.scale).coerceIn(9f, 180f),
        line = line,
        color = color,
        weight = ps.weight,
        family = ps.family,
        boldFamily = ps.boldFamily,
        customFont = ps.customFont,
        reader = ps.readerOpts,
    )
}

private fun wide(c: Char) = c >= '\u1100'

@Composable
private fun Lines(h: Hand, lines: List<CardLine>, look: Look, room: Float) {
    val spans = remember(lines) { lines.flatMap { it.spans } }
    // Lines with ruby and without stay evenly apart.
    val ruby = spans.any { it.ruby != null }
    // English on a card of another language is not for the reader's font unless explicitly chosen.
    val latin = h.card.language?.isLatin ?: true
    val keepReader = look.customFont || !look.reader || latin || spans.sumOf { s -> s.text.count(::wide) } * 5 >= spans.sumOf { it.text.length }
    val effFamily = if (keepReader) look.family else null
    val effBoldFamily = if (keepReader) look.boldFamily else null
    val reader = look.reader && keepReader
    Column(Modifier.fillMaxWidth()) {
        for (l in lines) {
            if (l.spans.isEmpty()) {
                Spacer(Modifier.height(h.sz(look.size * 0.6f)))
                continue
            }
            val even = ruby && l.spans.any { s -> s.ruby != null || s.text.any(::wide) }
            val own = look.copy(line = if (even) 1.95f else look.line, reader = reader, family = effFamily, boldFamily = effBoldFamily)
            if (l.depth == 0 && l.marker.isEmpty()) {
                TextLine(h, l, own, room)
                continue
            }
            val inside = (l.depth - 1).coerceAtLeast(0) * look.size * 1.4f
            Row(Modifier.fillMaxWidth().padding(start = h.sz(inside))) {
                Text(
                    l.marker, Modifier.width(h.sz(look.size * 1.5f)).alignByBaseline(),
                    color = if (l.marker.firstOrNull()?.isDigit() == true) h.p.accentText else h.p.muted,
                    fontSize = look.size.sp, lineHeight = (look.size * own.line).sp,
                )
                Box(Modifier.weight(1f).alignByBaseline()) { TextLine(h, l, own, room - inside - look.size * 1.5f) }
            }
        }
    }
}

private class RubyAt(val start: Int, val end: Int, val text: String)
private class Laid(
    val text: AnnotatedString, val inline: Map<String, InlineTextContent>, val ruby: List<RubyAt>, val style: TextStyle, val rubyStyle: TextStyle,
    /** What can't be looked up: parts of [text], and words. */
    private val asked: List<IntRange>, private val shut: List<String>,
) {
    /** The text as it is looked up: without the signs that hold words with a reading together. */
    val plain = text.text.replace("\u2060", "")
    private fun inPlain(at: Int) = at - text.text.substring(0, at).count { it == '\u2060' }
    private fun inText(at: Int): Int {
        var left = at
        text.text.forEachIndexed { i, c -> if (c != '\u2060' && left-- == 0) return i }
        return text.length
    }
    /** The place in [plain] of the character under a finger. */
    fun at(t: TextLayoutResult, p: Offset): Int? {
        val near = t.getOffsetForPosition(p)
        val at = listOf(near, near - 1).firstOrNull { it in 0 until text.length && t.getBoundingBox(it).inflate(t.layoutInput.density.density * 3).contains(p) } ?: return null
        val here = inPlain(at)
        val given = shut.any { w -> generateSequence(plain.indexOf(w)) { plain.indexOf(w, it + w.length) }.takeWhile { it >= 0 }.any { here in it until it + w.length } }
        return if (given || asked.any { at in it }) null else here
    }
    fun marks(of: List<IntRange>): List<IntRange> = of.map { inText(it.first)..inText(it.last) }.filter { it.last < text.length }
}

@Composable
private fun TextLine(h: Hand, line: CardLine, look: Look, room: Float, modifier: Modifier = Modifier) {
    var formulaVersion by remember(h, line, look) { mutableIntStateOf(0) }
    val hasTex = remember(line) { line.spans.any { it.tex != null } }
    if (hasTex) {
        LaunchedEffect(h, line, look) {
            fun blank(s: CardSpan) = s.sound == null && s.picture == null && s.tex == null && s.text.isBlank()
            val alone = line.spans.any { it.tex != null } && line.spans.all { it.tex != null || blank(it) }
            val size = look.size * when {
                alone -> 1.3f
                line.spans.all { it.small || blank(it) } -> 0.86f
                else -> 1f
            }
            val px = with(h.density) { size.sp.toPx() }
            var renderedAny = false
            for (s in line.spans) {
                val tex = s.tex ?: continue
                val color = when {
                    s.accent || s.link != null -> h.p.accentText
                    s.muted -> h.p.muted
                    else -> look.color
                }
                val fpx = px * if (s.display) 1.15f else 1f
                if (!CardArt.hasFormula(tex, s.display, fpx, color.toArgb(), h.p.accentText.toArgb())) {
                    CardArt.formulaAsync(tex, s.display, fpx, color.toArgb(), h.p.accentText.toArgb())
                    renderedAny = true
                }
            }
            if (renderedAny) formulaVersion++
        }
    }
    val laid = remember(h, line, look, room, formulaVersion) { lay(h, line, look, room) }
    val result = remember(laid) { arrayOfNulls<TextLayoutResult>(1) }
    var m = if (look.fill) modifier.fillMaxWidth() else modifier
    val open = h.act.look
    if (open != null) {
        val place = remember { arrayOfNulls<LayoutCoordinates>(1) }
        m = m.onPlaced { place[0] = it }.pointerInput(laid, h) {
            detectTapGestures { p ->
                val at = result[0]?.let { laid.at(it, p) }
                val on = place[0]?.takeIf { it.isAttached }
                if (at == null || on == null || laid.plain.getOrNull(at)?.isLetterOrDigit() != true) return@detectTapGestures h.act.beside()
                val t = result[0] ?: return@detectTapGestures
                val row = t.getLineForVerticalPosition(p.y)
                val corner = on.localToRoot(Offset(p.x, t.getLineTop(row)))
                h.state.marked = null
                open(laid.plain, at, Rect(corner, Size(1f, t.getLineBottom(row) - t.getLineTop(row))))
            }
        }.drawBehind {
            val marked = h.state.marked?.takeIf { it.first == laid.plain && h.answered == h.state.answered } ?: return@drawBehind
            val t = result[0] ?: return@drawBehind
            for (r in laid.marks(marked.second)) {
                if (h.p.isEInk) {
                    val (a, b) = t.getBoundingBox(r.first) to t.getBoundingBox(r.last)
                    drawLine(h.p.text, a.bottomLeft, Offset(if (b.top == a.top) b.right else size.width, a.bottom), 2.dp.toPx())
                } else drawPath(t.getPathForRange(r.first, r.last + 1), h.p.accent.copy(alpha = 0.30f))
            }
        }
    }
    if (laid.ruby.isNotEmpty()) m = m.drawWithContent {
        drawContent()
        val t = result[0] ?: return@drawWithContent
        for (r in laid.ruby) {
            val made = h.measurer.measure(r.text, laid.rubyStyle, softWrap = false, maxLines = 1)
            val row = t.getLineForOffset(r.start)
            val (a, b) = t.getBoundingBox(r.start) to t.getBoundingBox(r.end - 1)
            val x = ((a.left + b.right) / 2 - made.size.width / 2f).coerceIn(0f, (size.width - made.size.width).coerceAtLeast(0f))
            // The letters of the text end about this far above the line they stand on.
            val top = t.getLineBaseline(row) - laid.style.fontSize.toPx() * 0.9f
            drawText(made, topLeft = Offset(x, top - made.size.height))
        }
    }
    Text(laid.text, m, style = laid.style, inlineContent = laid.inline, onTextLayout = { result[0] = it })
}

private fun lay(h: Hand, line: CardLine, look: Look, room: Float): Laid {
    val d = h.density
    val inline = LinkedHashMap<String, InlineTextContent>()
    val ruby = ArrayList<RubyAt>()
    val asked = ArrayList<IntRange>()
    fun blank(s: CardSpan) = s.sound == null && s.picture == null && s.tex == null && s.text.isBlank()
    // A formula with nothing beside it is what the line is about.
    val alone = line.spans.any { it.tex != null } && line.spans.all { it.tex != null || blank(it) }
    val size = look.size * when {
        alone -> 1.3f
        line.spans.all { it.small || blank(it) } -> 0.86f
        else -> 1f
    }
    // Room above and below the line the text stands on, in parts of the computer's points.
    var up = 0f
    var down = 0f
    val px = with(d) { size.sp.toPx() }
    fun image(up1: Float, below: Float, width: Float, content: @Composable () -> Unit): InlineTextContent = with(d) {
        up = maxOf(up, up1 / px * size)
        down = maxOf(down, below / px * size)
        InlineTextContent(Placeholder(width.toSp(), up1.coerceAtLeast(1f).toSp(), PlaceholderVerticalAlign.AboveBaseline)) { content() }
    }
    val text = buildAnnotatedString {
        for ((i, s) in line.spans.withIndex()) {
            val color = when {
                s.accent || s.link != null -> h.p.accentText
                s.muted -> h.p.muted
                else -> look.color
            }
            val id = "$i"
            var plain = s.text
            if (s.tex != null) {
                val made = CardArt.readyFormula(s.tex, s.display, px * if (s.display) 1.15f else 1f, color.toArgb(), h.p.accentText.toArgb())
                if (made != null) {
                    // One that is too long for the card gets smaller.
                    val part = minOf(1f, with(d) { h.sz(room).toPx() } / made.width)
                    val (w, tall) = made.width * part to made.height * part
                    inline[id] = image(made.baseline * part, tall - made.baseline * part, w) {
                        Image(
                            made.image, s.tex,
                            Modifier.wrapContentSize(Alignment.TopStart, unbounded = true).requiredSize(with(d) { w.toDp() }, with(d) { tall.toDp() }),
                            contentScale = ContentScale.FillBounds, filterQuality = FilterQuality.High,
                        )
                    }
                    appendInlineContent(id, s.tex)
                    continue
                }
                plain = s.tex
            }
            if (s.picture?.file != null) {
                val tall = if (s.picture.height == 0) px * 1.4f else minOf(with(d) { s.picture.height.dp.toPx() }, px * 1.5f)
                val w = if (s.picture.height == 0) tall else tall * s.picture.width / s.picture.height
                inline[id] = image(tall * 0.78f, tall * 0.22f, w) {
                    val made by cardImage(s.picture.file, s.picture.svg, ceil(w).toInt(), s.picture.blurred)
                    made.image?.let {
                        Image(it, s.picture.name, Modifier.wrapContentSize(Alignment.TopStart, unbounded = true).requiredSize(with(d) { w.toDp() }, with(d) { tall.toDp() }), contentScale = ContentScale.FillBounds)
                    }
                }
                appendInlineContent(id, s.picture.name)
                continue
            }
            if (s.sound != null) {
                inline[id] = InlineTextContent(Placeholder((size * 1.9f).sp, (size * 1.2f).sp, PlaceholderVerticalAlign.TextCenter)) {
                    Box(
                        Modifier.fillMaxSize().clip(RoundedCornerShape(6.dp)).clickable { h.act.play(s.sound) }.semantics { role = Role.Button; contentDescription = "Play" },
                        contentAlignment = Alignment.Center,
                    ) { Symbol(Glyph.Sound, h.p.muted, size.roundToInt()) }
                }
                appendInlineContent(id, " ")
                continue
            }
            if (plain.isEmpty()) continue
            // Without colours the asked word is told by a line.
            val line = s.underline || s.link != null || BuildConfig.EREADER_BUILD && s.accent && h.answered
            var style = SpanStyle(
                color = if (color == look.color) Color.Unspecified else color,
                fontWeight = if (s.bold && look.boldFamily == null) FontWeight.Bold else null,
                fontStyle = if (s.italic) FontStyle.Italic else null,
                fontFamily = if (s.mono || s.tex != null) FontFamily.Monospace else if (s.bold && look.boldFamily != null) look.boldFamily else null,
                textDecoration = when {
                    line && s.strike -> TextDecoration.combine(listOf(TextDecoration.Underline, TextDecoration.LineThrough))
                    line -> TextDecoration.Underline
                    s.strike -> TextDecoration.LineThrough
                    else -> null
                },
                baselineShift = if (s.sup) BaselineShift(0.32f) else if (s.sub) BaselineShift(-0.22f) else null,
            )
            if (s.sup || s.sub) style = style.copy(fontSize = (size * 0.68f).sp)
            val from = length
            if (s.accent && !h.answered) asked += from until from + plain.length * 2
            if (s.ruby == null) {
                if (s.link == null) withStyle(style) { append(plain) }
                else withLink(LinkAnnotation.Clickable("card-link") { h.act.link(s.link) }) { withStyle(style) { append(plain) } }
                continue
            }
            // A long reading spreads the characters below it. They stay on one line.
            val base = plain.codePointCount(0, plain.length)
            val more = (s.ruby.length * 0.5f - base - 0.3f) / base
            withStyle(if (more > 0) style.copy(letterSpacing = more.em) else style) {
                var at = 0
                while (at < plain.length) {
                    if (at > 0) append('\u2060')
                    val next = plain.offsetByCodePoints(at, 1)
                    append(plain, at, next)
                    at = next
                }
            }
            ruby += RubyAt(from, length, s.ruby)
        }
    }
    // Text stands about this far from the top and bottom of its line.
    fun need(of: Float, part: Float) = (of - size * part) * 2 + size
    val height = maxOf(size * look.line, need(up, 0.86f), need(down, 0.14f))
    val style = TextStyle(
        color = look.color, fontSize = size.sp, lineHeight = height.sp, fontWeight = look.weight,
        fontFamily = look.family, localeList = h.locale,
        textAlign = if (line.center && look.fill) TextAlign.Center else TextAlign.Start,
        lineBreak = LineBreak.Paragraph.copy(strictness = LineBreak.Strictness.Strict),
        lineHeightStyle = LineHeightStyle(if (ruby.isEmpty()) LineHeightStyle.Alignment.Center else LineHeightStyle.Alignment(0.68f), LineHeightStyle.Trim.None),
    )
    val rubyFamily = h.part(CardPart.Reading).takeIf { it.customFont }?.family ?: style.fontFamily
    val over = TextStyle(color = look.color, fontSize = (size * 0.5f).sp, lineHeight = (size * 0.56f).sp, fontFamily = rubyFamily, localeList = h.locale)
    return Laid(text, inline, ruby, style, over, asked, if (h.answered) emptyList() else h.card.tested)
}

// ---------------------------------------------------------------- word

@Composable
private fun Speakers(h: Hand, sounds: List<Int>, big: Boolean) {
    if (sounds.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (n in sounds) Box(
            Modifier.size(if (big) 76.dp else 40.dp).clip(RoundedCornerShape(if (big) 18.dp else 10.dp))
                .tile(h.p.accent.copy(alpha = 0.18f), RoundedCornerShape(if (big) 18.dp else 10.dp)).clickable { h.act.play(n) }
                .semantics { role = Role.Button; contentDescription = "Play" },
            contentAlignment = Alignment.Center,
        ) { Symbol(Glyph.Sound, h.p.accentText, if (big) 36 else 20) }
    }
}

@Composable
private fun Pitch(h: Hand, pitch: CardPitch) {
    val color = h.popup.pitchColor(pitch.name, h.p)
    val name = when (pitch.name) {
        "heiban" -> "Flat"
        "atamadaka" -> "First high"
        "nakadaka" -> "Falls inside"
        else -> "Falls after"
    }
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Canvas(Modifier.size(((pitch.high.size - 1).coerceAtLeast(0) * 23f + 7.2f).dp, 23.2.dp)) {
            val dot = 3.6.dp.toPx()
            val at = pitch.high.mapIndexed { i, up -> Offset(dot + 23.dp.toPx() * i, dot + if (up) 0f else 16.dp.toPx()) }
            for ((a, b) in at.zipWithNext()) drawLine(color, a, b, dot * 0.62f, StrokeCap.Round)
            at.forEach { drawCircle(color, dot, it) }
        }
        Text("$name [${pitch.falls}]", color = h.p.muted, fontSize = 12.5.sp, lineHeight = 16.sp, maxLines = 1, softWrap = false)
    }
}

@Composable
private fun Reading(h: Hand, reading: List<CardTone>, size: Float) {
    val rp = h.part(CardPart.Reading)
    val text = remember(h, reading) {
        buildAnnotatedString {
            for (t in reading) withStyle(SpanStyle(if (t.tone > 0 && h.popup.toneColors) h.popup.toneColor(t.tone, h.p) else h.p.accentText)) { append(t.text) }
        }
    }
    Text(
        text, fontSize = size.sp, lineHeight = (size * 1.4f).sp, fontWeight = rp.weight, textAlign = TextAlign.Center,
        fontFamily = rp.family,
    )
}

@Composable
private fun Word(h: Hand, w: CardBlock.Word, room: Float) {
    val asked = !h.answered
    if (w.lines.isEmpty()) {
        // Only to be heard.
        Box(Modifier.fillMaxWidth().padding(vertical = 12.dp), contentAlignment = Alignment.Center) { Speakers(h, w.sounds, asked) }
        return
    }
    val center = asked || w.lines.any { it.center }
    val ems = remember(w) { reviewEms(w.lines.map { l -> l.spans.joinToString("") { it.text } }).coerceAtLeast(1f) }
    // The pitches and the speakers stand beside the word, or under it if it would have to break for them.
    val beside = w.pitch.take(3).sumOf { (maxOf(it.high.size * 23f, 88f) + 14f).toDouble() }.toFloat() + if (w.sounds.isEmpty()) 0f else w.sounds.size * 48f - 8f
    val left = room - (beside + 16f) / h.scale
    val under = !center && beside > 0 && left < (ems + 0.1f) * 40f
    val wp = h.part(CardPart.Word)
    val size = reviewWordSizeFor(ems, if (center || under) room else left, asked, wp.sizeSp, h.typo.scale, h.typo.largerQuestion)
    val look = Look(
        size = size,
        line = if (w.lines.any { l -> l.spans.any { it.ruby != null } }) 1.7f else 1.2f,
        color = h.p.text,
        weight = wp.weight,
        family = wp.family,
        boldFamily = wp.boldFamily,
        customFont = wp.customFont,
        reader = wp.readerOpts,
        fill = center,
    )
    val word: @Composable (Modifier) -> Unit = { m ->
        Column(m, horizontalAlignment = Alignment.CenterHorizontally) {
            if (w.reading.isNotEmpty()) {
                val readSize = (h.part(CardPart.Reading).sizeSp * h.typo.scale).coerceIn(10f, 64f)
                PartZone(h, CardPart.Reading) { Reading(h, w.reading, readSize) }
            }
            PartZone(h, CardPart.Word) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    for (l in w.lines) TextLine(h, l.copy(center = center), look, room)
                }
            }
        }
    }
    val side: @Composable () -> Unit = {
        if (w.pitch.isNotEmpty() || w.sounds.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
            for (x in w.pitch.take(3)) Pitch(h, x)
            Speakers(h, w.sounds, false)
        }
    }
    when {
        center -> Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) { word(Modifier.fillMaxWidth()); side() }
        under -> Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) { word(Modifier); side() }
        else -> Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) { word(Modifier.weight(1f, fill = false)); side() }
    }
}

// ------------------------------------------------------------ pictures

private fun tallest(pictures: List<ShownPicture>, beside: Boolean) =
    if (pictures.any { it.masks.isNotEmpty() || it.over != null }) 520f else if (beside) 300f else 340f

private fun shape(x: ShownPicture) = if (x.width == 0 || x.height == 0) 1.5f else x.width / x.height.toFloat()

/** How wide a picture is drawn. */
private fun across(x: ShownPicture, room: Float, tall: Float): Float {
    val natural = if (x.width == 0 || x.svg) room else x.width.toFloat()
    return minOf(natural, room, tall * shape(x)).coerceAtLeast(1f)
}

@Composable
private fun Pictures(h: Hand, pictures: List<ShownPicture>, room: Float, beside: Boolean) {
    val tall = tallest(pictures, beside)
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(h.sz(10f)), Alignment.CenterHorizontally) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(h.sz(10f), Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(h.sz(10f))) {
            for (x in pictures) Picture(h, x, room, tall)
        }
        if (h.answered && pictures.any { x -> x.file != null && x.masks.any { it.state == CardCover.Covered } }) TextButton({ h.state.uncovered = !h.state.uncovered }) {
            Symbol(if (h.state.uncovered) Glyph.Conceal else Glyph.Reveal, h.p.accentText, 18)
            Text(if (h.state.uncovered) "Cover again" else "Uncover all", Modifier.padding(start = 8.dp), color = h.p.accentText)
        }
    }
}

@Composable
private fun Picture(h: Hand, x: ShownPicture, room: Float, tall: Float) {
    if (x.file == null) return NoPicture(h, x)
    val shape = shape(x)
    val w = across(x, room, tall)
    val blurred = x.blurred && h.state.seen[x.name] != true
    val px = h.across(x, room, tall)
    val made by cardImage(x.file, x.svg, px, blurred)
    if (made.broken) return NoPicture(h, x)
    val over = x.over?.let { cardImage(it, true, px, false).value.image }
    val round = RoundedCornerShape(h.sz(10f))
    Box(
        Modifier.size(h.sz(w), h.sz(w / shape)).clip(round).background(if (made.image == null) h.box else Color.Transparent)
            .clickable { if (blurred) h.state.seen[x.name] = true else h.act.enlarge(x) }
            .semantics { contentDescription = if (blurred) "Show the picture" else x.name },
        contentAlignment = Alignment.Center,
    ) {
        made.image?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds, filterQuality = if (blurred) FilterQuality.High else FilterQuality.Medium) }
        over?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds) }
        if (x.masks.isNotEmpty()) Masks(h, x.masks)
        if (blurred) Box(Modifier.size(40.dp).clip(RoundedCornerShape(10.dp)).background(h.p.base.copy(alpha = 0.82f)), contentAlignment = Alignment.Center) { Symbol(Glyph.Reveal, h.p.text, 22) }
    }
}

@Composable
private fun NoPicture(h: Hand, x: ShownPicture) {
    val web = x.name.startsWith("http:") || x.name.startsWith("https:")
    val why = if (web) "Picture on the web, not loaded" else if (x.file == null) "Picture missing" else "Picture can't be read"
    Row(
        Modifier.clip(RoundedCornerShape(h.sz(10f))).tile(h.box, RoundedCornerShape(h.sz(10f))).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Symbol(Glyph.Picture, h.p.muted, 18)
        Text("$why\n${x.name}", color = h.p.muted, fontSize = 13.sp, lineHeight = 19.sp)
    }
}

@Composable
private fun Masks(h: Hand, masks: List<CardMask>) {
    val (p, uncovered) = h.p to h.state.uncovered
    Canvas(Modifier.fillMaxSize()) {
        fun at(x: Pair<Float, Float>) = Offset(x.first * size.width, x.second * size.height)
        for (m in masks) {
            if (m.points.isEmpty()) continue
            if (m.state == CardCover.Label) {
                val fs = m.size * size.height
                if (m.label.isNullOrEmpty() || fs < 1f) continue
                val made = h.measurer.measure(m.label, TextStyle(color = p.text, fontSize = fs.toSp(), lineHeight = (fs * 1.3f).toSp()))
                val from = at(m.points[0])
                rotate(m.turned, from) {
                    val pad = fs * 0.2f
                    drawRoundRect(p.base, from, Size(made.size.width + 2 * pad, made.size.height.toFloat()), CornerRadius(3.dp.toPx()))
                    drawText(made, topLeft = from + Offset(pad, 0f))
                }
                continue
            }
            val path = Path().apply {
                m.points.forEachIndexed { i, x -> at(x).let { if (i == 0) moveTo(it.x, it.y) else lineTo(it.x, it.y) } }
                close()
            }
            when {
                m.state == CardCover.Open -> drawPath(path, p.accent, style = Stroke(2.5.dp.toPx()))
                m.state == CardCover.Covered && uncovered -> {}
                m.state == CardCover.Covered -> {
                    drawPath(path, if (p.isEInk) p.base else androidx.compose.ui.graphics.lerp(p.muted, p.surface, 0.5f))
                    drawPath(path, if (p.isEInk) p.text else p.crust.copy(alpha = 0.6f), style = Stroke(if (p.isEInk) 1.5.dp.toPx() else 1.dp.toPx()))
                }
                else -> {
                    drawPath(path, p.accent)
                    val b = path.getBounds()
                    val fs = minOf(b.height * 0.7f, b.width * 0.9f, 26.sp.toPx())
                    if (fs >= 6.dp.toPx()) {
                        val made = h.measurer.measure("?", TextStyle(color = p.onAccent, fontSize = fs.toSp(), fontWeight = FontWeight.SemiBold))
                        drawText(made, topLeft = b.center - Offset(made.size.width / 2f, made.size.height / 2f))
                    }
                }
            }
        }
    }
}

// --------------------------------------------------- pages, folds, more

@Composable
private fun Pages(h: Hand, pages: List<CardPage>, room: Float, key: String) {
    val count = pages.size
    val n = (h.state.pages[key] ?: 0).coerceIn(0, (count - 1).coerceAtLeast(0))
    val page = pages.getOrNull(n) ?: return
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(h.sz(6f))) {
        Blocks(h, page.blocks, room, "$key.$n")
        if (count > 1) Row(Modifier.fillMaxWidth(), Arrangement.Center, Alignment.CenterVertically) {
            GlyphButton(Glyph.Previous, "Previous example") { h.state.pages[key] = (n + count - 1) % count }
            if (count <= 8) Row(Modifier.padding(end = 10.dp), Arrangement.spacedBy(6.dp)) {
                for (i in 0 until count) Spacer(Modifier.size(6.dp).background(if (i == n) h.p.accent else h.p.border, CircleShape))
            }
            val day = page.at?.let { remember(it) { " · " + SimpleDateFormat("d MMM yyyy", Locale.ENGLISH).format(Date(it)) } }.orEmpty()
            Text("Example ${n + 1} of $count$day", color = h.p.muted, fontSize = 13.sp)
            GlyphButton(Glyph.Next, "Next example") { h.state.pages[key] = (n + 1) % count }
        }
    }
}

@Composable
private fun Folds(h: Hand, folds: List<CardFold>, room: Float, key: String) {
    val answered = h.answered
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(h.sz(8f))) {
        if (answered && !key.endsWith(".0")) Spacer(Modifier.fillMaxWidth().height(1.dp).background(h.p.border))
        fun open(i: Int, f: CardFold) = f.blocks.isNotEmpty() && (h.state.folds["$key.$i"] ?: f.open)
        FlowRow(Modifier.fillMaxWidth(), if (answered) Arrangement.spacedBy(h.sz(8f)) else Arrangement.spacedBy(h.sz(8f), Alignment.CenterHorizontally)) {
            folds.forEachIndexed { i, f ->
                val open = open(i, f)
                var m = Modifier.clip(RoundedCornerShape(8.dp))
                if (f.blocks.isNotEmpty()) m = m.clickable { h.state.folds["$key.$i"] = !open }
                    .semantics { role = Role.Button; stateDescription = if (open) "Expanded" else "Collapsed" }
                Row(m.padding(end = 8.dp).height(maxOf(40.dp, h.sz(30f))), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                    if (f.blocks.isNotEmpty()) Symbol(if (open) Glyph.Collapse else Glyph.Expand, h.p.muted, 14)
                    Text(f.title, color = h.p.text, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                    if (f.note.isNotEmpty()) Text(f.note, color = h.p.muted, fontSize = 14.sp)
                }
            }
        }
        folds.forEachIndexed { i, f ->
            if (open(i, f)) Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(h.sz(10f))).tile(h.box, RoundedCornerShape(h.sz(10f))).padding(h.sz(10f), h.sz(8f))) {
                Blocks(h, f.blocks, room - 20f, "$key.$i")
            }
        }
    }
}

@Composable
private fun Gloss(h: Hand, b: CardBlock.Gloss, key: String) {
    val lines = h.card.glosses.getOrNull(b.at).orEmpty()
    val folds = h.state.folds
    val dp = h.part(CardPart.Dictionary)
    val baseSp = (dp.sizeSp * h.typo.scale).coerceIn(10f, 48f)
    val chunks = chunkGlossLines(visibleGlossLines(lines) { fold, open -> folds["$key/$fold"] ?: open }, all = lines)
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(3.dp)) {
        if (b.title.isNotEmpty()) Text(b.title, color = h.p.muted, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
        for (c in chunks) when (c) {
            is GlossChunk.PillRow -> GlossPillRow(c.place, c.line, c.topSpace)
            is GlossChunk.Batch -> GlossBatchBlock(c.place, c.kind, c.lines, onExternalLink = h.act.link, baseFontSizeSp = baseSp, fontFamily = dp.family, fontWeight = dp.weight)
            is GlossChunk.Summary -> {
                val open = folds["$key/${c.line.summary}"] ?: c.line.open
                GlossLineRow(c.place, c.line, open, onExternalLink = h.act.link, baseFontSizeSp = baseSp, fontFamily = dp.family, fontWeight = dp.weight) { folds["$key/${c.line.summary}"] = !open }
            }
        }
    }
}

@Composable
private fun Table(h: Hand, rows: List<List<CardCell>>, room: Float) {
    val columns = rows.maxOfOrNull { r -> r.sumOf { it.wide } } ?: return
    val shape = RoundedCornerShape(h.sz(8f))
    Column(Modifier.fillMaxWidth().clip(shape).border(1.dp, h.p.border, shape)) {
        rows.forEachIndexed { i, row ->
            if (i > 0) Spacer(Modifier.fillMaxWidth().height(1.dp).background(h.p.border))
            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
                row.forEachIndexed { j, c ->
                    val line = if (j > 0) h.p.border else Color.Transparent
                    Box(
                        Modifier.weight(c.wide.toFloat()).fillMaxHeight().background(if (c.head) h.box else Color.Transparent)
                            .drawBehind { drawLine(line, Offset.Zero, Offset(0f, size.height), 1.dp.toPx()) }
                            .padding(h.sz(10f), h.sz(6f)),
                    ) {
                        val look = look(h, CardStyle.Body).copy(weight = if (c.head) FontWeight.SemiBold else FontWeight.Normal)
                        Lines(h, c.lines, look, room * c.wide / columns - 20f)
                    }
                }
                val rest = columns - row.sumOf { it.wide }
                if (rest > 0) Spacer(Modifier.weight(rest.toFloat()))
            }
        }
    }
}

@Composable
private fun Typed(h: Hand) {
    val state = h.state
    if (!h.answered) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            OutlinedTextField(
                state.typed, { state.typed = it }, Modifier.widthIn(max = h.sz(360f)).fillMaxWidth(), singleLine = true,
                placeholder = { Text("Type the answer") }, textStyle = MaterialTheme.typography.bodyLarge.copy(localeList = h.locale),
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Done, hintLocales = h.locale),
                keyboardActions = KeyboardActions { h.act.entered() },
            )
        }
        return
    }
    val right = h.card.expects.orEmpty()
    // Nothing to compare while it is still being typed.
    val typed = if (state.answered) state.typed else ""
    val compared = remember(right, typed) { typed.takeIf { it.isNotBlank() }?.let { reviewCompare(right, it, h.card.loose) } }
    val sp = h.part(CardPart.Sentence)
    val fs = (sp.sizeSp * 1.1f * h.typo.scale).coerceIn(14f, 48f)
    val style = TextStyle(fontSize = fs.sp, lineHeight = (fs * 1.35f).sp, fontFamily = sp.family ?: h.reader, fontWeight = sp.weight, localeList = h.locale, textAlign = TextAlign.Center)
    fun row(parts: List<ReviewPart>) = buildAnnotatedString {
        for (x in parts) withStyle(
            when (x.mark) {
                ReviewMark.RIGHT -> SpanStyle(h.p.green)
                ReviewMark.WRONG -> SpanStyle(h.p.red, background = h.p.red.copy(alpha = 0.14f), textDecoration = if (BuildConfig.EREADER_BUILD) TextDecoration.LineThrough else null)
                ReviewMark.MISSING -> SpanStyle(h.p.muted, textDecoration = TextDecoration.Underline)
            },
        ) { append(x.text.replace(' ', '\u00a0')) }
    }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
        when {
            compared == null -> Text(right, color = h.p.text, style = style)
            compared.same -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Symbol(Glyph.Confirm, h.p.green, 18)
                Text(right, color = h.p.green, style = style)
            }
            else -> {
                Text(row(compared.typed), style = style)
                Symbol(Glyph.Expand, h.p.muted, 14)
                Text(row(compared.right), style = style)
            }
        }
    }
}
