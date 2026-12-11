package io.github.caocaochan.hanstat

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.RenderNode
import android.graphics.Typeface
import android.os.SystemClock
import android.view.ActionMode
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.OverScroller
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
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.viewinterop.AndroidView
import java.util.Locale
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal data class ReaderPage(
    val firstIndex: Int, val lastIndex: Int, val count: Int, val start: Int, val previous: Int?, val next: Int?,
)

internal data class ReaderScrollProgress(
    val topOffset: Int,
    val bottomOffset: Int,
    val chapterFraction: Float,
    val atBottom: Boolean,
    val settled: Boolean,
    val isUserScroll: Boolean,
)

internal data class ViewportSelection(
    val text: String,
    val offset: Int,
    val endOffset: Int,
    /** A tapped word's top and bottom on screen (window px), so the popup can stay off it. */
    val wordTop: Float = Float.NaN,
    val wordBottom: Float = Float.NaN,
)

internal class ReaderViewportController {
    internal var view: NativePageView? = null

    fun turnImmediate(offset: Int): Boolean = view?.turnImmediate(offset) == true

    fun scrollByPage(forward: Boolean): Boolean = view?.scrollByPage(forward) == true

    fun currentScrollOffset(): Int? = view?.currentScrollOffset()

    fun currentScrollSnapshot(): ReaderScrollProgress? = view?.currentScrollSnapshot()

    fun currentPageHasIllustration(): Boolean = view?.currentPageHasIllustration() == true

