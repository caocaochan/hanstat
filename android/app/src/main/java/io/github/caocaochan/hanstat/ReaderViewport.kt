package io.github.caocaochan.hanstat

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.Resources
import android.graphics.Canvas
import android.util.Base64
import android.view.ActionMode
import android.view.GestureDetector
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.text.htmlEncode
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ceil

internal data class ReaderPage(
    val firstIndex: Int, val lastIndex: Int, val count: Int, val start: Int, val previous: Int?, val next: Int?,
)

internal data class ViewportSelection(val text: String, val offset: Int, val endOffset: Int)

@Composable
internal fun ReaderViewport(
    language: BookLanguage,
    chapter: ReaderChapter,
    offset: Int,
    match: IntRange?,
    savedHighlights: List<IntRange>,
    spokenHighlight: IntRange?,
    vocabulary: VocabularyOverlay,
    layout: ReaderLayout,
    palette: YeduPalette,
    performance: ReaderPerformance,
    onPage: (ReaderPage) -> Unit,
    onSelection: (ViewportSelection) -> Unit,
    onBlankTap: (() -> Unit)?,
    onPageSwipe: (Boolean) -> Unit,
    modifier: Modifier,
    chapterReady: Boolean = true,
    loading: @Composable () -> Unit = {},
) {
    val assets = LocalContext.current.assets
    val script by produceState<String?>(null, assets) {
        value = withContext(Dispatchers.IO) {
            assets.open("reader-pages.js").bufferedReader().use { it.readText() }
        }
    }
    val pager = script
    val textSize = layout.fontSize.toInt() * LocalDensity.current.fontScale
    val resources = LocalResources.current
    val source = remember(language, chapter, match, textSize, layout, palette) {
        ReaderDocument(language, chapter, match, textSize, layout, palette)
    }
    val prepared by produceState<Pair<ReaderDocument, String>?>(null, source, pager, resources, chapterReady) {
        if (pager == null || !chapterReady) return@produceState
        val illustration = source.chapter.source?.illustration ?: source.chapter.fullPageIllustration?.let {
            withContext(Dispatchers.IO) { resources.encodeIllustration(it) }
        }
        val html = withContext(Dispatchers.Default) {
            readerHtml(source.language, source.chapter, source.match, source.textSize, source.layout, source.palette, pager, illustration)
        }
        value = source to html
    }
    val html = prepared?.takeIf { chapterReady && it.first == source }?.second
    Box(modifier) {
        AndroidView(
            factory = ::ChapterWebView,
            modifier = Modifier.fillMaxSize(),
            onRelease = { it.destroy() },
            update = { view ->
                view.onPage = onPage
                view.onSelection = onSelection
                view.onBlankTap = onBlankTap
                view.onPageSwipe = onPageSwipe
                view.performance = performance
                view.setBackgroundColor(palette.base.toArgb())
                if (html != null) view.show(html, offset, savedHighlights, spokenHighlight, vocabulary)
                else view.pausePage()
            },
        )
        if (html == null) Box(Modifier.matchParentSize().background(palette.base)) { loading() }
    }
}

private data class ReaderDocument(
    val language: BookLanguage,
    val chapter: ReaderChapter,
    val match: IntRange?,
    val textSize: Float,
    val layout: ReaderLayout,
    val palette: YeduPalette,
)

// Resources.openRawResource also accepts file-backed drawables such as the shared WebP artwork.
@SuppressLint("ResourceType")
private fun Resources.encodeIllustration(illustration: ReaderIllustration): String =
    openRawResource(illustration.drawable).use { Base64.encodeToString(it.readBytes(), Base64.NO_WRAP) }

private const val SelectionToolsId = 0x5901

