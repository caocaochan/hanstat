package io.github.caocaochan.hanstat

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.core.net.toUri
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
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossLineKind
import io.github.caocaochan.hanstat.readerbridge.GlossPill
import io.github.caocaochan.hanstat.readerbridge.GlossSpan
import io.github.caocaochan.hanstat.readerbridge.GlossTone

/** One nested lookup tap inside the dictionary popup, carrying line context and owning dictionary metadata. */
internal data class NestedLookupRequest(
    val text: String,
    val utf16Offset: Int = 0,
    val displayQuery: String = text,
    val sourceDictId: String? = null,
    val isExplicitLink: Boolean = false,
    val isExampleLine: Boolean = false,
    val isLatinTap: Boolean = false,
)

/** Result of an in-popup lookup together with the language that matched. */
internal data class PopupLookupResult(
    val groups: List<DictionaryLookupGroup>,
    val resolvedLanguage: BookLanguage,
)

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
    data class Summary(val place: GlossPlace, val line: GlossLine) : GlossChunk
    data class PillRow(val place: GlossPlace, val line: GlossLine, val topSpace: Boolean) : GlossChunk
    data class Batch(val place: GlossPlace, val kind: GlossLineKind, val lines: List<GlossLine>) : GlossChunk
}

/** Where a line starts, and from there to its text (0 outside of lists), in ems of the plain text. */
internal data class GlossPlace(val indent: Float, val column: Float)

/** The place of each list depth of an entry; the widths come from Rust, as the desktop's. */
private fun glossPlaces(lines: List<GlossLine>): List<GlossPlace> {
    val deepest = lines.maxOfOrNull { it.depth.toInt() } ?: 0
    if (deepest == 0) return listOf(GlossPlace(0f, 0f))
    val marks = lines.mapTo(LinkedHashSet()) { it.depth to it.marker }
    val columns = io.github.caocaochan.hanstat.readerbridge.glossListColumns(marks.map { it.first }, marks.map { it.second })
    var indent = 0f
    return buildList {
        add(GlossPlace(0f, 0f))
        for (column in columns) {
            add(GlossPlace(indent, column))
            indent += column
        }
    }
}

private fun isPurePillLine(line: GlossLine): Boolean =
    line.summary == 0u &&
        line.kind == GlossLineKind.PLAIN &&
        line.marker.isEmpty() &&
        line.spans.isNotEmpty() &&
        line.spans.any { it.pill != GlossPill.NONE } &&
        line.spans.all { (it.pill != GlossPill.NONE && it.link == null) || it.text.isBlank() }

/**
 * Batches consecutive non-summary glossary lines of the same list depth and line kind (capped by
 * both line count and character count so mega-entries never shape 1,500+ offscreen chars on frame 1).
 * [all] has the lines of closed folds too, so opening one moves nothing sideways.
 */
internal fun chunkGlossLines(
    lines: List<GlossLine>,
    maxBatch: Int = 6,
    maxChars: Int = 260,
    all: List<GlossLine> = lines,
): List<GlossChunk> {
    if (lines.isEmpty()) return emptyList()
    val places = glossPlaces(all)
    fun place(line: GlossLine) = places[line.depth.toInt().coerceAtMost(places.lastIndex)]
    val out = ArrayList<GlossChunk>((lines.size + 3) / 4)
    var i = 0
    while (i < lines.size) {
        val line = lines[i]
        if (line.summary != 0u) {
            out.add(GlossChunk.Summary(place(line), line))
            i++
            continue
        }
        if (isPurePillLine(line)) {
            out.add(GlossChunk.PillRow(place(line), line, topSpace = i > 0))
            i++
            continue
        }
        val depth = line.depth.toInt()
        val kind = line.kind
        val start = i
        var chars = glossLineCharCount(line)
        i++
        while (
            i < lines.size &&
            i - start < maxBatch &&
            lines[i].summary == 0u &&
            !isPurePillLine(lines[i]) &&
            lines[i].depth.toInt() == depth &&
            lines[i].kind == kind
        ) {
            val nextChars = glossLineCharCount(lines[i])
            if (chars + nextChars > maxChars) break
            chars += nextChars
            i++
        }
        out.add(GlossChunk.Batch(place(line), kind, lines.subList(start, i)))
    }
    return out
}

