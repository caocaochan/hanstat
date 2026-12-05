package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withTranslation
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException
import java.util.Locale

private enum class QuoteLayout(val label: String, val width: Int, val height: Int) {
    Square("Square", 1024, 1024),
    Landscape("Landscape", 1024, 640),
    Portrait("Portrait", 640, 1024),
}

private data class QuoteColors(val paper: Int, val ink: Int, val muted: Int, val accent: Int, val border: Int)

private data class QuoteCard(
    val text: String,
    val book: String,
    val chapter: String,
    val language: BookLanguage,
    val layout: QuoteLayout,
    val colors: QuoteColors,
)

private data class QuotePreview(val card: QuoteCard, val bitmap: Bitmap?)

@Composable
internal fun QuoteExportPanel(text: String, book: LibraryBook, chapter: String, page: YeduPalette, onBack: () -> Unit) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var layout by rememberSaveable { mutableStateOf(QuoteLayout.Square) }
    var pending by rememberSaveable { mutableStateOf<IntArray?>(null) }
    var status by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    val colors = QuoteColors(page.mantle.toArgb(), page.text.toArgb(), page.muted.toArgb(), page.accentText.toArgb(), page.border.toArgb())
    val request = QuoteCard(text, book.title, chapter, book.language, layout, colors)
    val preview by produceState<QuotePreview?>(null, request) {
        value = withContext(Dispatchers.Default) { QuotePreview(request, renderQuote(request)) }
    }
    val current = preview?.takeIf { it.card == request }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri ->
        val settings = pending
        pending = null
        if (uri != null && settings != null) {
            val savedRequest = request.copy(
                layout = QuoteLayout.entries[settings[0]],
                colors = QuoteColors(settings[1], settings[2], settings[3], settings[4], settings[5]),
            )
            val readyBitmap = current?.takeIf { it.card == savedRequest }?.bitmap
            saving = true
            scope.launch {
                try {
                    val bitmap = readyBitmap ?: withContext(Dispatchers.Default) { renderQuote(savedRequest) }
                        ?: throw IOException("The quote does not fit on the card")
                    withContext(Dispatchers.IO) {
                        val output = context.contentResolver.openOutputStream(uri) ?: throw IOException("File unavailable")
                        output.use {
                            if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) throw IOException("PNG write failed")
                        }
                    }
                    status = "PNG saved"
                    exportFailed = false
                } catch (_: IOException) {
                    status = "Couldn’t save the PNG. Try again."
                    exportFailed = true
                } catch (_: SecurityException) {
                    status = "Couldn’t write to that location. Choose another folder."
                    exportFailed = true
                } finally {
                    saving = false
                }
            }
        }
    }

    SectionHeading("Export quote", "Back", onBack)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        QuoteLayout.entries.forEach { choice ->
            FilterChip(layout == choice, {
                status = null
                layout = choice
            }, { Text(choice.label) }, enabled = !saving && pending == null)
        }
    }
    val bitmap = current?.bitmap
    when {
        current == null -> Text("Preparing quote card…", color = p.muted)
        bitmap == null -> Text("This passage is too long for this layout. Choose a taller card or a shorter passage.", color = p.muted)
        else -> {
            Text("${layout.width} × ${layout.height} px", color = p.muted)
            Image(
                bitmap.asImageBitmap(), "Quote card preview",
                Modifier.widthIn(max = 480.dp).fillMaxWidth().aspectRatio(layout.width.toFloat() / layout.height),
            )
        }
    }
    status?.let { Text(it, color = if (exportFailed) p.red else p.tealText) }
    Button(
        enabled = bitmap != null && !saving && pending == null,
        onClick = {
            status = null
            pending = intArrayOf(layout.ordinal, colors.paper, colors.ink, colors.muted, colors.accent, colors.border)
            try {
                save.launch("Yedu quote.png")
            } catch (_: ActivityNotFoundException) {
                pending = null
                status = "No file picker is available."
                exportFailed = true
            }
        },
    ) { Text(if (saving) "Saving PNG…" else "Save PNG") }
}

private fun renderQuote(card: QuoteCard): Bitmap? {
    val width = card.layout.width
    val height = card.layout.height
    val margin = 64
    val bodyWidth = width - 2 * margin
    val bodyTop = 126
    val footerLine = height - 146
    val bodyHeight = footerLine - bodyTop - 34
    val locale = Locale.forLanguageTag(card.language.tag)
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        color = card.colors.ink
        typeface = Typeface.SERIF
        textLocale = locale
    }

    var low = 20
    var high = 52
    var best: StaticLayout? = null
    while (low <= high) {
        val size = (low + high) / 2
        paint.textSize = size.toFloat()
        val candidate = StaticLayout.Builder.obtain(card.text, 0, card.text.length, TextPaint(paint), bodyWidth)
            .setLineSpacing(0f, 1.26f)
            .setUseLineSpacingFromFallbacks(true)
            .build()
        if (candidate.height <= bodyHeight) {
            best = candidate
            low = size + 1
        } else {
            high = size - 1
        }
    }
    val body = best ?: return null
    val bitmap = createBitmap(width, height)
    val canvas = Canvas(bitmap)
    canvas.drawColor(card.colors.paper)
    val frame = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = card.colors.border
        style = Paint.Style.STROKE
        strokeWidth = 2f
    }
    canvas.drawRoundRect(26f, 26f, width - 26f, height - 26f, 24f, 24f, frame)
    canvas.drawLine(margin.toFloat(), footerLine.toFloat(), width - margin.toFloat(), footerLine.toFloat(), frame)
    paint.color = card.colors.accent
    paint.textSize = 76f
    canvas.drawText("“", margin.toFloat(), 121f, paint)
    canvas.withTranslation(margin.toFloat(), bodyTop + (bodyHeight - body.height) / 2f) {
        body.draw(this)
    }

    paint.color = card.colors.ink
    paint.textSize = 34f
    drawQuoteCaption(canvas, card.book, paint, margin, footerLine + 16, bodyWidth)
    paint.color = card.colors.muted
    paint.textSize = 25f
    drawQuoteCaption(canvas, card.chapter, paint, margin, footerLine + 63, bodyWidth)
    return bitmap
}

private fun drawQuoteCaption(canvas: Canvas, text: String, paint: TextPaint, x: Int, y: Int, width: Int) {
    val layout = StaticLayout.Builder.obtain(text, 0, text.length, TextPaint(paint), width)
        .setAlignment(Layout.Alignment.ALIGN_NORMAL)
        .setMaxLines(1)
        .setEllipsize(TextUtils.TruncateAt.END)
        .build()
    canvas.withTranslation(x.toFloat(), y.toFloat()) { layout.draw(this) }
}
