package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.content.res.Configuration
import android.os.Bundle
import android.view.KeyEvent
import android.view.Window
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import io.github.caocaochan.hanstat.jjwxc.JjwxcButton
import io.github.caocaochan.hanstat.jjwxc.JjwxcFlow
import io.github.caocaochan.hanstat.readerbridge.SourcePosition

internal class MainActivity : ComponentActivity() {
    private val readerKeyInput = ReaderKeyInput()
    private val offlineLibrary by viewModels<OfflineLibraryModel>()

    override fun onStart() {
        super.onStart()
        val night = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        offlineLibrary.lan.onAppForeground(night)
        offlineLibrary.dropbox.onAppForeground(night)
        offlineLibrary.lastingTales.onAppForeground()
    }

    override fun onStop() {
        offlineLibrary.lan.onAppBackground()
        offlineLibrary.dropbox.onAppBackground()
        if (!isChangingConfigurations) AppIcon.applyPending(this)
        super.onStop()
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        intent.data?.let {
            offlineLibrary.dropbox.handleAuthCallback(it)
            offlineLibrary.lastingTales.handleAuthCallback(it)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        CrashLogStore.install(applicationContext)
        intent?.data?.let {
            offlineLibrary.dropbox.handleAuthCallback(it)
            offlineLibrary.lastingTales.handleAuthCallback(it)
        }
        ReaderTypefaces.init(this)
        val activityCallback = window.callback
        // Let reader commands reach both the Compose controls and the focused WebView.
        window.callback = object : Window.Callback by activityCallback {
            override fun dispatchKeyEvent(event: KeyEvent): Boolean =
                readerKeyInput.handle?.invoke(event) == true || activityCallback.dispatchKeyEvent(event)
        }
        enableEdgeToEdge()
        val readerPreferences = getSharedPreferences("reader", MODE_PRIVATE)
        val insets = WindowCompat.getInsetsController(window, window.decorView)
        val noticeSeen = earlyVersionNoticeSeen(readerPreferences)
        setContent {
            var showEarlyNotice by rememberSaveable { mutableStateOf(!noticeSeen) }
            var appearance by rememberSaveable { mutableStateOf(Appearance.System) }
            var uiScale by rememberSaveable {
                mutableFloatStateOf(readerPreferences.getFloat("ui_scale", 1f).coerceIn(0.75f, 1.50f))
            }
            var tapToToggle by remember { mutableStateOf(false) }
            var defaultVertical by remember { mutableStateOf(false) }
            var readingGoal by remember { mutableIntStateOf(25) }
            var showSamples by remember { mutableStateOf(false) }
            var shortcuts by remember { mutableStateOf(DefaultReaderKeymap) }
            LaunchedEffect(offlineLibrary.settingsVersion) {
                val (savedToggle, savedShortcuts, savedAppearance) = withContext(Dispatchers.IO) {
                    val theme = readerPreferences.getString("app_appearance", null)
                    Triple(
                        readerPreferences.getBoolean("tap_to_toggle_controls", false),
                        loadReaderKeymap(readerPreferences),
                        Appearance.entries.firstOrNull { it.name == theme } ?: Appearance.System,
                    )
                }
                tapToToggle = savedToggle
                shortcuts = savedShortcuts
                appearance = savedAppearance
                uiScale = readerPreferences.getFloat("ui_scale", 1f).coerceIn(0.75f, 1.50f)
                defaultVertical = readerPreferences.getBoolean("default_vertical", false)
                readingGoal = readerPreferences.getInt("reading_goal_minutes", 25).coerceIn(0, 600)
                showSamples = readerPreferences.getBoolean("show_sample_books", false)
            }
            YeduTheme(appearance, offlineLibrary.einkSettings, uiScale) {
                val dark = LocalYedu.current.dark
                SideEffect {
                    insets.apply {
                        isAppearanceLightStatusBars = !dark
                        isAppearanceLightNavigationBars = !dark
                    }
                }
                // Shown once on fresh installs and on updates from versions before the notice existed
                // (the key is new). The app and its startup update prompt wait until it is dismissed.
                if (showEarlyNotice) {
                    EarlyVersionScreen(onContinue = {
                        markEarlyVersionNoticeSeen(readerPreferences)
                        showEarlyNotice = false
                    })
                } else YeduApp(
                    library = PreviewLibrary,
                    offlineLibrary = offlineLibrary,
                    appearance = appearance,
                    onAppearance = {
                        appearance = it
                        readerPreferences.edit { putString("app_appearance", it.name) }
                    },
                    uiScale = uiScale,
                    onUiScale = { next ->
                        val clamped = (kotlin.math.round(next * 20f) / 20f).coerceIn(0.75f, 1.50f)
                        uiScale = clamped
                        readerPreferences.edit { putFloat("ui_scale", clamped) }
                    },
                    tapToToggle = tapToToggle,
                    defaultVertical = defaultVertical,
                    onDefaultVertical = {
                        defaultVertical = it
                        readerPreferences.edit { putBoolean("default_vertical", it) }
                    },
                    readingGoal = readingGoal,
                    onReadingGoal = {
                        readingGoal = it
                        readerPreferences.edit { putInt("reading_goal_minutes", it) }
                    },
                    showSampleBooks = showSamples,
                    onShowSampleBooks = {
                        showSamples = it
                        readerPreferences.edit { putBoolean("show_sample_books", it) }
                    },
                    onTapToToggle = {
                        tapToToggle = it
                        readerPreferences.edit { putBoolean("tap_to_toggle_controls", it) }
                    },
                    readerKeyInput = readerKeyInput,
                    shortcuts = shortcuts,
                    onShortcuts = {
                        shortcuts = it
                        saveReaderKeymap(readerPreferences, it)
                    },
                    onFullscreen = { fullscreen ->
                        if (fullscreen) {
                            insets.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                            insets.hide(WindowInsetsCompat.Type.systemBars())
                        } else {
                            insets.show(WindowInsetsCompat.Type.systemBars())
                            insets.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
                        }
                    },
                )
            }
        }
    }
}

private enum class Destination(val title: String, val glyph: Glyph) {
    Home("Home", Glyph.Home), Library("Library", Glyph.Books),
    Vocabulary("Vocabulary", Glyph.Vocabulary), Stats("Stats", Glyph.Stats), Settings("Settings", Glyph.Settings),
}

private enum class DetailScreen(val title: String) {
    Book("Book"), Reader("Reader"), Sync("Sync with desktop"), Dropbox("Sync with Dropbox"),
    LastingTales("LastingTales"),
    Updates("About & updates"), Analysis("Book analysis"), ShelfTools("Library tools"), SettingsDetail("Settings"),
}

private val ReadingPositionsSaver = mapSaver(
    save = { positions: Map<String, ReaderPosition> ->
        positions.mapValues { (_, position) -> intArrayOf(position.chapter, position.offset) }
    },
    restore = { entries ->
        entries.mapValues { (_, value) ->
            val position = value as IntArray
            ReaderPosition(position[0], position[1])
        }
    },
)

private val SampleCardsSaver = listSaver<List<PreviewAnkiCard>, Any>(
    save = { cards -> cards.flatMap { listOf(it.front, it.back, it.deck, it.includeAudio) } },
    restore = { values ->
        values.chunked(4).map { PreviewAnkiCard(it[0] as String, it[1] as String, it[2] as String, it[3] as Boolean) }
    },
)

@Composable
private fun YeduApp(
    library: LibraryReader,
    offlineLibrary: OfflineLibraryModel,
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    uiScale: Float,
    onUiScale: (Float) -> Unit,
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
    defaultVertical: Boolean,
    onDefaultVertical: (Boolean) -> Unit,
    readingGoal: Int,
    onReadingGoal: (Int) -> Unit,
    showSampleBooks: Boolean,
    onShowSampleBooks: (Boolean) -> Unit,
    readerKeyInput: ReaderKeyInput,
    shortcuts: ReaderKeymap,
    onShortcuts: (ReaderKeymap) -> Unit,
    onFullscreen: (Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val backDispatcher = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
    val readerPerformance = remember { ReaderPerformance() }
    var tab by rememberSaveable { mutableStateOf(Destination.Home) }
    var detail by rememberSaveable { mutableStateOf<DetailScreen?>(null) }
    LaunchedEffect(offlineLibrary.dropbox.openScreenTick) {
        if (offlineLibrary.dropbox.openScreenTick > 0) detail = DetailScreen.Dropbox
    }
    LaunchedEffect(offlineLibrary.lastingTales.openSettingsTick) {
        if (offlineLibrary.lastingTales.openSettingsTick > 0) detail = DetailScreen.LastingTales
    }
    var marking by remember { mutableStateOf<List<ImportedBook>>(emptyList()) }
    if (marking.isNotEmpty()) {
        QuickReadDialog(
            title = marking.singleOrNull()?.title ?: "Apply the same dates to ${marking.size} books",
            today = localReadingDayEpoch(offlineLibrary.trackerSettings.dayStartHour),
            loadStart = { marking.singleOrNull()?.let { offlineLibrary.loadBookTotals(it.id).firstDayEpoch } },
            onMark = { start, end ->
                val prefs = offlineLibrary.shelfPrefs
                marking.forEach { offlineLibrary.markBookRead(it, prefs.readPercent, prefs.readMinCount, start, end) }
            },
            dismiss = { marking = emptyList() },
        )
    }
    var lastingTalesModal by remember { mutableStateOf<LastingTalesModalTarget?>(null) }
    // Release builds look for a newer GitHub release once per start and ask.
    val appContext = androidx.compose.ui.platform.LocalContext.current
    var startupUpdate by remember { mutableStateOf<AndroidRelease?>(null) }
    var updateToInstall by remember { mutableStateOf<AndroidRelease?>(null) }
    var whatsNewReleases by remember { mutableStateOf<List<ChangelogRelease>>(emptyList()) }
    LaunchedEffect(Unit) {
        startupUpdate = startupUpdateCheck(appContext)
        whatsNewReleases = withContext(Dispatchers.IO) { checkUpgradeWhatsNew(appContext) }
    }
    if (whatsNewReleases.isNotEmpty() && startupUpdate == null) {
        WhatsNewDialog(
            releases = whatsNewReleases,
            onDismiss = {
                markWhatsNewSeen(appContext)
                whatsNewReleases = emptyList()
            },
        )
    }
    startupUpdate?.let { release ->
        StartupUpdatePrompt(
            release,
            onUpdate = { startupUpdate = null; updateToInstall = release; detail = DetailScreen.Updates },
            onLater = { startupUpdate = null },
        )
    }
    var bookId by rememberSaveable { mutableStateOf(library.continuingBook?.id) }
    val screenState = rememberSaveableStateHolder()
    var positions by rememberSaveable(stateSaver = ReadingPositionsSaver) {
        mutableStateOf(library.continuingBook?.let { mapOf(it.id to ReaderPosition(1.coerceAtMost(it.chapters.lastIndex))) }.orEmpty())
    }
    var recentBooks by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var returnToBook by rememberSaveable { mutableStateOf(false) }
    var bookParent by rememberSaveable { mutableStateOf<DetailScreen?>(null) }
    var fullscreen by rememberSaveable { mutableStateOf(false) }
    var filePickerError by rememberSaveable { mutableStateOf<String?>(null) }
    var editingBook by rememberSaveable { mutableStateOf<String?>(null) }
    var knownWords by rememberSaveable {
        mutableStateOf<List<String>>(ArrayList(PreviewWords.filter { it.initiallyKnown }.map { it.id }))
    }
    var knownNames by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var sampleCards by rememberSaveable(stateSaver = SampleCardsSaver) { mutableStateOf(emptyList<PreviewAnkiCard>()) }
    var ankiAccess by rememberSaveable { mutableStateOf(AnkiPreviewAccess.Disconnected) }
    var shelfTool by rememberSaveable { mutableStateOf(LibraryTool.Tools) }
    val shelfSort = offlineLibrary.shelfPrefs.sort
    val shelfColumns = offlineLibrary.shelfPrefs.columns
    var largeShelf by rememberSaveable { mutableStateOf(false) }
    var series by rememberSaveable { mutableStateOf<Map<String, String>>(hashMapOf()) }
    var statsPage by rememberSaveable { mutableStateOf(StatsPage.Activity) }
    var shelfFromSettings by rememberSaveable { mutableStateOf(false) }
    var settingsGroup by rememberSaveable { mutableStateOf(SettingsGroup.Reader) }
    val extraBooks by produceState(emptyList<LibraryBook>(), largeShelf) {
        value = if (largeShelf) withContext(Dispatchers.Default) { buildLargePreviewShelf() } else emptyList()
    }
    val fixtureBooks = if (largeShelf) extraBooks else emptyList()
    val importedBooks = remember(offlineLibrary.books, offlineLibrary.places, offlineLibrary.shelfSummaries) {
        offlineLibrary.books.map { book ->
            book.libraryEntry(
                progress = offlineLibrary.places[book.id]?.progress ?: 0,
                summary = offlineLibrary.shelfSummaries[book.id],
            )
        }
    }
    val allSeries = remember(series, offlineLibrary.books) {
        buildMap {
            putAll(series)
            offlineLibrary.books.forEach { book ->
                if (book.series.isNotBlank()) put(book.id, book.series) else remove(book.id)
            }
        }
    }
    val fixtureLibrary = remember(library, fixtureBooks) {
        library.books + fixtureBooks
    }
    val includeSamples = BuildConfig.SAMPLE_BOOKS && (showSampleBooks || importedBooks.isEmpty() || largeShelf)
    val visibleLibrary = remember(library, fixtureLibrary, importedBooks, includeSamples, recentBooks, offlineLibrary.places) {
        val allBooks = if (includeSamples) importedBooks + fixtureLibrary else importedBooks
        val byId = allBooks.associateBy { it.id }
        val persistentRecents = offlineLibrary.places.entries.sortedByDescending { it.value.openedAt }.map { it.key }
        val ordered = (recentBooks + persistentRecents).distinct()
        val recent = ordered.mapNotNull(byId::get)
        val recentIds = ordered.toSet()
        object : LibraryReader {
            override val books = recent + allBooks.filterNot { it.id in recentIds }
            override val continuingBook = recent.firstOrNull() ?: allBooks.firstOrNull() ?: library.continuingBook
        }
    }
    val wordIds = remember(knownWords) { knownWords.toSet() }
    val names = remember(knownNames) { knownNames.toSet() }
    val setKnown: (PreviewWord, Boolean) -> Unit = { word, include ->
        val updated = if (include) wordIds + word.id else wordIds - word.id
        knownWords = ArrayList(updated)
    }
    val setNames: (Set<String>) -> Unit = { knownNames = ArrayList(it) }
    val selectedBook = visibleLibrary.books.firstOrNull { it.id == bookId }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        offlineLibrary.importMultiple(uris)
    }
    val dictPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        offlineLibrary.importDictionaries(uris)
    }
    LaunchedEffect(offlineLibrary.addedBook) {
        val added = offlineLibrary.addedBook ?: return@LaunchedEffect
        bookParent = detail
        bookId = added
        detail = DetailScreen.Book
        offlineLibrary.consumeAddedBook()
    }
    val openReader: (LibraryBook) -> Unit = {
        readerPerformance.begin("Yedu.reader.open")
        returnToBook = detail == DetailScreen.Book
        recentBooks = ArrayList((listOf(it.id) + recentBooks.filterNot { id -> id == it.id }).take(24))
        bookId = it.id
        detail = DetailScreen.Reader
    }
    val openBook: (LibraryBook) -> Unit = {
        bookParent = detail
        bookId = it.id
        detail = DetailScreen.Book
    }
    val back: () -> Unit = {
        fullscreen = false
        if (detail == DetailScreen.Sync) offlineLibrary.lan.reset()
        if (detail == DetailScreen.Updates) updateToInstall = null
        detail = when {
            detail == DetailScreen.Analysis -> DetailScreen.Book
            detail == DetailScreen.Reader && returnToBook -> DetailScreen.Book
            detail == DetailScreen.Book -> bookParent
            detail == DetailScreen.ShelfTools && shelfFromSettings -> null
            detail == DetailScreen.ShelfTools && shelfTool != LibraryTool.Tools -> {
                shelfTool = LibraryTool.Tools
                DetailScreen.ShelfTools
            }
            else -> null
        }
    }
    var jjwxcOpen by rememberSaveable { mutableStateOf(false) }
    val pickBook: () -> Unit = {
        if (offlineLibrary.ready && offlineLibrary.working == null) {
            filePickerError = null
            try {
                picker.launch(ImportFormat.entries.map { it.mime }.toTypedArray())
            } catch (_: ActivityNotFoundException) {
                filePickerError = "No Android file picker is available."
            }
        }
    }
    val pickDictionary: () -> Unit = {
        if (offlineLibrary.ready && offlineLibrary.working == null) {
            filePickerError = null
            try {
                dictPicker.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream"))
            } catch (_: ActivityNotFoundException) {
                filePickerError = "No Android file picker is available."
            }
        }
    }

