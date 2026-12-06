package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.KnownWordEntry
import io.github.caocaochan.hanstat.readerbridge.curriculumLevelMetas

private enum class VocabularyTab(val label: String) {
    Known("Known words"),
    Levels("Levels"),
    Lists("Lists"),
    Names("Names & terms"),
    Matching("Matching"),
    Anki("Anki"),
}

private enum class KnownFilter(val label: String) {
    AllKnown("All known"),
    Marked("Marked known"),
}

private enum class CurriculumChoice(val label: String, val kind: CurriculumKind) {
    Hsk2025("HSK 3.0", CurriculumKind.HSK2025),
    Hsk2021("HSK 2021", CurriculumKind.HSK2021),
    Hsk2("HSK 2.0", CurriculumKind.HSK2),
    Tocfl("TOCFL", CurriculumKind.TOCFL),
    Korean("Korean", CurriculumKind.KOREAN),
}

@Composable
internal fun VocabularyScreen(
    offlineLibrary: OfflineLibraryModel,
) {
    val p = LocalYedu.current
    val state = offlineLibrary.vocabulary
    val vocabVersion = offlineLibrary.vocabVersion
    val anki = offlineLibrary.anki

    var tab by rememberSaveable { mutableStateOf(VocabularyTab.Known) }
    var koreanTab by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(KnownFilter.AllKnown) }
    var addWordInput by rememberSaveable { mutableStateOf("") }
    var curriculum by rememberSaveable { mutableStateOf(CurriculumChoice.Hsk2025) }
    var termInput by rememberSaveable { mutableStateOf("") }
    var pickerError by rememberSaveable { mutableStateOf<String?>(null) }

    val listPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) offlineLibrary.importWordList(uri, koreanTab)
    }
    val ankiPermissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        offlineLibrary.refreshAnkiConnection()
    }

    LaunchedEffect(tab) {
        if (tab == VocabularyTab.Anki) offlineLibrary.refreshAnkiConnection()
    }

    PreviewPanel {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            VocabularyTab.entries.forEach { option ->
                FilterChip(tab == option, { tab = option }, { Text(option.label) })
            }
        }

        when (tab) {
            VocabularyTab.Known -> {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese") })
                    FilterChip(koreanTab, { koreanTab = true }, { Text("Korean") })
                }
                val totalKnown = remember(vocabVersion, koreanTab) {
                    offlineLibrary.knownWordCount(koreanTab)
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Metric(totalKnown.toString(), "Known words", Modifier.weight(1f))
                    val markedCount = if (koreanTab) state.markedKnownKo.size else state.markedKnownZh.size
                    Metric(markedCount.toString(), "Marked manually", Modifier.weight(1f))
                }
                AnalysisSearch("Search known words", query, { query = it })
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    KnownFilter.entries.forEach { option ->
                        FilterChip(filter == option, { filter = option }, { Text(option.label) })
                    }
                }
                AnalysisSearch("Mark a word known", addWordInput, { addWordInput = it })
                val toAdd = addWordInput.trim()
                Button(
                    enabled = toAdd.isNotEmpty(),
                    onClick = {
                        offlineLibrary.setWordKnown(toAdd, koreanTab, true)
                        addWordInput = ""
                    },
                ) { Text("Mark known") }

                val matches by produceState<List<KnownWordEntry>>(emptyList(), query, koreanTab, filter, vocabVersion) {
                    value = offlineLibrary.searchKnownWords(
                        query = query,
                        korean = koreanTab,
                        markedOnly = filter == KnownFilter.Marked,
                        limit = 150,
                    )
                }
                if (matches.isEmpty()) {
                    Text(
                        if (totalKnown == 0) "No known words yet. Tick HSK/TOCFL/Korean levels, import a list, or mark words while reading."
                        else "No matching words",
                        color = p.muted,
                    )
                }
                matches.forEach { entry ->
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(entry.word, style = MaterialTheme.typography.titleMedium)
                            Text(entry.source, color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        TextButton(onClick = { offlineLibrary.setWordKnown(entry.word, koreanTab, false) }) {
                            Text("Mark unknown")
                        }
                    }
                    HorizontalDivider(color = p.border)
                }
            }

            VocabularyTab.Levels -> {
                SectionHeading("Vocabulary levels")
                AnalysisChoices(
                    "Curriculum",
                    CurriculumChoice.entries.map { it.label },
                    curriculum.label,
                ) { label ->
                    curriculum = CurriculumChoice.entries.first { it.label == label }
                }
                val metas = remember(curriculum) { curriculumLevelMetas(curriculum.kind) }
                val activeLevels = state.levelsFor(curriculum.kind)
                metas.forEach { meta ->
                    val lvl = meta.level.toInt()
                    AnalysisCheckRow(
                        title = meta.label,
                        detail = "${meta.wordCount} words",
                        checked = lvl in activeLevels,
                    ) { enabled ->
                        offlineLibrary.toggleCurriculumLevel(curriculum.kind, lvl, enabled)
                    }
                }
            }

            VocabularyTab.Lists -> {
                SectionHeading("Imported word lists")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese") })
                    FilterChip(koreanTab, { koreanTab = true }, { Text("Korean") })
                }
                val visibleLists = state.wordLists.filter { it.korean == koreanTab }
                if (visibleLists.isEmpty()) {
                    Text("No imported word lists for ${if (koreanTab) "Korean" else "Chinese"}.", color = p.muted)
                } else {
                    visibleLists.forEach { list ->
                        AnalysisCheckRow(
                            title = list.name,
                            detail = "${list.words.size} words",
                            checked = list.enabled,
                        ) { enabled ->
                            offlineLibrary.setWordListEnabled(list.id, enabled)
                        }
                        TextButton(onClick = { offlineLibrary.removeWordList(list.id) }) {
                            Text("Remove list", color = p.red)
                        }
                        HorizontalDivider(color = p.border)
                    }
                }
                pickerError?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
                Button(onClick = {
                    pickerError = null
                    try {
                        listPicker.launch(arrayOf("text/*", "text/plain", "text/tab-separated-values", "text/csv", "application/octet-stream"))
                    } catch (_: ActivityNotFoundException) {
                        pickerError = "No Android file picker is available."
                    }
                }) {
                    Text("Import word list (.txt / .tsv)")
                }
            }

            VocabularyTab.Names -> {
                SectionHeading("Names and terms")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese") })
                    FilterChip(koreanTab, { koreanTab = true }, { Text("Korean") })
                }
                val activeNames = if (koreanTab) state.namesKo else state.namesZh
                AnalysisSearch("Name or term", termInput, { termInput = it })
                val term = termInput.trim()
                Button(
                    onClick = {
                        offlineLibrary.addNames(listOf(term), koreanTab)
                        termInput = ""
                    },
                    enabled = term.isNotEmpty() && term !in activeNames,
                ) { Text("Add term") }
                if (activeNames.isEmpty()) Text("No names or terms saved", color = p.muted)
                activeNames.forEach { name ->
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                        TextButton(onClick = { offlineLibrary.removeName(name, koreanTab) }) { Text("Remove") }
                    }
                    HorizontalDivider(color = p.border)
                }
            }

            VocabularyTab.Matching -> {
                SectionHeading("Matching rules")
                AnalysisCheckRow(
                    "Match Chinese script variants",
                    "Treat Simplified and Traditional spellings as equivalent",
                    state.matchScriptVariants,
                ) { enabled ->
                    offlineLibrary.setMatchingRules(enabled, state.matchKoreanForms)
                }
                AnalysisCheckRow(
                    "Match Korean dictionary forms",
                    "Strip common particles and match base words",
                    state.matchKoreanForms,
                ) { enabled ->
                    offlineLibrary.setMatchingRules(state.matchScriptVariants, enabled)
                }
            }

            VocabularyTab.Anki -> {
                SectionHeading("AnkiDroid")
                when (anki.connection) {
                    AnkiConnectionState.Unavailable -> {
                        OperationStatus("AnkiDroid not detected", failed = true)
                        Text(
                            "Install AnkiDroid and open its collection once to sync card maturity and create cards while reading.",
                            color = p.muted,
                        )
                        Button(onClick = offlineLibrary::refreshAnkiConnection) { Text("Check again") }
                    }
                    AnkiConnectionState.PermissionNeeded -> {
                        OperationStatus("Permission required", failed = false)
                        Text(
                            "Allow 夜读 to access AnkiDroid decks, note types, and card review statuses.",
                            color = p.muted,
                        )
                        Button(onClick = { ankiPermissionLauncher.launch(ANKI_READ_WRITE_PERMISSION) }) {
                            Text("Grant AnkiDroid access")
                        }
                    }
                    AnkiConnectionState.Ready -> {
                        OperationStatus("Connected to AnkiDroid", failed = false)
                        if (anki.decks.isNotEmpty()) {
                            val deckLabels = listOf("All decks") + anki.decks.map { it.name }
                            val selectedDeckLabel = anki.config.deckName.ifBlank { "All decks" }
                            AnalysisChoices("Deck", deckLabels, selectedDeckLabel) { chosen ->
                                if (chosen == "All decks") {
                                    offlineLibrary.updateAnkiConfig { it.copy(deckId = -1L, deckName = "") }
                                } else {
                                    val found = anki.decks.firstOrNull { it.name == chosen }
                                    if (found != null) {
                                        offlineLibrary.updateAnkiConfig { it.copy(deckId = found.id, deckName = found.name) }
                                    }
                                }
                            }
                        }
                        if (anki.models.isNotEmpty()) {
                            val selectedModel = anki.models.firstOrNull { it.id == anki.config.modelId } ?: anki.models.first()
                            AnalysisChoices("Note type", anki.models.map { it.name }, selectedModel.name) { chosen ->
                                val found = anki.models.firstOrNull { it.name == chosen }
                                if (found != null) {
                                    offlineLibrary.updateAnkiConfig {
                                        it.copy(
                                            modelId = found.id,
                                            modelName = found.name,
                                            wordFieldIndex = 0,
                                            meaningFieldIndex = 1.coerceAtMost(found.fields.lastIndex),
                                            sentenceFieldIndex = if (found.fields.size > 2) 2 else -1,
                                        )
                                    }
                                }
                            }
                            if (selectedModel.fields.isNotEmpty()) {
                                val wordField = selectedModel.fields.getOrElse(anki.config.wordFieldIndex) { selectedModel.fields.first() }
                                AnalysisChoices("Word field", selectedModel.fields, wordField) { chosen ->
                                    val idx = selectedModel.fields.indexOf(chosen).coerceAtLeast(0)
                                    offlineLibrary.updateAnkiConfig { it.copy(wordFieldIndex = idx) }
                                }
                                val meaningField = selectedModel.fields.getOrElse(anki.config.meaningFieldIndex) {
                                    selectedModel.fields.getOrElse(1) { selectedModel.fields.first() }
                                }
                                AnalysisChoices("Meaning field", selectedModel.fields, meaningField) { chosen ->
                                    val idx = selectedModel.fields.indexOf(chosen).coerceAtLeast(0)
                                    offlineLibrary.updateAnkiConfig { it.copy(meaningFieldIndex = idx) }
                                }
                                val sentenceOptions = listOf("None") + selectedModel.fields
                                val sentenceField = selectedModel.fields.getOrNull(anki.config.sentenceFieldIndex) ?: "None"
                                AnalysisChoices("Sentence field", sentenceOptions, sentenceField) { chosen ->
                                    val idx = if (chosen == "None") -1 else selectedModel.fields.indexOf(chosen)
                                    offlineLibrary.updateAnkiConfig { it.copy(sentenceFieldIndex = idx) }
                                }
                            }
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Metric(anki.snapshot.matureWords.size.toString(), "Mature", Modifier.weight(1f))
                            Metric(anki.snapshot.youngWords.size.toString(), "Young", Modifier.weight(1f))
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Metric(anki.snapshot.learningWords.size.toString(), "Learning", Modifier.weight(1f))
                            Metric(anki.snapshot.newWords.size.toString(), "New", Modifier.weight(1f))
                        }
                        anki.statusMessage?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                        anki.error?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(
                                enabled = !anki.syncing,
                                onClick = offlineLibrary::syncAnkiStatuses,
                            ) {
                                Text(if (anki.syncing) "Syncing…" else "Sync card statuses")
                            }
                            if (anki.snapshot.totalCount > 0) {
                                TextButton(onClick = offlineLibrary::clearAnkiCache) { Text("Clear cache") }
                            }
                        }
                    }
                }
            }
        }
    }
}
