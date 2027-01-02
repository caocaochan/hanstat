package io.github.caocaochan.hanstat

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.RenderNode
import android.graphics.Typeface
import android.os.SystemClock
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.viewinterop.AndroidView
import io.github.caocaochan.hanstat.readerbridge.RubyRunInput
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import io.github.caocaochan.hanstat.readerbridge.typesetIsPinyinReading
import io.github.caocaochan.hanstat.readerbridge.typesetPlaceRuby
import io.github.caocaochan.hanstat.readerbridge.typesetRubySize
import java.util.IdentityHashMap
import java.util.Locale
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The place in the chapter once it is laid out anew. It stays while the page shown holds it: taking the start of the
 * page instead would go back a little with every change between full screen and controls, whose pages differ.
 */
internal fun placeAfterLayout(place: Int, page: ReaderPage): Int =
    if (place in page.start until (page.next ?: Int.MAX_VALUE)) place else page.start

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
) {
    /** How much of the chapter is read: all of it once only the footer is left. */
    val readFraction get() = if (atBottom) 1f else chapterFraction
}

internal data class ViewportSelection(
    val text: String,
    val offset: Int,
    val endOffset: Int,
    /** A tapped word's top and bottom on screen (window px), so the popup can stay off it. */
    val wordTop: Float = Float.NaN,
    val wordBottom: Float = Float.NaN,
    /** Horizontal tap coordinate (window px), so wide side-docked lookups can flip left/right. */
    val wordX: Float = Float.NaN,
)

internal class ReaderViewportController {
    internal var view: NativePageView? by mutableStateOf(null)

    fun turnImmediate(offset: Int): Boolean = view?.turnImmediate(offset) == true

    fun scrollByPage(forward: Boolean): Boolean = view?.scrollByPage(forward) == true

    fun currentScrollOffset(): Int? = view?.currentScrollOffset()

    fun currentScrollSnapshot(): ReaderScrollProgress? = view?.currentScrollSnapshot()

    fun currentPageHasIllustration(): Boolean = view?.currentPageHasIllustration() == true

    fun roomBelowPage(): Float = view?.roomBelowPage() ?: 0f

