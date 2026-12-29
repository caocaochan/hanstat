package io.github.caocaochan.hanstat

import android.content.ClipData
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerEventTimeoutCancellationException
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LocalPinnableContainer
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.Clipboard
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.JaPitchContour
import kotlin.math.max
import kotlin.math.roundToInt

/*
 * Compose puts every selected text of a SelectionContainer on a line of its own (older versions
 * put nothing between them). Each text of the popup therefore ends in one of these invisible
 * characters, and copying turns them into the line break or space that is seen on the screen.
 */
internal const val CopyLine = "\u2064"
internal const val CopySpace = "\u2062"

/** Shown but never copied: every character follows a [HiddenInfo]. */
internal fun uncopied(text: String): String = buildString { text.forEach { append(HiddenInfo).append(it) } }

private val Uncopied = Regex("$HiddenInfo[\\s\\S]")
private val Joins = Regex("[$CopyLine$CopySpace]\\n?")
private val BlankLines = Regex("\\s*\\n\\s*")

/** Text copied from the popup, from what Compose collected. */
internal fun lookupCopyText(raw: String): String = raw
    .replace(Uncopied, "")
    .replace("\u2009", "")
    .replace(Joins) { if (it.value.startsWith(CopySpace)) " " else "\n" }
    .replace(BlankLines, "\n")
    .trim()

/** Whether text in the popup is selected. While it is, a tap or Back only clears the selection. */
internal class LookupSelection(private val focus: FocusManager) {
    var active by mutableStateOf(false)

    /** Clears the selection; false when there was none. */
    fun end(): Boolean {
        if (!active) return false
        active = false
        focus.clearFocus()
        return true
    }
}

internal val LocalLookupSelection = staticCompositionLocalOf<LookupSelection?> { null }

private class LookupClipboard(private val base: Clipboard, private val selection: LookupSelection) : Clipboard by base {
    override suspend fun setClipEntry(clipEntry: ClipEntry?) {
        // Copying ends the selection.
        selection.active = false
        val text = clipEntry?.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text
        base.setClipEntry(if (text == null) clipEntry else ClipEntry(ClipData.newPlainText("Dictionary", lookupCopyText(text.toString()))))
    }
}

@Composable
internal fun rememberLookupSelection(): LookupSelection {
    val focus = LocalFocusManager.current
    return remember(focus) { LookupSelection(focus) }
}

/** The part of the popup whose text can be selected. */
@Composable
internal fun LookupSelectable(selection: LookupSelection, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val palette = LocalYedu.current
    val clipboard = LocalClipboard.current
    val copies = remember(clipboard, selection) { LookupClipboard(clipboard, selection) }
    val colors = remember(palette) {
        if (BuildConfig.EREADER_BUILD) TextSelectionColors(palette.text, palette.text.copy(alpha = 0.22f))
        else TextSelectionColors(palette.accent, palette.accent.copy(alpha = 0.32f))
    }
    CompositionLocalProvider(
        LocalLookupSelection provides selection,
        LocalClipboard provides copies,
        LocalTextSelectionColors provides colors,
    ) {
        SelectionContainer(modifier, content)
    }
}

/**
 * Taps on a text of the popup. A long press is left to the selection, and with text selected a tap
 * only clears that. [onTap] returns whether it used the tap.
 */
@Composable
internal fun Modifier.lookupTaps(onTap: ((Offset) -> Boolean)? = null): Modifier {
    val selection = LocalLookupSelection.current
    if (selection == null && onTap == null) return this
    if (selection?.active == true) {
        // The list drops entries that scroll away, and the selection with them.
        val pinnable = LocalPinnableContainer.current
        DisposableEffect(pinnable) {
            val pin = pinnable?.pin()
            onDispose { pin?.release() }
        }
    }
    val tap by rememberUpdatedState(onTap)
    return pointerInput(selection) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false)
            val up: PointerInputChange? = try {
                withTimeout(viewConfiguration.longPressTimeoutMillis) { waitForUpOrCancellation() }
            } catch (_: PointerEventTimeoutCancellationException) {
                selection?.active = true
                null
            }
            if (up != null && (selection?.end() == true || tap?.invoke(up.position) == true)) up.consume()
        }
    }
}

/** This text and [end], which stays in the last paragraph: after it, it would be a line of its own. */
private fun AnnotatedString.endingIn(end: String): AnnotatedString {
    val last = paragraphStyles.lastOrNull()?.takeIf { it.end == length } ?: return this + AnnotatedString(end)
    return AnnotatedString(text + end, spanStyles, paragraphStyles.dropLast(1) + last.copy(end = length + end.length))
}

