package io.github.caocaochan.hanstat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.text.NumberFormat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val SearchBatch = 60

internal data class ReaderSearchHit(
    val position: ReaderPosition,
    val length: Int,
    val excerpt: String,
    val excerptMatchStart: Int = -1,
    val excerptMatchEnd: Int = -1,
)
private data class SearchResults(
    val bookId: String,
    val term: String,
    val requested: Int,
    val hits: List<ReaderSearchHit>,
    val error: String? = null,
)

@Composable
internal fun ReaderContents(
    book: LibraryBook,
    native: NativeBookSession?,
    position: ReaderPosition,
    error: String?,
    onOpen: (Int, String?) -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val nf = remember { NumberFormat.getIntegerInstance() }
    val contents = native?.contents.orEmpty()
    val currentChapter = position.chapter
    val previousEntry = remember(contents, currentChapter) {
        contents.indexOfLast { it.spine.toInt() < currentChapter }
    }
    val currentEntry by produceState(previousEntry, native, position) {
        value = if (native == null) {
            previousEntry
        } else {
            withContext(Dispatchers.IO) { native.contentsIndex(position) }
        }
    }
    val charCounts by produceState<List<Int>>(emptyList(), book.id, native) {
        value = withContext(Dispatchers.IO) {
            if (native != null) {
                runCatching { native.chapterCharCounts() }.getOrDefault(emptyList())
            } else {
                book.chapters.map { ch ->
                    runCatching {
                        io.github.caocaochan.hanstat.readerbridge
                            .statsCountCharsBatch(ch.paragraphs, book.language.dictCode)
                            .sumOf { it.toInt() }
                    }.getOrElse { ch.paragraphs.sumOf { it.length } }
                }
            }
        }
    }
    val audioBadges by produceState<Map<Int, String>>(emptyMap(), book.id, native) {
        value = if (native == null) emptyMap() else withContext(Dispatchers.IO) {
            runCatching {
                BookAudioStore(context).chapterAudioBadges(native.reader, book.id, book.chapters.size.coerceAtLeast(charCounts.size))
            }.getOrDefault(emptyMap())
        }
    }
    val tocTitleFont = if (book.language == BookLanguage.Simplified || book.language == BookLanguage.Traditional) {
        LocalChineseUiFont.current
    } else {
        null
    }
    val eink = LocalEInkSettings.current
    val tocPageSize = if (BuildConfig.EREADER_BUILD) 16 else 12
    val totalTocItems = if (contents.isEmpty()) book.chapters.size else contents.size
    val totalTocPages = if (eink.paginatedLists && totalTocItems > tocPageSize) {
        (totalTocItems + tocPageSize - 1) / tocPageSize
    } else {
        1
    }
    val initialTocPage = ((if (contents.isEmpty()) currentChapter else currentEntry).coerceAtLeast(0)) / tocPageSize
    var tocPage by rememberSaveable(book.id, totalTocPages) {
        mutableIntStateOf(initialTocPage.coerceIn(0, (totalTocPages - 1).coerceAtLeast(0)))
    }
    val safeTocPage = tocPage.coerceIn(0, (totalTocPages - 1).coerceAtLeast(0))
    val tocStart = if (totalTocPages > 1) safeTocPage * tocPageSize else 0
    val tocEnd = if (totalTocPages > 1) (tocStart + tocPageSize).coerceAtMost(totalTocItems) else totalTocItems

    // Account for the heading row and show two rows of context.
    val targetRow = if (totalTocPages > 1) 0 else ((if (contents.isEmpty()) currentChapter else currentEntry) - 1).coerceAtLeast(0)
    val listState = rememberLazyListState(initialFirstVisibleItemIndex = targetRow)
    LaunchedEffect(targetRow, safeTocPage) { listState.scrollToItem(targetRow) }

    val copyScope = rememberCoroutineScope()
    fun copyToc() {
        copyScope.launch {
            val resolvedCounts = if (charCounts.isNotEmpty() || native == null) {
                charCounts
            } else {
                withContext(Dispatchers.IO) {
                    runCatching { native.chapterCharCounts() }.getOrDefault(emptyList())
                }
            }
            val text = buildString {
                appendLine(book.title)
                if (contents.isEmpty()) {
                    book.chapters.forEachIndexed { idx, ch ->
                        val chars = resolvedCounts.getOrNull(idx)?.takeIf { it > 0 }
                            ?.let { " (${nf.format(it)} ${tocUnitLabel(book.language, it)})" }.orEmpty()
                        appendLine("${ch.title}$chars")
                    }
                } else {
                    contents.forEach { entry ->
                        val indent = "  ".repeat(entry.depth.toInt().coerceIn(0, 4))
                        val chars = resolvedCounts.getOrNull(entry.spine.toInt())?.takeIf { it > 0 }
                            ?.let { " (${nf.format(it)} ${tocUnitLabel(book.language, it)})" }.orEmpty()
                        appendLine("$indent${native?.shownLabel(entry.label) ?: entry.label}$chars")
                    }
                }
            }.trimEnd()
            val cb = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            cb?.setPrimaryClip(ClipData.newPlainText("Table of contents", text))
            Toast.makeText(context, "Table of contents copied", Toast.LENGTH_SHORT).show()
        }
    }

    val tocJumpScroll = BuildConfig.EREADER_BUILD && eink.paginatedLists
    LazyColumn(
        modifier = Modifier.fillMaxWidth().einkPageJumpScroll(listState, enabled = tocJumpScroll),
        state = listState,
        userScrollEnabled = !tocJumpScroll,
        flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
        contentPadding = if (BuildConfig.EREADER_BUILD) {
            PaddingValues(start = 14.dp, end = 14.dp, bottom = 12.dp)
        } else {
            PaddingValues(start = 22.dp, end = 22.dp, bottom = 22.dp)
        },
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 2.dp else 9.dp),
    ) {
        item { SectionHeading("Contents", "Copy", ::copyToc) }
        if (error != null) item { Text(error, color = p.red) }
        if (totalTocPages > 1) {
            item(key = "toc-pager-top") {
                EInkPagerBar(
                    pageIndex = safeTocPage,
                    pageCount = totalTocPages,
                    totalItems = totalTocItems,
                    itemLabel = "chapters",
                    onPage = { tocPage = it },
                )
            }
        }
        if (contents.isEmpty()) {
            items(tocEnd - tocStart) { offset ->
                val index = tocStart + offset
                val isCurrent = index == currentChapter
                val count = charCounts.getOrNull(index)?.takeIf { it > 0 }
                val audioBadge = audioBadges[index]
                if (BuildConfig.EREADER_BUILD) {
                    CompactTocRow(
                        title = book.chapters[index].title,
                        countLabel = count?.let { nf.format(it) },
                        hasAudio = audioBadge != null,
                        isCurrent = isCurrent,
                        indentDp = 0,
                        titleFontFamily = tocTitleFont,
                        onClick = { onOpen(index, null) },
                    )
                } else {
                    val detail = listOfNotNull(
                        if (isCurrent) "Current chapter" else null,
                        audioBadge,
                        count?.let { "${nf.format(it)} ${tocUnitLabel(book.language, it)}" },
                    ).joinToString(" · ").ifEmpty { null }
                    Box(
                        if (isCurrent) Modifier.fillMaxWidth().background(p.accent.copy(alpha = 0.12f), RoundedCornerShape(12.dp))
                        else Modifier.fillMaxWidth(),
                    ) {
                        ActionRow(
                            book.chapters[index].title,
                            detail,
                            glyph = if (audioBadge != null) Glyph.Audiobook else null,
                            titleFontFamily = tocTitleFont,
                        ) { onOpen(index, null) }
                    }
                }
            }
        } else {
            val slice = contents.subList(tocStart, tocEnd)
            itemsIndexed(slice) { offset, entry ->
                val entryIndex = tocStart + offset
                val index = entry.spine.toInt()
                val isCurrent = entryIndex == currentEntry
                val count = charCounts.getOrNull(index)?.takeIf { it > 0 }
                val audioBadge = audioBadges[index]
                if (BuildConfig.EREADER_BUILD) {
                    CompactTocRow(
                        title = native?.shownLabel(entry.label) ?: entry.label,
                        countLabel = count?.let { nf.format(it) },
                        hasAudio = audioBadge != null,
                        isCurrent = isCurrent,
                        indentDp = 12 * entry.depth.toInt().coerceIn(0, 4),
                        titleFontFamily = tocTitleFont,
                        onClick = { onOpen(index, entry.fragment) },
                    )
                } else {
                    val detail = listOfNotNull(
                        if (isCurrent) "Current chapter" else null,
                        audioBadge,
                        count?.let { "${nf.format(it)} ${tocUnitLabel(book.language, it)}" },
                    ).joinToString(" · ").ifEmpty { null }
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .padding(start = (14 * entry.depth.toInt().coerceIn(0, 4)).dp)
                            .let {
                                if (isCurrent) it.background(p.accent.copy(alpha = 0.12f), RoundedCornerShape(12.dp)) else it
                            },
                    ) {
                        ActionRow(
                            native?.shownLabel(entry.label) ?: entry.label,
                            detail,
                            glyph = if (audioBadge != null) Glyph.Audiobook else null,
                            titleFontFamily = tocTitleFont,
                        ) {
                            onOpen(index, entry.fragment)
                        }
                    }
                }
            }
        }
        if (totalTocPages > 1) {
            item(key = "toc-pager-bottom") {
                EInkPagerBar(
                    pageIndex = safeTocPage,
                    pageCount = totalTocPages,
                    totalItems = totalTocItems,
                    itemLabel = "chapters",
                    onPage = { tocPage = it },
                )
            }
        }
    }
}