    fun setLookupOverlay(ranges: List<IntRange>, covered: Boolean) {
        view?.setLookupOverlay(ranges, covered)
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
    allSearchMatches: List<IntRange> = emptyList(),
    lookupHighlights: List<IntRange> = emptyList(),
    knownJapaneseWords: List<String> = emptyList(),
    knownJapaneseVersion: Int = 0,
    vocabMatcher: VocabMatcher? = null,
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
    isBookRead: Boolean = false,
    onMarkBookRead: (() -> Unit)? = null,
    chapterReady: Boolean = true,
    nextChapter: ReaderChapter? = null,
    vnPanel: Boolean = false,
    revealEndOffset: Int = Int.MAX_VALUE,
    onFirstSize: ((PageSize) -> Unit)? = null,
    loading: @Composable () -> Unit = {},
) {
    val density = LocalBaseDensity.current
    val resources = LocalResources.current
    val einkSettings = LocalEInkSettings.current
    BoxWithConstraints(modifier.clipToBounds()) {
        val widthPx = constraints.maxWidth
        val heightPx = constraints.maxHeight
        if (onFirstSize != null && widthPx > 0 && heightPx > 0) {
            LaunchedEffect(Unit) { onFirstSize(PageSize(widthPx, heightPx, density.density, density.fontScale)) }
        }
        val fullPageDrawable = chapter.fullPageIllustration?.drawable
        val syncBitmap = remember(chapter, fullPageDrawable) {
            chapter.source?.illustration ?: fullPageDrawable?.let { FixtureBitmapCache.get(it) }
        }
        val fontKey = ReaderTypefaces.key(layout.font, language)
        val syncLaidOut = remember(
            chapterReady, language, chapter, syncBitmap, widthPx, heightPx, density.fontScale, layout, fontKey, knownJapaneseVersion,
        ) {
            if (!chapterReady || widthPx <= 0 || heightPx <= 0) null
            else if (fullPageDrawable != null && syncBitmap == null) null
            else NativeReaderLayoutEngine.cachedLayout(
                language, chapter, syncBitmap, widthPx, heightPx, density.fontScale, layout, knownJapaneseVersion,
            )
        }
        val asyncLaidOut by produceState(
            initialValue = syncLaidOut,
            key1 = Triple(chapterReady, chapter, language),
            key2 = Triple(widthPx, heightPx, density.fontScale),
            key3 = Triple(layout, fontKey, knownJapaneseVersion),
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
                    knownJapaneseWords = knownJapaneseWords,
                    knownJaVersion = knownJapaneseVersion,
                    vocabMatcher = vocabMatcher,
                )
            }
        }
        val laidOut = syncLaidOut ?: asyncLaidOut
        LaunchedEffect(nextChapter, laidOut, language, widthPx, heightPx, density.fontScale, layout, fontKey, knownJapaneseVersion) {
            val next = nextChapter ?: return@LaunchedEffect
            if (laidOut == null || widthPx <= 0 || heightPx <= 0) return@LaunchedEffect
            if (NativeReaderLayoutEngine.cachedLayout(
                    language, next, next.source?.illustration, widthPx, heightPx, density.fontScale, layout, knownJapaneseVersion,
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
                    knownJapaneseWords = knownJapaneseWords,
                    knownJaVersion = knownJapaneseVersion,
                    vocabMatcher = vocabMatcher,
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
                    view.vnPanel = vnPanel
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
                    view.applyBoldEnhancement(layout.effectiveBoldEnhancement)
                    view.hasPreviousChapter = hasPreviousChapter
                    view.hasNextChapter = hasNextChapter
                    view.onMarkBookRead = onMarkBookRead
                    view.isBookRead = isBookRead
                    view.performance = performance
                    if (laidOut != null) {
                        view.show(
                            chapter = laidOut,
                            sourceOffset = offset,
                            language = language,
                            font = layout.font,
                            palette = palette,
                            match = match,
                            allSearchMatches = allSearchMatches,
                            lookupHighlights = lookupHighlights,
                            saved = savedHighlights,
                            spoken = spokenHighlight,
                            vocabulary = vocabulary,
                            spoilerRanges = spoilerRanges,
                            revealedSpoilers = revealedSpoilers,
                            links = links,
                            useImperativeLookupOverlay = useImperativeLookupOverlay,
                            revealEndOffset = revealEndOffset,
                        )
                    } else {
                        view.pausePage(palette.base.toArgb())
                    }
                },
            )
            if (laidOut == null) Box(Modifier.matchParentSize().then(if (vnPanel) Modifier else Modifier.background(palette.base))) { loading() }
        }
    }
}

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
    var onMarkBookRead: (() -> Unit)? = null
    var isBookRead: Boolean = false
        set(value) {
            if (field != value) invalidate()
            field = value
        }
    var performance: ReaderPerformance? = null
    private var einkSettings: EInkSettings = EInkSettings()
    private var layoutBoldEnhancement: Int = 0
    private var appliedBooxDither: Boolean? = null

    fun applyBoldEnhancement(level: Int) {
        val clamped = level.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        if (layoutBoldEnhancement != clamped) {
            layoutBoldEnhancement = clamped
            if (BuildConfig.EREADER_BUILD) {
                clearRenderNodeCaches()
                invalidate()
            }
        }
    }

    fun applyEInkSettings(settings: EInkSettings) {
        val changed = einkSettings != settings
        einkSettings = settings
        if (keepScreenOn != settings.keepScreenOn) {
            keepScreenOn = settings.keepScreenOn
        }
        val filter = if (settings.grayscaleImages) EInkAndroidGrayscaleFilter else null
        if (bitmapPaint.colorFilter !== filter) {
            bitmapPaint.colorFilter = filter
            clearRenderNodeCaches()
            invalidate()
        } else if (changed) {
            clearRenderNodeCaches()
            invalidate()
        }
        if (isAttachedToWindow && settings.useOnyxEpd && appliedBooxDither != settings.booxDither) {
            appliedBooxDither = settings.booxDither
            EInkEpdBridge.applyDither(settings.booxDither)
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        appliedBooxDither = null
        if (einkSettings.useOnyxEpd) {
            appliedBooxDither = einkSettings.booxDither
            EInkEpdBridge.applyDither(einkSettings.booxDither)
        }
    }

    private fun applyBoldStroke(paint: Paint, sizePx: Float, ruby: Boolean = false) {
        val level = if (BuildConfig.EREADER_BUILD) {
            layoutBoldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        } else {
            einkSettings.boldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        }
        if (level <= 0) {
            paint.style = Paint.Style.FILL
            paint.strokeWidth = 0f
        } else {
            val maxRatio = if (ruby) 0.024f else 0.048f
            paint.style = Paint.Style.FILL_AND_STROKE
            paint.strokeJoin = Paint.Join.ROUND
            paint.strokeCap = Paint.Cap.ROUND
            paint.strokeWidth = sizePx * (level / EINK_BOLD_ENHANCEMENT_MAX.toFloat()) * maxRatio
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

    /** The free height in px under the text of the page on screen; 0 where columns run downwards. */
    fun roomBelowPage(): Float {
        val chapter = laidOut ?: return 0f
        if (chapter.continuous || chapter.vertical || chapter.pages.isEmpty()) return 0f
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        val bottom = (first..last).maxOf { idx ->
            val page = chapter.pages[idx]
            maxOf(
                page.lines.maxOfOrNull { it.y + it.height } ?: 0f,
                page.images.maxOfOrNull { it.dest.bottom } ?: 0f,
                page.boxes.maxOfOrNull { it.bottom } ?: 0f,
            )
        }
        return (height - chapter.marginTop - bottom).coerceAtLeast(0f)
    }

    private var laidOut: LaidOutChapter? = null
    private var language: BookLanguage = BookLanguage.Simplified
    private var font: ReaderFont = ReaderFont.Serif
    private var palette: YeduPalette? = null
    private var darkTheme: Boolean = false
    var vnPanel = false
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }
    private var revealEndOffset: Int = Int.MAX_VALUE

    private fun visibleLocalEnd(line: NativeTextLine): Int {
        val cutoff = revealEndOffset
        if (cutoff == Int.MAX_VALUE || line.utf16End <= line.utf16Start) return line.text.length
        if (cutoff <= line.utf16Start) return 0
        if (cutoff >= line.utf16End) return line.text.length
        var len = (cutoff - line.utf16Start).coerceIn(0, line.text.length)
        if (len > 0 && len < line.text.length && line.text[len - 1].isHighSurrogate()) {
            len -= 1
        }
        return len
    }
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
    private var lookupHighlightArgb: Int = 0xFFF9E2AF.toInt()
    private var searchMatchArgb: Int = 0xFFFAB387.toInt()

    private var presenting = false
    private var offset = 0
    private var appliedPropOffset = Int.MIN_VALUE
    private var pageIndex = 0
    private var lastReportedPage: ReaderPage? = null
    private var matchRange: IntRange? = null
    private var allSearchMatchRanges: List<IntRange> = emptyList()
    private var lookupHighlightRanges: List<IntRange> = emptyList()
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
    private var drawn = false

    // Active native text selection state (UTF-16 offsets, [selectionStart, selectionEnd)).
    private var selectionStart = -1
    private var selectionEnd = -1
    private var selectionAnchor = -1
    private var dragOriginX = 0f
    private var dragOriginY = 0f
    private var dragMoved = false
    private var dragMode = DragMode.None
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
    private val invertBitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply {
        colorFilter = ColorMatrixColorFilter(
            ColorMatrix(
                floatArrayOf(
                    -1f, 0f, 0f, 0f, 255f,
                    0f, -1f, 0f, 0f, 255f,
                    0f, 0f, -1f, 0f, 255f,
                    0f, 0f, 0f, 1f, 0f,
                ),
            ),
        )
    }
    private val spoilerPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var spoilerTintArgb = 0
    private val tmpRect = RectF()
    private val tmpTextBounds = android.graphics.Rect()
    private val handleRadius = 7f * density
    private val handleHitRadius = 26f * density
    private val highlightRadius = 3f * density
    // VN supplies its own controls and scrolls only the current slide.
    private val footerHeightPx get() = if (vnPanel) 0f else 92f * density
    private val footerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 14f * density
        textAlign = Paint.Align.CENTER
    }
    private val reedPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }

    private val reedPathCache = IdentityHashMap<androidx.compose.ui.graphics.Path, android.graphics.Path>()

    private fun drawReedOnCanvas(
        canvas: Canvas,
        glyph: Glyph,
        x: Float,
        y: Float,
        sizePx: Float,
        colorArgb: Int,
    ) {
        val factor = sizePx / 24f
        reedPaint.color = colorArgb
        canvas.save()
        canvas.translate(x, y)
        canvas.scale(factor, factor)
        for (part in glyph.paths) {
            val androidPath = reedPathCache.getOrPut(part.path) { part.path.asAndroidPath() }
            if (part.width == 0f) {
                reedPaint.style = Paint.Style.FILL
                canvas.drawPath(androidPath, reedPaint)
            } else {
                reedPaint.style = Paint.Style.STROKE
                reedPaint.strokeWidth = part.width
                canvas.drawPath(androidPath, reedPaint)
            }
        }
        canvas.restore()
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
        val maxPageNodes = if (BuildConfig.EREADER_BUILD) 3 else 6
        if (pageRenderNodes.size > maxPageNodes) {
            val oldestKey = pageRenderNodes.keys.firstOrNull { it != pIdx }
            if (oldestKey != null) pageRenderNodes.remove(oldestKey)?.discardDisplayList()
        }
        return node
    }

    private fun prewarmAdjacentPageNode() {
        if (!presenting || !isAttachedToWindow || !isHardwareAccelerated) return
        val chapter = laidOut ?: return
        if (chapter.continuous || chapter.pages.isEmpty()) return
        val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        val nextIdx = last + 1
        if (nextIdx in chapter.pages.indices && pageRenderNodes[nextIdx]?.hasDisplayList() != true) {
            recordPageRenderNode(chapter, nextIdx)
        }
        val prevIdx = first - 1
        if (prevIdx in chapter.pages.indices && pageRenderNodes[prevIdx]?.hasDisplayList() != true) {
            recordPageRenderNode(chapter, prevIdx)
        }
    }

    override fun onDetachedFromWindow() {
        appliedBooxDither = null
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
                if (!nextFooterRect.isEmpty && nextFooterRect.contains(e.x, e.y)) {
                    if (hasNextChapter) onChapterAdvance(true) else onMarkBookRead?.invoke()
                    return true
                }
            }
            val imageLink = onLinkTap?.let { linkedImageAt(e.x, e.y) }
            if (imageLink != null) {
                onLinkTap?.invoke(imageLink)
                return true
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
            if (!chapter.continuous && einkSettings.tapZonesEnabled && !einkSettings.tapWordBeforeTurn) {
                val zoneAction = resolveEInkTapZone(
                    x = e.x,
                    y = e.y,
                    width = width.toFloat(),
                    height = height.toFloat(),
                    vertical = chapter.vertical,
                    preset = einkSettings.tapZonePreset,
                )
                when (zoneAction) {
                    EInkTapAction.Previous -> onPageSwipe(false)
                    EInkTapAction.Next -> onPageSwipe(true)
                    EInkTapAction.ToggleControls -> (onToggleControlsTap ?: onBlankTap)?.invoke()
                }
                return true
            }
            val strictWordHit = !chapter.continuous && einkSettings.tapZonesEnabled && einkSettings.tapWordBeforeTurn
            val wordHandler = onWordTap
            if (wordHandler != null) {
                val perf = lookupPerformance
                perf?.begin("Yedu.reader.lookup.${language.dictCode}")
                val tapSelection = buildTapLookupSelection(e.x, e.y, strictBounds = strictWordHit)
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
            if (!einkSettings.swipeToTurn) return false
            val dx = e2.x - e1.x
            val dy = e2.y - e1.y
            if (abs(dx) < width * 0.14f || abs(dx) < 1.35f * abs(dy)) return false
            onPageSwipe(if (chapter.vertical) dx > 0 else dx < 0)
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (!presenting) return
            val hit = hitTestOffset(e.x, e.y) ?: return
            if (revealEndOffset != Int.MAX_VALUE && hit >= revealEndOffset) return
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

    fun setLookupOverlay(ranges: List<IntRange>, covered: Boolean) {
        val changed = lookupHighlightRanges != ranges
        lookupHighlightRanges = ranges
        isFocusable = !covered
        importantForAccessibility = if (covered) {
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else {
            View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
        if (changed || !covered) invalidate()
    }

    fun show(
        chapter: LaidOutChapter,
        sourceOffset: Int,
        language: BookLanguage,
        font: ReaderFont,
        palette: YeduPalette,
        match: IntRange?,
        allSearchMatches: List<IntRange> = emptyList(),
        saved: List<IntRange>,
        spoken: IntRange?,
        vocabulary: VocabularyOverlay,
        lookupHighlights: List<IntRange> = emptyList(),
        spoilerRanges: List<IntRange> = emptyList(),
        revealedSpoilers: Set<Int> = emptySet(),
        links: List<ReaderLink> = emptyList(),
        useImperativeLookupOverlay: Boolean = false,
        revealEndOffset: Int = Int.MAX_VALUE,
    ) {
        val resumed = !presenting
        presenting = true
        val chapterChanged = laidOut !== chapter
        val revealChanged = this.revealEndOffset != revealEndOffset
        val propChanged = appliedPropOffset != sourceOffset
        val moved = offset != sourceOffset
        val styleChanged = this.language != language || this.font != font || this.palette != palette
        val staticContentChanged = chapterChanged || styleChanged ||
            this.vocabulary != vocabulary || this.spoilerRanges != spoilerRanges ||
            this.revealedSpoilers != revealedSpoilers || this.links != links
        val effectiveLookupHighlights = if (useImperativeLookupOverlay) {
            if (chapterChanged) emptyList() else lookupHighlightRanges
        } else {
            lookupHighlights
        }
        val highlightsChanged = staticContentChanged || matchRange != match ||
            allSearchMatchRanges != allSearchMatches ||
            lookupHighlightRanges != effectiveLookupHighlights || savedHighlights != saved ||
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
        textArgb = palette.bodyInk.toArgb()
        mutedArgb = palette.muted.toArgb()
        borderArgb = palette.border.toArgb()
        accentArgb = palette.accent.toArgb()
        tealArgb = palette.teal.toArgb()
        mauveArgb = palette.mauve.toArgb()
        lookupHighlightArgb = palette.yellow.toArgb()
        searchMatchArgb = palette.peach.toArgb()
        val words = palette.wordColors
        redArgb = words[0].toArgb()
        newArgb = words[1].toArgb()
        yellowArgb = words[2].toArgb()
        youngArgb = words[3].toArgb()
        greenArgb = words[4].toArgb()
        matchRange = match
        allSearchMatchRanges = allSearchMatches
        lookupHighlightRanges = effectiveLookupHighlights
        savedHighlights = saved
        spokenHighlight = spoken
        this.vocabulary = vocabulary
        this.spoilerRanges = spoilerRanges
        this.revealedSpoilers = revealedSpoilers
        this.links = links
        this.revealEndOffset = revealEndOffset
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
            } else if (styleChanged || highlightsChanged || revealChanged) {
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
        } else if (styleChanged || highlightsChanged || revealChanged) {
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
        onMarkBookRead = null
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
                    val visEnd = visibleLocalEnd(line)
                    if (visEnd <= 0) continue
                    if (sb.isNotEmpty()) sb.append(' ')
                    sb.append(if (visEnd >= line.text.length) line.text else line.text.substring(0, visEnd))
                }
            }
        } else {
            val first = (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
            val last = min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
            for (i in first..last) {
                for (line in chapter.pages[i].lines) {
                    if (sb.length >= 1_500) break
                    if (unrevealedSpoilerFor(line) != null) continue
                    val visEnd = visibleLocalEnd(line)
                    if (visEnd <= 0) continue
                    if (sb.isNotEmpty()) sb.append(' ')
                    sb.append(if (visEnd >= line.text.length) line.text else line.text.substring(0, visEnd))
                }
            }
        }
        info.contentDescription = if (sb.isNotEmpty()) sb.toString() else "Illustration"
    }

    override fun onDraw(canvas: Canvas) {
        val clipSave = canvas.save()
        try {
            canvas.clipRect(0, 0, width, height)
            if (!vnPanel) canvas.drawColor(baseArgb)
            val chapter = laidOut
            if (chapter == null || !presenting || chapter.pages.isEmpty()) return
            if (!drawn) {
                drawn = true
                if (canvas.isHardwareAccelerated) viewTreeObserver.registerFrameCommitCallback(FirstScreen::shown) else post(FirstScreen::shown)
            }

            if (chapter.continuous) {
                drawContinuous(canvas, chapter)
                pendingPerfTrace?.let { trace ->
                    pendingPerfTrace = null
                    performance?.finish(trace)
                }
                return
            }

            drawPaged(canvas, chapter)
            if (BuildConfig.PERFORMANCE_BENCHMARK) StartSteps.mark("page ${width}x$height/${chapter.pages.size}")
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
        val lookupHls = lookupHighlightRanges
        val activeSel = hasSelection()
        val hasDynamic = hasSaved || spoken != null || match != null || lookupHls.isNotEmpty() || activeSel
        val useRenderNode = revealEndOffset == Int.MAX_VALUE && canvas.isHardwareAccelerated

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
                    drawDynamicHighlightsForLine(canvas, line, hasSaved, spoken, match, lookupHls, activeSel)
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

        if (useRenderNode && (
                (last + 1 in chapter.pages.indices && pageRenderNodes[last + 1]?.hasDisplayList() != true) ||
                (first - 1 in chapter.pages.indices && pageRenderNodes[first - 1]?.hasDisplayList() != true)
            )
        ) {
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
        lookupHls: List<IntRange>,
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
        if (allSearchMatchRanges.isNotEmpty()) {
            for (span in allSearchMatchRanges) {
                if (span == match) continue
                if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                if (BuildConfig.EREADER_BUILD) {
                    drawMonochromeBoxHighlight(canvas, line, span.first, span.last + 1, strokeDp = 1.0f, dashed = true)
                } else {
                    fillPaint.color = withAlpha(lookupHighlightArgb, 0.28f)
                    drawRangeHighlight(canvas, line, span.first, span.last + 1, fillPaint, false)
                }
            }
        }
        if (match != null && match.last + 1 > line.utf16Start && match.first < line.utf16End) {
            if (BuildConfig.EREADER_BUILD) {
                drawMonochromeBoxHighlight(canvas, line, match.first, match.last + 1, strokeDp = 1.6f, dashed = false)
            } else {
                fillPaint.color = withAlpha(searchMatchArgb, 0.44f)
                drawRangeHighlight(canvas, line, match.first, match.last + 1, fillPaint, false)
            }
        }
        if (lookupHls.isNotEmpty()) {
            if (BuildConfig.EREADER_BUILD) {
                einkPatternPaint.color = textArgb
                einkPatternPaint.pathEffect = null
                einkPatternPaint.strokeWidth = 2.2f * density
                for (span in lookupHls) {
                    if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                    drawRangeHighlight(canvas, line, span.first, span.last + 1, einkPatternPaint, true)
                }
            } else {
                fillPaint.color = withAlpha(lookupHighlightArgb, 0.35f)
                for (span in lookupHls) {
                    if (span.last + 1 <= line.utf16Start || span.first >= line.utf16End) continue
                    drawRangeHighlight(canvas, line, span.first, span.last + 1, fillPaint, false)
                }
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
                if (vocabUnderline && page.lines[firstLine].let { !it.vertical }) {
                    if (BuildConfig.EREADER_BUILD) {
                        drawBatchedHorizontalMonochromeVocabUnderlines(canvas, page.lines, firstLine, lastLine, vocabRanges)
                    } else {
                        drawBatchedHorizontalVocabUnderlines(canvas, page.lines, firstLine, lastLine, vocabRanges)
                    }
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
                val visEnd = visibleLocalEnd(line)
                if (visEnd <= 0) continue
                val hiddenSpoiler = unrevealedSpoilerFor(line)
                if (hiddenSpoiler != null) {
                    drawSpoilerBlur(canvas, line, hiddenSpoiler)
                    continue
                }
                if (!line.vertical) {
                    if (line.runs != null || line.italic || line.alpha < 1f || line.letterSpacing != 0f ||
                        line.colorArgb != null || line.underline || line.overline || line.strike ||
                        line.emphasis.isNotEmpty() || line.valign != 0 || line.family != 0 ||
                        line.smallCaps || line.syntheticSmallCaps
                    ) {
                        applyLineLook(line)
                        textPaint.textAlign = Paint.Align.LEFT
                        if (line.runs != null) drawStyledRuns(canvas, line, visEnd) else drawHorizontalWithDecorations(canvas, line, visEnd)
                        textPaint.letterSpacing = 0f
                        textPaint.fontFeatureSettings = null
                        lastSize = -1f
                        lastBold = -1
                        lastMuted = -1
                    } else {
                        if (lastSize < 0f) textPaint.textAlign = Paint.Align.LEFT
                        if (line.fontSize != lastSize) {
                            textPaint.textSize = line.fontSize
                            applyBoldStroke(textPaint, line.fontSize)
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
                        line.drawHorizontalRange(canvas, textPaint, 0, visEnd, line.baseline)
                        if (line.hyphenated && visEnd == line.text.length) {
                            canvas.drawText("-", line.x + line.charOffsets[visEnd], line.baseline, textPaint)
                        }
                    }
                    if (line.ruby.isNotEmpty()) {
                        val placed = getOrBuildHorizontalRuby(line, regularTf)
                        val rSize = placed.fontSize
                        if (rSize != lastRubySize) {
                            rubyPaint.textSize = rSize
                            applyBoldStroke(rubyPaint, rSize, ruby = true)
                            lastRubySize = rSize
                        }
                        val rubyBaseline = line.baseline - line.fontSize * 0.96f
                        val prevAlign = rubyPaint.textAlign
                        rubyPaint.textAlign = Paint.Align.LEFT
                        val bookRubyArgb = if (BuildConfig.EREADER_BUILD) textArgb else withAlpha(textArgb, 0.90f)
                        val genRubyArgb = if (BuildConfig.EREADER_BUILD) mutedArgb else withAlpha(mutedArgb, 0.90f)
                        val runs = placed.runs
                        val pinyinTf = ReaderTypefaces.pinyinTypeface(font)
                        val bookLocale = Locale.forLanguageTag(language.tag)
                        var curPinyin = false
                        rubyPaint.typeface = regularTf
                        rubyPaint.textLocale = bookLocale
                        for (ri in runs.indices) {
                            val run = runs[ri]
                            if (run.baseEnd > visEnd) continue
                            if (run.pinyin != curPinyin) {
                                curPinyin = run.pinyin
                                rubyPaint.typeface = if (curPinyin) pinyinTf else regularTf
                                rubyPaint.textLocale = if (curPinyin) Locale.US else bookLocale
                            }
                            rubyPaint.color = if (run.generated) genRubyArgb else bookRubyArgb
                            val chars = run.chars
                            val xs = run.positions
                            for (ci in chars.indices) {
                                canvas.drawText(chars[ci], xs[ci], rubyBaseline, rubyPaint)
                            }
                        }
                        if (curPinyin) {
                            rubyPaint.typeface = regularTf
                            rubyPaint.textLocale = bookLocale
                        }
                        rubyPaint.textAlign = prevAlign
                    }
                } else {
                    applyLineLook(line)
                    drawVerticalLine(canvas, line, visEnd)
                    lastSize = -1f
                    lastBold = -1
                    lastMuted = -1
                }
            }
            textPaint.letterSpacing = 0f
        }

        // 3b. Drop caps (floated / ::first-letter initials).
        if (page.dropCaps.isNotEmpty()) {
            textPaint.textAlign = Paint.Align.LEFT
            textPaint.letterSpacing = 0f
            textPaint.fontFeatureSettings = null
            for (dc in page.dropCaps) {
                if (dc.baseline < minY || dc.baseline - dc.fontSize > maxY) continue
                textPaint.textSize = dc.fontSize
                applyBoldStroke(textPaint, dc.fontSize)
                textPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, dc.bold, dc.italic, language, dc.family)
                textPaint.color = resolveBookTextColor(dc.colorArgb, muted = false, alpha = dc.alpha)
                canvas.drawText(dc.text, dc.x, dc.baseline, textPaint)
            }
        }

        // 4. Illustrations (direct Bitmap blits, with optional dark-mode inversion).
        for (img in page.images) {
            if (img.dest.bottom < minY || img.dest.top > maxY) continue
            if (!img.bitmap.isRecycled) {
                val p = if (img.filterInvert && darkTheme && !einkSettings.grayscaleImages) invertBitmapPaint else bitmapPaint
                canvas.drawBitmap(img.bitmap, null, img.dest, p)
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
                val visEnd = visibleLocalEnd(line)
                if (visEnd <= 0) continue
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
                    val localStart = (span.first - line.utf16Start).coerceIn(0, visEnd)
                    val localEnd = (span.last + 1 - line.utf16Start).coerceIn(localStart, visEnd)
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

    /** Batches horizontal e-ink monochrome vocab underlines per mark kind via `canvas.drawLines`. */
    private fun drawBatchedHorizontalMonochromeVocabUnderlines(
        canvas: Canvas,
        lines: List<NativeTextLine>,
        firstLine: Int,
        lastLine: Int,
        vocabRanges: Map<VocabularyMark, List<IntRange>>,
    ) {
        einkPatternPaint.color = textArgb
        val doubleOffsetPx = 2.4f * density
        for ((kind, spans) in vocabRanges) {
            if (spans.isEmpty()) continue
            val isDouble = kind == VocabularyMark.Young
            when (kind) {
                VocabularyMark.Unseen -> {
                    einkPatternPaint.pathEffect = null
                    einkPatternPaint.strokeWidth = 1.7f * density
                }
                VocabularyMark.New -> {
                    einkPatternPaint.pathEffect = einkDottedEffect
                    einkPatternPaint.strokeWidth = 1.7f * density
                }
                VocabularyMark.Learning -> {
                    einkPatternPaint.pathEffect = einkDashedEffect
                    einkPatternPaint.strokeWidth = 1.5f * density
                }
                VocabularyMark.Young -> {
                    einkPatternPaint.pathEffect = null
                    einkPatternPaint.strokeWidth = 1.05f * density
                }
                VocabularyMark.Mature -> {
                    einkPatternPaint.pathEffect = einkLongDashEffect
                    einkPatternPaint.strokeWidth = 1.1f * density
                }
            }
            val halfStroke = if (isDouble) 0f else einkPatternPaint.strokeWidth / 2f
            var count = 0
            for (i in firstLine..lastLine) {
                val line = lines[i]
                if (line.utf16End <= line.utf16Start || unrevealedSpoilerFor(line) != null) continue
                val visEnd = visibleLocalEnd(line)
                if (visEnd <= 0) continue
                var lo = 0
                var hi = spans.size
                while (lo < hi) {
                    val mid = (lo + hi) ushr 1
                    if (spans[mid].last + 1 <= line.utf16Start) lo = mid + 1 else hi = mid
                }
                val gap = max(2f * density, line.fontSize * 0.08f) / 2f
                val inset = gap + halfStroke
                val uy = line.baseline + line.fontSize * (if (isDouble) 0.13f else 0.16f)
                var idx = lo
                while (idx < spans.size) {
                    val span = spans[idx]
                    if (span.first >= line.utf16End) break
                    val localStart = (span.first - line.utf16Start).coerceIn(0, visEnd)
                    val localEnd = (span.last + 1 - line.utf16Start).coerceIn(localStart, visEnd)
                    if (localEnd > localStart) {
                        val left = line.x + line.charOffsets[localStart] + inset
                        val right = max(left, line.x + line.charOffsets[localEnd] - inset)
                        val needed = if (isDouble) 8 else 4
                        if (count + needed > underlineBuf.size) {
                            underlineBuf = underlineBuf.copyOf(max(underlineBuf.size * 2, count + needed))
                        }
                        underlineBuf[count] = left
                        underlineBuf[count + 1] = uy
                        underlineBuf[count + 2] = right
                        underlineBuf[count + 3] = uy
                        count += 4
                        if (isDouble) {
                            underlineBuf[count] = left
                            underlineBuf[count + 1] = uy + doubleOffsetPx
                            underlineBuf[count + 2] = right
                            underlineBuf[count + 3] = uy + doubleOffsetPx
                            count += 4
                        }
                    }
                    idx++
                }
            }
            if (count > 0) {
                canvas.drawLines(underlineBuf, 0, count, einkPatternPaint)
            }
        }
        einkPatternPaint.pathEffect = null
    }

    private fun getOrBuildHorizontalRuby(line: NativeTextLine, regularTf: Typeface): PlacedRubyLine {
        val cached = line.cachedPlacedRuby
        if (cached != null && !cached.vertical && cached.typeface === regularTf && cached.language == language) {
            return cached
        }
        val gap = (line.height - line.fontSize).coerceAtLeast(line.fontSize * 0.55f)
        val rSize = typesetRubySize(line.fontSize, gap) ?: (line.fontSize * 0.45f)
        val pinyinTf = ReaderTypefaces.pinyinTypeface(font)
        val bookLocale = Locale.forLanguageTag(language.tag)
        rubyPaint.textSize = rSize
        val orderedRuns = if (line.ruby.size > 1) line.ruby.sortedBy { it.baseStart } else line.ruby
        val charArrays = Array(orderedRuns.size) { emptyArray<String>() }
        val runInputs = ArrayList<RubyRunInput>(orderedRuns.size)
        for (ri in orderedRuns.indices) {
            val run = orderedRuns[ri]
            val b0 = line.x + line.charOffsets[run.baseStart]
            val b1 = line.x + line.charOffsets[run.baseEnd]
            val charsList = ArrayList<String>(run.reading.length)
            var ci = 0
            while (ci < run.reading.length) {
                val cp = run.reading.codePointAt(ci)
                val cc = Character.charCount(cp)
                charsList.add(run.reading.substring(ci, ci + cc))
                ci += cc
            }
            val charsArr = charsList.toTypedArray()
            charArrays[ri] = charsArr
            val solid = typesetIsPinyinReading(run.reading)
            rubyPaint.typeface = if (solid) pinyinTf else regularTf
            rubyPaint.textLocale = if (solid) Locale.US else bookLocale
            val adv = ArrayList<Float>(charsArr.size)
            for (ch in charsArr) adv.add(rubyPaint.measureText(ch))
            val maxL = if (run.baseStart > 0) {
                val prevCp = line.text.codePointBefore(run.baseStart)
                if (isHanIdeograph(prevCp)) 0f else rSize
            } else -1f
            val maxR = if (run.baseEnd < line.text.length) {
                val nextCp = line.text.codePointAt(run.baseEnd)
                if (isHanIdeograph(nextCp)) 0f else rSize
            } else -1f
            runInputs.add(RubyRunInput(b0, b1, adv, solid, maxL, maxR))
        }
        rubyPaint.typeface = regularTf
        rubyPaint.textLocale = bookLocale
        val lineLo = line.x
        val lineHi = line.x + (line.charOffsets.lastOrNull() ?: 0f)
        val placed = typesetPlaceRuby(runInputs, lineLo, lineHi)
        val builtRuns = ArrayList<PlacedRubyRun>(orderedRuns.size)
        for (ri in orderedRuns.indices) {
            val run = orderedRuns[ri]
            val xs = placed.getOrNull(ri) ?: continue
            val chars = charArrays[ri]
            val count = min(chars.size, xs.size)
            if (count <= 0) continue
            val posArr = FloatArray(count) { xs[it] }
            val trimmedChars = if (count == chars.size) chars else Array(count) { chars[it] }
            builtRuns.add(PlacedRubyRun(run.baseEnd, run.generated, trimmedChars, posArr, null, pinyin = runInputs[ri].solid))
        }
        val result = PlacedRubyLine(rSize, regularTf, language, vertical = false, runs = builtRuns.toTypedArray())
        line.cachedPlacedRuby = result
        return result
    }

    private fun getOrBuildVerticalRuby(line: NativeTextLine, rubyTf: Typeface): PlacedRubyLine {
        val cached = line.cachedPlacedRuby
        if (cached != null && cached.vertical && cached.typeface === rubyTf && cached.language == language) {
            return cached
        }
        val rSize = typesetRubySize(line.fontSize, line.fontSize * 0.55f) ?: (line.fontSize * 0.44f)
        val pinyinTf = ReaderTypefaces.pinyinTypeface(font)
        val bookLocale = Locale.forLanguageTag(language.tag)
        rubyPaint.textSize = rSize
        val text = line.text
        val orderedRuns = if (line.ruby.size > 1) line.ruby.sortedBy { it.baseStart } else line.ruby
        val charArrays = Array(orderedRuns.size) { emptyArray<String>() }
        val runInputs = ArrayList<RubyRunInput>(orderedRuns.size)
        for (ri in orderedRuns.indices) {
            val run = orderedRuns[ri]
            val b0 = line.y + line.charOffsets[run.baseStart]
            val b1 = line.y + line.charOffsets[run.baseEnd]
            val charsList = ArrayList<String>(run.reading.length)
            var ci = 0
            while (ci < run.reading.length) {
                val rcp = run.reading.codePointAt(ci)
                val rlen = Character.charCount(rcp)
                charsList.add(run.reading.substring(ci, ci + rlen))
                ci += rlen
            }
            val charsArr = charsList.toTypedArray()
            charArrays[ri] = charsArr
            val solid = typesetIsPinyinReading(run.reading)
            rubyPaint.typeface = if (solid) pinyinTf else rubyTf
            rubyPaint.textLocale = if (solid) Locale.US else bookLocale
            val adv = ArrayList<Float>(charsArr.size)
            for (ch in charsArr) {
                val rcp = ch.codePointAt(0)
                adv.add(
                    when {
                        // Pinyin uses true proportional Latin widths (never inflated to 0.5*rSize).
                        solid -> rubyPaint.measureText(ch).coerceAtLeast(rSize * 0.22f)
                        NativeTypeset.verticalOrientation(rcp) == 1 -> rubyPaint.measureText(ch).coerceAtLeast(rSize * 0.5f)
                        else -> rSize
                    },
                )
            }
            val maxL = if (run.baseStart > 0) {
                val prevCp = text.codePointBefore(run.baseStart)
                if (isHanIdeograph(prevCp)) 0f else rSize
            } else -1f
            val maxR = if (run.baseEnd < text.length) {
                val nextCp = text.codePointAt(run.baseEnd)
                // Don't overhang vertical ruby onto a Hanzi OR onto a top-right corner stop (`。`, `，`, `、`).
                if (isHanIdeograph(nextCp) || NativeTypeset.isCornerVerticalPunct(nextCp)) 0f else rSize
            } else -1f
            runInputs.add(RubyRunInput(b0, b1, adv, solid, maxL, maxR))
        }
        rubyPaint.typeface = rubyTf
        rubyPaint.textLocale = bookLocale
        val colLo = line.y
        val colHi = line.y + maxOf(line.height, line.fontSize)
        val placed = typesetPlaceRuby(runInputs, colLo, colHi)
        val builtRuns = ArrayList<PlacedRubyRun>(orderedRuns.size)
        for (ri in orderedRuns.indices) {
            val run = orderedRuns[ri]
            val ys = placed.getOrNull(ri) ?: continue
            val chars = charArrays[ri]
            val advs = runInputs[ri].advances
            val isPinyin = runInputs[ri].solid
            val count = min(chars.size, ys.size)
            if (count <= 0) continue
            val posArr = FloatArray(count)
            val modeArr = ByteArray(count)
            for (ci in 0 until count) {
                val ch = chars[ci]
                posArr[ci] = ys[ci] + (advs.getOrNull(ci) ?: rSize) * 0.5f
                val rcp = ch.codePointAt(0)
                val rvo = NativeTypeset.verticalOrientation(rcp)
                modeArr[ci] = when {
                    isPinyin -> 2
                    rvo == 2 -> 1
                    rvo == 3 && hasVertSubstitution(rubyPaint, rcp) -> 1
                    rvo == 1 || rvo == 3 -> 2
                    else -> 0
                }.toByte()
            }
            val trimmedChars = if (count == chars.size) chars else Array(count) { chars[it] }
            builtRuns.add(PlacedRubyRun(run.baseEnd, run.generated, trimmedChars, posArr, modeArr, pinyin = isPinyin))
        }
        val result = PlacedRubyLine(rSize, rubyTf, language, vertical = true, runs = builtRuns.toTypedArray())
        line.cachedPlacedRuby = result
        return result
    }

    private fun getOrBuildVerticalPlan(line: NativeTextLine, baseTf: Typeface): VerticalGlyphPlan {
        val cached = line.cachedVerticalPlan
        if (cached != null && cached.typeface === baseTf && cached.language == language && cached.font == font) {
            return cached
        }
        val text = line.text
        val n = text.length
        val runs = line.runs
        val centerOffsets = line.verticalCenterOffsets
        val sidewaysAt = line.verticalSideways
        val across = line.verticalAcross
        val anyEmphasis = line.emphasis.isNotEmpty() || (runs != null && runs.any { it.emphasis.isNotEmpty() })

        val starts = IntArray(n)
        val ends = IntArray(n)
        val midYs = FloatArray(n)
        val modes = ByteArray(n)
        var altTexts: Array<String?>? = null
        var tcySizes: FloatArray? = null
        val runIndices = if (runs != null) IntArray(n) else null

        var count = 0
        var runCursor = 0
        var i = 0
        while (i < n) {
            var runIdx = -1
            var run: NativeStyleRun? = null
            if (runs != null) {
                while (runCursor < runs.size && runs[runCursor].end <= i) runCursor++
                if (runCursor < runs.size && i >= runs[runCursor].start && i < runs[runCursor].end) {
                    runIdx = runCursor
                    run = runs[runCursor]
                }
            }
            val effFontSize = run?.fontSize ?: line.fontSize
            val tf = if (run == null) baseTf else NativeReaderLayoutEngine.typefaceFor(font, run.bold, run.italic, language, run.family)
            val acrossEnd = when {
                run != null && run.combine && run.start == i && run.end - run.start in 1..4 -> run.end
                across != null -> {
                    var e = -1
                    var k = 0
                    while (k + 1 < across.size) {
                        if (across[k] == i) {
                            e = across[k + 1]
                            break
                        }
                        k += 2
                    }
                    e
                }
                else -> -1
            }
            if (acrossEnd > i) {
                val top = line.y + line.charOffsets[i]
                val bot = line.y + line.charOffsets[acrossEnd]
                val midY = if (centerOffsets != null) top + centerOffsets[i] else (top + bot) * 0.5f
                val sub = text.substring(i, acrossEnd)
                val bangQ = when (sub) {
                    "！！", "!!" -> "‼" to "!!"
                    "？？", "??" -> "⁇" to "??"
                    "？！", "?!" -> "⁈" to "?!"
                    "！？", "!?" -> "⁉" to "!?"
                    else -> null
                }
                textPaint.typeface = tf
                textPaint.fontFeatureSettings = null
                val drawSub: String
                val drawSize: Float
                if (bangQ != null && EastAsianTypography.primaryFontHasGlyph(textPaint, bangQ.first)) {
                    drawSub = bangQ.first
                    drawSize = effFontSize
                } else {
                    drawSub = bangQ?.second ?: sub
                    var sz = (effFontSize * (if (drawSub.length <= 2) 0.72f else 0.54f)).coerceAtLeast(8f)
                    textPaint.textSize = sz
                    val measured = textPaint.measureText(drawSub)
                    if (measured > effFontSize) {
                        sz = (sz * effFontSize / measured).coerceAtLeast(8f)
                    }
                    drawSize = sz
                }
                starts[count] = i
                ends[count] = acrossEnd
                midYs[count] = midY
                modes[count] = VerticalGlyphPlan.MODE_TCY.toByte()
                if (altTexts == null) altTexts = arrayOfNulls(n)
                altTexts[count] = drawSub
                if (tcySizes == null) tcySizes = FloatArray(n)
                tcySizes[count] = drawSize
                if (runIndices != null) runIndices[count] = runIdx
                count++
                i = acrossEnd
                continue
            }

            val cp = text.codePointAt(i)
            val len = Character.charCount(cp)
            val top = line.y + line.charOffsets[i]
            val bot = line.y + line.charOffsets[i + len]
            val midY = if (centerOffsets != null) top + centerOffsets[i] else (top + bot) * 0.5f
            val isSideways = sidewaysAt?.getOrNull(i) == true
            var modeInt: Int
            var altStr: String? = null
            if (isSideways) {
                modeInt = VerticalGlyphPlan.MODE_ROTATE_90
            } else {
                val vo = NativeTypeset.verticalOrientation(cp)
                val isJoiningDash = cp == 0x2014 || cp == 0x2015 || cp == 0x2500
                val isFullwidthDecimalDot = cp == '．'.code &&
                    i > 0 && i + len < n &&
                    text[i - 1] in '０'..'９' && text[i + len] in '０'..'９'
                textPaint.typeface = tf
                val vertForm = if (isJoiningDash || isFullwidthDecimalDot) null else EastAsianTypography.verticalForm(cp, textPaint, language)
                modeInt = when {
                    isFullwidthDecimalDot -> VerticalGlyphPlan.MODE_INK_CENTER
                    vertForm != null -> {
                        altStr = vertForm
                        VerticalGlyphPlan.MODE_ALT_FORM
                    }
                    isJoiningDash && hasVertSubstitution(textPaint, cp) -> VerticalGlyphPlan.MODE_VERT
                    hasVertSubstitution(textPaint, cp) -> VerticalGlyphPlan.MODE_VERT
                    NativeTypeset.isCornerVerticalPunct(cp) && !EastAsianTypography.inkCentred(textPaint, cp.toChar()) ->
                        VerticalGlyphPlan.MODE_CORNER_TR
                    vo == 2 -> VerticalGlyphPlan.MODE_VERT
                    vo == 3 -> {
                        if (language == BookLanguage.Traditional &&
                            (cp == '：'.code || cp == '；'.code) &&
                            EastAsianTypography.inkCentred(textPaint, cp.toChar())
                        ) {
                            VerticalGlyphPlan.MODE_UPRIGHT
                        } else if (hasVertSubstitution(textPaint, cp)) {
                            VerticalGlyphPlan.MODE_VERT
                        } else {
                            VerticalGlyphPlan.MODE_ROTATE_90
                        }
                    }
                    vo == 1 && !(cp in 0x21..0x7E && (Character.isLetterOrDigit(cp) || cp == '!'.code || cp == '?'.code)) ->
                        VerticalGlyphPlan.MODE_ROTATE_90
                    else -> VerticalGlyphPlan.MODE_UPRIGHT
                }
            }
            if (anyEmphasis && NativeTypeset.takesEmphasis(cp)) {
                modeInt = modeInt or VerticalGlyphPlan.FLAG_TAKES_EMPHASIS
            }
            starts[count] = i
            ends[count] = i + len
            midYs[count] = midY
            modes[count] = modeInt.toByte()
            if (altStr != null) {
                if (altTexts == null) altTexts = arrayOfNulls(n)
                altTexts[count] = altStr
            }
            if (runIndices != null) runIndices[count] = runIdx
            count++
            i += len
        }
        val plan = VerticalGlyphPlan(
            typeface = baseTf,
            language = language,
            font = font,
            count = count,
            starts = if (count == n) starts else starts.copyOf(count),
            ends = if (count == n) ends else ends.copyOf(count),
            midYs = if (count == n) midYs else midYs.copyOf(count),
            modes = if (count == n) modes else modes.copyOf(count),
            altTexts = altTexts?.let { if (count == n) it else it.copyOf(count) },
            tcySizes = tcySizes?.let { if (count == n) it else it.copyOf(count) },
            runIndices = runIndices?.let { if (count == n) it else it.copyOf(count) },
        )
        line.cachedVerticalPlan = plan
        return plan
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
        val lookupHls = lookupHighlightRanges
        val activeSel = hasSelection()
        val hasDynamic = hasSaved || spoken != null || match != null || lookupHls.isNotEmpty() || activeSel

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
                drawDynamicHighlightsForLine(canvas, line, hasSaved, spoken, match, lookupHls, activeSel)
            }
        }

        // 2. Static content tiled into 1024px vertical RenderNode bands for ~0.3ms 120Hz scrolling.
        val useBands = revealEndOffset == Int.MAX_VALUE && canvas.isHardwareAccelerated
        if (useBands) {
            val bandH = CONTINUOUS_BAND_HEIGHT_PX
            val padX = CONTINUOUS_BAND_PAD_X_PX
            val nodeW = kotlin.math.ceil(chapter.pageWidth).toInt().coerceAtLeast(1) + padX * 2
            val firstBand = kotlin.math.floor(minY / bandH).toInt().coerceAtLeast(0)
            val lastBand = kotlin.math.floor(maxVisibleY / bandH).toInt().coerceAtLeast(firstBand)
            val maxBandNodes = if (BuildConfig.EREADER_BUILD) 4 else 8
            for (b in firstBand..lastBand) {
                var node = bandRenderNodes[b]
                if (node == null || !node.hasDisplayList()) {
                    val bandTop = b * bandH.toFloat()
                    val bandBot = bandTop + bandH
                    val bFirst = chapter.firstVisibleLineIndex(bandTop, padPx = 64f)
                    val bLast = if (bFirst >= 0) {
                        chapter.lastVisibleLineIndex(bFirst, bandTop, bandH.toFloat(), padPx = 64f)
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
                    if (bandRenderNodes.size > maxBandNodes) {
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
        if (!vnPanel && footerTop <= maxVisibleY) {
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
            val iconSize = 16f * density
            val iconGap = 6f * density
            if (hasPreviousChapter) {
                val w = min(chapter.pageWidth * 0.46f, 152f * density)
                tmpRect.set(0f, btnTop, w, btnBottom)
                fillPaint.color = withAlpha(borderArgb, 0.42f)
                canvas.drawRoundRect(tmpRect, radius, radius, fillPaint)
                val label = "Previous"
                val textW = footerPaint.measureText(label)
                val startX = tmpRect.centerX() - (iconSize + iconGap + textW) * 0.5f
                drawReedOnCanvas(canvas, Glyph.PrevChapter, startX, tmpRect.centerY() - iconSize * 0.5f, iconSize, textArgb)
                footerPaint.color = textArgb
                canvas.drawText(label, startX + iconSize + iconGap + textW * 0.5f, textY, footerPaint)
                prevFooterRect.set(
                    tmpRect.left + screenOffsetX,
                    tmpRect.top + screenOffsetY,
                    tmpRect.right + screenOffsetX,
                    tmpRect.bottom + screenOffsetY,
                )
            }
            val offersRead = !hasNextChapter && !isBookRead && onMarkBookRead != null
            if (hasNextChapter || offersRead) {
                val w = min(chapter.pageWidth * 0.48f, 168f * density)
                tmpRect.set(chapter.pageWidth - w, btnTop, chapter.pageWidth, btnBottom)
                fillPaint.color = withAlpha(accentArgb, 0.20f)
                canvas.drawRoundRect(tmpRect, radius, radius, fillPaint)
                val label = if (offersRead) "Mark as read" else "Next chapter"
                val textW = footerPaint.measureText(label)
                val startX = tmpRect.centerX() - (textW + iconGap + iconSize) * 0.5f
                footerPaint.color = accentArgb
                canvas.drawText(label, startX + textW * 0.5f, textY, footerPaint)
                drawReedOnCanvas(canvas, if (offersRead) Glyph.Complete else Glyph.NextChapter, startX + textW + iconGap, tmpRect.centerY() - iconSize * 0.5f, iconSize, accentArgb)
                nextFooterRect.set(
                    tmpRect.left + screenOffsetX,
                    tmpRect.top + screenOffsetY,
                    tmpRect.right + screenOffsetX,
                    tmpRect.bottom + screenOffsetY,
                )
            } else {
                footerPaint.color = mutedArgb
                canvas.drawText(if (isBookRead) "Finished" else "End of book", chapter.pageWidth * 0.5f, textY, footerPaint)
            }
        }

        canvas.restore()

        // 6. Subtle scrollbar thumb on the right edge.
        if (maxY > 1f && width > 0 && height > 0) {
            val totalH = chapter.contentHeight + footerHeightPx
            val trackTop = chapter.marginTop
            val trackH = (height - 2f * chapter.marginTop).coerceAtLeast(1f)
            val thumbH = ((viewH / totalH) * trackH).coerceIn(min(scrollbarMinThumbPx, trackH * 0.85f), trackH * 0.85f)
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

    private fun isChineseLanguage(): Boolean =
        language == BookLanguage.Simplified || language == BookLanguage.Traditional

    private fun resolveEmphasisMark(code: String, vertical: Boolean, chinese: Boolean = isChineseLanguage()): String = when (code) {
        "" -> ""
        "\u0001" -> if (vertical && !chinese) "﹅" else "●"
        "\u0002" -> if (vertical && !chinese) "﹆" else "○"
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
        val visEnd = visibleLocalEnd(line)
        if (visEnd <= 0) return
        rulePaint.color = withAlpha(accentArgb, 0.72f)
        rulePaint.strokeWidth = maxOf(1f * density, line.fontSize * 0.055f)
        for (link in links) {
            if (link.end <= line.utf16Start || link.start >= line.utf16End) continue
            val s = (link.start - line.utf16Start).coerceIn(0, visEnd)
            val e = (link.end - line.utf16Start).coerceIn(s, visEnd)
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
        underlineWavy: Boolean,
        overline: Boolean,
        strike: Boolean,
        emphasis: String,
        emphasisColorArgb: Int?,
        emphasisUnder: Int,
        adjUnderlineLeft: Boolean = false,
        adjUnderlineRight: Boolean = false,
    ) {
        val trimL = if (adjUnderlineLeft) maxOf(1f * density, fontSize * 0.0625f) else 0f
        val trimR = if (adjUnderlineRight) maxOf(1f * density, fontSize * 0.0625f) else 0f
        val left = line.x + line.charOffsets[start] + trimL
        val right = maxOf(left + 2f, line.x + line.charOffsets[end] - trimR)
        if (underline) {
            rulePaint.color = inkColor
            val sw = maxOf(1f * density, fontSize * 0.06f)
            rulePaint.strokeWidth = sw
            val uy = baseline + fontSize * (if (underlineWavy) 0.18f else 0.15f)
            if (underlineWavy) {
                val step = (fontSize * 0.16f).coerceIn(3f, 6f)
                val amp = (sw * 1.1f).coerceIn(1f, 2.5f)
                var wx = left
                var up = false
                while (wx < right) {
                    val nx = min(wx + step, right)
                    val y0 = if (up) uy - amp else uy + amp * 0.5f
                    val y1 = if (up) uy + amp * 0.5f else uy - amp
                    canvas.drawLine(wx, y0, nx, y1, rulePaint)
                    wx = nx
                    up = !up
                }
            } else {
                canvas.drawLine(left, uy, right, uy, rulePaint)
            }
            rulePaint.strokeWidth = 1f * density
        }
        if (overline) {
            rulePaint.color = inkColor
            rulePaint.strokeWidth = maxOf(1f * density, fontSize * 0.06f)
            val oy = baseline - fontSize * 0.88f
            canvas.drawLine(line.x + line.charOffsets[start], oy, line.x + line.charOffsets[end], oy, rulePaint)
            rulePaint.strokeWidth = 1f * density
        }
        if (strike) {
            rulePaint.color = inkColor
            rulePaint.strokeWidth = maxOf(1f * density, fontSize * 0.06f)
            val sy = baseline - fontSize * 0.32f
            canvas.drawLine(line.x + line.charOffsets[start], sy, line.x + line.charOffsets[end], sy, rulePaint)
            rulePaint.strokeWidth = 1f * density
        }
        val chinese = isChineseLanguage()
        val mark = resolveEmphasisMark(emphasis, vertical = false, chinese = chinese)
        if (mark.isNotEmpty()) {
            val gap = (line.height - fontSize).coerceAtLeast(fontSize * 0.55f)
            val emSize = typesetRubySize(fontSize, gap) ?: (fontSize * 0.45f)
            rubyPaint.textSize = emSize
            applyBoldStroke(rubyPaint, emSize, ruby = true)
            rubyPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, bold = false, language)
            rubyPaint.color = if (BuildConfig.EREADER_BUILD) inkColor else emphasisColorArgb?.let { BookColors.bookText(it, baseArgb, darkTheme) } ?: inkColor
            val rCenter = inkCenterYOffset(rubyPaint, mark)
            val defaultUnder = when (emphasisUnder) {
                1 -> true
                -1 -> false
                else -> chinese // CLREQ §5.3.1: Chinese emphasis dots go UNDER in horizontal mode.
            }
            var i = start
            while (i < end) {
                val cp = line.text.codePointAt(i)
                val len = Character.charCount(cp)
                if (NativeTypeset.takesEmphasis(cp)) {
                    val hasRuby = line.ruby.any { i in it.baseStart until it.baseEnd }
                    // Prevent ruby + emphasis overlap (JLREQ §3.3.9): flip to under if ruby sits above.
                    val isUnder = defaultUnder || hasRuby
                    val eyCenter = if (isUnder) baseline + fontSize * 0.24f + emSize * 0.30f else baseline - fontSize * 0.88f - emSize * 0.35f
                    val cx = line.x + (line.charOffsets[i] + line.charOffsets[i + len]) * 0.5f
                    canvas.drawText(mark, cx, eyCenter + rCenter, rubyPaint)
                }
                i += len
            }
        }
    }

    private fun drawHorizontalSyntheticSmallCaps(
        canvas: Canvas,
        line: NativeTextLine,
        rangeStart: Int,
        rangeEnd: Int,
        baselineY: Float,
    ) {
        val origSize = textPaint.textSize
        val smallSize = origSize * 0.78f
        var i = rangeStart
        while (i < rangeEnd) {
            val isLower = line.text[i] in 'a'..'z'
            var j = i + 1
            while (j < rangeEnd && (line.text[j] in 'a'..'z') == isLower) j++
            if (isLower) {
                textPaint.textSize = smallSize
                applyBoldStroke(textPaint, smallSize)
                val upper = line.text.substring(i, j).uppercase(Locale.ROOT)
                canvas.drawText(upper, line.x + line.charOffsets[i], baselineY, textPaint)
                textPaint.textSize = origSize
                applyBoldStroke(textPaint, origSize)
            } else {
                line.drawHorizontalRange(canvas, textPaint, i, j, baselineY)
            }
            i = j
        }
    }

    private fun drawHorizontalWithDecorations(canvas: Canvas, line: NativeTextLine, visEnd: Int) {
        if (visEnd <= 0) return
        val yShift = when (line.valign) {
            1 -> -line.fontSize * 0.32f
            2 -> line.fontSize * 0.22f
            else -> 0f
        }
        if (line.syntheticSmallCaps) {
            drawHorizontalSyntheticSmallCaps(canvas, line, 0, visEnd, line.baseline + yShift)
            if (line.hyphenated && visEnd == line.text.length) {
                canvas.drawText("-", line.x + line.charOffsets[visEnd], line.baseline + yShift, textPaint)
            }
        } else if (yShift == 0f) {
            line.drawHorizontalRange(canvas, textPaint, 0, visEnd, line.baseline)
            if (line.hyphenated && visEnd == line.text.length) {
                canvas.drawText("-", line.x + line.charOffsets[visEnd], line.baseline, textPaint)
            }
        } else {
            canvas.save()
            canvas.translate(0f, yShift)
            line.drawHorizontalRange(canvas, textPaint, 0, visEnd, line.baseline)
            if (line.hyphenated && visEnd == line.text.length) {
                canvas.drawText("-", line.x + line.charOffsets[visEnd], line.baseline, textPaint)
            }
            canvas.restore()
        }
        if (line.underline || line.overline || line.strike || line.emphasis.isNotEmpty()) {
            drawHorizontalDecorations(
                canvas, line, 0, visEnd, line.baseline + yShift, line.fontSize, textPaint.color,
                line.underline, line.underlineWavy, line.overline, line.strike, line.emphasis, line.emphasisColorArgb, line.emphasisUnder,
            )
        }
    }

    /** Sets [textPaint] to [line]'s look: size, weight, slant, family, colour, opacity and letter spacing. */
    private fun applyLineLook(line: NativeTextLine) {
        textPaint.textSize = line.fontSize
        applyBoldStroke(textPaint, line.fontSize)
        textPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, line.bold, line.italic, language, line.family)
        textPaint.color = resolveBookTextColor(line.colorArgb, line.muted, line.alpha)
        textPaint.letterSpacing = if (line.vertical) 0f else line.letterSpacing
        textPaint.fontFeatureSettings = if (!line.vertical && line.smallCaps && !line.syntheticSmallCaps) "'smcp' 1" else null
    }

    /** A line with inline runs in other looks (the book's `<b>`, `<span style>`), each drawn in its own. */
    private fun drawStyledRuns(canvas: Canvas, line: NativeTextLine, visEnd: Int) {
        val runList = line.runs.orEmpty()
        for (ri in runList.indices) {
            val run = runList[ri]
            if (run.start >= visEnd) break
            val runEnd = min(run.end, visEnd)
            if (runEnd <= run.start) continue
            val runLeft = line.x + line.charOffsets[run.start]
            val runRight = line.x + line.charOffsets[runEnd]
            if (!BuildConfig.EREADER_BUILD) {
                run.backgroundArgb?.let { bg ->
                    fillPaint.color = BookColors.bookFill(bg, darkTheme)
                    tmpRect.set(runLeft, line.baseline - run.fontSize * 0.92f, runRight, line.baseline + run.fontSize * 0.22f)
                    canvas.drawRoundRect(tmpRect, highlightRadius, highlightRadius, fillPaint)
                }
            }
            val isLinked = links.any { it.start < line.utf16Start + runEnd && it.end > line.utf16Start + run.start }
            textPaint.textSize = run.fontSize
            applyBoldStroke(textPaint, run.fontSize)
            textPaint.typeface = NativeReaderLayoutEngine.typefaceFor(font, run.bold, run.italic, language, run.family)
            textPaint.color = if (isLinked && run.colorArgb == null) {
                faded(accentArgb, run.alpha)
            } else {
                resolveBookTextColor(run.colorArgb, line.muted, run.alpha)
            }
            textPaint.letterSpacing = run.letterSpacing
            textPaint.fontFeatureSettings = if (run.smallCaps && !run.syntheticSmallCaps) "'smcp' 1" else null
            val yShift = when (run.valign) {
                1 -> -line.fontSize * 0.32f
                2 -> line.fontSize * 0.22f
                else -> 0f
            }
            if (run.syntheticSmallCaps) {
                drawHorizontalSyntheticSmallCaps(canvas, line, run.start, runEnd, line.baseline + yShift)
            } else {
                line.drawHorizontalRange(canvas, textPaint, run.start, runEnd, line.baseline + yShift)
            }
            if (run.underline || run.overline || run.strike || run.emphasis.isNotEmpty()) {
                val adjL = run.underline && ri > 0 && runList[ri - 1].underline && runList[ri - 1].end == run.start
                val adjR = run.underline && runEnd == run.end && ri + 1 < runList.size && runList[ri + 1].underline && runList[ri + 1].start == run.end
                drawHorizontalDecorations(
                    canvas, line, run.start, runEnd, line.baseline + yShift, run.fontSize, textPaint.color,
                    run.underline, run.underlineWavy, run.overline, run.strike, run.emphasis, run.emphasisColorArgb, run.emphasisUnder,
                    adjUnderlineLeft = adjL, adjUnderlineRight = adjR,
                )
            }
        }
        if (line.hyphenated && visEnd == line.text.length) {
            canvas.drawText("-", line.x + line.charOffsets[visEnd], line.baseline, textPaint)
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

    private fun drawVerticalLine(canvas: Canvas, line: NativeTextLine, visEnd: Int) {
        textPaint.textAlign = Paint.Align.CENTER
        val text = line.text
        val runs = line.runs
        val lineHasLinks = links.isNotEmpty() && links.any { it.start < line.utf16End && it.end > line.utf16Start }
        val baseTf = NativeReaderLayoutEngine.typefaceFor(font, line.bold, line.italic, language, line.family)
        val baseColor = resolveBookTextColor(line.colorArgb, line.muted, line.alpha)
        val chinese = isChineseLanguage()
        val baseMark = resolveEmphasisMark(line.emphasis, vertical = true, chinese = chinese)
        val plan = getOrBuildVerticalPlan(line, baseTf)

        textPaint.textSize = line.fontSize
        applyBoldStroke(textPaint, line.fontSize)
        textPaint.typeface = baseTf
        textPaint.color = baseColor
        textPaint.fontFeatureSettings = null
        var curSize = line.fontSize
        var curTf = baseTf
        var curColor = baseColor
        var curVert = false
        var fm = textPaint.fontMetrics
        var centerOffset = -(fm.ascent + fm.descent) * 0.5f
        val rubyTf = if (line.ruby.isNotEmpty() || baseMark.isNotEmpty() || runs != null) {
            NativeReaderLayoutEngine.typefaceFor(font, bold = false, language)
        } else null

        fun setVert(on: Boolean) {
            if (curVert != on) {
                textPaint.fontFeatureSettings = if (on) "'vert' 1" else null
                curVert = on
            }
        }

        val starts = plan.starts
        val ends = plan.ends
        val midYs = plan.midYs
        val modes = plan.modes
        val altTexts = plan.altTexts
        val tcySizes = plan.tcySizes
        val runIndices = plan.runIndices
        val hasAnyStyle = runs != null || line.underline || line.strike || baseMark.isNotEmpty() || line.valign != 0 || lineHasLinks

        for (idx in 0 until plan.count) {
            val i = starts[idx]
            val end = ends[idx]
            if (i >= visEnd) break
            val modeByte = modes[idx].toInt()
            val mode = modeByte and VerticalGlyphPlan.MODE_MASK
            if (mode == VerticalGlyphPlan.MODE_TCY && end > visEnd) break

            val run = if (runs != null && runIndices != null) {
                val ri = runIndices[idx]
                if (ri >= 0) runs[ri] else null
            } else null

            val effFontSize: Float
            val xShift: Float
            if (hasAnyStyle) {
                effFontSize = run?.fontSize ?: line.fontSize
                val effBold = run?.bold ?: line.bold
                val effItalic = run?.italic ?: line.italic
                val effFamily = run?.family ?: line.family
                val effAlpha = run?.alpha ?: line.alpha
                val effColor = run?.colorArgb ?: line.colorArgb
                val effValign = run?.valign ?: line.valign
                val drawSize = if (effValign != 0) (effFontSize * 0.68f).coerceAtLeast(8f) else effFontSize
                xShift = when (effValign) {
                    1 -> effFontSize * 0.24f
                    2 -> -effFontSize * 0.24f
                    else -> 0f
                }
                var metricsDirty = false
                if (drawSize != curSize) {
                    textPaint.textSize = drawSize
                    applyBoldStroke(textPaint, drawSize)
                    curSize = drawSize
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
            } else {
                effFontSize = line.fontSize
                xShift = 0f
                if (curSize != effFontSize) {
                    textPaint.textSize = effFontSize
                    applyBoldStroke(textPaint, effFontSize)
                    curSize = effFontSize
                    fm = textPaint.fontMetrics
                    centerOffset = -(fm.ascent + fm.descent) * 0.5f
                }
            }

            val midY = midYs[idx]
            val drawX = line.x + xShift
            when (mode) {
                VerticalGlyphPlan.MODE_UPRIGHT -> {
                    setVert(false)
                    canvas.drawText(text, i, end, drawX, midY + centerOffset, textPaint)
                }
                VerticalGlyphPlan.MODE_VERT -> {
                    setVert(true)
                    canvas.drawText(text, i, end, drawX, midY + centerOffset, textPaint)
                }
                VerticalGlyphPlan.MODE_ROTATE_90 -> {
                    setVert(false)
                    canvas.save()
                    canvas.translate(drawX, midY)
                    canvas.rotate(90f)
                    canvas.drawText(text, i, end, 0f, centerOffset, textPaint)
                    canvas.restore()
                }
                VerticalGlyphPlan.MODE_ALT_FORM -> {
                    setVert(false)
                    val form = altTexts?.get(idx)
                    if (form != null) {
                        canvas.drawText(form, drawX, midY + centerOffset, textPaint)
                    }
                }
                VerticalGlyphPlan.MODE_CORNER_TR -> {
                    // Place the primary font's own corner stop (`，`, `、`, `。`) in the top-right
                    // quadrant of the em box instead of falling back to heavy sans-serif U+FE10..U+FE12.
                    setVert(false)
                    textPaint.getTextBounds(text, i, end, tmpTextBounds)
                    val adv = textPaint.measureText(text, i, end)
                    val inkCxRel = (tmpTextBounds.left + tmpTextBounds.right) * 0.5f - adv * 0.5f
                    val inkCyRel = (tmpTextBounds.top + tmpTextBounds.bottom) * 0.5f
                    val shiftX = effFontSize * 0.24f - inkCxRel
                    val drawY = midY - effFontSize * 0.24f - inkCyRel
                    canvas.drawText(text, i, end, drawX + shiftX, drawY, textPaint)
                }
                VerticalGlyphPlan.MODE_INK_CENTER -> {
                    // Center a fullwidth decimal dot (`．` in `３．１４％`) in the column.
                    setVert(false)
                    textPaint.getTextBounds(text, i, end, tmpTextBounds)
                    val adv = textPaint.measureText(text, i, end)
                    val inkCxRel = (tmpTextBounds.left + tmpTextBounds.right) * 0.5f - adv * 0.5f
                    val inkCyRel = (tmpTextBounds.top + tmpTextBounds.bottom) * 0.5f
                    canvas.drawText(text, i, end, drawX - inkCxRel, midY - inkCyRel, textPaint)
                }
                VerticalGlyphPlan.MODE_TCY -> {
                    setVert(false)
                    val drawSub = altTexts?.get(idx) ?: text.substring(i, end)
                    val drawSz = tcySizes?.get(idx) ?: effFontSize
                    if (curSize != drawSz) {
                        textPaint.textSize = drawSz
                        applyBoldStroke(textPaint, drawSz)
                        curSize = drawSz
                        fm = textPaint.fontMetrics
                        centerOffset = -(fm.ascent + fm.descent) * 0.5f
                    }
                    canvas.drawText(drawSub, drawX, midY + centerOffset, textPaint)
                    continue
                }
            }

            if (hasAnyStyle) {
                val effUnderline = run?.underline ?: line.underline
                val effUnderlineWavy = run?.underlineWavy ?: line.underlineWavy
                val effStrike = run?.strike ?: line.strike
                val effEmphasis = run?.emphasis ?: line.emphasis
                val effEmphasisColor = run?.emphasisColorArgb ?: line.emphasisColorArgb
                val top = line.y + line.charOffsets[i]
                val bot = line.y + line.charOffsets[end]
                if (effUnderline) {
                    rulePaint.color = textPaint.color
                    val sw = maxOf(1f * density, effFontSize * 0.06f)
                    rulePaint.strokeWidth = sw
                    val ux = line.x - effFontSize * 0.54f
                    val adjT = run != null && i == run.start && runs != null &&
                        runs.any { it !== run && it.underline && it.end == run.start }
                    val adjB = run != null && end == run.end && runs != null &&
                        runs.any { it !== run && it.underline && it.start == run.end }
                    val trimT = if (adjT) maxOf(1f * density, effFontSize * 0.0625f) else 0f
                    val trimB = if (adjB) maxOf(1f * density, effFontSize * 0.0625f) else 0f
                    val uy0 = top + trimT
                    val uy1 = maxOf(uy0 + 2f, bot - trimB)
                    if (effUnderlineWavy) {
                        val step = (effFontSize * 0.16f).coerceIn(3f, 6f)
                        val amp = (sw * 1.1f).coerceIn(1f, 2.5f)
                        var wy = uy0
                        var leftS = false
                        while (wy < uy1) {
                            val ny = min(wy + step, uy1)
                            val x0 = if (leftS) ux - amp else ux + amp * 0.5f
                            val x1 = if (leftS) ux + amp * 0.5f else ux - amp
                            canvas.drawLine(x0, wy, x1, ny, rulePaint)
                            wy = ny
                            leftS = !leftS
                        }
                    } else {
                        canvas.drawLine(ux, uy0, ux, uy1, rulePaint)
                    }
                    rulePaint.strokeWidth = 1f * density
                }
                if (effStrike) {
                    rulePaint.color = textPaint.color
                    rulePaint.strokeWidth = maxOf(1f * density, effFontSize * 0.06f)
                    val inset = effFontSize * 0.06f
                    canvas.drawLine(line.x, top + inset, line.x, maxOf(top + inset + 2f, bot - inset), rulePaint)
                    rulePaint.strokeWidth = 1f * density
                }
                val mark = if (run == null) baseMark else resolveEmphasisMark(effEmphasis, vertical = true, chinese = chinese)
                if (mark.isNotEmpty() && (modeByte and VerticalGlyphPlan.FLAG_TAKES_EMPHASIS) != 0) {
                    val emSize = typesetRubySize(effFontSize, effFontSize * 0.55f) ?: (effFontSize * 0.45f)
                    rubyPaint.textSize = emSize
                    applyBoldStroke(rubyPaint, emSize, ruby = true)
                    rubyPaint.typeface = rubyTf
                    rubyPaint.fontFeatureSettings = null
                    rubyPaint.color = if (BuildConfig.EREADER_BUILD) textPaint.color else effEmphasisColor?.let { BookColors.bookText(it, baseArgb, darkTheme) } ?: textPaint.color
                    val rCenter = inkCenterYOffset(rubyPaint, mark)
                    val hasRuby = line.ruby.any { i in it.baseStart until it.baseEnd }
                    val empLeft = (run?.emphasisLeft ?: line.emphasisLeft) || hasRuby
                    val ex = if (empLeft) line.x - effFontSize * 0.66f else line.x + effFontSize * 0.66f
                    canvas.drawText(mark, ex, midY + rCenter, rubyPaint)
                }
            }
        }
        setVert(false)
        if (runs != null) applyLineLook(line)
        if (line.ruby.isNotEmpty() && rubyTf != null) {
            val placed = getOrBuildVerticalRuby(line, rubyTf)
            val rSize = placed.fontSize
            rubyPaint.textSize = rSize
            applyBoldStroke(rubyPaint, rSize, ruby = true)
            val pinyinTf = ReaderTypefaces.pinyinTypeface(font)
            val bookLocale = Locale.forLanguageTag(language.tag)
            var curPinyin = false
            rubyPaint.typeface = rubyTf
            rubyPaint.textLocale = bookLocale
            var rfm = rubyPaint.fontMetrics
            var rCenter = -(rfm.ascent + rfm.descent) * 0.5f
            val rx = line.x + line.fontSize * 0.72f
            val prevAlign = rubyPaint.textAlign
            rubyPaint.textAlign = Paint.Align.CENTER
            val bookRubyArgb = if (BuildConfig.EREADER_BUILD) textArgb else withAlpha(textArgb, 0.90f)
            val genRubyArgb = if (BuildConfig.EREADER_BUILD) mutedArgb else withAlpha(mutedArgb, 0.90f)
            var rubyVertOn = false
            val rubyRuns = placed.runs
            for (ri in rubyRuns.indices) {
                val run = rubyRuns[ri]
                if (run.baseEnd > visEnd) continue
                if (run.pinyin != curPinyin) {
                    curPinyin = run.pinyin
                    rubyPaint.typeface = if (curPinyin) pinyinTf else rubyTf
                    rubyPaint.textLocale = if (curPinyin) Locale.US else bookLocale
                    rfm = rubyPaint.fontMetrics
                    rCenter = -(rfm.ascent + rfm.descent) * 0.5f
                }
                rubyPaint.color = if (run.generated) genRubyArgb else bookRubyArgb
                val chars = run.chars
                val ys = run.positions
                val runModes = run.modes
                for (ci in chars.indices) {
                    val ch = chars[ci]
                    val ryMid = ys[ci]
                    val rm = runModes?.get(ci)?.toInt() ?: 0
                    when (rm) {
                        1 -> {
                            if (!rubyVertOn) {
                                rubyPaint.fontFeatureSettings = "'vert' 1"
                                rubyVertOn = true
                            }
                            canvas.drawText(ch, rx, ryMid + rCenter, rubyPaint)
                        }
                        2 -> {
                            if (rubyVertOn) {
                                rubyPaint.fontFeatureSettings = null
                                rubyVertOn = false
                            }
                            canvas.save()
                            canvas.translate(rx, ryMid)
                            canvas.rotate(90f)
                            canvas.drawText(ch, 0f, rCenter, rubyPaint)
                            canvas.restore()
                        }
                        else -> {
                            if (rubyVertOn) {
                                rubyPaint.fontFeatureSettings = null
                                rubyVertOn = false
                            }
                            canvas.drawText(ch, rx, ryMid + rCenter, rubyPaint)
                        }
                    }
                }
            }
            if (rubyVertOn) rubyPaint.fontFeatureSettings = null
            if (curPinyin) {
                rubyPaint.typeface = rubyTf
                rubyPaint.textLocale = bookLocale
            }
            rubyPaint.textAlign = prevAlign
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
        val visEnd = visibleLocalEnd(line)
        val localStart = (rangeStart - line.utf16Start).coerceIn(0, visEnd)
        val localEnd = (rangeEnd - line.utf16Start).coerceIn(localStart, visEnd)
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
        val visEnd = visibleLocalEnd(line)
        val localStart = (rangeStart - line.utf16Start).coerceIn(0, visEnd)
        val localEnd = (rangeEnd - line.utf16Start).coerceIn(localStart, visEnd)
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
        val visEnd = visibleLocalEnd(line)
        val localStart = (rangeStart - line.utf16Start).coerceIn(0, visEnd)
        val localEnd = (rangeEnd - line.utf16Start).coerceIn(localStart, visEnd)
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
                onScrollInteraction()
                if (chapter.continuous) {
                    removeCallbacks(pendingSettledReport)
                    if (!scroller.isFinished) {
                        scroller.abortAnimation()
                        scrollFlinging = false
                    }
                }
                if (hasSelection()) {
                    val startPos = handlePosition(chapter, selectionStart, isEnd = false)
                    val endPos = handlePosition(chapter, selectionEnd, isEnd = true)
                    val dStart = startPos?.let { hypot(event.x - it.first, event.y - it.second) } ?: Float.MAX_VALUE
                    val dEnd = endPos?.let { hypot(event.x - it.first, event.y - it.second) } ?: Float.MAX_VALUE
                    when {
                        dStart <= handleHitRadius && dStart <= dEnd -> {
                            dragMode = DragMode.StartHandle
                            return true
                        }
                        dEnd <= handleHitRadius -> {
                            dragMode = DragMode.EndHandle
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
        dragMode = DragMode.None
        if (selectionStart != -1 || selectionEnd != -1) {
            selectionStart = -1
            selectionEnd = -1
            selectionAnchor = -1
            invalidate()
        }
    }

    internal fun buildTapLookupSelection(viewX: Float, viewY: Float, strictBounds: Boolean = false): ViewportSelection? {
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
                    val padX = if (strictBounds) min(4f * density, line.fontSize * 0.15f) else max(16f * density, line.fontSize * 0.70f)
                    val padY = if (strictBounds) min(4f * density, line.fontSize * 0.18f) else max(14f * density, line.height * 0.48f)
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
                    val padX = if (strictBounds) min(4f * density, line.fontSize * 0.18f) else max(14f * density, line.fontSize * 0.60f)
                    val padY = if (strictBounds) min(4f * density, line.fontSize * 0.15f) else max(16f * density, line.fontSize * 0.70f)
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
        val lineSpan = if (!line.vertical) line.width else line.height
        var idx = findTapCharIndex(line.charOffsets, line.text, axisPos)
        // If user grazed punctuation or whitespace, snap to an adjacent lookupable character on this line.
        val initialCp = line.text.codePointAt(idx)
        if (!isLookupChar(initialCp)) {
            if (strictBounds && (axisPos < 0f || axisPos > lineSpan)) return null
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
                else -> if (strictBounds) return null else idx
            }
        }
        val cp = line.text.codePointAt(idx)
        // For Latin/numeric words, start from the start of the word; for CJK and Hangul start at tapped char.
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
        return ViewportSelection(raw, startOffset, startOffset + raw.length, top + shift, bottom + shift, window[0] + viewX)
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

    /** The link of the image under a finger. */
    private fun linkedImageAt(viewX: Float, viewY: Float): ReaderLink? {
        val chapter = laidOut ?: return null
        val sy = if (chapter.continuous) scrollYFloat else 0f
        val first = if (chapter.continuous) 0 else (pageIndex - (pageIndex % chapter.pagesPerView)).coerceIn(0, chapter.pages.lastIndex)
        val last = if (chapter.continuous) 0 else min(first + chapter.pagesPerView - 1, chapter.pages.lastIndex)
        // Note marks are smaller than a finger.
        val near = 8f * density
        for (slot in 0..(last - first)) {
            val x = viewX - (chapter.marginLeft + slot * (chapter.pageWidth + chapter.columnGap))
            val y = viewY - chapter.marginTop + sy
            chapter.pages[first + slot].images.firstOrNull {
                it.link != null && x >= it.dest.left - near && x <= it.dest.right + near && y >= it.dest.top - near && y <= it.dest.bottom + near
            }?.let { return it.link }
        }
        return null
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
        // Expand Latin/numeric/Hangul word tokens on long-press; for CJK take up to 2 contiguous ideographs for quick lookup.
        if (isWordToken(cp) || isHangul(cp)) {
            var s = idx
            while (s > 0) {
                val prev = line.text.codePointBefore(s)
                if (!isWordToken(prev) && !isHangul(prev)) break
                s -= Character.charCount(prev)
            }
            var e = idx + cpLen
            while (e < line.text.length) {
                val next = line.text.codePointAt(e)
                if (!isWordToken(next) && !isHangul(next)) break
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

        internal fun isWordToken(cp: Int): Boolean =
            !isHanOrKana(cp) && !isHangul(cp) && (
                Character.isLetterOrDigit(cp) ||
                    Character.getType(cp) == Character.NON_SPACING_MARK.toInt() ||
                    cp == 0x00AD
                )

        internal fun isHangul(cp: Int): Boolean =
            cp in 0xAC00..0xD7A3 || cp in 0x1100..0x11FF || cp in 0x3130..0x318F ||
                cp in 0xA960..0xA97F || cp in 0xD7B0..0xD7FF

        private fun isHanOrKana(cp: Int): Boolean =
            cp in 0x4E00..0x9FFF || cp in 0x3400..0x4DBF || cp in 0x20000..0x323AF ||
                cp in 0xF900..0xFAFF || cp in 0x3040..0x30FF || cp in 0x31F0..0x31FF ||
                cp in 0xFF66..0xFF9F || cp == 0x3005 || cp == 0x3006 || cp == 0x3007 || cp == 0x303B

        internal fun isLookupChar(cp: Int): Boolean = isHanOrKana(cp) || isHangul(cp) || isWordToken(cp)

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

        private fun isHanIdeograph(cp: Int): Boolean =
            (cp in 0x4E00..0x9FFF) || (cp in 0x3400..0x4DBF) || (cp in 0x20000..0x3FFFF) ||
                (cp in 0xF900..0xFAFF) || cp == 0x3005 || cp == 0x3007

        private fun hasVertSubstitution(paint: Paint, cp: Int): Boolean =
            EastAsianTypography.hasVertSubstitution(paint, cp)

        private fun inkCenterYOffset(paint: Paint, mark: String): Float {
            val b = android.graphics.Rect()
            paint.getTextBounds(mark, 0, mark.length, b)
            return if (!b.isEmpty) -(b.top + b.bottom) * 0.5f else -(paint.fontMetrics.ascent + paint.fontMetrics.descent) * 0.5f
        }
    }
}

/**
 * Smooth Gaussian-feathered word-blob blur for unrevealed DuChinese translation spoilers,
 * matching the desktop reader (`src/reader/mod.rs` `paint_spoiler_blur` & `src/reader/layout.rs`
 * `spoiler_blobs_*`). Draws no real glyphs while hidden, so translations are genuinely unreadable
 * until tapped.
 */
internal object SpoilerBlur {
    private const val HORIZ_WIDTH = 64
    private const val HORIZ_HEIGHT = 32
    private const val SQRT_2 = 1.41421356f

    private fun buildCloudBitmap(
        width: Int,
        height: Int,
        ax: Float,
        sx: Float,
        ay: Float,
        sy: Float,
    ): Bitmap {
        val vals = FloatArray(width * height)
        var peak = 0f
        for (y in 0 until height) {
            val v = (y + 0.5f) / height
            val gy = gaussianBox(v, ay, sy)
            val row = y * width
            for (x in 0 until width) {
                val u = (x + 0.5f) / width
                val gx = gaussianBox(u, ax, sx)
                val value = gx * gy
                vals[row + x] = value
                if (value > peak) peak = value
            }
        }
        val scale = if (peak > 0f) 1f / peak else 1f
        val pixels = IntArray(width * height) { i ->
            val a = (vals[i] * scale * 255f).roundToInt().coerceIn(0, 255)
            Color.argb(a, 255, 255, 255)
        }
        return Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
    }

    /** Shared 64×32 white Gaussian-feathered horizontal cloud bitmap, tinted at draw time. */
    val cloudBitmap: Bitmap by lazy {
        buildCloudBitmap(HORIZ_WIDTH, HORIZ_HEIGHT, 0.24f, 0.11f, 0.30f, 0.145f)
    }

    /** Shared 32×64 white Gaussian-feathered vertical cloud bitmap (transposed margins for vertical columns). */
    val cloudBitmapVertical: Bitmap by lazy {
        buildCloudBitmap(HORIZ_HEIGHT, HORIZ_WIDTH, 0.30f, 0.145f, 0.24f, 0.11f)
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
        val bitmap = if (line.vertical) cloudBitmapVertical else cloudBitmap
        val padX = if (line.vertical) fp * 0.42f else fp * 0.45f
        val padY = if (line.vertical) fp * 0.45f else fp * 0.42f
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