@SuppressLint("SetJavaScriptEnabled")
private class ChapterWebView(context: Context) : WebView(context) {
    var onPage: (ReaderPage) -> Unit = {}
    var onSelection: (ViewportSelection) -> Unit = {}
    var onBlankTap: (() -> Unit)? = null
    var onPageSwipe: (Boolean) -> Unit = {}
    var performance: ReaderPerformance? = null
    private var document: String? = null
    private var documentVersion = 0
    private val readerUrl get() = "https://reader.yedu.invalid/$documentVersion/"
    private var ready = false
    private var presenting = false
    private var offset = 0
    private var savedHighlights = emptyList<IntRange>()
    private var spokenHighlight: IntRange? = null
    private var vocabularyHighlights = VocabularyOverlay()
    private var request = 0
    private var drawnRequest = 0
    private var drawTrace: Int? = null
    private var selectionMode: ActionMode? = null
    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent) = true

        override fun onSingleTapUp(event: MotionEvent): Boolean {
            if (onBlankTap == null || !ready || !presenting || selectionMode != null || width == 0 || height == 0) return false
            val x = event.x / width
            val y = event.y / height
            val version = documentVersion
            evaluateJavascript("isBlankReaderTap($x, $y)") { result ->
                if (ready && presenting && documentVersion == version && result == "true") onBlankTap?.invoke()
            }
            return true
        }

        override fun onFling(start: MotionEvent?, end: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
            if (start == null || !ready || !presenting || selectionMode != null) return false
            val distance = end.x - start.x
            val verticalDistance = abs(end.y - start.y)
            if (abs(distance) < width * 0.16f || abs(distance) < 1.5f * verticalDistance) return false
            onPageSwipe(distance < 0)
            return true
        }
    })

    init {
        // The WebView loads escaped text, the bundled reader script, and local raster art.
        settings.javaScriptEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.blockNetworkLoads = true
        settings.textZoom = 100
        isHorizontalScrollBarEnabled = false
        isVerticalScrollBarEnabled = false
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

            override fun onPageFinished(view: WebView, url: String?) {
                if (url == readerUrl) {
                    ready = true
                    showPage()
                    showHighlights()
                }
            }
        }
    }

    fun show(html: String, sourceOffset: Int, highlights: List<IntRange>, spoken: IntRange?, vocabulary: VocabularyOverlay) {
        val resumed = !presenting
        presenting = true
        val moved = offset != sourceOffset
        val highlightsChanged = savedHighlights != highlights || spokenHighlight != spoken || vocabularyHighlights != vocabulary
        offset = sourceOffset
        savedHighlights = highlights
        spokenHighlight = spoken
        vocabularyHighlights = vocabulary
        if (document != html) {
            selectionMode?.finish()
            ready = false
            document = html
            documentVersion++
            loadDataWithBaseURL(readerUrl, html, "text/html", "UTF-8", null)
        } else {
            if (moved || resumed) {
                selectionMode?.finish()
                showPage()
            }
            if (highlightsChanged || resumed) showHighlights()
        }
    }

    fun pausePage() {
        if (!presenting) return
        presenting = false
        request++
        selectionMode?.finish()
    }

    private fun showHighlights() {
        if (!ready) return
        val saved = savedHighlights.toReaderRanges()
        val spoken = listOfNotNull(spokenHighlight).toReaderRanges()
        val vocabulary = vocabularyHighlights.ranges.entries.joinToString(prefix = "{", postfix = "}") { (kind, spans) ->
            "\"${kind.wireName}\":${spans.toReaderRanges()}"
        }
        evaluateJavascript("showReaderHighlights($saved,$spoken,\"${vocabularyHighlights.decoration.wireName}\",$vocabulary)", null)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        postOnAnimation { showPage() }
    }

    // WebView handles text clicks. The reader exposes the fullscreen action through Compose semantics.
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!presenting) return false
        gestures.onTouchEvent(event)
        return super.onTouchEvent(event)
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        drawTrace?.let { trace ->
            if (presenting && drawnRequest == request) performance?.finish(trace)
            drawTrace = null
        }
    }

    private fun showPage() {
        if (!ready || !presenting || width == 0 || height == 0) return
        val current = ++request
        val trace = performance?.pendingId
        evaluateJavascript("showReaderPage($offset)") { result ->
            if (!ready || !presenting || request != current || result == null || result == "null") return@evaluateJavascript
            val page = JSONArray(result)
            onPage(ReaderPage(
                firstIndex = page.getInt(0),
                lastIndex = page.getInt(1),
                count = page.getInt(2),
                start = page.getInt(3),
                previous = page.optInt(4, -1).takeIf { it >= 0 },
                next = page.optInt(5, -1).takeIf { it >= 0 },
            ))
            if (trace != null) {
                postVisualStateCallback(current.toLong(), object : VisualStateCallback() {
                    override fun onComplete(requestId: Long) {
                        if (current != request || !presenting) return
                        drawnRequest = current
                        drawTrace = trace
                        invalidate()
                    }
                })
            }
        }
    }

    override fun startActionMode(callback: ActionMode.Callback, type: Int): ActionMode? {
        if (type != ActionMode.TYPE_FLOATING || callback !is ActionMode.Callback2) {
            return super.startActionMode(callback, type)
        }
        return super.startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                if (!callback.onCreateActionMode(mode, menu)) return false
                selectionMode = mode
                addSelectionTools(menu)
                return true
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
                val changed = callback.onPrepareActionMode(mode, menu)
                return addSelectionTools(menu) || changed
            }

            override fun onGetContentRect(mode: ActionMode, view: android.view.View, outRect: android.graphics.Rect) {
                callback.onGetContentRect(mode, view, outRect)
            }

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                if (item.itemId != SelectionToolsId) return callback.onActionItemClicked(mode, item)
                val version = documentVersion
                evaluateJavascript("readerSelection()") { result ->
                    if (selectionMode != mode || documentVersion != version) return@evaluateJavascript
                    mode.finish()
                    if (result == null || result == "null") return@evaluateJavascript
                    val selection = JSONArray(result)
                    onSelection(ViewportSelection(selection.getString(0).trim(), selection.getInt(1), selection.getInt(2)))
                }
                return true
            }

            override fun onDestroyActionMode(mode: ActionMode) {
                if (selectionMode == mode) selectionMode = null
                callback.onDestroyActionMode(mode)
            }
        }, type)
    }

    private fun addSelectionTools(menu: Menu): Boolean {
        if (menu.findItem(SelectionToolsId) != null) return false
        menu.add(Menu.NONE, SelectionToolsId, Menu.NONE, "Yedu tools").setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
        return true
    }
}

