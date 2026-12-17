package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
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
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisReport
import io.github.caocaochan.hanstat.readerbridge.LibraryStatsReport
import io.github.caocaochan.hanstat.readerbridge.ShelfBookSummary
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException
import java.util.Locale
import kotlin.math.roundToInt

@Composable
internal fun CollectionImageExport(
    language: String,
    books: List<LibraryBook>,
    report: LibraryStatsReport? = null,
    summaries: Map<String, ShelfBookSummary> = emptyMap(),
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
                    val bitmap = withContext(Dispatchers.Default) {
                        renderCollectionImage(language, books, report, summaries, p)
                    }
                    writePng(context.contentResolver, uri, bitmap)
                    status = "Library PNG saved"
                    failed = false
                } catch (_: IOException) {
                    status = "Couldn’t save the library PNG. Try again."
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
                save.launch("Yedu $language library.png")
            } catch (_: ActivityNotFoundException) {
                pending = false
                status = "No file picker is available."
                failed = true
            }
        },
    ) { Text(if (saving) "Saving library PNG…" else "Export library PNG") }
    status?.let { OperationStatus(it, failed) }
}

private fun drawScaledCover(canvas: Canvas, file: java.io.File?, dst: RectF, radius: Float, fallbackColor: Int) {
    val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = fallbackColor }
    val bmp = file?.takeIf { it.isFile }?.let { runCatching { BitmapFactory.decodeFile(it.path) }.getOrNull() }
    if (bmp == null) {
        canvas.drawRoundRect(dst, radius, radius, bgPaint)
        return
    }
    try {
        canvas.save()
        val path = android.graphics.Path().apply { addRoundRect(dst, radius, radius, android.graphics.Path.Direction.CW) }
        canvas.clipPath(path)
        val scale = maxOf(dst.width() / bmp.width.toFloat(), dst.height() / bmp.height.toFloat())
        val sw = bmp.width * scale
        val sh = bmp.height * scale
        val left = dst.centerX() - sw / 2f
        val top = dst.centerY() - sh / 2f
        canvas.drawBitmap(bmp, null, RectF(left, top, left + sw, top + sh), Paint(Paint.FILTER_BITMAP_FLAG))
        canvas.restore()
    } finally {
        bmp.recycle()
    }
}

