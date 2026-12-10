package io.github.caocaochan.hanstat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossPill
import io.github.caocaochan.hanstat.readerbridge.GlossSpan
import io.github.caocaochan.hanstat.readerbridge.GlossTone

/**
 * The lines of one glossary that show while [isOpen] says their folds are open. A fold with no
 * summary line (none to tap) counts as open.
 */
internal fun visibleGlossLines(lines: List<GlossLine>, isOpen: (UInt, Boolean) -> Boolean): List<GlossLine> {
    val summaries = lines.filter { it.summary != 0u }.associate { it.summary to it.open }
    return lines.filter { line ->
        line.folds.all { fold -> summaries[fold]?.let { isOpen(fold, it) } ?: true }
    }
}

/** One glossary line: indent, list marker, then the styled text. Summary lines fold and unfold. */
@Composable
internal fun GlossLineRow(
    line: GlossLine,
    open: Boolean,
    onLinkTap: ((String) -> Unit)? = null,
    onToggle: () -> Unit,
) {
    val palette = LocalYedu.current
    val depth = line.depth.toInt()
    val indent = (if (depth > 1) (depth - 1) * 16 else 0).dp
    var modifier = Modifier.fillMaxWidth().padding(start = indent)
    if (line.summary != 0u) {
        modifier = modifier
            .clickable(onClick = onToggle)
            .semantics {
                role = Role.Button
                stateDescription = if (open) "Expanded" else "Collapsed"
            }
    }
    Row(modifier) {
        if (depth > 0) {
            Text(
                line.marker,
                Modifier.width(22.dp),
                style = MaterialTheme.typography.bodyMedium,
                color = if (line.marker == "•") palette.muted else palette.accentText,
            )
        }
        val built = remember(line, open, palette) { glossText(line, open, palette) }
        PillText(built.text, built.pills, built.links, onLinkTap)
    }
}

/** A pill: its text range and colour. */
private data class Pill(val start: Int, val end: Int, val color: Color)

/** A clickable cross-reference link range inside a glossary line. */
internal data class GlossLinkRange(val start: Int, val end: Int, val query: String)

private data class BuiltGlossText(
    val text: AnnotatedString,
    val pills: List<Pill>,
    val links: List<GlossLinkRange>,
)

private fun glossText(line: GlossLine, open: Boolean, p: YeduPalette): BuiltGlossText {
    val pills = mutableListOf<Pill>()
    val links = mutableListOf<GlossLinkRange>()
    val text = buildAnnotatedString {
        if (line.summary != 0u) {
            withStyle(SpanStyle(color = p.accentText)) { append(if (open) "▾ " else "▸ ") }
        }
        // Whether the text so far ends in a space (or is empty).
        var spaced = true
        var i = 0
        val spans = line.spans
        while (i < spans.size) {
            val first = spans[i]
            if (first.pill == GlossPill.NONE) {
                val start = length
                withStyle(spanStyle(first, p, line.summary != 0u)) { append(first.text) }
                val q = first.link?.trim()?.takeIf { it.isNotEmpty() }
                if (q != null && length > start) {
                    links += GlossLinkRange(start, length, q)
                }
                spaced = first.text.lastOrNull()?.isWhitespace() ?: spaced
                i++
                continue
            }
            // A run of spans in one pill, padded inside and kept apart from a pill before it.
            var j = i
            while (j < spans.size && spans[j].pill == first.pill && spans[j].pillId == first.pillId) j++
            if (!spaced) append('\u2009')
            val start = length
            append('\u2009')
            for (k in i until j) {
                val spanStart = length
                withStyle(spanStyle(spans[k], p, false)) { append(spans[k].text.trim()) }
                val q = spans[k].link?.trim()?.takeIf { it.isNotEmpty() }
                if (q != null && length > spanStart) {
                    links += GlossLinkRange(spanStart, length, q)
                }
            }
            append('\u2009')
            pills += Pill(start, length, pillBackground(first, p))
            spaced = false
            if (j < spans.size && spans[j].pill == GlossPill.NONE && spans[j].text.firstOrNull()?.isWhitespace() == false) {
                append('\u2009')
                spaced = true
            }
            i = j
        }
    }
    return BuiltGlossText(text, pills, links)
}

private fun spanStyle(s: GlossSpan, p: YeduPalette, summary: Boolean): SpanStyle {
    val hasLink = !s.link.isNullOrBlank()
    val color = when {
        BuildConfig.EREADER_BUILD -> when {
            s.muted -> p.muted
            else -> p.text
        }
        s.pill != GlossPill.NONE && s.pill != GlossPill.OWN -> pillInk(s.pill, p)
        s.pill == GlossPill.OWN -> s.color?.let { Color(it.toInt()) } ?: p.text
        hasLink -> p.accentText
        s.muted -> p.muted
        s.tone != GlossTone.PLAIN -> toneColor(s.tone, p)
        s.color != null -> Color(s.color!!.toInt())
        summary -> p.accentText
        else -> Color.Unspecified
    }
    return SpanStyle(
        color = color,
        fontWeight = if (s.bold) FontWeight.Bold else null,
        fontStyle = if (s.italic) FontStyle.Italic else null,
        fontSize = if (s.small) 0.84.em else androidx.compose.ui.unit.TextUnit.Unspecified,
        textDecoration = if (hasLink) TextDecoration.Underline else null,
    )
}