private fun List<IntRange>.toReaderRanges(): String =
    joinToString(prefix = "[", postfix = "]") { "[${it.first},${it.last + 1}]" }

private fun readerHtml(
    language: BookLanguage, chapter: ReaderChapter, match: IntRange?,
    fontSize: Float, layout: ReaderLayout,
    palette: YeduPalette, script: String, image: String?,
): String {
    val illustration = chapter.fullPageIllustration != null || chapter.source?.illustration != null
    val viewportClass = when {
        illustration -> "illustration"
        layout.spread && !layout.vertical -> "spread"
        else -> ""
    }
    val contents = buildString {
        if (illustration) {
            if (image != null) {
                val description = chapter.fullPageIllustration?.description ?: "Illustration"
                append("<img src=\"data:image/webp;base64,$image\" alt=\"${description.htmlEncode()}\">")
            }
        } else {
            if (chapter.source == null || chapter.paragraphs.isEmpty()) append("<h1>${chapter.title.htmlEncode()}</h1>")
            chapter.forEachParagraph { index, start, paragraph ->
                append("<p data-start=\"$start\">")
                val localMatch = match?.let { (it.first - start)..(it.last - start) }
                val readings = if (layout.showRuby) chapter.rubyByParagraph[index].orEmpty() else emptyList()
                appendParagraph(paragraph, localMatch, readings)
                append("</p>")
            }
        }
    }
    val flowClass = if (layout.vertical && !illustration) "vertical" else ""
    val spreadMinWidth = maxOf(720, ceil(32 * fontSize).toInt() + 48 + 2 * layout.margins.horizontal)
    val vocabCss = VocabularyMark.entries.joinToString("\n") { mark ->
        val color = when (mark) {
            VocabularyMark.Unseen -> palette.red
            VocabularyMark.Card -> palette.mauve
            VocabularyMark.Known -> palette.teal
        }
        val rule = "::highlight(${mark.wireName})"
        """
        :root[data-vocabulary-decoration=underline] $rule { text-decoration: underline ${color.cssHexWithAlpha()}; }
        :root[data-vocabulary-decoration=background] $rule { background-color: ${color.copy(alpha = 0.26f).cssHexWithAlpha()}; }
        """.trimIndent()
    }
    return """
        <!doctype html><html lang="${language.tag}"><head><meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <meta http-equiv="Content-Security-Policy"
              content="default-src 'none'; script-src 'nonce-reader'; style-src 'unsafe-inline'; img-src data:">
        <style>
            html, body { height: 100%; margin: 0; overflow: clip; }
            body { background: ${palette.base.cssHex()}; color: ${palette.text.cssHex()}; }
            #viewport { position: fixed; inset: ${layout.margins.vertical}px ${layout.margins.horizontal}px;
                        max-width: 46rem; margin-inline: auto; overflow: clip; }
            #flow { width: 100%; height: 100%; column-count: 1; column-fill: auto; column-gap: 48px;
                    font: ${fontSize}px/${layout.spacing.lines} ${layout.font.css}; overflow-wrap: anywhere; }
            @media (min-width: ${spreadMinWidth}px) {
                #viewport.spread { max-width: 86rem; }
                .spread #flow { column-count: 2; }
            }
            .illustration #flow { column-count: auto; }
            .illustration img { display: block; width: 100%; height: 100%; object-fit: contain; }
            .vertical { writing-mode: vertical-rl; }
            h1 { font-size: .73em; color: ${palette.muted.cssHex()}; margin: 0; font-weight: normal;
                 margin-block-end: 1.15em; break-after: avoid; }
            p { margin: 0; margin-block-end: ${layout.spacing.paragraphs}em; text-indent: 2em; }
            rt { font-size: .54em; color: ${palette.muted.cssHex()}; -webkit-user-select: none; user-select: none; }
            mark { color: ${palette.text.cssHex()}; background: ${palette.accent.copy(alpha = 0.28f).cssHexWithAlpha()}; }
            ::highlight(saved-passages) { background-color: ${palette.teal.copy(alpha = 0.28f).cssHexWithAlpha()}; }
            ::highlight(spoken-sentence) { background-color: ${palette.mauve.copy(alpha = 0.34f).cssHexWithAlpha()}; }
            $vocabCss
        </style></head>
        <body><main id="viewport" class="$viewportClass"><article id="flow" class="$flowClass">
        $contents</article></main>
        <script nonce="reader">$script</script></body></html>
    """.trimIndent()
}

