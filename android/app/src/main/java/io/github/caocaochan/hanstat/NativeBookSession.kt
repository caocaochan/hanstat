package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Build
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.ScriptTarget
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.TextAlign
import java.io.OutputStream
import kotlin.math.max
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

private fun io.github.caocaochan.hanstat.readerbridge.TextLook.toLayout(): TextStyleLook =
    if (scale == 1f && !bold && !italic && opacity == 1f && letterSpacing == 0f &&
        color == null && background == null && !underline && !underlineWavy && !overline && !strike &&
        emphasis.isEmpty() && emphasisColor == null && emphasisUnder == 0.toByte() && !emphasisLeft &&
        valign == 0.toUByte() && family == 0.toUByte() && !combine && !smallCaps &&
        textTransform == 0.toUByte()
    ) {
        TextStyleLook.Plain
    } else {
        TextStyleLook(
            scale = scale,
            bold = bold,
            italic = italic,
            opacity = opacity,
            letterSpacing = letterSpacing,
            color = color?.toInt(),
            background = background?.toInt(),
            underline = underline,
            underlineWavy = underlineWavy,
            overline = overline,
            strike = strike,
            emphasis = emphasis,
            emphasisColor = emphasisColor?.toInt(),
            emphasisUnder = emphasisUnder.toInt(),
            emphasisLeft = emphasisLeft,
            valign = valign.toInt(),
            family = family.toInt(),
            combine = combine,
            smallCaps = smallCaps,
            textTransform = textTransform.toInt(),
        )
    }

internal data class ChapterIllustration(
    val offset: Int,
    val bitmap: Bitmap,
    val inline: Boolean,
    val fitPage: Boolean,
    val width: Float = 0f,
    val widthPct: Float = 0f,
    val height: Float = 0f,
    val heightPct: Float = 0f,
    val maxWidthPct: Float = 0f,
    val floatSide: Int = 0,
    val align: TextAlign = TextAlign.CENTER,
    val spaceBefore: Float = 0f,
    val spaceBeforePct: Float = 0f,
    val keepGroup: Int = 0,
    val filterInvert: Boolean = false,
    /** Where a tap on it leads. */
    val link: ReaderLink? = null,
    /** The number of the cell it is in, counted through all tables of the chapter; -1: in none. */
    val cell: Int = -1,
    /** Its own width in dp; 0: not known. */
    val naturalWidth: Float = 0f,
    /** Its size in em where it stands in its line as a character does; 0: it has a place of its own. */
    val lineWidth: Float = 0f,
    val lineHeight: Float = 0f,
    val insetStart: Float = 0f,
    val insetEnd: Float = 0f,
    val insetStartPct: Float = 0f,
    val insetEndPct: Float = 0f,
    /** Its file in the book. */
    val path: String = "",
)

/** How the book's CSS sets a run of text (Rust `TextLook`). */
internal data class TextStyleLook(
    /** Font size, a multiple of the reader's text size. */
    val scale: Float = 1f,
    val bold: Boolean = false,
    val italic: Boolean = false,
    val opacity: Float = 1f,
    /** A multiple of this text's own font size. */
    val letterSpacing: Float = 0f,
    /** CSS `color` as 0xAARRGGBB; null = theme ink. */
    val color: Int? = null,
    /** Inline CSS `background-color` as 0xAARRGGBB. */
    val background: Int? = null,
    val underline: Boolean = false,
    val underlineWavy: Boolean = false,
    val overline: Boolean = false,
    val strike: Boolean = false,
    /** CSS `text-emphasis` code ("" none, "\u0001" auto filled, "\u0002" auto open, else literal). */
    val emphasis: String = "",
    val emphasisColor: Int? = null,
    /** 0 = language default (under for Chinese, over for JA/KO), 1 = explicit under, -1 = explicit over. */
    val emphasisUnder: Int = 0,
    val emphasisLeft: Boolean = false,
    /** CSS `vertical-align`: 0 baseline, 1 super, 2 sub. */
    val valign: Int = 0,
    /** CSS `font-family` slot: 0 default, 1 serif, 2 sans, 3 kai, 4 mono, 5 cursive. */
    val family: Int = 0,
    /** CSS `text-combine-upright` (tate-chu-yoko in vertical mode). */
    val combine: Boolean = false,
    /** CSS `font-variant: small-caps` / `font-variant-caps: small-caps`. */
    val smallCaps: Boolean = false,
    /** CSS `text-transform`: 0 none, 1 uppercase, 2 lowercase, 3 capitalize, 4 full-width. */
    val textTransform: Int = 0,
) {
    companion object {
        val Plain = TextStyleLook()
    }
}

