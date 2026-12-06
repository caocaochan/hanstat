package io.github.caocaochan.hanstat

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.view.ActionMode
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.viewinterop.AndroidView
import java.util.Locale
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal data class ReaderPage(
    val firstIndex: Int, val lastIndex: Int, val count: Int, val start: Int, val previous: Int?, val next: Int?,
)

internal data class ViewportSelection(val text: String, val offset: Int, val endOffset: Int)

internal class ReaderViewportController {
    internal var view: NativePageView? = null

    fun turnImmediate(offset: Int): Boolean = view?.turnImmediate(offset) == true
}

private object FixtureBitmapCache {
    private val cache = HashMap<Int, Bitmap>()

    fun decode(resources: Resources, drawableRes: Int): Bitmap? {
        synchronized(cache) {
            cache[drawableRes]?.takeIf { !it.isRecycled }?.let { return it }
        }
        val decoded = BitmapFactory.decodeResource(resources, drawableRes) ?: return null
        synchronized(cache) {
            cache[drawableRes] = decoded
        }
        return decoded
    }

    fun get(drawableRes: Int): Bitmap? = synchronized(cache) {
        cache[drawableRes]?.takeIf { !it.isRecycled }
    }
}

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
    controller: ReaderViewportController? = null,
    onPage: (ReaderPage) -> Unit,
    onWordTap: ((ViewportSelection) -> Unit)? = null,
    onSelection: (ViewportSelection) -> Unit,
    onBlankTap: (() -> Unit)?,
    onPageSwipe: (Boolean) -> Unit,
    modifier: Modifier,
    chapterReady: Boolean = true,
    nextChapter: ReaderChapter? = null,
    loading: @Composable () -> Unit = {},
) {
    val density = LocalDensity.current
    val resources = LocalResources.current
    BoxWithConstraints(modifier) {
        val widthPx = constraints.maxWidth
        val heightPx = constraints.maxHeight
        val fullPageDrawable = chapter.fullPageIllustration?.drawable
        val syncBitmap = remember(chapter, fullPageDrawable) {
            chapter.source?.illustration ?: fullPageDrawable?.let { FixtureBitmapCache.get(it) }
        }
        val syncLaidOut = remember(
            chapterReady, language, chapter, syncBitmap, widthPx, heightPx, density.fontScale, layout,
        ) {
            if (!chapterReady || widthPx <= 0 || heightPx <= 0) null
            else if (fullPageDrawable != null && syncBitmap == null) null
            else NativeReaderLayoutEngine.cachedLayout(
                language, chapter, syncBitmap, widthPx, heightPx, density.fontScale, layout,
            )
        }
        val asyncLaidOut by produceState(
            initialValue = syncLaidOut,
            key1 = Triple(chapterReady, chapter, language),
            key2 = Triple(widthPx, heightPx, density.fontScale),
            key3 = layout,
        ) {
            if (!chapterReady || widthPx <= 0 || heightPx <= 0) {
                value = null
                return@produceState
            }
            if (syncLaidOut != null) {
                value = syncLaidOut
                return@produceState
            }
            val fullBitmap = chapter.source?.illustration ?: fullPageDrawable?.let { resId ->
                withContext(Dispatchers.IO) { FixtureBitmapCache.decode(resources, resId) }
            }
            value = withContext(Dispatchers.Default) {
                NativeReaderLayoutEngine.layout(
                    language = language,
                    chapter = chapter,
                    fullPageBitmap = fullBitmap,
                    widthPx = widthPx,
                    heightPx = heightPx,
                    density = density.density,
                    fontScale = density.fontScale,
                    layout = layout,
                )
            }
        }
        val laidOut = syncLaidOut ?: asyncLaidOut
        LaunchedEffect(nextChapter, laidOut, language, widthPx, heightPx, density.fontScale, layout) {
            val next = nextChapter ?: return@LaunchedEffect
            if (laidOut == null || widthPx <= 0 || heightPx <= 0) return@LaunchedEffect
            if (NativeReaderLayoutEngine.cachedLayout(
                    language, next, next.source?.illustration, widthPx, heightPx, density.fontScale, layout,
                ) != null
            ) return@LaunchedEffect
            withContext(Dispatchers.Default) {
                NativeReaderLayoutEngine.layout(
                    language = language,
                    chapter = next,
                    fullPageBitmap = next.source?.illustration,
                    widthPx = widthPx,
                    heightPx = heightPx,
                    density = density.density,
                    fontScale = density.fontScale,
                    layout = layout,
                )
            }
        }
        Box(Modifier.fillMaxSize()) {
            AndroidView(
                factory = { ctx ->
                    NativePageView(ctx).also { controller?.view = it }
                },
                modifier = Modifier.fillMaxSize(),
                onRelease = { view ->
                    if (controller?.view === view) controller.view = null
                    view.release()
                },
                update = { view ->
                    controller?.view = view
                    view.onPage = onPage
                    view.onWordTap = onWordTap
                    view.onSelection = onSelection
                    view.onBlankTap = onBlankTap
                    view.onPageSwipe = onPageSwipe
                    view.performance = performance
                    if (laidOut != null) {
                        view.show(
                            chapter = laidOut,
                            sourceOffset = offset,
                            language = language,
                            font = layout.font,
                            palette = palette,
                            match = match,
                            saved = savedHighlights,
                            spoken = spokenHighlight,
                            vocabulary = vocabulary,
                        )
                    } else {
                        view.pausePage(palette.base.toArgb())
                    }
                },
            )
            if (laidOut == null) Box(Modifier.matchParentSize().background(palette.base)) { loading() }
        }
    }
}

