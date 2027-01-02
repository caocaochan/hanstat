package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.foundation.background
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.zIndex
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

internal enum class SettingsGroup(val title: String, val detail: String) {
    EInk("E-Ink display & controls", "Monochrome theme, tap zones, hardware keys and full refresh"),
    Reader(
        "Reader",
        if (BuildConfig.EREADER_BUILD) "Default text size, layout and fullscreen controls"
        else "Default text size, layout, page colours and fullscreen controls",
    ),
    Dictionary("Dictionaries", "Import, enable and order Yomitan dictionaries"),
    Goals("Reading goal & speed", "Daily goals, reading speed, listening and timer"),
    Mascot("Mascot", "Design, switching at random and night look"),
    Analysis(
        "Analysis options",
        if (BuildConfig.EREADER_BUILD) "Coverage and word matching rules"
        else "Coverage, matching rules and language models",
    ),
    Anki("Anki", "AnkiDroid status sync, decks and card templates"),
    Comics("Comics (Experimental)", "Read comics and look up words in the pictures"),
    Review("Review (Experimental)", "Flashcards that come back just before you would forget them"),
    Voices("Read-aloud voices", "Azure Speech, offline .hbook, and device TTS"),
    Storage("Storage & models", "Manage models, disk usage and caches"),
    Shortcuts("Shortcuts", "Reader keyboard controls"),
    HowAnalysisWorks("How analysis works", "Segmentation, coverage, difficulty bands and reading speed"),
    SystemInfo("System info & crash log", "App version, device diagnostics and crash log"),
}