private fun StringBuilder.appendParagraph(paragraph: String, match: IntRange?, readings: List<ReaderRuby>) {
    val annotations = readings.mapNotNull { reading ->
        (reading.offset ?: paragraph.indexOf(reading.base)).takeIf { it >= 0 }?.let { it to reading }
    }.sortedBy { it.first }
    var cursor = 0
    for ((start, reading) in annotations) {
        if (start < cursor) continue
        appendWithHighlight(paragraph, cursor, start, match)
        val end = start + reading.base.length
        append("<ruby>")
        appendWithHighlight(paragraph, start, end, match)
        append("<rt>${reading.reading.htmlEncode()}</rt></ruby>")
        cursor = end
    }
    appendWithHighlight(paragraph, cursor, paragraph.length, match)
}

private fun StringBuilder.appendWithHighlight(text: String, start: Int, end: Int, match: IntRange?) {
    val first = match?.first?.coerceIn(start, end) ?: end
    val after = match?.let { (it.last + 1).coerceIn(start, end) } ?: end
    append(text.substring(start, first).htmlEncode())
    if (first < after) {
        append("<mark>${text.substring(first, after).htmlEncode()}</mark>")
    }
    append(text.substring(after, end).htmlEncode())
}

private fun Color.cssHex(): String = String.format(Locale.ROOT, "#%06x", toArgb() and 0xffffff)

private fun Color.cssHexWithAlpha(): String {
    val argb = toArgb()
    return String.format(Locale.ROOT, "#%06x%02x", argb and 0xffffff, argb ushr 24)
}