/** Inline text set differently from its paragraph; offsets are paragraph-relative. */
internal data class StyledSpan(val start: Int, val end: Int, val look: TextStyleLook)

internal data class ParagraphLayout(
    val heading: Boolean = false,
    val align: TextAlign = TextAlign.START,
    val justify: Boolean = true,
    val indent: Boolean = true,
    val indentEm: Float = 0f,
    val indentPct: Float = 0f,
    val ownIndent: Boolean = false,
    /** CSS `word-break`: 0 = auto/unset, 1 = keep-all (Words), 2 = break-all (Syllables). */
    val wordBreak: Int = 0,
    val quote: Boolean = false,
    val breakBefore: Boolean = false,
    val look: TextStyleLook = TextStyleLook.Plain,
    val runs: List<StyledSpan> = emptyList(),
    /** CSS line-height as a factor of the font size; 0: the reader's. */
    val lineHeight: Float = 0f,
    /** The book's space before (multiples of the text size, and of the page width). */
    val spaceBefore: Float = 0f,
    val spaceBeforePct: Float = 0f,
    /** A text paragraph: the reader's paragraph spacing follows it. */
    val readerGap: Boolean = true,
    /** Side margins of the enclosing blocks, multiples of the text size and page width. */
    val insetStart: Float = 0f,
    val insetEnd: Float = 0f,
    val insetStartPct: Float = 0f,
    val insetEndPct: Float = 0f,
    /** An author's note: shown, but its letters never count toward reading stats. */
    val uncounted: Boolean = false,
    val breakAfter: Boolean = false,
    val background: Int? = null,
    val borderColor: Int? = null,
    val borderTop: Float = 0f,
    val borderRight: Float = 0f,
    val borderBottom: Float = 0f,
    val borderLeft: Float = 0f,
    val borderRadius: Float = 0f,
    val padTop: Float = 0f,
    val padBottom: Float = 0f,
    val listItem: Boolean = false,
    val listDepth: Int = 0,
    val boxId: Int = 0,
    val keepGroup: Int = 0,
    val dropCapChars: Int = 0,
    val dropCapLines: Int = 0,
    val lang: String? = null,
    /** In a table's cell. */
    val inCell: Boolean = false,
)

/** An internal EPUB `<a href>` chapter or footnote link. */
internal data class ReaderLink(
    val start: Int,
    val end: Int,
    val spine: Int,
    val fragment: String?,
    val footnote: Boolean = false,
)

/** A horizontal rule (Rust `ReaderRule`); sizes in multiples of the text size. */
internal data class RuleLayout(
    val offset: Int,
    val width: Float = 0f,
    val widthPct: Float = 0f,
    val thickness: Float = 0f,
    val opacity: Float = 1f,
    val spaceBefore: Float = 0f,
    val spaceBeforePct: Float = 0f,
    val insetStart: Float = 0f,
    val insetEnd: Float = 0f,
    val insetStartPct: Float = 0f,
    val insetEndPct: Float = 0f,
)

/** Its text is the chapter's paragraphs from [utf16Start] to [utf16End]. */
internal data class TableCellLayout(
    val utf16Start: Int,
    val utf16End: Int,
    val colspan: Int,
    val background: Int? = null,
)

internal data class TableRowLayout(
    val cells: List<TableCellLayout>,
    val isHeaderRow: Boolean,
)