    val immersive = fullscreen && detail == DetailScreen.Reader
    LaunchedEffect(immersive) { onFullscreen(immersive) }
    BackHandler(enabled = detail != null, onBack = back)
    val drawingInsets = if (detail == DetailScreen.Reader && (tapToToggle || fullscreen)) {
        // ReaderScreen applies displayCutout directly to the viewport and control bars so the
        // fullscreen tracking button can sit above the text in the empty top-right cutout band.
        WindowInsets(0, 0, 0, 0)
    } else {
        WindowInsets.safeDrawing
    }
    Column(Modifier.fillMaxSize().background(p.base).windowInsetsPadding(drawingInsets)) {
        if (detail == DetailScreen.Reader && selectedBook != null) {
            val imported = selectedBook.imported
            screenState.SaveableStateProvider("reader/${imported?.positionKey ?: selectedBook.id}") {
                val read: @Composable (
                    NativeBookSession?, ReaderPosition, (ReaderPosition) -> Unit, (SourcePosition, Int, Boolean) -> Unit,
                    ReaderDisplay?, (ReaderDisplay) -> Unit,
                ) -> Unit = { session, position, move, save, display, changeDisplay ->
                    ReaderScreen(
                    book = selectedBook,
                    native = session,
                    position = position,
                    fullscreen = fullscreen,
                    tapToToggle = tapToToggle,
                    defaultVertical = defaultVertical,
                    initialDisplay = display,
                    displayVersion = offlineLibrary.settingsVersion,
                    onDisplay = { next ->
                        changeDisplay(next)
                        if (next.layout.vertical != defaultVertical) onDefaultVertical(next.layout.vertical)
                    },
                    keyInput = readerKeyInput,
                    shortcuts = shortcuts,
                    performance = readerPerformance,
                    knownWords = wordIds,
                    onKnownWord = setKnown,
                    cards = sampleCards,
                    vocabVersion = offlineLibrary.vocabVersion,
                    ankiState = offlineLibrary.anki,
                    onRefreshAnki = offlineLibrary::refreshAnkiConnection,
                    onCheckAnkiDuplicate = { word, lang -> offlineLibrary.hasAnkiDuplicate(word, lang) },
                    onAddAnkiNoteFields = { k, f, h, ctx, lang, force ->
                        offlineLibrary.addAnkiNoteFields(k, f, h, ctx, lang, force)
                    },
                    onQuickAddAnkiCard = offlineLibrary::quickAddAnkiCard,
                    wordKnowledgeStatus = offlineLibrary::wordStatus,
                    onSetWordKnown = offlineLibrary::setWordKnown,
                    isName = offlineLibrary::isName,
                    onToggleName = offlineLibrary::toggleName,
                    todaySeconds = offlineLibrary.todayStats.secondsToday,
                    todaySummary = offlineLibrary.todayStats,
                    trackerSettings = offlineLibrary.trackerSettings,
                    bottomBarSettings = offlineLibrary.bottomBarSettings,
                    bookTotalChars = offlineLibrary.shelfSummaries[selectedBook.id]?.totalCharacters?.toInt() ?: 0,
                    onUpdateTrackerSettings = offlineLibrary::updateTrackerSettings,
                    onUpdateBottomBarSettings = offlineLibrary::updateBottomBarSettings,
                    onDiscardSession = offlineLibrary::discardSession,
                    loadLanguageTotals = offlineLibrary::loadLanguageTotals,
                    wordInfo = { word, korean -> offlineLibrary.wordInfoLine(word, korean, selectedBook.id) },
                    wordInfoVersion = offlineLibrary.lookupsVersion * 31 + offlineLibrary.wordCountsVersion,
                    onLookedUp = { word, korean -> offlineLibrary.recordLookup(word, korean, selectedBook.id) },
                    highlightChapter = { text, korean, mode -> offlineLibrary.highlightChapter(text, korean, mode, selectedBook.id) },
                    bookWordAt = { text, offset -> offlineLibrary.bookWordAt(selectedBook.id, text, offset) },
                    onFullscreen = { fullscreen = it },
                    onTapToToggle = onTapToToggle,
                    onBack = back,
                    onProgress = move,
                    onSourceProgress = save,
                    onRecordSession = { record, sync -> offlineLibrary.recordSession(record, sync) },
                    loadBookTotals = offlineLibrary::loadBookTotals,
                    hasDictionaries = offlineLibrary.dictionaries.isNotEmpty(),
                    popupSettings = offlineLibrary.popupSettings,
                    dictionaries = offlineLibrary.dictionaries,
                    cachedLookup = { offlineLibrary.cachedLookup(it, selectedBook.language) },
                    lookupWord = { offlineLibrary.lookupWord(it, selectedBook.language) },
                    lookupLatinContext = { para, off -> offlineLibrary.lookupLatinContext(para, off, selectedBook.language) },
                    loadChapterSpokenSentences = offlineLibrary::loadChapterSpokenSentences,
                    loadNativeChapterAudio = offlineLibrary::loadNativeChapterAudio,
                    loadBookAudioProfiles = { imp -> offlineLibrary.scanBookAudioSummary(imp)?.profiles.orEmpty() },
                    initialPreferredVoiceProfile = imported?.let { offlineLibrary.preferredBookVoiceProfile(it.id) },
                    onSelectVoiceProfile = { profileId ->
                        imported?.let { offlineLibrary.setBookPreferredVoiceProfile(it.id, profileId) }
                    },
                    preferNativeAudio = offlineLibrary.readAloudConfig.preferNativeAudio,
                    initialReadAloudSpeed = offlineLibrary.readAloudConfig.speedFor(selectedBook.language),
                    onReadAloudSpeed = { speed ->
                        offlineLibrary.updateReadAloudConfig { cfg ->
                            if (selectedBook.language == BookLanguage.Korean) cfg.copy(playbackSpeedKo = speed)
                            else cfg.copy(playbackSpeed = speed)
                        }
                    },
                    isBookRead = imported?.read ?: false,
                    onMarkBookRead = imported?.let { target ->
                        {
                            marking = listOf(target)
                        }
                    },
                    lastingTalesSummary = imported?.let { offlineLibrary.lastingTales.bookSummary(it.id) },
                    lastingTalesActive = imported?.let { offlineLibrary.lastingTales.bookHasActiveJourney(it.id) } ?: false,
                    onOpenLastingTales = imported?.let { target ->
                        { spine ->
                            lastingTalesModal = LastingTalesModalTarget.Book(target, currentSpine = spine)
                        }
                    },
                    onChapterChanged = imported?.let { target ->
                        { spine ->
                            offlineLibrary.lastingTales.onReaderChapterChanged(target.id, spine)
                        }
                    },
                    onWarmLookupContext = {
                        offlineLibrary.warmReaderLookupContext(selectedBook.id)
                    },
                    )
                }
                if (imported == null) {
                    read(null, positions[selectedBook.id] ?: ReaderPosition(0), { positions = positions + (selectedBook.id to it) }, { _, _, _ -> }, null, {})
                } else {
                    val initialPlace = remember(imported.id) { offlineLibrary.currentPlace(imported.id) }
                    var lastReaderSpine by remember(imported.id) {
                        mutableIntStateOf(initialPlace?.position?.spine?.toInt() ?: 0)
                    }
                    DisposableEffect(imported.id) {
                        offlineLibrary.dropbox.setActiveReaderBook(imported.id)
                        onDispose {
                            offlineLibrary.flushLivePlace(imported.id)
                            offlineLibrary.dropbox.setActiveReaderBook(null)
                            offlineLibrary.lastingTales.onReaderClosed(imported.id, lastReaderSpine)
                        }
                    }
                    OfflineReader(imported, initialPlace, defaultVertical, offlineLibrary.settingsVersion, offlineLibrary::cachedSession, offlineLibrary::openSession, back, { position, progress, openedAt, immediate ->
                        lastReaderSpine = position.spine.toInt()
                        offlineLibrary.savePosition(imported, position, progress, openedAt, immediate)
                    }) { session, position, move, save, display, changeDisplay ->
                        lastReaderSpine = position.chapter
                        read(session, position, move, save, display, changeDisplay)
                    }
                }
            }
        } else if (detail == DetailScreen.Reader && !offlineLibrary.ready) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("Loading library…") }
        } else {
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val useRail = maxWidth >= 700.dp
                Row(Modifier.fillMaxSize()) {
                    if (useRail && detail == null) {
                        NavigationRail(Modifier.fillMaxHeight(), containerColor = p.mantle) {
                            Destination.entries.forEach { destination ->
                                NavigationRailItem(
                                    selected = tab == destination,
                                    onClick = { tab = destination },
                                    icon = { Symbol(destination.glyph, if (tab == destination) p.accent else p.muted, filled = tab == destination) },
                                    label = { FitText(destination.title, MaterialTheme.typography.labelMedium, Modifier.padding(horizontal = 2.dp)) },
                                    colors = NavigationRailItemDefaults.colors(indicatorColor = p.accent.copy(alpha = 0.13f)),
                                )
                            }
                        }
                    }
                    Column(Modifier.weight(1f).fillMaxHeight(), horizontalAlignment = Alignment.CenterHorizontally) {
                        val activeDetail = detail
                        Row(
                            Modifier.fillMaxWidth().padding(start = if (activeDetail == null) 21.dp else 3.dp, end = 12.dp, top = 6.dp, bottom = 3.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            if (activeDetail != null) {
                                GlyphButton(Glyph.Back, "Back") {
                                    if (backDispatcher != null) backDispatcher.onBackPressed() else back()
                                }
                            }
                            Box(Modifier.weight(1f)) {
                                if (tab == Destination.Home && activeDetail == null) BrandedTitle()
                                else Text(
                                    when (activeDetail) {
                                        DetailScreen.ShelfTools -> shelfTool.title
                                        DetailScreen.SettingsDetail -> settingsGroup.title
                                        else -> activeDetail?.title ?: tab.title
                                    },
                                    style = MaterialTheme.typography.headlineSmall,
                                    modifier = Modifier.semantics { heading() },
                                )
                            }
                            if (activeDetail == null && (tab == Destination.Library || tab == Destination.Home)) {
                                GlyphButton(Glyph.Sync, "Sync with desktop") { detail = DetailScreen.Sync }
                            }
                            if (activeDetail == null && tab == Destination.Library && offlineLibrary.ready) {
                                JjwxcButton { jjwxcOpen = true }
                            }
                            if (activeDetail == null && tab == Destination.Library) GlyphButton(Glyph.Add, "Add a book", onClick = pickBook)
                            if (activeDetail == null && tab == Destination.Library) {
                                GlyphButton(Glyph.More, "Library tools") {
                                    shelfFromSettings = false
                                    shelfTool = LibraryTool.Tools
                                    detail = DetailScreen.ShelfTools
                                }
                            }
                        }
                        Box(Modifier.weight(1f).widthIn(max = 1060.dp).fillMaxWidth()) {
                            when (activeDetail) {
                                DetailScreen.Book -> if (selectedBook != null) {
                                    val imported = selectedBook.imported
                                    val catalogueSourceBadge = imported?.let { book ->
                                        offlineLibrary.catalogueEditions.entries
                                            .firstOrNull { (_, rec) -> rec.bookId == book.id }
                                            ?.key
                                            ?.let { key ->
                                                when {
                                                    key.startsWith("duchinese:") -> "DuChinese"
                                                    key.startsWith("slow_chinese:") -> "Slow Chinese"
                                                    key.startsWith("duru:") -> "두루책방"
                                                    else -> null
                                                }
                                            }
                                    }
                                    BookScreen(
                                        book = selectedBook,
                                        series = allSeries[selectedBook.id].orEmpty(),
                                        summary = offlineLibrary.shelfSummaries[selectedBook.id],
                                        readSeconds = offlineLibrary.bookSeconds[selectedBook.id] ?: 0,
                                        customColumns = offlineLibrary.customColumns,
                                        defaultReadMinCount = offlineLibrary.shelfPrefs.readMinCount,
                                        defaultReadPercent = offlineLibrary.shelfPrefs.readPercent,
                                        sourceBadge = catalogueSourceBadge,
                                        onSeries = { value, volTenths ->
                                            if (imported != null) {
                                                offlineLibrary.updateSeries(imported, value, volTenths)
                                            } else {
                                                series = HashMap(series).apply {
                                                    if (value.isBlank()) remove(selectedBook.id) else put(selectedBook.id, value)
                                                }
                                            }
                                        },
                                        onAnalysis = { detail = DetailScreen.Analysis },
                                        onRead = { openReader(selectedBook) },
                                        onOptions = { editingBook = selectedBook.id },
                                        dayStartHour = offlineLibrary.trackerSettings.dayStartHour,
                                        existingReadRecord = imported?.let { book ->
                                            offlineLibrary.vocabulary.readBooks.firstOrNull { it.bookId == book.id }
                                        },
                                        loadBookReadingTotals = imported?.let { book ->
                                            { offlineLibrary.loadBookTotals(book.id) }
                                        },
                                        onPreviewMarkRead = imported?.let { book ->
                                            { pct, minCount -> offlineLibrary.previewMarkBookRead(book, pct, minCount) }
                                        },
                                        onPreviewMarkReadFull = imported?.let { book ->
                                            { pct, minCount -> offlineLibrary.previewMarkBookReadFull(book, pct, minCount) }
                                        },
                                        onMarkRead = imported?.let { book ->
                                            { pct, minCount, started, finished, noWords ->
                                                offlineLibrary.markBookRead(book, pct, minCount, started, finished, noWords)
                                            }
                                        },
                                        onUnmarkRead = imported?.let { book ->
                                            { offlineLibrary.unmarkBookRead(book) }
                                        },
                                        onSetCustomValue = { colId, value ->
                                            offlineLibrary.setBookCustomValue(selectedBook.id, colId, value)
                                        },
                                        onResetReadingData = imported?.let { book ->
                                            { offlineLibrary.resetBookReadingData(book) }
                                        },
                                        onDelete = imported?.let { book ->
                                            { deleteAllDevices ->
                                                offlineLibrary.deleteBook(book, deleteAllDevices)
                                                bookId = null
                                                detail = bookParent
                                            }
                                        },
                                        syncActive = offlineLibrary.isSyncActive,
                                        lastingTalesSummary = imported?.let { offlineLibrary.lastingTales.bookSummary(it.id) },
                                        lastingTalesActive = imported?.let { offlineLibrary.lastingTales.bookHasActiveJourney(it.id) } ?: false,
                                        onLastingTales = imported?.let { book ->
                                            {
                                                val spine = offlineLibrary.places[book.id]?.position?.spine?.toInt()
                                                lastingTalesModal = LastingTalesModalTarget.Book(book, currentSpine = spine)
                                            }
                                        },
                                    )
                                }
                                DetailScreen.Analysis -> if (selectedBook != null) {
                                    screenState.SaveableStateProvider("analysis/${selectedBook.id}") {
                                        BookAnalysisScreen(selectedBook, offlineLibrary, wordIds, names, setKnown) { setNames(names + it) }
                                    }
                                }
                                DetailScreen.Sync -> LanSyncScreen(
                                    offlineLibrary.lan, offlineLibrary.books, offlineLibrary.places, fixtureLibrary,
                                )
                                DetailScreen.Dropbox -> screenState.SaveableStateProvider("dropbox") {
                                    DropboxSyncScreen(offlineLibrary.dropbox, offlineLibrary.books)
                                }
                                DetailScreen.LastingTales -> screenState.SaveableStateProvider("lastingtales") {
                                    LastingTalesSettingsScreen(
                                        model = offlineLibrary.lastingTales,
                                        localBooks = offlineLibrary.books,
                                        onManageBook = { book ->
                                            val spine = offlineLibrary.places[book.id]?.position?.spine?.toInt()
                                            lastingTalesModal = LastingTalesModalTarget.Book(book, currentSpine = spine)
                                        },
                                        onFinishJourney = { journey, linked ->
                                            lastingTalesModal = if (linked != null) {
                                                val spine = offlineLibrary.places[linked.id]?.position?.spine?.toInt()
                                                LastingTalesModalTarget.Book(linked, currentSpine = spine, initialTab = LtModalTab.Finish)
                                            } else {
                                                LastingTalesModalTarget.StandaloneJourney(journey)
                                            }
                                        },
                                    )
                                }
                                DetailScreen.ShelfTools -> screenState.SaveableStateProvider("shelf/${shelfTool.name}") {
                                    when (shelfTool) {
                                        LibraryTool.Tools -> ShelfToolsPreview(
                                            sort = shelfSort,
                                            sortAscending = offlineLibrary.shelfPrefs.sortAscending,
                                            columns = shelfColumns,
                                            customColumns = offlineLibrary.customColumns,
                                            onSort = offlineLibrary::updateShelfSort,
                                            onToggleSortDirection = offlineLibrary::toggleShelfSortDirection,
                                            onColumns = offlineLibrary::toggleShelfColumn,
                                            onAddCustomColumn = offlineLibrary::addCustomColumn,
                                            onToggleCustomColumn = offlineLibrary::setCustomColumnVisible,
                                            onRenameCustomColumn = offlineLibrary::renameCustomColumn,
                                            onMoveCustomColumn = offlineLibrary::moveCustomColumn,
                                            onDeleteCustomColumn = offlineLibrary::deleteCustomColumn,
                                            lastDeletedColumnName = offlineLibrary.lastDeletedColumn?.column?.name,
                                            onUndoDeleteCustomColumn = offlineLibrary::undoDeleteCustomColumn,
                                            showSampleBooks = showSampleBooks,
                                            hasImportedBooks = importedBooks.isNotEmpty(),
                                            onShowSampleBooks = onShowSampleBooks,
                                            largeShelf = largeShelf,
                                            loadingSamples = largeShelf && fixtureBooks.isEmpty(),
                                            onLargeShelf = { largeShelf = it },
                                            onAutoDetectSeries = offlineLibrary::autoDetectMissingSeries,
                                            onOpen = { shelfTool = it },
                                        )
                                        LibraryTool.Path -> ReadingPathPreview(
                                            books = visibleLibrary.books,
                                            offlineLibrary = offlineLibrary,
                                            current = visibleLibrary.continuingBook,
                                            known = wordIds,
                                            series = allSeries,
                                            onOpenBook = openBook,
                                        )
                                        LibraryTool.Catalogues -> CataloguesScreen(
                                            offlineLibrary = offlineLibrary,
                                            visibleBooks = visibleLibrary.books,
                                            onOpenBook = openBook,
                                        )
                                        LibraryTool.Audio -> BookAudioScreen(
                                            offlineLibrary = offlineLibrary,
                                            onOpenVoiceSettings = {
                                                settingsGroup = SettingsGroup.Voices
                                                detail = DetailScreen.SettingsDetail
                                            },
                                        )
                                    }
                                }
                                DetailScreen.SettingsDetail -> screenState.SaveableStateProvider("settings/${settingsGroup.name}") {
                                    SettingsDetail(
                                        settingsGroup, tapToToggle, onTapToToggle,
                                        defaultVertical, onDefaultVertical,
                                        readingGoal, onReadingGoal,
                                        trackerSettings = offlineLibrary.trackerSettings,
                                        onUpdateTrackerSettings = offlineLibrary::updateTrackerSettings,
                                        loadLanguageTotals = offlineLibrary::loadLanguageTotals,
                                        onResetAllStats = offlineLibrary::resetAllReadingStats,
                                        syncActive = offlineLibrary.isSyncActive,
                                        shortcuts, onShortcuts,
                                        dictionaries = offlineLibrary.dictionaries,
                                        onImportDictionary = pickDictionary,
                                        onToggleDictionary = offlineLibrary::setDictionaryEnabled,
                                        onMoveDictionary = offlineLibrary::moveDictionary,
                                        onRemoveDictionary = offlineLibrary::removeDictionary,
                                        installingDefaultDictId = offlineLibrary.installingDefaultDictId,
                                        defaultDictProgress = offlineLibrary.defaultDictProgress,
                                        defaultDictError = offlineLibrary.defaultDictError,
                                        onInstallDefaultDictionary = offlineLibrary::installDefaultDictionary,
                                        dictUpdates = offlineLibrary.dictUpdates,
                                        checkingDictUpdates = offlineLibrary.checkingDictUpdates,
                                        dictUpdateStatus = offlineLibrary.dictUpdateStatus,
                                        dictAutoCheckUpdates = offlineLibrary.dictAutoCheckUpdates,
                                        onSetDictAutoCheckUpdates = offlineLibrary::updateDictAutoCheckUpdates,
                                        onCheckDictUpdates = offlineLibrary::checkDictionaryUpdates,
                                        onApplyDictUpdate = offlineLibrary::applyDictionaryUpdate,
                                        popupSettings = offlineLibrary.popupSettings,
                                        onUpdatePopupSettings = offlineLibrary::updatePopupSettings,
                                        readAloudConfig = offlineLibrary.readAloudConfig,
                                        azureVoices = offlineLibrary.azureVoices,
                                        onUpdateReadAloud = offlineLibrary::updateReadAloudConfig,
                                        onFetchAzureVoices = offlineLibrary::refreshAzureVoices,
                                        ltpState = offlineLibrary.ltpState,
                                        ltpSizeBytes = offlineLibrary.ltpStore.sizeBytes,
                                        onDownloadLtp = offlineLibrary::downloadLtpModel,
                                        kiwiState = offlineLibrary.kiwiState,
                                        kiwiSizeBytes = offlineLibrary.kiwiStore.sizeBytes,
                                        kiwiUnpackedBytes = offlineLibrary.kiwiStore.unpackedBytes,
                                        onDownloadKiwi = offlineLibrary::downloadKiwiModel,
                                        onRemoveLtp = offlineLibrary::removeLtpModel,
                                        onRemoveKiwi = offlineLibrary::removeKiwiModel,
                                        sudachiState = offlineLibrary.sudachiState,
                                        sudachiSizeBytes = offlineLibrary.sudachiStore.zipSizeBytes,
                                        sudachiUnpackedBytes = offlineLibrary.sudachiStore.unpackedSizeBytes,
                                        onDownloadSudachi = offlineLibrary::downloadSudachiModel,
                                        onRemoveSudachi = offlineLibrary::removeSudachiModel,
                                        skipHapax = offlineLibrary.skipHapax,
                                        onSkipHapax = offlineLibrary::updateSkipHapax,
                                        preferJieba = offlineLibrary.preferJieba,
                                        onPreferJieba = offlineLibrary::updatePreferJieba,
                                        loadStorageUsage = offlineLibrary::computeStorageUsage,
                                        onClearAnalysisCache = offlineLibrary::clearAnalysisCache,
                                        onClearAudioCache = offlineLibrary::clearAllBookAudio,
                                        einkSettings = offlineLibrary.einkSettings,
                                        onUpdateEInkSettings = offlineLibrary::updateEInkSettings,
                                        onDefaultsChanged = offlineLibrary::notifyReaderDefaultsChanged,
                                    )
                                }
                                DetailScreen.Updates -> UpdatesScreen(updateToInstall)
                                DetailScreen.Reader -> Unit
                                null -> when (tab) {
                                    Destination.Home -> Box(Modifier.fillMaxSize()) {
                                        val context = androidx.compose.ui.platform.LocalContext.current
                                        val showMascot = remember { mascotEnabled(context) }
                                        val currentBook = visibleLibrary.books.firstOrNull { it.id !in offlineLibrary.hiddenRecentIds }
                                            ?: visibleLibrary.continuingBook?.takeIf { it.id !in offlineLibrary.hiddenRecentIds }
                                        val sourcePosition = currentBook?.let { offlineLibrary.places[it.id]?.position }
                                        HomeScreen(
                                            visibleLibrary, currentBook?.let { book ->
                                                if (book.imported == null) positions[book.id]
                                                else sourcePosition?.let { ReaderPosition(it.spine.toInt()) }
                                            },
                                            sourcePosition,
                                            readingGoal, offlineLibrary.todayStats, showMascot, openReader, openBook, { tab = Destination.Library },
                                            { statsPage = StatsPage.Activity; tab = Destination.Stats }, pickBook,
                                            trackerSettings = offlineLibrary.trackerSettings,
                                            allTimeTotals = offlineLibrary.allTimeTotals,
                                            readBooks = offlineLibrary.readBooksWithLengths(),
                                            places = offlineLibrary.places,
                                            hiddenRecentIds = offlineLibrary.hiddenRecentIds,
                                            shelfSummaries = offlineLibrary.shelfSummaries,
                                            measuredCpmZh = offlineLibrary.measuredCpmZh,
                                            measuredCpmKo = offlineLibrary.measuredCpmKo,
                                            statsVersion = offlineLibrary.statsVersion,
                                            loadCombinedDailyTotals = offlineLibrary::loadCombinedDailyTotals,
                                            onToggleRead = { book ->
                                                if (book.read) offlineLibrary.unmarkBookRead(book)
                                                else marking = listOf(book)
                                            },
                                            onHideRecent = offlineLibrary::hideFromRecent,
                                            onResetBookData = offlineLibrary::resetBookReadingData,
                                            onDeleteBook = offlineLibrary::deleteBook,
                                            syncActive = offlineLibrary.isSyncActive,
                                            lastingTalesSummary = offlineLibrary.lastingTales::bookSummary,
                                            onOpenLastingTales = { book ->
                                                val spine = offlineLibrary.places[book.id]?.position?.spine?.toInt()
                                                lastingTalesModal = LastingTalesModalTarget.Book(book, currentSpine = spine)
                                            },
                                        )
                                        if (showMascot) {
                                            MascotOnHome(Modifier.align(Alignment.BottomEnd).padding(end = 12.dp, bottom = 8.dp))
                                        }
                                    }
                                    Destination.Library -> screenState.SaveableStateProvider("library") {
                                        LibraryScreen(
                                            library = visibleLibrary,
                                            sort = shelfSort,
                                            sortAscending = offlineLibrary.shelfPrefs.sortAscending,
                                            columns = shelfColumns,
                                            series = allSeries,
                                            summaries = offlineLibrary.shelfSummaries,
                                            bookSeconds = offlineLibrary.bookSeconds,
                                            customColumns = offlineLibrary.customColumns,
                                            analysisProgress = offlineLibrary.analysisProgress,
                                            onSort = offlineLibrary::updateShelfSort,
                                            onToggleSortDirection = offlineLibrary::toggleShelfSortDirection,
                                            onBook = openBook,
                                            onImport = pickBook,
                                            onBulkMarkRead = { targets, markRead ->
                                                if (markRead) marking = targets
                                                else targets.forEach(offlineLibrary::unmarkBookRead)
                                            },
                                            onBulkResetStats = offlineLibrary::resetBooksReadingData,
                                            onBulkDelete = offlineLibrary::deleteBooksWithUndo,
                                            syncActive = offlineLibrary.isSyncActive,
                                        )
                                    }
                                    Destination.Vocabulary -> screenState.SaveableStateProvider("vocabulary") {
                                        VocabularyScreen(offlineLibrary)
                                    }
                                    Destination.Stats -> screenState.SaveableStateProvider("stats/${statsPage.name}") {
                                        StatsScreen(statsPage, { statsPage = it }, visibleLibrary.books, offlineLibrary, readingGoal, openBook, openReader)
                                    }
                                    Destination.Settings -> SettingsPreview(
                                        appearance = appearance,
                                        onAppearance = onAppearance,
                                        uiScale = uiScale,
                                        onUiScale = onUiScale,
                                        onSync = { detail = DetailScreen.Sync },
                                        onDropbox = { detail = DetailScreen.Dropbox },
                                        onLastingTales = { detail = DetailScreen.LastingTales },
                                        lastingTalesDetail = when {
                                            offlineLibrary.lastingTales.connected -> {
                                                val count = offlineLibrary.lastingTales.journeys.size
                                                if (count > 0) "Connected · $count open journey${if (count == 1) "" else "s"}"
                                                else "Connected · ${offlineLibrary.lastingTales.postMode.label}"
                                            }
                                            offlineLibrary.lastingTales.signingIn -> "Connecting…"
                                            else -> "Track reading progress, journeys & chapter counts"
                                        },
                                        onUpdates = {
                                            updateToInstall = null
                                            detail = DetailScreen.Updates
                                        },
                                        onDetail = { settingsGroup = it; detail = DetailScreen.SettingsDetail },
                                        onCatalogues = {
                                            shelfFromSettings = true
                                            shelfTool = LibraryTool.Catalogues
                                            detail = DetailScreen.ShelfTools
                                        },
                                    )
                                }
                            }
                            offlineLibrary.pendingDeleteUndo?.let { pending ->
                                Row(
                                    Modifier
                                        .align(Alignment.BottomCenter)
                                        .padding(horizontal = 16.dp, vertical = 12.dp)
                                        .fillMaxWidth()
                                        .widthIn(max = 520.dp)
                                        .clip(androidx.compose.foundation.shape.RoundedCornerShape(14.dp))
                                        .background(p.surface)
                                        .padding(horizontal = 14.dp, vertical = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Text(pending.message, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                                    TextButton(onClick = offlineLibrary::undoDeleteBooks) {
                                        Text("Undo", color = p.accentText)
                                    }
                                    GlyphButton(Glyph.Close, "Dismiss") { offlineLibrary.finalizePendingDeleteNow() }
                                }
                            }
                        }
                        if (!useRail && activeDetail == null) {
                            NavigationBar(containerColor = p.mantle, tonalElevation = 0.dp) {
                                Destination.entries.forEach { destination ->
                                    NavigationBarItem(
                                        selected = tab == destination,
                                        onClick = { tab = destination },
                                        icon = { Symbol(destination.glyph, if (tab == destination) p.accent else p.muted, filled = tab == destination) },
                                        label = { FitText(destination.title, MaterialTheme.typography.labelSmall, Modifier.padding(horizontal = 2.dp)) },
                                        colors = NavigationBarItemDefaults.colors(indicatorColor = p.accent.copy(alpha = 0.13f), selectedTextColor = p.text, unselectedTextColor = p.muted),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    (filePickerError ?: offlineLibrary.error)?.let { error ->
        val dismiss = {
            filePickerError = null
            offlineLibrary.dismissError()
        }
        AlertDialog(
            onDismissRequest = dismiss,
            title = { Text("Couldn’t open a file") },
            text = { Text(error) },
            confirmButton = { TextButton(onClick = dismiss) { Text("OK") } },
        )
    }
    if (jjwxcOpen) {
        JjwxcFlow(
            offlineLibrary = offlineLibrary,
            onDismiss = { jjwxcOpen = false },
            onOpenBook = { id ->
                tab = Destination.Library
                bookParent = null
                bookId = id
                detail = DetailScreen.Book
            },
        )
    }
    lastingTalesModal?.let { modalTarget ->
        LastingTalesBookDialog(
            target = modalTarget,
            model = offlineLibrary.lastingTales,
            onDismiss = { lastingTalesModal = null },
            onOpenSettings = {
                lastingTalesModal = null
                fullscreen = false
                detail = DetailScreen.LastingTales
            },
        )
    }
    offlineLibrary.working?.let { working ->
        AlertDialog(
            onDismissRequest = {},
            title = { Text(working) },
            confirmButton = {},
        )
    }
    offlineLibrary.pendingImport?.let { file ->
        BookOptionsDialog(file.filename, file.format, null, offlineLibrary::add, offlineLibrary::cancelImport)
    }
    offlineLibrary.pendingImportConflict?.let { conflict ->
        AlertDialog(
            onDismissRequest = offlineLibrary::resolveImportConflictSkip,
            title = { Text("Book already in library") },
            text = {
                Text(
                    "“${conflict.existingBook.title}” is already on your shelf (${conflict.existingBook.format.name}). Replace it to carry over reading progress, stats, saved passages, read mark, and custom fields, or keep both editions.",
                )
            },
            confirmButton = {
                androidx.compose.material3.Button(onClick = offlineLibrary::resolveImportConflictReplace) {
                    Text("Replace")
                }
            },
            dismissButton = {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton(onClick = offlineLibrary::resolveImportConflictSkip) { Text("Skip") }
                    TextButton(onClick = offlineLibrary::resolveImportConflictKeepBoth) { Text("Keep both") }
                }
            },
        )
    }
    offlineLibrary.books.firstOrNull { it.id == editingBook }?.let { book ->
        BookOptionsDialog(book.filename, book.format, book.options, { options ->
            editingBook = null
            offlineLibrary.update(book, options)
        }, { editingBook = null })
    }
}
