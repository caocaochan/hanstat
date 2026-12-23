package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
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
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import io.github.caocaochan.hanstat.readerbridge.jaPitchContour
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
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.pinyinToneSpans
import io.github.caocaochan.hanstat.readerbridge.wordLevelBadgesForLang
import kotlin.math.abs

/** Every form of a known word is known ([VocabularyState.matchWordForms]). */
internal val LocalMatchWordForms = androidx.compose.runtime.staticCompositionLocalOf { true }

internal const val MAX_NESTED_LOOKUP_DEPTH = 3

/** Each lookup owns its scroll, fold, and resolved language state so Back returns to the tapped definition. */
private class LookupFrame(
    val query: String,
    initialLanguage: BookLanguage,
    val request: NestedLookupRequest? = null,
    preloadedGroups: List<DictionaryLookupGroup>? = null,
) {
    var groups by mutableStateOf<List<DictionaryLookupGroup>?>(preloadedGroups)
    var resolvedLanguage by mutableStateOf(initialLanguage)
    val listState = LazyListState()
    val openFolds = mutableStateMapOf<String, Boolean>()
    var foldVersion by mutableIntStateOf(0)
    val openDictBars = mutableStateMapOf<String, Boolean>()
    val deferredLoaded = mutableStateMapOf<String, List<GlossLine>>()
    var page by mutableIntStateOf(0)
}

internal data class LookupPlayback(
    val playing: Boolean,
    val onPlayPause: () -> Unit,
    val onReplay: (() -> Unit)?,
    val onNext: (() -> Unit)?,
    val loading: Boolean = false,
    val error: String? = null,
)

@Composable
private fun LookupToolbar(playback: LookupPlayback, onTools: (() -> Unit)?) {
    val p = LocalYedu.current
    // Equal side columns keep the transport centred independently of Tools.
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Spacer(Modifier.weight(1f))
        LookupTransportButton(Glyph.Sync, "Replay sentence", playback.onReplay)
        if (playback.loading) {
            Box(Modifier.size(48.dp, 44.dp), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(Modifier.size(16.dp), color = p.text, strokeWidth = 2.dp)
            }
        } else {
            LookupTransportButton(
                if (playback.playing) Glyph.Pause else Glyph.Play,
                if (playback.playing) "Pause read aloud" else "Play read aloud",
                playback.onPlayPause,
            )
        }
        LookupTransportButton(Glyph.SkipForward, "Next sentence", playback.onNext)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            if (onTools != null) {
                Box(
                    Modifier.minimumInteractiveComponentSize().heightIn(min = 44.dp).widthIn(min = 48.dp)
                        .clickable(role = Role.Button, onClick = onTools),
                    contentAlignment = Alignment.Center,
                ) {
                    Text("Tools", style = MaterialTheme.typography.labelLarge, color = p.accentText)
                }
            }
        }
    }
    playback.error?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
    HorizontalDivider(color = p.border)
}

