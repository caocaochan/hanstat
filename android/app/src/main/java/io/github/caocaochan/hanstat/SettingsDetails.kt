package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

internal enum class SettingsGroup(val title: String, val detail: String) {
    Reader("Reader", "Default text size, layout, page colours and fullscreen controls"),
    Dictionary("Dictionaries", "Import, enable and order Yomitan dictionaries"),
    Goals("Reading goal", "Daily reading time"),
    Mascot("Mascot", "Design, switching at random and night look"),
    Analysis("Analysis options", "Chinese segmenter (LTP), Korean morphology (Kiwi)"),
    Voices("Read-aloud voices", "Azure Speech, offline .hbook, and device TTS"),
    Storage("Storage & models", "Download and remove sample models"),
    Shortcuts("Shortcuts", "Reader keyboard controls"),
}

@Composable
internal fun SettingsDetail(
    group: SettingsGroup,
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
    defaultVertical: Boolean,
    onDefaultVertical: (Boolean) -> Unit,
    goal: Int,
    onGoal: (Int) -> Unit,
    shortcuts: ReaderKeymap,
    onShortcuts: (ReaderKeymap) -> Unit,
    dictionaries: List<InstalledDictionary>,
    onImportDictionary: () -> Unit,
    onToggleDictionary: (String, Boolean) -> Unit,
    onMoveDictionary: (String, Int) -> Unit,
    onRemoveDictionary: (String) -> Unit,
    popupShowCounts: Boolean,
    popupShowLookups: Boolean,
    onPopupInfo: (Boolean, Boolean) -> Unit,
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
) {
    PreviewPanel {
        when (group) {
            SettingsGroup.Reader -> ReaderDefaultSettings(
                defaultVertical, onDefaultVertical, tapToToggle, onTapToToggle,
            )
            SettingsGroup.Mascot -> {
                val prefs = androidx.compose.ui.platform.LocalContext.current.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
                var mascot by rememberSaveable { mutableStateOf(prefs.getBoolean("mascot", true)) }
                AnalysisCheckRow("Show him on Home", "Tap him for a line", mascot) {
                    mascot = it
                    prefs.edit().putBoolean("mascot", it).apply()
                }
                if (mascot) MascotSettings(prefs)
            }
            SettingsGroup.Dictionary -> {
                DictionarySettings(
                    dictionaries = dictionaries,
                    onImport = onImportDictionary,
                    onToggle = onToggleDictionary,
                    onMove = onMoveDictionary,
                    onRemove = onRemoveDictionary,
                )
                SectionHeading("Popup header")
                AnalysisCheckRow(
                    "Show how often books use the word",
                    "\"12× in this book · 340× in 25 books\", from the Library's analysis",
                    popupShowCounts,
                ) { onPopupInfo(it, popupShowLookups) }
                AnalysisCheckRow(
                    "Show how often you looked it up",
                    "Lookups are still recorded for Vocabulary → Looked up",
                    popupShowLookups,
                ) { onPopupInfo(popupShowCounts, it) }
            }
            SettingsGroup.Goals -> {
                val options = listOf(15, 25, 30, 45, 60)
                AnalysisChoices("Minutes per day", options.map(Int::toString), goal.toString()) { onGoal(it.toInt()) }
                val prefs = androidx.compose.ui.platform.LocalContext.current.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
                var goalSound by rememberSaveable { mutableStateOf(prefs.getBoolean("goal_sound", true)) }
                AnalysisCheckRow("Play a sound when the goal is met", "While reading, once a day", goalSound) {
                    goalSound = it
                    prefs.edit().putBoolean("goal_sound", it).apply()
                }
                var goalGlow by rememberSaveable { mutableStateOf(prefs.getBoolean("goal_glow", true)) }
                AnalysisCheckRow("Glow round the screen when it's met", "A rainbow round the edge for a few seconds", goalGlow) {
                    goalGlow = it
                    prefs.edit().putBoolean("goal_glow", it).apply()
                }
                if (goalSound) GoalClipSettings()
            }
            SettingsGroup.Analysis -> AnalysisSettings(ltpState, ltpSizeBytes, onDownloadLtp, kiwiState, kiwiSizeBytes, kiwiUnpackedBytes, onDownloadKiwi)
            SettingsGroup.Voices -> VoiceSettingsScreen(
                config = readAloudConfig,
                voices = azureVoices,
                onUpdate = onUpdateReadAloud,
                onFetchVoices = onFetchAzureVoices,
            )
            SettingsGroup.Storage -> ModelSettingsPreview()
            SettingsGroup.Shortcuts -> ReaderShortcutSettings(shortcuts, onShortcuts)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ReaderDefaultSettings(
    defaultVertical: Boolean,
    onDefaultVertical: (Boolean) -> Unit,
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
) {
    val context = LocalContext.current
    val store = remember(context) { ReaderDefaultsStore(context) }
    var display by remember(store) { mutableStateOf(store.get()) }
    var colours by rememberSaveable { mutableStateOf(false) }
    var fonts by rememberSaveable { mutableStateOf(false) }
    ReadingAppearancePanel(
        layout = display.layout.copy(vertical = defaultVertical),
        onLayout = {
            display = display.copy(layout = it)
            store.saveLayout(it)
            onDefaultVertical(it.vertical)
        },
        theme = display.theme,
        onTheme = { colours = true },
        tapToToggle = tapToToggle,
        onTapToToggle = onTapToToggle,
        title = "Default reading appearance",
        onFonts = { fonts = true },
    )
    if (fonts) {
        ModalBottomSheet(
            onDismissRequest = { fonts = false },
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        ) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                ReaderFontPanel(
                    display.layout.copy(vertical = defaultVertical),
                    onLayout = {
                        display = display.copy(layout = it)
                        store.saveLayout(it)
                    },
                    language = null,
                    onBack = { fonts = false },
                )
            }
        }
    }
    if (colours) {
        ModalBottomSheet(
            onDismissRequest = { colours = false },
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        ) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                ReaderThemePanel(
                    display.theme, display.paper, display.ink, "夜深了，還想再讀一頁。",
                    onTheme = {
                        display = display.copy(theme = it)
                        store.saveTheme(display)
                    },
                    onColors = { paper, ink ->
                        display = display.copy(theme = ReaderTheme.Custom, paper = paper, ink = ink)
                        store.saveTheme(display)
                    },
                    onBack = { colours = false },
                )
            }
        }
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
        TextButton(onClick = { sound.play() }, enabled = !busy) { Text("Preview sound") }
        if (custom) {
            TextButton(onClick = { changeClip { store.reset() } }, enabled = !busy) { Text("Use built-in cheer") }
        }
    }
    error?.let { Text(it, color = LocalYedu.current.red) }
}