internal data class TableLayout(
    val offset: Int,
    val endOffset: Int,
    val rows: List<TableRowLayout>,
    val spaceBefore: Float = 0f,
    val spaceBeforePct: Float = 0f,
    val insetStart: Float = 0f,
    val insetEnd: Float = 0f,
    val insetStartPct: Float = 0f,
    val insetEndPct: Float = 0f,
    /** The widths the columns ask for (`tableColumnWidths`). */
    val columns: List<Float> = emptyList(),
) {
    /** The rows at the top that a page with the rest of the table repeats. */
    val headerRows: Int = rows.takeWhile { it.isHeaderRow }.size.let { if (it < rows.size) it else 0 }
}

internal data class ContentsPoint(val entryIndex: Int, val utf16Offset: Int)

/** UTF-16 boundaries taken from the same source string as the Rust chapter tree. */
internal class ImportedChapter(
    val starts: List<Int>,
    val raw: String,
    val illustration: Bitmap?,
    val illustrations: List<ChapterIllustration> = emptyList(),
    val rules: List<RuleLayout> = emptyList(),
    val paragraphStyles: Map<Int, ParagraphLayout> = emptyMap(),
    val spoilerRanges: List<IntRange> = emptyList(),
    val links: List<ReaderLink> = emptyList(),
    val tables: List<TableLayout> = emptyList(),
    /** The book's own text while [raw] shows the other script (same offsets); lookups read it. */
    val original: String = raw,
) {
    /** [length] characters at [offset] in the book's own script. */
    fun originalAt(offset: Int, length: Int, shown: String): String =
        if (original === raw || offset < 0 || offset + length > original.length) shown
        else original.substring(offset, offset + length)

    /**
     * Where the saved passage [text] is. Another version of the app may have left out other text
     * (notes, list markers) before it, which moves its offsets: then the nearest place with the text.
     */
    fun passageRange(start: Int, end: Int, text: String): IntRange {
        val part = text.trim().substringBefore('\n')
        if (part.isEmpty() || start >= 0 && (raw.startsWith(part, start) || original.startsWith(part, start))) return start until end
        var best = -1
        for (source in if (original === raw) listOf(raw) else listOf(raw, original)) {
            var at = source.indexOf(part)
            while (at >= 0) {
                if (best < 0 || kotlin.math.abs(at - start) < kotlin.math.abs(best - start)) best = at
                at = source.indexOf(part, at + 1)
            }
        }
        return if (best < 0) start until end else best until best + (end - start)
    }

    private val sourceLength = raw.length
    // At and beyond each low surrogate, the UTF-16 offset exceeds the Rust offset by one.
    private val lowSurrogates: IntArray = run {
        var count = 0
        for (i in 0 until raw.length) {
            if (raw[i].isLowSurrogate()) count++
        }
        if (count == 0) EMPTY_INT_ARRAY else IntArray(count).also { arr ->
            var k = 0
            for (i in 0 until raw.length) {
                if (raw[i].isLowSurrogate()) arr[k++] = i
            }
        }
    }

    fun sourceOffset(utf16: Int): UInt {
        val offset = utf16.coerceIn(0, sourceLength)
        if (lowSurrogates.isEmpty()) return offset.toUInt()
        val found = lowSurrogates.binarySearch(offset)
        val extra = if (found >= 0) found + 1 else -found - 1
        return (offset - extra).toUInt()
    }

    companion object {
        private val EMPTY_INT_ARRAY = IntArray(0)
    }
}

internal class NativeBookSession(val reader: ReaderBook, private val cachePrefix: String = "") {
    val contents = reader.info().contents
    private val searchLock = Mutex()
    private val chapterLock = Any()
    @Volatile
    private var lastResumed: Pair<SourcePosition, ReaderPosition>? = null
    @Volatile
    private var cachedCharCounts: List<Int>? = null

    fun chapterCharCounts(): List<Int> = cachedCharCounts ?: synchronized(chapterLock) {
        cachedCharCounts ?: reader.chapterCharCounts().map { it.toInt() }.also { cachedCharCounts = it }
    }

    suspend fun find(term: String, limit: Int) = searchLock.withLock { reader.find(term, limit.toUInt()) }