@Composable
internal fun SettingsDetail(
    group: SettingsGroup,
    offlineLibrary: OfflineLibraryModel,
    activeLangCodes: Set<String> = emptySet(),
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
    defaultVertical: Boolean,
    onDefaultVertical: (Boolean) -> Unit,
    goal: Int,
    onGoal: (Int) -> Unit,
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(dailyGoalMinutes = goal),
    onUpdateTrackerSettings: ((ReadingTrackerSettings) -> ReadingTrackerSettings) -> Unit = {},
    loadLanguageTotals: suspend (BookLanguage) -> LanguageReadingTotals = { LanguageReadingTotals() },
    onResetAllStats: () -> Unit = {},
    syncActive: Boolean = false,
    shortcuts: ReaderKeymap,
    onShortcuts: (ReaderKeymap) -> Unit,
    dictionaries: List<InstalledDictionary>,
    onImportDictionary: () -> Unit,
    onToggleDictionary: (String, Boolean) -> Unit,
    onMoveDictionary: (String, Int) -> Unit,
    onSetDictionaryLanguage: (String, String?) -> Unit = { _, _ -> },
    onRemoveDictionary: (String, Boolean) -> Unit,
    installingDefaultDictId: String? = null,
    defaultDictProgress: Float? = null,
    defaultDictError: String? = null,
    onInstallDefaultDictionary: (DefaultDictionarySpec) -> Unit = {},
    dictUpdates: Map<String, DictionaryUpdateInfo> = emptyMap(),
    checkingDictUpdates: Boolean = false,
    dictUpdateStatus: String? = null,
    dictAutoCheckUpdates: Boolean = false,
    onSetDictAutoCheckUpdates: (Boolean) -> Unit = {},
    onCheckDictUpdates: () -> Unit = {},
    onApplyDictUpdate: (InstalledDictionary, DictionaryUpdateInfo) -> Unit = { _, _ -> },
    popupSettings: PopupSettings,
    onUpdatePopupSettings: ((PopupSettings) -> PopupSettings) -> Unit,
    readAloudConfig: ReadAloudConfig,
    azureVoices: List<AzureVoiceInfo>,
    onUpdateReadAloud: ((ReadAloudConfig) -> ReadAloudConfig) -> Unit,
    onFetchAzureVoices: suspend () -> Result<Int>,
    ltpState: LtpModelState,
    ltpSizeBytes: Long,
    onDownloadLtp: () -> Unit,
    kiwiState: LtpModelState,
    kiwiSizeBytes: Long,
    kiwiUnpackedBytes: Long,
    onDownloadKiwi: () -> Unit,
    onRemoveLtp: () -> Unit = {},
    onRemoveKiwi: () -> Unit = {},
    sudachiState: LtpModelState = LtpModelState.Missing,
    sudachiSizeBytes: Long = 0L,
    sudachiUnpackedBytes: Long = 0L,
    onDownloadSudachi: () -> Unit = {},
    onRemoveSudachi: () -> Unit = {},
    skipHapax: Boolean = false,
    onSkipHapax: (Boolean) -> Unit = {},
    preferJieba: Boolean = false,
    onPreferJieba: (Boolean) -> Unit = {},
    loadStorageUsage: suspend () -> StorageUsageSnapshot = { StorageUsageSnapshot() },
    onClearAnalysisCache: suspend () -> Int = { 0 },
    onClearAudioCache: suspend () -> Int = { 0 },
    einkSettings: EInkSettings = LocalEInkSettings.current,
    onUpdateEInkSettings: ((EInkSettings) -> EInkSettings) -> Unit = {},
    onDefaultsChanged: () -> Unit = {},
) {
    val testRefresh = remember { EInkRefreshState() }
    val hostView = androidx.compose.ui.platform.LocalView.current
    androidx.compose.foundation.layout.Box(androidx.compose.ui.Modifier.fillMaxWidth()) {
    PreviewPanel {
        when (group) {
            SettingsGroup.EInk -> EInkSettingsScreen(
                settings = einkSettings,
                onUpdate = onUpdateEInkSettings,
                onTestFullRefresh = { testRefresh.triggerFullRefresh(einkSettings, hostView) },
            )
            SettingsGroup.Reader -> ReaderDefaultSettings(
                onDefaultVertical, tapToToggle, onTapToToggle, onDefaultsChanged,
            )
            SettingsGroup.Mascot -> {
                val prefs = androidx.compose.ui.platform.LocalContext.current.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
                var mascot by rememberSaveable { mutableStateOf(prefs.getBoolean("mascot", true)) }
                AnalysisCheckRow("Show him on Home", "Tap him for a line", mascot) {
                    mascot = it
                    prefs.edit().putBoolean("mascot", it).apply()
                    offlineLibrary.mascotSettingsChanged()
                }
                if (mascot) MascotSettings(prefs, offlineLibrary::mascotSettingsChanged)
            }
            SettingsGroup.Dictionary -> {
                PageSection("Dictionaries") { DictionarySettings(
                    dictionaries = dictionaries,
                    collapsedDictIds = popupSettings.collapsedDictIds,
                    onImport = onImportDictionary,
                    onToggle = onToggleDictionary,
                    onToggleCollapsed = { id, collapsed ->
                        onUpdatePopupSettings { current ->
                            val next = if (collapsed) current.collapsedDictIds + id else current.collapsedDictIds - id
                            current.copy(collapsedDictIds = next)
                        }
                    },
                    onMove = onMoveDictionary,
                    onSetLanguage = onSetDictionaryLanguage,
                    onRemove = onRemoveDictionary,
                    installingDefaultDictId = installingDefaultDictId,
                    defaultDictProgress = defaultDictProgress,
                    defaultDictError = defaultDictError,
                    onInstallDefault = onInstallDefaultDictionary,
                    dictUpdates = dictUpdates,
                    checkingDictUpdates = checkingDictUpdates,
                    dictUpdateStatus = dictUpdateStatus,
                    autoCheckUpdates = dictAutoCheckUpdates,
                    onSetAutoCheckUpdates = onSetDictAutoCheckUpdates,
                    onCheckUpdates = onCheckDictUpdates,
                    onApplyUpdate = onApplyDictUpdate,
                    onUpdateAll = offlineLibrary::updateAllDictionaries,
                    onImportCollection = { uri -> offlineLibrary.importDictionaryCollection(uri) },
                    activeLangCodes = activeLangCodes,
                ) }
                PageSection("Popup") { PopupDictionarySettingsSection(
                    settings = popupSettings,
                    dictionaries = dictionaries,
                    onUpdate = onUpdatePopupSettings,
                ) }
            }
            SettingsGroup.Goals -> {
                val reminderCtx = LocalContext.current
                ReadingGoalAndSpeedSettings(
                    onGoal = onGoal,
                    settings = trackerSettings,
                    onUpdate = onUpdateTrackerSettings,
                    loadLanguageTotals = loadLanguageTotals,
                    onResetAllStats = onResetAllStats,
                    syncActive = syncActive,
                    onTryReminder = { offlineLibrary.breakReminders.preview(reminderCtx, trackerSettings) },
                )
            }
            SettingsGroup.Analysis -> AnalysisSettings(
                state = ltpState,
                sizeBytes = ltpSizeBytes,
                onDownload = onDownloadLtp,
                kiwiState = kiwiState,
                kiwiSizeBytes = kiwiSizeBytes,
                kiwiUnpackedBytes = kiwiUnpackedBytes,
                kiwiUnsupportedReason = offlineLibrary.kiwiStore.unsupportedReason(),
                onDownloadKiwi = onDownloadKiwi,
                sudachiState = sudachiState,
                sudachiSizeBytes = sudachiSizeBytes,
                sudachiUnpackedBytes = sudachiUnpackedBytes,
                onDownloadSudachi = onDownloadSudachi,
                skipHapax = skipHapax,
                onSkipHapax = onSkipHapax,
                preferJieba = preferJieba,
                onPreferJieba = onPreferJieba,
                matchScriptVariants = offlineLibrary.vocabulary.matchScriptVariants,
                matchWordForms = offlineLibrary.vocabulary.matchWordForms,
                onSetMatchingRules = offlineLibrary::setMatchingRules,
            )
            SettingsGroup.Anki -> AnkiSettingsScreen(
                offlineLibrary = offlineLibrary,
                activeLangCodes = activeLangCodes,
            )
            SettingsGroup.Voices -> VoiceSettingsScreen(
                config = readAloudConfig,
                voices = azureVoices,
                onUpdate = onUpdateReadAloud,
                onFetchVoices = onFetchAzureVoices,
            )
            SettingsGroup.Comics -> ComicSettings(offlineLibrary)
            SettingsGroup.Review -> ReviewSettings(offlineLibrary.review)
            SettingsGroup.Storage -> StorageAndModelsSettings(
                offlineLibrary = offlineLibrary,
                ltpState = ltpState,
                ltpSizeBytes = ltpSizeBytes,
                onDownloadLtp = onDownloadLtp,
                onRemoveLtp = onRemoveLtp,
                kiwiState = kiwiState,
                kiwiSizeBytes = kiwiSizeBytes,
                kiwiUnpackedBytes = kiwiUnpackedBytes,
                onDownloadKiwi = onDownloadKiwi,
                onRemoveKiwi = onRemoveKiwi,
                sudachiState = sudachiState,
                sudachiSizeBytes = sudachiSizeBytes,
                sudachiUnpackedBytes = sudachiUnpackedBytes,
                onDownloadSudachi = onDownloadSudachi,
                onRemoveSudachi = onRemoveSudachi,
                loadStorageUsage = loadStorageUsage,
                onClearAnalysisCache = onClearAnalysisCache,
                onClearAudioCache = onClearAudioCache,
            )
            SettingsGroup.Shortcuts -> ReaderShortcutSettings(shortcuts, onShortcuts)
            SettingsGroup.HowAnalysisWorks -> HowAnalysisWorksScreen()
            SettingsGroup.SystemInfo -> SystemInfoScreen(
                ltpState = ltpState,
                kiwiState = kiwiState,
                kiwiUnsupportedReason = offlineLibrary.kiwiStore.unsupportedReason(),
                totalRamBytes = offlineLibrary.kiwiStore.totalRamBytes,
                sudachiState = sudachiState,
            )
        }
    }
    EInkFullRefreshOverlay(testRefresh.flashNonce)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ReaderDefaultSettings(
    onDefaultVertical: (Boolean) -> Unit,
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
    onDefaultsChanged: () -> Unit,
) {
    val context = LocalContext.current
    val store = remember(context) { ReaderDefaultsStore(context) }
    var display by remember(store) { mutableStateOf(store.get()) }
    var colours by rememberSaveable { mutableStateOf(false) }
    var fonts by rememberSaveable { mutableStateOf(false) }
    ReadingAppearancePanel(
        layout = display.layout,
        onLayout = {
            display = display.copy(layout = it)
            store.saveLayout(it)
            onDefaultVertical(it.vertical)
            onDefaultsChanged()
        },
        theme = display.theme,
        onTheme = { colours = true },
        tapToToggle = tapToToggle,
        onTapToToggle = onTapToToggle,
        title = "Default reading appearance",
        onFonts = { fonts = true },
        presets = {
            val onApplyPreset: (ReaderPreset, List<String>) -> Unit = { preset, _ ->
                val (next, _) = applyPresetToAndroidDisplay(context, preset, display, applyFonts = false)
                display = next
                store.saveLayout(next.layout)
                store.saveTheme(next)
                onDefaultVertical(next.layout.vertical)
                onDefaultsChanged()
            }
            if (BuildConfig.EREADER_BUILD) {
                EInkPresetsContent(
                    display = display,
                    language = null,
                    bookId = null,
                    onApplyGlobal = onApplyPreset,
                )
            } else {
                ReaderPresetsStrip(
                    display = display,
                    language = null,
                    bookId = null,
                    onApplyGlobal = onApplyPreset,
                )
            }
        },
    )
    if (fonts) {
        YeduSheet(
            close = { fonts = false },
            einkShare = 1f,
            einkTitle = "Fonts",
            color = LocalYedu.current.base,
            whole = true,
        ) {
            PagedColumn(
                modifier = Modifier.fillMaxWidth().imePadding(),
                inner = Modifier.padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                ReaderFontPanel(
                    display.layout,
                    onLayout = {
                        display = display.copy(layout = it)
                        store.saveLayout(it)
                        onDefaultsChanged()
                    },
                    language = null,
                    onBack = { fonts = false },
                )
            }
        }
    }
    if (!BuildConfig.EREADER_BUILD && colours) {
        YeduSheet(
            close = { colours = false },
            color = LocalYedu.current.base,
            whole = true,
        ) {
            PagedColumn(
                modifier = Modifier.fillMaxWidth().imePadding(),
                inner = Modifier.padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                val themePreviewSample = when (defaultVisibleLanguage(LocalVisibleLangCodes.current)) {
                    BookLanguage.Korean -> "밤이 깊었는데도 한 페이지만 더 읽고 싶었다."
                    BookLanguage.Japanese -> "夜が更けても、もう一頁だけ読みたかった。"
                    BookLanguage.German -> "Die Nacht war tief, doch sie wollte noch eine Seite lesen."
                    BookLanguage.French -> "La nuit était avancée, mais elle voulait lire encore une page."
                    BookLanguage.Spanish -> "La noche era profunda, pero quería leer una página más."
                    BookLanguage.Indonesian -> "Malam sudah larut, namun ia ingin membaca satu halaman lagi."
                    BookLanguage.English -> "The night was late, yet she wanted to read one more page."
                    else -> "夜深了，還想再讀一頁。"
                }
                ReaderThemePanel(
                    display.theme, display.paper, display.ink, themePreviewSample,
                    onTheme = {
                        display = display.copy(theme = it)
                        store.saveTheme(display)
                        onDefaultsChanged()
                    },
                    onColors = { paper, ink ->
                        display = display.copy(theme = ReaderTheme.Custom, paper = paper, ink = ink)
                        store.saveTheme(display)
                        onDefaultsChanged()
                    },
                    onBack = { colours = false },
                    customColors = display.customColors,
                    onCustomColors = { custom ->
                        display = display.copy(theme = ReaderTheme.Custom, paper = custom.page, ink = custom.ink, customColors = custom)
                        store.saveTheme(display)
                        onDefaultsChanged()
                    },
                )
            }
        }
    }
}

@Composable
private fun ReadingGoalAndSpeedSettings(
    onGoal: (Int) -> Unit,
    settings: ReadingTrackerSettings,
    onUpdate: ((ReadingTrackerSettings) -> ReadingTrackerSettings) -> Unit,
    loadLanguageTotals: suspend (BookLanguage) -> LanguageReadingTotals,
    onResetAllStats: () -> Unit,
    syncActive: Boolean = false,
    onTryReminder: () -> Unit = {},
) {
    val p = LocalYedu.current
    val nf = remember { java.text.NumberFormat.getIntegerInstance() }
    val prefs = LocalContext.current.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
    var customMinText by rememberSaveable(settings.dailyGoalMinutes) { mutableStateOf(settings.dailyGoalMinutes.toString()) }
    var customCharText by rememberSaveable(settings.dailyGoalChars) { mutableStateOf(settings.dailyGoalChars.toString()) }
    var zhCpmText by rememberSaveable(settings.manualChineseCpm) { mutableStateOf(if (settings.manualChineseCpm > 0) settings.manualChineseCpm.toString() else "") }
    var koCpmText by rememberSaveable(settings.manualKoreanCpm) { mutableStateOf(if (settings.manualKoreanCpm > 0) settings.manualKoreanCpm.toString() else "") }
    var jaCpmText by rememberSaveable(settings.manualJapaneseCpm) { mutableStateOf(if (settings.manualJapaneseCpm > 0) settings.manualJapaneseCpm.toString() else "") }
    var enWpmText by rememberSaveable(settings.manualEnglishWpm) { mutableStateOf(if (settings.manualEnglishWpm > 0) settings.manualEnglishWpm.toString() else "") }
    var deWpmText by rememberSaveable(settings.manualGermanWpm) { mutableStateOf(if (settings.manualGermanWpm > 0) settings.manualGermanWpm.toString() else "") }
    var frWpmText by rememberSaveable(settings.manualFrenchWpm) { mutableStateOf(if (settings.manualFrenchWpm > 0) settings.manualFrenchWpm.toString() else "") }
    var esWpmText by rememberSaveable(settings.manualSpanishWpm) { mutableStateOf(if (settings.manualSpanishWpm > 0) settings.manualSpanishWpm.toString() else "") }
    var idWpmText by rememberSaveable(settings.manualIndonesianWpm) { mutableStateOf(if (settings.manualIndonesianWpm > 0) settings.manualIndonesianWpm.toString() else "") }
    var confirmReset by rememberSaveable { mutableStateOf(false) }

    val visCodes = LocalVisibleLangCodes.current
    val visibleSpeedLangs = remember(visCodes) {
        visibleBookLanguages(visCodes, emptyList(), BookLanguage.languageGroups)
    }
    var measuredByLang by remember { mutableStateOf<Map<String, Int?>>(emptyMap()) }
    LaunchedEffect(settings.speedAudio, settings.dayStartHour, visibleSpeedLangs) {
        measuredByLang = visibleSpeedLangs.associate { lang ->
            lang.dictCode to loadLanguageTotals(lang).measuredCpm30d
        }
    }

    SectionHeading("Daily reading goal")
    val minutePresets = listOf(0, 15, 25, 30, 45, 60)
    ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        minutePresets.forEach { m ->
            FilterChip(
                selected = settings.dailyGoalMinutes == m,
                onClick = {
                    onGoal(m)
                    onUpdate { it.copy(dailyGoalMinutes = m) }
                },
                label = { Text(if (m == 0) "Off" else "$m min", maxLines = 1) },
            )
        }
    }
    OutlinedTextField(
        value = customMinText,
        onValueChange = { raw ->
            customMinText = raw.filter(Char::isDigit).take(3)
            val parsed = customMinText.toIntOrNull()?.coerceIn(0, 600)
            if (parsed != null) {
                onGoal(parsed)
                onUpdate { it.copy(dailyGoalMinutes = parsed) }
            }
        },
        label = { Text("Minutes per day (0 = off, up to 600)") },
        singleLine = true,
        modifier = Modifier.fillMaxWidth(),
    )

    val charPresets = listOf(0, 2000, 5000, 10000, 20000)
    ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        charPresets.forEach { c ->
            FilterChip(
                selected = settings.dailyGoalChars == c,
                onClick = { onUpdate { it.copy(dailyGoalChars = c) } },
                label = { Text(if (c == 0) "Chars: Off" else "${nf.format(c)} ch", maxLines = 1) },
            )
        }
    }
    OutlinedTextField(
        value = customCharText,
        onValueChange = { raw ->
            customCharText = raw.filter(Char::isDigit).take(6)
            val parsed = customCharText.toIntOrNull()?.coerceIn(0, 200_000)
            if (parsed != null) onUpdate { it.copy(dailyGoalChars = parsed) }
        },
        label = { Text("Characters, syllables or words per day (0 = off)") },
        singleLine = true,
        modifier = Modifier.fillMaxWidth(),
    )

    var goalSound by rememberSaveable { mutableStateOf(prefs.getBoolean("goal_sound", true)) }
    AnalysisCheckRow("Play a sound when the goal is met", "While reading, once a day", goalSound) {
        goalSound = it
        prefs.edit().putBoolean("goal_sound", it).apply()
    }
    if (!BuildConfig.EREADER_BUILD) {
        var goalGlow by rememberSaveable { mutableStateOf(prefs.getBoolean("goal_glow", true)) }
        AnalysisCheckRow("Glow round the screen when it's met", "A rainbow round the edge for a few seconds", goalGlow) {
            goalGlow = it
            prefs.edit().putBoolean("goal_glow", it).apply()
        }
    }
    if (goalSound) GoalClipSettings()

    SectionHeading("Reading speed & listening")
    AnalysisCheckRow(
        "Include read aloud in reading speed",
        "Each sentence read aloud to its end adds its characters and audio length at playback speed. Sentences are kept either way so turning this on later uses them.",
        settings.speedAudio,
    ) { on -> onUpdate { it.copy(speedAudio = on) } }
    AnalysisCheckRow(
        "Count listening (read aloud) as reading time",
        "Include Read Aloud time toward your daily goal, streaks, and reading totals",
        settings.goalListening,
    ) { on -> onUpdate { it.copy(goalListening = on) } }

    val measuredSummary = visibleSpeedLangs.mapNotNull { lang ->
        val speed = measuredByLang[lang.dictCode]
        if (speed != null) "${lang.groupLabel}: ${nf.format(speed)} ${lang.speedUnitShort}" else null
    }.ifEmpty { listOf("not enough data yet") }.joinToString(" · ")
    Text(
        "30-day measured speed · $measuredSummary",
        style = MaterialTheme.typography.bodySmall,
        color = p.muted,
    )
    visibleSpeedLangs.chunked(2).forEach { pair ->
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            pair.forEach { lang ->
                val (labelText, curVal, setVal) = when (lang.dictCode) {
                    "zh" -> Triple("Chinese ch/min (auto)", zhCpmText) { raw: String ->
                        zhCpmText = raw
                        onUpdate { it.copy(manualChineseCpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    "ko" -> Triple("Korean syl/min (auto)", koCpmText) { raw: String ->
                        koCpmText = raw
                        onUpdate { it.copy(manualKoreanCpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    "ja" -> Triple("Japanese ch/min (auto)", jaCpmText) { raw: String ->
                        jaCpmText = raw
                        onUpdate { it.copy(manualJapaneseCpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    "en" -> Triple("English wpm (auto)", enWpmText) { raw: String ->
                        enWpmText = raw
                        onUpdate { it.copy(manualEnglishWpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    "de" -> Triple("German wpm (auto)", deWpmText) { raw: String ->
                        deWpmText = raw
                        onUpdate { it.copy(manualGermanWpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    "fr" -> Triple("French wpm (auto)", frWpmText) { raw: String ->
                        frWpmText = raw
                        onUpdate { it.copy(manualFrenchWpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    "es" -> Triple("Spanish wpm (auto)", esWpmText) { raw: String ->
                        esWpmText = raw
                        onUpdate { it.copy(manualSpanishWpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                    else -> Triple("Indonesian wpm (auto)", idWpmText) { raw: String ->
                        idWpmText = raw
                        onUpdate { it.copy(manualIndonesianWpm = raw.toIntOrNull()?.coerceIn(0, 5_000) ?: 0) }
                    }
                }
                OutlinedTextField(
                    value = curVal,
                    onValueChange = { raw -> setVal(raw.filter(Char::isDigit).take(4)) },
                    label = { Text(labelText) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
            }
            if (pair.size == 1) Spacer(Modifier.weight(1f))
        }
    }

    SectionHeading("Timer & day boundary")
    AnalysisCheckRow(
        "Start timer when a book opens",
        "Turn off to start and pause reading time manually",
        settings.autoStartTimer,
    ) { on -> onUpdate { it.copy(autoStartTimer = on) } }

    AnalysisCheckRow(
        "Reading session summary popup",
        "Show a summary card when you stop tracking or leave the reader after more than 5 minutes",
        settings.sessionSummaryPopup,
    ) { on -> onUpdate { it.copy(sessionSummaryPopup = on) } }

    val mergeEnabled = settings.sessionMergeGapMinutes > 0
    AnalysisCheckRow(
        "Merge nearby reading sessions",
        if (mergeEnabled) {
            "Combine consecutive sessions of the same book when the gap is shorter than the limit below"
        } else {
            "Off — show every reading session separately"
        },
        mergeEnabled,
    ) { on ->
        onUpdate { it.copy(sessionMergeGapMinutes = if (on) 15 else 0) }
    }
    if (mergeEnabled) {
        var mergeDraft by remember(settings.sessionMergeGapMinutes) {
            mutableFloatStateOf(settings.sessionMergeGapMinutes.coerceIn(1, 120).toFloat())
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("Maximum gap", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
            Text("${mergeDraft.roundToInt()} min", color = p.accentText, style = MaterialTheme.typography.labelLarge)
        }
        YeduSlider(
            state = rememberSyncedSliderState(mergeDraft, 1f..120f),
            onValueChange = { mergeDraft = it.roundToInt().coerceIn(1, 120).toFloat() },
            onValueChangeFinished = {
                onUpdate { it.copy(sessionMergeGapMinutes = mergeDraft.roundToInt().coerceIn(1, 120)) }
            },
        )
    }

    val idleEnabled = settings.idleMinutes > 0
    AnalysisCheckRow(
        "Pause after no input",
        if (idleEnabled) {
            "Automatically pause reading time after inactivity"
        } else {
            "Off — timer keeps running until you pause or leave the reader"
        },
        idleEnabled,
    ) { on ->
        onUpdate { it.copy(idleMinutes = if (on) 10 else 0) }
    }
    if (idleEnabled) {
        var idleDraft by remember(settings.idleMinutes) {
            mutableFloatStateOf(settings.idleMinutes.coerceIn(1, 60).toFloat())
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("Idle timeout", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
            Text("${idleDraft.roundToInt()} min", color = p.accentText, style = MaterialTheme.typography.labelLarge)
        }
        YeduSlider(
            state = rememberSyncedSliderState(idleDraft, 1f..60f),
            onValueChange = { idleDraft = it.roundToInt().coerceIn(1, 60).toFloat() },
            onValueChangeFinished = { onUpdate { it.copy(idleMinutes = idleDraft.roundToInt().coerceIn(1, 60)) } },
        )
    }

    var dayStartDraft by remember(settings.dayStartHour) { mutableFloatStateOf(settings.dayStartHour.coerceIn(0, 23).toFloat()) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("New reading day starts at", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
        Text("%02d:00".format(dayStartDraft.roundToInt()), color = p.accentText, style = MaterialTheme.typography.labelLarge)
    }
    YeduSlider(
        state = rememberSyncedSliderState(dayStartDraft, 0f..23f, steps = 22),
        onValueChange = { dayStartDraft = it.roundToInt().coerceIn(0, 23).toFloat() },
        onValueChangeFinished = { onUpdate { it.copy(dayStartHour = dayStartDraft.roundToInt().coerceIn(0, 23)) } },
    )

    val weekStartNames = listOf("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")
    val activeWeekStart = settings.weekStartDay.coerceIn(0, 6)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Week starts on", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
        Text(weekStartNames[activeWeekStart], color = p.accentText, style = MaterialTheme.typography.labelLarge)
    }
    Text(
        "First day of the week across statistics, calendars, and weekly views.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    YeduKeyedDropdown(
        label = "Week starts on",
        items = weekStartNames.mapIndexed { idx, name -> idx to name },
        selectedKey = activeWeekStart,
        onSelect = { idx -> onUpdate { it.copy(weekStartDay = idx) } },
    )

    BreakRemindersSettingsSection(
        settings = settings,
        onUpdate = onUpdate,
        onTryIt = onTryReminder,
    )

    SectionHeading("Data management")
    TextButton(onClick = { confirmReset = true }) {
        Text("Reset all reading stats", color = p.red)
    }
    if (confirmReset) {
        AlertDialog(
            onDismissRequest = { confirmReset = false },
            title = { Text("Reset all reading stats?") },
            text = {
                Text(
                    buildString {
                        append("Clears all recorded reading sessions, streaks, listening time, and speed history")
                        if (syncActive) append(" across synced devices") else append(" on this device")
                        append(". Books and vocabulary are kept.")
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmReset = false
                    onResetAllStats()
                }) { Text("Reset", color = p.red) }
            },
            dismissButton = {
                TextButton(onClick = { confirmReset = false }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun GoalClipSettings() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val store = remember(context) { GoalClipStore(context) }
    val sound = remember(context) { GoalSound(context) }
    DisposableEffect(sound) { onDispose { sound.stop() } }
    var custom by remember { mutableStateOf(store.hasCustom) }
    var confirmReset by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }

    fun changeClip(change: suspend () -> Unit) {
        sound.stop()
        busy = true
        error = null
        scope.launch {
            try {
                custom = withContext(Dispatchers.IO) {
                    change()
                    store.hasCustom
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                error = bookError(failure)
            } finally {
                busy = false
            }
        }
    }

    val pickClip = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) changeClip {
            context.contentResolver.openInputStream(uri)?.use { store.install(it) }
                ?: throw IOException("Could not open the sound file.")
        }
    }
    SectionHeading("Goal sound")
    Text(if (custom) "Custom sound selected" else "Built-in cheer", color = LocalYedu.current.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(enabled = !busy, onClick = {
            try {
                pickClip.launch(arrayOf("audio/*", "application/ogg"))
            } catch (_: ActivityNotFoundException) {
                error = "No Android file picker is available."
            }
        }) { Text("Choose audio") }
        TextButton(onClick = { sound.play() }, enabled = !busy) {
            val soundTint = if (!busy) LocalYedu.current.accentText else LocalYedu.current.muted.copy(alpha = 0.45f)
            Symbol(Glyph.Sound, soundTint, 16)
            Spacer(Modifier.width(6.dp))
            Text("Preview sound")
        }
        if (custom) {
            TextButton(onClick = {
                scope.launch {
                    if (withContext(Dispatchers.IO) { SyncFiles(context).isSynced("goal_sound") }) confirmReset = true
                    else changeClip { store.reset() }
                }
            }, enabled = !busy) { Text("Use built-in cheer") }
        }
    }
    error?.let { Text(it, color = LocalYedu.current.red) }
    if (confirmReset) {
        DeleteSyncedFileDialog(
            title = "Delete your goal sound?",
            question = "The built-in cheer plays instead.",
            synced = true,
            onDismiss = { confirmReset = false },
            onConfirm = { everywhere ->
                confirmReset = false
                changeClip { store.reset(everywhere) }
            },
        )
    }
}

internal data class DictionaryLanguageItem(
    val dictionary: InstalledDictionary,
    val globalIndex: Int,
)

/** The position dialog of one dictionary: its language's list and where it is. */
internal data class DictionaryPositionEdit(
    val items: List<DictionaryLanguageItem>,
    val from: Int,
)

/**
 * Where a card dragged [offset] px from index [from] lands, given each card's height and the
 * gap between cards: past another card's middle it takes that card's place.
 */
internal fun dictionaryDropIndex(heights: List<Int>, from: Int, offset: Float, gap: Float): Int {
    var to = from
    var rest = offset
    while (rest > 0f && to + 1 < heights.size && rest > (heights[to + 1] + gap) / 2f) {
        rest -= heights[to + 1] + gap
        to++
    }
    while (rest < 0f && to > 0 && -rest > (heights[to - 1] + gap) / 2f) {
        rest += heights[to - 1] + gap
        to--
    }
    return to
}

internal data class DictionaryLanguageGroup(
    val languageLabel: String,
    val items: List<DictionaryLanguageItem>,
) {
    val totalBytes: Long get() = items.sumOf { it.dictionary.bytes }
}

internal fun groupDictionariesByLanguage(dictionaries: List<InstalledDictionary>): List<DictionaryLanguageGroup> {
    if (dictionaries.isEmpty()) return emptyList()
    val priority = mapOf(
        "Chinese" to 0,
        "Korean" to 1,
        "Japanese" to 2,
        "English" to 3,
        "German" to 4,
        "French" to 5,
        "Spanish" to 6,
        "Indonesian" to 7,
    )
    val grouped = linkedMapOf<String, MutableList<DictionaryLanguageItem>>()
    dictionaries.forEachIndexed { idx, dict ->
        grouped.getOrPut(dict.languageLabel) { mutableListOf() }.add(DictionaryLanguageItem(dict, idx))
    }
    return grouped.entries
        .sortedWith(compareBy<Map.Entry<String, *>> { priority[it.key] ?: 10 }.thenBy { it.key.lowercase() })
        .map { (label, items) -> DictionaryLanguageGroup(label, items) }
}

private val DictionaryLanguageOptions = listOf(
    Triple("zh", "Chinese", "Chinese (中文)"),
    Triple("ko", "Korean", "Korean (한국어)"),
    Triple("ja", "Japanese", "Japanese (日本語)"),
    Triple("en", "English", "English"),
    Triple("de", "German", "German (Deutsch)"),
    Triple("fr", "French", "French (Français)"),
    Triple("es", "Spanish", "Spanish (Español)"),
    Triple("id", "Indonesian", "Indonesian (Bahasa Indonesia)"),
)

@Composable
private fun DictionarySettings(
    dictionaries: List<InstalledDictionary>,
    collapsedDictIds: Set<String>,
    onImport: () -> Unit,
    onToggle: (String, Boolean) -> Unit,
    onToggleCollapsed: (String, Boolean) -> Unit,
    onMove: (String, Int) -> Unit,
    onSetLanguage: (String, String?) -> Unit = { _, _ -> },
    onRemove: (String, Boolean) -> Unit,
    installingDefaultDictId: String? = null,
    defaultDictProgress: Float? = null,
    defaultDictError: String? = null,
    onInstallDefault: (DefaultDictionarySpec) -> Unit = {},
    dictUpdates: Map<String, DictionaryUpdateInfo> = emptyMap(),
    checkingDictUpdates: Boolean = false,
    dictUpdateStatus: String? = null,
    autoCheckUpdates: Boolean = false,
    onSetAutoCheckUpdates: (Boolean) -> Unit = {},
    onCheckUpdates: () -> Unit = {},
    onApplyUpdate: (InstalledDictionary, DictionaryUpdateInfo) -> Unit = { _, _ -> },
    onUpdateAll: () -> Unit = {},
    onImportCollection: (android.net.Uri) -> Unit = {},
    activeLangCodes: Set<String> = emptySet(),
) {
    val p = LocalYedu.current
    var confirmRemoveDict by remember { mutableStateOf<InstalledDictionary?>(null) }
    var languageEditDict by remember { mutableStateOf<InstalledDictionary?>(null) }
    var expandedDetailsIds by remember { mutableStateOf<Set<String>>(emptySet()) }
    // A move shows at once; the engine's list replaces it when it arrives.
    var pendingOrder by remember(dictionaries) { mutableStateOf<List<InstalledDictionary>?>(null) }
    val shown = pendingOrder ?: dictionaries
    val groups = remember(shown) { groupDictionariesByLanguage(shown) }
    var dragId by remember { mutableStateOf<String?>(null) }
    var dragOffset by remember { mutableFloatStateOf(0f) }
    val cardHeights = remember { mutableStateMapOf<String, Int>() }
    var positionEdit by remember { mutableStateOf<DictionaryPositionEdit?>(null) }
    fun moveWithin(items: List<DictionaryLanguageItem>, from: Int, to: Int) {
        if (from == to || from !in items.indices || to !in items.indices) return
        val a = items[from].globalIndex
        val b = items[to].globalIndex
        pendingOrder = shown.toMutableList().apply { add(b, removeAt(a)) }
        onMove(items[from].dictionary.id, b - a)
    }
    val totalBytes = remember(dictionaries) { dictionaries.sumOf { it.bytes } }

    SectionHeading(
        if (dictionaries.isEmpty()) "Lookup order"
        else "Lookup order · ${dictionaries.size} (${formatStorageBytes(totalBytes)})",
    )
    if (dictionaries.isEmpty()) {
        Text(
            "No Yomitan dictionaries installed yet. Import any Yomitan .zip dictionary (such as CC-CEDICT, MoeDict, or KRDict) to look up words offline in the reader.",
            color = p.muted,
        )
    } else {
        val cardShape = RoundedCornerShape(14.dp)
        val haptics = LocalHapticFeedback.current
        val cardGap = if (BuildConfig.EREADER_BUILD) 6.dp else 16.dp
        val gapPx = with(LocalDensity.current) { cardGap.toPx() }
        groups.forEach { group ->
            val groupCount = if (group.items.size == 1) "1 dictionary" else "${group.items.size} dictionaries"
            val groupDetail = if (group.totalBytes > 0L) "$groupCount · ${formatStorageBytes(group.totalBytes)}" else groupCount
            Row(
                Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 2.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(group.languageLabel, style = MaterialTheme.typography.titleSmall, color = p.accentText)
                Text(groupDetail, style = MaterialTheme.typography.labelMedium, color = p.muted)
            }
            val items = group.items
            val heights = items.map { cardHeights[it.dictionary.id] ?: 0 }
            val fromIdx = items.indexOfFirst { it.dictionary.id == dragId }
            val dropIdx = if (fromIdx >= 0) dictionaryDropIndex(heights, fromIdx, dragOffset, gapPx) else -1
            val draggedSpan = if (fromIdx >= 0) heights[fromIdx] + gapPx else 0f
            Column(verticalArrangement = Arrangement.spacedBy(cardGap)) {
            items.forEachIndexed { localIdx, entry ->
                val dict = entry.dictionary
                val dragging = localIdx == fromIdx
                // Cards between the dragged card and where it would land make room for it.
                val shiftTarget = when {
                    fromIdx < 0 || dragging -> 0f
                    localIdx in (fromIdx + 1)..dropIdx -> -draggedSpan
                    localIdx in dropIdx until fromIdx -> draggedSpan
                    else -> 0f
                }
                val shift by animateFloatAsState(shiftTarget, label = "dictionaryShift")
                val counts = buildList {
                    if (dict.termCount > 0) add("${formatCount(dict.termCount)} terms")
                    val pureFreq = (dict.freqCount - dict.ipaCount).coerceAtLeast(0)
                    if (dict.ipaCount > 0) {
                        add("${formatCount(dict.ipaCount)} IPA")
                    } else if (dict.isPronunciationDict) {
                        add("${formatCount(dict.freqCount)} IPA")
                    }
                    if (pureFreq > 0 && !dict.isPronunciationDict) add("${formatCount(pureFreq)} freq")
                    if (dict.bytes > 0L) add(formatStorageBytes(dict.bytes))
                }.joinToString(" · ")
                val collapsed = dict.id in collapsedDictIds
                val detailsOpen = dict.id in expandedDetailsIds
                Column(
                    Modifier
                        .fillMaxWidth()
                        .onSizeChanged { cardHeights[dict.id] = it.height }
                        .zIndex(if (dragging) 1f else 0f)
                        .graphicsLayer {
                            translationY = if (dragging) dragOffset else if (fromIdx >= 0) shift else 0f
                            shadowElevation = if (dragging) 8.dp.toPx() else 0f
                            shape = cardShape
                        }
                        .clip(cardShape)
                        .background(p.mantle)
                        .border(
                            if (dragging) 2.dp else 1.dp,
                            if (dragging) p.accent else p.border.soft(0.6f),
                            cardShape,
                        )
                        .padding(start = 2.dp, end = 4.dp, top = 2.dp, bottom = 6.dp),
                ) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Box(
                            Modifier
                                .size(width = 30.dp, height = 44.dp)
                                .pointerInput(dict.id, items) {
                                    detectDragGestures(
                                        onDragStart = {
                                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                            dragId = dict.id
                                            dragOffset = 0f
                                        },
                                        onDrag = { change, amount ->
                                            change.consume()
                                            dragOffset += amount.y
                                        },
                                        onDragEnd = {
                                            val hs = items.map { cardHeights[it.dictionary.id] ?: 0 }
                                            val to = dictionaryDropIndex(hs, localIdx, dragOffset, gapPx)
                                            dragId = null
                                            dragOffset = 0f
                                            moveWithin(items, localIdx, to)
                                        },
                                        onDragCancel = {
                                            dragId = null
                                            dragOffset = 0f
                                        },
                                    )
                                }
                                .clearAndSetSemantics {
                                    contentDescription = "Drag to reorder ${dict.title}"
                                    customActions = listOfNotNull(
                                        if (localIdx > 0) {
                                            CustomAccessibilityAction("Move up") { moveWithin(items, localIdx, localIdx - 1); true }
                                        } else null,
                                        if (localIdx < items.lastIndex) {
                                            CustomAccessibilityAction("Move down") { moveWithin(items, localIdx, localIdx + 1); true }
                                        } else null,
                                    )
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Symbol(Glyph.Drag, if (dragging) p.accentText else p.muted, size = 20)
                        }
                        Box(
                            Modifier
                                .minimumInteractiveComponentSize()
                                .clickable { positionEdit = DictionaryPositionEdit(items, localIdx) }
                                .clearAndSetSemantics {
                                    contentDescription = "Position ${localIdx + 1} of ${items.size}"
                                    role = Role.Button
                                    onClick("Change position") {
                                        positionEdit = DictionaryPositionEdit(items, localIdx)
                                        true
                                    }
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Box(
                                Modifier
                                    .size(30.dp)
                                    .clip(RoundedCornerShape(8.dp))
                                    .tile(p.crust, RoundedCornerShape(8.dp)),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    "${localIdx + 1}",
                                    style = MaterialTheme.typography.labelLarge.tabular(),
                                    color = p.accentText,
                                )
                            }
                        }
                        Column(Modifier.weight(1f)) {
                            AnalysisCheckRow(dict.title, counts.ifEmpty { dict.languageLabel }, dict.enabled) { enabled ->
                                onToggle(dict.id, enabled)
                            }
                        }
                        GlyphButton(Glyph.Delete, "Remove ${dict.title}") { confirmRemoveDict = dict }
                    }
                    FlowRow(
                        Modifier.padding(start = 8.dp, end = 8.dp, bottom = 2.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (dict.enabled && dict.termCount > 0) {
                            FilterChip(
                                selected = collapsed,
                                onClick = { onToggleCollapsed(dict.id, !collapsed) },
                                label = { Text(if (collapsed) "Starts collapsed" else "Start collapsed") },
                            )
                        }
                        FilterChip(
                            selected = dict.languageOverride.isNotBlank(),
                            onClick = { languageEditDict = dict },
                            label = { Text(dict.languageLabel) },
                            trailingIcon = {
                                Symbol(
                                    Glyph.Expand,
                                    if (dict.languageOverride.isNotBlank()) p.accentText else p.muted,
                                    15,
                                )
                            },
                        )
                        FilterChip(
                            selected = detailsOpen,
                            onClick = {
                                expandedDetailsIds = if (detailsOpen) expandedDetailsIds - dict.id else expandedDetailsIds + dict.id
                            },
                            label = { Text(if (detailsOpen) "Hide details" else "Details") },
                        )
                        val availUpdate = dictUpdates[dict.id]
                        if (availUpdate != null) {
                            val updatingThis = installingDefaultDictId == dict.id
                            FilterChip(
                                selected = true,
                                enabled = installingDefaultDictId == null,
                                onClick = { onApplyUpdate(dict, availUpdate) },
                                label = {
                                    Text(
                                        if (updatingThis) "Updating…"
                                        else "Update → ${availUpdate.remoteRevision}",
                                    )
                                },
                            )
                        }
                    }
                    if (installingDefaultDictId == dict.id) {
                        val prog = defaultDictProgress
                        if (prog != null) {
                            LinearProgressIndicator(
                                progress = { prog },
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp),
                            )
                        } else {
                            LinearProgressIndicator(
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp),
                            )
                        }
                    }
                    if (detailsOpen) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .padding(start = 10.dp, end = 10.dp, top = 4.dp, bottom = 2.dp)
                                .clip(RoundedCornerShape(10.dp))
                                .tile(p.crust, RoundedCornerShape(10.dp))
                                .padding(horizontal = 10.dp, vertical = 8.dp),
                            verticalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            if (dict.author.isNotBlank()) {
                                Text("Author: ${dict.author}", style = MaterialTheme.typography.bodySmall, color = p.text)
                            }
                            if (dict.revision.isNotBlank()) {
                                Text("Revision: ${dict.revision}", style = MaterialTheme.typography.bodySmall, color = p.muted)
                            }
                            val langSource = when {
                                dict.languageOverride.isNotBlank() -> "manual"
                                dict.sourceLanguage.isNotBlank() -> dict.sourceLanguage
                                else -> "auto-detected"
                            }
                            Text("Language: ${dict.languageLabel} ($langSource)", style = MaterialTheme.typography.bodySmall, color = p.muted)
                            if (dict.isUpdatable) {
                                Text("Updates: supported via remote indexUrl", style = MaterialTheme.typography.bodySmall, color = p.tealText)
                            }
                            val statsParts = buildList {
                                if (dict.termCount > 0) add("${formatCount(dict.termCount)} term entries")
                                val pureFreq = (dict.freqCount - dict.ipaCount).coerceAtLeast(0)
                                if (dict.ipaCount > 0 || dict.isPronunciationDict) {
                                    add("${formatCount(if (dict.ipaCount > 0) dict.ipaCount else dict.freqCount)} pronunciation entries (IPA)")
                                }
                                if (pureFreq > 0 && !dict.isPronunciationDict) add("${formatCount(pureFreq)} frequency entries")
                                if (dict.maxLen > 0) add("max ${dict.maxLen} chars")
                                if (dict.bytes > 0L) add(formatStorageBytes(dict.bytes))
                            }
                            if (statsParts.isNotEmpty()) {
                                Text(statsParts.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = p.muted)
                            }
                        }
                    }
                }
            }
            }
        }
    }
    val collectionPicker = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenDocument(),
    ) { uri -> if (uri != null) onImportCollection(uri) }
    val availUpdateCount = remember(dictionaries, dictUpdates) {
        dictionaries.count { d -> dictUpdates[d.id]?.downloadUrl?.isNotBlank() == true }
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = onImport) {
            Symbol(Glyph.Import, p.onAccent, 16)
            Spacer(Modifier.width(6.dp))
            Text("Import Yomitan dictionary")
        }
        androidx.compose.material3.OutlinedButton(
            enabled = installingDefaultDictId == null,
            onClick = { collectionPicker.launch(arrayOf("application/json", "text/plain", "*/*")) },
        ) {
            Symbol(Glyph.Import, if (installingDefaultDictId == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
            Spacer(Modifier.width(6.dp))
            Text("Import collection (.json)")
        }
        if (dictionaries.isNotEmpty()) {
            androidx.compose.material3.OutlinedButton(
                enabled = !checkingDictUpdates && installingDefaultDictId == null,
                onClick = onCheckUpdates,
            ) {
                Symbol(
                    Glyph.Refresh,
                    if (!checkingDictUpdates && installingDefaultDictId == null) p.accentText else p.muted.copy(alpha = 0.45f),
                    16,
                )
                Spacer(Modifier.width(6.dp))
                Text(if (checkingDictUpdates) "Checking updates…" else "Check for updates")
            }
        }
        if (availUpdateCount >= 2) {
            Button(
                enabled = !checkingDictUpdates && installingDefaultDictId == null,
                onClick = onUpdateAll,
            ) {
                Text("Update all ($availUpdateCount)")
            }
        }
    }
    dictUpdateStatus?.let { OperationStatus(it, failed = false) }
    if (dictionaries.isNotEmpty()) {
        AnalysisCheckRow(
            "Check for dictionary updates daily",
            "Checks dictionaries with a remote indexUrl once a day on startup",
            autoCheckUpdates,
            onSetAutoCheckUpdates,
        )
    }

    SectionHeading("Starter dictionaries")
    Text(
        "Install recommended open-source Yomitan dictionaries with one tap.",
        style = MaterialTheme.typography.bodySmall,
        color = p.muted,
    )
    defaultDictError?.let { err ->
        OperationStatus(err, failed = true)
    }
    val starterShape = RoundedCornerShape(14.dp)
    val visDictCodes = LocalVisibleLangCodes.current
    val effectiveDictCodes = remember(visDictCodes, activeLangCodes) {
        if (activeLangCodes.isNotEmpty()) activeLangCodes else visDictCodes.toSet()
    }
    val orderedStarters = remember(effectiveDictCodes) {
        DefaultDictionaries.filter { SetupWizardLogic.dictCodeForLabel(it.languageLabel) in effectiveDictCodes }
            .ifEmpty { DefaultDictionaries }
    }
    orderedStarters.forEach { spec ->
        val installed = isDefaultDictionaryInstalled(spec, dictionaries)
        val busyThis = installingDefaultDictId == spec.id
        val busyAny = installingDefaultDictId != null
        Column(
            Modifier
                .fillMaxWidth()
                .clip(starterShape)
                .background(p.mantle)
                .border(1.dp, p.border.soft(0.6f), starterShape)
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f).padding(end = 8.dp)) {
                    Text("${spec.title} · ${spec.languageLabel}", style = MaterialTheme.typography.titleSmall, color = p.text)
                    Text(spec.subtitle, style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
                if (installed && !busyThis) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Symbol(Glyph.Confirm, p.green, 14)
                        Text("Installed", style = MaterialTheme.typography.labelMedium, color = p.green)
                    }
                } else {
                    TextButton(
                        enabled = !busyAny,
                        onClick = { onInstallDefault(spec) },
                    ) {
                        Text(if (busyThis) "Installing…" else "Install")
                    }
                }
            }
            if (busyThis) {
                val frac = defaultDictProgress
                if (frac != null && frac > 0f) {
                    LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth())
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
            }
        }
    }

    positionEdit?.let { edit ->
        val dict = edit.items[edit.from].dictionary
        val count = edit.items.size
        var field by remember(edit) {
            val now = (edit.from + 1).toString()
            mutableStateOf(TextFieldValue(now, TextRange(0, now.length)))
        }
        val focus = remember { FocusRequester() }
        LaunchedEffect(edit) { focus.requestFocus() }
        val wanted = field.text.toIntOrNull()
        val confirm = {
            if (wanted != null) {
                positionEdit = null
                moveWithin(edit.items, edit.from, wanted.coerceIn(1, count) - 1)
            }
        }
        AlertDialog(
            onDismissRequest = { positionEdit = null },
            title = { Text("Move “${dict.title}”") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("Position 1 to $count. 1 is shown first in the popup.", color = p.muted)
                    OutlinedTextField(
                        value = field,
                        onValueChange = { v -> field = v.copy(text = v.text.filter(Char::isDigit).take(3)) },
                        label = { Text("Position") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { confirm() }),
                        modifier = Modifier.focusRequester(focus),
                    )
                }
            },
            confirmButton = {
                TextButton(enabled = wanted != null, onClick = { confirm() }) { Text("Move") }
            },
            dismissButton = {
                TextButton(onClick = { positionEdit = null }) { Text("Cancel") }
            },
        )
    }
    languageEditDict?.let { target ->
        AlertDialog(
            onDismissRequest = { languageEditDict = null },
            title = { Text("Dictionary language") },
            text = {
                PagedColumn(
                    modifier = Modifier,
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        "Choose which language uses “${target.title}”.",
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                        modifier = Modifier.padding(bottom = 6.dp),
                    )
                    val dictLangChoices = DictionaryLanguageOptions.filter { (code, name, _) ->
                        code in effectiveDictCodes || target.languageLabel.equals(name, ignoreCase = true)
                    }.ifEmpty { DictionaryLanguageOptions }
                    dictLangChoices.forEach { (code, name, display) ->
                        val selected = target.languageLabel.equals(name, ignoreCase = true)
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(8.dp))
                                .clickable {
                                    languageEditDict = null
                                    onSetLanguage(target.id, code)
                                }
                                .padding(horizontal = 4.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            androidx.compose.material3.RadioButton(
                                selected = selected,
                                onClick = {
                                    languageEditDict = null
                                    onSetLanguage(target.id, code)
                                },
                            )
                            Text(
                                display,
                                style = MaterialTheme.typography.bodyMedium,
                                color = if (selected) p.accentText else p.text,
                                modifier = Modifier.padding(start = 6.dp),
                            )
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { languageEditDict = null }) { Text("Close") }
            },
            dismissButton = if (target.languageOverride.isNotBlank()) {
                {
                    TextButton(onClick = {
                        languageEditDict = null
                        onSetLanguage(target.id, null)
                    }) { Text("Reset to auto") }
                }
            } else null,
        )
    }
    confirmRemoveDict?.let { target ->
        val context = LocalContext.current
        val synced by produceState<Boolean?>(null, target.id) {
            value = withContext(Dispatchers.IO) { SyncFiles(context).isSynced("dict") }
        }
        val size = if (target.bytes > 0L) " (${formatStorageBytes(target.bytes)})" else ""
        synced?.let {
            DeleteSyncedFileDialog(
                title = "Delete dictionary?",
                question = "Deletes “${target.title}”$size. You can import its Yomitan .zip again later.",
                synced = it,
                onDismiss = { confirmRemoveDict = null },
                onConfirm = { everywhere ->
                    confirmRemoveDict = null
                    onRemove(target.id, everywhere)
                },
            )
        }
    }
}

@Composable
private fun AnalysisSettings(
    state: LtpModelState,
    sizeBytes: Long,
    onDownload: () -> Unit,
    kiwiState: LtpModelState,
    kiwiSizeBytes: Long,
    kiwiUnpackedBytes: Long,
    kiwiUnsupportedReason: String? = null,
    onDownloadKiwi: () -> Unit,
    sudachiState: LtpModelState = LtpModelState.Missing,
    sudachiSizeBytes: Long = 0L,
    sudachiUnpackedBytes: Long = 0L,
    onDownloadSudachi: () -> Unit = {},
    skipHapax: Boolean = false,
    onSkipHapax: (Boolean) -> Unit = {},
    preferJieba: Boolean = false,
    onPreferJieba: (Boolean) -> Unit = {},
    matchScriptVariants: Boolean = true,
    matchWordForms: Boolean = true,
    onSetMatchingRules: (Boolean, Boolean) -> Unit = { _, _ -> },
) {
    val visFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
    val showZhAnalysis = visFlags.hasZh || state != LtpModelState.Missing
    val showKoAnalysis = visFlags.hasKo || kiwiState != LtpModelState.Missing
    val showJaAnalysis = visFlags.hasJa || sudachiState != LtpModelState.Missing

    SectionHeading("Coverage rules")
    AnalysisCheckRow(
        "Leave out words that occur only once",
        "Skip hapax legomena (count = 1) when computing book coverage and difficulty, matching desktop",
        skipHapax,
        onSkipHapax,
    )
    HorizontalDivider(color = LocalYedu.current.border.soft(0.6f))
    SectionHeading("Matching rules")
    if (showZhAnalysis) {
        AnalysisCheckRow(
            "Match Chinese script variants",
            "Treat Simplified and Traditional spellings as equivalent",
            matchScriptVariants,
        ) { enabled ->
            onSetMatchingRules(enabled, matchWordForms)
        }
    }
    AnalysisCheckRow(
        "Count every form of a known word as known",
        "Conjugations and other forms of a word you know are not underlined. " +
            "Turn off to mark each form on its own. Library counts always go by dictionary forms.",
        matchWordForms,
    ) { enabled ->
        onSetMatchingRules(matchScriptVariants, enabled)
    }
    if (!BuildConfig.EREADER_BUILD && showZhAnalysis) {
        HorizontalDivider(color = LocalYedu.current.border.soft(0.6f))
        SectionHeading("Chinese segmenter")
        AnalysisChoices(
            "Default Chinese segmenter",
            listOf("Auto (LTP)", "Jieba"),
            if (preferJieba) "Jieba" else "Auto (LTP)",
        ) { chosen -> onPreferJieba(chosen == "Jieba") }
        LtpModelPanel(state, sizeBytes, onDownload)
    }
    if (showKoAnalysis) {
        HorizontalDivider(color = LocalYedu.current.border.soft(0.6f))
        SectionHeading("Korean morphology")
        KiwiModelPanel(kiwiState, kiwiSizeBytes, kiwiUnpackedBytes, onDownloadKiwi, kiwiUnsupportedReason)
    }
    if (showJaAnalysis) {
        HorizontalDivider(color = LocalYedu.current.border.soft(0.6f))
        SectionHeading("Japanese morphology")
        SudachiModelPanel(sudachiState, sudachiSizeBytes, sudachiUnpackedBytes, onDownloadSudachi)
    }
}

/** The SudachiDict model's state and its download action (Settings and Book analysis). */
@Composable
internal fun SudachiModelPanel(state: LtpModelState, sizeBytes: Long, unpackedBytes: Long, onDownload: () -> Unit) {
    val p = LocalYedu.current
    val mb = (sizeBytes + 524_288) / 1_048_576
    val unpackedMb = (unpackedBytes + 524_288) / 1_048_576
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        when (state) {
            LtpModelState.Ready -> Text(
                "SudachiDict core, as on the desktop: Japanese books get full lemma analysis and generated furigana.",
                color = p.muted,
            )
            LtpModelState.Loading -> Text("Loading SudachiDict…", color = p.muted)
            is LtpModelState.Downloading -> {
                Text("Downloading SudachiDict…", color = p.muted)
                LinearProgressIndicator(progress = { state.fraction }, modifier = Modifier.fillMaxWidth())
            }
            LtpModelState.Missing, is LtpModelState.Failed -> {
                Text(
                    "Japanese counts use built-in fallback analysis until SudachiDict ($mb MB download, $unpackedMb MB unpacked) is downloaded. With SudachiDict they match the desktop.",
                    color = p.muted,
                )
                if (state is LtpModelState.Failed) OperationStatus(state.message, failed = true)
                Button(onClick = onDownload) {
                    Text(if (state is LtpModelState.Failed) "Retry download" else "Download SudachiDict ($mb MB)")
                }
            }
        }
    }
}

/** The Kiwi model's state and its download action (Settings and Book analysis). */
@Composable
internal fun KiwiModelPanel(
    state: LtpModelState,
    sizeBytes: Long,
    unpackedBytes: Long,
    onDownload: () -> Unit,
    unsupportedReason: String? = null,
) {
    val p = LocalYedu.current
    val mb = (sizeBytes + 524_288) / 1_048_576
    val unpackedMb = (unpackedBytes + 524_288) / 1_048_576
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (unsupportedReason != null && state != LtpModelState.Ready) {
            Text(unsupportedReason, color = p.muted, style = MaterialTheme.typography.bodySmall)
            return
        }
        when (state) {
            LtpModelState.Ready -> Text(
                "Kiwi CoNg, as on the desktop: Korean books get the same word, grammar and sentence counts on both.",
                color = p.muted,
            )
            LtpModelState.Loading -> Text("Loading the Kiwi model…", color = p.muted)
            is LtpModelState.Downloading -> {
                Text("Downloading the Kiwi model…", color = p.muted)
                LinearProgressIndicator(progress = { state.fraction }, modifier = Modifier.fillMaxWidth())
            }
            LtpModelState.Missing, is LtpModelState.Failed -> {
                Text(
                    "Korean counts are approximate (words split at spaces, common particles removed) until the Kiwi model ($mb MB download, $unpackedMb MB unpacked) is downloaded. With Kiwi they match the desktop.",
                    color = p.muted,
                )
                if (state is LtpModelState.Failed) OperationStatus(state.message, failed = true)
                Button(onClick = onDownload) {
                    Text(if (state is LtpModelState.Failed) "Retry download" else "Download Kiwi model ($mb MB)")
                }
            }
        }
    }
}

/** The LTP model's state and its download action (Settings and Book analysis). */
@Composable
internal fun LtpModelPanel(state: LtpModelState, sizeBytes: Long, onDownload: () -> Unit) {
    val p = LocalYedu.current
    val mb = (sizeBytes + 524_288) / 1_048_576
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        when (state) {
            LtpModelState.Ready -> Text(
                "LTP perceptron, as on the desktop: Simplified and Traditional books get the same word counts on both.",
                color = p.muted,
            )
            LtpModelState.Loading -> Text("Loading the LTP model…", color = p.muted)
            is LtpModelState.Downloading -> {
                Text("Downloading the LTP model…", color = p.muted)
                LinearProgressIndicator(progress = { state.fraction }, modifier = Modifier.fillMaxWidth())
            }
            LtpModelState.Missing, is LtpModelState.Failed -> {
                Text(
                    "Word counts use jieba until the LTP model ($mb MB) is downloaded. With LTP they match the desktop.",
                    color = p.muted,
                )
                if (state is LtpModelState.Failed) OperationStatus(state.message, failed = true)
                Button(onClick = onDownload) {
                    Text(if (state is LtpModelState.Failed) "Retry download" else "Download LTP model ($mb MB)")
                }
            }
        }
    }
}

@Composable
private fun VoiceSettingsScreen(
    config: ReadAloudConfig,
    voices: List<AzureVoiceInfo>,
    onUpdate: ((ReadAloudConfig) -> ReadAloudConfig) -> Unit,
    onFetchVoices: suspend () -> Result<Int>,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val scope = rememberCoroutineScope()
    var installedTtsEngines by remember(context) { mutableStateOf(queryInstalledTtsEngines(context)) }
    var systemDefaultTtsPkg by remember(context) { mutableStateOf(readSystemDefaultTtsPackage(context)) }
    DisposableEffect(lifecycle, context) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                installedTtsEngines = queryInstalledTtsEngines(context)
                systemDefaultTtsPkg = readSystemDefaultTtsPackage(context)
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    var regionDraft by rememberSaveable(config.azureRegion) { mutableStateOf(config.azureRegion) }
    val keyState = rememberTextFieldState(initialText = config.azureKey)
    LaunchedEffect(config.azureKey) {
        if (keyState.text.toString() != config.azureKey) {
            keyState.setTextAndPlaceCursorAtEnd(config.azureKey)
        }
    }
    var fetching by rememberSaveable { mutableStateOf(false) }
    var status by rememberSaveable { mutableStateOf<String?>(null) }
    var statusFailed by rememberSaveable { mutableStateOf(false) }

    Text(
        "Imported .hbook packages and native chapter recordings always play offline first. Choose Device TTS for offline voices or Azure Speech for online neural voices and pre-generation.",
        color = p.muted,
    )

    if (BuildConfig.EREADER_BUILD) {
        EInkChoices(
            "Voice provider",
            listOf(
                ReadAloudProvider.Device to "Device TTS",
                ReadAloudProvider.Azure to "Azure Speech",
            ),
            config.provider,
        ) { chosen -> onUpdate { it.copy(provider = chosen) } }
    } else {
        SectionHeading("Voice provider")
        YeduSegmentedControl(
            options = listOf(ReadAloudProvider.Device, ReadAloudProvider.Azure),
            selectedOption = config.provider,
            label = {
                when (it) {
                    ReadAloudProvider.Device -> "Device TTS (offline)"
                    ReadAloudProvider.Azure -> "Azure Speech (online)"
                }
            },
            onSelect = { chosen -> onUpdate { it.copy(provider = chosen) } },
        )
    }
    if (config.provider == ReadAloudProvider.Azure && !config.hasAzure) {
        Text(
            "Enter your Azure region and subscription key below to use Azure Speech. Device TTS will be used until credentials are saved.",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }

    val visVoiceCodes = LocalVisibleLangCodes.current
    val visVoiceFlags = remember(visVoiceCodes) { visibleLanguageFlags(visVoiceCodes) }
    val visibleVoiceLangs = remember(visVoiceCodes) {
        visibleBookLanguages(visVoiceCodes, emptyList(), BookLanguage.entries)
    }
    var selectedLangSlot by rememberSaveable { mutableStateOf(visibleVoiceLangs.first().name) }
    val activeLang = remember(selectedLangSlot, visibleVoiceLangs) {
        visibleVoiceLangs.firstOrNull { it.name == selectedLangSlot } ?: visibleVoiceLangs.first()
    }
    var previewBusy by remember { mutableStateOf(false) }
    var previewStatus by remember { mutableStateOf<String?>(null) }
    var previewPlayer by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    DisposableEffect(Unit) {
        onDispose {
            quietly { previewPlayer?.stop(); previewPlayer?.release() }
            previewPlayer = null
        }
    }
    fun playVoicePreview(lang: BookLanguage) {
        previewBusy = true
        previewStatus = "Preparing ${lang.label} preview…"
        scope.launch {
            val fileRes = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                runCatching {
                    val store = BookAudioStore(context)
                    if (config.useAzure) {
                        store.prepareAzureVoicePreview(config, lang)
                    } else {
                        val synth = SystemTtsSynthesizer(context, config.systemTtsEngine, systemDefaultTtsPkg)
                        try {
                            synth.synthesizeToTempWav(
                                voicePreviewSentenceFor(lang),
                                lang,
                                config.systemTtsLocaleEs,
                            ) ?: throw java.io.IOException("Device TTS could not synthesize ${lang.label}.")
                        } finally {
                            synth.release()
                        }
                    }
                }
            }
            previewBusy = false
            fileRes.fold(
                onSuccess = { file ->
                    quietly { previewPlayer?.stop(); previewPlayer?.release() }
                    val mp = android.media.MediaPlayer()
                    runCatching {
                        mp.setDataSource(file.absolutePath)
                        mp.setOnCompletionListener {
                            it.release()
                            if (previewPlayer === it) previewPlayer = null
                            previewStatus = null
                        }
                        mp.prepare()
                        mp.start()
                        previewPlayer = mp
                        previewStatus = "Playing ${lang.label} preview…"
                    }.onFailure { err ->
                        quietly { mp.release() }
                        previewStatus = err.localizedMessage ?: "Could not play preview."
                    }
                },
                onFailure = { err ->
                    previewStatus = err.localizedMessage ?: "Preview failed."
                },
            )
        }
    }

    SectionHeading("Playback (per language)")
    if (visibleVoiceLangs.size > 1) {
        YeduKeyedDropdown(
            label = "Language",
            items = visibleVoiceLangs.map { it to it.label },
            selectedKey = activeLang,
            onSelect = { lang -> selectedLangSlot = lang.name },
        )
    }
    val slotSpeed = config.speedFor(activeLang)
    if (BuildConfig.EREADER_BUILD) {
        EInkStepper(
            "${activeLang.label} playback speed",
            slotSpeed.coerceIn(0.50f, 2.50f),
            0.50f..2.50f,
            0.05f,
            { String.format(java.util.Locale.US, "%.2f×", it) },
        ) { v ->
            val snapped = ((v * 20f).roundToInt() / 20f).coerceIn(0.50f, 2.50f)
            onUpdate { it.withSpeedFor(activeLang, snapped) }
        }
    } else {
        NumericSliderHeader(
            label = "${activeLang.label} playback speed",
            displayValue = String.format(java.util.Locale.US, "%.2f×", slotSpeed),
            initialInput = String.format(java.util.Locale.US, "%.2f", slotSpeed),
            rangeHint = "0.50–2.50×",
            min = 0.50f,
            max = 2.50f,
            step = 0.05f,
            allowDecimal = true,
            onCommit = { v -> onUpdate { it.withSpeedFor(activeLang, v.coerceIn(0.50f, 2.50f)) } },
        )
        YeduSlider(
            state = rememberSyncedSliderState(slotSpeed.coerceIn(0.50f, 2.50f), 0.50f..2.50f),
            onValueChange = { v ->
                val snapped = ((v * 20f).roundToInt() / 20f).coerceIn(0.50f, 2.50f)
                onUpdate { it.withSpeedFor(activeLang, snapped) }
            },
        )
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        androidx.compose.material3.OutlinedButton(
            enabled = !previewBusy,
            onClick = { playVoicePreview(activeLang) },
        ) { Text(if (previewBusy) "Preparing…" else "Preview ${activeLang.label} voice") }
        previewStatus?.let { Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall) }
    }
    val nativeAudioSources = buildList {
        if (visVoiceFlags.hasZh) {
            add("DuChinese")
            add("Slow Chinese")
        }
        if (visVoiceFlags.hasKo) add("두루책방")
        add("SMIL")
    }.joinToString(", ")
    AnalysisCheckRow(
        if (visVoiceFlags.hasZh) "Prefer DuChinese / EPUB chapter audio" else "Prefer native EPUB chapter audio",
        "Use native synced recordings ($nativeAudioSources) before TTS",
        config.preferNativeAudio,
    ) { enabled -> onUpdate { it.copy(preferNativeAudio = enabled) } }
    AnalysisCheckRow(
        "Pause when opening dictionary lookup",
        "Automatically resumes when you close the dictionary popup",
        config.pauseOnLookup,
    ) { enabled -> onUpdate { it.copy(pauseOnLookup = enabled) } }

    HorizontalDivider(color = p.border.soft(0.6f))
    SectionHeading("Device TTS (offline)")
    Text(
        "Used offline when Device TTS is selected, or when Azure Speech is not configured.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    val ttsEngineItems = remember(installedTtsEngines, systemDefaultTtsPkg, config.systemTtsEngine) {
        buildTtsEngineDropdownItems(
            installed = installedTtsEngines,
            systemDefaultPkg = systemDefaultTtsPkg,
            selectedPkg = config.systemTtsEngine,
        )
    }
    YeduKeyedDropdown(
        label = "TTS engine",
        items = ttsEngineItems,
        selectedKey = config.systemTtsEngine.trim(),
        onSelect = { pkg -> onUpdate { it.copy(systemTtsEngine = pkg) } },
    )
    if (visVoiceFlags.hasEs) {
        val esDeviceLocales = listOf(
            "" to "Auto (device default)",
            "es-ES" to "Spain (es-ES)",
            "es-MX" to "Mexico (es-MX)",
            "es-AR" to "Argentina (es-AR)",
            "es-CO" to "Colombia (es-CO)",
            "es-US" to "United States (es-US)",
        )
        YeduDropdown(
            label = "Spanish device TTS accent",
            options = esDeviceLocales.map { it.second },
            selected = esDeviceLocales.firstOrNull { it.first == config.systemTtsLocaleEs }?.second
                ?: "Auto (device default)",
            onSelect = { label ->
                esDeviceLocales.firstOrNull { it.second == label }?.let { (tag, _) ->
                    onUpdate { it.copy(systemTtsLocaleEs = tag) }
                }
            },
        )
    }
    TextButton(
        onClick = {
            val opened = runCatching {
                context.startActivity(Intent("com.android.settings.TTS_SETTINGS").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                true
            }.getOrDefault(false)
            if (!opened) {
                runCatching {
                    context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }.onFailure {
                    quietly {
                        context.startActivity(Intent(Settings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    }
                }
            }
        },
    ) { Text("Open Android TTS settings") }

    HorizontalDivider(color = p.border.soft(0.6f))
    SectionHeading("Azure Speech (optional)")
    OutlinedTextField(
        value = regionDraft,
        onValueChange = { regionDraft = it },
        label = { Text("Azure region (e.g. eastus, westeurope)") },
        singleLine = true,
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
    )
    ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        CURATED_AZURE_REGIONS.forEach { reg ->
            FilterChip(
                selected = regionDraft.trim().equals(reg, ignoreCase = true),
                onClick = {
                    regionDraft = reg
                    onUpdate { it.copy(azureRegion = reg) }
                },
                label = { Text(reg, maxLines = 1) },
            )
        }
    }
    OutlinedSecureTextField(
        state = keyState,
        label = { Text("Subscription key (encrypted with Android Keystore)") },
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
    )
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(
            enabled = !fetching,
            onClick = {
                val cleanRegion = regionDraft.trim().lowercase()
                val cleanKey = keyState.text.toString().trim()
                val hadAzure = config.hasAzure
                val nowHasAzure = validAzureRegion(cleanRegion) && cleanKey.isNotEmpty()
                onUpdate {
                    it.copy(
                        azureRegion = cleanRegion,
                        azureKey = cleanKey,
                        provider = when {
                            cleanRegion.isEmpty() && cleanKey.isEmpty() -> ReadAloudProvider.Device
                            !hadAzure && nowHasAzure -> ReadAloudProvider.Azure
                            else -> it.provider
                        },
                    )
                }
                if (cleanRegion.isEmpty() && cleanKey.isEmpty()) {
                    statusFailed = false
                    status = "Cleared Azure credentials. Device TTS will be used for uncached chapters."
                } else {
                    fetching = true
                    status = null
                    scope.launch {
                        val res = onFetchVoices()
                        fetching = false
                        res.fold(
                            onSuccess = { count ->
                                statusFailed = false
                                status = "Connected · Loaded $count Azure neural voices."
                            },
                            onFailure = { err ->
                                statusFailed = true
                                status = err.localizedMessage ?: "Could not connect to Azure Speech."
                            },
                        )
                    }
                }
            },
        ) { Text(if (fetching) "Connecting…" else "Save & fetch voices") }
        if (config.hasAzure) {
            TextButton(onClick = {
                regionDraft = ""
                keyState.clearText()
                onUpdate { it.copy(azureRegion = "", azureKey = "", provider = ReadAloudProvider.Device) }
                statusFailed = false
                status = "Cleared Azure credentials."
            }) { Text("Clear") }
        }
    }
    status?.let { OperationStatus(it, failed = statusFailed) }

    val zhSimpVoices = voices.filter { it.locale == "zh-CN" || it.locale == "yue-CN" }
    val zhTradVoices = voices.filter { it.locale == "zh-TW" || it.locale == "zh-HK" }
    val koVoices = voices.filter { it.locale == "ko-KR" }
    val jaVoices = voices.filter { it.locale == "ja-JP" }
    val enVoices = voices.filter { it.locale.startsWith("en-") }
    val deVoices = voices.filter { it.locale.startsWith("de-") }
    val frVoices = voices.filter { it.locale.startsWith("fr-") }
    val esVoices = voices.filter { it.locale.startsWith("es-") }
    val idVoices = voices.filter { it.locale.startsWith("id-") }

    if (visVoiceFlags.hasZh && zhSimpVoices.isNotEmpty()) {
        val selected = zhSimpVoices.firstOrNull { it.shortName == config.voiceZhSimp }?.label ?: config.voiceZhSimp
        YeduDropdown(
            label = "Simplified Chinese voice",
            options = zhSimpVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                zhSimpVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceZhSimp = v.shortName) }
                }
            },
        )
    }
    if (visVoiceFlags.hasZh && zhTradVoices.isNotEmpty()) {
        val selected = zhTradVoices.firstOrNull { it.shortName == config.voiceZhTrad }?.label ?: config.voiceZhTrad
        YeduDropdown(
            label = "Traditional Chinese voice",
            options = zhTradVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                zhTradVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceZhTrad = v.shortName) }
                }
            },
        )
    }
    if (visVoiceFlags.hasKo && koVoices.isNotEmpty()) {
        val selected = koVoices.firstOrNull { it.shortName == config.voiceKo }?.label ?: config.voiceKo
        YeduDropdown(
            label = "Korean voice",
            options = koVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                koVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceKo = v.shortName) }
                }
            },
        )
    }
    if (visVoiceFlags.hasJa && jaVoices.isNotEmpty()) {
        val selected = jaVoices.firstOrNull { it.shortName == config.voiceJa }?.label ?: config.voiceJa
        YeduDropdown(
            label = "Japanese voice",
            options = jaVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                jaVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceJa = v.shortName) }
                }
            },
        )
    }
    if ("en" in visVoiceCodes && enVoices.isNotEmpty()) {
        val selected = enVoices.firstOrNull { it.shortName == config.voiceEn }?.label ?: config.voiceEn
        YeduDropdown(
            label = "English voice",
            options = enVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                enVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceEn = v.shortName) }
                }
            },
        )
    }
    if ("de" in visVoiceCodes && deVoices.isNotEmpty()) {
        val selected = deVoices.firstOrNull { it.shortName == config.voiceDe }?.label ?: config.voiceDe
        YeduDropdown(
            label = "German voice",
            options = deVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                deVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceDe = v.shortName) }
                }
            },
        )
    }
    if ("fr" in visVoiceCodes && frVoices.isNotEmpty()) {
        val selected = frVoices.firstOrNull { it.shortName == config.voiceFr }?.label ?: config.voiceFr
        YeduDropdown(
            label = "French voice",
            options = frVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                frVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceFr = v.shortName) }
                }
            },
        )
    }
    if (visVoiceFlags.hasEs && esVoices.isNotEmpty()) {
        val selected = esVoices.firstOrNull { it.shortName == config.voiceEs }?.label ?: config.voiceEs
        YeduDropdown(
            label = "Spanish voice",
            options = esVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                esVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceEs = v.shortName) }
                }
            },
        )
    }
    if ("id" in visVoiceCodes && idVoices.isNotEmpty()) {
        val selected = idVoices.firstOrNull { it.shortName == config.voiceId }?.label ?: config.voiceId
        YeduDropdown(
            label = "Indonesian voice",
            options = idVoices.map { it.label },
            selected = selected,
            onSelect = { label ->
                idVoices.firstOrNull { it.label == label }?.let { v ->
                    onUpdate { it.copy(voiceId = v.shortName) }
                }
            },
        )
    }
    val slotRate = config.rateFor(activeLang)
    if (BuildConfig.EREADER_BUILD) {
        EInkStepper(
            "${activeLang.label} Azure synthesis rate",
            slotRate.toFloat().coerceIn(-50f, 100f),
            -50f..100f,
            5f,
            { v -> val r = v.roundToInt(); if (r > 0) "+${r}%" else "${r}%" },
        ) { v ->
            val snapped = ((v / 5f).roundToInt() * 5).coerceIn(-50, 100)
            onUpdate { it.withRateFor(activeLang, snapped) }
        }
    } else {
        NumericSliderHeader(
            label = "${activeLang.label} Azure synthesis rate",
            displayValue = if (slotRate > 0) "+${slotRate}%" else "${slotRate}%",
            initialInput = slotRate.toString(),
            rangeHint = "-50% to +100%",
            min = -50f,
            max = 100f,
            step = 5f,
            allowDecimal = false,
            onCommit = { v -> onUpdate { it.withRateFor(activeLang, v.roundToInt().coerceIn(-50, 100)) } },
        )
        YeduSlider(
            state = rememberSyncedSliderState(slotRate.toFloat().coerceIn(-50f, 100f), -50f..100f),
            onValueChange = { v ->
                val snapped = ((v / 5f).roundToInt() * 5).coerceIn(-50, 100)
                onUpdate { it.withRateFor(activeLang, snapped) }
            },
        )
    }
}