@Composable
private fun DictionarySettings(
    dictionaries: List<InstalledDictionary>,
    onImport: () -> Unit,
    onToggle: (String, Boolean) -> Unit,
    onMove: (String, Int) -> Unit,
    onRemove: (String) -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Lookup order")
    if (dictionaries.isEmpty()) {
        Text(
            "No Yomitan dictionaries installed yet. Import any Yomitan .zip dictionary (such as CC-CEDICT, MoeDict, or KRDict) to look up words offline in the reader.",
            color = p.muted,
        )
    } else {
        val cardShape = RoundedCornerShape(14.dp)
        dictionaries.forEachIndexed { index, dict ->
            val counts = buildList {
                add(dict.languageLabel)
                if (dict.termCount > 0) add("${formatCount(dict.termCount)} terms")
                if (dict.freqCount > 0) add("${formatCount(dict.freqCount)} freq")
                if (dict.revision.isNotBlank()) add(dict.revision)
            }.joinToString(" · ")
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(cardShape)
                    .background(p.mantle)
                    .border(1.dp, p.border.copy(alpha = 0.6f), cardShape)
                    .padding(start = 8.dp, end = 4.dp, top = 2.dp, bottom = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    AnalysisCheckRow(dict.title, counts, dict.enabled) { enabled ->
                        onToggle(dict.id, enabled)
                    }
                }
                TextButton(
                    enabled = index > 0,
                    onClick = { onMove(dict.id, -1) },
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 4.dp),
                ) { Text("↑") }
                TextButton(
                    enabled = index < dictionaries.lastIndex,
                    onClick = { onMove(dict.id, 1) },
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 4.dp),
                ) { Text("↓") }
                GlyphButton(Glyph.Close, "Remove ${dict.title}") { onRemove(dict.id) }
            }
        }
    }
    Button(onClick = onImport) {
        Text("Import Yomitan dictionary")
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
    onDownloadKiwi: () -> Unit,
) {
    SectionHeading("Chinese segmenter")
    LtpModelPanel(state, sizeBytes, onDownload)
    SectionHeading("Korean morphology")
    KiwiModelPanel(kiwiState, kiwiSizeBytes, kiwiUnpackedBytes, onDownloadKiwi)
}

