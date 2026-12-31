package io.github.caocaochan.hanstat

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** A footnote that is shown. [original] is [shown] in the book's own script, letter for letter. */
internal data class OpenNote(val shown: String, val original: String, val link: ReaderLink, val canJump: Boolean)

/** The card with a note, over the page. It closes when [place] changes: a page was turned. */
@Composable
internal fun BoxScope.NoteCard(
    note: OpenNote,
    book: LibraryBook,
    chapter: Int,
    place: () -> Any,
    font: ReaderFont,
    textSize: Float,
    palette: YeduPalette,
    appPalette: YeduPalette,
    model: OfflineLibraryModel?,
    onJump: () -> Unit,
    onClose: () -> Unit,
) = key(note) {
    val here = place()
    val opened = remember { here }
    LaunchedEffect(here) { if (here != opened) onClose() }
    val scope = rememberCoroutineScope()
    val lookup = remember { model?.let { ComicLookup(it, scope) } }
    val language = book.language
    val style = remember(font, textSize, language) {
        TextStyle(
            fontFamily = FontFamily(NativeReaderLayoutEngine.typefaceFor(font, false, language)),
            fontSize = (textSize * 0.9f).sp, lineHeight = (textSize * 1.45f).sp,
        )
    }
    val heading = book.chapters.getOrNull(chapter)?.title.orEmpty()
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = palette.base,
        border = BorderStroke(1.dp, palette.border),
        shadowElevation = if (BuildConfig.EREADER_BUILD) 0.dp else 8.dp,
        modifier = Modifier
            .align(Alignment.BottomCenter)
            .padding(horizontal = 16.dp, vertical = 20.dp)
            .widthIn(max = 520.dp)
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.navigationBars),
    ) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Text("Note", style = MaterialTheme.typography.labelLarge, color = palette.muted)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (note.canJump) TextButton(onClick = onJump) { Text("Go to note", color = palette.accent) }
                    GlyphButton(Glyph.Close, "Close", onClick = onClose)
                }
            }
            LookupSelectable(rememberLookupSelection()) {
                PagedColumn(Modifier.heightIn(max = 260.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val originals = note.original.split('\n')
                    note.shown.split('\n').forEachIndexed { number, line ->
                        val original = originals.getOrNull(number)?.takeIf { it.length == line.length } ?: line
                        NoteLine(line, style, palette, if (lookup?.bubble == chapter to number) lookup.state.highlightRangesFor(chapter) else emptyList()) { letter, at ->
                            lookup?.open(chapter, number, original, letter, language, at, heading)
                        }
                    }
                }
            }
        }
    }
    if (lookup != null && model != null) ComicLookupPopup(lookup, book.id, book.title, language, model, appPalette)
}

/** A paragraph of a note, whose words are looked up with a tap. */
@Composable
private fun NoteLine(
    text: String, style: TextStyle, palette: YeduPalette, marked: List<IntRange>,
    onWord: (letter: Int, at: androidx.compose.ui.geometry.Rect) -> Unit,
) {
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    var at by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val shown = remember(text, marked, palette) {
        buildAnnotatedString {
            append(text)
            for (range in marked) addStyle(
                SpanStyle(
                    background = palette.accent.tint(0.35f),
                    textDecoration = if (BuildConfig.EREADER_BUILD) TextDecoration.Underline else null,
                ),
                range.first.coerceIn(0, text.length), (range.last + 1).coerceIn(0, text.length),
            )
        }
    }
    PopupText(
        shown, Modifier.onGloballyPositioned { at = it }, style, palette.text, onTextLayout = { laid = it },
        onTap = { spot: Offset ->
            val lines = laid
            val here = at?.takeIf { it.isAttached }
            val line = lines?.getLineForVerticalPosition(spot.y) ?: 0
            if (lines == null || here == null || spot.x > lines.getLineRight(line)) return@PopupText false
            val gap = lines.getOffsetForPosition(spot).coerceAtMost(text.length)
            // The nearest gap, not the letter: the one before it may be under the finger.
            val before = gap > 0 && (gap == text.length || lines.getBoundingBox(gap).left > spot.x && lines.getLineForOffset(gap) == line)
            val letter = if (before) gap - 1 else gap
            onWord(letter, lines.getBoundingBox(letter).translate(here.positionInWindow()))
            true
        },
    )
}
