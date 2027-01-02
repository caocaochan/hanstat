package io.github.caocaochan.hanstat

import androidx.compose.runtime.key
import io.github.caocaochan.hanstat.readerbridge.ScriptTarget
import io.github.caocaochan.hanstat.readerbridge.statsShouldShowSessionSummary

import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.SystemClock
import android.text.format.DateFormat
import android.view.KeyEvent
import androidx.core.content.ContextCompat
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.ripple
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.Surface
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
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
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.caocaochan.hanstat.readerbridge.HighlightSpan
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.spokenFraction
import java.time.LocalDate
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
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

internal fun matchedLookupUtf16Range(
    text: String,
    group: DictionaryLookupGroup?,
): IntRange? {
    if (group == null) return null
    val lead = leadingLookupTrimOffset(text)
    if (group.matchedLength > 0 && lead < text.length) {
        val availableCodePoints = text.codePointCount(lead, text.length)
        if (availableCodePoints > 0) {
            val end = text.offsetByCodePoints(lead, group.matchedLength.coerceAtMost(availableCodePoints))
            if (end > lead) return lead until end
        }
    }
    val fallbackLen = group.term.length
    return if (fallbackLen > 0) lead until (lead + fallbackLen) else null
}

private fun leadingLookupTrimOffset(text: String): Int {
    var i = 0
    while (i < text.length) {
        val cp = text.codePointAt(i)
        if (!Character.isWhitespace(cp) && cp != 0x200B && cp != 0xFEFF && cp != 0x3000) {
            break
        }
        i += Character.charCount(cp)
    }
    return i
}

internal fun resolveLatinHighlightRanges(
    primary: DictionaryLookupGroup?,
    sliceStart: Int,
    chapterLength: Int,
): List<IntRange> {
    val flat = primary?.extraSpansUtf16 ?: return emptyList()
    if (flat.size < 2 || chapterLength <= 0) return emptyList()
    val out = ArrayList<IntRange>(flat.size / 2)
    var i = 0
    while (i + 1 < flat.size) {
        val s = (sliceStart + flat[i]).coerceIn(0, chapterLength)
        val e = (sliceStart + flat[i + 1]).coerceIn(s, chapterLength)
        if (e > s) out.add(s until e)
        i += 2
    }
    return out
}

/**
 * Isolated popup-dictionary state holder so tapping a word or dismissing the popup
 * recomposes ONLY [ReaderLookupOverlay], leaving the 2,500-line [ReaderScreen],
 * [ReaderViewport], toolbars, and reading timer completely untouched.
 */
@Stable
internal class ReaderLookupState {
    var visible by mutableStateOf(false)
    var selectedText by mutableStateOf("")
    var selectionPosition by mutableStateOf<ReaderPosition?>(null)
    var selectionEnd by mutableIntStateOf(0)
    var highlightRanges by mutableStateOf<List<IntRange>>(emptyList())
    var wordSpan by mutableStateOf<ClosedFloatingPointRange<Float>?>(null)
    var wordX by mutableFloatStateOf(Float.NaN)
    var preloadedLookup by mutableStateOf<Pair<String, List<DictionaryLookupGroup>>?>(null)
    var performanceId by mutableStateOf<Int?>(null)
    var pendingJob: Job? = null

    fun highlightRangesFor(chapter: Int): List<IntRange> {
        if (!visible) return emptyList()
        val pos = selectionPosition ?: return emptyList()
        if (pos.chapter != chapter) return emptyList()
        if (highlightRanges.isNotEmpty()) return highlightRanges
        val start = pos.offset
        val primary = preloadedLookup?.takeIf { it.first == selectedText }?.second?.firstOrNull()
        val matchedRange = matchedLookupUtf16Range(selectedText, primary)
        if (matchedRange != null) {
            return listOf((start + matchedRange.first) until (start + matchedRange.last + 1))
        }
        return if (selectionEnd > start) listOf(start until selectionEnd) else emptyList()
    }

    fun highlightRangeFor(chapter: Int): IntRange? = highlightRangesFor(chapter).firstOrNull()

    fun open(
        text: String,
        location: ReaderPosition?,
        endOffset: Int,
        span: ClosedFloatingPointRange<Float>?,
        results: List<DictionaryLookupGroup>,
        perfId: Int?,
        tapX: Float = Float.NaN,
        resolvedHighlights: List<IntRange> = emptyList(),
    ) {
        performanceId = perfId
        selectedText = text
        selectionPosition = location
        selectionEnd = endOffset
        highlightRanges = resolvedHighlights
        wordSpan = span
        wordX = tapX
        preloadedLookup = text to results
        visible = true
    }

    fun updateUnlisted(
        text: String,
        location: ReaderPosition,
        endOffset: Int,
        results: List<DictionaryLookupGroup>,
    ) {
        selectedText = text
        selectionPosition = location
        selectionEnd = endOffset
        highlightRanges = emptyList()
        preloadedLookup = text to results
    }

    fun hide() {
        pendingJob?.cancel()
        pendingJob = null
        performanceId = null
        visible = false
    }

    fun reopen() {
        visible = true
    }
}

/**
 * Isolated per-page / per-second HUD state so turning pages, scrolling, and 1 Hz timer ticks
 * recompose ONLY [ReaderBottomProgressRow] instead of the entire 2,500-line [ReaderScreen].
 */
@Stable
private class ReaderHudState {
    var page by mutableStateOf<ReaderPage?>(null)
    var scrollPercent by mutableIntStateOf(0)
    var charsRead by mutableIntStateOf(0)
    var readingSeconds by mutableIntStateOf(0)
    /** How many pixels the shown bottom bar covers of the page. */
    var barOverPage by mutableIntStateOf(0)
    var charDebt: Int = 0
    var liveOffset: Int = 0
    var pageTurns: Int = 0
    var lastVisible: ReaderPosition? = null
    var lastChapter: Int = Int.MIN_VALUE
    var lastLayout: ReaderLayout? = null

    fun syncVisible(visible: ReaderPosition, layout: ReaderLayout) {
        if (lastVisible != visible) {
            lastVisible = visible
            liveOffset = visible.offset
        }
        if (lastChapter != visible.chapter || lastLayout != layout) {
            lastChapter = visible.chapter
            lastLayout = layout
            page = null
            scrollPercent = 0
        }
    }

    fun addForwardChars(count: Int) {
        if (count <= 0) return
        if (charDebt >= count) {
            charDebt -= count
        } else {
            charsRead += count - charDebt
            charDebt = 0
        }
    }

    fun subtractBackwardChars(count: Int) {
        if (count <= 0) return
        if (charsRead >= count) {
            charsRead -= count
        } else {
            charDebt += count - charsRead
            charsRead = 0
        }
    }
}

private val ReaderHudSaver = listSaver<ReaderHudState, Int>(
    save = { listOf(it.readingSeconds, it.charsRead, it.pageTurns, it.charDebt) },
    restore = { saved ->
        ReaderHudState().apply {
            if (saved.size >= 4) {
                readingSeconds = saved[0].coerceAtLeast(0)
                charsRead = saved[1].coerceAtLeast(0)
                pageTurns = saved[2].coerceAtLeast(0)
                charDebt = saved[3].coerceAtLeast(0)
            }
        }
    },
)

private val IntPairSetSaver = listSaver<HashSet<Pair<Int, Int>>, Int>(
    save = { set ->
        ArrayList<Int>(set.size * 2).apply {
            for ((a, b) in set) {
                add(a)
                add(b)
            }
        }
    },
    restore = { list ->
        HashSet<Pair<Int, Int>>(list.size / 2).apply {
            var i = 0
            while (i + 1 < list.size) {
                add(list[i] to list[i + 1])
                i += 2
            }
        }
    },
)

private val IntMapSaver = listSaver<HashMap<Int, Int>, Int>(
    save = { map ->
        ArrayList<Int>(map.size * 2).apply {
            for ((k, v) in map) {
                add(k)
                add(v)
            }
        }
    },
    restore = { list ->
        HashMap<Int, Int>(list.size / 2).apply {
            var i = 0
            while (i + 1 < list.size) {
                put(list[i], list[i + 1])
                i += 2
            }
        }
    },
)

@Stable
private data class ReaderBottomBarConfig(
    val isContinuous: Boolean,
    val isVisualNovel: Boolean,
    val vnSlideIndex: Int,
    val vnSlideCount: Int,
    val vnEndOffset: Int,
    val chapterIndex: Int,
    val chapterCount: Int,
    val chapterTitle: String,
    val chapterIndicator: String?,
    val charPrefixIndex: ChapterCharPrefixIndex,
    val bookTotalChars: Int,
    val effCpm: Int,
    val bottomBarSettings: ReaderBottomBarSettings,
    val trackerSettings: ReadingTrackerSettings,
    val timerPaused: Boolean,
    val listenSeconds: Int,
    val listenChars: Int,
    val audioSeconds: Double,
    val audioChars: Int,
)

