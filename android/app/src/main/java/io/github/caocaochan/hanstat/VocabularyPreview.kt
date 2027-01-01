package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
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
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.KnownWordEntry
import io.github.caocaochan.hanstat.readerbridge.curriculumLevelMetas
import io.github.caocaochan.hanstat.readerbridge.foldChineseT2s
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private enum class VocabularyTab(val label: String) {
    Known("Known words"),
    Learned("Learned"),
    LookedUp("Looked up"),
    Levels("Levels"),
    Lists("Word lists"),
    Saved("Saved words"),
    Notes("Notes"),
    Names("Names & terms"),
}

/** The top tabs; each holds one or more pages picked with chips, so nothing hides off-screen. */
private enum class VocabularySection(val label: String, val pages: List<VocabularyTab>) {
    Words("Words", listOf(VocabularyTab.Known, VocabularyTab.Learned, VocabularyTab.LookedUp, VocabularyTab.Saved)),
    Levels("Levels", listOf(VocabularyTab.Levels, VocabularyTab.Lists)),
    Names("Names", listOf(VocabularyTab.Names)),
    Notes("Notes", listOf(VocabularyTab.Notes)),
}

private enum class KnownFilter(val label: String) {
    AllKnown("All"),
    Marked("Marked"),
    MarkedUnknown("Marked unknown"),
}

private enum class VocabExportScope {
    AllKnown,
    MarkedKnown,
    MarkedUnknown,
    LearnedReading,
}

internal enum class NamesListSort(val label: String) {
    Recent("Recent"),
    Alpha("A–Z"),
}

internal fun parseBatchNamesInput(raw: String): List<String> =
    raw.split('\n', '\r', ',', '，', '、', ';', '；', '\t')
        .map(String::trim)
        .filter(String::isNotEmpty)
        .distinct()

internal fun orderNamesList(
    names: List<String>,
    sort: NamesListSort,
    timestamps: Map<String, Long>,
): List<String> = when (sort) {
    NamesListSort.Recent -> names.withIndex()
        .sortedWith(
            compareByDescending<IndexedValue<String>> { timestamps[it.value] ?: 0L }
                .thenByDescending { it.index },
        )
        .map { it.value }
    NamesListSort.Alpha -> names.sortedWith(
        compareBy<String>({ it.lowercase() }, { it }),
    )
}

private enum class CurriculumChoice(val label: String, val kind: CurriculumKind, val langCode: String) {
    Hsk2025("HSK 3.0 (2025)", CurriculumKind.HSK2025, "zh"),
    Hsk2021("HSK 3.0 (2021)", CurriculumKind.HSK2021, "zh"),
    Hsk2("HSK 2.0 (2012)", CurriculumKind.HSK2, "zh"),
    Tocfl("TOCFL (2024)", CurriculumKind.TOCFL, "zh"),
    Korean("Korean curriculum", CurriculumKind.KOREAN, "ko"),
    Jlpt("JLPT (unofficial)", CurriculumKind.JLPT, "ja"),
    CefrEn("CEFR English", CurriculumKind.CEFR_EN, "en"),
    CefrDe("CEFR German", CurriculumKind.CEFR_DE, "de"),
    CefrFr("CEFR French", CurriculumKind.CEFR_FR, "fr"),
    CefrEs("CEFR Spanish", CurriculumKind.CEFR_ES, "es"),
    CefrId("CEFR Indonesian", CurriculumKind.CEFR_ID, "id"),
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun VocabularyScreen(
    offlineLibrary: OfflineLibraryModel,
    selectedLang: BookLanguage = BookLanguage.Simplified,
    onOpenSaved: (ImportedBook, ReaderSavedItem) -> Unit = { _, _ -> },
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = offlineLibrary.vocabulary
    val vocabVersion = offlineLibrary.vocabVersion

    var tab by rememberSaveable { mutableStateOf(VocabularyTab.Known) }
    if (offlineLibrary.savedWordAsked != null) tab = VocabularyTab.Saved
    val selectedLangCode = selectedLang.dictCode
    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(KnownFilter.AllKnown) }
    var curriculum by rememberSaveable { mutableStateOf(CurriculumChoice.Hsk2025) }
    var termInput by rememberSaveable { mutableStateOf("") }
    var pickerError by rememberSaveable { mutableStateOf<String?>(null) }
    var namesStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var vocabExportStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingExportScope by remember { mutableStateOf(VocabExportScope.AllKnown) }
    var pendingExportCsv by remember { mutableStateOf(false) }
    var learnedTakenBackOnly by rememberSaveable { mutableStateOf(false) }
    var lookedUpMinCount by rememberSaveable { mutableIntStateOf(3) }
    var lookedUpHideKnown by rememberSaveable { mutableStateOf(true) }
    var confirmClearManual by remember { mutableStateOf(false) }
    var confirmClearNames by remember { mutableStateOf(false) }
    var namesSort by rememberSaveable { mutableStateOf(NamesListSort.Recent) }
    var selectedNames by remember { mutableStateOf(setOf<String>()) }
    var undoRemovedNames by remember { mutableStateOf<List<String>>(emptyList()) }
    LaunchedEffect(selectedLangCode, tab) {
        selectedNames = emptySet()
        undoRemovedNames = emptyList()
    }

