package io.github.caocaochan.hanstat

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsConfiguration
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import kotlin.math.max
import kotlin.math.min

/** Something that stands on one page: a row, a text, one line of a long text. In px from the top of the content. */
internal data class PageBlock(
    val top: Int,
    val bottom: Int,
    val label: String? = null,
    /** Stays with what follows it. */
    val heading: Boolean = false,
    /** Looks like the name of something. Stays with a row right after it, but not with another text. */
    val title: Boolean = false,
    /** A row by itself: a break is allowed right at its edge, also without a gap. */
    val row: Boolean = false,
    /** Being typed in: its page is shown. */
    val editing: Boolean = false,
)

/** Where the tab [title] begins. */
internal data class PageTab(val title: String, val top: Int)

internal data class PageSpan(val start: Int, val end: Int, val tab: Int, val labels: List<String> = emptyList())

/** On one line, like a heading and its button, not one above the other. */
private fun beside(a: PageBlock, b: PageBlock) =
    max(a.bottom, b.bottom) - min(a.top, b.top) <= 2.2f * min(a.bottom - a.top, b.bottom - b.top)

/** What overlaps, or almost touches without being rows, belongs together. Bigger gaps are pictures the tree does not know. */
internal fun joinBlocks(found: List<PageBlock>, closePx: Int, pictureGapPx: Int): List<PageBlock> {
    val joined = ArrayList<PageBlock>()
    for (next in found.filter { it.bottom > it.top }.sortedWith(compareBy({ it.top }, { -it.bottom }))) {
        val last = joined.lastOrNull()
        val together = last != null &&
            (next.top < last.bottom || !last.row && !next.row && !last.heading && next.top - last.bottom < closePx)
        if (last != null && together) {
            joined[joined.lastIndex] = last.copy(
                bottom = max(last.bottom, next.bottom),
                label = last.label ?: next.label,
                heading = beside(last, next) && (last.heading || next.heading),
                // A name and its value; with a control beside it, it is a row of its own.
                title = beside(last, next) && (last.title || next.title) && !last.row && !next.row,
                row = last.row || next.row,
                editing = last.editing || next.editing,
            )
        } else {
            if (last != null && next.top - last.bottom >= pictureGapPx) joined += PageBlock(last.bottom, next.top, row = true)
            joined += next
        }
    }
    return joined
}

/** The frame of a card that is cut goes with its first and its last row. */
internal fun withFrames(blocks: List<PageBlock>, frames: List<IntRange>): List<PageBlock> {
    val out = blocks.toMutableList()
    for (frame in frames) {
        val first = out.indexOfFirst { it.top >= frame.first && it.bottom <= frame.last }
        val last = out.indexOfLast { it.top >= frame.first && it.bottom <= frame.last }
        if (first < 0) continue
        out[first] = out[first].copy(top = max(frame.first, out.getOrNull(first - 1)?.bottom ?: frame.first))
        out[last] = out[last].copy(bottom = min(frame.last, out.getOrNull(last + 1)?.top ?: frame.last))
    }
    return out
}

/** [next] would begin a page. A heading or a title at the foot of the page before goes with it, but the block at [from] stays. */
private fun withTitles(blocks: List<PageBlock>, from: Int, next: Int): Int {
    var at = next
    while (at - 1 > from && (blocks[at - 1].heading || blocks[at - 1].title && (blocks[at].row || blocks[at].heading))) at--
    return at
}

/** The first of [blocks] from [from] on that no longer fits when the page begins at [start]. */
private fun firstBeyond(blocks: List<PageBlock>, from: Int, until: Int, start: Int, height: Int): Int {
    var next = from
    while (next < until && blocks[next].bottom - start <= height) next++
    return if (next < until) withTitles(blocks, from, next) else next
}

/** The middle of the gap: there cards end and begin, whose frames the tree doesn't tell. */
private fun between(above: PageBlock, below: PageBlock): Int = if (below.top <= above.bottom) below.top else (above.bottom + below.top) / 2

