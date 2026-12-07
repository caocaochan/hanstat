package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Tab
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.KnownWordEntry
import io.github.caocaochan.hanstat.readerbridge.curriculumLevelMetas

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
}

private enum class CurriculumChoice(val label: String, val kind: CurriculumKind) {
    Hsk2025("HSK 3.0 (2025)", CurriculumKind.HSK2025),
    Hsk2021("HSK 3.0 (2021)", CurriculumKind.HSK2021),
    Hsk2("HSK 2.0 (2012)", CurriculumKind.HSK2),
    Tocfl("TOCFL (2024)", CurriculumKind.TOCFL),
    Korean("Korean curriculum", CurriculumKind.KOREAN),
}

@OptIn(ExperimentalMaterial3Api::class)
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
    var curriculum by rememberSaveable { mutableStateOf(CurriculumChoice.Hsk2025) }
    var termInput by rememberSaveable { mutableStateOf("") }
    var pickerError by rememberSaveable { mutableStateOf<String?>(null) }
    var lookedUpAll by rememberSaveable { mutableStateOf(false) }
    var lookedUpHideKnown by rememberSaveable { mutableStateOf(true) }

    val listPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) offlineLibrary.importWordList(uri, koreanTab)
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

        val matches by produceState<List<KnownWordEntry>>(emptyList(), tab, query, koreanTab, filter, vocabVersion) {
            value = if (tab == VocabularyTab.Known) {
                offlineLibrary.searchKnownWords(
                    query = query,
                    korean = koreanTab,
                    markedOnly = filter == KnownFilter.Marked,
                    limit = 300,
                )
            } else {
                emptyList()
            }
        }

        val takenBackSet = remember(state, koreanTab) {
            (if (koreanTab) state.takenBackKo else state.takenBackZh).toSet()
        }
        val readBooksInLang = remember(state, koreanTab) {
            state.readBooks.filter { it.korean == koreanTab }.sortedByDescending { it.markedAt }
        }
        val learnedRows = remember(tab, state, koreanTab, query, takenBackSet, readBooksInLang) {
            if (tab != VocabularyTab.Learned) emptyList()
            else {
                val byWord = LinkedHashMap<String, MutableList<String>>()
                readBooksInLang.forEach { rb ->
                    rb.words.forEach { w ->
                        byWord.getOrPut(w) { mutableListOf() }.add(rb.title)
                    }
                }
                val across = if (koreanTab) state.acrossKo else state.acrossZh
                across.forEach { w ->
                    byWord.getOrPut(w) { mutableListOf() }.add("Across books")
                }
                val q = query.trim()
                byWord.entries
                    .filter { (w, sources) ->
                        q.isEmpty() || w.contains(q, ignoreCase = true) ||
                            sources.any { it.contains(q, ignoreCase = true) }
                    }
                    .map { (w, sources) -> Triple(w, sources.distinct().joinToString(" · "), w in takenBackSet) }
                    .take(300)
            }
        }

        val lookupsVersion = offlineLibrary.lookupsVersion
        val lookedUp by produceState<List<LookedUpWord>?>(null, tab, koreanTab, lookupsVersion) {
            value = if (tab == VocabularyTab.LookedUp) offlineLibrary.lookedUpWords(koreanTab) else null
        }

        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(horizontal = 22.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            when (tab) {
                VocabularyTab.Known -> {
                    item(key = "known-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            FlowRow(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese", maxLines = 1) })
                                FilterChip(koreanTab, { koreanTab = true }, { Text("Korean", maxLines = 1) })
                                Spacer(Modifier.width(4.dp))
                                KnownFilter.entries.forEach { option ->
                                    FilterChip(filter == option, { filter = option }, { Text(option.label, maxLines = 1) })
                                }
                            }
                            val totalKnown = remember(vocabVersion, koreanTab) {
                                offlineLibrary.knownWordCount(koreanTab)
                            }
                            val markedCount = if (koreanTab) state.markedKnownKo.size else state.markedKnownZh.size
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
                                Metric(formatCount(markedCount), "Marked manually", Modifier.weight(1f))
                            }
                            AnalysisSearch("Search or add a known word", query, { query = it })
                            val candidate = query.trim()
                            val alreadyKnown = remember(candidate, koreanTab, vocabVersion) {
                                candidate.isNotEmpty() && offlineLibrary.isWordKnown(candidate, koreanTab)
                            }
                            if (candidate.isNotEmpty() && !alreadyKnown) {
                                Button(
                                    onClick = {
                                        offlineLibrary.setWordKnown(candidate, koreanTab, true)
                                        query = ""
                                    },
                                ) {
                                    Text("+ Mark \"$candidate\" known")
                                }
                            }
                        }
                    }

                    if (matches.isEmpty()) {
                        item(key = "known-empty") {
                            val totalKnown = remember(vocabVersion, koreanTab) {
                                offlineLibrary.knownWordCount(koreanTab)
                            }
                            Text(
                                if (totalKnown == 0) "No known words yet. Tick HSK/TOCFL/Korean levels, import a list, or mark words while reading."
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
                                TextButton(onClick = { offlineLibrary.setWordKnown(entry.word, koreanTab, false) }) {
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
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese", maxLines = 1) })
                                FilterChip(koreanTab, { koreanTab = true }, { Text("Korean", maxLines = 1) })
                            }
                            val totalLearned = remember(state, koreanTab, takenBackSet) {
                                state.learnedWords(koreanTab).distinct().count { it !in takenBackSet }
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
                                    offlineLibrary.setLearnedWordTakenBack(word, koreanTab, !takenBack)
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
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese", maxLines = 1) })
                                FilterChip(koreanTab, { koreanTab = true }, { Text("Korean", maxLines = 1) })
                                Spacer(Modifier.width(4.dp))
                                FilterChip(!lookedUpAll, { lookedUpAll = !lookedUpAll }, { Text("3+ times", maxLines = 1) })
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
                            (lookedUpAll || row.count >= 3) &&
                                (q.isEmpty() || row.word.contains(q)) &&
                                (!lookedUpHideKnown || !offlineLibrary.isWordKnown(row.word, koreanTab))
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
                            val known = remember(row.word, koreanTab, vocabVersion) { offlineLibrary.isWordKnown(row.word, koreanTab) }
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
                                TextButton(onClick = { offlineLibrary.setWordKnown(row.word, koreanTab, !known) }) {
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
                        AnalysisCheckRow(
                            title = meta.label,
                            detail = "${formatCount(meta.wordCount.toInt())} words",
                            checked = lvl in activeLevels,
                        ) { enabled ->
                            offlineLibrary.toggleCurriculumLevel(curriculum.kind, lvl, enabled)
                        }
                        HorizontalDivider(color = p.border.copy(alpha = 0.5f))
                    }
                }

                VocabularyTab.Lists -> {
                    val visibleLists = state.wordLists.filter { it.korean == koreanTab }
                    item(key = "lists-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading("Imported word lists")
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese") })
                                FilterChip(koreanTab, { koreanTab = true }, { Text("Korean") })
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
                                Text("Import word list (.txt / .tsv)")
                            }
                        }
                    }
                    if (visibleLists.isEmpty()) {
                        item(key = "lists-empty") {
                            Text("No imported word lists for ${if (koreanTab) "Korean" else "Chinese"}.", color = p.muted)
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
                    val activeNames = if (koreanTab) state.namesKo else state.namesZh
                    item(key = "names-header") {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            SectionHeading("Names and terms")
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                FilterChip(!koreanTab, { koreanTab = false }, { Text("Chinese") })
                                FilterChip(koreanTab, { koreanTab = true }, { Text("Korean") })
                            }
                            AnalysisSearch("Name or term", termInput, { termInput = it })
                            val term = termInput.trim()
                            Button(
                                onClick = {
                                    offlineLibrary.addNames(listOf(term), koreanTab)
                                    termInput = ""
                                },
                                enabled = term.isNotEmpty() && term !in activeNames,
                            ) { Text("Add term") }
                        }
                    }
                    if (activeNames.isEmpty()) {
                        item(key = "names-empty") { Text("No names or terms saved", color = p.muted) }
                    } else {
                        items(activeNames, key = { it }) { name ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                                TextButton(onClick = { offlineLibrary.removeName(name, koreanTab) }) { Text("Remove") }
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

                                    SectionHeading("Deck & field mapping")
                                    if (anki.decks.isNotEmpty()) {
                                        val deckLabels = listOf("All decks") + anki.decks.map { it.name }
                                        val selectedDeckLabel = anki.config.deckName.ifBlank { "All decks" }
                                        YeduDropdown(
                                            label = "Deck",
                                            options = deckLabels,
                                            selected = selectedDeckLabel,
                                            onSelect = { chosen ->
                                                if (chosen == "All decks") {
                                                    offlineLibrary.updateAnkiConfig { it.copy(deckId = -1L, deckName = "") }
                                                } else {
                                                    val found = anki.decks.firstOrNull { it.name == chosen }
                                                    if (found != null) {
                                                        offlineLibrary.updateAnkiConfig { it.copy(deckId = found.id, deckName = found.name) }
                                                    }
                                                }
                                            },
                                        )
                                    }
                                    if (anki.models.isNotEmpty()) {
                                        val selectedModel = anki.models.firstOrNull { it.id == anki.config.modelId } ?: anki.models.first()
                                        YeduDropdown(
                                            label = "Note type",
                                            options = anki.models.map { it.name },
                                            selected = selectedModel.name,
                                            onSelect = { chosen ->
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
                                            },
                                        )
                                        if (selectedModel.fields.isNotEmpty()) {
                                            val wordField = selectedModel.fields.getOrElse(anki.config.wordFieldIndex) { selectedModel.fields.first() }
                                            YeduDropdown(
                                                label = "Word field",
                                                options = selectedModel.fields,
                                                selected = wordField,
                                                onSelect = { chosen ->
                                                    val idx = selectedModel.fields.indexOf(chosen).coerceAtLeast(0)
                                                    offlineLibrary.updateAnkiConfig { it.copy(wordFieldIndex = idx) }
                                                },
                                            )
                                            val meaningField = selectedModel.fields.getOrElse(anki.config.meaningFieldIndex) {
                                                selectedModel.fields.getOrElse(1) { selectedModel.fields.first() }
                                            }
                                            YeduDropdown(
                                                label = "Meaning field",
                                                options = selectedModel.fields,
                                                selected = meaningField,
                                                onSelect = { chosen ->
                                                    val idx = selectedModel.fields.indexOf(chosen).coerceAtLeast(0)
                                                    offlineLibrary.updateAnkiConfig { it.copy(meaningFieldIndex = idx) }
                                                },
                                            )
                                            val sentenceOptions = listOf("None") + selectedModel.fields
                                            val sentenceField = selectedModel.fields.getOrNull(anki.config.sentenceFieldIndex) ?: "None"
                                            YeduDropdown(
                                                label = "Sentence field",
                                                options = sentenceOptions,
                                                selected = sentenceField,
                                                onSelect = { chosen ->
                                                    val idx = if (chosen == "None") -1 else selectedModel.fields.indexOf(chosen)
                                                    offlineLibrary.updateAnkiConfig { it.copy(sentenceFieldIndex = idx) }
                                                },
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
}