private fun tocUnitLabel(language: BookLanguage, count: Int): String = when {
    language == BookLanguage.Korean -> "syl"
    language.isLatin -> if (count == 1) "word" else "words"
    else -> if (count == 1) "char" else "chars"
}

/** Single-line high-density TOC row for E-Ink screens (fits 14–16 chapters per screen with zero gray fills). */
@Composable
private fun CompactTocRow(
    title: String,
    countLabel: String?,
    hasAudio: Boolean = false,
    isCurrent: Boolean,
    indentDp: Int,
    titleFontFamily: androidx.compose.ui.text.font.FontFamily? = null,
    onClick: () -> Unit,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(6.dp)
    Row(
        Modifier
            .fillMaxWidth()
            .padding(start = indentDp.dp)
            .clip(shape)
            .let { m -> if (isCurrent) m.border(1.5.dp, p.border, shape) else m }
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (isCurrent) {
            Symbol(Glyph.Next, p.accentText, 13)
        }
        Text(
            title,
            Modifier.weight(1f),
            style = MaterialTheme.typography.titleSmall.copy(
                fontWeight = if (isCurrent) FontWeight.Bold else FontWeight.Normal,
                fontFamily = titleFontFamily ?: MaterialTheme.typography.titleSmall.fontFamily,
            ),
            color = p.text,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (hasAudio) {
            Symbol(Glyph.Audiobook, p.muted, 13)
        }
        if (countLabel != null) {
            Text(countLabel, style = MaterialTheme.typography.labelSmall, color = p.muted, maxLines = 1)
        }
        Symbol(Glyph.Next, p.muted, 14)
    }
}

@Composable
internal fun ReaderFind(
    book: LibraryBook,
    native: NativeBookSession?,
    query: String,
    keepOpen: Boolean,
    onKeepOpen: (Boolean) -> Unit,
    onQuery: (String) -> Unit,
    onResult: (List<ReaderSearchHit>, Int, Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val performance = remember { ReaderPerformance() }
    DisposableEffect(performance) { onDispose { performance.cancel() } }
    val term = query.trim()
    var requested by rememberSaveable(book.id, term) { mutableIntStateOf(SearchBatch) }
    val results by produceState<SearchResults?>(null, book.id, native, term, requested) {
        if (term.isEmpty()) {
            value = null
        } else {
            value = withContext(Dispatchers.Default) {
                try {
                    val hits = if (native == null) book.find(term, requested + 1) else {
                        delay(160)
                        native.find(term, requested + 1).map { found ->
                            val start = found.utf16Start.toInt()
                            ReaderSearchHit(
                                position = ReaderPosition(found.spine.toInt(), start),
                                length = found.utf16End.toInt() - start,
                                excerpt = found.excerpt,
                                excerptMatchStart = found.excerptMatchStart.toInt(),
                                excerptMatchEnd = found.excerptMatchEnd.toInt(),
                            )
                        }
                    }
                    SearchResults(book.id, term, requested, hits)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    SearchResults(book.id, term, requested, emptyList(), bookError(failure))
                }
            }
        }
    }
    val current = results?.takeIf { it.bookId == book.id && it.term == term }
    val trace = performance.pendingId.takeIf { current != null }
    val statusModifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    val findListState = rememberLazyListState()
    val findJumpScroll = BuildConfig.EREADER_BUILD && LocalEInkSettings.current.paginatedLists
    LazyColumn(
        Modifier.fillMaxWidth()
            .einkPageJumpScroll(findListState, enabled = findJumpScroll)
            .drawWithContent {
                drawContent()
                trace?.let(performance::finish)
            },
        state = findListState,
        userScrollEnabled = !findJumpScroll,
        flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
        contentPadding = if (BuildConfig.EREADER_BUILD) {
            PaddingValues(start = 14.dp, end = 14.dp, bottom = 12.dp)
        } else {
            PaddingValues(start = 22.dp, end = 22.dp, bottom = 22.dp)
        },
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 4.dp else 9.dp),
    ) {
        item { SectionHeading("Find in book") }
        item {
            OutlinedTextField(
                query,
                {
                    if (it.isBlank()) performance.cancel()
                    else if (it.trim() != term) performance.begin("Yedu.reader.search")
                    onQuery(it)
                },
                Modifier.fillMaxWidth(),
                singleLine = true,
                label = { Text("Search text") },
                leadingIcon = { Symbol(Glyph.Find, p.muted, 18) },
                trailingIcon = if (query.isNotEmpty()) {
                    { GlyphButton(Glyph.Close, "Clear search") { performance.cancel(); onQuery("") } }
                } else null,
            )
        }
        item {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Keep open when jumping to a match", style = MaterialTheme.typography.bodySmall, color = p.muted)
                YeduSwitch(checked = keepOpen, onCheckedChange = onKeepOpen)
            }
        }
        if (term.isNotEmpty()) {
            if (current == null) item { Text("Searching…", statusModifier, color = p.muted) }
            else if (current.error != null) item { Text(current.error, statusModifier, color = p.red) }
            else if (current.hits.isEmpty()) item { Text("No matches", statusModifier, color = p.muted) }
            else {
                val visibleHits = current.hits.take(current.requested)
                val hasMore = current.hits.size > current.requested
                val chapterCount = visibleHits.mapTo(hashSetOf()) { it.position.chapter }.size
                val plus = if (hasMore) "+" else ""
                item {
                    Text(
                        "${visibleHits.size}$plus match${if (visibleHits.size == 1 && !hasMore) "" else "es"} in $chapterCount$plus chapter${if (chapterCount == 1 && !hasMore) "" else "s"}",
                        statusModifier,
                        style = MaterialTheme.typography.labelLarge,
                        color = p.muted,
                    )
                }
                itemsIndexed(
                    visibleHits,
                    key = { idx, hit -> "${hit.position.chapter}/${hit.position.offset}/$idx" },
                ) { idx, hit ->
                    val highlighted = remember(hit.excerpt, hit.excerptMatchStart, hit.excerptMatchEnd, term, p.accentText, p.accent) {
                        highlightExcerpt(hit, term, p)
                    }
                    val shape = RoundedCornerShape(if (BuildConfig.EREADER_BUILD) 8.dp else 12.dp)
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(shape)
                            .let { m ->
                                if (BuildConfig.EREADER_BUILD) m.border(1.dp, p.border, shape)
                                else m.background(p.mantle)
                            }
                            .clickable { onResult(visibleHits, idx, keepOpen) }
                            .padding(
                                horizontal = if (BuildConfig.EREADER_BUILD) 10.dp else 14.dp,
                                vertical = if (BuildConfig.EREADER_BUILD) 6.dp else 10.dp,
                            ),
                        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 1.dp else 3.dp),
                    ) {
                        Text(
                            book.chapters.getOrNull(hit.position.chapter)?.title ?: "Chapter ${hit.position.chapter + 1}",
                            style = MaterialTheme.typography.labelMedium,
                            color = p.muted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            highlighted,
                            style = MaterialTheme.typography.bodyMedium,
                            color = p.text,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (hasMore) item {
                    if (current.requested < requested) Text("Finding more matches…", statusModifier, color = p.muted)
                    else TextButton(onClick = { requested += SearchBatch }) { Text("Show more matches") }
                }
            }
        }
    }
}

private fun highlightExcerpt(hit: ReaderSearchHit, term: String, p: YeduPalette): AnnotatedString {
    val excerpt = hit.excerpt
    val style = if (BuildConfig.EREADER_BUILD) {
        SpanStyle(
            color = p.text,
            fontWeight = FontWeight.Bold,
            textDecoration = TextDecoration.Underline,
        )
    } else {
        SpanStyle(
            color = p.accentText,
            fontWeight = FontWeight.SemiBold,
            background = p.accent.copy(alpha = 0.16f),
        )
    }
    if (hit.excerptMatchStart in 0 until hit.excerptMatchEnd && hit.excerptMatchEnd <= excerpt.length) {
        return buildAnnotatedString {
            append(excerpt)
            addStyle(style, hit.excerptMatchStart, hit.excerptMatchEnd)
        }
    }
    if (term.isEmpty()) return AnnotatedString(excerpt)
    return buildAnnotatedString {
        append(excerpt)
        var start = excerpt.indexOf(term, ignoreCase = true)
        while (start >= 0) {
            val end = (start + term.length).coerceAtMost(excerpt.length)
            addStyle(style, start, end)
            start = excerpt.indexOf(term, startIndex = end, ignoreCase = true)
        }
    }
}

private suspend fun LibraryBook.find(term: String, limit: Int): List<ReaderSearchHit> {
    val job = currentCoroutineContext()
    return buildList {
        for ((chapter, entry) in chapters.withIndex()) {
            job.ensureActive()
            entry.forEachParagraph { _, start, paragraph ->
                if (size < limit) {
                    job.ensureActive()
                    var found = paragraph.indexOf(term, ignoreCase = true)
                    while (found >= 0 && size < limit) {
                        val excerptStart = (found - 18).coerceAtLeast(0)
                        val excerptEnd = (found + term.length + 36).coerceAtMost(paragraph.length)
                        add(ReaderSearchHit(ReaderPosition(chapter, start + found), term.length, paragraph.substring(excerptStart, excerptEnd)))
                        found = paragraph.indexOf(term, startIndex = found + term.length, ignoreCase = true)
                    }
                }
            }
            if (size == limit) break
        }
    }
}