private enum class ReaderPanel {
    Contents, Find, Appearance, Actions, Selection, Lookup, SavedItems, SavedItem, Note, RemoveSavedItem, Quote,
    VnSettings, VnBacklog, Playback, Translation, Session, Theme, Fonts, VocabularyHighlights, Anki, EInk,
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
    vocabMatcher: io.github.caocaochan.hanstat.readerbridge.VocabMatcher? = null,
    ankiState: AnkiDroidState = AnkiDroidState(),
    onRefreshAnki: () -> Unit = {},
    onSavedItemsChanged: () -> Unit = {},
    onCheckAnkiDuplicate: suspend (String, BookLanguage) -> Boolean = { _, _ -> false },
    onAddAnkiNoteFields: suspend (BookLanguage, List<String>, String, AnkiCardContext?, Boolean) -> AnkiAddResult = { _, _, _, _, _ -> AnkiAddResult.Failed("Not connected") },
    onQuickAddAnkiCard: suspend (AnkiCardContext, BookLanguage) -> AnkiAddResult = { _, _ -> AnkiAddResult.Failed("Not connected") },
    wordKnowledgeStatus: (String, BookLanguage) -> WordKnowledgeStatus = { _, _ -> WordKnowledgeStatus.UNKNOWN },
    onSetWordKnown: (String, BookLanguage, Boolean) -> Unit = { _, _, _ -> },
    isName: (String, BookLanguage) -> Boolean = { _, _ -> false },
    onToggleName: (String, BookLanguage) -> Unit = { _, _ -> },
    savedWordsVersion: Int = 0,
    isWordSaved: (String) -> Boolean = { false },
    onWordHistory: ((BookLanguage, String) -> Unit)? = null,
    onToggleSaveWord: ((DictionaryLookupGroup, BookLanguage, Map<String, String>) -> Unit)? = null,
    todaySeconds: Int = 0,
    todaySummary: TodayReadingSummary = TodayReadingSummary(secondsToday = todaySeconds),
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(),
    breakReminders: BreakReminderController? = null,
    bottomBarSettings: ReaderBottomBarSettings = ReaderBottomBarSettings(),
    bookTotalChars: Int = 0,
    onUpdateTrackerSettings: ((ReadingTrackerSettings) -> ReadingTrackerSettings) -> Unit = {},
    onUpdateBottomBarSettings: ((ReaderBottomBarSettings) -> ReaderBottomBarSettings) -> Unit = {},
    onUpdateEInkSettings: (((EInkSettings) -> EInkSettings) -> Unit)? = null,
    onDiscardSession: (String) -> Unit = {},
    loadLanguageTotals: suspend (BookLanguage) -> LanguageReadingTotals = { LanguageReadingTotals() },
    wordInfo: (String, BookLanguage) -> String? = { _, _ -> null },
    wordInfoVersion: Int = 0,
    history: ProgressHistory? = null,
    onLookedUp: (String, BookLanguage) -> Unit = { _, _ -> },
    highlightChapter: (suspend (String, BookLanguage, VocabularyHighlightMode) -> List<HighlightSpan>)? = null,
    /** The day whose vocabulary the highlighting shows instead of today's. */
    then: String? = null,
    onShowCurrent: () -> Unit = {},
    onFullscreen: (Boolean) -> Unit,
    onTapToToggle: (Boolean) -> Unit,
    onBack: () -> Unit,
    onProgress: (ReaderPosition) -> Unit,
    onSourceProgress: (SourcePosition, Int, Boolean) -> Unit,
    onSaveScratch: (() -> Unit)? = null,
    onRecordSession: (ReadingSessionRecord, Boolean) -> Unit = { _, _ -> },
    onTrackingStarted: () -> Unit = {},
    loadBookTotals: suspend (String) -> BookReadingTotals = { BookReadingTotals() },
    hasDictionaries: Boolean = false,
    popupSettings: PopupSettings = PopupSettings(),
    dictionaries: List<InstalledDictionary> = emptyList(),
    cachedLookup: (String) -> List<DictionaryLookupGroup>? = { null },
    cachedLookupContext: ((String, Int) -> List<DictionaryLookupGroup>?)? = null,
    lookupWord: suspend (String) -> List<DictionaryLookupGroup> = { emptyList() },
    lookupLatinContext: (suspend (String, Int) -> List<DictionaryLookupGroup>)? = null,
    lookupInPopup: (suspend (NestedLookupRequest, BookLanguage) -> PopupLookupResult)? = null,
    explainKoreanGrammar: (suspend (String, String, List<String>) -> io.github.caocaochan.hanstat.readerbridge.KoGrammarExplanation)? = null,
    onSpeakWord: (suspend (String, BookLanguage) -> java.io.File?)? = null,
    bookWordAt: (suspend (String, Int) -> io.github.caocaochan.hanstat.readerbridge.BookWord?)? = null,
    loadChapterSpokenSentences: suspend (ImportedBook, Int) -> List<SpokenSentence> = { _, _ -> emptyList() },
    loadNativeChapterAudio: suspend (ImportedBook, Int) -> NativeChapterAudio? = { _, _ -> null },
    loadBookAudioProfiles: suspend (ImportedBook) -> List<io.github.caocaochan.hanstat.readerbridge.AudioProfileSummary> = { emptyList() },
    initialPreferredVoiceProfile: String? = null,
    onSelectVoiceProfile: (String?) -> Unit = {},
    preferNativeAudio: Boolean = true,
    initialReadAloudSpeed: Float = 1.0f,
    onReadAloudSpeed: (Float) -> Unit = {},
    canPregenerateAudio: Boolean = false,
    onPregenerateChapters: (suspend (Set<Int>, (Int, Int) -> Unit) -> Result<Int>)? = null,
    isBookRead: Boolean = false,
    onMarkBookRead: (() -> Unit)? = null,
    lastingTalesSummary: String? = null,
    lastingTalesActive: Boolean = false,
    onOpenLastingTales: ((Int) -> Unit)? = null,
    onChapterChanged: ((Int) -> Unit)? = null,
    onWarmLookupContext: (() -> Unit)? = null,
    onSessionEnded: (() -> Unit)? = null,
    onSessionFinished: ((ReadingSessionRecord, Float?, Float, Boolean) -> Unit)? = null,
    onRegisterExitHook: ((() -> Unit)?) -> Unit = {},
    resumeTrackingNonce: Int = 0,
    /** A saved item to show first, with the way back to [position]. */
    showSaved: ReaderSavedItem? = null,
    /** Peeked sentence from Review ("Open in the book"), as (chapter, sentence). */
    reviewSentence: Pair<Int, String>? = null,
    /** Opens Chapter preparation for the given next chapter spine. */
    onPrepareNextChapter: ((Int) -> Unit)? = null,
    /** Looks up words in notes. */
    model: OfflineLibraryModel? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    LaunchedEffect(book.id) { onWarmLookupContext?.invoke() }
    val savedFirst = showSaved?.takeIf { it.position.chapter in book.chapters.indices }
    var peek by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf(savedFirst?.position) }
    var searchHit by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var matchLength by rememberSaveable { mutableIntStateOf(0) }
    var panel by rememberSaveable { mutableStateOf<ReaderPanel?>(null) }
    val openGuide = LocalOpenGuide.current
    val guideOpen = LocalGuideVisible.current
    var layout by rememberSaveable(stateSaver = ReaderLayoutSaver) { mutableStateOf(initialDisplay?.layout ?: ReaderLayout(vertical = defaultVertical)) }
    val readerPrefs = remember(context) { context.getSharedPreferences("reader", Context.MODE_PRIVATE) }
    var vocabMode by rememberSaveable { mutableStateOf(loadVocabHighlightMode(readerPrefs)) }
    var vocabAnkiMarks by remember { mutableStateOf(loadVocabAnkiMarks(readerPrefs)) }
    var keepFindOpen by rememberSaveable { mutableStateOf(false) }
    var searchHits by remember { mutableStateOf<List<ReaderSearchHit>>(emptyList()) }
    var searchHitIndex by rememberSaveable { mutableIntStateOf(-1) }
    val goalSound = remember(context) { GoalSound(context) }
    DisposableEffect(goalSound) { onDispose { goalSound.stop() } }
    // Celebrate once per day and goal when every enabled target has been reached.
    var goalSeen by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    var glowStart by remember { mutableStateOf<Long?>(null) }
    var mascotCheerVisible by remember { mutableStateOf(false) }
    val effTodaySecs = todaySummary.effectiveSeconds(trackerSettings.goalListening)
    val effTodayChars = todaySummary.effectiveChars(trackerSettings.goalListening)
    val goalProgress = dailyGoalProgress(
        effTodaySecs, effTodayChars, trackerSettings.dailyGoalMinutes, trackerSettings.dailyGoalChars,
    )
    val readerSnackbar = LocalYeduSnackbar.current
    val readerHaptics = LocalHapticFeedback.current
    LaunchedEffect(effTodaySecs, effTodayChars, trackerSettings.dailyGoalMinutes, trackerSettings.dailyGoalChars, trackerSettings.dayStartHour) {
        val goalMinutes = trackerSettings.dailyGoalMinutes
        val goalChars = trackerSettings.dailyGoalChars
        if (goalMinutes <= 0 && goalChars <= 0) return@LaunchedEffect
        val day = localReadingDayEpoch(trackerSettings.dayStartHour)
        val key = "$day|$goalMinutes|$goalChars"
        val met = goalProgress >= 1f
        val was = goalSeen?.takeIf { it.first == key }?.second
        if (was == false && met) {
            if (!BuildConfig.EREADER_BUILD) {
                readerHaptics.performHapticFeedback(HapticFeedbackType.Confirm)
            }
            if (readerSnackbar != null) {
                launch {
                    readerSnackbar.currentSnackbarData?.dismiss()
                    readerSnackbar.showSnackbar("Daily reading goal met", duration = SnackbarDuration.Short)
                }
            } else {
                android.widget.Toast.makeText(context, "Daily reading goal met", android.widget.Toast.LENGTH_SHORT).show()
            }
            if (readerPrefs.getBoolean("goal_sound", true)) {
                ReadAloudEngine.pauseForGoalSound()
                goalSound.play(onComplete = { ReadAloudEngine.resumeAfterGoalSound() })
            }
            if (!BuildConfig.EREADER_BUILD && readerPrefs.getBoolean("goal_glow", true)) glowStart = System.nanoTime()
            if (mascotEnabled(context) && MascotPrefs.load(context).goalCheer) mascotCheerVisible = true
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
    val saved = rememberReaderSavedItems(book.imported?.positionKey ?: book.id, onSavedItemsChanged)
    var savedQuery by rememberSaveable { mutableStateOf("") }
    var savedPreviewLabel by rememberSaveable { mutableStateOf(savedFirst?.label) }
    var linkBackStack by remember { mutableStateOf<List<ReaderPosition>>(emptyList()) }
    var activeItemId by rememberSaveable { mutableStateOf<String?>(null) }
    var noteDraft by rememberSaveable { mutableStateOf("") }
    var detailReturn by rememberSaveable { mutableStateOf(ReaderPanel.SavedItems) }
    var editReturn by rememberSaveable { mutableStateOf(ReaderPanel.SavedItem) }
    var quoteReturn by rememberSaveable { mutableStateOf(ReaderPanel.Selection) }
    var einkReturn by rememberSaveable { mutableStateOf(ReaderPanel.Appearance) }
    var quoteText by rememberSaveable { mutableStateOf("") }
    var quoteChapter by rememberSaveable { mutableStateOf("") }
    val quoteStore = remember(context) { QuoteOptionsStore(context) }
    var quoteOptions by remember { mutableStateOf(quoteStore.load()) }
    val vnBookId = book.imported?.id ?: book.id
    val vnStore = remember(context, vnBookId) { VnSettingsStore(context, vnBookId) }
    var vnSettings by remember(vnStore) { mutableStateOf(vnStore.load()) }
    var cardText by rememberSaveable { mutableStateOf("") }
    var cardMeaning by rememberSaveable { mutableStateOf("") }
    var cardSentence by rememberSaveable { mutableStateOf("") }
    var cardCloze by remember { mutableStateOf(AnkiSentenceCloze()) }
    var cardGroup by remember { mutableStateOf<DictionaryLookupGroup?>(null) }
    var cardTypedReading by rememberSaveable { mutableStateOf("") }
    var cardTypedDef by rememberSaveable { mutableStateOf("") }
    var cardChapterSpine by rememberSaveable { mutableIntStateOf(0) }
    var cardReturn by rememberSaveable { mutableStateOf(ReaderPanel.Selection) }
    var selectedText by rememberSaveable { mutableStateOf("") }
    var selectionPosition by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var selectionEnd by rememberSaveable { mutableIntStateOf(0) }
    val lookupState = remember(book.id) { ReaderLookupState() }
    val lookupScope = rememberCoroutineScope()
    val lookupPerformance = remember { ReaderPerformance() }
    DisposableEffect(lookupPerformance) {
        onDispose {
            lookupState.pendingJob?.cancel()
            lookupState.pendingJob = null
            lookupPerformance.cancel()
            ReadAloudEngine.resumeAfterLookup()
        }
    }
    var query by rememberSaveable { mutableStateOf("") }
    var loadSentences by rememberSaveable { mutableStateOf(book.imported == null) }
    var pendingContents by remember { mutableStateOf<Pair<Int, String>?>(null) }
    var contentsError by remember { mutableStateOf<String?>(null) }
    var modeLocation by rememberSaveable(stateSaver = PositionSaver) { mutableStateOf<ReaderPosition?>(null) }
    var playbackIndex by rememberSaveable { mutableIntStateOf(-1) }
    var playbackStarted by rememberSaveable { mutableStateOf(false) }
    var previewReplay by remember { mutableIntStateOf(0) }
    var playing by rememberSaveable { mutableStateOf(false) }
    var playbackRate by rememberSaveable { mutableFloatStateOf(1f) }
    var translationIndex by rememberSaveable { mutableIntStateOf(-1) }
    var sessionId by rememberSaveable { mutableStateOf(UUID.randomUUID().toString()) }
    var sessionStartMs by rememberSaveable { mutableLongStateOf(System.currentTimeMillis()) }
    var sessionLastActiveMs by rememberSaveable { mutableLongStateOf(sessionStartMs) }
    var sessionPausedAtMs by rememberSaveable { mutableLongStateOf(0L) }
    var sessionDayEpoch by rememberSaveable { mutableLongStateOf(localReadingDayEpoch(trackerSettings.dayStartHour)) }
    var sessionStartProgress by rememberSaveable { mutableFloatStateOf((book.progress / 100f).coerceIn(0f, 1f)) }
    val hud = rememberSaveable(book.id, saver = ReaderHudSaver) { ReaderHudState() }
    val timerEngine = remember(book.id) {
        ReadingTimerEngine(initialSeconds = hud.readingSeconds, nowMs = SystemClock.elapsedRealtime())
    }
    var creditedFinish by rememberSaveable { mutableStateOf(false) }
    var listenSeconds by rememberSaveable { mutableIntStateOf(0) }
    var listenChars by rememberSaveable { mutableIntStateOf(0) }
    var audioSeconds by rememberSaveable { mutableDoubleStateOf(0.0) }
    var audioChars by rememberSaveable { mutableIntStateOf(0) }
    var timerPaused by rememberSaveable { mutableStateOf(!trackerSettings.autoStartTimer) }
    LaunchedEffect(book.id, timerPaused) { if (!timerPaused) onTrackingStarted() }
    val liveAudioPlayingRef = remember { booleanArrayOf(false) }
    val timerLoopRunningRef = remember { booleanArrayOf(false) }
    val showLiveTimerRef = remember { booleanArrayOf(false) }
    val trackerSettingsRef = remember { arrayOf(trackerSettings) }
    trackerSettingsRef[0] = trackerSettings
    val flushSessionRef = remember { arrayOf<(Boolean) -> Unit>({}) }
    val rolloverSessionRef = remember { arrayOf<(Long, Long) -> Unit>({ _, _ -> }) }
    val noteInteractionRef = remember { arrayOf<() -> Unit>({}) }
    val lastFlushedCharsRef = remember { intArrayOf(hud.charsRead) }
    val sessionFlushedRef = remember { booleanArrayOf(hud.readingSeconds > 0 || hud.charsRead > 0) }
    val exitFinalizedRef = remember { booleanArrayOf(false) }
    val countedPages = rememberSaveable(book.id, saver = IntPairSetSaver) { HashSet() }
    val countedVnSlides = rememberSaveable(book.id, saver = IntPairSetSaver) { HashSet() }
    val scrollHighWater = rememberSaveable(book.id, saver = IntMapSaver) { HashMap() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    val visible = peek ?: position
    hud.syncVisible(visible, layout)
    var lastReportedChapter by remember(book.id) { mutableIntStateOf(position.chapter) }
    LaunchedEffect(position.chapter) {
        if (position.chapter != lastReportedChapter) {
            lastReportedChapter = position.chapter
            onChapterChanged?.invoke(position.chapter)
        }
    }
    val previewing = peek != null
    fun sessionRolloverGapMs(): Long {
        val gapMins = trackerSettingsRef[0].sessionMergeGapMinutes.takeIf { it > 0 } ?: 15
        return gapMins.toLong() * 60_000L
    }
    /**
     * Records active reading interaction. When the foreground timer loop is running,
     * catches up any CPU-sleep / timer-throttled reading time (or applies Option A idle trim)
     * before clearing idle state. Returns `true` if the timer had been idle right before
     * this interaction (so the wake-up page turn is not credited as newly read chars).
     */
    fun noteInteraction(): Boolean {
        val nowMono = SystemClock.elapsedRealtime()
        val nowWall = System.currentTimeMillis()
        if (!timerLoopRunningRef[0]) {
            val wasIdle = timerEngine.idlePaused
            timerEngine.noteInteraction(nowMono)
            return wasIdle
        }
        val rolloverGapMs = sessionRolloverGapMs()
        val res = timerEngine.noteInteractionWhileRunning(nowMono, trackerSettingsRef[0].idleMinutes)
        if (res.trimmedNow) {
            hud.readingSeconds = res.seconds
            sessionLastActiveMs = (nowWall - res.idleElapsedMs).coerceAtLeast(sessionStartMs)
            breakReminders?.reportReaderTick(false, res.trimmedMs)
            flushSessionRef[0](res.idleElapsedMs >= rolloverGapMs)
        } else if (!res.idlePaused) {
            sessionLastActiveMs = nowWall
            if (showLiveTimerRef[0] && hud.readingSeconds != res.seconds) {
                hud.readingSeconds = res.seconds
            }
        }
        if (res.idlePaused && res.idleElapsedMs >= rolloverGapMs) {
            rolloverSessionRef[0](nowWall, nowMono)
        }
        return res.idlePaused
    }
    noteInteractionRef[0] = { noteInteraction() }
    fun canCountReadingChars(): Boolean =
        !previewing && !timerPaused && !timerEngine.idlePaused && !liveAudioPlayingRef[0]
    val shelfEntry = book.chapters[visible.chapter]
    var retryChapter by remember(visible.chapter) { mutableIntStateOf(0) }
    // 简/繁: the whole book converts on the first tap; chapters reload when it flips.
    val scriptStore = remember(context) { ReaderScriptStore(context) }
    val scriptBookId = book.imported?.id ?: book.id
    var scriptTarget by remember(native) { mutableStateOf<ScriptTarget?>(null) }
    var scriptShown by remember(native) { mutableStateOf(native?.scriptShown() == true) }
    var scriptBusy by remember(native) { mutableStateOf(false) }
    var scriptVersion by remember(native) { mutableIntStateOf(0) }
    var scriptOfficial by remember { mutableStateOf(scriptStore.officialForms) }
    val scriptScope = rememberCoroutineScope()
    fun applyScript(shown: Boolean, official: Boolean = scriptOfficial, save: Boolean = true) {
        val session = native ?: return
        if (scriptBusy) return
        scriptBusy = true
        scriptScope.launch {
            val ok = withContext(Dispatchers.IO) {
                runCatching { session.showScript(shown, official, scriptStore.cacheDir, scriptBookId) }.getOrDefault(false)
            }
            scriptBusy = false
            if (ok) {
                scriptShown = shown
                if (save) scriptStore.set(scriptBookId, shown)
                scriptVersion++
            }
        }
    }
    LaunchedEffect(native, book.language) {
        val session = native ?: return@LaunchedEffect
        if (book.language == BookLanguage.Korean || book.language == BookLanguage.Japanese) return@LaunchedEffect
        val wanted = scriptStore.shown(scriptBookId)
        // It reads through the book, and only a button waits for it.
        if (!wanted) FirstScreen.await()
        scriptTarget = withContext(Dispatchers.IO) { session.scriptTarget() }
        if (scriptTarget != null && wanted != session.scriptShown()) applyScript(wanted, save = false)
    }
    val syncChapter = remember(native, visible.chapter, retryChapter, scriptVersion) {
        native?.cachedChapter(visible.chapter)?.let { LoadedChapter(visible.chapter, it) }
    }
    val asyncLoaded by produceState(syncChapter, native, visible.chapter, retryChapter, scriptVersion) {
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
    val charPrefixIndex by produceState(ChapterCharPrefixIndex.Empty, entry, book.language) {
        value = withContext(Dispatchers.Default) { ChapterCharPrefixIndex(entry, book.language) }
    }
    val forwardTarget = remember(book.id, sessionId, layout) { ForwardPageTarget() }
    fun recordForward(start: Int, end: Int, commit: ProgressHistory.Commit): Int {
        val n = (charPrefixIndex.countBefore(end) - charPrefixIndex.countBefore(start)).coerceAtLeast(0)
        history?.span(book, sessionId, visible.chapter, entry, start, end, n, layout, commit,
            lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED), peek != null, timerPaused, timerEngine.idlePaused)
        return n
    }
    // Lookups are recorded from here on, so none can be told from "not recorded".
    LaunchedEffect(sessionId) {
        if (book.imported != null) history?.event("watch", book.language.dictCode, "", book.id, sessionId)
    }
    val currentEntryRef = remember { arrayOf(entry) }
    currentEntryRef[0] = entry
    val currentChapterIndexRef = remember { intArrayOf(visible.chapter) }
    currentChapterIndexRef[0] = visible.chapter
    val isPageReady = native == null || currentChapter?.chapter != null
    var prefetchedNext by remember(native, visible.chapter, scriptVersion) {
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
                FirstScreen.await()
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
    val languageTotals by produceState(
        LanguageReadingTotals(),
        book.language,
        panel,
        trackerSettings.speedAudio,
        todaySummary,
        sessionId,
    ) {
        value = loadLanguageTotals(book.language)
    }
    val currentProgressRef = remember(book.id) { floatArrayOf((book.progress / 100f).coerceIn(0f, 1f)) }
    fun hasSessionData(): Boolean =
        timerEngine.seconds > 0 || hud.charsRead > 0 || hud.pageTurns > 0 ||
            listenSeconds > 0 || listenChars > 0 || audioChars > 0
    fun resetSessionForNewSitting(nowWallMs: Long, nowMonoMs: Long) {
        val prog = currentProgressRef[0]
        hud.readingSeconds = 0
        timerEngine.reset(nowMonoMs)
        hud.charsRead = 0
        hud.charDebt = 0
        hud.pageTurns = 0
        lastFlushedCharsRef[0] = 0
        sessionFlushedRef[0] = false
        creditedFinish = false
        listenSeconds = 0
        listenChars = 0
        audioSeconds = 0.0
        audioChars = 0
        countedPages.clear()
        countedVnSlides.clear()
        scrollHighWater.clear()
        sessionId = UUID.randomUUID().toString()
        sessionStartMs = nowWallMs
        sessionLastActiveMs = nowWallMs
        sessionDayEpoch = localReadingDayEpoch(trackerSettingsRef[0].dayStartHour, nowWallMs)
        sessionStartProgress = prog
    }
    rolloverSessionRef[0] = ::resetSessionForNewSitting
    fun catchUpTimerIfRunning(stopLoop: Boolean = false) {
        if (!timerLoopRunningRef[0]) return
        if (stopLoop) timerLoopRunningRef[0] = false
        val tick = timerEngine.tick(SystemClock.elapsedRealtime(), trackerSettingsRef[0].idleMinutes)
        if (tick.trimmedNow) {
            breakReminders?.reportReaderTick(false, tick.trimmedMs)
            sessionLastActiveMs = (System.currentTimeMillis() - tick.idleElapsedMs).coerceAtLeast(sessionStartMs)
        } else if (!tick.idlePaused) {
            sessionLastActiveMs = System.currentTimeMillis()
        }
        hud.readingSeconds = tick.seconds
    }
    val flushSession: (Boolean) -> Unit = { sync ->
        val curReadingSeconds = timerEngine.seconds
        if (curReadingSeconds != hud.readingSeconds) hud.readingSeconds = curReadingSeconds
        val hasAny = hasSessionData()
        if (hasAny || sessionFlushedRef[0]) {
            sessionFlushedRef[0] = hasAny
            lastFlushedCharsRef[0] = hud.charsRead
            val endMs = sessionLastActiveMs.coerceAtLeast(sessionStartMs)
            onRecordSession(
                ReadingSessionRecord(
                    id = sessionId,
                    bookId = book.id,
                    bookTitle = book.title,
                    korean = book.language == BookLanguage.Korean,
                    dayEpoch = sessionDayEpoch,
                    startedMs = sessionStartMs,
                    endedMs = endMs,
                    seconds = curReadingSeconds,
                    chars = hud.charsRead,
                    pageTurns = hud.pageTurns,
                    listenSeconds = listenSeconds,
                    listenChars = listenChars,
                    audioSeconds = audioSeconds,
                    audioChars = audioChars,
                    lang = book.language.dictCode,
                    startProgress = sessionStartProgress,
                    endProgress = currentProgressRef[0],
                ),
                sync,
            )
        }
    }
    flushSessionRef[0] = flushSession
    val items = saved.items.orEmpty()
    val activeItem = items.firstOrNull { it.id == activeItemId }
    val selectedItem = selectionPosition?.let { location ->
        items.firstOrNull { it.matchesSelection(location, selectionEnd, selectedText) }
    }
    val reviewHighlight = remember(reviewSentence, visible.chapter, entry) {
        val (ch, raw) = reviewSentence ?: return@remember null
        if (ch != visible.chapter) return@remember null
        val needle = raw.trim()
        if (needle.isEmpty()) return@remember null
        val shortNeedle = needle.take(24)
        val srcStarts = entry.source?.starts
        var cursor = 0
        for (i in entry.paragraphs.indices) {
            val para = entry.paragraphs[i]
            val start = srcStarts?.getOrNull(i) ?: cursor
            val fullIdx = para.indexOf(needle)
            if (fullIdx >= 0) return@remember (start + fullIdx) until (start + fullIdx + needle.length)
            if (shortNeedle.isNotEmpty()) {
                val shortIdx = para.indexOf(shortNeedle)
                if (shortIdx >= 0) return@remember (start + shortIdx) until (start + shortIdx + shortNeedle.length)
            }
            cursor = start + para.length + 1
        }
        null
    }
    var reviewSentenceJumped by remember(reviewSentence) { mutableStateOf(false) }
    LaunchedEffect(reviewHighlight, isPageReady) {
        if (!reviewSentenceJumped && isPageReady && reviewHighlight != null) {
            reviewSentenceJumped = true
            if (reviewHighlight.first != visible.offset) {
                if (peek != null) peek = visible.copy(offset = reviewHighlight.first)
                else onProgress(visible.copy(offset = reviewHighlight.first))
            }
        }
    }
    val highlights = remember(items, visible.chapter, entry, reviewHighlight) {
        buildList {
            items.filter { it.passage != null && it.position.chapter == visible.chapter && it.endOffset > it.position.offset }
                .forEach { add(entry.source?.passageRange(it.position.offset, it.endOffset, it.passage.orEmpty()) ?: (it.position.offset until it.endOffset)) }
            if (reviewHighlight != null) add(reviewHighlight)
        }
    }
    val spoken = if (playbackStarted) sentences.getOrNull(playbackIndex) else null
    val liveAudio by ReadAloudEngine.state.collectAsState()
    val liveAudioActive = liveAudio.active && liveAudio.bookId == book.id
    liveAudioPlayingRef[0] = liveAudioActive && liveAudio.playing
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
    val vnSlides = remember(entry, vnSettings.grouping, vnSettings.keepDialogue, layout.visualNovel) {
        if (layout.visualNovel) buildVnSlides(entry, vnSettings) else emptyList()
    }
    val audioScope = rememberCoroutineScope()
    var pendingAudio by remember(book.id) { mutableStateOf<Job?>(null) }
    fun startLiveReadAloud(
        targetChapter: Int,
        targetOffset: Int,
        forceProfile: Boolean = false,
        replay: VnSlide.Text? = null,
        onSlideEnd: (() -> Unit)? = null,
    ) {
        val imported = book.imported ?: return
        val slide = replay ?: if (layout.visualNovel && vnSettings.voiceOnStep) {
            vnSlides.getOrNull(vnSlides.indexForOffset(targetOffset)) as? VnSlide.Text ?: return
        } else null
        pendingAudio?.cancel()
        if (slide != null && liveAudioActive) ReadAloudEngine.stop()
        pendingAudio = audioScope.launch {
            val speed = if (liveAudioActive) liveAudio.speed else initialReadAloudSpeed
            val onEnd: (Int) -> Unit = { finishedSpine ->
                val nextSpine = finishedSpine + 1
                onSlideEnd?.invoke()
                if (slide == null && nextSpine < book.chapters.size) {
                    startLiveReadAloud(nextSpine, 0)
                } else {
                    ReadAloudEngine.stop()
                }
            }
            val nativeAudio = if (preferNativeAudio && !forceProfile && selectedVoiceProfile == null) {
                loadNativeChapterAudio(imported, targetChapter)?.let { audio ->
                    if (slide == null) audio else audio.forSlide(slide)
                }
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
                    singleSlide = slide != null,
                    onChapterEnd = onEnd,
                )
                return@launch
            }
            val allSentences = loadChapterSpokenSentences(imported, targetChapter)
            val chapSentences = if (slide == null) allSentences else allSentences.filter {
                slide.overlapsSpeech(it.utf16Start, it.utf16End)
            }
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
    val viewportController = remember { ReaderViewportController() }
    val vnController = remember { VnViewportController() }
    val syncViewportLookupOverlay: () -> Unit = remember(viewportController, lookupState, currentChapterIndexRef) {
        {
            viewportController.setLookupOverlay(
                ranges = lookupState.highlightRangesFor(currentChapterIndexRef[0]),
                covered = lookupState.visible,
            )
        }
    }
    val dismissLookup: () -> Unit = remember(lookupPerformance, lookupState, syncViewportLookupOverlay, noteInteractionRef) {
        {
            noteInteractionRef[0]()
            lookupPerformance.cancel()
            lookupState.hide()
            syncViewportLookupOverlay()
            ReadAloudEngine.resumeAfterLookup()
        }
    }
    val isContinuous = layout.continuousScroll && !layout.vertical
    var lookupPrepared by remember { mutableStateOf(false) }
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
        mode = if (then != null) VocabularyHighlightMode.Unknown else vocabMode,
        decoration = vocabDecoration,
        vocabVersion = if (then != null) -1 - vocabVersion else vocabVersion,
        highlightChapter = highlightChapter,
        known = knownWords,
        cards = cards,
        page = null,
        continuous = isContinuous,
        ankiMarks = vocabAnkiMarks,
        unrevealedSpoilers = unrevealedSpoilers,
    )
    var pendingVoiceChapter by remember(book.id) { mutableStateOf<Int?>(null) }
    LaunchedEffect(visible.chapter, isPageReady, pendingVoiceChapter) {
        if (pendingVoiceChapter == visible.chapter && isPageReady) {
            pendingVoiceChapter = null
            val first = vnSlides.firstOrNull()
            if (layout.visualNovel && vnSettings.voiceOnStep && first is VnSlide.Text) {
                startLiveReadAloud(visible.chapter, first.utf16Start, replay = first)
            }
        }
    }
    var vnSlideIndex by remember(visible.chapter, vnSlides) {
        mutableIntStateOf(vnSlides.indexForOffset(visible.offset))
    }
    LaunchedEffect(visible.offset, vnSlides, layout.visualNovel) {
        if (layout.visualNovel && vnSlides.isNotEmpty()) {
            val targetIdx = vnSlides.indexForOffset(visible.offset)
            val cur = vnSlides.getOrNull(vnSlideIndex)
            if (cur == null || !cur.containsOffset(visible.offset)) {
                vnSlideIndex = targetIdx
            }
        }
    }
    fun currentStartOfPage(): ReaderPosition = visible.copy(
        offset = when {
            layout.visualNovel -> vnSlides.getOrNull(vnSlideIndex)?.utf16Start ?: visible.offset
            isContinuous -> viewportController.currentScrollOffset() ?: liveScroll.topOffset
            else -> hud.page?.start ?: hud.liveOffset
        },
    )
    val match = searchHit?.takeIf { it.chapter == visible.chapter }?.offset?.let { it until it + matchLength }
    fun computePrevious(): ReaderPosition? = if (isContinuous) {
        if (hud.scrollPercent > 0 || visible.chapter > 0) ReaderPosition((visible.chapter - 1).coerceAtLeast(0), Int.MAX_VALUE) else null
    } else {
        hud.page?.let {
            when {
                it.previous != null -> visible.copy(offset = it.previous)
                visible.chapter > 0 -> ReaderPosition(visible.chapter - 1, Int.MAX_VALUE)
                else -> null
            }
        }
    }
    fun computeNext(): ReaderPosition? = if (isContinuous) {
        if (hud.scrollPercent < 100 || visible.chapter < book.chapters.lastIndex) ReaderPosition((visible.chapter + 1).coerceAtMost(book.chapters.lastIndex)) else null
    } else {
        hud.page?.let {
            when {
                it.next != null -> visible.copy(offset = it.next)
                visible.chapter < book.chapters.lastIndex -> ReaderPosition(visible.chapter + 1)
                else -> null
            }
        }
    }
    fun flushPendingProgress(immediate: Boolean, force: Boolean = false) {
        if (!previewing || force) {
            if (isContinuous) {
                val snap = viewportController.currentScrollSnapshot()
                if (snap != null) {
                    liveScroll.topOffset = snap.topOffset
                    liveScroll.bottomOffset = snap.bottomOffset
                    liveScroll.fraction = snap.readFraction
                    if (snap.isUserScroll) {
                        val wasIdle = noteInteraction()
                        val canCount = !wasIdle && canCountReadingChars()
                        val hw = scrollHighWater[visible.chapter] ?: snap.topOffset
                        val targetEnd = if (snap.atBottom) snap.bottomOffset else snap.topOffset
                        if (targetEnd > hw) {
                            if (canCount) {
                                hud.charsRead += recordForward(hw, targetEnd, ProgressHistory.Commit.Scroll)
                            }
                            scrollHighWater[visible.chapter] = targetEnd
                        }
                    }
                    entry.source?.let { source ->
                        liveScroll.pendingSave = null
                        onSourceProgress(
                            SourcePosition(visible.chapter.toUInt(), source.sourceOffset(snap.topOffset)),
                            bookPercent(visible.chapter, snap.readFraction, book.chapters.size),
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
            } else if (hud.liveOffset in measured.start until pageEnd) {
                hud.liveOffset
            } else {
                measured.start
            }
            val fraction = if (isContinuous) liveScroll.fraction else (measured.lastIndex + 1f) / measured.count
            onSourceProgress(
                SourcePosition(visible.chapter.toUInt(), source.sourceOffset(offset)),
                bookPercent(visible.chapter, fraction, book.chapters.size),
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
    val dismissAllPeek = {
        stopPlayback()
        linkBackStack = emptyList()
        peek = null
        savedPreviewLabel = null
        searchHit = null
        searchHits = emptyList()
        searchHitIndex = -1
        query = ""
        pendingContents = null
        contentsError = null
    }
    var activeFootnote by remember { mutableStateOf<OpenNote?>(null) }
    val jumpToLink: (ReaderLink) -> Unit = { link ->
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
    val followLink: (ReaderLink) -> Unit = { link ->
        val isLinear = link.spine in book.chapters.indices
        if (link.footnote || !isLinear) {
            lookupScope.launch {
                val note = withContext(Dispatchers.IO) {
                    runCatching {
                        native?.reader?.footnoteText(link.spine.toUInt(), link.fragment.orEmpty())
                    }.getOrNull()
                }
                if (note != null && note.shown.isNotBlank()) {
                    activeFootnote = OpenNote(note.shown, note.original, link, isLinear)
                } else if (isLinear) {
                    jumpToLink(link)
                } else {
                    android.widget.Toast.makeText(context, "This part of the book has no text to show", android.widget.Toast.LENGTH_SHORT).show()
                }
            }
        } else {
            jumpToLink(link)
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
    // The dictionary popup is not one of these: it stays in the reading refresh mode. Going from Regal to a fast (DU)
    // mode makes Boox flash the whole screen black, and the popup turns pages, so it needs no fast mode.
    val menuOpen by rememberUpdatedState(panel != null || guideOpen || mascotCheerVisible || selectedText.isNotEmpty())
    val einkSettingsState by rememberUpdatedState(einkSettings)
    LaunchedEffect(hostView) {
        if (!EInkEpdBridge.isOnyxAvailable) return@LaunchedEffect
        var prevOverlay = false
        androidx.compose.runtime.snapshotFlow {
            val es = einkSettingsState
            val overlay = menuOpen
            val mode = when {
                !es.useOnyxEpd -> BooxRefreshMode.SystemDefault
                overlay && es.booxUiRefreshMode != BooxRefreshMode.SystemDefault -> es.booxUiRefreshMode
                else -> es.booxRefreshMode
            }
            listOf(mode, es.useOnyxEpd, overlay, viewportController.view)
        }.collect { state ->
            val mode = state[0] as BooxRefreshMode
            val useOnyx = state[1] as Boolean
            val overlay = state[2] as Boolean
            val pageView = state[3] as? android.view.View
            if (useOnyx) {
                // Apply to both hostView (AndroidComposeView) and NativePageView so hostView is never
                // left stuck in MainActivity's fast DU_QUALITY mode when dismissing Compose overlays.
                EInkEpdBridge.applyRefreshMode(hostView, mode, pageView)
                if (prevOverlay && !overlay && einkSettingsState.booxUiRefreshMode != BooxRefreshMode.SystemDefault) {
                    EInkEpdBridge.requestRegalRepaint(pageView ?: hostView, einkSettingsState.booxRefreshMode)
                }
            } else {
                EInkEpdBridge.clearRefreshMode(hostView, pageView)
            }
            prevOverlay = overlay
        }
    }
    LaunchedEffect(hostView) {
        if (!BuildConfig.EREADER_BUILD) return@LaunchedEffect
        var wasLookupOpen = false
        androidx.compose.runtime.snapshotFlow { lookupState.visible }.collect { visible ->
            if (wasLookupOpen && !visible && !menuOpen) {
                // Wait for the Compose frame that removes ReaderLookupSheet, then trigger a flashless
                // high-grayscale repaint so anti-aliased bold enhancement strokes stay crisp where
                // the popup uncovered the page (without a black GC full-screen flash).
                androidx.compose.runtime.withFrameNanos { }
                val pageView = viewportController.view
                pageView?.invalidate()
                val es = einkSettingsState
                if (EInkEpdBridge.isOnyxAvailable && es.useOnyxEpd && es.booxRefreshMode in setOf(
                        BooxRefreshMode.Regal,
                        BooxRefreshMode.Normal,
                        BooxRefreshMode.SystemDefault,
                    )
                ) {
                    EInkEpdBridge.requestRegalRepaint(pageView ?: hostView, es.booxRefreshMode)
                }
            }
            wasLookupOpen = visible
        }
    }
    DisposableEffect(lifecycle, hostView) {
        val observer = LifecycleEventObserver { _, event ->
            if (!EInkEpdBridge.isOnyxAvailable) return@LifecycleEventObserver
            val pageView = viewportController.view
            val es = einkSettingsState
            when (event) {
                Lifecycle.Event.ON_RESUME -> {
                    if (es.useOnyxEpd) {
                        val overlay = menuOpen
                        val mode = if (overlay && es.booxUiRefreshMode != BooxRefreshMode.SystemDefault) es.booxUiRefreshMode else es.booxRefreshMode
                        EInkEpdBridge.applyRefreshMode(hostView, mode, pageView)
                    }
                }
                Lifecycle.Event.ON_PAUSE -> EInkEpdBridge.clearRefreshMode(hostView, pageView)
                else -> Unit
            }
        }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            if (EInkEpdBridge.isOnyxAvailable) {
                EInkEpdBridge.clearRefreshMode(hostView, viewportController.view)
            }
        }
    }
    // The offer at the end of the book: shown where the last page has room for it (null), asked for
    // by turning on from there, or closed.
    var endOffer by remember(book.id) { mutableStateOf<Boolean?>(null) }
    val turnPage: (ReaderPosition) -> Unit = { target ->
        endOffer = null
        val leftIllustration = viewportController.currentPageHasIllustration()
        val chapterChanged = target.chapter != visible.chapter
        val prevMeasured = hud.page
        val prevOffset = hud.liveOffset
        performance.begin("Yedu.reader.turn")
        val wasIdle = noteInteraction()
        val canCount = !wasIdle && canCountReadingChars()
        forwardTarget.turn(target, canCount && peek == null &&
            (if (chapterChanged) target.chapter > visible.chapter else target.offset > prevOffset))
        val turnedInPlace = !chapterChanged && viewportController.turnImmediate(target.offset)
        if (peek == null) {
            if (canCount) {
                hud.pageTurns++
                val forward = if (chapterChanged) target.chapter > visible.chapter else target.offset > prevOffset
                if (forward && prevMeasured != null && countedPages.add(visible.chapter to prevMeasured.start)) {
                    val end = prevMeasured.next ?: Int.MAX_VALUE
                    hud.addForwardChars(recordForward(prevMeasured.start, end, ProgressHistory.Commit.Page))
                } else if (!forward && prevMeasured != null && !chapterChanged) {
                    if (countedPages.remove(visible.chapter to target.offset)) {
                        hud.subtractBackwardChars((charPrefixIndex.countBefore(prevMeasured.start) - charPrefixIndex.countBefore(target.offset)).coerceAtLeast(0))
                    }
                }
            }
            if (chapterChanged) flushSession(true)
        }
        if (playing) playing = false
        hud.liveOffset = target.offset
        // Same-chapter paged turns on imported books are already applied by turnImmediate and persisted
        // via saveMeasured -> onSourceProgress, so skip mutating OfflineReader's position state to avoid
        // recomposing the entire ReaderScreen + ReaderViewport on every page turn.
        if (!turnedInPlace || peek != null || native == null) {
            move(target)
        }
        einkRefresh.recordTurn(einkSettings, chapterChanged, leftIllustration, hostView)
    }
    val turnOneWay: (Boolean) -> Unit = { forward ->
        val target = if (forward) computeNext() else computePrevious()
        when {
            target != null -> turnPage(target)
            forward && hud.page != null && peek == null -> endOffer = true
        }
    }
    val handleChapterAdvance: (Boolean) -> Unit = { forward ->
        val wasIdle = noteInteraction()
        val canCount = !wasIdle && canCountReadingChars()
        playing = false
        if (layout.visualNovel && vnSettings.voiceOnStep && !vnController.autoRunning) {
            pendingAudio?.cancel()
            if (liveAudioActive) ReadAloudEngine.stop()
            pendingVoiceChapter = (visible.chapter + 1).takeIf { forward && it < book.chapters.size }
        }
        if (forward) {
            if (!previewing) {
                if (isContinuous) {
                    val snap = viewportController.currentScrollSnapshot()
                    val bottomOff = snap?.bottomOffset ?: liveScroll.bottomOffset
                    val hw = scrollHighWater[visible.chapter] ?: 0
                    if (bottomOff > hw) {
                        if (canCount) {
                            hud.charsRead += recordForward(hw, bottomOff, ProgressHistory.Commit.Scroll)
                        }
                        scrollHighWater[visible.chapter] = bottomOff
                    }
                }
                flushPendingProgress(true)
                flushSession(true)
            }
            if (visible.chapter < book.chapters.lastIndex) {
                val nextChapterPos = ReaderPosition(visible.chapter + 1, 0)
                if (!previewing) {
                    val percent = bookPercent(visible.chapter + 1, 0f, book.chapters.size)
                    onSourceProgress(SourcePosition((visible.chapter + 1).toUInt(), 0u), percent, true)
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
    val stepVnSlide: (Int) -> Unit = { nextIdx ->
        val target = vnSlides.getOrNull(nextIdx)
        if (target != null) {
            val forward = nextIdx > vnSlideIndex
            val prevIdx = vnSlideIndex
            val prevSlide = vnSlides.getOrNull(prevIdx)
            val leftIllustration = prevSlide is VnSlide.Image
            val wasIdle = noteInteraction()
            val canCount = !wasIdle && canCountReadingChars()
            vnSlideIndex = nextIdx
            if (canCount) {
                if (forward && prevSlide is VnSlide.Text && countedVnSlides.add(visible.chapter to prevIdx)) {
                    hud.addForwardChars(recordForward(prevSlide.utf16Start, prevSlide.utf16End, ProgressHistory.Commit.Slide))
                    hud.pageTurns++
                } else if (!forward && target is VnSlide.Text && countedVnSlides.remove(visible.chapter to nextIdx)) {
                    hud.subtractBackwardChars((charPrefixIndex.countBefore(target.utf16End) - charPrefixIndex.countBefore(target.utf16Start)).coerceAtLeast(0))
                }
            }
            val newPos = ReaderPosition(visible.chapter, target.utf16Start)
            hud.liveOffset = target.utf16Start
            if (previewing) peek = newPos else onProgress(newPos)
            if (!previewing) {
                entry.source?.let { src ->
                    val pct = bookPercent(visible.chapter, (nextIdx + 1f) / vnSlides.size.coerceAtLeast(1), book.chapters.size)
                    onSourceProgress(SourcePosition(visible.chapter.toUInt(), src.sourceOffset(target.utf16Start)), pct, false)
                }
            }
            if (vnSettings.voiceOnStep && !vnController.autoRunning && book.imported != null) {
                if (forward && target is VnSlide.Text) {
                    startLiveReadAloud(visible.chapter, target.utf16Start, replay = target)
                } else {
                    pendingAudio?.cancel()
                    if (liveAudioActive) ReadAloudEngine.stop()
                }
            }
            einkRefresh.recordTurn(einkSettings, chapterChanged = false, leftIllustration = leftIllustration, view = hostView)
        }
    }
    val stepViewport: (Boolean) -> Unit = { forward ->
        if (layout.visualNovel) {
            val handler = if (forward) vnController.stepForward else vnController.stepBackward
            if (handler != null) {
                handler()
            } else if (forward) {
                if (vnSlideIndex + 1 < vnSlides.size) stepVnSlide(vnSlideIndex + 1)
                else if (visible.chapter < book.chapters.lastIndex) handleChapterAdvance(true)
            } else {
                if (vnSlideIndex > 0) stepVnSlide(vnSlideIndex - 1)
                else if (visible.chapter > 0) handleChapterAdvance(false)
            }
        } else if (isContinuous) {
            noteInteraction()
            viewportController.scrollByPage(forward)
        } else {
            turnOneWay(forward)
        }
    }
    val openSavedLocation: (ReaderSavedItem) -> Unit = {
        clearPeek()
        savedPreviewLabel = it.label
        peek = it.position
        val passage = it.passage
        if (passage != null) lookupScope.launch {
            val chapter = native?.let { session -> runCatching { session.chapter(book.chapters[it.position.chapter].title, it.position.chapter) }.getOrNull() }
            val at = chapter?.source?.passageRange(it.position.offset, it.endOffset, passage)?.first
            if (at != null && at != it.position.offset && peek == it.position) peek = it.position.copy(offset = at)
        }
        panel = null
        if (fullscreen) onFullscreen(false)
    }
    val openQuote: (String, ReaderPosition, ReaderPanel) -> Unit = { text, location, from ->
        quoteText = text
        quoteChapter = book.chapters.getOrNull(location.chapter)?.title.orEmpty()
        quoteReturn = from
        panel = ReaderPanel.Quote
    }
    val openAnkiCard: (String, String, ReaderPanel, ReaderPosition?) -> Unit = { text, meaning, from, targetPos ->
        val pos = targetPos ?: selectionPosition
        val targetChapter = pos?.chapter ?: visible.chapter
        cardText = text
        cardMeaning = meaning
        cardGroup = null
        cardTypedReading = ""
        cardTypedDef = ""
        cardChapterSpine = targetChapter
        val immediateChapter = when {
            pos == null -> null
            pos.chapter == visible.chapter -> entry
            native != null -> native.cachedChapter(pos.chapter)
            else -> book.chapters.getOrNull(pos.chapter)
        }
        val cloze = if (pos != null && immediateChapter != null) {
            extractSurroundingCloze(immediateChapter, pos.offset, text.length, text, book.language)
        } else {
            AnkiSentenceCloze(body = text)
        }
        cardCloze = cloze
        cardSentence = cloze.full
        cardReturn = from
        onRefreshAnki()
        panel = ReaderPanel.Anki
        if (pos != null && immediateChapter == null && native != null && pos.chapter in book.chapters.indices) {
            lookupScope.launch {
                val loadedChap = withContext(Dispatchers.IO) {
                    runCatching { native.chapter(book.chapters[pos.chapter].title, pos.chapter) }.getOrNull()
                }
                if (loadedChap != null && panel == ReaderPanel.Anki && cardText == text && cardChapterSpine == pos.chapter) {
                    val resolved = extractSurroundingCloze(loadedChap, pos.offset, text.length, text, book.language)
                    cardCloze = resolved
                    cardSentence = resolved.full
                }
            }
        }
    }
    val cards = LocalCardMaker.current
    /** A marked passage: in 夜读 its back is still to be written. */
    val makePassage: (String, String, ReaderPanel, ReaderPosition) -> Unit = { text, note, from, at ->
        if (cards == null) openAnkiCard(text, note, from, at)
        else lookupScope.launch {
            val goes = cards.where(book.language) ?: return@launch
            if (goes == Goes.Anki) return@launch openAnkiCard(text, note, from, at)
            val chapter = if (at.chapter == visible.chapter) entry else if (native == null) book.chapters.getOrNull(at.chapter)
            else withContext(Dispatchers.IO) { runCatching { native.chapter(book.chapters[at.chapter].title, at.chapter) }.getOrNull() }
            val cloze = chapter?.let { extractSurroundingCloze(it, at.offset, text.length, text, book.language) } ?: AnkiSentenceCloze(body = text)
            val card = AnkiCardContext(
                word = text, language = book.language, bookTitle = book.title, cloze = cloze, plainMeaningFallback = note,
                bookId = book.id, chapterSpine = at.chapter, offset = at.offset,
            )
            // The editor would open behind the sheet.
            panel = null
            cards.passage(card, goes)
        }
    }
    val cardRow = if (cards != null && cards.goes(book.language) != Goes.Anki) "Make a card" else "Create Anki card"
    val openAnkiGroupCard: (DictionaryLookupGroup, String, String, ReaderPanel) -> Unit = { group, typedR, typedD, from ->
        val pos = selectionPosition
        cardText = group.term
        cardMeaning = ""
        cardGroup = group
        cardTypedReading = typedR
        cardTypedDef = typedD
        cardChapterSpine = pos?.chapter ?: visible.chapter
        val matchLen = if (pos != null && book.language.isLatin && selectionEnd > pos.offset) {
            selectionEnd - pos.offset
        } else {
            group.matchedLength.takeIf { it > 0 } ?: group.term.length
        }
        val cloze = pos?.let { extractSurroundingCloze(entry, it.offset, matchLen, group.term, book.language) }
            ?: AnkiSentenceCloze(body = group.term)
        cardCloze = cloze
        cardSentence = cloze.full
        cardReturn = from
        onRefreshAnki()
        panel = ReaderPanel.Anki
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
            ReaderPanel.Playback -> playbackIndex = index
            ReaderPanel.Translation -> translationIndex = index
            else -> Unit
        }
        modeLocation = null
    }
    // Completed Read Aloud sentences: always recorded so turning speed_audio on later uses them.
    val currentSessionId by rememberUpdatedState(sessionId)
    val currentLayout by rememberUpdatedState(layout)
    val currentPeek by rememberUpdatedState(peek)
    val currentTimerPaused by rememberUpdatedState(timerPaused)
    DisposableEffect(book.id) {
        val listener: (CompletedSpokenSentence) -> Unit = { done ->
            if (done.bookId == book.id) {
                // Read Aloud runs while touch-idle or screen-off, so audio spans aren't gated on UI foreground/touch-idle.
                history?.span(book, currentSessionId, currentChapterIndexRef[0], currentEntryRef[0], done.start,
                    done.start + done.text.length, done.chars, currentLayout, ProgressHistory.Commit.Audio,
                    true, currentPeek != null, currentTimerPaused, false, done)
                audioChars += done.chars
                audioSeconds += done.audioSecondsAtSpeed
                listenChars += done.chars
                sessionLastActiveMs = System.currentTimeMillis()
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
                sessionLastActiveMs = System.currentTimeMillis()
                if (listenSeconds % 10 == 0) flushSession(false)
            }
        }
    }
    val showLiveTimer = (!fullscreen && (bottomBarSettings.sessionTime || bottomBarSettings.sessionSpeed)) ||
        panel == ReaderPanel.Session
    showLiveTimerRef[0] = showLiveTimer
    val showLiveTimerState = rememberUpdatedState(showLiveTimer)
    LaunchedEffect(showLiveTimer) {
        val cur = timerEngine.seconds
        if (showLiveTimer && cur != hud.readingSeconds) {
            hud.readingSeconds = cur
        }
    }
    val nonLookupBlockedForReminders by rememberUpdatedState(
        guideOpen || panel != null || peek != null ||
            selectedText.isNotEmpty() || mascotCheerVisible || glowStart != null,
    )
    LaunchedEffect(breakReminders) {
        if (breakReminders == null) return@LaunchedEffect
        androidx.compose.runtime.snapshotFlow {
            nonLookupBlockedForReminders || lookupState.visible
        }.collect { blocked ->
            breakReminders.reportScreenBlocked(blocked)
        }
    }
    DisposableEffect(breakReminders) {
        onDispose { breakReminders?.reportScreenBlocked(false) }
    }
    LaunchedEffect(lifecycle, panel, guideOpen, peek != null, timerPaused, trackerSettings.idleMinutes, liveAudioActive, liveAudio.playing) {
        if (!guideOpen && panel == null && peek == null && !timerPaused && !(liveAudioActive && liveAudio.playing)) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                val resumeMono = SystemClock.elapsedRealtime()
                val resumeWall = System.currentTimeMillis()
                val pausedAt = sessionPausedAtMs
                sessionPausedAtMs = 0L
                if (pausedAt > 0L && resumeWall - pausedAt >= sessionRolloverGapMs()) {
                    resetSessionForNewSitting(resumeWall, resumeMono)
                } else if (!hasSessionData()) {
                    sessionStartMs = resumeWall
                    sessionLastActiveMs = resumeWall
                    sessionDayEpoch = localReadingDayEpoch(trackerSettings.dayStartHour, resumeWall)
                    sessionStartProgress = currentProgressRef[0]
                    timerEngine.resumeClock(resumeMono)
                } else {
                    timerEngine.resumeClock(resumeMono)
                }
                timerLoopRunningRef[0] = true
                var lastFlushedSec = timerEngine.seconds
                try {
                    while (true) {
                        delay(1_000)
                        // Desktop parity: dictionary lookups keep the reading timer running.
                        val tick = timerEngine.tick(SystemClock.elapsedRealtime(), trackerSettings.idleMinutes)
                        breakReminders?.reportReaderTick(!tick.idlePaused && !tick.trimmedNow, tick.trimmedMs)
                        if (tick.trimmedNow) {
                            hud.readingSeconds = tick.seconds
                            lastFlushedSec = tick.seconds
                            sessionLastActiveMs = (System.currentTimeMillis() - tick.idleElapsedMs).coerceAtLeast(sessionStartMs)
                            flushSession(false)
                        } else if (!tick.idlePaused) {
                            sessionLastActiveMs = System.currentTimeMillis()
                            if (showLiveTimerState.value && hud.readingSeconds != tick.seconds) {
                                hud.readingSeconds = tick.seconds
                            }
                            if (tick.seconds - lastFlushedSec >= 10) {
                                hud.readingSeconds = tick.seconds
                                lastFlushedSec = tick.seconds
                                flushSession(false)
                            }
                        }
                    }
                } finally {
                    catchUpTimerIfRunning(stopLoop = true)
                    sessionPausedAtMs = System.currentTimeMillis()
                    flushPendingProgress(true)
                    flushSession(true)
                }
            }
        }
    }
    LaunchedEffect(lifecycle, playing, playbackIndex, previewReplay, playbackRate, panel, layout.visualNovel, vnSettings.voiceOnStep) {
        if (playing && spoken != null && panel == null) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                delay(((spoken.text.length * 140).coerceIn(2_000, 6_000) / playbackRate).toLong())
                val next = sentences.getOrNull(playbackIndex + 1)
                val wait = layout.visualNovel && vnSettings.voiceOnStep
                val card = vnSlides.getOrNull(vnSlideIndex)
                if (next != null && (!wait || (next.position.chapter == visible.chapter && card?.containsOffset(next.position.offset) == true))) {
                    beginPlaybackAt(playbackIndex + 1)
                } else playing = false
            }
        }
    }

    val currentBookProgressFraction: () -> Float = {
        val totalChapters = book.chapters.size.coerceAtLeast(1)
        val chFrac = when {
            layout.visualNovel && vnSlides.isNotEmpty() -> (vnSlideIndex + 1f) / vnSlides.size
            layout.continuousScroll -> liveScroll.fraction.coerceIn(0f, 1f)
            else -> hud.page?.let { (it.lastIndex + 1f) / it.count.coerceAtLeast(1) } ?: 0f
        }.coerceIn(0f, 1f)
        ((visible.chapter + chFrac) / totalChapters).coerceIn(0f, 1f)
    }
    // Sync currentProgressRef via SideEffect instead of reading hud.page during ReaderScreen composition
    // so page turns only recompose ReaderBottomProgressRow instead of the entire 4,290-line screen.
    SideEffect {
        currentProgressRef[0] = currentBookProgressFraction()
    }
    val toggleControls = { onFullscreen(!fullscreen) }
    val finishSession: (Boolean) -> Unit = { leavingReader ->
        if (leavingReader) {
            flushPendingProgress(true)
            playing = false
        }
        catchUpTimerIfRunning(stopLoop = true)
        val curReadingSeconds = timerEngine.seconds
        val nowWall = System.currentTimeMillis()
        val endMs = sessionLastActiveMs.coerceAtLeast(sessionStartMs)
        val endProg = currentBookProgressFraction()
        val startProg = sessionStartProgress
        val snapshot = ReadingSessionRecord(
            id = sessionId,
            bookId = book.id,
            bookTitle = book.title,
            korean = book.language == BookLanguage.Korean,
            dayEpoch = sessionDayEpoch,
            startedMs = sessionStartMs,
            endedMs = endMs,
            seconds = curReadingSeconds,
            chars = hud.charsRead,
            pageTurns = hud.pageTurns,
            listenSeconds = listenSeconds,
            listenChars = listenChars,
            audioSeconds = audioSeconds,
            audioChars = audioChars,
            lang = book.language.dictCode,
            startProgress = startProg,
            endProgress = endProg,
        )
        // Stop tracking immediately and persist synchronously.
        timerPaused = true
        flushSession(true)

        // Reset live session counters with a fresh session ID so resuming starts a new session
        // and leaving the reader afterwards will never re-trigger the summary popup.
        currentProgressRef[0] = endProg
        resetSessionForNewSitting(nowWall, SystemClock.elapsedRealtime())
        sessionPausedAtMs = 0L

        val worthy = statsShouldShowSessionSummary(
            snapshot.seconds.toDouble(),
            snapshot.listenSeconds.toDouble(),
            trackerSettings.goalListening,
        )
        if (worthy) onSessionEnded?.invoke()
        if (worthy && trackerSettings.sessionSummaryPopup) {
            onSessionFinished?.invoke(snapshot, startProg, endProg, !leavingReader)
        }
    }
    val toggleTracking = {
        if (!timerPaused) {
            if (panel == ReaderPanel.Session) panel = null
            finishSession(false)
        } else {
            val nowWall = System.currentTimeMillis()
            sessionStartMs = nowWall
            sessionLastActiveMs = nowWall
            sessionPausedAtMs = 0L
            sessionDayEpoch = localReadingDayEpoch(trackerSettings.dayStartHour, nowWall)
            sessionStartProgress = currentBookProgressFraction()
            timerEngine.resumeClock(SystemClock.elapsedRealtime())
            timerPaused = false
        }
    }
    LaunchedEffect(resumeTrackingNonce) {
        if (resumeTrackingNonce > 0 && timerPaused) {
            val nowWall = System.currentTimeMillis()
            sessionStartMs = nowWall
            sessionLastActiveMs = nowWall
            sessionPausedAtMs = 0L
            sessionDayEpoch = localReadingDayEpoch(trackerSettings.dayStartHour, nowWall)
            sessionStartProgress = currentBookProgressFraction()
            timerEngine.resumeClock(SystemClock.elapsedRealtime())
            timerPaused = false
        }
    }
    SideEffect {
        onRegisterExitHook {
            if (!exitFinalizedRef[0]) {
                exitFinalizedRef[0] = true
                finishSession(true)
            }
        }
    }
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                catchUpTimerIfRunning(stopLoop = true)
                if (sessionPausedAtMs == 0L) sessionPausedAtMs = System.currentTimeMillis()
                flushPendingProgress(true)
                flushSession(true)
                if (history != null) lookupScope.launch(Dispatchers.IO) { history.drain() }
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    DisposableEffect(keyInput) {
        onDispose {
            onRegisterExitHook(null)
            if (!exitFinalizedRef[0]) {
                exitFinalizedRef[0] = true
                catchUpTimerIfRunning(stopLoop = true)
                timerPaused = true
                flushPendingProgress(true)
                flushSession(true)
            }
            keyInput.handle = null
            performance.cancel()
        }
    }
    SideEffect {
        keyInput.handle = keyHandler@{ event ->
            if (guideOpen || panel != null || lookupState.visible) return@keyHandler false
            val modifierMask = KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON or KeyEvent.META_SHIFT_ON or KeyEvent.META_META_ON
            val noModifiers = (KeyEvent.normalizeMetaState(event.metaState) and modifierMask) == 0
            val customCommand = shortcuts.entries.firstOrNull { (cmd, key) ->
                key != null && key != cmd.default && key.matches(event)
            }?.key
            val hardwareCommand = if (einkSettings.hardwareKeysEnabled && noModifiers) {
                resolveEInkHardwareKey(event.keyCode, einkSettings.swapHardwareKeys)
            } else {
                null
            }
            val defaultCommand = shortcuts.entries.firstOrNull { (cmd, key) ->
                key != null && key == cmd.default && key.matches(event)
            }?.key?.takeUnless {
                BuildConfig.EREADER_BUILD && !einkSettings.hardwareKeysEnabled &&
                    (it == ReaderCommand.Previous || it == ReaderCommand.Next)
            }
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0 && layout.visualNovel && noModifiers) {
                when (event.keyCode) {
                    KeyEvent.KEYCODE_L -> {
                        panel = ReaderPanel.VnBacklog
                        return@keyHandler true
                    }
                    KeyEvent.KEYCODE_H -> {
                        vnController.toggleCardHidden?.invoke()
                        return@keyHandler true
                    }
                    KeyEvent.KEYCODE_R -> {
                        val curSlide = vnSlides.getOrNull(vnSlideIndex) as? VnSlide.Text
                        if (curSlide != null && book.imported != null) {
                            startLiveReadAloud(visible.chapter, curSlide.utf16Start, replay = curSlide)
                        }
                        return@keyHandler true
                    }
                    KeyEvent.KEYCODE_T -> {
                        vnController.autoRunning = !vnController.autoRunning
                        return@keyHandler true
                    }
                    KeyEvent.KEYCODE_MOVE_HOME -> {
                        vnSlides.firstOrNull()?.let { first ->
                            val pos = ReaderPosition(visible.chapter, first.utf16Start)
                            if (previewing) peek = pos else onProgress(pos)
                        }
                        return@keyHandler true
                    }
                    KeyEvent.KEYCODE_MOVE_END -> {
                        vnSlides.lastOrNull()?.let { last ->
                            val pos = ReaderPosition(visible.chapter, last.utf16Start)
                            if (previewing) peek = pos else onProgress(pos)
                        }
                        return@keyHandler true
                    }
                }
            }
            val command = customCommand ?: hardwareCommand ?: defaultCommand ?: return@keyHandler false
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                when (command) {
                    ReaderCommand.GoHome, ReaderCommand.GoLibrary, ReaderCommand.GoReadingPath,
                    ReaderCommand.GoStats, ReaderCommand.OpenBook -> onBack()
                    ReaderCommand.OpenSettings -> panel = ReaderPanel.Appearance
                    ReaderCommand.Dismiss -> if (fullscreen) onFullscreen(false) else if (peek != null) clearPeek() else onBack()
                    ReaderCommand.Previous -> stepViewport(false)
                    ReaderCommand.Next -> stepViewport(true)
                    ReaderCommand.Find -> panel = ReaderPanel.Find
                    ReaderCommand.Contents -> panel = ReaderPanel.Contents
                    ReaderCommand.Saved -> panel = ReaderPanel.SavedItems
                    ReaderCommand.Bookmark -> {
                        val pos = currentStartOfPage()
                        val existing = items.lastOrNull { it.passage == null && it.position.chapter == pos.chapter && kotlin.math.abs(it.position.offset - pos.offset) <= 64 }
                        if (existing != null) saved.remove(existing.id) {} else saved.add(ReaderSavedItem(pos))
                    }
                    ReaderCommand.PauseTracker -> timerPaused = !timerPaused
                    ReaderCommand.Controls -> toggleControls()
                    ReaderCommand.TtsPlayPause -> {
                        if (liveAudioActive) ReadAloudEngine.togglePlayPause()
                        else if (book.imported != null) startLiveReadAloud(visible.chapter, currentStartOfPage().offset)
                    }
                    ReaderCommand.TtsPrevSentence -> if (liveAudioActive) ReadAloudEngine.previousSentence()
                    ReaderCommand.TtsNextSentence -> if (liveAudioActive) ReadAloudEngine.nextSentence()
                    ReaderCommand.QuoteExport -> {
                        if (selectedText.isNotBlank()) panel = ReaderPanel.Quote
                    }
                    ReaderCommand.MarkWordKnown -> {
                        val term = lookupState.selectedText.trim()
                        if (term.isNotEmpty()) {
                            onSetWordKnown(term, book.language, true)
                        }
                    }
                }
            }
            true
        }
    }
    val animateBars = LocalYeduMotion.current.enabled && !BuildConfig.EREADER_BUILD
    val hasFsTop = einkSettings.hasContentOn(StatusBarPosition.Top)
    val hasFsBottom = einkSettings.hasContentOn(StatusBarPosition.Bottom)
    val fsStatusAlpha = if (!animateBars) {
        rememberUpdatedState(if (fullscreen) 1f else 0f)
    } else {
        animateFloatAsState(
            targetValue = if (fullscreen) 1f else 0f,
            animationSpec = tween(READER_BARS_FADE_MS, easing = FastOutSlowInEasing),
            label = "Reader status bar fade",
        )
    }
    BackHandler(enabled = activeFootnote != null || fullscreen || peek != null) {
        when {
            activeFootnote != null -> activeFootnote = null
            fullscreen -> onFullscreen(false)
            else -> clearPeek()
        }
    }
    val dismissPanel = {
        pendingContents = null
        panel = null
    }
    val effCpm = trackerSettings.manualCpm(book.language).takeIf { it > 0 }
        ?: languageTotals.measuredCpm30d
        ?: trackerSettings.fallbackSpeed(book.language)
    val bottomBarConfig = ReaderBottomBarConfig(
        isContinuous = isContinuous,
        isVisualNovel = layout.visualNovel,
        vnSlideIndex = vnSlideIndex.coerceIn(0, (vnSlides.size - 1).coerceAtLeast(0)),
        vnSlideCount = vnSlides.size,
        vnEndOffset = vnSlides.getOrNull(vnSlideIndex)?.utf16End ?: 0,
        chapterIndex = visible.chapter,
        chapterCount = book.chapters.size,
        chapterTitle = entry.title,
        chapterIndicator = chapterIndicator,
        charPrefixIndex = charPrefixIndex,
        bookTotalChars = bookTotalChars,
        effCpm = effCpm,
        bottomBarSettings = bottomBarSettings,
        trackerSettings = trackerSettings,
        timerPaused = timerPaused,
        listenSeconds = listenSeconds,
        listenChars = listenChars,
        audioSeconds = audioSeconds,
        audioChars = audioChars,
    )
    val appPalette = p
    ReaderChrome(pagePalette) {
    @Suppress("NAME_SHADOWING") val p = LocalYedu.current
    // The page's colour goes on behind the system bars, whose icons suit it, not the app's.
    Box(Modifier.fillMaxSize().drawBehind { drawRect(p.base, Offset(-size.width, -size.height), size * 3f) }) {
        Layout(
            modifier = Modifier.fillMaxSize().background(p.base),
            content = {
                OverlayReaderControls(shown = !fullscreen, animate = animateBars, towardTop = true) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 3.dp), verticalAlignment = Alignment.CenterVertically) {
                        GlyphButton(Glyph.Back, "Back", onClick = if (peek != null) clearPeek else onBack)
                        Column(Modifier.weight(1f)) {
                            if (onSaveScratch != null) {
                                TextButton(onClick = onSaveScratch) { Text("Save to Library") }
                            } else {
                                val titleFont = if (book.language.isChinese) LocalChineseUiFont.current else null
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
                        }
                        // Common actions stay one tap away; the rest are under Reading tools.
                        GlyphButton(Glyph.Find, "Find in book") { panel = ReaderPanel.Find }
                        if (book.imported != null && !liveAudioActive && spoken == null) {
                            GlyphButton(Glyph.ReadAloud, "Read aloud") {
                                val startPos = currentStartOfPage()
                                startLiveReadAloud(startPos.chapter, startPos.offset)
                            }
                        }
                        if (book.imported != null && onOpenLastingTales != null) {
                            LastingTalesIconButton(
                                description = lastingTalesSummary?.let { "LastingTales ($it)" } ?: "LastingTales",
                                tint = if (lastingTalesActive) p.mauve else p.text,
                                onClick = { onOpenLastingTales(visible.chapter) },
                            )
                        }
                        GlyphButton(Glyph.Contents, "Contents") { panel = ReaderPanel.Contents }
                        GlyphButton(Glyph.Type, "Reading appearance") { panel = ReaderPanel.Appearance }
                        GlyphButton(Glyph.More, "Reading tools") { panel = ReaderPanel.Actions }
                        TrackingToggle(tracking = !timerPaused, onClick = toggleTracking)
                    }
                    HorizontalDivider(color = p.border.soft(0.6f))
                    if (then != null) {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("Highlighting words you didn’t know on $then", Modifier.weight(1f),
                                color = p.muted, style = MaterialTheme.typography.bodySmall)
                            TextButton(onShowCurrent) { Text("Show current") }
                        }
                    }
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
                                ) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                        Symbol(Glyph.Previous, p.accentText, 16)
                                        Text("Prev")
                                    }
                                }
                                TextButton(
                                    onClick = {
                                        val next = (searchHitIndex + 1) % searchHits.size
                                        val hit = searchHits[next]
                                        searchHitIndex = next
                                        peek = hit.position
                                        searchHit = hit.position
                                        matchLength = hit.length
                                    },
                                ) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                        Text("Next")
                                        Symbol(Glyph.Next, p.accentText, 16)
                                    }
                                }
                            }
                            TextButton(onClick = clearPeek) { Text("Back to place") }
                            TextButton(
                                enabled = (layout.visualNovel && isPageReady) || hud.page != null,
                                onClick = {
                                    val target = currentStartOfPage()
                                    if (isContinuous) {
                                        scrollHighWater[target.chapter] = maxOf(scrollHighWater[target.chapter] ?: 0, target.offset)
                                    }
                                    if (layout.visualNovel) {
                                        entry.source?.let { src ->
                                            val pct = bookPercent(target.chapter, (vnSlideIndex + 1f) / vnSlides.size.coerceAtLeast(1), book.chapters.size)
                                            onSourceProgress(SourcePosition(target.chapter.toUInt(), src.sourceOffset(target.offset)), pct, true)
                                        }
                                    } else {
                                        hud.page?.let(saveMeasured)
                                    }
                                    dismissAllPeek()
                                    onProgress(target)
                                    flushPendingProgress(true, force = true)
                                },
                            ) { Text("Read here") }
                        }
                    }
                }
                LaunchedEffect(liveAudioActive, liveAudio.spine, liveAudio.utf16Start, liveAudio.utf16End, liveAudio.playId) {
                    if (!liveAudioActive) return@LaunchedEffect
                    val targetSpine = liveAudio.spine.coerceIn(0, book.chapters.lastIndex)
                    val targetOffset = liveAudio.utf16Start
                    if (visible.chapter != targetSpine) {
                        move(ReaderPosition(targetSpine, targetOffset))
                    } else if (layout.visualNovel) {
                        val curSlide = vnSlides.getOrNull(vnSlideIndex)
                        if (!vnSettings.voiceOnStep && !vnController.autoRunning && curSlide?.containsOffset(targetOffset) != true) {
                            move(ReaderPosition(targetSpine, targetOffset))
                        }
                    } else if (!isContinuous) {
                        val currentPage = hud.page
                        val pageEnd = currentPage?.next ?: Int.MAX_VALUE
                        if (currentPage != null && (targetOffset < currentPage.start || targetOffset >= pageEnd)) {
                            // Pages turned in place leave the position behind, so turn the view itself too.
                            if (peek == null) viewportController.turnImmediate(targetOffset)
                            move(ReaderPosition(targetSpine, targetOffset))
                        }
                    } else {
                        if (targetOffset < liveScroll.topOffset || liveAudio.utf16End > liveScroll.bottomOffset) {
                            move(ReaderPosition(targetSpine, targetOffset))
                        }
                    }
                }
                // A sentence that goes on past the page: turn when the voice gets to the next one.
                val followWithin = liveAudioActive && liveAudio.playing && !liveAudio.loading && peek == null &&
                    !layout.visualNovel && !isContinuous && liveAudio.spine == visible.chapter
                LaunchedEffect(followWithin, liveAudio.spine, liveAudio.utf16Start, liveAudio.utf16End, liveAudio.playId) {
                    if (!followWithin) return@LaunchedEffect
                    val heard = liveAudio
                    val start = heard.utf16Start
                    // The last page turned to: going back by hand to the one before it stays.
                    var turnedTo = start
                    snapshotFlow { hud.page?.next }.collectLatest { next ->
                        if (next == null || next <= turnedTo || next >= heard.utf16End) return@collectLatest
                        val reached = spokenFraction(heard.sentenceText, (next - start).toUInt())
                        while ((ReadAloudEngine.voiceFraction() ?: 0f) < reached) delay(50L)
                        turnedTo = next
                        viewportController.turnImmediate(next)
                        move(ReaderPosition(heard.spine, next))
                    }
                }
                val spokenHighlightRange = when {
                    liveAudioActive && liveAudio.spine == visible.chapter && liveAudio.utf16End > liveAudio.utf16Start -> liveAudio.range
                    spoken != null && spoken.position.chapter == visible.chapter -> spoken.range
                    else -> null
                }
                val handleWordTap: (ViewportSelection, Int?) -> Unit = labelWordTap@{ shownTap, performanceId ->
                    // Lookups read the book's own script, not the 简/繁 view.
                    val tapped = shownTap.copy(
                        text = entry.source?.originalAt(shownTap.offset, shownTap.text.length, shownTap.text) ?: shownTap.text,
                    )
                    noteInteraction()
                    if (liveAudioActive && tapToJumpAudio) {
                        if (liveAudio.spine == visible.chapter) {
                            ReadAloudEngine.jumpToOffset(tapped.offset)
                        } else {
                            startLiveReadAloud(visible.chapter, tapped.offset)
                        }
                    } else if (tapped.text.isNotBlank()) {
                        lookupState.pendingJob?.cancel()
                        val location = visible.copy(offset = tapped.offset)
                        fun showLookup(
                            results: List<DictionaryLookupGroup>,
                            resolvedText: String = tapped.text,
                            resolvedLocation: ReaderPosition = location,
                            resolvedEndOffset: Int = tapped.endOffset,
                            resolvedHighlights: List<IntRange> = emptyList(),
                        ) {
                            performanceId?.let { lookupPerformance.mark(it, "ready") }
                            lookupState.open(
                                text = resolvedText,
                                location = resolvedLocation,
                                endOffset = resolvedEndOffset,
                                span = tapped.wordTop..tapped.wordBottom,
                                results = results,
                                perfId = performanceId,
                                tapX = tapped.wordX,
                                resolvedHighlights = resolvedHighlights,
                            )
                            syncViewportLookupOverlay()
                            ReadAloudEngine.pauseForLookup()
                        }
                        val useParagraphContext = (book.language.isLatin ||
                            book.language == BookLanguage.Japanese ||
                            book.language == BookLanguage.Korean) && lookupLatinContext != null
                        if (useParagraphContext) {
                            val raw = entry.source?.original
                            if (raw != null && raw.isNotEmpty()) {
                                val off = tapped.offset.coerceIn(0, raw.length)
                                val prevNl = if (off > 0) raw.lastIndexOf('\n', off - 1) else -1
                                val sliceStart = maxOf(if (prevNl >= 0) prevNl + 1 else 0, off - 512)
                                val nextNl = raw.indexOf('\n', off)
                                val sliceEnd = minOf(if (nextNl >= 0) nextNl else raw.length, off + 512)
                                val localSlice = raw.substring(sliceStart, sliceEnd)
                                val localOff = (off - sliceStart).coerceAtLeast(0)
                                val cachedCtx = cachedLookupContext?.invoke(localSlice, localOff)
                                if (cachedCtx != null) {
                                    if (book.language.isLatin) {
                                        val resolvedHighlights = resolveLatinHighlightRanges(
                                            primary = cachedCtx.firstOrNull(),
                                            sliceStart = sliceStart,
                                            chapterLength = raw.length,
                                        )
                                        val primarySpan = resolvedHighlights.firstOrNull()
                                        if (primarySpan != null) {
                                            val spanStart = primarySpan.first
                                            val spanEnd = primarySpan.last + 1
                                            showLookup(
                                                results = cachedCtx,
                                                resolvedText = raw.substring(spanStart, spanEnd),
                                                resolvedLocation = visible.copy(offset = spanStart),
                                                resolvedEndOffset = spanEnd,
                                                resolvedHighlights = resolvedHighlights,
                                            )
                                        } else {
                                            showLookup(cachedCtx)
                                        }
                                        return@labelWordTap
                                    } else if (cachedCtx.isNotEmpty()) {
                                        showLookup(cachedCtx)
                                        return@labelWordTap
                                    }
                                }
                            }
                        }
                        val cached = cachedLookup(tapped.text)
                        if (!useParagraphContext && cached != null) {
                            showLookup(cached)
                            if (!popupSettings.showUnlisted && cached.isNotEmpty()) return@labelWordTap
                        }
                        // Dispatch immediately on Main.immediate instead of waiting two Choreographer VSyncs on AndroidUiDispatcher.
                        lookupState.pendingJob = lookupScope.launch(Dispatchers.Main.immediate) {
                            if (useParagraphContext) {
                                val raw = entry.source?.original
                                if (raw != null && raw.isNotEmpty()) {
                                    val off = tapped.offset.coerceIn(0, raw.length)
                                    val prevNl = if (off > 0) raw.lastIndexOf('\n', off - 1) else -1
                                    val sliceStart = maxOf(if (prevNl >= 0) prevNl + 1 else 0, off - 512)
                                    val nextNl = raw.indexOf('\n', off)
                                    val sliceEnd = minOf(if (nextNl >= 0) nextNl else raw.length, off + 512)
                                    val localSlice = raw.substring(sliceStart, sliceEnd)
                                    val ctxResults = lookupLatinContext(localSlice, (off - sliceStart).coerceAtLeast(0))
                                    if (book.language.isLatin) {
                                        val resolvedHighlights = resolveLatinHighlightRanges(
                                            primary = ctxResults.firstOrNull(),
                                            sliceStart = sliceStart,
                                            chapterLength = raw.length,
                                        )
                                        val primarySpan = resolvedHighlights.firstOrNull()
                                        if (primarySpan != null) {
                                            val spanStart = primarySpan.first
                                            val spanEnd = primarySpan.last + 1
                                            showLookup(
                                                results = ctxResults,
                                                resolvedText = raw.substring(spanStart, spanEnd),
                                                resolvedLocation = visible.copy(offset = spanStart),
                                                resolvedEndOffset = spanEnd,
                                                resolvedHighlights = resolvedHighlights,
                                            )
                                        } else {
                                            showLookup(ctxResults)
                                        }
                                        return@launch
                                    } else {
                                        showLookup(ctxResults)
                                        if (ctxResults.isNotEmpty()) return@launch
                                    }
                                } else {
                                    showLookup(lookupWord(tapped.text))
                                    return@launch
                                }
                            }
                            val results = cached ?: lookupWord(tapped.text).also { showLookup(it) }
                            if (!popupSettings.showUnlisted && results.isNotEmpty()) return@launch
                            val raw = entry.source?.original ?: return@launch
                            val wordLookup = bookWordAt?.takeIf { hasDictionaries } ?: return@launch
                            // Pass only the enclosing paragraph window (~200-512 chars) across JNI instead of the whole chapter.
                            val off = tapped.offset.coerceIn(0, raw.length)
                            val prevNl = raw.lastIndexOf('\n', (off - 1).coerceAtLeast(0))
                            val sliceStart = maxOf(if (prevNl >= 0) prevNl + 1 else 0, off - 512)
                            val nextNl = raw.indexOf('\n', off)
                            val sliceEnd = minOf(if (nextNl >= 0) nextNl else raw.length, off + 512)
                            val localSlice = raw.substring(sliceStart, sliceEnd)
                            val localWord = wordLookup.invoke(localSlice, off - sliceStart) ?: return@launch
                            val word = localWord.copy(
                                start = (localWord.start.toInt() + sliceStart).toUInt(),
                                end = (localWord.end.toInt() + sliceStart).toUInt(),
                            )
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
                            if (listed || !popupSettings.showUnlisted && results.isNotEmpty()) return@launch
                            if (!lookupState.visible || lookupState.selectedText != tapped.text) return@launch
                            val unlisted = DictionaryLookupGroup(
                                term = word.word,
                                matchedLength = chars,
                                readings = emptyList(),
                                freqs = emptyList(),
                                senses = emptyList(),
                                unlisted = true,
                            )
                            lookupState.updateUnlisted(
                                text = fromStart.first,
                                location = visible.copy(offset = start),
                                endOffset = word.end.toInt(),
                                results = listOf(unlisted) + fromStart.second,
                            )
                            syncViewportLookupOverlay()
                        }
                    }
                }
                val handleSelection: (ViewportSelection) -> Unit = { selection ->
                    noteInteraction()
                    if (selection.text.isNotBlank()) {
                        selectedText = entry.source?.originalAt(selection.offset, selection.text.length, selection.text) ?: selection.text
                        selectionPosition = visible.copy(offset = selection.offset)
                        selectionEnd = selection.endOffset
                        panel = ReaderPanel.Selection
                    }
                }
                val viewportCutoutSides = run {
                    var sides = WindowInsetsSides.Horizontal
                    if (!hasFsTop) sides += WindowInsetsSides.Top
                    if (!hasFsBottom) sides += WindowInsetsSides.Bottom
                    sides
                }
                Box(
                    Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout.only(viewportCutoutSides)),
                ) {
                if (layout.visualNovel) {
                    VisualNovelViewport(
                        language = book.language,
                        chapter = entry,
                        slides = vnSlides,
                        slideIndex = vnSlideIndex,
                        gateStore = vnStore,
                        chapterIndex = visible.chapter,
                        settings = vnSettings,
                        layout = layout,
                        palette = pagePalette,
                        vocabulary = wordMarks,
                        savedHighlights = highlights,
                        match = match,
                        lookupHighlights = lookupState.highlightRangesFor(visible.chapter),
                        revealedSpoilers = revealedSpoilers,
                        onToggleSpoiler = { idx ->
                            revealedSpoilers = if (idx in revealedSpoilers) revealedSpoilers - idx else revealedSpoilers + idx
                        },
                        performance = performance,
                        lookupPerformance = lookupPerformance,
                        coveredByLookup = lookupState.visible,
                        hasPreviousChapter = visible.chapter > 0,
                        hasNextChapter = visible.chapter < book.chapters.lastIndex,
                        isBookRead = isBookRead,
                        onMarkBookRead = onMarkBookRead,
                        onStepSlide = stepVnSlide,
                        onChapterAdvance = handleChapterAdvance,
                        onWordTap = handleWordTap,
                        onSelection = handleSelection,
                        onLinkTap = followLink,
                        onBlankTap = if (BuildConfig.EREADER_BUILD) null else toggleControls.takeIf { tapToToggle || fullscreen },
                        onOpenBacklog = { panel = ReaderPanel.VnBacklog },
                        onOpenVnSettings = { panel = ReaderPanel.VnSettings },
                        controller = vnController,
                        autoPaused = panel != null || !isPageReady || previewing || playing ||
                            (liveAudioActive && !vnSettings.autoVoice) ||
                            breakReminders?.isSpeakingAloud == true,
                        speakAndWait = if (book.imported == null) null else { line ->
                            val done = kotlinx.coroutines.CompletableDeferred<Unit>()
                            startLiveReadAloud(visible.chapter, line.utf16Start, replay = line, onSlideEnd = { done.complete(Unit) })
                            val job = pendingAudio
                            try {
                                job?.join()
                                while (!done.isCompleted && job === pendingAudio && ReadAloudEngine.state.value.let { it.active && it.error == null }) {
                                    delay(80)
                                }
                                done.isCompleted
                            } finally {
                                if (job === pendingAudio && !done.isCompleted) {
                                    job?.cancel()
                                    if (ReadAloudEngine.state.value.error == null) ReadAloudEngine.stop()
                                }
                            }
                        },
                    )
                } else {
                val chapterSearchMatches = remember(searchHits, visible.chapter, query) {
                    if (query.isBlank() && searchHits.isEmpty()) emptyList()
                    else searchHits.mapNotNull { h ->
                        if (h.position.chapter == visible.chapter && h.length > 0) {
                            h.position.offset until (h.position.offset + h.length)
                        } else null
                    }
                }
                val knownJaWords = remember(book.language, knownWords, vocabVersion, vocabMatcher) {
                    if (book.language == BookLanguage.Japanese && vocabMatcher == null) knownWords.toList() else emptyList()
                }
                ReaderViewport(
                    language = book.language,
                    chapter = entry,
                    offset = if (peek != null) visible.offset else hud.liveOffset,
                    match = match,
                    allSearchMatches = chapterSearchMatches,
                    lookupHighlights = emptyList(),
                    knownJapaneseWords = knownJaWords,
                    knownJapaneseVersion = vocabVersion,
                    vocabMatcher = vocabMatcher,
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
                    coveredByLookup = false,
                    useImperativeLookupOverlay = true,
                    controller = viewportController,
                    onFirstSize = if (!BuildConfig.EREADER_BUILD || book.imported == null) null else ({ size ->
                        lookupScope.launch(Dispatchers.IO) { size.save(context) }
                    }),
                    onPage = { measured ->
                        val turnedHere = forwardTarget.measured(visible.chapter, measured.start)
                        hud.page = measured
                        if (!lookupPrepared) {
                            lookupScope.launch {
                                withFrameNanos { }
                                lookupPrepared = true
                            }
                        }
                        if (!isContinuous) {
                            hud.liveOffset = placeAfterLayout(hud.liveOffset, measured)
                            if (visible.offset == Int.MAX_VALUE) move(visible.copy(offset = measured.start))
                            if (!previewing) {
                                saveMeasured(measured)
                                if (canCountReadingChars() && !creditedFinish && visible.chapter == book.chapters.lastIndex && measured.next == null) {
                                    if (countedPages.add(visible.chapter to measured.start)) {
                                        // Keep the existing final-page total even on restore, without inventing an encounter.
                                        hud.addForwardChars(if (turnedHere) {
                                            recordForward(measured.start, Int.MAX_VALUE, ProgressHistory.Commit.Page)
                                        } else {
                                            (charPrefixIndex.countBefore(Int.MAX_VALUE) - charPrefixIndex.countBefore(measured.start)).coerceAtLeast(0)
                                        })
                                        creditedFinish = true
                                        flushSession(false)
                                    }
                                }
                            }
                        }
                    },
                    onScrollProgress = { sp ->
                        liveScroll.fraction = sp.readFraction
                        liveScroll.topOffset = sp.topOffset
                        liveScroll.bottomOffset = sp.bottomOffset
                        val pctInt = (sp.chapterFraction * 100f).roundToInt().coerceIn(0, 100)
                        if (hud.scrollPercent != pctInt) hud.scrollPercent = pctInt
                        if (visible.offset == Int.MAX_VALUE) move(visible.copy(offset = sp.topOffset))
                        if (!previewing) {
                            if (sp.settled && hud.liveOffset != sp.topOffset) {
                                hud.liveOffset = sp.topOffset
                            }
                            entry.source?.let { source ->
                                val pct = bookPercent(visible.chapter, sp.readFraction, book.chapters.size)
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
                                val wasIdle = noteInteraction()
                                val canCount = !wasIdle && canCountReadingChars()
                                val hw = scrollHighWater[visible.chapter] ?: sp.topOffset
                                val targetEnd = if (sp.atBottom) sp.bottomOffset else sp.topOffset
                                if (targetEnd > hw) {
                                    if (canCount) {
                                        hud.charsRead += recordForward(hw, targetEnd, ProgressHistory.Commit.Scroll)
                                    }
                                    scrollHighWater[visible.chapter] = targetEnd
                                }
                                if (canCount && sp.settled && hud.charsRead - lastFlushedCharsRef[0] >= 80) {
                                    flushSession(false)
                                }
                            }
                        }
                    },
                    onChapterAdvance = handleChapterAdvance,
                    onScrollInteraction = { noteInteraction() },
                    hasPreviousChapter = visible.chapter > 0,
                    hasNextChapter = visible.chapter < book.chapters.lastIndex,
                    isBookRead = isBookRead,
                    onMarkBookRead = onMarkBookRead,
                    lookupPerformance = lookupPerformance,
                    onWordTap = handleWordTap,
                    onSelection = handleSelection,
                    onBlankTap = if (BuildConfig.EREADER_BUILD) null else toggleControls.takeIf { tapToToggle || fullscreen },
                    onToggleControlsTap = if (BuildConfig.EREADER_BUILD) null else toggleControls,
                    onPageSwipe = turnOneWay,
                    modifier = Modifier.semantics {
                        if (!BuildConfig.EREADER_BUILD && (tapToToggle || fullscreen)) {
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
                            if (failure == null) {
                                if (BuildConfig.EREADER_BUILD) {
                                    Text("Loading…", color = pagePalette.muted, style = MaterialTheme.typography.bodySmall)
                                } else {
                                    CircularProgressIndicator(Modifier.semantics { contentDescription = "Loading chapter" })
                                }
                            }
                            else Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                                Text(failure, color = p.red)
                                TextButton(onClick = { retryChapter++ }) { Text("Retry") }
                            }
                        }
                    }
                )
                }
                ReaderChapterEnd(
                    hud = hud,
                    lookupState = lookupState,
                    controller = viewportController,
                    chapter = visible.chapter,
                    lastChapter = book.chapters.lastIndex,
                    ready = peek == null && isPageReady,
                    visualNovel = layout.visualNovel,
                    vnAtEnd = vnSlides.isNotEmpty() && vnSlideIndex >= vnSlides.lastIndex,
                    isContinuous = isContinuous,
                    endOffer = endOffer,
                    isBookRead = isBookRead,
                    palette = p,
                    onPrepareNextChapter = onPrepareNextChapter,
                    onMarkBookRead = onMarkBookRead,
                    onCloseOffer = { endOffer = false },
                )
                }
                OverlayReaderControls(shown = !fullscreen, animate = animateBars, towardTop = false) {
                    HorizontalDivider(color = p.border.soft(0.6f))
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
                    ReaderBottomProgressRow(
                        hud = hud,
                        config = bottomBarConfig,
                        onStep = stepViewport,
                        onOpenSession = if (BuildConfig.EREADER_BUILD) toggleControls else ({ panel = ReaderPanel.Session }),
                        onHideControls = if (BuildConfig.EREADER_BUILD) toggleControls else null,
                    )
                    if (bottomBarSettings.goalBar && (trackerSettings.dailyGoalMinutes > 0 || trackerSettings.dailyGoalChars > 0)) {
                        Box(Modifier.fillMaxWidth().height(2.dp).background(p.border.tint(0.25f))) {
                            Box(Modifier.fillMaxWidth(goalProgress).height(2.dp).background(p.teal))
                        }
                    }
                }
                val needClock = (hasFsTop && einkSettings.fullscreenItemSlots[FullscreenStatusItemKind.Clock]?.bar == StatusBarPosition.Top) ||
                    (hasFsBottom && einkSettings.fullscreenItemSlots[FullscreenStatusItemKind.Clock]?.bar == StatusBarPosition.Bottom)
                val needBattery = (hasFsTop && einkSettings.fullscreenItemSlots[FullscreenStatusItemKind.Battery]?.bar == StatusBarPosition.Top) ||
                    (hasFsBottom && einkSettings.fullscreenItemSlots[FullscreenStatusItemKind.Battery]?.bar == StatusBarPosition.Bottom)
                val deviceStatus = rememberFullscreenDeviceStatus(needClock = needClock, needBattery = needBattery)
                Box(Modifier.fillMaxWidth()) {
                    if (hasFsTop) {
                        ReaderFullscreenStatusBar(
                            position = StatusBarPosition.Top,
                            hud = hud,
                            config = bottomBarConfig,
                            eink = einkSettings,
                            device = deviceStatus,
                            active = fullscreen,
                            alpha = fsStatusAlpha,
                            onToggleControls = toggleControls,
                            inlineTracking = if (!einkSettings.fullscreenHideTrackingButton) (!timerPaused to toggleTracking) else null,
                        )
                    }
                }
                Box(Modifier.fillMaxWidth()) {
                    if (hasFsBottom) {
                        ReaderFullscreenStatusBar(
                            position = StatusBarPosition.Bottom,
                            hud = hud,
                            config = bottomBarConfig,
                            eink = einkSettings,
                            device = deviceStatus,
                            active = fullscreen,
                            alpha = fsStatusAlpha,
                            onToggleControls = toggleControls,
                        )
                    }
                }
            },
        ) { children, constraints ->
            val (toolbar, viewport, progressBar, fullscreenTopBar, fullscreenBottomBar) = children
            val barConstraints = constraints.copy(minHeight = 0)
            val top = toolbar.measure(barConstraints)
            val bottom = progressBar.measure(barConstraints)
            val fsTop = fullscreenTopBar.measure(barConstraints)
            val fsBottom = fullscreenBottomBar.measure(barConstraints)
            val pageTop = fsTop.height
            val pageBottom = fsBottom.height
            val pageHeight = (constraints.maxHeight - pageTop - pageBottom).coerceAtLeast(0)
            hud.barOverPage = (bottom.height - pageBottom).coerceAtLeast(0)
            val pageView = viewport.measure(Constraints.fixed(constraints.maxWidth, pageHeight))
            layout(constraints.maxWidth, constraints.maxHeight) {
                pageView.placeRelative(0, pageTop)
                fsTop.placeRelative(0, 0, zIndex = 0.5f)
                fsBottom.placeRelative(0, constraints.maxHeight - fsBottom.height, zIndex = 0.5f)
                top.placeRelative(0, 0, zIndex = 1f)
                bottom.placeRelative(0, constraints.maxHeight - bottom.height, zIndex = 1f)
            }
        }

        Bars(
            shown = fullscreen && floatsInFullscreen(einkSettings),
            animate = animateBars,
            modifier = Modifier.align(Alignment.TopEnd),
        ) {
            val trackingFloats = trackingFloats(einkSettings)
            val exitFloats = exitFloats(einkSettings)
            // The tracking switch stays reachable while the reading controls are hidden, tucked up
            // into the empty top-right band above the viewport so it never overlaps the book text.
            val density = LocalDensity.current
            val cutoutTopPx = WindowInsets.displayCutout.getTop(density)
            val view = LocalView.current
            val rightCutoutBlocked = remember(cutoutTopPx, view.width) {
                if (cutoutTopPx <= 0 || view.width <= 0) false
                else {
                    val slotW = with(density) { (if (trackingFloats && exitFloats) 92.dp else 48.dp).roundToPx() }
                    val slotLeft = (view.width - slotW).coerceAtLeast(0)
                    val rects = view.rootWindowInsets?.displayCutout?.boundingRects.orEmpty()
                    rects.any { r -> r.top < cutoutTopPx && r.right > slotLeft && r.left < view.width }
                }
            }
            val cutoutTopDp = with(density) { cutoutTopPx.toDp() }
            val topPad = if (rightCutoutBlocked) cutoutTopDp else 0.dp
            val buttonHeight = if (!rightCutoutBlocked && cutoutTopPx > 0) {
                cutoutTopDp.coerceIn(32.dp, 48.dp)
            } else {
                32.dp
            }
            Row(
                Modifier
                    .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.End))
                    .padding(top = topPad, end = 6.dp),
            ) {
                if (exitFloats) FloatingReaderButton(
                    glyph = Glyph.ExitFullScreen,
                    description = "Exit full screen",
                    height = buttonHeight,
                    onClick = toggleControls,
                )
                if (trackingFloats) FloatingReaderButton(
                    glyph = if (timerPaused) Glyph.Play else Glyph.Pause,
                    description = if (timerPaused) "Start reading tracking" else "Pause reading tracking",
                    height = buttonHeight,
                    onClick = toggleTracking,
                )
            }
        }
        ReaderLookupOverlay(
            prepared = lookupPrepared,
            state = lookupState,
            book = book,
            isSample = native == null,
            knownWords = knownWords,
            hasDictionaries = hasDictionaries,
            vocabVersion = vocabVersion,
            wordKnowledgeStatus = wordKnowledgeStatus,
            onSetWordKnown = onSetWordKnown,
            isName = isName,
            onToggleName = onToggleName,
            savedWordsVersion = savedWordsVersion,
            isWordSaved = isWordSaved,
            onWordHistory = onWordHistory,
            onToggleSaveWord = onToggleSaveWord?.let { cb ->
                { grp, lng ->
                    val ch = entry
                    val extra = linkedMapOf<String, String>()
                    extra["chapter"] = ch.title
                    extra["chapter_number"] = (visible.chapter + 1).toString()
                    val off = lookupState.selectionPosition?.offset ?: visible.offset
                    val cloze = extractSurroundingCloze(ch, off, grp.matchedLength.coerceAtLeast(1), grp.term, lng)
                    if (cloze.full.isNotBlank()) extra["sentence"] = cloze.full
                    val rawText = ch.source?.original ?: ch.paragraphs.joinToString("\n")
                    if (rawText.isNotEmpty()) {
                        val clamped = off.coerceIn(0, rawText.length)
                        val pStart = if (clamped > 0) rawText.lastIndexOf('\n', clamped - 1) + 1 else 0
                        val pEnd = rawText.indexOf('\n', clamped).let { if (it < 0) rawText.length else it }
                        val para = rawText.substring(pStart, pEnd).trim()
                        if (para.isNotBlank()) extra["paragraph"] = para
                    }
                    cb(grp, lng, extra)
                }
            },
            wordInfo = wordInfo,
            wordInfoVersion = wordInfoVersion,
            onKnownWord = onKnownWord,
            history = history,
            historySession = sessionId,
            onLookedUp = onLookedUp,
            cachedLookup = cachedLookup,
            lookupWord = lookupWord,
            lookupInPopup = lookupInPopup,
            explainKoreanGrammar = explainKoreanGrammar,
            onSpeakWord = onSpeakWord,
            onLookupLoaded = syncViewportLookupOverlay,
            ankiState = ankiState,
            onQuickAddAnkiCard = onQuickAddAnkiCard,
            onCheckAnkiDuplicate = onCheckAnkiDuplicate,
            lookupPerformance = lookupPerformance,
            popupSettings = popupSettings,
            dictionaries = dictionaries,
            appPalette = appPalette,
            currentEntry = { currentEntryRef[0] },
            currentChapterIndex = { currentChapterIndexRef[0] },
            playback = if (book.imported != null) {
                lookupPlayback(liveAudio.takeIf { liveAudioActive }) {
                    val location = lookupState.selectionPosition ?: currentStartOfPage()
                    startLiveReadAloud(location.chapter, location.offset)
                }
            } else {
                LookupPlayback(
                    playing = playing,
                    onPlayPause = {
                        if (spoken == null) {
                            val location = lookupState.selectionPosition ?: currentStartOfPage()
                            beginPlaybackAt(sentences.near(location))
                        }
                        playing = !playing
                    },
                    onReplay = if (spoken == null) null else ({
                        previewReplay++
                        playing = true
                    }),
                    onNext = if (spoken == null || playbackIndex >= sentences.lastIndex) null else ({
                        beginPlaybackAt(playbackIndex + 1)
                        playing = true
                    }),
                    loading = preparedSentences == null,
                )
            },
            onOpenTools = { primaryTerm, location, end ->
                selectedText = primaryTerm
                selectionPosition = location
                selectionEnd = end
                dismissLookup()
                panel = ReaderPanel.Selection
            },
            onOpenAnki = { word, meaning ->
                val loc = lookupState.selectionPosition
                selectionPosition = loc
                selectionEnd = lookupState.selectionEnd
                selectedText = lookupState.selectedText
                lookupState.hide()
                syncViewportLookupOverlay()
                openAnkiCard(word, meaning, ReaderPanel.Lookup, loc)
            },
            onOpenAnkiGroup = { grp, typedR, typedD ->
                selectionPosition = lookupState.selectionPosition
                selectionEnd = lookupState.selectionEnd
                selectedText = lookupState.selectedText
                lookupState.hide()
                syncViewportLookupOverlay()
                openAnkiGroupCard(grp, typedR, typedD, ReaderPanel.Lookup)
            },
            onDismiss = dismissLookup,
        )
        glowStart?.let { start -> GoalGlow(start) { if (glowStart == start) glowStart = null } }
        MascotGoalCheerOverlay(
            visible = mascotCheerVisible,
            onDismiss = { mascotCheerVisible = false },
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Bottom + WindowInsetsSides.End)),
        )
        activeFootnote?.let { note ->
            NoteCard(
                note = note,
                book = book,
                chapter = visible.chapter,
                place = { Triple(visible.chapter, hud.page?.start, vnSlideIndex) },
                font = layout.font,
                textSize = layout.fontSize,
                palette = pagePalette,
                appPalette = p,
                model = model,
                onJump = {
                    activeFootnote = null
                    jumpToLink(note.link)
                },
                onClose = { activeFootnote = null },
            )
        }
    }

    val activePanel = panel ?: return@ReaderChrome
    if (activePanel == ReaderPanel.Lookup) return@ReaderChrome
    YeduSheet(
        close = dismissPanel,
        color = if (BuildConfig.EREADER_BUILD) p.base else BottomSheetDefaults.ContainerColor,
        whole = true,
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
        einkShare = when (activePanel) {
            // The page stays in sight above these.
            ReaderPanel.Appearance, ReaderPanel.VocabularyHighlights, ReaderPanel.VnSettings -> 0.56f
            ReaderPanel.Contents, ReaderPanel.Find, ReaderPanel.EInk, ReaderPanel.Fonts, ReaderPanel.SavedItems, ReaderPanel.SavedItem,
            ReaderPanel.Note, ReaderPanel.Quote, ReaderPanel.Anki, ReaderPanel.VnBacklog,
            -> 1f
            else -> 0.8f
        },
        einkTitle = when (activePanel) {
            ReaderPanel.Contents -> "Contents"
            ReaderPanel.Find -> "Find in book"
            ReaderPanel.Appearance -> "Reading appearance"
            ReaderPanel.Actions -> "Reading tools"
            ReaderPanel.EInk -> "E-Ink settings"
            ReaderPanel.Fonts -> "Fonts"
            ReaderPanel.VocabularyHighlights -> "Vocabulary highlighting"
            ReaderPanel.VnSettings -> "Visual Novel options"
            ReaderPanel.VnBacklog -> "Chapter backlog · ${entry.title}"
            ReaderPanel.Selection -> "Selected text"
            ReaderPanel.SavedItems -> "Saved passages and bookmarks"
            ReaderPanel.SavedItem -> activeItem?.label ?: "Saved item"
            ReaderPanel.Note -> if (activeItem?.note.isNullOrEmpty()) "Add note" else "Edit note"
            ReaderPanel.RemoveSavedItem -> "Remove saved item?"
            ReaderPanel.Quote -> "Export quote"
            else -> null
        },
        einkBack = when (activePanel) {
            ReaderPanel.EInk -> ({ panel = einkReturn })
            ReaderPanel.Fonts, ReaderPanel.VocabularyHighlights, ReaderPanel.VnSettings -> ({ panel = ReaderPanel.Appearance })
            ReaderPanel.SavedItem -> ({ panel = detailReturn })
            ReaderPanel.Note -> ({ panel = editReturn })
            ReaderPanel.RemoveSavedItem -> ({ panel = ReaderPanel.SavedItem })
            ReaderPanel.Quote -> ({ panel = quoteReturn })
            else -> null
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
                return@YeduSheet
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
                return@YeduSheet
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
                        startLiveReadAloud(visible.chapter, slide.utf16Start, replay = slide)
                    } else null,
                    onClose = { panel = null },
                )
                return@YeduSheet
            }
            else -> Unit
        }
        // Each panel begins at its first page.
        PagedColumn(
            Modifier.fillMaxWidth(),
            inner = Modifier.padding(
                start = if (BuildConfig.EREADER_BUILD) 16.dp else 22.dp,
                end = if (BuildConfig.EREADER_BUILD) 16.dp else 22.dp,
                top = if (BuildConfig.EREADER_BUILD) 6.dp else 0.dp,
                bottom = if (BuildConfig.EREADER_BUILD) 10.dp else 22.dp,
            ),
            state = if (BuildConfig.EREADER_BUILD) key(activePanel) { rememberScrollState() } else rememberScrollState(),
            verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 8.dp else 9.dp),
        ) {
            if (activePanel == ReaderPanel.Translation ||
                (activePanel == ReaderPanel.Playback && !liveAudioActive)
            ) {
                if (preparedSentences == null || modeLocation != null) {
                    Text("Preparing sample text…", color = p.muted)
                    return@PagedColumn
                }
                if (sentences.isEmpty()) {
                    Text("There are no sentences in this book.", color = p.muted)
                    return@PagedColumn
                }
            }
            when (activePanel) {
                ReaderPanel.Contents, ReaderPanel.Find, ReaderPanel.VnBacklog -> Unit
                ReaderPanel.Appearance -> {
                    val presetBookId = book.imported?.id
                    val currentDisplay = ReaderDisplay(layout, theme, pageColor, textColor, customColors)
                    val applyDisplayState: (ReaderDisplay, Boolean) -> Unit = { next, saveGlobally ->
                        layout = next.layout
                        theme = next.theme
                        pageColor = next.paper
                        textColor = next.ink
                        customColors = next.customColors
                        if (saveGlobally) {
                            ReaderDefaultsStore(context).let { d ->
                                d.saveLayout(next.layout)
                                d.saveTheme(next)
                            }
                            if (presetBookId != null) {
                                ReaderDisplayStore(context, presetBookId).clearPerBookOverrides()
                            }
                        }
                        onDisplay(next)
                    }
                    ReadingAppearancePanel(
                        layout, { layout = it; saveDisplay() }, theme, { panel = ReaderPanel.Theme }, tapToToggle, onTapToToggle,
                        language = book.language, onFonts = { panel = ReaderPanel.Fonts },
                        onVnSettings = { panel = ReaderPanel.VnSettings },
                        afterModes = {
                            scriptTarget?.let { target ->
                                ReaderScriptSection(
                                    target = target,
                                    shown = scriptShown,
                                    busy = scriptBusy,
                                    official = scriptOfficial,
                                    onToggle = { applyScript(!scriptShown) },
                                    onOfficial = { official ->
                                        if (official != scriptOfficial) {
                                            scriptOfficial = official
                                            scriptStore.officialForms = official
                                            if (scriptShown) applyScript(true, official, save = false)
                                        }
                                    },
                                )
                            }
                        },
                        einkMarking = {
                            ActionRow("Mark words", vocabMode.label, Glyph.MarkUnknown) { panel = ReaderPanel.VocabularyHighlights }
                        },
                        presets = {
                            val onApplyPresetGlobal: (ReaderPreset, List<String>) -> Unit = { preset, _ ->
                                val store = ReaderPresetStore(context)
                                if (presetBookId != null && store.bookPresetId(presetBookId) != null) {
                                    store.setBookPreset(presetBookId, null)
                                }
                                val (next, _) = applyPresetToAndroidDisplay(context, preset, currentDisplay, applyFonts = false)
                                applyDisplayState(next, true)
                            }
                            val onBindBookPreset: (ReaderPreset) -> Unit = { preset ->
                                if (presetBookId != null) {
                                    ReaderPresetStore(context).setBookPreset(presetBookId, preset.id)
                                    val (next, _) = applyPresetToAndroidDisplay(context, preset, currentDisplay)
                                    applyDisplayState(next, false)
                                }
                            }
                            val onUnbindBookPreset: () -> Unit = {
                                if (presetBookId != null) {
                                    ReaderPresetStore(context).setBookPreset(presetBookId, null)
                                    ReaderDisplayStore(context, presetBookId).clearPerBookOverrides()
                                    val global = ReaderDefaultsStore(context).get()
                                    applyDisplayState(global, false)
                                }
                            }
                            if (BuildConfig.EREADER_BUILD) {
                                EInkPresetsContent(
                                    display = currentDisplay,
                                    language = book.language,
                                    bookId = presetBookId,
                                    onApplyGlobal = onApplyPresetGlobal,
                                    onToggleBookPreset = onBindBookPreset,
                                    onClearBookPreset = onUnbindBookPreset,
                                )
                            } else {
                                ReaderPresetsStrip(
                                    display = currentDisplay,
                                    language = book.language,
                                    bookId = presetBookId,
                                    onApplyGlobal = onApplyPresetGlobal,
                                    onToggleBookPreset = onBindBookPreset,
                                    onClearBookPreset = onUnbindBookPreset,
                                    onToast = { msg ->
                                        android.widget.Toast.makeText(context, msg, android.widget.Toast.LENGTH_SHORT).show()
                                    },
                                )
                            }
                        },
                    )
                    if (!BuildConfig.EREADER_BUILD) ActionRow("Vocabulary highlighting", vocabMode.label, Glyph.MarkUnknown) { panel = ReaderPanel.VocabularyHighlights }
                    // The e-reader edition has them among the reading tools.
                    if (onUpdateEInkSettings != null && !BuildConfig.EREADER_BUILD && (einkSettings.tapZonesEnabled || einkSettings.fullscreenStatusBar || einkSettings.useOnyxEpd)) {
                        ActionRow("E-Ink settings", "Tap & swipe, full-screen bar, refresh, Boox", Glyph.EInkRefresh) {
                            einkReturn = ReaderPanel.Appearance
                            panel = ReaderPanel.EInk
                        }
                    }
                }
                ReaderPanel.EInk -> {
                    val updater = onUpdateEInkSettings
                    if (updater != null) {
                        EInkSettingsScreen(
                            settings = einkSettings,
                            onUpdate = updater,
                            onTestFullRefresh = {
                                panel = null
                                einkRefresh.triggerFullRefresh(einkSettings, hostView)
                            },
                            onBack = { panel = einkReturn },
                        )
                    } else {
                        panel = einkReturn
                    }
                }
                ReaderPanel.VnSettings -> VnSettingsPanel(
                    settings = vnSettings,
                    vertical = layout.vertical,
                    onVertical = { v -> layout = layout.copy(vertical = v); saveDisplay() },
                    onChange = { nextVn ->
                        if (nextVn.voiceOnStep != vnSettings.voiceOnStep) {
                            pendingAudio?.cancel()
                            if (liveAudioActive) ReadAloudEngine.stop()
                        }
                        vnSettings = nextVn
                        vnStore.save(nextVn)
                    },
                    onExitVn = {
                        layout = layout.copy(visualNovel = false)
                        saveDisplay()
                        panel = null
                    },
                    onBack = { panel = ReaderPanel.Appearance },
                    autoRunning = vnController.autoRunning,
                    onToggleAuto = { vnController.autoRunning = it },
                )
                ReaderPanel.VocabularyHighlights -> VocabularyHighlightPanel(
                    mode = vocabMode,
                    decoration = vocabDecoration,
                    ankiMarks = vocabAnkiMarks,
                    onMode = {
                        vocabMode = it
                        saveVocabHighlightPrefs(readerPrefs, it, vocabDecoration, context)
                    },
                    onDecoration = {
                        vocabDecoration = it
                        saveVocabHighlightPrefs(readerPrefs, vocabMode, it, context)
                    },
                    onAnkiMarks = {
                        vocabAnkiMarks = it
                        saveVocabAnkiMarks(readerPrefs, it, context)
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
                    if (BuildConfig.EREADER_BUILD) ReaderSavedItemsStatus(saved)
                    ReaderTools {
                    ReaderTool(
                        if (fullscreen) "Exit full screen" else "Full screen",
                        if (fullscreen) {
                            "Show top and bottom toolbars"
                        } else {
                            if (BuildConfig.EREADER_BUILD) "Hide toolbars (tap the full-screen button or a status bar to restore)"
                            else "Hide toolbars (tap center or status bar to restore)"
                        },
                        glyph = if (fullscreen) Glyph.ExitFullScreen else Glyph.FullScreen,
                        place = 0,
                    ) {
                        panel = null
                        onFullscreen(!fullscreen)
                    }
                    ReaderTool("Icons & buttons", glyph = Glyph.Help, place = 10) { openGuide("reader") }
                    ReaderTool("Find in book", glyph = Glyph.Find, place = 1) { panel = ReaderPanel.Find }
                    if (onPrepareNextChapter != null && visible.chapter < book.chapters.lastIndex) {
                        ReaderTool("Prepare next chapter", glyph = Glyph.Review, place = 7, short = "Prepare chapter") {
                            panel = null
                            onPrepareNextChapter(visible.chapter + 1)
                        }
                    }
                    if (book.imported != null && onOpenLastingTales != null) {
                        ReaderTool(
                            "LastingTales", lastingTalesSummary ?: "Link book, edit counts, or post progress", place = 9,
                            picture = { LastingTalesIcon(if (BuildConfig.EREADER_BUILD) 26.dp else 21.dp, if (lastingTalesActive) p.mauve else p.accent) },
                        ) {
                            panel = null
                            onOpenLastingTales(visible.chapter)
                        }
                    }
                    if (!BuildConfig.EREADER_BUILD) ReaderSavedItemsStatus(saved)
                    val bookmarks = items.filter { it.passage == null && it.position.chapter in book.chapters.indices }
                    val currentBookmark = when {
                        layout.visualNovel -> {
                            val curSlide = vnSlides.getOrNull(vnSlideIndex)
                            val nextSlide = vnSlides.getOrNull(vnSlideIndex + 1)
                            curSlide?.let { slide ->
                                bookmarks.lastOrNull {
                                    it.position.chapter == visible.chapter &&
                                        it.position.offset >= slide.utf16Start &&
                                        (nextSlide == null || nextSlide.utf16Start <= slide.utf16Start || it.position.offset < nextSlide.utf16Start) &&
                                        (nextSlide == null || nextSlide.utf16Start > slide.utf16Start || it.position.offset == slide.utf16Start)
                                }
                            }
                        }
                        isContinuous -> {
                            val snap = viewportController.currentScrollSnapshot()
                            val visTop = snap?.topOffset ?: liveScroll.topOffset
                            val visBottom = snap?.bottomOffset ?: liveScroll.bottomOffset
                            bookmarks.lastOrNull {
                                it.position.chapter == visible.chapter && if (visBottom > visTop) {
                                    it.position.offset in visTop until visBottom
                                } else {
                                    it.position.offset == visTop
                                }
                            }
                        }
                        else -> hud.page?.let { measured ->
                            bookmarks.lastOrNull {
                                it.position.chapter == visible.chapter && it.position.offset >= measured.start &&
                                    (measured.next == null || it.position.offset < measured.next)
                            }
                        }
                    }
                    if (saved.canEdit && ((layout.visualNovel && isPageReady) || hud.page != null)) {
                        if (currentBookmark != null) {
                            ReaderTool("Manage bookmark", glyph = Glyph.Bookmark, place = 2, filled = true) {
                                activeItemId = currentBookmark.id
                                detailReturn = ReaderPanel.Actions
                                panel = ReaderPanel.SavedItem
                            }
                        } else {
                            ReaderTool("Bookmark this page", glyph = Glyph.Bookmark, place = 2, short = "Bookmark page") {
                                val bookmark = ReaderSavedItem(currentStartOfPage())
                                saved.add(bookmark) { panel = null }
                            }
                        }
                    }
                    bookmarks.lastOrNull()?.let { bookmark ->
                        ReaderTool("Go to bookmark", book.chapters[bookmark.position.chapter].title, glyph = Glyph.Bookmark, place = 3) {
                            openSavedLocation(bookmark)
                        }
                    }
                    ReaderTool("Saved passages and bookmarks", glyph = Glyph.SavedItems, place = 4, short = "Saved passages") { panel = ReaderPanel.SavedItems }
                    // Read aloud works from any page (it moves on to the next text), so it never hides.
                    if (book.imported != null) {
                        if (liveAudioActive) {
                            val statusWord = if (liveAudio.playing) "Playing" else "Paused"
                            val detailText = if (liveAudio.sourceLabel.isNotBlank()) {
                                "${liveAudio.sourceLabel} · $statusWord"
                            } else {
                                statusWord
                            }
                            ReaderTool(
                                "Read aloud controls",
                                detailText,
                                glyph = if (liveAudio.playing) Glyph.Pause else Glyph.Play,
                                place = 5,
                            ) {
                                panel = ReaderPanel.Playback
                            }
                        } else {
                            ReaderTool(
                                "Read aloud",
                                if (preferNativeAudio && selectedVoiceProfile == null) chapterNativeAudioLabel else null,
                                glyph = Glyph.ReadAloud,
                                place = 5,
                            ) {
                                panel = null
                                val startPos = currentStartOfPage()
                                startLiveReadAloud(startPos.chapter, startPos.offset)
                            }
                        }
                    }
                    if (entry.paragraphs.isNotEmpty()) {
                        ReaderTool(
                            if (layout.visualNovel) "Visual Novel options" else "Visual Novel mode",
                            if (layout.visualNovel) "Active" else "Full-screen dialogue cards",
                            glyph = Glyph.VisualNovel,
                            place = 6,
                            short = "Visual Novel",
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
                            ReaderTool("Read aloud", glyph = Glyph.ReadAloud, place = 5) { openMode(ReaderPanel.Playback, visible) }
                            if (!BuildConfig.EREADER_BUILD) {
                                ActionRow("Translate this sentence", glyph = Glyph.Translate) { openMode(ReaderPanel.Translation, visible) }
                            }
                        }
                    }
                    if (BuildConfig.EREADER_BUILD || einkSettings.fullRefreshCadence > 0 || einkSettings.useOnyxEpd ||
                        einkSettings.refreshOnChapter || einkSettings.refreshAfterIllustration
                    ) {
                        ReaderTool(
                            "Full screen refresh",
                            "Clear E-Ink ghosting now",
                            glyph = Glyph.EInkRefresh,
                            place = 12,
                            short = "Clear ghosting",
                        ) {
                            panel = null
                            einkRefresh.triggerFullRefresh(einkSettings, hostView)
                        }
                    }
                    if (onUpdateEInkSettings != null && (BuildConfig.EREADER_BUILD || einkSettings.tapZonesEnabled || einkSettings.fullscreenStatusBar || einkSettings.useOnyxEpd)) {
                        ReaderTool(
                            "E-Ink settings",
                            "Tap & swipe, full-screen bar, refresh, Boox",
                            glyph = Glyph.Settings,
                            place = 11,
                        ) {
                            einkReturn = ReaderPanel.Actions
                            panel = ReaderPanel.EInk
                        }
                    }
                    ReaderTool("Reading session", glyph = Glyph.Session, place = 8) { panel = ReaderPanel.Session }
                    }
                }
                ReaderPanel.Selection -> {
                    SectionHeading("Selected text")
                    Text(selectedText, color = p.muted)
                    ActionRow("Icons & buttons", glyph = Glyph.Help) { openGuide("dictionary") }
                    ActionRow("Look up selection", glyph = Glyph.Dictionary) {
                        lookupPerformance.cancel()
                        val cached = cachedLookup(selectedText)

                        val loc = selectionPosition
                        val end = selectionEnd
                        if (cached != null) {
                            panel = null
                            lookupState.open(selectedText, loc, end, null, cached, null)
                            syncViewportLookupOverlay()
                            ReadAloudEngine.pauseForLookup()
                        } else {
                            lookupState.pendingJob?.cancel()
                            val queryText = selectedText
                            lookupState.pendingJob = lookupScope.launch(Dispatchers.Main.immediate) {
                                val results = lookupWord(queryText)
                                panel = null
                                lookupState.open(queryText, loc, end, null, results, null)
                                syncViewportLookupOverlay()
                                ReadAloudEngine.pauseForLookup()
                            }
                        }
                    }
                    ActionRow("Copy selection", glyph = Glyph.Copy) {
                        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        clipboard?.setPrimaryClip(ClipData.newPlainText("Yedu", selectedText))
                        panel = null
                    }
                    ReaderSavedItemsStatus(saved)
                    selectionPosition?.let { location ->
                        if (selectedItem == null && saved.canEdit) {
                            ActionRow("Save passage", glyph = Glyph.SavePassage) {
                                val item = ReaderSavedItem(location, selectionEnd, selectedText)
                                saved.add(item)
                            }
                        } else if (selectedItem != null) {
                            ActionRow("Passage saved", glyph = Glyph.SavePassage) {
                                activeItemId = selectedItem.id
                                detailReturn = ReaderPanel.Selection
                                panel = ReaderPanel.SavedItem
                            }
                        }
                        if (saved.canEdit) {
                            ActionRow(if (selectedItem?.note.isNullOrBlank()) "Add note" else "Edit note", glyph = Glyph.Notes) {
                                activeItemId = selectedItem?.id
                                noteDraft = selectedItem?.note.orEmpty()
                                editReturn = ReaderPanel.Selection
                                panel = ReaderPanel.Note
                            }
                        }
                        ActionRow("Export quote", glyph = Glyph.Export) {
                            openQuote(selectedText, location, ReaderPanel.Selection)
                        }
                        ActionRow(cardRow, glyph = Glyph.AddCard) { makePassage(selectedText, "", ReaderPanel.Selection, location) }
                        if (entry.paragraphs.isNotEmpty()) {
                            if (book.imported != null) {
                                ActionRow("Read aloud from here", glyph = Glyph.ReadAloud) {
                                    panel = null
                                    startLiveReadAloud(location.chapter, location.offset)
                                }
                            } else {
                                ActionRow("Read aloud from here", glyph = Glyph.ReadAloud) { openMode(ReaderPanel.Playback, location) }
                                if (!BuildConfig.EREADER_BUILD) {
                                    ActionRow("Translate sentence", glyph = Glyph.Translate) { openMode(ReaderPanel.Translation, location) }
                                }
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
                            ActionRow("Open in reader", glyph = Glyph.Reader) { openSavedLocation(item) }
                        }
                        if (saved.canEdit) {
                            ActionRow(if (item.note.isEmpty()) "Add note" else "Edit note", glyph = Glyph.Notes) {
                                noteDraft = item.note
                                editReturn = ReaderPanel.SavedItem
                                panel = ReaderPanel.Note
                            }
                            TextButton(onClick = { panel = ReaderPanel.RemoveSavedItem }) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Symbol(Glyph.Delete, p.red, 17)
                                    Text(if (item.passage == null) "Delete bookmark" else "Delete passage", color = p.red)
                                }
                            }
                        }
                        item.passage?.let { text ->
                            ActionRow("Export quote", glyph = Glyph.Export) {
                                openQuote(text, item.position, ReaderPanel.SavedItem)
                            }
                            ActionRow(cardRow, glyph = Glyph.AddCard) { makePassage(text, item.note, ReaderPanel.SavedItem, item.position) }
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
                    val notedBookmark = activeItem?.takeIf { it.passage == null && it.note.isNotBlank() }
                    SectionHeading(if (activeItem?.passage == null) "Delete bookmark?" else "Delete saved passage?")
                    ReaderSavedItemsStatus(saved)
                    if (notedBookmark != null) {
                        Text(
                            "This bookmark has a private note attached. You can clear only the note, or delete the bookmark and its note.",
                            color = p.muted,
                        )
                        OutlinedButton(
                            enabled = saved.canEdit,
                            onClick = {
                                saved.saveNote(notedBookmark, "") { panel = detailReturn }
                            },
                        ) { Text("Clear note only") }
                    } else if (!activeItem?.note.isNullOrEmpty()) {
                        Text("The attached note will be deleted too.", color = p.muted)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = { panel = ReaderPanel.SavedItem }) { Text("Cancel") }
                        Button(
                            enabled = saved.canEdit && activeItem != null,
                            onClick = {
                                activeItemId?.let { saved.remove(it) { panel = detailReturn } }
                            },
                        ) { Text(if (activeItem?.passage == null) "Delete bookmark" else "Delete passage") }
                    }
                }
                ReaderPanel.Quote -> QuoteExportPanel(
                    quoteText, book, quoteChapter, pagePalette, layout, quoteOptions,
                    { quoteOptions = it; quoteStore.save(it) },
                ) { panel = quoteReturn }
                ReaderPanel.Anki -> AnkiDroidCardSheet(
                    cardContext = AnkiCardContext(
                        word = cardText,
                        language = book.language,
                        bookTitle = book.title,
                        cloze = cardCloze,
                        group = cardGroup,
                        typedReading = cardTypedReading,
                        typedDefinition = cardTypedDef,
                        plainMeaningFallback = cardMeaning,
                        frequencyDictTitles = dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }.map { it.title },
                        bookId = book.id,
                        chapterSpine = cardChapterSpine,
                    ),
                    anki = ankiState,
                    onRefreshAnki = onRefreshAnki,
                    onCheckDuplicate = onCheckAnkiDuplicate,
                    onAddNoteFields = { lang, f, h, ctx, force -> onAddAnkiNoteFields(lang, f, h, ctx, force) },
                    onBack = {
                        if (cardReturn == ReaderPanel.Lookup) {
                            panel = null
                            lookupState.reopen()
                            syncViewportLookupOverlay()
                            ReadAloudEngine.pauseForLookup()
                        } else {
                            panel = cardReturn
                        }
                    },
                )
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
                        chapterLabels = book.chapters.mapIndexed { idx, ch -> idx to ch.title.ifBlank { "Chapter ${idx + 1}" } },
                        canPregenerate = canPregenerateAudio,
                        onPregenerateChapters = onPregenerateChapters,
                        onSleepTimer = ReadAloudEngine::setSleepTimer,
                        onSpeed = { speed ->
                            ReadAloudEngine.setSpeed(speed)
                            onReadAloudSpeed(speed)
                        },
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
                ReaderPanel.Session -> {
                    val bookTotals by produceState(BookReadingTotals(), book.id, hud.readingSeconds, hud.charsRead, listenSeconds, audioChars) {
                        value = loadBookTotals(book.id)
                    }
                    ReaderSessionStats(
                        seconds = hud.readingSeconds,
                        chars = hud.charsRead,
                        pages = hud.pageTurns,
                        chapter = position.chapter,
                        total = book.chapters.size,
                        bookTotals = bookTotals,
                        language = book.language,
                        listenSeconds = listenSeconds,
                        listenChars = listenChars,
                        audioSeconds = audioSeconds,
                        audioChars = audioChars,
                        todaySummary = todaySummary,
                        languageTotals = languageTotals,
                        trackerSettings = trackerSettings,
                        bottomBarSettings = bottomBarSettings,
                        timerPaused = timerPaused,
                        onTogglePause = toggleTracking,
                        onDiscardSession = {
                            val oldId = sessionId
                            currentProgressRef[0] = currentBookProgressFraction()
                            resetSessionForNewSitting(System.currentTimeMillis(), SystemClock.elapsedRealtime())
                            sessionPausedAtMs = 0L
                            onDiscardSession(oldId)
                        },
                        onUpdateTrackerSettings = onUpdateTrackerSettings,
                        onUpdateBottomBarSettings = onUpdateBottomBarSettings,
                    )
                }
            }
        }
        EInkFullRefreshOverlay(einkRefresh.flashNonce)
    }
    }
}

