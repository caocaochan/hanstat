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
import androidx.compose.ui.text.ParagraphStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossPill
import io.github.caocaochan.hanstat.readerbridge.GlossSpan
import io.github.caocaochan.hanstat.readerbridge.GlossTone

/**
 * The lines of one glossary that show while [isOpen] says their folds are open. A fold with no
 * summary line (none to tap) counts as open.
 */
internal fun visibleGlossLines(lines: List<GlossLine>, isOpen: (UInt, Boolean) -> Boolean): List<GlossLine> {
    var hasFolds = false
    for (i in lines.indices) {
        val l = lines[i]
        if (l.summary != 0u || l.folds.isNotEmpty()) {
            hasFolds = true
            break
        }
    }
    if (!hasFolds) return lines
    val summaries = HashMap<UInt, Boolean>()
    for (i in lines.indices) {
        val l = lines[i]
        if (l.summary != 0u) summaries[l.summary] = l.open
    }
    if (summaries.isEmpty()) return lines
    return lines.filter { line ->
        line.folds.all { fold -> summaries[fold]?.let { isOpen(fold, it) } ?: true }
    }
}

internal sealed interface GlossChunk {
    data class Summary(val line: GlossLine) : GlossChunk
    data class Batch(val depth: Int, val lines: List<GlossLine>) : GlossChunk
}

/**
 * Batches consecutive non-summary glossary lines of the same list depth (capped by both line count
 * and character count so mega-entries like 汉语大词典 never shape 1,500+ offscreen chars on frame 1).
 */
internal fun chunkGlossLines(lines: List<GlossLine>, maxBatch: Int = 6, maxChars: Int = 260): List<GlossChunk> {
    if (lines.isEmpty()) return emptyList()
    val out = ArrayList<GlossChunk>((lines.size + 3) / 4)
    var i = 0
    while (i < lines.size) {
        val line = lines[i]
        if (line.summary != 0u) {
            out.add(GlossChunk.Summary(line))
            i++
            continue
        }
        val depth = line.depth.toInt()
        val start = i
        var chars = glossLineCharCount(line)
        i++
        while (i < lines.size && i - start < maxBatch && lines[i].summary == 0u && lines[i].depth.toInt() == depth) {
            val nextChars = glossLineCharCount(lines[i])
            if (chars + nextChars > maxChars) break
            chars += nextChars
            i++
        }
        out.add(GlossChunk.Batch(depth, lines.subList(start, i)))
    }
    return out
}

private fun glossLineCharCount(line: GlossLine): Int {
    var total = line.marker.length + 2
    val spans = line.spans
    for (k in spans.indices) total += spans[k].text.length
    return total
}

private data class GlossBatchCacheKey(
    val lines: List<GlossLine>,
    val depth: Int,
    val palette: YeduPalette,
)

private val glossBatchCache = android.util.LruCache<GlossBatchCacheKey, BuiltGlossText>(128)
private val defaultChunksCache = android.util.LruCache<List<GlossLine>, List<GlossChunk>>(128)

internal fun cachedDefaultGlossChunks(lines: List<GlossLine>): List<GlossChunk> {
    defaultChunksCache.get(lines)?.let { return it }
    val shown = visibleGlossLines(lines) { _, open -> open }
    return chunkGlossLines(shown).also { defaultChunksCache.put(lines, it) }
}

/** Renders a batched group of same-depth glossary lines in a single PillText composable. */
@Composable
internal fun GlossBatchBlock(
    depth: Int,
    lines: List<GlossLine>,
    onLinkTap: ((String) -> Unit)? = null,
) {
    val palette = LocalYedu.current
    val indent = (if (depth > 1) (depth - 1) * 16 else 0).dp
    val built = remember(lines, depth, palette) {
        val key = GlossBatchCacheKey(lines, depth, palette)
        glossBatchCache.get(key) ?: glossBatchText(lines, depth, palette).also { glossBatchCache.put(key, it) }
    }
    PillText(
        text = built.text,
        pills = built.pills,
        links = built.links,
        onLinkTap = onLinkTap,
        modifier = Modifier.fillMaxWidth().padding(start = indent),
    )
}

private fun glossBatchText(lines: List<GlossLine>, depth: Int, p: YeduPalette): BuiltGlossText {
    val pills = mutableListOf<Pill>()
    val links = mutableListOf<GlossLinkRange>()
    val paraStyle = ParagraphStyle(
        textIndent = TextIndent(
            firstLine = 0.sp,
            restLine = if (depth > 0) 18.sp else 0.sp,
        ),
    )
    val text = buildAnnotatedString {
        pushStyle(paraStyle)
        lines.forEachIndexed { idx, line ->
            if (idx > 0) append('\n')
            if (depth > 0) {
                if (line.marker.isNotEmpty()) {
                    val markerColor = if (line.marker == "•") p.muted else p.accentText
                    withStyle(SpanStyle(color = markerColor)) {
                        append(line.marker)
                        append("  ")
                    }
                } else {
                    append("    ")
                }
            }
            appendGlossLineSpans(line, open = false, p = p, pills = pills, links = links)
        }
        pop()
    }
    return BuiltGlossText(text, pills, links)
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
        PillText(built.text, built.pills, built.links, onLinkTap, onToggle = onToggle)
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
        appendGlossLineSpans(line, open, p, pills, links)
    }
    return BuiltGlossText(text, pills, links)
}

