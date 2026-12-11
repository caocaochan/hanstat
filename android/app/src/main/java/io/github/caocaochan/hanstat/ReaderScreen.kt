package io.github.caocaochan.hanstat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.view.KeyEvent
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsIgnoringVisibility
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.caocaochan.hanstat.readerbridge.HighlightSpan
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import java.time.LocalDate
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

// Viewport offsets are UTF-16 indices. Imported books persist shared source-character offsets.
internal data class ReaderPosition(val chapter: Int, val offset: Int = 0)

private data class LoadedChapter(val index: Int, val chapter: ReaderChapter? = null, val error: String? = null)

/** Mutable non-Compose holder updated during continuous scroll to avoid per-frame recompositions. */
private class LiveScrollState(
    var topOffset: Int = 0,
    var bottomOffset: Int = 0,
    var fraction: Float = 0f,
    var pendingSave: Pair<SourcePosition, Int>? = null,
)

private enum class ReaderPanel {
    Contents, Find, Appearance, Actions, Selection, Lookup, SavedItems, SavedItem, Note, RemoveSavedItem, Quote,
    Novel, Backlog, VnSettings, VnBacklog, Playback, Translation, Session, Theme, Fonts, VocabularyHighlights, Anki,
}
private val PositionSaver = listSaver<ReaderPosition?, Int>(
    save = { it?.let { listOf(it.chapter, it.offset) } ?: emptyList() },
    restore = { if (it.isEmpty()) null else ReaderPosition(it[0], it[1]) },
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReaderScreen(
    book: LibraryBook,
    native: NativeBookSession?,
    position: ReaderPosition,
    fullscreen: Boolean,
    tapToToggle: Boolean,
    defaultVertical: Boolean,
    initialDisplay: ReaderDisplay?,
    displayVersion: Int = 0,
    onDisplay: (ReaderDisplay) -> Unit,
    keyInput: ReaderKeyInput,
    shortcuts: ReaderKeymap,
    performance: ReaderPerformance,
    knownWords: Set<String>,
    onKnownWord: (PreviewWord, Boolean) -> Unit,
    cards: List<PreviewAnkiCard>,
    vocabVersion: Int = 0,
    ankiState: AnkiDroidState = AnkiDroidState(),
    onRefreshAnki: () -> Unit = {},
    onCheckAnkiDuplicate: suspend (String, Boolean) -> Boolean = { _, _ -> false },
    onAddAnkiNoteFields: suspend (Boolean, List<String>, String, AnkiCardContext?, BookLanguage) -> AnkiAddResult = { _, _, _, _, _ -> AnkiAddResult.Failed("Not connected") },
    onQuickAddAnkiCard: suspend (AnkiCardContext, BookLanguage) -> AnkiAddResult = { _, _ -> AnkiAddResult.Failed("Not connected") },
    wordKnowledgeStatus: (String, Boolean) -> WordKnowledgeStatus = { _, _ -> WordKnowledgeStatus.UNKNOWN },
    onSetWordKnown: (String, Boolean, Boolean) -> Unit = { _, _, _ -> },
    isName: (String, Boolean) -> Boolean = { _, _ -> false },
    onToggleName: (String, Boolean) -> Unit = { _, _ -> },
    todaySeconds: Int = 0,
    todaySummary: TodayReadingSummary = TodayReadingSummary(secondsToday = todaySeconds),
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(),
    bottomBarSettings: ReaderBottomBarSettings = ReaderBottomBarSettings(),
    bookTotalChars: Int = 0,
    onUpdateTrackerSettings: ((ReadingTrackerSettings) -> ReadingTrackerSettings) -> Unit = {},
    onUpdateBottomBarSettings: ((ReaderBottomBarSettings) -> ReaderBottomBarSettings) -> Unit = {},
    onDiscardSession: (String) -> Unit = {},
    loadLanguageTotals: suspend (Boolean) -> LanguageReadingTotals = { LanguageReadingTotals() },
    wordInfo: (String, Boolean) -> String? = { _, _ -> null },
    wordInfoVersion: Int = 0,
    onLookedUp: (String, Boolean) -> Unit = { _, _ -> },
    highlightChapter: (suspend (String, Boolean, VocabularyHighlightMode) -> List<HighlightSpan>)? = null,
    onFullscreen: (Boolean) -> Unit,
    onTapToToggle: (Boolean) -> Unit,
    onBack: () -> Unit,
    onProgress: (ReaderPosition) -> Unit,
    onSourceProgress: (SourcePosition, Int, Boolean) -> Unit,
    onRecordSession: (ReadingSessionRecord, Boolean) -> Unit = { _, _ -> },
    loadBookTotals: suspend (String) -> BookReadingTotals = { BookReadingTotals() },
    hasDictionaries: Boolean = false,
    popupSettings: PopupSettings = PopupSettings(),
    dictionaries: List<InstalledDictionary> = emptyList(),
    cachedLookup: (String) -> List<DictionaryLookupGroup>? = { null },
    lookupWord: suspend (String) -> List<DictionaryLookupGroup> = { emptyList() },
    bookWordAt: (suspend (String, Int) -> io.github.caocaochan.hanstat.readerbridge.BookWord?)? = null,
    loadChapterSpokenSentences: suspend (ImportedBook, Int) -> List<SpokenSentence> = { _, _ -> emptyList() },
    loadNativeChapterAudio: suspend (ImportedBook, Int) -> NativeChapterAudio? = { _, _ -> null },
    loadBookAudioProfiles: suspend (ImportedBook) -> List<io.github.caocaochan.hanstat.readerbridge.AudioProfileSummary> = { emptyList() },
    initialPreferredVoiceProfile: String? = null,
    onSelectVoiceProfile: (String?) -> Unit = {},
    preferNativeAudio: Boolean = true,
    initialReadAloudSpeed: Float = 1.0f,
    isBookRead: Boolean = false,
    onMarkBookRead: (() -> Unit)? = null,
    lastingTalesSummary: String? = null,
    lastingTalesActive: Boolean = false,
    onOpenLastingTales: ((Int) -> Unit)? = null,
    onChapterChanged: ((Int) -> Unit)? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    var peek by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var searchHit by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var matchLength by rememberSaveable { mutableStateOf(0) }
    var panel by rememberSaveable { mutableStateOf<ReaderPanel?>(null) }
    var layout by rememberSaveable(stateSaver = ReaderLayoutSaver) { mutableStateOf(initialDisplay?.layout ?: ReaderLayout(vertical = defaultVertical)) }
    val readerPrefs = remember(context) { context.getSharedPreferences("reader", Context.MODE_PRIVATE) }
    var vocabMode by rememberSaveable { mutableStateOf(loadVocabHighlightMode(readerPrefs)) }
    var vocabAnkiMarks by remember { mutableStateOf(loadVocabAnkiMarks(readerPrefs)) }
    var keepFindOpen by rememberSaveable { mutableStateOf(false) }
    var searchHits by remember { mutableStateOf<List<ReaderSearchHit>>(emptyList()) }
    var searchHitIndex by rememberSaveable { mutableIntStateOf(-1) }
    val goalSound = remember(context) { GoalSound(context) }
    DisposableEffect(goalSound) { onDispose { goalSound.stop() } }
    // Daily goal met while reading (once per day and goal; supports time and/or character goals + listening).
    var goalSeen by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    var glowStart by remember { mutableStateOf<Long?>(null) }
    var mascotCheerVisible by remember { mutableStateOf(false) }
    val effTodaySecs = todaySummary.effectiveSeconds(trackerSettings.goalListening)
    val effTodayChars = todaySummary.effectiveChars(trackerSettings.goalListening)
    LaunchedEffect(effTodaySecs, effTodayChars, trackerSettings.dailyGoalMinutes, trackerSettings.dailyGoalChars, trackerSettings.dayStartHour) {
        val goalMinutes = trackerSettings.dailyGoalMinutes
        val goalChars = trackerSettings.dailyGoalChars
        if (goalMinutes <= 0 && goalChars <= 0) return@LaunchedEffect
        val day = localReadingDayEpoch(trackerSettings.dayStartHour)
        val key = "$day|$goalMinutes|$goalChars"
        val timeMet = goalMinutes > 0 && effTodaySecs >= goalMinutes * 60
        val charsMet = goalChars > 0 && effTodayChars >= goalChars
        val met = timeMet || charsMet
        val was = goalSeen?.takeIf { it.first == key }?.second
        if (was == false && met) {
            android.widget.Toast.makeText(context, "Daily reading goal met", android.widget.Toast.LENGTH_SHORT).show()
            if (readerPrefs.getBoolean("goal_sound", true)) {
                ReadAloudEngine.pauseForGoalSound()
                goalSound.play(onComplete = { ReadAloudEngine.resumeAfterGoalSound() })
            }
            if (!BuildConfig.EREADER_BUILD && readerPrefs.getBoolean("goal_glow", true)) glowStart = System.nanoTime()
            if (mascotEnabled(context) && MascotPrefs.load(context).inReader) mascotCheerVisible = true
        }
        goalSeen = key to (met || was == true)
    }
    var vocabDecoration by rememberSaveable { mutableStateOf(loadVocabHighlightDecoration(readerPrefs)) }
    var theme by rememberSaveable { mutableStateOf(initialDisplay?.theme ?: ReaderTheme.FollowApp) }
    var pageColor by rememberSaveable { mutableStateOf(initialDisplay?.paper ?: "#F6EEE3") }
    var textColor by rememberSaveable { mutableStateOf(initialDisplay?.ink ?: "#302723") }
    var customColors by remember { mutableStateOf(initialDisplay?.customColors) }
    var appliedDisplayVersion by remember { mutableIntStateOf(displayVersion) }
    LaunchedEffect(displayVersion, initialDisplay) {
        if (displayVersion != appliedDisplayVersion && initialDisplay != null) {
            appliedDisplayVersion = displayVersion
            layout = initialDisplay.layout
            theme = initialDisplay.theme
            pageColor = initialDisplay.paper
            textColor = initialDisplay.ink
            customColors = initialDisplay.customColors
        }
    }
    val saveDisplay = { onDisplay(ReaderDisplay(layout, theme, pageColor, textColor, customColors)) }
    val pagePalette = if (BuildConfig.EREADER_BUILD) p else theme.palette(p, pageColor, textColor, customColors)
    val saved = rememberReaderSavedItems(book.imported?.positionKey ?: book.id)
    var savedQuery by rememberSaveable { mutableStateOf("") }
    var savedPreviewLabel by rememberSaveable { mutableStateOf<String?>(null) }
    var linkBackStack by remember { mutableStateOf<List<ReaderPosition>>(emptyList()) }
    var activeItemId by rememberSaveable { mutableStateOf<String?>(null) }
    var noteDraft by rememberSaveable { mutableStateOf("") }
    var detailReturn by rememberSaveable { mutableStateOf(ReaderPanel.SavedItems) }
    var editReturn by rememberSaveable { mutableStateOf(ReaderPanel.SavedItem) }
    var quoteReturn by rememberSaveable { mutableStateOf(ReaderPanel.Selection) }
    var quoteText by rememberSaveable { mutableStateOf("") }
    var quoteChapter by rememberSaveable { mutableStateOf("") }
    val quoteStore = remember(context) { QuoteOptionsStore(context) }
    var quoteOptions by remember { mutableStateOf(quoteStore.load()) }
    val vnStore = remember(context) { VnSettingsStore(context) }
    var vnSettings by remember { mutableStateOf(vnStore.load()) }
    var cardText by rememberSaveable { mutableStateOf("") }
    var cardMeaning by rememberSaveable { mutableStateOf("") }
    var cardSentence by rememberSaveable { mutableStateOf("") }
    var cardCloze by remember { mutableStateOf(AnkiSentenceCloze()) }
    var cardGroup by remember { mutableStateOf<DictionaryLookupGroup?>(null) }
    var cardTypedReading by rememberSaveable { mutableStateOf("") }
    var cardTypedDef by rememberSaveable { mutableStateOf("") }
    var cardReturn by rememberSaveable { mutableStateOf(ReaderPanel.Selection) }
    var selectedText by rememberSaveable { mutableStateOf("") }
    var selectionPosition by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var selectionEnd by rememberSaveable { mutableStateOf(0) }
    // The tapped word on screen (window px), for the popup to keep clear of.
    var lookupWordSpan by remember { mutableStateOf<ClosedFloatingPointRange<Float>?>(null) }
    var preloadedLookup by remember { mutableStateOf<Pair<String, List<DictionaryLookupGroup>>?>(null) }
    var pendingLookupJob by remember { mutableStateOf<Job?>(null) }
    val lookupScope = rememberCoroutineScope()
    val lookupPerformance = remember { ReaderPerformance() }
    var lookupPerformanceId by remember { mutableStateOf<Int?>(null) }
    DisposableEffect(lookupPerformance) { onDispose { lookupPerformance.cancel() } }
    var query by rememberSaveable { mutableStateOf("") }
    var loadSentences by rememberSaveable { mutableStateOf(false) }
    var pendingContents by remember { mutableStateOf<Pair<Int, String>?>(null) }
    var contentsError by remember { mutableStateOf<String?>(null) }
    var modeLocation by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var novelIndex by rememberSaveable { mutableIntStateOf(-1) }
    var novelHistory by rememberSaveable { mutableStateOf(intArrayOf()) }
    var playbackIndex by rememberSaveable { mutableIntStateOf(-1) }
    var playbackStarted by rememberSaveable { mutableStateOf(false) }
    var playing by rememberSaveable { mutableStateOf(false) }
    var playbackRate by rememberSaveable { mutableFloatStateOf(1f) }
    var translationIndex by rememberSaveable { mutableIntStateOf(-1) }
    var sessionId by rememberSaveable { mutableStateOf(UUID.randomUUID().toString()) }
    var sessionStartMs by rememberSaveable { mutableLongStateOf(System.currentTimeMillis()) }
    var sessionDayEpoch by rememberSaveable { mutableLongStateOf(localReadingDayEpoch(trackerSettings.dayStartHour)) }
    var readingSeconds by rememberSaveable { mutableIntStateOf(0) }
    var charsRead by rememberSaveable { mutableIntStateOf(0) }
    var charDebt by rememberSaveable { mutableIntStateOf(0) }
    var creditedFinish by rememberSaveable { mutableStateOf(false) }
    var pageTurns by rememberSaveable { mutableIntStateOf(0) }
    var listenSeconds by rememberSaveable { mutableIntStateOf(0) }
    var listenChars by rememberSaveable { mutableIntStateOf(0) }
    var audioSeconds by rememberSaveable { mutableDoubleStateOf(0.0) }
    var audioChars by rememberSaveable { mutableIntStateOf(0) }
    var timerPaused by rememberSaveable { mutableStateOf(!trackerSettings.autoStartTimer) }
    val lastInteractionRef = remember { longArrayOf(System.currentTimeMillis()) }
    var idleTrimmed by remember { mutableStateOf(false) }
    var lastFlushedChars by remember { mutableIntStateOf(0) }
    val countedPages = remember { HashSet<Pair<Int, Int>>() }
    val scrollHighWater = remember { HashMap<Int, Int>() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    val visible = peek ?: position
    var lastReportedChapter by remember(book.id) { mutableIntStateOf(position.chapter) }
    LaunchedEffect(position.chapter) {
        if (position.chapter != lastReportedChapter) {
            lastReportedChapter = position.chapter
            onChapterChanged?.invoke(position.chapter)
        }
    }
    val previewing = peek != null
    val shelfEntry = book.chapters[visible.chapter]
    var retryChapter by remember(visible.chapter) { mutableIntStateOf(0) }
    val syncChapter = remember(native, visible.chapter, retryChapter) {
        native?.cachedChapter(visible.chapter)?.let { LoadedChapter(visible.chapter, it) }
    }
    val asyncLoaded by produceState(syncChapter, native, visible.chapter, retryChapter) {
        if (native != null) {
            if (syncChapter != null) {
                value = syncChapter
                return@produceState
            }
            value = null
            value = withContext(Dispatchers.IO) {
                try {
                    LoadedChapter(visible.chapter, native.chapter(shelfEntry.title, visible.chapter))
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    LoadedChapter(visible.chapter, error = bookError(failure))
                }
            }
        }
    }
    val currentChapter = (syncChapter ?: asyncLoaded)?.takeIf { it.index == visible.chapter }
    val textContents = native?.contents.orEmpty().takeIf { book.imported?.isKoreanTxt == true }.orEmpty()
    val textPoints by produceState<Pair<Int, List<ContentsPoint>>?>(null, native, visible.chapter) {
        value = if (native != null && textContents.isNotEmpty()) withContext(Dispatchers.IO) {
            runCatching { visible.chapter to native.contentsPoints(visible.chapter) }.getOrNull()
        } else null
    }
    val textEntryIndex = textPoints?.takeIf { it.first == visible.chapter }?.second
        ?.lastOrNull { it.utf16Offset <= visible.offset }?.entryIndex
    val textHeading = textEntryIndex?.let { textContents.getOrNull(it)?.label }
    val firstNumberedEntry = if (textContents.firstOrNull()?.label == "Front matter") 1 else 0
    val chapterIndicator = when {
        textContents.isEmpty() -> "Chapter ${visible.chapter + 1} of ${book.chapters.size}"
        textEntryIndex != null && textEntryIndex >= firstNumberedEntry ->
            "Chapter ${textEntryIndex + 1 - firstNumberedEntry} of ${textContents.size - firstNumberedEntry}"
        else -> null
    }
    val entry = currentChapter?.chapter ?: shelfEntry
    val isPageReady = native == null || currentChapter?.chapter != null
    var prefetchedNext by remember(native, visible.chapter) {
        mutableStateOf(native?.cachedChapter(visible.chapter + 1))
    }
    LaunchedEffect(native, visible.chapter, isPageReady) {
        val session = native ?: return@LaunchedEffect
        if (!isPageReady) return@LaunchedEffect
        val nextSpine = visible.chapter + 1
        if (nextSpine in book.chapters.indices) {
            val cached = session.cachedChapter(nextSpine)
            if (cached != null) {
                prefetchedNext = cached
            } else {
                delay(150)
                prefetchedNext = withContext(Dispatchers.IO) {
                    runCatching { session.chapter(book.chapters[nextSpine].title, nextSpine) }.getOrNull()
                }
            }
        }
    }
    val preparedSentences by produceState<List<ReaderSentence>?>(null, book, entry, visible.chapter, loadSentences) {
        if (loadSentences) {
            value = withContext(Dispatchers.Default) {
                if (native != null) chapterSentences(visible.chapter, entry, book.language)
                else book.readerSentences()
            }
        }
    }
    val sentences = preparedSentences.orEmpty()
    val bookTotals by produceState(BookReadingTotals(), book.id, panel, readingSeconds, charsRead, listenSeconds, audioChars) {
        if (panel == ReaderPanel.Session) {
            value = loadBookTotals(book.id)
        }
    }
    val languageTotals by produceState(LanguageReadingTotals(), book.language, panel, trackerSettings.speedAudio, readingSeconds, audioChars) {
        value = loadLanguageTotals(book.language == BookLanguage.Korean)
    }
    val flushSession: (Boolean) -> Unit = { sync ->
        if (readingSeconds > 0 || charsRead > 0 || pageTurns > 0 || listenSeconds > 0 || listenChars > 0 || audioChars > 0) {
            lastFlushedChars = charsRead
            onRecordSession(
                ReadingSessionRecord(
                    id = sessionId,
                    bookId = book.id,
                    bookTitle = book.title,
                    korean = book.language == BookLanguage.Korean,
                    dayEpoch = sessionDayEpoch,
                    startedMs = sessionStartMs,
                    endedMs = System.currentTimeMillis(),
                    seconds = readingSeconds,
                    chars = charsRead,
                    pageTurns = pageTurns,
                    listenSeconds = listenSeconds,
                    listenChars = listenChars,
                    audioSeconds = audioSeconds,
                    audioChars = audioChars,
                ),
                sync,
            )
        }
    }
    val addForwardChars: (Int) -> Unit = { count ->
        if (count > 0) {
            if (charDebt >= count) {
                charDebt -= count
            } else {
                charsRead += count - charDebt
                charDebt = 0
            }
        }
    }
    val subtractBackwardChars: (Int) -> Unit = { count ->
        if (count > 0) {
            if (charsRead >= count) {
                charsRead -= count
            } else {
                charDebt += count - charsRead
                charsRead = 0
            }
        }
    }
    val items = saved.items.orEmpty()
    val activeItem = items.firstOrNull { it.id == activeItemId }
    val selectedItem = selectionPosition?.let { location ->
        items.firstOrNull { it.matchesSelection(location, selectionEnd, selectedText) }
    }
    val highlights = remember(items, visible.chapter) {
        items.filter { it.passage != null && it.position.chapter == visible.chapter && it.endOffset > it.position.offset }
            .map { it.position.offset until it.endOffset }
    }
    val spoken = if (playbackStarted) sentences.getOrNull(playbackIndex) else null
    val liveAudio by ReadAloudEngine.state.collectAsState()
    val liveAudioActive = liveAudio.active && liveAudio.bookId == book.id
    var tapToJumpAudio by rememberSaveable { mutableStateOf(false) }
    var selectedVoiceProfile by rememberSaveable(book.id) { mutableStateOf(initialPreferredVoiceProfile) }
    var bookVoiceProfiles by remember(book.id) {
        mutableStateOf<List<io.github.caocaochan.hanstat.readerbridge.AudioProfileSummary>>(emptyList())
    }
    var chapterNativeAudioLabel by remember(book.id, visible.chapter) { mutableStateOf<String?>(null) }
    LaunchedEffect(liveAudioActive) {
        if (!liveAudioActive) tapToJumpAudio = false
    }
    LaunchedEffect(panel, book.id, visible.chapter) {
        val imported = book.imported ?: return@LaunchedEffect
        if (panel == ReaderPanel.Playback) {
            bookVoiceProfiles = loadBookAudioProfiles(imported)
        }
        if (panel == ReaderPanel.Actions || panel == ReaderPanel.Playback) {
            chapterNativeAudioLabel = loadNativeChapterAudio(imported, visible.chapter)?.label
        }
    }
    val audioScope = rememberCoroutineScope()
    fun startLiveReadAloud(targetChapter: Int, targetOffset: Int, forceProfile: Boolean = false) {
        val imported = book.imported ?: return
        audioScope.launch {
            val speed = if (liveAudioActive) liveAudio.speed else initialReadAloudSpeed
            val onEnd: (Int) -> Unit = { finishedSpine ->
                val nextSpine = finishedSpine + 1
                if (nextSpine < book.chapters.size) {
                    startLiveReadAloud(nextSpine, 0)
                } else {
                    ReadAloudEngine.stop()
                }
            }
            val nativeAudio = if (preferNativeAudio && !forceProfile && selectedVoiceProfile == null) {
                loadNativeChapterAudio(imported, targetChapter)
            } else null
            if (nativeAudio != null && nativeAudio.clips.isNotEmpty()) {
                val startClipIdx = nativeAudio.clips.indexOfFirst { targetOffset < it.utf16End.toInt() }.let { idx ->
                    if (idx >= 0) idx else (nativeAudio.clips.lastIndex).coerceAtLeast(0)
                }
                ReadAloudEngine.startNativeChapter(
                    context = context,
                    book = imported,
                    spine = targetChapter,
                    nativeAudio = nativeAudio,
                    startClipIndex = startClipIdx,
                    speed = speed,
                    onChapterEnd = onEnd,
                )
                return@launch
            }
            val chapSentences = loadChapterSpokenSentences(imported, targetChapter)
            if (chapSentences.isEmpty()) {
                // A cover or picture page: start with the next chapter that has text.
                onEnd(targetChapter)
                return@launch
            }
            val startIdx = chapSentences.indexOfFirst { targetOffset < it.utf16End.toInt() }.let { idx ->
                if (idx >= 0) idx else (chapSentences.lastIndex).coerceAtLeast(0)
            }
            ReadAloudEngine.startChapter(
                context = context,
                book = imported,
                spine = targetChapter,
                chapterSentences = chapSentences,
                startIndex = startIdx,
                speed = speed,
                preferredProfile = selectedVoiceProfile,
                onChapterEnd = onEnd,
            )
        }
    }
    LaunchedEffect(panel) {
        if (panel == ReaderPanel.Lookup) {
            ReadAloudEngine.pauseForLookup()
        } else {
            ReadAloudEngine.resumeAfterLookup()
        }
    }
    val viewportController = remember { ReaderViewportController() }
    val isContinuous = layout.continuousScroll && !layout.vertical
    var page by remember(visible.chapter, layout) { mutableStateOf<ReaderPage?>(null) }
    var lookupPrepared by remember { mutableStateOf(false) }
    LaunchedEffect(page != null) {
        if (page != null && !lookupPrepared) {
            withFrameNanos { }
            lookupPrepared = true
        }
    }
    var scrollPercent by remember(visible.chapter, isContinuous) { mutableIntStateOf(0) }
    val liveScroll = remember(visible.chapter, isContinuous) {
        LiveScrollState(topOffset = visible.offset, bottomOffset = visible.offset)
    }
    var scrollSaveSeq by remember { mutableIntStateOf(0) }
    val spoilerRanges = entry.source?.spoilerRanges.orEmpty()
    var revealedSpoilers by remember(visible.chapter) { mutableStateOf<Set<Int>>(emptySet()) }
    val unrevealedSpoilers = remember(spoilerRanges, revealedSpoilers) {
        if (spoilerRanges.isEmpty()) emptyList()
        else spoilerRanges.filterIndexed { idx, _ -> idx !in revealedSpoilers }
    }
    val wordMarks = vocabularyOverlay(
        chapter = entry,
        language = book.language,
        mode = vocabMode,
        decoration = vocabDecoration,
        vocabVersion = vocabVersion,
        highlightChapter = highlightChapter,
        known = knownWords,
        cards = cards,
        page = page,
        continuous = isContinuous,
        ankiMarks = vocabAnkiMarks,
        unrevealedSpoilers = unrevealedSpoilers,
    )
    val startOfPage = visible.copy(
        offset = if (isContinuous) (viewportController.currentScrollOffset() ?: liveScroll.topOffset) else (page?.start ?: visible.offset),
    )
    val match = searchHit?.takeIf { it.chapter == visible.chapter }?.offset?.let { it until it + matchLength }
    val lookupHighlight = if (panel == ReaderPanel.Lookup && selectionPosition?.chapter == visible.chapter) {
        val start = selectionPosition!!.offset
        val resolvedLen = preloadedLookup?.takeIf { it.first == selectedText }?.second?.firstOrNull()?.term?.length
        val end = if (resolvedLen != null && resolvedLen > 0) start + resolvedLen else selectionEnd
        if (end > start) start until end else null
    } else null
    val previous = if (isContinuous) {
        if (scrollPercent > 0 || visible.chapter > 0) ReaderPosition((visible.chapter - 1).coerceAtLeast(0), Int.MAX_VALUE) else null
    } else {
        page?.let {
            when {
                it.previous != null -> visible.copy(offset = it.previous)
                visible.chapter > 0 -> ReaderPosition(visible.chapter - 1, Int.MAX_VALUE)
                else -> null
            }
        }
    }
    val next = if (isContinuous) {
        if (scrollPercent < 100 || visible.chapter < book.chapters.lastIndex) ReaderPosition((visible.chapter + 1).coerceAtMost(book.chapters.lastIndex)) else null
    } else {
        page?.let {
            when {
                it.next != null -> visible.copy(offset = it.next)
                visible.chapter < book.chapters.lastIndex -> ReaderPosition(visible.chapter + 1)
                else -> null
            }
        }
    }
    val progress = if (isContinuous) {
        (visible.chapter + scrollPercent / 100f) / book.chapters.size
    } else {
        (visible.chapter + (page?.let { (it.lastIndex + 1f) / it.count } ?: 0f)) / book.chapters.size
    }
    val flushPendingProgress: (Boolean) -> Unit = { immediate ->
        if (!previewing) {
            if (isContinuous) {
                val snap = viewportController.currentScrollSnapshot()
                if (snap != null) {
                    liveScroll.topOffset = snap.topOffset
                    liveScroll.bottomOffset = snap.bottomOffset
                    liveScroll.fraction = snap.chapterFraction
                    if (snap.isUserScroll) {
                        val hw = scrollHighWater[visible.chapter] ?: snap.topOffset
                        val targetEnd = if (snap.atBottom) snap.bottomOffset else snap.topOffset
                        if (targetEnd > hw) {
                            charsRead += countChapterCharsInRange(entry, hw, targetEnd, book.language == BookLanguage.Korean)
                            scrollHighWater[visible.chapter] = targetEnd
                        }
                    }
                    entry.source?.let { source ->
                        val fraction = (visible.chapter + snap.chapterFraction) / book.chapters.size
                        liveScroll.pendingSave = null
                        onSourceProgress(
                            SourcePosition(visible.chapter.toUInt(), source.sourceOffset(snap.topOffset)),
                            (fraction * 100).roundToInt(),
                            immediate,
                        )
                    }
                } else {
                    val pending = liveScroll.pendingSave
                    if (pending != null) {
                        liveScroll.pendingSave = null
                        onSourceProgress(pending.first, pending.second, immediate)
                    }
                }
            } else {
                val pending = liveScroll.pendingSave
                if (pending != null) {
                    liveScroll.pendingSave = null
                    onSourceProgress(pending.first, pending.second, immediate)
                }
            }
        }
    }
    val saveMeasured: (ReaderPage) -> Unit = { measured ->
        entry.source?.let { source ->
            val pageEnd = measured.next ?: Int.MAX_VALUE
            val offset = if (isContinuous) {
                viewportController.currentScrollOffset() ?: liveScroll.topOffset
            } else if (visible.offset in measured.start until pageEnd) {
                visible.offset
            } else {
                measured.start
            }
            val fraction = if (isContinuous) {
                (visible.chapter + liveScroll.fraction) / book.chapters.size
            } else {
                (visible.chapter + (measured.lastIndex + 1f) / measured.count) / book.chapters.size
            }
            onSourceProgress(
                SourcePosition(visible.chapter.toUInt(), source.sourceOffset(offset)),
                (fraction * 100).roundToInt(),
                false,
            )
        }
    }
    LaunchedEffect(scrollSaveSeq) {
        if (scrollSaveSeq == 0) return@LaunchedEffect
        delay(450)
        flushPendingProgress(false)
    }
    val stopPlayback = {
        playing = false
        playbackStarted = false
    }
    val clearPeek = {
        stopPlayback()
        if (linkBackStack.isNotEmpty()) {
            val prev = linkBackStack.last()
            linkBackStack = linkBackStack.dropLast(1)
            if (linkBackStack.isEmpty() && prev == position) {
                peek = null
                savedPreviewLabel = null
            } else {
                peek = prev
                savedPreviewLabel = if (linkBackStack.isNotEmpty()) "Linked passage" else savedPreviewLabel
            }
        } else {
            peek = null
            savedPreviewLabel = null
        }
        searchHit = null
        searchHits = emptyList()
        searchHitIndex = -1
        query = ""
        pendingContents = null
        contentsError = null
    }
    val followLink: (ReaderLink) -> Unit = { link ->
        val targetSpine = link.spine.coerceIn(0, book.chapters.lastIndex)
        val origin = visible
        val frag = link.fragment
        if (frag.isNullOrBlank()) {
            linkBackStack = (linkBackStack + origin).takeLast(16)
            savedPreviewLabel = "Linked passage"
            peek = ReaderPosition(targetSpine, 0)
        } else {
            lookupScope.launch {
                val off = withContext(Dispatchers.IO) {
                    runCatching { native?.reader?.fragmentOffset(targetSpine.toUInt(), frag)?.toInt() }.getOrNull()
                } ?: 0
                linkBackStack = (linkBackStack + origin).takeLast(16)
                savedPreviewLabel = "Linked passage"
                peek = ReaderPosition(targetSpine, off)
            }
        }
    }
    LaunchedEffect(native, pendingContents) {
        val pending = pendingContents ?: return@LaunchedEffect
        val (chapter, fragment) = pending
        try {
            val offset = withContext(Dispatchers.IO) { native?.reader?.fragmentOffset(chapter.toUInt(), fragment) }
            peek = ReaderPosition(chapter, offset?.toInt() ?: 0)
            panel = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            contentsError = bookError(failure)
        } finally {
            if (pendingContents == pending) pendingContents = null
        }
    }
    val move: (ReaderPosition) -> Unit = { target ->
        if (peek == null) onProgress(target) else peek = target
    }
    val einkSettings = LocalEInkSettings.current
    val hostView = LocalView.current
    val einkRefresh = remember { EInkRefreshState() }
    val turnPage: (ReaderPosition) -> Unit = { target ->
        val leftIllustration = viewportController.currentPageHasIllustration()
        val chapterChanged = target.chapter != visible.chapter
        performance.begin("Yedu.reader.turn")
        if (target.chapter == visible.chapter) {
            viewportController.turnImmediate(target.offset)
        }
        lastInteractionRef[0] = System.currentTimeMillis()
        idleTrimmed = false
        if (peek == null) {
            pageTurns++
            val forward = target.chapter > visible.chapter ||
                (target.chapter == visible.chapter && target.offset > visible.offset)
            val measured = page
            val koreanBook = book.language == BookLanguage.Korean
            if (forward && measured != null && countedPages.add(visible.chapter to measured.start)) {
                val end = measured.next ?: Int.MAX_VALUE
                addForwardChars(countChapterCharsInRange(entry, measured.start, end, koreanBook))
            } else if (!forward && measured != null && target.chapter == visible.chapter) {
                if (countedPages.remove(visible.chapter to target.offset)) {
                    subtractBackwardChars(countChapterCharsInRange(entry, target.offset, measured.start, koreanBook))
                }
            }
            if (target.chapter != visible.chapter) flushSession(true)
        }
        playing = false
        move(target)
        einkRefresh.recordTurn(einkSettings, chapterChanged, leftIllustration, hostView)
    }
    val handleChapterAdvance: (Boolean) -> Unit = { forward ->
        lastInteractionRef[0] = System.currentTimeMillis()
        playing = false
        if (forward) {
            if (!previewing) {
                val snap = viewportController.currentScrollSnapshot()
                val bottomOff = snap?.bottomOffset ?: liveScroll.bottomOffset
                val hw = scrollHighWater[visible.chapter] ?: 0
                if (bottomOff > hw) {
                    charsRead += countChapterCharsInRange(entry, hw, bottomOff, book.language == BookLanguage.Korean)
                    scrollHighWater[visible.chapter] = bottomOff
                }
                flushPendingProgress(true)
                flushSession(true)
            }
            if (visible.chapter < book.chapters.lastIndex) {
                val nextChapterPos = ReaderPosition(visible.chapter + 1, 0)
                if (!previewing) {
                    val fraction = ((visible.chapter + 1f) / book.chapters.size * 100).roundToInt()
                    onSourceProgress(SourcePosition((visible.chapter + 1).toUInt(), 0u), fraction, true)
                }
                move(nextChapterPos)
            }
        } else if (visible.chapter > 0) {
            if (!previewing) {
                flushPendingProgress(true)
                flushSession(true)
            }
            move(ReaderPosition(visible.chapter - 1, Int.MAX_VALUE))
        }
    }
    val stepViewport: (Boolean) -> Unit = { forward ->
        if (isContinuous) {
            lastInteractionRef[0] = System.currentTimeMillis()
            viewportController.scrollByPage(forward)
        } else {
            (if (forward) next else previous)?.let(turnPage)
        }
    }
    val openSavedLocation: (ReaderSavedItem) -> Unit = {
        clearPeek()
        savedPreviewLabel = it.label
        peek = it.position
        panel = null
        if (fullscreen) onFullscreen(false)
    }
    val openQuote: (String, ReaderPosition, ReaderPanel) -> Unit = { text, location, from ->
        quoteText = text
        quoteChapter = book.chapters.getOrNull(location.chapter)?.title.orEmpty()
        quoteReturn = from
        panel = ReaderPanel.Quote
    }
    val openAnkiCard: (String, String, ReaderPanel) -> Unit = { text, meaning, from ->
        cardText = text
        cardMeaning = meaning
        cardGroup = null
        cardTypedReading = ""
        cardTypedDef = ""
        val cloze = selectionPosition?.let { extractSurroundingCloze(entry, it.offset, text.length, text) }
            ?: AnkiSentenceCloze(body = text)
        cardCloze = cloze
        cardSentence = cloze.full
        cardReturn = from
        onRefreshAnki()
        panel = ReaderPanel.Anki
    }
    val openAnkiGroupCard: (DictionaryLookupGroup, String, String, ReaderPanel) -> Unit = { group, typedR, typedD, from ->
        cardText = group.term
        cardMeaning = ""
        cardGroup = group
        cardTypedReading = typedR
        cardTypedDef = typedD
        val matchLen = group.matchedLength.takeIf { it > 0 } ?: group.term.length
        val cloze = selectionPosition?.let { extractSurroundingCloze(entry, it.offset, matchLen, group.term) }
            ?: AnkiSentenceCloze(body = group.term)
        cardCloze = cloze
        cardSentence = cloze.full
        cardReturn = from
        onRefreshAnki()
        panel = ReaderPanel.Anki
    }
    val openNovelCard: (Int) -> Unit = { index ->
        if (index in sentences.indices) {
            novelIndex = index
            if (index !in novelHistory) novelHistory = novelHistory + index
            panel = ReaderPanel.Novel
        }
    }
    val beginPlaybackAt: (Int) -> Unit = { index ->
        sentences.getOrNull(index)?.let { sentence ->
            playbackIndex = index
            playbackStarted = true
            searchHit = null
            savedPreviewLabel = "Read-aloud preview"
            peek = sentence.position
        }
    }
    val openMode: (ReaderPanel, ReaderPosition) -> Unit = { mode, location ->
        loadSentences = true
        modeLocation = location
        panel = mode
    }
    LaunchedEffect(preparedSentences, modeLocation, panel) {
        val location = modeLocation ?: return@LaunchedEffect
        if (panel == null) {
            modeLocation = null
            return@LaunchedEffect
        }
        val ready = preparedSentences ?: return@LaunchedEffect
        val index = ready.near(location)
        when (panel) {
            ReaderPanel.Novel -> openNovelCard(index)
            ReaderPanel.Playback -> playbackIndex = index
            ReaderPanel.Translation -> translationIndex = index
            else -> Unit
        }
        modeLocation = null
    }
    // Credit the final page of the final chapter once the reader reaches the end of the book.
    LaunchedEffect(visible.chapter, page, peek == null, book.chapters.size) {
        val measured = page ?: return@LaunchedEffect
        if (peek == null && !creditedFinish && visible.chapter == book.chapters.lastIndex && measured.next == null) {
            if (countedPages.add(visible.chapter to measured.start)) {
                addForwardChars(countChapterCharsInRange(entry, measured.start, Int.MAX_VALUE, book.language == BookLanguage.Korean))
                creditedFinish = true
                flushSession(false)
            }
        }
    }
    // Completed Read Aloud sentences: always recorded so turning speed_audio on later uses them.
    DisposableEffect(book.id) {
        val listener: (CompletedSpokenSentence) -> Unit = { done ->
            if (done.bookId == book.id) {
                audioChars += done.chars
                audioSeconds += done.audioSecondsAtSpeed
                listenChars += done.chars
                flushSession(false)
            }
        }
        ReadAloudEngine.onSentenceCompleted = listener
        onDispose {
            if (ReadAloudEngine.onSentenceCompleted === listener) {
                ReadAloudEngine.onSentenceCompleted = null
            }
        }
    }
    // Live listening timer: runs whenever Read Aloud is playing, unaffected by touch idle.
    LaunchedEffect(liveAudioActive, liveAudio.playing) {
        if (liveAudioActive && liveAudio.playing) {
            while (true) {
                delay(1_000)
                listenSeconds++
                if (listenSeconds % 10 == 0) flushSession(false)
            }
        }
    }
    LaunchedEffect(lifecycle, panel, peek != null, timerPaused, trackerSettings.idleMinutes, liveAudioActive, liveAudio.playing) {
        if (panel == null && peek == null && !timerPaused && !(liveAudioActive && liveAudio.playing)) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                lastInteractionRef[0] = System.currentTimeMillis()
                idleTrimmed = false
                val idleMs = trackerSettings.idleMinutes.coerceIn(1, 60) * 60_000L
                try {
                    while (true) {
                        delay(1_000)
                        val elapsed = System.currentTimeMillis() - lastInteractionRef[0]
                        if (elapsed <= idleMs) {
                            idleTrimmed = false
                            readingSeconds++
                            if (readingSeconds % 10 == 0) flushSession(false)
                        } else if (!idleTrimmed) {
                            // Trim the idle tail back to the last interaction, matching desktop Tracker.
                            idleTrimmed = true
                            val trimSecs = ((elapsed - 1_000L) / 1_000L).toInt().coerceAtMost(readingSeconds)
                            if (trimSecs > 0) {
                                readingSeconds = (readingSeconds - trimSecs).coerceAtLeast(0)
                                flushSession(false)
                            }
                        }
                    }
                } finally {
                    flushPendingProgress(true)
                    flushSession(true)
                }
            }
        }
    }
    LaunchedEffect(lifecycle, playing, playbackIndex, playbackRate, panel) {
        if (playing && spoken != null && panel == null) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                delay(((spoken.text.length * 140).coerceIn(2_000, 6_000) / playbackRate).toLong())
                if (playbackIndex < sentences.lastIndex) beginPlaybackAt(playbackIndex + 1)
                else playing = false
            }
        }
    }

    val toggleControls = { onFullscreen(!fullscreen) }
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                flushPendingProgress(true)
                flushSession(true)
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    DisposableEffect(keyInput) {
        onDispose {
            flushPendingProgress(true)
            flushSession(true)
            keyInput.handle = null
            performance.cancel()
        }
    }
    SideEffect {
        keyInput.handle = keyHandler@{ event ->
            if (panel != null) return@keyHandler false
            val command = shortcuts.entries.firstOrNull { (_, key) -> key?.matches(event) == true }?.key
                ?: if (einkSettings.hardwareKeysEnabled) {
                    resolveEInkHardwareKey(event.keyCode, einkSettings.swapHardwareKeys)
                } else {
                    null
                }
                ?: return@keyHandler false
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                when (command) {
                    ReaderCommand.Previous -> stepViewport(false)
                    ReaderCommand.Next -> stepViewport(true)
                    ReaderCommand.Find -> panel = ReaderPanel.Find
                    ReaderCommand.Contents -> panel = ReaderPanel.Contents
                    ReaderCommand.Saved -> panel = ReaderPanel.SavedItems
                    ReaderCommand.Controls -> toggleControls()
                }
            }
            true
        }
    }
    val overlayControls = tapToToggle || fullscreen
    val slide = if (BuildConfig.EREADER_BUILD) {
        rememberUpdatedState(if (fullscreen) 1f else 0f)
    } else {
        animateFloatAsState(if (fullscreen) 1f else 0f, tween(180), label = "Reader controls")
    }
    BackHandler(enabled = fullscreen || peek != null) {
        if (fullscreen) onFullscreen(false) else clearPeek()
    }
    val lookupOpen = panel == ReaderPanel.Lookup
    val coveredReader = if (lookupOpen) {
        Modifier.clearAndSetSemantics { hideFromAccessibility() }.focusProperties { canFocus = false }
    } else {
        Modifier
    }
    val dismissPanel = {
        pendingContents = null
        panel = null
    }
    val appPalette = p
    ReaderChrome(pagePalette) {
    @Suppress("NAME_SHADOWING") val p = LocalYedu.current
    Box(Modifier.fillMaxSize()) {
        Layout(
            modifier = Modifier.fillMaxSize().background(p.base).then(coveredReader),
            content = {
                SlidingReaderControls(slide, fullscreen, overlayControls, towardTop = true) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 3.dp), verticalAlignment = Alignment.CenterVertically) {
                        GlyphButton(Glyph.Back, "Back", onClick = if (peek != null) clearPeek else onBack)
                        Column(Modifier.weight(1f)) {
                            val titleFont = if (book.language != BookLanguage.Korean) LocalChineseUiFont.current else null
                            Text(
                                book.title,
                                style = MaterialTheme.typography.titleSmall,
                                fontFamily = titleFont,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            val heading = if (textContents.isEmpty()) entry.title else textHeading
                            if (heading != null) {
                                Text(
                                    heading,
                                    style = MaterialTheme.typography.bodySmall,
                                    fontFamily = titleFont,
                                    color = p.muted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                        // Common actions stay one tap away; the rest are under Reading tools.
                        GlyphButton(Glyph.Search, "Find in book") { panel = ReaderPanel.Find }
                        if (book.imported != null && !liveAudioActive && spoken == null) {
                            GlyphButton(Glyph.Play, "Read aloud") { startLiveReadAloud(startOfPage.chapter, startOfPage.offset) }
                        }
                        if (book.imported != null && onOpenLastingTales != null) {
                            LastingTalesIconButton(
                                description = lastingTalesSummary?.let { "LastingTales ($it)" } ?: "LastingTales",
                                tint = if (lastingTalesActive) p.mauve else p.text,
                                onClick = { onOpenLastingTales(visible.chapter) },
                            )
                        }
                        GlyphButton(Glyph.Contents, "Contents") { panel = ReaderPanel.Contents }
                        TextButton(
                            onClick = { panel = ReaderPanel.Appearance },
                            modifier = Modifier.semantics { contentDescription = "Reading appearance" },
                        ) { Text("Aa") }
                        GlyphButton(Glyph.More, "Reading tools") { panel = ReaderPanel.Actions }
                    }
                    HorizontalDivider(color = p.border.copy(alpha = 0.6f))
                    if (peek != null) {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                            val peekTitle = if (searchHit != null && searchHits.isNotEmpty() && searchHitIndex in searchHits.indices) {
                                "Match ${searchHitIndex + 1} / ${searchHits.size}"
                            } else if (searchHit != null) {
                                "Search result"
                            } else {
                                savedPreviewLabel ?: "Chapter preview"
                            }
                            Text(
                                peekTitle,
                                Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodySmall,
                            )
                            if (searchHit != null && searchHits.size > 1 && searchHitIndex in searchHits.indices) {
                                TextButton(
                                    onClick = {
                                        val prev = (searchHitIndex - 1 + searchHits.size) % searchHits.size
                                        val hit = searchHits[prev]
                                        searchHitIndex = prev
                                        peek = hit.position
                                        searchHit = hit.position
                                        matchLength = hit.length
                                    },
                                ) { Text("‹ Prev") }
                                TextButton(
                                    onClick = {
                                        val next = (searchHitIndex + 1) % searchHits.size
                                        val hit = searchHits[next]
                                        searchHitIndex = next
                                        peek = hit.position
                                        searchHit = hit.position
                                        matchLength = hit.length
                                    },
                                ) { Text("Next ›") }
                            }
                            TextButton(onClick = clearPeek) { Text("Back to place") }
                            TextButton(
                                enabled = page != null,
                                onClick = {
                                    val target = if (isContinuous) startOfPage else visible
                                    if (isContinuous) {
                                        scrollHighWater[target.chapter] = maxOf(scrollHighWater[target.chapter] ?: 0, target.offset)
                                    }
                                    page?.let(saveMeasured)
                                    flushPendingProgress(true)
                                    onProgress(target)
                                    clearPeek()
                                },
                            ) { Text("Read here") }
                        }
                    }
                }
                LaunchedEffect(liveAudioActive, liveAudio.spine, liveAudio.utf16Start, liveAudio.utf16End) {
                    if (!liveAudioActive) return@LaunchedEffect
                    val targetSpine = liveAudio.spine.coerceIn(0, book.chapters.lastIndex)
                    val targetOffset = liveAudio.utf16Start
                    if (visible.chapter != targetSpine) {
                        move(ReaderPosition(targetSpine, targetOffset))
                    } else if (!isContinuous) {
                        val currentPage = page
                        val pageEnd = currentPage?.next ?: Int.MAX_VALUE
                        if (currentPage != null && (targetOffset < currentPage.start || targetOffset >= pageEnd)) {
                            move(ReaderPosition(targetSpine, targetOffset))
                        }
                    } else {
                        if (targetOffset < liveScroll.topOffset || liveAudio.utf16End > liveScroll.bottomOffset) {
                            move(ReaderPosition(targetSpine, targetOffset))
                        }
                    }
                }
                val spokenHighlightRange = when {
                    liveAudioActive && liveAudio.spine == visible.chapter && liveAudio.utf16End > liveAudio.utf16Start -> liveAudio.range
                    spoken != null && spoken.position.chapter == visible.chapter -> spoken.range
                    else -> null
                }
                val handleWordTap: (ViewportSelection, Int?) -> Unit = { tapped, performanceId ->
                    if (liveAudioActive && tapToJumpAudio) {
                        if (liveAudio.spine == visible.chapter) {
                            ReadAloudEngine.jumpToOffset(tapped.offset)
                        } else {
                            startLiveReadAloud(visible.chapter, tapped.offset)
                        }
                    } else if (tapped.text.isNotBlank()) {
                        pendingLookupJob?.cancel()
                        val location = visible.copy(offset = tapped.offset)
                        fun showLookup(results: List<DictionaryLookupGroup>) {
                            performanceId?.let { lookupPerformance.mark(it, "ready") }
                            lookupPerformanceId = performanceId
                            selectedText = tapped.text
                            selectionPosition = location
                            selectionEnd = tapped.endOffset
                            lookupWordSpan = tapped.wordTop..tapped.wordBottom
                            preloadedLookup = tapped.text to results
                            panel = ReaderPanel.Lookup
                        }
                        val cached = cachedLookup(tapped.text)
                        if (cached != null) showLookup(cached)
                        // Bring the fitted sheet and the result highlight into view together.
                        pendingLookupJob = lookupScope.launch {
                            val results = cached ?: lookupWord(tapped.text).also { showLookup(it) }
                            val raw = entry.source?.raw ?: return@launch
                            val word = bookWordAt?.takeIf { hasDictionaries }?.invoke(raw, tapped.offset) ?: return@launch
                            val chars = word.word.codePointCount(0, word.word.length)
                            if (chars < 2) return@launch
                            val start = word.start.toInt().coerceIn(0, raw.length)
                            if (start != tapped.offset && results.any { !it.unlisted && it.matchedLength >= 2 }) return@launch
                            val fromStart = if (start == tapped.offset) {
                                tapped.text to results
                            } else {
                                val text = raw.substring(start, (tapped.offset + tapped.text.length).coerceIn(start, raw.length))
                                text to lookupWord(text)
                            }
                            val listed = if (book.language == BookLanguage.Korean) {
                                fromStart.second.any { it.term == word.word }
                            } else {
                                fromStart.second.any { it.matchedLength >= chars }
                            }
                            if (listed) return@launch
                            if (panel != ReaderPanel.Lookup || selectedText != tapped.text) return@launch
                            val unlisted = DictionaryLookupGroup(
                                term = word.word,
                                matchedLength = chars,
                                readings = emptyList(),
                                freqs = emptyList(),
                                senses = emptyList(),
                                unlisted = true,
                            )
                            selectedText = fromStart.first
                            selectionPosition = visible.copy(offset = start)
                            selectionEnd = word.end.toInt()
                            preloadedLookup = fromStart.first to (listOf(unlisted) + fromStart.second)
                        }
                    }
                }
                val handleSelection: (ViewportSelection) -> Unit = { selection ->
                    if (selection.text.isNotBlank()) {
                        selectedText = selection.text
                        selectionPosition = visible.copy(offset = selection.offset)
                        selectionEnd = selection.endOffset
                        panel = ReaderPanel.Selection
                    }
                }
                val vnSlides = remember(entry, vnSettings.grouping, vnSettings.keepDialogue, layout.visualNovel) {
                    if (layout.visualNovel) buildVnSlides(entry, vnSettings) else emptyList()
                }
                var vnSlideIndex by remember(visible.chapter, vnSlides) {
                    mutableIntStateOf(vnSlides.indexForOffset(visible.offset))
                }
                LaunchedEffect(visible.offset, vnSlides) {
                    if (layout.visualNovel && vnSlides.isNotEmpty()) {
                        val targetIdx = vnSlides.indexForOffset(visible.offset)
                        val cur = vnSlides.getOrNull(vnSlideIndex)
                        if (cur == null || visible.offset !in cur.utf16Start..cur.utf16End) {
                            vnSlideIndex = targetIdx
                        }
                    }
                }
                if (layout.visualNovel) {
                    VisualNovelViewport(
                        language = book.language,
                        chapter = entry,
                        slides = vnSlides,
                        slideIndex = vnSlideIndex,
                        settings = vnSettings,
                        layout = layout,
                        palette = pagePalette,
                        vocabulary = wordMarks,
                        savedHighlights = highlights,
                        spokenHighlight = spokenHighlightRange,
                        match = match,
                        lookupHighlight = lookupHighlight,
                        revealedSpoilers = revealedSpoilers,
                        onToggleSpoiler = { idx ->
                            revealedSpoilers = if (idx in revealedSpoilers) revealedSpoilers - idx else revealedSpoilers + idx
                        },
                        performance = performance,
                        lookupPerformance = lookupPerformance,
                        coveredByLookup = lookupOpen,
                        hasPreviousChapter = visible.chapter > 0,
                        hasNextChapter = visible.chapter < book.chapters.lastIndex,
                        isBookRead = isBookRead,
                        onMarkBookRead = onMarkBookRead,
                        onStepSlide = { nextIdx ->
                            val target = vnSlides.getOrNull(nextIdx) ?: return@VisualNovelViewport
                            val forward = nextIdx > vnSlideIndex
                            val prevSlide = vnSlides.getOrNull(vnSlideIndex)
                            vnSlideIndex = nextIdx
                            lastInteractionRef[0] = System.currentTimeMillis()
                            if (forward && !previewing && prevSlide is VnSlide.Text) {
                                charsRead += countChapterCharsInRange(
                                    entry,
                                    prevSlide.utf16Start,
                                    prevSlide.utf16End,
                                    book.language == BookLanguage.Korean,
                                )
                                pageTurns++
                            }
                            val newPos = ReaderPosition(visible.chapter, target.utf16Start)
                            if (previewing) peek = newPos else onProgress(newPos)
                            if (!previewing) {
                                entry.source?.let { src ->
                                    val pct = (((visible.chapter + (nextIdx + 1f) / vnSlides.size.coerceAtLeast(1)) / book.chapters.size) * 100).roundToInt()
                                    onSourceProgress(SourcePosition(visible.chapter.toUInt(), src.sourceOffset(target.utf16Start)), pct, false)
                                }
                            }
                            if (forward && vnSettings.voiceOnStep && book.imported != null && target is VnSlide.Text) {
                                startLiveReadAloud(visible.chapter, target.utf16Start)
                            }
                        },
                        onChapterAdvance = handleChapterAdvance,
                        onWordTap = handleWordTap,
                        onSelection = handleSelection,
                        onLinkTap = followLink,
                        onBlankTap = toggleControls.takeIf { tapToToggle || fullscreen },
                        onOpenBacklog = { panel = ReaderPanel.VnBacklog },
                        onOpenVnSettings = { panel = ReaderPanel.VnSettings },
                    )
                } else {
                ReaderViewport(
                    language = book.language,
                    chapter = entry,
                    offset = visible.offset,
                    match = match,
                    lookupHighlight = lookupHighlight,
                    savedHighlights = highlights,
                    spokenHighlight = spokenHighlightRange,
                    vocabulary = wordMarks,
                    spoilerRanges = spoilerRanges,
                    revealedSpoilers = revealedSpoilers,
                    onToggleSpoiler = { idx ->
                        revealedSpoilers = if (idx in revealedSpoilers) revealedSpoilers - idx else revealedSpoilers + idx
                    },
                    links = entry.source?.links.orEmpty(),
                    onLinkTap = followLink,
                    layout = layout,
                    palette = pagePalette,
                    performance = performance,
                    coveredByLookup = lookupOpen,
                    controller = viewportController,
                    onPage = { measured ->
                        page = measured
                        if (!isContinuous) {
                            if (visible.offset == Int.MAX_VALUE) move(visible.copy(offset = measured.start))
                            if (!previewing) saveMeasured(measured)
                        }
                    },
                    onScrollProgress = { sp ->
                        liveScroll.fraction = sp.chapterFraction
                        liveScroll.topOffset = sp.topOffset
                        liveScroll.bottomOffset = sp.bottomOffset
                        val pctInt = (sp.chapterFraction * 100f).roundToInt().coerceIn(0, 100)
                        if (scrollPercent != pctInt) scrollPercent = pctInt
                        if (visible.offset == Int.MAX_VALUE) move(visible.copy(offset = sp.topOffset))
                        if (!previewing) {
                            if (sp.settled && visible.offset != sp.topOffset) {
                                onProgress(visible.copy(offset = sp.topOffset))
                            }
                            entry.source?.let { source ->
                                val pct = (((visible.chapter + sp.chapterFraction) / book.chapters.size) * 100).roundToInt()
                                liveScroll.pendingSave = SourcePosition(visible.chapter.toUInt(), source.sourceOffset(sp.topOffset)) to pct
                                if (sp.settled) {
                                    flushPendingProgress(false)
                                } else {
                                    scrollSaveSeq++
                                }
                            }
                            if (!sp.isUserScroll) {
                                val existing = scrollHighWater[visible.chapter] ?: 0
                                scrollHighWater[visible.chapter] = maxOf(existing, sp.topOffset)
                            } else {
                                lastInteractionRef[0] = System.currentTimeMillis()
                                val hw = scrollHighWater[visible.chapter] ?: sp.topOffset
                                val targetEnd = if (sp.atBottom) sp.bottomOffset else sp.topOffset
                                if (targetEnd > hw) {
                                    charsRead += countChapterCharsInRange(
                                        entry,
                                        hw,
                                        targetEnd,
                                        book.language == BookLanguage.Korean,
                                    )
                                    scrollHighWater[visible.chapter] = targetEnd
                                }
                                if (sp.settled && charsRead - lastFlushedChars >= 80) {
                                    flushSession(false)
                                }
                            }
                        }
                    },
                    onChapterAdvance = handleChapterAdvance,
                    onScrollInteraction = { lastInteractionRef[0] = System.currentTimeMillis() },
                    hasPreviousChapter = visible.chapter > 0,
                    hasNextChapter = visible.chapter < book.chapters.lastIndex,
                    lookupPerformance = lookupPerformance,
                    onWordTap = handleWordTap,
                    onSelection = handleSelection,
                    onBlankTap = toggleControls.takeIf { tapToToggle || fullscreen },
                    onToggleControlsTap = toggleControls,
                    onPageSwipe = { forward -> (if (forward) next else previous)?.let(turnPage) },
                    modifier = Modifier.semantics {
                        if (tapToToggle || fullscreen) {
                            customActions = listOf(CustomAccessibilityAction(
                                if (fullscreen) "Show reading controls" else "Hide reading controls",
                            ) {
                                toggleControls()
                                true
                            })
                        }
                    },
                    chapterReady = isPageReady,
                    nextChapter = prefetchedNext,
                    loading = {
                        if (native != null) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            val failure = currentChapter?.error
                            if (failure == null) CircularProgressIndicator(Modifier.semantics { contentDescription = "Loading chapter" })
                            else Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                                Text(failure, color = p.red)
                                TextButton(onClick = { retryChapter++ }) { Text("Retry") }
                            }
                        }
                    }
                )
                }
                SlidingReaderControls(slide, fullscreen, overlayControls, towardTop = false) {
                    HorizontalDivider(color = p.border.copy(alpha = 0.6f))
                    if (liveAudioActive) {
                        LivePlaybackControls(
                            state = liveAudio,
                            onPrevious = ReadAloudEngine::previousSentence,
                            onRestart = ReadAloudEngine::restartSentence,
                            onPlayPause = ReadAloudEngine::togglePlayPause,
                            onNext = ReadAloudEngine::nextSentence,
                            onSettings = { panel = ReaderPanel.Playback },
                            onStop = ReadAloudEngine::stop,
                        )
                    } else if (spoken != null) {
                        PreviewPlaybackControls(
                            playing = playing,
                            hasPrevious = playbackIndex > 0,
                            hasNext = playbackIndex < sentences.lastIndex,
                            onPrevious = { beginPlaybackAt(playbackIndex - 1) },
                            onPlayPause = {
                                if (!playing) beginPlaybackAt(playbackIndex)
                                playing = !playing
                            },
                            onNext = { beginPlaybackAt(playbackIndex + 1) },
                            onSettings = { panel = ReaderPanel.Playback },
                            onStop = clearPeek,
                        )
                    }
                    val koreanBook = book.language == BookLanguage.Korean
                    val effCpm = trackerSettings.manualCpm(koreanBook).takeIf { it > 0 }
                        ?: languageTotals.measuredCpm30d
                        ?: if (koreanBook) 250 else 300
                    val chapterCharsTotal = remember(entry, koreanBook) {
                        countChapterCharsInRange(entry, 0, Int.MAX_VALUE, koreanBook)
                    }
                    val chapterCharsReadNow = remember(entry, page, scrollPercent, isContinuous, koreanBook) {
                        if (isContinuous) ((chapterCharsTotal * scrollPercent) / 100)
                        else page?.let { countChapterCharsInRange(entry, 0, it.next ?: Int.MAX_VALUE, koreanBook) } ?: 0
                    }
                    val chapterPct = if (isContinuous) scrollPercent
                    else page?.let { (((it.lastIndex + 1f) / it.count.coerceAtLeast(1)) * 100f).roundToInt() } ?: 0
                    val bookPct = (((visible.chapter + chapterPct / 100f) / book.chapters.size.coerceAtLeast(1)) * 100f).roundToInt().coerceIn(0, 100)
                    val nf = remember { java.text.NumberFormat.getIntegerInstance() }
                    val extraMetrics = buildList {
                        if (bottomBarSettings.sessionTime) {
                            val t = if (trackerSettings.goalListening) readingSeconds + listenSeconds else readingSeconds
                            add(if (timerPaused) "⏸ ${formatReadingDuration(t)}" else formatReadingDuration(t))
                        }
                        if (bottomBarSettings.sessionChars) {
                            val c = if (trackerSettings.goalListening) charsRead + listenChars else charsRead
                            add("${nf.format(c)} ch")
                        }
                        if (bottomBarSettings.sessionSpeed) {
                            val spd = if (trackerSettings.speedAudio) {
                                computeSpeedCpm(charsRead + audioChars, readingSeconds.toDouble() + audioSeconds)
                            } else {
                                computeSpeedCpm(charsRead, readingSeconds.toDouble())
                            }
                            if (spd != null) add("${nf.format(spd)}/m")
                        }
                        if (bottomBarSettings.chapterTimeLeft && chapterCharsTotal > 0) {
                            val remSecs = (((chapterCharsTotal - chapterCharsReadNow).coerceAtLeast(0).toDouble() / effCpm) * 60.0).toInt()
                            add("Ch ${formatMinutesShort(remSecs)} left")
                        }
                        if (bottomBarSettings.bookTimeLeft && bookTotalChars > 0) {
                            val remBookChars = (bookTotalChars * (1.0 - bookPct / 100.0)).toInt().coerceAtLeast(0)
                            val remSecs = ((remBookChars.toDouble() / effCpm) * 60.0).toInt()
                            add("Book ${formatMinutesShort(remSecs)} left")
                        }
                        if (bottomBarSettings.chapterChars && chapterCharsTotal > 0) {
                            add("${nf.format(chapterCharsReadNow)}/${nf.format(chapterCharsTotal)}")
                        }
                        if (bottomBarSettings.bookChars && bookTotalChars > 0) {
                            val doneBook = (bookTotalChars * (bookPct / 100.0)).toInt()
                            add("${nf.format(doneBook)}/${nf.format(bookTotalChars)}")
                        }
                        if (bottomBarSettings.chapterPercent) add("Ch $chapterPct%")
                        if (bottomBarSettings.bookPercent) add("Book $bookPct%")
                    }
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        GlyphButton(Glyph.Previous, if (isContinuous) "Scroll up" else "Previous page", enabled = previous != null) { stepViewport(false) }
                        Column(
                            Modifier.weight(1f).clickable { panel = ReaderPanel.Session },
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(chapterIndicator.orEmpty(), color = p.muted, style = MaterialTheme.typography.bodySmall)
                                if (bottomBarSettings.pageNumber) {
                                    if (isContinuous) {
                                        Text(
                                            "Scroll · $scrollPercent%",
                                            color = p.accentText,
                                            style = MaterialTheme.typography.labelSmall,
                                        )
                                    } else {
                                        page?.let {
                                            val label = if (it.firstIndex == it.lastIndex) {
                                                "Page ${it.firstIndex + 1} of ${it.count}"
                                            } else {
                                                "Pages ${it.firstIndex + 1}–${it.lastIndex + 1} of ${it.count}"
                                            }
                                            Text(label, color = p.accentText, style = MaterialTheme.typography.labelSmall)
                                        }
                                    }
                                }
                            }
                            if (extraMetrics.isNotEmpty()) {
                                Text(
                                    extraMetrics.joinToString(" · "),
                                    color = p.muted,
                                    style = MaterialTheme.typography.labelSmall,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            ProgressLine(progress, p.accent, Modifier.fillMaxWidth())
                        }
                        GlyphButton(Glyph.Next, if (isContinuous) "Scroll down" else "Next page", enabled = next != null) { stepViewport(true) }
                    }
                    if (bottomBarSettings.goalBar && (trackerSettings.dailyGoalMinutes > 0 || trackerSettings.dailyGoalChars > 0)) {
                        val timeGoalProg = if (trackerSettings.dailyGoalMinutes > 0) {
                            (effTodaySecs.toFloat() / (trackerSettings.dailyGoalMinutes * 60f)).coerceIn(0f, 1f)
                        } else 0f
                        val charGoalProg = if (trackerSettings.dailyGoalChars > 0) {
                            (effTodayChars.toFloat() / trackerSettings.dailyGoalChars.toFloat()).coerceIn(0f, 1f)
                        } else 0f
                        val goalFrac = maxOf(timeGoalProg, charGoalProg)
                        Box(Modifier.fillMaxWidth().height(2.dp).background(p.border.copy(alpha = 0.25f))) {
                            Box(Modifier.fillMaxWidth(goalFrac).height(2.dp).background(p.teal))
                        }
                    }
                }
            },
        ) { children, constraints ->
            val (toolbar, viewport, progressBar) = children
            val barConstraints = constraints.copy(minHeight = 0)
            val top = toolbar.measure(barConstraints)
            val bottom = progressBar.measure(barConstraints)
            val pageTop = if (overlayControls) 0 else top.height
            val pageBottom = if (overlayControls) 0 else bottom.height
            val pageHeight = (constraints.maxHeight - pageTop - pageBottom).coerceAtLeast(0)
            val pageView = viewport.measure(Constraints.fixed(constraints.maxWidth, pageHeight))
            layout(constraints.maxWidth, constraints.maxHeight) {
                pageView.placeRelative(0, pageTop)
                top.placeRelative(0, 0, zIndex = 1f)
                bottom.placeRelative(0, constraints.maxHeight - bottom.height, zIndex = 1f)
            }
        }

        if (lookupOpen || lookupPrepared) {
            val retained = preloadedLookup?.takeIf { it.first == selectedText }?.second
            val groups = if (lookupOpen) {
                val syncLookup = remember(selectedText, retained) { retained ?: cachedLookup(selectedText) }
                val lookupResults by produceState(syncLookup, selectedText) {
                    if (syncLookup != null) {
                        value = syncLookup
                    } else {
                        val fetched = lookupWord(selectedText)
                        preloadedLookup = selectedText to fetched
                        value = fetched
                    }
                }
                syncLookup ?: lookupResults
            } else {
                retained
            }
            // Shown for a second: counted as a lookup of the first headword (desktop `note_dwell`).
            val dwellTerm = groups?.firstOrNull()?.term?.takeIf { lookupOpen && native != null }
            if (dwellTerm != null) {
                LaunchedEffect(groups) {
                    delay(1000)
                    onLookedUp(dwellTerm, book.language == BookLanguage.Korean)
                }
            }
            val tools: (() -> Unit)? = selectionPosition?.let { location ->
                {
                    groups?.firstOrNull()?.term?.let { primaryTerm ->
                        selectedText = primaryTerm
                        selectionEnd = location.offset + primaryTerm.length
                    }
                    panel = ReaderPanel.Selection
                }
            }
            ReaderLookupSheet(
                visible = lookupOpen,
                groups = groups,
                selectedText = selectedText,
                language = book.language,
                sample = native == null,
                knownWords = knownWords,
                hasDictionaries = hasDictionaries,
                vocabVersion = vocabVersion,
                knowledgeStatus = wordKnowledgeStatus,
                onMarkKnown = onSetWordKnown,
                isName = isName,
                onToggleName = onToggleName,
                wordInfo = wordInfo,
                wordInfoVersion = wordInfoVersion,
                onSampleMarkKnown = onKnownWord,
                onAnki = { word, meaning -> openAnkiCard(word, meaning, ReaderPanel.Lookup) },
                onAnkiGroup = { grp, typedR, typedD -> openAnkiGroupCard(grp, typedR, typedD, ReaderPanel.Lookup) },
                quickAddAnki = ankiState.resolveCardDestination(book.language == BookLanguage.Korean) != null,
                onQuickAddAnki = { grp, typedR, typedD ->
                    val matchLen = grp.matchedLength.takeIf { it > 0 } ?: grp.term.length
                    val cloze = selectionPosition?.let { extractSurroundingCloze(entry, it.offset, matchLen, grp.term) }
                        ?: AnkiSentenceCloze(body = grp.term)
                    val ctx = AnkiCardContext(
                        word = grp.term,
                        korean = book.language == BookLanguage.Korean,
                        bookTitle = book.title,
                        cloze = cloze,
                        group = grp,
                        typedReading = typedR,
                        typedDefinition = typedD,
                        frequencyDictTitles = dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }.map { it.title },
                        bookId = book.id,
                        chapterSpine = visible.chapter,
                    )
                    onQuickAddAnkiCard(ctx, book.language)
                },
                onQuickAddPlainAnki = { term ->
                    val cloze = selectionPosition?.let { extractSurroundingCloze(entry, it.offset, term.length, term) }
                        ?: AnkiSentenceCloze(body = term)
                    val ctx = AnkiCardContext(
                        word = term,
                        korean = book.language == BookLanguage.Korean,
                        bookTitle = book.title,
                        cloze = cloze,
                        frequencyDictTitles = dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }.map { it.title },
                        bookId = book.id,
                        chapterSpine = visible.chapter,
                    )
                    onQuickAddAnkiCard(ctx, book.language)
                },
                checkAnkiDuplicate = onCheckAnkiDuplicate,
                ankiReady = ankiState.connection == AnkiConnectionState.Ready,
                onTools = tools,
                performance = lookupPerformance,
                performanceId = lookupPerformanceId.takeIf { lookupOpen },
                wordSpan = lookupWordSpan,
                popupSettings = popupSettings,
                dictionaries = dictionaries,
                appPalette = p,
                onLookupCrossRef = lookupWord,
                onDismiss = {
                    lookupPerformance.cancel()
                    lookupPerformanceId = null
                    dismissPanel()
                },
            )
        }
        glowStart?.let { start -> GoalGlow(start) { if (glowStart == start) glowStart = null } }
        MascotGoalCheerOverlay(
            visible = mascotCheerVisible,
            onDismiss = { mascotCheerVisible = false },
            modifier = Modifier.align(Alignment.BottomEnd),
        )
    }

    val activePanel = panel ?: return@ReaderChrome
    if (activePanel == ReaderPanel.Lookup) return@ReaderChrome
    ModalBottomSheet(
        onDismissRequest = dismissPanel,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (BuildConfig.EREADER_BUILD) p.base else BottomSheetDefaults.ContainerColor,
        scrimColor = if (BuildConfig.EREADER_BUILD) Color.Transparent else BottomSheetDefaults.ScrimColor,
        dragHandle = {
            if (BuildConfig.EREADER_BUILD) {
                Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                    HorizontalDivider(thickness = 1.5.dp, color = p.border)
                    BottomSheetDefaults.DragHandle(color = p.border)
                }
            } else {
                BottomSheetDefaults.DragHandle()
            }
        },
    ) {
        when (activePanel) {
            ReaderPanel.Contents -> {
                ReaderContents(book, native, position, contentsError) { chapter, fragment ->
                    clearPeek()
                    if (fragment == null) {
                        peek = ReaderPosition(chapter)
                        panel = null
                    } else {
                        pendingContents = chapter to fragment
                    }
                }
                return@ModalBottomSheet
            }
            ReaderPanel.Find -> {
                ReaderFind(
                    book = book,
                    native = native,
                    query = query,
                    keepOpen = keepFindOpen,
                    onKeepOpen = { keepFindOpen = it },
                    onQuery = { query = it },
                ) { hits, idx, stayOpen ->
                    val hit = hits.getOrNull(idx) ?: return@ReaderFind
                    stopPlayback()
                    savedPreviewLabel = null
                    searchHits = hits
                    searchHitIndex = idx
                    peek = hit.position
                    searchHit = hit.position
                    matchLength = hit.length
                    if (!stayOpen) panel = null
                }
                return@ModalBottomSheet
            }
            ReaderPanel.VnBacklog -> {
                val slides = remember(entry, vnSettings.grouping, vnSettings.keepDialogue) { buildVnSlides(entry, vnSettings) }
                val curIdx = slides.indexForOffset(visible.offset)
                VnChapterBacklogSheet(
                    chapterTitle = entry.title,
                    slides = slides,
                    currentIndex = curIdx,
                    onJump = { idx ->
                        val target = slides.getOrNull(idx) ?: return@VnChapterBacklogSheet
                        val pos = ReaderPosition(visible.chapter, target.utf16Start)
                        if (previewing) peek = pos else onProgress(pos)
                        panel = null
                    },
                    onReplaySlide = if (book.imported != null) { slide ->
                        startLiveReadAloud(visible.chapter, slide.utf16Start)
                    } else null,
                    onClose = { panel = null },
                )
                return@ModalBottomSheet
            }
            else -> Unit
        }
        val sheetScroll = rememberScrollState()
        val sheetJumpScroll = BuildConfig.EREADER_BUILD && einkSettings.paginatedLists
        Column(
            Modifier
                .fillMaxWidth()
                .einkPageJumpScroll(sheetScroll, enabled = sheetJumpScroll)
                .verticalScroll(
                    state = sheetScroll,
                    enabled = !sheetJumpScroll,
                    flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
                )
                .padding(
                    start = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                    end = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                    bottom = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                ),
            verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 4.dp else 9.dp),
        ) {
            if (activePanel in listOf(ReaderPanel.Novel, ReaderPanel.Backlog, ReaderPanel.Translation) ||
                (activePanel == ReaderPanel.Playback && !liveAudioActive)
            ) {
                if (preparedSentences == null || modeLocation != null) {
                    Text("Preparing sample text…", color = p.muted)
                    return@Column
                }
                if (sentences.isEmpty()) {
                    Text("There are no sentences in this book.", color = p.muted)
                    return@Column
                }
            }
            when (activePanel) {
                ReaderPanel.Contents, ReaderPanel.Find, ReaderPanel.VnBacklog -> Unit
                ReaderPanel.Appearance -> {
                    ReadingAppearancePanel(
                        layout, { layout = it; saveDisplay() }, theme, { panel = ReaderPanel.Theme }, tapToToggle, onTapToToggle,
                        language = book.language, onFonts = { panel = ReaderPanel.Fonts },
                        onVnSettings = { panel = ReaderPanel.VnSettings },
                    )
                    ActionRow("Vocabulary highlighting", vocabMode.label) { panel = ReaderPanel.VocabularyHighlights }
                }
                ReaderPanel.VnSettings -> VnSettingsPanel(
                    settings = vnSettings,
                    vertical = layout.vertical,
                    onVertical = { v -> layout = layout.copy(vertical = v); saveDisplay() },
                    onChange = { nextVn -> vnSettings = nextVn; vnStore.save(nextVn) },
                    onExitVn = {
                        layout = layout.copy(visualNovel = false)
                        saveDisplay()
                        panel = null
                    },
                    onBack = { panel = ReaderPanel.Appearance },
                )
                ReaderPanel.VocabularyHighlights -> VocabularyHighlightPanel(
                    mode = vocabMode,
                    decoration = vocabDecoration,
                    ankiMarks = vocabAnkiMarks,
                    onMode = {
                        vocabMode = it
                        saveVocabHighlightPrefs(readerPrefs, it, vocabDecoration)
                    },
                    onDecoration = {
                        vocabDecoration = it
                        saveVocabHighlightPrefs(readerPrefs, vocabMode, it)
                    },
                    onAnkiMarks = {
                        vocabAnkiMarks = it
                        saveVocabAnkiMarks(readerPrefs, it)
                    },
                ) { panel = ReaderPanel.Appearance }
                ReaderPanel.Fonts -> ReaderFontPanel(
                    layout, { layout = it; saveDisplay() }, book.language,
                ) { panel = ReaderPanel.Appearance }
                ReaderPanel.Theme -> if (!BuildConfig.EREADER_BUILD) {
                    ReaderThemePanel(
                        theme, pageColor, textColor, entry.paragraphs.firstOrNull()?.take(65) ?: entry.title, { theme = it; saveDisplay() },
                        onColors = { paper, ink ->
                            theme = ReaderTheme.Custom
                            pageColor = paper
                            textColor = ink
                            saveDisplay()
                        },
                        onBack = { panel = ReaderPanel.Appearance },
                        app = appPalette,
                        customColors = customColors,
                        onCustomColors = { cc ->
                            theme = ReaderTheme.Custom
                            pageColor = cc.page
                            textColor = cc.ink
                            customColors = cc
                            saveDisplay()
                        },
                    )
                } else {
                    panel = ReaderPanel.Appearance
                }
                ReaderPanel.Actions -> {
                    SectionHeading("Reading tools")
                    ActionRow("Find in book", glyph = Glyph.Search) { panel = ReaderPanel.Find }
                    if (book.imported != null && onOpenLastingTales != null) {
                        val compact = BuildConfig.EREADER_BUILD
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clickable {
                                    panel = null
                                    onOpenLastingTales(visible.chapter)
                                }
                                .padding(horizontal = if (compact) 10.dp else 14.dp, vertical = if (compact) 6.dp else 13.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(if (compact) 10.dp else 14.dp),
                        ) {
                            LastingTalesIcon(if (compact) 18.dp else 21.dp, if (lastingTalesActive) p.mauve else p.accent)
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (compact) 1.dp else 3.dp)) {
                                Text("LastingTales", style = MaterialTheme.typography.titleSmall, color = p.text)
                                Text(
                                    lastingTalesSummary ?: "Link book, edit counts, or post progress",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = p.muted,
                                )
                            }
                            Symbol(Glyph.Next, p.muted, 18)
                        }
                    }
                    ReaderSavedItemsStatus(saved)
                    val bookmarks = items.filter { it.passage == null && it.position.chapter in book.chapters.indices }
                    val currentBookmark = page?.let { measured ->
                        bookmarks.lastOrNull {
                            it.position.chapter == visible.chapter && it.position.offset >= measured.start &&
                                (measured.next == null || it.position.offset < measured.next)
                        }
                    }
                    if (saved.canEdit && page != null) {
                        if (currentBookmark != null) {
                            ActionRow("Manage bookmark", glyph = Glyph.Bookmark) {
                                activeItemId = currentBookmark.id
                                detailReturn = ReaderPanel.Actions
                                panel = ReaderPanel.SavedItem
                            }
                        } else {
                            ActionRow("Bookmark this page", glyph = Glyph.Bookmark) {
                                val bookmark = ReaderSavedItem(startOfPage)
                                saved.add(bookmark) { panel = null }
                            }
                        }
                    }
                    bookmarks.lastOrNull()?.let { bookmark ->
                        ActionRow("Go to bookmark", book.chapters[bookmark.position.chapter].title) {
                            openSavedLocation(bookmark)
                        }
                    }
                    ActionRow("Saved passages and bookmarks", glyph = Glyph.Books) { panel = ReaderPanel.SavedItems }
                    // Read aloud works from any page (it moves on to the next text), so it never hides.
                    if (book.imported != null) {
                        if (liveAudioActive) {
                            val statusWord = if (liveAudio.playing) "Playing" else "Paused"
                            val detailText = if (liveAudio.sourceLabel.isNotBlank()) {
                                "${liveAudio.sourceLabel} · $statusWord"
                            } else {
                                statusWord
                            }
                            ActionRow(
                                "Read aloud controls",
                                detailText,
                                glyph = if (liveAudio.playing) Glyph.Pause else Glyph.Play,
                            ) {
                                panel = ReaderPanel.Playback
                            }
                        } else {
                            ActionRow(
                                "Read aloud",
                                if (preferNativeAudio && selectedVoiceProfile == null) chapterNativeAudioLabel else null,
                                glyph = Glyph.Play,
                            ) {
                                panel = null
                                startLiveReadAloud(startOfPage.chapter, startOfPage.offset)
                            }
                        }
                    }
                    if (entry.paragraphs.isNotEmpty()) {
                        ActionRow(
                            if (layout.visualNovel) "Visual Novel options" else "Visual Novel mode",
                            if (layout.visualNovel) "Active" else "Full-screen dialogue cards",
                        ) {
                            if (layout.visualNovel) {
                                panel = ReaderPanel.VnSettings
                            } else {
                                layout = layout.copy(visualNovel = true, continuousScroll = false)
                                saveDisplay()
                                panel = null
                            }
                        }
                        if (book.imported == null) {
                            ActionRow("Read aloud", glyph = Glyph.Play) { openMode(ReaderPanel.Playback, visible) }
                            if (!BuildConfig.EREADER_BUILD) {
                                ActionRow("Translate this sentence") { openMode(ReaderPanel.Translation, visible) }
                            }
                        }
                    }
                    if (BuildConfig.EREADER_BUILD || einkSettings.fullRefreshCadence > 0 || einkSettings.useOnyxEpd) {
                        ActionRow(
                            "Full screen refresh",
                            "Clear E-Ink ghosting now",
                            glyph = Glyph.Restart,
                        ) {
                            panel = null
                            einkRefresh.triggerFullRefresh(einkSettings, hostView)
                        }
                    }
                    ActionRow("Reading session", glyph = Glyph.Today) { panel = ReaderPanel.Session }
                }
                ReaderPanel.Selection -> {
                    SectionHeading("Selected text")
                    Text(selectedText, color = p.muted)
                    ActionRow("Look up selection", glyph = Glyph.Search) {
                        lookupPerformance.cancel()
                        lookupPerformanceId = null
                        val cached = cachedLookup(selectedText)
                        lookupWordSpan = null
                        if (cached != null) {
                            preloadedLookup = selectedText to cached
                            panel = ReaderPanel.Lookup
                        } else {
                            pendingLookupJob?.cancel()
                            pendingLookupJob = lookupScope.launch {
                                val results = lookupWord(selectedText)
                                preloadedLookup = selectedText to results
                                panel = ReaderPanel.Lookup
                            }
                        }
                    }
                    ActionRow("Copy selection") {
                        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        clipboard?.setPrimaryClip(ClipData.newPlainText("Yedu", selectedText))
                        panel = null
                    }
                    ReaderSavedItemsStatus(saved)
                    selectionPosition?.let { location ->
                        if (selectedItem == null && saved.canEdit) {
                            ActionRow("Save passage", glyph = Glyph.Bookmark) {
                                val item = ReaderSavedItem(location, selectionEnd, selectedText)
                                saved.add(item)
                            }
                        } else if (selectedItem != null) {
                            ActionRow("Passage saved", glyph = Glyph.Bookmark) {
                                activeItemId = selectedItem.id
                                detailReturn = ReaderPanel.Selection
                                panel = ReaderPanel.SavedItem
                            }
                        }
                        if (saved.canEdit) {
                            ActionRow(if (selectedItem?.note.isNullOrBlank()) "Add note" else "Edit note") {
                                activeItemId = selectedItem?.id
                                noteDraft = selectedItem?.note.orEmpty()
                                editReturn = ReaderPanel.Selection
                                panel = ReaderPanel.Note
                            }
                        }
                        ActionRow("Export quote", glyph = Glyph.Export) {
                            openQuote(selectedText, location, ReaderPanel.Selection)
                        }
                        ActionRow("Create Anki card") { openAnkiCard(selectedText, "", ReaderPanel.Selection) }
                        if (entry.paragraphs.isNotEmpty()) {
                            if (book.imported != null) {
                                ActionRow("Read aloud from here", glyph = Glyph.Play) {
                                    panel = null
                                    startLiveReadAloud(location.chapter, location.offset)
                                }
                            } else {
                                ActionRow("Read aloud from here", glyph = Glyph.Play) { openMode(ReaderPanel.Playback, location) }
                                ActionRow("Translate sentence") { openMode(ReaderPanel.Translation, location) }
                            }
                        }
                    }
                }
                ReaderPanel.Lookup -> Unit
                ReaderPanel.SavedItems -> {
                    ReaderSavedItemsList(book, saved, savedQuery, { savedQuery = it }) {
                        activeItemId = it.id
                        detailReturn = ReaderPanel.SavedItems
                        panel = ReaderPanel.SavedItem
                    }
                }
                ReaderPanel.SavedItem -> {
                    SectionHeading(activeItem?.label ?: "Saved item", "Back") { panel = detailReturn }
                    ReaderSavedItemsStatus(saved)
                    activeItem?.let { item ->
                        val chapter = book.chapters.getOrNull(item.position.chapter)
                        chapter?.let { Text(it.title, color = p.muted) }
                        item.passage?.let { Text(it, style = MaterialTheme.typography.bodyLarge) }
                        if (item.note.isNotBlank()) Text(item.note, color = p.muted)
                        if (chapter != null) {
                            ActionRow("Open in reader", glyph = Glyph.Open) { openSavedLocation(item) }
                        }
                        if (saved.canEdit) {
                            ActionRow(if (item.note.isEmpty()) "Add note" else "Edit note") {
                                noteDraft = item.note
                                editReturn = ReaderPanel.SavedItem
                                panel = ReaderPanel.Note
                            }
                            TextButton(onClick = { panel = ReaderPanel.RemoveSavedItem }) {
                                Text("Remove saved item", color = p.red)
                            }
                        }
                        item.passage?.let { text ->
                            ActionRow("Export quote", glyph = Glyph.Export) {
                                openQuote(text, item.position, ReaderPanel.SavedItem)
                            }
                            ActionRow("Create Anki card") { openAnkiCard(text, item.note, ReaderPanel.SavedItem) }
                        }
                    }
                }
                ReaderPanel.Note -> {
                    val original = activeItem?.note.orEmpty()
                    val note = noteDraft.trim()
                    SectionHeading(if (original.isEmpty()) "Add note" else "Edit note", "Cancel") { panel = editReturn }
                    ReaderSavedItemsStatus(saved)
                    val attachedText = activeItem?.passage ?: selectedText.takeIf { editReturn == ReaderPanel.Selection }
                    attachedText?.let { Text(it, color = p.muted) }
                    OutlinedTextField(
                        noteDraft, { noteDraft = it }, Modifier.fillMaxWidth(), minLines = 3,
                        label = { Text("Private note") },
                    )
                    Button(
                        enabled = saved.canEdit && note != original && (activeItem != null || selectionPosition != null),
                        onClick = {
                            val item = activeItem ?: selectionPosition?.let { ReaderSavedItem(it, selectionEnd, selectedText) }
                            item?.let { saved.saveNote(it, note) { panel = editReturn } }
                        },
                    ) { Text("Save note") }
                }
                ReaderPanel.RemoveSavedItem -> {
                    SectionHeading("Remove saved item?")
                    ReaderSavedItemsStatus(saved)
                    if (!activeItem?.note.isNullOrEmpty()) Text("The attached note will be removed too.", color = p.muted)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = { panel = ReaderPanel.SavedItem }) { Text("Cancel") }
                        Button(
                            enabled = saved.canEdit && activeItem != null,
                            onClick = {
                                activeItemId?.let { saved.remove(it) { panel = detailReturn } }
                            },
                        ) { Text("Remove") }
                    }
                }
                ReaderPanel.Quote -> QuoteExportPanel(
                    quoteText, book, quoteChapter, pagePalette, layout, quoteOptions,
                    { quoteOptions = it; quoteStore.save(it) },
                ) { panel = quoteReturn }
                ReaderPanel.Anki -> AnkiDroidCardSheet(
                    cardContext = AnkiCardContext(
                        word = cardText,
                        korean = book.language == BookLanguage.Korean,
                        bookTitle = book.title,
                        cloze = cardCloze,
                        group = cardGroup,
                        typedReading = cardTypedReading,
                        typedDefinition = cardTypedDef,
                        plainMeaningFallback = cardMeaning,
                        frequencyDictTitles = dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }.map { it.title },
                        bookId = book.id,
                        chapterSpine = visible.chapter,
                    ),
                    anki = ankiState,
                    onRefreshAnki = onRefreshAnki,
                    onCheckDuplicate = onCheckAnkiDuplicate,
                    onAddNoteFields = { k, f, h, ctx -> onAddAnkiNoteFields(k, f, h, ctx, book.language) },
                    onBack = { panel = cardReturn },
                )
                ReaderPanel.Novel -> sentences.getOrNull(novelIndex)?.let { sentence ->
                    VisualNovelCard(
                        sentence, book.chapters[sentence.position.chapter].title, novelIndex, sentences.size,
                        onPrevious = { openNovelCard(novelIndex - 1) },
                        onNext = { openNovelCard(novelIndex + 1) },
                        onBacklog = { panel = ReaderPanel.Backlog },
                        onContinue = {
                            clearPeek()
                            onProgress(sentence.position)
                            panel = null
                        },
                    )
                }
                ReaderPanel.Backlog -> NovelBacklog(book, sentences, novelHistory, { panel = ReaderPanel.Novel }, openNovelCard)
                ReaderPanel.Playback -> if (liveAudioActive) {
                    LiveReadAloudSheet(
                        state = liveAudio,
                        nativeAudioLabel = chapterNativeAudioLabel,
                        tapToJump = tapToJumpAudio,
                        onTapToJump = { tapToJumpAudio = it },
                        voiceProfiles = bookVoiceProfiles,
                        selectedProfileId = selectedVoiceProfile,
                        onSelectProfile = { profileId ->
                            selectedVoiceProfile = profileId
                            onSelectVoiceProfile(profileId)
                            startLiveReadAloud(liveAudio.spine, liveAudio.utf16Start, forceProfile = profileId != null)
                        },
                        onSpeed = ReadAloudEngine::setSpeed,
                        onPlayPause = ReadAloudEngine::togglePlayPause,
                        onPrevious = ReadAloudEngine::previousSentence,
                        onRestart = ReadAloudEngine::restartSentence,
                        onNext = ReadAloudEngine::nextSentence,
                        onStop = {
                            ReadAloudEngine.stop()
                            panel = null
                        },
                    )
                } else {
                    sentences.getOrNull(playbackIndex)?.let { sentence ->
                        ReadAloudPreview(sentence, playbackRate, { playbackRate = it }) {
                            beginPlaybackAt(playbackIndex)
                            playing = true
                            panel = null
                        }
                    }
                }
                ReaderPanel.Translation -> sentences.getOrNull(translationIndex)?.let { sentence ->
                    ReaderTranslationPreview(sentence) {
                        clearPeek()
                        savedPreviewLabel = "Translation source"
                        peek = sentence.position
                        panel = null
                    }
                }
                ReaderPanel.Session -> ReaderSessionStats(
                    seconds = readingSeconds,
                    chars = charsRead,
                    pages = pageTurns,
                    chapter = position.chapter,
                    total = book.chapters.size,
                    bookTotals = bookTotals,
                    korean = book.language == BookLanguage.Korean,
                    listenSeconds = listenSeconds,
                    listenChars = listenChars,
                    audioSeconds = audioSeconds,
                    audioChars = audioChars,
                    todaySummary = todaySummary,
                    languageTotals = languageTotals,
                    trackerSettings = trackerSettings,
                    bottomBarSettings = bottomBarSettings,
                    timerPaused = timerPaused,
                    onTogglePause = {
                        timerPaused = !timerPaused
                        if (!timerPaused) {
                            lastInteractionRef[0] = System.currentTimeMillis()
                            idleTrimmed = false
                        }
                    },
                    onDiscardSession = {
                        val oldId = sessionId
                        readingSeconds = 0
                        charsRead = 0
                        charDebt = 0
                        creditedFinish = false
                        pageTurns = 0
                        listenSeconds = 0
                        listenChars = 0
                        audioSeconds = 0.0
                        audioChars = 0
                        countedPages.clear()
                        scrollHighWater.clear()
                        sessionId = UUID.randomUUID().toString()
                        sessionStartMs = System.currentTimeMillis()
                        sessionDayEpoch = localReadingDayEpoch(trackerSettings.dayStartHour)
                        onDiscardSession(oldId)
                    },
                    onUpdateTrackerSettings = onUpdateTrackerSettings,
                    onUpdateBottomBarSettings = onUpdateBottomBarSettings,
                )
            }
        }
        EInkFullRefreshOverlay(einkRefresh.flashNonce)
    }
    }
}

