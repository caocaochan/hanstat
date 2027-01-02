package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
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
    val finished = books.count { it.isCompleted }
    val subtitle = if (hasRealBooks) {
        "夜读 · ${books.size} ${if (books.size == 1) "book" else "books"} · $finished finished"
    } else {
        "夜读 · Sample library"
    }
    drawImageLabel(canvas, subtitle, paint, margin, 102, bodyWidth)

    val totals = if (report != null && report.books > 0u) {
        listOf(
            books.size.toString() to "Books",
            formatCompactCount(report.charsTotal.toLong()) to
                (books.firstOrNull()?.language ?: BookLanguage.Simplified).countUnitPlural.replaceFirstChar { it.uppercase() },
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
            summary?.let { add("${formatCompactCount(it.totalCharacters.toLong())} ${book.language.countUnitShort}") }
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

internal enum class BookReportMode(val label: String) {
    Personal("Personal"),
    General("General (shareable)"),
}

internal enum class BookReportTheme(val label: String) {
    Light("Light"),
    Dark("Dark"),
    WarmPaper("Warm paper"),
    Ink("Ink"),
}

private fun bookReportColors(theme: BookReportTheme?, fallback: YeduPalette): YeduPalette = when (theme) {
    null -> fallback
    BookReportTheme.Light -> fallback.copy(
        dark = false,
        base = androidx.compose.ui.graphics.Color(0xFFFFFFFF),
        mantle = androidx.compose.ui.graphics.Color(0xFFF3F4F6),
        surface = androidx.compose.ui.graphics.Color(0xFFE5E7EB),
        text = androidx.compose.ui.graphics.Color(0xFF1F2937),
        muted = androidx.compose.ui.graphics.Color(0xFF6B7280),
        accent = androidx.compose.ui.graphics.Color(0xFF7C3AED),
        mauve = androidx.compose.ui.graphics.Color(0xFF7C3AED),
        blue = androidx.compose.ui.graphics.Color(0xFF2563EB),
        teal = androidx.compose.ui.graphics.Color(0xFF0D9488),
        green = androidx.compose.ui.graphics.Color(0xFF16A34A),
        yellow = androidx.compose.ui.graphics.Color(0xFFD97706),
        peach = androidx.compose.ui.graphics.Color(0xFFEA580C),
        red = androidx.compose.ui.graphics.Color(0xFFDC2626),
        sapphire = androidx.compose.ui.graphics.Color(0xFF0EA5E9),
        border = androidx.compose.ui.graphics.Color(0xFFD1D5DB),
    )
    BookReportTheme.Dark -> fallback.copy(
        dark = true,
        base = androidx.compose.ui.graphics.Color(0xFF1E1E2E),
        mantle = androidx.compose.ui.graphics.Color(0xFF181825),
        surface = androidx.compose.ui.graphics.Color(0xFF313244),
        text = androidx.compose.ui.graphics.Color(0xFFCDD6F4),
        muted = androidx.compose.ui.graphics.Color(0xFFA6ADC8),
        accent = androidx.compose.ui.graphics.Color(0xFFCBA6F7),
        mauve = androidx.compose.ui.graphics.Color(0xFFCBA6F7),
        blue = androidx.compose.ui.graphics.Color(0xFF89B4FA),
        teal = androidx.compose.ui.graphics.Color(0xFF94E2D5),
        green = androidx.compose.ui.graphics.Color(0xFFA6E3A1),
        yellow = androidx.compose.ui.graphics.Color(0xFFF9E2AF),
        peach = androidx.compose.ui.graphics.Color(0xFFFAB387),
        red = androidx.compose.ui.graphics.Color(0xFFF38BA8),
        sapphire = androidx.compose.ui.graphics.Color(0xFF74C7EC),
        border = androidx.compose.ui.graphics.Color(0xFF45475A),
    )
    BookReportTheme.WarmPaper -> fallback.copy(
        dark = false,
        base = androidx.compose.ui.graphics.Color(0xFFFDF6E3),
        mantle = androidx.compose.ui.graphics.Color(0xFFF5ECD5),
        surface = androidx.compose.ui.graphics.Color(0xFFEEE2C6),
        text = androidx.compose.ui.graphics.Color(0xFF3B3228),
        muted = androidx.compose.ui.graphics.Color(0xFF7A6A58),
        accent = androidx.compose.ui.graphics.Color(0xFFB45309),
        mauve = androidx.compose.ui.graphics.Color(0xFF7E57C2),
        blue = androidx.compose.ui.graphics.Color(0xFF268BD2),
        teal = androidx.compose.ui.graphics.Color(0xFF2A9D8F),
        green = androidx.compose.ui.graphics.Color(0xFF4D7C0F),
        yellow = androidx.compose.ui.graphics.Color(0xFFCA8A04),
        peach = androidx.compose.ui.graphics.Color(0xFFD97706),
        red = androidx.compose.ui.graphics.Color(0xFFB91C1C),
        sapphire = androidx.compose.ui.graphics.Color(0xFF5B7C99),
        border = androidx.compose.ui.graphics.Color(0xFFD8CBB0),
    )
    BookReportTheme.Ink -> fallback.copy(
        dark = true,
        base = androidx.compose.ui.graphics.Color(0xFF141923),
        mantle = androidx.compose.ui.graphics.Color(0xFF0D1117),
        surface = androidx.compose.ui.graphics.Color(0xFF212836),
        text = androidx.compose.ui.graphics.Color(0xFFE6EDF3),
        muted = androidx.compose.ui.graphics.Color(0xFF8B949E),
        accent = androidx.compose.ui.graphics.Color(0xFF58A6FF),
        mauve = androidx.compose.ui.graphics.Color(0xFFBC8CFF),
        blue = androidx.compose.ui.graphics.Color(0xFF58A6FF),
        teal = androidx.compose.ui.graphics.Color(0xFF3FB950),
        green = androidx.compose.ui.graphics.Color(0xFF56D364),
        yellow = androidx.compose.ui.graphics.Color(0xFFD29922),
        peach = androidx.compose.ui.graphics.Color(0xFFF0883E),
        red = androidx.compose.ui.graphics.Color(0xFFF85149),
        sapphire = androidx.compose.ui.graphics.Color(0xFF39C5CF),
        border = androidx.compose.ui.graphics.Color(0xFF30363D),
    )
}

/** Renders a shareable Book Overview PNG card matching the Book Analysis Overview screen. */
internal fun renderBookOverviewImage(
    book: LibraryBook,
    report: BookAnalysisReport,
    cpm: Int,
    baseColors: YeduPalette,
    mode: BookReportMode = BookReportMode.Personal,
    themePreset: BookReportTheme? = null,
    levelBars: List<io.github.caocaochan.hanstat.readerbridge.BookLevelBar> = emptyList(),
): Bitmap {
    val colors = bookReportColors(themePreset, baseColors)
    val personal = mode == BookReportMode.Personal
    val width = 1024
    val margin = 52
    val bodyWidth = width - 2 * margin
    val hasMilestones = personal && report.coverageMilestones.isNotEmpty()
    val anki = report.ankiBreakdown
    val ankiTotal = anki.matureUnique + anki.youngUnique + anki.learningUnique + anki.newUnique
    val hasAnki = personal && ankiTotal > 0u
    val hasCurve = report.words.size >= 4 && report.totalWords > 0u
    val hasLengths = report.wordLengthCounts.sum() > 0u

    var height = if (personal) 560 else 436
    if (hasMilestones) height += 150
    if (hasCurve) height += 196
    if (hasAnki) height += 126
    height += levelBars.size * 126
    if (hasLengths) height += 215
    height += 54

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
    if (personal) {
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
    } else {
        paint.textSize = 21f
        paint.color = colors.accent.toArgb()
        drawImageLabel(canvas, "General Book Report", paint, titleLeft, 156, titleWidth)
    }

    var y = 228
    if (personal) {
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
        y += 124
    }

    // 3x2 metrics grid
    val estSeconds = ((report.totalCharacters.toDouble() / cpm.coerceAtLeast(30).toDouble()) * 60.0).roundToInt()
    val reportLanguage = BookLanguage.fromTag(report.lang)
    val time = formatReadingDuration(estSeconds) to "At $cpm ${reportLanguage.speedUnitShort}"
    val rows = listOf(
        if (reportLanguage.isLatin) listOf(
            formatCount(report.totalCharacters.toInt()) to "Words with names",
            time,
        ) else listOf(
            formatCount(report.totalCharacters.toInt()) to reportLanguage.countUnitPlural.replaceFirstChar { it.uppercase() },
            formatCount(report.uniqueCharacters.toInt()) to "Unique ${reportLanguage.countUnitShort}",
            time,
        ),
        listOf(
            formatCount(report.totalWords.toInt()) to "Total words",
            formatCount(report.uniqueWords.toInt()) to "Unique words",
            if (personal) formatCount(report.knownUniqueWords.toInt()) to "Known unique"
            else "${report.sections.size}" to "Sections",
        ),
    )
    deco.color = colors.base.toArgb()
    canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 178).toFloat(), 16f, 16f, deco)
    val cellW = bodyWidth / 3
    rows.forEachIndexed { rIdx, row ->
        val rowY = y + 16 + rIdx * 82
        row.forEachIndexed { cIdx, (v, label) ->
            val left = margin + 22 + cIdx * cellW
            paint.color = if (personal && rIdx == 1 && cIdx == 2) colors.teal.toArgb() else colors.text.toArgb()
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

    if (hasCurve) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 176).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 24f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, "Cumulative coverage curve", paint, margin + 22, y + 14, bodyWidth - 44)
        val plotL = (margin + 22).toFloat()
        val plotR = (width - margin - 22).toFloat()
        val plotT = (y + 52).toFloat()
        val plotB = (y + 158).toFloat()
        val plotW = plotR - plotL
        val plotH = plotB - plotT
        val gridPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = colors.border.toArgb()
            strokeWidth = 1.5f
        }
        for (pct in listOf(0.5f, 0.8f, 0.95f)) {
            val gy = plotT + (1f - pct) * plotH
            canvas.drawLine(plotL, gy, plotR, gy, gridPaint)
        }
        val curvePath = android.graphics.Path()
        val step = (report.words.size / 80).coerceAtLeast(1)
        var acc = 0L
        curvePath.moveTo(plotL, plotB)
        for (i in report.words.indices) {
            acc += report.words[i].count.toLong()
            if ((i + 1) % step == 0 || i == report.words.lastIndex) {
                val xf = (i + 1).toFloat() / report.words.size.toFloat()
                val yf = (acc.toFloat() / report.totalWords.toFloat()).coerceIn(0f, 1f)
                curvePath.lineTo(plotL + xf * plotW, plotT + (1f - yf) * plotH)
            }
        }
        val linePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = colors.accent.toArgb()
            style = Paint.Style.STROKE
            strokeWidth = 4f
        }
        canvas.drawPath(curvePath, linePaint)
        y += 196
    }

    if (hasAnki) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 106).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 24f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, "Anki status breakdown", paint, margin + 22, y + 16, bodyWidth - 44)
        val segs = listOf(
            Triple("Mature", anki.matureUnique.toInt(), colors.green),
            Triple("Young", anki.youngUnique.toInt(), colors.teal),
            Triple("Learning", anki.learningUnique.toInt(), colors.yellow),
            Triple("New", anki.newUnique.toInt(), colors.accent),
            Triple("Other", anki.unseenUnique.toInt(), colors.border),
        )
        val tot = segs.sumOf { it.second }.toFloat().coerceAtLeast(1f)
        var sx = (margin + 22).toFloat()
        val barW = (bodyWidth - 44).toFloat()
        segs.forEach { (_, cnt, col) ->
            if (cnt > 0) {
                val w = barW * (cnt / tot)
                deco.color = col.toArgb()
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

    val segPalette = colors.levelColors.map { it.toArgb() }
    for (bar in levelBars) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 106).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 23f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, bar.title, paint, margin + 22, y + 14, bodyWidth - 44)
        val tot = bar.segments.sumOf { it.count.toLong() }.toDouble().coerceAtLeast(1.0)
        var sx = (margin + 22).toFloat()
        val barW = (bodyWidth - 44).toFloat()
        bar.segments.forEach { seg ->
            val w = (barW * (seg.count.toDouble() / tot)).toFloat()
            deco.color = if (seg.label == "Other" || seg.label == "Unlisted") colors.border.toArgb()
            else segPalette[seg.level.toInt() % segPalette.size]
            canvas.drawRect(sx, (y + 52).toFloat(), sx + w, (y + 64).toFloat(), deco)
            sx += w
        }
        paint.color = colors.muted.toArgb()
        paint.textSize = 18f
        paint.typeface = Typeface.SANS_SERIF
        val legend = bar.segments.joinToString(" · ") {
            "${it.label} ${"%.0f%%".format(it.count.toDouble() * 100.0 / tot)}"
        }
        drawImageLabel(canvas, legend, paint, margin + 22, y + 72, bodyWidth - 44)
        y += 126
    }

    if (hasLengths) {
        deco.color = colors.base.toArgb()
        canvas.drawRoundRect(margin.toFloat(), y.toFloat(), (width - margin).toFloat(), (y + 195).toFloat(), 16f, 16f, deco)
        paint.color = colors.text.toArgb()
        paint.textSize = 24f
        paint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        drawImageLabel(canvas, "Word length distribution", paint, margin + 22, y + 16, bodyWidth - 44)
        val labels = reportLanguage.wordLengthLabels
        val useTokens = report.wordLengthTokens.size >= 5 && report.wordLengthTokens.any { it > 0u }
        val primary = if (useTokens) report.wordLengthTokens else report.wordLengthCounts
        val tot = (if (useTokens) report.totalWords else report.uniqueWords).toFloat().coerceAtLeast(1f)
        paint.typeface = Typeface.SANS_SERIF
        paint.textSize = 20f
        labels.forEachIndexed { idx, lbl ->
            val rowY = y + 54 + idx * 27
            val cnt = primary.getOrNull(idx)?.toInt() ?: 0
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
        y += 213
    }

    paint.color = colors.muted.toArgb()
    paint.textSize = 20f
    paint.typeface = Typeface.SANS_SERIF
    drawImageLabel(canvas, "夜读 · ${if (personal) "Book overview" else "General book report"}", paint, margin, y + 8, bodyWidth)
    return bitmap
}