internal fun formatStorageBytes(bytes: Long): String {
    if (bytes <= 0L) return "0 B"
    val kb = 1024.0
    val mb = kb * 1024.0
    val gb = mb * 1024.0
    return when {
        bytes >= gb -> "%.2f GB".format(bytes / gb)
        bytes >= mb -> "%.1f MB".format(bytes / mb)
        bytes >= kb -> "%.0f KB".format(bytes / kb)
        else -> "$bytes B"
    }
}

@Composable
private fun StorageAndModelsSettings(
    offlineLibrary: OfflineLibraryModel,
    ltpState: LtpModelState,
    ltpSizeBytes: Long,
    onDownloadLtp: () -> Unit,
    onRemoveLtp: () -> Unit,
    kiwiState: LtpModelState,
    kiwiSizeBytes: Long,
    kiwiUnpackedBytes: Long,
    onDownloadKiwi: () -> Unit,
    onRemoveKiwi: () -> Unit,
    sudachiState: LtpModelState = LtpModelState.Missing,
    sudachiSizeBytes: Long = 0L,
    sudachiUnpackedBytes: Long = 0L,
    onDownloadSudachi: () -> Unit = {},
    onRemoveSudachi: () -> Unit = {},
    loadStorageUsage: suspend () -> StorageUsageSnapshot,
    onClearAnalysisCache: suspend () -> Int,
    onClearAudioCache: suspend () -> Int,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var refreshKey by remember { mutableIntStateOf(0) }
    var usage by remember { mutableStateOf<StorageUsageSnapshot?>(null) }
    var reviewSummary by remember { mutableStateOf<org.json.JSONObject?>(null) }
    var reviewUnused by remember { mutableStateOf<Pair<Int, Long>?>(null) }
    var reviewBackups by remember { mutableStateOf<List<org.json.JSONObject>?>(null) }
    var reviewRestoreTarget by remember { mutableStateOf<Pair<String, String>?>(null) }
    var reviewBusy by remember { mutableStateOf(false) }
    var deleteTyped by remember { mutableStateOf("") }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var confirmAction by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(refreshKey, ltpState, kiwiState, sudachiState, offlineLibrary.review.enabled) {
        usage = loadStorageUsage()
        reviewSummary = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
            runCatching {
                org.json.JSONObject(io.github.caocaochan.hanstat.readerbridge.reviewStorageSummaryJson(context.filesDir.path))
            }.getOrNull()
        }
    }

    BackupSettings(offlineLibrary)
    val visStorageFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
    val kiwiUnsupportedReason = offlineLibrary.kiwiStore.unsupportedReason()
    val showLtpCard = !BuildConfig.EREADER_BUILD && (visStorageFlags.hasZh || ltpState != LtpModelState.Missing || (usage?.ltpBytes ?: 0L) > 0L)
    val showKiwiCard = visStorageFlags.hasKo || kiwiState != LtpModelState.Missing || (usage?.kiwiBytes ?: 0L) > 0L
    val showSudachiCard = visStorageFlags.hasJa || sudachiState != LtpModelState.Missing || (usage?.sudachiBytes ?: 0L) > 0L
    val showEinkLtpNote = BuildConfig.EREADER_BUILD && visStorageFlags.hasZh
    if (showLtpCard || showKiwiCard || showSudachiCard || showEinkLtpNote) {
        SectionHeading("Analysis models")
        Text(
            "Download only the language models you read. Models stay on this device and are verified by SHA-256.",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )

        if (showLtpCard) {
            StorageModelCard(
                title = "Chinese segmenter (LTP)",
                description = "Splits Chinese books into accurate words and discovers character names so your coverage, vocabulary counts, and highlights match desktop 夜读. Download if you read Chinese books.",
                state = ltpState,
                diskBytes = usage?.ltpBytes ?: 0L,
                downloadLabel = "Download (${formatStorageBytes(ltpSizeBytes)})",
                onDownload = onDownloadLtp,
                onRemove = { confirmAction = "remove_ltp" },
            )
        } else if (showEinkLtpNote) {
            Text(
                "Chinese books use fast built-in Jieba on E-Ink builds. Sync from desktop 夜读 over LAN or Dropbox for LTP analysis.",
                color = p.muted,
                style = MaterialTheme.typography.bodySmall,
            )
        }

        if (showKiwiCard) {
            StorageModelCard(
                title = "Korean segmenter (Kiwi)",
                description = "Analyses Korean morphology, stems, particles, and grammar constructions so coverage and highlights match desktop 夜读. Download if you read Korean books.",
                state = kiwiState,
                diskBytes = usage?.kiwiBytes ?: 0L,
                downloadLabel = "Download (${formatStorageBytes(kiwiSizeBytes)} → ${formatStorageBytes(kiwiUnpackedBytes)})",
                onDownload = onDownloadKiwi,
                onRemove = { confirmAction = "remove_kiwi" },
                unsupportedReason = kiwiUnsupportedReason,
            )
        }

        if (showSudachiCard) {
            StorageModelCard(
                title = "Japanese dictionary (Sudachi)",
                description = "Analyses Japanese morphology, lemmas, readings, and generated furigana so coverage, highlights, and popup lookups match desktop 夜读. Download if you read Japanese books.",
                state = sudachiState,
                diskBytes = usage?.sudachiBytes ?: 0L,
                downloadLabel = "Download (${formatStorageBytes(sudachiSizeBytes)} → ${formatStorageBytes(sudachiUnpackedBytes)})",
                onDownload = onDownloadSudachi,
                onRemove = { confirmAction = "remove_sudachi" },
            )
        }

        Text(
            "Heavy local AI models (translation, writing-style rating, Qwen3-TTS) remain desktop-only; sync analysis and export .hbook audiobooks from desktop.",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }

    HorizontalDivider(color = p.border)

    SectionHeading("App storage")
    val snap = usage
    if (snap == null) {
        Text("Calculating storage…", color = p.muted)
    } else {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            StorageRow(
                "Books and covers",
                "${snap.booksCount} book${if (snap.booksCount == 1) "" else "s"}",
                formatStorageBytes(snap.booksBytes),
            )
            StorageRow(
                "Dictionaries",
                "${snap.dictsCount} dictionar${if (snap.dictsCount == 1) "y" else "ies"}",
                formatStorageBytes(snap.dictsBytes),
            )
            val modelNames = buildList {
                if (showLtpCard) add("LTP")
                if (showKiwiCard) add("Kiwi")
                if (showSudachiCard) add("Sudachi")
                add("PP-OCR")
            }.joinToString(", ")
            StorageRow(
                "Downloaded models",
                modelNames,
                formatStorageBytes(snap.modelsBytes),
            )
            StorageRow(
                "Reader fonts",
                "Downloaded and custom font files",
                formatStorageBytes(snap.fontsBytes),
            )
            StorageRow(
                title = "Analysis cache",
                detail = "Cached book word profiles (rebuilds automatically)",
                sizeText = formatStorageBytes(snap.analysisCacheBytes),
                actionLabel = if (snap.analysisCacheBytes > 0L) "Clear" else null,
                onAction = {
                    scope.launch {
                        val n = onClearAnalysisCache()
                        statusMessage = if (n > 0) "Cleared $n cached analysis profile${if (n == 1) "" else "s"}." else "Analysis cache is already empty."
                        refreshKey++
                    }
                },
            )
            StorageRow(
                title = "Book audio cache",
                detail = if (visStorageFlags.hasZh) "Offline .hbook, DuChinese, and Azure TTS clips" else "Offline .hbook and Azure TTS clips",
                sizeText = formatStorageBytes(snap.audioCacheBytes),
                actionLabel = if (snap.audioCacheBytes > 0L) "Clear" else null,
                onAction = { confirmAction = "clear_audio" },
            )
            if (snap.reviewCardsBytes > 0L || snap.reviewMediaBytes > 0L || snap.reviewBackupsBytes > 0L) {
                StorageRow(
                    "Review cards",
                    "Flashcards database and review history",
                    formatStorageBytes(snap.reviewCardsBytes),
                )
                StorageRow(
                    "Review media",
                    "Pictures and sounds used on flashcards",
                    formatStorageBytes(snap.reviewMediaBytes),
                )
                StorageRow(
                    "Review backups",
                    "Up to 7 daily copies and 7 pre-import copies",
                    formatStorageBytes(snap.reviewBackupsBytes),
                )
            }
            HorizontalDivider(color = p.border.soft(0.6f))
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Total app data", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                Text(formatStorageBytes(snap.totalBytes), style = MaterialTheme.typography.titleSmall, color = p.accentText)
            }
        }
    }

    val revSum = reviewSummary
    val revExists = revSum?.optBoolean("exists", false) == true
    if (offlineLibrary.review.enabled || revExists) {
        HorizontalDivider(color = p.border)
        SectionHeading("Review storage")
        if (revSum != null) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                StorageRow(
                    "Cards database",
                    "${revSum.optInt("notes")} notes · ${revSum.optInt("cards")} cards · ${revSum.optInt("reviews")} reviews",
                    formatStorageBytes(revSum.optLong("cards_db_bytes")),
                )
                val mediaFiles = revSum.optInt("media_files")
                StorageRow(
                    "Card pictures and audio",
                    "$mediaFiles ${if (mediaFiles == 1) "file" else "files"}",
                    formatStorageBytes(revSum.optLong("media_bytes")),
                )
                val backupFiles = revSum.optInt("backup_files")
                StorageRow(
                    "Automatic backups",
                    "$backupFiles ${if (backupFiles == 1) "copy" else "copies"} (up to 7 daily + 7 pre-import)",
                    formatStorageBytes(revSum.optLong("backup_bytes")),
                )
            }
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            androidx.compose.material3.OutlinedButton(
                onClick = {
                    reviewBusy = true
                    scope.launch {
                        val res = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                            runCatching {
                                val o = org.json.JSONObject(
                                    io.github.caocaochan.hanstat.readerbridge.reviewFindUnusedMediaJson(context.filesDir.path),
                                )
                                o.optInt("files") to o.optLong("bytes")
                            }
                        }
                        reviewBusy = false
                        res.onSuccess { (files, bytes) ->
                            reviewUnused = files to bytes
                            statusMessage = if (files == 0) {
                                "No unused card media found."
                            } else {
                                "Found $files unused media file${if (files == 1) "" else "s"} (${formatStorageBytes(bytes)})."
                            }
                        }.onFailure { statusMessage = it.message ?: "Could not scan card media." }
                    }
                },
                enabled = !reviewBusy,
            ) { Text(if (reviewBusy) "Working…" else "Find unused media") }
            val unused = reviewUnused
            if (unused != null && unused.first > 0) {
                Button(
                    onClick = {
                        reviewBusy = true
                        scope.launch {
                            val res = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                                runCatching {
                                    val o = org.json.JSONObject(
                                        io.github.caocaochan.hanstat.readerbridge.reviewRemoveUnusedMediaJson(context.filesDir.path),
                                    )
                                    o.optInt("files") to o.optLong("bytes")
                                }
                            }
                            reviewBusy = false
                            res.onSuccess { (files, bytes) ->
                                reviewUnused = 0 to 0L
                                statusMessage = "Removed $files unused media file${if (files == 1) "" else "s"} (freed ${formatStorageBytes(bytes)})."
                                refreshKey++
                            }.onFailure { statusMessage = it.message ?: "Could not remove unused media." }
                        }
                    },
                    enabled = !reviewBusy,
                ) { Text("Remove ${unused.first} unused") }
            }
            if (revSum != null && revSum.optInt("backup_files") > 0) {
                androidx.compose.material3.OutlinedButton(
                    onClick = {
                        reviewBusy = true
                        scope.launch {
                            val list = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                                runCatching {
                                    val arr = org.json.JSONArray(
                                        io.github.caocaochan.hanstat.readerbridge.reviewBackupListJson(context.filesDir.path),
                                    )
                                    List(arr.length()) { idx -> arr.getJSONObject(idx) }
                                }.getOrElse { emptyList() }
                            }
                            reviewBusy = false
                            reviewBackups = list
                        }
                    },
                    enabled = !reviewBusy,
                ) { Text("Restore backup…") }
            }
            if (revExists) {
                androidx.compose.material3.OutlinedButton(
                    onClick = {
                        deleteTyped = ""
                        confirmAction = "delete_review_all"
                    },
                    enabled = !reviewBusy,
                    colors = androidx.compose.material3.ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
                ) { Text("Delete all review data…") }
            }
        }
    }

    reviewBackups?.let { copies ->
        AlertDialog(
            onDismissRequest = { reviewBackups = null },
            title = { Text("Restore a Review backup") },
            text = {
                if (copies.isEmpty()) {
                    Text("No automatic Review backups found yet.", color = p.muted)
                } else {
                    PagedColumn(
                        modifier = Modifier,
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            "Pick a backup to replace your current Review cards. A fresh copy of your current cards is saved first.",
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                        val fmt = remember {
                            java.time.format.DateTimeFormatter.ofPattern("d MMM yyyy, HH:mm", java.util.Locale.ENGLISH)
                        }
                        copies.forEach { copy ->
                            val path = copy.optString("path")
                            val at = copy.optLong("at")
                            val why = copy.optString("why", "daily")
                            val size = copy.optLong("size")
                            val whenStr = java.time.Instant.ofEpochMilli(at)
                                .atZone(java.time.ZoneId.systemDefault())
                                .format(fmt)
                            val label = "$whenStr · $why (${formatStorageBytes(size)})"
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                                TextButton(onClick = {
                                    reviewBackups = null
                                    reviewRestoreTarget = path to label
                                }) { Text("Restore") }
                            }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { reviewBackups = null }) { Text("Close") } },
        )
    }

    reviewRestoreTarget?.let { (path, label) ->
        AlertDialog(
            onDismissRequest = { reviewRestoreTarget = null },
            title = { Text("Restore this backup?") },
            text = { Text("Replace your current Review cards with $label? A backup of your current cards will be kept first.") },
            confirmButton = {
                Button(onClick = {
                    reviewRestoreTarget = null
                    reviewBusy = true
                    scope.launch {
                        val ok = runCatching {
                            offlineLibrary.review.closeForReplace()
                            kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                                io.github.caocaochan.hanstat.readerbridge.reviewBackupRestore(
                                    context.filesDir.path,
                                    path,
                                    true,
                                )
                            }
                            offlineLibrary.review.onSynced()
                        }
                        reviewBusy = false
                        statusMessage = ok.fold(
                            { "Restored Review backup ($label)." },
                            { it.message ?: "Could not restore Review backup." },
                        )
                        refreshKey++
                    }
                }) { Text("Restore") }
            },
            dismissButton = { TextButton(onClick = { reviewRestoreTarget = null }) { Text("Cancel") } },
        )
    }

    statusMessage?.let { msg ->
        Text(msg, color = p.green, style = MaterialTheme.typography.bodySmall)
    }

    when (confirmAction) {
        "remove_ltp" -> AlertDialog(
            onDismissRequest = { confirmAction = null },
            title = { Text("Remove LTP model?") },
            text = { Text("Frees ${formatStorageBytes(usage?.ltpBytes ?: ltpSizeBytes)}. Chinese analysis will fall back to Jieba after restarting the app until you download it again.") },
            confirmButton = {
                Button(onClick = {
                    confirmAction = null
                    onRemoveLtp()
                    statusMessage = "Removed LTP model."
                    refreshKey++
                }) { Text("Remove") }
            },
            dismissButton = { TextButton(onClick = { confirmAction = null }) { Text("Cancel") } },
        )
        "remove_kiwi" -> AlertDialog(
            onDismissRequest = { confirmAction = null },
            title = { Text("Remove Kiwi model?") },
            text = { Text("Frees ${formatStorageBytes(usage?.kiwiBytes ?: kiwiUnpackedBytes)}. Korean analysis will fall back to built-in matching until you download it again.") },
            confirmButton = {
                Button(onClick = {
                    confirmAction = null
                    onRemoveKiwi()
                    statusMessage = "Removed Kiwi model."
                    refreshKey++
                }) { Text("Remove") }
            },
            dismissButton = { TextButton(onClick = { confirmAction = null }) { Text("Cancel") } },
        )
        "remove_sudachi" -> AlertDialog(
            onDismissRequest = { confirmAction = null },
            title = { Text("Remove Sudachi dictionary?") },
            text = { Text("Frees ${formatStorageBytes(usage?.sudachiBytes ?: sudachiUnpackedBytes)}. Japanese morphological analysis, furigana generation, and lemma highlights will stay off until you download it again.") },
            confirmButton = {
                Button(onClick = {
                    confirmAction = null
                    onRemoveSudachi()
                    statusMessage = "Removed Sudachi dictionary."
                    refreshKey++
                }) { Text("Remove") }
            },
            dismissButton = { TextButton(onClick = { confirmAction = null }) { Text("Cancel") } },
        )
        "clear_audio" -> AlertDialog(
            onDismissRequest = { confirmAction = null },
            title = { Text("Clear all book audio?") },
            text = { Text("Removes ${formatStorageBytes(usage?.audioCacheBytes ?: 0L)} of cached TTS, DuChinese, and imported .hbook clips. Your books and reading progress stay untouched.") },
            confirmButton = {
                Button(onClick = {
                    confirmAction = null
                    scope.launch {
                        val n = onClearAudioCache()
                        statusMessage = if (n > 0) "Cleared audio cache for $n book${if (n == 1) "" else "s"}." else "Cleared audio cache."
                        refreshKey++
                    }
                }) { Text("Clear audio") }
            },
            dismissButton = { TextButton(onClick = { confirmAction = null }) { Text("Cancel") } },
        )
        "delete_review_all" -> AlertDialog(
            onDismissRequest = { confirmAction = null },
            title = { Text("Delete all review data?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "This permanently removes all flashcards, review history, card pictures and audio, and automatic review backups from this device. Type DELETE to confirm.",
                    )
                    OutlinedTextField(
                        value = deleteTyped,
                        onValueChange = { deleteTyped = it },
                        singleLine = true,
                        placeholder = { Text("Type DELETE") },
                    )
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        confirmAction = null
                        reviewBusy = true
                        scope.launch {
                            val res = runCatching { offlineLibrary.review.deleteAllData() }
                            reviewBusy = false
                            reviewUnused = null
                            res.onSuccess {
                                statusMessage = "All review data deleted."
                                refreshKey++
                            }.onFailure {
                                statusMessage = it.message ?: "Could not delete review data."
                            }
                        }
                    },
                    enabled = deleteTyped.trim() == "DELETE",
                    colors = androidx.compose.material3.ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                ) { Text("Delete everything") }
            },
            dismissButton = { TextButton(onClick = { confirmAction = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun ComicSettings(offlineLibrary: OfflineLibraryModel) {
    val comics = offlineLibrary.comics
    val state = offlineLibrary.comicOcrState
    var removing by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { offlineLibrary.refreshComicOcr() }
    SettingSwitch(
        "Comics (Experimental)",
        "Adds a Comics tab for CBZ, CBR and folders of pictures, where you can look up words in the picture. It is new: expect mistakes, and parts that still change.",
        comics.enabled, comics::enable,
    )
    if (comics.enabled) SettingSwitch(
        "Keep copies of added comics",
        "Copies every comic you add into 夜读. Off, 夜读 reads the files where they are.",
        comics.keepCopies, comics::keepCopies,
    )
    // Also when the tab is off, so that the space can be freed.
    val bytes = remember(state) { offlineLibrary.comicOcrStore.diskSizeBytes() }
    if (state != null && (comics.enabled || bytes > 0)) {
        StorageModelCard(
            title = "Text recognition (PP-OCRv6)",
            description = "Reads the text in comics, with models of their own for Japanese and Korean, so you can look up words on the page. Runs on this device and sends nothing.",
            state = state,
            diskBytes = bytes,
            downloadLabel = "Download (${formatStorageBytes(remember(state) { offlineLibrary.comicOcrStore.downloadBytes() })})",
            onDownload = offlineLibrary::downloadComicOcr,
            onRemove = { removing = true },
        )
        if (removing) AlertDialog(
            onDismissRequest = { removing = false },
            title = { Text("Remove text recognition?") },
            text = { Text("Frees ${formatStorageBytes(bytes)}. Pages already read keep their text. New pages need it downloaded again.") },
            confirmButton = {
                Button(onClick = { removing = false; offlineLibrary.removeComicOcr() }) { Text("Remove") }
            },
            dismissButton = { TextButton(onClick = { removing = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun SettingSwitch(title: String, detail: String, on: Boolean, onChange: (Boolean) -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = onChange),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = p.text, style = MaterialTheme.typography.titleSmall)
            Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        YeduSwitch(on, null)
    }
}

@Composable
private fun StorageModelCard(
    title: String,
    description: String,
    state: LtpModelState,
    diskBytes: Long,
    downloadLabel: String,
    onDownload: () -> Unit,
    onRemove: () -> Unit,
    unsupportedReason: String? = null,
) {
    val p = LocalYedu.current
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(p.surface)
            .border(1.dp, p.border, RoundedCornerShape(12.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            if (diskBytes > 0L) {
                Text(formatStorageBytes(diskBytes), style = MaterialTheme.typography.labelMedium, color = p.muted)
            }
        }
        Text(description, color = p.muted, style = MaterialTheme.typography.bodySmall)
        if (unsupportedReason != null && state != LtpModelState.Ready) {
            Text(unsupportedReason, color = p.muted, style = MaterialTheme.typography.bodySmall)
            if (diskBytes > 0L) {
                TextButton(onClick = onRemove) { Text("Remove", color = p.red) }
            }
            return
        }
        when (state) {
            LtpModelState.Missing -> {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = onDownload) { Text(downloadLabel) }
                    // The model of an earlier version.
                    if (diskBytes > 0L) {
                        TextButton(onClick = onRemove) { Text("Remove", color = p.red) }
                    }
                }
            }
            is LtpModelState.Downloading -> {
                LinearProgressIndicator(progress = { state.fraction.coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth())
                Text("Downloading… ${(state.fraction * 100).roundToInt()}%", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            LtpModelState.Loading -> {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                Text("Loading model…", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            LtpModelState.Ready -> {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text("Installed & ready", color = p.green, style = MaterialTheme.typography.labelMedium)
                    TextButton(onClick = onRemove) { Text("Remove", color = p.red) }
                }
            }
            is LtpModelState.Failed -> {
                OperationStatus(state.message, failed = true)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = onDownload) { Text("Retry download") }
                    if (diskBytes > 0L) {
                        TextButton(onClick = onRemove) { Text("Remove", color = p.red) }
                    }
                }
            }
        }
    }
}

@Composable
private fun StorageRow(
    title: String,
    detail: String,
    sizeText: String,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyMedium)
            Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Text(sizeText, style = MaterialTheme.typography.bodySmall, color = p.muted)
        if (actionLabel != null && onAction != null) {
            TextButton(onClick = onAction) { Text(actionLabel) }
        }
    }
}

/** Desktop ⚙ Settings › Mascot: design picker, switching at random, the night window. */
@Composable
private fun MascotSettings(prefs: android.content.SharedPreferences, onChanged: () -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val p = LocalYedu.current
    var m by remember { mutableStateOf(MascotPrefs.load(context)) }
    fun save(next: MascotPrefs) {
        fun MascotPrefs.look() = Triple(scaleStep, offsetXDp, offsetYDp)
        val look = next.look() != m.look()
        val rest = next != m.copy(scaleStep = next.scaleStep, offsetXDp = next.offsetXDp, offsetYDp = next.offsetYDp)
        m = next
        prefs.edit()
            .putInt("mascot_design", next.design)
            .putBoolean("mascot_shuffle", next.shuffle)
            .putInt("mascot_shuffle_every", next.every)
            .putInt("mascot_night", next.nightStart)
            .putInt("mascot_night_end", next.nightEnd)
            .putInt("mascot_scale", next.scaleStep)
            .putBoolean("mascot_in_reader", next.inReader)
            .putBoolean("mascot_goal_cheer", next.goalCheer)
            .putFloat("mascot_offset_x", next.offsetXDp)
            .putFloat("mascot_offset_y", next.offsetYDp)
            .apply()
        if (look) SyncHooks.touchSettingTs(context, "app_appearance")
        if (rest) onChanged()
    }
    // Mascots stay selectable across all languages, ordered with studied/visible languages first.
    val visMascotCodes = LocalVisibleLangCodes.current
    val langTabs = remember(visMascotCodes) {
        val base = mascotLangTabs()
        val byTag = base.associateBy { it.tag }
        buildList {
            visMascotCodes.forEach { code -> byTag[code]?.let { if (it !in this) add(it) } }
            base.forEach { if (it !in this) add(it) }
        }
    }
    var selectedLangTag by remember { mutableStateOf(mascotDesignLangTag(m.design)) }
    val activeTab = langTabs.firstOrNull { it.tag == selectedLangTag } ?: langTabs.first()
    val selectedLangTab = langTabs.firstOrNull { it.tag == mascotDesignLangTag(m.design) }
    val thumbs by androidx.compose.runtime.produceState(
        mascotCachedThumbnailsFor(activeTab.designs),
        activeTab.tag,
    ) {
        val cached = mascotCachedThumbnailsFor(activeTab.designs)
        value = cached
        if (cached.size < activeTab.designs.count()) {
            value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                mascotThumbnailsFor(context, activeTab.designs)
            }
        }
    }
    // Live pixel-crisp preview card so users can judge design & size without closing Settings.
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border, RoundedCornerShape(12.dp))
            .padding(14.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        MascotSpeechBubble(mascotPreviewGreeting(m.design))
        MascotLivePreview(m.design, isNight(m.nightStart, m.nightEnd), m.scaleStep)
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Size", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
        val sprite = mascotSize(m.design, m.scaleStep)
        val dimensions = with(LocalDensity.current) { "${sprite.width.roundToPx()}×${sprite.height.roundToPx()} px" }
        Text("${m.scaleStep}× · $dimensions", color = p.accentText, style = MaterialTheme.typography.labelLarge)
    }
    YeduSlider(
        state = rememberSyncedSliderState(m.scaleStep.toFloat(), MASCOT_SCALE_MIN.toFloat()..MASCOT_SCALE_MAX.toFloat(), steps = MASCOT_SCALE_MAX - MASCOT_SCALE_MIN - 1),
        onValueChange = { save(m.copy(scaleStep = it.roundToInt().coerceIn(MASCOT_SCALE_MIN, MASCOT_SCALE_MAX))) },
    )
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Design", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
        Text(
            listOfNotNull(mascotDesignName(m.design), selectedLangTab?.nativeName).joinToString(" · "),
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }
    YeduTabRow(
        tabs = langTabs,
        selectedTab = activeTab,
        label = { it.nativeName },
        onSelect = { selectedLangTag = it.tag },
        scrollable = true,
    )
    val picker = mascotPickerSize(cropped = true)
    FlowRow(
        Modifier.fillMaxWidth().padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        activeTab.designs.forEach { d ->
            val thumb = thumbs[d]
            val selected = d == m.design
            val name = remember(d) { mascotDesignName(d) }
            Column(
                modifier = Modifier
                    .width(picker.cardWidth)
                    .heightIn(min = maxOf(90.dp, picker.frame.height + 36.dp))
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (selected) p.accent.tint(0.22f) else p.surface)
                    .border(if (selected) 2.dp else 1.dp, if (selected) p.accent else p.border, RoundedCornerShape(10.dp))
                    .clickable {
                        // A hand pick restarts the shuffle's timer, as on desktop.
                        prefs.edit().putLong("mascot_shuffled_at", System.currentTimeMillis()).apply()
                        selectedLangTag = activeTab.tag
                        save(m.copy(design = d))
                    }
                    .padding(horizontal = 4.dp, vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
            ) {
                if (thumb != null) {
                    androidx.compose.foundation.Image(
                        thumb,
                        contentDescription = name,
                        filterQuality = androidx.compose.ui.graphics.FilterQuality.None,
                        modifier = Modifier.requiredSize(picker.frame),
                    )
                } else {
                    Box(Modifier.requiredSize(picker.frame))
                }
                Text(
                    name,
                    style = MaterialTheme.typography.labelSmall,
                    color = if (selected) p.accentText else p.muted,
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                )
            }
        }
    }
    AnalysisCheckRow("Switch at random", "Another design now and then", m.shuffle) {
        if (it) prefs.edit().putLong("mascot_shuffled_at", 0).apply()
        save(m.copy(shuffle = it))
    }
    if (m.shuffle) {
        var step by remember { mutableFloatStateOf(shuffleStep(m.every).toFloat()) }
        Column(Modifier.fillMaxWidth().pageRow(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(shuffleLabel(shuffleMinutes(step.toInt())), color = p.muted, style = MaterialTheme.typography.bodySmall)
            YeduSlider(
                state = rememberSyncedSliderState(step, 0f..(SHUFFLE_STEPS - 1).toFloat()),
                onValueChange = { step = it.roundToInt().toFloat() },
                onValueChangeFinished = { save(m.copy(every = shuffleMinutes(step.toInt()))) },
            )
        }
    }
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("Night look", style = MaterialTheme.typography.titleSmall)
            Text("Fireflies and night lines", color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        MinuteButton("From", m.nightStart) { save(m.copy(nightStart = it)) }
        MinuteButton("to", m.nightEnd) { save(m.copy(nightEnd = it)) }
    }
    AnalysisCheckRow(
        "Show mascot in Reader",
        "Keep the mascot visible in the reader corner while reading",
        m.inReader,
    ) { save(m.copy(inReader = it)) }
    AnalysisCheckRow(
        "Cheer on daily goal",
        "Slide in briefly to celebrate when you reach your daily reading goal",
        m.goalCheer,
    ) { save(m.copy(goalCheer = it)) }
    Text(
        "Tip: drag the mascot on Home to move him to a custom corner.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    if (m.hasCustomPosition) {
        androidx.compose.material3.OutlinedButton(onClick = {
            save(m.copy(offsetXDp = 0f, offsetYDp = 0f))
        }) { Text("Reset Home position") }
    }
}

@Composable
private fun MinuteButton(label: String, minutes: Int, onPick: (Int) -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    androidx.compose.material3.OutlinedButton(onClick = {
        android.app.TimePickerDialog(context, { _, h, min -> onPick(h * 60 + min) }, minutes / 60, minutes % 60, true).apply {
            if (BuildConfig.EREADER_BUILD) window?.clearFlags(android.view.WindowManager.LayoutParams.FLAG_DIM_BEHIND)
        }.show()
    }) { Text("$label %02d:%02d".format(minutes / 60, minutes % 60)) }
}

internal object CrashLogStore {
    @Volatile
    private var installed = false

    private fun logFile(context: android.content.Context): java.io.File =
        java.io.File(java.io.File(context.applicationContext.filesDir, "logs"), "last_crash.txt")

    fun install(context: android.content.Context) {
        if (installed) return
        installed = true
        val appCtx = context.applicationContext
        // Android keeps this with the reason why the app ended.
        if (android.os.Build.VERSION.SDK_INT >= 30) quietly {
            appCtx.getSystemService(android.app.ActivityManager::class.java)
                ?.setProcessStateSummary(BuildConfig.VERSION_NAME.toByteArray())
        }
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            quietly {
                val file = logFile(appCtx)
                file.parentFile?.mkdirs()
                val sw = java.io.StringWriter()
                throwable.printStackTrace(java.io.PrintWriter(sw))
                val ts = java.time.Instant.now().toString()
                val text = buildString {
                    appendLine("Timestamp: $ts")
                    appendLine("Version: ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})")
                    appendLine("Android: ${android.os.Build.VERSION.RELEASE} (SDK ${android.os.Build.VERSION.SDK_INT})")
                    appendLine("Device: ${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}")
                    appendLine("Thread: ${thread.name}")
                    appendLine()
                    append(sw.toString())
                }
                file.writeText(text, Charsets.UTF_8)
            }
            previous?.uncaughtException(thread, throwable)
        }
    }

    fun read(context: android.content.Context): String? {
        val f = logFile(context)
        if (!f.isFile) return null
        return runCatching { f.readText(Charsets.UTF_8).trim().ifEmpty { null } }.getOrNull()
    }

    fun writeSampleForTest(context: android.content.Context, content: String) {
        val f = logFile(context)
        f.parentFile?.mkdirs()
        f.writeText(content, Charsets.UTF_8)
    }

    fun clear(context: android.content.Context) {
        quietly { logFile(context).delete() }
    }

    /** Why Android last ended the app. The log above misses these: no Kotlin code runs when memory or native code fails. */
    fun exits(context: android.content.Context): List<String> {
        if (android.os.Build.VERSION.SDK_INT < 30) return emptyList()
        val manager = context.getSystemService(android.app.ActivityManager::class.java) ?: return emptyList()
        return runCatching {
            manager.getHistoricalProcessExitReasons(null, 0, 20).mapNotNull { e ->
                val why = when (e.reason) {
                    android.app.ApplicationExitInfo.REASON_CRASH -> "Crash"
                    android.app.ApplicationExitInfo.REASON_CRASH_NATIVE -> "Crash in native code"
                    android.app.ApplicationExitInfo.REASON_ANR -> "Stopped responding"
                    android.app.ApplicationExitInfo.REASON_LOW_MEMORY -> "Closed by Android for low memory"
                    android.app.ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "Closed by Android for using too much"
                    android.app.ApplicationExitInfo.REASON_SIGNALED -> "Closed by signal ${e.status}"
                    else -> return@mapNotNull null
                }
                val open = e.importance <= android.app.ActivityManager.RunningAppProcessInfo.IMPORTANCE_VISIBLE
                "${java.time.Instant.ofEpochMilli(e.timestamp)} · $why · ${if (open) "in use" else "in the background"} · ${e.rss / 1024} MB" +
                    e.description?.let { " · $it" }.orEmpty() +
                    e.processStateSummary?.let { " · ${it.decodeToString()}" }.orEmpty()
            }.take(5)
        }.getOrDefault(emptyList())
    }

    /** Where the last crashes in native code happened, newest first. Android 12 and later keep them for the app. */
    fun nativeCrashes(context: android.content.Context): List<String> {
        if (android.os.Build.VERSION.SDK_INT < 31) return emptyList()
        val manager = context.getSystemService(android.app.ActivityManager::class.java) ?: return emptyList()
        return runCatching {
            manager.getHistoricalProcessExitReasons(null, 0, 20)
                .filter { it.reason == android.app.ApplicationExitInfo.REASON_CRASH_NATIVE }
                .take(3)
                .mapNotNull { e ->
                    val trace = runCatching { e.traceInputStream?.use { it.readBytes() } }.getOrNull()?.let(::nativeCrashTrace)
                    trace?.let { "${java.time.Instant.ofEpochMilli(e.timestamp)}\n$it" }
                }
        }.getOrDefault(emptyList())
    }

    fun buildDiagnosticsText(
        context: android.content.Context,
        ltpLabel: String,
        kiwiLabel: String,
        crashLog: String?,
    ): String = buildString {
        appendLine("夜读 (Yedu) for Android Diagnostics")
        appendLine("Version: ${BuildConfig.VERSION_NAME} (code ${BuildConfig.VERSION_CODE})")
        appendLine("Package: ${BuildConfig.APPLICATION_ID}")
        appendLine("Android: ${android.os.Build.VERSION.RELEASE} (API ${android.os.Build.VERSION.SDK_INT})")
        appendLine("Device: ${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}")
        appendLine("ABIs: ${android.os.Build.SUPPORTED_ABIS.joinToString(", ")}")
        appendLine("Chinese segmenter: $ltpLabel")
        appendLine("Korean morphology: $kiwiLabel")
        if (!crashLog.isNullOrBlank()) {
            appendLine()
            appendLine("--- Last crash log ---")
            appendLine(crashLog)
        }
        val exits = exits(context)
        if (exits.isNotEmpty()) {
            appendLine()
            appendLine("--- Recent unexpected exits ---")
            exits.forEach(::appendLine)
        }
        val native = nativeCrashes(context)
        if (native.isNotEmpty()) {
            appendLine()
            appendLine("--- Crashes in native code ---")
            appendLine(native.joinToString("\n\n"))
        }
    }.trimEnd()
}

@Composable
private fun HowAnalysisWorksScreen() {
    val p = LocalYedu.current
    @Composable
    fun InfoCard(title: String, body: String) {
        Column(
            Modifier
                .fillMaxWidth()
                .pageGroup()
                .clip(RoundedCornerShape(14.dp))
                .background(p.mantle)
                .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(body, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
    }

    SectionHeading("How analysis works")
    Text(
        "夜读 analyses every book locally on your device using the same Rust pipeline as the desktop app.",
        color = p.muted,
    )
    InfoCard(
        "1. Segmentation & morphology",
        "Chinese books are split into words using the LTP neural segmenter (once downloaded in Storage & models) or Jieba as a fast built-in fallback. You can switch the default in Analysis options or override it per book. Korean books use Kiwi morphology to lemmatise verbs/adjectives and separate particles and grammar endings. Names and custom word lists are applied before counting so character names stay whole.",
    )
    InfoCard(
        "2. Vocabulary coverage & difficulty bands",
        "Coverage is the share of all word occurrences in a book that you already know (from curriculum levels, manual marks, word lists, books marked read, and Anki young/mature cards). Difficulty bands map directly to coverage: Easy (98%+), Comfortable (95–98%), Moderate (90–95%), Challenging (85–90%), Hard (80–85%), and Very hard (<80%).",
    )
    InfoCard(
        "3. Hapax exclusion & milestones",
        "Enable “Leave out words that occur only once” in Analysis options if you want one-off names and rare words excluded from coverage percentages and milestones. Coverage milestones show how many of the book’s most frequent unknown words you would need to learn to reach 80%, 90%, 95%, 98%, and 99%.",
    )
    InfoCard(
        "4. Learning from reading & Reading path",
        "Marking a book as read estimates which frequent words you absorbed (controlled by minimum meetings and share retained) and also tracks words repeated across multiple finished books. You can also mark a book read without adding words, or take back individual words in Vocabulary › Learned. Reading path uses these counts to suggest the smoothest reading order across your shelf.",
    )
    InfoCard(
        "5. Reading speed & time estimates",
        "Active reading speed (characters or words per minute) is measured automatically from timed sessions over the last 30 days. You can set a manual speed per language in Reading goal & speed, and choose whether read-along audio counts toward speed or your daily goal.",
    )
}

@Composable
private fun SystemInfoScreen(
    ltpState: LtpModelState,
    kiwiState: LtpModelState,
    kiwiUnsupportedReason: String? = null,
    totalRamBytes: Long = 0L,
    sudachiState: LtpModelState = LtpModelState.Missing,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    var crashLog by remember { mutableStateOf(CrashLogStore.read(context)) }
    var status by remember { mutableStateOf<String?>(null) }
    val zhSeg = remember(ltpState) {
        runCatching { io.github.caocaochan.hanstat.readerbridge.chineseSegmenterLabel() }.getOrDefault("Jieba")
    }
    val koSeg = when (kiwiState) {
        LtpModelState.Ready -> "Kiwi (loaded)"
        is LtpModelState.Downloading -> "Kiwi (downloading)"
        LtpModelState.Loading -> "Kiwi (loading)"
        is LtpModelState.Failed -> "Kiwi (failed)"
        LtpModelState.Missing -> if (kiwiUnsupportedReason != null) {
            "Fallback (Kiwi unavailable on this device)"
        } else {
            "Eojeol fallback (Kiwi not downloaded)"
        }
    }
    val jaSeg = when (sudachiState) {
        LtpModelState.Ready -> "Sudachi (loaded)"
        is LtpModelState.Downloading -> "Sudachi (downloading)"
        LtpModelState.Loading -> "Sudachi (loading)"
        is LtpModelState.Failed -> "Sudachi (failed)"
        LtpModelState.Missing -> "Not downloaded"
    }

    SectionHeading("System info")
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        val visSysFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
        val rows = buildList {
            add("Flavor" to if (BuildConfig.EREADER_BUILD) "E-Ink (ereader)" else "Standard")
            add("Version" to "${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})")
            add("Package" to BuildConfig.APPLICATION_ID)
            add("Android" to "${android.os.Build.VERSION.RELEASE} (API ${android.os.Build.VERSION.SDK_INT})")
            add("Device" to "${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}")
            if (totalRamBytes > 0L) add("RAM" to formatRamGb(totalRamBytes))
            add("ABIs" to android.os.Build.SUPPORTED_ABIS.joinToString(", "))
            if (visSysFlags.hasZh || ltpState != LtpModelState.Missing) add("Chinese segmenter" to zhSeg)
            if (visSysFlags.hasKo || kiwiState != LtpModelState.Missing) add("Korean analyser" to koSeg)
            if (visSysFlags.hasJa || sudachiState != LtpModelState.Missing) add("Japanese analyser" to jaSeg)
        }
        rows.forEach { (k, v) ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(k, color = p.muted, style = MaterialTheme.typography.bodySmall)
                Text(v, style = MaterialTheme.typography.bodySmall)
            }
        }
    }

    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = {
            val diag = CrashLogStore.buildDiagnosticsText(context, zhSeg, koSeg, crashLog)
            val cm = context.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as? android.content.ClipboardManager
            cm?.setPrimaryClip(android.content.ClipData.newPlainText("Yedu diagnostics", diag))
            status = "Copied diagnostics to clipboard."
        }) {
            Symbol(Glyph.Copy, p.onAccent, 16)
            Spacer(Modifier.width(6.dp))
            Text("Copy diagnostics")
        }
        if (!crashLog.isNullOrBlank()) {
            androidx.compose.material3.OutlinedButton(onClick = {
                CrashLogStore.clear(context)
                crashLog = null
                status = "Crash log cleared."
            }) { Text("Clear crash log") }
        }
    }
    status?.let { OperationStatus(it, failed = false) }

    val exits = remember { CrashLogStore.exits(context) }
    if (exits.isNotEmpty()) {
        HorizontalDivider(color = p.border.soft(0.6f))
        SectionHeading("Recent unexpected exits")
        exits.forEach { Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall) }
    }

    HorizontalDivider(color = p.border.soft(0.6f))
    SectionHeading("Last crash log")
    if (crashLog.isNullOrBlank()) {
        Text("No crashes recorded on this device.", color = p.muted)
    } else {
        Column(
            Modifier
                .fillMaxWidth()
                .pageGroup()
                .clip(RoundedCornerShape(12.dp))
                .background(p.mantle)
                .border(1.dp, p.red.soft(0.45f), RoundedCornerShape(12.dp))
                .padding(12.dp),
        ) {
            Text(
                crashLog!!,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
            )
        }
    }
}
