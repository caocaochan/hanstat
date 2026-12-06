package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

internal enum class SettingsGroup(val title: String, val detail: String) {
    Reader("Reader", "Reading direction and fullscreen controls"),
    Dictionary("Dictionaries", "Import, enable and order Yomitan dictionaries"),
    Goals("Reading goal", "Daily reading time"),
    Analysis("Analysis options", "Segmenters and writing style"),
    Voices("Read-aloud voices", "Sample voices and voice profiles"),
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
) {
    PreviewPanel {
        when (group) {
            SettingsGroup.Reader -> {
                AnalysisChoices("Default reading direction", listOf("Horizontal", "Vertical"), if (defaultVertical) "Vertical" else "Horizontal") {
                    onDefaultVertical(it == "Vertical")
                }
                AnalysisCheckRow("Tap blank space to show or hide controls", null, tapToToggle, onTapToToggle)
            }
            SettingsGroup.Dictionary -> DictionarySettings(
                dictionaries = dictionaries,
                onImport = onImportDictionary,
                onToggle = onToggleDictionary,
                onMove = onMoveDictionary,
                onRemove = onRemoveDictionary,
            )
            SettingsGroup.Goals -> {
                val options = listOf(15, 25, 30, 45, 60)
                AnalysisChoices("Minutes per day", options.map(Int::toString), goal.toString()) { onGoal(it.toInt()) }
            }
            SettingsGroup.Analysis -> AnalysisDefaultsPreview()
            SettingsGroup.Voices -> VoiceSettingsPreview()
            SettingsGroup.Storage -> ModelSettingsPreview()
            SettingsGroup.Shortcuts -> ReaderShortcutSettings(shortcuts, onShortcuts)
        }
    }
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
private fun AnalysisDefaultsPreview() {
    var simplified by rememberSaveable { mutableStateOf("LTP") }
    var traditional by rememberSaveable { mutableStateOf("CKIP") }
    var writingStyle by rememberSaveable { mutableStateOf(false) }
    AnalysisChoices("Simplified Chinese segmenter", listOf("LTP", "CKIP"), simplified) { simplified = it }
    AnalysisChoices("Traditional Chinese segmenter", listOf("LTP", "CKIP"), traditional) { traditional = it }
    AnalysisCheckRow("Rate writing style", "Sample local-model setting", writingStyle) { writingStyle = it }
}

@Composable
private fun VoiceSettingsPreview() {
    val p = LocalYedu.current
    var language by rememberSaveable { mutableStateOf("Chinese") }
    var chineseVoice by rememberSaveable { mutableStateOf("Meadow") }
    var koreanVoice by rememberSaveable { mutableStateOf("Harbor") }
    var profileName by rememberSaveable { mutableStateOf("") }
    var profiles by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var preview by rememberSaveable { mutableStateOf<String?>(null) }
    val chinese = language == "Chinese"
    val chosen = if (chinese) chineseVoice else koreanVoice
    AnalysisChoices("Voice language", listOf("Chinese", "Korean"), language) { language = it; preview = null }
    AnalysisChoices("Sample voice", if (chinese) listOf("Meadow", "River") else listOf("Harbor", "Pine"), chosen) {
        if (chinese) chineseVoice = it else koreanVoice = it
        preview = null
    }
    TextButton(onClick = { preview = chosen }) { Text("Preview voice") }
    preview?.let { Text("Sample voice selected · $it", color = p.tealText) }
    SectionHeading("Voice profiles")
    AnalysisSearch("Profile name", profileName, { profileName = it })
    val name = profileName.trim()
    Button(
        enabled = name.isNotEmpty() && name !in profiles,
        onClick = { profiles = ArrayList(profiles + name); profileName = "" },
    ) { Text("Save sample profile") }
    profiles.forEach { profile ->
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(profile, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
            TextButton(onClick = { profiles = ArrayList(profiles - profile) }) { Text("Remove") }
        }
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
