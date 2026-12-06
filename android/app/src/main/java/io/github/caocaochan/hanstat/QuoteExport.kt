package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.StaticLayout
import android.text.TextPaint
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
import androidx.compose.material3.TextButton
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
import java.io.Serializable
import java.util.Locale

internal enum class QuoteLayout(val label: String, val width: Int, val height: Int) {
    Square("Square", 1024, 1024),
    Landscape("Landscape", 1024, 640),
    Portrait("Portrait", 640, 1024),
}

internal enum class QuoteDirection(val label: String) {
    Reader("Follow reader"), Horizontal("Horizontal"), Vertical("Vertical"),
}

internal enum class QuoteTheme(val label: String) {
    Reader("Reader page"), Paper("Light paper"), DarkPaper("Dark paper"),
}

internal data class QuoteOptions(
    val layout: QuoteLayout = QuoteLayout.Square,
    val direction: QuoteDirection = QuoteDirection.Reader,
    val theme: QuoteTheme = QuoteTheme.Reader,
    val font: ReaderFont? = null,
    val titleFont: ReaderFont = ReaderFont.Serif,
    val showChapter: Boolean = true,
) : Serializable

private data class QuoteColors(val paper: Int, val ink: Int, val muted: Int, val accent: Int, val border: Int) : Serializable

private data class QuoteStyle(
    val layout: QuoteLayout,
    val vertical: Boolean,
    val colors: QuoteColors,
    val font: ReaderFont,
    val titleFont: ReaderFont,
    val showChapter: Boolean,
) : Serializable

private data class QuoteCard(
    val text: String,
    val book: String,
    val chapter: String,
    val language: BookLanguage,
    val style: QuoteStyle,
)

private data class QuotePreview(val card: QuoteCard, val bitmap: Bitmap?)

