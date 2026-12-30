package io.github.caocaochan.hanstat

import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewParent
import android.view.Window
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.FlingBehavior
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min

/** Whether lists and settings go page by page here: the e-reader edition, unless its reader prefers scrolling. */
@Composable
internal fun einkPaged(): Boolean = BuildConfig.EREADER_BUILD && LocalEInkSettings.current.paginatedLists

/** True inside something that is paged, where [PageSection] makes tabs. */
internal val LocalInPages = staticCompositionLocalOf { false }

/** The pager around this one, for page buttons at the ends of the inner one. */
private val LocalPager = staticCompositionLocalOf<Pager?> { null }

/** False while what is paged is composed but not on screen. */
internal val LocalPagerShown = staticCompositionLocalOf<() -> Boolean> { { true } }

/** True where the page buttons mean something else at the last page, like showing the answer of a card. */
internal val LocalPassKeysOn = staticCompositionLocalOf { false }

/** Kept on one page although the semantics tree does not show it as one row. */
internal fun Modifier.pageRow(): Modifier =
    if (BuildConfig.EREADER_BUILD) semantics { set(PageRowKey, true) } else this

/** Kept on one page while it takes at most half of it. */
internal fun Modifier.pageGroup(): Modifier =
    if (BuildConfig.EREADER_BUILD) semantics { set(PageGroupKey, true) } else this

/** A tab of the paged column around it. Elsewhere its content stands in the column as it is. */
@Composable
internal fun PageSection(title: String, spacing: Dp = 8.dp, content: @Composable () -> Unit) {
    if (!LocalInPages.current) return content()
    Column(
        Modifier.fillMaxWidth().semantics { set(PageTabKey, title) }.padding(top = 6.dp),
        verticalArrangement = Arrangement.spacedBy(spacing),
    ) { content() }
}

// ---- Page buttons of the device ----

/** Sends the page buttons to whatever is paged in the window in front; the newest pager comes first. */
internal object PageKeys {
    private class Entry(val window: Window?, val shown: () -> Boolean, val turn: (forward: Boolean) -> Boolean)

    private val entries = ArrayList<Entry>()
    private var held: Int? = null
    var settings: EInkSettings = EInkSettings()

    fun add(window: Window?, shown: () -> Boolean, turn: (Boolean) -> Boolean): () -> Unit {
        val entry = Entry(window, shown, turn)
        entries += entry
        return { entries -= entry }
    }

    /** [window] is null for the activity. */
    fun dispatch(window: Window?, focused: View?, event: KeyEvent): Boolean {
        if (!BuildConfig.EREADER_BUILD) return false
        if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount > 0) {
            // The rest of a press that turned a page.
            if (held != event.keyCode) return false
            if (event.action == KeyEvent.ACTION_UP) held = null
            return true
        }
        held = null
        val entry = entries.lastOrNull { it.window == window && it.shown() } ?: return false
        val typing = focused?.onCheckIsTextEditor() == true
        val forward = menuPageKey(event.keyCode, settings, typing) ?: return false
        return entry.turn(forward).also { if (it) held = event.keyCode }
    }
}

/** True for the next page, false for the previous one, null when the key means nothing in menus. */
internal fun menuPageKey(keyCode: Int, settings: EInkSettings, typing: Boolean): Boolean? {
    if (!settings.hardwareKeysEnabled || !settings.menuKeysEnabled || !settings.paginatedLists) return null
    // Space presses the focused button.
    if (keyCode == KeyEvent.KEYCODE_SPACE) return null
    val cursor = keyCode == KeyEvent.KEYCODE_DPAD_LEFT || keyCode == KeyEvent.KEYCODE_DPAD_RIGHT ||
        keyCode == KeyEvent.KEYCODE_DPAD_UP || keyCode == KeyEvent.KEYCODE_DPAD_DOWN
    if (typing && cursor) return null
    return resolveEInkHardwareKey(keyCode, settings.swapHardwareKeys)?.let { it == ReaderCommand.Next }
}

private const val FocusHolderTag = "eink focus"

/**
 * Keeps the focus on an empty view while nothing else in [window] has it. After a touch, Android uses up the first press
 * of a page key only to look for something to focus.
 */