private const val SelectionToolsId = 0x5901

internal class NativePageView(context: Context) : View(context) {
    var onPage: (ReaderPage) -> Unit = {}
    var onWordTap: ((ViewportSelection) -> Unit)? = null
    var onSelection: (ViewportSelection) -> Unit = {}
    var onBlankTap: (() -> Unit)? = null
    var onPageSwipe: (Boolean) -> Unit = {}
    var performance: ReaderPerformance? = null

    private var laidOut: LaidOutChapter? = null
    private var language: BookLanguage = BookLanguage.Simplified
    private var font: ReaderFont = ReaderFont.Serif
    private var palette: YeduPalette? = null
    private var baseArgb: Int = 0xFFFFFFFF.toInt()
    private var textArgb: Int = 0xFF1F1D2E.toInt()
    private var mutedArgb: Int = 0xFF6E6A86.toInt()
    private var borderArgb: Int = 0xFFDFDAD9.toInt()
    private var accentArgb: Int = 0xFF907AA9.toInt()
    private var tealArgb: Int = 0xFF286983.toInt()
    private var mauveArgb: Int = 0xFF907AA9.toInt()
    private var redArgb: Int = 0xFFB4637A.toInt()

    private var presenting = false
    private var offset = 0
    private var pageIndex = 0
    private var lastReportedPage: ReaderPage? = null
    private var matchRange: IntRange? = null
    private var savedHighlights: List<IntRange> = emptyList()
    private var spokenHighlight: IntRange? = null
    private var vocabulary: VocabularyOverlay = VocabularyOverlay()

    private var pendingPerfTrace: Int? = null

    // Active native text selection state (UTF-16 offsets, [selectionStart, selectionEnd)).
    private var selectionStart = -1
    private var selectionEnd = -1
    private var selectionAnchor = -1
    private var dragOriginX = 0f
    private var dragOriginY = 0f
    private var dragMoved = false
    private var dragMode = DragMode.None
    private var selectionMode: ActionMode? = null
    private var appliedLocaleTag: String? = null

    private enum class DragMode { None, Creating, StartHandle, EndHandle }