/** Reading tracking start/stop: Pause while tracking, Play while paused. */
@Composable
private fun TrackingToggle(tracking: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    androidx.compose.material3.IconButton(
        onClick,
        modifier = Modifier.semantics {
            contentDescription = if (tracking) "Pause reading tracking" else "Start reading tracking"
        },
    ) {
        Symbol(if (tracking) Glyph.Pause else Glyph.Play, p.text)
    }
}

/**
 * Compact floating tracking toggle shown in fullscreen mode above the reader viewport
 * (no circle backdrop behind the icon, sized to fit cleanly inside the top cutout/margin band).
 */
@Composable
private fun FloatingReaderButton(
    glyph: Glyph,
    description: String,
    height: androidx.compose.ui.unit.Dp,
    onClick: () -> Unit,
) {
    val p = LocalYedu.current
    val interactionSource = remember { MutableInteractionSource() }
    Box(
        modifier = Modifier
            .size(width = 44.dp, height = height)
            .clickable(
                interactionSource = interactionSource,
                indication = if (BuildConfig.EREADER_BUILD) null else ripple(bounded = false, radius = 20.dp),
                role = Role.Button,
                onClick = onClick,
            )
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        Symbol(glyph, p.text, size = 18)
    }
}

/** What stands over the page in full screen because no status bar has it. */
private fun trackingFloats(eink: EInkSettings): Boolean =
    !eink.fullscreenHideTrackingButton && !eink.hasContentOn(StatusBarPosition.Top)