private fun toneColor(t: GlossTone, p: YeduPalette): Color = when (t) {
    GlossTone.LINK -> p.accentText
    GlossTone.RED -> p.red
    GlossTone.YELLOW -> p.yellow
    GlossTone.ORANGE -> p.peach
    GlossTone.EXAMPLE -> lerp(p.teal, p.muted, 0.42f)
    GlossTone.PLAIN -> Color.Unspecified
}

/** The desktop's pill colours (src/reader/render.rs `popup_sheet`), from the reader palette. */
private fun pillInk(pill: GlossPill, p: YeduPalette): Color = when (pill) {
    GlossPill.SIMPLIFIED -> p.accent
    GlossPill.TRADITIONAL -> p.red
    GlossPill.VARIANT -> p.peach
    GlossPill.PART_OF_SPEECH -> p.muted
    GlossPill.NUMBER -> p.peach
    GlossPill.EXAMPLE_LABEL -> p.teal
    GlossPill.META, GlossPill.OWN, GlossPill.NONE -> p.text
}

private fun pillBackground(s: GlossSpan, p: YeduPalette): Color {
    val bg = p.base
    val d = p.dark
    return when (s.pill) {
        GlossPill.OWN -> s.pillColor?.let { Color(it.toInt()) } ?: Color.Transparent
        GlossPill.SIMPLIFIED -> lerp(bg, p.accent, if (d) 0.14f else 0.10f)
        GlossPill.TRADITIONAL -> lerp(bg, p.red, if (d) 0.14f else 0.10f)
        GlossPill.VARIANT -> lerp(bg, p.peach, if (d) 0.14f else 0.10f)
        GlossPill.PART_OF_SPEECH -> lerp(bg, p.text, if (d) 0.10f else 0.08f)
        GlossPill.NUMBER -> lerp(bg, p.peach, if (d) 0.20f else 0.14f)
        GlossPill.EXAMPLE_LABEL -> lerp(bg, p.teal, if (d) 0.15f else 0.11f)
        GlossPill.META -> lerp(bg, p.text, if (d) 0.07f else 0.055f)
        GlossPill.NONE -> Color.Transparent
    }
}

/** Text with rounded pills drawn behind ranges, one box per text line a pill spans, plus clickable links. */
@Composable
private fun PillText(
    text: AnnotatedString,
    pills: List<Pill>,
    links: List<GlossLinkRange>,
    onLinkTap: ((String) -> Unit)?,
) {
    val borderColor = LocalYedu.current.border
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    var modifier: Modifier = if (pills.isEmpty()) Modifier else Modifier.drawBehind {
        val l = layout ?: return@drawBehind
        if (l.layoutInput.text != text) return@drawBehind
        val inset = 1.5.dp.toPx()
        val radius = CornerRadius(4.dp.toPx())
        val einkStroke = if (BuildConfig.EREADER_BUILD) Stroke(width = 1.dp.toPx()) else null
        for (pill in pills) {
            if (pill.end <= pill.start || pill.end > text.length) continue
            if (pill.color == Color.Transparent) continue
            val firstLine = l.getLineForOffset(pill.start)
            val lastLine = l.getLineForOffset(pill.end - 1)
            for (line in firstLine..lastLine) {
                val left = if (line == firstLine) l.getBoundingBox(pill.start).left else l.getLineLeft(line)
                val right = if (line == lastLine) l.getBoundingBox(pill.end - 1).right else l.getLineRight(line)
                val top = l.getLineTop(line) + inset
                val bottom = l.getLineBottom(line) - inset
                if (right > left) {
                    if (einkStroke != null) {
                        drawRoundRect(borderColor, Offset(left, top), Size(right - left, bottom - top), radius, style = einkStroke)
                    } else {
                        drawRoundRect(pill.color, Offset(left, top), Size(right - left, bottom - top), radius)
                    }
                }
            }
        }
    }
    if (links.isNotEmpty() && onLinkTap != null) {
        modifier = modifier.pointerInput(links, onLinkTap) {
            detectTapGestures { pos ->
                val l = layout ?: return@detectTapGestures
                val idx = l.getOffsetForPosition(pos)
                val hit = links.firstOrNull { idx in it.start until it.end }
                if (hit != null) onLinkTap(hit.query)
            }
        }
    }
    Text(
        text,
        modifier,
        style = MaterialTheme.typography.bodyMedium,
        onTextLayout = { layout = it },
    )
}
