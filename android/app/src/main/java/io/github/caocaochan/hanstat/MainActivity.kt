package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.content.res.Configuration
import android.os.Bundle
import android.view.KeyEvent
import android.view.Window
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.compose.PredictiveBackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.core.content.edit
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import io.github.caocaochan.hanstat.gongzicp.GongzicpFlow
import io.github.caocaochan.hanstat.jjwxc.JjwxcFlow
import io.github.caocaochan.hanstat.myrics.MyricsFlow
import io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter

internal class MainActivity : ComponentActivity() {
    private val readerKeyInput = ReaderKeyInput()
    private val offlineLibrary by viewModels<OfflineLibraryModel>()
    @Volatile
    private var initialPrefsLoaded = false

    override fun onStart() {
        super.onStart()
        val night = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        offlineLibrary.lan.onAppForeground(night)
        offlineLibrary.dropbox.onAppForeground(night)
        offlineLibrary.lastingTales.onAppForeground()
        offlineLibrary.onAppForeground()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        LastBook.save(outState)
    }

    override fun onStop() {
        offlineLibrary.flushAllLivePlaces()
        offlineLibrary.lan.onAppBackground()
        offlineLibrary.dropbox.onAppBackground()
        if (!isChangingConfigurations) {
            offlineLibrary.trimProgressMemory(releaseShelf = true)
            if (BuildConfig.EREADER_BUILD) offlineLibrary.unloadHeavyModels()
            AppIcon.applyPending(this)
        }
        super.onStop()
    }

