package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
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
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.KoGrammarExplanation
import io.github.caocaochan.hanstat.readerbridge.explainKoreanGrammarOffline
import io.github.caocaochan.hanstat.readerbridge.pinyinToneSpans
import io.github.caocaochan.hanstat.readerbridge.wordLevelBadgesForLang
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.foundation.text.selection.DisableSelection

/** Every form of a known word is known ([VocabularyState.matchWordForms]). */
internal val LocalMatchWordForms = androidx.compose.runtime.staticCompositionLocalOf { true }

internal const val MAX_NESTED_LOOKUP_DEPTH = 3

/** Short e-reader lookups lay out whole for exact pages; entries with many unloaded deferred senses stay lazy. */
private const val MAX_WHOLE_DEFERRED_SENSES = 8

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
    val scrollState = ScrollState(0)
    var lazyOnly by mutableStateOf(false)
    val openFolds = mutableStateMapOf<String, Boolean>()
    var foldVersion by mutableIntStateOf(0)
    val openDictBars = mutableStateMapOf<String, Boolean>()
    val deferredLoaded = mutableStateMapOf<String, List<GlossLine>>()
    val openGrammar = mutableStateMapOf<Int, Boolean>()
    val grammarCache = mutableStateMapOf<Int, KoGrammarExplanation>()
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
    onQuickAddAnki: (suspend (DictionaryLookupGroup, String, String, BookLanguage, preview: Boolean) -> AnkiAddResult)? = null,
    onQuickAddPlainAnki: (suspend (String, BookLanguage, preview: Boolean) -> AnkiAddResult)? = null,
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
    /** On-demand Korean conjugation & grammar breakdown (curated offline notes + live KRDICT/STDICT excerpts). */
    onExplainKoreanGrammar: (suspend (String, String, List<String>) -> KoGrammarExplanation)? = null,
    /** Synthesize or load a cached audio clip for pronouncing a popup word with the active Read Aloud voice. */
    onSpeakWord: (suspend (String, BookLanguage) -> java.io.File?)? = null,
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
        activeGroups?.let {
            val sorted = popupSettings.applyFreqSort(it, dictionaries)
            if (BuildConfig.EREADER_BUILD) eInkLookupGroups(sorted) else sorted
        }
    }
    val sections = remember(orderedGroups) {
        orderedGroups?.map { lookupSections(it, BuildConfig.EREADER_BUILD) }.orEmpty()
    }
    val hasLatinDicts = remember(dictionaries) {
        dictionaries.any {
            it.enabled && it.termCount > 0 && it.effectiveLanguage in setOf("English", "German", "French", "Spanish", "Indonesian")
        }
    }
    val frequencyTitles = remember(dictionaries) {
        dictionaries.filter { it.enabled && it.freqCount > 0 && !it.isPronunciationDict }.map { it.title }
    }
    val windowSize = LocalWindowSizeClass.current
    val motion = LocalYeduMotion.current
    val sideDocked = windowSize.isExpanded
    val panelSize = remember(ctx) { LookupPanelSize.of(ctx) }
    val panelShare = panelSize.share(sideDocked)
    val maxShare = panelShare ?: if (BuildConfig.EREADER_BUILD && !sideDocked) 0.47f else null
    val baseDensity = LocalDensity.current
    val resize = remember(root, sideDocked) {
        val approxAtStart = if (sideDocked) {
            !wordX.isNaN() && wordX > with(baseDensity) { windowSize.widthDp.toPx() } * 0.55f
        } else {
            val winH = with(baseDensity) { windowSize.heightDp.toPx() }
            val estSpan = with(baseDensity) { lookupPanelHeight(windowSize.heightDp.value, maxShare).dp.toPx() }
            val gapPx = with(baseDensity) { 6.dp.toPx() }
            wordSpan?.takeIf { !it.start.isNaN() && !it.endInclusive.isNaN() }?.let { word ->
                val estBottom = winH - estSpan
                when {
                    word.endInclusive + gapPx <= estBottom -> false
                    word.start - gapPx >= estSpan -> true
                    else -> word.start + word.endInclusive > winH
                }
            } ?: false
        }
        LookupResize(initialAtStart = approxAtStart)
    }
    val selection = rememberLookupSelection()
    val popupDensity = remember(baseDensity, popupSettings.popupFontSizeSp) {
        if (popupSettings.popupFontSizeSp == null) baseDensity
        else Density(baseDensity.density, baseDensity.fontScale * popupSettings.fontScale)
    }
    val goBack: () -> Unit = {
        if (!selection.end()) {
            if (nestedStack.isEmpty()) onDismiss() else nestedStack.removeAt(nestedStack.lastIndex)
        }
    }
    LaunchedEffect(frame, visible) { selection.end() }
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
    fun notifyFeedback(message: String, isError: Boolean = false, openAnki: Boolean = false) {
        if (!BuildConfig.EREADER_BUILD) {
            haptics.performHapticFeedback(if (isError) HapticFeedbackType.Reject else HapticFeedbackType.Confirm)
        }
        if (snackbarHost != null) {
            sheetScope.launch {
                snackbarHost.currentSnackbarData?.dismiss()
                val result = snackbarHost.showSnackbar(
                    message = message,
                    actionLabel = if (openAnki) "Open AnkiDroid" else null,
                    duration = if (isError) SnackbarDuration.Long else SnackbarDuration.Short,
                )
                if (result == SnackbarResult.ActionPerformed) openAnkiDroid(sheetContext)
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
    var speakingKey by remember { mutableStateOf<String?>(null) }
    var speakJob by remember { mutableStateOf<kotlinx.coroutines.Job?>(null) }
    var wordPlayer by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    fun stopSpeakingWord() {
        speakJob?.cancel()
        speakJob = null
        wordPlayer?.let { mp ->
            runCatching { mp.stop() }
            runCatching { mp.release() }
        }
        wordPlayer = null
        speakingKey = null
        ReadAloudEngine.resumeAfterWordAudio()
    }
    LaunchedEffect(visible) {
        if (!visible) stopSpeakingWord()
    }
    DisposableEffect(Unit) {
        onDispose { stopSpeakingWord() }
    }
    fun speakWord(key: String, text: String, lang: BookLanguage) {
        val synth = onSpeakWord ?: return
        val clean = text.trim()
        if (clean.isEmpty()) return
        stopSpeakingWord()
        speakingKey = key
        speakJob = sheetScope.launch {
            val file = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                runCatching { synth(clean, lang) }.getOrNull()
            }
            if (speakingKey != key) return@launch
            if (file == null || !file.isFile || file.length() == 0L) {
                speakingKey = null
                notifyFeedback("No Read aloud voice is available for ${lang.label}.", isError = true)
                return@launch
            }
            ReadAloudEngine.pauseForWordAudio()
            val mp = android.media.MediaPlayer()
            runCatching {
                mp.setAudioAttributes(
                    android.media.AudioAttributes.Builder()
                        .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                        .setContentType(android.media.AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                mp.setDataSource(file.absolutePath)
                mp.setOnCompletionListener { player ->
                    runCatching { player.release() }
                    if (wordPlayer === player) wordPlayer = null
                    if (speakingKey == key) speakingKey = null
                    ReadAloudEngine.resumeAfterWordAudio()
                }
                mp.setOnErrorListener { player, _, _ ->
                    runCatching { player.release() }
                    if (wordPlayer === player) wordPlayer = null
                    if (speakingKey == key) speakingKey = null
                    ReadAloudEngine.resumeAfterWordAudio()
                    notifyFeedback("Could not play pronunciation.", isError = true)
                    true
                }
                mp.prepare()
                wordPlayer = mp
                mp.start()
            }.onFailure {
                runCatching { mp.release() }
                if (wordPlayer === mp) wordPlayer = null
                if (speakingKey == key) speakingKey = null
                ReadAloudEngine.resumeAfterWordAudio()
                notifyFeedback("Could not play pronunciation.", isError = true)
            }
        }
    }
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
                    AnkiAddResult.Waiting -> {
                        notifyFeedback("$ANKI_NOT_ANSWERING. \"$term\" waits until it does.", isError = true, openAnki = true)
                    }
                    is AnkiAddResult.Failed -> {
                        notifyFeedback(res.message, isError = true, openAnki = res.openAnki)
                    }
                    AnkiAddResult.Settled -> {}
                }
            } finally {
                ankiAddingTerms.remove(key)
            }
        }
    }
    val windowSpan = (if (sideDocked) windowSize.widthDp else windowSize.heightDp).value
    val saveSize: (Float) -> Unit = { px -> panelSize.save(sideDocked, (px / baseDensity.density / windowSpan).coerceIn(0.01f, 0.99f)) }
    val stopResize: suspend (Float) -> Unit = { velocity ->
        val size = with(baseDensity) { resize.stop(velocity, 56.dp.toPx(), 1500.dp.toPx(), motion.enabled) { saveSize(it) } }
        if (!size) onDismiss()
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
    val openNested: ((NestedLookupRequest) -> Unit)? = if (popupSettings.shows("nested") && onNestedLookup != null && nestedStack.size < MAX_NESTED_LOOKUP_DEPTH) {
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
    if (popupSettings.shows("card") && visible && ankiReady && checkAnkiDuplicate != null && !orderedGroups.isNullOrEmpty()) {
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
    // Flashcards of 夜读, unless new cards of this language go to Anki only.
    val cards = LocalCardMaker.current?.takeIf { onQuickAddAnki != null && it.goes(activeLanguage) != Goes.Anki }
    if (popupSettings.shows("card") && visible && cards != null) {
        LaunchedEffect(orderedGroups, activeLanguage, cards.turn, activeSelectedText) {
            val groups = orderedGroups ?: return@LaunchedEffect
            cards.look(activeLanguage, groups.map { listOf(it.term, it.written).distinct() }.ifEmpty { listOf(listOf(activeSelectedText.trim().take(16))) })
        }
    }
    // Hidden, it stays composed, but the page buttons are not for it.
    val visibleNow = rememberUpdatedState(visible)
    val shownNow = remember { { visibleNow.value } }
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
                .clickable(interactionSource = null, indication = null) { if (!selection.end()) onDismiss() },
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
                    LocalPagerShown provides shownNow,
                ) {
                val eink = LocalEInkSettings.current
                val lookupPageSize = 2
                val totalLookupGroups = orderedGroups?.size ?: 0
                val totalLookupPages = if (!BuildConfig.EREADER_BUILD && eink.paginatedLists && totalLookupGroups > lookupPageSize) {
                    (totalLookupGroups + lookupPageSize - 1) / lookupPageSize
                } else {
                    1
                }
                val safeLookupPage = frame.page.coerceIn(0, (totalLookupPages - 1).coerceAtLeast(0))
                val changePage: (Int) -> Unit = {
                    frame.page = it
                    listState.requestScrollToItem(0)
                }
                val panelShape = RoundedCornerShape(if (BuildConfig.EREADER_BUILD) 14.dp else 16.dp)
                Surface(
                    Modifier
                        .graphicsLayer {
                            if (sideDocked) translationX = resize.offset() else translationY = resize.offset()
                        }
                        .border(if (BuildConfig.EREADER_BUILD) 1.5.dp else 1.dp, palette.border, panelShape)
                        .semantics { if (visible) paneTitle = "Dictionary" },
                    shape = panelShape,
                    color = palette.base,
                    contentColor = palette.text,
                    shadowElevation = 0.dp,
                ) {
                    Column {
                        val einkPopup = BuildConfig.EREADER_BUILD
                        val resizeEnabled = popupSettings.shows("resize")
                        if (!einkPopup || nestedStack.isNotEmpty()) LookupStrip(
                            settings = popupSettings,
                            playback = playback,
                            onTools = onTools,
                            backTo = when (nestedStack.size) {
                                0 -> null
                                1 -> groups?.firstOrNull()?.term ?: selectedText.take(10)
                                else -> nestedStack[nestedStack.lastIndex - 1].let { it.groups?.firstOrNull()?.term ?: it.query.take(10) }
                            },
                            depth = "${nestedStack.size}/$MAX_NESTED_LOOKUP_DEPTH",
                            onBack = goBack,
                            modifier = if (resizeEnabled) Modifier.resizesLookup(resize, sideDocked, stopResize) else Modifier,
                        ) else if (!sideDocked && resizeEnabled) Spacer(Modifier.height(LOOKUP_MARK_IN))
                        val pagedFooter = einkPopup && einkPaged()
                        if (pagedFooter && !frame.lazyOnly && orderedGroups != null) {
                            val fold = popupSettings.shows("fold")
                            val groupStart = if (totalLookupPages > 1) safeLookupPage * lookupPageSize else 0
                            val groupEnd = if (totalLookupPages > 1) {
                                (groupStart + lookupPageSize).coerceAtMost(orderedGroups.size)
                            } else {
                                orderedGroups.size
                            }
                            var deferredOpen = 0
                            for (index in groupStart until groupEnd) {
                                sections[index].forEachIndexed { sectionIndex, section ->
                                    val first = section.senses.first().value
                                    val dictBarKey = "$index/$sectionIndex"
                                    val defaultOpen = sectionIndex < 3 && first.dictionaryId !in popupSettings.collapsedDictIds
                                    val barOpen = !fold || (openDictBars[dictBarKey] ?: defaultOpen)
                                    if (barOpen) {
                                        for ((senseIndex, sense) in section.senses) {
                                            if (sense.lines.isEmpty() && sense.loadLines != null && deferredLoaded["$index/$senseIndex"] == null) {
                                                deferredOpen++
                                            }
                                        }
                                    }
                                }
                            }
                            if (deferredOpen > MAX_WHOLE_DEFERRED_SENSES) frame.lazyOnly = true
                        }
                        LookupSelectable(selection, Modifier.weight(1f, fill = false)) {
            PagedLazyColumn(
                Modifier.fillMaxWidth(),
                state = listState,
                scrollState = if (pagedFooter && !frame.lazyOnly) frame.scrollState else null,
                footer = if (!pagedFooter) null else { pager ->
                    EInkLookupFooter(pager, playback, onTools, popupSettings)
                },
                contentPadding = if (einkPopup) PaddingValues(start = 18.dp, end = 18.dp, bottom = 10.dp, top = 2.dp)
                    else PaddingValues(start = 14.dp, end = 14.dp, bottom = 10.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                when {
                    orderedGroups == null -> if (visible) item(key = "loading", contentType = "loading") { PopupText("Looking up…", color = palette.muted) }
                    orderedGroups.isNotEmpty() -> {
                        val groupStart = if (totalLookupPages > 1) safeLookupPage * lookupPageSize else 0
                        val groupEnd = if (totalLookupPages > 1) {
                            (groupStart + lookupPageSize).coerceAtMost(orderedGroups.size)
                        } else {
                            orderedGroups.size
                        }
                        for (index in groupStart until groupEnd) {
                            val group = orderedGroups[index]
                            val infoInBar = einkPopup && group.senses.isNotEmpty()
                            item(key = "term-$index", contentType = "term") {
                            val term = group.term
                            val word = group.vocabWord
                            val knownWord = group.knownWord(LocalMatchWordForms.current)
                            val status = remember(knownWord, activeLanguage, vocabVersion) { knowledgeStatus(knownWord, activeLanguage) }
                            val named = remember(group.written, activeLanguage, vocabVersion) { isName(group.written, activeLanguage) }
                            val saved = remember(word, term, savedWordsVersion) { isWordSaved(word) || isWordSaved(term) }
                            val info = if (infoInBar) null else remember(word, activeLanguage, wordInfoVersion) { wordInfo(word, activeLanguage) }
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
                            val note = cards?.note(activeLanguage, term)
                            val showKoGrammar = popupSettings.shows("grammar") && activeLanguage == BookLanguage.Korean && group.trace.isNotEmpty()
                            val grammarOpen = showKoGrammar && frame.openGrammar[index] == true
                            val toggleGrammar: (() -> Unit)? = if (!showKoGrammar) null else {
                                {
                                    val nextOpen = !grammarOpen
                                    frame.openGrammar[index] = nextOpen
                                    if (nextOpen && frame.grammarCache[index] == null) {
                                        val surface = group.written.ifBlank { group.term }
                                        val headword = group.term
                                        val trace = group.trace
                                        sheetScope.launch {
                                            val explained = runCatching {
                                                onExplainKoreanGrammar?.invoke(surface, headword, trace)
                                                    ?: explainKoreanGrammarOffline(surface, headword, trace)
                                            }.getOrElse {
                                                explainKoreanGrammarOffline(surface, headword, trace)
                                            }
                                            frame.grammarCache[index] = explained
                                        }
                                    }
                                }
                            }
                            val spokenText = lookupSpokenText(group, activeLanguage)
                            val speakKey = "term-$index-${activeLanguage.name}-$spokenText"
                            LookupTerm(
                                group, activeLanguage, status, named, info, popupSettings, frequencyTitles, openNested,
                                allowLatinLookup = hasLatinDicts,
                                speaking = speakingKey == speakKey,
                                onSpeak = onSpeakWord?.takeIf { spokenText.isNotEmpty() }?.let {
                                    { speakWord(speakKey, spokenText, activeLanguage) }
                                },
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
                                    if (cards != null) {
                                        val typed = typedUnlisted[term]
                                        if (note != null) cards.edit(note)
                                        else runQuickAdd(term, activeLanguage) {
                                            onQuickAddAnki!!(group, typed?.first.orEmpty(), typed?.second.orEmpty(), activeLanguage, false)
                                        }
                                    } else if (isDup && !allowAnkiDuplicates) {
                                        notifyFeedback("\"$term\" is already in ${ankiDuplicateScope.locationNoun} (long-press to add anyway)")
                                    } else {
                                        val typed = typedUnlisted[term]
                                        if (quickAddAnki && ankiReady && onQuickAddAnki != null) {
                                            runQuickAdd(term, activeLanguage) {
                                                onQuickAddAnki(group, typed?.first.orEmpty(), typed?.second.orEmpty(), activeLanguage, false)
                                            }
                                        } else {
                                            openAnkiDialog()
                                        }
                                    }
                                },
                                onAnkiLongPress = {
                                    if (cards == null) openAnkiDialog()
                                    else runQuickAdd(term, activeLanguage) {
                                        val typed = typedUnlisted[term]
                                        onQuickAddAnki!!(group, typed?.first.orEmpty(), typed?.second.orEmpty(), activeLanguage, true)
                                    }
                                },
                                onHistory = onWordHistory?.let { open -> { open(activeLanguage, word) } },
                                modifier = Modifier.measureLookupResult(performance, performanceId.takeIf { index == 0 }),
                                ankiDuplicate = if (cards != null) note != null else isDup,
                                allowAnkiDuplicates = cards == null && allowAnkiDuplicates,
                                ownCards = cards != null,
                                ankiDuplicateScope = ankiDuplicateScope,
                                ankiAdding = ankiAddingTerms[dupKey] == true,
                                koreanGrammarOpen = grammarOpen,
                                onToggleKoreanGrammar = toggleGrammar,
                            )
                        }
                        if (popupSettings.shows("grammar") && activeLanguage == BookLanguage.Korean && group.trace.isNotEmpty() && frame.openGrammar[index] == true) {
                            item(key = "ko-grammar-$index", contentType = "grammar") {
                                KoreanGrammarCard(
                                    explanation = frame.grammarCache[index],
                                    palette = palette,
                                    onClose = { frame.openGrammar[index] = false },
                                    onOpenEnding = openNested?.let { open ->
                                        { query ->
                                            open(NestedLookupRequest(text = query, isExplicitLink = true))
                                        }
                                    },
                                )
                            }
                        }
                        if (group.unlisted && popupSettings.shows("fields")) {
                            item(key = "unlisted-$index", contentType = "unlisted") { UnlistedFields(group.term) }
                        }
                        val fold = popupSettings.shows("fold")
                        val labels = einkPopup && popupSettings.shows("reading") && group.readings.distinct().size > 1
                        sections[index].forEachIndexed { sectionIndex, section ->
                            val first = section.senses.first().value
                            val dictBarKey = "$index/$sectionIndex"
                            val defaultOpen = sectionIndex < 3 && first.dictionaryId !in popupSettings.collapsedDictIds
                            val barOpen = !fold || (openDictBars[dictBarKey] ?: defaultOpen)
                            val title = first.dictionaryTitle.takeIf { popupSettings.showDictNames }
                            val tags = first.tags.takeIf { popupSettings.shows("tags") && section.senses.size == 1 && it.isNotBlank() }
                            val header = listOfNotNull(title, tags).joinToString(" · ")
                            if (einkPopup && sectionIndex > 0 && popupSettings.shows("dividers")) {
                                item(key = "rule-$dictBarKey", contentType = "divider") { LookupDivider() }
                            }
                            if (fold || header.isNotEmpty() || (infoInBar && sectionIndex == 0)) {
                                item(key = "dict-$dictBarKey", contentType = "dictionary") {
                                    val toggle = { openDictBars[dictBarKey] = !barOpen }
                                    if (einkPopup) {
                                        val info = if (sectionIndex != 0) null else remember(group.vocabWord, activeLanguage, wordInfoVersion) {
                                            wordInfo(group.vocabWord, activeLanguage)
                                        }
                                        EInkDictionaryBar(header, info, barOpen, fold, if (barOpen) 0 else section.senseCount(), toggle)
                                    } else if (!fold) {
                                        PopupText(header, style = MaterialTheme.typography.labelSmall, color = palette.muted)
                                    } else if (header.isEmpty()) {
                                        Row(
                                            Modifier.fillMaxWidth().clickable(role = Role.Button) { if (!selection.end()) toggle() }
                                                .semantics { contentDescription = if (barOpen) "Collapse definitions" else "Expand definitions" },
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        ) {
                                            Symbol(if (barOpen) Glyph.Expand else Glyph.Next, palette.muted, 14)
                                            if (popupSettings.shows("dividers")) HorizontalDivider(color = palette.border)
                                        }
                                    } else LookupBar(header, barOpen, palette.muted, toggle)
                                }
                            }
                            if (barOpen) section.senses.forEachIndexed { position, (senseIndex, sense) ->
                                val label = sense.reading.takeIf { labels && it.isNotBlank() }
                                val newReading = position == 0 || section.senses[position - 1].value.reading != sense.reading
                                if (section.senses.size > 1 && popupSettings.shows("tags") && sense.tags.isNotBlank()) {
                                    item(key = "tags-$index-$senseIndex", contentType = "tags") {
                                        PopupText(sense.tags, style = MaterialTheme.typography.labelSmall, color = palette.muted)
                                    }
                                }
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
                                        val lines = remember(loaded, popupSettings.hiddenControls) {
                                            popupSettings.visibleGloss(loaded.orEmpty())
                                        }
                                        val chunks = remember(frame, lines, frame.foldVersion) {
                                            if (openFolds.isEmpty()) cachedDefaultGlossChunks(lines)
                                            else chunkGlossLines(visibleGlossLines(lines) { fold, open -> openFolds["$foldKey/$fold"] ?: open }, all = lines)
                                        }
                                        ReadingColumn(label, newReading) {
                                            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                                if (loaded != null && loaded.isEmpty() && sense.glosses.isNotEmpty()) {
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
                                                            chunk.place,
                                                            chunk.line,
                                                            chunk.topSpace,
                                                            sourceDictId = sense.dictionaryId,
                                                            allowLatinLookup = hasLatinDicts,
                                                            onLinkTap = openNested,
                                                        )
                                                        is GlossChunk.Batch -> GlossBatchBlock(
                                                            chunk.place,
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
                                                                chunk.place,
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
                                } else if (sense.lines.isEmpty()) {
                                    if (sense.glosses.isNotEmpty()) {
                                        item(key = "plain-$index-$senseIndex", contentType = "gloss") {
                                            ReadingColumn(label, newReading) {
                                                LookupText(
                                                    AnnotatedString(sense.glosses.joinToString("\n") { "• $it" }),
                                                    openNested,
                                                    sourceDictId = sense.dictionaryId,
                                                    allowLatinLookup = hasLatinDicts,
                                                )
                                            }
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
                                    val all = popupSettings.visibleGloss(loadedFoldLines ?: sense.lines)
                                    val chunks = if (!foldExpanded) {
                                        cachedDefaultGlossChunks(all)
                                    } else {
                                        chunkGlossLines(visibleGlossLines(all) { fold, open -> openFolds["$foldKey/$fold"] ?: open }, all = all)
                                    }
                                    items(chunks.size, key = { cIdx -> "gloss-$foldKey-$cIdx" }, contentType = { "gloss" }) { cIdx ->
                                        ReadingColumn(label, newReading && cIdx == 0) {
                                            when (val chunk = chunks[cIdx]) {
                                                is GlossChunk.PillRow -> GlossPillRow(
                                                    chunk.place,
                                                    chunk.line,
                                                    chunk.topSpace,
                                                    sourceDictId = sense.dictionaryId,
                                                    allowLatinLookup = hasLatinDicts,
                                                    onLinkTap = openNested,
                                                )
                                                is GlossChunk.Batch -> GlossBatchBlock(
                                                    chunk.place,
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
                                                        chunk.place,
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
                        }
                        if (popupSettings.showKanji && group.kanji.isNotEmpty()) {
                            val kanjiBarKey = "kanji-$index"
                            val kanjiOpen = !fold || (openDictBars[kanjiBarKey] ?: false)
                            item(key = "kanji-hdr-$index", contentType = "dictionary") {
                                if (!fold) PopupText("Kanji", style = MaterialTheme.typography.labelSmall) else LookupBar(
                                    "Kanji (${group.kanji.map { it.character }.distinct().joinToString("")})", kanjiOpen,
                                    if (BuildConfig.EREADER_BUILD) palette.text else palette.muted,
                                ) { openDictBars[kanjiBarKey] = !kanjiOpen }
                            }
                            if (kanjiOpen) {
                                items(group.kanji.size, key = { ki -> "kanji-$index-$ki" }, contentType = { "kanji" }) { ki ->
                                    KanjiInfoCard(group.kanji[ki], palette)
                                }
                            }
                        }
                        if (popupSettings.shows("dividers") && index < groupEnd - 1) item(key = "divider-$index", contentType = "divider") {
                                    LookupDivider()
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
                            val sampleTerm = activeSelectedText.trim().take(16)
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                LookupHeadword(
                                    AnnotatedString(sampleTerm),
                                    Modifier.weight(1f, fill = false).measureLookupResult(performance, performanceId),
                                )
                                if (popupSettings.shows("speak") && onSpeakWord != null && sampleTerm.isNotEmpty()) {
                                    val speakKey = "sample-${activeLanguage.name}-$sampleTerm"
                                    LookupIcon(
                                        Glyph.Sound,
                                        "Pronounce word",
                                        onClick = { speakWord(speakKey, sampleTerm, activeLanguage) },
                                        on = speakingKey == speakKey,
                                    )
                                }
                            }
                        }
                        val entries = PreviewWords.filter { it.language == language && activeSelectedText.contains(it.term) }
                        items(entries) { word ->
                            val known = word.id in knownWords
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                LookupText(AnnotatedString("${word.term} · ${word.gloss}"), openNested, Modifier.weight(1f))
                                if (popupSettings.shows("known")) TextButton(onClick = { onSampleMarkKnown(word, !known) }) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                                        Symbol(Glyph.KnownWord, if (known) palette.green else palette.accentText, 16, filled = known)
                                        Text(if (known) "Known" else "Mark known")
                                    }
                                }
                            }
                        }
                        if (entries.isEmpty()) item(key = "sample-empty") { PopupText("No entry in the sample dictionary", color = palette.muted) }
                    }
                    else -> {
                        item(key = "empty-title", contentType = "term") {
                            val term = activeSelectedText.trim().take(16)
                            val status = remember(term, activeLanguage, vocabVersion) { knowledgeStatus(term, activeLanguage) }
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Row(
                                    Modifier.weight(1f),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(2.dp),
                                ) {
                                    LookupHeadword(
                                        AnnotatedString(term),
                                        Modifier.weight(1f, fill = false).measureLookupResult(performance, performanceId),
                                    )
                                    if (popupSettings.shows("speak") && onSpeakWord != null && term.isNotEmpty()) {
                                        val speakKey = "empty-${activeLanguage.name}-$term"
                                        LookupIcon(
                                            Glyph.Sound,
                                            "Pronounce word",
                                            onClick = { speakWord(speakKey, term, activeLanguage) },
                                            on = speakingKey == speakKey,
                                        )
                                    }
                                }
                                if (term.isNotEmpty()) {
                                    val named = remember(term, activeLanguage, vocabVersion) { isName(term, activeLanguage) }
                                    val dupKey = ankiTermKey(term, activeLanguage)
                                    val isDup = ankiDuplicates[dupKey] == true
                                    val note = cards?.note(activeLanguage, term)
                                    LookupActions(
                                        settings = popupSettings,
                                        status = status,
                                        named = named,
                                        onMarkKnown = { onMarkKnown(term, activeLanguage, !status.listedOrStudied) },
                                        onToggleName = { onToggleName(term, activeLanguage) },
                                        onAnki = {
                                            if (cards != null) {
                                                if (note != null) cards.edit(note)
                                                else runQuickAdd(term, activeLanguage) { onQuickAddPlainAnki!!(term, activeLanguage, false) }
                                            } else if (isDup && !allowAnkiDuplicates) {
                                                notifyFeedback("\"$term\" is already in ${ankiDuplicateScope.locationNoun} (long-press to add anyway)")
                                            } else if (quickAddAnki && ankiReady && onQuickAddPlainAnki != null) {
                                                runQuickAdd(term, activeLanguage) { onQuickAddPlainAnki(term, activeLanguage, false) }
                                            } else {
                                                onAnki(term, "")
                                            }
                                        },
                                        onAnkiLongPress = {
                                            if (cards == null) onAnki(term, "")
                                            else runQuickAdd(term, activeLanguage) { onQuickAddPlainAnki!!(term, activeLanguage, true) }
                                        },
                                        onHistory = onWordHistory?.let { open -> { open(activeLanguage, term) } },
                                        ankiDuplicate = if (cards != null) note != null else isDup,
                                        allowAnkiDuplicates = cards == null && allowAnkiDuplicates,
                                        ownCards = cards != null,
                                        ankiDuplicateScope = ankiDuplicateScope,
                                        ankiAdding = ankiAddingTerms[dupKey] == true,
                                    )
                                }
                            }
                        }
                        item(key = "empty-msg", contentType = "gloss") {
                            PopupText(
                                if (hasDictionaries) "No matching entry in enabled dictionaries."
                                else "No Yomitan dictionaries installed yet. Import a .zip dictionary in Settings → Dictionaries.",
                                color = palette.muted,
                            )
                        }
                    }
                }
            }
                        }
                        if (einkPopup && !pagedFooter) EInkLookupFooter(null, playback, onTools, popupSettings)
                        if (!sideDocked && resizeEnabled) LookupHandleClearance(resize)
                    }
                }
                if (popupSettings.shows("resize")) LookupMark(
                    resize, sideDocked,
                    onReset = { panelSize.save(sideDocked, null) },
                    onStep = { larger -> saveSize((resize.shown * if (larger) 1.2f else 1 / 1.2f).coerceIn(resize.least, resize.most)) },
                    modifier = Modifier.resizesLookup(resize, sideDocked, stopResize),
                ) else Spacer(Modifier.size(0.dp))
                }
            },
        ) { measurables, constraints ->
            // Read here, so that dragging only measures again.
            val asked = resize.asked.takeUnless { BuildConfig.EREADER_BUILD }
            val limit = (if (sideDocked) constraints.maxWidth else constraints.maxHeight).toFloat()
            fun px(dp: Float) = (dp * density).coerceAtMost(limit)
            resize.least = px(if (sideDocked) lookupPanelWidth(windowSpan, 0.001f) else lookupPanelHeight(windowSpan, 0.001f))
            resize.most = px(if (sideDocked) lookupPanelWidth(windowSpan, 0.999f) else lookupPanelHeight(windowSpan, 0.999f))
            val span = (asked ?: px(if (sideDocked) lookupPanelWidth(windowSpan, panelShare) else lookupPanelHeight(windowSpan, maxShare)))
                .coerceAtLeast(resize.least.takeIf { asked != null } ?: 0f).toInt()
            val panel = measurables[0].measure(
                if (sideDocked) Constraints(span, span, 0, constraints.maxHeight)
                else {
                    val width = minOf(constraints.maxWidth, 640.dp.roundToPx())
                    // A size the user chose is kept, also for a short entry.
                    Constraints(width, width, if (asked != null || panelShare != null) span else 0, span)
                },
            )
            val mark = measurables[1].measure(Constraints())
            resize.shown = (if (sideDocked) panel.width else panel.height).toFloat()
            layout(constraints.maxWidth, constraints.maxHeight) {
                val inside = LOOKUP_MARK_IN.roundToPx()
                val outside = LOOKUP_MARK_OUT.roundToPx()
                if (sideDocked) {
                    if (!resize.placed) {
                        val originX = coordinates?.positionInWindow()?.x ?: 0f
                        resize.atStart = !wordX.isNaN() && wordX - originX > constraints.maxWidth * 0.55f
                    }
                    val x = if (resize.atStart) 0 else (constraints.maxWidth - panel.width).coerceAtLeast(0)
                    val y = ((constraints.maxHeight - panel.height) / 2).coerceAtLeast(0)
                    panel.place(x, y)
                    mark.placeWithLayer(
                        if (resize.atStart) x + panel.width - inside else x - outside,
                        y + (panel.height - mark.height) / 2,
                    ) { translationX = resize.offset() }
                } else {
                    val x = (constraints.maxWidth - panel.width) / 2
                    val atBottom = constraints.maxHeight - panel.height
                    if (!resize.placed) {
                        val origin = coordinates?.positionInWindow()?.y ?: 0f
                        val gap = 6.dp.toPx()
                        resize.atStart = wordSpan?.takeIf { !it.start.isNaN() && !it.endInclusive.isNaN() }?.let { word ->
                            val top = word.start - origin
                            val bottom = word.endInclusive - origin
                            when {
                                bottom + gap <= atBottom -> false
                                top - gap >= panel.height -> true
                                // Covered either way (a tall panel): the side away from the word.
                                else -> top + bottom > constraints.maxHeight
                            }
                        } ?: false
                    }
                    val y = if (resize.atStart) 0 else atBottom
                    panel.place(x, y)
                    mark.placeWithLayer(
                        x + (panel.width - mark.width) / 2,
                        if (resize.atStart) y + panel.height - inside else y - outside,
                    ) { translationY = resize.offset() }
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
    Column(Modifier.fillMaxWidth().padding(top = 2.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        PopupText(
            "Not in your dictionaries. Type a reading and a definition for a card (both optional).",
            style = MaterialTheme.typography.labelSmall,
            color = palette.muted,
        )
        DisableSelection {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                androidx.compose.material3.OutlinedTextField(
                    value = typed?.first.orEmpty(),
                    onValueChange = { typedUnlisted[word] = it to typed?.second.orEmpty() },
                    modifier = Modifier.weight(1f),
                    label = { Text("Reading") },
                    singleLine = true,
                )
                androidx.compose.material3.OutlinedTextField(
                    value = typed?.second.orEmpty(),
                    onValueChange = { typedUnlisted[word] = typed?.first.orEmpty() to it },
                    modifier = Modifier.weight(2f),
                    label = { Text("Definition") },
                    maxLines = 3,
                )
            }
        }
    }
}

/** A dictionary's name over its definitions; a tap folds them. */
@Composable
private fun LookupBar(label: String, open: Boolean, color: Color, onToggle: () -> Unit) {
    val selection = LocalLookupSelection.current
    Row(
        Modifier.fillMaxWidth()
            .clickable(onClickLabel = if (open) "Collapse" else "Expand") { if (selection?.end() != true) onToggle() }
            .padding(vertical = 1.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Symbol(if (open) Glyph.Expand else Glyph.Next, color, 14)
        PopupText(
            remember(label) { AnnotatedString(label) },
            Modifier.weight(1f),
            style = MaterialTheme.typography.labelSmall,
            color = color,
            onTap = { onToggle(); true },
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
private val pitchContourCache = android.util.LruCache<String, io.github.caocaochan.hanstat.readerbridge.JaPitchContour>(256)

@Composable
private fun LookupHandleClearance(resize: LookupResize) {
    if (resize.atStart) Spacer(Modifier.height(12.dp))
}

private fun cachedJaPitchContour(kana: String, downstep: Int): io.github.caocaochan.hanstat.readerbridge.JaPitchContour {
    val clamped = downstep.coerceIn(0, 255)
    val key = "$kana#$clamped"
    pitchContourCache.get(key)?.let { return it }
    return jaPitchContour(kana, clamped.toUByte()).also { pitchContourCache.put(key, it) }
}

private data class ToneHeadwordKey(
    val headword: String,
    val reading: String,
    val palette: YeduPalette,
    val customColors: List<Int>?,
)

private val toneHeadwordCache = android.util.LruCache<ToneHeadwordKey, AnnotatedString>(256)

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

/** Text to pronounce for a popup entry: kana reading for Japanese when available, otherwise headword. */
internal fun lookupSpokenText(group: DictionaryLookupGroup, language: BookLanguage): String {
    if (language == BookLanguage.Japanese) {
        val kana = group.readings.firstOrNull { it.isNotBlank() }?.trim()
        if (!kana.isNullOrEmpty()) return kana
    }
    return group.term.trim()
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
    onHistory: (() -> Unit)? = null,
    speaking: Boolean = false,
    onSpeak: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
    allowLatinLookup: Boolean = true,
    ankiDuplicate: Boolean = false,
    allowAnkiDuplicates: Boolean = false,
    ownCards: Boolean = false,
    ankiDuplicateScope: AnkiDuplicateScope = AnkiDuplicateScope.Deck,
    ankiAdding: Boolean = false,
    koreanGrammarOpen: Boolean = false,
    onToggleKoreanGrammar: (() -> Unit)? = null,
) {
    val palette = LocalYedu.current
    val isChinese = language == BookLanguage.Simplified || language == BookLanguage.Traditional
    val levels = remember(group.term, language, popupSettings.showLevels) {
        if (popupSettings.showLevels) cachedWordLevelBadges(group.term, language.dictCode) else emptyList()
    }
    val statusBadge = if (!popupSettings.shows("status")) null else when (status) {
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
    val article = genderArticle(language, group.gender)?.takeIf { popupSettings.shows("article") }
    val genderCol = if (!BuildConfig.EREADER_BUILD && article != null) popupSettings.genderColor(group.gender, palette) else null
    val contours = remember(group.pitch, group.readings, group.term, language) {
        if (language != BookLanguage.Japanese) emptyList() else {
            val kana = group.readings.firstOrNull().orEmpty().ifBlank { group.term }
            group.pitch.distinct().take(4).map { cachedJaPitchContour(kana, it) }
        }
    }
    val showPitch = popupSettings.shows("reading") && contours.isNotEmpty() && (popupSettings.pitchLine || popupSettings.pitchColors || popupSettings.showPitchAccent)
    val readings = remember(group.readings, group.term, popupSettings.shows("reading")) {
        if (!popupSettings.shows("reading")) emptyList() else group.readings.filterNot { it.equals(group.term, ignoreCase = true) }
    }
    val ipaReadings = if (popupSettings.shows("ipa")) group.pronunciations else emptyList()
    val sounds = remember(group, readings, ipaReadings, palette, popupSettings.toneColors, popupSettings.customToneColors) {
        val ipa = ipaReadings.filterNot { it in group.readings }
            .map { if (it.startsWith("[") || it.startsWith("/")) it else "[$it]" }
        val spoken = readings.map {
            if (isChinese) tonedReading(it, group.term, palette, popupSettings) else AnnotatedString(it, SpanStyle(color = palette.accentText))
        } + ipa.map { AnnotatedString(it, SpanStyle(color = palette.accentText)) }
        // Several pronunciations are one line of text, which may wrap.
        if (readings.isEmpty() && spoken.size > 1) buildAnnotatedString {
            spoken.forEachIndexed { i, sound ->
                if (i > 0) append(AnnotatedString(" · ", SpanStyle(color = palette.muted)))
                append(sound)
            }
        } to null
        else spoken.firstOrNull() to spoken.drop(1).takeIf { it.isNotEmpty() }?.let { rest ->
            buildAnnotatedString {
                rest.forEachIndexed { i, sound ->
                    append(AnnotatedString(if (i > 0) " · " else "· ", SpanStyle(color = palette.muted)))
                    append(sound)
                }
            }
        }
    }
    val word = if (!BuildConfig.EREADER_BUILD && isChinese && popupSettings.toneColorsWord && group.readings.isNotEmpty()) {
        remember(group.term, group.readings.first(), palette, popupSettings.customToneColors) {
            toneColoredHeadword(group.term, group.readings.first(), palette, popupSettings)
        }
    } else {
        AnnotatedString(group.term)
    }
    val wordColor = when {
        !BuildConfig.EREADER_BUILD && popupSettings.pitchColorsWord && contours.isNotEmpty() -> popupSettings.pitchColor(contours.first().kind, palette)
        popupSettings.genderColorsWord && genderCol != null -> genderCol
        else -> palette.text
    }
    val actions: @Composable () -> Unit = {
        LookupActions(
            settings = popupSettings,
            status = status,
            named = named,
            onMarkKnown = onMarkKnown,
            onToggleName = onToggleName,
            saved = saved,
            onToggleSaveWord = onToggleSaveWord,
            onAnki = onAnki,
            onAnkiLongPress = onAnkiLongPress,
            onHistory = onHistory,
            ankiDuplicate = ankiDuplicate,
            allowAnkiDuplicates = allowAnkiDuplicates,
            ownCards = ownCards,
            ankiDuplicateScope = ankiDuplicateScope,
            ankiAdding = ankiAdding,
        )
    }
    val pitch: (@Composable () -> Unit)? = if (!showPitch) null else ({
        PitchReading(contours, group.readings.firstOrNull().orEmpty().ifBlank { group.term }, popupSettings)
    })
    val forms = if (popupSettings.shows("forms")) group.forms.joinToString(" · ") else ""
    val trace = if (popupSettings.shows("grammar")) group.trace else emptyList()
    val showSpeak = popupSettings.shows("speak") && onSpeak != null
    val speakButton: (@Composable () -> Unit)? = if (!showSpeak) null else ({
        LookupIcon(
            Glyph.Sound,
            "Pronounce word",
            onClick = onSpeak,
            on = speaking,
        )
    })
    Column(Modifier.fillMaxWidth()) {
        if (BuildConfig.EREADER_BUILD) {
            val pronunciation = (if (showPitch) readings.drop(1) else readings) +
                ipaReadings.filterNot { it in readings }
            EInkTermHeading(word, pronunciation.joinToString(" · "), badgeLine, article, forms,
                modifier, allowLatinLookup, onLookup, pitch, actions, speakButton) {
                LookupInfoLine("", frequencyBadges, if (onToggleKoreanGrammar == null) trace else emptyList(), info)
            }
        } else {
            HeadingWithActions(word.text, actions, extraHeadingWidth = if (showSpeak) 34.dp else 0.dp) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    LookupHeadword(
                        word, modifier.weight(1f, fill = false),
                        spoken = (readings + ipaReadings).joinToString(", "),
                        over = sounds.first,
                        overStart = readings.isEmpty() && ipaReadings.size > 1,
                        more = sounds.second,
                        reading = pitch,
                        form = forms,
                        article = article,
                        articleColor = if (popupSettings.genderColors && genderCol != null) genderCol else palette.muted,
                        color = wordColor,
                        allowLatinLookup = allowLatinLookup,
                        onLookup = onLookup,
                    )
                    speakButton?.invoke()
                }
            }
            LookupInfoLine(badgeLine, frequencyBadges, if (onToggleKoreanGrammar == null) trace else emptyList(), info)
        }
        if (onToggleKoreanGrammar != null && trace.isNotEmpty()) {
            KoreanTraceRow(trace, koreanGrammarOpen, onToggleKoreanGrammar)
        }
    }
}

/**
 * A popup entry's word with its icons beside it, or below it if the word would
 * have to be broken to stand there.
 */
@Composable
private fun HeadingWithActions(
    word: String,
    actions: @Composable () -> Unit,
    extraHeadingWidth: androidx.compose.ui.unit.Dp = 0.dp,
    heading: @Composable () -> Unit,
) {
    val measurer = rememberTextMeasurer()
    val style = lookupHeadwordStyle()
    val density = LocalDensity.current
    val whole = remember(word, style, density, extraHeadingWidth) {
        word.split(' ', '-').maxOf { measurer.measure(it, style, softWrap = false).size.width } +
            with(density) { extraHeadingWidth.roundToPx() }
    }
    Layout(contents = listOf(heading, { Row { actions() } }), Modifier.fillMaxWidth()) { (headings, icons), limits ->
        val gap = 6.dp.roundToPx()
        val icon = icons.first().measure(Constraints(maxWidth = limits.maxWidth))
        val beside = limits.maxWidth - icon.width - gap
        val below = whole > beside
        val text = headings.first().measure(Constraints(maxWidth = if (below) limits.maxWidth else beside.coerceAtLeast(1)))
        if (below) {
            layout(limits.maxWidth, text.height + icon.height) {
                text.place(0, 0)
                icon.place(limits.maxWidth - icon.width, text.height)
            }
        } else {
            val height = maxOf(text.height, icon.height, 40.dp.roundToPx())
            layout(limits.maxWidth, height) {
                text.place(0, (height - text.height) / 2)
                icon.place(limits.maxWidth - icon.width, 0)
            }
        }
    }
}

@Composable
private fun KoreanTraceRow(
    trace: List<String>,
    open: Boolean,
    onToggle: () -> Unit,
) {
    val palette = LocalYedu.current
    val chain = remember(trace) { trace.asReversed().joinToString(" + ") }
    val chipShape = RoundedCornerShape(6.dp)
    Row(
        modifier = Modifier.fillMaxWidth().padding(top = 2.dp, bottom = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        DisableSelection {
            Box(
                modifier = Modifier
                    .clip(chipShape)
                    .let { m ->
                        if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, chipShape)
                        else m.background(palette.accentText.tint(if (palette.dark) 0.16f else 0.12f))
                    }
                    .clickable(role = Role.Button, onClickLabel = if (open) "Hide grammar explanation" else "Explain conjugation and grammar") {
                        onToggle()
                    }
                    .padding(horizontal = 7.dp, vertical = 2.dp),
            ) {
                Text(
                    text = chain,
                    style = MaterialTheme.typography.labelSmall,
                    color = if (BuildConfig.EREADER_BUILD) palette.text else palette.accentText,
                    fontWeight = FontWeight.Medium,
                )
            }
            Box(
                modifier = Modifier
                    .size(26.dp)
                    .clip(CircleShape)
                    .clickable(role = Role.Button) { onToggle() }
                    .semantics {
                        contentDescription = if (open) "Hide Korean grammar explanation" else "Explain Korean conjugation and grammar"
                    },
                contentAlignment = Alignment.Center,
            ) {
                Symbol(
                    glyph = Glyph.Grammar,
                    color = if (open) palette.accentText else palette.muted,
                    size = 16,
                    filled = open,
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun KoreanGrammarCard(
    explanation: KoGrammarExplanation?,
    palette: YeduPalette,
    onClose: () -> Unit,
    onOpenEnding: ((String) -> Unit)?,
) {
    val shape = RoundedCornerShape(8.dp)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 2.dp, bottom = 6.dp)
            .clip(shape)
            .let { m ->
                if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, shape)
                else m
                    .background(palette.accentText.tint(if (palette.dark) 0.10f else 0.06f))
                    .border(1.dp, palette.accentText.soft(if (palette.dark) 0.28f else 0.20f), shape)
            }
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                DisableSelection {
                    Symbol(Glyph.Grammar, if (BuildConfig.EREADER_BUILD) palette.text else palette.accentText, size = 14, filled = true)
                    Text(
                        "Conjugation & Grammar",
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = if (BuildConfig.EREADER_BUILD) palette.text else palette.accentText,
                    )
                }
            }
            DisableSelection {
                Box(
                    modifier = Modifier
                        .size(24.dp)
                        .clip(CircleShape)
                        .clickable(role = Role.Button) { onClose() }
                        .semantics { contentDescription = "Close grammar explanation" },
                    contentAlignment = Alignment.Center,
                ) {
                    Symbol(Glyph.Close, palette.muted, size = 14)
                }
            }
        }
        if (explanation == null) {
            PopupText("Loading grammar breakdown…", style = MaterialTheme.typography.bodySmall, color = palette.muted)
            return@Column
        }
        val stepBoxShape = RoundedCornerShape(6.dp)
        if (explanation.steps.isNotEmpty() || (explanation.surface.isNotEmpty() && explanation.surface != explanation.headword)) {
            FlowRow(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(stepBoxShape)
                    .let { m ->
                        if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, stepBoxShape)
                        else m.background(palette.muted.tint(if (palette.dark) 0.14f else 0.09f))
                    }
                    .padding(horizontal = 8.dp, vertical = 5.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                verticalArrangement = Arrangement.spacedBy(3.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    explanation.headword,
                    style = MaterialTheme.typography.bodySmall,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.text,
                )
                if (explanation.steps.isEmpty()) {
                    Text("→", style = MaterialTheme.typography.bodySmall, color = palette.muted)
                    Text(
                        explanation.surface,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = FontWeight.SemiBold,
                        color = if (BuildConfig.EREADER_BUILD) palette.text else palette.accentText,
                    )
                } else {
                    explanation.steps.forEachIndexed { idx, step ->
                        val isLast = idx == explanation.steps.lastIndex
                        Text("→", style = MaterialTheme.typography.bodySmall, color = palette.muted)
                        Text(
                            step.to,
                            style = MaterialTheme.typography.bodySmall,
                            fontWeight = if (isLast) FontWeight.SemiBold else FontWeight.Medium,
                            color = if (isLast && !BuildConfig.EREADER_BUILD) palette.accentText else palette.text,
                        )
                        if (step.label.isNotEmpty()) {
                            Text(
                                "(${step.label})",
                                style = MaterialTheme.typography.labelSmall,
                                color = palette.muted,
                            )
                        }
                    }
                }
            }
        }
        explanation.notes.forEachIndexed { ni, note ->
            if (ni > 0) {
                HorizontalDivider(color = palette.border.soft(0.65f))
            }
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(3.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    val primaryQuery = note.dictGlosses.firstOrNull()?.query
                    val pillShape = RoundedCornerShape(5.dp)
                    Box(
                        modifier = Modifier
                            .clip(pillShape)
                            .let { m ->
                                if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, pillShape)
                                else m.background(palette.accentText.tint(if (palette.dark) 0.18f else 0.13f))
                            }
                            .let { m ->
                                if (primaryQuery != null && onOpenEnding != null) {
                                    m.clickable(role = Role.Button) { onOpenEnding(primaryQuery) }
                                } else m
                            }
                            .padding(horizontal = 6.dp, vertical = 1.dp),
                    ) {
                        Text(
                            note.label,
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = if (BuildConfig.EREADER_BUILD) palette.text else palette.accentText,
                        )
                    }
                    Text(
                        note.shortGloss,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = FontWeight.SemiBold,
                        color = palette.text,
                    )
                    Text(
                        "· ${note.category}",
                        style = MaterialTheme.typography.labelSmall,
                        color = palette.muted,
                    )
                    note.niklLevel?.let { lvl ->
                        val lvlShape = RoundedCornerShape(4.dp)
                        Box(
                            modifier = Modifier
                                .clip(lvlShape)
                                .let { m ->
                                    if (BuildConfig.EREADER_BUILD) m.border(1.dp, palette.border, lvlShape)
                                    else m.background(palette.tealText.tint(if (palette.dark) 0.18f else 0.13f))
                                }
                                .padding(horizontal = 5.dp, vertical = 1.dp),
                        ) {
                            Text(
                                "NIKL $lvl",
                                style = MaterialTheme.typography.labelSmall,
                                color = if (BuildConfig.EREADER_BUILD) palette.text else palette.tealText,
                            )
                        }
                    }
                }
                PopupText(
                    note.explanation,
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.text,
                )
                note.dictGlosses.forEach { dg ->
                    val barColor = if (BuildConfig.EREADER_BUILD) palette.border else palette.accentText.copy(alpha = 0.45f)
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .let { m ->
                                if (onOpenEnding != null) {
                                    m.clip(RoundedCornerShape(4.dp)).clickable(role = Role.Button) { onOpenEnding(dg.query) }
                                } else m
                            }
                            .drawBehind {
                                val stroke = 2.dp.toPx()
                                drawLine(
                                    color = barColor,
                                    start = Offset(stroke / 2f, 2.dp.toPx()),
                                    end = Offset(stroke / 2f, size.height - 2.dp.toPx()),
                                    strokeWidth = stroke,
                                )
                            }
                            .padding(start = 9.dp, top = 2.dp, bottom = 2.dp),
                    ) {
                        Text(
                            "${dg.dictTitle} (${dg.headword}): ${dg.summary}",
                            style = MaterialTheme.typography.labelSmall,
                            color = palette.muted,
                        )
                    }
                }
            }
        }
    }
}

private fun genderArticle(language: BookLanguage, gender: String): String? = when (language) {
    BookLanguage.German -> mapOf("m" to "der", "f" to "die", "n" to "das", "mf" to "der/die")[gender]
    BookLanguage.French -> mapOf("m" to "le", "f" to "la", "mf" to "le/la")[gender]
    BookLanguage.Spanish -> mapOf("m" to "el", "f" to "la", "mf" to "el/la")[gender]
    else -> null
}

/** Levels, card status, ranks, inflection and counts as one text that wraps. */
@Composable
private fun LookupInfoLine(levels: String, ranks: List<Pair<String, Int?>>, trace: List<String>, info: String?) {
    val palette = LocalYedu.current
    val (text, pills) = remember(levels, ranks, trace, info, palette) {
        val pillList = ArrayList<Pill>()
        val built = buildAnnotatedString {
            fun next() {
                if (length > 0) append(" · ")
            }
            if (levels.isNotEmpty()) append(AnnotatedString(levels, SpanStyle(color = palette.tealText)))
            for ((label, slot) in ranks) {
                if (slot == null) {
                    next()
                    append(label)
                } else {
                    // Each list has its own colour.
                    if (length > 0) append("  ")
                    val (tint, ink) = if (BuildConfig.EREADER_BUILD) palette.border to palette.text else palette.frequencyBadgeColors(slot)
                    val start = length
                    append(AnnotatedString("\u2009$label\u2009", SpanStyle(color = ink)))
                    pillList += Pill(start, length, tint.copy(alpha = if (palette.dark) 0.2f else 0.15f))
                }
            }
            if (trace.isNotEmpty()) {
                next()
                append(trace.joinToString(" · "))
            }
            if (info != null) {
                // What follows HiddenInfo holds the place of "Looked up 1×", so its arrival moves nothing.
                val shown = info.substringBefore(HiddenInfo)
                if (shown.isNotEmpty()) {
                    next()
                    append(shown)
                }
                if (shown.length < info.length) {
                    val held = (if (shown.isEmpty() && length > 0) " · " else "") + info.substringAfter(HiddenInfo)
                    append(AnnotatedString(uncopied(held), SpanStyle(color = Color.Transparent)))
                }
            }
        }
        built to pillList
    }
    if (text.isEmpty()) return
    PillText(
        text, pills, emptyList(), null, Modifier.padding(top = 1.dp, bottom = 1.dp),
        style = MaterialTheme.typography.labelSmall, color = palette.muted,
    )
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
    onHistory: (() -> Unit)? = null,
    ankiDuplicate: Boolean = false,
    allowAnkiDuplicates: Boolean = false,
    ownCards: Boolean = false,
    ankiDuplicateScope: AnkiDuplicateScope = AnkiDuplicateScope.Deck,
    ankiAdding: Boolean = false,
    settings: PopupSettings = PopupSettings(),
) {
    val palette = LocalYedu.current
    val haptics = LocalHapticFeedback.current
    val ankiStudied = isWordAnkiStudied(status)
    val inAnki = if (ownCards) ankiDuplicate else isWordInAnki(status, ankiDuplicate)
    val dupBlocked = inAnki && !allowAnkiDuplicates
    val known = status.listedOrStudied
    Row {
        if (settings.shows("known")) {
            if (ankiStudied) {
                val mature = status == WordKnowledgeStatus.ANKI_MATURE
                val studiedLabel = when {
                    ownCards -> if (mature) "Known (Mature)" else "Known (Young)"
                    mature -> "Anki Mature"
                    else -> "Anki Young"
                }
                LookupIcon(
                    Glyph.KnownWord, studiedLabel, onClick = null, on = true,
                    tint = if (BuildConfig.EREADER_BUILD) palette.text else if (mature) palette.green else palette.tealText,
                )
            } else {
                LookupIcon(Glyph.KnownWord, if (known) "Known (tap to unmark)" else "Mark known", onMarkKnown, on = known)
            }
        }
        if (settings.shows("name")) {
            LookupIcon(Glyph.ProperName, if (named) "Name (tap to unmark)" else "Mark as a name", onToggleName, on = named)
        }
        if (settings.shows("save") && onToggleSaveWord != null) {
            LookupIcon(Glyph.SaveWord, if (saved) "Saved word (tap to remove)" else "Save word", onToggleSaveWord, on = saved)
        }
        if (settings.shows("history") && onHistory != null) LookupIcon(Glyph.WordHistory, "Word history", onHistory)
        if (settings.shows("card")) LookupIcon(
            if (dupBlocked) Glyph.Confirm else Glyph.AddCard,
            when {
                ankiAdding -> if (ownCards) "Adding the card" else "Adding to Anki"
                ownCards -> if (inAnki) "Open the card" else "Add a card"
                dupBlocked -> "Already in ${ankiDuplicateScope.locationNoun}"
                inAnki -> "Already in ${ankiDuplicateScope.locationNoun}, tap to add another"
                else -> "Add to Anki"
            },
            onAnki,
            tint = when {
                ankiAdding -> palette.muted.copy(alpha = 0.7f)
                ownCards && inAnki -> palette.tealText
                dupBlocked -> palette.muted.copy(alpha = 0.55f)
                inAnki -> palette.tealText
                else -> palette.text
            },
            enabled = !ankiAdding,
            onLongClick = {
                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                onAnkiLongPress()
            },
            longClickLabel = if (ownCards) "Look at the card first" else "Customize Anki card",
        )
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

/** One pinyin reading as one word, with each syllable in its tone's colour. */
internal fun tonedReading(reading: String, headword: String, palette: YeduPalette, settings: PopupSettings): AnnotatedString {
    val plain = if (BuildConfig.EREADER_BUILD) palette.accentText else palette.muted
    val spans = cachedPinyinToneSpans(reading, headword)
    return buildAnnotatedString {
        pushStyle(SpanStyle(color = plain))
        var at = 0
        for (span in spans) {
            val start = span.start.toInt().coerceIn(at, reading.length)
            val between = reading.substring(at, start)
            at = span.end.toInt().coerceIn(start, reading.length)
            // Spaces go; a syllable that starts with a vowel is set off, as in xī'ān.
            if (between.isNotBlank()) append(between)
            else if (length > 0 && reading[start] in "aāáǎàeēéěèoōóǒò") append("'")
            val color = if (BuildConfig.EREADER_BUILD || !settings.toneColors) plain
                else settings.toneColor(span.tone.toInt(), palette, neutralColor = palette.muted)
            append(AnnotatedString(reading.substring(start, at), SpanStyle(color = color)))
        }
        append(reading.substring(at))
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
                else m.background(palette.surface.tint(0.45f))
            }
            .padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.Top,
    ) {
        PopupText(
            text = entry.character,
            style = MaterialTheme.typography.headlineSmall,
            color = palette.text,
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            if (entry.onyomi.isNotEmpty()) {
                PopupText(
                    text = "音  ${entry.onyomi.joinToString("・")}",
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.accentText,
                )
            }
            if (entry.kunyomi.isNotEmpty()) {
                PopupText(
                    text = "訓  ${entry.kunyomi.joinToString("・")}",
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.tealText,
                )
            }
            if (entry.meanings.isNotEmpty()) {
                PopupText(
                    text = entry.meanings.joinToString("; "),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.text,
                )
            }
            val meta = (entry.stats + entry.tags).filter { it.isNotBlank() }.take(5)
            if (meta.isNotEmpty()) {
                PopupText(
                    text = meta.joinToString(" · "),
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.muted,
                )
            }
        }
    }
}