@Composable
private fun SlidingReaderControls(
    slide: State<Float>,
    hidden: Boolean,
    overlay: Boolean,
    towardTop: Boolean,
    content: @Composable ColumnScope.() -> Unit,
) {
    val backdrop = if (overlay) {
        val verticalInset = if (towardTop) WindowInsetsSides.Top else WindowInsetsSides.Bottom
        val bg = if (BuildConfig.EREADER_BUILD) LocalYedu.current.base else LocalYedu.current.base.copy(alpha = 0.96f)
        Modifier.background(bg).windowInsetsPadding(
            WindowInsets.systemBarsIgnoringVisibility.only(WindowInsetsSides.Horizontal + verticalInset),
        )
    } else {
        Modifier.background(LocalYedu.current.base)
    }
    Box(Modifier.fillMaxWidth().clipToBounds()) {
        val accessibility = if (hidden) {
            Modifier.clearAndSetSemantics { hideFromAccessibility() }
        } else {
            Modifier
        }
        Column(
            Modifier.fillMaxWidth().graphicsLayer {
                val distance = size.height * slide.value
                translationY = if (towardTop) -distance else distance
            }.then(backdrop).then(accessibility),
            content = content,
        )
    }
}

internal fun countChapterCharsInRange(
    entry: ReaderChapter,
    startOffset: Int,
    endOffset: Int,
    korean: Boolean,
): Int {
    if (endOffset <= startOffset) return 0
    var counted = 0
    val starts = entry.source?.starts
    if (starts != null) {
        val found = starts.binarySearch(startOffset)
        var idx = (if (found >= 0) found else -found - 2).coerceAtLeast(0)
        while (idx < entry.paragraphs.size) {
            val pStart = starts[idx]
            if (pStart >= endOffset) break
            val paragraph = entry.paragraphs[idx]
            val pEnd = pStart + paragraph.length
            // Author's notes are shown but never counted.
            if (pEnd > startOffset && entry.source?.paragraphStyles?.get(idx)?.uncounted != true) {
                val from = (startOffset - pStart).coerceIn(0, paragraph.length)
                val to = (endOffset - pStart).coerceIn(from, paragraph.length)
                if (to > from) counted += countReadingChars(paragraph.substring(from, to), korean)
            }
            idx++
        }
    } else {
        entry.forEachParagraph { _, pStart, paragraph ->
            val pEnd = pStart + paragraph.length
            if (pEnd > startOffset && pStart < endOffset) {
                val from = (startOffset - pStart).coerceIn(0, paragraph.length)
                val to = (endOffset - pStart).coerceIn(from, paragraph.length)
                if (to > from) counted += countReadingChars(paragraph.substring(from, to), korean)
            }
        }
    }
    return counted
}