/** Cuts [contentPx] into pages of at most [height]. Every tab begins a page. */
internal fun breakPages(blocks: List<PageBlock>, tabs: List<PageTab>, contentPx: Int, height: Int, marginPx: Int): List<PageSpan> {
    if (height <= 0 || contentPx <= 0) return emptyList()
    val pages = ArrayList<PageSpan>()
    val starts = if (tabs.isEmpty()) listOf(PageTab("", 0)) else tabs
    starts.forEachIndexed { tab, begin ->
        // What stands above the first tab goes with it.
        val top = if (tab == 0) 0 else begin.top
        val bottom = starts.getOrNull(tab + 1)?.top ?: contentPx
        val from = blocks.indexOfFirst { it.top >= top }.let { if (it < 0) blocks.size else it }
        val until = blocks.indexOfFirst { it.top >= bottom }.let { if (it < 0) blocks.size else it }
        if (from >= until && tabs.isNotEmpty() && bottom - top <= 0) return@forEachIndexed
        var start = top
        var at = from
        if (at >= until) {
            var y = top
            while (y < bottom) {
                pages += PageSpan(y, min(bottom, y + height), tab)
                y += height
            }
            return@forEachIndexed
        }
        while (at < until) {
            val next = firstBeyond(blocks, at, until, start, height)
            if (next == at) {
                // Taller than a page: in slices, the last of which goes on with what follows.
                val block = blocks[at]
                if (start < block.top) start = block.top
                while (block.bottom - start > height) {
                    pages += PageSpan(start, start + height, tab, listOfNotNull(block.label))
                    start += height
                }
                if (firstBeyond(blocks, at, until, start, height) > at) continue
                at++
                continue
            }
            val labels = (at until next).mapNotNull { blocks[it].label }
            if (next >= until) {
                val rest = bottom - start
                pages += PageSpan(start, if (rest <= height) bottom else blocks[next - 1].bottom, tab, labels)
            } else {
                val middle = between(blocks[next - 1], blocks[next])
                pages += PageSpan(start, min(middle, start + height), tab, labels)
                start = max(middle, blocks[next].top - marginPx)
            }
            at = next
        }
    }
    return pages
}

/** Rows a page of a lazy list shows whole, from what is laid out now: the y at which the page ends. */
internal fun visibleCut(blocks: List<PageBlock>, height: Int): Int {
    val shown = blocks.filter { it.bottom > 0 }
    val from = shown.indexOfFirst { it.top >= 0 }.let { if (it < 0) shown.size else it }
    val beyond = shown.indexOfFirst { it.bottom > height }
    if (beyond < 0) return height
    val cut = withTitles(shown, from, beyond)
    if (shown[cut].top <= 0) return height
    val end = if (cut > 0 && shown[cut - 1].bottom <= height) between(shown[cut - 1], shown[cut]) else shown[cut].top
    return min(end, height)
}

internal val PageRowKey = SemanticsPropertyKey<Boolean>("YeduPageRow")
internal val PageGroupKey = SemanticsPropertyKey<Boolean>("YeduPageGroup")
internal val PageTabKey = SemanticsPropertyKey<String>("YeduPageTab")
/** The number of the pager whose content this is. */
internal val PagerKey = SemanticsPropertyKey<Int>("YeduPager")

internal class PageMarks(
    val blocks: List<PageBlock>,
    val tabs: List<PageTab>,
    /** Every text and where it begins, in the order of the tree, which doesn't change with the width. */
    val texts: List<Pair<String, Int>> = emptyList(),
)

private const val WholeTextLines = 3

private fun firstText(node: SemanticsNode): String? {
    val config = node.config
    config.getOrNull(SemanticsProperties.Text)?.firstOrNull { it.isNotBlank() }?.let { return it.text }
    for (child in node.children) firstText(child)?.let { return it }
    return config.getOrNull(SemanticsProperties.ContentDescription)?.firstOrNull { it.isNotBlank() }
}