/**
 * Renders the Android Title Card cover (`800×1200`, 2:3) as JPEG bytes so an
 * exported EPUB whose chosen cover is "Title card" embeds the drawn cover.
 */
internal fun renderTitleCardJpeg(
    title: String,
    language: BookLanguage,
    palette: YeduPalette,
): ByteArray {
    val width = 800
    val height = 1200
    val bitmap = createBitmap(width, height)
    try {
        val canvas = Canvas(bitmap)
        val ereader = BuildConfig.EREADER_BUILD
        canvas.drawColor(if (ereader) palette.base.toArgb() else CoverTint.toArgb())

        if (!ereader) {
            val veil = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                shader = LinearGradient(
                    0f, 0f, 0f, height.toFloat(),
                    intArrayOf(0x9E11111B.toInt(), 0x0011111B, 0x4411111B),
                    floatArrayOf(0f, 0.5f, 1f),
                    Shader.TileMode.CLAMP,
                )
            }
            canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), veil)
        }

        // Subtle left bound-book spine crease.
        val creaseW = 32f
        val crease = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            shader = LinearGradient(
                0f, 0f, creaseW, 0f,
                intArrayOf(0x38FFFFFF, 0x0DFFFFFF, 0x42000000, 0x14FFFFFF, 0x00000000),
                floatArrayOf(0f, 0.25f, 0.48f, 0.72f, 1f),
                Shader.TileMode.CLAMP,
            )
        }
        canvas.drawRect(0f, 0f, creaseW, height.toFloat(), crease)

        val typeface = if (language.isChinese) {
            ReaderTypefaces.chosen(ReaderFontSlot.Kai, language)?.let {
                ReaderTypefaces.typefaceForSlot(ReaderFontSlot.Kai, bold = false, language)
            } ?: Typeface.SERIF
        } else {
            Typeface.SERIF
        }

        val padX = 72
        val padTop = 104f
        val maxW = width - padX * 2
        val cleanTitle = title.trim()
        val isCjk = cleanTitle.any { it.code >= 0x2E80 }
        val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            color = if (ereader) palette.text.toArgb() else 0xFFF9E2AF.toInt()
            this.typeface = typeface
            textLocale = Locale.forLanguageTag(language.tag)
        }

        var fontSize = 96f
        if (!isCjk && cleanTitle.isNotEmpty()) {
            textPaint.textSize = 100f
            val longest = cleanTitle.split(' ', '-', '_').filter { it.isNotEmpty() }
                .maxOfOrNull { textPaint.measureText(it) } ?: 1f
            fontSize = minOf(fontSize, (maxW / (longest / 100f)).coerceAtLeast(36f))
        }
        val maxLines = if (isCjk) 4 else 5
        lateinit var layout: StaticLayout
        while (true) {
            textPaint.textSize = fontSize
            layout = StaticLayout.Builder.obtain(cleanTitle, 0, cleanTitle.length, textPaint, maxW)
                .setAlignment(Layout.Alignment.ALIGN_CENTER)
                .setLineSpacing(0f, 1.15f)
                .setIncludePad(false)
                .build()
            if (layout.lineCount <= maxLines || fontSize <= 40f) break
            fontSize -= 4f
        }
        canvas.save()
        canvas.translate(padX.toFloat(), padTop)
        layout.draw(canvas)
        canvas.restore()

        val out = java.io.ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.JPEG, 90, out)
        return out.toByteArray()
    } finally {
        bitmap.recycle()
    }
}
