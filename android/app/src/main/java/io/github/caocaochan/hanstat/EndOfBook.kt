package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

/**
 * How far through the book a place is, in percent. 100 is only for the last page, as the Library
 * counts such a book as read. Rounding alone gives it to the whole last chapter of a long book.
 */
internal fun bookPercent(chapter: Int, fraction: Float, chapters: Int): Int =
    if (chapter >= chapters - 1 && fraction >= 1f) 100
    else ((chapter + fraction) / chapters.coerceAtLeast(1) * 100).roundToInt().coerceIn(0, 99)

/** The end of the book, with the offer to mark it as read. */
@Composable
internal fun EndOfBookBanner(
    isBookRead: Boolean,
    palette: YeduPalette,
    onMarkBookRead: (() -> Unit)?,
    modifier: Modifier = Modifier,
    onClose: (() -> Unit)? = null,
) {
    val shape = RoundedCornerShape(14.dp)
    Row(
        modifier
            .widthIn(max = 720.dp)
            .fillMaxWidth()
            .clip(shape)
            .background(palette.base.copy(alpha = 0.94f))
            .border(1.dp, (if (isBookRead) palette.green else palette.accent).copy(alpha = 0.45f), shape)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(end = 10.dp)) {
            Text(
                if (isBookRead) "Finished · Marked as read" else "End of book",
                color = if (isBookRead) palette.green else palette.text,
                style = MaterialTheme.typography.titleSmall,
            )
            if (!isBookRead) {
                Text(
                    "Mark this book read to add its words to your known vocabulary.",
                    color = palette.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        if (!isBookRead && onMarkBookRead != null) {
            FilledTonalButton(onClick = onMarkBookRead, contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Symbol(Glyph.Complete, androidx.compose.material3.LocalContentColor.current, 16)
                    Text("Mark as read")
                }
            }
        }
        if (onClose != null) GlyphButton(Glyph.Close, "Close", onClick = onClose)
    }
}
