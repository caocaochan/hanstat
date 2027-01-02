package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.content.Context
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
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import androidx.core.content.edit
import androidx.core.graphics.createBitmap
import androidx.core.graphics.withTranslation
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException
import java.io.Serializable
import java.time.LocalDate
import java.util.Locale

internal enum class QuoteLayout(val label: String, val key: String) {
    Square("Square", "square"),
    Landscape("Landscape", "landscape"),
    Portrait("Portrait", "portrait"),
    ;

    val width: Int get() = io.github.caocaochan.hanstat.readerbridge.quoteAspectDims(key).width.toInt()
    val height: Int get() = io.github.caocaochan.hanstat.readerbridge.quoteAspectDims(key).height.toInt()
}

internal enum class QuoteDirection(val label: String) {
    Reader("Follow reader"), Horizontal("Horizontal"), Vertical("Vertical"),
}

internal const val QUOTE_TITLE_SAME_AS_QUOTE = "__same__"

internal data class QuoteOptions(
    val layout: QuoteLayout = QuoteLayout.Square,
    val direction: QuoteDirection = QuoteDirection.Reader,
    /** null = Follow reader; built-in theme id (e.g. "solarized-light"); or "saved:<name>". */
    val themeId: String? = null,
    /** null = Follow reader font; "serif" / "sans" / installed family name. */
    val quoteFontFamily: String? = null,
    /** null = WenKai / default serif; QUOTE_TITLE_SAME_AS_QUOTE = same as quote; or installed family name. */
    val titleFontFamily: String? = null,
    val showAuthor: Boolean = true,
    val showChapter: Boolean = true,
    val showDate: Boolean = true,
    /** Toggleable Bookplate double border + corner ticks + 夜读 colophon seal ornament. */
    val showBookplate: Boolean = true,
) : Serializable

internal class QuoteOptionsStore(context: Context) {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun load(): QuoteOptions {
        val layout = prefs.getString("quote_layout", null)?.let { n -> QuoteLayout.entries.firstOrNull { it.name == n } }
            ?: QuoteLayout.Square
        val direction = prefs.getString("quote_direction", null)?.let { n -> QuoteDirection.entries.firstOrNull { it.name == n } }
            ?: QuoteDirection.Reader
        return QuoteOptions(
            layout = layout,
            direction = direction,
            themeId = prefs.getString("quote_theme_id", null)?.takeIf { it.isNotBlank() },
            quoteFontFamily = prefs.getString("quote_font_family", null)?.takeIf { it.isNotBlank() },
            titleFontFamily = prefs.getString("quote_title_font_family", null),
            showAuthor = prefs.getBoolean("quote_show_author", true),
            showChapter = prefs.getBoolean("quote_show_chapter", true),
            showDate = prefs.getBoolean("quote_show_date", true),
            showBookplate = prefs.getBoolean("quote_show_bookplate", true),
        )
    }

    fun save(options: QuoteOptions, recordSyncTs: Boolean = true) {
        val prev = if (recordSyncTs) load() else null
        prefs.edit {
            putString("quote_layout", options.layout.name)
            putString("quote_direction", options.direction.name)
            if (options.themeId == null) remove("quote_theme_id") else putString("quote_theme_id", options.themeId)
            if (options.quoteFontFamily == null) remove("quote_font_family") else putString("quote_font_family", options.quoteFontFamily)
            if (options.titleFontFamily == null) remove("quote_title_font_family") else putString("quote_title_font_family", options.titleFontFamily)
            putBoolean("quote_show_author", options.showAuthor)
            putBoolean("quote_show_chapter", options.showChapter)
            putBoolean("quote_show_date", options.showDate)
            putBoolean("quote_show_bookplate", options.showBookplate)
        }
        if (recordSyncTs && prev != options) {
            SyncHooks.touchSettingTs(appContext, "reader_prefs")
        }
    }
}

private data class QuoteColors(val paper: Int, val ink: Int, val muted: Int, val accent: Int, val border: Int) : Serializable

private data class QuoteStyle(
    val layout: QuoteLayout,
    val vertical: Boolean,
    val colors: QuoteColors,
    val font: ReaderFont,
    val quoteFontFamily: String?,
    val titleFontFamily: String?,
    val showAuthor: Boolean,
    val showChapter: Boolean,
    val showDate: Boolean,
    val showBookplate: Boolean = true,
) : Serializable

private data class QuoteCard(
    val text: String,
    val book: String,
    val author: String,
    val chapter: String,
    val date: String,
    val language: BookLanguage,
    val style: QuoteStyle,
    val quoteTypeface: Typeface,
    val titleTypeface: Typeface,
)