    fun contentsIndex(position: ReaderPosition): Int = contents.indexOfLast { entry ->
        val spine = entry.spine.toInt()
        if (spine != position.chapter) return@indexOfLast spine < position.chapter
        val fragment = entry.fragment ?: return@indexOfLast true
        val offset = runCatching { reader.fragmentOffset(entry.spine, fragment) }.getOrNull()
        offset != null && offset.toInt() <= position.offset
    }

    fun contentsPoints(chapter: Int): List<ContentsPoint> = buildList {
        val previous = contents.indexOfLast { it.spine.toInt() < chapter }
        if (previous >= 0) add(ContentsPoint(previous, 0))
        for (index in previous + 1 until contents.size) {
            val entry = contents[index]
            if (entry.spine.toInt() != chapter) break
            val fragment = entry.fragment
            val offset = if (fragment == null) 0u else reader.fragmentOffset(entry.spine, fragment)
            if (offset != null) add(ContentsPoint(index, offset.toInt()))
        }
    }

    data class RelocatedPlace(
        val position: SourcePosition,
        val passage: LanPassage?,
        val encodingMismatch: Boolean,
    )

    fun resume(position: SourcePosition?): ReaderPosition {
        if (position == null) return ReaderPosition(0)
        if (position.source == 0u) return ReaderPosition(position.spine.toInt(), 0)
        lastResumed?.takeIf { it.first == position }?.let { return it.second }
        val offset = reader.utf16Offset(position)?.toInt() ?: 0
        return ReaderPosition(position.spine.toInt(), offset).also { lastResumed = position to it }
    }

    /**
     * Resolve an [ImportedPlace] when opening [book]. If the place was accepted lazily
     * during sync (`pendingRelocate == true`), relocate it against its synced [LanPassage]
     * using this already-open [ReaderBook] and return the relocation result so the caller
     * can clear `pendingRelocate` and warn on encoding mismatch.
     */
    fun resumePlace(book: ImportedBook, place: ImportedPlace?): Pair<ReaderPosition, RelocatedPlace?> {
        if (place == null) return ReaderPosition(0) to null
        val evidence = place.passage
        if (!place.pendingRelocate || evidence == null) {
            return resume(place.position) to null
        }
        val info = reader.info()
        val encMatches = info.textEncoding == evidence.encoding
        val relocated = if (encMatches) {
            runCatching { reader.relocate(place.position, evidence.excerpt) }.getOrNull()
        } else {
            null
        }
        if (relocated != null) {
            val freshExcerpt = runCatching { reader.sourceExcerpt(relocated) }.getOrNull() ?: evidence.excerpt
            val freshPassage = LanPassage(
                encoding = info.textEncoding,
                chapter = book.chapterTitle(relocated.spine.toInt()).take(250),
                excerpt = freshExcerpt,
            )
            return resume(relocated) to RelocatedPlace(relocated, freshPassage, encodingMismatch = false)
        }
        val safePosition = if (encMatches) {
            place.position
        } else {
            SourcePosition(place.position.spine, 0u)
        }
        return resume(safePosition) to RelocatedPlace(safePosition, null, encodingMismatch = !encMatches)
    }

    /** Cheaply capture a [LanPassage] from the currently open chapter cache (no book re-open). */
    fun capturePassage(book: ImportedBook, position: SourcePosition): LanPassage? = runCatching {
        val excerpt = reader.sourceExcerpt(position) ?: return@runCatching null
        LanPassage(
            encoding = reader.info().textEncoding,
            chapter = book.chapterTitle(position.spine.toInt()).take(250),
            excerpt = excerpt,
        )
    }.getOrNull()

    fun cachedChapter(spine: Int): ReaderChapter? {
        if (cachePrefix.isEmpty()) return null
        val key = "$cachePrefix#$spine"
        return synchronized(chapterCache) { chapterCache[key] }
    }

    /** The script the 简/繁 button switches to (reads chapters: call off the main thread). */
    fun scriptTarget(): ScriptTarget? = runCatching { reader.scriptTarget() }.getOrNull()