    @Suppress("DEPRECATION")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) {
            offlineLibrary.trimAllMemory(releaseShelf = true)
        } else if (BuildConfig.EREADER_BUILD && level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE) {
            offlineLibrary.unloadHeavyModels()
        }
    }

    override fun onLowMemory() {
        super.onLowMemory()
        offlineLibrary.trimAllMemory(releaseShelf = true)
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        receiveIntent(intent)
    }

    private fun receiveIntent(intent: android.content.Intent) {
        if (intent.action == ReviewReminder.OPEN) offlineLibrary.review.wanted = true
        else if (intent.action == android.content.Intent.ACTION_SEND && intent.type == "text/plain") {
            val text = intent.getCharSequenceExtra(android.content.Intent.EXTRA_TEXT)?.toString().orEmpty()
            if (text.isNotBlank()) offlineLibrary.incoming = IncomingRead.Text(
                text, intent.getStringExtra(android.content.Intent.EXTRA_SUBJECT),
            )
        } else if (intent.action == android.content.Intent.ACTION_SEND) {
            IntentCompat.getParcelableExtra(intent, android.content.Intent.EXTRA_STREAM, android.net.Uri::class.java)
                ?.takeIf { it.scheme == "content" }
                ?.let { offlineLibrary.incoming = IncomingRead.Document(it) }
        } else if (intent.action == android.content.Intent.ACTION_VIEW && intent.data?.scheme == "content") {
            offlineLibrary.incoming = IncomingRead.Document(requireNotNull(intent.data))
        } else intent.data?.let {
            offlineLibrary.dropbox.handleAuthCallback(it)
            offlineLibrary.lastingTales.handleAuthCallback(it)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        StartSteps.mark("activity")
        LastBook.begin(applicationContext, intent, savedInstanceState)
        val splash = installSplashScreen()
        super.onCreate(savedInstanceState)
        CrashLogStore.install(applicationContext)
        if (savedInstanceState == null && intent.flags and android.content.Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            receiveIntent(intent)
        }
        val activityCallback = window.callback
        // Let reader commands reach both the Compose controls and the focused WebView.
        window.callback = object : Window.Callback by activityCallback {
            override fun dispatchKeyEvent(event: KeyEvent): Boolean =
                offlineLibrary.review.let { it.maker.editor == null && it.bringer.page == null && it.decks.page == null } && readerKeyInput.handle?.invoke(event) == true ||
                    PageKeys.dispatch(null, currentFocus, event) || activityCallback.dispatchKeyEvent(event)
        }
        enableEdgeToEdge()
        val readerPreferences = getSharedPreferences("reader", MODE_PRIVATE)
        val insets = WindowCompat.getInsetsController(window, window.decorView)
        val wizardDone = firstRunWizardCompleted(readerPreferences)
        FirstHome.begin(intent, savedInstanceState, wizardDone)
        if (BuildConfig.EREADER_BUILD) {
            splash.setKeepOnScreenCondition(FirstHome::holds)
            // At once: e-ink shows a fade as a few more redraws.
            splash.setOnExitAnimationListener { it.remove() }
        }
        // Older installs could follow Catppuccin without ever saving a choice.
        // Persist the initial pair before completing setup changes wizardDone.
        if (!readerPreferences.contains("app_appearance")) {
            readerPreferences.edit {
                putString("app_appearance", Appearance.saved(null, existingInstall = wizardDone).name)
            }
        }
        // SharedPreferences XML is already loaded by firstRunWizardCompleted above;
        // read initial UI prefs directly instead of blocking the splash screen for an extra frame.
        val initAppearance = Appearance.saved(readerPreferences.getString("app_appearance", null))
        val initUiScale = readerPreferences.getFloat("ui_scale", 1f).coerceIn(0.75f, 2.00f)
        val initTapToToggle = readerPreferences.getBoolean("tap_to_toggle_controls", false)
        val initDefaultVertical = readerPreferences.getBoolean("default_vertical", false)
        val initReadingGoal = readerPreferences.getInt("reading_goal_minutes", 25).coerceIn(0, 600)
        val initShowSamples = readerPreferences.getBoolean("show_sample_books", false)
        val initShortcuts = loadReaderKeymap(readerPreferences)
        initialPrefsLoaded = true
        StartSteps.mark("content")
        setContent {
            // Home takes long to compose on an e-reader: once, with the books, and not first without them.
            var shelfAwaited by remember { mutableStateOf(!FirstHome.expected) }
            if (!shelfAwaited) {
                LaunchedEffect(Unit) {
                    withTimeoutOrNull(600) { snapshotFlow { offlineLibrary.ready }.first { it } }
                    shelfAwaited = true
                }
                return@setContent
            }
            LaunchedEffect(Unit) {
                withContext(Dispatchers.IO) { ReaderTypefaces.init(applicationContext) }
            }
            var showFirstRunWizard by rememberSaveable { mutableStateOf(!wizardDone) }
            var appearance by rememberSaveable { mutableStateOf(initAppearance) }
            var uiScale by rememberSaveable { mutableFloatStateOf(initUiScale) }
            var tapToToggle by remember { mutableStateOf(initTapToToggle) }
            var defaultVertical by remember { mutableStateOf(initDefaultVertical) }
            var readingGoal by remember { mutableIntStateOf(initReadingGoal) }
            var showSamples by remember { mutableStateOf(initShowSamples) }
            var shortcuts by remember { mutableStateOf(initShortcuts) }
            LaunchedEffect(offlineLibrary.settingsVersion) {
                if (offlineLibrary.settingsVersion == 0) return@LaunchedEffect
                val (savedToggle, savedShortcuts, savedAppearance) = withContext(Dispatchers.IO) {
                    val theme = readerPreferences.getString("app_appearance", null)
                    Triple(
                        readerPreferences.getBoolean("tap_to_toggle_controls", false),
                        loadReaderKeymap(readerPreferences),
                        Appearance.saved(theme),
                    )
                }
                tapToToggle = savedToggle
                shortcuts = savedShortcuts
                appearance = savedAppearance
                uiScale = readerPreferences.getFloat("ui_scale", 1f).coerceIn(0.75f, 2.00f)
                defaultVertical = readerPreferences.getBoolean("default_vertical", false)
                readingGoal = readerPreferences.getInt("reading_goal_minutes", 25).coerceIn(0, 600)
                showSamples = readerPreferences.getBoolean("show_sample_books", false)
            }
            LaunchedEffect(Unit) { holdFocus(window) }
            YeduTheme(appearance, offlineLibrary.einkSettings, uiScale) {
                val dark = LocalYedu.current.dark
                SideEffect {
                    PageKeys.settings = offlineLibrary.einkSettings
                    insets.apply {
                        isAppearanceLightStatusBars = !dark
                        isAppearanceLightNavigationBars = !dark
                    }
                }
                val rootVisibleLangCodes = remember(offlineLibrary.books, offlineLibrary.studiedLanguages) {
                    visibleLanguageCodes(
                        studiedLanguages = offlineLibrary.studiedLanguages,
                        extraExistingCodes = offlineLibrary.books.map { it.language.dictCode },
                    )
                }
                CompositionLocalProvider(LocalVisibleLangCodes provides rootVisibleLangCodes) {
                YeduApp(
                    library = PreviewLibrary,
                    offlineLibrary = offlineLibrary,
                    showFirstRunWizard = showFirstRunWizard,
                    onFirstRunWizardFinished = {
                        markFirstRunWizardCompleted(readerPreferences)
                        showFirstRunWizard = false
                    },
                    appearance = appearance,
                    onAppearance = {
                        appearance = it
                        readerPreferences.edit { putString("app_appearance", it.name) }
                        offlineLibrary.touchSyncSettingTs("app_appearance")
                    },
                    uiScale = uiScale,
                    onUiScale = { next ->
                        val clamped = (kotlin.math.round(next * 20f) / 20f).coerceIn(0.75f, 2.00f)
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
                        offlineLibrary.touchSyncSettingTs("shortcuts")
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
}

private enum class Destination(val title: String, val glyph: Glyph) {
    Home("Home", Glyph.Home), Library("Library", Glyph.Library), Comics("Comics", Glyph.Comics),
    Review("Review", Glyph.Review),
    Vocabulary("Vocabulary", Glyph.Vocabulary), Stats("Progress", Glyph.Progress), Settings("Settings", Glyph.Settings),
}

@Composable
private fun DestinationIcon(destination: Destination, on: Boolean, waiting: Int) {
    val p = LocalYedu.current
    val icon = @Composable { Symbol(destination.glyph, if (on && p.isEInk) p.base else if (on) p.accentText else p.muted, filled = on) }
    if (destination != Destination.Review || waiting == 0) return icon()
    BadgedBox({
        // Beside the icon rather than over it.
        Badge(Modifier.offset(x = 5.dp, y = (-2).dp).inkEdge(CircleShape), containerColor = if (BuildConfig.EREADER_BUILD) p.base else p.accent, contentColor = if (BuildConfig.EREADER_BUILD) p.text else p.onAccent) {
            Text(if (waiting > 999) "999+" else "$waiting")
        }
    }) { icon() }
}

private enum class DetailScreen(val title: String) {
    Book("Book"), Reader("Reader"), Sync("Sync with a computer"), Dropbox("Sync with Dropbox"),
    LastingTales("LastingTales"), Comic("Comic"), ComicWeb("Website"), Bilibili("Bilibili"), ComicSeries("Volumes"), ComicDetails("Comic details"),
    Updates("About & updates"), Analysis("Book analysis"), ShelfTools("Library tools"), SettingsDetail("Settings"),
}

private sealed interface YeduScreenKey {
    data object Loading : YeduScreenKey
    data object AutoOpen : YeduScreenKey
    data class Wizard(val mode: SetupWizardMode) : YeduScreenKey
    data class Tab(val tab: Destination, val statsPage: StatsPage = StatsPage.Overview) : YeduScreenKey
    data class Detail(
        val detail: DetailScreen,
        val bookId: String? = null,
        val shelfTool: LibraryTool = LibraryTool.Tools,
        val settingsGroup: SettingsGroup? = null,
        val comicId: String? = null,
        val comicSeries: String? = null,
    ) : YeduScreenKey
    data class Reader(val bookId: String, val visitNonce: Int) : YeduScreenKey
    data class Comic(val comicId: String) : YeduScreenKey
    data class ComicWeb(val website: String) : YeduScreenKey
    data object Bilibili : YeduScreenKey
    data object ReviewStudy : YeduScreenKey
}

private fun screenDepth(key: YeduScreenKey, settingsAbove: Boolean): Int = when (key) {
    YeduScreenKey.Loading, YeduScreenKey.AutoOpen -> -1
    is YeduScreenKey.Tab -> when {
        key.tab == Destination.Stats && key.statsPage != StatsPage.Overview -> 1
        settingsAbove && key.tab == Destination.Settings -> 1
        else -> 0
    }
    is YeduScreenKey.Wizard -> 1
    is YeduScreenKey.Detail -> when (key.detail) {
        DetailScreen.Analysis, DetailScreen.ComicDetails -> 2
        DetailScreen.ShelfTools -> if (key.shelfTool == LibraryTool.Tools) 1 else 2
        else -> 1
    }
    is YeduScreenKey.Reader,
    is YeduScreenKey.Comic,
    is YeduScreenKey.ComicWeb,
    YeduScreenKey.Bilibili,
    YeduScreenKey.ReviewStudy,
    -> 3
}

private fun classifyScreenTransition(
    from: YeduScreenKey,
    to: YeduScreenKey,
    settingsAbove: Boolean,
): ScreenTransitionKind {
    if (from is YeduScreenKey.Loading || from is YeduScreenKey.AutoOpen ||
        to is YeduScreenKey.Loading || to is YeduScreenKey.AutoOpen
    ) {
        return ScreenTransitionKind.Instant
    }
    val fromDepth = screenDepth(from, settingsAbove)
    val toDepth = screenDepth(to, settingsAbove)
    return when {
        toDepth > fromDepth -> ScreenTransitionKind.Push
        toDepth < fromDepth -> ScreenTransitionKind.Pop
        else -> ScreenTransitionKind.TabSwitch
    }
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun YeduApp(
    library: LibraryReader,
    offlineLibrary: OfflineLibraryModel,
    showFirstRunWizard: Boolean,
    onFirstRunWizardFinished: () -> Unit,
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
    var activeWizardMode by remember {
        mutableStateOf<SetupWizardMode?>(if (showFirstRunWizard) SetupWizardMode.FirstRun else null)
    }
    var returnToWizard by remember { mutableStateOf<SetupWizardMode?>(null) }
    LaunchedEffect(showFirstRunWizard) {
        if (!showFirstRunWizard && activeWizardMode == SetupWizardMode.FirstRun) {
            activeWizardMode = null
        }
    }
    val pendingNewLangs = offlineLibrary.pendingNewLanguageSetup
    LaunchedEffect(pendingNewLangs, activeWizardMode) {
        if (pendingNewLangs.isNotEmpty() && activeWizardMode == null && returnToWizard == null) {
            activeWizardMode = SetupWizardMode.AddLanguages(pendingNewLangs)
        }
    }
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
            loadStart = {
                marking.singleOrNull()?.let {
                    offlineLibrary.bookStarts.days[it.id] ?: offlineLibrary.loadBookTotals(it.id).firstDayEpoch
                }
            },
            hadStart = marking.any { it.id in offlineLibrary.bookStarts.days },
            onStartOnly = { offlineLibrary.setBooksStarted(marking, it) },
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
    LaunchedEffect(showFirstRunWizard) {
        if (!showFirstRunWizard) {
            FirstScreen.await()
            val newer = startupUpdateCheck(appContext)
            // A small update is offered when it is ready to install, a large one before it is downloaded.
            val prepare = newer != null && AppUpdate.mayPrepare(appContext, newer)
            if (!prepare) startupUpdate = newer
            whatsNewReleases = withContext(Dispatchers.IO) { checkUpgradeWhatsNew(appContext) }
            if (prepare) {
                startupUpdate = AppUpdate.prepare(appContext, newer)
            }
        }
    }
    // Not over an update that was just started either: the next version tells it all.
    if (!showFirstRunWizard && whatsNewReleases.isNotEmpty() && startupUpdate == null && updateToInstall == null) {
        WhatsNewDialog(
            releases = whatsNewReleases,
            onDismiss = {
                markWhatsNewSeen(appContext)
                whatsNewReleases = emptyList()
            },
        )
    }
    // An update that was prepared meanwhile doesn't put its question over a book.
    val overBook = detail == DetailScreen.Reader && startupUpdate?.hasPatch == true
    if (!showFirstRunWizard && !overBook) startupUpdate?.let { release ->
        StartupUpdatePrompt(
            release,
            onUpdate = { startupUpdate = null; updateToInstall = release; detail = DetailScreen.Updates },
            onLater = { startupUpdate = null },
        )
    }
    // Whoever used 夜读 before it had flashcards is asked once: after what is new, and not over a book.
    var autoOpenChecked by rememberSaveable { mutableStateOf(false) }
    val canAutoOpenLastBook = BuildConfig.EREADER_BUILD &&
        offlineLibrary.einkSettings.openLastBookOnStart &&
        !autoOpenChecked &&
        !showFirstRunWizard &&
        activeWizardMode == null &&
        detail == null &&
        offlineLibrary.incoming == null &&
        !offlineLibrary.review.wanted &&
        offlineLibrary.dropbox.openScreenTick == 0 &&
        offlineLibrary.lastingTales.openSettingsTick == 0
    var bookId by rememberSaveable { mutableStateOf(library.continuingBook?.id) }
    val screenState = rememberSaveableStateHolder()
    var positions by rememberSaveable(stateSaver = ReadingPositionsSaver) {
        mutableStateOf(library.continuingBook?.let { mapOf(it.id to ReaderPosition(1.coerceAtMost(it.chapters.lastIndex))) }.orEmpty())
    }
    var recentBooks by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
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
    var librarySubTab by rememberSaveable { mutableStateOf(LibrarySubTab.Books) }
    val shelfSort = offlineLibrary.shelfPrefs.sort
    val shelfColumns = offlineLibrary.shelfPrefs.columns
    var largeShelf by rememberSaveable { mutableStateOf(false) }
    val progressPrefs = androidx.compose.ui.platform.LocalContext.current.getSharedPreferences("progress", 0)
    var statsPage by rememberSaveable { mutableStateOf(StatsPage.Overview) }
    val visibleLangCodes = remember(offlineLibrary.books, offlineLibrary.studiedLanguages) {
        visibleLanguageCodes(
            studiedLanguages = offlineLibrary.studiedLanguages,
            extraExistingCodes = offlineLibrary.books.map { it.language.dictCode },
        )
    }
    val activeLangCodes = remember(visibleLangCodes) { linkedSetOf<String>().apply { addAll(visibleLangCodes) } }
    val visibleLangFlags = remember(visibleLangCodes) { visibleLanguageFlags(visibleLangCodes) }
    val defaultActiveLang = remember(visibleLangCodes) {
        visibleLangCodes.firstOrNull()?.let { BookLanguage.fromTag(it) } ?: BookLanguage.Simplified
    }
    var vocabLangName by rememberSaveable { mutableStateOf<String?>(null) }
    var statsLangName by rememberSaveable { mutableStateOf(progressPrefs.getString("language", null)) }
    LaunchedEffect(statsLangName) { progressPrefs.edit().putString("language", statsLangName).apply() }
    val vocabLang = BookLanguage.languageGroups.firstOrNull { it.name == vocabLangName && it.dictCode in activeLangCodes } ?: defaultActiveLang
    val statsLang = BookLanguage.languageGroups.firstOrNull { it.name == statsLangName && it.dictCode in activeLangCodes } ?: defaultActiveLang
    var shelfFromSettings by rememberSaveable { mutableStateOf(false) }
    var settingsGroup by rememberSaveable { mutableStateOf(SettingsGroup.Reader) }
    /** Opens a settings page from elsewhere: at its beginning, not where it was left. */
    val openSettingsPage: (SettingsGroup) -> Unit = {
        screenState.removeState("settings/${it.name}")
        settingsGroup = it
        detail = DetailScreen.SettingsDetail
    }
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
    val allSeries = remember(offlineLibrary.books) {
        offlineLibrary.books.filter { it.series.isNotBlank() }.associate { it.id to it.series }
    }
    val fixtureLibrary = remember(library, fixtureBooks, activeLangCodes) {
        (library.books + fixtureBooks).filter { it.language.dictCode in activeLangCodes }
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
    LaunchedEffect(visibleLangFlags.hasCatalogues) {
        if (!visibleLangFlags.hasCatalogues && librarySubTab == LibrarySubTab.Catalogues) {
            librarySubTab = LibrarySubTab.Books
        }
    }
    LaunchedEffect(visibleLangFlags.hasZh) {
        if (!visibleLangFlags.hasZh && offlineLibrary.comics.web.section == ComicSection.Bilibili) {
            offlineLibrary.comics.web.choose(ComicSection.Mine)
        }
    }
    val wordIds = remember(knownWords) { knownWords.toSet() }
    val names = remember(knownNames) { knownNames.toSet() }
    val setKnown: (PreviewWord, Boolean) -> Unit = { word, include ->
        val updated = if (include) wordIds + word.id else wordIds - word.id
        knownWords = ArrayList(updated)
    }
    val setNames: (Set<String>) -> Unit = { knownNames = ArrayList(it) }
    val scratch = offlineLibrary.scratch?.takeIf { it.id == bookId && detail == DetailScreen.Reader }
    val selectedBook = scratch?.libraryEntry(0) ?: visibleLibrary.books.firstOrNull { it.id == bookId }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        offlineLibrary.importMultiple(uris)
    }
    var replacing by rememberSaveable { mutableStateOf<String?>(null) }
    val replacePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val book = offlineLibrary.books.firstOrNull { it.id == replacing }
        if (uri != null && book != null) offlineLibrary.replaceFile(book, uri)
    }
    LaunchedEffect(offlineLibrary.movedBooks) { offlineLibrary.movedBooks[bookId]?.let { bookId = it } }
    val dictPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        offlineLibrary.importDictionaries(uris)
    }
    val summaryScope = rememberCoroutineScope()
    var readerVisitNonce by rememberSaveable { mutableIntStateOf(0) }
    var activeSessionSummary by remember { mutableStateOf<SessionSummaryUiModel?>(null) }
    var pendingRemoveSession by remember { mutableStateOf<RemoveSessionConfirmModel?>(null) }
    var resumeTrackingNonce by remember { mutableIntStateOf(0) }
    val readerExitHook = remember { arrayOf<(() -> Unit)?>(null) }
    val openPastSessionSummary: (LibraryBook, MergedBookSessionRecord) -> Unit = { targetBook, merged ->
        summaryScope.launch {
            val ts = offlineLibrary.trackerSettings
            val refSecs = maxOf(merged.endSecs.toLong(), merged.startSecs.toLong())
            val dayEpoch = if (refSecs > 0L) {
                localReadingDayEpoch(ts.dayStartHour, refSecs * 1000L)
            } else {
                localReadingDayEpoch(ts.dayStartHour)
            }
            val (daySecs, dayChars) = offlineLibrary.loadDayEffectiveTotals(dayEpoch, targetBook.language)
            val (goalMins, goalChars) = ts.goalForDay(dayEpoch)
            val totalChars = offlineLibrary.shelfSummaries[targetBook.id]?.totalCharacters?.toInt() ?: 0
            val curProg = if (targetBook.imported?.read == true) 1f else (targetBook.progress / 100f).coerceIn(0f, 1f)
            activeSessionSummary = SessionSummaryUiModel(
                sessionIds = merged.sessionIds,
                bookId = targetBook.id,
                bookTitle = targetBook.title,
                language = targetBook.language,
                isPastSession = true,
                canResumeReader = false,
                startSecs = merged.startSecs.toLong(),
                endSecs = merged.endSecs.toLong(),
                segmentCount = merged.segmentCount.toInt().coerceAtLeast(1),
                readSeconds = merged.readSecs.toInt().coerceAtLeast(0),
                readChars = merged.readChars.toInt().coerceAtLeast(0),
                listenSeconds = merged.listenSecs.toInt().coerceAtLeast(0),
                listenChars = merged.listenChars.toInt().coerceAtLeast(0),
                audioSeconds = merged.audioSecs.coerceAtLeast(0.0),
                audioChars = merged.audioChars.toInt().coerceAtLeast(0),
                goalListening = ts.goalListening,
                speedAudio = ts.speedAudio,
                avgSpeedCpm = offlineLibrary.measuredCpm(targetBook.language),
                fallbackSpeedCpm = ts.fallbackSpeed(targetBook.language),
                bookTotalChars = totalChars,
                bookProgressStart = merged.startProgress,
                bookProgressEnd = merged.endProgress ?: curProg,
                dayTotalSeconds = daySecs,
                dayTotalChars = dayChars,
                dayGoalMinutes = goalMins,
                dayGoalChars = goalChars,
                streakCurrent = 0,
                streakLongest = 0,
                sessionMergeGapMinutes = ts.sessionMergeGapMinutes,
            )
        }
    }
    val openReader: (LibraryBook) -> Unit = {
        StartSteps.mark("open-reader")
        readerPerformance.begin("Yedu.reader.open")
        offlineLibrary.readerThen = null
        returnToBook = detail == DetailScreen.Book
        recentBooks = ArrayList((listOf(it.id) + recentBooks.filterNot { id -> id == it.id }).take(24))
        bookId = it.id
        readerVisitNonce++
        fullscreen = offlineLibrary.einkSettings.openReaderFullscreen
        detail = DetailScreen.Reader
    }
    val openLast by rememberUpdatedState(canAutoOpenLastBook)
    // As it was composed: the shelf can be ready before this runs, with the books of this composition still empty.
    val shelfReady = offlineLibrary.ready
    LaunchedEffect(shelfReady) {
        if (!shelfReady || autoOpenChecked) return@LaunchedEffect
        if (canAutoOpenLastBook) LastBook.awaitChapter()
        val last = if (openLast) {
            lastReadBookToResume(
                books = importedBooks,
                places = offlineLibrary.places,
                hiddenRecentIds = offlineLibrary.hiddenRecentIds,
            )
        } else null
        autoOpenChecked = true
        // The first page then tells it itself.
        if (last != null) return@LaunchedEffect openReader(last)
        FirstHome.await()
        repeat(2) { withFrameNanos { } }
        FirstScreen.shown()
    }
    // A start that brings back a tab. As it was composed first: the effect above may have run by now.
    val tabRestored = autoOpenChecked && detail != DetailScreen.Reader
    LaunchedEffect(Unit) { if (tabRestored) FirstScreen.shown() }
    var passagePlace by remember { mutableStateOf<Pair<String, ImportedPlace>?>(null) }
    var savedToShow by remember { mutableStateOf<Pair<String, ReaderSavedItem>?>(null) }
    /** Shows a saved passage in its book; the reading place stays where it was. */
    val openSaved: (ImportedBook, ReaderSavedItem) -> Unit = { imp, item ->
        visibleLibrary.books.firstOrNull { it.id == imp.id }?.let { book ->
            savedToShow = book.id to item
            openReader(book)
        }
    }
    /** Opens a book where a page of Progress found a word. */
    val openPassage: suspend (org.json.JSONObject) -> Unit = { item ->
        val book = visibleLibrary.books.firstOrNull { it.id == item.getString("book") } ?: error("Book unavailable")
        val imp = book.imported ?: error("Passage unavailable")
        val spine = item.getInt("chapter")
        val offset = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
            Passages().use { it.at(imp, item).offset }
        }
        val position = io.github.caocaochan.hanstat.readerbridge.SourcePosition(spine.toUInt(), offset.toUInt())
        val place = offlineLibrary.currentPlace(imp.id)?.copy(position = position)
            ?: ImportedPlace(position, book.progress, System.currentTimeMillis(), "", null)
        passagePlace = book.id to place
        offlineLibrary.vocabularyHistory = null
        openReader(book)
    }
    val reviewWays = ReviewWays(
        visibleLibrary.continuingBook?.takeIf { it.id !in offlineLibrary.hiddenRecentIds && it.imported != null }, openReader,
    ) { at, word ->
        val book = visibleLibrary.books.firstOrNull { it.imported?.id == at.book || it.id == at.book }
        val imp = book?.imported
        if (book != null && imp != null) {
            val position = io.github.caocaochan.hanstat.readerbridge.SourcePosition(at.chapter.toUInt(), at.offset.toUInt())
            passagePlace = book.id to (offlineLibrary.currentPlace(imp.id)?.copy(position = position)
                ?: ImportedPlace(position, book.progress, System.currentTimeMillis(), "", null))
            offlineLibrary.review.sentenceReturn = ReviewSentenceReturn(imp.id, word, at.sentence, at.chapter, at.offset)
            openReader(book)
        }
        imp != null
    }
    var comicId by rememberSaveable { mutableStateOf<String?>(null) }
    val review = offlineLibrary.review
    // Six fit at the bottom of a phone. Settings is at the top then.
    val settingsAbove = offlineLibrary.comics.enabled && review.enabled && !LocalWindowSizeClass.current.useRail
    val destinations = Destination.entries.filter {
        when (it) {
            Destination.Comics -> offlineLibrary.comics.enabled
            Destination.Review -> review.enabled
            Destination.Settings -> !settingsAbove
            else -> true
        }
    }
    var beforeSettings by rememberSaveable { mutableStateOf(Destination.Home) }
    LaunchedEffect(tab) { if (tab != Destination.Settings) beforeSettings = tab }
    LaunchedEffect(review.enabled) { if (!review.enabled && tab == Destination.Review) tab = Destination.Home }
    LaunchedEffect(review.wanted) {
        if (review.wanted) {
            review.wanted = false
            if (review.enabled) { tab = Destination.Review; detail = null }
        }
    }
    val openSettings: (() -> Unit)? = if (settingsAbove) ({ tab = Destination.Settings; detail = null }) else null
    val leaveSettings = { tab = beforeSettings }
    var comicSeries by rememberSaveable { mutableStateOf<String?>(null) }
    var comicParent by rememberSaveable { mutableStateOf<DetailScreen?>(null) }
    var comicSearching by rememberSaveable { mutableStateOf(false) }
    var comicWebsite by rememberSaveable { mutableStateOf<String?>(null) }
    var biliOpen by rememberSaveable { mutableStateOf(BiliOpen()) }
    val openComic: (String) -> Unit = {
        if (detail != DetailScreen.Comic) comicParent = detail.takeIf { it == DetailScreen.ComicSeries }
        comicId = it
        detail = DetailScreen.Comic
    }
    val comicDetails: (String, Boolean) -> Unit = { id, missing ->
        if (detail != DetailScreen.Comic) comicParent = detail.takeIf { it == DetailScreen.ComicSeries }
        fullscreen = false
        comicId = id
        offlineLibrary.comics.openDetails(id.takeIf { missing })
        detail = DetailScreen.ComicDetails
    }
    val comicPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), offlineLibrary::addComicFiles)
    val comicFolderPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { it?.let(offlineLibrary::addComicFolder) }
    val pickComics: (() -> Unit) -> Unit = { launch ->
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            filePickerError = "No Android file picker is available."
        }
    }
    val comicActions = ComicActions(
        open = openComic,
        series = { comicSeries = it; detail = DetailScreen.ComicSeries },
        details = { comicDetails(it, false) },
        // Few file apps know a type for .cbz and .cbr.
        addFiles = { pickComics { comicPicker.launch(arrayOf("*/*")) } },
        addFolder = { pickComics { comicFolderPicker.launch(null) } },
        website = { comicWebsite = it; detail = DetailScreen.ComicWeb },
        bilibili = {
            biliOpen = it
            if (it.nothing) fullscreen = false
            detail = if (it.nothing) null else DetailScreen.Bilibili
        },
    )
    LaunchedEffect(offlineLibrary.addedComic) {
        val added = offlineLibrary.addedComic ?: return@LaunchedEffect
        offlineLibrary.addedComic = null
        if (detail != DetailScreen.Reader) {
            // It shows itself.
            offlineLibrary.comicNotice = null
            tab = Destination.Comics
            openComic(added)
        }
    }
    LaunchedEffect(offlineLibrary.showComics) {
        if (!offlineLibrary.showComics) return@LaunchedEffect
        offlineLibrary.showComics = false
        if (detail != DetailScreen.Reader && detail != DetailScreen.Comic && detail != DetailScreen.ComicWeb && detail != DetailScreen.Bilibili) {
            tab = Destination.Comics
            detail = null
        }
    }
    val openBook: (LibraryBook) -> Unit = {
        bookParent = detail
        bookId = it.id
        detail = DetailScreen.Book
    }
    val back: () -> Unit = {
        if (detail == DetailScreen.Reader) {
            offlineLibrary.readerThen = null
            readerExitHook[0]?.invoke()
            readerExitHook[0] = null
            if (scratch != null && offlineLibrary.scratch?.id == scratch.id) offlineLibrary.discardScratch()
            selectedBook?.let { leaving ->
                val key = "reader/${leaving.imported?.positionKey ?: leaving.id}/$readerVisitNonce"
                screenState.removeState(key)
            }
        }
        fullscreen = false
        val wasSyncOrDropbox = detail == DetailScreen.Sync || detail == DetailScreen.Dropbox
        if (detail == DetailScreen.Sync) offlineLibrary.lan.reset()
        if (detail == DetailScreen.Updates) updateToInstall = null
        if (detail == DetailScreen.Reader && review.sentenceReturn != null) {
            review.sentenceReturn = null
            detail = null
            tab = Destination.Review
        } else if (wasSyncOrDropbox && returnToWizard != null) {
            detail = null
            activeWizardMode = returnToWizard
            returnToWizard = null
        } else {
            detail = when {
                detail == DetailScreen.Analysis -> DetailScreen.Book
                detail == DetailScreen.Comic || detail == DetailScreen.ComicDetails -> comicParent.also { comicParent = null }
                // The original page of what is still open.
                detail == DetailScreen.ComicWeb && !biliOpen.nothing -> DetailScreen.Bilibili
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
    }
    LaunchedEffect(offlineLibrary.addedBook) {
        val added = offlineLibrary.addedBook ?: return@LaunchedEffect
        if (detail == DetailScreen.Reader) {
            back()
            detail = null
        }
        if (offlineLibrary.scratch?.id != added) offlineLibrary.discardScratch()
        bookParent = detail
        bookId = added
        if (offlineLibrary.readAfterImport) {
            returnToBook = false
            readerVisitNonce++
            detail = DetailScreen.Reader
        } else detail = DetailScreen.Book
        offlineLibrary.consumeAddedBook()
    }
    if (offlineLibrary.ready && activeWizardMode == null && offlineLibrary.working == null &&
        offlineLibrary.pendingImport == null && offlineLibrary.pendingImportConflict == null
    ) {
        when (val input = offlineLibrary.incoming) {
            is IncomingRead.Text -> SharedTextSheet(input, offlineLibrary)
            is IncomingRead.Document -> LaunchedEffect(input) { offlineLibrary.viewDocument(input.uri) }
            null -> Unit
        }
    }
    var jjwxcOpen by rememberSaveable { mutableStateOf(false) }
    var gongzicpOpen by rememberSaveable { mutableStateOf(false) }
    var myricsOpen by rememberSaveable { mutableStateOf(false) }
    val pickBook: () -> Unit = {
        if (offlineLibrary.ready && offlineLibrary.working == null) {
            filePickerError = null
            try {
                // Few file apps know a type for .cbz and .cbr.
                val types = if (offlineLibrary.comics.enabled) listOf("*/*") else ImportFormat.entries.map { it.mime }
                picker.launch(types.toTypedArray())
            } catch (_: ActivityNotFoundException) {
                filePickerError = "No Android file picker is available."
            }
        }
    }
    /** What a page of Progress asks of the rest of the app. */
    val fromProgress: (String, org.json.JSONObject) -> Unit = { action, b ->
        val over = offlineLibrary.vocabularyHistory
        val askedLang = b.optString("language").takeIf { it.isNotEmpty() }?.let { code ->
            BookLanguage.languageGroups.firstOrNull { it.dictCode == code }
        }
        val lang = askedLang ?: over?.first ?: statsLang
        if (over != null) {
            offlineLibrary.progressPanels.closeOver()
            offlineLibrary.vocabularyHistory = null
        }
        val book = visibleLibrary.books.firstOrNull { it.id == b.optString("book") }
        fun settings(group: SettingsGroup) { tab = Destination.Settings; openSettingsPage(group) }
        fun page(page: StatsPage) { statsLangName = lang.name; statsPage = page; tab = Destination.Stats; detail = null }
        when (action) {
            "open" -> book?.let(openBook)
            "book" -> book?.let(openReader)
            "path" -> { detail = null; tab = Destination.Library; librarySubTab = LibrarySubTab.Path }
            "library" -> { detail = null; tab = Destination.Library; librarySubTab = LibrarySubTab.Books }
            "add_book" -> pickBook()
            "anki_settings" -> settings(SettingsGroup.Anki)
            "storage_settings" -> settings(SettingsGroup.Storage)
            "sound_settings" -> settings(SettingsGroup.Goals)
            "sync_settings" -> detail = DetailScreen.Dropbox
            "emblem_settings" -> { Emblems.asked = true; detail = null; tab = Destination.Settings }
            "saved" -> { vocabLangName = lang.name; offlineLibrary.savedWordAsked = b.optString("word"); detail = null; tab = Destination.Vocabulary }
            "library_stats" -> if (b.optString("page") == "Vocabulary") { vocabLangName = lang.name; detail = null; tab = Destination.Vocabulary } else page(StatsPage.Collection)
            "collection_picture" -> page(StatsPage.Collection)
            "stats" -> page(StatsPage.Activity)
        }
    }
    offlineLibrary.vocabularyHistory?.let { ask ->
        ProgressOver(offlineLibrary, ask, activeLangCodes, fromProgress, openPassage) { offlineLibrary.vocabularyHistory = null }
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

    val immersive = fullscreen && detail in setOf(DetailScreen.Reader, DetailScreen.Comic, DetailScreen.ComicWeb, DetailScreen.Bilibili)
    LaunchedEffect(immersive) { onFullscreen(immersive) }
    val appHostView = androidx.compose.ui.platform.LocalView.current
    val einkNow = offlineLibrary.einkSettings
    val inBookReader = detail == DetailScreen.Reader
    val inBookReaderState = androidx.compose.runtime.rememberUpdatedState(inBookReader)
    LifecycleStartEffect(inBookReader, einkNow.useOnyxEpd, einkNow.booxRefreshMode, einkNow.booxUiRefreshMode, appHostView) {
        if (EInkEpdBridge.isOnyxAvailable && !inBookReader) {
            if (einkNow.useOnyxEpd) {
                val uiMode = if (einkNow.booxUiRefreshMode != BooxRefreshMode.SystemDefault) {
                    einkNow.booxUiRefreshMode
                } else {
                    einkNow.booxRefreshMode
                }
                EInkEpdBridge.applyRefreshMode(appHostView, uiMode)
            } else {
                EInkEpdBridge.clearRefreshMode(appHostView)
            }
        }
        onStopOrDispose {
            // Do not clear EPD mode when transitioning into ReaderScreen (which owns its own EPD mode).
            if (EInkEpdBridge.isOnyxAvailable && !inBookReaderState.value) {
                EInkEpdBridge.clearRefreshMode(appHostView)
            }
        }
    }
    val snackbarHostState = remember { SnackbarHostState() }
    val pendingUndo = offlineLibrary.pendingDeleteUndo
    LaunchedEffect(pendingUndo) {
        if (pendingUndo != null) {
            snackbarHostState.currentSnackbarData?.dismiss()
            val result = snackbarHostState.showSnackbar(
                message = pendingUndo.message,
                actionLabel = "Undo",
                withDismissAction = true,
                duration = SnackbarDuration.Long,
            )
            if (result == SnackbarResult.ActionPerformed) {
                offlineLibrary.undoDeleteBooks()
            } else {
                offlineLibrary.finalizePendingDeleteNow()
            }
        }
    }
    val edited = offlineLibrary.edited ?: offlineLibrary.comics.edited
    LaunchedEffect(edited) {
        if (edited != null) {
            snackbarHostState.currentSnackbarData?.dismiss()
            val result = snackbarHostState.showSnackbar(edited.text, if (edited.undo != null) "Undo" else null, duration = SnackbarDuration.Long)
            if (offlineLibrary.edited === edited) offlineLibrary.edited = null
            if (offlineLibrary.comics.edited === edited) offlineLibrary.comics.edited = null
            if (result == SnackbarResult.ActionPerformed) edited.undo?.invoke()
        }
    }
    val comicNotice = offlineLibrary.comicNotice ?: offlineLibrary.comics.notice ?: offlineLibrary.comics.web.notice
    LaunchedEffect(comicNotice) {
        if (comicNotice != null) {
            snackbarHostState.showSnackbar(comicNotice)
            offlineLibrary.comicNotice = null
            offlineLibrary.comics.notice = null
            offlineLibrary.comics.web.notice = null
        }
    }
    val reviewNotice = review.notice
    LaunchedEffect(reviewNotice) {
        if (reviewNotice != null) {
            val undone = snackbarHostState.showSnackbar(reviewNotice.first, if (reviewNotice.second != null) "Undo" else null, duration = SnackbarDuration.Short) == SnackbarResult.ActionPerformed
            if (review.notice === reviewNotice) review.notice = null
            if (undone) reviewNotice.second?.invoke()
        }
    }
    val studying = detail == null && tab == Destination.Review && review.round != null
    LifecycleStartEffect(review) {
        onStopOrDispose { review.rest() }
    }
    val ankiNotice = offlineLibrary.ankiNotice
    LaunchedEffect(ankiNotice) {
        if (ankiNotice != null) {
            snackbarHostState.showSnackbar(ankiNotice)
            offlineLibrary.ankiNotice = null
        }
    }
    val makesCards = studying || detail in setOf(DetailScreen.Reader, DetailScreen.Comic, DetailScreen.ComicWeb, DetailScreen.Bilibili)
    LifecycleStartEffect(makesCards) {
        if (makesCards) offlineLibrary.holdAnki(true)
        onStopOrDispose { if (makesCards) offlineLibrary.holdAnki(false) }
    }
    val motion = LocalYeduMotion.current
    val windowSize = LocalWindowSizeClass.current
    val useRail = windowSize.useRail
    val isExpanded = windowSize.isExpanded
    val activeDetail = detail
    val twoPaneLibrary = isExpanded && tab == Destination.Library && librarySubTab == LibrarySubTab.Books &&
        (activeDetail == null || activeDetail == DetailScreen.Book)
    val twoPaneSettings = isExpanded && tab == Destination.Settings &&
        (activeDetail == null || activeDetail == DetailScreen.SettingsDetail)
    val effectiveDetail = when {
        twoPaneLibrary && activeDetail == DetailScreen.Book -> null
        twoPaneSettings && activeDetail == DetailScreen.SettingsDetail -> null
        else -> activeDetail
    }
    val currentWizard = activeWizardMode
    val currentScreen: YeduScreenKey = when {
        detail == DetailScreen.Comic && comicId != null -> YeduScreenKey.Comic(checkNotNull(comicId))
        studying && !isExpanded -> YeduScreenKey.ReviewStudy
        detail == DetailScreen.ComicWeb && comicWebsite != null -> YeduScreenKey.ComicWeb(checkNotNull(comicWebsite))
        detail == DetailScreen.Bilibili -> YeduScreenKey.Bilibili
        detail == DetailScreen.Reader && selectedBook != null -> YeduScreenKey.Reader(selectedBook.id, readerVisitNonce)
        detail == DetailScreen.Reader && !offlineLibrary.ready -> YeduScreenKey.Loading
        canAutoOpenLastBook -> YeduScreenKey.AutoOpen
        currentWizard != null && detail == null -> YeduScreenKey.Wizard(currentWizard)
        effectiveDetail != null -> YeduScreenKey.Detail(
            detail = effectiveDetail,
            bookId = if (effectiveDetail == DetailScreen.Book || effectiveDetail == DetailScreen.Analysis) selectedBook?.id else null,
            shelfTool = if (effectiveDetail == DetailScreen.ShelfTools) shelfTool else LibraryTool.Tools,
            settingsGroup = if (effectiveDetail == DetailScreen.SettingsDetail) settingsGroup else null,
            comicId = if (effectiveDetail == DetailScreen.ComicDetails) comicId else null,
            comicSeries = if (effectiveDetail == DetailScreen.ComicSeries) comicSeries else null,
        )
        else -> YeduScreenKey.Tab(
            tab = tab,
            statsPage = if (tab == Destination.Stats) statsPage else StatsPage.Overview,
        )
    }
    val animatedNavigation = !BuildConfig.EREADER_BUILD && motion.enabled
    val screenTransitionController = if (!BuildConfig.EREADER_BUILD) {
        rememberScreenTransitionController(currentScreen)
    } else {
        null
    }
    if (screenTransitionController != null) {
        var lastWindowExpanded by remember { mutableStateOf(isExpanded) }
        if (!animatedNavigation || lastWindowExpanded != isExpanded) {
            lastWindowExpanded = isExpanded
            screenTransitionController.snapImmediate(currentScreen)
        }
    }
    fun predictBackScreen(): YeduScreenKey? {
        val currentTabKey = YeduScreenKey.Tab(tab, if (tab == Destination.Stats) statsPage else StatsPage.Overview)
        val detailNow = detail
        if (detailNow != null) {
            val wasSyncOrDropbox = detailNow == DetailScreen.Sync || detailNow == DetailScreen.Dropbox
            return when {
                detailNow == DetailScreen.Reader && review.sentenceReturn != null ->
                    YeduScreenKey.Tab(Destination.Review)
                wasSyncOrDropbox && returnToWizard != null ->
                    YeduScreenKey.Wizard(checkNotNull(returnToWizard))
                detailNow == DetailScreen.Analysis ->
                    if (isExpanded && tab == Destination.Library && librarySubTab == LibrarySubTab.Books) {
                        YeduScreenKey.Tab(Destination.Library)
                    } else {
                        YeduScreenKey.Detail(DetailScreen.Book, bookId = selectedBook?.id)
                    }
                detailNow == DetailScreen.Comic || detailNow == DetailScreen.ComicDetails ->
                    if (comicParent == DetailScreen.ComicSeries) {
                        YeduScreenKey.Detail(DetailScreen.ComicSeries, comicSeries = comicSeries)
                    } else {
                        currentTabKey
                    }
                detailNow == DetailScreen.ComicWeb && !biliOpen.nothing ->
                    YeduScreenKey.Bilibili
                detailNow == DetailScreen.Reader && returnToBook ->
                    if (isExpanded && tab == Destination.Library && librarySubTab == LibrarySubTab.Books) {
                        YeduScreenKey.Tab(Destination.Library)
                    } else {
                        YeduScreenKey.Detail(DetailScreen.Book, bookId = selectedBook?.id)
                    }
                detailNow == DetailScreen.Book ->
                    when (bookParent) {
                        DetailScreen.ShelfTools -> YeduScreenKey.Detail(DetailScreen.ShelfTools, shelfTool = shelfTool)
                        null -> currentTabKey
                        else -> YeduScreenKey.Detail(checkNotNull(bookParent), bookId = selectedBook?.id)
                    }
                detailNow == DetailScreen.ShelfTools && !shelfFromSettings && shelfTool != LibraryTool.Tools ->
                    YeduScreenKey.Detail(DetailScreen.ShelfTools, shelfTool = LibraryTool.Tools)
                else -> currentTabKey
            }
        }
        if (currentWizard == null && tab == Destination.Stats && statsPage != StatsPage.Overview) {
            return YeduScreenKey.Tab(Destination.Stats, StatsPage.Overview)
        }
        if (currentWizard == null && tab == Destination.Settings && settingsAbove) {
            return YeduScreenKey.Tab(
                tab = beforeSettings,
                statsPage = if (beforeSettings == Destination.Stats) statsPage else StatsPage.Overview,
            )
        }
        return null
    }
    if (!animatedNavigation || screenTransitionController == null) {
        BackHandler(enabled = detail != null, onBack = back)
    } else {
        val canHandleTopBack = detail != null ||
            (currentWizard == null && tab == Destination.Stats && statsPage != StatsPage.Overview) ||
            (currentWizard == null && tab == Destination.Settings && settingsAbove)
        val performTopBack: () -> Unit = {
            when {
                detail != null -> back()
                tab == Destination.Stats && statsPage != StatsPage.Overview -> statsPage = StatsPage.Overview
                tab == Destination.Settings && settingsAbove -> leaveSettings()
            }
        }
        PredictiveBackHandler(enabled = canHandleTopBack) { progress ->
            val session = screenTransitionController.beginPredictiveBack(predictBackScreen())
            try {
                progress.collect { event -> session.onEvent(event) }
                session.onCommit(performTopBack)
            } catch (_: kotlinx.coroutines.CancellationException) {
                session.onCancel()
            }
        }
    }
    val context = androidx.compose.ui.platform.LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE) }
    var seasonal by remember(preferences, offlineLibrary.settingsVersion) { mutableStateOf(preferences.getBoolean(SEASONAL_EFFECTS, true)) }
    val reminderLifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val inReadingScreenNow by rememberUpdatedState(
        detail == DetailScreen.Reader ||
            detail == DetailScreen.Comic ||
            detail == DetailScreen.ComicWeb ||
            detail == DetailScreen.Bilibili,
    )
    var guide by rememberSaveable { mutableStateOf<String?>(null) }
    val reminderExtraBlocked by rememberUpdatedState(
        guide != null || offlineLibrary.achievement != null ||
            activeSessionSummary != null ||
            offlineLibrary.working != null ||
            offlineLibrary.pendingImport != null ||
            offlineLibrary.pendingImportConflict != null ||
            offlineLibrary.comicToCopy != null ||
            jjwxcOpen ||
            gongzicpOpen ||
            myricsOpen ||
            lastingTalesModal != null,
    )
    val breakRemindersOn = offlineLibrary.trackerSettings.remindOn
    LaunchedEffect(reminderLifecycle, offlineLibrary, breakRemindersOn) {
        reminderLifecycle.repeatOnLifecycle(androidx.lifecycle.Lifecycle.State.RESUMED) {
            ReadAloudEngine.setAppInFront(true)
            try {
                if (!breakRemindersOn) {
                    kotlinx.coroutines.awaitCancellation()
                }
                while (true) {
                    if (inReadingScreenNow || ReadAloudEngine.state.value.playing || offlineLibrary.breakReminders.active != null) {
                        offlineLibrary.breakReminders.tick(
                            context = context,
                            settings = offlineLibrary.trackerSettings,
                            inReadingScreen = inReadingScreenNow,
                            extraBlocked = reminderExtraBlocked,
                        )
                    }
                    kotlinx.coroutines.delay(1_000)
                }
            } finally {
                ReadAloudEngine.setAppInFront(false)
            }
        }
    }
    guide?.let { ControlGuideDialog(it, shortcuts) { guide = null } }
    CompositionLocalProvider(
        LocalOpenGuide provides remember { { topic: String -> guide = topic } },
        LocalGuideVisible provides (guide != null),
        LocalYeduSnackbar provides snackbarHostState,
        LocalSeason provides rememberSeason(seasonal),
        LocalSceneryPane provides remember { SceneryPane() },
        LocalMatchWordForms provides offlineLibrary.vocabulary.matchWordForms,
        LocalOpenSettings provides openSettings,
        LocalEditBook provides remember { offlineLibrary::openEditor },
        LocalReplaceFile provides { book ->
            replacing = book.id
            try {
                replacePicker.launch(ImportFormat.entries.map { it.mime }.toTypedArray())
            } catch (_: ActivityNotFoundException) {
                filePickerError = "No Android file picker is available."
            }
        },
        LocalCardMaker provides review.maker.takeIf { review.enabled },
    ) {
    Box(Modifier.fillMaxSize()) {
    val renderScreen: @Composable (YeduScreenKey, Boolean) -> Unit = { screen, isCurrent ->
    when (screen) {
    is YeduScreenKey.Comic -> {
        Box(Modifier.fillMaxSize().background(p.base)) {
            ComicReaderScreen(
                screen.comicId, offlineLibrary, readerKeyInput, shortcuts,
                onFullscreen = { fullscreen = it }, onOpen = openComic, onMissing = { comicDetails(it, true) }, onBack = { if (isCurrent) back() },
            )
            if (isCurrent) {
                YeduSnackbarHost(
                    hostState = snackbarHostState,
                    modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().widthIn(max = 520.dp),
                )
            }
        }
    }
    YeduScreenKey.ReviewStudy -> {
        // The bar below is hidden, so that the answers are not under it.
        Box(Modifier.fillMaxSize().background(if (BuildConfig.EREADER_BUILD) p.base else p.mantle)) {
            review.round?.let { ReviewStudyScreen(review, it, readerKeyInput, reviewWays, edges = WindowInsets.safeDrawing) }
            if (isCurrent) {
                YeduSnackbarHost(hostState = snackbarHostState, modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 80.dp).widthIn(max = 520.dp))
            }
        }
    }
    is YeduScreenKey.ComicWeb -> {
        Box(Modifier.fillMaxSize().background(p.base)) {
            ComicWebScreen(screen.website, offlineLibrary, onFullscreen = { fullscreen = it }, onClose = { if (isCurrent) back() })
            if (isCurrent) {
                YeduSnackbarHost(
                    hostState = snackbarHostState,
                    modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().widthIn(max = 520.dp),
                )
            }
        }
    }
    YeduScreenKey.Bilibili -> {
        Box(Modifier.fillMaxSize().background(p.base)) {
            BiliScreens(
                biliOpen, offlineLibrary, readerKeyInput, shortcuts, onFullscreen = { fullscreen = it }, onOpen = comicActions.bilibili,
                onWebsite = { fullscreen = false; comicActions.website(it) },
            )
            if (isCurrent) {
                YeduSnackbarHost(
                    hostState = snackbarHostState,
                    modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().widthIn(max = 520.dp),
                )
            }
        }
    }
    is YeduScreenKey.Reader -> {
        // ReaderScreen overlays its bars and applies displayCutout / systemBarsIgnoringVisibility
        // directly so toggling fullscreen never shifts the viewport.
        val readerBook = scratch?.libraryEntry(0)?.takeIf { it.id == screen.bookId }
            ?: visibleLibrary.books.firstOrNull { it.id == screen.bookId }
        Box(Modifier.fillMaxSize().background(p.base)) {
            if (readerBook != null) {
            val imported = readerBook.imported
            screenState.SaveableStateProvider("reader/${imported?.positionKey ?: readerBook.id}/${screen.visitNonce}") {
                val savedItem = remember(readerBook.id, screen.visitNonce) { savedToShow?.takeIf { it.first == readerBook.id }?.second }
                LaunchedEffect(screen.visitNonce) { savedToShow = null }
                val read: @Composable (
                    NativeBookSession?, ReaderPosition, (ReaderPosition) -> Unit, (SourcePosition, Int, Boolean) -> Unit,
                    ReaderDisplay?, (ReaderDisplay) -> Unit,
                ) -> Unit = { session, position, move, save, display, changeDisplay ->
                    ReaderScreen(
                    book = readerBook,
                    native = session,
                    model = offlineLibrary,
                    position = position,
                    showSaved = savedItem,
                    reviewSentence = review.sentenceReturn?.takeIf { it.bookId == (imported?.id ?: readerBook.id) }?.let { it.chapter to it.sentence },
                    onPrepareNextChapter = imported?.takeIf { scratch == null && review.enabled && review.sentenceReturn == null }?.let { target ->
                        { nextSpine -> review.prepare.openForBook(target, nextSpine) }
                    },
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
                    vocabMatcher = offlineLibrary.currentVocabMatcher(),
                    ankiState = offlineLibrary.anki,
                    onRefreshAnki = offlineLibrary::refreshAnkiConnection,
                    onSavedItemsChanged = offlineLibrary::savedItemsChanged,
                    onCheckAnkiDuplicate = { word, lang -> offlineLibrary.hasAnkiDuplicate(word, lang) },
                    onAddAnkiNoteFields = { lang, f, h, ctx, force ->
                        offlineLibrary.addAnkiNoteFields(lang, f, h, ctx, force)
                    },
                    onQuickAddAnkiCard = offlineLibrary.review.maker::make,
                    wordKnowledgeStatus = offlineLibrary::wordStatus,
                    onSetWordKnown = offlineLibrary::setWordKnown,
                    isName = offlineLibrary::isName,
                    onToggleName = offlineLibrary::toggleName,
                    savedWordsVersion = offlineLibrary.savedWordsVersion,
                    isWordSaved = offlineLibrary::isWordSaved,
                    onWordHistory = { lang, term -> offlineLibrary.vocabularyHistory = lang to progressStart(term) },
                    onToggleSaveWord = { group, lang, contextMeta ->
                        val term = group.vocabWord.trim()
                        // Older versions saved the dictionary's headword.
                        val saved = listOf(term, group.term.trim()).distinct().filter(offlineLibrary::isWordSaved)
                        if (saved.isNotEmpty()) {
                            saved.forEach { offlineLibrary.deleteSavedWord(it, lang.dictCode, readerBook.id) }
                        } else {
                            val fields = offlineLibrary.notebookFields(group, lang, readerBook.id, readerBook.title)
                            contextMeta.forEach { (k, v) -> if (v.isNotBlank()) fields[k] = v }
                            offlineLibrary.saveWordToNotebook(readerBook.id, term, fields)
                        }
                    },
                    todaySeconds = offlineLibrary.todayStats.secondsToday,
                    todaySummary = offlineLibrary.todayStats,
                    trackerSettings = offlineLibrary.trackerSettings,
                    breakReminders = offlineLibrary.breakReminders,
                    bottomBarSettings = offlineLibrary.bottomBarSettings,
                    bookTotalChars = offlineLibrary.shelfSummaries[readerBook.id]?.totalCharacters?.toInt() ?: 0,
                    onUpdateTrackerSettings = offlineLibrary::updateTrackerSettings,
                    onUpdateBottomBarSettings = offlineLibrary::updateBottomBarSettings,
                    onUpdateEInkSettings = offlineLibrary::updateEInkSettings,
                    onDiscardSession = offlineLibrary::discardSession,
                    loadLanguageTotals = offlineLibrary::loadLanguageTotals,
                    wordInfo = { word, lang -> offlineLibrary.wordInfoLine(word, lang, readerBook.id) },
                    wordInfoVersion = offlineLibrary.lookupsVersion * 31 + offlineLibrary.wordCountsVersion,
                    history = offlineLibrary.history,
                    onLookedUp = { word, lang -> offlineLibrary.recordLookup(word, lang, readerBook.id) },
                    highlightChapter = { text, lang, mode -> offlineLibrary.highlightChapter(text, lang, mode, readerBook.id) },
                    then = offlineLibrary.readerThen?.takeIf { it.bookId == readerBook.id }?.day,
                    onShowCurrent = { offlineLibrary.readerThen = null },
                    bookWordAt = { text, offset -> offlineLibrary.bookWordAt(readerBook.id, text, offset) },
                    onFullscreen = { fullscreen = it },
                    onTapToToggle = onTapToToggle,
                    onBack = { if (isCurrent) back() },
                    onProgress = move,
                    onSourceProgress = save,
                    onSaveScratch = scratch?.let { offlineLibrary::saveScratch },
                    onRecordSession = { record, sync -> if (scratch == null && review.sentenceReturn == null) offlineLibrary.recordSession(record, sync) },
                    onTrackingStarted = { if (scratch == null && review.sentenceReturn == null) imported?.let(offlineLibrary::trackingStarted) },
                    loadBookTotals = offlineLibrary::loadBookTotals,
                    hasDictionaries = offlineLibrary.dictionaries.isNotEmpty(),
                    popupSettings = offlineLibrary.popupSettings,
                    dictionaries = offlineLibrary.dictionaries,
                    cachedLookup = { offlineLibrary.cachedLookup(it, readerBook.language) },
                    cachedLookupContext = { para, off -> offlineLibrary.cachedLookupContext(para, off, readerBook.language) },
                    lookupWord = { offlineLibrary.lookupWord(it, readerBook.language) },
                    lookupLatinContext = { para, off -> offlineLibrary.lookupLatinContext(para, off, readerBook.language) },
                    lookupInPopup = { req, lang -> offlineLibrary.lookupInPopup(req, lang) },
                    explainKoreanGrammar = { surface, headword, trace -> offlineLibrary.explainKoreanGrammar(surface, headword, trace) },
                    onSpeakWord = { text, lang -> offlineLibrary.wordClip(text, lang) },
                    loadChapterSpokenSentences = offlineLibrary::loadChapterSpokenSentences,
                    loadNativeChapterAudio = offlineLibrary::loadNativeChapterAudio,
                    loadBookAudioProfiles = { imp -> offlineLibrary.scanBookAudioSummary(imp)?.profiles.orEmpty() },
                    initialPreferredVoiceProfile = imported?.let { offlineLibrary.preferredBookVoiceProfile(it.id) },
                    onSelectVoiceProfile = { profileId ->
                        imported?.let { offlineLibrary.setBookPreferredVoiceProfile(it.id, profileId) }
                    },
                    preferNativeAudio = offlineLibrary.readAloudConfig.preferNativeAudio,
                    initialReadAloudSpeed = offlineLibrary.readAloudConfig.speedFor(readerBook.language),
                    onReadAloudSpeed = { speed ->
                        offlineLibrary.updateReadAloudConfig { cfg ->
                            cfg.withSpeedFor(readerBook.language, speed)
                        }
                    },
                    canPregenerateAudio = offlineLibrary.readAloudConfig.hasAzure,
                    onPregenerateChapters = imported?.takeIf { scratch == null }?.let { imp ->
                        { spines, onProg ->
                            offlineLibrary.pregenerateAzureAudio(imp, spinesOnly = spines, onProgress = onProg)
                        }
                    },
                    isBookRead = imported?.read ?: false,
                    onMarkBookRead = imported?.takeIf { scratch == null }?.let { target ->
                        {
                            marking = listOf(target)
                        }
                    },
                    lastingTalesSummary = imported?.let { offlineLibrary.lastingTales.bookSummary(it.id) },
                    lastingTalesActive = imported?.let { offlineLibrary.lastingTales.bookHasActiveJourney(it.id) } ?: false,
                    onOpenLastingTales = imported?.takeIf { scratch == null }?.let { target ->
                        { spine ->
                            lastingTalesModal = LastingTalesModalTarget.Book(target, currentSpine = spine)
                        }
                    },
                    onChapterChanged = imported?.takeIf { scratch == null }?.let { target ->
                        { spine ->
                            offlineLibrary.lastingTales.onReaderChapterChanged(target.id, spine)
                            if (review.enabled && review.sentenceReturn == null) review.updateBookOrder(target, spine)
                        }
                    },
                    onWarmLookupContext = {
                        offlineLibrary.warmReaderLookupContext(readerBook.id)
                    },
                    onSessionEnded = if (scratch != null || review.sentenceReturn != null) null else { { offlineLibrary.checkAchievements(readerBook.language) } },
                    onSessionFinished = if (scratch != null || review.sentenceReturn != null) null else { snapshot, startProg, endProg, canResume ->
                        val ts = offlineLibrary.trackerSettings
                        val today = offlineLibrary.todayStats
                        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
                        val (goalMins, goalChars) = ts.goalForDay(todayEpoch)
                        val totalChars = offlineLibrary.shelfSummaries[readerBook.id]?.totalCharacters?.toInt() ?: 0
                        activeSessionSummary = SessionSummaryUiModel(
                            bookId = readerBook.id,
                            bookTitle = readerBook.title,
                            language = readerBook.language,
                            isPastSession = false,
                            canResumeReader = canResume,
                            startSecs = (snapshot.startedMs / 1000L).coerceAtLeast(0L),
                            endSecs = (snapshot.endedMs / 1000L).coerceAtLeast(0L),
                            segmentCount = 1,
                            readSeconds = snapshot.seconds.coerceAtLeast(0),
                            readChars = snapshot.chars.coerceAtLeast(0),
                            listenSeconds = snapshot.listenSeconds.coerceAtLeast(0),
                            listenChars = snapshot.listenChars.coerceAtLeast(0),
                            audioSeconds = snapshot.audioSeconds.coerceAtLeast(0.0),
                            audioChars = snapshot.audioChars.coerceAtLeast(0),
                            goalListening = ts.goalListening,
                            speedAudio = ts.speedAudio,
                            avgSpeedCpm = offlineLibrary.measuredCpm(readerBook.language),
                            fallbackSpeedCpm = ts.fallbackSpeed(readerBook.language),
                            bookTotalChars = totalChars,
                            bookProgressStart = startProg,
                            bookProgressEnd = endProg,
                            dayTotalSeconds = today.effectiveSeconds(ts.goalListening),
                            dayTotalChars = today.effectiveChars(ts.goalListening),
                            dayGoalMinutes = goalMins,
                            dayGoalChars = goalChars,
                            streakCurrent = today.streakDays,
                            streakLongest = today.longestStreakDays,
                        )
                    },
                    onRegisterExitHook = { hook -> readerExitHook[0] = hook },
                    resumeTrackingNonce = resumeTrackingNonce,
                    )
                }
                if (imported == null) {
                    read(null, positions[readerBook.id] ?: ReaderPosition(0), { positions = positions + (readerBook.id to it) }, { _, _, _ -> }, null, {})
                } else {
                    val initialPlace = remember(imported.id, screen.visitNonce) {
                        passagePlace?.takeIf { it.first == imported.id }?.second
                            ?: if (scratch != null) offlineLibrary.scratchPlace else offlineLibrary.currentPlace(imported.id)
                    }
                    LaunchedEffect(screen.visitNonce) { passagePlace = null }
                    var lastReaderSpine by remember(imported.id) {
                        mutableIntStateOf(initialPlace?.position?.spine?.toInt() ?: 0)
                    }
                    DisposableEffect(imported.id) {
                        if (scratch == null) offlineLibrary.dropbox.setActiveReaderBook(imported.id)
                        LastBook.reading = scratch == null
                        onDispose {
                            LastBook.reading = false
                            if (scratch == null) {
                                offlineLibrary.flushLivePlace(imported.id)
                                offlineLibrary.dropbox.setActiveReaderBook(null)
                                offlineLibrary.lastingTales.onReaderClosed(imported.id, lastReaderSpine)
                            }
                        }
                    }
                    val relocScope = rememberCoroutineScope()
                    OfflineReader(
                        imported, initialPlace, defaultVertical, offlineLibrary.settingsVersion,
                        offlineLibrary::cachedSession, offlineLibrary::openSession, { if (isCurrent) back() },
                        onSave = { position, progress, openedAt, immediate, passage ->
                            lastReaderSpine = position.spine.toInt()
                            if (review.sentenceReturn != null) return@OfflineReader
                            if (scratch != null) {
                                offlineLibrary.scratchPlace = ImportedPlace(position, progress, openedAt, newPlaceRevision(), null, passage = passage)
                            } else offlineLibrary.savePosition(imported, position, progress, openedAt, immediate, passage)
                        },
                        onRelocated = { oldPlace, relocated ->
                            if (scratch == null) {
                                offlineLibrary.finishRelocate(imported, oldPlace.revision, relocated.position, relocated.passage)
                            }
                            if (relocated.encodingMismatch) {
                                relocScope.launch {
                                    snackbarHostState.showSnackbar(
                                        "The synced position used a different text encoding. Match this book’s reading options if needed.",
                                        duration = SnackbarDuration.Long,
                                    )
                                }
                            }
                        },
                    ) { session, position, move, save, display, changeDisplay ->
                        lastReaderSpine = position.chapter
                        read(session, position, move, save, display, changeDisplay)
                    }
                }
            }
            }
            review.sentenceReturn?.let { ret ->
                ReviewReturnBar(
                    ret = ret,
                    onBack = { if (isCurrent) back() },
                    modifier = Modifier.align(Alignment.BottomCenter).widthIn(max = 560.dp),
                )
            }
            if (isCurrent) {
                YeduSnackbarHost(
                    hostState = snackbarHostState,
                    modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().widthIn(max = 520.dp),
                )
            }
        }
    }
    YeduScreenKey.Loading -> {
        Box(Modifier.fillMaxSize().background(p.base).windowInsetsPadding(WindowInsets.safeDrawing), contentAlignment = Alignment.Center) {
            if (!BuildConfig.EREADER_BUILD) Text("Loading library…")
        }
    }
    YeduScreenKey.AutoOpen -> {
        Box(Modifier.fillMaxSize().background(p.base).windowInsetsPadding(WindowInsets.safeDrawing))
    }
    is YeduScreenKey.Wizard -> {
        val wizardMode = screen.mode
        Box(Modifier.fillMaxSize().background(p.base)) {
            SetupWizardScreen(
                mode = wizardMode,
                offlineLibrary = offlineLibrary,
                appearance = appearance,
                onAppearance = onAppearance,
                readingGoalMinutes = readingGoal,
                onReadingGoalMinutes = onReadingGoal,
                onOpenDropbox = {
                    returnToWizard = wizardMode
                    activeWizardMode = null
                    detail = DetailScreen.Dropbox
                },
                onOpenLanSync = {
                    returnToWizard = wizardMode
                    activeWizardMode = null
                    detail = DetailScreen.Sync
                },
                onFinish = { commit, codes ->
                    when (wizardMode) {
                        SetupWizardMode.FirstRun -> {
                            if (commit && codes.isNotEmpty()) {
                                offlineLibrary.updateStudiedLanguages(codes)
                            }
                            onFirstRunWizardFinished()
                        }
                        SetupWizardMode.Rerun -> {
                            if (commit && codes.isNotEmpty()) {
                                offlineLibrary.updateStudiedLanguages(codes)
                            }
                        }
                        is SetupWizardMode.AddLanguages -> {
                            if (commit && codes.isNotEmpty()) {
                                offlineLibrary.addStudiedLanguages(codes)
                            }
                            offlineLibrary.dismissPendingNewLanguageSetup(markPrompted = true)
                        }
                    }
                    activeWizardMode = null
                    returnToWizard = null
                },
                beginPredictiveClose = if (animatedNavigation && screenTransitionController != null) {
                    {
                        screenTransitionController.beginPredictiveBack(
                            YeduScreenKey.Tab(
                                tab = tab,
                                statsPage = if (tab == Destination.Stats) statsPage else StatsPage.Overview,
                            ),
                        )
                    }
                } else {
                    null
                },
            )
        }
    }
    is YeduScreenKey.Detail, is YeduScreenKey.Tab -> {
        val screenDetail = (screen as? YeduScreenKey.Detail)?.detail
        val screenTab = (screen as? YeduScreenKey.Tab)?.tab ?: tab
        val screenStatsPage = (screen as? YeduScreenKey.Tab)?.statsPage ?: StatsPage.Overview
        val screenShelfTool = (screen as? YeduScreenKey.Detail)?.shelfTool ?: shelfTool
        val screenSettingsGroup = (screen as? YeduScreenKey.Detail)?.settingsGroup ?: settingsGroup
        val screenBook = (screen as? YeduScreenKey.Detail)?.bookId?.let { id ->
            visibleLibrary.books.firstOrNull { it.id == id }
        }
        val screenComicId = (screen as? YeduScreenKey.Detail)?.comicId ?: comicId
        val screenComicSeries = (screen as? YeduScreenKey.Detail)?.comicSeries ?: comicSeries
        val screenTwoPaneLibrary = isExpanded && screenTab == Destination.Library && librarySubTab == LibrarySubTab.Books && screenDetail == null
        val screenTwoPaneSettings = isExpanded && screenTab == Destination.Settings && screenDetail == null
        val showRailForScreen = useRail && (screenDetail == null || isExpanded)
        val showBottomBarForScreen = !useRail && screenDetail == null

        val renderBookPane: @Composable (LibraryBook) -> Unit = { targetBook ->
            val imported = targetBook.imported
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
            val mergedBookSessions by produceState(
                emptyList<MergedBookSessionRecord>(),
                targetBook.id,
                offlineLibrary.statsVersion,
                offlineLibrary.trackerSettings.sessionMergeGapMinutes,
            ) {
                value = if (imported != null) offlineLibrary.loadMergedBookSessions(imported.id) else emptyList()
            }
            BookScreen(
                book = targetBook,
                onVocabularyHistory = { offlineLibrary.vocabularyHistory = targetBook.language to progressWords() },
                onBookWords = if (imported == null) null else ({ tab ->
                    offlineLibrary.vocabularyHistory = targetBook.language to progressStart(null, "tab" to tab, "book" to targetBook.id)
                }),
                onGoal = if (imported == null) null else ({
                    offlineLibrary.vocabularyHistory = targetBook.language to progressStart(null, "tab" to "Goal", "g_new" to true, "g_metric" to "Book", "g_scope" to "book",
                        "g_life" to true, "g_books" to org.json.JSONArray(listOf(targetBook.id)), "g_label" to targetBook.title, "g_heading" to "Finish a book",
                        "g_end" to java.time.LocalDate.ofEpochDay(localReadingDayEpoch(offlineLibrary.trackerSettings.dayStartHour) + 29).toString())
                }),
                series = allSeries[targetBook.id].orEmpty(),
                summary = offlineLibrary.shelfSummaries[targetBook.id],
                readSeconds = offlineLibrary.bookSeconds[targetBook.id] ?: 0,
                customColumns = offlineLibrary.customColumns,
                defaultReadMinCount = offlineLibrary.shelfPrefs.readMinCount,
                defaultReadPercent = offlineLibrary.shelfPrefs.readPercent,
                sourceBadge = catalogueSourceBadge,
                onAnalysis = {
                    bookId = targetBook.id
                    detail = DetailScreen.Analysis
                },
                onPrepareChapter = if (review.enabled && imported != null) ({
                    val ch = offlineLibrary.currentPlace(imported.id)?.position?.spine?.toInt() ?: 0
                    review.prepare.openForBook(imported, ch)
                }) else null,
                onRead = { openReader(targetBook) },
                onOptions = { editingBook = targetBook.id },
                dayStartHour = offlineLibrary.trackerSettings.dayStartHour,
                existingReadRecord = imported?.let { book ->
                    offlineLibrary.vocabulary.readBooks.firstOrNull { it.bookId == book.id }
                },
                startedDay = offlineLibrary.bookStarts.days[targetBook.id],
                onSetStarted = imported?.let { book -> { day -> offlineLibrary.setBooksStarted(listOf(book), day) } },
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
                    offlineLibrary.setBookCustomValue(targetBook.id, colId, value)
                },
                onResetReadingData = imported?.let { book ->
                    { offlineLibrary.resetBookReadingData(book) }
                },
                onDelete = imported?.let { book ->
                    { deleteAllDevices ->
                        offlineLibrary.deleteBook(book, deleteAllDevices)
                        bookId = null
                        detail = if (twoPaneLibrary) null else bookParent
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
                trackerSettings = offlineLibrary.trackerSettings,
                mergedSessions = mergedBookSessions,
                onSelectSession = { merged -> openPastSessionSummary(targetBook, merged) },
                onRemoveSession = { merged ->
                    pendingRemoveSession = removeSessionConfirmFromMerged(
                        bookTitle = targetBook.title,
                        language = targetBook.language,
                        merged = merged,
                        goalListening = offlineLibrary.trackerSettings.goalListening,
                        sessionMergeGapMinutes = offlineLibrary.trackerSettings.sessionMergeGapMinutes,
                    )
                },
            )
        }

        val renderSettingsDetailPane: @Composable (SettingsGroup) -> Unit = { group ->
            screenState.SaveableStateProvider("settings/${group.name}") {
                SettingsDetail(
                    group = group,
                    offlineLibrary = offlineLibrary,
                    activeLangCodes = activeLangCodes,
                    tapToToggle = tapToToggle,
                    onTapToToggle = onTapToToggle,
                    defaultVertical = defaultVertical,
                    onDefaultVertical = onDefaultVertical,
                    goal = readingGoal,
                    onGoal = onReadingGoal,
                    trackerSettings = offlineLibrary.trackerSettings,
                    onUpdateTrackerSettings = offlineLibrary::updateTrackerSettings,
                    loadLanguageTotals = offlineLibrary::loadLanguageTotals,
                    onResetAllStats = offlineLibrary::resetAllReadingStats,
                    syncActive = offlineLibrary.isSyncActive,
                    shortcuts = shortcuts,
                    onShortcuts = onShortcuts,
                    dictionaries = offlineLibrary.dictionaries,
                    onImportDictionary = pickDictionary,
                    onToggleDictionary = offlineLibrary::setDictionaryEnabled,
                    onMoveDictionary = offlineLibrary::moveDictionary,
                    onSetDictionaryLanguage = offlineLibrary::setDictionaryLanguage,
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
        }

        val renderLibraryPane: @Composable (Boolean) -> Unit = { inTwoPane ->
            screenState.SaveableStateProvider("library") {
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
                    onBook = { clicked ->
                        if (inTwoPane) {
                            bookId = clicked.id
                            detail = null
                        } else {
                            openBook(clicked)
                        }
                    },
                    onImport = pickBook,
                    onBulkMarkRead = { targets, markRead ->
                        if (markRead) marking = targets
                        else targets.forEach(offlineLibrary::unmarkBookRead)
                    },
                    onBulkResetStats = offlineLibrary::resetBooksReadingData,
                    onBulkDelete = offlineLibrary::deleteBooksWithUndo,
                    syncActive = offlineLibrary.isSyncActive,
                    subTab = if (!visibleLangFlags.hasCatalogues && librarySubTab == LibrarySubTab.Catalogues) LibrarySubTab.Books else librarySubTab,
                    onSubTab = { librarySubTab = it },
                    onOpenJjwxc = if (offlineLibrary.ready && visibleLangFlags.hasZh) ({ jjwxcOpen = true }) else null,
                    onImportAudio = {
                        shelfFromSettings = false
                        shelfTool = LibraryTool.Audio
                        detail = DetailScreen.ShelfTools
                    },
                    selectedBookId = if (inTwoPane) selectedBook?.id else null,
                    trackerSettings = offlineLibrary.trackerSettings,
                    measuredCpmByLang = offlineLibrary.measuredCpmByLang,
                    readingPathContent = {
                        ReadingPathPreview(
                            books = visibleLibrary.books,
                            offlineLibrary = offlineLibrary,
                            current = visibleLibrary.continuingBook,
                            known = wordIds,
                            series = allSeries,
                            onOpenBook = openBook,
                            onOpenReader = openReader,
                            onMarkRead = { imp -> marking = listOf(imp) },
                        )
                    },
                    cataloguesContent = if (visibleLangFlags.hasCatalogues) ({
                        CataloguesScreen(
                            offlineLibrary = offlineLibrary,
                            visibleBooks = visibleLibrary.books,
                            onOpenBook = openBook,
                            onOpenJjwxc = if (offlineLibrary.ready && visibleLangFlags.hasZh) ({ jjwxcOpen = true }) else null,
                            onOpenGongzicp = if (offlineLibrary.ready && visibleLangFlags.hasZh) ({ gongzicpOpen = true }) else null,
                            onOpenMyrics = if (offlineLibrary.ready && visibleLangFlags.hasZh) ({ myricsOpen = true }) else null,
                        )
                    }) else null,
                    bookStyleRatings = remember(offlineLibrary.statsVersion) { offlineLibrary.loadBookStyleRatingInfos() },
                    batchReanalysing = offlineLibrary.batchReanalysing,
                    onReanalyzeBooks = offlineLibrary::reanalyzeBooks,
                    onPrepare = { picked ->
                        val one = picked.singleOrNull()
                        offlineLibrary.vocabularyHistory = picked.first().language to
                            if (one != null) progressStart(null, "tab" to "Prepare", "book" to one.id)
                            else progressStart(null, "tab" to "Coverage", "set" to "picked",
                                "picked" to org.json.JSONArray(picked.filter { it.language.dictCode == picked.first().language.dictCode }.map { it.id }))
                    },
                    onReanalyzeAll = offlineLibrary::reanalyzeAllBooks,
                    onStopReanalysis = offlineLibrary::stopBatchReanalysis,
                    onContinueBook = openReader,
                    places = offlineLibrary.places,
                )
            }
        }

        val renderSettingsListPane: @Composable (Boolean) -> Unit = { inTwoPane ->
            val updateCount = offlineLibrary.dictUpdates.size
            val enabledDictCount = offlineLibrary.dictionaries.count { it.enabled }
            val dictBadge = when {
                updateCount > 0 -> "$updateCount update${if (updateCount == 1) "" else "s"}"
                enabledDictCount > 0 -> "$enabledDictCount active"
                else -> null
            }
            val analysisReady = !BuildConfig.EREADER_BUILD &&
                (offlineLibrary.ltpState is LtpModelState.Ready || offlineLibrary.kiwiState is LtpModelState.Ready)
            val dropboxBadge = when {
                offlineLibrary.dropbox.authExpired -> "Sign in"
                offlineLibrary.dropbox.config.connected -> "Synced"
                else -> null
            }
            val anki = offlineLibrary.anki
            val syncedAnkiCount = anki.syncedKnown.summary.knownCount
            val ankiBadge = when (anki.connection) {
                AnkiConnectionState.Ready -> if (anki.syncing) "Syncing…" else "Connected"
                AnkiConnectionState.PermissionNeeded -> "Permission"
                AnkiConnectionState.NotAnswering -> "Not answering"
                AnkiConnectionState.Unavailable -> if (syncedAnkiCount > 0) "Synced" else null
            }
            val ankiDetail = when (anki.connection) {
                AnkiConnectionState.Ready -> if (anki.snapshot.totalCount > 0) {
                    "${formatCount(anki.snapshot.totalCount)} synced cards · decks & templates"
                } else {
                    SettingsGroup.Anki.detail
                }
                AnkiConnectionState.PermissionNeeded -> "Grant AnkiDroid access to sync statuses and add cards"
                AnkiConnectionState.NotAnswering -> "Open AnkiDroid once to connect again"
                AnkiConnectionState.Unavailable -> if (syncedAnkiCount > 0) {
                    "${formatCount(syncedAnkiCount)} synced Anki words from another device"
                } else {
                    SettingsGroup.Anki.detail
                }
            }
            LaunchedEffect(Unit) {
                offlineLibrary.refreshAnkiConnection()
            }
            SettingsPreview(
                appearance = appearance,
                onAppearance = onAppearance,
                uiScale = uiScale,
                onUiScale = onUiScale,
                seasonal = seasonal,
                onSeasonal = { enabled ->
                    seasonal = enabled
                    preferences.edit { putBoolean(SEASONAL_EFFECTS, enabled) }
                    SyncHooks.touchSettingTs(context, "app_appearance")
                },
                onSync = { detail = DetailScreen.Sync },
                onDropbox = { detail = DetailScreen.Dropbox },
                onLastingTales = { detail = DetailScreen.LastingTales },
                badges = SettingsLiveBadges(
                    readingGoalMinutes = offlineLibrary.trackerSettings.dailyGoalMinutes,
                    dictBadge = dictBadge,
                    dictHasUpdates = updateCount > 0,
                    analysisBadge = if (analysisReady) "Ready" else null,
                    dropboxBadge = dropboxBadge,
                    dropboxError = offlineLibrary.dropbox.authExpired,
                    ankiBadge = ankiBadge,
                    ankiBadgeWarning = anki.connection == AnkiConnectionState.PermissionNeeded || anki.connection == AnkiConnectionState.NotAnswering,
                    ankiDetail = ankiDetail,
                    lastingTalesConnected = offlineLibrary.lastingTales.connected,
                    lastingTalesDetail = when {
                        offlineLibrary.lastingTales.connected -> {
                            val count = offlineLibrary.lastingTales.journeys.size
                            if (count > 0) "$count open journey${if (count == 1) "" else "s"}"
                            else offlineLibrary.lastingTales.postMode.label
                        }
                        offlineLibrary.lastingTales.signingIn -> "Connecting…"
                        else -> "Track reading progress, journeys & chapter counts"
                    },
                ),
                onUpdates = {
                    updateToInstall = null
                    detail = DetailScreen.Updates
                },
                onDetail = {
                    settingsGroup = it
                    if (!inTwoPane) detail = DetailScreen.SettingsDetail
                },
                selectedGroup = if (inTwoPane) settingsGroup else null,
                studiedLanguages = offlineLibrary.studiedLanguages,
                onStudiedLanguages = offlineLibrary::updateStudiedLanguages,
                onRunSetupWizard = {
                    activeWizardMode = SetupWizardMode.Rerun
                },
            )
        }

        val topBarScrollBehavior = TopAppBarDefaults.pinnedScrollBehavior()
        val navKey = if (screenDetail != null) "detail:${screenDetail.name}" else "tab:${screenTab.name}"
        LaunchedEffect(navKey) {
            topBarScrollBehavior.state.contentOffset = 0f
        }
        val sceneryPane = LocalSceneryPane.current
        Row(Modifier.fillMaxSize().background(p.base)) {
            if (showRailForScreen) {
                NavigationRail(
                    modifier = Modifier.fillMaxHeight().statusBarsPadding().navigationBarsPadding(),
                    containerColor = if (BuildConfig.EREADER_BUILD) p.base else p.crust,
                ) {
                    Column(
                        modifier = Modifier.verticalScroll(rememberScrollState()),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        destinations.forEach { destination ->
                            NavigationRailItem(
                                selected = screenTab == destination,
                                onClick = {
                                    if (isCurrent) {
                                        if (tab == Destination.Review && destination != Destination.Review && review.round != null) {
                                            review.leave()
                                        }
                                        tab = destination
                                        detail = null
                                    }
                                },
                                icon = { DestinationIcon(destination, screenTab == destination, review.waiting) },
                                label = { FitText(destination.title, MaterialTheme.typography.labelMedium, Modifier.padding(horizontal = 2.dp)) },
                                colors = NavigationRailItemDefaults.colors(
                                    indicatorColor = if (BuildConfig.EREADER_BUILD) p.text else p.accent.copy(alpha = 0.16f),
                                    selectedTextColor = p.text,
                                    unselectedTextColor = p.muted,
                                ),
                            )
                        }
                    }
                }
            }
            Scaffold(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .nestedScroll(topBarScrollBehavior.nestedScrollConnection),
                containerColor = p.base,
                contentWindowInsets = WindowInsets(0, 0, 0, 0),
                snackbarHost = {
                    if (isCurrent) {
                        YeduSnackbarHost(
                            hostState = snackbarHostState,
                            modifier = Modifier.widthIn(max = 520.dp),
                        )
                    }
                },
                // Progress and Review have headers of their own.
                topBar = if (screenDetail == null && (screenTab == Destination.Review || screenTab == Destination.Stats && screenStatsPage == StatsPage.Overview)) ({}) else ({
                    val scrolled = topBarScrollBehavior.state.overlappedFraction.coerceIn(0f, 1f)
                    // Seasonal effects on Home reach up behind it.
                    val clear = screenTab == Destination.Home && screenDetail == null && LocalSeason.current != null
                    val topBarColor = if (BuildConfig.EREADER_BUILD) p.base else lerp(if (clear) p.base.copy(alpha = 0f) else p.base, p.mantle, scrolled)
                    Surface(color = topBarColor) {
                        Column(Modifier.fillMaxWidth()) {
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .statusBarsPadding()
                                .padding(start = if (screenDetail == null && screenTab != Destination.Stats) 20.dp else 4.dp, end = 12.dp, top = 6.dp, bottom = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            val inside = screenDetail == null && screenTab == Destination.Stats
                            if (inside) GlyphButton(Glyph.Back, "Back") { if (isCurrent) statsPage = StatsPage.Overview }
                            if (screenDetail == null && screenTab == Destination.Settings && settingsAbove) GlyphButton(Glyph.Back, "Back") { if (isCurrent) leaveSettings() }
                            if (screenDetail != null) {
                                GlyphButton(Glyph.Back, "Back") {
                                    if (isCurrent) {
                                        if (backDispatcher != null) backDispatcher.onBackPressed() else back()
                                    }
                                }
                            }
                            Box(Modifier.weight(1f)) {
                                if (screenTab == Destination.Home && screenDetail == null) {
                                    HomeEditorialHeader()
                                } else {
                                    Text(
                                        when (screenDetail) {
                                            DetailScreen.ShelfTools -> screenShelfTool.title
                                            DetailScreen.SettingsDetail -> screenSettingsGroup.title
                                            else -> screenDetail?.title ?: if (screenTab == Destination.Stats) screenStatsPage.label else screenTab.title
                                        },
                                        style = MaterialTheme.typography.headlineSmall,
                                        modifier = Modifier.semantics { heading() },
                                    )
                                }
                            }
                            val syncAttention = (offlineLibrary.lan.pairedDesktops.map { it.desktopId } +
                                listOfNotNull(SyncJob.DropboxKey.takeIf { offlineLibrary.dropbox.config.connected }))
                                .any { SyncResults.all[it]?.needsAttention == true }
                            if (screenDetail == null && screenTab == Destination.Home) {
                                val syncConnected = offlineLibrary.isSyncActive
                                val pillShape = CircleShape
                                val surface = LocalYeduSurface.current
                                Row(
                                    modifier = Modifier
                                        .heightIn(min = 40.dp)
                                        .clip(pillShape)
                                        .background(if (surface.eink) p.base else p.mantle)
                                        .border(
                                            if (surface.eink) 1.5.dp else 1.dp,
                                            if (surface.eink) p.border else p.border.soft(0.7f),
                                            pillShape,
                                        )
                                        .clickable {
                                            if (isCurrent) {
                                                val dropbox = offlineLibrary.dropbox.config.connected
                                                val needsIt = SyncResults.all[SyncJob.DropboxKey]?.needsAttention == true
                                                detail = if (dropbox && (needsIt || !syncAttention)) DetailScreen.Dropbox else DetailScreen.Sync
                                            }
                                        }
                                        .padding(horizontal = 12.dp, vertical = 6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    if (syncConnected) {
                                        Box(Modifier.size(7.dp).clip(CircleShape).background(if (surface.eink) p.text else if (syncAttention) p.yellow else p.green))
                                        Text(if (syncAttention) "Sync: look" else "Synced", style = MaterialTheme.typography.labelMedium, color = p.text)
                                    } else {
                                        Symbol(Glyph.Sync, p.text, 16)
                                        Text("Sync", style = MaterialTheme.typography.labelMedium, color = p.text)
                                    }
                                }
                            }
                            if (screenDetail == null && screenTab == Destination.Library) {
                                Box {
                                    GlyphButton(Glyph.Sync, if (syncAttention) "Sync: needs you" else "Sync with a computer") {
                                        if (isCurrent) detail = DetailScreen.Sync
                                    }
                                    if (syncAttention) {
                                        Box(Modifier.align(Alignment.TopEnd).padding(8.dp).size(8.dp).clip(CircleShape).background(p.yellow))
                                    }
                                }
                                GlyphButton(Glyph.More, "Library tools") {
                                    if (isCurrent) {
                                        shelfFromSettings = false
                                        shelfTool = LibraryTool.Tools
                                        detail = DetailScreen.ShelfTools
                                    }
                                }
                            }
                            if (screenDetail == null && screenTab == Destination.Comics) {
                                ComicsBarActions(offlineLibrary.comics, comicSearching, { comicSearching = it }, comicActions)
                            }
                            if (screenDetail == null && screenTab == Destination.Vocabulary) {
                                YeduLanguageChip(
                                    selected = vocabLang,
                                    onSelect = { vocabLangName = it.name },
                                    activeLangCodes = activeLangCodes,
                                )
                            }
                            if (screenDetail == null && screenTab == Destination.Stats) {
                                YeduLanguageChip(
                                    selected = statsLang,
                                    onSelect = { statsLangName = it.name },
                                    activeLangCodes = activeLangCodes,
                                )
                            }
                            if (openSettings != null && screenDetail == null && screenTab != Destination.Settings) {
                                GlyphButton(Glyph.Settings, "Settings") { if (isCurrent) openSettings() }
                            }
                        }
                        if (scrolled > 0.02f) {
                            HorizontalDivider(
                                thickness = if (BuildConfig.EREADER_BUILD) 1.5.dp else 1.dp,
                                color = if (BuildConfig.EREADER_BUILD) p.border else p.border.soft(0.55f * scrolled),
                            )
                        }
                        }
                    }
                }),
                bottomBar = {
                    if (showBottomBarForScreen) {
                        // Six names do not fit on a small phone.
                        val named = destinations.size < 6 || androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp >= 400
                        NavigationBar(
                            containerColor = if (BuildConfig.EREADER_BUILD) p.base else p.crust,
                            tonalElevation = 0.dp,
                        ) {
                            destinations.forEach { destination ->
                                NavigationBarItem(
                                    selected = screenTab == destination,
                                    onClick = { if (isCurrent) tab = destination },
                                    alwaysShowLabel = named,
                                    modifier = Modifier.semantics {
                                        contentDescription = destination.title + if (destination == Destination.Review && review.waiting > 0) ", ${many(review.waiting, "card")} waiting" else ""
                                    },
                                    icon = { DestinationIcon(destination, screenTab == destination, review.waiting) },
                                    label = { FitText(destination.title, MaterialTheme.typography.labelSmall, Modifier.padding(horizontal = 2.dp)) },
                                    colors = NavigationBarItemDefaults.colors(
                                        indicatorColor = if (BuildConfig.EREADER_BUILD) p.text else p.accent.copy(alpha = 0.16f),
                                        selectedTextColor = p.text,
                                        unselectedTextColor = p.muted,
                                    ),
                                )
                            }
                        }
                    }
                },
            ) { innerPadding ->
                val contentMaxWidth = if (screenDetail == null && (screenTab == Destination.Review || screenTab == Destination.Stats && screenStatsPage == StatsPage.Overview)) androidx.compose.ui.unit.Dp.Unspecified
                    else if (screenTwoPaneLibrary || screenTwoPaneSettings || screenTab == Destination.Comics && screenDetail != DetailScreen.ComicDetails) 1440.dp else 1060.dp
                if (isCurrent && screenDetail == null && screenTab == Destination.Home) {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .padding(bottom = innerPadding.calculateBottomPadding())
                            .onGloballyPositioned { sceneryPane?.place = it },
                    )
                }
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .let { m -> if (!showBottomBarForScreen) m.navigationBarsPadding() else m },
                    contentAlignment = Alignment.TopCenter,
                ) {
                    Box(
                        modifier = Modifier
                            .widthIn(max = contentMaxWidth)
                            .fillMaxSize(),
                    ) {
                        when (screenDetail) {
                            DetailScreen.Book -> if (screenBook != null) screenState.SaveableStateProvider("book/${screenBook.id}") { renderBookPane(screenBook) }
                            DetailScreen.Analysis -> if (screenBook != null) {
                                screenState.SaveableStateProvider("analysis/${screenBook.id}") {
                                    BookAnalysisScreen(
                                        screenBook,
                                        offlineLibrary,
                                        wordIds,
                                        names,
                                        setKnown,
                                        onSelectSession = { merged -> openPastSessionSummary(screenBook, merged) },
                                        onRemoveSession = { merged ->
                                            pendingRemoveSession = removeSessionConfirmFromMerged(
                                                bookTitle = screenBook.title,
                                                language = screenBook.language,
                                                merged = merged,
                                                goalListening = offlineLibrary.trackerSettings.goalListening,
                                                sessionMergeGapMinutes = offlineLibrary.trackerSettings.sessionMergeGapMinutes,
                                            )
                                        },
                                        onOpenReaderAtChapter = { spine ->
                                            screenBook.imported?.let { imp ->
                                                offlineLibrary.savePosition(
                                                    imp,
                                                    io.github.caocaochan.hanstat.readerbridge.SourcePosition(spine.toUInt(), 0u),
                                                    screenBook.progress,
                                                    System.currentTimeMillis(),
                                                    immediate = true,
                                                )
                                            }
                                            openReader(screenBook)
                                        },
                                        onOpenAudioExports = {
                                            shelfFromSettings = false
                                            shelfTool = LibraryTool.Audio
                                            detail = DetailScreen.ShelfTools
                                        },
                                    ) { setNames(names + it) }
                                }
                            }
                            DetailScreen.Sync -> LanSyncScreen(
                                offlineLibrary.lan, offlineLibrary.books, offlineLibrary.places, fixtureLibrary, offlineLibrary.dictionaries.size,
                            )
                            DetailScreen.Dropbox -> screenState.SaveableStateProvider("dropbox") {
                                DropboxSyncScreen(offlineLibrary.dropbox, offlineLibrary.books, offlineLibrary.dictionaries.size)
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
                            DetailScreen.ShelfTools -> screenState.SaveableStateProvider("shelf/${screenShelfTool.name}") {
                                when (screenShelfTool) {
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
                                        onOpenReader = openReader,
                                        onMarkRead = { imp -> marking = listOf(imp) },
                                    )
                                    LibraryTool.Catalogues -> if (visibleLangFlags.hasCatalogues) {
                                        CataloguesScreen(
                                            offlineLibrary = offlineLibrary,
                                            visibleBooks = visibleLibrary.books,
                                            onOpenBook = openBook,
                                            onOpenJjwxc = if (visibleLangFlags.hasZh) ({ jjwxcOpen = true }) else null,
                                            onOpenGongzicp = if (visibleLangFlags.hasZh) ({ gongzicpOpen = true }) else null,
                                            onOpenMyrics = if (visibleLangFlags.hasZh) ({ myricsOpen = true }) else null,
                                        )
                                    }
                                    LibraryTool.Audio -> BookAudioScreen(
                                        offlineLibrary = offlineLibrary,
                                        onOpenVoiceSettings = { openSettingsPage(SettingsGroup.Voices) },
                                    )
                                }
                            }
                            DetailScreen.SettingsDetail -> renderSettingsDetailPane(screenSettingsGroup)
                            DetailScreen.Updates -> UpdatesScreen(updateToInstall, beforeInstall = offlineLibrary::flushAllLivePlaces)
                            DetailScreen.ComicSeries -> ComicSeriesScreen(offlineLibrary.comics, screenComicSeries.orEmpty(), comicActions) { if (isCurrent) detail = null }
                            DetailScreen.ComicDetails -> ComicDetailsScreen(
                                offlineLibrary.comics, screenComicId.orEmpty(),
                                { offlineLibrary.books.map { it.author } + offlineLibrary.comics.list?.comics.orEmpty().map { it.author } }, { if (isCurrent) back() },
                            )
                            DetailScreen.Reader, DetailScreen.Comic, DetailScreen.ComicWeb, DetailScreen.Bilibili -> Unit
                            null -> when (screenTab) {
                                Destination.Home -> screenState.SaveableStateProvider("tab/home") {
                                Box(Modifier.fillMaxSize()) {
                                    val showMascot = remember { mascotEnabled(context) }
                                    val currentBook = visibleLibrary.books.firstOrNull { it.id !in offlineLibrary.hiddenRecentIds }
                                        ?: visibleLibrary.continuingBook?.takeIf { it.id !in offlineLibrary.hiddenRecentIds }
                                    val sourcePosition = currentBook?.let { offlineLibrary.places[it.id]?.position }
                                    val memoReadBooks = remember(offlineLibrary.vocabVersion, offlineLibrary.shelfSummaries) {
                                        offlineLibrary.readBooksWithLengths()
                                    }
                                    val homeStyleRatings by produceState(emptyMap<String, BookStyleRatingInfo>(), offlineLibrary.statsVersion) {
                                        value = FirstHome.loading { withContext(Dispatchers.IO) { offlineLibrary.loadBookStyleRatingInfos() } }
                                    }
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
                                        readBooks = memoReadBooks,
                                        places = offlineLibrary.places,
                                        hiddenRecentIds = offlineLibrary.hiddenRecentIds,
                                        shelfSummaries = offlineLibrary.shelfSummaries,
                                        measuredCpmByLang = offlineLibrary.measuredCpmByLang,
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
                                        loadDailyTotalsForLang = offlineLibrary::loadDailyTotalsForLang,
                                        defaultLanguage = defaultActiveLang,
                                        loadTodaySummaryForLang = offlineLibrary::loadTodaySummaryForLang,
                                        knownWordCount = wordIds.size,
                                        goalCard = { lang -> GoalHome(offlineLibrary, lang) },
                                        reviewCard = if (review.enabled) ({
                                            LaunchedEffect(review.enabled) {
                                                review.open()
                                                FirstHome.loading { snapshotFlow { review.summary != null || review.problem != null }.first { it } }
                                            }
                                            ReviewHomeCard(
                                                tab = review,
                                                onDecks = { tab = Destination.Review; detail = null },
                                                onStart = {
                                                    tab = Destination.Review
                                                    detail = null
                                                    if ((review.summary?.counts?.all ?: 0) > 0) {
                                                        review.study(io.github.caocaochan.hanstat.readerbridge.ReviewWhat.All)
                                                    }
                                                },
                                            )
                                        }) else null,
                                        comics = offlineLibrary.comics.run {
                                            LaunchedEffect(enabled) { reloadHome() }
                                            home
                                        },
                                        comicCard = { going, modifier ->
                                            val comics = offlineLibrary.comics
                                            HomeComic(going, comics, {
                                                val site = going.bilibili
                                                going.file?.let { openComic(it.id) }
                                                if (site != null && comics.bili.noted) comicActions.bilibili(comics.bili.goOn(site))
                                                else if (site != null) {
                                                    // The user has not read yet what this is.
                                                    comics.web.choose(ComicSection.Bilibili)
                                                    tab = Destination.Comics
                                                }
                                            }, modifier)
                                        },
                                        onProgressDay = { lang, day ->
                                            statsLangName = BookLanguage.languageGroups.firstOrNull { it.dictCode == lang.dictCode }?.name
                                            offlineLibrary.vocabularyHistory = lang to progressDay(day.toLong())
                                        },
                                        bookStyleRatings = homeStyleRatings,
                                        onEditGoal = { openSettingsPage(SettingsGroup.Goals) },
                                        onOpenAnki = { openSettingsPage(SettingsGroup.Anki) },
                                        onOpenVocab = { tab = Destination.Vocabulary },
                                    )
                                    if (showMascot) {
                                        MascotOnHome(Modifier.align(Alignment.BottomEnd).padding(end = 12.dp, bottom = 8.dp))
                                    }
                                }
                                }
                                Destination.Library -> {
                                    val activeBook = selectedBook ?: visibleLibrary.books.firstOrNull()
                                    YeduListDetailLayout(
                                        isExpanded = screenTwoPaneLibrary,
                                        showDetail = screenTwoPaneLibrary && activeBook != null,
                                        listPane = { renderLibraryPane(screenTwoPaneLibrary) },
                                        detailPane = { activeBook?.let { renderBookPane(it) } },
                                        emptyDetailPane = {
                                            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                                Text("Select a book to view its overview.", color = p.muted)
                                            }
                                        },
                                    )
                                }
                                Destination.Comics -> screenState.SaveableStateProvider("comics") {
                                    ComicsScreen(offlineLibrary.comics, comicSearching, { comicSearching = it }, comicActions)
                                }
                                Destination.Review -> Row(Modifier.fillMaxSize().statusBarsPadding()) {
                                    val round = review.round
                                    // Beside each other where there is room.
                                    ReviewScreen(review, openSettings, if (round != null) Modifier.width(400.dp) else Modifier.weight(1f))
                                    if (round != null) {
                                        VerticalDivider(thickness = 1.dp, color = p.border)
                                        ReviewStudyScreen(review, round, readerKeyInput, reviewWays, Modifier.weight(1f))
                                    }
                                }
                                Destination.Vocabulary -> screenState.SaveableStateProvider("vocabulary") {
                                    VocabularyScreen(
                                        offlineLibrary = offlineLibrary,
                                        selectedLang = vocabLang,
                                        onOpenSaved = openSaved,
                                    )
                                }
                                Destination.Stats -> screenState.SaveableStateProvider("stats/${screenStatsPage.name}") {
                                    StatsScreen(
                                        page = screenStatsPage,
                                        active = activeLangCodes,
                                        spoke = { statsLangName = it.name },
                                        go = fromProgress,
                                        passage = openPassage,
                                        onPage = { statsPage = it },
                                        selectedLang = statsLang,
                                        books = visibleLibrary.books,
                                        offlineLibrary = offlineLibrary,
                                        readingGoal = readingGoal,
                                        onOpenBook = openBook,
                                        onOpenReader = openReader,
                                        handleBack = !animatedNavigation,
                                    )
                                }
                                Destination.Settings -> {
                                    if (!animatedNavigation) {
                                        BackHandler(settingsAbove, leaveSettings)
                                    }
                                    YeduListDetailLayout(
                                        isExpanded = screenTwoPaneSettings,
                                        showDetail = screenTwoPaneSettings,
                                        listPane = { screenState.SaveableStateProvider("tab/settings") { renderSettingsListPane(screenTwoPaneSettings) } },
                                        detailPane = { renderSettingsDetailPane(settingsGroup) },
                                        emptyDetailPane = {},
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    }
    }
    if (!animatedNavigation || screenTransitionController == null) {
        renderScreen(currentScreen, true)
    } else {
        ScreenTransitionHost(
            targetScreen = currentScreen,
            controller = screenTransitionController,
            classify = { from, to -> classifyScreenTransition(from, to, settingsAbove) },
            backdropColor = p.base,
            cardOutlineColor = p.border,
        ) { screen, isCurrent ->
            renderScreen(screen, isCurrent)
        }
    }
    if (review.enabled) {
        DeckScreen(review, review.decks)
        CardTypographyEditorOverlay(review)
        CardBringScreen(review, review.bringer)
    }
    review.maker.editor?.let { CardEditScreen(it) }
    offlineLibrary.bookEditor?.let { EditBookScreen(it) }
    offlineLibrary.comics.coverEditor?.let { ComicCoverScreen(it) }
    review.maker.question?.let { GoesSheet(it) }
    val activeReminder = offlineLibrary.breakReminders.active
    BreakReminderOverlay(
        controller = offlineLibrary.breakReminders,
        catId = offlineLibrary.trackerSettings.remindCat,
        modifier = Modifier.align(
            if (activeReminder?.withMascot == true && !BuildConfig.EREADER_BUILD) {
                Alignment.BottomEnd
            } else {
                Alignment.BottomCenter
            },
        ),
    )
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
    if (gongzicpOpen) {
        GongzicpFlow(
            offlineLibrary = offlineLibrary,
            onDismiss = { gongzicpOpen = false },
            onOpenBook = { id ->
                tab = Destination.Library
                bookParent = null
                bookId = id
                detail = DetailScreen.Book
            },
        )
    }
    if (myricsOpen) {
        MyricsFlow(
            offlineLibrary = offlineLibrary,
            onDismiss = { myricsOpen = false },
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
        BookOptionsDialog(
            file.filename, file.format, null, offlineLibrary::add, offlineLibrary::cancelImport,
            onComic = if (file.comic) offlineLibrary::importAsComic else null,
        )
    }
    offlineLibrary.comicToCopy?.let { comic ->
        if (offlineLibrary.working == null) {
            val size = if (comic.bytes > 0) " (${android.text.format.Formatter.formatShortFileSize(androidx.compose.ui.platform.LocalContext.current, comic.bytes)})" else ""
            AlertDialog(
                onDismissRequest = { offlineLibrary.answerComicCopy(false) },
                title = { Text("Copy this comic?") },
                text = { Text("夜读 cannot open “${comic.name}” again where it is. It can keep a copy$size instead.") },
                confirmButton = { TextButton({ offlineLibrary.answerComicCopy(true) }) { Text("Copy") } },
                dismissButton = { TextButton({ offlineLibrary.answerComicCopy(false) }) { Text("Cancel") } },
            )
        }
    }
    if (offlineLibrary.working == null) ReplaceFileDialog(offlineLibrary)
    offlineLibrary.pendingImportConflict?.takeIf { offlineLibrary.replacement == null }?.let { conflict ->
        AlertDialog(
            onDismissRequest = offlineLibrary::resolveImportConflictSkip,
            title = { Text("Book already in library") },
            text = {
                Text(
                    "“${conflict.existingBook.title}” is already on your shelf (${conflict.existingBook.format.name}). Replace its file with the new one and keep your place, reading stats, notes, read mark and custom fields, or keep both.",
                )
            },
            confirmButton = {
                androidx.compose.material3.Button(onClick = offlineLibrary::resolveImportConflictReplace) {
                    Text("Replace…")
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
    ReviewPrepareSheet(review)
    ReviewControlsSheet(review, readerKeyInput)
    // The summary of the session says it itself, and the page being read is left alone.
    offlineLibrary.achievement?.takeIf { activeSessionSummary == null && detail != DetailScreen.Reader }
        ?.let { AchievementNote(it) { offlineLibrary.achievement = null } }
    activeSessionSummary?.let { summary ->
        val summaryBook = visibleLibrary.books.firstOrNull { it.id == summary.bookId }
        ReadingSessionSummaryDialog(
            model = summary,
            book = summaryBook,
            onDismiss = { activeSessionSummary = null; offlineLibrary.achievement = null },
            achievement = offlineLibrary.achievement,
            onWords = summaryBook?.imported?.let { {
                activeSessionSummary = null
                offlineLibrary.vocabularyHistory = summary.language to progressStart(null, "tab" to "Transfer", "book" to summary.bookId)
            } },
            onRemove = if (summary.isPastSession && summary.sessionIds.isNotEmpty()) {
                {
                    pendingRemoveSession = RemoveSessionConfirmModel(
                        sessionIds = summary.sessionIds,
                        bookTitle = summary.bookTitle,
                        language = summary.language,
                        dateLabel = formatSessionDateRange(summary.startSecs, summary.endSecs),
                        durationSeconds = summary.effectiveSeconds,
                        chars = summary.effectiveChars.toLong(),
                        segmentCount = summary.segmentCount.coerceAtLeast(summary.sessionIds.size).coerceAtLeast(1),
                        sessionMergeGapMinutes = summary.sessionMergeGapMinutes,
                    )
                }
            } else null,
            onResumeReading = if (summary.canResumeReader && detail == DetailScreen.Reader) {
                {
                    activeSessionSummary = null
                    resumeTrackingNonce++
                }
            } else null,
        )
    }
    pendingRemoveSession?.let { target ->
        RemoveSessionConfirmDialog(
            model = target,
            syncActive = offlineLibrary.isSyncActive,
            onDismiss = { pendingRemoveSession = null },
            onConfirm = {
                pendingRemoveSession = null
                if (activeSessionSummary?.sessionIds?.any { it in target.sessionIds } == true) {
                    activeSessionSummary = null
                }
                summaryScope.launch {
                    val removed = offlineLibrary.removePastSessions(target.sessionIds)
                    val msg = if (removed <= 1) "Reading session removed" else "$removed reading sessions removed"
                    snackbarHostState.showSnackbar(msg, duration = SnackbarDuration.Short)
                }
            },
        )
    }
}

internal fun lastReadBookToResume(
    books: List<LibraryBook>,
    places: Map<String, ImportedPlace>,
    hiddenRecentIds: Set<String> = emptySet(),
): LibraryBook? {
    val byId = books.associateBy { it.id }
    return places.entries
        .asSequence()
        .filter { (id, place) -> id !in hiddenRecentIds && place.openedAt > 0L }
        .sortedByDescending { it.value.openedAt }
        .mapNotNull { byId[it.key] }
        .firstOrNull()
}

@Composable
private fun HomeEditorialHeader() {
    val p = LocalYedu.current
    val greeting = remember {
        when (LocalTime.now().hour) {
            in 0..4 -> "Late-night reading"
            in 5..11 -> "Good morning"
            in 12..17 -> "Good afternoon"
            else -> "Good evening"
        }
    }
    val dateLine = remember {
        LocalDate.now().format(DateTimeFormatter.ofPattern("EEEE, d MMMM"))
    }
    val season = LocalSeason.current
    Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
        Text(
            greeting,
            style = MaterialTheme.typography.titleLarge,
            color = p.text,
            modifier = Modifier.semantics { heading() },
        )
        Text(
            buildAnnotatedString {
                append(dateLine)
                append(" · ")
                if (season == null) append("夜读")
                else withStyle(SpanStyle(color = p.accent, fontWeight = FontWeight.Medium)) { append(season.greeting) }
            },
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
    }
}
