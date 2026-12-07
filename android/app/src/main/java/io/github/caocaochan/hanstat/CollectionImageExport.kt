package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.TextPaint
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.core.graphics.createBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import io.github.caocaochan.hanstat.readerbridge.CollectionReport
import java.io.IOException
import java.util.Locale
import kotlin.math.roundToInt

@Composable
internal fun CollectionImageExport(
    language: String,
    books: List<LibraryBook>,
    report: CollectionReport? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pending by rememberSaveable { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var status by rememberSaveable(language) { mutableStateOf<String?>(null) }
    var failed by rememberSaveable(language) { mutableStateOf(false) }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri ->
        if (pending && uri != null) {
            saving = true
            scope.launch {
                try {
                    val bitmap = withContext(Dispatchers.Default) { renderCollectionImage(language, books, report, p) }
                    writePng(context.contentResolver, uri, bitmap)
                    status = "Collection PNG saved"
                    failed = false
                } catch (_: IOException) {
                    status = "Couldn’t save the collection PNG. Try again."
                    failed = true
                } catch (_: SecurityException) {
                    status = "Couldn’t write to that location. Choose another folder."
                    failed = true
                } finally {
                    saving = false
                }
            }
        }
        pending = false
    }
    Button(
        enabled = books.isNotEmpty() && !pending && !saving,
        onClick = {
            status = null
            pending = true
            try {
                save.launch("Yedu $language collection.png")
            } catch (_: ActivityNotFoundException) {
                pending = false
                status = "No file picker is available."
                failed = true
            }
        },
    ) { Text(if (saving) "Saving collection PNG…" else "Export collection image") }
    status?.let { OperationStatus(it, failed) }
}

private fun renderCollectionImage(
    language: String,
    books: List<LibraryBook>,
    report: CollectionReport?,
    colors: YeduPalette,
): Bitmap {
    val width = 1024
    val margin = 52
    val bodyWidth = width - 2 * margin
    val rowHeight = 78
    val rowsTop = 264
    // Keep the bitmap bounded for large shelves. The totals cover the entire collection.
    val included = books.take(36)
    val remaining = books.size - included.size
    val height = rowsTop + included.size * rowHeight + if (remaining > 0) 88 else 48
    val bitmap = createBitmap(width, height)
    val canvas = Canvas(bitmap)
    canvas.drawColor(colors.mantle.toArgb())
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG)
    val decoration = Paint(Paint.ANTI_ALIAS_FLAG)

    paint.color = colors.text.toArgb()
    paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    paint.textSize = 46f
    drawImageLabel(canvas, "$language collection", paint, margin, 37, bodyWidth)
    paint.typeface = Typeface.SANS_SERIF
    paint.textSize = 26f
    paint.color = colors.muted.toArgb()
    val hasRealBooks = books.any { it.imported != null }
    val subtitle = if (hasRealBooks) {
        "夜读 · ${books.size} ${if (books.size == 1) "book" else "books"}"
    } else {
        "夜读 · Sample library"
    }
    drawImageLabel(canvas, subtitle, paint, margin, 102, bodyWidth)

    val totals = if (report != null && report.analyzedBooks > 0u) {
        listOf(
            books.size.toString() to "Books",
            formatCompactCount(report.totalCharacters.toLong()) to "Characters",
            formatCompactCount(report.uniqueWords.toLong()) to "Unique words",
            "${report.coveragePercent.roundToInt()}%" to "Known",
        )
    } else {
        listOf(
            books.size.toString() to "Books",
            books.sumOf { it.chapters.size }.toString() to "Chapters",
            books.count { it.progress in 1..99 }.toString() to "In progress",
            books.count { it.progress >= 100 }.toString() to "Finished",
        )
    }
    val cellWidth = bodyWidth / totals.size
    decoration.color = colors.base.toArgb()
    canvas.drawRoundRect(margin.toFloat(), 157f, (width - margin).toFloat(), 239f, 16f, 16f, decoration)
    totals.forEachIndexed { index, (value, label) ->
        val left = margin + 18 + index * cellWidth
        paint.color = colors.text.toArgb()
        paint.textSize = 33f
        drawImageLabel(canvas, value, paint, left, 162, cellWidth - 28)
        paint.color = colors.muted.toArgb()
        paint.textSize = 22f
        drawImageLabel(canvas, label, paint, left, 203, cellWidth - 28)
    }

    included.forEachIndexed { index, book ->
        val top = rowsTop + index * rowHeight
        paint.color = colors.text.toArgb()
        paint.textSize = 29f
        paint.textLocale = Locale.forLanguageTag(book.language.tag)
        drawImageLabel(canvas, book.title, paint, margin, top, bodyWidth - 244)
        paint.color = colors.muted.toArgb()
        paint.textSize = 21f
        drawImageLabel(canvas, "${book.format} · ${book.chapters.size} chapters", paint, margin, top + 39, bodyWidth - 244)
        val progress = book.progress.coerceIn(0, 100)
        val trackRight = (width - margin).toFloat()
        val trackLeft = trackRight - 200
        decoration.color = colors.surface.toArgb()
        canvas.drawRoundRect(trackLeft, top + 44f, trackRight, top + 52f, 4f, 4f, decoration)
        decoration.color = colors.accent.toArgb()
        canvas.drawRoundRect(trackLeft, top + 44f, trackLeft + 2 * progress, top + 52f, 4f, 4f, decoration)
        drawImageLabel(canvas, "$progress% read", paint, trackLeft.toInt(), top + 9, 200)
    }
    if (remaining > 0) {
        paint.color = colors.muted.toArgb()
        paint.textSize = 22f
        drawImageLabel(canvas, "$remaining more books included in the totals", paint, margin, rowsTop + included.size * rowHeight, bodyWidth)
    }
    return bitmap
}