    fun scriptShown(): Boolean = reader.scriptShown()

    @Volatile
    private var shownLabels: Map<String, String> = emptyMap()

    /** A contents label or chapter title in the script being shown. */
    fun shownLabel(label: String): String = shownLabels[label] ?: label

    /**
     * Shows the other script (converting the whole book first, or reading it from
     * [cacheDir]) or the original. Off the main thread. Held chapters are dropped.
     */
    fun showScript(shown: Boolean, official: Boolean, cacheDir: java.io.File, key: String): Boolean {
        synchronized(chapterLock) {
            if (shown && reader.convertScript(official, cacheDir.path, key) == null) return false
            val now = reader.setScriptShown(shown)
            shownLabels = reader.scriptLabels()
            if (cachePrefix.isNotEmpty()) evict("$cachePrefix#")
            return now == shown
        }
    }

    fun chapter(title: String, spine: Int): ReaderChapter {
        val key = if (cachePrefix.isNotEmpty()) "$cachePrefix#$spine" else ""
        if (key.isNotEmpty()) {
            synchronized(chapterCache) {
                chapterCache[key]?.let { return it }
            }
        }
        val built = synchronized(chapterLock) {
            // Someone else may have read it meanwhile.
            if (key.isNotEmpty()) synchronized(chapterCache) { chapterCache[key] }?.let { return it }
            buildChapter(title, spine)
        }
        StartSteps.mark("chapter")
        if (key.isNotEmpty()) {
            synchronized(chapterCache) {
                chapterCache[key] = built
                val cap = if (BuildConfig.EREADER_BUILD) 2 else 6
                while (chapterCache.size > cap) {
                    val oldest = chapterCache.keys.firstOrNull() ?: break
                    chapterCache.remove(oldest)
                }
            }
        }
        return built
    }