/** A text of the popup that can be selected, with what stands after it in a copy. */
@Composable
internal fun PopupText(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = Color.Unspecified,
    end: String = CopyLine,
    onTextLayout: ((TextLayoutResult) -> Unit)? = null,
    onTap: ((Offset) -> Boolean)? = null,
) {
    val shown = remember(text, end) { text.endingIn(end) }
    Text(shown, modifier.lookupTaps(onTap), style = style, color = color, onTextLayout = onTextLayout ?: {})
}

@Composable
internal fun PopupText(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
    color: Color = Color.Unspecified,
    end: String = CopyLine,
    onTap: ((Offset) -> Boolean)? = null,
) = PopupText(remember(text) { AnnotatedString(text) }, modifier, style, color, end, null, onTap)

/** A popup entry's word. */
@Composable
internal fun lookupHeadwordStyle(): TextStyle =
    MaterialTheme.typography.titleMedium.copy(fontSize = 20.sp, lineHeight = 25.sp)

private val ReadingStyle @Composable get() = MaterialTheme.typography.labelSmall.copy(lineHeight = 15.sp)

/**
 * The word with its [over] reading centred above it and [more] readings after that. [reading]
 * takes the place of both. [form] is the other script's form.
 */
@Composable
internal fun LookupHeadword(
    word: AnnotatedString,
    modifier: Modifier = Modifier,
    spoken: String = "",
    over: AnnotatedString? = null,
    /** [over] is a line of text of its own: the word starts where it does. */
    overStart: Boolean = false,
    more: AnnotatedString? = null,
    reading: (@Composable () -> Unit)? = null,
    form: String? = null,
    article: String? = null,
    articleColor: Color = Color.Unspecified,
    color: Color = Color.Unspecified,
    allowLatinLookup: Boolean = true,
    onLookup: ((NestedLookupRequest) -> Unit)? = null,
) {
    val palette = LocalYedu.current
    val laid = remember { TextLayoutHolder() }
    val hasForm = !form.isNullOrEmpty()
    Layout(
        contents = listOf(
            {
                PopupText(
                    word, style = lookupHeadwordStyle(),
                    color = color, end = if (hasForm) CopySpace else CopyLine,
                    onTextLayout = { laid.result = it },
                    onTap = if (onLookup == null) null else ({ pos ->
                        laid.result?.glyphAt(pos)?.takeIf { it < word.length }?.let { at ->
                            glossTapRequest(word.text, at, allowLatin = allowLatinLookup)?.let(onLookup)
                        } != null
                    }),
                )
            },
            { if (reading != null) reading() else if (over != null) PopupText(over, style = ReadingStyle, end = if (more == null) CopyLine else CopySpace) },
            { if (reading == null && more != null) PopupText(more, style = ReadingStyle) },
            {
                if (hasForm) PopupText(
                    form, style = MaterialTheme.typography.titleSmall, color = palette.muted,
                    onTap = null,
                )
            },
            {
                if (article != null) PopupText(
                    article,
                    // As tall as the word's line, so that a copy has it before the word.
                    Modifier.drawBehind {
                        val inset = 3.dp.toPx()
                        drawRoundRect(
                            articleColor.soft(0.14f), Offset(0f, inset),
                            Size(size.width, size.height - inset * 2), CornerRadius(6.dp.toPx()),
                            if (BuildConfig.EREADER_BUILD) Stroke(1.dp.toPx()) else Fill,
                        )
                    }.padding(horizontal = 5.dp),
                    style = MaterialTheme.typography.labelMedium.copy(
                        lineHeight = 25.sp,
                        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
                    ),
                    color = articleColor,
                    end = CopySpace,
                )
            },
        ),
        modifier = modifier.clearAndSetSemantics {
            contentDescription = listOf(article.orEmpty(), word.text, spoken, form.orEmpty()).filter { it.isNotBlank() }.joinToString(", ")
        },
    ) { (words, overs, mores, forms, articles), constraints ->
        val loose = Constraints(maxWidth = constraints.maxWidth)
        val gap = 8.dp.roundToPx()
        val badge = articles.firstOrNull()?.measure(loose)
        val left = badge?.let { it.width + gap } ?: 0
        val top = overs.firstOrNull()?.measure(loose)
        val wordAt = top?.height ?: 0
        val text = words.first().measure(Constraints(maxWidth = (constraints.maxWidth - left).coerceAtLeast(1)))
        val lines = checkNotNull(laid.result)
        // The narrower of word and reading is centred on the other.
        val middle = max(left + text.width / 2, if (reading == null && !overStart) (top?.width ?: 0) / 2 else 0)
            .coerceAtMost(max(left, constraints.maxWidth - text.width) + text.width / 2)
        val wordX = middle - text.width / 2
        val topX = if (reading == null && !overStart && top != null) (middle - top.width / 2).coerceAtLeast(0) else 0
        val placed = ArrayList<Triple<Placeable, Int, Int>>()
        var bottom = wordAt + text.height
        // Beside the text before it, or on a line of its own.
        fun place(item: Placeable?, x: Int, y: Int, fits: Boolean) {
            if (item == null) return
            if (fits && x + item.width <= constraints.maxWidth) placed += Triple(item, x, y)
            else {
                placed += Triple(item, 0, bottom)
                bottom += item.height
            }
        }
        val lastChar = word.length - 1
        val formItem = forms.firstOrNull()?.measure(loose)
        val formBase = formItem?.get(FirstBaseline)?.takeIf { it != AlignmentLine.Unspecified } ?: 0
        place(
            formItem, wordX + lines.getBoundingBox(lastChar).right.roundToInt() + gap,
            wordAt + lines.getLineBaseline(lines.getLineForOffset(lastChar)).roundToInt() - formBase, true,
        )
        place(mores.firstOrNull()?.measure(loose), topX + (top?.width ?: 0) + 4.dp.roundToPx(), 0, top != null && top.height < 25.sp.roundToPx())
        val right = maxOf(wordX + text.width, topX + (top?.width ?: 0), placed.maxOfOrNull { (item, x) -> x + item.width } ?: 0)
        layout(right.coerceIn(constraints.minWidth, constraints.maxWidth), bottom.coerceAtLeast(constraints.minHeight)) {
            top?.place(topX, 0)
            badge?.place(0, wordAt)
            text.place(wordX, wordAt)
            placed.forEach { (item, x, y) -> item.place(x, y) }
        }
    }
}