    fun setLookupOverlay(range: IntRange?, covered: Boolean) {
        view?.setLookupOverlay(range, covered)
    }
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
    lookupHighlight: IntRange? = null,
    savedHighlights: List<IntRange>,
    spokenHighlight: IntRange?,
    vocabulary: VocabularyOverlay,
    spoilerRanges: List<IntRange> = emptyList(),
    revealedSpoilers: Set<Int> = emptySet(),
    onToggleSpoiler: ((Int) -> Unit)? = null,
    links: List<ReaderLink> = emptyList(),
    onLinkTap: ((ReaderLink) -> Unit)? = null,
    layout: ReaderLayout,
    palette: YeduPalette,
    performance: ReaderPerformance,
    coveredByLookup: Boolean = false,
    useImperativeLookupOverlay: Boolean = false,
    controller: ReaderViewportController? = null,
    onPage: (ReaderPage) -> Unit,
    onScrollProgress: (ReaderScrollProgress) -> Unit = {},
    onChapterAdvance: (Boolean) -> Unit = {},
    onScrollInteraction: () -> Unit = {},
    lookupPerformance: ReaderPerformance? = null,
    onWordTap: ((ViewportSelection, Int?) -> Unit)? = null,
    onSelection: (ViewportSelection) -> Unit,
    onBlankTap: (() -> Unit)?,
    onPageSwipe: (Boolean) -> Unit,
    onToggleControlsTap: (() -> Unit)? = onBlankTap,
    modifier: Modifier,
    hasPreviousChapter: Boolean = false,
    hasNextChapter: Boolean = false,
    chapterReady: Boolean = true,
    nextChapter: ReaderChapter? = null,
    loading: @Composable () -> Unit = {},
) {
    val density = LocalBaseDensity.current
    val resources = LocalResources.current
    val einkSettings = LocalEInkSettings.current
    NativeReaderLayoutEngine.einkFontWeightBoost = einkSettings.fontWeightBoost
    BoxWithConstraints(modifier.clipToBounds()) {
        val widthPx = constraints.maxWidth
        val heightPx = constraints.maxHeight
        val fullPageDrawable = chapter.fullPageIllustration?.drawable
        val syncBitmap = remember(chapter, fullPageDrawable) {
            chapter.source?.illustration ?: fullPageDrawable?.let { FixtureBitmapCache.get(it) }
        }
        // A new font choice or ink weight boost lays the pages out again.
        val fontKey = "${ReaderTypefaces.key(layout.font, language)}|boost=${einkSettings.fontWeightBoost}"
        val syncLaidOut = remember(
            chapterReady, language, chapter, syncBitmap, widthPx, heightPx, density.fontScale, layout, fontKey,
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
            key3 = layout to fontKey,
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
        LaunchedEffect(nextChapter, laidOut, language, widthPx, heightPx, density.fontScale, layout, fontKey) {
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
                modifier = Modifier.fillMaxSize().clipToBounds(),
                onRelease = { view ->
                    if (controller?.view === view) controller.view = null
                    view.release()
                },
                update = { view ->
                    controller?.view = view
                    if (!useImperativeLookupOverlay) {
                        view.isFocusable = !coveredByLookup
                        view.importantForAccessibility = if (coveredByLookup) {
                            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                        } else {
                            View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
                        }
                    }
                    view.onPage = onPage
                    view.onScrollProgress = onScrollProgress
                    view.onChapterAdvance = onChapterAdvance
                    view.onScrollInteraction = onScrollInteraction
                    view.onWordTap = onWordTap
                    view.onToggleSpoiler = onToggleSpoiler
                    view.onLinkTap = onLinkTap
                    view.lookupPerformance = lookupPerformance
                    view.onSelection = onSelection
                    view.onBlankTap = onBlankTap
                    view.onToggleControlsTap = onToggleControlsTap
                    view.onPageSwipe = onPageSwipe
                    view.applyEInkSettings(einkSettings)
                    view.hasPreviousChapter = hasPreviousChapter
                    view.hasNextChapter = hasNextChapter
                    view.performance = performance
                    if (laidOut != null) {
                        view.show(
                            chapter = laidOut,
                            sourceOffset = offset,
                            language = language,
                            font = layout.font,
                            palette = palette,
                            match = match,
                            lookupHighlight = lookupHighlight,
                            saved = savedHighlights,
                            spoken = spokenHighlight,
                            vocabulary = vocabulary,
                            spoilerRanges = spoilerRanges,
                            revealedSpoilers = revealedSpoilers,
                            links = links,
                            useImperativeLookupOverlay = useImperativeLookupOverlay,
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
    var onScrollProgress: (ReaderScrollProgress) -> Unit = {}
    var onChapterAdvance: (Boolean) -> Unit = {}
    var onScrollInteraction: () -> Unit = {}
    var onWordTap: ((ViewportSelection, Int?) -> Unit)? = null
    var onToggleSpoiler: ((Int) -> Unit)? = null
    var onLinkTap: ((ReaderLink) -> Unit)? = null
    var lookupPerformance: ReaderPerformance? = null
    var onSelection: (ViewportSelection) -> Unit = {}
    var onBlankTap: (() -> Unit)? = null
    var onToggleControlsTap: (() -> Unit)? = null
    var onPageSwipe: (Boolean) -> Unit = {}
    var hasPreviousChapter: Boolean = false
    var hasNextChapter: Boolean = false
    var performance: ReaderPerformance? = null
    private var einkSettings: EInkSettings = EInkSettings()
    private var onyxRegalApplied: Boolean = false

    fun applyEInkSettings(settings: EInkSettings) {
        val changed = einkSettings != settings
        einkSettings = settings
        val filter = if (BuildConfig.EREADER_BUILD || settings.grayscaleImages) EInkAndroidGrayscaleFilter else null
        if (bitmapPaint.colorFilter !== filter) {
            bitmapPaint.colorFilter = filter
            clearRenderNodeCaches()
            invalidate()
        } else if (changed) {
            clearRenderNodeCaches()
            invalidate()
        }
        if (settings.useOnyxEpd && !onyxRegalApplied && isAttachedToWindow) {
            onyxRegalApplied = true
            EInkEpdBridge.applyRegalMode(this)
        }
    }

    fun currentPageHasIllustration(): Boolean {
        val chapter = laidOut ?: return false
        if (chapter.continuous || chapter.pages.isEmpty()) return false
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (idx in first..last) {
            if (chapter.pages[idx].images.isNotEmpty()) return true
        }
        return false
    }

    private var laidOut: LaidOutChapter? = null
    private var language: BookLanguage = BookLanguage.Simplified
    private var font: ReaderFont = ReaderFont.Serif
    private var palette: YeduPalette? = null
    private var darkTheme: Boolean = false
    private var baseArgb: Int = 0xFFFFFFFF.toInt()
    private var textArgb: Int = 0xFF1F1D2E.toInt()
    private var mutedArgb: Int = 0xFF6E6A86.toInt()
    private var borderArgb: Int = 0xFFDFDAD9.toInt()
    private var accentArgb: Int = 0xFF907AA9.toInt()
    private var tealArgb: Int = 0xFF286983.toInt()
    private var mauveArgb: Int = 0xFF907AA9.toInt()
    private var redArgb: Int = 0xFFB4637A.toInt()
    private var yellowArgb: Int = 0xFFF9E2AF.toInt()
    private var greenArgb: Int = 0xFFA6E3A1.toInt()
    private var newArgb: Int = 0xFF907AA9.toInt()
    private var youngArgb: Int = 0xFF286983.toInt()

    private var presenting = false
    private var offset = 0
    private var appliedPropOffset = Int.MIN_VALUE
    private var pageIndex = 0
    private var lastReportedPage: ReaderPage? = null
    private var matchRange: IntRange? = null
    private var lookupHighlightRange: IntRange? = null
    private var savedHighlights: List<IntRange> = emptyList()
    private var spokenHighlight: IntRange? = null
    private var vocabulary: VocabularyOverlay = VocabularyOverlay()
    private var spoilerRanges: List<IntRange> = emptyList()
    private var revealedSpoilers: Set<Int> = emptySet()
    private var links: List<ReaderLink> = emptyList()

    // Continuous scroll state (only active when laidOut?.continuous == true).
    private val scroller = OverScroller(context)
    private var scrollYFloat = 0f
    private val pendingReportedOffsets = ArrayList<Int>(4)
    private var lastEmittedTimeMs = 0L
    private var scrollFlinging = false
    private var userScrolling = false
    private val prevFooterRect = RectF()
    private val nextFooterRect = RectF()
    private val pendingSettledReport = Runnable {
        val chapter = laidOut ?: return@Runnable
        if (presenting && chapter.continuous && !scrollFlinging && !userScrolling) {
            reportScrollProgress(chapter, settled = true, isUserScroll = true)
        }
    }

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
    private val einkPatternPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.BUTT
        strokeWidth = 1.6f * density
    }
    private val einkDottedEffect = DashPathEffect(floatArrayOf(2.4f * density, 3.0f * density), 0f)
    private val einkDashedEffect = DashPathEffect(floatArrayOf(6.0f * density, 3.5f * density), 0f)
    private val einkLongDashEffect = DashPathEffect(floatArrayOf(10.0f * density, 4.5f * density), 0f)
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val spoilerPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var spoilerTintArgb = 0
    private val tmpRect = RectF()
    private val handleRadius = 7f * density
    private val handleHitRadius = 26f * density
    private val highlightRadius = 3f * density
    private val footerHeightPx = 92f * density
    private val footerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 14f * density
        textAlign = Paint.Align.CENTER
    }
    private val scrollbarWidthPx = 3.5f * density
    private val scrollbarMinThumbPx = 28f * density
    private val pageRenderNodes = LinkedHashMap<Int, RenderNode>(8, 0.75f, true)
    private val bandRenderNodes = LinkedHashMap<Int, RenderNode>(12, 0.75f, true)
    private var underlineBuf = FloatArray(256)
    private val prewarmAdjacentPageRunnable = Runnable { prewarmAdjacentPageNode() }

    private fun clearRenderNodeCaches() {
        removeCallbacks(prewarmAdjacentPageRunnable)
        for (node in pageRenderNodes.values) node.discardDisplayList()
        pageRenderNodes.clear()
        for (node in bandRenderNodes.values) node.discardDisplayList()
        bandRenderNodes.clear()
    }

    private fun recordPageRenderNode(chapter: LaidOutChapter, pIdx: Int): RenderNode {
        val page = chapter.pages[pIdx]
        val vocabRanges = vocabulary.ranges
        val vocabUnderline = vocabulary.decoration == VocabularyDecoration.Underline
        val hasVocab = vocabRanges.isNotEmpty()
        val node = (pageRenderNodes[pIdx] ?: RenderNode("YeduPage-$pIdx")).apply {
            setClipToBounds(false)
            setPosition(
                0,
                0,
                kotlin.math.ceil(chapter.pageWidth).toInt().coerceAtLeast(1),
                kotlin.math.ceil(chapter.pageHeight).toInt().coerceAtLeast(1),
            )
        }
        val rec = node.beginRecording()
        try {
            drawStaticPageLayer(
                rec,
                page,
                0,
                page.lines.lastIndex,
                Float.NEGATIVE_INFINITY,
                Float.POSITIVE_INFINITY,
                vocabRanges,
                vocabUnderline,
                hasVocab,
            )
        } finally {
            node.endRecording()
        }
        pageRenderNodes[pIdx] = node
        if (pageRenderNodes.size > 6) {
            val oldestKey = pageRenderNodes.keys.firstOrNull { it != pIdx }
            if (oldestKey != null) pageRenderNodes.remove(oldestKey)?.discardDisplayList()
        }
        return node
    }

    private fun prewarmAdjacentPageNode() {
        if (BuildConfig.EREADER_BUILD || !presenting || !isAttachedToWindow || !isHardwareAccelerated) return
        val chapter = laidOut ?: return
        if (chapter.continuous || chapter.pages.isEmpty()) return
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        val nextIdx = last + 1
        if (nextIdx in chapter.pages.indices && pageRenderNodes[nextIdx]?.hasDisplayList() != true) {
            recordPageRenderNode(chapter, nextIdx)
        }
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        clearRenderNodeCaches()
    }

    private fun unrevealedSpoilerFor(line: NativeTextLine): IntRange? {
        if (spoilerRanges.isEmpty()) return null
        for (idx in spoilerRanges.indices) {
            if (idx in revealedSpoilers) continue
            val sp = spoilerRanges[idx]
            if (!sp.isEmpty() && sp.last >= line.utf16Start && sp.first < line.utf16End) return sp
        }
        return null
    }

    private fun isInUnrevealedSpoiler(utf16Offset: Int): Boolean {
        if (spoilerRanges.isEmpty()) return false
        for (idx in spoilerRanges.indices) {
            if (idx in revealedSpoilers) continue
            if (utf16Offset in spoilerRanges[idx]) return true
        }
        return false
    }

    private fun drawSpoilerBlur(canvas: Canvas, line: NativeTextLine, spoilerRange: IntRange) {
        val tint = mutedArgb or 0xFF000000.toInt()
        if (tint != spoilerTintArgb || spoilerPaint.colorFilter == null) {
            spoilerTintArgb = tint
            spoilerPaint.colorFilter = BlendModeColorFilter(tint, BlendMode.SRC_IN)
        }
        SpoilerBlur.drawLine(canvas, line, spoilerRange, darkTheme, spoilerPaint, tmpRect)
    }

    private fun isContinuous(): Boolean = laidOut?.continuous == true

    private fun continuousViewportHeight(chapter: LaidOutChapter): Float {
        val h = if (height > 0) height.toFloat() else chapter.pageHeight + 2f * chapter.marginTop
        return (h - 2f * chapter.marginTop).coerceAtLeast(1f)
    }

    private fun maxScrollY(chapter: LaidOutChapter): Float {
        val viewH = continuousViewportHeight(chapter)
        return (chapter.contentHeight + footerHeightPx - viewH).coerceAtLeast(0f)
    }

    fun currentScrollSnapshot(): ReaderScrollProgress? {
        val chapter = laidOut ?: return null
        if (!chapter.continuous) return null
        val viewH = continuousViewportHeight(chapter)
        val maxY = maxScrollY(chapter)
        val clamped = scrollYFloat.coerceIn(0f, maxY)
        val topOffset = chapter.topVisibleOffset(clamped)
        val bottomOffset = chapter.bottomVisibleOffset(clamped, viewH)
        val frac = if (maxY <= 1f) 1f else (clamped / maxY).coerceIn(0f, 1f)
        val atBottom = maxY <= 1f || clamped >= maxY - footerHeightPx * 0.65f
        return ReaderScrollProgress(
            topOffset = topOffset,
            bottomOffset = bottomOffset,
            chapterFraction = frac,
            atBottom = atBottom,
            settled = !userScrolling && !scrollFlinging,
            isUserScroll = userScrolling || scrollFlinging,
        )
    }

    private fun reportScrollProgress(chapter: LaidOutChapter, settled: Boolean, isUserScroll: Boolean) {
        if (!chapter.continuous) return
        val viewH = continuousViewportHeight(chapter)
        val maxY = maxScrollY(chapter)
        val clamped = scrollYFloat.coerceIn(0f, maxY)
        scrollYFloat = clamped
        val nowMs = SystemClock.uptimeMillis()
        // Zero Compose recompositions during active 120 Hz drag/fling; only emit on settle
        // (or a rare 1.5s checkpoint during marathon drags without lifting).
        if (!settled && nowMs - lastEmittedTimeMs < 1_500L) {
            return
        }
        val frac = if (maxY <= 1f) 1f else (clamped / maxY).coerceIn(0f, 1f)
        val atBottom = maxY <= 1f || clamped >= maxY - footerHeightPx * 0.65f
        val topOffset = chapter.topVisibleOffset(clamped)
        val bottomOffset = chapter.bottomVisibleOffset(clamped, viewH)
        if (settled && isUserScroll && topOffset != appliedPropOffset) {
            if (pendingReportedOffsets.size >= 8) pendingReportedOffsets.removeAt(0)
            pendingReportedOffsets.add(topOffset)
        }
        lastEmittedTimeMs = nowMs
        offset = topOffset
        onScrollProgress(
            ReaderScrollProgress(
                topOffset = topOffset,
                bottomOffset = bottomOffset,
                chapterFraction = frac,
                atBottom = atBottom,
                settled = settled,
                isUserScroll = isUserScroll,
            ),
        )
    }

    fun currentScrollOffset(): Int? {
        val chapter = laidOut ?: return null
        if (!chapter.continuous) return null
        return chapter.topVisibleOffset(scrollYFloat)
    }

    fun scrollByPage(forward: Boolean): Boolean {
        val chapter = laidOut ?: return false
        if (!presenting || !chapter.continuous) return false
        if (!scroller.isFinished) scroller.abortAnimation()
        val viewH = continuousViewportHeight(chapter)
        val maxY = maxScrollY(chapter)
        val step = (viewH * 0.85f).coerceAtLeast(48f * density)
        if (forward && scrollYFloat >= maxY - 2f) {
            onChapterAdvance(true)
            return true
        }
        if (!forward && scrollYFloat <= 2f) {
            onChapterAdvance(false)
            return true
        }
        scrollYFloat = (scrollYFloat + if (forward) step else -step).coerceIn(0f, maxY)
        clearSelection()
        reportScrollProgress(chapter, settled = true, isUserScroll = true)
        invalidate()
        return true
    }

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean = true

        override fun onScroll(e1: MotionEvent?, e2: MotionEvent, distanceX: Float, distanceY: Float): Boolean {
            val chapter = laidOut ?: return false
            if (!presenting || !chapter.continuous || hasSelection() || dragMode != DragMode.None) return false
            val maxY = maxScrollY(chapter)
            if (maxY <= 0f) return false
            val next = (scrollYFloat + distanceY).coerceIn(0f, maxY)
            if (next != scrollYFloat) {
                scrollYFloat = next
                userScrolling = true
                reportScrollProgress(chapter, settled = false, isUserScroll = true)
                invalidate()
            }
            return true
        }

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            val chapter = laidOut
            if (!presenting || chapter == null) return false
            if (hasSelection()) {
                clearSelection()
                return true
            }
            if (chapter.continuous) {
                if (hasPreviousChapter && !prevFooterRect.isEmpty && prevFooterRect.contains(e.x, e.y)) {
                    onChapterAdvance(false)
                    return true
                }
                if (hasNextChapter && !nextFooterRect.isEmpty && nextFooterRect.contains(e.x, e.y)) {
                    onChapterAdvance(true)
                    return true
                }
            }
            if (spoilerRanges.isNotEmpty() || (links.isNotEmpty() && onLinkTap != null)) {
                val tappedOffset = hitTestOffset(e.x, e.y)
                if (tappedOffset != null) {
                    if (spoilerRanges.isNotEmpty()) {
                        val spoilerIdx = spoilerRanges.indexOfFirst { tappedOffset in it }
                        if (spoilerIdx >= 0) {
                            onToggleSpoiler?.invoke(spoilerIdx)
                            return true
                        }
                    }
                    val linkHandler = onLinkTap
                    if (linkHandler != null && links.isNotEmpty()) {
                        val hitLink = links.firstOrNull { tappedOffset in it.start until it.end }
                        if (hitLink != null) {
                            linkHandler(hitLink)
                            return true
                        }
                    }
                }
            }
            if (!chapter.continuous && einkSettings.tapZonesEnabled) {
                val zoneAction = resolveEInkTapZone(
                    x = e.x,
                    y = e.y,
                    width = width.toFloat(),
                    height = height.toFloat(),
                    vertical = chapter.vertical,
                    preset = einkSettings.tapZonePreset,
                )
                val forceZone = !einkSettings.tapWordBeforeTurn ||
                    (zoneAction != EInkTapAction.ToggleControls && isEInkOuterEdgeTap(e.x, width.toFloat()))
                if (forceZone) {
                    when (zoneAction) {
                        EInkTapAction.Previous -> onPageSwipe(false)
                        EInkTapAction.Next -> onPageSwipe(true)
                        EInkTapAction.ToggleControls -> (onToggleControlsTap ?: onBlankTap)?.invoke()
                    }
                    return true
                }
            }
            val wordHandler = onWordTap
            if (wordHandler != null) {
                val perf = lookupPerformance
                perf?.begin("Yedu.reader.lookup.${if (language == BookLanguage.Korean) "ko" else "zh"}")
                val tapSelection = buildTapLookupSelection(e.x, e.y)
                if (tapSelection != null) {
                    val id = perf?.pendingId
                    if (id != null) perf.mark(id, "hit")
                    wordHandler(tapSelection, id)
                    return true
                }
                perf?.cancel()
            }
            if (!chapter.continuous && einkSettings.tapZonesEnabled) {
                when (
                    resolveEInkTapZone(
                        x = e.x,
                        y = e.y,
                        width = width.toFloat(),
                        height = height.toFloat(),
                        vertical = chapter.vertical,
                        preset = einkSettings.tapZonePreset,
                    )
                ) {
                    EInkTapAction.Previous -> onPageSwipe(false)
                    EInkTapAction.Next -> onPageSwipe(true)
                    EInkTapAction.ToggleControls -> (onToggleControlsTap ?: onBlankTap)?.invoke()
                }
                return true
            }
            val tapHandler = onBlankTap ?: return false
            if (isBlankPoint(e.x, e.y)) {
                tapHandler.invoke()
                return true
            }
            return false
        }

        override fun onFling(e1: MotionEvent?, e2: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
            val chapter = laidOut ?: return false
            if (e1 == null || !presenting || hasSelection()) return false
            if (chapter.continuous) {
                val maxY = maxScrollY(chapter).toInt()
                if (maxY <= 0) return false
                scroller.abortAnimation()
                scroller.fling(0, scrollYFloat.toInt(), 0, -velocityY.toInt(), 0, 0, 0, maxY)
                scrollFlinging = true
                userScrolling = true
                postInvalidateOnAnimation()
                return true
            }
            val dx = e2.x - e1.x
            val dy = e2.y - e1.y
            if (abs(dx) < width * 0.14f || abs(dx) < 1.35f * abs(dy)) return false
            onPageSwipe(dx < 0)
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (!presenting) return
            val hit = hitTestOffset(e.x, e.y) ?: return
            if (isInUnrevealedSpoiler(hit)) return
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

    fun setLookupOverlay(range: IntRange?, covered: Boolean) {
        val changed = lookupHighlightRange != range
        lookupHighlightRange = range
        isFocusable = !covered
        importantForAccessibility = if (covered) {
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else {
            View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
        if (changed) invalidate()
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
        lookupHighlight: IntRange? = null,
        spoilerRanges: List<IntRange> = emptyList(),
        revealedSpoilers: Set<Int> = emptySet(),
        links: List<ReaderLink> = emptyList(),
        useImperativeLookupOverlay: Boolean = false,
    ) {
        val resumed = !presenting
        presenting = true
        val chapterChanged = laidOut !== chapter
        val propChanged = appliedPropOffset != sourceOffset
        val moved = offset != sourceOffset
        val styleChanged = this.language != language || this.font != font || this.palette != palette
        val staticContentChanged = chapterChanged || styleChanged ||
            this.vocabulary != vocabulary || this.spoilerRanges != spoilerRanges ||
            this.revealedSpoilers != revealedSpoilers || this.links != links
        val effectiveLookupHighlight = if (useImperativeLookupOverlay) {
            if (chapterChanged) null else lookupHighlightRange
        } else {
            lookupHighlight
        }
        val highlightsChanged = staticContentChanged || matchRange != match ||
            lookupHighlightRange != effectiveLookupHighlight || savedHighlights != saved ||
            spokenHighlight != spoken
        if (staticContentChanged) clearRenderNodeCaches()

        // The screen forgets its page when the chapter changes, so a one-page chapter
        // after another one-page chapter (cover, then title page) must still report.
        if (chapterChanged) lastReportedPage = null
        laidOut = chapter
        appliedPropOffset = sourceOffset
        if (!chapter.continuous) {
            offset = sourceOffset
        }
        this.language = language
        this.font = font
        this.palette = palette
        darkTheme = palette.dark
        baseArgb = palette.base.toArgb()
        textArgb = palette.text.toArgb()
        mutedArgb = palette.muted.toArgb()
        borderArgb = palette.border.toArgb()
        accentArgb = palette.accent.toArgb()
        tealArgb = palette.teal.toArgb()
        mauveArgb = palette.mauve.toArgb()
        val words = palette.wordColors
        redArgb = words[0].toArgb()
        newArgb = words[1].toArgb()
        yellowArgb = words[2].toArgb()
        youngArgb = words[3].toArgb()
        greenArgb = words[4].toArgb()
        matchRange = match
        lookupHighlightRange = effectiveLookupHighlight
        savedHighlights = saved
        spokenHighlight = spoken
        this.vocabulary = vocabulary
        this.spoilerRanges = spoilerRanges
        this.revealedSpoilers = revealedSpoilers
        this.links = links
        if (appliedLocaleTag != language.tag) {
            appliedLocaleTag = language.tag
            val loc = Locale.forLanguageTag(language.tag)
            textPaint.textLocale = loc
            rubyPaint.textLocale = loc
        }

        if (chapter.continuous) {
            // Only jump scrollY on a genuine external navigation (prop changed to an offset
            // we did NOT just report ourselves), chapter/layout change, or resume.
            // Unrelated recompositions echoing a stale prop MUST NOT reset scrollY!
            val consumedOwnEcho = propChanged && pendingReportedOffsets.remove(sourceOffset)
            val externalJump = propChanged && !consumedOwnEcho && !userScrolling && !scrollFlinging
            if (chapterChanged || externalJump || resumed) {
                if (!scroller.isFinished) scroller.abortAnimation()
                removeCallbacks(pendingSettledReport)
                pendingReportedOffsets.clear()
                scrollFlinging = false
                userScrolling = false
                lastEmittedTimeMs = 0L
                if (chapterChanged || externalJump) clearSelection()
                pageIndex = 0
                val viewH = continuousViewportHeight(chapter)
                scrollYFloat = chapter.scrollYForOffset(sourceOffset, viewH, footerHeightPx)
                offset = chapter.topVisibleOffset(scrollYFloat)
                performance?.pendingId?.let { pendingPerfTrace = it }
                reportPage(chapter)
                reportScrollProgress(chapter, settled = true, isUserScroll = false)
                invalidate()
            } else if (styleChanged || highlightsChanged) {
                invalidate()
            }
        } else if (chapterChanged || moved || resumed) {
            if (!scroller.isFinished) scroller.abortAnimation()
            pendingReportedOffsets.clear()
            scrollFlinging = false
            userScrolling = false
            if (chapterChanged || moved) clearSelection()
            pageIndex = chapter.pageIndexForOffset(sourceOffset)
            performance?.pendingId?.let { pendingPerfTrace = it }
            reportPage(chapter)
            invalidate()
        } else if (styleChanged || highlightsChanged) {
            invalidate()
        }
    }

    override fun computeScroll() {
        val chapter = laidOut ?: return
        if (!chapter.continuous || !presenting) return
        if (scroller.computeScrollOffset()) {
            val maxY = maxScrollY(chapter)
            scrollYFloat = scroller.currY.toFloat().coerceIn(0f, maxY)
            postInvalidateOnAnimation()
        } else if (scrollFlinging) {
            scrollFlinging = false
            userScrolling = false
            removeCallbacks(pendingSettledReport)
            post(pendingSettledReport)
        }
    }

    fun pausePage(backgroundArgb: Int) {
        baseArgb = backgroundArgb
        if (!presenting && laidOut == null) return
        if (!scroller.isFinished) scroller.abortAnimation()
        removeCallbacks(pendingSettledReport)
        scrollFlinging = false
        userScrolling = false
        presenting = false
        laidOut = null
        lastReportedPage = null
        clearRenderNodeCaches()
        pendingReportedOffsets.clear()
        appliedPropOffset = Int.MIN_VALUE
        clearSelection()
        invalidate()
    }

    fun release() {
        if (!scroller.isFinished) scroller.abortAnimation()
        removeCallbacks(pendingSettledReport)
        clearSelection()
        onPage = {}
        onScrollProgress = {}
        onChapterAdvance = {}
        onScrollInteraction = {}
        onWordTap = null
        onToggleSpoiler = null
        onLinkTap = null
        onSelection = {}
        onBlankTap = null
        onPageSwipe = {}
        performance = null
        lookupPerformance = null
        laidOut = null
        presenting = false
        clearRenderNodeCaches()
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
        val sb = StringBuilder()
        if (chapter.continuous) {
            val page = chapter.pages.first()
            val range = chapter.visibleLineRange(scrollYFloat, continuousViewportHeight(chapter), padPx = 0f)
            if (!range.isEmpty()) {
                for (i in range) {
                    if (sb.length >= 1_500) break
                    val line = page.lines[i]
                    if (unrevealedSpoilerFor(line) != null) continue
                    if (sb.isNotEmpty()) sb.append(' ')
                    sb.append(line.text)
                }
            }
        } else {
            val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
            val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
            for (i in first..last) {
                for (line in chapter.pages[i].lines) {
                    if (sb.length >= 1_500) break
                    if (unrevealedSpoilerFor(line) != null) continue
                    if (sb.isNotEmpty()) sb.append(' ')
                    sb.append(line.text)
                }
            }
        }
        info.contentDescription = if (sb.isNotEmpty()) sb.toString() else "Illustration"
    }

    override fun onDraw(canvas: Canvas) {
        val clipSave = canvas.save()
        try {
            canvas.clipRect(0, 0, width, height)
            canvas.drawColor(baseArgb)
            val chapter = laidOut
            if (chapter == null || !presenting || chapter.pages.isEmpty()) return

            if (chapter.continuous) {
                drawContinuous(canvas, chapter)
                pendingPerfTrace?.let { trace ->
                    pendingPerfTrace = null
                    performance?.finish(trace)
                }
                return
            }

            drawPaged(canvas, chapter)
        } finally {
            canvas.restoreToCount(clipSave)
        }
    }

    private fun drawPaged(canvas: Canvas, chapter: LaidOutChapter) {
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        val vocabRanges = vocabulary.ranges
        val vocabUnderline = vocabulary.decoration == VocabularyDecoration.Underline
        val hasVocab = vocabRanges.isNotEmpty()
        val hasSaved = savedHighlights.isNotEmpty()
        val spoken = spokenHighlight
        val match = matchRange
        val lookupHl = lookupHighlightRange
        val activeSel = hasSelection()
        val hasDynamic = hasSaved || spoken != null || match != null || lookupHl != null || activeSel
        val useRenderNode = !BuildConfig.EREADER_BUILD && canvas.isHardwareAccelerated

        for (slot in 0..(last - first)) {
            val pIdx = first + slot
            val page = chapter.pages[pIdx]
            val originX = chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap)
            val originY = chapter.marginTop
            canvas.save()
            canvas.translate(originX, originY)

            // 0. CSS block boxes (backgrounds & borders — drawn before dynamic overlays so highlights show above them).
            for (b in page.boxes) drawBlockBox(canvas, b)

            // 1. Dynamic highlights behind static text (selection, lookup tap, search match, TTS, saved highlights).
            if (hasDynamic) {
                for (line in page.lines) {
                    if (line.utf16End <= line.utf16Start) continue
                    if (unrevealedSpoilerFor(line) != null) continue
                    drawDynamicHighlightsForLine(canvas, line, hasSaved, spoken, match, lookupHl, activeSel)
                }
            }

            // 2. Static page layer (decorations, vocab highlights, links, text, ruby, illustrations).
            if (useRenderNode) {
                var node = pageRenderNodes[pIdx]
                if (node == null || !node.hasDisplayList()) {
                    node = recordPageRenderNode(chapter, pIdx)
                }
                canvas.drawRenderNode(node)
            } else {
                drawStaticPageLayer(canvas, page, 0, page.lines.lastIndex, Float.NEGATIVE_INFINITY, Float.POSITIVE_INFINITY, vocabRanges, vocabUnderline, hasVocab)
            }

            canvas.restore()
        }

        if (useRenderNode && last + 1 in chapter.pages.indices && pageRenderNodes[last + 1]?.hasDisplayList() != true) {
            removeCallbacks(prewarmAdjacentPageRunnable)
            postDelayed(prewarmAdjacentPageRunnable, 24L)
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

    private fun drawDynamicHighlightsForLine(
        canvas: Canvas,
        line: NativeTextLine,
        hasSaved: Boolean,
        spoken: IntRange?,
        match: IntRange?,
        lookupHl: IntRange?,
        activeSel: Boolean,
    ) {
        if (hasSaved) {
            if (BuildConfig.EREADER_BUILD) {
                for (span in savedHighlights) {
                    if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                    drawMonochromeDoubleUnderline(canvas, line, span.first, span.last + 1)
                }
            } else {
                fillPaint.color = withAlpha(tealArgb, 0.28f)
                for (span in savedHighlights) {
                    if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                    drawRangeHighlight(canvas, line, span.first, span.last + 1, fillPaint, false)
                }
            }
        }
        if (spoken != null && spoken.last + 1 > line.utf16Start && spoken.first < line.utf16End) {
            if (BuildConfig.EREADER_BUILD) {
                drawMonochromeBoxHighlight(canvas, line, spoken.first, spoken.last + 1, strokeDp = 1.4f, dashed = true)
            } else {
                fillPaint.color = withAlpha(mauveArgb, 0.34f)
                drawRangeHighlight(canvas, line, spoken.first, spoken.last + 1, fillPaint, false)
            }
        }
        if (match != null && match.last + 1 > line.utf16Start && match.first < line.utf16End) {
            if (BuildConfig.EREADER_BUILD) {
                drawMonochromeBoxHighlight(canvas, line, match.first, match.last + 1, strokeDp = 1.6f, dashed = false)
            } else {
                fillPaint.color = withAlpha(accentArgb, 0.28f)
                drawRangeHighlight(canvas, line, match.first, match.last + 1, fillPaint, false)
            }
        }
        if (lookupHl != null && lookupHl.last + 1 > line.utf16Start && lookupHl.first < line.utf16End) {
            if (BuildConfig.EREADER_BUILD) {
                einkPatternPaint.color = textArgb
                einkPatternPaint.pathEffect = null
                einkPatternPaint.strokeWidth = 2.2f * density
                drawRangeHighlight(canvas, line, lookupHl.first, lookupHl.last + 1, einkPatternPaint, true)
            } else {
                fillPaint.color = withAlpha(accentArgb, 0.34f)
                drawRangeHighlight(canvas, line, lookupHl.first, lookupHl.last + 1, fillPaint, false)
            }
        }
        if (activeSel && selectionEnd > line.utf16Start && selectionStart < line.utf16End) {
            if (BuildConfig.EREADER_BUILD) {
                drawMonochromeBoxHighlight(canvas, line, selectionStart, selectionEnd, strokeDp = 2.0f, dashed = false)
            } else {
                fillPaint.color = withAlpha(accentArgb, 0.32f)
                drawRangeHighlight(canvas, line, selectionStart, selectionEnd, fillPaint, false)
            }
        }
    }

    private fun drawStaticPageLayer(
        canvas: Canvas,
        page: NativePage,
        firstLine: Int,
        lastLine: Int,
        minY: Float,
        maxY: Float,
        vocabRanges: Map<VocabularyMark, List<IntRange>>,
        vocabUnderline: Boolean,
        hasVocab: Boolean,
    ) {
        // 1. Decorations (scene break rules & blockquote bars).
        if (page.decorations.isNotEmpty()) {
            for (i in page.decorations.indices) {
                val d = page.decorations[i]
                if (d.bottom < minY || d.top > maxY) continue
                if (d.isRule) {
                    drawRule(canvas, d)
                } else {
                    fillPaint.color = borderArgb
                    canvas.drawRect(d.left, d.top, d.right, d.bottom, fillPaint)
                }
            }
        }

        // 2. Static highlights (vocab & internal links).
        val hasLinks = links.isNotEmpty()
        if (firstLine >= 0 && lastLine >= firstLine) {
            if (hasVocab) {
                if (vocabUnderline && !BuildConfig.EREADER_BUILD && page.lines[firstLine].let { !it.vertical }) {
                    drawBatchedHorizontalVocabUnderlines(canvas, page.lines, firstLine, lastLine, vocabRanges)
                } else {
                    for (i in firstLine..lastLine) {
                        val line = page.lines[i]
                        if (line.utf16End <= line.utf16Start || unrevealedSpoilerFor(line) != null) continue
                        drawVocabHighlightsForLine(canvas, line, vocabRanges, vocabUnderline)
                    }
                }
            }
            if (hasLinks) {
                for (i in firstLine..lastLine) {
                    val line = page.lines[i]
                    if (line.utf16End <= line.utf16Start || unrevealedSpoilerFor(line) != null) continue
                    drawLinksForLine(canvas, line)
                }
            }

            // 3. Text & Ruby (cache Paint state across consecutive plain body lines to skip redundant JNI calls).
            val regularTf = NativeReaderLayoutEngine.typefaceFor(font, bold = false, language)
            val boldTf = NativeReaderLayoutEngine.typefaceFor(font, bold = true, language)
            rubyPaint.typeface = regularTf
            rubyPaint.color = mutedArgb
            var lastSize = -1f
            var lastBold = -1
            var lastMuted = -1
            var lastRubySize = -1f
            for (i in firstLine..lastLine) {
                val line = page.lines[i]
                val hiddenSpoiler = unrevealedSpoilerFor(line)
                if (hiddenSpoiler != null) {
                    drawSpoilerBlur(canvas, line, hiddenSpoiler)
                    continue
                }
                if (!line.vertical) {
                    if (line.runs != null || line.italic || line.alpha < 1f || line.letterSpacing != 0f ||
                        line.colorArgb != null || line.underline || line.strike || line.emphasis.isNotEmpty() ||
                        line.valign != 0 || line.family != 0
                    ) {
                        applyLineLook(line)
                        textPaint.textAlign = Paint.Align.LEFT
                        if (line.runs != null) drawStyledRuns(canvas, line) else drawHorizontalWithDecorations(canvas, line)
                        textPaint.letterSpacing = 0f
                        lastSize = -1f
                        lastBold = -1
                        lastMuted = -1
                    } else {
                        if (lastSize < 0f) textPaint.textAlign = Paint.Align.LEFT
                        if (line.fontSize != lastSize) {
                            textPaint.textSize = line.fontSize
                            lastSize = line.fontSize
                        }
                        val boldFlag = if (line.bold) 1 else 0
                        if (boldFlag != lastBold) {
                            textPaint.typeface = if (line.bold) boldTf else regularTf
                            lastBold = boldFlag
                        }
                        val mutedFlag = if (line.muted) 1 else 0
                        if (mutedFlag != lastMuted) {
                            textPaint.color = if (line.muted) mutedArgb else textArgb
                            lastMuted = mutedFlag
                        }
                        line.drawHorizontal(canvas, textPaint)
                    }
                    if (line.ruby.isNotEmpty()) {
                        val rSize = line.fontSize * 0.50f
                        if (rSize != lastRubySize) {
                            rubyPaint.textSize = rSize
                            lastRubySize = rSize
                        }
                        val rubyBaseline = line.baseline - line.fontSize * 0.96f
                        for (run in line.ruby) {
                            val cx = line.x + (line.charOffsets[run.baseStart] + line.charOffsets[run.baseEnd]) * 0.5f
                            canvas.drawText(run.reading, cx, rubyBaseline, rubyPaint)
                        }
                    }
                } else {
                    applyLineLook(line)
                    drawVerticalLine(canvas, line)
                    lastSize = -1f
                    lastBold = -1
                    lastMuted = -1
                }
            }
            textPaint.letterSpacing = 0f
        }

        // 4. Illustrations (direct Bitmap blits).
        for (img in page.images) {
            if (img.dest.bottom < minY || img.dest.top > maxY) continue
            if (!img.bitmap.isRecycled) {
                canvas.drawBitmap(img.bitmap, null, img.dest, bitmapPaint)
            }
        }
    }

    /** Batches all horizontal vocab underline segments of each color into a single `canvas.drawLines` JNI call. */
    private fun drawBatchedHorizontalVocabUnderlines(
        canvas: Canvas,
        lines: List<NativeTextLine>,
        firstLine: Int,
        lastLine: Int,
        vocabRanges: Map<VocabularyMark, List<IntRange>>,
    ) {
        val halfStroke = underlinePaint.strokeWidth / 2f
        for ((kind, spans) in vocabRanges) {
            if (spans.isEmpty()) continue
            underlinePaint.color = when (kind) {
                VocabularyMark.Unseen -> redArgb
                VocabularyMark.New -> newArgb
                VocabularyMark.Learning -> yellowArgb
                VocabularyMark.Young -> youngArgb
                VocabularyMark.Mature -> greenArgb
            }
            var count = 0
            for (i in firstLine..lastLine) {
                val line = lines[i]
                if (line.utf16End <= line.utf16Start || unrevealedSpoilerFor(line) != null) continue
                var lo = 0
                var hi = spans.size
                while (lo < hi) {
                    val mid = (lo + hi) ushr 1
                    if (spans[mid].last + 1 <= line.utf16Start) lo = mid + 1 else hi = mid
                }
                val gap = max(2f * density, line.fontSize * 0.08f) / 2f
                val inset = gap + halfStroke
                val uy = line.baseline + line.fontSize * 0.16f
                var idx = lo
                while (idx < spans.size) {
                    val span = spans[idx]
                    if (span.first >= line.utf16End) break
                    val localStart = (span.first - line.utf16Start).coerceIn(0, line.text.length)
                    val localEnd = (span.last + 1 - line.utf16Start).coerceIn(localStart, line.text.length)
                    if (localEnd > localStart) {
                        val left = line.x + line.charOffsets[localStart] + inset
                        val right = max(left, line.x + line.charOffsets[localEnd] - inset)
                        if (count + 4 > underlineBuf.size) {
                            underlineBuf = underlineBuf.copyOf(underlineBuf.size * 2)
                        }
                        underlineBuf[count] = left
                        underlineBuf[count + 1] = uy
                        underlineBuf[count + 2] = right
                        underlineBuf[count + 3] = uy
                        count += 4
                    }
                    idx++
                }
            }
            if (count > 0) {
                canvas.drawLines(underlineBuf, 0, count, underlinePaint)
            }
        }
    }

    private fun drawContinuous(canvas: Canvas, chapter: LaidOutChapter) {
        val page = chapter.pages.firstOrNull() ?: return
        val viewH = continuousViewportHeight(chapter)
        val maxY = maxScrollY(chapter)
        val sy = scrollYFloat.coerceIn(0f, maxY)
        val minY = sy - 64f
        val maxVisibleY = sy + viewH + 64f

        val vocabRanges = vocabulary.ranges
        val vocabUnderline = vocabulary.decoration == VocabularyDecoration.Underline
        val hasVocab = vocabRanges.isNotEmpty()
        val hasSaved = savedHighlights.isNotEmpty()
        val spoken = spokenHighlight
        val match = matchRange
        val lookupHl = lookupHighlightRange
        val activeSel = hasSelection()
        val hasDynamic = hasSaved || spoken != null || match != null || lookupHl != null || activeSel

        val firstLine = chapter.firstVisibleLineIndex(sy)
        val lastLine = if (firstLine >= 0) chapter.lastVisibleLineIndex(firstLine, sy, viewH) else -1

        canvas.save()
        canvas.translate(chapter.marginLeft, chapter.marginTop - sy)

        // 0. Visible CSS block boxes (backgrounds & borders).
        if (page.boxes.isNotEmpty()) {
            for (i in page.boxes.indices) {
                val b = page.boxes[i]
                if (b.bottom < minY || b.top > maxVisibleY) continue
                drawBlockBox(canvas, b)
            }
        }

        // 1. Dynamic highlights behind text (selection, lookup tap, search match, TTS, saved highlights).
        if (hasDynamic && firstLine >= 0 && lastLine >= firstLine) {
            for (i in firstLine..lastLine) {
                val line = page.lines[i]
                if (line.utf16End <= line.utf16Start) continue
                if (unrevealedSpoilerFor(line) != null) continue
                drawDynamicHighlightsForLine(canvas, line, hasSaved, spoken, match, lookupHl, activeSel)
            }
        }

        // 2. Static content tiled into 1024px vertical RenderNode bands for ~0.3ms 120Hz scrolling.
        val useBands = !BuildConfig.EREADER_BUILD && canvas.isHardwareAccelerated
        if (useBands) {
            val bandH = CONTINUOUS_BAND_HEIGHT_PX
            val padX = CONTINUOUS_BAND_PAD_X_PX
            val nodeW = kotlin.math.ceil(chapter.pageWidth).toInt().coerceAtLeast(1) + padX * 2
            val firstBand = kotlin.math.floor(minY / bandH).toInt().coerceAtLeast(0)
            val lastBand = kotlin.math.floor(maxVisibleY / bandH).toInt().coerceAtLeast(firstBand)
            for (b in firstBand..lastBand) {
                var node = bandRenderNodes[b]
                if (node == null || !node.hasDisplayList()) {
                    val bandTop = b * bandH.toFloat()
                    val bandBot = bandTop + bandH
                    val bFirst = chapter.firstVisibleLineIndex((bandTop - 64f).coerceAtLeast(0f))
                    val bLast = if (bFirst >= 0) {
                        chapter.lastVisibleLineIndex(bFirst, (bandTop - 64f).coerceAtLeast(0f), bandH + 128f)
                    } else -1
                    node = (node ?: RenderNode("YeduBand-$b")).apply {
                        setClipToBounds(true)
                        setPosition(0, 0, nodeW, bandH)
                    }
                    val rec = node.beginRecording()
                    try {
                        rec.translate(padX.toFloat(), -bandTop)
                        drawStaticPageLayer(rec, page, bFirst, bLast, bandTop - 64f, bandBot + 64f, vocabRanges, vocabUnderline, hasVocab)
                    } finally {
                        node.endRecording()
                    }
                    bandRenderNodes[b] = node
                    if (bandRenderNodes.size > 8) {
                        val oldestKey = bandRenderNodes.keys.firstOrNull { it < firstBand || it > lastBand }
                        if (oldestKey != null) bandRenderNodes.remove(oldestKey)?.discardDisplayList()
                    }
                }
                canvas.save()
                canvas.translate(-padX.toFloat(), b * bandH.toFloat())
                canvas.drawRenderNode(node)
                canvas.restore()
            }
        } else {
            drawStaticPageLayer(canvas, page, firstLine, lastLine, minY, maxVisibleY, vocabRanges, vocabUnderline, hasVocab)
        }

        // 5. Chapter-end navigation footer.
        prevFooterRect.setEmpty()
        nextFooterRect.setEmpty()
        val footerTop = chapter.contentHeight + 16f * density
        if (footerTop <= maxVisibleY) {
            rulePaint.color = withAlpha(borderArgb, 0.8f)
            canvas.drawLine(0f, footerTop, chapter.pageWidth, footerTop, rulePaint)
            val btnTop = footerTop + 14f * density
            val btnH = 40f * density
            val btnBottom = btnTop + btnH
            val radius = 10f * density
            val fm = footerPaint.fontMetrics
            val textY = (btnTop + btnBottom) * 0.5f - (fm.ascent + fm.descent) * 0.5f
            val screenOffsetX = chapter.marginLeft
            val screenOffsetY = chapter.marginTop - sy
            if (hasPreviousChapter) {
                val w = min(chapter.pageWidth * 0.46f, 152f * density)
                tmpRect.set(0f, btnTop, w, btnBottom)
                fillPaint.color = withAlpha(borderArgb, 0.42f)
                canvas.drawRoundRect(tmpRect, radius, radius, fillPaint)
                footerPaint.color = textArgb
                canvas.drawText("← Previous", tmpRect.centerX(), textY, footerPaint)
                prevFooterRect.set(
                    tmpRect.left + screenOffsetX,
                    tmpRect.top + screenOffsetY,
                    tmpRect.right + screenOffsetX,
                    tmpRect.bottom + screenOffsetY,
                )
            }
            if (hasNextChapter) {
                val w = min(chapter.pageWidth * 0.48f, 168f * density)
                tmpRect.set(chapter.pageWidth - w, btnTop, chapter.pageWidth, btnBottom)
                fillPaint.color = withAlpha(accentArgb, 0.20f)
                canvas.drawRoundRect(tmpRect, radius, radius, fillPaint)
                footerPaint.color = accentArgb
                canvas.drawText("Next chapter →", tmpRect.centerX(), textY, footerPaint)
                nextFooterRect.set(
                    tmpRect.left + screenOffsetX,
                    tmpRect.top + screenOffsetY,
                    tmpRect.right + screenOffsetX,
                    tmpRect.bottom + screenOffsetY,
                )
            } else {
                footerPaint.color = mutedArgb
                canvas.drawText("End of book", chapter.pageWidth * 0.5f, textY, footerPaint)
            }
        }

        canvas.restore()

        // 6. Subtle scrollbar thumb on the right edge.
        if (maxY > 1f && width > 0 && height > 0) {
            val totalH = chapter.contentHeight + footerHeightPx
            val trackTop = chapter.marginTop
            val trackH = (height - 2f * chapter.marginTop).coerceAtLeast(1f)
            val thumbH = ((viewH / totalH) * trackH).coerceIn(scrollbarMinThumbPx, trackH * 0.85f)
            val frac = (sy / maxY).coerceIn(0f, 1f)
            val thumbTop = trackTop + frac * (trackH - thumbH)
            val right = width - 4f * density
            tmpRect.set(right - scrollbarWidthPx, thumbTop, right, thumbTop + thumbH)
            fillPaint.color = withAlpha(mutedArgb, if (userScrolling || scrollFlinging) 0.55f else 0.22f)
            canvas.drawRoundRect(tmpRect, scrollbarWidthPx * 0.5f, scrollbarWidthPx * 0.5f, fillPaint)
        }

        // 7. Selection handles in view coordinates.
        if (activeSel) {
            fillPaint.color = accentArgb
            handlePosition(chapter, selectionStart, isEnd = false)?.let { (hx, hy) ->
                canvas.drawCircle(hx, hy, handleRadius, fillPaint)
            }
            handlePosition(chapter, selectionEnd, isEnd = true)?.let { (hx, hy) ->
                canvas.drawCircle(hx, hy, handleRadius, fillPaint)
            }
        }
    }

    private fun resolveBookTextColor(colorArgb: Int?, muted: Boolean, alpha: Float): Int {
        if (BuildConfig.EREADER_BUILD) {
            return if (muted) mutedArgb else textArgb
        }
        val raw = colorArgb?.let { BookColors.bookText(it, baseArgb, darkTheme) }
            ?: if (muted) mutedArgb else textArgb
        return faded(raw, alpha)
    }

    private fun resolveEmphasisMark(code: String, vertical: Boolean): String = when (code) {
        "" -> ""
        "\u0001" -> if (vertical) "﹅" else "●"
        "\u0002" -> if (vertical) "﹆" else "○"
        else -> code
    }

    private fun drawBlockBox(canvas: Canvas, b: NativeBlockBox) {
        tmpRect.set(b.left, b.top, b.right, b.bottom)
        val maxB = maxOf(b.borderTop, b.borderRight, b.borderBottom, b.borderLeft)
        if (BuildConfig.EREADER_BUILD) {
            if (b.backgroundArgb != null && maxB <= 0f) {
                rulePaint.color = borderArgb
                rulePaint.strokeWidth = 1f * density
                if (b.radius > 0.5f) {
                    canvas.drawRoundRect(tmpRect, b.radius, b.radius, rulePaint)
                } else {
                    canvas.drawRect(tmpRect, rulePaint)
                }
            }
        } else {
            b.backgroundArgb?.let { bg ->
                fillPaint.color = BookColors.bookFill(bg, darkTheme)
                if (b.radius > 0.5f) {
                    canvas.drawRoundRect(tmpRect, b.radius, b.radius, fillPaint)
                } else {
                    canvas.drawRect(tmpRect, fillPaint)
                }
            }
        }
        if (maxB > 0f) {
            val col = if (BuildConfig.EREADER_BUILD) borderArgb else b.borderColorArgb?.let { BookColors.bookText(it, baseArgb, darkTheme) } ?: borderArgb
            rulePaint.color = col
            val uniform = b.borderTop == b.borderRight && b.borderRight == b.borderBottom && b.borderBottom == b.borderLeft
            if (uniform && b.radius > 0.5f) {
                rulePaint.strokeWidth = maxOf(b.borderTop, 1f * density)
                canvas.drawRoundRect(tmpRect, b.radius, b.radius, rulePaint)
            } else {
                if (b.borderTop > 0f) {
                    rulePaint.strokeWidth = maxOf(b.borderTop, 1f * density)
                    canvas.drawLine(b.left, b.top, b.right, b.top, rulePaint)
                }
                if (b.borderBottom > 0f) {
                    rulePaint.strokeWidth = maxOf(b.borderBottom, 1f * density)
                    canvas.drawLine(b.left, b.bottom, b.right, b.bottom, rulePaint)
                }
                if (b.borderLeft > 0f) {
                    rulePaint.strokeWidth = maxOf(b.borderLeft, 1f * density)
                    canvas.drawLine(b.left, b.top, b.left, b.bottom, rulePaint)
                }
                if (b.borderRight > 0f) {
                    rulePaint.strokeWidth = maxOf(b.borderRight, 1f * density)
                    canvas.drawLine(b.right, b.top, b.right, b.bottom, rulePaint)
                }
            }
            rulePaint.strokeWidth = 1f * density
        }
    }

    private fun drawLinksForLine(canvas: Canvas, line: NativeTextLine) {
        rulePaint.color = withAlpha(accentArgb, 0.72f)
        rulePaint.strokeWidth = maxOf(1f * density, line.fontSize * 0.055f)
        for (link in links) {
            if (link.end <= line.utf16Start || link.start >= line.utf16End) continue
            val s = (link.start - line.utf16Start).coerceIn(0, line.text.length)
            val e = (link.end - line.utf16Start).coerceIn(s, line.text.length)
            if (e <= s) continue
            if (!line.vertical) {
                val left = line.x + line.charOffsets[s]
                val right = line.x + line.charOffsets[e]
                val uy = line.baseline + line.fontSize * 0.14f
                canvas.drawLine(left, uy, right, uy, rulePaint)
            } else {
                val top = line.y + line.charOffsets[s]
                val bot = line.y + line.charOffsets[e]
                val ux = line.x - line.fontSize * 0.52f
                canvas.drawLine(ux, top, ux, bot, rulePaint)
            }
        }
        rulePaint.strokeWidth = 1f * density
    }

    private fun drawHorizontalDecorations(
        canvas: Canvas,
        line: NativeTextLine,
        start: Int,
        end: Int,
        baseline: Float,
        fontSize: Float,
        inkColor: Int,
        underline: Boolean,
        strike: Boolean,
        emphasis: String,
        emphasisColorArgb: Int?,
        emphasisUnder: Boolean,
    ) {
        val left = line.x + line.charOffsets[start]
        val right = line.x + line.charOffsets[end]
        if (underline) {
            rulePaint.color = inkColor
            rulePaint.strokeWidth = maxOf(1f * density, fontSize * 0.06f)
            val uy = baseline + fontSize * 0.14f
            canvas.drawLine(left, uy, right, uy, rulePaint)
            rulePaint.strokeWidth = 1f * density
        }
        if (strike) {
            rulePaint.color = inkColor
            rulePaint.strokeWidth = maxOf(1f * density, fontSize * 0.06f)
            val sy = baseline - fontSize * 0.32f
            canvas.drawLine(left, sy, right, sy, rulePaint)
            rulePaint.strokeWidth = 1f * density
        }
        val mark = resolveEmphasisMark(emphasis, vertical = false)
        if (mark.isNotEmpty()) {
            rubyPaint.textSize = fontSize * 0.38f
            rubyPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, bold = false, language)
            rubyPaint.color = if (BuildConfig.EREADER_BUILD) inkColor else emphasisColorArgb?.let { BookColors.bookText(it, baseArgb, darkTheme) } ?: inkColor
            val ey = if (emphasisUnder) baseline + fontSize * 0.34f else baseline - fontSize * 0.94f
            var i = start
            while (i < end) {
                val cp = line.text.codePointAt(i)
                val len = Character.charCount(cp)
                if (!Character.isWhitespace(cp)) {
                    val cx = line.x + (line.charOffsets[i] + line.charOffsets[i + len]) * 0.5f
                    canvas.drawText(mark, cx, ey, rubyPaint)
                }
                i += len
            }
        }
    }

    private fun drawHorizontalWithDecorations(canvas: Canvas, line: NativeTextLine) {
        val yShift = when (line.valign) {
            1 -> -line.fontSize * 0.32f
            2 -> line.fontSize * 0.22f
            else -> 0f
        }
        if (yShift == 0f) {
            line.drawHorizontal(canvas, textPaint)
        } else {
            canvas.save()
            canvas.translate(0f, yShift)
            line.drawHorizontal(canvas, textPaint)
            canvas.restore()
        }
        if (line.underline || line.strike || line.emphasis.isNotEmpty()) {
            drawHorizontalDecorations(
                canvas, line, 0, line.text.length, line.baseline + yShift, line.fontSize, textPaint.color,
                line.underline, line.strike, line.emphasis, line.emphasisColorArgb, line.emphasisUnder,
            )
        }
    }

    /** Sets [textPaint] to [line]'s look: size, weight, slant, family, colour, opacity and letter spacing. */
    private fun applyLineLook(line: NativeTextLine) {
        textPaint.textSize = line.fontSize
        textPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, line.bold, line.italic, language, line.family)
        textPaint.color = resolveBookTextColor(line.colorArgb, line.muted, line.alpha)
        textPaint.letterSpacing = if (line.vertical) 0f else line.letterSpacing
    }

    /** A line with inline runs in other looks (the book's `<b>`, `<span style>`), each drawn in its own. */
    private fun drawStyledRuns(canvas: Canvas, line: NativeTextLine) {
        for (run in line.runs.orEmpty()) {
            if (run.end <= run.start) continue
            val runLeft = line.x + line.charOffsets[run.start]
            val runRight = line.x + line.charOffsets[run.end]
            if (!BuildConfig.EREADER_BUILD) {
                run.backgroundArgb?.let { bg ->
                    fillPaint.color = BookColors.bookFill(bg, darkTheme)
                    tmpRect.set(runLeft, line.baseline - run.fontSize * 0.92f, runRight, line.baseline + run.fontSize * 0.22f)
                    canvas.drawRoundRect(tmpRect, highlightRadius, highlightRadius, fillPaint)
                }
            }
            val isLinked = links.any { it.start < line.utf16Start + run.end && it.end > line.utf16Start + run.start }
            textPaint.textSize = run.fontSize
            textPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, run.bold, run.italic, language, run.family)
            textPaint.color = if (isLinked && run.colorArgb == null) {
                faded(accentArgb, run.alpha)
            } else {
                resolveBookTextColor(run.colorArgb, line.muted, run.alpha)
            }
            textPaint.letterSpacing = run.letterSpacing
            val yShift = when (run.valign) {
                1 -> -line.fontSize * 0.32f
                2 -> line.fontSize * 0.22f
                else -> 0f
            }
            line.drawHorizontalRange(canvas, textPaint, run.start, run.end, line.baseline + yShift)
            if (run.underline || run.strike || run.emphasis.isNotEmpty()) {
                drawHorizontalDecorations(
                    canvas, line, run.start, run.end, line.baseline + yShift, run.fontSize, textPaint.color,
                    run.underline, run.strike, run.emphasis, run.emphasisColorArgb, run.emphasisUnder,
                )
            }
        }
        // Ruby and the next line expect the line's own look.
        applyLineLook(line)
    }

    private fun drawRule(canvas: Canvas, d: NativeDecoration) {
        rulePaint.color = if (d.inkAlpha.isNaN()) borderArgb else faded(textArgb, d.inkAlpha)
        rulePaint.strokeWidth = maxOf(d.thickness, 0.75f * density)
        canvas.drawLine(d.left, d.top, d.right, d.bottom, rulePaint)
        rulePaint.strokeWidth = 1f * density
    }

    private fun drawVerticalLine(canvas: Canvas, line: NativeTextLine) {
        textPaint.textAlign = Paint.Align.CENTER
        val text = line.text
        val runs = line.runs
        fun runAt(index: Int): NativeStyleRun? = runs?.firstOrNull { index in it.start until it.end }
        val lineHasLinks = links.isNotEmpty() && links.any { it.start < line.utf16End && it.end > line.utf16Start }
        val baseTf = NativeReaderLayoutEngine.typefaceFor(font, line.bold, line.italic, language, line.family)
        val baseColor = resolveBookTextColor(line.colorArgb, line.muted, line.alpha)
        val baseMark = resolveEmphasisMark(line.emphasis, vertical = true)
        val centerOffsets = line.verticalCenterOffsets

        textPaint.textSize = line.fontSize
        textPaint.typeface = baseTf
        textPaint.color = baseColor
        var curSize = line.fontSize
        var curTf = baseTf
        var curColor = baseColor
        var fm = textPaint.fontMetrics
        var centerOffset = -(fm.ascent + fm.descent) * 0.5f
        val rubyTf = if (line.ruby.isNotEmpty() || baseMark.isNotEmpty() || runs != null) {
            NativeReaderLayoutEngine.typefaceFor(font, bold = false, language)
        } else null

        var i = 0
        while (i < text.length) {
            val run = if (runs != null) runAt(i) else null
            val effFontSize = run?.fontSize ?: line.fontSize
            val effBold = run?.bold ?: line.bold
            val effItalic = run?.italic ?: line.italic
            val effFamily = run?.family ?: line.family
            val effAlpha = run?.alpha ?: line.alpha
            val effColor = run?.colorArgb ?: line.colorArgb
            val effUnderline = run?.underline ?: line.underline
            val effStrike = run?.strike ?: line.strike
            val effEmphasis = run?.emphasis ?: line.emphasis
            val effEmphasisColor = run?.emphasisColorArgb ?: line.emphasisColorArgb

            var metricsDirty = false
            if (effFontSize != curSize) {
                textPaint.textSize = effFontSize
                curSize = effFontSize
                metricsDirty = true
            }
            val tf = if (run == null) baseTf else NativeReaderLayoutEngine.typefaceFor(font, effBold, effItalic, language, effFamily)
            if (tf !== curTf) {
                textPaint.typeface = tf
                curTf = tf
                metricsDirty = true
            }
            if (metricsDirty) {
                fm = textPaint.fontMetrics
                centerOffset = -(fm.ascent + fm.descent) * 0.5f
            }
            val isLinked = lineHasLinks && links.any { it.start <= line.utf16Start + i && it.end > line.utf16Start + i }
            val nextColor = if (isLinked && effColor == null) {
                faded(accentArgb, effAlpha)
            } else if (run == null) {
                baseColor
            } else {
                resolveBookTextColor(effColor, line.muted, effAlpha)
            }
            if (nextColor != curColor) {
                textPaint.color = nextColor
                curColor = nextColor
            }

            // Tate-chu-yoko (`text-combine-upright`): draw short run upright horizontally in one cell.
            if (run != null && run.combine && run.start == i && run.end - run.start in 1..4) {
                val top = line.y + line.charOffsets[run.start]
                val bot = line.y + line.charOffsets[run.end]
                val midY = if (centerOffsets != null) top + centerOffsets[run.start] else (top + bot) * 0.5f
                val sub = text.substring(run.start, run.end)
                val combinedSize = (effFontSize * (if (sub.length <= 2) 0.72f else 0.54f)).coerceAtLeast(8f)
                textPaint.textSize = combinedSize
                curSize = combinedSize
                val cfm = textPaint.fontMetrics
                val cCenter = -(cfm.ascent + cfm.descent) * 0.5f
                canvas.drawText(sub, line.x, midY + cCenter, textPaint)
                i = run.end
                continue
            }

            val cp = text.codePointAt(i)
            val len = Character.charCount(cp)
            val top = line.y + line.charOffsets[i]
            val bot = line.y + line.charOffsets[i + len]
            val midY = if (centerOffsets != null) top + centerOffsets[i] else (top + bot) * 0.5f
            val vertForm = verticalPresentationForm(cp, textPaint, curTf)
            when {
                vertForm != null -> {
                    canvas.drawText(vertForm, line.x, midY + centerOffset, textPaint)
                }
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
                        line.x + effFontSize * 0.28f,
                        midY + centerOffset - effFontSize * 0.24f,
                        textPaint,
                    )
                }
                else -> {
                    canvas.drawText(text, i, i + len, line.x, midY + centerOffset, textPaint)
                }
            }
            if (effUnderline) {
                rulePaint.color = textPaint.color
                rulePaint.strokeWidth = maxOf(1f * density, effFontSize * 0.06f)
                val ux = line.x - effFontSize * 0.54f
                canvas.drawLine(ux, top, ux, bot, rulePaint)
                rulePaint.strokeWidth = 1f * density
            }
            if (effStrike) {
                rulePaint.color = textPaint.color
                rulePaint.strokeWidth = maxOf(1f * density, effFontSize * 0.06f)
                canvas.drawLine(line.x, top, line.x, bot, rulePaint)
                rulePaint.strokeWidth = 1f * density
            }
            val mark = if (run == null) baseMark else resolveEmphasisMark(effEmphasis, vertical = true)
            if (mark.isNotEmpty() && !Character.isWhitespace(cp)) {
                rubyPaint.textSize = effFontSize * 0.38f
                rubyPaint.typeface = rubyTf
                rubyPaint.color = if (BuildConfig.EREADER_BUILD) textPaint.color else effEmphasisColor?.let { BookColors.bookText(it, baseArgb, darkTheme) } ?: textPaint.color
                val rfm = rubyPaint.fontMetrics
                val rCenter = -(rfm.ascent + rfm.descent) * 0.5f
                canvas.drawText(mark, line.x + effFontSize * 0.66f, midY + rCenter, rubyPaint)
            }
            i += len
        }
        if (runs != null) applyLineLook(line)
        if (line.ruby.isNotEmpty()) {
            rubyPaint.textSize = line.fontSize * 0.44f
            rubyPaint.typeface = rubyTf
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

    private fun drawVocabHighlightsForLine(
        canvas: Canvas,
        line: NativeTextLine,
        vocabRanges: Map<VocabularyMark, List<IntRange>>,
        vocabUnderline: Boolean,
    ) {
        if (BuildConfig.EREADER_BUILD) {
            drawMonochromeVocabHighlightsForLine(canvas, line, vocabRanges, vocabUnderline)
            return
        }
        for ((kind, spans) in vocabRanges) {
            if (spans.isEmpty()) continue
            val baseColor = when (kind) {
                VocabularyMark.Unseen -> redArgb
                VocabularyMark.New -> newArgb
                VocabularyMark.Learning -> yellowArgb
                VocabularyMark.Young -> youngArgb
                VocabularyMark.Mature -> greenArgb
            }
            val paint = if (vocabUnderline) {
                underlinePaint.color = baseColor
                underlinePaint
            } else {
                fillPaint.color = withAlpha(baseColor, 0.26f)
                fillPaint
            }
            // Binary-search the first sorted span that could overlap [line.utf16Start, line.utf16End).
            var lo = 0
            var hi = spans.size
            while (lo < hi) {
                val mid = (lo + hi) ushr 1
                if (spans[mid].last + 1 <= line.utf16Start) lo = mid + 1 else hi = mid
            }
            var idx = lo
            while (idx < spans.size) {
                val span = spans[idx]
                if (span.first >= line.utf16End) break
                drawRangeHighlight(canvas, line, span.first, span.last + 1, paint, vocabUnderline)
                idx++
            }
        }
    }

    /**
     * E-Ink monochrome vocabulary highlight patterns (zero color reliance):
     * - Unseen: crisp solid underline (or solid box in Background mode)
     * - New: dotted underline
     * - Learning: dashed underline
     * - Young: double underline
     * - Mature: subtle long-dash underline
     */
    private fun drawMonochromeVocabHighlightsForLine(
        canvas: Canvas,
        line: NativeTextLine,
        vocabRanges: Map<VocabularyMark, List<IntRange>>,
        vocabUnderline: Boolean,
    ) {
        einkPatternPaint.color = textArgb
        for ((kind, spans) in vocabRanges) {
            if (spans.isEmpty()) continue
            var lo = 0
            var hi = spans.size
            while (lo < hi) {
                val mid = (lo + hi) ushr 1
                if (spans[mid].last + 1 <= line.utf16Start) lo = mid + 1 else hi = mid
            }
            var idx = lo
            while (idx < spans.size) {
                val span = spans[idx]
                if (span.first >= line.utf16End) break
                val start = span.first
                val end = span.last + 1
                if (!vocabUnderline && kind == VocabularyMark.Unseen) {
                    drawMonochromeBoxHighlight(canvas, line, start, end, strokeDp = 1.2f, dashed = false)
                } else {
                    when (kind) {
                        VocabularyMark.Unseen -> {
                            einkPatternPaint.pathEffect = null
                            einkPatternPaint.strokeWidth = 1.7f * density
                            drawRangeHighlight(canvas, line, start, end, einkPatternPaint, true)
                        }
                        VocabularyMark.New -> {
                            einkPatternPaint.pathEffect = einkDottedEffect
                            einkPatternPaint.strokeWidth = 1.7f * density
                            drawRangeHighlight(canvas, line, start, end, einkPatternPaint, true)
                        }
                        VocabularyMark.Learning -> {
                            einkPatternPaint.pathEffect = einkDashedEffect
                            einkPatternPaint.strokeWidth = 1.5f * density
                            drawRangeHighlight(canvas, line, start, end, einkPatternPaint, true)
                        }
                        VocabularyMark.Young -> drawMonochromeDoubleUnderline(canvas, line, start, end)
                        VocabularyMark.Mature -> {
                            einkPatternPaint.pathEffect = einkLongDashEffect
                            einkPatternPaint.strokeWidth = 1.1f * density
                            drawRangeHighlight(canvas, line, start, end, einkPatternPaint, true)
                        }
                    }
                }
                idx++
            }
        }
        einkPatternPaint.pathEffect = null
    }

    private fun drawMonochromeDoubleUnderline(canvas: Canvas, line: NativeTextLine, rangeStart: Int, rangeEnd: Int) {
        val localStart = (rangeStart - line.utf16Start).coerceIn(0, line.text.length)
        val localEnd = (rangeEnd - line.utf16Start).coerceIn(localStart, line.text.length)
        if (localEnd <= localStart) return
        einkPatternPaint.color = textArgb
        einkPatternPaint.pathEffect = null
        einkPatternPaint.strokeWidth = 1.05f * density
        val gap = max(2f * density, line.fontSize * 0.08f) / 2f
        val offsetPx = 2.4f * density
        if (!line.vertical) {
            val left = line.x + line.charOffsets[localStart] + gap
            val right = max(left, line.x + line.charOffsets[localEnd] - gap)
            val uy = line.baseline + line.fontSize * 0.13f
            canvas.drawLine(left, uy, right, uy, einkPatternPaint)
            canvas.drawLine(left, uy + offsetPx, right, uy + offsetPx, einkPatternPaint)
        } else {
            val top = line.y + line.charOffsets[localStart] + gap
            val bot = max(top, line.y + line.charOffsets[localEnd] - gap)
            val ux = line.x - line.fontSize * 0.54f
            canvas.drawLine(ux, top, ux, bot, einkPatternPaint)
            canvas.drawLine(ux - offsetPx, top, ux - offsetPx, bot, einkPatternPaint)
        }
    }

    private fun drawMonochromeBoxHighlight(
        canvas: Canvas,
        line: NativeTextLine,
        rangeStart: Int,
        rangeEnd: Int,
        strokeDp: Float,
        dashed: Boolean,
    ) {
        val localStart = (rangeStart - line.utf16Start).coerceIn(0, line.text.length)
        val localEnd = (rangeEnd - line.utf16Start).coerceIn(localStart, line.text.length)
        if (localEnd <= localStart) return
        einkPatternPaint.color = textArgb
        einkPatternPaint.strokeWidth = strokeDp * density
        einkPatternPaint.pathEffect = if (dashed) einkDashedEffect else null
        val inset = 0.5f * density
        if (!line.vertical) {
            val left = line.x + line.charOffsets[localStart] + inset
            val right = max(left, line.x + line.charOffsets[localEnd] - inset)
            tmpRect.set(left, line.baseline - line.fontSize * 0.90f, right, line.baseline + line.fontSize * 0.22f)
        } else {
            val top = line.y + line.charOffsets[localStart] + inset
            val bot = max(top, line.y + line.charOffsets[localEnd] - inset)
            tmpRect.set(line.x - line.fontSize * 0.52f, top, line.x + line.fontSize * 0.52f, bot)
        }
        canvas.drawRect(tmpRect, einkPatternPaint)
        einkPatternPaint.pathEffect = null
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
        // Words side by side keep a gap between their marks, so two read as two (the round cap
        // reaches half a stroke past each end).
        val gap = max(2f * density, line.fontSize * 0.08f) / 2f
        val inset = if (underline) gap + paint.strokeWidth / 2f else 0.5f * density
        if (!line.vertical) {
            val left = line.x + line.charOffsets[localStart] + inset
            val right = max(left, line.x + line.charOffsets[localEnd] - inset)
            if (underline) {
                val uy = line.baseline + line.fontSize * 0.16f
                canvas.drawLine(left, uy, right, uy, paint)
            } else {
                tmpRect.set(left, line.baseline - line.fontSize * 0.92f, right, line.baseline + line.fontSize * 0.24f)
                canvas.drawRoundRect(tmpRect, highlightRadius, highlightRadius, paint)
            }
        } else {
            val top = line.y + line.charOffsets[localStart] + inset
            val bot = max(top, line.y + line.charOffsets[localEnd] - inset)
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
                if (chapter.continuous) {
                    removeCallbacks(pendingSettledReport)
                    if (!scroller.isFinished) {
                        scroller.abortAnimation()
                        scrollFlinging = false
                    }
                    onScrollInteraction()
                }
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
                val handled = gestures.onTouchEvent(event)
                if (chapter.continuous && userScrolling && !scrollFlinging) {
                    userScrolling = false
                    removeCallbacks(pendingSettledReport)
                    post(pendingSettledReport)
                    invalidate()
                }
                return handled || super.onTouchEvent(event)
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
        var minStart = Int.MAX_VALUE
        var maxEnd = -1
        if (chapter.continuous) {
            val page = chapter.pages.firstOrNull() ?: return
            val range = chapter.visibleLineRange(scrollYFloat, continuousViewportHeight(chapter), padPx = 0f)
            if (!range.isEmpty()) {
                for (i in range) {
                    val line = page.lines[i]
                    if (line.utf16End <= line.utf16Start) continue
                    if (line.utf16Start < minStart) minStart = line.utf16Start
                    if (line.utf16End > maxEnd) maxEnd = line.utf16End
                }
            }
        } else {
            val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
            val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
            for (i in first..last) {
                for (line in chapter.pages[i].lines) {
                    if (line.utf16End <= line.utf16Start) continue
                    if (line.utf16Start < minStart) minStart = line.utf16Start
                    if (line.utf16End > maxEnd) maxEnd = line.utf16End
                }
            }
        }
        if (maxEnd > minStart) {
            selectionStart = minStart
            selectionEnd = maxEnd
        }
    }

    internal fun buildTapLookupSelection(viewX: Float, viewY: Float): ViewportSelection? {
        val chapter = laidOut ?: return null
        val sy = if (chapter.continuous) scrollYFloat else 0f
        val first = if (chapter.continuous) 0 else (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = if (chapter.continuous) 0 else min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)

        var bestLine: NativeTextLine? = null
        var bestLx = 0f
        var bestLy = 0f
        var bestDist = Float.MAX_VALUE

        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val lx = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val ly = viewY - chapter.marginTop + sy
            val lineRange = if (chapter.continuous) {
                chapter.visibleLineRange(sy, continuousViewportHeight(chapter))
            } else {
                page.lines.indices
            }
            if (lineRange.isEmpty()) continue
            for (li in lineRange) {
                val line = page.lines[li]
                if (line.utf16End <= line.utf16Start || line.text.isEmpty()) continue
                if (!line.vertical) {
                    val padX = max(16f * density, line.fontSize * 0.70f)
                    val padY = max(14f * density, line.height * 0.48f)
                    val glyphTop = line.baseline - line.fontSize * 0.95f
                    val glyphBottom = line.baseline + line.fontSize * 0.28f
                    if (lx !in (line.x - padX)..(line.x + line.width + padX) ||
                        ly !in (glyphTop - padY)..(glyphBottom + padY)
                    ) continue
                    val dx = when {
                        lx < line.x -> line.x - lx
                        lx > line.x + line.width -> lx - (line.x + line.width)
                        else -> 0f
                    }
                    val dy = when {
                        ly < glyphTop -> glyphTop - ly
                        ly > glyphBottom -> ly - glyphBottom
                        else -> 0f
                    }
                    val dist = hypot(dx, dy)
                    if (dist < bestDist) {
                        bestDist = dist
                        bestLine = line
                        bestLx = lx
                        bestLy = ly
                    }
                } else {
                    val half = line.fontSize * 0.58f
                    val padX = max(14f * density, line.fontSize * 0.60f)
                    val padY = max(16f * density, line.fontSize * 0.70f)
                    if (lx !in (line.x - half - padX)..(line.x + half + padX) ||
                        ly !in (line.y - padY)..(line.y + line.height + padY)
                    ) continue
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
                    val dist = hypot(dx, dy)
                    if (dist < bestDist) {
                        bestDist = dist
                        bestLine = line
                        bestLx = lx
                        bestLy = ly
                    }
                }
            }
        }
        val line = bestLine ?: return null
        val axisPos = if (!line.vertical) (bestLx - line.x) else (bestLy - line.y)
        var idx = findTapCharIndex(line.charOffsets, line.text, axisPos)
        // If user grazed punctuation or whitespace, snap to an adjacent lookupable character on this line.
        val initialCp = line.text.codePointAt(idx)
        if (!isLookupChar(initialCp)) {
            val len = Character.charCount(initialCp)
            val charMid = (line.charOffsets[idx] + line.charOffsets[idx + len]) * 0.5f
            val prevIdx = if (idx > 0) idx - Character.charCount(line.text.codePointBefore(idx)) else -1
            val nextIdx = if (idx + len < line.text.length) idx + len else -1
            val prevOk = prevIdx >= 0 && isLookupChar(line.text.codePointAt(prevIdx))
            val nextOk = nextIdx >= 0 && isLookupChar(line.text.codePointAt(nextIdx))
            idx = when {
                prevOk && nextOk -> if (axisPos < charMid) prevIdx else nextIdx
                prevOk -> prevIdx
                nextOk -> nextIdx
                else -> idx
            }
        }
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
        // Where the word is: its line, or (vertical) its first few characters down the column.
        val (top, bottom) = if (!line.vertical) {
            line.baseline - line.fontSize * 0.95f to line.baseline + line.fontSize * 0.28f
        } else {
            var end = idx
            repeat(4) { if (end < line.text.length) end += Character.charCount(line.text.codePointAt(end)) }
            line.y + line.charOffsets[idx] to line.y + line.charOffsets[end.coerceAtMost(line.charOffsets.lastIndex)]
        }
        val window = IntArray(2).also { getLocationInWindow(it) }
        val shift = window[1] + chapter.marginTop - sy
        return ViewportSelection(raw, startOffset, startOffset + raw.length, top + shift, bottom + shift)
    }

    private fun isBlankPoint(viewX: Float, viewY: Float): Boolean {
        val chapter = laidOut ?: return true
        val pad = 6f * density
        val sy = if (chapter.continuous) scrollYFloat else 0f
        val first = if (chapter.continuous) 0 else (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = if (chapter.continuous) 0 else min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val lx = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val ly = viewY - chapter.marginTop + sy
            for (img in page.images) {
                if (lx in (img.dest.left - pad)..(img.dest.right + pad) &&
                    ly in (img.dest.top - pad)..(img.dest.bottom + pad)
                ) return false
            }
            val lineRange = if (chapter.continuous) {
                chapter.visibleLineRange(sy, continuousViewportHeight(chapter))
            } else {
                page.lines.indices
            }
            if (lineRange.isEmpty()) continue
            for (li in lineRange) {
                val line = page.lines[li]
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
        val sy = if (chapter.continuous) scrollYFloat else 0f
        val first = if (chapter.continuous) 0 else (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = if (chapter.continuous) 0 else min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        var bestLine: NativeTextLine? = null
        var bestLocalX = 0f
        var bestLocalY = 0f
        var bestDist = Float.MAX_VALUE

        for (slot in 0..(last - first)) {
            val page = chapter.pages[first + slot]
            val lx = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val ly = viewY - chapter.marginTop + sy
            val lineRange = if (chapter.continuous) {
                chapter.visibleLineRange(sy, continuousViewportHeight(chapter))
            } else {
                page.lines.indices
            }
            if (lineRange.isEmpty()) continue
            for (li in lineRange) {
                val line = page.lines[li]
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
        if (chapter.continuous) {
            val lines = chapter.pages.firstOrNull()?.lines ?: return null
            var low = 0
            var high = lines.lastIndex
            while (low <= high) {
                val mid = (low + high) ushr 1
                val line = lines[mid]
                when {
                    utf16Offset < line.utf16Start -> high = mid - 1
                    utf16Offset >= line.utf16End -> low = mid + 1
                    else -> return line
                }
            }
            return null
        }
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
        val sy = if (chapter.continuous) scrollYFloat else 0f
        val first = if (chapter.continuous) 0 else (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = if (chapter.continuous) 0 else min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        for (slot in 0..(last - first)) {
            val originX = chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap)
            val originY = chapter.marginTop - sy
            val page = chapter.pages[first + slot]
            val lineRange = if (chapter.continuous) {
                chapter.visibleLineRange(sy, continuousViewportHeight(chapter))
            } else {
                page.lines.indices
            }
            if (lineRange.isEmpty()) continue
            for (li in lineRange) {
                val line = page.lines[li]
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
        val sy = if (chapter.continuous) scrollYFloat else 0f
        val first = if (chapter.continuous) 0 else (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = if (chapter.continuous) 0 else min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        var left = Float.MAX_VALUE
        var top = Float.MAX_VALUE
        var right = -Float.MAX_VALUE
        var bottom = -Float.MAX_VALUE
        for (slot in 0..(last - first)) {
            val originX = chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap)
            val originY = chapter.marginTop - sy
            val page = chapter.pages[first + slot]
            val lineRange = if (chapter.continuous) {
                chapter.visibleLineRange(sy, continuousViewportHeight(chapter))
            } else {
                page.lines.indices
            }
            if (lineRange.isEmpty()) continue
            for (li in lineRange) {
                val line = page.lines[li]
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
        /** [argb] with its alpha multiplied by [fraction] (CSS opacity). */
        private fun faded(argb: Int, fraction: Float): Int {
            if (fraction >= 1f) return argb
            val a = ((argb ushr 24) * fraction.coerceIn(0f, 1f)).toInt()
            return (a shl 24) or (argb and 0x00FFFFFF)
        }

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

        private fun isLookupChar(cp: Int): Boolean = isHanOrKana(cp) || isWordToken(cp)

        /**
         * Returns the code-point start index whose visual glyph box `[offsets[i], offsets[i + len])`
         * contains `pos` (clamped to first/last character), avoiding the half-glyph leftward shift
         * that midpoint caret snapping produces.
         */
        internal fun findTapCharIndex(offsets: FloatArray, text: String, pos: Float): Int {
            if (text.isEmpty() || pos <= 0f) return 0
            var best = 0
            var i = 0
            while (i < text.length) {
                val len = Character.charCount(text.codePointAt(i))
                if (pos < offsets[i + len]) return i
                best = i
                i += len
            }
            return best
        }

        private const val CONTINUOUS_BAND_HEIGHT_PX = 1024
        private const val CONTINUOUS_BAND_PAD_X_PX = 64
        private val verticalGlyphCache = java.util.WeakHashMap<Typeface, HashMap<String, Boolean>>()

        private fun verticalPresentationForm(cp: Int, paint: Paint, tf: Typeface?): String? {
            val form = when (cp) {
                '「'.code, '“'.code -> "﹁"
                '」'.code, '”'.code -> "﹂"
                '『'.code, '‘'.code -> "﹃"
                '』'.code, '’'.code -> "﹄"
                '《'.code -> "︽"
                '》'.code -> "︾"
                '〈'.code -> "︿"
                '〉'.code -> "﹀"
                '（'.code -> "︵"
                '）'.code -> "︶"
                '【'.code -> "︻"
                '】'.code -> "︼"
                '〔'.code -> "︹"
                '〕'.code -> "︺"
                '—'.code -> "︱"
                '…'.code -> "︙"
                '：'.code -> "︰"
                else -> return null
            }
            val has = if (tf != null) {
                val map = verticalGlyphCache.getOrPut(tf) { HashMap(24) }
                map.getOrPut(form) { paint.hasGlyph(form) }
            } else {
                paint.hasGlyph(form)
            }
            return if (has) form else null
        }

        private fun shouldRotateVertical(cp: Int): Boolean =
            cp in 0x21..0x7E || cp == '「'.code || cp == '」'.code || cp == '『'.code || cp == '』'.code ||
                cp == '（'.code || cp == '）'.code || cp == '【'.code || cp == '】'.code ||
                cp == '《'.code || cp == '》'.code || cp == '〈'.code || cp == '〉'.code ||
                cp == '〔'.code || cp == '〕'.code || cp == '［'.code || cp == '］'.code ||
                cp == '｛'.code || cp == '｝'.code || cp == '〖'.code || cp == '〗'.code ||
                cp == '〘'.code || cp == '〙'.code || cp == '—'.code || cp == '…'.code ||
                cp == '‥'.code || cp == '─'.code || cp == '―'.code || cp == '⋯'.code ||
                cp == '－'.code || cp == '～'.code || cp == '〜'.code || cp == '–'.code

        private fun isCornerPunctuation(cp: Int): Boolean =
            cp == '，'.code || cp == '。'.code || cp == '、'.code || cp == '：'.code || cp == '；'.code
    }
}

/**
 * Smooth Gaussian-feathered word-blob blur for unrevealed DuChinese translation spoilers,
 * matching the desktop reader (`src/reader/mod.rs` `paint_spoiler_blur` & `src/reader/layout.rs`
 * `spoiler_blobs_*`). Draws no real glyphs while hidden, so translations are genuinely unreadable
 * until tapped.
 */
internal object SpoilerBlur {
    private const val WIDTH = 64
    private const val HEIGHT = 32
    private const val SQRT_2 = 1.41421356f

    /** Shared 64×32 white Gaussian-feathered cloud bitmap, tinted at draw time for any theme. */
    val cloudBitmap: Bitmap by lazy {
        val vals = FloatArray(WIDTH * HEIGHT)
        var peak = 0f
        for (y in 0 until HEIGHT) {
            val v = (y + 0.5f) / HEIGHT
            val gy = gaussianBox(v, 0.30f, 0.145f)
            val row = y * WIDTH
            for (x in 0 until WIDTH) {
                val u = (x + 0.5f) / WIDTH
                val gx = gaussianBox(u, 0.24f, 0.11f)
                val value = gx * gy
                vals[row + x] = value
                if (value > peak) peak = value
            }
        }
        val scale = if (peak > 0f) 1f / peak else 1f
        val pixels = IntArray(WIDTH * HEIGHT) { i ->
            val a = (vals[i] * scale * 255f).roundToInt().coerceIn(0, 255)
            Color.argb(a, 255, 255, 255)
        }
        Bitmap.createBitmap(pixels, WIDTH, HEIGHT, Bitmap.Config.ARGB_8888)
    }

    /** Abramowitz & Stegun 7.1.26 approximation of `erf(x)` (max error 1.5e-7). */
    private fun erfApprox(x: Float): Float {
        val sign = when {
            x < 0f -> -1f
            x > 0f -> 1f
            else -> 0f
        }
        val ax = abs(x)
        val t = 1f / (1f + 0.3275911f * ax)
        val y = 1f - (((((1.0614054f * t - 1.453152f) * t) + 1.4214137f) * t - 0.28449674f) * t +
            0.2548296f) * t * exp(-ax * ax)
        return sign * y
    }

    /** 1D box `[a, 1 - a]` convolved with a Gaussian of std `sigma`, tapered to zero at edges. */
    private fun gaussianBox(t: Float, a: Float, sigma: Float): Float {
        val s = sigma * SQRT_2
        val raw = 0.5f * (erfApprox((t - a) / s) - erfApprox((t - (1f - a)) / s))
        val edge = (min(t, 1f - t) / 0.08f).coerceIn(0f, 1f)
        val smoothEdge = edge * edge * (3f - 2f * edge)
        return max(0f, raw * smoothEdge)
    }

    internal fun wordWeight(text: String, start: Int, end: Int): Float {
        var h = 0u
        var dense = 0
        var i = start
        while (i < end) {
            val cp = text.codePointAt(i)
            h = h * 31u + cp.toUInt()
            if (Character.isLetterOrDigit(cp)) {
                dense++
            }
            i += Character.charCount(cp)
        }
        val lenBias = (min(dense, 7) / 7f) * 0.14f
        val jitter = ((h % 11u).toFloat() / 10f) * 0.18f
        return min(1f, 0.68f + lenBias + jitter)
    }

    fun drawLine(
        canvas: Canvas,
        line: NativeTextLine,
        spoilerRange: IntRange,
        darkTheme: Boolean,
        paint: Paint,
        tmpRect: RectF,
    ) {
        val text = line.text
        val offsets = line.charOffsets
        val maxLen = min(text.length, offsets.lastIndex)
        if (maxLen <= 0) return
        val rangeStart = (spoilerRange.first - line.utf16Start).coerceIn(0, maxLen)
        val rangeEnd = (spoilerRange.last + 1 - line.utf16Start).coerceIn(rangeStart, maxLen)
        if (rangeEnd <= rangeStart) return

        val fp = line.fontSize
        val baseAlpha = if (darkTheme) 0.42f else 0.38f
        val bitmap = cloudBitmap
        val padX = if (line.vertical) fp * 0.42f else fp * 0.45f
        val padY = fp * 0.42f
        val verticalHalf = fp * 0.30f

        var i = rangeStart
        while (i < rangeEnd) {
            while (i < rangeEnd) {
                val cp = text.codePointAt(i)
                if (!isSpoilerSpace(cp)) break
                i += Character.charCount(cp)
            }
            if (i >= rangeEnd) break
            val wordStart = i
            while (i < rangeEnd) {
                val cp = text.codePointAt(i)
                if (isSpoilerSpace(cp)) break
                i += Character.charCount(cp)
            }
            val wordEnd = i

            var s = wordStart
            while (s < wordEnd) {
                var e = s + Character.charCount(text.codePointAt(s))
                while (e < wordEnd && (offsets[e] - offsets[s]) < fp * 1.9f) {
                    e += Character.charCount(text.codePointAt(e))
                }
                if (e < wordEnd && e + Character.charCount(text.codePointAt(e)) >= wordEnd) {
                    e = wordEnd
                }
                val alpha = (baseAlpha * wordWeight(text, s, e)).coerceIn(0.12f, 0.72f)
                paint.alpha = (alpha * 255f).roundToInt().coerceIn(0, 255)
                if (!line.vertical) {
                    val x0 = line.x + offsets[s]
                    val x1 = line.x + offsets[e]
                    if (x1 > x0) {
                        var hasTall = false
                        var hasDesc = false
                        var k = s
                        while (k < e) {
                            val ch = text[k]
                            if (!hasTall && (ch.isUpperCase() || ch == 'b' || ch == 'd' || ch == 'f' ||
                                    ch == 'h' || ch == 'k' || ch == 'l' || ch == 't')
                            ) {
                                hasTall = true
                            }
                            if (!hasDesc && (ch == 'g' || ch == 'j' || ch == 'p' || ch == 'q' || ch == 'y')) {
                                hasDesc = true
                            }
                            if (hasTall && hasDesc) break
                            k++
                        }
                        val y0 = line.baseline - fp * if (hasTall) 0.68f else 0.54f
                        val y1 = line.baseline + fp * if (hasDesc) 0.14f else 0.02f
                        tmpRect.set(x0 - padX, y0 - padY, x1 + padX, y1 + padY)
                        canvas.drawBitmap(bitmap, null, tmpRect, paint)
                    }
                } else {
                    val y0 = line.y + offsets[s]
                    val y1 = line.y + offsets[e]
                    if (y1 > y0) {
                        tmpRect.set(line.x - verticalHalf - padX, y0 - padY, line.x + verticalHalf + padX, y1 + padY)
                        canvas.drawBitmap(bitmap, null, tmpRect, paint)
                    }
                }
                s = e
            }
        }
    }

    private fun isSpoilerSpace(cp: Int): Boolean =
        cp == ' '.code || cp == '\u3000'.code || Character.isWhitespace(cp)
}