private fun glossLineCharCount(line: GlossLine): Int {
    var total = line.marker.length + 2
    val spans = line.spans
    for (k in spans.indices) total += spans[k].text.length
    return total
}

/** O(1) identity key wrapper to avoid deep structural `List<GlossLine>` hashing on every cache lookup. */
private class IdentityListKey(val list: List<GlossLine>) {
    override fun hashCode(): Int = System.identityHashCode(list)
    override fun equals(other: Any?): Boolean = other is IdentityListKey && other.list === list
}

private data class GlossBatchCacheKey(
    val lines: IdentityListKey,
    val column: Float,
    val kind: GlossLineKind,
    val palette: YeduPalette,
    val style: TextStyle,
    val density: Density,
)

@Composable
private fun glossEms(ems: Float, baseFontSizeSp: Float?): Dp =
    with(LocalDensity.current) { (ems * glossBaseSp(baseFontSizeSp)).sp.toDp() }

@Composable
private fun glossBaseSp(baseFontSizeSp: Float?): Float =
    baseFontSizeSp ?: MaterialTheme.typography.bodyMedium.fontSize.value

private val glossBatchCache = android.util.LruCache<GlossBatchCacheKey, BuiltGlossText>(128)
private val defaultChunksCache = android.util.LruCache<IdentityListKey, List<GlossChunk>>(128)

internal fun cachedDefaultGlossChunks(lines: List<GlossLine>): List<GlossChunk> {
    val key = IdentityListKey(lines)
    defaultChunksCache.get(key)?.let { return it }
    val shown = visibleGlossLines(lines) { _, open -> open }
    return chunkGlossLines(shown, all = lines).also { defaultChunksCache.put(key, it) }
}