@Composable
internal fun QuoteExportPanel(
    text: String,
    book: LibraryBook,
    chapter: String,
    page: YeduPalette,
    readerLayout: ReaderLayout,
    options: QuoteOptions,
    onOptions: (QuoteOptions) -> Unit,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pending by rememberSaveable { mutableStateOf<QuoteStyle?>(null) }
    var showOptions by rememberSaveable { mutableStateOf(false) }
    var status by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    val palette = when (options.theme) {
        QuoteTheme.Reader -> page
        QuoteTheme.Paper -> ReaderTheme.Paper.palette(p, "", "")
        QuoteTheme.DarkPaper -> ReaderTheme.DarkPaper.palette(p, "", "")
    }
    val colors = QuoteColors(palette.mantle.toArgb(), palette.text.toArgb(), palette.muted.toArgb(), palette.accentText.toArgb(), palette.border.toArgb())
    val vertical = when (options.direction) {
        QuoteDirection.Reader -> readerLayout.vertical
        QuoteDirection.Horizontal -> false
        QuoteDirection.Vertical -> true
    }
    val layout = options.layout
    val style = QuoteStyle(layout, vertical, colors, options.font ?: readerLayout.font, options.titleFont, options.showChapter)
    val request = QuoteCard(text, book.title, chapter, book.language, style)
    val preview by produceState<QuotePreview?>(null, request) {
        value = withContext(Dispatchers.Default) { QuotePreview(request, renderQuote(request)) }
    }
    val current = preview?.takeIf { it.card == request }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri ->
        val settings = pending
        pending = null
        if (uri != null && settings != null) {
            val savedRequest = request.copy(style = settings)
            val readyBitmap = current?.takeIf { it.card == savedRequest }?.bitmap
            saving = true
            scope.launch {
                try {
                    val bitmap = readyBitmap ?: withContext(Dispatchers.Default) { renderQuote(savedRequest) }
                        ?: throw IOException("The quote does not fit on the card")
                    writePng(context.contentResolver, uri, bitmap)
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
    val canEdit = !saving && pending == null
    val changeOptions: (QuoteOptions) -> Unit = {
        status = null
        onOptions(it)
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        QuoteLayout.entries.forEach { choice ->
            FilterChip(layout == choice, { changeOptions(options.copy(layout = choice)) }, { Text(choice.label) }, enabled = canEdit)
        }
    }
    TextButton(onClick = { showOptions = !showOptions }, enabled = canEdit) {
        Text(if (showOptions) "Hide card options" else "Card options")
    }
    if (showOptions && canEdit) {
        AnalysisChoices("Text direction", QuoteDirection.entries.map { it.label }, options.direction.label) { label ->
            changeOptions(options.copy(direction = QuoteDirection.entries.first { it.label == label }))
        }
        YeduDropdown(
            label = "Card theme",
            options = QuoteTheme.entries.map { it.label },
            selected = options.theme.label,
            onSelect = { label -> changeOptions(options.copy(theme = QuoteTheme.entries.first { it.label == label })) },
        )
        val fonts = ReaderFont.entries.map { it.title }
        YeduDropdown(
            label = "Quote font",
            options = listOf("Reader font") + fonts,
            selected = options.font?.title ?: "Reader font",
            onSelect = { label -> changeOptions(options.copy(font = ReaderFont.entries.firstOrNull { it.title == label })) },
        )
        YeduDropdown(
            label = "Book title font",
            options = fonts,
            selected = options.titleFont.title,
            onSelect = { label -> changeOptions(options.copy(titleFont = ReaderFont.entries.first { it.title == label })) },
        )
        AnalysisCheckRow("Include chapter title", null, options.showChapter) { changeOptions(options.copy(showChapter = it)) }
    }
    val bitmap = current?.bitmap
    when {
        current == null -> Text("Preparing quote card…", color = p.muted)
        bitmap == null -> Text("This passage is too long for this card. Choose a different layout or a shorter passage.", color = p.muted)
        else -> {
            Text("${layout.width} × ${layout.height} px", color = p.muted)
            Image(
                bitmap.asImageBitmap(), if (vertical) "Vertical quote card preview" else "Quote card preview",
                Modifier.widthIn(max = 480.dp).fillMaxWidth().aspectRatio(layout.width.toFloat() / layout.height),
            )
        }
    }
    status?.let { OperationStatus(it, exportFailed) }
    Button(
        enabled = bitmap != null && !saving && pending == null,
        onClick = {
            status = null
            pending = style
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
    val style = card.style
    val width = style.layout.width
    val height = style.layout.height
    val margin = 64
    val bodyWidth = width - 2 * margin
    val bodyTop = if (style.vertical) 78 else 126
    val showChapter = style.showChapter && card.chapter.isNotBlank()
    val footerLine = height - if (showChapter) 146 else 110
    val bodyHeight = footerLine - bodyTop - 34
    val locale = Locale.forLanguageTag(card.language.tag)
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        color = style.colors.ink
        typeface = style.font.typeface()
        textLocale = locale
    }

    val vertical = if (style.vertical) VerticalQuote(card.text, card.language) else null
    var low = 20
    var high = 52
    var best: ((Canvas) -> Unit)? = null
    while (low <= high) {
        val size = (low + high) / 2
        paint.textSize = size.toFloat()
        val candidate = if (vertical != null) vertical.layout(paint, bodyWidth, bodyHeight)
        else horizontalQuote(card.text, paint, bodyWidth, bodyHeight)
        if (candidate != null) {
            best = candidate
            low = size + 1
        } else {
            high = size - 1
        }
    }
    val body = best ?: return null
    val bitmap = createBitmap(width, height)
    val canvas = Canvas(bitmap)
    canvas.drawColor(style.colors.paper)
    val frame = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = style.colors.border
        this.style = Paint.Style.STROKE
        strokeWidth = 2f
    }
    canvas.drawRoundRect(26f, 26f, width - 26f, height - 26f, 24f, 24f, frame)
    canvas.drawLine(margin.toFloat(), footerLine.toFloat(), width - margin.toFloat(), footerLine.toFloat(), frame)
    if (!style.vertical) {
        paint.color = style.colors.accent
        paint.textSize = 76f
        canvas.drawText("“", margin.toFloat(), 121f, paint)
    }
    canvas.withTranslation(margin.toFloat(), bodyTop.toFloat()) { body(this) }

    paint.color = style.colors.ink
    paint.typeface = style.titleFont.typeface()
    paint.textSize = 34f
    drawImageLabel(canvas, card.book, paint, margin, footerLine + 16, bodyWidth)
    if (showChapter) {
        paint.color = style.colors.muted
        paint.textSize = 25f
        drawImageLabel(canvas, card.chapter, paint, margin, footerLine + 63, bodyWidth)
    }
    return bitmap
}

private fun horizontalQuote(text: String, paint: TextPaint, width: Int, height: Int): ((Canvas) -> Unit)? {
    val layout = StaticLayout.Builder.obtain(text, 0, text.length, TextPaint(paint), width)
        .setLineSpacing(0f, 1.26f)
        .setUseLineSpacingFromFallbacks(true)
        .build()
    if (layout.height > height) return null
    return { canvas -> canvas.withTranslation(0f, (height - layout.height) / 2f) { layout.draw(this) } }
}

private fun ReaderFont.typeface(): Typeface = if (this == ReaderFont.Serif) Typeface.SERIF else Typeface.SANS_SERIF