internal fun renderCollectionImage(
    language: String,
    books: List<LibraryBook>,
    report: LibraryStatsReport?,
    summaries: Map<String, ShelfBookSummary> = emptyMap(),
    colors: YeduPalette,
): Bitmap {
    val width = 1024
    val margin = 52
    val bodyWidth = width - 2 * margin
    val rowHeight = 84
    val hasDiffBar = books.any { summaries[it.id] != null }
    val rowsTop = if (hasDiffBar) 318 else 264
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
    drawImageLabel(canvas, "$language library", paint, margin, 37, bodyWidth)
    paint.typeface = Typeface.SANS_SERIF
    paint.textSize = 26f
    paint.color = colors.muted.toArgb()
    val hasRealBooks = books.any { it.imported != null }
    val finished = books.count { it.imported?.read == true || it.progress >= 100 }
    val subtitle = if (hasRealBooks) {
        "夜读 · ${books.size} ${if (books.size == 1) "book" else "books"} · $finished finished"
    } else {
        "夜读 · Sample library"
    }
    drawImageLabel(canvas, subtitle, paint, margin, 102, bodyWidth)

    val totals = if (report != null && report.books > 0u) {
        listOf(
            books.size.toString() to "Books",
            formatCompactCount(report.charsTotal.toLong()) to "Characters",
            formatCompactCount(report.vocab.toLong()) to "Unique words",
            "${report.knownRunning.roundToInt()}%" to "Coverage",
        )
    } else {
        listOf(
            books.size.toString() to "Books",
            books.sumOf { it.chapters.size }.toString() to "Chapters",
            books.count { it.progress in 1..99 }.toString() to "In progress",
            finished.toString() to "Finished",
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

    if (hasDiffBar) {
        val bandCounts = IntArray(5)
        books.forEach { b ->
            val s = summaries[b.id] ?: return@forEach
            val (_, idx) = difficultyBandForCoverage(s.coveragePercent)
            bandCounts[idx.coerceIn(0, 4)]++
        }
        val bandTotal = bandCounts.sum().coerceAtLeast(1)
        val bandColors = intArrayOf(
            colors.green.toArgb(),
            colors.teal.toArgb(),
            colors.yellow.toArgb(),
            colors.peach.toArgb(),
            colors.red.toArgb(),
        )
        var x = margin.toFloat()
        val barTop = 262f
        val barBot = 276f
        bandCounts.forEachIndexed { i, count ->
            if (count > 0) {
                val segW = bodyWidth * (count.toFloat() / bandTotal)
                decoration.color = bandColors[i]
                canvas.drawRect(x, barTop, x + segW, barBot, decoration)
                x += segW
            }
        }
        paint.color = colors.muted.toArgb()
        paint.textSize = 19f
        drawImageLabel(canvas, "Difficulty mix · Easy (green) → Very hard (red)", paint, margin, 282, bodyWidth)
    }

    included.forEachIndexed { index, book ->
        val top = rowsTop + index * rowHeight
        val coverRect = RectF(margin.toFloat(), top + 4f, margin + 46f, top + 68f)
        drawScaledCover(canvas, book.imported?.coverFile, coverRect, 6f, colors.surface.toArgb())
        val textLeft = margin + 60
        val textWidth = bodyWidth - 60 - 224
        paint.color = colors.text.toArgb()
        paint.textSize = 28f
        paint.textLocale = Locale.forLanguageTag(book.language.tag)
        drawImageLabel(canvas, book.title, paint, textLeft, top + 2, textWidth)
        paint.color = colors.muted.toArgb()
        paint.textSize = 20f
        val summary = summaries[book.id]
        val detail = buildList {
            add(book.format)
            summary?.let { add("${formatCompactCount(it.totalCharacters.toLong())} ch") }
            summary?.let { add("${it.coveragePercent.roundToInt()}% known") }
            if (summary == null) add("${book.chapters.size} chapters")
        }.joinToString(" · ")
        drawImageLabel(canvas, detail, paint, textLeft, top + 40, textWidth)
        val progress = book.progress.coerceIn(0, 100)
        val trackRight = (width - margin).toFloat()
        val trackLeft = trackRight - 200
        decoration.color = colors.surface.toArgb()
        canvas.drawRoundRect(trackLeft, top + 46f, trackRight, top + 54f, 4f, 4f, decoration)
        decoration.color = if (book.imported?.read == true) colors.teal.toArgb() else colors.accent.toArgb()
        canvas.drawRoundRect(trackLeft, top + 46f, trackLeft + 2 * progress, top + 54f, 4f, 4f, decoration)
        val rightLabel = if (book.imported?.read == true) "✓ Read" else "$progress% read"
        drawImageLabel(canvas, rightLabel, paint, trackLeft.toInt(), top + 12, 200)
    }
    if (remaining > 0) {
        paint.color = colors.muted.toArgb()
        paint.textSize = 22f
        drawImageLabel(canvas, "$remaining more books included in the totals", paint, margin, rowsTop + included.size * rowHeight, bodyWidth)
    }
    return bitmap
}

/** Renders a shareable Book Overview PNG card matching the Book Analysis Overview screen. */
internal fun renderBookOverviewImage(
    book: LibraryBook,
    report: BookAnalysisReport,
    cpm: Int,
    colors: YeduPalette,
): Bitmap {
    val width = 1024
    val margin = 52
    val bodyWidth = width - 2 * margin
    val hasMilestones = report.coverageMilestones.isNotEmpty()
    val anki = report.ankiBreakdown
    val ankiTotal = anki.matureUnique + anki.youngUnique + anki.learningUnique + anki.newUnique
    val hasAnki = ankiTotal > 0u
    val hasLengths = report.wordLengthCounts.sum() > 0u

    var height = 560
    if (hasMilestones) height += 150
    if (hasAnki) height += 126
    if (hasLengths) height += 186
    height += 48

    val bitmap = createBitmap(width, height)
    val canvas = Canvas(bitmap)
    canvas.drawColor(colors.mantle.toArgb())
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG)
    val deco = Paint(Paint.ANTI_ALIAS_FLAG)

    // Header: cover + title + metadata + difficulty band pill
    val coverRect = RectF(margin.toFloat(), 44f, margin + 108f, 198f)
    drawScaledCover(canvas, book.imported?.coverFile, coverRect, 12f, colors.surface.toArgb())
    val titleLeft = margin + 132
    val titleWidth = bodyWidth - 132

    paint.color = colors.text.toArgb()
    paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    paint.textSize = 42f
    paint.textLocale = Locale.forLanguageTag(book.language.tag)
    drawImageLabel(canvas, book.title, paint, titleLeft, 48, titleWidth)

    paint.typeface = Typeface.SANS_SERIF
    paint.textSize = 24f
    paint.color = colors.muted.toArgb()
    val reportLang = BookLanguage.fromTag(report.lang)
    val langLabel = if (reportLang.isChinese && book.language.isChinese) book.language.label else reportLang.label
    val meta = "${book.format} · $langLabel · ${report.includedSections} of ${report.sections.size} sections"
    drawImageLabel(canvas, meta, paint, titleLeft, 108, titleWidth)

    val totalW = report.totalWords.toInt().coerceAtLeast(1)
    val knownOcc = report.knownWordOccurrences.toInt()
    val covPct = (knownOcc.toFloat() / totalW) * 100f
    val (bandLabel, bandIdx) = difficultyBandForCoverage(covPct)
    val bandColor = when (bandIdx) {
        0 -> colors.green
        1 -> colors.teal
        2 -> colors.yellow
        3 -> colors.peach
        else -> colors.red
    }
    paint.textSize = 22f
    paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    val pillW = paint.measureText(bandLabel) + 34f
    deco.color = bandColor.copy(alpha = 0.2f).toArgb()
    canvas.drawRoundRect(titleLeft.toFloat(), 150f, titleLeft + pillW, 192f, 12f, 12f, deco)
    paint.color = bandColor.toArgb()
    drawImageLabel(canvas, bandLabel, paint, titleLeft + 17, 156, pillW.toInt())

    // Coverage progress bar card
    var y = 228
    deco.color = colors.base.toArgb()
    canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 104).toFloat(), 16f, 16f, deco)
    paint.color = colors.text.toArgb()
    paint.textSize = 28f
    paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    drawImageLabel(canvas, "${"%.1f%%".format(covPct)} word coverage", paint, margin + 22, y + 16, bodyWidth - 44)
    paint.color = colors.muted.toArgb()
    paint.textSize = 21f
    paint.typeface = Typeface.SANS_SERIF
    drawImageLabel(
        canvas,
        "${formatCount(report.knownUniqueWords.toInt())} of ${formatCount(report.uniqueWords.toInt())} unique words known",
        paint,
        margin + 22,
        y + 52,
        bodyWidth - 44,
    )
    deco.color = colors.surface.toArgb()
    canvas.drawRoundRect((margin + 22).toFloat(), (y + 84).toFloat(), (width - margin - 22).toFloat(), (y + 94).toFloat(), 5f, 5f, deco)
    deco.color = colors.teal.toArgb()
    val fillW = (bodyWidth - 44) * (covPct / 100f).coerceIn(0f, 1f)
    canvas.drawRoundRect((margin + 22).toFloat(), (y + 84).toFloat(), margin + 22f + fillW, (y + 94).toFloat(), 5f, 5f, deco)

    // 3x2 metrics grid
    y += 124
    val estSeconds = ((report.totalCharacters.toDouble() / cpm.coerceAtLeast(30).toDouble()) * 60.0).roundToInt()
    val rows = listOf(
        listOf(
            formatCount(report.totalCharacters.toInt()) to "Characters",
            formatCount(report.uniqueCharacters.toInt()) to "Unique chars",
            formatReadingDuration(estSeconds) to "~at $cpm/m",
        ),
        listOf(
            formatCount(report.totalWords.toInt()) to "Total words",
            formatCount(report.uniqueWords.toInt()) to "Unique words",
            formatCount(report.knownUniqueWords.toInt()) to "Known unique",
        ),
    )
    deco.color = colors.base.toArgb()
    canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 178).toFloat(), 16f, 16f, deco)
    val cellW = bodyWidth / 3
    rows.forEachIndexed { rIdx, row ->
        val rowY = y + 16 + rIdx * 82
        row.forEachIndexed { cIdx, (v, label) ->
            val left = margin + 22 + cIdx * cellW
            paint.color = if (rIdx == 1 && cIdx == 2) colors.teal.toArgb() else colors.text.toArgb()
            paint.textSize = 31f
            paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            drawImageLabel(canvas, v, paint, left, rowY, cellW - 28)
            paint.color = colors.muted.toArgb()
            paint.textSize = 20f
            paint.typeface = Typeface.SANS_SERIF
            drawImageLabel(canvas, label, paint, left, rowY + 38, cellW - 28)
        }
    }
    y += 198

    if (hasMilestones) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 130).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 24f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, "Coverage milestones", paint, margin + 22, y + 16, bodyWidth - 44)
        val count = report.coverageMilestones.size.coerceAtLeast(1)
        val slotW = (bodyWidth - 44 - (count - 1) * 12) / count
        report.coverageMilestones.forEachIndexed { idx, m ->
            val left = margin + 22 + idx * (slotW + 12)
            deco.color = colors.surface.toArgb()
            canvas.drawRoundRect(left.toFloat(), (y + 54).toFloat(), (left + slotW).toFloat(), (y + 114).toFloat(), 10f, 10f, deco)
            paint.color = colors.accent.toArgb()
            paint.textSize = 20f
            paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            drawImageLabel(canvas, "${m.targetPercent}%", paint, left + 12, y + 60, slotW - 20)
            paint.color = if (m.alreadyReached) colors.green.toArgb() else colors.text.toArgb()
            paint.textSize = 20f
            paint.typeface = Typeface.SANS_SERIF
            val lbl = if (m.alreadyReached) "✓ Reached" else "+${formatCount(m.wordsNeeded.toInt())}"
            drawImageLabel(canvas, lbl, paint, left + 12, y + 86, slotW - 20)
        }
        y += 150
    }

    if (hasAnki) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 106).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 24f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, "Anki status breakdown", paint, margin + 22, y + 16, bodyWidth - 44)
        val segs = listOf(
            Triple("Mature", anki.matureUnique.toInt(), colors.green.toArgb()),
            Triple("Young", anki.youngUnique.toInt(), colors.teal.toArgb()),
            Triple("Learning", anki.learningUnique.toInt(), colors.yellow.toArgb()),
            Triple("New", anki.newUnique.toInt(), colors.accent.toArgb()),
            Triple("Other", anki.unseenUnique.toInt(), colors.border.toArgb()),
        )
        val tot = segs.sumOf { it.second }.toFloat().coerceAtLeast(1f)
        var sx = (margin + 22).toFloat()
        val barW = (bodyWidth - 44).toFloat()
        segs.forEach { (_, cnt, col) ->
            if (cnt > 0) {
                val w = barW * (cnt / tot)
                deco.color = col
                canvas.drawRect(sx, (y + 54).toFloat(), sx + w, (y + 66).toFloat(), deco)
                sx += w
            }
        }
        paint.color = colors.muted.toArgb()
        paint.textSize = 19f
        paint.typeface = Typeface.SANS_SERIF
        val legend = segs.filter { it.second > 0 }.joinToString(" · ") { "${it.first} ${formatCount(it.second)}" }
        drawImageLabel(canvas, legend, paint, margin + 22, y + 74, bodyWidth - 44)
        y += 126
    }

    if (hasLengths) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 168).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 24f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, "Word length distribution", paint, margin + 22, y + 16, bodyWidth - 44)
        val labels = listOf("1-char", "2-char", "3-char", "4+ chars")
        val tot = report.uniqueWords.toFloat().coerceAtLeast(1f)
        paint.typeface = Typeface.SANS_SERIF
        paint.textSize = 20f
        labels.forEachIndexed { idx, lbl ->
            val rowY = y + 54 + idx * 27
            val cnt = report.wordLengthCounts.getOrNull(idx)?.toInt() ?: 0
            val frac = (cnt / tot).coerceIn(0f, 1f)
            paint.color = colors.muted.toArgb()
            drawImageLabel(canvas, lbl, paint, margin + 22, rowY, 100)
            val trackL = (margin + 130).toFloat()
            val trackR = (width - margin - 180).toFloat()
            deco.color = colors.surface.toArgb()
            canvas.drawRoundRect(trackL, rowY + 8f, trackR, rowY + 18f, 5f, 5f, deco)
            deco.color = colors.accent.toArgb()
            canvas.drawRoundRect(trackL, rowY + 8f, trackL + (trackR - trackL) * frac, rowY + 18f, 5f, 5f, deco)
            drawImageLabel(canvas, "${formatCount(cnt)} (${(frac * 100f).roundToInt()}%)", paint, (trackR + 14f).toInt(), rowY, 150)
        }
        y += 186
    }

    paint.color = colors.muted.toArgb()
    paint.textSize = 20f
    paint.typeface = Typeface.SANS_SERIF
    drawImageLabel(canvas, "夜读 · Book overview", paint, margin, y + 8, bodyWidth)
    return bitmap
}