private class PitchSegment(
    val color: Color,
    val x0: Float,
    val y0: Float,
    val x1: Float,
    val y1: Float,
)

private class PitchLayoutCache {
    var segments: List<PitchSegment> = emptyList()
}

/** A Japanese reading with its pitch drawn over it, once for every accent. */
@Composable
internal fun PitchReading(contours: List<JaPitchContour>, reading: String, settings: PopupSettings) {
    val palette = LocalYedu.current
    val (text, ranges) = remember(contours, reading, settings.pitchColors, palette) {
        val outRanges = ArrayList<List<IntRange>>(contours.size)
        val built = buildAnnotatedString {
            contours.forEachIndexed { n, contour ->
                if (n > 0) append("  ")
                val tint = if (BuildConfig.EREADER_BUILD || !settings.pitchColors) palette.muted else settings.pitchColor(contour.kind, palette)
                pushStyle(SpanStyle(color = if (!BuildConfig.EREADER_BUILD && settings.pitchColors) tint else palette.text))
                outRanges += contour.morae.map { mora ->
                    val start = length
                    append(mora)
                    start until length
                }
                if (contour.morae.isEmpty()) append(reading)
                pop()
                pushStyle(SpanStyle(color = tint))
                append(" [${contour.downstep}] ${contour.patternName}".trimEnd())
                pop()
            }
        }
        built to outRanges
    }
    val pitchCache = remember { PitchLayoutCache() }
    val density = androidx.compose.ui.platform.LocalDensity.current
    PopupText(
        text,
        Modifier.drawBehind {
            if (!settings.pitchLine) return@drawBehind
            val segs = pitchCache.segments
            if (segs.isEmpty()) return@drawBehind
            val stroke = 1.5.dp.toPx()
            for (i in segs.indices) {
                val s = segs[i]
                drawLine(s.color, Offset(s.x0, s.y0), Offset(s.x1, s.y1), stroke)
            }
        },
        style = ReadingStyle,
        onTextLayout = { lines ->
            if (!settings.pitchLine) {
                pitchCache.segments = emptyList()
            } else {
                val stroke = with(density) { 1.5.dp.toPx() }
                val segs = ArrayList<PitchSegment>()
                val maxLen = lines.layoutInput.text.length
                for (n in contours.indices) {
                    val contour = contours[n]
                    val tint = if (BuildConfig.EREADER_BUILD || !settings.pitchColors) palette.muted else settings.pitchColor(contour.kind, palette)
                    val moraeRanges = ranges[n]
                    for (i in moraeRanges.indices) {
                        val range = moraeRanges[i]
                        if (range.isEmpty() || range.last >= maxLen) continue
                        val first = lines.getBoundingBox(range.first)
                        val end = lines.getBoundingBox(range.last).right
                        val y = first.top + stroke / 2f
                        if (contour.high.getOrElse(i) { false }) {
                            segs.add(PitchSegment(tint, first.left, y, end, y))
                        }
                        if (contour.downstep.toInt() == i + 1) {
                            segs.add(PitchSegment(tint, end, y, end, first.top + first.height * 0.5f))
                        }
                    }
                }
                pitchCache.segments = segs
            }
        },
    )
}

internal val JaPitchContour.kind: String
    get() = when {
        downstep == 0.toUByte() -> "heiban"
        downstep == 1.toUByte() -> "atamadaka"
        patternName == "尾高" -> "odaka"
        else -> "nakadaka"
    }