internal fun holdFocus(window: Window) {
    val root = window.decorView as? ViewGroup ?: return
    if (!BuildConfig.EREADER_BUILD || root.findViewWithTag<View>(FocusHolderTag) != null) return
    val holder = View(root.context).apply {
        tag = FocusHolderTag
        isFocusable = true
        isFocusableInTouchMode = true
        defaultFocusHighlightEnabled = false
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    root.addView(holder, ViewGroup.LayoutParams(1, 1))
    root.viewTreeObserver.addOnGlobalFocusChangeListener { _, now ->
        // One view may be passing the focus on to another.
        if (now == null) holder.post { if (root.findFocus() == null) holder.requestFocus() }
    }
    holder.post { if (root.findFocus() == null) holder.requestFocus() }
}

private class PageKeyCallback(val window: Window, val before: Window.Callback) : Window.Callback by before {
    override fun dispatchKeyEvent(event: KeyEvent): Boolean =
        PageKeys.dispatch(window, window.currentFocus, event) || before.dispatchKeyEvent(event)
}

/** The dialog [view] is in; null in the activity. */
private fun dialogWindow(view: View): Window? {
    var parent: ViewParent? = view.parent
    while (parent != null) {
        if (parent is DialogWindowProvider) return parent.window
        parent = parent.parent
    }
    return (view as? DialogWindowProvider)?.window
}

@Composable
internal fun PageKeysTo(turn: (forward: Boolean) -> Boolean) {
    if (!BuildConfig.EREADER_BUILD) return
    val view = LocalView.current
    val now by rememberUpdatedState(turn)
    val shown = LocalPagerShown.current
    DisposableEffect(view, shown) {
        val window = dialogWindow(view)
        val callback = window?.callback
        if (callback != null && callback !is PageKeyCallback) window.callback = PageKeyCallback(window, callback)
        if (window != null) holdFocus(window)
        val remove = PageKeys.add(window, shown) { now(it) }
        onDispose { remove() }
    }
}

// ---- What the bar shows ----

@Stable
internal abstract class Pager(val scope: CoroutineScope) {
    val id = lastId.incrementAndGet()
    var viewport by mutableIntStateOf(0)

    /** Px of the viewport that hold whole rows; what is below stays hidden. */
    var cut by mutableIntStateOf(Int.MAX_VALUE)
    var choosing by mutableStateOf(false)

    abstract val page: Int
    abstract val count: Int
    open val tabs: List<String> get() = emptyList()
    open val tab: Int get() = 0
    abstract val canBack: Boolean
    abstract val canForward: Boolean
    open val overflows: Boolean get() = count > 1

    abstract fun turn(forward: Boolean)
    abstract fun open(page: Int)
    open fun openTab(tab: Int) = Unit

    /** Tab name and rows of [page], for the list of pages. */
    open fun about(page: Int): Pair<String?, String> = null to ""
    open fun nameOfNext(forward: Boolean): String? = null

    /** False until its first page is ready with the tabs and the bar, so that nothing shows before they do. */
    open val ready: Boolean get() = true

    /** The view it is in, and the pager around it there. */
    var host: View? = null
    var around: Pager? = null
    var passOn = false

    fun key(forward: Boolean): Boolean {
        if (overflows && if (forward) canForward else canBack) {
            choosing = false
            turn(forward)
            return true
        }
        if (around?.takeIf { it.host === host }?.key(forward) == true) return true
        return overflows && !passOn
    }

    private companion object {
        val lastId = AtomicInteger()
    }
}

private fun marksOf(view: View, id: Int, viewport: Int, offset: Int, density: Density): PageMarks? {
    val root = (view as? RootForTest)?.semanticsOwner?.unmergedRootSemanticsNode ?: return null
    val node = findPager(root, id) ?: return null
    val marks = with(density) { readPageMarks(node, viewport, offset, 5.dp.roundToPx(), 40.dp.roundToPx()) }
    return PageMarks(marks.blocks, marks.tabs, readPageTexts(node, offset))
}

/** Shows [cut] px from the top, and takes no taps below. */
private class TopShape(private val cut: Int) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline =
        Outline.Rectangle(Rect(0f, 0f, size.width, min(size.height, cut.toFloat())))
}

private fun Modifier.showCut(pager: Pager): Modifier = graphicsLayer {
    clip = true
    shape = TopShape(pager.cut)
    if (pager is LazyPager && !pager.placed) alpha = 0f
}

/**
 * The row that began the page when it was last turned to: the [nth] one that says [text]. After a rotation the
 * same px are another row. Turning the pages sets it and a new layout doesn't, so rotating back shows the same page.
 */
private class PageRow(var text: String? = null, var nth: Int = 0, /** Where the page shown now begins. */ var start: Int = 0) {
    companion object {
        val Saver = listSaver<PageRow, Any>({ listOf(it.text.orEmpty(), it.nth, it.start) }) {
            PageRow((it[0] as String).ifEmpty { null }, it[1] as Int, it[2] as Int)
        }
    }
}

private class ColumnPager(val state: ScrollState, val row: PageRow, scope: CoroutineScope) : Pager(scope) {
    private var texts = emptyList<Pair<String, Int>>()
    var content by mutableIntStateOf(0)
    var changes by mutableIntStateOf(0)
    var spans by mutableStateOf<List<PageSpan>>(emptyList())
    var titles by mutableStateOf<List<String>>(emptyList())
    private var at by mutableIntStateOf(0)