private data class QuotePreview(val key: QuoteStyle, val bitmap: Bitmap?)

internal fun resolveQuotePalette(
    themeId: String?,
    readerPage: YeduPalette,
    app: YeduPalette,
    savedThemes: List<SavedReaderTheme>,
): YeduPalette {
    if (BuildConfig.EREADER_BUILD) return readerPage
    if (themeId == null) return readerPage
    if (themeId.startsWith("saved:")) {
        val name = themeId.removePrefix("saved:")
        val preset = savedThemes.firstOrNull { it.name.equals(name, ignoreCase = true) }
        if (preset != null) return preset.colors.toPalette(app)
    }
    ReaderTheme.byId(themeId)?.let { return it.palette(app) }
    return readerPage
}

private fun resolveQuoteTypeface(
    family: String?,
    defaultFont: ReaderFont,
    language: BookLanguage,
    installed: List<InstalledFont>,
    preferWenkai: Boolean = false,
): Typeface {
    if (family == null) {
        if (preferWenkai && language != BookLanguage.Korean) {
            val wenkai = installed.firstOrNull { it.name.contains("WenKai", ignoreCase = true) }
            if (wenkai != null) ReaderTypefaces.typefaceForInstalled(wenkai.info, bold = false, fallbackSerif = true)?.let { return it }
            ReaderTypefaces.chosen(ReaderFontSlot.Kai, language)?.let {
                return ReaderTypefaces.typefaceForSlot(ReaderFontSlot.Kai, bold = false, language)
            }
        }
        return ReaderTypefaces.typeface(defaultFont, bold = false, language)
    }
    when (family) {
        "serif" -> return ReaderTypefaces.typeface(ReaderFont.Serif, bold = false, language)
        "sans" -> return ReaderTypefaces.typeface(ReaderFont.Sans, bold = false, language)
    }
    val found = installed.firstOrNull { it.name.equals(family, ignoreCase = true) }
    if (found != null) {
        ReaderTypefaces.typefaceForInstalled(found.info, bold = false, fallbackSerif = true)?.let { return it }
    }
    return ReaderTypefaces.typeface(defaultFont, bold = false, language)
}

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
    val fontStore = remember(context) { ReaderFontStore(context) }
    val themeStore = remember(context) { ReaderThemeStore(context) }
    val savedThemes = remember(themeStore) { themeStore.all() }
    var installedFonts by remember { mutableStateOf<List<InstalledFont>>(emptyList()) }
    LaunchedEffect(fontStore) {
        installedFonts = withContext(Dispatchers.IO) { fontStore.scan() }
    }
    var pending by rememberSaveable { mutableStateOf<QuoteStyle?>(null) }
    var showOptions by rememberSaveable { mutableStateOf(false) }
    var status by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }

    val palette = resolveQuotePalette(options.themeId, page, p, savedThemes)
    val colors = QuoteColors(palette.mantle.toArgb(), palette.text.toArgb(), palette.muted.toArgb(), palette.accentText.toArgb(), palette.border.toArgb())
    val vertical = when (options.direction) {
        QuoteDirection.Reader -> readerLayout.vertical
        QuoteDirection.Horizontal -> false
        QuoteDirection.Vertical -> true
    }
    val layout = options.layout
    val style = QuoteStyle(
        layout = layout,
        vertical = vertical,
        colors = colors,
        font = readerLayout.font,
        quoteFontFamily = options.quoteFontFamily,
        titleFontFamily = options.titleFontFamily,
        showAuthor = options.showAuthor,
        showChapter = options.showChapter,
        showDate = options.showDate,
        showBookplate = options.showBookplate,
    )
    val quoteTypeface = remember(options.quoteFontFamily, readerLayout.font, book.language, installedFonts, ReaderTypefaces.version) {
        resolveQuoteTypeface(options.quoteFontFamily, readerLayout.font, book.language, installedFonts)
    }
    val titleTypeface = remember(options.titleFontFamily, options.quoteFontFamily, readerLayout.font, book.language, installedFonts, ReaderTypefaces.version) {
        if (options.titleFontFamily == QUOTE_TITLE_SAME_AS_QUOTE) {
            quoteTypeface
        } else {
            resolveQuoteTypeface(options.titleFontFamily, ReaderFont.Serif, book.language, installedFonts, preferWenkai = true)
        }
    }
    val defaultAuthor = book.imported?.author?.trim().orEmpty()
    val today = remember { LocalDate.now().toString() }
    var customTitle by rememberSaveable(book.id) { mutableStateOf(book.title) }
    var customAuthor by rememberSaveable(book.id) { mutableStateOf(defaultAuthor) }
    var customDate by rememberSaveable(book.id) { mutableStateOf(today) }
    val request = QuoteCard(text, customTitle.ifBlank { book.title }, customAuthor.trim(), chapter, customDate.trim(), book.language, style, quoteTypeface, titleTypeface)
    val preview by produceState<QuotePreview?>(null, style, text, customTitle, customAuthor, customDate, installedFonts) {
        value = withContext(Dispatchers.Default) { QuotePreview(style, renderQuote(request)) }
    }
    val current = preview?.takeIf { it.key == style }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri ->
        val settings = pending
        pending = null
        if (uri != null && settings != null) {
            val savedRequest = request.copy(style = settings)
            val readyBitmap = current?.takeIf { it.key == settings }?.bitmap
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
    YeduSegmentedControl(
        options = QuoteLayout.entries,
        selectedOption = layout,
        label = { it.label },
        onSelect = { changeOptions(options.copy(layout = it)) },
        enabled = canEdit,
    )
    TextButton(onClick = { showOptions = !showOptions }, enabled = canEdit) {
        Text(if (showOptions) "Hide card options" else "Card options")
    }
    if (showOptions && canEdit) {
        OutlinedTextField(
            value = customTitle,
            onValueChange = { customTitle = it },
            label = { Text("Book title") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = customAuthor,
            onValueChange = { customAuthor = it },
            label = { Text("Author (optional)") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = customDate,
            onValueChange = { customDate = it },
            label = { Text("Date") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = options.showBookplate,
                onClick = { changeOptions(options.copy(showBookplate = !options.showBookplate)) },
                label = { Text("Bookplate & 夜读 seal") },
                showCheckmark = true,
            )
            FilterChip(
                selected = options.showAuthor,
                onClick = { changeOptions(options.copy(showAuthor = !options.showAuthor)) },
                label = { Text("Author") },
                showCheckmark = true,
            )
            FilterChip(
                selected = options.showChapter,
                onClick = { changeOptions(options.copy(showChapter = !options.showChapter)) },
                label = { Text("Chapter") },
                showCheckmark = true,
            )
            FilterChip(
                selected = options.showDate,
                onClick = { changeOptions(options.copy(showDate = !options.showDate)) },
                label = { Text("Date") },
                showCheckmark = true,
            )
        }
        AnalysisChoices("Text direction", QuoteDirection.entries.map { it.label }, options.direction.label) { label ->
            changeOptions(options.copy(direction = QuoteDirection.entries.first { it.label == label }))
        }

        if (!BuildConfig.EREADER_BUILD) {
            // All built-in themes + saved custom themes + Reader page
            val themeEntries: List<Pair<String, String?>> = buildList {
                add("Reader page" to null)
                for (t in ReaderTheme.builtIn) add(t.title to t.id)
                for (s in savedThemes) add("${s.name} (saved)" to "saved:${s.name}")
            }
            val selectedThemeLabel = themeEntries.firstOrNull { it.second == options.themeId }?.first ?: "Reader page"
            YeduDropdown(
                label = "Card theme",
                options = themeEntries.map { it.first },
                selected = selectedThemeLabel,
                onSelect = { label ->
                    val id = themeEntries.firstOrNull { it.first == label }?.second
                    changeOptions(options.copy(themeId = id))
                },
            )
        }

        val scriptFonts = installedFonts
            .filter { fitsLanguage(it.info, book.language) }
            .sortedBy { it.source.ordinal }
        val quoteFontEntries: List<Pair<String, String?>> = buildList {
            add("Reader font" to null)
            add("Serif (slot)" to "serif")
            add("Sans serif (slot)" to "sans")
            for (f in scriptFonts) add(f.name to f.name)
        }
        val selectedQuoteFontLabel = quoteFontEntries.firstOrNull { it.second == options.quoteFontFamily }?.first ?: "Reader font"
        YeduDropdown(
            label = "Quote font",
            options = quoteFontEntries.map { it.first },
            selected = selectedQuoteFontLabel,
            onSelect = { label ->
                val fam = quoteFontEntries.firstOrNull { it.first == label }?.second
                changeOptions(options.copy(quoteFontFamily = fam))
            },
        )

        val titleFontEntries: List<Pair<String, String?>> = buildList {
            add("Default (WenKai / Serif)" to null)
            add("Same as quote" to QUOTE_TITLE_SAME_AS_QUOTE)
            add("Serif (slot)" to "serif")
            add("Sans serif (slot)" to "sans")
            for (f in scriptFonts) add(f.name to f.name)
        }
        val selectedTitleFontLabel = titleFontEntries.firstOrNull { it.second == options.titleFontFamily }?.first ?: "Default (WenKai / Serif)"
        YeduDropdown(
            label = "Book title font",
            options = titleFontEntries.map { it.first },
            selected = selectedTitleFontLabel,
            onSelect = { label ->
                val fam = titleFontEntries.firstOrNull { it.first == label }?.second
                changeOptions(options.copy(titleFontFamily = fam))
            },
        )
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

internal fun renderQuoteCardForTest(
    text: String,
    bookTitle: String,
    author: String,
    chapter: String,
    date: String,
    language: BookLanguage,
    layout: QuoteLayout,
    vertical: Boolean,
    palette: YeduPalette,
    showAuthor: Boolean = true,
    showChapter: Boolean = true,
    showDate: Boolean = true,
): Bitmap? {
    val colors = QuoteColors(palette.mantle.toArgb(), palette.text.toArgb(), palette.muted.toArgb(), palette.accentText.toArgb(), palette.border.toArgb())
    val style = QuoteStyle(layout, vertical, colors, ReaderFont.Serif, null, null, showAuthor, showChapter, showDate)
    val tf = ReaderTypefaces.typeface(ReaderFont.Serif, bold = false, language)
    return renderQuote(QuoteCard(text, bookTitle, author, chapter, date, language, style, tf, tf))
}

private fun renderQuote(card: QuoteCard): Bitmap? {
    val style = card.style
    val width = style.layout.width
    val height = style.layout.height
    val margin = 64
    val bodyWidth = width - 2 * margin
    val bodyTop = if (style.vertical) 78 else 126
    val metaLine = io.github.caocaochan.hanstat.readerbridge.quoteFormatMetaLine(
        author = card.author.takeIf { style.showAuthor },
        chapter = card.chapter.takeIf { style.showChapter },
        date = card.date.takeIf { style.showDate },
    )
    val hasMeta = metaLine != null
    val footerLine = height - if (hasMeta) 146 else 110
    val bodyHeight = footerLine - bodyTop - 34
    val locale = Locale.forLanguageTag(card.language.tag)
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        color = style.colors.ink
        typeface = card.quoteTypeface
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
    if (style.showBookplate) {
        val innerFrame = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = style.colors.border
            this.style = Paint.Style.STROKE
            strokeWidth = 1f
            alpha = 130
        }
        canvas.drawRoundRect(40f, 40f, width - 40f, height - 40f, 16f, 16f, innerFrame)
        val tickPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = style.colors.accent
            this.style = Paint.Style.FILL
            alpha = 210
        }
        canvas.drawRect(40f, 40f, 64f, 43f, tickPaint)
        canvas.drawRect(40f, 40f, 43f, 64f, tickPaint)
        canvas.drawRect(width - 64f, height - 43f, width - 40f, height - 40f, tickPaint)
        canvas.drawRect(width - 43f, height - 64f, width - 40f, height - 40f, tickPaint)
    }
    canvas.drawLine(margin.toFloat(), footerLine.toFloat(), width - margin.toFloat(), footerLine.toFloat(), frame)
    if (!style.vertical) {
        paint.color = style.colors.accent
        paint.textSize = 76f
        canvas.drawText("“", margin.toFloat(), 121f, paint)
    }
    canvas.withTranslation(margin.toFloat(), bodyTop.toFloat()) { body(this) }

    paint.color = style.colors.ink
    paint.typeface = card.titleTypeface
    paint.textSize = 34f
    val labelWidth = if (style.showBookplate) (bodyWidth - 96).coerceAtLeast(120) else bodyWidth
    drawImageLabel(canvas, card.book, paint, margin, footerLine + 16, labelWidth)
    if (metaLine != null) {
        paint.color = style.colors.muted
        paint.textSize = 24f
        drawImageLabel(canvas, metaLine, paint, margin, footerLine + 63, labelWidth)
    }
    if (style.showBookplate) {
        val sealPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = style.colors.accent
            this.style = Paint.Style.STROKE
            strokeWidth = 2f
            alpha = 200
        }
        val sealText = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = style.colors.accent
            typeface = card.titleTypeface
            textSize = 22f
            textAlign = Paint.Align.CENTER
            alpha = 210
        }
        val sx = width - margin - 64f
        val sy = footerLine + 24f
        canvas.drawRoundRect(sx, sy, sx + 64f, sy + 36f, 6f, 6f, sealPaint)
        canvas.drawText("夜读", sx + 32f, sy + 26f, sealText)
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