/** The Kiwi model's state and its download action (Settings and Book analysis). */
@Composable
internal fun KiwiModelPanel(state: LtpModelState, sizeBytes: Long, unpackedBytes: Long, onDownload: () -> Unit) {
    val p = LocalYedu.current
    val mb = (sizeBytes + 524_288) / 1_048_576
    val unpackedMb = (unpackedBytes + 524_288) / 1_048_576
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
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
    val scope = rememberCoroutineScope()
    var regionDraft by rememberSaveable(config.azureRegion) { mutableStateOf(config.azureRegion) }
    var keyDraft by rememberSaveable(config.azureKey) { mutableStateOf(config.azureKey) }
    var fetching by rememberSaveable { mutableStateOf(false) }
    var status by rememberSaveable { mutableStateOf<String?>(null) }
    var statusFailed by rememberSaveable { mutableStateOf(false) }

    Text(
        "Imported .hbook packages always play offline first. Configure Azure Speech below for online neural voices and pre-generation, or leave it blank to use Android's built-in TTS offline.",
        color = p.muted,
    )

    SectionHeading("Playback")
    val speeds = listOf(0.75f, 1.0f, 1.25f, 1.5f, 1.75f, 2.0f)
    AnalysisChoices(
        "Default playback speed",
        speeds.map { "${it.toString().removeSuffix(".0")}×" },
        "${config.playbackSpeed.toString().removeSuffix(".0")}×",
    ) { label ->
        val speed = label.removeSuffix("×").toFloatOrNull() ?: 1.0f
        onUpdate { it.copy(playbackSpeed = speed) }
        ReadAloudEngine.setSpeed(speed)
    }
    AnalysisCheckRow(
        "Pause when opening dictionary lookup",
        "Automatically resumes when you close the dictionary popup",
        config.pauseOnLookup,
    ) { enabled -> onUpdate { it.copy(pauseOnLookup = enabled) } }

    HorizontalDivider(color = p.border.copy(alpha = 0.6f))
    SectionHeading("Azure Speech (optional)")
    OutlinedTextField(
        value = regionDraft,
        onValueChange = { regionDraft = it },
        label = { Text("Azure region (e.g. eastus, westeurope)") },
        singleLine = true,
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
    )
    OutlinedTextField(
        value = keyDraft,
        onValueChange = { keyDraft = it },
        label = { Text("Subscription key (stays on this device)") },
        singleLine = true,
        visualTransformation = PasswordVisualTransformation(),
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
    )
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(
            enabled = !fetching,
            onClick = {
                val cleanRegion = regionDraft.trim().lowercase()
                val cleanKey = keyDraft.trim()
                onUpdate { it.copy(azureRegion = cleanRegion, azureKey = cleanKey) }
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
                                status = "Connected · Loaded $count Chinese and Korean Azure neural voices."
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
                keyDraft = ""
                onUpdate { it.copy(azureRegion = "", azureKey = "") }
                statusFailed = false
                status = "Cleared Azure credentials."
            }) { Text("Clear") }
        }
    }
    status?.let { OperationStatus(it, failed = statusFailed) }

    val zhSimpVoices = voices.filter { it.locale == "zh-CN" || it.locale == "yue-CN" }.ifEmpty { voices }
    val zhTradVoices = voices.filter { it.locale == "zh-TW" || it.locale == "zh-HK" }.ifEmpty { voices }
    val koVoices = voices.filter { it.locale == "ko-KR" }.ifEmpty { voices }

    if (zhSimpVoices.isNotEmpty()) {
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
    if (zhTradVoices.isNotEmpty()) {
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
    if (koVoices.isNotEmpty()) {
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
    val rates = listOf(-20, -10, 0, 10, 20)
    AnalysisChoices(
        "Azure synthesis rate",
        rates.map { if (it > 0) "+$it%" else "$it%" },
        if (config.azureRate > 0) "+${config.azureRate}%" else "${config.azureRate}%",
    ) { label ->
        val parsed = label.removeSuffix("%").toIntOrNull() ?: 0
        onUpdate { it.copy(azureRate = parsed) }
    }
}

private val SampleModels = listOf(
    "Chinese segmenter" to "LTP · segmentation",
    "Korean segmenter" to "Kiwi · segmentation",
    "Reader translator" to "Hy-MT · translation",
    "Writing style" to "Qwen · style analysis",
    "Local read-aloud" to "Qwen-TTS · speech",
)

@Composable
private fun ModelSettingsPreview() {
    val p = LocalYedu.current
    var installed by rememberSaveable { mutableStateOf<List<String>>(arrayListOf("Chinese segmenter")) }
    var pending by rememberSaveable { mutableStateOf<String?>(null) }
    var failed by rememberSaveable { mutableStateOf<String?>(null) }
    var interrupt by rememberSaveable { mutableStateOf(false) }
    var progress by rememberSaveable { mutableFloatStateOf(0f) }
    LaunchedEffect(pending) {
        pending?.let { model ->
            while (progress < 1f) {
                delay(110)
                progress = (progress + .1f).coerceAtMost(1f)
                if (interrupt && progress >= .5f) {
                    interrupt = false
                    failed = model
                    pending = null
                    return@LaunchedEffect
                }
            }
            interrupt = false
            installed = ArrayList(installed + model)
            pending = null
        }
    }
    val start: (String) -> Unit = {
        progress = 0f
        failed = null
        pending = it
    }
    SectionHeading("Sample models")
    Text("${installed.size} sample models available", color = p.muted)
    SampleModels.forEach { (model, detail) ->
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(model, style = MaterialTheme.typography.titleMedium)
            Text(detail, color = p.muted)
            when {
                pending == model -> {
                    LinearProgressIndicator(progress = { progress }, modifier = Modifier.fillMaxWidth())
                    TextButton(onClick = { pending = null }) { Text("Cancel download") }
                }
                failed == model -> {
                    OperationStatus("Sample download interrupted. Retry to finish downloading.", failed = true)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        TextButton(onClick = { start(model) }) { Text("Retry download") }
                        TextButton(onClick = { failed = null }) { Text("Dismiss") }
                    }
                }
                model in installed -> TextButton(onClick = { installed = ArrayList(installed - model) }) { Text("Remove sample model") }
                else -> TextButton(
                    enabled = pending == null,
                    onClick = { start(model) },
                ) { Text("Download sample model") }
            }
        }
        HorizontalDivider(color = p.border)
    }
    if (pending == null) {
        AnalysisCheckRow("Interrupt the next sample download", null, interrupt) { interrupt = it }
    }
}