private fun extractSurroundingCloze(
    chapter: ReaderChapter,
    offset: Int,
    matchLength: Int,
    fallbackWord: String,
): AnkiSentenceCloze {
    var result: AnkiSentenceCloze? = null
    chapter.forEachParagraph { _, pStart, paragraph ->
        if (result != null) return@forEachParagraph
        val pEnd = pStart + paragraph.length
        if (offset in pStart..pEnd) {
            val rel = (offset - pStart).coerceIn(0, paragraph.length)
            result = extractSentenceCloze(paragraph, rel, matchLength, fallbackWord)
        }
    }
    return result ?: AnkiSentenceCloze(body = fallbackWord)
}

/** How long the goal-met glow lasts, in seconds (as on desktop). */
private const val GLOW_SECS = 5f

/**
 * The desktop's goal-met glow: a rainbow round the edge of the screen, its
 * hues turning, fading in, then out by [GLOW_SECS]. Draws only; touches pass through.
 */
@Composable
private fun GoalGlow(start: Long, onDone: () -> Unit) {
    if (BuildConfig.EREADER_BUILD) {
        LaunchedEffect(start) { onDone() }
        return
    }
    val clock = remember(start) { androidx.compose.animation.core.Animatable(0f) }
    LaunchedEffect(start) {
        clock.animateTo(
            GLOW_SECS,
            tween((GLOW_SECS * 1000).toInt(), easing = androidx.compose.animation.core.LinearEasing),
        )
        onDone()
    }
    val paint = remember { android.graphics.Paint() }
    androidx.compose.foundation.Canvas(Modifier.fillMaxSize()) {
        val t = clock.value
        val up = (t / 0.4f).coerceIn(0f, 1f)
        val down = ((GLOW_SECS - t) / 1.5f).coerceIn(0f, 1f)
        var a = minOf(up, down)
        a = a * a * (3f - 2f * a)
        if (a <= 0f) return@Canvas
        val spin = t * 0.3f
        val breathe = 1f + 0.12f * kotlin.math.sin(t * 2f * Math.PI.toFloat() * 0.7f)
        val canvas = drawContext.canvas.nativeCanvas
        glowBand(canvas, paint, size.width, size.height, 30.dp.toPx() * breathe, 0.6f * a, 0f, spin, 12.dp.toPx())
        glowBand(canvas, paint, size.width, size.height, 4.dp.toPx(), 0.95f * a, 0.7f * a, spin, 12.dp.toPx())
    }
}

