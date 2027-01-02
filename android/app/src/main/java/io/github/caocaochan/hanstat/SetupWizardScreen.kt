package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import kotlinx.coroutines.CancellationException
import androidx.compose.foundation.Image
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
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.FontDownload
import java.io.File

/**
 * Full-screen Material 3 Adaptive Setup Wizard supporting both:
 * - First-Run / Rerun (9 progressive steps; merges Android's Early Version notice into Welcome)
 * - New-Language Mini-Wizard (`SetupWizardMode.AddLanguages`, compact per-language steps)
 *
 * Adapts smoothly across Compact (phone), Medium/Expanded (tablet/foldable two-pane rail),
 * and E-Ink (`LocalYeduSurface` / `LocalYeduMotion`).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SetupWizardScreen(
    mode: SetupWizardMode,
    offlineLibrary: OfflineLibraryModel,
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    readingGoalMinutes: Int,
    onReadingGoalMinutes: (Int) -> Unit,
    onOpenDropbox: () -> Unit,
    onOpenLanSync: () -> Unit,
    onFinish: (commitLanguages: Boolean, selectedCodes: List<String>) -> Unit,
    beginPredictiveClose: (() -> ScreenTransitionController<*>.PredictiveBackSession)? = null,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val win = LocalWindowSizeClass.current
    val context = LocalContext.current
    val readerPrefs = remember(context) { context.getSharedPreferences("reader", Context.MODE_PRIVATE) }

    val kiwiSupported = remember { offlineLibrary.kiwiStore.isSupported() }
    val kiwiUnsupportedReason = remember { offlineLibrary.kiwiStore.unsupportedReason() }
    val availableModels = remember(kiwiSupported) {
        SetupWizardLogic.availableModels(BuildConfig.EREADER_BUILD, kiwiSupported)
    }

    val steps = remember(mode, kiwiSupported) {
        SetupWizardLogic.stepsFor(mode, BuildConfig.EREADER_BUILD, kiwiSupported)
    }
    var stepIndex by remember(mode) { mutableIntStateOf(0) }
    val currentStep = steps[stepIndex.coerceIn(0, steps.lastIndex)]

    val initialSelectedCodes = remember(mode) {
        when (mode) {
            is SetupWizardMode.AddLanguages -> mode.languages.map { it.dictCode }.distinct()
            SetupWizardMode.FirstRun -> offlineLibrary.studiedLanguages
            SetupWizardMode.Rerun -> offlineLibrary.studiedLanguages.ifEmpty {
                offlineLibrary.books.map { it.language.dictCode }.distinct().ifEmpty { listOf("zh") }
            }
        }
    }
    var selectedLangCodes by remember(mode) { mutableStateOf(initialSelectedCodes) }
    val selectedCodeSet = remember(selectedLangCodes) { selectedLangCodes.toSet() }

    val installedModels = remember(offlineLibrary.ltpState, offlineLibrary.kiwiState, offlineLibrary.sudachiState) {
        buildSet {
            if (offlineLibrary.ltpState is LtpModelState.Ready || offlineLibrary.ltpStore.isDownloaded()) add(AnalysisModelId.Ltp)
            if (offlineLibrary.kiwiState is LtpModelState.Ready || offlineLibrary.kiwiStore.isDownloaded()) add(AnalysisModelId.Kiwi)
            if (offlineLibrary.sudachiState is LtpModelState.Ready || offlineLibrary.sudachiStore.isDownloaded()) add(AnalysisModelId.Sudachi)
        }
    }
    val installedDictIds = remember(offlineLibrary.dictionaries) {
        DefaultDictionaries
            .filter { isDefaultDictionaryInstalled(it, offlineLibrary.dictionaries) }
            .map { it.id }
            .toSet()
    }
    val fontStore = remember(context) { ReaderFontStore(context) }
    val installedFontIds = remember(FontDownloads.finished) {
        FontDownloads.catalogue
            .filter { f -> File(fontStore.downloads, f.id).listFiles()?.isNotEmpty() == true }
            .map { it.id }
            .toSet()
    }

    var modelsConsent by remember(mode) { mutableStateOf(DownloadConsent.Undecided) }
    var selectedModels by remember(mode) {
        mutableStateOf(SetupWizardLogic.recommendedModelIds(initialSelectedCodes.toSet(), installedModels, availableModels))
    }
    var dictsConsent by remember(mode) { mutableStateOf(DownloadConsent.Undecided) }
    var selectedDictIds by remember(mode) {
        mutableStateOf(SetupWizardLogic.recommendedDictIds(initialSelectedCodes.toSet(), installedDictIds))
    }
    var showOtherDicts by remember(mode) { mutableStateOf(false) }
    var fontsConsent by remember(mode) { mutableStateOf(DownloadConsent.Undecided) }
    var selectedFontIds by remember(mode) {
        mutableStateOf(SetupWizardLogic.recommendedFontIds(initialSelectedCodes.toSet(), installedFontIds))
    }
    var showOtherFonts by remember(mode) { mutableStateOf(false) }

    var vocabLangCode by remember(mode) { mutableStateOf(initialSelectedCodes.firstOrNull() ?: "zh") }
    var mascotEnabledState by remember { mutableStateOf(mascotEnabled(context)) }
    var mascotDesign by remember { mutableIntStateOf(MascotPrefs.load(context).design) }
    var mascotLangTab by remember(mode) { mutableStateOf(initialSelectedCodes.firstOrNull() ?: "zh") }
    var selectedReaderTheme by remember {
        mutableStateOf(ReaderDefaultsStore(context).get().theme)
    }

    var downloadsStarted by remember(mode) { mutableStateOf(false) }
    var queuedItems by remember(mode) { mutableStateOf<List<WizardDownloadItem>>(emptyList()) }

    fun reseedRecommendations(codes: List<String>) {
        val set = codes.toSet()
        selectedModels = SetupWizardLogic.recommendedModelIds(set, installedModels, availableModels)
        selectedDictIds = SetupWizardLogic.recommendedDictIds(set, installedDictIds)
        selectedFontIds = SetupWizardLogic.recommendedFontIds(set, installedFontIds)
        if (vocabLangCode !in set && codes.isNotEmpty()) vocabLangCode = codes.first()
        if (mascotLangTab.isBlank() && codes.isNotEmpty()) mascotLangTab = codes.first()
    }

    fun buildQueue(): List<WizardDownloadItem> = buildList {
        if (modelsConsent == DownloadConsent.Yes) {
            availableModels.forEach { m ->
                if (m in selectedModels && m !in installedModels) {
                    val bytes = when (m) {
                        AnalysisModelId.Ltp -> offlineLibrary.ltpStore.sizeBytes
                        AnalysisModelId.Kiwi -> offlineLibrary.kiwiStore.sizeBytes
                        AnalysisModelId.Sudachi -> offlineLibrary.sudachiStore.zipSizeBytes
                    }
                    add(
                        WizardDownloadItem(
                            key = "model:${m.id}",
                            title = m.title,
                            subtitle = "Analysis model",
                            sizeMb = bytes.toDouble() / 1_000_000.0,
                            kind = WizardDownloadKind.Model(m),
                        ),
                    )
                }
            }
        }
        if (dictsConsent == DownloadConsent.Yes) {
            DefaultDictionaries.forEach { spec ->
                if (spec.id in selectedDictIds && spec.id !in installedDictIds) {
                    add(
                        WizardDownloadItem(
                            key = "dict:${spec.id}",
                            title = spec.title,
                            subtitle = "${spec.languageLabel} dictionary",
                            sizeMb = null,
                            kind = WizardDownloadKind.Dict(spec),
                        ),
                    )
                }
            }
        }
        if (fontsConsent == DownloadConsent.Yes) {
            FontDownloads.catalogue.forEach { font ->
                if (font.id in selectedFontIds && font.id !in installedFontIds) {
                    val bytes = font.files.sumOf { it.size.toLong() }
                    add(
                        WizardDownloadItem(
                            key = "font:${font.id}",
                            title = font.label,
                            subtitle = "Reader font",
                            sizeMb = bytes.toDouble() / 1_000_000.0,
                            kind = WizardDownloadKind.Font(font.id, font.family),
                        ),
                    )
                }
            }
        }
    }

    val previewQueue = remember(
        modelsConsent, selectedModels, installedModels,
        dictsConsent, selectedDictIds, installedDictIds,
        fontsConsent, selectedFontIds, installedFontIds,
    ) { buildQueue() }
    val previewMb = remember(previewQueue) { previewQueue.mapNotNull { it.sizeMb }.sum() }

    fun startSelectedDownloads() {
        val items = buildQueue()
        queuedItems = items
        downloadsStarted = true
        // Save studied languages immediately so continuing in background preserves setup.
        if (selectedLangCodes.isNotEmpty()) {
            when (mode) {
                is SetupWizardMode.AddLanguages -> offlineLibrary.addStudiedLanguages(selectedLangCodes)
                SetupWizardMode.FirstRun, SetupWizardMode.Rerun -> offlineLibrary.updateStudiedLanguages(selectedLangCodes)
            }
        }
        items.forEach { item ->
            when (val k = item.kind) {
                is WizardDownloadKind.Model -> when (k.model) {
                    AnalysisModelId.Ltp -> offlineLibrary.downloadLtpModel()
                    AnalysisModelId.Kiwi -> offlineLibrary.downloadKiwiModel()
                    AnalysisModelId.Sudachi -> offlineLibrary.downloadSudachiModel()
                }
                is WizardDownloadKind.Dict -> offlineLibrary.installDefaultDictionary(k.spec)
                is WizardDownloadKind.Font -> {
                    val spec = FontDownloads.catalogue.firstOrNull { it.id == k.id }
                    if (spec != null) {
                        // The font someone picks here is the one their books open in,
                        // unless they have chosen another before.
                        val languages = selectedLangCodes
                            .filter { code -> SetupWizardLogic.fontMatchesLanguages(spec.lang, setOf(code)) }
                            .map(BookLanguage::fromTag)
                        FontDownloads.start(context, spec) { info ->
                            if (info != null) {
                                var pickedAny = false
                                for (language in languages) {
                                    if (ReaderTypefaces.chosen(ReaderFontSlot.Serif, language) == null) {
                                        ReaderTypefaces.choose(
                                            context, ReaderFontSlot.Serif, language, ChosenFont(info.name, info.faces),
                                        )
                                        pickedAny = true
                                    }
                                }
                                if (pickedAny) SyncHooks.touchSettingTs(context, "reader_prefs")
                            }
                        }
                    }
                }
            }
        }
    }

    fun itemStatus(item: WizardDownloadItem): Pair<String, Boolean> = when (val k = item.kind) {
        is WizardDownloadKind.Model -> {
            val st = when (k.model) {
                AnalysisModelId.Ltp -> offlineLibrary.ltpState
                AnalysisModelId.Kiwi -> offlineLibrary.kiwiState
                AnalysisModelId.Sudachi -> offlineLibrary.sudachiState
            }
            when (st) {
                LtpModelState.Ready -> "Done" to true
                LtpModelState.Loading -> "Loading…" to false
                is LtpModelState.Downloading -> "${(st.fraction * 100).toInt()}%" to false
                is LtpModelState.Failed -> "Failed: ${st.message}" to true
                LtpModelState.Missing -> "Queued" to false
            }
        }
        is WizardDownloadKind.Dict -> {
            when {
                isDefaultDictionaryInstalled(k.spec, offlineLibrary.dictionaries) -> "Done" to true
                k.spec.id in offlineLibrary.defaultDictionaryFailures ->
                    "Failed: ${offlineLibrary.defaultDictionaryFailures[k.spec.id]}" to true
                offlineLibrary.installingDefaultDictId == k.spec.id -> "Installing…" to false
                else -> "Queued" to false
            }
        }
        is WizardDownloadKind.Font -> {
            val prog = FontDownloads.progress[k.id]
            val err = FontDownloads.errors[k.id]
            when {
                k.id in installedFontIds -> "Done" to true
                err != null -> "Failed: $err" to true
                prog != null -> "${(prog * 100).toInt()}%" to false
                else -> "Queued" to false
            }
        }
    }

    val allDownloadsDone = downloadsStarted && queuedItems.all { itemStatus(it).second }

    // Returning from Dropbox / LAN sync on Welcome pre-populates studied languages and advances to Models.
    LaunchedEffect(offlineLibrary.studiedLanguages, currentStep, mode) {
        if (mode == SetupWizardMode.FirstRun &&
            currentStep == SetupWizardStep.Welcome &&
            offlineLibrary.studiedLanguages.isNotEmpty()
        ) {
            selectedLangCodes = offlineLibrary.studiedLanguages
            reseedRecommendations(offlineLibrary.studiedLanguages)
            val modelsIdx = steps.indexOf(SetupWizardStep.Models)
            if (modelsIdx >= 0) {
                stepIndex = modelsIdx
            }
        }
    }

    val motion = LocalYeduMotion.current
    val animatedWizard = !BuildConfig.EREADER_BUILD && !surface.eink && motion.enabled
    val stepController = if (!BuildConfig.EREADER_BUILD) {
        rememberScreenTransitionController(stepIndex)
    } else {
        null
    }
    if (stepController != null && !animatedWizard) {
        stepController.snapImmediate(stepIndex)
    }
    val canHandleBack = !downloadsStarted && (stepIndex > 0 || mode != SetupWizardMode.FirstRun)
    val onSystemBack: () -> Unit = {
        if (stepIndex > 0) {
            stepIndex = (stepIndex - 1).coerceAtLeast(0)
        } else if (mode != SetupWizardMode.FirstRun) {
            onFinish(false, selectedLangCodes)
        }
    }
    if (!animatedWizard || stepController == null) {
        BackHandler(enabled = canHandleBack, onBack = onSystemBack)
    } else {
        PredictiveBackHandler(enabled = canHandleBack) { progress ->
            val session = if (stepIndex > 0) {
                stepController.beginPredictiveBack((stepIndex - 1).coerceAtLeast(0))
            } else if (beginPredictiveClose != null) {
                beginPredictiveClose()
            } else {
                stepController.beginPredictiveBack(null)
            }
            try {
                progress.collect { event -> session.onEvent(event) }
                session.onCommit(onSystemBack)
            } catch (_: CancellationException) {
                session.onCancel()
            }
        }
    }

    val wizardTitle = when (mode) {
        SetupWizardMode.FirstRun -> "Welcome to 夜读"
        SetupWizardMode.Rerun -> "Setup Wizard"
        is SetupWizardMode.AddLanguages -> "Set up ${mode.languages.joinToString(" & ") { it.groupLabel }}"
    }

    val ankiPermissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        offlineLibrary.refreshAnkiConnection()
    }
    LaunchedEffect(currentStep) {
        if (currentStep == SetupWizardStep.AnkiAndSync) {
            offlineLibrary.refreshAnkiConnection()
        }
    }

    val renderStepColumn: @Composable (Int, Modifier) -> Unit = { displayIndex, mod ->
        val displayStep = steps[displayIndex.coerceIn(0, steps.lastIndex)]
        Column(mod.fillMaxSize().background(p.base)) {
            // Compact top bar with step progress
            if (!win.useRail) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .padding(horizontal = 20.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            "Step ${displayIndex + 1} of ${steps.size} · ${displayStep.label}",
                            style = MaterialTheme.typography.labelLarge,
                            color = p.muted,
                        )
                        if (!downloadsStarted) {
                            TextButton(
                                onClick = { onFinish(false, selectedLangCodes) },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                            ) {
                                Text(
                                    when (mode) {
                                        SetupWizardMode.FirstRun -> "Skip setup"
                                        SetupWizardMode.Rerun -> "Close"
                                        is SetupWizardMode.AddLanguages -> "Skip"
                                    },
                                    color = p.muted,
                                )
                            }
                        }
                    }
                    LinearProgressIndicator(
                        progress = { (displayIndex + 1).toFloat() / steps.size.coerceAtLeast(1).toFloat() },
                        modifier = Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(99.dp)),
                        color = p.accent,
                        trackColor = p.surface,
                    )
                }
            } else {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .padding(horizontal = 28.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Step ${displayIndex + 1} of ${steps.size}",
                        style = MaterialTheme.typography.labelMedium,
                        color = p.muted,
                    )
                    if (!downloadsStarted) {
                        TextButton(onClick = { onFinish(false, selectedLangCodes) }) {
                            Text(
                                when (mode) {
                                    SetupWizardMode.FirstRun -> "Skip setup"
                                    SetupWizardMode.Rerun -> "Close"
                                    is SetupWizardMode.AddLanguages -> "Skip for now"
                                },
                                color = p.muted,
                            )
                        }
                    }
                }
            }

            // Scrollable step body
            PagedColumn(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
                inner = Modifier
                    .padding(horizontal = if (win.useRail) 28.dp else 20.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                when (displayStep) {
                    SetupWizardStep.Welcome -> WizardWelcomeBody(
                        isFirstRun = mode == SetupWizardMode.FirstRun,
                        appearance = appearance,
                        onAppearance = onAppearance,
                        dropboxConnected = offlineLibrary.dropbox.config.connected,
                        onOpenDropbox = onOpenDropbox,
                        onOpenLanSync = onOpenLanSync,
                        mascotDesign = mascotDesign,
                    )
                    SetupWizardStep.Languages -> WizardLanguagesBody(
                        selectedCodes = selectedCodeSet,
                        onToggle = { code ->
                            val next = if (code in selectedLangCodes) {
                                selectedLangCodes - code
                            } else {
                                selectedLangCodes + code
                            }
                            selectedLangCodes = next
                            reseedRecommendations(next)
                        },
                    )
                    SetupWizardStep.Models -> WizardModelsBody(
                        selectedCodes = selectedCodeSet,
                        availableModels = availableModels,
                        kiwiUnsupportedReason = kiwiUnsupportedReason,
                        consent = modelsConsent,
                        onConsent = { modelsConsent = it },
                        selectedModels = selectedModels,
                        installedModels = installedModels,
                        sizeFor = { m ->
                            when (m) {
                                AnalysisModelId.Ltp -> offlineLibrary.ltpStore.sizeBytes
                                AnalysisModelId.Kiwi -> offlineLibrary.kiwiStore.sizeBytes
                                AnalysisModelId.Sudachi -> offlineLibrary.sudachiStore.zipSizeBytes
                            }
                        },
                        onToggle = { m ->
                            selectedModels = if (m in selectedModels) selectedModels - m else selectedModels + m
                        },
                        onSelectAll = {
                            selectedModels = availableModels
                                .filter { it.langCode in selectedCodeSet && it !in installedModels }
                                .toSet()
                        },
                        onClearAll = { selectedModels = emptySet() },
                    )
                    SetupWizardStep.Dictionaries -> WizardDictionariesBody(
                        selectedCodes = selectedCodeSet,
                        isAddLang = mode is SetupWizardMode.AddLanguages,
                        consent = dictsConsent,
                        onConsent = { dictsConsent = it },
                        selectedDictIds = selectedDictIds,
                        installedDictIds = installedDictIds,
                        showOther = showOtherDicts,
                        onToggleShowOther = { showOtherDicts = !showOtherDicts },
                        onToggle = { id ->
                            selectedDictIds = if (id in selectedDictIds) selectedDictIds - id else selectedDictIds + id
                        },
                        onSelectAll = {
                            selectedDictIds = DefaultDictionaries
                                .filter { SetupWizardLogic.dictCodeForLabel(it.languageLabel) in selectedCodeSet && it.id !in installedDictIds }
                                .map { it.id }
                                .toSet()
                        },
                        onClearAll = { selectedDictIds = emptySet() },
                    )
                    SetupWizardStep.Fonts -> WizardFontsBody(
                        selectedCodes = selectedCodeSet,
                        isAddLang = mode is SetupWizardMode.AddLanguages,
                        consent = fontsConsent,
                        onConsent = { fontsConsent = it },
                        selectedFontIds = selectedFontIds,
                        installedFontIds = installedFontIds,
                        showOther = showOtherFonts,
                        onToggleShowOther = { showOtherFonts = !showOtherFonts },
                        onToggle = { id ->
                            selectedFontIds = if (id in selectedFontIds) selectedFontIds - id else selectedFontIds + id
                        },
                        onSelectAll = {
                            selectedFontIds = FontDownloads.catalogue
                                .filter { SetupWizardLogic.fontMatchesLanguages(it.lang, selectedCodeSet) && it.id !in installedFontIds }
                                .map { it.id }
                                .toSet()
                        },
                        onClearAll = { selectedFontIds = emptySet() },
                    )
                    SetupWizardStep.Vocabulary -> WizardVocabularyBody(
                        selectedCodes = selectedLangCodes.ifEmpty { listOf("zh") },
                        activeLangCode = vocabLangCode,
                        onSelectLang = { vocabLangCode = it },
                        vocab = offlineLibrary.vocabulary,
                        onToggleLevel = { kind, level, enabled ->
                            offlineLibrary.toggleCurriculumLevel(kind, level, enabled)
                        },
                    )
                    SetupWizardStep.AnkiAndSync -> WizardAnkiSyncBody(
                        isAddLang = mode is SetupWizardMode.AddLanguages,
                        review = offlineLibrary.review,
                        anki = offlineLibrary.anki,
                        onAnki = { on -> offlineLibrary.updateAnkiConfig { it.copy(enabled = on) } },
                        onRequestAnkiPermission = { ankiPermissionLauncher.launch(ANKI_READ_WRITE_PERMISSION) },
                        onRefreshAnki = offlineLibrary::refreshAnkiConnection,
                        dropboxConnected = offlineLibrary.dropbox.config.connected,
                        onOpenDropbox = onOpenDropbox,
                        onOpenLanSync = onOpenLanSync,
                    )
                    SetupWizardStep.Comics -> {
                        WizardStepHeader("COMICS", "Do you read comics too?", "Optional. You can change this later in Settings.")
                        WizardComics(offlineLibrary.comics)
                    }
                    SetupWizardStep.Personalize -> WizardPersonalizeBody(
                        appearance = appearance,
                        onAppearance = onAppearance,
                        selectedTheme = selectedReaderTheme,
                        onSelectTheme = { next ->
                            selectedReaderTheme = next
                            val store = ReaderDefaultsStore(context)
                            store.saveTheme(store.get().copy(theme = next))
                            offlineLibrary.notifyReaderDefaultsChanged()
                        },
                        readingGoalMinutes = readingGoalMinutes,
                        onReadingGoalMinutes = onReadingGoalMinutes,
                        mascotOn = mascotEnabledState,
                        onToggleMascot = { enabled ->
                            mascotEnabledState = enabled
                            readerPrefs.edit { putBoolean("mascot", enabled) }
                        },
                        selectedLangCodes = selectedLangCodes.ifEmpty { listOf("zh") },
                        mascotLangTab = mascotLangTab,
                        onMascotLangTab = { mascotLangTab = it },
                        mascotDesign = mascotDesign,
                        onSelectMascotDesign = { d ->
                            mascotDesign = d
                            readerPrefs.edit { putInt("mascot_design", d) }
                        },
                    )
                    SetupWizardStep.Finish -> WizardFinishBody(
                        selectedCodes = selectedLangCodes,
                        readingGoalMinutes = readingGoalMinutes,
                        items = if (downloadsStarted) queuedItems else previewQueue,
                        downloadsStarted = downloadsStarted,
                        allDone = allDownloadsDone,
                        statusOf = ::itemStatus,
                    )
                }
                Spacer(Modifier.height(12.dp))
            }

            // Sticky Material 3 bottom action bar
            HorizontalDivider(color = p.border.soft(0.6f))
            Surface(color = p.base) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .navigationBarsPadding()
                        .padding(horizontal = if (win.useRail) 28.dp else 20.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (displayIndex > 0 && !downloadsStarted) {
                        OutlinedButton(
                            onClick = { stepIndex = (displayIndex - 1).coerceAtLeast(0) },
                            modifier = Modifier.heightIn(min = 44.dp),
                        ) { Text("Back") }
                    } else {
                        Spacer(Modifier.width(1.dp))
                    }

                    val primaryLabel: String
                    val primaryEnabled: Boolean
                    val primaryAction: () -> Unit
                    when (displayStep) {
                        SetupWizardStep.Welcome -> {
                            primaryLabel = "Get started"
                            primaryEnabled = true
                            primaryAction = { stepIndex++ }
                        }
                        SetupWizardStep.Languages -> {
                            primaryLabel = "Continue"
                            primaryEnabled = selectedLangCodes.isNotEmpty()
                            primaryAction = { stepIndex++ }
                        }
                        SetupWizardStep.Finish -> {
                            when {
                                allDownloadsDone || (previewQueue.isEmpty() && !downloadsStarted) -> {
                                    primaryLabel = "Start reading"
                                    primaryEnabled = true
                                    primaryAction = { onFinish(true, selectedLangCodes) }
                                }
                                downloadsStarted -> {
                                    primaryLabel = "Continue in background"
                                    primaryEnabled = true
                                    primaryAction = { onFinish(true, selectedLangCodes) }
                                }
                                else -> {
                                    primaryLabel = if (previewMb > 0.5) {
                                        "Start downloads (${previewQueue.size} · ~${previewMb.toInt()} MB)"
                                    } else {
                                        "Start downloads (${previewQueue.size})"
                                    }
                                    primaryEnabled = true
                                    primaryAction = ::startSelectedDownloads
                                }
                            }
                        }
                        else -> {
                            primaryLabel = "Continue"
                            primaryEnabled = true
                            primaryAction = { stepIndex++ }
                        }
                    }

                    Button(
                        onClick = primaryAction,
                        enabled = primaryEnabled,
                        modifier = Modifier.heightIn(min = 44.dp),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = p.accent,
                            contentColor = p.onAccent,
                        ),
                    ) {
                        Text(primaryLabel, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }

    val contentColumn: @Composable (Modifier) -> Unit = { mod ->
        if (!animatedWizard || stepController == null) {
            renderStepColumn(stepIndex, mod)
        } else {
            ScreenTransitionHost(
                targetScreen = stepIndex,
                controller = stepController,
                classify = { from, to ->
                    when {
                        to > from -> ScreenTransitionKind.Push
                        to < from -> ScreenTransitionKind.Pop
                        else -> ScreenTransitionKind.Instant
                    }
                },
                backdropColor = p.base,
                cardOutlineColor = p.border,
                modifier = mod,
            ) { idx, _ ->
                renderStepColumn(idx, Modifier.fillMaxSize())
            }
        }
    }

    if (win.useRail) {
        Row(Modifier.fillMaxSize().background(p.base)) {
            // Adaptive two-pane left step rail (Medium / Expanded tablets & foldables)
            Column(
                Modifier
                    .width(240.dp)
                    .fillMaxHeight()
                    .background(if (surface.eink) p.base else p.mantle)
                    .statusBarsPadding()
                    .navigationBarsPadding()
                    .padding(16.dp),
                verticalArrangement = Arrangement.SpaceBetween,
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    BrandedTitle()
                    Text(
                        wizardTitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                        modifier = Modifier.padding(top = 4.dp, bottom = 12.dp),
                    )
                    steps.forEachIndexed { idx, step ->
                        val active = idx == stepIndex
                        val done = idx < stepIndex
                        val canJump = !downloadsStarted && (idx <= stepIndex || selectedLangCodes.isNotEmpty())
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(10.dp))
                                .background(
                                    if (active) p.accent.tint(0.16f)
                                    else Color.Transparent,
                                )
                                .inkEdge(RoundedCornerShape(10.dp), active)
                                .clickable(enabled = canJump && !active) { stepIndex = idx }
                                .padding(horizontal = 10.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            val railColor = when {
                                active -> p.accentText
                                done -> p.green
                                else -> p.muted
                            }
                            Symbol(
                                glyph = if (done) Glyph.Complete else step.glyph,
                                color = railColor,
                                size = 18,
                                filled = active || done,
                            )
                            Text(
                                step.label,
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (active) p.accentText else if (done) p.text else p.muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
                YeduCard(Modifier.fillMaxWidth()) {
                    Text("DOWNLOAD QUEUE", style = kickerStyle(), color = p.muted)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        if (previewQueue.isEmpty()) "No downloads selected"
                        else if (previewMb > 0.5) "${previewQueue.size} items · ~${previewMb.toInt()} MB"
                        else "${previewQueue.size} items selected",
                        style = MaterialTheme.typography.bodySmall,
                        color = if (previewQueue.isEmpty()) p.muted else p.text,
                    )
                }
            }
            Box(Modifier.width(1.dp).fillMaxHeight().background(p.border.soft(0.6f)))
            contentColumn(Modifier.weight(1f))
        }
    } else {
        Box(Modifier.fillMaxSize().background(p.base)) {
            contentColumn(Modifier.fillMaxSize())
        }
    }
}

@Composable
private fun WizardStepHeader(kicker: String, title: String, subtitle: String) {
    val p = LocalYedu.current
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(kicker, style = kickerStyle(), color = p.accentText)
        Text(
            title,
            style = MaterialTheme.typography.headlineSmall,
            color = p.text,
            modifier = Modifier.semantics { heading() },
        )
        Text(subtitle, style = MaterialTheme.typography.bodyMedium, color = p.muted)
    }
}

@Composable
private fun WizardSelectableCard(
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val shape = RoundedCornerShape(if (surface.eink) 10.dp else 14.dp)
    val bg = when {
        selected && surface.eink -> p.surface
        selected -> p.accent.copy(alpha = if (p.dark) 0.15f else 0.10f)
        surface.eink -> p.base
        else -> p.mantle
    }
    val borderColor = if (selected) p.accent else p.border.copy(alpha = if (surface.eink) 1f else 0.7f)
    Box(
        modifier
            .clip(shape)
            .background(bg)
            .border(if (selected && surface.eink) 3.dp else if (selected || surface.eink) 1.5.dp else 1.dp, borderColor, shape)
            .clickable(onClick = onClick)
            .padding(14.dp),
    ) {
        content()
    }
}

@Composable
private fun WizardConsentRow(
    consent: DownloadConsent,
    yesTitle: String,
    yesSub: String,
    noTitle: String,
    noSub: String,
    onSelect: (DownloadConsent) -> Unit,
) {
    val p = LocalYedu.current
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        WizardSelectableCard(
            selected = consent == DownloadConsent.Yes,
            onClick = { onSelect(DownloadConsent.Yes) },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Symbol(
                    glyph = if (consent == DownloadConsent.Yes) Glyph.Complete else Glyph.Download,
                    color = if (consent == DownloadConsent.Yes) p.accentText else p.muted,
                    size = 22,
                    filled = consent == DownloadConsent.Yes,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(yesTitle, style = MaterialTheme.typography.titleSmall, color = p.text)
                    Text(yesSub, style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
            }
        }
        WizardSelectableCard(
            selected = consent == DownloadConsent.No,
            onClick = { onSelect(DownloadConsent.No) },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Symbol(
                    glyph = if (consent == DownloadConsent.No) Glyph.Complete else Glyph.Close,
                    color = if (consent == DownloadConsent.No) p.accentText else p.muted,
                    size = 22,
                    filled = consent == DownloadConsent.No,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(noTitle, style = MaterialTheme.typography.titleSmall, color = p.text)
                    Text(noSub, style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
            }
        }
    }
}

@Composable
private fun WizardWelcomeBody(
    isFirstRun: Boolean,
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    dropboxConnected: Boolean,
    onOpenDropbox: () -> Unit,
    onOpenLanSync: () -> Unit,
    mascotDesign: Int,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current

    YeduCard(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            if (!BuildConfig.EREADER_BUILD && !surface.eink) {
                Box(
                    Modifier
                        .sizeIn(minWidth = 74.dp, minHeight = 74.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .background(p.accent.tint(0.12f)),
                    contentAlignment = Alignment.Center,
                ) {
                    MascotLivePreview(design = mascotDesign, night = p.dark, scaleStep = 1)
                }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                BrandedTitle()
                Text(
                    "A quiet ebook reader and vocabulary studio. Nothing downloads without your say-so — let's tailor 夜读 to your languages.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = p.muted,
                )
            }
        }
    }

    if (isFirstRun) {
        YeduCard(Modifier.fillMaxWidth()) {
            Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Symbol(Glyph.Info, p.blueText, size = 20, filled = true)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("Early development build", style = MaterialTheme.typography.titleSmall, color = p.text)
                    Text(
                        "夜读 for Android is actively evolving — things may change between updates. You can check for updates anytime in Settings → About & updates.",
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                    )
                }
            }
        }
    }

    if (!BuildConfig.EREADER_BUILD && !surface.eink) {
        AppearancePicker(appearance, onAppearance)
    }

    YeduCard(Modifier.fillMaxWidth()) {
        Text("ALREADY USING 夜读?", style = kickerStyle(), color = p.muted)
        Spacer(Modifier.height(4.dp))
        Text(
            "Bring over your books, positions and languages first, from Dropbox or a computer.",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = onOpenDropbox, modifier = Modifier.weight(1f)) {
                Symbol(Glyph.Cloud, p.accentText, 16)
                Spacer(Modifier.width(6.dp))
                Text("Dropbox", maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (dropboxConnected) {
                    Spacer(Modifier.width(4.dp))
                    Symbol(Glyph.Confirm, p.green, 14)
                }
            }
            OutlinedButton(onClick = onOpenLanSync, modifier = Modifier.weight(1f)) {
                Symbol(Glyph.LocalLink, p.accentText, 16)
                Spacer(Modifier.width(6.dp))
                Text("A computer", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun WizardLanguagesBody(
    selectedCodes: Set<String>,
    onToggle: (String) -> Unit,
) {
    val p = LocalYedu.current
    WizardStepHeader(
        kicker = "LANGUAGES",
        title = "Which languages are you studying?",
        subtitle = "Pick one or more. If you add a book in another language later, 夜读 will pop up a quick setup for it then.",
    )
    val groups = BookLanguage.languageGroups
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        groups.chunked(2).forEach { pair ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                pair.forEach { lang ->
                    val selected = lang.dictCode in selectedCodes
                    WizardSelectableCard(
                        selected = selected,
                        onClick = { onToggle(lang.dictCode) },
                        modifier = Modifier.weight(1f),
                    ) {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    SetupWizardLogic.languageNativeName(lang),
                                    style = MaterialTheme.typography.titleMedium,
                                    color = if (selected) p.accentText else p.text,
                                )
                                if (selected) {
                                    Symbol(Glyph.Complete, p.accentText, size = 18, filled = true)
                                }
                            }
                            Text(lang.groupLabel, style = MaterialTheme.typography.bodyMedium, color = p.text)
                            Text(
                                SetupWizardLogic.languageTagline(lang),
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                                maxLines = 2,
                            )
                        }
                    }
                }
                if (pair.size == 1) {
                    Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun WizardModelsBody(
    selectedCodes: Set<String>,
    availableModels: List<AnalysisModelId>,
    kiwiUnsupportedReason: String?,
    consent: DownloadConsent,
    onConsent: (DownloadConsent) -> Unit,
    selectedModels: Set<AnalysisModelId>,
    installedModels: Set<AnalysisModelId>,
    sizeFor: (AnalysisModelId) -> Long,
    onToggle: (AnalysisModelId) -> Unit,
    onSelectAll: () -> Unit,
    onClearAll: () -> Unit,
) {
    val p = LocalYedu.current
    val relevant = availableModels.filter { it.langCode in selectedCodes }
    val euNames = BookLanguage.languageGroups
        .filter { it.isLatin && it.dictCode in selectedCodes }
        .map { it.groupLabel }

    WizardStepHeader(
        kicker = "ANALYSIS MODELS",
        title = "Download language analysis models?",
        subtitle = "Optional SHA-256 verified models for accurate East Asian word segmentation, lemmas, and furigana.",
    )

    if (euNames.isNotEmpty()) {
        YeduCard(Modifier.fillMaxWidth()) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Symbol(Glyph.Complete, p.green, size = 20, filled = true)
                Text(
                    "Built-in analysers are already included for ${euNames.joinToString(", ")} — no downloads needed.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.text,
                )
            }
        }
    }

    if (BuildConfig.EREADER_BUILD && "zh" in selectedCodes) {
        YeduCard(Modifier.fillMaxWidth()) {
            Text(
                "Chinese books use fast built-in Jieba on E-Ink builds. Sync from desktop 夜读 over LAN or Dropbox for LTP analysis.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        }
    }

    if ("ko" in selectedCodes && kiwiUnsupportedReason != null) {
        YeduCard(Modifier.fillMaxWidth()) {
            Text(
                kiwiUnsupportedReason,
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        }
    }

    if (relevant.isEmpty()) return

    val missing = relevant.filter { it !in installedModels }
    if (missing.isEmpty()) {
        YeduCard(Modifier.fillMaxWidth()) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Symbol(Glyph.Complete, p.green, size = 20, filled = true)
                Text("All analysis models for your languages are already installed.", color = p.text)
            }
        }
        return
    }

    val totalMb = missing.sumOf { sizeFor(it) } / 1_000_000L
    WizardConsentRow(
        consent = consent,
        yesTitle = "Yes, choose models to download",
        yesSub = "${missing.size} ${if (missing.size == 1) "model" else "models"} available (~$totalMb MB)",
        noTitle = "No, use built-in fallback for now",
        noSub = "Stay offline — download any model later with one tap",
        onSelect = onConsent,
    )

    if (consent == DownloadConsent.Yes) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("SELECT MODELS", style = kickerStyle(), color = p.muted, modifier = Modifier.weight(1f))
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(onClick = onSelectAll) { Text("Select all") }
                TextButton(onClick = onClearAll) { Text("Clear all") }
            }
        }
        relevant.forEach { m ->
            val installed = m in installedModels
            val checked = installed || m in selectedModels
            val mb = (sizeFor(m) + 524_288L) / 1_048_576L
            WizardSelectableCard(
                selected = checked,
                onClick = { if (!installed) onToggle(m) },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Symbol(
                        glyph = if (checked) Glyph.Complete else Glyph.Add,
                        color = if (installed) p.green else if (checked) p.accentText else p.muted,
                        size = 20,
                        filled = checked,
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(m.title, style = MaterialTheme.typography.titleSmall, color = p.text)
                        Text(m.description, style = MaterialTheme.typography.bodySmall, color = p.muted)
                        Text(m.licence, style = MaterialTheme.typography.labelSmall, color = p.muted)
                    }
                    StatusBadge(
                        text = if (installed) "Installed" else "$mb MB",
                        accent = if (installed) p.green else p.muted,
                    )
                }
            }
        }
    }
}

@Composable
private fun WizardDictionariesBody(
    selectedCodes: Set<String>,
    isAddLang: Boolean,
    consent: DownloadConsent,
    onConsent: (DownloadConsent) -> Unit,
    selectedDictIds: Set<String>,
    installedDictIds: Set<String>,
    showOther: Boolean,
    onToggleShowOther: () -> Unit,
    onToggle: (String) -> Unit,
    onSelectAll: () -> Unit,
    onClearAll: () -> Unit,
) {
    val p = LocalYedu.current
    val primary = remember(selectedCodes) {
        DefaultDictionaries.filter { SetupWizardLogic.dictCodeForLabel(it.languageLabel) in selectedCodes }
    }
    val others = remember(selectedCodes) {
        DefaultDictionaries.filter { SetupWizardLogic.dictCodeForLabel(it.languageLabel) !in selectedCodes }
    }
    val availCount = primary.count { it.id !in installedDictIds }

    WizardStepHeader(
        kicker = "POPUP DICTIONARIES",
        title = "Download starter Yomitan dictionaries?",
        subtitle = "Tap any word while reading for definitions and readings. You can also import your own Yomitan .zip files later in Settings.",
    )

    WizardConsentRow(
        consent = consent,
        yesTitle = "Yes, choose starter dictionaries",
        yesSub = "$availCount open-source starter ${if (availCount == 1) "dictionary" else "dictionaries"} available",
        noTitle = "No, I'll import my own later",
        noSub = "Skip downloads — add custom dictionaries anytime in Settings",
        onSelect = onConsent,
    )

    if (consent == DownloadConsent.Yes) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("FOR YOUR LANGUAGES", style = kickerStyle(), color = p.muted, modifier = Modifier.weight(1f))
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(onClick = onSelectAll) { Text("Select all") }
                TextButton(onClick = onClearAll) { Text("Clear all") }
            }
        }
        primary.forEach { spec ->
            WizardDictRow(spec, spec.id in installedDictIds, spec.id in selectedDictIds) { onToggle(spec.id) }
        }
    }
}

@Composable
private fun WizardDictRow(
    spec: DefaultDictionarySpec,
    installed: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val p = LocalYedu.current
    val checked = installed || selected
    WizardSelectableCard(
        selected = checked,
        onClick = { if (!installed) onClick() },
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Symbol(
                glyph = if (checked) Glyph.Complete else Glyph.Add,
                color = if (installed) p.green else if (checked) p.accentText else p.muted,
                size = 20,
                filled = checked,
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("${spec.title} · ${spec.languageLabel}", style = MaterialTheme.typography.titleSmall, color = p.text)
                Text(spec.subtitle, style = MaterialTheme.typography.bodySmall, color = p.muted, maxLines = 2)
            }
            if (installed) {
                StatusBadge(text = "Installed", accent = p.green)
            }
        }
    }
}

@Composable
private fun WizardFontsBody(
    selectedCodes: Set<String>,
    isAddLang: Boolean,
    consent: DownloadConsent,
    onConsent: (DownloadConsent) -> Unit,
    selectedFontIds: Set<String>,
    installedFontIds: Set<String>,
    showOther: Boolean,
    onToggleShowOther: () -> Unit,
    onToggle: (String) -> Unit,
    onSelectAll: () -> Unit,
    onClearAll: () -> Unit,
) {
    val p = LocalYedu.current
    val matching = remember(selectedCodes) {
        FontDownloads.catalogue.filter { SetupWizardLogic.fontMatchesLanguages(it.lang, selectedCodes) }
    }
    val others = remember(selectedCodes) {
        FontDownloads.catalogue.filter { !SetupWizardLogic.fontMatchesLanguages(it.lang, selectedCodes) }
    }

    WizardStepHeader(
        kicker = "READER TYPOGRAPHY",
        title = "Download curated reading fonts?",
        subtitle = "Open-source fonts tuned for comfortable long-form reading. You can also use system fonts or import your own .ttf/.otf files.",
    )

    WizardConsentRow(
        consent = consent,
        yesTitle = "Yes, choose reading fonts",
        yesSub = "${matching.size} curated fonts available for your scripts",
        noTitle = "No, use system fonts",
        noSub = "Skip downloads — download or pick fonts anytime in Aa",
        onSelect = onConsent,
    )

    if (consent == DownloadConsent.Yes) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("CURATED FONTS", style = kickerStyle(), color = p.muted, modifier = Modifier.weight(1f))
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(onClick = onSelectAll) { Text("Select all") }
                TextButton(onClick = onClearAll) { Text("Clear all") }
            }
        }
        var lastGroup = ""
        matching.forEach { font ->
            val grp = SetupWizardLogic.fontScriptGroup(font.lang)
            if (grp != lastGroup) {
                lastGroup = grp
                Text(grp.uppercase(), style = kickerStyle(), color = p.muted, modifier = Modifier.padding(top = 4.dp))
            }
            WizardFontRow(font, font.id in installedFontIds, font.id in selectedFontIds) { onToggle(font.id) }
        }
    }
}

@Composable
private fun WizardFontRow(
    font: FontDownload,
    installed: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val checked = installed || selected
    val mb = font.files.sumOf { it.size.toLong() }.toDouble() / 1_000_000.0
    val previewBmp = remember(font.id) { loadWizardFontPreview(context, font.id) }

    WizardSelectableCard(
        selected = checked,
        onClick = { if (!installed) onClick() },
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Symbol(
                    glyph = if (checked) Glyph.Complete else Glyph.Add,
                    color = if (installed) p.green else if (checked) p.accentText else p.muted,
                    size = 20,
                    filled = checked,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(font.label, style = MaterialTheme.typography.titleSmall, color = p.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text("${if (font.serif) "Serif" else "Sans"} · ${font.note}", style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
                StatusBadge(
                    text = if (installed) "Installed" else "${"%.1f".format(mb)} MB",
                    accent = if (installed) p.green else p.muted,
                )
            }
            if (previewBmp != null) {
                Image(
                    bitmap = previewBmp,
                    contentDescription = font.sample,
                    colorFilter = ColorFilter.tint(p.text),
                    contentScale = ContentScale.Fit,
                    alignment = Alignment.CenterStart,
                    modifier = Modifier.fillMaxWidth().height(24.dp).padding(start = 30.dp),
                )
            } else {
                Text(
                    font.sample,
                    style = MaterialTheme.typography.bodyMedium,
                    color = p.text,
                    modifier = Modifier.padding(start = 30.dp),
                )
            }
        }
    }
}

private fun loadWizardFontPreview(context: Context, id: String): ImageBitmap? = runCatching {
    context.assets.open("font-previews/$id.png").use { BitmapFactory.decodeStream(it) }?.asImageBitmap()
}.getOrNull()

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WizardVocabularyBody(
    selectedCodes: List<String>,
    activeLangCode: String,
    onSelectLang: (String) -> Unit,
    vocab: VocabularyState,
    onToggleLevel: (CurriculumKind, Int, Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val currentCode = if (activeLangCode in selectedCodes) activeLangCode else selectedCodes.first()

    WizardStepHeader(
        kicker = "KNOWN VOCABULARY",
        title = "Already know some curriculum levels?",
        subtitle = "Optionally pick levels you already know so book difficulty starts accurate. Skip if you use Anki or want to start from zero.",
    )

    if (selectedCodes.size > 1) {
        YeduTabRow(
            tabs = selectedCodes,
            selectedTab = currentCode,
            label = { BookLanguage.fromTag(it).groupLabel },
            onSelect = onSelectLang,
            scrollable = selectedCodes.size > 3,
        )
    }

    if (currentCode == "zh") {
        YeduCard(Modifier.fillMaxWidth()) {
            Text("HSK 3.0 (2025)", style = kickerStyle(), color = p.muted)
            Spacer(Modifier.height(8.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                (1..7).forEach { lvl ->
                    val on = lvl in vocab.hsk2025Levels
                    FilterChip(
                        selected = on,
                        onClick = { onToggleLevel(CurriculumKind.HSK2025, lvl, !on) },
                        label = { Text(if (lvl == 7) "HSK 7–9" else "HSK $lvl") },
                        showCheckmark = true,
                    )
                }
            }
        }
        YeduCard(Modifier.fillMaxWidth()) {
            Text("HSK 2.0 (2012) & TOCFL (2024)", style = kickerStyle(), color = p.muted)
            Spacer(Modifier.height(8.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                (1..6).forEach { lvl ->
                    val on = lvl in vocab.hsk2Levels
                    FilterChip(
                        selected = on,
                        onClick = { onToggleLevel(CurriculumKind.HSK2, lvl, !on) },
                        label = { Text("HSK 2.0 · $lvl") },
                        showCheckmark = true,
                    )
                }
                (1..7).forEach { lvl ->
                    val on = lvl in vocab.tocflLevels
                    FilterChip(
                        selected = on,
                        onClick = { onToggleLevel(CurriculumKind.TOCFL, lvl, !on) },
                        label = { Text("TOCFL $lvl") },
                        showCheckmark = true,
                    )
                }
            }
        }
    } else {
        val (kind, heading, levels) = when (currentCode) {
            "ja" -> Triple(CurriculumKind.JLPT, "JLPT N5–N1", listOf(1 to "N5", 2 to "N4", 3 to "N3", 4 to "N2", 5 to "N1"))
            "ko" -> Triple(CurriculumKind.KOREAN, "KOREAN NIKL LEVELS 1–6", (1..6).map { it to "Level $it" })
            "en" -> Triple(CurriculumKind.CEFR_EN, "CEFR ENGLISH A1–C2", listOf(1 to "A1", 2 to "A2", 3 to "B1", 4 to "B2", 5 to "C1", 6 to "C2"))
            "de" -> Triple(CurriculumKind.CEFR_DE, "CEFR GERMAN A1–C2", listOf(1 to "A1", 2 to "A2", 3 to "B1", 4 to "B2", 5 to "C1", 6 to "C2"))
            "fr" -> Triple(CurriculumKind.CEFR_FR, "CEFR FRENCH A1–C2", listOf(1 to "A1", 2 to "A2", 3 to "B1", 4 to "B2", 5 to "C1", 6 to "C2"))
            "es" -> Triple(CurriculumKind.CEFR_ES, "CEFR SPANISH A1–C2", listOf(1 to "A1", 2 to "A2", 3 to "B1", 4 to "B2", 5 to "C1", 6 to "C2"))
            else -> Triple(CurriculumKind.CEFR_ID, "CEFR INDONESIAN A1–C2", listOf(1 to "A1", 2 to "A2", 3 to "B1", 4 to "B2", 5 to "C1", 6 to "C2"))
        }
        val activeSet = vocab.levelsFor(kind)
        YeduCard(Modifier.fillMaxWidth()) {
            Text(heading, style = kickerStyle(), color = p.muted)
            Spacer(Modifier.height(8.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                levels.forEach { (lvl, label) ->
                    val on = lvl in activeSet
                    FilterChip(
                        selected = on,
                        onClick = { onToggleLevel(kind, lvl, !on) },
                        label = { Text(label) },
                        showCheckmark = true,
                    )
                }
            }
        }
    }
}

@Composable
private fun WizardAnkiSyncBody(
    isAddLang: Boolean,
    review: ReviewTab,
    anki: AnkiDroidState,
    onAnki: (Boolean) -> Unit,
    onRequestAnkiPermission: () -> Unit,
    onRefreshAnki: () -> Unit,
    dropboxConnected: Boolean,
    onOpenDropbox: () -> Unit,
    onOpenLanSync: () -> Unit,
) {
    val p = LocalYedu.current
    if (isAddLang) {
        WizardStepHeader("ANKIDROID", "Connect AnkiDroid for this language?", "Optional. You can change this later in Settings.")
    } else {
        WizardStepHeader("CARDS & SYNC", "Flashcards", "Repeat words so that they stay. Both are optional.")
        WizardReview(review)
    }
    WizardAnki(anki, onAnki, onRequestAnkiPermission, onRefreshAnki)

    if (!isAddLang) {
        YeduCard(Modifier.fillMaxWidth()) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Sync", style = MaterialTheme.typography.titleMedium, color = p.text)
                if (dropboxConnected) {
                    val surface = LocalYeduSurface.current
                    val badgeShape = RoundedCornerShape(999.dp)
                    val badgeInk = if (surface.eink) p.text else p.green
                    Row(
                        modifier = Modifier
                            .clip(badgeShape)
                            .background(if (surface.eink) p.base else p.green.copy(alpha = if (p.dark) 0.18f else 0.13f))
                            .border(
                                1.dp,
                                if (surface.eink) p.border else p.green.copy(alpha = if (p.dark) 0.30f else 0.25f),
                                badgeShape,
                            )
                            .padding(horizontal = 8.dp, vertical = 3.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Symbol(Glyph.Confirm, badgeInk, 13)
                        Text(
                            text = "Dropbox",
                            style = MaterialTheme.typography.labelSmall.tabular(),
                            color = badgeInk,
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            Spacer(Modifier.height(6.dp))
            Text(
                "Keep books, positions and words the same on all your devices.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
            Spacer(Modifier.height(10.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = onOpenDropbox, modifier = Modifier.weight(1f)) {
                    Symbol(Glyph.Cloud, p.accentText, 16)
                    Spacer(Modifier.width(6.dp))
                    Text(if (dropboxConnected) "Manage Dropbox" else "Dropbox", maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                OutlinedButton(onClick = onOpenLanSync, modifier = Modifier.weight(1f)) {
                    Symbol(Glyph.LocalLink, p.accentText, 16)
                    Spacer(Modifier.width(6.dp))
                    Text("A computer", maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WizardPersonalizeBody(
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    selectedTheme: ReaderTheme,
    onSelectTheme: (ReaderTheme) -> Unit,
    readingGoalMinutes: Int,
    onReadingGoalMinutes: (Int) -> Unit,
    mascotOn: Boolean,
    onToggleMascot: (Boolean) -> Unit,
    selectedLangCodes: List<String>,
    mascotLangTab: String,
    onMascotLangTab: (String) -> Unit,
    mascotDesign: Int,
    onSelectMascotDesign: (Int) -> Unit,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    WizardStepHeader(
        kicker = "PERSONALIZE",
        title = "Make 夜读 feel like home",
        subtitle = "Set a default reading palette, daily goal, and optional companion.",
    )

    if (!BuildConfig.EREADER_BUILD && !surface.eink) {
        AppearancePicker(appearance, onAppearance)

        val featuredThemes = listOf(
            ReaderTheme.FollowApp,
            ReaderTheme.YeduDay,
            ReaderTheme.YeduNight,
            ReaderTheme.MatchaLinen,
            ReaderTheme.ApricotTea,
            ReaderTheme.Paper,
            ReaderTheme.Ecru,
            ReaderTheme.SolarizedLight,
            ReaderTheme.CatppuccinLatte,
            ReaderTheme.CatppuccinFrappe,
            ReaderTheme.CatppuccinMacchiato,
            ReaderTheme.CatppuccinMocha,
            ReaderTheme.RosePine,
            ReaderTheme.Nord,
            ReaderTheme.TokyoNight,
            ReaderTheme.Black,
        )
        YeduCard(Modifier.fillMaxWidth()) {
            Text("READER PAGE THEME", style = kickerStyle(), color = p.muted)
            Spacer(Modifier.height(8.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                featuredThemes.forEach { rt ->
                    val active = rt == selectedTheme
                    val cols = rt.colors
                    val bg = cols?.page ?: p.base
                    val fg = cols?.ink ?: p.text
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .background(bg)
                            .border(if (active) 2.dp else 1.dp, if (active) p.accent else p.border, RoundedCornerShape(8.dp))
                            .clickable { onSelectTheme(rt) }
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                    ) {
                        Text(rt.title, style = MaterialTheme.typography.labelLarge, color = fg)
                    }
                }
            }
        }
    }

    YeduCard(Modifier.fillMaxWidth()) {
        Text("DAILY READING GOAL", style = kickerStyle(), color = p.muted)
        Spacer(Modifier.height(8.dp))
        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(0, 15, 25, 30, 45, 60).forEach { mins ->
                FilterChip(
                    selected = readingGoalMinutes == mins,
                    onClick = { onReadingGoalMinutes(mins) },
                    label = { Text(if (mins == 0) "Off" else "$mins min", maxLines = 1) },
                )
            }
        }
    }

    if (!BuildConfig.EREADER_BUILD && !surface.eink) {
        YeduCard(Modifier.fillMaxWidth()) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Column(Modifier.weight(1f)) {
                    Text("Reading companion mascot", style = MaterialTheme.typography.titleSmall, color = p.text)
                    Text("Pixel-art companion on Home that cheers on goals", style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
                YeduSwitch(checked = mascotOn, onCheckedChange = onToggleMascot)
            }
            if (mascotOn) {
                Spacer(Modifier.height(10.dp))
                // Mascots remain selectable across all languages, with selected languages first.
                val allMascotTabs = remember(selectedLangCodes) {
                    val base = mascotLangTabs().map { it.tag }
                    buildList {
                        selectedLangCodes.forEach { if (it in base && it !in this) add(it) }
                        base.forEach { if (it !in this) add(it) }
                    }
                }
                val activeTab = if (mascotLangTab in allMascotTabs) mascotLangTab else (allMascotTabs.firstOrNull() ?: "zh")
                if (allMascotTabs.size > 1) {
                    YeduTabRow(
                        tabs = allMascotTabs,
                        selectedTab = activeTab,
                        label = { BookLanguage.fromTag(it).groupLabel },
                        onSelect = onMascotLangTab,
                        scrollable = allMascotTabs.size > 3,
                        containerColor = p.mantle,
                    )
                    Spacer(Modifier.height(8.dp))
                }
                val matchingDesigns = remember(activeTab) {
                    mascotLangTabs().firstOrNull { it.tag == activeTab }?.designs.orEmpty()
                }
                val picker = mascotPickerSize(cropped = false)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    matchingDesigns.forEach { d ->
                        val active = d == mascotDesign
                        WizardSelectableCard(
                            selected = active,
                            onClick = { onSelectMascotDesign(d) },
                            modifier = Modifier.width(picker.cardWidth),
                        ) {
                            Column(
                                Modifier.fillMaxWidth(),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                MascotLivePreview(design = d, night = p.dark, frame = picker.frame)
                                Text(
                                    mascotDesignName(d),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = if (active) p.accentText else p.muted,
                                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun WizardFinishBody(
    selectedCodes: List<String>,
    readingGoalMinutes: Int,
    items: List<WizardDownloadItem>,
    downloadsStarted: Boolean,
    allDone: Boolean,
    statusOf: (WizardDownloadItem) -> Pair<String, Boolean>,
) {
    val p = LocalYedu.current
    val langNames = selectedCodes.map { BookLanguage.fromTag(it).groupLabel }

    WizardStepHeader(
        kicker = "READY",
        title = when {
            allDone && items.any { statusOf(it).first.startsWith("Failed:") } -> "Some downloads failed"
            allDone -> "All set — happy reading!"
            downloadsStarted -> "Downloading selected assets…"
            else -> "Review & finish setup"
        },
        subtitle = when {
            items.isEmpty() -> "No downloads queued — you can download models, dictionaries, or fonts anytime in Settings."
            downloadsStarted -> "Downloads continue seamlessly if you tap Continue in background."
            else -> "Downloads start only when you tap Start downloads below."
        },
    )

    YeduCard(Modifier.fillMaxWidth()) {
        Text("SUMMARY", style = kickerStyle(), color = p.muted)
        Spacer(Modifier.height(6.dp))
        Text(
            "Studied languages: ${if (langNames.isEmpty()) "All languages" else langNames.joinToString(", ")}",
            style = MaterialTheme.typography.bodyMedium,
            color = p.text,
        )
        Text(
            "Queued downloads: ${items.size} · Daily goal: ${if (readingGoalMinutes == 0) "Off" else "$readingGoalMinutes min/day"}",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
    }

    if (items.isNotEmpty()) {
        YeduCard(Modifier.fillMaxWidth()) {
            Text("DOWNLOAD QUEUE", style = kickerStyle(), color = p.muted)
            if (downloadsStarted) {
                val done = items.count { statusOf(it).second }
                Text("$done / ${items.size} finished", style = MaterialTheme.typography.labelMedium)
                LinearProgressIndicator(progress = { done.toFloat() / items.size }, modifier = Modifier.fillMaxWidth())
            }
            Spacer(Modifier.height(8.dp))
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items.forEach { item ->
                    val (statusText, finished) = if (downloadsStarted) {
                        statusOf(item)
                    } else {
                        (item.sizeMb?.let { "${it.toInt().coerceAtLeast(1)} MB" } ?: "Queued") to false
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(item.title, style = MaterialTheme.typography.bodyMedium, color = p.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(item.subtitle, style = MaterialTheme.typography.bodySmall, color = p.muted)
                            if (statusText.startsWith("Failed:")) {
                                Text(statusText.removePrefix("Failed: "), color = p.red, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        Spacer(Modifier.width(8.dp))
                        StatusBadge(
                            text = statusText.substringBefore(": "),
                            accent = when {
                                statusText == "Done" -> p.green
                                statusText.startsWith("Failed:") -> p.red
                                downloadsStarted && !finished -> p.blueText
                                else -> p.muted
                            },
                        )
                    }
                }
            }
        }
    }
}