private fun SemanticsConfiguration.isControl(): Boolean =
    contains(SemanticsActions.OnClick) || contains(SemanticsProperties.ToggleableState) ||
        contains(SemanticsActions.SetText) || contains(SemanticsActions.SetProgress)

/** Finds the rows, texts and tabs below [pager]. [offset] is how far its content is scrolled. */
internal fun readPageMarks(pager: SemanticsNode, viewportPx: Int, offset: Int, closePx: Int, pictureGapPx: Int): PageMarks {
    val origin = pager.positionInRoot.y - offset
    val found = ArrayList<PageBlock>()
    val tabs = ArrayList<PageTab>()
    val frames = ArrayList<IntRange>()
    fun visit(node: SemanticsNode) {
        if (!node.layoutInfo.isPlaced) return
        val config = node.config
        val top = (node.positionInRoot.y - origin).toInt()
        val height = node.size.height
        config.getOrNull(PageTabKey)?.let { tabs += PageTab(it, top) }
        val heading = config.contains(SemanticsProperties.Heading)
        val whole = config.contains(PageRowKey) || config.contains(PagerKey) || config.isControl()
        val limit = if (config.contains(PageGroupKey)) viewportPx / 2 else viewportPx
        if (config.contains(PageGroupKey) && height > limit) frames += top..top + height
        if ((whole || config.contains(PageGroupKey)) && height in 1..limit) {
            val editing = config.contains(SemanticsActions.SetText) && config.getOrNull(SemanticsProperties.Focused) == true
            found += PageBlock(top, top + height, firstText(node), heading, row = true, editing = editing)
            return
        }
        val text = config.getOrNull(SemanticsProperties.Text)
        if (text != null && height > 0) {
            val layouts = ArrayList<TextLayoutResult>()
            val _ = config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(layouts)
            val layout = layouts.firstOrNull()
            val label = text.firstOrNull { it.isNotBlank() }?.text
            if (layout != null && layout.lineCount > WholeTextLines) {
                val shift = top + (height - layout.size.height) / 2
                for (line in 0 until layout.lineCount) {
                    found += PageBlock(
                        shift + layout.getLineTop(line).toInt(), shift + layout.getLineBottom(line).toInt(),
                        label.takeIf { line == 0 }, row = true,
                    )
                }
            } else {
                // Titles and labels are bold here, descriptions never are.
                val bold = (layout?.layoutInput?.style?.fontWeight ?: FontWeight.Normal) >= FontWeight.SemiBold
                found += PageBlock(top, top + height, label, heading, title = bold)
            }
            return
        }
        val children = node.children
        if (children.isEmpty()) {
            val means = config.contains(SemanticsProperties.ContentDescription) || config.contains(SemanticsProperties.ProgressBarRangeInfo)
            if (means && height > 0) found += PageBlock(top, top + height)
            return
        }
        for (child in children) visit(child)
    }
    for (child in pager.children) visit(child)
    return PageMarks(withFrames(joinBlocks(found.distinct(), closePx, pictureGapPx), frames), tabs.sortedBy { it.top })
}

/** The texts below [pager] for [PageMarks.texts]. [offset] is how far its content is scrolled. */
internal fun readPageTexts(pager: SemanticsNode, offset: Int): List<Pair<String, Int>> {
    val origin = pager.positionInRoot.y - offset
    val found = ArrayList<Pair<String, Int>>()
    fun visit(node: SemanticsNode) {
        if (!node.layoutInfo.isPlaced || node.config.contains(PagerKey)) return
        val text = node.config.getOrNull(SemanticsProperties.Text)?.firstOrNull { it.isNotBlank() }?.text
        if (text != null) found += text to (node.positionInRoot.y - origin).toInt()
        for (child in node.children) visit(child)
    }
    for (child in pager.children) visit(child)
    return found
}

internal fun findPager(root: SemanticsNode, id: Int): SemanticsNode? {
    if (root.config.getOrNull(PagerKey) == id) return root
    for (child in root.children) findPager(child, id)?.let { return it }
    return null
}