/**
 * A band [width] wide inside the edge of a [w]×[h] area, its hue going once round
 * the edge (turned by [spin]), [outer]/[inner] its opacity at each side.
 */
private fun glowBand(
    canvas: android.graphics.Canvas,
    paint: android.graphics.Paint,
    w: Float,
    h: Float,
    width: Float,
    outer: Float,
    inner: Float,
    spin: Float,
    step: Float,
) {
    val bw = minOf(width, w / 2f, h / 2f)
    val ox = floatArrayOf(0f, w, w, 0f)
    val oy = floatArrayOf(0f, 0f, h, h)
    val ix = floatArrayOf(bw, w - bw, w - bw, bw)
    val iy = floatArrayOf(bw, bw, h - bw, h - bw)
    val perimeter = 2f * (w + h)
    val hsv = floatArrayOf(0f, 0.85f, 1f)
    fun colour(hue: Float, alpha: Float): Int {
        hsv[0] = ((hue + spin) % 1f + 1f) % 1f * 360f
        return android.graphics.Color.HSVToColor((alpha * 255f).toInt().coerceIn(0, 255), hsv)
    }
    val verts = ArrayList<Float>()
    val colours = ArrayList<Int>()
    val indices = ArrayList<Short>()
    var along = 0f
    for (side in 0 until 4) {
        val next = (side + 1) % 4
        val len = kotlin.math.hypot(ox[next] - ox[side], oy[next] - oy[side])
        val n = kotlin.math.ceil(len / step).toInt().coerceAtLeast(1)
        for (k in 0..n) {
            val f = k.toFloat() / n
            val hue = (along + len * f) / perimeter
            val base = colours.size
            verts += ox[side] + (ox[next] - ox[side]) * f
            verts += oy[side] + (oy[next] - oy[side]) * f
            colours += colour(hue, outer)
            verts += ix[side] + (ix[next] - ix[side]) * f
            verts += iy[side] + (iy[next] - iy[side]) * f
            colours += colour(hue, inner)
            if (k > 0) {
                indices += (base - 2).toShort(); indices += (base - 1).toShort(); indices += base.toShort()
                indices += (base - 1).toShort(); indices += (base + 1).toShort(); indices += base.toShort()
            }
        }
        along += len
    }
    val v = verts.toFloatArray()
    val c = colours.toIntArray()
    val i = indices.toShortArray()
    canvas.drawVertices(
        android.graphics.Canvas.VertexMode.TRIANGLES, v.size, v, 0, null, 0, c, 0, i, 0, i.size, paint,
    )
}