/** Renders a row of standalone tag pills (e.g. Jitendex `[exp] [adjective]`) as compact rounded chips. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun GlossPillRow(
    place: GlossPlace,
    line: GlossLine,
    topSpace: Boolean,
    sourceDictId: String? = null,
    allowLatinLookup: Boolean = true,
    onLinkTap: ((NestedLookupRequest) -> Unit)? = null,
) {
    val palette = LocalYedu.current
    val indent = glossEms(place.indent, null)
    val shape = RoundedCornerShape(5.dp)
    val selection = LocalLookupSelection.current
    FlowRow(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = indent, top = if (topSpace) 4.dp else 0.dp, bottom = 1.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp),
        verticalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        val spans = line.spans
        var i = 0
        while (i < spans.size) {
            val first = spans[i]
            if (first.pill == GlossPill.NONE) {
                i++
                continue
            }
            var j = i
            val label = buildString {
                while (j < spans.size && spans[j].pill == first.pill && spans[j].pillId == first.pillId) {
                    append(spans[j].text.trim())
                    j++
                }
            }
            if (label.isNotEmpty()) {
                val bg = pillBackground(first, palette)
                val fg = when {
                    BuildConfig.EREADER_BUILD -> palette.text
                    first.pill == GlossPill.OWN -> first.color?.let { Color(it.toInt()) } ?: palette.text
                    else -> pillInk(first.pill, palette)
                }
                val isLookupablePill = onLinkTap != null && (
                    first.pill == GlossPill.OWN ||
                        first.pill == GlossPill.VARIANT ||
                        first.pill == GlossPill.SIMPLIFIED ||
                        first.pill == GlossPill.TRADITIONAL
                    )
                Box(
                    modifier = Modifier
                        .clip(shape)
                        .let { m ->
                            if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, shape)
                            else m.background(bg, shape)
                        }
                        .let { m ->
                            if (isLookupablePill) {
                                m.clickable {
                                    if (selection?.end() != true) glossTapRequest(
                                        text = label,
                                        offset = 0,
                                        sourceDictId = sourceDictId,
                                        isExampleLine = false,
                                        allowLatin = allowLatinLookup,
                                    )?.let { onLinkTap.invoke(it) }
                                }
                            } else {
                                m
                            }
                        }
                        .padding(horizontal = 6.dp, vertical = 1.5.dp),
                ) {
                    var hasMorePills = false
                    for (k in j until spans.size) {
                        if (spans[k].pill != GlossPill.NONE && spans[k].text.isNotBlank()) {
                            hasMorePills = true
                            break
                        }
                    }
                    PopupText(
                        text = label,
                        end = if (!hasMorePills) CopyLine else CopySpace,
                        style = MaterialTheme.typography.labelSmall.copy(
                            fontWeight = FontWeight.Medium,
                            lineHeight = 14.sp,
                        ),
                        color = fg,
                    )
                }
            }
            i = j
        }
    }
}

/** Renders a batched group of same-depth, same-kind glossary lines in a single PillText composable. */
@Composable
internal fun GlossBatchBlock(
    place: GlossPlace,
    kind: GlossLineKind,
    lines: List<GlossLine>,
    sourceDictId: String? = null,
    allowLatinLookup: Boolean = true,
    onLinkTap: ((NestedLookupRequest) -> Unit)? = null,
    onExternalLink: ((String) -> Unit)? = null,
    baseFontSizeSp: Float? = null,
    fontFamily: androidx.compose.ui.text.font.FontFamily? = null,
    fontWeight: FontWeight? = null,
) {
    val palette = LocalYedu.current
    val isCallout = kind == GlossLineKind.EXAMPLE || kind == GlossLineKind.NOTE
    val allMarkerless = isCallout && place.column > 0f && lines.all { it.marker.isEmpty() }
    val column = if (allMarkerless) 0f else place.column * glossBaseSp(baseFontSizeSp)
    val indent = glossEms(if (allMarkerless) place.indent + place.column else place.indent, baseFontSizeSp)
    val textStyle = if (baseFontSizeSp != null) {
        val (sz, lh) = when (kind) {
            GlossLineKind.FOOTER -> (baseFontSizeSp * 0.82f) to (baseFontSizeSp * 1.12f)
            GlossLineKind.NOTE -> (baseFontSizeSp * 0.90f) to (baseFontSizeSp * 1.32f)
            GlossLineKind.EXAMPLE -> (baseFontSizeSp * 0.95f) to (baseFontSizeSp * 1.38f)
            GlossLineKind.PLAIN -> baseFontSizeSp to (baseFontSizeSp * 1.45f)
        }
        MaterialTheme.typography.bodyMedium.copy(
            fontSize = sz.sp,
            lineHeight = lh.sp,
            fontFamily = fontFamily ?: MaterialTheme.typography.bodyMedium.fontFamily,
            fontWeight = fontWeight ?: MaterialTheme.typography.bodyMedium.fontWeight,
        )
    } else {
        when (kind) {
            GlossLineKind.FOOTER -> MaterialTheme.typography.labelSmall.copy(lineHeight = 15.sp)
            GlossLineKind.NOTE -> MaterialTheme.typography.bodySmall.copy(lineHeight = 17.5.sp)
            GlossLineKind.EXAMPLE -> MaterialTheme.typography.bodyMedium.copy(fontSize = 13.5.sp, lineHeight = 18.5.sp)
            GlossLineKind.PLAIN -> if (BuildConfig.EREADER_BUILD && LocalLookupSelection.current != null) {
                MaterialTheme.typography.bodyMedium
            } else MaterialTheme.typography.bodyMedium.copy(lineHeight = 19.5.sp)
        }
    }
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer()
    val built = remember(lines, column, kind, palette, textStyle, density) {
        val key = GlossBatchCacheKey(IdentityListKey(lines), column, kind, palette, textStyle, density)
        glossBatchCache.get(key) ?: glossBatchText(lines, column, palette) { prefix, weight ->
            with(density) {
                measurer.measure(prefix + "x", textStyle.copy(fontWeight = weight ?: textStyle.fontWeight), softWrap = false)
                    .getHorizontalPosition(prefix.length, true).toSp().value
            }
        }.also { glossBatchCache.put(key, it) }
    }
    val baseColor = if (kind == GlossLineKind.FOOTER) palette.muted else Color.Unspecified
    var modifier: Modifier = Modifier.fillMaxWidth().padding(
        start = indent,
        top = when (kind) {
            GlossLineKind.FOOTER -> 2.dp
            GlossLineKind.EXAMPLE, GlossLineKind.NOTE -> 1.5.dp
            GlossLineKind.PLAIN -> 0.dp
        },
        bottom = if (isCallout) 1.dp else 0.dp,
    )
    if (isCallout) {
        val barColor = when {
            BuildConfig.EREADER_BUILD -> palette.border
            kind == GlossLineKind.EXAMPLE -> palette.teal.copy(alpha = if (palette.dark) 0.50f else 0.42f)
            else -> palette.accent.copy(alpha = if (palette.dark) 0.42f else 0.34f)
        }
        modifier = modifier
            .drawBehind {
                val barW = 2.dp.toPx()
                drawRect(barColor, Offset.Zero, Size(barW, size.height))
            }
            .padding(start = 8.dp)
    }
    PillText(
        text = built.text,
        pills = built.pills,
        links = built.links,
        onLinkTap = onLinkTap,
        onExternalLink = onExternalLink,
        modifier = modifier,
        sourceDictId = sourceDictId,
        isExampleLine = kind == GlossLineKind.EXAMPLE,
        allowLatinLookup = allowLatinLookup,
        style = textStyle,
        color = baseColor,
    )
}