    val listPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
        if (uris.isNotEmpty()) offlineLibrary.importWordLists(uris, selectedLang)
    }
    var savedWordsStatus by rememberSaveable { mutableStateOf<String?>(null) }
    val savedWordsExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val csv = offlineLibrary.exportSavedWordsCsv()
            if (csv == null) {
                savedWordsStatus = "No saved words to export."
                return@launch
            }
            val ok = withContext(Dispatchers.IO) {
                runCatching {
                    context.contentResolver.openOutputStream(uri)?.use { out ->
                        out.write(csv.toByteArray(Charsets.UTF_8))
                    } != null
                }.getOrDefault(false)
            }
            savedWordsStatus = if (ok) "Exported Saved words CSV." else "Couldn’t write Saved words CSV."
        }
    }
    val namesExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        val namesList = state.names(selectedLangCode)
        scope.launch {
            val res = withContext(Dispatchers.IO) {
                runCatching {
                    context.contentResolver.openOutputStream(uri)?.use { out ->
                        out.write((namesList.joinToString("\n") + "\n").toByteArray(Charsets.UTF_8))
                    } ?: throw IOException("Could not write to the selected file.")
                    namesList.size
                }
            }
            namesStatus = res.fold(
                onSuccess = { "Exported ${formatCount(it)} names & terms." },
                onFailure = { it.localizedMessage ?: "Export failed." },
            )
        }
    }
    fun performVocabExport(uri: Uri) {
        val exportScope = pendingExportScope
        val asCsv = pendingExportCsv
        val lang = selectedLang
        scope.launch {
            val payload = when (exportScope) {
                VocabExportScope.AllKnown -> offlineLibrary.exportAllKnownWords(lang, asCsv)
                VocabExportScope.MarkedKnown -> offlineLibrary.exportManualWords(lang, false, asCsv)
                VocabExportScope.MarkedUnknown -> offlineLibrary.exportManualWords(lang, true, asCsv)
                VocabExportScope.LearnedReading -> offlineLibrary.exportActiveLearnedWords(lang, asCsv)
            }
            if (payload == null) {
                vocabExportStatus = "No words to export."
                return@launch
            }
            val (count, body) = payload
            val res = withContext(Dispatchers.IO) {
                runCatching {
                    context.contentResolver.openOutputStream(uri)?.use { out ->
                        out.write(body.toByteArray(Charsets.UTF_8))
                    } ?: throw IOException("Could not write to the selected file.")
                }
            }
            val label = when (exportScope) {
                VocabExportScope.AllKnown -> "known"
                VocabExportScope.MarkedKnown -> "manually marked known"
                VocabExportScope.MarkedUnknown -> "manually marked unknown"
                VocabExportScope.LearnedReading -> "learned-from-reading"
            }
            vocabExportStatus = res.fold(
                onSuccess = {
                    "Exported ${formatCount(count)} $label ${if (count == 1) "word" else "words"}."
                },
                onFailure = { it.localizedMessage ?: "Export failed." },
            )
        }
    }
    val vocabCsvExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri: Uri? ->
        if (uri != null) performVocabExport(uri)
    }
    val vocabTxtExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri: Uri? ->
        if (uri != null) performVocabExport(uri)
    }
    fun launchVocabExport(exportScope: VocabExportScope, asCsv: Boolean) {
        vocabExportStatus = null
        pendingExportScope = exportScope
        pendingExportCsv = asCsv
        val stem = when (exportScope) {
            VocabExportScope.AllKnown -> "yedu-known-words-$selectedLangCode"
            VocabExportScope.MarkedKnown -> "yedu-manually-marked-known-$selectedLangCode"
            VocabExportScope.MarkedUnknown -> "yedu-manually-marked-unknown-$selectedLangCode"
            VocabExportScope.LearnedReading -> "yedu-learned-from-reading-$selectedLangCode"
        }
        val ext = if (asCsv) "csv" else "txt"
        try {
            if (asCsv) vocabCsvExporter.launch("$stem.$ext") else vocabTxtExporter.launch("$stem.$ext")
        } catch (_: ActivityNotFoundException) {
            vocabExportStatus = "No Android file picker is available."
        }
    }
    Column(Modifier.fillMaxSize()) {
        val section = VocabularySection.entries.first { tab in it.pages }
        if (BuildConfig.EREADER_BUILD) {
            PageTabs(VocabularySection.entries.map { it.label }, section.ordinal) { i ->
                if (section.ordinal != i) tab = VocabularySection.entries[i].pages.first()
            }
        } else SecondaryTabRow(
            selectedTabIndex = section.ordinal,
            containerColor = p.base,
            contentColor = p.accentText,
            divider = { HorizontalDivider(color = p.border.soft(0.6f)) },
        ) {
            VocabularySection.entries.forEach { option ->
                Tab(
                    selected = section == option,
                    onClick = { if (section != option) tab = option.pages.first() },
                    text = { FitText(option.label, MaterialTheme.typography.titleSmall) },
                    selectedContentColor = p.accentText,
                    unselectedContentColor = p.muted,
                )
            }
        }
        if (section.pages.size > 1) {
            ChipRow(
                Modifier.fillMaxWidth(), Modifier.padding(horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp).padding(top = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                section.pages.forEach { page ->
                    FilterChip(tab == page, { tab = page; query = "" }, { Text(page.label, maxLines = 1) })
                }
            }
        }

        if (tab == VocabularyTab.Saved) {
            SavedWordsManager(offlineLibrary, selectedLang)
            return@Column
        }
        if (tab == VocabularyTab.Notes) {
            SavedNotesScreen(offlineLibrary.books, selectedLang, onOpenSaved, offlineLibrary::savedItemsChanged)
            return@Column
        }
        val cachedMatches = remember(tab, query, selectedLang, filter, vocabVersion) {
            if (tab == VocabularyTab.Known && filter != KnownFilter.MarkedUnknown) {
                offlineLibrary.peekKnownWordsSearch(query, selectedLang, filter == KnownFilter.Marked, 5000)
            } else {
                emptyList()
            }
        }
        val matches by produceState(cachedMatches ?: emptyList(), tab, query, selectedLang, filter, vocabVersion) {
            value = if (tab == VocabularyTab.Known && filter != KnownFilter.MarkedUnknown) {
                offlineLibrary.peekKnownWordsSearch(query, selectedLang, filter == KnownFilter.Marked, 5000)
                    ?: offlineLibrary.searchKnownWords(
                        query = query,
                        language = selectedLang,
                        markedOnly = filter == KnownFilter.Marked,
                        limit = 5000,
                    )
            } else {
                emptyList()
            }
        }

        val takenBackSet = remember(state, selectedLangCode) {
            state.takenBack(selectedLangCode).toSet()
        }
        val cardMaker = LocalCardMaker.current
        val localZoneId = remember { java.time.ZoneId.systemDefault() }
        val langCurricula = remember(selectedLangCode) { CurriculumChoice.entries.filter { it.langCode == selectedLangCode } }
        val activeCurriculum = if (curriculum in langCurricula) curriculum else langCurricula.firstOrNull() ?: CurriculumChoice.Hsk2025
        val activeCurriculumMetas = remember(activeCurriculum.kind) { curriculumLevelMetas(activeCurriculum.kind) }
        val readBooksInLang = remember(state, selectedLangCode) {
            state.readBooks.filter { it.lang == selectedLangCode }.sortedByDescending { it.markedAt }
        }
        // Use the same key as the matcher and desktop while keeping the original
        // spelling for display. Fold the whole batch in one native call.
        val learned = remember(tab, state, selectedLangCode, takenBackSet, readBooksInLang) {
            if (tab != VocabularyTab.Learned) emptyList()
            else {
                val byWord = LinkedHashMap<String, MutableList<String>>()
                readBooksInLang.filterNot { it.noWords }.forEach { rb ->
                    rb.words.forEach { w -> byWord.getOrPut(w) { mutableListOf() }.add(rb.title) }
                }
                state.across(selectedLangCode).forEach { w ->
                    byWord.getOrPut(w) { mutableListOf() }.add("Across books")
                }
                val all = (byWord.keys + takenBackSet).toList()
                val keys = if (selectedLangCode == "zh" && state.matchScriptVariants) {
                    all.zip(foldChineseT2s(all.joinToString("\u0000")).split('\u0000')).toMap()
                } else emptyMap()
                fun key(w: String) = keys[w] ?: w
                val excluded = takenBackSet.mapTo(hashSetOf(), ::key)
                val display = HashMap<String, String>()
                val sources = LinkedHashMap<String, MutableSet<String>>()
                byWord.forEach { (word, titles) ->
                    val canonical = key(word)
                    display.putIfAbsent(canonical, word)
                    sources.getOrPut(canonical) { linkedSetOf() }.addAll(titles)
                }
                sources.map { (canonical, titles) ->
                    Triple(display.getValue(canonical), titles.joinToString(" · "), canonical in excluded)
                }
            }
        }
        val learnedRows = remember(learned, query, learnedTakenBackOnly) {
            val q = query.trim()
            learned.filter { (word, sources, takenBack) ->
                (!learnedTakenBackOnly || takenBack) &&
                    (q.isEmpty() || word.contains(q, ignoreCase = true) || sources.contains(q, ignoreCase = true))
            }
        }

        val lookupsVersion = offlineLibrary.lookupsVersion
        val lookedUp by produceState<List<LookedUpWord>?>(null, tab, selectedLang, lookupsVersion) {
            value = if (tab == VocabularyTab.LookedUp) offlineLibrary.lookedUpWords(selectedLang) else null
        }
        val filteredLookedUp by produceState<List<Pair<LookedUpWord, Boolean>>?>(
            null, tab, lookedUp, query, lookedUpMinCount, lookedUpHideKnown, selectedLang, vocabVersion,
        ) {
            val all = lookedUp
            if (tab != VocabularyTab.LookedUp || all == null) {
                value = null
                return@produceState
            }
            val q = query.trim()
            value = withContext(Dispatchers.Default) {
                val out = ArrayList<Pair<LookedUpWord, Boolean>>(all.size.coerceAtMost(256))
                for (row in all) {
                    if (row.count < lookedUpMinCount) continue
                    if (q.isNotEmpty() && !row.word.contains(q, ignoreCase = true)) continue
                    val known = offlineLibrary.isWordKnown(row.word, selectedLang)
                    if (lookedUpHideKnown && known) continue
                    out.add(row to known)
                }
                out
            }
        }
        val activeNamesList = state.names(selectedLangCode)
        val parsedBatchNames = remember(termInput) { parseBatchNamesInput(termInput) }
        val newBatchNames = remember(parsedBatchNames, activeNamesList) { parsedBatchNames.filterNot { it in activeNamesList } }
        val visibleNamesList = remember(
            activeNamesList,
            termInput,
            namesSort,
            state.nameStates,
            selectedLangCode,
            state.matchScriptVariants,
        ) {
            val q = termInput.trim()
            val qLower = q.lowercase()
            val qFolded = if (selectedLangCode == "zh" && state.matchScriptVariants && q.isNotEmpty()) {
                foldChineseT2s(q)
            } else {
                null
            }
            val filtered = if (q.isEmpty()) {
                activeNamesList
            } else {
                activeNamesList.filter { name ->
                    name.contains(q, ignoreCase = true) ||
                        name.lowercase().contains(qLower) ||
                        (qFolded != null && foldChineseT2s(name).contains(qFolded))
                }
            }
            orderNamesList(filtered, namesSort, state.nameStates[selectedLangCode].orEmpty())
        }

        val vocabListState = rememberLazyListState()
        PagedLazyColumn(
            modifier = Modifier.fillMaxSize(),
            state = vocabListState,
            contentPadding = PaddingValues(
                horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 16.dp,
            ),
            verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 6.dp else 12.dp),
        ) {
            item(key = "vocabulary-history") {
                TextButton({ offlineLibrary.vocabularyHistory = selectedLang to progressWords(query.trim().ifEmpty { null }) }) {
                    Text(if (query.isBlank()) "Vocabulary history" else "History for “$query”")
                }
            }
            when (tab) {
                VocabularyTab.Saved, VocabularyTab.Notes -> Unit
                VocabularyTab.Known -> {
                    item(key = "known-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            ChipRow(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                KnownFilter.entries.forEach { option ->
                                    FilterChip(filter == option, { filter = option }, { Text(option.label, maxLines = 1) })
                                }
                            }
                            val totalKnown = remember(vocabVersion, selectedLang) {
                                offlineLibrary.knownWordCount(selectedLang)
                            }
                            val markedCount = state.markedKnown(selectedLangCode).size
                            val markedUnknownList = state.markedUnknown(selectedLangCode)
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .pageGroup()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(14.dp))
                                    .padding(horizontal = 16.dp, vertical = 12.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                Metric(formatCount(totalKnown), "Known words", Modifier.weight(1f))
                                Metric(formatCount(markedCount), "Marked known", Modifier.weight(1f))
                                Metric(formatCount(markedUnknownList.size), "Marked unknown", Modifier.weight(1f))
                            }
                            AnalysisSearch("Search or add a known word", query, { query = it })
                            val candidate = query.trim()
                            val alreadyKnown = remember(candidate, selectedLang, vocabVersion) {
                                candidate.isNotEmpty() && offlineLibrary.isWordKnown(candidate, selectedLang)
                            }
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                if (candidate.isNotEmpty() && !alreadyKnown) {
                                    Button(
                                        onClick = {
                                            offlineLibrary.setWordKnown(candidate, selectedLang, true)
                                            query = ""
                                        },
                                    ) {
                                        Text("+ Mark \"$candidate\" known")
                                    }
                                }
                                val (exportScope, exportLabel, exportCount) = when (filter) {
                                    KnownFilter.AllKnown -> Triple(VocabExportScope.AllKnown, "all", totalKnown)
                                    KnownFilter.Marked -> Triple(VocabExportScope.MarkedKnown, "marked", markedCount)
                                    KnownFilter.MarkedUnknown -> Triple(VocabExportScope.MarkedUnknown, "unknown", markedUnknownList.size)
                                }
                                if (exportCount > 0) {
                                    OutlinedButton(onClick = { launchVocabExport(exportScope, true) }) {
                                        Text("Export $exportLabel .csv")
                                    }
                                    OutlinedButton(onClick = { launchVocabExport(exportScope, false) }) {
                                        Text("Export $exportLabel .txt")
                                    }
                                }
                                if (markedCount > 0 || markedUnknownList.isNotEmpty()) {
                                    OutlinedButton(onClick = { confirmClearManual = true }) {
                                        Text("Clear all manual marks")
                                    }
                                }
                            }
                            vocabExportStatus?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                        }
                    }

                    if (filter == KnownFilter.MarkedUnknown) {
                        val markedUnknownList = state.markedUnknown(selectedLangCode)
                        val q = query.trim()
                        val filteredUnknown = if (q.isEmpty()) markedUnknownList else markedUnknownList.filter { it.contains(q, ignoreCase = true) }
                        if (filteredUnknown.isEmpty()) {
                            item(key = "unknown-empty") {
                                Text(
                                    if (markedUnknownList.isEmpty()) "No words manually marked unknown."
                                    else "No matching words",
                                    color = p.muted,
                                )
                            }
                        } else {
                            items(filteredUnknown, key = { "unk/$it" }) { word ->
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        Text(word, style = MaterialTheme.typography.titleMedium)
                                        Text("Manually marked unknown", color = p.muted, style = MaterialTheme.typography.bodySmall)
                                    }
                                    TextButton(onClick = { offlineLibrary.restoreMarkedUnknown(word, selectedLang) }) {
                                        Text("Restore")
                                    }
                                }
                                HorizontalDivider(color = p.border)
                            }
                        }
                    } else if (matches.isEmpty()) {
                        item(key = "known-empty") {
                            val totalKnown = remember(vocabVersion, selectedLang) {
                                offlineLibrary.knownWordCount(selectedLang)
                            }
                            Text(
                                if (totalKnown == 0) "No known words yet. Tick curriculum levels, import a list, or mark words while reading."
                                else "No matching words",
                                color = p.muted,
                            )
                        }
                    } else {
                        items(matches, key = { "${it.word}/${it.source}" }) { entry ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(entry.word, style = MaterialTheme.typography.titleMedium)
                                    Text(entry.source, color = p.muted, style = MaterialTheme.typography.bodySmall)
                                }
                                TextButton(onClick = { offlineLibrary.setWordKnown(entry.word, selectedLang, false) }) {
                                    Text("Mark unknown")
                                }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                }

                VocabularyTab.Learned -> {
                    item(key = "learned-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            ChipRow(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                FilterChip(learnedTakenBackOnly, { learnedTakenBackOnly = !learnedTakenBackOnly }, { Text("Taken back", maxLines = 1) })
                            }
                            val totalLearned = remember(learned) { learned.count { !it.third } }
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .pageGroup()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(14.dp))
                                    .padding(horizontal = 16.dp, vertical = 12.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                Metric(formatCount(totalLearned), "Learned words", Modifier.weight(1f))
                                Metric(readBooksInLang.size.toString(), "Read books", Modifier.weight(1f))
                                Metric(takenBackSet.size.toString(), "Taken back", Modifier.weight(1f))
                            }
                            AnalysisSearch("Search learned words or books", query, { query = it })
                            if (totalLearned > 0) {
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    OutlinedButton(onClick = { launchVocabExport(VocabExportScope.LearnedReading, true) }) {
                                        Text("Export .csv")
                                    }
                                    OutlinedButton(onClick = { launchVocabExport(VocabExportScope.LearnedReading, false) }) {
                                        Text("Export .txt")
                                    }
                                }
                            }
                            vocabExportStatus?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                        }
                    }
                    if (readBooksInLang.isNotEmpty()) {
                        item(key = "readbooks-header") {
                            Text(
                                "Books marked read (${readBooksInLang.size})",
                                color = p.muted,
                                style = MaterialTheme.typography.labelLarge,
                            )
                        }
                        // Every mark, also of books no longer in the library, so it can still be taken back.
                        val inLibrary = offlineLibrary.books.mapTo(hashSetOf()) { it.id }
                        items(readBooksInLang, key = { "readbook/${it.bookId}" }) { rb ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(rb.title.ifBlank { "Untitled book" }, style = MaterialTheme.typography.titleSmall)
                                    Text(
                                        buildString {
                                            if (rb.noWords) append("No words counted")
                                            else append("${rb.percent}% of words appearing ≥${rb.minCount}× · ${formatCount(rb.words.size)} words learned")
                                            if (rb.bookId !in inLibrary) append(" · Not in library")
                                        },
                                        color = p.muted,
                                        style = MaterialTheme.typography.bodySmall,
                                    )
                                }
                                TextButton(onClick = { offlineLibrary.unmarkReadBook(rb.bookId, rb.lang) }) {
                                    Text("Unmark")
                                }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                    if (learnedRows.isEmpty()) {
                        item(key = "learned-empty") {
                            Text(
                                if (readBooksInLang.isEmpty()) {
                                    "No words learned from reading yet. Open a finished book and tap Mark as read to record the frequent words it taught you."
                                } else {
                                    "No matching learned words"
                                },
                                color = p.muted,
                            )
                        }
                    } else {
                        items(learnedRows, key = { "learned/${it.first}" }) { (word, source, takenBack) ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(
                                        word,
                                        style = MaterialTheme.typography.titleMedium,
                                        color = if (takenBack) p.muted else p.text,
                                    )
                                    Text(
                                        if (takenBack) "Taken back · $source" else source,
                                        color = p.muted,
                                        style = MaterialTheme.typography.bodySmall,
                                    )
                                }
                                TextButton(onClick = {
                                    offlineLibrary.setLearnedWordTakenBack(word, selectedLang, !takenBack)
                                }) {
                                    Text(if (takenBack) "Restore" else "Take back")
                                }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                }

                VocabularyTab.LookedUp -> {
                    item(key = "lookedup-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            ChipRow(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                listOf(1, 2, 3, 5).forEach { threshold ->
                                    FilterChip(
                                        lookedUpMinCount == threshold,
                                        { lookedUpMinCount = threshold },
                                        { Text("${threshold}×+", maxLines = 1) },
                                    )
                                }
                                FilterChip(lookedUpHideKnown, { lookedUpHideKnown = !lookedUpHideKnown }, { Text("Hide known", maxLines = 1) })
                            }
                            Text(
                                "Words whose dictionary popup stayed open for a second while reading. Words you keep looking up are worth studying.",
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                            AnalysisSearch("Search looked-up words", query, { query = it })
                        }
                    }
                    val all = lookedUp
                    val rows = filteredLookedUp
                    if (all == null || rows == null) {
                        item(key = "lookedup-loading") { Text("Loading…", color = p.muted) }
                    } else {
                        if (rows.isEmpty()) {
                            item(key = "lookedup-empty") {
                                Text(
                                    if (all.isEmpty()) "No lookups yet. Tap words while reading; each popup shown for a second counts."
                                    else "No matching words (${formatCount(all.size)} looked up in all)",
                                    color = p.muted,
                                )
                            }
                        }
                        items(rows, key = { "lookedup/${it.first.key}" }, contentType = { "lookedup-row" }) { (row, known) ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(row.word, style = MaterialTheme.typography.titleMedium)
                                    val last = remember(row.lastS, localZoneId) {
                                        java.time.Instant.ofEpochSecond(row.lastS).atZone(localZoneId).toLocalDate().toString()
                                    }
                                    Text(
                                        "Looked up ${formatCount(row.count)}× · last $last",
                                        color = p.muted,
                                        style = MaterialTheme.typography.bodySmall,
                                    )
                                }
                                if (cardMaker != null) {
                                    GlyphButton(Glyph.AddCard, "Make a card") {
                                        scope.launch {
                                            val group = offlineLibrary.lookupWord(row.word, selectedLang)
                                                .firstOrNull { it.term == row.word }
                                            cardMaker.make(
                                                AnkiCardContext(
                                                    word = row.word,
                                                    language = selectedLang,
                                                    bookTitle = "",
                                                    group = group,
                                                ),
                                                selectedLang,
                                            )
                                        }
                                    }
                                }
                                TextButton(onClick = { offlineLibrary.setWordKnown(row.word, selectedLang, !known) }) {
                                    if (known) {
                                        Symbol(Glyph.KnownWord, p.accentText, 15)
                                        Spacer(Modifier.width(4.dp))
                                    }
                                    Text(if (known) "Known" else "Mark known")
                                }
                                TextButton(onClick = { offlineLibrary.forgetLookup(row.key) }) { Text("Forget") }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                }

                VocabularyTab.Levels -> {
                    val metas = activeCurriculumMetas
                    val activeLevels = state.levelsFor(activeCurriculum.kind)
                    val allLevels = metas.mapTo(hashSetOf()) { it.level.toInt() }
                    val allSelected = allLevels.isNotEmpty() && allLevels.all { it in activeLevels }

                    item(key = "levels-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading(
                                title = "Vocabulary levels",
                                action = if (allSelected) "Clear all" else "Select all",
                                onAction = {
                                    offlineLibrary.setCurriculumLevels(
                                        activeCurriculum.kind,
                                        if (allSelected) emptySet() else allLevels,
                                    )
                                },
                            )
                            if (langCurricula.size > 1) {
                                YeduDropdown(
                                    label = "Curriculum",
                                    options = langCurricula.map { it.label },
                                    selected = activeCurriculum.label,
                                    onSelect = { label ->
                                        curriculum = langCurricula.first { it.label == label }
                                    },
                                )
                            } else {
                                Text(
                                    activeCurriculum.label,
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodyMedium,
                                )
                            }
                        }
                    }
                    items(metas, key = { "${activeCurriculum.name}/${it.level}" }) { meta ->
                        val lvl = meta.level.toInt()
                        val upToSet = metas.map { it.level.toInt() }.filter { it <= lvl }.toSet()
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                AnalysisCheckRow(
                                    title = meta.label,
                                    detail = "${formatCount(meta.wordCount.toInt())} words",
                                    checked = lvl in activeLevels,
                                ) { enabled ->
                                    offlineLibrary.toggleCurriculumLevel(activeCurriculum.kind, lvl, enabled)
                                }
                            }
                            if (upToSet.size > 1) {
                                TextButton(onClick = { offlineLibrary.setCurriculumLevels(activeCurriculum.kind, upToSet) }) {
                                    Text("Up to $lvl", style = MaterialTheme.typography.labelMedium)
                                }
                            }
                        }
                        HorizontalDivider(color = p.border.soft(0.5f))
                    }
                }

                VocabularyTab.Lists -> {
                    val visibleLists = state.wordLists.filter { it.lang == selectedLangCode }
                    item(key = "saved-words-notebook") {
                        val savedWordsCount = remember(offlineLibrary.savedWordsVersion) {
                            offlineLibrary.savedWordsCount()
                        }
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.mantle)
                                .padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text("Saved words", style = MaterialTheme.typography.titleSmall, color = p.text)
                                    Text(
                                        "$savedWordsCount word(s) saved from dictionary lookups (synced across devices)",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = p.muted,
                                    )
                                }
                                OutlinedButton(
                                    onClick = {
                                        savedWordsStatus = null
                                        try {
                                            savedWordsExporter.launch("yedu-saved-words.csv")
                                        } catch (_: ActivityNotFoundException) {
                                            savedWordsStatus = "No Android file picker is available."
                                        }
                                    },
                                    enabled = savedWordsCount > 0,
                                ) { Text("Export CSV") }
                            }
                            savedWordsStatus?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = p.muted) }
                        }
                    }
                    item(key = "lists-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading("Imported word lists")
                            pickerError?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
                            Button(onClick = {
                                pickerError = null
                                try {
                                    listPicker.launch(
                                        arrayOf("text/*", "text/plain", "text/tab-separated-values", "text/csv", "application/octet-stream"),
                                    )
                                } catch (_: ActivityNotFoundException) {
                                    pickerError = "No Android file picker is available."
                                }
                            }) {
                                Symbol(Glyph.Import, p.onAccent, 16)
                                Spacer(Modifier.width(6.dp))
                                Text("Import word lists (.txt / .tsv)")
                            }
                        }
                    }
                    if (visibleLists.isEmpty()) {
                        item(key = "lists-empty") {
                            Text("No imported word lists for ${selectedLang.groupLabel}.", color = p.muted)
                        }
                    } else {
                        items(visibleLists, key = { it.id }) { list ->
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .padding(horizontal = 12.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    AnalysisCheckRow(
                                        title = list.name,
                                        detail = "${formatCount(list.words.size)} words",
                                        checked = list.enabled,
                                    ) { enabled ->
                                        offlineLibrary.setWordListEnabled(list.id, enabled)
                                    }
                                }
                                TextButton(onClick = { offlineLibrary.removeWordList(list.id) }) {
                                    Text("Remove", color = p.red)
                                }
                            }
                        }
                    }
                }

                VocabularyTab.Names -> {
                    val activeNames = activeNamesList
                    val visibleNames = visibleNamesList
                    val newBatch = newBatchNames
                    val activeSelection = selectedNames.intersect(visibleNames.toSet())
                    val allShownSelected = visibleNames.isNotEmpty() && activeSelection.size == visibleNames.size
                    item(key = "names-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading(
                                if (activeNames.isEmpty()) "Names & terms"
                                else "Names & terms (${formatCount(activeNames.size)})",
                            )
                            AnalysisSearch("Search or add names (comma / newline separated)", termInput, { termInput = it })
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Button(
                                    onClick = {
                                        offlineLibrary.addNames(newBatch, selectedLang)
                                        termInput = ""
                                    },
                                    enabled = newBatch.isNotEmpty(),
                                ) {
                                    Text(
                                        when {
                                            parsedBatchNames.isEmpty() -> "Add name"
                                            newBatch.isEmpty() -> "Already added"
                                            newBatch.size > 1 -> "Add ${newBatch.size} names"
                                            else -> "Add name"
                                        },
                                    )
                                }
                                if (activeNames.isNotEmpty()) {
                                    OutlinedButton(onClick = {
                                        namesStatus = null
                                        try {
                                            namesExporter.launch("yedu-names-$selectedLangCode.txt")
                                        } catch (_: ActivityNotFoundException) {
                                            namesStatus = "No Android file picker is available."
                                        }
                                    }) {
                                        Symbol(Glyph.Export, p.accentText, 16)
                                        Spacer(Modifier.width(6.dp))
                                        Text("Export (.txt)")
                                    }
                                    OutlinedButton(onClick = { confirmClearNames = true }) {
                                        Text("Remove all", color = p.red)
                                    }
                                }
                            }
                            if (activeNames.isNotEmpty()) {
                                ChipRow(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    NamesListSort.entries.forEach { option ->
                                        FilterChip(
                                            namesSort == option,
                                            { namesSort = option },
                                            { Text(option.label, maxLines = 1) },
                                        )
                                    }
                                    if (visibleNames.isNotEmpty()) {
                                        FilterChip(
                                            allShownSelected,
                                            {
                                                selectedNames = if (allShownSelected) {
                                                    selectedNames - visibleNames.toSet()
                                                } else {
                                                    selectedNames + visibleNames
                                                }
                                            },
                                            { Text(if (allShownSelected) "Unselect all" else "Select shown", maxLines = 1) },
                                        )
                                    }
                                }
                            }
                            if (activeSelection.isNotEmpty()) {
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .clip(RoundedCornerShape(10.dp))
                                        .background(p.mantle)
                                        .border(1.dp, p.border, RoundedCornerShape(10.dp))
                                        .padding(horizontal = 12.dp, vertical = 6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Text(
                                        "${formatCount(activeSelection.size)} selected",
                                        Modifier.weight(1f),
                                        style = MaterialTheme.typography.labelLarge,
                                        color = p.accentText,
                                    )
                                    TextButton(onClick = {
                                        val removed = activeSelection.toList()
                                        offlineLibrary.removeNames(removed, selectedLang)
                                        selectedNames = selectedNames - activeSelection
                                        undoRemovedNames = removed
                                    }) {
                                        Text("Remove (${activeSelection.size})", color = p.red)
                                    }
                                    TextButton(onClick = { selectedNames = emptySet() }) { Text("Clear") }
                                }
                            }
                            if (undoRemovedNames.isNotEmpty()) {
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .clip(RoundedCornerShape(10.dp))
                                        .background(p.mantle)
                                        .border(1.dp, p.accentText.soft(0.35f), RoundedCornerShape(10.dp))
                                        .padding(horizontal = 12.dp, vertical = 6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Symbol(Glyph.Undo, p.accentText, 16)
                                    Text(
                                        if (undoRemovedNames.size == 1) "Removed “${undoRemovedNames[0]}”"
                                        else "Removed ${formatCount(undoRemovedNames.size)} names",
                                        Modifier.weight(1f),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = p.text,
                                    )
                                    TextButton(onClick = {
                                        offlineLibrary.addNames(undoRemovedNames, selectedLang)
                                        undoRemovedNames = emptyList()
                                    }) { Text("Undo") }
                                    GlyphButton(Glyph.Close, "Dismiss") { undoRemovedNames = emptyList() }
                                }
                            }
                            namesStatus?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                        }
                    }
                    if (visibleNames.isEmpty()) {
                        item(key = "names-empty") {
                            Text(
                                if (activeNames.isEmpty()) "No names or terms saved yet. Type one or more above to add them."
                                else "No matching names or terms (${formatCount(activeNames.size)} saved).",
                                color = p.muted,
                            )
                        }
                    } else {
                        items(visibleNames, key = { it }) { name ->
                            val checked = name in selectedNames
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(
                                    checked = checked,
                                    onCheckedChange = { on ->
                                        selectedNames = if (on) selectedNames + name else selectedNames - name
                                    },
                                )
                                Text(name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                                TextButton(onClick = {
                                    offlineLibrary.removeName(name, selectedLang)
                                    selectedNames = selectedNames - name
                                    undoRemovedNames = listOf(name)
                                }) { Text("Remove") }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                }
            }
        }
    }

    if (confirmClearManual) {
        val langLabel = selectedLang.groupLabel
        AlertDialog(
            onDismissRequest = { confirmClearManual = false },
            title = { Text("Clear all $langLabel manual marks?") },
            text = { Text("Removes all manually marked known and unknown $langLabel words. Levels, imported lists, Anki cards, and words learned from reading stay untouched.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmClearManual = false
                    offlineLibrary.clearManualMarks(selectedLang)
                }) { Text("Clear all", color = p.red) }
            },
            dismissButton = { TextButton(onClick = { confirmClearManual = false }) { Text("Cancel") } },
        )
    }

    if (confirmClearNames) {
        val langLabel = selectedLang.groupLabel
        AlertDialog(
            onDismissRequest = { confirmClearNames = false },
            title = { Text("Remove all $langLabel names & terms?") },
            text = { Text("Clears all saved $langLabel names and terms. Books will re-cut without them.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmClearNames = false
                    undoRemovedNames = state.names(selectedLangCode)
                    selectedNames = emptySet()
                    offlineLibrary.clearAllNames(selectedLang)
                }) { Text("Remove all", color = p.red) }
            },
            dismissButton = { TextButton(onClick = { confirmClearNames = false }) { Text("Cancel") } },
        )
    }
}