    override val page get() = at
    override val count get() = spans.size
    override val tabs get() = titles
    override val tab get() = spans.getOrNull(at)?.tab ?: 0
    override val canBack get() = at > 0
    override val canForward get() = at < spans.lastIndex
    override var ready by mutableStateOf(false)

    /** Whether the page that is asked for is the one laid out. */
    val inPlace: Boolean get() = spans.getOrNull(at)?.let { it.start == state.value } != false

    fun measured(marks: PageMarks, marginPx: Int) {
        titles = marks.tabs.map { it.title }
        spans = breakPages(marks.blocks, marks.tabs, content, viewport, marginPx)
        texts = marks.texts
        settle(marks.blocks.firstOrNull { it.editing }?.top)
    }

    private fun pageOf(y: Int) = spans.indexOfLast { it.start <= y }.coerceAtLeast(0)

    /** After the content or its room changed: the page that holds what was shown, from its beginning. */
    private fun settle(editing: Int?) {
        if (spans.isEmpty()) return
        // Content that got shorter pulls the scroll position back; any other difference is a jump by something else.
        val stayed = state.value == row.start || state.value == state.maxValue && state.value < row.start
        val top = if (stayed) texts.filter { it.first == row.text }.getOrNull(row.nth)?.second else null
        if (editing != null || top != null) show(pageOf(editing ?: top ?: 0)) else open(pageOf(state.value))
    }

    override fun open(page: Int) {
        show(page)
        val span = spans.getOrNull(page) ?: return
        // The first page stays the first one, whatever stands there.
        val first = if (page == 0) -1 else texts.indexOfFirst { it.second >= span.start && it.second < span.end }
        row.text = texts.getOrNull(first)?.first
        row.nth = if (first < 0) 0 else texts.take(first).count { it.first == row.text }
    }

    private fun show(page: Int) {
        val span = spans.getOrNull(page) ?: return
        at = page
        row.start = span.start
        cut = if (spans.size == 1) Int.MAX_VALUE else span.end - span.start
        if (state.value != span.start) scope.launch { state.scrollTo(span.start) }
    }

    override fun turn(forward: Boolean) = open(at + if (forward) 1 else -1)

    override fun openTab(tab: Int) {
        spans.indexOfFirst { it.tab == tab }.takeIf { it >= 0 }?.let(::open)
    }

    override fun about(page: Int): Pair<String?, String> {
        val span = spans.getOrNull(page) ?: return null to ""
        return titles.getOrNull(span.tab) to span.labels.distinct().take(6).joinToString(" · ")
    }

    override fun nameOfNext(forward: Boolean): String? {
        val next = spans.getOrNull(at + if (forward) 1 else -1) ?: return null
        return if (next.tab == tab) null else titles.getOrNull(next.tab)
    }

    fun moved(y: Int) {
        val span = spans.getOrNull(at) ?: return
        // Shorter content is measured anew anyway.
        if (y == span.start || y == state.maxValue && y < span.start) return
        open(pageOf(y))
    }
}