/** The text of every line starts [column] sp in, on its first line and on the wrapped ones; [width] gives the width in sp of a line's start (marker and space) in the weight it is drawn in. */
private fun glossBatchText(
    lines: List<GlossLine>,
    column: Float,
    p: YeduPalette,
    width: (String, FontWeight?) -> Float,
): BuiltGlossText {
    val prefixes = if (column == 0f) emptyList() else lines.map { line ->
        val prefix = if (line.marker.isEmpty()) "    " else line.marker + " "
        val weight = if (line.marker.isEmpty() || line.marker == "•") null else FontWeight.SemiBold
        Triple(prefix, weight, width(prefix, weight))
    }
    val pills = mutableListOf<Pill>()
    val links = mutableListOf<GlossLinkRange>()
    val paraStyle = ParagraphStyle(
        textIndent = TextIndent(
            firstLine = 0.sp,
            restLine = column.sp,
        ),
    )
    val text = buildAnnotatedString {
        pushStyle(paraStyle)
        lines.forEachIndexed { idx, line ->
            if (idx > 0) append('\n')
            if (column > 0f) {
                val (prefix, weight, wide) = prefixes[idx]
                val color = if (line.marker == "•") p.muted else p.accentText
                withStyle(SpanStyle(color = color, fontWeight = weight)) {
                    append(prefix.dropLast(1))
                    withStyle(SpanStyle(letterSpacing = (column - wide).coerceAtLeast(0f).sp)) { append(' ') }
                }
            }
            appendGlossLineSpans(line, p = p, pills = pills, links = links)
        }
        pop()
    }
    return BuiltGlossText(text, pills, links)
}

/** One glossary line: indent, list marker, then the styled text. Summary lines fold and unfold. */
@Composable
internal fun GlossLineRow(
    place: GlossPlace,
    line: GlossLine,
    open: Boolean,
    sourceDictId: String? = null,
    allowLatinLookup: Boolean = true,
    onLinkTap: ((NestedLookupRequest) -> Unit)? = null,
    onExternalLink: ((String) -> Unit)? = null,
    baseFontSizeSp: Float? = null,
    fontFamily: androidx.compose.ui.text.font.FontFamily? = null,
    fontWeight: FontWeight? = null,
    onToggle: () -> Unit,
) {
    val palette = LocalYedu.current
    val selection = LocalLookupSelection.current
    val indent = glossEms(place.indent, baseFontSizeSp)
    var modifier = Modifier.fillMaxWidth().padding(start = indent)
    if (line.summary != 0u) {
        modifier = modifier
            .clickable { if (selection?.end() != true) onToggle() }
            .semantics {
                role = Role.Button
                stateDescription = if (open) "Expanded" else "Collapsed"
            }
    }
    val rowStyle = if (baseFontSizeSp != null) {
        MaterialTheme.typography.bodyMedium.copy(
            fontSize = baseFontSizeSp.sp,
            lineHeight = (baseFontSizeSp * 1.45f).sp,
            fontFamily = fontFamily ?: MaterialTheme.typography.bodyMedium.fontFamily,
            fontWeight = fontWeight ?: MaterialTheme.typography.bodyMedium.fontWeight,
        )
    } else {
        MaterialTheme.typography.bodyMedium
    }
    Row(modifier) {
        if (place.column > 0f) {
            PopupText(
                line.marker,
                Modifier.widthIn(min = glossEms(place.column, baseFontSizeSp)),
                style = rowStyle,
                color = if (line.marker == "•") palette.muted else palette.accentText,
                end = CopySpace,
            )
        }
        if (line.summary != 0u) {
            Symbol(
                if (open) Glyph.Expand else Glyph.Next,
                palette.accentText,
                14,
                modifier = Modifier.padding(top = 3.dp, end = 4.dp),
            )
        }
        val built = remember(line, palette) { glossText(line, palette) }
        PillText(
            text = built.text,
            pills = built.pills,
            links = built.links,
            onLinkTap = onLinkTap,
            onExternalLink = onExternalLink,
            onToggle = onToggle,
            sourceDictId = sourceDictId,
            isExampleLine = line.kind == GlossLineKind.EXAMPLE,
            allowLatinLookup = allowLatinLookup,
            style = rowStyle,
        )
    }
}