private fun exitFloats(eink: EInkSettings): Boolean = BuildConfig.EREADER_BUILD && eink.fullscreenExitBar == null

private fun floatsInFullscreen(eink: EInkSettings): Boolean = trackingFloats(eink) || exitFloats(eink)

@Composable
private fun OverlayReaderControls(
    shown: Boolean,
    animate: Boolean,
    towardTop: Boolean,
    content: @Composable ColumnScope.() -> Unit,
) {
    // Stable outer Box so the parent Layout always receives 5 children even while Bars unmounts.
    Box(Modifier.fillMaxWidth()) {
        Bars(shown = shown, animate = animate, modifier = Modifier.fillMaxWidth()) {
            val bg = if (BuildConfig.EREADER_BUILD) LocalYedu.current.base else LocalYedu.current.base.copy(alpha = 0.96f)
            val blocker = if (shown) {
                Modifier.pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }
            } else {
                Modifier
            }
            val accessibility = if (!shown) {
                Modifier.clearAndSetSemantics { hideFromAccessibility() }
            } else {
                Modifier
            }
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(bg)
                    .then(blocker)
                    .windowInsetsPadding(readerOverlayBarInsets(top = towardTop))
                    .then(accessibility),
                content = content,
            )
        }
    }
}

/**
 * Precomputed per-paragraph cumulative reading character counts so every page turn computes
 * `chapterCharsReadNow` in O(log P + partial-line) with zero `substring` allocations.
 */