    private fun buildChapter(title: String, spine: Int): ReaderChapter {
        val chapter = reader.chapter(spine.toUInt())
        val starts = mutableListOf<Int>()
        val paragraphs = mutableListOf<String>()
        var start = 0
        while (start < chapter.text.length) {
            val stop = chapter.text.indexOf('\u0000', start).takeIf { it >= 0 } ?: chapter.text.length
            if (start < stop) {
                starts.add(start)
                paragraphs.add(chapter.text.substring(start, stop))
            }
            start = stop + 1
        }
        val readings = mutableMapOf<Int, MutableList<ReaderRuby>>()
        for (ruby in chapter.ruby) {
            val baseStart = ruby.start.toInt()
            val baseEnd = ruby.end.toInt()
            val found = starts.binarySearch(baseStart)
            val paragraph = if (found >= 0) found else -found - 2
            if (paragraph < 0 || baseEnd <= baseStart || baseEnd > starts[paragraph] + paragraphs[paragraph].length) continue
            readings.getOrPut(paragraph, ::mutableListOf).add(
                ReaderRuby(chapter.text.substring(baseStart, baseEnd), ruby.reading, baseStart - starts[paragraph]),
            )
        }
        val image = if (paragraphs.isEmpty()) {
            val fullSide = if (BuildConfig.EREADER_BUILD) 1024 else 1536
            chapter.images.firstNotNullOfOrNull { image ->
                reader.image(image.path)?.let { decodeBookBitmap(it, fullSide) }
            }
        } else null
        val mixedImages = if (paragraphs.isNotEmpty() && chapter.images.isNotEmpty()) {
            val decodedByPath = HashMap<String, Bitmap?>()
            val out = mutableListOf<ChapterIllustration>()
            val whole = if (BuildConfig.EREADER_BUILD) 8 * 1024 * 1024 else 16 * 1024 * 1024
            // Small pictures in the text, and the others.
            val budgets = intArrayOf(whole / 2, whole)
            var large = 0
            for (img in chapter.images) {
                val inLine = img.lineWidth > 0f
                if (!inLine && large >= 16) continue
                val kind = if (inLine) 0 else 1
                val bmp = decodedByPath.getOrPut("$kind${img.path}") {
                    if (budgets[kind] <= 0) return@getOrPut null
                    reader.image(img.path)?.let { raw ->
                        decodeBookBitmap(raw, if (inLine) 512 else 1024)?.let { decoded ->
                            val bytes = decoded.allocationByteCount
                            if (bytes <= budgets[kind]) {
                                budgets[kind] -= bytes
                                decoded
                            } else {
                                decoded.recycle()
                                null
                            }
                        }
                    }
                }
                if (bmp != null) {
                    if (!inLine) large++
                    out.add(
                        ChapterIllustration(
                            offset = img.offset.toInt(),
                            bitmap = bmp,
                            inline = img.inline,
                            fitPage = img.fitPage,
                            width = img.width,
                            widthPct = img.widthPct,
                            height = img.height,
                            heightPct = img.heightPct,
                            maxWidthPct = img.maxWidthPct,
                            floatSide = img.floatSide.toInt(),
                            align = img.align,
                            spaceBefore = img.spaceBefore,
                            spaceBeforePct = img.spaceBeforePct,
                            keepGroup = img.keepGroup.toInt(),
                            filterInvert = img.filterInvert,
                            link = img.link?.let { ReaderLink(0, 0, it.spine.toInt(), it.fragment, it.footnote) },
                            cell = img.cell?.toInt() ?: -1,
                            naturalWidth = img.naturalWidth,
                            lineWidth = img.lineWidth,
                            lineHeight = img.lineHeight,
                            insetStart = img.insetStart,
                            insetEnd = img.insetEnd,
                            insetStartPct = img.insetStartPct,
                            insetEndPct = img.insetEndPct,
                            path = img.path,
                        ),
                    )
                }
            }
            out
        } else emptyList()
        val paragraphStyles = buildMap {
            for (style in chapter.paragraphs) {
                val idx = starts.binarySearch(style.start.toInt())
                if (idx >= 0) {
                    val paragraphStart = starts[idx]
                    put(
                        idx,
                        ParagraphLayout(
                            heading = style.heading,
                            align = style.align,
                            justify = style.justify,
                            indent = style.indent,
                            indentEm = style.indentEm,
                            indentPct = style.indentPct,
                            ownIndent = style.ownIndent,
                            wordBreak = style.wordBreak.toInt(),
                            quote = style.quote,
                            breakBefore = style.breakBefore,
                            look = style.look.toLayout(),
                            runs = style.runs.map {
                                StyledSpan(it.start.toInt() - paragraphStart, it.end.toInt() - paragraphStart, it.look.toLayout())
                            },
                            lineHeight = style.lineHeight,
                            spaceBefore = style.spaceBefore,
                            spaceBeforePct = style.spaceBeforePct,
                            readerGap = style.readerGap,
                            insetStart = style.insetStart,
                            insetEnd = style.insetEnd,
                            insetStartPct = style.insetStartPct,
                            insetEndPct = style.insetEndPct,
                            uncounted = style.uncounted,
                            breakAfter = style.breakAfter,
                            background = style.background?.toInt(),
                            borderColor = style.borderColor?.toInt(),
                            borderTop = style.borderTop,
                            borderRight = style.borderRight,
                            borderBottom = style.borderBottom,
                            borderLeft = style.borderLeft,
                            borderRadius = style.borderRadius,
                            padTop = style.padTop,
                            padBottom = style.padBottom,
                            listItem = style.listItem,
                            listDepth = style.listDepth.toInt(),
                            boxId = style.boxId.toInt(),
                            keepGroup = style.keepGroup.toInt(),
                            dropCapChars = style.dropCapChars.toInt(),
                            dropCapLines = style.dropCapLines.toInt(),
                            lang = style.lang,
                        ),
                    )
                }
            }
            for (cell in chapter.tables.asSequence().flatMap { it.rows }.flatMap { it.cells }) {
                val from = cell.utf16Start.toInt()
                val to = cell.utf16End.toInt()
                val look = cell.look.toLayout().let { if (cell.isHeader) it.copy(bold = true) else it }
                var idx = starts.binarySearch(from).let { if (it >= 0) it else -it - 1 }
                while (idx < starts.size && starts[idx] < to) {
                    // Runs count from the start of the cell.
                    val at = starts[idx] - from
                    val length = paragraphs[idx].length
                    put(
                        idx,
                        ParagraphLayout(
                            align = cell.align,
                            justify = false,
                            ownIndent = true,
                            look = look,
                            runs = cell.runs.mapNotNull {
                                val start = (it.start.toInt() - at).coerceAtLeast(0)
                                val end = (it.end.toInt() - at).coerceAtMost(length)
                                if (end > start) StyledSpan(start, end, it.look.toLayout()) else null
                            },
                            inCell = true,
                        ),
                    )
                    idx++
                }
            }
        }
        val rules = chapter.rules.map {
            RuleLayout(
                offset = it.offset.toInt(),
                width = it.width,
                widthPct = it.widthPct,
                thickness = it.thickness,
                opacity = it.opacity,
                spaceBefore = it.spaceBefore,
                spaceBeforePct = it.spaceBeforePct,
                insetStart = it.insetStart,
                insetEnd = it.insetEnd,
                insetStartPct = it.insetStartPct,
                insetEndPct = it.insetEndPct,
            )
        }
        val tables = chapter.tables.map { tbl ->
            TableLayout(
                offset = tbl.offset.toInt(),
                endOffset = tbl.endOffset.toInt(),
                rows = tbl.rows.map { row ->
                    TableRowLayout(
                        cells = row.cells.map { c ->
                            TableCellLayout(
                                utf16Start = c.utf16Start.toInt(),
                                utf16End = c.utf16End.toInt(),
                                colspan = c.colspan.toInt().coerceAtLeast(1),
                                background = c.background?.toInt(),
                            )
                        },
                        isHeaderRow = row.cells.isNotEmpty() && row.cells.all { it.isHeader },
                    )
                },
                spaceBefore = tbl.spaceBefore,
                spaceBeforePct = tbl.spaceBeforePct,
                insetStart = tbl.insetStart,
                insetEnd = tbl.insetEnd,
                insetStartPct = tbl.insetStartPct,
                insetEndPct = tbl.insetEndPct,
                columns = tbl.columns,
            )
        }
        val spoilers = chapter.spoilerRanges.map { it.start.toInt() until it.end.toInt() }
        val links = chapter.links.map {
            ReaderLink(it.start.toInt(), it.end.toInt(), it.spine.toInt(), it.fragment, it.footnote)
        }
        return ReaderChapter(
            shownLabel(title), paragraphs, readings,
            source = ImportedChapter(
                starts, chapter.text, image, mixedImages, rules, paragraphStyles, spoilers, links, tables,
                original = chapter.original ?: chapter.text,
            ),
        )
    }