private fun AnnotatedString.Builder.appendGlossLineSpans(
    line: GlossLine,
    open: Boolean,
    p: YeduPalette,
    pills: MutableList<Pill>,
    links: MutableList<GlossLinkRange>,
) {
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

private class TextLayoutHolder {
    var result: TextLayoutResult? = null
}

/** Compose returns a caret position. The right half of a glyph resolves to the caret after it. */
private fun TextLayoutResult.glyphAt(pos: Offset): Int? {
    val text = layoutInput.text.text
    val caret = getOffsetForPosition(pos)
    if (caret in text.indices && getBoundingBox(caret).contains(pos)) {
        return if (text[caret].isLowSurrogate() && caret > 0) caret - 1 else caret
    }
    if (caret == 0) return null
    val prev = caret - Character.charCount(text.codePointBefore(caret))
    return prev.takeIf { getBoundingBox(it).contains(pos) }
}

private fun isGlossHan(cp: Int): Boolean =
    cp in 0x4E00..0x9FFF || cp in 0x3400..0x4DBF || cp in 0xF900..0xFAFF ||
        cp in 0x20000..0x2A6DF || cp in 0x2A700..0x2EBEF || cp in 0x30000..0x323AF || cp == 0x3007

private fun isGlossHangul(cp: Int): Boolean =
    cp in 0xAC00..0xD7A3 || cp in 0x1100..0x11FF || cp in 0x3130..0x318F

private fun isJapaneseKanaOrIter(cp: Int): Boolean =
    cp in 0x3040..0x30FF || cp == 0x3005 || cp == 0x30FC

/** Pass a prefix to the same longest-match lookup used for taps in the book. */
internal fun glossLookupQuery(text: String, offset: Int, links: List<GlossLinkRange> = emptyList()): String? {
    if (offset !in text.indices) return null
    links.firstOrNull { offset in it.start until it.end }?.let { return it.query }
    val cp = text.codePointAt(offset)
    val hangul = isGlossHangul(cp)
    val kana = isJapaneseKanaOrIter(cp)
    if (!hangul && !kana && !isGlossHan(cp)) return null
    var start = offset
    if (hangul) {
        while (start > 0 && isGlossHangul(text.codePointBefore(start))) {
            start -= Character.charCount(text.codePointBefore(start))
        }
    }
    var end = start
    while (end < text.length && end - start < 16) {
        val next = text.codePointAt(end)
        if (!isGlossHan(next) && !isGlossHangul(next) && !isJapaneseKanaOrIter(next)) break
        end += Character.charCount(next)
    }
    return text.substring(start, end)
}

@Composable
internal fun LookupText(
    text: AnnotatedString,
    onLookup: ((String) -> Unit)?,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = Color.Unspecified,
) {
    PillText(text, emptyList(), emptyList(), onLookup, modifier, style = style, color = color)
}

/** Styled glossary text. Explicit dictionary links take precedence over word lookup. */
@Composable
private fun PillText(
    text: AnnotatedString,
    pills: List<Pill>,
    links: List<GlossLinkRange>,
    onLinkTap: ((String) -> Unit)?,
    modifier: Modifier = Modifier,
    onToggle: (() -> Unit)? = null,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = Color.Unspecified,
) {
    val borderColor = LocalYedu.current.border
    val layoutHolder = remember { TextLayoutHolder() }
    var finalModifier: Modifier = if (pills.isEmpty()) modifier else modifier.drawBehind {
        val l = layoutHolder.result ?: return@drawBehind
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
    // Keep summary labels tappable to expand examples, including summaries containing links.
    if (onLinkTap != null && (onToggle == null || links.isNotEmpty())) {
        finalModifier = finalModifier.pointerInput(text, links, onLinkTap, onToggle) {
            detectTapGestures { pos ->
                val idx = layoutHolder.result?.glyphAt(pos)
                if (onToggle != null) {
                    val link = idx?.let { i -> links.firstOrNull { i in it.start until it.end } }
                    if (link != null) onLinkTap(link.query) else onToggle()
                } else if (idx != null) {
                    glossLookupQuery(text.text, idx, links)?.let(onLinkTap)
                }
            }
        }
    }
    Text(
        text,
        finalModifier,
        style = style,
        color = color,
        onTextLayout = { layoutHolder.result = it },
    )
}