private class ChapterCharPrefixIndex {
    private val entry: ReaderChapter?
    private val language: BookLanguage
    private val pStarts: IntArray
    private val pEnds: IntArray
    private val prefix: IntArray
    private val uncounted: BooleanArray
    val total: Int

    private constructor() {
        entry = null
        language = BookLanguage.Simplified
        pStarts = IntArray(0)
        pEnds = IntArray(0)
        prefix = IntArray(1)
        uncounted = BooleanArray(0)
        total = 0
    }

    constructor(entry: ReaderChapter, language: BookLanguage) {
        this.entry = entry
        this.language = language
        val n = entry.paragraphs.size
        pStarts = IntArray(n)
        pEnds = IntArray(n)
        prefix = IntArray(n + 1)
        uncounted = BooleanArray(n)
        val srcStarts = entry.source?.starts
        val srcStyles = entry.source?.paragraphStyles
        val paraCounts = io.github.caocaochan.hanstat.readerbridge.statsCountCharsBatch(entry.paragraphs, language.dictCode)
        var cursor = 0
        var acc = 0
        for (i in 0 until n) {
            val para = entry.paragraphs[i]
            val s = srcStarts?.getOrNull(i) ?: cursor
            val e = s + para.length
            pStarts[i] = s
            pEnds[i] = e
            val skip = srcStyles?.get(i)?.uncounted == true
            uncounted[i] = skip
            if (!skip) acc += paraCounts.getOrNull(i)?.toInt() ?: 0
            prefix[i + 1] = acc
            cursor = e + 1
        }
        total = acc
    }

