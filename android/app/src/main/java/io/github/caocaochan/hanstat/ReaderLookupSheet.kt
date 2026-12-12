package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.pinyinToneSpans
import io.github.caocaochan.hanstat.readerbridge.wordLevelBadges
import kotlin.math.abs

internal const val MAX_NESTED_LOOKUP_DEPTH = 3

internal data class NestedLookupFrame(
    val query: String,
    val groups: List<DictionaryLookupGroup>?,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReaderLookupSheet(
    visible: Boolean,
    groups: List<DictionaryLookupGroup>?,
    selectedText: String,
    language: BookLanguage,
    sample: Boolean,
    knownWords: Set<String>,
    hasDictionaries: Boolean,
    vocabVersion: Int,
    knowledgeStatus: (String, Boolean) -> WordKnowledgeStatus,
    onMarkKnown: (String, Boolean, Boolean) -> Unit,
    isName: (String, Boolean) -> Boolean,
    onToggleName: (String, Boolean) -> Unit,
    wordInfo: (String, Boolean) -> String?,
    wordInfoVersion: Int,
    onSampleMarkKnown: (PreviewWord, Boolean) -> Unit,
    onAnki: (String, String) -> Unit,
    onAnkiGroup: ((DictionaryLookupGroup, String, String) -> Unit)? = null,
    onQuickAddAnki: (suspend (DictionaryLookupGroup, String, String) -> AnkiAddResult)? = null,
    onQuickAddPlainAnki: (suspend (String) -> AnkiAddResult)? = null,
    quickAddAnki: Boolean = false,
    checkAnkiDuplicate: (suspend (String, Boolean) -> Boolean)? = null,
    ankiReady: Boolean = false,
    onTools: (() -> Unit)?,
    performance: ReaderPerformance,
    performanceId: Int?,
    onDismiss: () -> Unit,
    /** The tapped word's top and bottom in the window (px): the popup goes to the top rather than over it. */
    wordSpan: ClosedFloatingPointRange<Float>? = null,
    popupSettings: PopupSettings = PopupSettings(),
    dictionaries: List<InstalledDictionary> = emptyList(),
    appPalette: YeduPalette = LocalYedu.current,
    /** Cross-reference lookup callback for clickable `?query=` glossary links (up to 3 nested levels). */
    onLookupCrossRef: (suspend (String) -> List<DictionaryLookupGroup>)? = null,
) {
    val readerPalette = LocalYedu.current
    val palette = remember(popupSettings.popupThemeId, readerPalette, appPalette) {
        popupSettings.resolvePalette(readerPalette, appPalette)
    }
    var nestedStack by remember { mutableStateOf<List<NestedLookupFrame>>(emptyList()) }
    val lastRootSelection = remember { arrayOf<Any?>(null) }
    if (lastRootSelection[0] != selectedText) {
        lastRootSelection[0] = selectedText
        if (nestedStack.isNotEmpty()) nestedStack = emptyList()
    }
    if (!visible && nestedStack.isNotEmpty()) nestedStack = emptyList()
    val activeSelectedText = nestedStack.lastOrNull()?.query ?: selectedText
    val activeGroups = if (nestedStack.isNotEmpty()) nestedStack.last().groups else groups
    val orderedGroups = remember(activeGroups, popupSettings.freqSortDictId, dictionaries) {
        activeGroups?.let { popupSettings.applyFreqSort(it, dictionaries) }
    }
    val korean = language == BookLanguage.Korean
    val maxHeight = (LocalConfiguration.current.screenHeightDp.dp * 0.50f).coerceIn(260.dp, 460.dp)
    val baseDensity = LocalDensity.current
    val popupDensity = remember(baseDensity, popupSettings.popupFontSizeSp) {
        if (popupSettings.popupFontSizeSp == null) baseDensity
        else Density(baseDensity.density, baseDensity.fontScale * popupSettings.fontScale)
    }
    val dismissDrag = with(baseDensity) { 56.dp.toPx() }
    var dragY by remember { mutableFloatStateOf(0f) }
    BackHandler(enabled = visible) {
        if (nestedStack.isNotEmpty()) nestedStack = nestedStack.dropLast(1)
        else onDismiss()
    }
    val listState = remember { LazyListState() }
    val openFolds = remember { androidx.compose.runtime.mutableStateMapOf<String, Boolean>() }
    var foldVersion by remember { androidx.compose.runtime.mutableIntStateOf(0) }
    val openDictBars = remember { androidx.compose.runtime.mutableStateMapOf<String, Boolean>() }
    val deferredLoaded = remember { androidx.compose.runtime.mutableStateMapOf<String, List<io.github.caocaochan.hanstat.readerbridge.GlossLine>>() }
    val ankiDuplicates = remember { androidx.compose.runtime.mutableStateMapOf<String, Boolean>() }
    val ankiAddingTerms = remember { androidx.compose.runtime.mutableStateMapOf<String, Boolean>() }
    val lastGroupsRef = remember { arrayOf<Any?>(null) }
    if (lastGroupsRef[0] !== orderedGroups) {
        lastGroupsRef[0] = orderedGroups
        if (dragY != 0f) dragY = 0f
        if (openFolds.isNotEmpty()) {
            openFolds.clear()
            foldVersion++
        }
        if (openDictBars.isNotEmpty()) openDictBars.clear()
        if (deferredLoaded.isNotEmpty()) deferredLoaded.clear()
        if (ankiDuplicates.isNotEmpty()) ankiDuplicates.clear()
        if (ankiAddingTerms.isNotEmpty()) ankiAddingTerms.clear()
        if (listState.firstVisibleItemIndex != 0 || listState.firstVisibleItemScrollOffset != 0) {
            listState.requestScrollToItem(0)
        }
    }
    LaunchedEffect(visible, activeSelectedText) {
        if (visible && (listState.firstVisibleItemIndex != 0 || listState.firstVisibleItemScrollOffset != 0)) {
            listState.scrollToItem(0)
        }
    }
    val sheetScope = rememberCoroutineScope()
    val sheetContext = androidx.compose.ui.platform.LocalContext.current
    fun runQuickAdd(term: String, action: suspend () -> AnkiAddResult) {
        if (ankiAddingTerms[term] == true) return
        ankiAddingTerms[term] = true
        sheetScope.launch {
            try {
                when (val res = action()) {
                    AnkiAddResult.Added -> {
                        ankiDuplicates[term] = true
                        android.widget.Toast.makeText(sheetContext, "Added \"$term\" to AnkiDroid", android.widget.Toast.LENGTH_SHORT).show()
                    }
                    AnkiAddResult.Duplicate -> {
                        ankiDuplicates[term] = true
                        android.widget.Toast.makeText(sheetContext, "\"$term\" is already in AnkiDroid", android.widget.Toast.LENGTH_SHORT).show()
                    }
                    is AnkiAddResult.Failed -> {
                        android.widget.Toast.makeText(sheetContext, res.message, android.widget.Toast.LENGTH_LONG).show()
                    }
                }
            } finally {
                ankiAddingTerms.remove(term)
            }
        }
    }
    val handleCrossRef: ((String) -> Unit)? = if (onLookupCrossRef != null && nestedStack.size < MAX_NESTED_LOOKUP_DEPTH) {
        { query ->
            val trimmed = query.trim()
            if (trimmed.isNotEmpty() && nestedStack.size < MAX_NESTED_LOOKUP_DEPTH) {
                val targetDepth = nestedStack.size + 1
                nestedStack = nestedStack + NestedLookupFrame(trimmed, null)
                sheetScope.launch {
                    val found = runCatching { onLookupCrossRef(trimmed) }.getOrDefault(emptyList())
                    if (nestedStack.size == targetDepth && nestedStack.lastOrNull()?.query == trimmed) {
                        nestedStack = nestedStack.dropLast(1) + NestedLookupFrame(trimmed, found)
                    }
                }
            }
        }
    } else null
    if (visible && ankiReady && checkAnkiDuplicate != null && !orderedGroups.isNullOrEmpty()) {
        LaunchedEffect(orderedGroups, korean, ankiReady, vocabVersion) {
            val terms = orderedGroups.map { it.term }.distinct().take(6)
            val updates = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                buildMap {
                    for (term in terms) {
                        if (term.isNotBlank() && ankiDuplicates[term] != true) {
                            put(term, checkAnkiDuplicate(term, korean))
                        }
                    }
                }
            }
            if (updates.isNotEmpty()) ankiDuplicates.putAll(updates)
        }
    }
    // Skip measuring the entire popup tree while hidden so page turns, scrolls, and timers pay zero layout cost.
    Box(Modifier.fillMaxSize().clipToBounds().layout { measurable, constraints ->
        if (!visible) {
            layout(0, 0) {}
        } else {
            val popup = measurable.measure(constraints)
            layout(popup.width, popup.height) {
                popup.placeRelative(0, 0)
            }
        }
    }) {
        Box(
            Modifier.matchParentSize()
                .background(if (BuildConfig.EREADER_BUILD) Color.Transparent else MaterialTheme.colorScheme.scrim.copy(alpha = 0.32f))
                .semantics { contentDescription = "Close sheet" }
                .clickable(interactionSource = null, indication = null, onClick = onDismiss),
        )
        // A floating panel, at the bottom unless it would cover the tapped word: then at the top.
        // Placed in the layout pass, from its measured height, so it never jumps a frame later.
        Layout(
            modifier = Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(8.dp),
            content = {
                CompositionLocalProvider(
                    LocalYedu provides palette,
                    LocalContentColor provides palette.text,
                    LocalDensity provides popupDensity,
                ) {
                val eink = LocalEInkSettings.current
                val lookupPageSize = if (BuildConfig.EREADER_BUILD) 3 else 2
                val totalLookupGroups = orderedGroups?.size ?: 0
                val totalLookupPages = if (eink.paginatedLists && totalLookupGroups > lookupPageSize) {
                    (totalLookupGroups + lookupPageSize - 1) / lookupPageSize
                } else {
                    1
                }
                var lookupPage by remember(activeSelectedText, nestedStack.size) {
                    androidx.compose.runtime.mutableIntStateOf(0)
                }
                val safeLookupPage = lookupPage.coerceIn(0, (totalLookupPages - 1).coerceAtLeast(0))
                val jumpScroll = BuildConfig.EREADER_BUILD && eink.paginatedLists
                LaunchedEffect(safeLookupPage) {
                    if (BuildConfig.EREADER_BUILD && totalLookupPages > 1) {
                        listState.scrollToItem(0)
                    }
                }
                Surface(
                    Modifier.widthIn(max = 640.dp).fillMaxWidth()
                        .border(
                            if (BuildConfig.EREADER_BUILD) 1.5.dp else 1.dp,
                            palette.border,
                            RoundedCornerShape(if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp),
                        )
                        .graphicsLayer { translationY = dragY }
                        .semantics { if (visible) paneTitle = "Dictionary" },
                    shape = RoundedCornerShape(if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp),
                    color = palette.base,
                    contentColor = palette.text,
                    shadowElevation = 0.dp,
                ) {
                    Column {
                        // The handle: a swipe up or down closes the panel.
                        Box(
                            Modifier.fillMaxWidth().height(if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp).draggable(
                                rememberDraggableState { dragY += it },
                                Orientation.Vertical,
                                onDragStopped = {
                                    if (abs(dragY) > dismissDrag) onDismiss()
                                    dragY = 0f
                                },
                            ),
                            contentAlignment = Alignment.Center,
                        ) {
                            Box(
                                Modifier
                                    .size(32.dp, 4.dp)
                                    .background(
                                        if (BuildConfig.EREADER_BUILD) palette.border else palette.muted.copy(alpha = 0.4f),
                                        RoundedCornerShape(2.dp),
                                    ),
                            )
                        }
            LazyColumn(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = maxHeight)
                    .einkPageJumpScroll(listState, enabled = jumpScroll),
                state = listState,
                userScrollEnabled = !jumpScroll,
                flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
                contentPadding = if (BuildConfig.EREADER_BUILD) {
                    PaddingValues(start = 14.dp, end = 14.dp, bottom = 12.dp)
                } else {
                    PaddingValues(start = 22.dp, end = 22.dp, bottom = 22.dp)
                },
                verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 2.dp else 3.dp),
            ) {
                item(key = "header", contentType = "header") {
                    if (nestedStack.isNotEmpty()) {
                        val parentLabel = if (nestedStack.size == 1) {
                            groups?.firstOrNull()?.term ?: selectedText.take(10)
                        } else {
                            nestedStack[nestedStack.lastIndex - 1].query.take(10)
                        }
                        val backShape = RoundedCornerShape(10.dp)
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .padding(bottom = 6.dp)
                                .clip(backShape)
                                .let { m ->
                                    if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, backShape)
                                    else m.background(palette.surface.copy(alpha = 0.7f))
                                }
                                .padding(horizontal = 8.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            TextButton(
                                onClick = { nestedStack = nestedStack.dropLast(1) },
                                contentPadding = PaddingValues(horizontal = 6.dp, vertical = 2.dp),
                            ) {
                                Text("‹ Back to $parentLabel")
                            }
                            Text(
                                "${nestedStack.size}/$MAX_NESTED_LOOKUP_DEPTH",
                                style = MaterialTheme.typography.labelSmall,
                                color = palette.muted,
                                modifier = Modifier.padding(end = 6.dp),
                            )
                        }
                    } else {
                        Box(Modifier.padding(bottom = 6.dp)) {
                            SectionHeading("Dictionary", if (onTools != null) "Tools" else null) { onTools?.invoke() }
                        }
                    }
                }
                when {
                    orderedGroups == null -> if (visible) item(key = "loading", contentType = "loading") { Text("Looking up…", color = palette.muted) }
                    orderedGroups.isNotEmpty() -> {
                        val groupStart = if (totalLookupPages > 1) safeLookupPage * lookupPageSize else 0
                        val groupEnd = if (totalLookupPages > 1) {
                            (groupStart + lookupPageSize).coerceAtMost(orderedGroups.size)
                        } else {
                            orderedGroups.size
                        }
                        if (totalLookupPages > 1) {
                            item(key = "pager-top", contentType = "pager-top") {
                                EInkPagerBar(
                                    pageIndex = safeLookupPage,
                                    pageCount = totalLookupPages,
                                    totalItems = orderedGroups.size,
                                    itemLabel = "entries",
                                    onPage = { lookupPage = it },
                                    modifier = Modifier.padding(bottom = 4.dp),
                                )
                            }
                        }
                        for (index in groupStart until groupEnd) {
                            val group = orderedGroups[index]
                        item(key = "term-$index", contentType = "term") {
                            val term = group.term
                            val status = remember(term, korean, vocabVersion) { knowledgeStatus(term, korean) }
                            val named = remember(term, korean, vocabVersion) { isName(term, korean) }
                            val info = remember(term, korean, wordInfoVersion) { wordInfo(term, korean) }
                            val openAnkiDialog: () -> Unit = {
                                val typed = typedUnlisted[term]
                                if (onAnkiGroup != null) {
                                    onAnkiGroup(group, typed?.first.orEmpty(), typed?.second.orEmpty())
                                } else {
                                    onAnki(term, if (group.unlisted) typed.ankiMeaning() else group.ankiMeaning())
                                }
                            }
                            LookupTerm(
                                group, korean, status, named, info, popupSettings,
                                ankiDuplicate = ankiDuplicates[term] == true,
                                ankiAdding = ankiAddingTerms[term] == true,
                                Modifier.measureLookupResult(performance, performanceId.takeIf { index == 0 }),
                                onMarkKnown = { onMarkKnown(term, korean, !status.listedOrStudied) },
                                onToggleName = { onToggleName(term, korean) },
                                onAnki = {
                                    val typed = typedUnlisted[term]
                                    if (quickAddAnki && ankiReady && onQuickAddAnki != null) {
                                        runQuickAdd(term) {
                                            onQuickAddAnki(group, typed?.first.orEmpty(), typed?.second.orEmpty())
                                        }
                                    } else {
                                        openAnkiDialog()
                                    }
                                },
                                onAnkiLongPress = openAnkiDialog,
                            )
                        }
                        if (group.unlisted) {
                            item(key = "unlisted-$index", contentType = "unlisted") { UnlistedFields(group.term) }
                        }
                        group.senses.forEachIndexed { senseIndex, sense ->
                            val dictBarKey = "$index/$senseIndex"
                            val defaultOpen = senseIndex < 3 && sense.dictionaryId !in popupSettings.collapsedDictIds
                            val barOpen = openDictBars[dictBarKey] ?: defaultOpen
                            item(key = "dict-$dictBarKey", contentType = "dictionary") {
                                val header = if (sense.tags.isBlank()) sense.dictionaryTitle else "${sense.dictionaryTitle} · ${sense.tags}"
                                val barShape = RoundedCornerShape(6.dp)
                                val labelColor = if (BuildConfig.EREADER_BUILD) palette.text else palette.muted
                                Text(
                                    text = if (barOpen) "▾  $header" else "▸  $header",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = labelColor,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(top = 4.dp, bottom = 2.dp)
                                        .clip(barShape)
                                        .let { m ->
                                            if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, barShape)
                                            else m.background(palette.surface.copy(alpha = 0.55f))
                                        }
                                        .clickable { openDictBars[dictBarKey] = !barOpen }
                                        .padding(horizontal = 8.dp, vertical = 4.dp),
                                )
                            }
                            if (barOpen) {
                                val loadLines = sense.loadLines
                                if (sense.lines.isEmpty() && loadLines != null) {
                                    // Load deferred sense asynchronously off the UI thread when scrolled into view.
                                    val foldKey = "$index/$senseIndex"
                                    item(key = "deferred-$foldKey", contentType = "deferred") {
                                        val loaded = deferredLoaded[foldKey]
                                        LaunchedEffect(foldKey, loadLines) {
                                            if (deferredLoaded[foldKey] == null) {
                                                val fetched = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                                                    loadLines()
                                                }
                                                deferredLoaded[foldKey] = fetched
                                            }
                                        }
                                        val lines = loaded ?: emptyList()
                                        val chunks = remember(lines, foldVersion) {
                                            if (openFolds.isEmpty()) cachedDefaultGlossChunks(lines)
                                            else chunkGlossLines(visibleGlossLines(lines) { fold, open -> openFolds["$foldKey/$fold"] ?: open })
                                        }
                                        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                            if (loaded != null && lines.isEmpty() && sense.glosses.isNotEmpty()) {
                                                Text(
                                                    sense.glosses.joinToString("\n") { "• $it" },
                                                    style = MaterialTheme.typography.bodyMedium,
                                                )
                                            }
                                            chunks.forEach { chunk ->
                                                when (chunk) {
                                                    is GlossChunk.Batch -> GlossBatchBlock(chunk.depth, chunk.lines, onLinkTap = handleCrossRef)
                                                    is GlossChunk.Summary -> {
                                                        val id = "$foldKey/${chunk.line.summary}"
                                                        val open = openFolds[id] ?: chunk.line.open
                                                        GlossLineRow(chunk.line, open, onLinkTap = handleCrossRef) {
                                                            openFolds[id] = !open
                                                            foldVersion++
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else if (sense.lines.isEmpty()) {
                                    if (sense.glosses.isNotEmpty()) {
                                        item(key = "plain-$index-$senseIndex", contentType = "gloss") {
                                            Text(
                                                sense.glosses.joinToString("\n") { "• $it" },
                                                style = MaterialTheme.typography.bodyMedium,
                                            )
                                        }
                                    }
                                } else {
                                    // Folds (examples) start closed unless the dictionary opens them; a tap toggles.
                                    val foldKey = "$index/$senseIndex"
                                    val foldExpanded = openFolds.isNotEmpty() && openFolds.keys.any { it.startsWith("$foldKey/") }
                                    val loadedFoldLines = if (foldExpanded) deferredLoaded[foldKey] else null
                                    if (loadLines != null && foldExpanded && loadedFoldLines == null) {
                                        item(key = "foldload-$foldKey", contentType = "foldload") {
                                            LaunchedEffect(foldKey, loadLines) {
                                                val fetched = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                                                    loadLines()
                                                }
                                                deferredLoaded[foldKey] = fetched.ifEmpty { sense.lines }
                                            }
                                        }
                                    }
                                    val all = if (foldExpanded && loadedFoldLines != null) loadedFoldLines else sense.lines
                                    val chunks = if (!foldExpanded) {
                                        cachedDefaultGlossChunks(all)
                                    } else {
                                        chunkGlossLines(visibleGlossLines(all) { fold, open -> openFolds["$foldKey/$fold"] ?: open })
                                    }
                                    items(chunks.size, key = { cIdx -> "gloss-$foldKey-$cIdx" }, contentType = { "gloss" }) { cIdx ->
                                        when (val chunk = chunks[cIdx]) {
                                            is GlossChunk.Batch -> GlossBatchBlock(chunk.depth, chunk.lines, onLinkTap = handleCrossRef)
                                            is GlossChunk.Summary -> {
                                                val id = "$foldKey/${chunk.line.summary}"
                                                val open = openFolds[id] ?: chunk.line.open
                                                GlossLineRow(chunk.line, open, onLinkTap = handleCrossRef) {
                                                    openFolds[id] = !open
                                                    foldVersion++
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        item(key = "divider-$index", contentType = "divider") {
                            HorizontalDivider(Modifier.padding(vertical = if (BuildConfig.EREADER_BUILD) 3.dp else 6.dp), color = palette.border)
                        }
                        }
                        if (totalLookupPages > 1) {
                            item(key = "pager-bottom", contentType = "pager-bottom") {
                                EInkPagerBar(
                                    pageIndex = safeLookupPage,
                                    pageCount = totalLookupPages,
                                    totalItems = orderedGroups.size,
                                    itemLabel = "entries",
                                    onPage = { lookupPage = it },
                                    modifier = Modifier.padding(top = 4.dp),
                                )
                            }
                        }
                    }
                    sample -> {
                        item(key = "sample-title", contentType = "term") {
                            Text(
                                selectedText.take(16), Modifier.measureLookupResult(performance, performanceId),
                                style = MaterialTheme.typography.titleMedium,
                            )
                        }
                        val entries = PreviewWords.filter { it.language == language && selectedText.contains(it.term) }
                        items(entries) { word ->
                            val known = word.id in knownWords
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text("${word.term} · ${word.gloss}", Modifier.weight(1f))
                                TextButton(onClick = { onSampleMarkKnown(word, !known) }) { Text(if (known) "Known" else "Mark known") }
                            }
                        }
                        if (entries.isEmpty()) item(key = "sample-empty") { Text("No entry in the sample dictionary", color = palette.muted) }
                    }
                    else -> {
                        item(key = "empty-title", contentType = "term") {
                            val term = activeSelectedText.trim().take(16)
                            val status = remember(term, korean, vocabVersion) { knowledgeStatus(term, korean) }
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    term, Modifier.weight(1f).measureLookupResult(performance, performanceId),
                                    style = MaterialTheme.typography.titleMedium,
                                )
                                if (term.isNotEmpty()) {
                                    val named = remember(term, korean, vocabVersion) { isName(term, korean) }
                                    LookupActions(
                                        status = status,
                                        named = named,
                                        onMarkKnown = { onMarkKnown(term, korean, !status.listedOrStudied) },
                                        onToggleName = { onToggleName(term, korean) },
                                        onAnki = {
                                            if (quickAddAnki && ankiReady && onQuickAddPlainAnki != null) {
                                                runQuickAdd(term) { onQuickAddPlainAnki(term) }
                                            } else {
                                                onAnki(term, "")
                                            }
                                        },
                                        onAnkiLongPress = { onAnki(term, "") },
                                        ankiDuplicate = ankiDuplicates[term] == true,
                                        ankiAdding = ankiAddingTerms[term] == true,
                                    )
                                }
                            }
                        }
                        item(key = "empty-msg", contentType = "gloss") {
                            Text(
                                if (hasDictionaries) "No matching entry in enabled dictionaries."
                                else "No Yomitan dictionaries installed yet. Import a .zip dictionary in Settings → Dictionaries.",
                                color = palette.muted,
                            )
                        }
                    }
                }
            }
                        if (jumpScroll) {
                            EInkScrollJumpBar(
                                canScrollUp = listState.canScrollBackward,
                                canScrollDown = listState.canScrollForward,
                                onPageUp = {
                                    val delta = computeEInkJumpDelta(listState.layoutInfo.viewportSize.height, directionDown = false)
                                    sheetScope.launch { listState.scrollBy(delta) }
                                },
                                onPageDown = {
                                    val delta = computeEInkJumpDelta(listState.layoutInfo.viewportSize.height, directionDown = true)
                                    sheetScope.launch { listState.scrollBy(delta) }
                                },
                            )
                        }
                    }
                }
                }
            },
        ) { measurables, constraints ->
            val panel = measurables.first().measure(constraints.copy(minWidth = 0, minHeight = 0))
            layout(constraints.maxWidth, constraints.maxHeight) {
                val x = (constraints.maxWidth - panel.width) / 2
                val atBottom = constraints.maxHeight - panel.height
                val origin = coordinates?.positionInWindow()?.y ?: 0f
                val gap = 6.dp.toPx()
                val y = wordSpan?.takeIf { !it.start.isNaN() && !it.endInclusive.isNaN() }?.let { span ->
                    val top = span.start - origin
                    val bottom = span.endInclusive - origin
                    when {
                        bottom + gap <= atBottom -> atBottom
                        top - gap >= panel.height -> 0
                        // Covered either way (a tall panel): the side away from the word.
                        top + bottom > constraints.maxHeight -> 0
                        else -> atBottom
                    }
                } ?: atBottom
                panel.place(x, y)
            }
        }
    }
}

private val WordKnowledgeStatus.listedOrStudied: Boolean
    get() = this == WordKnowledgeStatus.KNOWN_LISTED || this == WordKnowledgeStatus.ANKI_YOUNG ||
        this == WordKnowledgeStatus.ANKI_MATURE

/**
 * What was typed for words no dictionary has, by word: kept while the app runs, not saved
 * (desktop `Popup.typed`). Reading, then definition.
 */
private val typedUnlisted = androidx.compose.runtime.mutableStateMapOf<String, Pair<String, String>>()

private fun Pair<String, String>?.ankiMeaning(): String =
    listOf(this?.first.orEmpty(), this?.second.orEmpty()).filter { it.isNotBlank() }.joinToString("\n").trim()

/** Reading and definition boxes for the book's word that no dictionary has. */
@Composable
private fun UnlistedFields(word: String) {
    val palette = LocalYedu.current
    val typed = typedUnlisted[word]
    Column(Modifier.fillMaxWidth().padding(top = 2.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            "Not in your dictionaries. Type a reading and a definition for an Anki card (both optional).",
            style = MaterialTheme.typography.labelSmall,
            color = palette.muted,
        )
        androidx.compose.material3.OutlinedTextField(
            value = typed?.first.orEmpty(),
            onValueChange = { typedUnlisted[word] = it to typed?.second.orEmpty() },
            modifier = Modifier.fillMaxWidth(),
            label = { Text("Reading") },
            singleLine = true,
        )
        androidx.compose.material3.OutlinedTextField(
            value = typed?.second.orEmpty(),
            onValueChange = { typedUnlisted[word] = typed?.first.orEmpty() to it },
            modifier = Modifier.fillMaxWidth(),
            label = { Text("Definition") },
        )
    }
}

private fun DictionaryLookupGroup.ankiMeaning(): String = buildString {
    if (readings.isNotEmpty()) appendLine(readings.joinToString(" · "))
    val firstSense = senses.firstOrNull()
    val glossTexts = firstSense?.glosses?.take(3).orEmpty().ifEmpty {
        firstSense?.lines.orEmpty().take(3).map { l -> l.spans.joinToString("") { it.text }.trim() }.filter { it.isNotBlank() }
    }
    append(glossTexts.joinToString("; "))
}.trim()

private val levelBadgesCache = android.util.LruCache<String, List<String>>(512)
private val pinyinSpansCache = android.util.LruCache<String, List<io.github.caocaochan.hanstat.readerbridge.PinyinToneSpan>>(512)

private data class ToneHeadwordKey(
    val headword: String,
    val reading: String,
    val palette: YeduPalette,
    val customColors: List<Int>?,
)

private data class ToneReadingsKey(
    val headword: String,
    val readings: List<String>,
    val palette: YeduPalette,
    val customColors: List<Int>?,
)

private val toneHeadwordCache = android.util.LruCache<ToneHeadwordKey, AnnotatedString>(256)
private val toneReadingsCache = android.util.LruCache<ToneReadingsKey, AnnotatedString>(256)

private fun cachedWordLevelBadges(word: String, korean: Boolean): List<String> {
    val key = if (korean) "k:$word" else "z:$word"
    levelBadgesCache.get(key)?.let { return it }
    return wordLevelBadges(word, korean).also { levelBadgesCache.put(key, it) }
}

private fun cachedPinyinToneSpans(reading: String, headword: String): List<io.github.caocaochan.hanstat.readerbridge.PinyinToneSpan> {
    val key = "$reading\u0000$headword"
    pinyinSpansCache.get(key)?.let { return it }
    return pinyinToneSpans(reading, headword).also { pinyinSpansCache.put(key, it) }
}

@Composable
private fun LookupTerm(
    group: DictionaryLookupGroup,
    korean: Boolean,
    status: WordKnowledgeStatus,
    named: Boolean,
    info: String?,
    popupSettings: PopupSettings,
    ankiDuplicate: Boolean = false,
    ankiAdding: Boolean = false,
    termModifier: Modifier,
    onMarkKnown: () -> Unit,
    onToggleName: () -> Unit,
    onAnki: () -> Unit,
    onAnkiLongPress: () -> Unit,
) {
    val palette = LocalYedu.current
    val levels = remember(group.term, korean) { cachedWordLevelBadges(group.term, korean) }
    val statusBadge = when (status) {
        WordKnowledgeStatus.ANKI_MATURE -> "Anki Mature"
        WordKnowledgeStatus.ANKI_YOUNG -> "Anki Young"
        WordKnowledgeStatus.ANKI_LEARNING -> "Anki Learning"
        WordKnowledgeStatus.ANKI_NEW -> "Anki New"
        else -> null
    }
    val badgeLine = remember(levels, statusBadge, popupSettings.showFreq, group.freqs) {
        if (levels.isEmpty() && statusBadge == null && (!popupSettings.showFreq || group.freqs.isEmpty())) {
            null
        } else {
            buildString {
                for (lv in levels) {
                    if (isNotEmpty()) append(" · ")
                    append(lv)
                }
                if (statusBadge != null) {
                    if (isNotEmpty()) append(" · ")
                    append(statusBadge)
                }
                if (popupSettings.showFreq) {
                    for (f in group.freqs) {
                        if (isNotEmpty()) append(" · ")
                        append(f.dictionaryTitle)
                        append(' ')
                        append(f.display)
                    }
                }
            }
        }
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(1.dp)) {
        // Headword and readings level with the icons; the info lines below use the full width.
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (!BuildConfig.EREADER_BUILD && !korean && popupSettings.toneColorsWord && group.readings.isNotEmpty()) {
                    val coloredWord = remember(group.term, group.readings.first(), palette, popupSettings.customToneColors) {
                        toneColoredHeadword(group.term, group.readings.first(), palette, popupSettings)
                    }
                    Text(coloredWord, termModifier, style = MaterialTheme.typography.titleMedium)
                } else {
                    Text(group.term, termModifier, style = MaterialTheme.typography.titleMedium, color = palette.text)
                }
                if (group.readings.isNotEmpty()) {
                    if (BuildConfig.EREADER_BUILD || korean || !popupSettings.toneColors) {
                        Text(
                            group.readings.joinToString(" · "),
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (BuildConfig.EREADER_BUILD || korean) palette.accentText else palette.muted,
                        )
                    } else {
                        val colored = remember(group.term, group.readings, palette, popupSettings.customToneColors) {
                            toneColoredReadings(group.readings, group.term, palette, popupSettings)
                        }
                        Text(colored, style = MaterialTheme.typography.bodyMedium)
                    }
                }
                if (group.pronunciations.isNotEmpty()) {
                    val ipaLine = group.pronunciations
                        .filterNot { it in group.readings }
                        .joinToString(" · ") { if (it.startsWith("[") || it.startsWith("/")) it else "[$it]" }
                    if (ipaLine.isNotEmpty()) {
                        Text(
                            ipaLine,
                            style = MaterialTheme.typography.bodySmall,
                            color = palette.accentText,
                        )
                    }
                }
            }
            LookupActions(
                status = status,
                named = named,
                onMarkKnown = onMarkKnown,
                onToggleName = onToggleName,
                onAnki = onAnki,
                onAnkiLongPress = onAnkiLongPress,
                ankiDuplicate = ankiDuplicate,
                ankiAdding = ankiAdding,
            )
        }
        if (group.forms.isNotEmpty()) {
            // The Traditional / Simplified forms, in place of the dictionaries' 【…】 lines and pills.
            Text(group.forms.joinToString(" · "), style = MaterialTheme.typography.titleSmall, color = palette.muted)
        }
        if (group.trace.isNotEmpty()) {
            Text(group.trace.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = palette.muted)
        }
        if (badgeLine != null) {
            Text(badgeLine, style = MaterialTheme.typography.labelSmall, color = palette.tealText)
        }
        if (info != null) {
            // What follows HiddenInfo holds the place of "Looked up 1×", so its arrival moves nothing.
            val shown = info.substringBefore(HiddenInfo)
            val text = buildAnnotatedString {
                append(shown)
                if (shown.length < info.length) {
                    pushStyle(SpanStyle(color = Color.Transparent))
                    append(info.substringAfter(HiddenInfo))
                    pop()
                }
            }
            Text(text, style = MaterialTheme.typography.labelSmall, color = palette.muted)
        }
    }
}

internal fun isWordInAnki(status: WordKnowledgeStatus, ankiDuplicate: Boolean): Boolean =
    ankiDuplicate || status == WordKnowledgeStatus.ANKI_NEW || status == WordKnowledgeStatus.ANKI_LEARNING ||
        status == WordKnowledgeStatus.ANKI_YOUNG || status == WordKnowledgeStatus.ANKI_MATURE

internal fun isWordAnkiStudied(status: WordKnowledgeStatus): Boolean =
    status == WordKnowledgeStatus.ANKI_YOUNG || status == WordKnowledgeStatus.ANKI_MATURE

/** Known, name and Anki actions matching desktop 2026.12.10.03: non-interactive Anki badge for Young/Mature, short tap adds to Anki immediately, long tap opens the customizable card dialog. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun LookupActions(
    status: WordKnowledgeStatus,
    named: Boolean,
    onMarkKnown: () -> Unit,
    onToggleName: () -> Unit,
    onAnki: () -> Unit,
    onAnkiLongPress: () -> Unit = onAnki,
    ankiDuplicate: Boolean = false,
    ankiAdding: Boolean = false,
) {
    val palette = LocalYedu.current
    val haptics = LocalHapticFeedback.current
    val ankiStudied = isWordAnkiStudied(status)
    val inAnki = isWordInAnki(status, ankiDuplicate)
    val known = status.listedOrStudied
    // 40 dp: level with the headword without pushing the lines below it down.
    val size = Modifier.size(40.dp)
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (ankiStudied) {
            val badgeColor = if (status == WordKnowledgeStatus.ANKI_MATURE) palette.green else palette.teal
            val badgeShape = RoundedCornerShape(6.dp)
            Box(
                Modifier
                    .padding(end = 4.dp)
                    .clip(badgeShape)
                    .let { m ->
                        if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, badgeShape)
                        else m.background(badgeColor.copy(alpha = 0.16f))
                    }
                    .padding(horizontal = 7.dp, vertical = 3.dp)
                    .semantics {
                        contentDescription = if (status == WordKnowledgeStatus.ANKI_MATURE) "Anki Mature" else "Anki Young"
                    },
            ) {
                Text(
                    if (status == WordKnowledgeStatus.ANKI_MATURE) "Mature" else "Young",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (status == WordKnowledgeStatus.ANKI_MATURE) palette.green else palette.tealText,
                )
            }
        } else {
            GlyphToggle(Glyph.CheckCircle, known, if (known) "Known (tap to unmark)" else "Mark known", size, onMarkKnown)
        }
        GlyphToggle(Glyph.Person, named, if (named) "Name (tap to unmark)" else "Mark as a name", size, onToggleName)
        Box(
            modifier = size
                .clip(CircleShape)
                .combinedClickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = if (BuildConfig.EREADER_BUILD) null else ripple(bounded = true),
                    enabled = !inAnki && !ankiAdding,
                    role = Role.Button,
                    onClickLabel = "Add to Anki",
                    onClick = onAnki,
                    onLongClickLabel = "Customize Anki card",
                    onLongClick = {
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        onAnkiLongPress()
                    },
                )
                .semantics {
                    contentDescription = when {
                        inAnki -> "Already in Anki"
                        ankiAdding -> "Adding to Anki"
                        else -> "Add to Anki"
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            Symbol(
                if (inAnki) Glyph.Check else Glyph.Add,
                when {
                    inAnki -> palette.muted.copy(alpha = 0.55f)
                    ankiAdding -> palette.muted.copy(alpha = 0.7f)
                    else -> palette.text
                },
            )
        }
    }
}

private fun isHanCodePoint(cp: Int): Boolean =
    cp in 0x4E00..0x9FFF || cp in 0x3400..0x4DBF || cp in 0xF900..0xFAFF || cp in 0x20000..0x323AF

/** Each Han character of [headword] in its syllable's tone colour; neutral and non-Han stay [palette.text]. */
internal fun toneColoredHeadword(
    headword: String,
    reading: String,
    palette: YeduPalette,
    popupSettings: PopupSettings,
): AnnotatedString {
    val cacheKey = ToneHeadwordKey(headword, reading, palette, popupSettings.customToneColors)
    toneHeadwordCache.get(cacheKey)?.let { return it }
    val spans = cachedPinyinToneSpans(reading, headword)
    if (spans.isEmpty()) {
        return buildAnnotatedString {
            pushStyle(SpanStyle(color = palette.text))
            append(headword)
            pop()
        }.also { toneHeadwordCache.put(cacheKey, it) }
    }
    var toneIdx = 0
    return buildAnnotatedString {
        var i = 0
        while (i < headword.length) {
            val cp = headword.codePointAt(i)
            val n = Character.charCount(cp)
            val color = if (isHanCodePoint(cp)) {
                val tone = spans.getOrNull(toneIdx++)?.tone?.toInt() ?: 0
                popupSettings.toneColor(tone, palette, neutralColor = palette.text)
            } else {
                palette.text
            }
            pushStyle(SpanStyle(color = color))
            append(headword.substring(i, i + n))
            pop()
            i += n
        }
    }.also { toneHeadwordCache.put(cacheKey, it) }
}

private fun toneColoredReadings(
    readings: List<String>,
    headword: String,
    palette: YeduPalette,
    popupSettings: PopupSettings,
): AnnotatedString {
    val cacheKey = ToneReadingsKey(headword, readings, palette, popupSettings.customToneColors)
    toneReadingsCache.get(cacheKey)?.let { return it }
    return buildAnnotatedString {
        readings.forEachIndexed { idx, reading ->
            if (idx > 0) {
                pushStyle(SpanStyle(color = palette.muted))
                append(" · ")
                pop()
            }
            val spans = cachedPinyinToneSpans(reading, headword)
            if (spans.isEmpty()) {
                pushStyle(SpanStyle(color = palette.accentText))
                append(reading)
                pop()
            } else {
                var cursor = 0
                for (span in spans) {
                    val start = span.start.toInt().coerceIn(cursor, reading.length)
                    val end = span.end.toInt().coerceIn(start, reading.length)
                    if (start > cursor) {
                        pushStyle(SpanStyle(color = palette.muted))
                        append(reading.substring(cursor, start))
                        pop()
                    }
                    if (end > start) {
                        pushStyle(SpanStyle(color = popupSettings.toneColor(span.tone.toInt(), palette, neutralColor = palette.muted)))
                        append(reading.substring(start, end))
                        pop()
                    }
                    cursor = end
                }
                if (cursor < reading.length) {
                    pushStyle(SpanStyle(color = palette.muted))
                    append(reading.substring(cursor))
                    pop()
                }
            }
        }
    }.also { toneReadingsCache.put(cacheKey, it) }
}
