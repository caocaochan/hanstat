const flow = document.getElementById("flow");
const viewport = document.getElementById("viewport");
const vertical = flow.classList.contains("vertical");
const range = document.createRange();
const runs = [];

for (const paragraph of flow.querySelectorAll("[data-start]")) {
    let start = Number(paragraph.dataset.start);
    const walker = document.createTreeWalker(paragraph, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
        const node = walker.currentNode;
        if (node.length === 0 || node.parentElement.closest("rt")) continue;
        runs.push({ node, start });
        start += node.length;
    }
}

const lastRun = runs[runs.length - 1];
const lastOffset = lastRun ? lastRun.start + lastRun.node.length - 1 : 0;
const gap = Number.parseFloat(getComputedStyle(flow).columnGap) || 0;
let width = 0;
let height = 0;
let stride = 0;
let pagesPerView = 1;
let pageStarts = [0];
let readerOffset = 0;

function findRunIndex(offset) {
    let low = 0;
    let high = runs.length - 1;
    while (low < high) {
        const middle = Math.ceil((low + high) / 2);
        if (runs[middle].start <= offset) low = middle;
        else high = middle - 1;
    }
    return low;
}

function pageForOffset(offset, origin) {
    if (runs.length === 0) return 0;
    const { node, start } = runs[findRunIndex(offset)];
    const index = Math.max(0, Math.min(offset - start, node.length - 1));
    range.setStart(node, index);
    range.setEnd(node, index + 1);
    const rect = range.getBoundingClientRect();
    const leading = vertical ? rect.top - origin.top : rect.left - origin.left;
    return Math.max(0, Math.floor((leading + gap / 2) / stride));
}

function measurePages() {
    const rect = viewport.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return false;
    const columnCount = Number.parseInt(getComputedStyle(flow).columnCount, 10) || 1;
    if (rect.width === width && rect.height === height && pagesPerView === columnCount) return true;
    width = rect.width;
    height = rect.height;
    pagesPerView = columnCount;
    stride = ((vertical ? height : width) + gap) / pagesPerView;

    // Columns advance in the inline direction, including down the screen in vertical text.
    const origin = flow.getBoundingClientRect();
    const pageCount = pageForOffset(lastOffset, origin) + 1;
    pageStarts = [0];
    for (let page = 1; page < pageCount; page++) {
        let low = pageStarts[page - 1] + 1;
        let high = lastOffset;
        while (low < high) {
            const middle = Math.floor((low + high) / 2);
            if (pageForOffset(middle, origin) < page) low = middle + 1;
            else high = middle;
        }
        pageStarts.push(low);
    }
    return true;
}

function showReaderPage(offset) {
    readerOffset = offset;
    if (!measurePages()) return null;
    let page = pageStarts.findIndex(start => start > offset) - 1;
    if (page < 0) page = offset < 0 ? 0 : pageStarts.length - 1;
    const first = page - page % pagesPerView;
    const last = Math.min(first + pagesPerView - 1, pageStarts.length - 1);
    const shift = -first * stride;
    flow.style.transform = vertical ? `translateY(${shift}px)` : `translateX(${shift}px)`;
    return [first, last, pageStarts.length, pageStarts[first], pageStarts[first - pagesPerView], pageStarts[last + 1]];
}

window.addEventListener("resize", () => showReaderPage(readerOffset));

function showReaderHighlights(saved, spoken, decoration, vocabulary) {
    if (!CSS.highlights || !window.Highlight) return;
    registerReaderHighlight("saved-passages", saved);
    registerReaderHighlight("spoken-sentence", spoken);
    document.documentElement.dataset.vocabularyDecoration = decoration;
    for (const name of ["yedu-vocab-unseen", "yedu-vocab-card", "yedu-vocab-known"]) {
        registerReaderHighlight(name, vocabulary[name] || [], -1);
    }
}

function registerReaderHighlight(name, spans, priority = 0) {
    if (!spans.length) {
        CSS.highlights.delete(name);
        return;
    }
    const highlight = new Highlight();
    highlight.priority = priority;
    for (const [start, end] of spans) {
        for (let i = findRunIndex(start); i < runs.length && runs[i].start < end; i++) {
            const run = runs[i];
            const from = Math.max(0, start - run.start);
            const to = Math.min(run.node.length, end - run.start);
            if (from >= to) continue;

            const part = new Range();
            part.setStart(run.node, from);
            part.setEnd(run.node, to);
            highlight.add(part);
        }
    }
    CSS.highlights.set(name, highlight);
}

function isBlankReaderTap(xFraction, yFraction) {
    const selection = window.getSelection();
    if (selection && !selection.isCollapsed) return false;
    const x = xFraction * innerWidth;
    const y = yFraction * innerHeight;
    const target = document.elementFromPoint(x, y);
    if (target?.closest("a, button, img")) return false;
    const text = target?.closest("p, h1");
    if (!text) return true;

    range.selectNodeContents(text);
    return !Array.from(range.getClientRects()).some(rect =>
        x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
    );
}

function readerSelection() {
    const selection = window.getSelection();
    if (!selection || selection.isCollapsed) return null;
    const selected = selection.getRangeAt(0);
    let first = null;
    let after = 0;
    let text = "";
    for (const { node, start } of runs) {
        if (!selected.intersectsNode(node)) continue;
        const from = selected.startContainer === node ? selected.startOffset : 0;
        const to = selected.endContainer === node ? selected.endOffset : node.length;
        if (from >= to) continue;

        if (first === null) first = start + from;
        else if (start + from > after) text += "\n\n";
        text += node.substringData(from, to - from);
        after = start + to;
    }
    if (first === null) return [selection.toString(), 0, 0];
    return [text, first, after];
}