    companion object {
        val Empty = ChapterCharPrefixIndex()
    }

    fun countBefore(endOffset: Int): Int {
        if (endOffset <= 0 || pStarts.isEmpty()) return 0
        if (endOffset >= pEnds[pEnds.lastIndex]) return total
        var lo = 0
        var hi = pStarts.size
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (pEnds[mid] <= endOffset) lo = mid + 1 else hi = mid
        }
        var res = prefix[lo]
        if (lo < pStarts.size && !uncounted[lo] && endOffset > pStarts[lo]) {
            val para = entry?.paragraphs?.getOrNull(lo) ?: return res
            val to = (endOffset - pStarts[lo]).coerceIn(0, para.length)
            res += countReadingCharsRange(para, 0, to, language)
        }
        return res
    }
}

private fun countReadingCharsRange(text: String, start: Int, end: Int, language: BookLanguage): Int {
    if (end <= start) return 0
    return countReadingChars(text.substring(start, end), language)
}

internal fun countChapterCharsInRange(
    entry: ReaderChapter,
    startOffset: Int,
    endOffset: Int,
    language: BookLanguage,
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
            if (pEnd > startOffset && entry.source.paragraphStyles[idx]?.uncounted != true) {
                val from = (startOffset - pStart).coerceIn(0, paragraph.length)
                val to = (endOffset - pStart).coerceIn(from, paragraph.length)
                if (to > from) counted += countReadingChars(paragraph.substring(from, to), language)
            }
            idx++
        }
    } else {
        entry.forEachParagraph { _, pStart, paragraph ->
            val pEnd = pStart + paragraph.length
            if (pEnd > startOffset && pStart < endOffset) {
                val from = (startOffset - pStart).coerceIn(0, paragraph.length)
                val to = (endOffset - pStart).coerceIn(from, paragraph.length)
                if (to > from) counted += countReadingChars(paragraph.substring(from, to), language)
            }
        }
    }
    return counted
}