/** A pill: its text range and colour. */
internal data class Pill(val start: Int, val end: Int, val color: Color)

/** A clickable cross-reference link range inside a glossary line. */
internal data class GlossLinkRange(val start: Int, val end: Int, val query: String)

private data class BuiltGlossText(
    val text: AnnotatedString,
    val pills: List<Pill>,
    val links: List<GlossLinkRange>,
)

private fun glossText(line: GlossLine, p: YeduPalette): BuiltGlossText {
    val pills = mutableListOf<Pill>()
    val links = mutableListOf<GlossLinkRange>()
    val text = buildAnnotatedString {
        appendGlossLineSpans(line, p, pills, links)
    }
    return BuiltGlossText(text, pills, links)
}

private fun AnnotatedString.Builder.appendGlossLineSpans(
    line: GlossLine,
    p: YeduPalette,
    pills: MutableList<Pill>,
    links: MutableList<GlossLinkRange>,
) {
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
        if (!spaced) append(' ')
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
            append(' ')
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

internal class TextLayoutHolder {
    var result: TextLayoutResult? = null
}

/** Compose returns a caret position. The right half of a glyph resolves to the caret after it. */
internal fun TextLayoutResult.glyphAt(pos: Offset): Int? {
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

private fun isGlossLatin(cp: Int): Boolean =
    Character.isLetter(cp) && !isGlossHan(cp) && !isGlossHangul(cp) && !isJapaneseKanaOrIter(cp)

private fun isGlossLatinJoiner(cp: Int): Boolean =
    cp == '\''.code || cp == 0x2019 || cp == 0x02BC || cp == '-'.code || cp == 0x2010

private fun isInternalLatinJoiner(text: String, offset: Int, cp: Int): Boolean {
    if (!isGlossLatinJoiner(cp)) return false
    val cpLen = Character.charCount(cp)
    return offset > 0 &&
        offset + cpLen < text.length &&
        isGlossLatin(text.codePointBefore(offset)) &&
        isGlossLatin(text.codePointAt(offset + cpLen))
}

/** Pass a prefix (CJK/Korean) or enclosing word (Latin) to the popup dictionary lookup. */
internal fun glossLookupQuery(
    text: String,
    offset: Int,
    links: List<GlossLinkRange> = emptyList(),
    allowLatin: Boolean = true,
): String? {
    if (offset !in text.indices) return null
    links.firstOrNull { offset in it.start until it.end }?.let { return it.query }
    val cp = text.codePointAt(offset)
    val hangul = isGlossHangul(cp)
    val kana = isJapaneseKanaOrIter(cp)
    val han = isGlossHan(cp)
    if (isGlossLatin(cp) || isInternalLatinJoiner(text, offset, cp)) {
        if (!allowLatin) return null
        var start = offset
        while (start > 0) {
            val prev = text.codePointBefore(start)
            val prevLen = Character.charCount(prev)
            if (isGlossLatin(prev)) {
                start -= prevLen
            } else if (isGlossLatinJoiner(prev) && start - prevLen > 0 && isGlossLatin(text.codePointBefore(start - prevLen))) {
                start -= prevLen
            } else {
                break
            }
        }
        var end = offset + Character.charCount(cp)
        while (end < text.length && end - start < 64) {
            val next = text.codePointAt(end)
            val nextLen = Character.charCount(next)
            if (isGlossLatin(next)) {
                end += nextLen
            } else if (isGlossLatinJoiner(next) && end + nextLen < text.length && isGlossLatin(text.codePointAt(end + nextLen))) {
                end += nextLen
            } else {
                break
            }
        }
        return text.substring(start, end)
    }
    if (!hangul && !kana && !han) return null
    val start = offset
    var end = start
    while (end < text.length && end - start < 16) {
        val next = text.codePointAt(end)
        if (!isGlossHan(next) && !isGlossHangul(next) && !isJapaneseKanaOrIter(next)) break
        end += Character.charCount(next)
    }
    return text.substring(start, end)
}

/** Build a context-aware nested lookup request for a tap at UTF-16 [offset] inside [text]. */
internal fun glossTapRequest(
    text: String,
    offset: Int,
    links: List<GlossLinkRange> = emptyList(),
    sourceDictId: String? = null,
    isExampleLine: Boolean = false,
    allowLatin: Boolean = true,
): NestedLookupRequest? {
    if (offset !in text.indices) return null
    links.firstOrNull { offset in it.start until it.end }?.let { link ->
        return NestedLookupRequest(
            text = link.query,
            utf16Offset = 0,
            displayQuery = link.query,
            sourceDictId = sourceDictId,
            isExplicitLink = true,
            isExampleLine = false,
            isLatinTap = false,
        )
    }
    val cp = text.codePointAt(offset)
    val internalJoiner = isInternalLatinJoiner(text, offset, cp)
    if (isGlossLatin(cp) || internalJoiner) {
        if (!allowLatin) return null
        val effectiveOffset = if (internalJoiner) offset + Character.charCount(cp) else offset
        val word = glossLookupQuery(text, effectiveOffset, emptyList(), allowLatin = true) ?: return null
        val lineStart = text.lastIndexOf('\n', effectiveOffset).let { if (it < 0) 0 else it + 1 }
        val lineEnd = text.indexOf('\n', effectiveOffset).let { if (it < 0) text.length else it }
        val line = text.substring(lineStart, lineEnd)
        return NestedLookupRequest(
            text = line,
            utf16Offset = (effectiveOffset - lineStart).coerceAtLeast(0),
            displayQuery = word,
            sourceDictId = sourceDictId,
            isExplicitLink = false,
            isExampleLine = isExampleLine,
            isLatinTap = true,
        )
    }
    val query = glossLookupQuery(text, offset, emptyList(), allowLatin = false) ?: return null
    return NestedLookupRequest(
        text = query,
        utf16Offset = 0,
        displayQuery = query,
        sourceDictId = sourceDictId,
        isExplicitLink = false,
        isExampleLine = isExampleLine,
        isLatinTap = false,
    )
}

@Composable
internal fun LookupText(
    text: AnnotatedString,
    onLookup: ((NestedLookupRequest) -> Unit)?,
    modifier: Modifier = Modifier,
    sourceDictId: String? = null,
    allowLatinLookup: Boolean = true,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = Color.Unspecified,
    end: String = CopyLine,
) {
    PillText(
        text = text,
        pills = emptyList(),
        links = emptyList(),
        onLinkTap = onLookup,
        modifier = modifier,
        sourceDictId = sourceDictId,
        allowLatinLookup = allowLatinLookup,
        style = style,
        color = color,
        end = end,
    )
}

private class PrecomputedPillBox(
    val color: Color,
    val left: Float,
    val top: Float,
    val width: Float,
    val height: Float,
)

private class PillBoxHolder {
    var boxes: List<PrecomputedPillBox> = emptyList()
}

private fun isExternalGlossUrl(s: String): Boolean =
    s.startsWith("https://", ignoreCase = true) || s.startsWith("http://", ignoreCase = true)

/** Styled glossary text. Explicit dictionary links take precedence over word lookup. */
@Composable
internal fun PillText(
    text: AnnotatedString,
    pills: List<Pill>,
    links: List<GlossLinkRange>,
    onLinkTap: ((NestedLookupRequest) -> Unit)?,
    modifier: Modifier = Modifier,
    onExternalLink: ((String) -> Unit)? = null,
    onToggle: (() -> Unit)? = null,
    sourceDictId: String? = null,
    isExampleLine: Boolean = false,
    allowLatinLookup: Boolean = true,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = Color.Unspecified,
    end: String = CopyLine,
) {
    val context = LocalContext.current
    val borderColor = LocalYedu.current.border
    val density = androidx.compose.ui.platform.LocalDensity.current
    val layoutHolder = remember { TextLayoutHolder() }
    val pillBoxHolder = remember { PillBoxHolder() }
    val hasExternalLink = links.any { isExternalGlossUrl(it.query) }
    val openExternal: (String) -> Unit = { url ->
        if (onExternalLink != null) {
            onExternalLink(url)
        } else {
            try {
                context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
            } catch (_: Throwable) {
            }
        }
    }
    val finalModifier: Modifier = if (pills.isEmpty()) modifier else modifier.drawBehind {
        val boxes = pillBoxHolder.boxes
        if (boxes.isEmpty()) return@drawBehind
        val radius = CornerRadius(4.dp.toPx())
        val einkStroke = if (BuildConfig.EREADER_BUILD) Stroke(width = 1.dp.toPx()) else null
        for (i in boxes.indices) {
            val b = boxes[i]
            if (einkStroke != null) {
                drawRoundRect(borderColor, Offset(b.left, b.top), Size(b.width, b.height), radius, style = einkStroke)
            } else {
                drawRoundRect(b.color, Offset(b.left, b.top), Size(b.width, b.height), radius)
            }
        }
    }
    // Keep summary labels tappable to expand examples, including summaries containing links.
    PopupText(
        text,
        finalModifier,
        style = style,
        color = color,
        end = end,
        onTextLayout = { l ->
            layoutHolder.result = l
            if (pills.isEmpty()) {
                pillBoxHolder.boxes = emptyList()
            } else {
                val inset = with(density) { 1.5.dp.toPx() }
                val boxes = ArrayList<PrecomputedPillBox>(pills.size)
                val maxLen = minOf(text.length, l.layoutInput.text.length)
                for (i in pills.indices) {
                    val pill = pills[i]
                    if (pill.end <= pill.start || pill.end > maxLen) continue
                    if (pill.color == Color.Transparent) continue
                    val firstLine = l.getLineForOffset(pill.start)
                    val lastLine = l.getLineForOffset(pill.end - 1)
                    for (line in firstLine..lastLine) {
                        val left = if (line == firstLine) l.getBoundingBox(pill.start).left else l.getLineLeft(line)
                        val right = if (line == lastLine) l.getBoundingBox(pill.end - 1).right else l.getLineRight(line)
                        val top = l.getLineTop(line) + inset
                        val bottom = l.getLineBottom(line) - inset
                        if (right > left) {
                            boxes.add(PrecomputedPillBox(pill.color, left, top, right - left, bottom - top))
                        }
                    }
                }
                pillBoxHolder.boxes = boxes
            }
        },
        onTap = if ((onLinkTap == null && !hasExternalLink) || (onToggle != null && links.isEmpty())) null else ({ pos ->
            val idx = layoutHolder.result?.glyphAt(pos)?.takeIf { it < text.length }
            val link = idx?.let { i -> links.firstOrNull { i in it.start until it.end } }
            if (link != null && isExternalGlossUrl(link.query)) {
                openExternal(link.query)
                true
            } else if (onToggle != null && link == null) {
                onToggle()
                true
            } else if (onLinkTap != null) {
                val request = if (idx == null) null else glossTapRequest(
                    text = text.text,
                    offset = idx,
                    links = links,
                    sourceDictId = sourceDictId,
                    isExampleLine = isExampleLine && link == null,
                    allowLatin = allowLatinLookup,
                )
                request?.let(onLinkTap)
                request != null
            } else {
                false
            }
        }),
    )
}