    private val density = resources.displayMetrics.density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val rubyPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }
    private val rulePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1f * density
    }
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val underlinePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeWidth = 1.8f * density
    }
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val tmpRect = RectF()
    private val handleRadius = 7f * density
    private val handleHitRadius = 26f * density
    private val highlightRadius = 3f * density

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean = true

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            if (!presenting || laidOut == null) return false
            if (hasSelection()) {
                clearSelection()
                return true
            }
            val wordHandler = onWordTap
            if (wordHandler != null) {
                val tapSelection = buildTapLookupSelection(e.x, e.y)
                if (tapSelection != null) {
                    wordHandler.invoke(tapSelection)
                    return true
                }
            }
            val tapHandler = onBlankTap ?: return false
            if (isBlankPoint(e.x, e.y)) {
                tapHandler.invoke()
                return true
            }
            return false
        }

        override fun onFling(e1: MotionEvent?, e2: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
            if (e1 == null || !presenting || laidOut == null || hasSelection()) return false
            val dx = e2.x - e1.x
            val dy = e2.y - e1.y
            if (abs(dx) < width * 0.14f || abs(dx) < 1.35f * abs(dy)) return false
            onPageSwipe(dx < 0)
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (!presenting) return
            val hit = hitTestOffset(e.x, e.y) ?: return
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            val (start, end) = initialSelectionRange(hit)
            selectionAnchor = start
            selectionStart = start
            selectionEnd = end
            dragOriginX = e.x
            dragOriginY = e.y
            dragMoved = false
            dragMode = DragMode.Creating
            selectionMode?.finish()
            invalidate()
        }
    })

    init {
        isFocusable = true
        isClickable = true
    }

    fun turnImmediate(sourceOffset: Int): Boolean {
        val chapter = laidOut ?: return false
        if (!presenting || width == 0 || height == 0) return false
        val nextIndex = chapter.pageIndexForOffset(sourceOffset)
        if (offset == sourceOffset && pageIndex == nextIndex) return false
        offset = sourceOffset
        pageIndex = nextIndex
        clearSelection()
        pendingPerfTrace = performance?.pendingId
        reportPage(chapter)
        invalidate()
        return true
    }

    fun show(
        chapter: LaidOutChapter,
        sourceOffset: Int,
        language: BookLanguage,
        font: ReaderFont,
        palette: YeduPalette,
        match: IntRange?,
        saved: List<IntRange>,
        spoken: IntRange?,
        vocabulary: VocabularyOverlay,
    ) {
        val resumed = !presenting
        presenting = true
        val chapterChanged = laidOut !== chapter
        val moved = offset != sourceOffset
        val styleChanged = this.language != language || this.font != font || this.palette != palette
        val highlightsChanged = matchRange != match || savedHighlights != saved ||
            spokenHighlight != spoken || this.vocabulary != vocabulary

        laidOut = chapter
        offset = sourceOffset
        this.language = language
        this.font = font
        this.palette = palette
        baseArgb = palette.base.toArgb()
        textArgb = palette.text.toArgb()
        mutedArgb = palette.muted.toArgb()
        borderArgb = palette.border.toArgb()
        accentArgb = palette.accent.toArgb()
        tealArgb = palette.teal.toArgb()
        mauveArgb = palette.mauve.toArgb()
        redArgb = palette.red.toArgb()
        matchRange = match
        savedHighlights = saved
        spokenHighlight = spoken
        this.vocabulary = vocabulary
        if (appliedLocaleTag != language.tag) {
            appliedLocaleTag = language.tag
            val loc = Locale.forLanguageTag(language.tag)
            textPaint.textLocale = loc
            rubyPaint.textLocale = loc
        }

        if (chapterChanged || moved || resumed) {
            if (chapterChanged || moved) clearSelection()
            pageIndex = chapter.pageIndexForOffset(sourceOffset)
            performance?.pendingId?.let { pendingPerfTrace = it }
            reportPage(chapter)
            invalidate()
        } else if (styleChanged || highlightsChanged) {
            invalidate()
        }
    }

    fun pausePage(backgroundArgb: Int) {
        baseArgb = backgroundArgb
        if (!presenting && laidOut == null) return
        presenting = false
        laidOut = null
        lastReportedPage = null
        clearSelection()
        invalidate()
    }

    fun release() {
        clearSelection()
        onPage = {}
        onWordTap = null
        onSelection = {}
        onBlankTap = null
        onPageSwipe = {}
        performance = null
        laidOut = null
        presenting = false
    }

    private fun reportPage(chapter: LaidOutChapter) {
        val measured = chapter.readerPageForOffset(offset)
        if (measured != lastReportedPage) {
            lastReportedPage = measured
            onPage(measured)
        }
    }

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        val chapter = laidOut ?: return
        if (!presenting || chapter.pages.isEmpty()) return
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        val sb = StringBuilder()
        for (i in first..last) {
            for (line in chapter.pages[i].lines) {
                if (sb.length >= 1_500) break
                if (sb.isNotEmpty()) sb.append(' ')
                sb.append(line.text)
            }
        }
        info.contentDescription = if (sb.isNotEmpty()) sb.toString() else "Illustration"
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(baseArgb)
        val chapter = laidOut
        if (chapter == null || !presenting || chapter.pages.isEmpty()) return

        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        val vocabRanges = vocabulary.ranges
        val vocabUnderline = vocabulary.decoration == VocabularyDecoration.Underline
        val hasVocab = vocabRanges.isNotEmpty()
        val hasSaved = savedHighlights.isNotEmpty()
        val spoken = spokenHighlight
        val match = matchRange
        val activeSel = hasSelection()

        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val originX = chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap)
            val originY = chapter.marginTop
            canvas.save()
            canvas.translate(originX, originY)

            // 1. Decorations (scene break rules & blockquote bars).
            for (d in page.decorations) {
                if (d.isRule) {
                    rulePaint.color = borderArgb
                    canvas.drawLine(d.left, d.top, d.right, d.bottom, rulePaint)
                } else {
                    fillPaint.color = borderArgb
                    canvas.drawRect(d.left, d.top, d.right, d.bottom, fillPaint)
                }
            }

            // 2. Highlights behind text.
            if (hasVocab || hasSaved || spoken != null || match != null || activeSel) {
                for (line in page.lines) {
                    if (line.utf16End <= line.utf16Start) continue
                    if (hasVocab) {
                        for ((kind, spans) in vocabRanges) {
                            val baseColor = when (kind) {
                                VocabularyMark.Unseen -> redArgb
                                VocabularyMark.Card -> mauveArgb
                                VocabularyMark.Known -> tealArgb
                            }
                            val paint = if (vocabUnderline) {
                                underlinePaint.color = baseColor
                                underlinePaint
                            } else {
                                fillPaint.color = withAlpha(baseColor, 0.26f)
                                fillPaint
                            }
                            for (span in spans) {
                                if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                                drawRangeHighlight(canvas, line, span.first, span.last + 1, paint, vocabUnderline)
                            }
                        }
                    }
                    if (hasSaved) {
                        fillPaint.color = withAlpha(tealArgb, 0.28f)
                        for (span in savedHighlights) {
                            if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                            drawRangeHighlight(canvas, line, span.first, span.last + 1, fillPaint, false)
                        }
                    }
                    if (spoken != null && spoken.last + 1 > line.utf16Start && spoken.first < line.utf16End) {
                        fillPaint.color = withAlpha(mauveArgb, 0.34f)
                        drawRangeHighlight(canvas, line, spoken.first, spoken.last + 1, fillPaint, false)
                    }
                    if (match != null && match.last + 1 > line.utf16Start && match.first < line.utf16End) {
                        fillPaint.color = withAlpha(accentArgb, 0.28f)
                        drawRangeHighlight(canvas, line, match.first, match.last + 1, fillPaint, false)
                    }
                    if (activeSel && selectionEnd > line.utf16Start && selectionStart < line.utf16End) {
                        fillPaint.color = withAlpha(accentArgb, 0.32f)
                        drawRangeHighlight(canvas, line, selectionStart, selectionEnd, fillPaint, false)
                    }
                }
            }

            // 3. Text & Ruby.
            for (line in page.lines) {
                textPaint.textSize = line.fontSize
                textPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, line.bold)
                textPaint.color = if (line.muted) mutedArgb else textArgb
                if (!line.vertical) {
                    textPaint.textAlign = Paint.Align.LEFT
                    canvas.drawText(line.text, line.x, line.baseline, textPaint)
                    if (line.ruby.isNotEmpty()) {
                        rubyPaint.textSize = line.fontSize * 0.50f
                        rubyPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, bold = false)
                        rubyPaint.color = mutedArgb
                        val rubyBaseline = line.baseline - line.fontSize * 0.96f
                        for (run in line.ruby) {
                            val cx = line.x + (line.charOffsets[run.baseStart] + line.charOffsets[run.baseEnd]) * 0.5f
                            canvas.drawText(run.reading, cx, rubyBaseline, rubyPaint)
                        }
                    }
                } else {
                    drawVerticalLine(canvas, line)
                }
            }

            // 4. Illustrations (direct Bitmap blits).
            for (img in page.images) {
                if (!img.bitmap.isRecycled) {
                    canvas.drawBitmap(img.bitmap, null, img.dest, bitmapPaint)
                }
            }

            canvas.restore()
        }

        // 5. Selection handles (in view coordinates).
        if (activeSel) {
            fillPaint.color = accentArgb
            handlePosition(chapter, selectionStart, isEnd = false)?.let { (hx, hy) ->
                canvas.drawCircle(hx, hy, handleRadius, fillPaint)
            }
            handlePosition(chapter, selectionEnd, isEnd = true)?.let { (hx, hy) ->
                canvas.drawCircle(hx, hy, handleRadius, fillPaint)
            }
        }

        pendingPerfTrace?.let { trace ->
            pendingPerfTrace = null
            performance?.finish(trace)
        }
    }

    private fun drawVerticalLine(canvas: Canvas, line: NativeTextLine) {
        textPaint.textAlign = Paint.Align.CENTER
        val fm = textPaint.fontMetrics
        val centerOffset = -(fm.ascent + fm.descent) * 0.5f
        val text = line.text
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            val len = Character.charCount(cp)
            val top = line.y + line.charOffsets[i]
            val bot = line.y + line.charOffsets[i + len]
            val midY = (top + bot) * 0.5f
            when {
                shouldRotateVertical(cp) -> {
                    canvas.save()
                    canvas.translate(line.x, midY)
                    canvas.rotate(90f)
                    canvas.drawText(text, i, i + len, 0f, centerOffset, textPaint)
                    canvas.restore()
                }
                isCornerPunctuation(cp) -> {
                    canvas.drawText(
                        text, i, i + len,
                        line.x + line.fontSize * 0.28f,
                        midY + centerOffset - line.fontSize * 0.24f,
                        textPaint,
                    )
                }
                else -> {
                    canvas.drawText(text, i, i + len, line.x, midY + centerOffset, textPaint)
                }
            }
            i += len
        }
        if (line.ruby.isNotEmpty()) {
            rubyPaint.textSize = line.fontSize * 0.44f
            rubyPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, bold = false)
            rubyPaint.color = mutedArgb
            val rfm = rubyPaint.fontMetrics
            val rCenter = -(rfm.ascent + rfm.descent) * 0.5f
            val rx = line.x + line.fontSize * 0.66f
            for (run in line.ruby) {
                val baseTop = line.y + line.charOffsets[run.baseStart]
                val baseBot = line.y + line.charOffsets[run.baseEnd]
                val reading = run.reading
                if (reading.isEmpty()) continue
                val step = max(rubyPaint.textSize * 0.95f, (baseBot - baseTop) / reading.length)
                var ry = baseTop + step * 0.5f
                var j = 0
                while (j < reading.length) {
                    val rcp = reading.codePointAt(j)
                    val rlen = Character.charCount(rcp)
                    if (shouldRotateVertical(rcp)) {
                        canvas.save()
                        canvas.translate(rx, ry)
                        canvas.rotate(90f)
                        canvas.drawText(reading, j, j + rlen, 0f, rCenter, rubyPaint)
                        canvas.restore()
                    } else {
                        canvas.drawText(reading, j, j + rlen, rx, ry + rCenter, rubyPaint)
                    }
                    ry += step
                    j += rlen
                }
            }
        }
    }

    private fun drawRangeHighlight(
        canvas: Canvas,
        line: NativeTextLine,
        rangeStart: Int,
        rangeEnd: Int,
        paint: Paint,
        underline: Boolean,
    ) {
        val localStart = (rangeStart - line.utf16Start).coerceIn(0, line.text.length)
        val localEnd = (rangeEnd - line.utf16Start).coerceIn(localStart, line.text.length)
        if (localEnd <= localStart) return
        if (!line.vertical) {
            val left = line.x + line.charOffsets[localStart]
            val right = line.x + line.charOffsets[localEnd]
            if (underline) {
                val uy = line.baseline + line.fontSize * 0.16f
                canvas.drawLine(left, uy, right, uy, paint)
            } else {
                tmpRect.set(left, line.baseline - line.fontSize * 0.92f, right, line.baseline + line.fontSize * 0.24f)
                canvas.drawRoundRect(tmpRect, highlightRadius, highlightRadius, paint)
            }
        } else {
            val top = line.y + line.charOffsets[localStart]
            val bot = line.y + line.charOffsets[localEnd]
            if (underline) {
                val ux = line.x - line.fontSize * 0.56f
                canvas.drawLine(ux, top, ux, bot, paint)
            } else {
                tmpRect.set(line.x - line.fontSize * 0.52f, top, line.x + line.fontSize * 0.52f, bot)
                canvas.drawRoundRect(tmpRect, highlightRadius, highlightRadius, paint)
            }
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!presenting || laidOut == null) return false
        val chapter = laidOut ?: return false

        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (hasSelection()) {
                    val startPos = handlePosition(chapter, selectionStart, isEnd = false)
                    val endPos = handlePosition(chapter, selectionEnd, isEnd = true)
                    val dStart = startPos?.let { hypot(event.x - it.first, event.y - it.second) } ?: Float.MAX_VALUE
                    val dEnd = endPos?.let { hypot(event.x - it.first, event.y - it.second) } ?: Float.MAX_VALUE
                    when {
                        dStart <= handleHitRadius && dStart <= dEnd -> {
                            dragMode = DragMode.StartHandle
                            selectionMode?.finish()
                            return true
                        }
                        dEnd <= handleHitRadius -> {
                            dragMode = DragMode.EndHandle
                            selectionMode?.finish()
                            return true
                        }
                    }
                }
            }
            MotionEvent.ACTION_MOVE -> {
                if (dragMode != DragMode.None) {
                    if (dragMode == DragMode.Creating && !dragMoved) {
                        if (hypot(event.x - dragOriginX, event.y - dragOriginY) < touchSlop) {
                            return true
                        }
                        dragMoved = true
                    }
                    val hit = hitTestOffset(event.x, event.y)
                    if (hit != null) {
                        updateDragSelection(chapter, hit)
                        invalidate()
                    }
                    return true
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (dragMode != DragMode.None) {
                    val finished = event.actionMasked == MotionEvent.ACTION_UP && hasSelection()
                    val s = selectionStart
                    val e = selectionEnd
                    dragMode = DragMode.None
                    if (finished) {
                        val selected = chapter.textBetween(s, e).trim()
                        clearSelection()
                        if (selected.isNotEmpty()) {
                            onSelection(ViewportSelection(selected, s, e))
                        }
                    } else {
                        clearSelection()
                    }
                    return true
                }
            }
        }
        return gestures.onTouchEvent(event) || super.onTouchEvent(event)
    }

    private fun updateDragSelection(chapter: LaidOutChapter, hit: Int) {
        val next = advanceCodePoint(chapter, hit)
        when (dragMode) {
            DragMode.Creating -> {
                if (hit >= selectionAnchor) {
                    selectionStart = selectionAnchor
                    selectionEnd = max(next, selectionAnchor + 1)
                } else {
                    selectionStart = hit
                    selectionEnd = max(advanceCodePoint(chapter, selectionAnchor), hit + 1)
                }
            }
            DragMode.StartHandle -> {
                if (hit < selectionEnd) {
                    selectionStart = hit
                } else {
                    selectionStart = selectionEnd
                    selectionEnd = next
                    dragMode = DragMode.EndHandle
                }
            }
            DragMode.EndHandle -> {
                if (next > selectionStart) {
                    selectionEnd = next
                } else {
                    selectionEnd = selectionStart
                    selectionStart = hit
                    dragMode = DragMode.StartHandle
                }
            }
            DragMode.None -> Unit
        }
    }

    private fun hasSelection(): Boolean = selectionStart >= 0 && selectionEnd > selectionStart

    private fun clearSelection() {
        selectionMode?.finish()
        selectionMode = null
        dragMode = DragMode.None
        if (selectionStart != -1 || selectionEnd != -1) {
            selectionStart = -1
            selectionEnd = -1
            selectionAnchor = -1
            invalidate()
        }
    }

    private fun showSelectionActionMode() {
        val chapter = laidOut ?: return
        if (!hasSelection()) return
        selectionMode?.finish()
        selectionMode = startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                menu.add(Menu.NONE, SelectionToolsId, 0, "Yedu tools")
                    .setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
                menu.add(Menu.NONE, android.R.id.copy, 1, android.R.string.copy)
                    .setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
                menu.add(Menu.NONE, android.R.id.selectAll, 2, android.R.string.selectAll)
                    .setShowAsAction(MenuItem.SHOW_AS_ACTION_NEVER)
                return true
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean = false

            override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
                val bounds = selectionBoundsRect(chapter)
                if (bounds != null) {
                    outRect.set(bounds)
                } else {
                    outRect.set(width / 2 - 40, height / 2 - 40, width / 2 + 40, height / 2 + 40)
                }
            }

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                val selected = chapter.textBetween(selectionStart, selectionEnd).trim()
                return when (item.itemId) {
                    SelectionToolsId -> {
                        val s = selectionStart
                        val e = selectionEnd
                        clearSelection()
                        if (selected.isNotEmpty()) {
                            onSelection(ViewportSelection(selected, s, e))
                        }
                        true
                    }
                    android.R.id.copy -> {
                        if (selected.isNotEmpty()) {
                            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                            clipboard?.setPrimaryClip(ClipData.newPlainText("Yedu", selected))
                        }
                        clearSelection()
                        true
                    }
                    android.R.id.selectAll -> {
                        selectVisiblePage(chapter)
                        mode.invalidateContentRect()
                        invalidate()
                        true
                    }
                    else -> false
                }
            }

            override fun onDestroyActionMode(mode: ActionMode) {
                if (selectionMode === mode) {
                    selectionMode = null
                    if (dragMode == DragMode.None && (selectionStart != -1 || selectionEnd != -1)) {
                        selectionStart = -1
                        selectionEnd = -1
                        selectionAnchor = -1
                        invalidate()
                    }
                }
            }
        }, ActionMode.TYPE_FLOATING)
    }

    private fun selectVisiblePage(chapter: LaidOutChapter) {
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        var minStart = Int.MAX_VALUE
        var maxEnd = -1
        for (i in first..last) {
            for (line in chapter.pages[i].lines) {
                if (line.utf16End <= line.utf16Start) continue
                if (line.utf16Start < minStart) minStart = line.utf16Start
                if (line.utf16End > maxEnd) maxEnd = line.utf16End
            }
        }
        if (maxEnd > minStart) {
            selectionStart = minStart
            selectionEnd = maxEnd
        }
    }

    private fun buildTapLookupSelection(viewX: Float, viewY: Float): ViewportSelection? {
        val chapter = laidOut ?: return null
        val pad = 5f * density
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val lx = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val ly = viewY - chapter.marginTop
            for (line in page.lines) {
                if (line.utf16End <= line.utf16Start || line.text.isEmpty()) continue
                val hit = if (!line.vertical) {
                    lx in (line.x - pad)..(line.x + line.width + pad) &&
                        ly in (line.y - pad)..(line.y + line.height + pad)
                } else {
                    val half = line.fontSize * 0.58f
                    lx in (line.x - half - pad)..(line.x + half + pad) &&
                        ly in (line.y - pad)..(line.y + line.height + pad)
                }
                if (!hit) continue
                val axisPos = if (!line.vertical) (lx - line.x) else (ly - line.y)
                val idx = findCharIndex(line.charOffsets, line.text, axisPos)
                val cp = line.text.codePointAt(idx)
                // For ASCII/Hangul words, start from the start of the word; for CJK start at tapped char.
                val startOffset = if (isWordToken(cp)) {
                    var s = idx
                    while (s > 0) {
                        val prev = line.text.codePointBefore(s)
                        if (!isWordToken(prev)) break
                        s -= Character.charCount(prev)
                    }
                    line.utf16Start + s
                } else {
                    line.utf16Start + idx
                }
                val endCap = startOffset + 16
                val raw = chapter.textBetween(startOffset, endCap).substringBefore('\n').trim()
                if (raw.isEmpty()) return null
                return ViewportSelection(raw, startOffset, startOffset + raw.length)
            }
        }
        return null
    }

    private fun isBlankPoint(viewX: Float, viewY: Float): Boolean {
        val chapter = laidOut ?: return true
        val pad = 6f * density
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val lx = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val ly = viewY - chapter.marginTop
            for (img in page.images) {
                if (lx in (img.dest.left - pad)..(img.dest.right + pad) &&
                    ly in (img.dest.top - pad)..(img.dest.bottom + pad)
                ) return false
            }
            for (line in page.lines) {
                if (!line.vertical) {
                    if (lx in (line.x - pad)..(line.x + line.width + pad) &&
                        ly in (line.y - pad)..(line.y + line.height + pad)
                    ) return false
                } else {
                    val half = line.fontSize * 0.58f
                    if (lx in (line.x - half - pad)..(line.x + half + pad) &&
                        ly in (line.y - pad)..(line.y + line.height + pad)
                    ) return false
                }
            }
        }
        return true
    }

    private fun hitTestOffset(viewX: Float, viewY: Float): Int? {
        val chapter = laidOut ?: return null
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        var bestLine: NativeTextLine? = null
        var bestLocalX = 0f
        var bestLocalY = 0f
        var bestDist = Float.MAX_VALUE

        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val lx = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val ly = viewY - chapter.marginTop
            for (line in page.lines) {
                if (line.utf16End <= line.utf16Start || line.text.isEmpty()) continue
                val dist = if (!line.vertical) {
                    val dx = when {
                        lx < line.x -> line.x - lx
                        lx > line.x + line.width -> lx - (line.x + line.width)
                        else -> 0f
                    }
                    val dy = when {
                        ly < line.y -> line.y - ly
                        ly > line.y + line.height -> ly - (line.y + line.height)
                        else -> 0f
                    }
                    hypot(dx, dy * 1.4f)
                } else {
                    val half = line.fontSize * 0.6f
                    val dx = when {
                        lx < line.x - half -> (line.x - half) - lx
                        lx > line.x + half -> lx - (line.x + half)
                        else -> 0f
                    }
                    val dy = when {
                        ly < line.y -> line.y - ly
                        ly > line.y + line.height -> ly - (line.y + line.height)
                        else -> 0f
                    }
                    hypot(dx * 1.4f, dy)
                }
                if (dist < bestDist) {
                    bestDist = dist
                    bestLine = line
                    bestLocalX = lx
                    bestLocalY = ly
                }
            }
        }
        val line = bestLine ?: return null
        if (bestDist > line.fontSize * 2.4f) return null
        val axisPos = if (!line.vertical) (bestLocalX - line.x) else (bestLocalY - line.y)
        val idx = findCharIndex(line.charOffsets, line.text, axisPos)
        return line.utf16Start + idx
    }

    private fun findCharIndex(offsets: FloatArray, text: String, pos: Float): Int {
        if (text.isEmpty()) return 0
        if (pos <= 0f) return 0
        var best = 0
        var i = 0
        while (i < text.length) {
            val len = Character.charCount(text.codePointAt(i))
            val mid = (offsets[i] + offsets[i + len]) * 0.5f
            if (pos < mid) return i
            best = i
            i += len
        }
        return best
    }

    private fun initialSelectionRange(hitOffset: Int): Pair<Int, Int> {
        val chapter = laidOut ?: return hitOffset to (hitOffset + 1)
        val line = findLineForOffset(chapter, hitOffset) ?: return hitOffset to (hitOffset + 1)
        val idx = (hitOffset - line.utf16Start).coerceIn(0, (line.text.length - 1).coerceAtLeast(0))
        val cp = line.text.codePointAt(idx)
        val cpLen = Character.charCount(cp)
        // Expand ASCII/Hangul word tokens; for CJK take up to 2 contiguous ideographs for quick lookup.
        if (isWordToken(cp)) {
            var s = idx
            while (s > 0) {
                val prev = line.text.codePointBefore(s)
                if (!isWordToken(prev)) break
                s -= Character.charCount(prev)
            }
            var e = idx + cpLen
            while (e < line.text.length) {
                val next = line.text.codePointAt(e)
                if (!isWordToken(next)) break
                e += Character.charCount(next)
            }
            return (line.utf16Start + s) to (line.utf16Start + e)
        }
        if (isHanOrKana(cp) && idx + cpLen < line.text.length) {
            val nextCp = line.text.codePointAt(idx + cpLen)
            if (isHanOrKana(nextCp)) {
                return (line.utf16Start + idx) to (line.utf16Start + idx + cpLen + Character.charCount(nextCp))
            }
        }
        return (line.utf16Start + idx) to (line.utf16Start + idx + cpLen)
    }

    private fun advanceCodePoint(chapter: LaidOutChapter, utf16Offset: Int): Int {
        val line = findLineForOffset(chapter, utf16Offset) ?: return utf16Offset + 1
        val idx = (utf16Offset - line.utf16Start).coerceIn(0, line.text.length)
        if (idx >= line.text.length) return line.utf16End
        return line.utf16Start + idx + Character.charCount(line.text.codePointAt(idx))
    }

    private fun findLineForOffset(chapter: LaidOutChapter, utf16Offset: Int): NativeTextLine? {
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (i in first..last) {
            for (line in chapter.pages[i].lines) {
                if (utf16Offset >= line.utf16Start && utf16Offset < line.utf16End) return line
            }
        }
        return null
    }

    private fun handlePosition(chapter: LaidOutChapter, utf16Offset: Int, isEnd: Boolean): Pair<Float, Float>? {
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (slot in 0..(last - first)) {
            val originX = chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap)
            val originY = chapter.marginTop
            for (line in chapter.pages[first + slot].lines) {
                if (line.utf16End <= line.utf16Start) continue
                val matches = if (isEnd) {
                    utf16Offset > line.utf16Start && utf16Offset <= line.utf16End
                } else {
                    utf16Offset >= line.utf16Start && utf16Offset < line.utf16End
                }
                if (!matches) continue
                val idx = (utf16Offset - line.utf16Start).coerceIn(0, line.text.length)
                return if (!line.vertical) {
                    (originX + line.x + line.charOffsets[idx]) to (originY + line.baseline + line.fontSize * 0.30f)
                } else {
                    (originX + line.x) to (originY + line.y + line.charOffsets[idx])
                }
            }
        }
        return null
    }

    private fun selectionBoundsRect(chapter: LaidOutChapter): Rect? {
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        var left = Float.MAX_VALUE
        var top = Float.MAX_VALUE
        var right = -Float.MAX_VALUE
        var bottom = -Float.MAX_VALUE
        for (slot in 0..(last - first)) {
            val originX = chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap)
            val originY = chapter.marginTop
            for (line in chapter.pages[first + slot].lines) {
                if (line.utf16End <= selectionStart || line.utf16Start >= selectionEnd) continue
                val s = (selectionStart - line.utf16Start).coerceIn(0, line.text.length)
                val e = (selectionEnd - line.utf16Start).coerceIn(s, line.text.length)
                if (e <= s) continue
                if (!line.vertical) {
                    left = min(left, originX + line.x + line.charOffsets[s])
                    right = max(right, originX + line.x + line.charOffsets[e])
                    top = min(top, originY + line.baseline - line.fontSize)
                    bottom = max(bottom, originY + line.baseline + line.fontSize * 0.25f)
                } else {
                    left = min(left, originX + line.x - line.fontSize * 0.55f)
                    right = max(right, originX + line.x + line.fontSize * 0.55f)
                    top = min(top, originY + line.y + line.charOffsets[s])
                    bottom = max(bottom, originY + line.y + line.charOffsets[e])
                }
            }
        }
        if (left >= right || top >= bottom) return null
        return Rect(left.toInt(), top.toInt(), right.toInt(), bottom.toInt())
    }

    companion object {
        private fun withAlpha(argb: Int, alphaFraction: Float): Int {
            val a = (alphaFraction.coerceIn(0f, 1f) * 255f).toInt()
            return (a shl 24) or (argb and 0x00FFFFFF)
        }

        private fun isWordToken(cp: Int): Boolean =
            cp in 'a'.code..'z'.code || cp in 'A'.code..'Z'.code || cp in '0'.code..'9'.code ||
                cp in 0xAC00..0xD7A3 || cp in 0x1100..0x11FF || cp in 0x3130..0x318F

        private fun isHanOrKana(cp: Int): Boolean =
            cp in 0x4E00..0x9FFF || cp in 0x3400..0x4DBF || cp in 0x20000..0x2EBEF ||
                cp in 0x3040..0x30FF

        private fun shouldRotateVertical(cp: Int): Boolean =
            cp in 0x21..0x7E || cp == '「'.code || cp == '」'.code || cp == '『'.code || cp == '』'.code ||
                cp == '（'.code || cp == '）'.code || cp == '【'.code || cp == '】'.code ||
                cp == '《'.code || cp == '》'.code || cp == '〈'.code || cp == '〉'.code ||
                cp == '〔'.code || cp == '〕'.code || cp == '—'.code || cp == '…'.code ||
                cp == '－'.code || cp == '～'.code || cp == '–'.code

        private fun isCornerPunctuation(cp: Int): Boolean =
            cp == '，'.code || cp == '。'.code || cp == '、'.code || cp == '：'.code || cp == '；'.code
    }
}
