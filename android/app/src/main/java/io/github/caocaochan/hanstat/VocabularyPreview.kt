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
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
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
    Names("Names & terms"),
    Matching("Matching rules"),
    Anki("Anki"),
}

/** The top tabs; each holds one or more pages picked with chips, so nothing hides off-screen. */
private enum class VocabularySection(val label: String, val pages: List<VocabularyTab>) {
    Words("Words", listOf(VocabularyTab.Known, VocabularyTab.Learned, VocabularyTab.LookedUp)),
    Levels("Levels", listOf(VocabularyTab.Levels, VocabularyTab.Lists)),
    Names("Names", listOf(VocabularyTab.Names)),
    Anki("Anki", listOf(VocabularyTab.Anki, VocabularyTab.Matching)),
}

private enum class KnownFilter(val label: String) {
    AllKnown("All"),
    Marked("Marked"),
    MarkedUnknown("Marked unknown"),
}

internal fun parseBatchNamesInput(raw: String): List<String> =
    raw.split('\n', '\r', ',', '，', '、', ';', '；', '\t')
        .map(String::trim)
        .filter(String::isNotEmpty)
        .distinct()

private enum class CurriculumChoice(val label: String, val kind: CurriculumKind) {
    Hsk2025("HSK 3.0 (2025)", CurriculumKind.HSK2025),
    Hsk2021("HSK 3.0 (2021)", CurriculumKind.HSK2021),
    Hsk2("HSK 2.0 (2012)", CurriculumKind.HSK2),
    Tocfl("TOCFL (2024)", CurriculumKind.TOCFL),
    Korean("Korean curriculum", CurriculumKind.KOREAN),
    Jlpt("JLPT (unofficial)", CurriculumKind.JLPT),
    CefrEn("CEFR English", CurriculumKind.CEFR_EN),
    CefrDe("CEFR German", CurriculumKind.CEFR_DE),
    CefrFr("CEFR French", CurriculumKind.CEFR_FR),
    CefrEs("CEFR Spanish", CurriculumKind.CEFR_ES),
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun VocabularyScreen(
    offlineLibrary: OfflineLibraryModel,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = offlineLibrary.vocabulary
    val vocabVersion = offlineLibrary.vocabVersion
    val anki = offlineLibrary.anki

    var tab by rememberSaveable { mutableStateOf(VocabularyTab.Known) }
    var selectedLangName by rememberSaveable { mutableStateOf(BookLanguage.Simplified.name) }
    val selectedLang = BookLanguage.entries.firstOrNull { it.name == selectedLangName } ?: BookLanguage.Simplified
    val selectedLangCode = selectedLang.dictCode
    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(KnownFilter.AllKnown) }
    var curriculum by rememberSaveable { mutableStateOf(CurriculumChoice.Hsk2025) }
    var termInput by rememberSaveable { mutableStateOf("") }
    var pickerError by rememberSaveable { mutableStateOf<String?>(null) }
    var namesStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var learnedTakenBackOnly by rememberSaveable { mutableStateOf(false) }
    var lookedUpMinCount by rememberSaveable { mutableIntStateOf(3) }
    var lookedUpHideKnown by rememberSaveable { mutableStateOf(true) }
    var confirmClearManual by remember { mutableStateOf(false) }
    var confirmClearNames by remember { mutableStateOf(false) }