/** `Column(modifier.verticalScroll(state).then(inner))`, by pages in the e-reader edition. */
@Composable
internal fun PagedColumn(
    modifier: Modifier = Modifier,
    inner: Modifier = Modifier,
    state: ScrollState = rememberScrollState(),
    verticalArrangement: Arrangement.Vertical = Arrangement.Top,
    horizontalAlignment: Alignment.Horizontal = Alignment.Start,
    footer: (@Composable (Pager) -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (!einkPaged()) {
        Column(
            modifier.verticalScroll(
                state,
                flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
            ).then(inner),
            verticalArrangement, horizontalAlignment, content,
        )
        return
    }
    val scope = rememberCoroutineScope()
    val row = rememberSaveable(state, saver = PageRow.Saver) { PageRow() }
    val pager = remember(state, row) { ColumnPager(state, row, scope) }
    val view = LocalView.current
    val density = LocalDensity.current
    LaunchedEffect(pager, density) {
        snapshotFlow { Triple(pager.changes, pager.content, pager.viewport) }.collectLatest {
            // The tree is up to date once the frame is laid out.
            withFrameNanos {}
            val tabs = pager.titles
            if (pager.viewport > 0) {
                marksOf(view, pager.id, pager.viewport, state.value, density)?.let {
                    pager.measured(it, with(density) { 30.dp.roundToPx() })
                }
            }
            if (!pager.ready) {
                // New tabs take height from the page, which then is measured again, from the top of this block.
                if (pager.titles != tabs || !pager.inPlace) repeat(2) { withFrameNanos {} }
                pager.ready = true
            }
        }
    }
    // Content that never comes to rest is shown all the same.
    LaunchedEffect(pager) {
        delay(500)
        pager.ready = true
    }
    LaunchedEffect(pager) { snapshotFlow { state.value }.collectLatest(pager::moved) }
    PagerFrame(modifier, pager, footer) {
        Box(Modifier.semantics { set(PagerKey, pager.id) }.showCut(pager)) {
            Column(
                Modifier.fillMaxWidth()
                    .layout { measurable, constraints ->
                        if (constraints.hasBoundedHeight) pager.viewport = constraints.maxHeight
                        val placed = measurable.measure(constraints)
                        layout(placed.width, placed.height) { placed.place(0, 0) }
                    }
                    .verticalScroll(state, enabled = false)
                    .layout { measurable, constraints ->
                        val placed = measurable.measure(constraints)
                        pager.content = placed.height
                        // Room below, so that the last page can begin at its first row too.
                        val room = if (placed.height > pager.viewport) pager.viewport else 0
                        layout(placed.width, placed.height + room) { placed.place(0, 0) }
                    }
                    .then(inner),
                verticalArrangement, horizontalAlignment,
            ) {
                CompositionLocalProvider(LocalInPages provides true, LocalPager provides pager) { content() }
            }
        }
    }
}

// ---- Lazy lists ----

private interface Rows {
    val first: Int
    val firstOffset: Int
    val total: Int

    /** Indices and heights of what is laid out. */
    val shown: List<Triple<Int, Int, Int>>
    suspend fun by(px: Float): Float
    suspend fun to(index: Int, offset: Int)
}

private class ListRows(val state: LazyListState) : Rows {
    override val first get() = state.firstVisibleItemIndex
    override val firstOffset get() = state.firstVisibleItemScrollOffset
    override val total get() = state.layoutInfo.totalItemsCount
    override val shown
        get() = state.layoutInfo.let { info -> info.visibleItemsInfo.map { Triple(it.index, it.offset - info.viewportStartOffset, it.size) } }
    override suspend fun by(px: Float) = state.scrollBy(px)
    override suspend fun to(index: Int, offset: Int) = state.scrollToItem(index, offset)
}

private class GridRows(val state: LazyGridState) : Rows {
    override val first get() = state.firstVisibleItemIndex
    override val firstOffset get() = state.firstVisibleItemScrollOffset
    override val total get() = state.layoutInfo.totalItemsCount
    override val shown
        get() = state.layoutInfo.let { info ->
            info.visibleItemsInfo.map { Triple(it.index, it.offset.y - info.viewportStartOffset, it.size.height) }
        }
    override suspend fun by(px: Float) = state.scrollBy(px)
    override suspend fun to(index: Int, offset: Int) = state.scrollToItem(index, offset)
}

private class LazyPager(val rows: Rows, val view: View, scope: CoroutineScope) : Pager(scope) {
    var density: Density = Density(1f)
    var name: ((Int) -> String?)? = null

    /** Where the pages before this one begin, as far as they were turned one by one. */
    private var back by mutableStateOf<List<Pair<Int, Int>>>(emptyList())

    /** Pages before the first one of [back]. */
    private var skipped by mutableIntStateOf(0)
    private var start: Pair<Int, Int>? = null
    private var after by mutableIntStateOf(0)
    private var perPage by mutableIntStateOf(1)

    /** The first row that is whole; the end of the one above may still show. */
    private var firstRow by mutableIntStateOf(0)
    private var top by mutableStateOf(true)
    private var end by mutableStateOf(true)

    override val page get() = skipped + back.size
    override val count get() = if (end) page + 1 else page + 1 + ceil(after.toFloat() / perPage).toInt().coerceAtLeast(1)
    override val canBack get() = !top
    override val canForward get() = !end
    override val overflows get() = !top || !end

    /** False until the page that holds the asked row is shown. */
    var placed by mutableStateOf(true)
    var looked by mutableIntStateOf(0)

    /** The page that holds the row [index], counted from the beginning of the list. */
    suspend fun openAt(index: Int) {
        val page = index.coerceAtMost(max(0, rows.total - 1)) / perPage
        rows.to(page * perPage, 0)
        back = emptyList()
        skipped = page
        start = rows.first to rows.firstOffset
        look()
    }

    /** Reads the page that is laid out now. */
    fun look() {
        if (viewport > 0 && rows.total > 0) looked++
        val shown = rows.shown
        if (viewport <= 0 || shown.isEmpty()) {
            top = rows.first == 0 && rows.firstOffset == 0
            end = true
            cut = Int.MAX_VALUE
            return
        }
        val here = rows.first to rows.firstOffset
        if (here != start) {
            // Moved by something other than the bar: a jump to a chapter, a new search.
            if (here == 0 to 0) {
                back = emptyList()
                skipped = 0
            } else if (start != null || back.isEmpty()) {
                back = emptyList()
                skipped = max(1, ceil(here.first.toFloat() / max(1, shown.size - 1)).toInt())
            }
            start = here
        }
        val last = shown.last()
        end = last.first >= rows.total - 1 && last.second + last.third <= viewport
        top = here == 0 to 0
        cut = if (end) Int.MAX_VALUE else {
            val marks = marksOf(view, id, viewport, 0, density)
            // Items the tree knows nothing about are whole rows of their own.
            val blocks = marks?.blocks.orEmpty() + shown.filter { item ->
                item.third <= viewport && marks?.blocks.orEmpty().none { it.bottom > item.second && it.top < item.second + item.third }
            }.map { PageBlock(it.second, it.second + it.third, row = true) }
            visibleCut(joinBlocks(blocks, 0, Int.MAX_VALUE), viewport)
        }
        val whole = shown.filter { it.second >= 0 && it.second + it.third <= min(cut, viewport) }
        perPage = max(1, whole.size)
        firstRow = whole.minOfOrNull { it.first } ?: here.first
        after = rows.total - 1 - (whole.maxOfOrNull { it.first } ?: shown.first().first)
    }

    override fun turn(forward: Boolean) {
        scope.launch {
            val here = rows.first to rows.firstOffset
            if (forward) {
                if (end) return@launch
                rows.by(min(cut, viewport).toFloat())
                back = back + here
            } else {
                val last = back.lastOrNull()
                if (last != null) {
                    rows.to(last.first, last.second)
                    back = back.dropLast(1)
                } else {
                    val moved = -rows.by(-viewport.toFloat())
                    if (moved >= viewport - 1) {
                        // Down again to the first row that is whole.
                        val marks = marksOf(view, id, viewport, 0, density)?.blocks.orEmpty()
                        val first = marks.firstOrNull { it.top >= 0 && it.top < viewport / 2 }
                        if (first != null && first.top > 0) rows.by(first.top.toFloat())
                    }
                    skipped = if (rows.first == 0 && rows.firstOffset == 0) 0 else max(1, skipped - 1)
                }
            }
            start = rows.first to rows.firstOffset
            look()
        }
    }

    override fun open(page: Int) {
        if (page == this.page) return
        scope.launch {
            val known = back.getOrNull(page - skipped)
            if (known != null) {
                rows.to(known.first, known.second)
                back = back.take(page - skipped)
            } else {
                val from = firstRow - (this@LazyPager.page - page) * perPage
                rows.to(from.coerceIn(0, max(0, rows.total - 1)), 0)
                back = emptyList()
                skipped = if (rows.first == 0 && rows.firstOffset == 0) 0 else page
            }
            start = rows.first to rows.firstOffset
            look()
        }
    }

    override fun about(page: Int): Pair<String?, String> {
        val from = (firstRow - (this.page - page) * perPage).coerceIn(0, max(0, rows.total - 1))
        val to = (from + perPage - 1).coerceAtMost(max(0, rows.total - 1))
        val name = name ?: return null to ""
        return null to listOfNotNull(name(from), name(to)).distinct().joinToString("–")
    }
}

@Composable
private fun PagedRows(modifier: Modifier, rows: Rows, itemName: ((Int) -> String?)?, openAt: Int? = null, footer: (@Composable (Pager) -> Unit)? = null, list: @Composable (room: Dp) -> Unit) {
    val scope = rememberCoroutineScope()
    val view = LocalView.current
    val density = LocalDensity.current
    val pager = remember(rows) { LazyPager(rows, view, scope) }
    if (openAt != null && pager.looked == 0) pager.placed = false
    LaunchedEffect(pager, openAt) {
        if (openAt == null) return@LaunchedEffect
        snapshotFlow { pager.looked }.first { it > 0 }
        pager.openAt(openAt)
        withFrameNanos {}
        pager.placed = true
    }
    pager.density = density
    pager.name = itemName
    LaunchedEffect(pager) {
        snapshotFlow { Triple(rows.shown, rows.total, pager.viewport) }.collectLatest {
            withFrameNanos {}
            pager.look()
        }
    }
    PagerFrame(modifier, pager, footer) {
        Box(Modifier.onSizeChanged { pager.viewport = it.height }.semantics { set(PagerKey, pager.id) }.showCut(pager)) {
            CompositionLocalProvider(LocalInPages provides true, LocalPager provides pager) {
                // Room below, so that the last page can begin at its first row too.
                list(if (rows.first == 0 && rows.firstOffset == 0 && !pager.canForward) 0.dp else with(density) { pager.viewport.toDp() })
            }
        }
    }
}

/** With at most this many items a list is laid out whole, and its pages are counted exactly. */
private const val WholeListItems = 60

private class WholeList : LazyListScope {
    val items = ArrayList<Pair<Any?, @Composable LazyItemScope.() -> Unit>>()
    var more = false

    override fun item(key: Any?, contentType: Any?, content: @Composable LazyItemScope.() -> Unit) {
        if (more || items.size >= WholeListItems) {
            more = true
            return
        }
        items += key to content
    }

    override fun items(count: Int, key: ((index: Int) -> Any)?, contentType: (index: Int) -> Any?, itemContent: @Composable LazyItemScope.(index: Int) -> Unit) {
        if (more || items.size + count > WholeListItems) {
            more = true
            return
        }
        for (i in 0 until count) items += key?.invoke(i) to { itemContent(i) }
    }

    @Deprecated("Lists use the one that is told the index.")
    override fun stickyHeader(key: Any?, contentType: Any?, content: @Composable LazyItemScope.() -> Unit) = item(key, contentType, content)

    override fun stickyHeader(key: Any?, contentType: Any?, content: @Composable LazyItemScope.(Int) -> Unit) {
        if (more || items.size >= WholeListItems) {
            more = true
            return
        }
        val at = items.size
        items += key to { content(at) }
    }
}

private class WholeItem(private val height: Dp) : LazyItemScope {
    override fun Modifier.fillParentMaxSize(fraction: Float): Modifier = fillMaxWidth(fraction).heightIn(min = height * fraction)
    override fun Modifier.fillParentMaxWidth(fraction: Float): Modifier = fillMaxWidth(fraction)
    override fun Modifier.fillParentMaxHeight(fraction: Float): Modifier = heightIn(min = height * fraction)
}

/** `LazyColumn`, by pages in the e-reader edition. [itemName] names rows in the list of pages. */
@Composable
internal fun PagedLazyColumn(
    modifier: Modifier = Modifier,
    state: LazyListState? = null,
    scrollState: ScrollState? = null,
    contentPadding: PaddingValues = PaddingValues(0.dp),
    verticalArrangement: Arrangement.Vertical = Arrangement.Top,
    horizontalAlignment: Alignment.Horizontal = Alignment.Start,
    flingBehavior: FlingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
    itemName: ((Int) -> String?)? = null,
    /** The row whose page is shown first; for lists of rows of one height. */
    openAt: Int? = null,
    footer: (@Composable (Pager) -> Unit)? = null,
    content: LazyListScope.() -> Unit,
) {
    val paged = einkPaged()
    // Once it was long it stays a lazy list, so that a search field in it keeps the focus while rows go.
    val long = remember(scrollState) { booleanArrayOf(false) }
    if (paged && (state == null || scrollState != null) && !long[0]) {
        val whole = WholeList().apply(content)
        long[0] = whole.more
        if (!whole.more) {
            PagedColumn(
                modifier,
                Modifier.padding(contentPadding),
                state = scrollState ?: rememberScrollState(),
                verticalArrangement = verticalArrangement,
                horizontalAlignment = horizontalAlignment,
                footer = footer,
            ) {
                val scope = remember { WholeItem(320.dp) }
                whole.items.forEachIndexed { i, (key, item) -> key(key ?: i) { Column(Modifier.fillMaxWidth(), horizontalAlignment = horizontalAlignment) { scope.item() } } }
            }
            return
        }
    }
    val list = state ?: rememberLazyListState()
    if (!paged) {
        LazyColumn(modifier, list, contentPadding, verticalArrangement = verticalArrangement, horizontalAlignment = horizontalAlignment, flingBehavior = flingBehavior, content = content)
        return
    }
    val rows = remember(list) { ListRows(list) }
    PagedRows(modifier, rows, itemName, openAt, footer) { room ->
        LazyColumn(
            Modifier.fillMaxWidth(), list, contentPadding.withRoom(room), verticalArrangement = verticalArrangement,
            horizontalAlignment = horizontalAlignment, userScrollEnabled = false, content = content,
        )
    }
}

/** `LazyVerticalGrid`, by pages in the e-reader edition. */
@Composable
internal fun PagedLazyGrid(
    columns: GridCells,
    modifier: Modifier = Modifier,
    state: LazyGridState = rememberLazyGridState(),
    contentPadding: PaddingValues = PaddingValues(0.dp),
    verticalArrangement: Arrangement.Vertical = Arrangement.Top,
    horizontalArrangement: Arrangement.Horizontal = Arrangement.Start,
    content: LazyGridScope.() -> Unit,
) {
    if (!einkPaged()) {
        LazyVerticalGrid(
            columns, modifier, state, contentPadding, verticalArrangement = verticalArrangement,
            horizontalArrangement = horizontalArrangement, content = content,
        )
        return
    }
    val rows = remember(state) { GridRows(state) }
    PagedRows(modifier, rows, null) { room ->
        LazyVerticalGrid(
            columns, Modifier.fillMaxWidth(), state, contentPadding.withRoom(room), verticalArrangement = verticalArrangement,
            horizontalArrangement = horizontalArrangement, userScrollEnabled = false, content = content,
        )
    }
}

@Composable
private fun PaddingValues.withRoom(room: Dp): PaddingValues {
    val way = LocalLayoutDirection.current
    return PaddingValues(calculateStartPadding(way), calculateTopPadding(), calculateEndPadding(way), calculateBottomPadding() + room)
}

// ---- Tabs, bar and list of pages ----

internal val PageBarHeight = 60.dp
private val PageTabHeight = 48.dp

/** Tabs above, the page bar below, and [region] between them. The bar is there when there is something to turn. */
@Composable
private fun PagerFrame(modifier: Modifier, pager: Pager, footer: (@Composable (Pager) -> Unit)? = null, region: @Composable () -> Unit) {
    pager.host = LocalView.current
    pager.around = LocalPager.current
    pager.passOn = LocalPassKeysOn.current
    PageKeysTo(pager::key)
    BackHandler(pager.choosing) { pager.choosing = false }
    // The header of a docked panel holds the tabs itself, beside its X.
    val bar = LocalPanelBar.current?.takeIf { it.docked }
    DisposableEffect(bar, pager) {
        if (bar != null && bar.pager == null) bar.pager = pager
        onDispose { if (bar?.pager === pager) bar.pager = null }
    }
    var listPage by remember { mutableIntStateOf(0) }
    val swipe = remember(pager) {
        Modifier.einkPageJumpScroll(true, { pager.canBack }, { pager.canForward }) { forward -> pager.key(forward) }
    }
    Layout(
        content = {
            Box { if (pager.tabs.size > 1 && (bar == null || bar.pager !== pager)) PageTabs(pager.tabs, pager.tab) { pager.choosing = false; pager.openTab(it) } }
            Box(swipe) {
                region()
                if (pager.choosing) DisableSelection { PageList(pager, listPage, Modifier.matchParentSize()) }
            }
            if (footer != null && !pager.choosing) Box { footer(pager) } else DisableSelection { PageBar(pager, listPage) { listPage = it } }
        },
        modifier = modifier.graphicsLayer { if (!pager.ready) alpha = 0f },
    ) { (tabs, body, bar), constraints ->
        val wide = Constraints(minWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else 0, maxWidth = constraints.maxWidth)
        val placedTabs = tabs.measure(wide)
        val placedBar = bar.measure(wide)
        val room = if (constraints.hasBoundedHeight) max(0, constraints.maxHeight - placedTabs.height - placedBar.height) else Constraints.Infinity
        val fill = if (constraints.minHeight == constraints.maxHeight && constraints.hasBoundedHeight) room else 0
        val placedBody = body.measure(wide.copy(minHeight = fill, maxHeight = room))
        val barShown = constraints.hasBoundedHeight && (footer != null || pager.overflows || pager.tabs.size > 1)
        val natural = placedTabs.height + placedBody.height + if (barShown) placedBar.height else 0
        val height = natural.coerceIn(constraints.minHeight, constraints.maxHeight)
        layout(maxOf(placedTabs.width, placedBody.width, placedBar.width), height) {
            placedTabs.place(0, 0)
            placedBody.place(0, placedTabs.height)
            if (barShown) placedBar.place(0, height - placedBar.height)
        }
    }
}

/** Every tab in one row, or in two when their names need it. */
@Composable
internal fun PageTabs(titles: List<String>, now: Int, modifier: Modifier = Modifier, line: Boolean = true, open: (Int) -> Unit) {
    val p = LocalYedu.current
    Column(modifier.fillMaxWidth()) {
        val letters = titles.sumOf { it.length }
        val lines = if (letters > 44 && titles.size > 3) titles.indices.chunked((titles.size + 1) / 2) else listOf(titles.indices.toList())
        for (some in lines) Row(Modifier.fillMaxWidth().height(PageTabHeight)) {
            for (i in some) {
                val on = i == now
                Box(
                    Modifier.weight(titles[i].length + 3f).fillMaxHeight().background(if (on) p.text else p.base)
                        .clickable(role = Role.Tab) { open(i) }.semantics { selected = on }.padding(horizontal = 6.dp),
                    contentAlignment = Alignment.Center,
                ) { FitText(titles[i], MaterialTheme.typography.labelLarge, color = if (on) p.base else p.text) }
            }
        }
        if (line) Box(Modifier.fillMaxWidth().height(2.dp).background(p.border))
    }
}

private const val ListedPages = 9

@Composable
private fun PageBar(pager: Pager, listPage: Int, onListPage: (Int) -> Unit) {
    val lists = ceil(pager.count / PagesPerList.toFloat()).toInt().coerceAtLeast(1)
    PageBarRow(
        label = if (pager.choosing) (if (lists > 1) "List ${listPage + 1} of $lists" else "Close list")
        else "${pager.page + 1} of ${pager.count}",
        back = if (pager.choosing) null else pager.nameOfNext(false),
        forward = if (pager.choosing) null else pager.nameOfNext(true),
        canBack = if (pager.choosing) listPage > 0 else pager.canBack,
        canForward = if (pager.choosing) listPage < lists - 1 else pager.canForward,
        onNumber = {
            onListPage(pager.page / PagesPerList)
            pager.choosing = !pager.choosing
        },
        turn = { forward -> if (pager.choosing) onListPage(listPage + if (forward) 1 else -1) else pager.turn(forward) },
    )
}

/** Previous, the number, Next. The same everywhere. */
@Composable
internal fun PageBarRow(
    label: String,
    canBack: Boolean,
    canForward: Boolean,
    modifier: Modifier = Modifier,
    back: String? = null,
    forward: String? = null,
    onNumber: (() -> Unit)? = null,
    turn: (forward: Boolean) -> Unit,
) {
    val p = LocalYedu.current
    Column(modifier.fillMaxWidth().background(p.base)) {
        Box(Modifier.fillMaxWidth().height(2.dp).background(p.border))
        Row(Modifier.fillMaxWidth().height(PageBarHeight - 2.dp), verticalAlignment = Alignment.CenterVertically) {
            for (next in listOf(false, true)) {
                val can = if (next) canForward else canBack
                val name = (if (next) forward else back) ?: if (next) "Next" else "Previous"
                val ink = if (can) p.text else Color.Transparent // Nothing there: grey would show as dots on every first page.
                if (next) Box(
                    Modifier.fillMaxHeight().then(if (onNumber != null) Modifier.clickable(role = Role.Button, onClickLabel = "List the pages", onClick = onNumber) else Modifier)
                        .padding(horizontal = 10.dp),
                    contentAlignment = Alignment.Center,
                ) { Text(label, color = p.text, style = MaterialTheme.typography.labelLarge.tabular(), maxLines = 1) }
                Row(
                    Modifier.weight(1f).fillMaxHeight().clickable(can, role = Role.Button) { turn(next) }
                        .semantics { contentDescription = if (next) "Next page" else "Previous page" }.padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp, if (next) Alignment.End else Alignment.Start),
                ) {
                    if (!next) Symbol(Glyph.Previous, ink, 20)
                    Text(name, Modifier.weight(1f, fill = false), color = ink, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (next) Symbol(Glyph.Next, ink, 20)
                }
            }
        }
    }
}

private const val PagesPerList = 24

/** All pages at once: names with their rows, or numbers in three columns when there are many. */
@Composable
private fun PageList(pager: Pager, listPage: Int, modifier: Modifier) {
    val p = LocalYedu.current
    val pages = (0 until pager.count).toList()
    Column(modifier.background(p.base).clickable(enabled = false) {}) {
        if (pager.count <= ListedPages) for (page in pages) {
            val on = page == pager.page
            val (tab, rows) = pager.about(page)
            Row(
                Modifier.fillMaxWidth().weight(1f, fill = false).heightIn(min = 40.dp).background(if (on) p.text else p.base)
                    .clickable(role = Role.Button) { pager.choosing = false; pager.open(page) }
                    .semantics { selected = on }.padding(horizontal = 16.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                val ink = if (on) p.base else p.text
                Text("${page + 1}", Modifier.width(26.dp), color = ink, style = MaterialTheme.typography.titleMedium.tabular(), textAlign = TextAlign.End)
                Column(Modifier.weight(1f)) {
                    Text(tab ?: rows.ifBlank { "Page ${page + 1}" }, color = ink, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (tab != null && rows.isNotBlank()) Text(rows, color = ink, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(p.border))
        } else for (line in pages.drop(listPage * PagesPerList).take(PagesPerList).chunked(3)) {
            Row(Modifier.fillMaxWidth().weight(1f, fill = false).heightIn(max = 72.dp)) {
                for (page in line) {
                    val on = page == pager.page
                    val ink = if (on) p.base else p.text
                    val (tab, rows) = pager.about(page)
                    Column(
                        Modifier.weight(1f).fillMaxHeight().background(if (on) p.text else p.base).border(0.5.dp, p.border)
                            .clickable(role = Role.Button) { pager.choosing = false; pager.open(page) }
                            .semantics { selected = on }.padding(horizontal = 6.dp),
                        Arrangement.Center, Alignment.CenterHorizontally,
                    ) {
                        Text("${page + 1}", color = ink, style = MaterialTheme.typography.titleMedium.tabular(), maxLines = 1)
                        val below = tab ?: rows
                        if (below.isNotBlank()) Text(below, color = ink, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                repeat(3 - line.size) { Box(Modifier.weight(1f)) }
            }
        }
    }
}