/** Desktop ⚙ Settings › Mascot: design picker, switching at random, the night window. */
@Composable
private fun MascotSettings(prefs: android.content.SharedPreferences) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val p = LocalYedu.current
    var m by remember { mutableStateOf(MascotPrefs.load(context)) }
    fun save(next: MascotPrefs) {
        m = next
        prefs.edit()
            .putInt("mascot_design", next.design)
            .putBoolean("mascot_shuffle", next.shuffle)
            .putInt("mascot_shuffle_every", next.every)
            .putInt("mascot_night", next.nightStart)
            .putInt("mascot_night_end", next.nightEnd)
            .apply()
    }
    val thumbs by androidx.compose.runtime.produceState<List<androidx.compose.ui.graphics.ImageBitmap?>?>(null) {
        value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { mascotThumbnails(context) }
    }
    Text("Design", style = MaterialTheme.typography.titleSmall)
    androidx.compose.foundation.layout.FlowRow(
        Modifier.fillMaxWidth().padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        thumbs?.forEachIndexed { i, thumb ->
            if (thumb == null) return@forEachIndexed
            val d = i + 1
            val selected = d == m.design
            androidx.compose.foundation.Image(
                thumb,
                contentDescription = "Design $d",
                filterQuality = androidx.compose.ui.graphics.FilterQuality.None,
                modifier = Modifier
                    .size(56.dp, 64.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (selected) p.accent.copy(alpha = 0.22f) else p.surface)
                    .border(if (selected) 2.dp else 1.dp, if (selected) p.accent else p.border, RoundedCornerShape(10.dp))
                    .clickable {
                        // A hand pick restarts the shuffle's timer, as on desktop.
                        prefs.edit().putLong("mascot_shuffled_at", System.currentTimeMillis()).apply()
                        save(m.copy(design = d))
                    }
                    .padding(4.dp),
            )
        }
    }
    AnalysisCheckRow("Switch at random", "Another design now and then", m.shuffle) {
        if (it) prefs.edit().putLong("mascot_shuffled_at", 0).apply()
        save(m.copy(shuffle = it))
    }
    if (m.shuffle) {
        var step by remember { mutableStateOf(shuffleStep(m.every).toFloat()) }
        Text(shuffleLabel(shuffleMinutes(step.toInt())), color = p.muted, style = MaterialTheme.typography.bodySmall)
        androidx.compose.material3.Slider(
            value = step,
            onValueChange = { step = it.roundToInt().toFloat() },
            onValueChangeFinished = { save(m.copy(every = shuffleMinutes(step.toInt()))) },
            valueRange = 0f..(SHUFFLE_STEPS - 1).toFloat(),
        )
    }
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("Night look", style = MaterialTheme.typography.titleSmall)
            Text("Fireflies and night lines", color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        MinuteButton("From", m.nightStart) { save(m.copy(nightStart = it)) }
        MinuteButton("to", m.nightEnd) { save(m.copy(nightEnd = it)) }
    }
}

@Composable
private fun MinuteButton(label: String, minutes: Int, onPick: (Int) -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    androidx.compose.material3.OutlinedButton(onClick = {
        android.app.TimePickerDialog(context, { _, h, min -> onPick(h * 60 + min) }, minutes / 60, minutes % 60, true).show()
    }) { Text("$label %02d:%02d".format(minutes / 60, minutes % 60)) }
}