    val listPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
        if (uris.isNotEmpty()) offlineLibrary.importWordLists(uris, selectedLang)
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
    val ankiPermissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        offlineLibrary.refreshAnkiConnection()
    }

    LaunchedEffect(tab) {
        if (tab == VocabularyTab.Anki) offlineLibrary.refreshAnkiConnection()
    }

    Column(Modifier.fillMaxSize()) {
        val section = VocabularySection.entries.first { tab in it.pages }
        SecondaryTabRow(
            selectedTabIndex = section.ordinal,
            containerColor = p.base,
            contentColor = p.accentText,
            divider = { HorizontalDivider(color = p.border.copy(alpha = 0.6f)) },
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
            FlowRow(
                Modifier.fillMaxWidth().padding(start = 22.dp, end = 22.dp, top = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                section.pages.forEach { page ->
                    FilterChip(tab == page, { tab = page; query = "" }, { Text(page.label, maxLines = 1) })
                }
            }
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
        val readBooksInLang = remember(state, selectedLangCode) {
            state.readBooks.filter { it.lang == selectedLangCode }.sortedByDescending { it.markedAt }
        }
        val learnedRows = remember(tab, state, selectedLangCode, query, takenBackSet, readBooksInLang, learnedTakenBackOnly) {
            if (tab != VocabularyTab.Learned) emptyList()
            else {
                val byWord = LinkedHashMap<String, MutableList<String>>()
                readBooksInLang.forEach { rb ->
                    rb.words.forEach { w ->
                        byWord.getOrPut(w) { mutableListOf() }.add(rb.title)
                    }
                }
                state.across(selectedLangCode).forEach { w ->
                    byWord.getOrPut(w) { mutableListOf() }.add("Across books")
                }
                val q = query.trim()
                byWord.entries
                    .filter { (w, sources) ->
                        (!learnedTakenBackOnly || w in takenBackSet) &&
                            (q.isEmpty() || w.contains(q, ignoreCase = true) ||
                                sources.any { it.contains(q, ignoreCase = true) })
                    }
                    .map { (w, sources) -> Triple(w, sources.distinct().joinToString(" · "), w in takenBackSet) }
            }
        }

        val lookupsVersion = offlineLibrary.lookupsVersion
        val lookedUp by produceState<List<LookedUpWord>?>(null, tab, selectedLang, lookupsVersion) {
            value = if (tab == VocabularyTab.LookedUp) offlineLibrary.lookedUpWords(selectedLang) else null
        }
        val activeNamesList = state.names(selectedLangCode)
        val parsedBatchNames = remember(termInput) { parseBatchNamesInput(termInput) }
        val newBatchNames = remember(parsedBatchNames, activeNamesList) { parsedBatchNames.filterNot { it in activeNamesList } }

        val vocabListState = rememberLazyListState()
        val vocabJumpScroll = BuildConfig.EREADER_BUILD && LocalEInkSettings.current.paginatedLists
        LazyColumn(
            modifier = Modifier.fillMaxSize().einkPageJumpScroll(vocabListState, enabled = vocabJumpScroll),
            state = vocabListState,
            userScrollEnabled = !vocabJumpScroll,
            flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
            contentPadding = PaddingValues(
                horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 16.dp,
            ),
            verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 6.dp else 12.dp),
        ) {
            when (tab) {
                VocabularyTab.Known -> {
                    item(key = "known-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            FlowRow(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                BookLanguage.languageGroups.forEach { lang ->
                                    FilterChip(
                                        selected = selectedLangCode == lang.dictCode,
                                        onClick = { selectedLangName = lang.name },
                                        label = { Text(lang.groupLabel, maxLines = 1) },
                                    )
                                }
                            }
                            FlowRow(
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
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(14.dp))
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
                                if (markedCount > 0 || markedUnknownList.isNotEmpty()) {
                                    OutlinedButton(onClick = { confirmClearManual = true }) {
                                        Text("Clear all manual marks")
                                    }
                                }
                            }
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
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                BookLanguage.languageGroups.forEach { lang ->
                                    FilterChip(
                                        selected = selectedLangCode == lang.dictCode,
                                        onClick = { selectedLangName = lang.name },
                                        label = { Text(lang.groupLabel, maxLines = 1) },
                                    )
                                }
                                Spacer(Modifier.width(4.dp))
                                FilterChip(learnedTakenBackOnly, { learnedTakenBackOnly = !learnedTakenBackOnly }, { Text("Taken back", maxLines = 1) })
                            }
                            val totalLearned = remember(state, selectedLangCode, takenBackSet) {
                                state.learnedWords(selectedLangCode).distinct().count { it !in takenBackSet }
                            }
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(14.dp))
                                    .padding(horizontal = 16.dp, vertical = 12.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                Metric(formatCount(totalLearned), "Learned words", Modifier.weight(1f))
                                Metric(readBooksInLang.size.toString(), "Read books", Modifier.weight(1f))
                                Metric(takenBackSet.size.toString(), "Taken back", Modifier.weight(1f))
                            }
                            AnalysisSearch("Search learned words or books", query, { query = it })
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
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                BookLanguage.languageGroups.forEach { lang ->
                                    FilterChip(
                                        selected = selectedLangCode == lang.dictCode,
                                        onClick = { selectedLangName = lang.name },
                                        label = { Text(lang.groupLabel, maxLines = 1) },
                                    )
                                }
                                Spacer(Modifier.width(4.dp))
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
                    if (all == null) {
                        item(key = "lookedup-loading") { Text("Loading…", color = p.muted) }
                    } else {
                        val q = query.trim()
                        val rows = all.filter { row ->
                            row.count >= lookedUpMinCount &&
                                (q.isEmpty() || row.word.contains(q, ignoreCase = true)) &&
                                (!lookedUpHideKnown || !offlineLibrary.isWordKnown(row.word, selectedLang))
                        }
                        if (rows.isEmpty()) {
                            item(key = "lookedup-empty") {
                                Text(
                                    if (all.isEmpty()) "No lookups yet. Tap words while reading; each popup shown for a second counts."
                                    else "No matching words (${formatCount(all.size)} looked up in all)",
                                    color = p.muted,
                                )
                            }
                        }
                        items(rows, key = { "lookedup/${it.key}" }) { row ->
                            val known = remember(row.word, selectedLang, vocabVersion) { offlineLibrary.isWordKnown(row.word, selectedLang) }
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(row.word, style = MaterialTheme.typography.titleMedium)
                                    val last = java.time.Instant.ofEpochSecond(row.lastS)
                                        .atZone(java.time.ZoneId.systemDefault()).toLocalDate()
                                    Text(
                                        "Looked up ${formatCount(row.count)}× · last $last",
                                        color = p.muted,
                                        style = MaterialTheme.typography.bodySmall,
                                    )
                                }
                                TextButton(onClick = { offlineLibrary.setWordKnown(row.word, selectedLang, !known) }) {
                                    Text(if (known) "✓ Known" else "Mark known")
                                }
                                TextButton(onClick = { offlineLibrary.forgetLookup(row.key) }) { Text("Forget") }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                }

                VocabularyTab.Levels -> {
                    val metas = curriculumLevelMetas(curriculum.kind)
                    val activeLevels = state.levelsFor(curriculum.kind)
                    val allLevels = metas.mapTo(hashSetOf()) { it.level.toInt() }
                    val allSelected = allLevels.isNotEmpty() && allLevels.all { it in activeLevels }

                    item(key = "levels-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading(
                                title = "Vocabulary levels",
                                action = if (allSelected) "Clear all" else "Select all",
                                onAction = {
                                    offlineLibrary.setCurriculumLevels(
                                        curriculum.kind,
                                        if (allSelected) emptySet() else allLevels,
                                    )
                                },
                            )
                            YeduDropdown(
                                label = "Curriculum",
                                options = CurriculumChoice.entries.map { it.label },
                                selected = curriculum.label,
                                onSelect = { label ->
                                    curriculum = CurriculumChoice.entries.first { it.label == label }
                                },
                            )
                        }
                    }
                    items(metas, key = { "${curriculum.name}/${it.level}" }) { meta ->
                        val lvl = meta.level.toInt()
                        val upToSet = metas.map { it.level.toInt() }.filter { it <= lvl }.toSet()
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                AnalysisCheckRow(
                                    title = meta.label,
                                    detail = "${formatCount(meta.wordCount.toInt())} words",
                                    checked = lvl in activeLevels,
                                ) { enabled ->
                                    offlineLibrary.toggleCurriculumLevel(curriculum.kind, lvl, enabled)
                                }
                            }
                            if (upToSet.size > 1) {
                                TextButton(onClick = { offlineLibrary.setCurriculumLevels(curriculum.kind, upToSet) }) {
                                    Text("Up to $lvl", style = MaterialTheme.typography.labelMedium)
                                }
                            }
                        }
                        HorizontalDivider(color = p.border.copy(alpha = 0.5f))
                    }
                }

                VocabularyTab.Lists -> {
                    val visibleLists = state.wordLists.filter { it.lang == selectedLangCode }
                    item(key = "lists-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading("Imported word lists")
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                BookLanguage.languageGroups.forEach { lang ->
                                    FilterChip(
                                        selected = selectedLangCode == lang.dictCode,
                                        onClick = { selectedLangName = lang.name },
                                        label = { Text(lang.groupLabel, maxLines = 1) },
                                    )
                                }
                            }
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
                    val newBatch = newBatchNames
                    item(key = "names-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading("Names and terms")
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                BookLanguage.languageGroups.forEach { lang ->
                                    FilterChip(
                                        selected = selectedLangCode == lang.dictCode,
                                        onClick = { selectedLangName = lang.name },
                                        label = { Text(lang.groupLabel, maxLines = 1) },
                                    )
                                }
                            }
                            AnalysisSearch("Name or terms (comma / newline separated)", termInput, { termInput = it })
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Button(
                                    onClick = {
                                        offlineLibrary.addNames(newBatch, selectedLang)
                                        termInput = ""
                                    },
                                    enabled = newBatch.isNotEmpty(),
                                ) {
                                    Text(if (newBatch.size > 1) "Add ${newBatch.size} terms" else "Add term")
                                }
                                if (activeNames.isNotEmpty()) {
                                    OutlinedButton(onClick = {
                                        namesStatus = null
                                        try {
                                            namesExporter.launch("yedu-names-$selectedLangCode.txt")
                                        } catch (_: ActivityNotFoundException) {
                                            namesStatus = "No Android file picker is available."
                                        }
                                    }) { Text("Export (.txt)") }
                                    OutlinedButton(onClick = { confirmClearNames = true }) {
                                        Text("Remove all", color = p.red)
                                    }
                                }
                            }
                            namesStatus?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                        }
                    }
                    if (activeNames.isEmpty()) {
                        item(key = "names-empty") { Text("No names or terms saved", color = p.muted) }
                    } else {
                        items(activeNames, key = { it }) { name ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                                TextButton(onClick = { offlineLibrary.removeName(name, selectedLang) }) { Text("Remove") }
                            }
                            HorizontalDivider(color = p.border)
                        }
                    }
                }

                VocabularyTab.Matching -> {
                    item(key = "matching") {
                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            SectionHeading("Matching rules")
                            AnalysisCheckRow(
                                "Match Chinese script variants",
                                "Treat Simplified and Traditional spellings as equivalent",
                                state.matchScriptVariants,
                            ) { enabled ->
                                offlineLibrary.setMatchingRules(enabled, state.matchKoreanForms)
                            }
                            HorizontalDivider(color = p.border.copy(alpha = 0.5f))
                            AnalysisCheckRow(
                                "Match Korean dictionary forms",
                                "Strip common particles and match base words",
                                state.matchKoreanForms,
                            ) { enabled ->
                                offlineLibrary.setMatchingRules(state.matchScriptVariants, enabled)
                            }
                        }
                    }
                }

                VocabularyTab.Anki -> {
                    item(key = "anki-content") {
                        Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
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
                                    val cardShape = RoundedCornerShape(16.dp)
                                    Column(
                                        Modifier
                                            .fillMaxWidth()
                                            .clip(cardShape)
                                            .background(p.mantle)
                                            .border(1.dp, p.border.copy(alpha = 0.6f), cardShape)
                                            .padding(16.dp),
                                        verticalArrangement = Arrangement.spacedBy(12.dp),
                                    ) {
                                        OperationStatus("Connected to AnkiDroid", failed = false)
                                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                            Metric(formatCount(anki.snapshot.matureWords.size), "Mature", Modifier.weight(1f), p.green)
                                            Metric(formatCount(anki.snapshot.youngWords.size), "Young", Modifier.weight(1f), p.tealText)
                                            Metric(formatCount(anki.snapshot.learningWords.size), "Learning", Modifier.weight(1f), p.yellow)
                                            Metric(formatCount(anki.snapshot.newWords.size), "New", Modifier.weight(1f), p.accentText)
                                        }
                                        anki.statusMessage?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                                        anki.error?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
                                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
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

                                    AnkiSourcesAndDestination(anki, offlineLibrary)
                                }
                            }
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
                    offlineLibrary.clearAllNames(selectedLang)
                }) { Text("Remove all", color = p.red) }
            },
            dismissButton = { TextButton(onClick = { confirmClearNames = false }) { Text("Cancel") } },
        )
    }
}