internal fun extractSurroundingCloze(
    chapter: ReaderChapter,
    offset: Int,
    matchLength: Int,
    fallbackWord: String,
    language: BookLanguage = BookLanguage.Simplified,
): AnkiSentenceCloze {
    var result: AnkiSentenceCloze? = null
    chapter.forEachParagraph { _, pStart, paragraph ->
        if (result != null) return@forEachParagraph
        val pEnd = pStart + paragraph.length
        if (offset in pStart..pEnd) {
            val rel = (offset - pStart).coerceIn(0, paragraph.length)
            val own = chapter.source?.originalAt(pStart, paragraph.length, paragraph) ?: paragraph
            result = extractSentenceCloze(own, rel, matchLength, fallbackWord, language)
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
 * What a chapter's last page offers: preparing the next chapter, or marking the book as read.
 *
 * Keep these conditions out of `ReaderScreen`'s layout lambda. It captures over 230 variables, and with them
 * inline R8 9.5.29 loaded `isContinuous` on one branch only, so Android rejected the whole class (VerifyError)
 * in release builds.
 */
@Composable
private fun BoxScope.ReaderChapterEnd(
    hud: ReaderHudState,
    lookupState: ReaderLookupState,
    controller: ReaderViewportController,
    chapter: Int,
    lastChapter: Int,
    ready: Boolean,
    visualNovel: Boolean,
    vnAtEnd: Boolean,
    isContinuous: Boolean,
    endOffer: Boolean?,
    isBookRead: Boolean,
    palette: YeduPalette,
    onPrepareNextChapter: ((Int) -> Unit)?,
    onMarkBookRead: (() -> Unit)?,
    onCloseOffer: () -> Unit,
) {
    if (!ready) return
    val aboveBar = Modifier.align(Alignment.BottomCenter).offset { IntOffset(0, -hud.barOverPage) }
    if (onPrepareNextChapter != null && chapter < lastChapter) {
        PrepareNextChapterPill(
            hud = hud,
            lookupState = lookupState,
            visualNovel = visualNovel,
            vnAtEnd = vnAtEnd,
            isContinuous = isContinuous,
            palette = palette,
            modifier = aboveBar.padding(bottom = 14.dp),
            onClick = { onPrepareNextChapter(chapter + 1) },
        )
    }
    // Visual Novel mode and scrolling have it below the text.
    if (onMarkBookRead != null && chapter == lastChapter && !visualNovel && !isContinuous) {
        EndOfBookOffer(
            hud = hud,
            lookupState = lookupState,
            controller = controller,
            state = endOffer,
            isBookRead = isBookRead,
            palette = palette,
            modifier = aboveBar.padding(horizontal = 14.dp).padding(bottom = 14.dp),
            onMarkBookRead = onMarkBookRead,
            onClose = onCloseOffer,
        )
    }
}

/** Isolated composable so reading `hud.page`, `hud.scrollPercent`, and `lookupState.visible` never recomposes `ReaderScreen`. */
@Composable
private fun PrepareNextChapterPill(
    hud: ReaderHudState,
    lookupState: ReaderLookupState,
    visualNovel: Boolean,
    vnAtEnd: Boolean,
    isContinuous: Boolean,
    palette: YeduPalette,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val atChapterEnd = !lookupState.visible && when {
        visualNovel -> vnAtEnd
        isContinuous -> hud.scrollPercent >= 95
        else -> hud.page != null && hud.page?.next == null
    }
    if (!atChapterEnd) return
    val pillShape = RoundedCornerShape(999.dp)
    Row(
        modifier
            .clip(pillShape)
            .background(if (palette.isEInk) palette.base else palette.surface.copy(alpha = 0.96f))
            .border(1.dp, if (palette.isEInk) palette.text else palette.accent.soft(0.5f), pillShape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Symbol(Glyph.Review, if (palette.isEInk) palette.text else palette.accentText, 16)
        Text(
            "Prepare next chapter",
            style = MaterialTheme.typography.labelLarge,
            color = if (palette.isEInk) palette.text else palette.accentText,
            fontWeight = FontWeight.Medium,
        )
    }
}

/** Offers to mark the book as read on its last page, without hiding text the reader has not seen. */
@Composable
private fun EndOfBookOffer(
    hud: ReaderHudState,
    lookupState: ReaderLookupState,
    controller: ReaderViewportController,
    state: Boolean?,
    isBookRead: Boolean,
    palette: YeduPalette,
    modifier: Modifier = Modifier,
    onMarkBookRead: () -> Unit,
    onClose: () -> Unit,
) {
    val page = hud.page
    if (page == null || page.next != null || lookupState.visible) return
    val needed = with(LocalDensity.current) { 64.dp.toPx() + 48.sp.toPx() }
    val room = remember(page) { controller.roomBelowPage() }
    val hasRoom = room >= needed + hud.barOverPage
    if (state ?: (hasRoom && !isBookRead)) EndOfBookBanner(isBookRead, palette, onMarkBookRead, modifier, onClose)
}

private class GlowBandBuffers {
    var verts = FloatArray(0)
    var colours = IntArray(0)
    var indices = ShortArray(0)
    val hsv = floatArrayOf(0f, 0.85f, 1f)
    val ox = FloatArray(4)
    val oy = FloatArray(4)
    val ix = FloatArray(4)
    val iy = FloatArray(4)
}

private val glowBuffers = ThreadLocal.withInitial { GlowBandBuffers() }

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
    val buf = glowBuffers.get()!!
    val bw = minOf(width, w / 2f, h / 2f)
    buf.ox[0] = 0f; buf.ox[1] = w; buf.ox[2] = w; buf.ox[3] = 0f
    buf.oy[0] = 0f; buf.oy[1] = 0f; buf.oy[2] = h; buf.oy[3] = h
    buf.ix[0] = bw; buf.ix[1] = w - bw; buf.ix[2] = w - bw; buf.ix[3] = bw
    buf.iy[0] = bw; buf.iy[1] = bw; buf.iy[2] = h - bw; buf.iy[3] = h - bw
    val perimeter = 2f * (w + h)
    val hsv = buf.hsv
    fun colour(hue: Float, alpha: Float): Int {
        hsv[0] = ((hue + spin) % 1f + 1f) % 1f * 360f
        return android.graphics.Color.HSVToColor((alpha * 255f).toInt().coerceIn(0, 255), hsv)
    }
    var totalVertPairs = 0
    var totalQuads = 0
    for (side in 0 until 4) {
        val next = (side + 1) and 3
        val len = kotlin.math.hypot(buf.ox[next] - buf.ox[side], buf.oy[next] - buf.oy[side])
        val n = kotlin.math.ceil(len / step).toInt().coerceAtLeast(1)
        totalVertPairs += n + 1
        totalQuads += n
    }
    val vCount = totalVertPairs * 4
    val cCount = totalVertPairs * 2
    val iCount = totalQuads * 6
    if (buf.verts.size < vCount) buf.verts = FloatArray(vCount)
    if (buf.colours.size < cCount) buf.colours = IntArray(cCount)
    if (buf.indices.size < iCount) buf.indices = ShortArray(iCount)
    val verts = buf.verts
    val colours = buf.colours
    val indices = buf.indices
    var vi = 0
    var ci = 0
    var ii = 0
    var along = 0f
    for (side in 0 until 4) {
        val next = (side + 1) and 3
        val ox0 = buf.ox[side]; val oy0 = buf.oy[side]
        val dxO = buf.ox[next] - ox0; val dyO = buf.oy[next] - oy0
        val ix0 = buf.ix[side]; val iy0 = buf.iy[side]
        val dxI = buf.ix[next] - ix0; val dyI = buf.iy[next] - iy0
        val len = kotlin.math.hypot(dxO, dyO)
        val n = kotlin.math.ceil(len / step).toInt().coerceAtLeast(1)
        val invN = 1f / n
        for (k in 0..n) {
            val f = k * invN
            val hue = (along + len * f) / perimeter
            val base = ci
            verts[vi++] = ox0 + dxO * f
            verts[vi++] = oy0 + dyO * f
            colours[ci++] = colour(hue, outer)
            verts[vi++] = ix0 + dxI * f
            verts[vi++] = iy0 + dyI * f
            colours[ci++] = colour(hue, inner)
            if (k > 0) {
                indices[ii++] = (base - 2).toShort()
                indices[ii++] = (base - 1).toShort()
                indices[ii++] = base.toShort()
                indices[ii++] = (base - 1).toShort()
                indices[ii++] = (base + 1).toShort()
                indices[ii++] = base.toShort()
            }
        }
        along += len
    }
    canvas.drawVertices(
        android.graphics.Canvas.VertexMode.TRIANGLES, vi, verts, 0, null, 0, colours, 0, indices, 0, ii, paint,
    )
}

internal fun lookupPlayback(audio: ReadAloudState?, start: () -> Unit): LookupPlayback {
    val index = audio?.sentenceIndex ?: 0
    val count = audio?.totalSentences ?: 0
    return LookupPlayback(
        playing = audio?.playing == true,
        loading = audio?.loading == true,
        error = audio?.error,
        onPlayPause = if (count == 0) start else ReadAloudEngine::togglePlayPause,
        onReplay = if (count > 0) ({ ReadAloudEngine.playFromLookup(index) }) else null,
        onNext = if (index + 1 < count) ({ ReadAloudEngine.playFromLookup(index + 1) }) else null,
    )
}

@Composable
internal fun ReaderLookupOverlay(
    prepared: Boolean,
    state: ReaderLookupState,
    book: LibraryBook,
    isSample: Boolean,
    knownWords: Set<String>,
    hasDictionaries: Boolean,
    vocabVersion: Int,
    wordKnowledgeStatus: (String, BookLanguage) -> WordKnowledgeStatus,
    onSetWordKnown: (String, BookLanguage, Boolean) -> Unit,
    isName: (String, BookLanguage) -> Boolean,
    onToggleName: (String, BookLanguage) -> Unit,
    savedWordsVersion: Int = 0,
    isWordSaved: (String) -> Boolean = { false },
    onWordHistory: ((BookLanguage, String) -> Unit)? = null,
    onToggleSaveWord: ((DictionaryLookupGroup, BookLanguage) -> Unit)? = null,
    wordInfo: (String, BookLanguage) -> String?,
    wordInfoVersion: Int,
    onKnownWord: (PreviewWord, Boolean) -> Unit,
    history: ProgressHistory?,
    historySession: String,
    onLookedUp: (String, BookLanguage) -> Unit,
    cachedLookup: (String) -> List<DictionaryLookupGroup>?,
    lookupWord: suspend (String) -> List<DictionaryLookupGroup>,
    lookupInPopup: (suspend (NestedLookupRequest, BookLanguage) -> PopupLookupResult)? = null,
    explainKoreanGrammar: (suspend (String, String, List<String>) -> io.github.caocaochan.hanstat.readerbridge.KoGrammarExplanation)? = null,
    onSpeakWord: (suspend (String, BookLanguage) -> java.io.File?)? = null,
    onLookupLoaded: () -> Unit = {},
    ankiState: AnkiDroidState,
    onQuickAddAnkiCard: suspend (AnkiCardContext, BookLanguage) -> AnkiAddResult,
    onCheckAnkiDuplicate: suspend (String, BookLanguage) -> Boolean,
    lookupPerformance: ReaderPerformance,
    popupSettings: PopupSettings,
    dictionaries: List<InstalledDictionary>,
    appPalette: YeduPalette,
    currentEntry: () -> ReaderChapter,
    currentChapterIndex: () -> Int,
    playback: LookupPlayback?,
    onOpenTools: ((String, ReaderPosition, Int) -> Unit)?,
    onOpenAnki: (String, String) -> Unit,
    onOpenAnkiGroup: (DictionaryLookupGroup, String, String) -> Unit,
    onDismiss: () -> Unit,
) {
    val visible = state.visible
    if (!visible && !prepared) return
    val selectedText = state.selectedText
    val retained = state.preloadedLookup?.takeIf { it.first == selectedText }?.second
    val syncLookup = if (visible) (retained ?: cachedLookup(selectedText)) else retained
    val groups = if (visible && syncLookup == null) {
        val lookupResults by produceState<List<DictionaryLookupGroup>?>(null, selectedText) {
            val fetched = lookupWord(selectedText)
            state.preloadedLookup = selectedText to fetched
            onLookupLoaded()
            value = fetched
        }
        lookupResults
    } else {
        syncLookup
    }
    // Shown for a second: counted as a lookup of the first headword (desktop `note_dwell`).
    val dwellTerm = groups?.firstOrNull()?.vocabWord?.takeIf { visible && !isSample }
    if (dwellTerm != null) {
        LaunchedEffect(groups, state.selectionPosition, historySession) {
            val started = SystemClock.elapsedRealtime()
            delay(1000)
            onLookedUp(dwellTerm, book.language)
            val occurrence = org.json.JSONObject().put("occurrence", UUID.randomUUID().toString())
            val at = state.selectionPosition
            if (history?.detailed == true && at != null && book.imported != null) {
                val (paragraph, offset) = history.place(currentEntry(), at.offset)
                val primary = groups.firstOrNull()
                val range = matchedLookupUtf16Range(selectedText, primary)
                val matched = if (range != null && range.last + 1 <= selectedText.length) {
                    selectedText.substring(range.first, range.last + 1)
                } else {
                    primary?.term ?: selectedText
                }
                occurrence.put("chapter", at.chapter).put("paragraph", paragraph).put("start", offset)
                    .put("end", offset + matched.toByteArray().size)
            }
            history?.event("lookup", book.language.dictCode, dwellTerm, book.id, historySession, occurrence)
            try {
                kotlinx.coroutines.awaitCancellation()
            } finally {
                val duration = SystemClock.elapsedRealtime() - started
                history?.event("close", book.language.dictCode, dwellTerm, book.id, historySession,
                    org.json.JSONObject(occurrence.toString()).put("duration", duration))
            }
        }
    }
    val freqDictTitles = remember(dictionaries) {
        dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }.map { it.title }
    }
    val selectionPosition = state.selectionPosition
    val tools: (() -> Unit)? = if (onOpenTools == null) null else selectionPosition?.let { location ->
        {
            if (state.highlightRanges.isNotEmpty() && state.selectionEnd > location.offset) {
                onOpenTools(selectedText, location, state.selectionEnd)
            } else {
                val primary = groups?.firstOrNull()
                val range = matchedLookupUtf16Range(selectedText, primary)
                if (range != null && range.last + 1 <= selectedText.length) {
                    val matchedText = selectedText.substring(range.first, range.last + 1)
                    val startLoc = location.copy(offset = location.offset + range.first)
                    onOpenTools(matchedText, startLoc, location.offset + range.last + 1)
                } else {
                    val primaryTerm = primary?.term ?: selectedText
                    val end = if (primary?.term != null) location.offset + primaryTerm.length else state.selectionEnd
                    onOpenTools(primaryTerm, location, end)
                }
            }
        }
    }
    ReaderLookupSheet(
        visible = visible,
        groups = groups,
        selectedText = selectedText,
        language = book.language,
        sample = isSample,
        knownWords = knownWords,
        hasDictionaries = hasDictionaries,
        vocabVersion = vocabVersion,
        knowledgeStatus = wordKnowledgeStatus,
        onMarkKnown = onSetWordKnown,
        isName = isName,
        onToggleName = onToggleName,
        savedWordsVersion = savedWordsVersion,
        isWordSaved = isWordSaved,
        onWordHistory = onWordHistory,
        onToggleSaveWord = onToggleSaveWord,
        wordInfo = wordInfo,
        wordInfoVersion = wordInfoVersion,
        onSampleMarkKnown = onKnownWord,
        onAnki = onOpenAnki,
        onAnkiGroup = onOpenAnkiGroup,
        quickAddAnki = ankiState.resolveCardDestination(book.language)?.profile?.quickAdd == true,
        allowAnkiDuplicates = (ankiState.resolveCardDestination(book.language)?.profile ?: ankiState.config.profile(book.language)).allowDuplicates,
        ankiDuplicateScope = (ankiState.resolveCardDestination(book.language)?.profile ?: ankiState.config.profile(book.language)).duplicateScope,
        onQuickAddAnki = { grp, typedR, typedD, targetLang, preview ->
            val matchLen = state.selectionPosition
                ?.takeIf { targetLang.isLatin && state.highlightRanges.isNotEmpty() && state.selectionEnd > it.offset }
                ?.let { state.selectionEnd - it.offset }
                ?: (grp.matchedLength.takeIf { it > 0 } ?: grp.term.length)
            val entry = currentEntry()
            val cloze = state.selectionPosition?.let { extractSurroundingCloze(entry, it.offset, matchLen, grp.term, targetLang) }
                ?: AnkiSentenceCloze(body = grp.term)
            val ctx = AnkiCardContext(
                word = grp.term,
                language = targetLang,
                bookTitle = book.title,
                cloze = cloze,
                group = grp,
                typedReading = typedR,
                typedDefinition = typedD,
                frequencyDictTitles = freqDictTitles,
                bookId = book.id,
                chapterSpine = currentChapterIndex(),
                offset = state.selectionPosition?.offset,
                preview = preview,
            )
            onQuickAddAnkiCard(ctx, targetLang)
        },
        onQuickAddPlainAnki = { term, targetLang, preview ->
            val entry = currentEntry()
            val cloze = state.selectionPosition?.let { extractSurroundingCloze(entry, it.offset, term.length, term, targetLang) }
                ?: AnkiSentenceCloze(body = term)
            val ctx = AnkiCardContext(
                word = term,
                language = targetLang,
                bookTitle = book.title,
                cloze = cloze,
                frequencyDictTitles = freqDictTitles,
                bookId = book.id,
                chapterSpine = currentChapterIndex(),
                offset = state.selectionPosition?.offset,
                preview = preview,
            )
            onQuickAddAnkiCard(ctx, targetLang)
        },
        checkAnkiDuplicate = onCheckAnkiDuplicate,
        ankiReady = ankiState.takesCards,
        playback = playback,
        onTools = tools,
        performance = lookupPerformance,
        performanceId = state.performanceId.takeIf { visible },
        wordSpan = state.wordSpan,
        wordX = state.wordX,
        popupSettings = popupSettings,
        dictionaries = dictionaries,
        appPalette = appPalette,
        onNestedLookup = lookupInPopup ?: { req, lang ->
            PopupLookupResult(lookupWord(req.displayQuery), lang)
        },
        onExplainKoreanGrammar = explainKoreanGrammar,
        onSpeakWord = onSpeakWord,
        onDismiss = onDismiss,
    )
}

@Composable
private fun ReaderBottomProgressRow(
    hud: ReaderHudState,
    config: ReaderBottomBarConfig,
    onStep: (Boolean) -> Unit,
    onOpenSession: () -> Unit,
    /** Shows a button for it, in the e-reader edition. */
    onHideControls: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val isContinuous = config.isContinuous
    val isVisualNovel = config.isVisualNovel
    val vnSlideIndex = config.vnSlideIndex
    val vnSlideCount = config.vnSlideCount
    val vnEndOffset = config.vnEndOffset
    val chapterIndex = config.chapterIndex
    val chapterCount = config.chapterCount
    val chapterIndicator = config.chapterIndicator
    val charPrefixIndex = config.charPrefixIndex
    val bookTotalChars = config.bookTotalChars
    val effCpm = config.effCpm
    val bottomBarSettings = config.bottomBarSettings
    val trackerSettings = config.trackerSettings
    val timerPaused = config.timerPaused
    val listenSeconds = config.listenSeconds
    val listenChars = config.listenChars
    val audioSeconds = config.audioSeconds
    val audioChars = config.audioChars
    val page = hud.page
    val scrollPercent = hud.scrollPercent
    val charsRead = hud.charsRead
    val readingSeconds = hud.readingSeconds
    val hasPrev = when {
        isVisualNovel -> vnSlideIndex > 0 || chapterIndex > 0
        isContinuous -> scrollPercent > 0 || chapterIndex > 0
        else -> page != null && (page.previous != null || chapterIndex > 0)
    }
    val hasNext = when {
        isVisualNovel -> (vnSlideCount > 0 && vnSlideIndex + 1 < vnSlideCount) || chapterIndex < chapterCount - 1
        isContinuous -> scrollPercent < 100 || chapterIndex < chapterCount - 1
        else -> page != null && (page.next != null || chapterIndex < chapterCount - 1)
    }
    val progress = when {
        isVisualNovel -> (chapterIndex + if (vnSlideCount > 0) (vnSlideIndex + 1f) / vnSlideCount else 0f) / chapterCount.coerceAtLeast(1)
        isContinuous -> (chapterIndex + scrollPercent / 100f) / chapterCount.coerceAtLeast(1)
        else -> (chapterIndex + (page?.let { (it.lastIndex + 1f) / it.count } ?: 0f)) / chapterCount.coerceAtLeast(1)
    }
    val chapterCharsTotal = charPrefixIndex.total
    val chapterCharsReadNow = when {
        isVisualNovel -> charPrefixIndex.countBefore(vnEndOffset)
        isContinuous -> (chapterCharsTotal * scrollPercent) / 100
        else -> page?.let { charPrefixIndex.countBefore(it.next ?: Int.MAX_VALUE) } ?: 0
    }
    val chapterPct = when {
        isVisualNovel -> if (vnSlideCount > 0) (((vnSlideIndex + 1f) / vnSlideCount) * 100f).roundToInt() else 0
        isContinuous -> scrollPercent
        else -> page?.let { (((it.lastIndex + 1f) / it.count.coerceAtLeast(1)) * 100f).roundToInt() } ?: 0
    }
    val bookPct = bookPercent(chapterIndex, chapterPct / 100f, chapterCount)
    val nf = remember { java.text.NumberFormat.getIntegerInstance() }
    val showPausedSessionIcon = bottomBarSettings.sessionTime && timerPaused
    val extraMetrics = buildList {
        if (bottomBarSettings.sessionTime) {
            val t = if (trackerSettings.goalListening) readingSeconds + listenSeconds else readingSeconds
            add(formatReadingDuration(t))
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
        GlyphButton(
            Glyph.Previous,
            when {
                isVisualNovel -> "Previous slide"
                isContinuous -> "Scroll up"
                else -> "Previous page"
            },
            enabled = hasPrev,
        ) { onStep(false) }
        Column(
            Modifier.weight(1f).clickable(onClick = onOpenSession),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(chapterIndicator.orEmpty(), color = p.muted, style = MaterialTheme.typography.bodySmall)
                if (bottomBarSettings.pageNumber) {
                    when {
                        isVisualNovel -> if (vnSlideCount > 0) {
                            Text(
                                "Slide ${vnSlideIndex + 1} of $vnSlideCount",
                                color = p.accentText,
                                style = MaterialTheme.typography.labelSmall,
                            )
                        }
                        isContinuous -> Text(
                            "Scroll · $scrollPercent%",
                            color = p.accentText,
                            style = MaterialTheme.typography.labelSmall,
                        )
                        else -> page?.let {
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
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    if (showPausedSessionIcon) {
                        Symbol(Glyph.Pause, p.muted, 11)
                    }
                    Text(
                        extraMetrics.joinToString(" · "),
                        color = p.muted,
                        style = MaterialTheme.typography.labelSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            ProgressLine(progress, p.accent, Modifier.fillMaxWidth())
        }
        if (onHideControls != null) GlyphButton(Glyph.FullScreen, "Full screen", onClick = onHideControls)
        GlyphButton(
            Glyph.Next,
            when {
                isVisualNovel -> "Next slide"
                isContinuous -> "Scroll down"
                else -> "Next page"
            },
            enabled = hasNext,
        ) { onStep(true) }
    }
}

internal fun hasAnyFullscreenStatusItem(eink: EInkSettings): Boolean =
    eink.hasContentOn(StatusBarPosition.Top) || eink.hasContentOn(StatusBarPosition.Bottom)

internal fun batteryGlyphFor(percent: Int?, charging: Boolean): Glyph = when {
    charging -> Glyph.BatteryCharging
    percent == null -> Glyph.Battery
    percent <= 20 -> Glyph.BatteryLow
    percent < 80 -> Glyph.BatteryHalf
    else -> Glyph.BatteryFull
}

internal data class FullscreenStatusSlots(
    val left: List<FullscreenStatusItem>,
    val center: List<FullscreenStatusItem>,
    val right: List<FullscreenStatusItem>,
) {
    val isEmpty: Boolean get() = left.isEmpty() && center.isEmpty() && right.isEmpty()
}

internal fun formatFullscreenBarSlots(
    eink: EInkSettings,
    bar: StatusBarPosition,
    locationLabel: String?,
    chapterTitle: String,
    chapterTimeLeftSec: Int?,
    chapterPct: Int,
    bookPct: Int,
    bookTimeLeftSec: Int?,
    batteryPercent: Int?,
    batteryCharging: Boolean,
    clockText: String?,
): FullscreenStatusSlots {
    fun buildItem(kind: FullscreenStatusItemKind): FullscreenStatusItem? = when (kind) {
        FullscreenStatusItemKind.Location -> locationLabel?.takeIf { it.isNotBlank() }?.let {
            FullscreenStatusItem(Glyph.TextFile, it)
        }
        FullscreenStatusItemKind.BookPercent -> FullscreenStatusItem(Glyph.Reader, "$bookPct%")
        FullscreenStatusItemKind.ChapterTitle -> chapterTitle.trim().takeIf { it.isNotEmpty() }?.let {
            FullscreenStatusItem(null, it, ellipsize = true)
        }
        FullscreenStatusItemKind.ChapterTimeLeft -> chapterTimeLeftSec?.let {
            FullscreenStatusItem(Glyph.Duration, formatMinutesShort(it))
        }
        FullscreenStatusItemKind.ChapterRemainingPct -> {
            val remPct = (100 - chapterPct).coerceIn(0, 100)
            FullscreenStatusItem(Glyph.Progress, "-$remPct%")
        }
        FullscreenStatusItemKind.BookTimeLeft -> bookTimeLeftSec?.let {
            FullscreenStatusItem(Glyph.BookTime, formatMinutesShort(it))
        }
        FullscreenStatusItemKind.Battery -> batteryPercent?.let {
            FullscreenStatusItem(batteryGlyphFor(it, batteryCharging), "$it%")
        }
        FullscreenStatusItemKind.Clock -> clockText?.takeIf { it.isNotBlank() }?.let {
            FullscreenStatusItem(Glyph.Time, it)
        }
    }

    return FullscreenStatusSlots(
        left = eink.itemsIn(bar, StatusBarAlign.Left).mapNotNull(::buildItem),
        center = eink.itemsIn(bar, StatusBarAlign.Center).mapNotNull(::buildItem),
        right = eink.itemsIn(bar, StatusBarAlign.Right).mapNotNull(::buildItem),
    )
}

private data class FullscreenDeviceStatus(
    val clockText: String?,
    val batteryPercent: Int?,
    val batteryCharging: Boolean,
)

@Composable
private fun rememberFullscreenDeviceStatus(
    needClock: Boolean,
    needBattery: Boolean,
): FullscreenDeviceStatus {
    val context = LocalContext.current
    var clockText by remember(needClock) {
        mutableStateOf(
            if (needClock) DateFormat.getTimeFormat(context).format(java.util.Date()) else null,
        )
    }
    if (needClock) {
        DisposableEffect(context) {
            val fmt = DateFormat.getTimeFormat(context)
            clockText = fmt.format(java.util.Date())
            val receiver = object : BroadcastReceiver() {
                override fun onReceive(ctx: Context?, intent: Intent?) {
                    val next = DateFormat.getTimeFormat(context).format(java.util.Date())
                    if (next != clockText) clockText = next
                }
            }
            val filter = IntentFilter().apply {
                addAction(Intent.ACTION_TIME_TICK)
                addAction(Intent.ACTION_TIME_CHANGED)
                addAction(Intent.ACTION_TIMEZONE_CHANGED)
            }
            ContextCompat.registerReceiver(context, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
            onDispose { quietly { context.unregisterReceiver(receiver) } }
        }
    }

    var batteryPercent by remember(needBattery) { mutableStateOf<Int?>(null) }
    var batteryCharging by remember(needBattery) { mutableStateOf(false) }
    if (needBattery) {
        DisposableEffect(context) {
            fun readBattery(intent: Intent?): Pair<Int, Boolean>? {
                if (intent == null) return null
                val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
                if (level < 0 || scale <= 0) return null
                val pct = ((level * 100f) / scale).roundToInt().coerceIn(0, 100)
                val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
                val charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL
                return pct to charging
            }
            val filter = IntentFilter(Intent.ACTION_BATTERY_CHANGED)
            val receiver = object : BroadcastReceiver() {
                override fun onReceive(ctx: Context?, intent: Intent?) {
                    val next = readBattery(intent) ?: return
                    if (next.first != batteryPercent) batteryPercent = next.first
                    if (next.second != batteryCharging) batteryCharging = next.second
                }
            }
            val sticky = ContextCompat.registerReceiver(context, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
            readBattery(sticky)?.let { (pct, chg) ->
                batteryPercent = pct
                batteryCharging = chg
            }
            onDispose { quietly { context.unregisterReceiver(receiver) } }
        }
    }
    return FullscreenDeviceStatus(clockText, batteryPercent, batteryCharging)
}

@Composable
private fun ReaderFullscreenStatusBar(
    position: StatusBarPosition,
    hud: ReaderHudState,
    config: ReaderBottomBarConfig,
    eink: EInkSettings,
    device: FullscreenDeviceStatus,
    active: Boolean,
    alpha: State<Float>,
    onToggleControls: () -> Unit,
    inlineTracking: Pair<Boolean, () -> Unit>? = null,
) {
    val p = LocalYedu.current
    val page = hud.page
    val scrollPercent = hud.scrollPercent
    val chapterCount = config.chapterCount.coerceAtLeast(1)
    val chapterPct = when {
        config.isVisualNovel -> if (config.vnSlideCount > 0) (((config.vnSlideIndex + 1f) / config.vnSlideCount) * 100f).roundToInt() else 0
        config.isContinuous -> scrollPercent
        else -> page?.let { (((it.lastIndex + 1f) / it.count.coerceAtLeast(1)) * 100f).roundToInt() } ?: 0
    }.coerceIn(0, 100)
    val bookProgress = ((config.chapterIndex + chapterPct / 100f) / chapterCount).coerceIn(0f, 1f)
    val bookPct = bookPercent(config.chapterIndex, chapterPct / 100f, chapterCount)
    val chapterCharsTotal = config.charPrefixIndex.total
    val chapterCharsReadNow = when {
        config.isVisualNovel -> config.charPrefixIndex.countBefore(config.vnEndOffset)
        config.isContinuous -> (chapterCharsTotal * scrollPercent) / 100
        else -> page?.let { config.charPrefixIndex.countBefore(it.next ?: Int.MAX_VALUE) } ?: 0
    }
    val chapterTimeLeftSec = if (chapterCharsTotal > 0 && config.effCpm > 0) {
        (((chapterCharsTotal - chapterCharsReadNow).coerceAtLeast(0).toDouble() / config.effCpm) * 60.0).toInt()
    } else null
    val bookTimeLeftSec = if (config.bookTotalChars > 0 && config.effCpm > 0) {
        val remBookChars = (config.bookTotalChars * (1.0 - bookPct / 100.0)).toInt().coerceAtLeast(0)
        ((remBookChars.toDouble() / config.effCpm) * 60.0).toInt()
    } else null

    val locationLabel = when {
        config.isVisualNovel -> if (config.vnSlideCount > 0) "${config.vnSlideIndex + 1}/${config.vnSlideCount}" else null
        config.isContinuous -> "${config.chapterIndex + 1}/$chapterCount · $scrollPercent%"
        else -> page?.let {
            if (it.firstIndex == it.lastIndex) {
                "${it.firstIndex + 1}/${it.count}"
            } else {
                "${it.firstIndex + 1}–${it.lastIndex + 1}/${it.count}"
            }
        }
    }
    val slots = formatFullscreenBarSlots(
        eink = eink,
        bar = position,
        locationLabel = locationLabel,
        chapterTitle = config.chapterTitle,
        chapterTimeLeftSec = chapterTimeLeftSec,
        chapterPct = chapterPct,
        bookPct = bookPct,
        bookTimeLeftSec = bookTimeLeftSec,
        batteryPercent = device.batteryPercent,
        batteryCharging = device.batteryCharging,
        clockText = device.clockText,
    )
    val showProgress = (position == StatusBarPosition.Top && eink.fullscreenProgressBar == StatusBarProgressPosition.Top) ||
        (position == StatusBarPosition.Bottom && eink.fullscreenProgressBar == StatusBarProgressPosition.Bottom)
    val exitIcon = BuildConfig.EREADER_BUILD && eink.fullscreenExitBar == position
    val hasTextRow = !slots.isEmpty || inlineTracking != null || exitIcon
    val verticalInset = if (position == StatusBarPosition.Top) WindowInsetsSides.Top else WindowInsetsSides.Bottom
    val dividerColor = p.border.soft(0.30f)
    val dividerThickness = if (BuildConfig.EREADER_BUILD) 0.75.dp else 0.5.dp

    val statusSemantics = if (active) {
        Modifier.semantics { contentDescription = "Reading status bar. Tap to show controls." }
    } else {
        Modifier.clearAndSetSemantics { hideFromAccessibility() }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .graphicsLayer { this.alpha = alpha.value }
            .background(p.base)
            .windowInsetsPadding(WindowInsets.displayCutout.only(verticalInset + WindowInsetsSides.Horizontal))
            .clickable(enabled = active, role = Role.Button, onClick = onToggleControls)
            .then(statusSemantics),
    ) {
        if (position == StatusBarPosition.Top && showProgress) {
            Box(Modifier.fillMaxWidth().height(2.dp).background(p.border.tint(0.25f))) {
                Box(Modifier.fillMaxWidth(bookProgress).height(2.dp).background(p.accent))
            }
        }
        if (position == StatusBarPosition.Bottom && hasTextRow) {
            HorizontalDivider(thickness = dividerThickness, color = dividerColor)
        }
        if (hasTextRow) {
            ThreeSlotStatusBarRow(
                left = slots.left,
                center = slots.center,
                right = slots.right,
                modifier = Modifier
                    .heightIn(min = 26.dp)
                    .padding(horizontal = 14.dp, vertical = 4.dp),
                trailing = if (inlineTracking == null && !exitIcon) null else {
                    {
                        // The whole bar leaves full screen; this shows that it does.
                        if (exitIcon) Symbol(Glyph.ExitFullScreen, p.text, size = 15)
                        inlineTracking?.let { (tracking, onClick) -> Box(
                            modifier = Modifier
                                .clickable(enabled = active, role = Role.Button, onClick = onClick)
                                .semantics {
                                    contentDescription = if (tracking) "Pause reading tracking" else "Start reading tracking"
                                }
                                .padding(start = 2.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Symbol(if (tracking) Glyph.Pause else Glyph.Play, p.text, size = 15)
                        } }
                    }
                },
            )
        }
        if (position == StatusBarPosition.Top && hasTextRow) {
            HorizontalDivider(thickness = dividerThickness, color = dividerColor)
        }
        if (position == StatusBarPosition.Bottom && showProgress) {
            Box(Modifier.fillMaxWidth().height(2.dp).background(p.border.tint(0.25f))) {
                Box(Modifier.fillMaxWidth(bookProgress).height(2.dp).background(p.accent))
            }
        }
    }
}