@Composable
private fun LookupTransportButton(glyph: Glyph, label: String, onClick: (() -> Unit)?) {
    val p = LocalYedu.current
    Box(
        Modifier.minimumInteractiveComponentSize().width(48.dp).height(44.dp)
            .semantics { contentDescription = label }
            .clickable(enabled = onClick != null, role = Role.Button) { onClick?.invoke() },
        contentAlignment = Alignment.Center,
    ) {
        Symbol(glyph, if (onClick != null) p.text else p.muted.copy(alpha = 0.45f), 19, filled = true)
    }
}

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
    knowledgeStatus: (String, BookLanguage) -> WordKnowledgeStatus,
    onMarkKnown: (String, BookLanguage, Boolean) -> Unit,
    isName: (String, BookLanguage) -> Boolean,
    onToggleName: (String, BookLanguage) -> Unit,
    savedWordsVersion: Int = 0,
    isWordSaved: (String) -> Boolean = { false },
    onWordHistory: ((BookLanguage, String) -> Unit)? = null,
    onToggleSaveWord: ((DictionaryLookupGroup, BookLanguage) -> Unit)? = null,
    wordInfo: (String, BookLanguage) -> String?,
    wordInfoVersion: Int,
    onSampleMarkKnown: (PreviewWord, Boolean) -> Unit,
    onAnki: (String, String) -> Unit,
    onAnkiGroup: ((DictionaryLookupGroup, String, String) -> Unit)? = null,
    onQuickAddAnki: (suspend (DictionaryLookupGroup, String, String, BookLanguage) -> AnkiAddResult)? = null,
    onQuickAddPlainAnki: (suspend (String, BookLanguage) -> AnkiAddResult)? = null,
    quickAddAnki: Boolean = false,
    allowAnkiDuplicates: Boolean = false,
    ankiDuplicateScope: AnkiDuplicateScope = AnkiDuplicateScope.Deck,
    checkAnkiDuplicate: (suspend (String, BookLanguage) -> Boolean)? = null,
    ankiReady: Boolean = false,
    /** `null` where there is nothing to read aloud. */
    playback: LookupPlayback?,
    onTools: (() -> Unit)?,
    performance: ReaderPerformance,
    performanceId: Int?,
    onDismiss: () -> Unit,
    /** The tapped word's top and bottom in the window (px): the popup goes to the top rather than over it. */
    wordSpan: ClosedFloatingPointRange<Float>? = null,
    /** Horizontal tap coordinate in the window (px): wide side-docked lookups flip to the left if tapped on the right. */
    wordX: Float = Float.NaN,
    popupSettings: PopupSettings = PopupSettings(),
    dictionaries: List<InstalledDictionary> = emptyList(),
    appPalette: YeduPalette = LocalYedu.current,
    /** Look up glossary text or an explicit Yomitan cross-reference with full line context and bilingual fallback. */
    onNestedLookup: (suspend (NestedLookupRequest, BookLanguage) -> PopupLookupResult)? = null,
) {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val savedThemes: List<SavedReaderTheme> = remember(ctx, popupSettings.popupThemeId) {
        if (popupSettings.popupThemeId.startsWith("saved:")) ReaderThemeStore(ctx).all() else emptyList()
    }
    val readerPalette = LocalYedu.current
    val palette = remember(popupSettings.popupThemeId, readerPalette, appPalette, savedThemes) {
        popupSettings.resolvePalette(readerPalette, appPalette, savedThemes)
    }
    val root = remember(visible, selectedText, language) { LookupFrame(selectedText, language) }
    val nestedStack = remember(root) { mutableStateListOf<LookupFrame>() }
    val frame = nestedStack.lastOrNull() ?: root
    val activeSelectedText = frame.query
    val activeLanguage = if (frame === root) language else frame.resolvedLanguage
    val activeGroups = if (frame === root) groups else frame.groups
    val orderedGroups = remember(activeGroups, popupSettings.freqSortDictId, dictionaries) {
        activeGroups?.let { popupSettings.applyFreqSort(it, dictionaries) }
    }
    val hasLatinDicts = remember(dictionaries) {
        dictionaries.any {
            it.enabled && it.termCount > 0 && it.effectiveLanguage in setOf("English", "German", "French", "Spanish")
        }
    }
    val frequencyTitles = remember(dictionaries) {
        dictionaries.filter { it.enabled && it.freqCount > 0 && !it.isPronunciationDict }.map { it.title }
    }
    val windowSize = LocalWindowSizeClass.current
    val motion = LocalYeduMotion.current
    val sideDocked = windowSize.isExpanded
    val maxHeight = if (sideDocked) {
        (windowSize.heightDp - 48.dp).coerceAtLeast(260.dp)
    } else {
        (windowSize.heightDp * 0.50f).coerceIn(260.dp, 460.dp)
    }
    val baseDensity = LocalDensity.current
    val popupDensity = remember(baseDensity, popupSettings.popupFontSizeSp) {
        if (popupSettings.popupFontSizeSp == null) baseDensity
        else Density(baseDensity.density, baseDensity.fontScale * popupSettings.fontScale)
    }
    val dismissDrag = with(baseDensity) { 56.dp.toPx() }
    val dragY = remember(frame) { Animatable(0f) }
    val goBack: () -> Unit = {
        if (nestedStack.isEmpty()) onDismiss() else nestedStack.removeAt(nestedStack.lastIndex)
    }
    BackHandler(enabled = visible, onBack = goBack)
    val listState = frame.listState
    val openFolds = frame.openFolds
    val openDictBars = frame.openDictBars
    val deferredLoaded = frame.deferredLoaded
    val ankiDuplicates = remember(root, ankiDuplicateScope) { mutableStateMapOf<String, Boolean>() }
    val ankiAddingTerms = remember(root) { mutableStateMapOf<String, Boolean>() }
    val sheetScope = rememberCoroutineScope()
    val sheetContext = androidx.compose.ui.platform.LocalContext.current
    val snackbarHost = LocalYeduSnackbar.current
    val haptics = LocalHapticFeedback.current
    fun notifyFeedback(message: String, isError: Boolean = false) {
        if (!BuildConfig.EREADER_BUILD) {
            haptics.performHapticFeedback(if (isError) HapticFeedbackType.Reject else HapticFeedbackType.Confirm)
        }
        if (snackbarHost != null) {
            sheetScope.launch {
                snackbarHost.currentSnackbarData?.dismiss()
                snackbarHost.showSnackbar(
                    message = message,
                    duration = if (isError) SnackbarDuration.Long else SnackbarDuration.Short,
                )
            }
        } else {
            android.widget.Toast.makeText(
                sheetContext,
                message,
                if (isError) android.widget.Toast.LENGTH_LONG else android.widget.Toast.LENGTH_SHORT,
            ).show()
        }
    }
    fun ankiTermKey(term: String, lang: BookLanguage = activeLanguage): String = "${lang.name}:$term"
    fun runQuickAdd(term: String, lang: BookLanguage, action: suspend () -> AnkiAddResult) {
        val key = ankiTermKey(term, lang)
        if (ankiAddingTerms[key] == true) return
        ankiAddingTerms[key] = true
        sheetScope.launch {
            try {
                when (val res = action()) {
                    is AnkiAddResult.Added -> {
                        ankiDuplicates[key] = true
                        notifyFeedback("Added \"$term\" to AnkiDroid" + res.warning?.let { " ($it)" }.orEmpty())
                    }
                    AnkiAddResult.Duplicate -> {
                        ankiDuplicates[key] = true
                        notifyFeedback("\"$term\" is already in AnkiDroid")
                    }
                    is AnkiAddResult.Failed -> {
                        notifyFeedback(res.message, isError = true)
                    }
                }
            } finally {
                ankiAddingTerms.remove(key)
            }
        }
    }
    var nestedTapSeq by remember(root) { mutableIntStateOf(0) }
    LaunchedEffect(frame) {
        if (frame !== root && frame.groups == null && onNestedLookup != null) {
            val req = frame.request ?: NestedLookupRequest(frame.query)
            val result = runCatching { onNestedLookup(req, frame.resolvedLanguage) }
                .getOrDefault(PopupLookupResult(emptyList(), frame.resolvedLanguage))
            frame.resolvedLanguage = result.resolvedLanguage
            frame.groups = result.groups
        }
    }
    val openNested: ((NestedLookupRequest) -> Unit)? = if (onNestedLookup != null && nestedStack.size < MAX_NESTED_LOOKUP_DEPTH) {
        { request ->
            val trimmed = request.displayQuery.trim()
            if (trimmed.isNotEmpty() && nestedStack.size < MAX_NESTED_LOOKUP_DEPTH) {
                val baseLang = activeLanguage
                if (request.isLatinTap && !request.isExplicitLink) {
                    // For non-link Latin taps, resolve first and only push when a match is found
                    // (matching Desktop so stray taps in bilingual glosses never open dead-end empty frames).
                    val seq = ++nestedTapSeq
                    val expectedDepth = nestedStack.size
                    sheetScope.launch {
                        val result = runCatching { onNestedLookup(request, baseLang) }
                            .getOrDefault(PopupLookupResult(emptyList(), baseLang))
                        if (seq == nestedTapSeq &&
                            nestedStack.size == expectedDepth &&
                            nestedStack.size < MAX_NESTED_LOOKUP_DEPTH &&
                            result.groups.isNotEmpty()
                        ) {
                            nestedStack.add(
                                LookupFrame(
                                    query = trimmed,
                                    initialLanguage = result.resolvedLanguage,
                                    request = request,
                                    preloadedGroups = result.groups,
                                ),
                            )
                        }
                    }
                } else {
                    nestedTapSeq++
                    nestedStack.add(LookupFrame(query = trimmed, initialLanguage = baseLang, request = request))
                }
            }
        }
    } else null
    if (visible && ankiReady && checkAnkiDuplicate != null && !orderedGroups.isNullOrEmpty()) {
        LaunchedEffect(orderedGroups, activeLanguage, ankiReady, vocabVersion, ankiDuplicateScope) {
            val terms = orderedGroups.map { it.term }.distinct().take(6)
            val updates = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                buildMap {
                    for (term in terms) {
                        val key = ankiTermKey(term, activeLanguage)
                        if (term.isNotBlank() && ankiDuplicates[key] != true) {
                            put(key, checkAnkiDuplicate(term, activeLanguage))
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
                val safeLookupPage = frame.page.coerceIn(0, (totalLookupPages - 1).coerceAtLeast(0))
                val jumpScroll = BuildConfig.EREADER_BUILD && eink.paginatedLists
                val changePage: (Int) -> Unit = {
                    frame.page = it
                    listState.requestScrollToItem(0)
                }
                val panelWidthMod = if (sideDocked) {
                    Modifier.widthIn(min = 340.dp, max = 420.dp).fillMaxWidth(0.42f)
                } else {
                    Modifier.widthIn(max = 640.dp).fillMaxWidth()
                }
                Surface(
                    panelWidthMod
                        .border(
                            if (BuildConfig.EREADER_BUILD) 1.5.dp else 1.dp,
                            palette.border,
                            RoundedCornerShape(if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp),
                        )
                        .graphicsLayer { translationY = dragY.value }
                        .semantics { if (visible) paneTitle = "Dictionary" },
                    shape = RoundedCornerShape(if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp),
                    color = palette.base,
                    contentColor = palette.text,
                    shadowElevation = 0.dp,
                ) {
                    Column {
                        // The handle: a swipe up or down closes the panel.
                        Box(
                            Modifier.fillMaxWidth().height(if (BuildConfig.EREADER_BUILD) 14.dp else 18.dp).draggable(
                                rememberDraggableState { delta ->
                                    sheetScope.launch { dragY.snapTo(dragY.value + delta) }
                                },
                                Orientation.Vertical,
                                onDragStopped = {
                                    if (abs(dragY.value) > dismissDrag) {
                                        sheetScope.launch { dragY.snapTo(0f) }
                                        onDismiss()
                                    } else {
                                        sheetScope.launch {
                                            if (motion.enabled) {
                                                dragY.animateTo(0f, spring(stiffness = Spring.StiffnessMediumLow))
                                            } else {
                                                dragY.snapTo(0f)
                                            }
                                        }
                                    }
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
                verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 2.dp else 2.5.dp),
            ) {
                item(key = "header", contentType = "header") {
                    if (nestedStack.isNotEmpty()) {
                        val parentLabel = if (nestedStack.size == 1) {
                            groups?.firstOrNull()?.term ?: selectedText.take(10)
                        } else {
                            val parent = nestedStack[nestedStack.lastIndex - 1]
                            parent.groups?.firstOrNull()?.term ?: parent.query.take(10)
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
                                onClick = goBack,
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
                    } else if (playback != null) {
                        LookupToolbar(playback, onTools)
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
                                    onPage = changePage,
                                    modifier = Modifier.padding(bottom = 4.dp),
                                )
                            }
                        }
                        for (index in groupStart until groupEnd) {
                            val group = orderedGroups[index]
                        item(key = "term-$index", contentType = "term") {
                            val term = group.term
                            val word = group.vocabWord
                            val knownWord = group.knownWord(LocalMatchWordForms.current)
                            val status = remember(knownWord, activeLanguage, vocabVersion) { knowledgeStatus(knownWord, activeLanguage) }
                            val named = remember(group.written, activeLanguage, vocabVersion) { isName(group.written, activeLanguage) }
                            val saved = remember(word, term, savedWordsVersion) { isWordSaved(word) || isWordSaved(term) }
                            val info = remember(word, activeLanguage, wordInfoVersion) { wordInfo(word, activeLanguage) }
                            val openAnkiDialog: () -> Unit = {
                                val typed = typedUnlisted[term]
                                if (onAnkiGroup != null) {
                                    onAnkiGroup(group, typed?.first.orEmpty(), typed?.second.orEmpty())
                                } else {
                                    onAnki(term, if (group.unlisted) typed.ankiMeaning() else group.ankiMeaning())
                                }
                            }
                            val dupKey = ankiTermKey(term, activeLanguage)
                            val isDup = ankiDuplicates[dupKey] == true
                            if (onWordHistory != null) androidx.compose.material3.TextButton({ onWordHistory(activeLanguage, word) }) {
                                androidx.compose.material3.Text("Word history")
                            }
                            LookupTerm(
                                group, activeLanguage, status, named, info, popupSettings, frequencyTitles, openNested,
                                allowLatinLookup = hasLatinDicts,
                                onMarkKnown = { onMarkKnown(knownWord, activeLanguage, !status.listedOrStudied) },
                                onToggleName = { onToggleName(group.written, activeLanguage) },
                                saved = saved,
                                onToggleSaveWord = onToggleSaveWord?.let { cb ->
                                    {
                                        cb(group, activeLanguage)
                                        notifyFeedback(if (saved) "Removed \"$term\" from Saved words" else "Saved \"$term\"")
                                    }
                                },
                                onAnki = {
                                    if (isDup && !allowAnkiDuplicates) {
                                        notifyFeedback("\"$term\" is already in ${ankiDuplicateScope.locationNoun} (long-press to add anyway)")
                                    } else {
                                        val typed = typedUnlisted[term]
                                        if (quickAddAnki && ankiReady && onQuickAddAnki != null) {
                                            runQuickAdd(term, activeLanguage) {
                                                onQuickAddAnki(group, typed?.first.orEmpty(), typed?.second.orEmpty(), activeLanguage)
                                            }
                                        } else {
                                            openAnkiDialog()
                                        }
                                    }
                                },
                                onAnkiLongPress = openAnkiDialog,
                                modifier = Modifier.measureLookupResult(performance, performanceId.takeIf { index == 0 }),
                                ankiDuplicate = isDup,
                                allowAnkiDuplicates = allowAnkiDuplicates,
                                ankiDuplicateScope = ankiDuplicateScope,
                                ankiAdding = ankiAddingTerms[dupKey] == true,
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
                                val title = sense.dictionaryTitle.takeIf { popupSettings.showDictNames }
                                val header = listOfNotNull(title, sense.tags.takeIf { it.isNotBlank() }).joinToString(" · ")
                                val barShape = RoundedCornerShape(6.dp)
                                val labelColor = if (BuildConfig.EREADER_BUILD) palette.text else palette.muted
                                val arrow = if (barOpen) "▾" else "▸"
                                val toggle = { openDictBars[dictBarKey] = !barOpen }
                                if (header.isEmpty()) {
                                    Row(
                                        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = toggle)
                                            .semantics { contentDescription = if (barOpen) "Collapse definitions" else "Expand definitions" },
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        Text(arrow, style = MaterialTheme.typography.labelSmall, color = labelColor)
                                        HorizontalDivider(color = palette.border)
                                    }
                                } else {
                                    Text(
                                        text = "$arrow  $header",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = labelColor,
                                        modifier = Modifier.fillMaxWidth()
                                            .padding(top = 3.dp, bottom = 1.dp)
                                            .clip(barShape)
                                            .let { m ->
                                                if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, barShape)
                                                else m.background(palette.surface.copy(alpha = 0.55f))
                                            }
                                            .clickable(onClick = toggle)
                                            .padding(horizontal = 8.dp, vertical = 3.dp),
                                    )
                                }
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
                                        val chunks = remember(frame, lines, frame.foldVersion) {
                                            if (openFolds.isEmpty()) cachedDefaultGlossChunks(lines)
                                            else chunkGlossLines(visibleGlossLines(lines) { fold, open -> openFolds["$foldKey/$fold"] ?: open })
                                        }
                                        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                            if (loaded != null && lines.isEmpty() && sense.glosses.isNotEmpty()) {
                                                LookupText(
                                                    AnnotatedString(sense.glosses.joinToString("\n") { "• $it" }),
                                                    openNested,
                                                    sourceDictId = sense.dictionaryId,
                                                    allowLatinLookup = hasLatinDicts,
                                                )
                                            }
                                            chunks.forEach { chunk ->
                                                when (chunk) {
                                                    is GlossChunk.PillRow -> GlossPillRow(
                                                        chunk.depth,
                                                        chunk.line,
                                                        chunk.topSpace,
                                                        sourceDictId = sense.dictionaryId,
                                                        allowLatinLookup = hasLatinDicts,
                                                        onLinkTap = openNested,
                                                    )
                                                    is GlossChunk.Batch -> GlossBatchBlock(
                                                        chunk.depth,
                                                        chunk.kind,
                                                        chunk.lines,
                                                        sourceDictId = sense.dictionaryId,
                                                        allowLatinLookup = hasLatinDicts,
                                                        onLinkTap = openNested,
                                                    )
                                                    is GlossChunk.Summary -> {
                                                        val id = "$foldKey/${chunk.line.summary}"
                                                        val open = openFolds[id] ?: chunk.line.open
                                                        GlossLineRow(
                                                            chunk.line,
                                                            open,
                                                            sourceDictId = sense.dictionaryId,
                                                            allowLatinLookup = hasLatinDicts,
                                                            onLinkTap = openNested,
                                                        ) {
                                                            openFolds[id] = !open
                                                            frame.foldVersion++
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else if (sense.lines.isEmpty()) {
                                    if (sense.glosses.isNotEmpty()) {
                                        item(key = "plain-$index-$senseIndex", contentType = "gloss") {
                                            LookupText(
                                                AnnotatedString(sense.glosses.joinToString("\n") { "• $it" }),
                                                openNested,
                                                sourceDictId = sense.dictionaryId,
                                                allowLatinLookup = hasLatinDicts,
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
                                            is GlossChunk.PillRow -> GlossPillRow(
                                                chunk.depth,
                                                chunk.line,
                                                chunk.topSpace,
                                                sourceDictId = sense.dictionaryId,
                                                allowLatinLookup = hasLatinDicts,
                                                onLinkTap = openNested,
                                            )
                                            is GlossChunk.Batch -> GlossBatchBlock(
                                                chunk.depth,
                                                chunk.kind,
                                                chunk.lines,
                                                sourceDictId = sense.dictionaryId,
                                                allowLatinLookup = hasLatinDicts,
                                                onLinkTap = openNested,
                                            )
                                            is GlossChunk.Summary -> {
                                                val id = "$foldKey/${chunk.line.summary}"
                                                val open = openFolds[id] ?: chunk.line.open
                                                GlossLineRow(
                                                    chunk.line,
                                                    open,
                                                    sourceDictId = sense.dictionaryId,
                                                    allowLatinLookup = hasLatinDicts,
                                                    onLinkTap = openNested,
                                                ) {
                                                    openFolds[id] = !open
                                                    frame.foldVersion++
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if (popupSettings.showKanji && group.kanji.isNotEmpty()) {
                            val kanjiBarKey = "kanji-$index"
                            val kanjiOpen = openDictBars[kanjiBarKey] ?: false
                            item(key = "kanji-hdr-$index", contentType = "dictionary") {
                                val arrow = if (kanjiOpen) "▾" else "▸"
                                val barShape = RoundedCornerShape(6.dp)
                                val labelColor = if (BuildConfig.EREADER_BUILD) palette.text else palette.muted
                                Text(
                                    text = "$arrow  Kanji (${group.kanji.map { it.character }.distinct().joinToString("")})",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = labelColor,
                                    modifier = Modifier.fillMaxWidth()
                                        .padding(top = 4.dp, bottom = 2.dp)
                                        .clip(barShape)
                                        .let { m ->
                                            if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, barShape)
                                            else m.background(palette.surface.copy(alpha = 0.55f))
                                        }
                                        .clickable { openDictBars[kanjiBarKey] = !kanjiOpen }
                                        .padding(horizontal = 8.dp, vertical = 4.dp),
                                )
                            }
                            if (kanjiOpen) {
                                items(group.kanji.size, key = { ki -> "kanji-$index-$ki" }, contentType = { "kanji" }) { ki ->
                                    KanjiInfoCard(group.kanji[ki], palette)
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
                                    onPage = changePage,
                                    modifier = Modifier.padding(top = 4.dp),
                                )
                            }
                        }
                    }
                    sample -> {
                        item(key = "sample-title", contentType = "term") {
                            Text(
                                activeSelectedText.take(16), Modifier.measureLookupResult(performance, performanceId),
                                style = MaterialTheme.typography.titleMedium,
                            )
                        }
                        val entries = PreviewWords.filter { it.language == language && activeSelectedText.contains(it.term) }
                        items(entries) { word ->
                            val known = word.id in knownWords
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                LookupText(AnnotatedString("${word.term} · ${word.gloss}"), openNested, Modifier.weight(1f))
                                TextButton(onClick = { onSampleMarkKnown(word, !known) }) { Text(if (known) "Known" else "Mark known") }
                            }
                        }
                        if (entries.isEmpty()) item(key = "sample-empty") { Text("No entry in the sample dictionary", color = palette.muted) }
                    }
                    else -> {
                        item(key = "empty-title", contentType = "term") {
                            val term = activeSelectedText.trim().take(16)
                            val status = remember(term, activeLanguage, vocabVersion) { knowledgeStatus(term, activeLanguage) }
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    term, Modifier.weight(1f).measureLookupResult(performance, performanceId),
                                    style = MaterialTheme.typography.titleMedium,
                                )
                                if (term.isNotEmpty()) {
                                    val named = remember(term, activeLanguage, vocabVersion) { isName(term, activeLanguage) }
                                    val dupKey = ankiTermKey(term, activeLanguage)
                                    val isDup = ankiDuplicates[dupKey] == true
                                    LookupActions(
                                        status = status,
                                        named = named,
                                        onMarkKnown = { onMarkKnown(term, activeLanguage, !status.listedOrStudied) },
                                        onToggleName = { onToggleName(term, activeLanguage) },
                                        onAnki = {
                                            if (isDup && !allowAnkiDuplicates) {
                                                notifyFeedback("\"$term\" is already in ${ankiDuplicateScope.locationNoun} (long-press to add anyway)")
                                            } else if (quickAddAnki && ankiReady && onQuickAddPlainAnki != null) {
                                                runQuickAdd(term, activeLanguage) { onQuickAddPlainAnki(term, activeLanguage) }
                                            } else {
                                                onAnki(term, "")
                                            }
                                        },
                                        onAnkiLongPress = { onAnki(term, "") },
                                        ankiDuplicate = isDup,
                                        allowAnkiDuplicates = allowAnkiDuplicates,
                                        ankiDuplicateScope = ankiDuplicateScope,
                                        ankiAdding = ankiAddingTerms[dupKey] == true,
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
                if (sideDocked) {
                    val originX = coordinates?.positionInWindow()?.x ?: 0f
                    val localTapX = if (!wordX.isNaN()) wordX - originX else Float.NaN
                    val dockLeft = !localTapX.isNaN() && localTapX > constraints.maxWidth * 0.55f
                    val x = if (dockLeft) 0 else (constraints.maxWidth - panel.width).coerceAtLeast(0)
                    val y = ((constraints.maxHeight - panel.height) / 2).coerceAtLeast(0)
                    panel.place(x, y)
                } else {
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

internal fun DictionaryLookupGroup.ankiMeaning(): String = buildString {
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

private fun cachedWordLevelBadges(word: String, langCode: String): List<String> {
    val key = "$langCode:$word"
    levelBadgesCache.get(key)?.let { return it }
    return wordLevelBadgesForLang(word, langCode).also { levelBadgesCache.put(key, it) }
}

private fun cachedPinyinToneSpans(reading: String, headword: String): List<io.github.caocaochan.hanstat.readerbridge.PinyinToneSpan> {
    val key = "$reading\u0000$headword"
    pinyinSpansCache.get(key)?.let { return it }
    return pinyinToneSpans(reading, headword).also { pinyinSpansCache.put(key, it) }
}

@Composable
private fun LookupTerm(
    group: DictionaryLookupGroup,
    language: BookLanguage,
    status: WordKnowledgeStatus,
    named: Boolean,
    info: String?,
    popupSettings: PopupSettings,
    frequencyTitles: List<String>,
    onLookup: ((NestedLookupRequest) -> Unit)?,
    onMarkKnown: () -> Unit,
    onToggleName: () -> Unit,
    saved: Boolean = false,
    onToggleSaveWord: (() -> Unit)? = null,
    onAnki: () -> Unit,
    onAnkiLongPress: () -> Unit,
    modifier: Modifier = Modifier,
    allowLatinLookup: Boolean = true,
    ankiDuplicate: Boolean = false,
    allowAnkiDuplicates: Boolean = false,
    ankiDuplicateScope: AnkiDuplicateScope = AnkiDuplicateScope.Deck,
    ankiAdding: Boolean = false,
) {
    val palette = LocalYedu.current
    val isChinese = language == BookLanguage.Simplified || language == BookLanguage.Traditional
    val levels = remember(group.term, language, popupSettings.showLevels) {
        if (popupSettings.showLevels) cachedWordLevelBadges(group.term, language.dictCode) else emptyList()
    }
    val statusBadge = when (status) {
        WordKnowledgeStatus.ANKI_MATURE -> "Anki Mature"
        WordKnowledgeStatus.ANKI_YOUNG -> "Anki Young"
        WordKnowledgeStatus.ANKI_LEARNING -> "Anki Learning"
        WordKnowledgeStatus.ANKI_NEW -> "Anki New"
        else -> null
    }
    val badgeLine = remember(levels, statusBadge) {
        (levels + listOfNotNull(statusBadge)).joinToString(" · ")
    }
    val frequencyBadges = remember(group.freqs, frequencyTitles, popupSettings.showDictNames, popupSettings.showFreq, popupSettings.harmonicFreq) {
        popupSettings.frequencyBadges(group.freqs, frequencyTitles)
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(1.dp)) {
        // Headword and readings level with the icons; the info lines below use the full width.
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val genderArticle = when {
                    group.gender.isEmpty() -> null
                    language == BookLanguage.German -> when (group.gender) {
                        "m" -> "der"
                        "f" -> "die"
                        "n" -> "das"
                        "mf" -> "der/die"
                        else -> null
                    }
                    language == BookLanguage.French -> when (group.gender) {
                        "m" -> "le"
                        "f" -> "la"
                        "mf" -> "le/la"
                        else -> null
                    }
                    language == BookLanguage.Spanish -> when (group.gender) {
                        "m" -> "el"
                        "f" -> "la"
                        "mf" -> "el/la"
                        else -> null
                    }
                    else -> null
                }
                val genderCol = if (!BuildConfig.EREADER_BUILD && genderArticle != null) {
                    popupSettings.genderColor(group.gender, palette)
                } else {
                    null
                }
                if (genderArticle != null) {
                    val badgeInk = if (popupSettings.genderColors && genderCol != null) genderCol else palette.muted
                    Text(
                        genderArticle,
                        style = MaterialTheme.typography.labelMedium,
                        color = badgeInk,
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(badgeInk.copy(alpha = 0.14f))
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    )
                }
                if (!BuildConfig.EREADER_BUILD && isChinese && popupSettings.toneColorsWord && group.readings.isNotEmpty()) {
                    val coloredWord = remember(group.term, group.readings.first(), palette, popupSettings.customToneColors) {
                        toneColoredHeadword(group.term, group.readings.first(), palette, popupSettings)
                    }
                    LookupText(coloredWord, onLookup, modifier, allowLatinLookup = allowLatinLookup, style = MaterialTheme.typography.titleMedium)
                } else {
                    val pitchHeadwordColor = if (!BuildConfig.EREADER_BUILD && language == BookLanguage.Japanese && popupSettings.pitchColorsWord && group.pitch.isNotEmpty()) {
                        val pr = group.readings.firstOrNull().orEmpty().ifBlank { group.term }
                        val c0 = jaPitchContour(pr, group.pitch.first().coerceIn(0, 255).toUByte())
                        val kind = when {
                            c0.downstep == 0.toUByte() -> "heiban"
                            c0.downstep == 1.toUByte() -> "atamadaka"
                            c0.patternName == "尾高" -> "odaka"
                            else -> "nakadaka"
                        }
                        popupSettings.pitchColor(kind, palette)
                    } else null
                    val headwordColor = pitchHeadwordColor
                        ?: if (popupSettings.genderColorsWord && genderCol != null) genderCol else palette.text
                    LookupText(AnnotatedString(group.term), onLookup, modifier, allowLatinLookup = allowLatinLookup, style = MaterialTheme.typography.titleMedium, color = headwordColor)
                }
                val distinctReadings = group.readings.filterNot { it.equals(group.term, ignoreCase = true) }
                if (distinctReadings.isNotEmpty()) {
                    if (BuildConfig.EREADER_BUILD || !isChinese || !popupSettings.toneColors) {
                        Text(
                            distinctReadings.joinToString(" · "),
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (BuildConfig.EREADER_BUILD || !isChinese) palette.accentText else palette.muted,
                        )
                    } else {
                        val colored = remember(group.term, distinctReadings, palette, popupSettings.customToneColors) {
                            toneColoredReadings(distinctReadings, group.term, palette, popupSettings)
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
                saved = saved,
                onToggleSaveWord = onToggleSaveWord,
                onAnki = onAnki,
                onAnkiLongPress = onAnkiLongPress,
                ankiDuplicate = ankiDuplicate,
                allowAnkiDuplicates = allowAnkiDuplicates,
                ankiDuplicateScope = ankiDuplicateScope,
                ankiAdding = ankiAdding,
            )
        }
        if (group.forms.isNotEmpty()) {
            // The Traditional / Simplified forms, in place of the dictionaries' 【…】 lines and pills.
            LookupText(AnnotatedString(group.forms.joinToString(" · ")), onLookup, allowLatinLookup = allowLatinLookup, style = MaterialTheme.typography.titleSmall, color = palette.muted)
        }
        if (group.trace.isNotEmpty()) {
            Text(group.trace.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = palette.muted)
        }
        if (language == BookLanguage.Japanese && (popupSettings.pitchLine || popupSettings.pitchColors || popupSettings.showPitchAccent) && group.pitch.isNotEmpty()) {
            val pitchReading = group.readings.firstOrNull().orEmpty().ifBlank { group.term }
            PitchAccentBadgeRow(pitchReading, group.pitch, palette, popupSettings)
        }
        if (badgeLine.isNotEmpty() || frequencyBadges.isNotEmpty()) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(5.dp),
                verticalArrangement = Arrangement.spacedBy(3.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                if (badgeLine.isNotEmpty()) {
                    Text(badgeLine, style = MaterialTheme.typography.labelSmall, color = palette.tealText)
                }
                for ((label, slot) in frequencyBadges) {
                    val shape = RoundedCornerShape(6.dp)
                    val (tint, ink) = remember(palette, slot) {
                        if (BuildConfig.EREADER_BUILD) palette.border to palette.text
                        else palette.frequencyBadgeColors(slot)
                    }
                    Text(
                        label,
                        style = MaterialTheme.typography.labelSmall,
                        color = ink,
                        modifier = Modifier.then(
                            if (BuildConfig.EREADER_BUILD) Modifier.border(1.dp, tint, shape)
                            else Modifier.background(tint.copy(alpha = if (palette.dark) 0.16f else 0.12f), shape)
                                .border(1.dp, tint.copy(alpha = if (palette.dark) 0.32f else 0.26f), shape),
                        ).padding(horizontal = 7.dp, vertical = 2.dp),
                    )
                }
            }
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

/**
 * Whether the popup's Anki add action should treat the word as already present in the configured
 * card destination. Driven solely by [ankiDuplicate] (scoped by the destination profile's
 * [AnkiDuplicateScope]) so a card in another scanned deck (e.g. a New card in a premade deck)
 * never blocks mining into the destination deck.
 */
internal fun isWordInAnki(status: WordKnowledgeStatus, ankiDuplicate: Boolean): Boolean = ankiDuplicate

internal fun isWordAnkiStudied(status: WordKnowledgeStatus): Boolean =
    status == WordKnowledgeStatus.ANKI_YOUNG || status == WordKnowledgeStatus.ANKI_MATURE

/** Known, name and Anki actions matching desktop: non-interactive Anki badge for Young/Mature, short tap adds to Anki immediately, long tap opens the customizable card dialog (including force-adding duplicates). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun LookupActions(
    status: WordKnowledgeStatus,
    named: Boolean,
    onMarkKnown: () -> Unit,
    onToggleName: () -> Unit,
    saved: Boolean = false,
    onToggleSaveWord: (() -> Unit)? = null,
    onAnki: () -> Unit,
    onAnkiLongPress: () -> Unit = onAnki,
    ankiDuplicate: Boolean = false,
    allowAnkiDuplicates: Boolean = false,
    ankiDuplicateScope: AnkiDuplicateScope = AnkiDuplicateScope.Deck,
    ankiAdding: Boolean = false,
) {
    val palette = LocalYedu.current
    val haptics = LocalHapticFeedback.current
    val ankiStudied = isWordAnkiStudied(status)
    val inAnki = isWordInAnki(status, ankiDuplicate)
    val dupBlocked = inAnki && !allowAnkiDuplicates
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
        if (onToggleSaveWord != null) {
            GlyphToggle(Glyph.Bookmark, saved, if (saved) "Saved word (tap to remove)" else "Save word", size, onToggleSaveWord)
        }
        Box(
            modifier = size
                .clip(CircleShape)
                .combinedClickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = if (BuildConfig.EREADER_BUILD) null else ripple(bounded = true),
                    enabled = !ankiAdding,
                    role = Role.Button,
                    onClickLabel = if (dupBlocked) "Already in ${ankiDuplicateScope.locationNoun}" else "Add to Anki",
                    onClick = onAnki,
                    onLongClickLabel = "Customize Anki card",
                    onLongClick = {
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        onAnkiLongPress()
                    },
                )
                .semantics {
                    contentDescription = when {
                        ankiAdding -> "Adding to Anki"
                        dupBlocked -> "Already in ${ankiDuplicateScope.locationNoun}"
                        inAnki -> "Already in ${ankiDuplicateScope.locationNoun}, tap to add another"
                        else -> "Add to Anki"
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            Symbol(
                if (dupBlocked) Glyph.Check else Glyph.Add,
                when {
                    ankiAdding -> palette.muted.copy(alpha = 0.7f)
                    dupBlocked -> palette.muted.copy(alpha = 0.55f)
                    inAnki -> palette.tealText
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

@Composable
private fun PitchAccentBadgeRow(
    reading: String,
    positions: List<Int>,
    palette: YeduPalette,
    popupSettings: PopupSettings = PopupSettings(),
) {
    val contours = remember(reading, positions) {
        positions.distinct().take(4).map { pos ->
            jaPitchContour(reading, pos.coerceIn(0, 255).toUByte())
        }
    }
    if (contours.isEmpty()) return
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        contours.forEach { contour ->
            val kind = when {
                contour.downstep == 0.toUByte() -> "heiban"
                contour.downstep == 1.toUByte() -> "atamadaka"
                contour.patternName == "尾高" -> "odaka"
                else -> "nakadaka"
            }
            val accentColor = when {
                BuildConfig.EREADER_BUILD || !popupSettings.pitchColors -> palette.muted
                else -> popupSettings.pitchColor(kind, palette)
            }
            val shape = RoundedCornerShape(6.dp)
            Row(
                modifier = Modifier
                    .clip(shape)
                    .let { m ->
                        if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, shape)
                        else m.background(accentColor.copy(alpha = if (palette.dark) 0.14f else 0.10f))
                            .border(1.dp, accentColor.copy(alpha = if (palette.dark) 0.34f else 0.28f), shape)
                    }
                    .padding(horizontal = 7.dp, vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                if (contour.morae.isNotEmpty()) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        contour.morae.forEachIndexed { idx, mora ->
                            val isHigh = contour.high.getOrElse(idx) { false }
                            val dropsAfter = contour.downstep.toInt() == idx + 1
                            Text(
                                text = mora,
                                style = MaterialTheme.typography.labelMedium,
                                color = if (!BuildConfig.EREADER_BUILD && popupSettings.pitchColors) accentColor else palette.text,
                                modifier = Modifier
                                    .drawBehind {
                                        if (!popupSettings.pitchLine) return@drawBehind
                                        val stroke = 1.5.dp.toPx()
                                        if (isHigh) {
                                            drawLine(
                                                color = accentColor,
                                                start = Offset(0f, 1.dp.toPx()),
                                                end = Offset(size.width, 1.dp.toPx()),
                                                strokeWidth = stroke,
                                            )
                                        }
                                        if (dropsAfter) {
                                            drawLine(
                                                color = accentColor,
                                                start = Offset(size.width - stroke / 2f, 1.dp.toPx()),
                                                end = Offset(size.width - stroke / 2f, size.height * 0.55f),
                                                strokeWidth = stroke,
                                            )
                                        }
                                    }
                                    .padding(top = 2.dp, end = if (dropsAfter) 2.dp else 0.dp),
                            )
                        }
                    }
                }
                Text(
                    text = "[${contour.downstep}] ${contour.patternName}".trim(),
                    style = MaterialTheme.typography.labelSmall,
                    color = accentColor,
                )
            }
        }
    }
}

@Composable
private fun KanjiInfoCard(entry: DictionaryKanjiEntry, palette: YeduPalette) {
    val shape = RoundedCornerShape(8.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 2.dp)
            .clip(shape)
            .let { m ->
                if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, shape)
                else m.background(palette.surface.copy(alpha = 0.45f))
            }
            .padding(horizontal = 10.dp, vertical = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Text(
            text = entry.character,
            style = MaterialTheme.typography.headlineSmall,
            color = palette.text,
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            if (entry.onyomi.isNotEmpty()) {
                Text(
                    text = "音  ${entry.onyomi.joinToString("・")}",
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.accentText,
                )
            }
            if (entry.kunyomi.isNotEmpty()) {
                Text(
                    text = "訓  ${entry.kunyomi.joinToString("・")}",
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.tealText,
                )
            }
            if (entry.meanings.isNotEmpty()) {
                Text(
                    text = entry.meanings.joinToString("; "),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.text,
                )
            }
            val meta = (entry.stats + entry.tags).filter { it.isNotBlank() }.take(5)
            if (meta.isNotEmpty()) {
                Text(
                    text = meta.joinToString(" · "),
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.muted,
                )
            }
        }
    }
}