    companion object {
        private val chapterCache = LinkedHashMap<String, ReaderChapter>(8, 0.75f, true)

        fun evict(prefix: String) {
            synchronized(chapterCache) {
                chapterCache.keys.removeAll { it.startsWith(prefix) }
            }
        }
    }
}

/** Decode raster artwork directly to an in-memory Bitmap bounded to maxSide. */
internal fun decodeBookBitmap(bytes: ByteArray, maxSide: Int): Bitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    val longest = max(options.outWidth, options.outHeight)
    if (options.outWidth <= 0 || options.outHeight <= 0) return null
    var sample = 1
    while (longest / sample > maxSide) sample *= 2
    options.inSampleSize = sample
    options.inJustDecodeBounds = false
    options.inPreferredConfig = if (BuildConfig.EREADER_BUILD) Bitmap.Config.RGB_565 else Bitmap.Config.ARGB_8888
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
}

/** Decode raster artwork at a bounded size and write compressed WebP bytes (e.g. for book covers). */
@Suppress("DEPRECATION")
internal fun writeBookImage(bytes: ByteArray, maxSide: Int, output: OutputStream): Boolean {
    val image = decodeBookBitmap(bytes, maxSide) ?: return false
    try {
        val format = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
        return image.compress(format, 88, output)
    } finally {
        image.recycle()
    }
}
