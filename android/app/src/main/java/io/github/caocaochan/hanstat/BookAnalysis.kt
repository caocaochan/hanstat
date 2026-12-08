package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.AnalyzedGrammarRow
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisReport
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisSession
import io.github.caocaochan.hanstat.readerbridge.ReadingWordRow
import io.github.caocaochan.hanstat.readerbridge.SuggestedWord
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

internal data class PreviewWord(val term: String, val gloss: String, val language: BookLanguage, val initiallyKnown: Boolean = false) {
    val id get() = "${language.tag}:$term"
}

internal val PreviewWords = listOf(
    PreviewWord("渡口", "ferry crossing", BookLanguage.Simplified, true),
    PreviewWord("灯笼", "paper lantern", BookLanguage.Simplified, true),
    PreviewWord("石阶", "stone steps", BookLanguage.Simplified),
    PreviewWord("竹篙", "bamboo pole", BookLanguage.Simplified),
    PreviewWord("河堤", "river embankment", BookLanguage.Simplified),
    PreviewWord("缆桩", "mooring post", BookLanguage.Simplified),
    PreviewWord("竹篮", "bamboo basket", BookLanguage.Simplified, true),
    PreviewWord("清晨", "early morning", BookLanguage.Simplified, true),
    PreviewWord("桂花", "osmanthus", BookLanguage.Traditional, true),
    PreviewWord("窗紙", "paper covering a window", BookLanguage.Traditional),
    PreviewWord("書店", "bookshop", BookLanguage.Traditional, true),
    PreviewWord("矮凳", "low stool", BookLanguage.Traditional),
    PreviewWord("등대", "lighthouse", BookLanguage.Korean, true),
    PreviewWord("발자국", "footprint", BookLanguage.Korean),
    PreviewWord("우체국", "post office", BookLanguage.Korean, true),
    PreviewWord("봉투", "envelope", BookLanguage.Korean),
    PreviewWord("새벽", "dawn", BookLanguage.Korean, true),
)

private enum class AnalysisTab(val title: String) {
    Overview("Overview"), Characters("Characters"), Words("Words"), Sections("Sections"), Names("Names"), Grammar("Grammar"), FromReading("From reading"), Notes("Notes"),
}

private data class SectionCount(val index: Int, val title: String, val characters: Int)
private data class WordCount(val word: PreviewWord, val count: Int)
private data class NameCount(val name: String, val count: Int)
private data class SampleAnalysis(
    val characters: List<Pair<String, Int>>,
    val words: List<WordCount>,
    val sections: List<SectionCount>,
    val names: List<NameCount>,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BookAnalysisScreen(
    book: LibraryBook,
    offlineLibrary: OfflineLibraryModel,
    known: Set<String>,
    names: Set<String>,
    onKnown: (PreviewWord, Boolean) -> Unit,
    onAddNames: (Set<String>) -> Unit,
) {
    val imported = book.imported
    if (imported != null) {
        RealBookAnalysisScreen(book, imported, offlineLibrary)
    } else {
        SampleBookAnalysisScreen(book, known, names, onKnown, onAddNames)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RealBookAnalysisScreen(
    book: LibraryBook,
    imported: ImportedBook,
    offlineLibrary: OfflineLibraryModel,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val vocabVersion = offlineLibrary.vocabVersion
    val vocabState = offlineLibrary.vocabulary

    var tab by rememberSaveable { mutableStateOf(AnalysisTab.Overview) }
    var query by rememberSaveable { mutableStateOf("") }
    var excluded by rememberSaveable { mutableStateOf(intArrayOf()) }
    var optionsOpen by rememberSaveable { mutableStateOf(false) }
    var override by rememberSaveable { mutableStateOf<BookLanguage?>(null) }
    var exportStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }

    val koreanOverride = override?.let { it == BookLanguage.Korean }
    val ltpState = offlineLibrary.ltpState
    val ltpReady = ltpState == LtpModelState.Ready
    val kiwiState = offlineLibrary.kiwiState
    val kiwiReady = kiwiState == LtpModelState.Ready
    // Names and word lists change the cut; known marks don't.
    val segmentationDigest = remember(vocabVersion) { offlineLibrary.currentVocabMatcher()?.segmentationDigest() }
    val session by produceState<BookAnalysisSession?>(null, imported.positionKey, koreanOverride, ltpReady, kiwiReady, segmentationDigest) {
        value = offlineLibrary.openBookAnalysis(imported, koreanOverride)
    }
    // Word discovery: seconds on a novel, so separate from the report.
    val suggestions by produceState<List<SuggestedWord>?>(null, session, excluded) {
        value = null
        val activeSession = session
        val matcher = offlineLibrary.currentVocabMatcher()
        if (activeSession != null && matcher != null) {
            value = withContext(Dispatchers.Default) {
                activeSession.suggestWords(matcher, excluded.map(Int::toUInt))
            }
        }
    }
    val readingWords by produceState<List<ReadingWordRow>?>(null, session, excluded, vocabVersion) {
        val activeSession = session
        val matcher = offlineLibrary.currentVocabMatcher()
        value = if (activeSession == null || matcher == null) null else withContext(Dispatchers.Default) {
            activeSession.readingWords(matcher, excluded.map(Int::toUInt))
        }
    }
    var ticked by remember(suggestions) {
        mutableStateOf(suggestions.orEmpty().filter { it.recommended }.map { it.word }.toSet())
    }
    val report by produceState<BookAnalysisReport?>(null, session, excluded, vocabVersion) {
        val activeSession = session
        val matcher = offlineLibrary.currentVocabMatcher()
        value = if (activeSession == null || matcher == null) {
            null
        } else {
            withContext(Dispatchers.Default) {
                activeSession.report(matcher, excluded.map(Int::toUInt), 600u)
            }
        }
    }

    val exportLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("text/tab-separated-values"),
    ) { uri: Uri? ->
        val activeSession = session ?: return@rememberLauncherForActivityResult
        val matcher = offlineLibrary.currentVocabMatcher() ?: return@rememberLauncherForActivityResult
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val tsv = activeSession.studyListTsv(matcher, excluded.map(Int::toUInt))
                    context.contentResolver.openOutputStream(uri)?.use { out ->
                        out.write(tsv.toByteArray(Charsets.UTF_8))
                    } ?: throw IOException("Could not write to the selected file.")
                    tsv.lineSequence().count() - 1
                }
            }
            result.fold(
                onSuccess = { count ->
                    exportFailed = false
                    exportStatus = "Exported ${count.coerceAtLeast(0)} unknown words."
                },
                onFailure = { err ->
                    exportFailed = true
                    exportStatus = err.localizedMessage ?: "Export failed."
                },
            )
        }
    }

    val term = query.trim()
    val current = report

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                AnalysisTab.entries.filter { it != AnalysisTab.Grammar || report?.korean == true }.forEach { option ->
                    FilterChip(tab == option, { tab = option; query = "" }, { Text(option.title) })
                }
            }
        }
        if (current == null) {
            item { Text("Analyzing ${book.title}…", color = p.muted) }
            return@LazyColumn
        }
        val isKorean = current.korean
        val activeNames = (if (isKorean) vocabState.namesKo else vocabState.namesZh).toSet()

        when (tab) {
            AnalysisTab.Overview -> {
                item { SectionHeading(book.title, "Options") { optionsOpen = true } }
                if (!isKorean && !ltpReady) {
                    item {
                        LtpModelPanel(ltpState, offlineLibrary.ltpStore.sizeBytes, offlineLibrary::downloadLtpModel)
                    }
                }
                if (isKorean && !kiwiReady) {
                    item {
                        KiwiModelPanel(kiwiState, offlineLibrary.kiwiStore.sizeBytes, offlineLibrary.kiwiStore.unpackedBytes, offlineLibrary::downloadKiwiModel)
                    }
                }
                val bestGuesses = suggestions.orEmpty().count { it.recommended && it.word !in activeNames }
                if (bestGuesses > 0) {
                    item {
                        val msg = if (bestGuesses == 1) "1 likely name is" else "${formatCount(bestGuesses)} likely names are"
                        // Not a TextButton: its pill shape clips the ends of a two-line label.
                        Text(
                            "$msg cut wrongly in this book. Review them in Names.",
                            color = p.peach,
                            style = MaterialTheme.typography.labelLarge,
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .clickable(role = Role.Button) { tab = AnalysisTab.Names; query = "" }
                                .padding(vertical = 6.dp),
                        )
                    }
                }
                item {
                    val langLabel = if (isKorean) "Korean" else book.language.label
                    Text("${book.format} · $langLabel · ${current.includedSections} of ${current.sections.size} sections", color = p.muted)
                }
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(formatCount(current.totalCharacters.toInt()), "Characters", Modifier.weight(1f))
                        Metric(formatCount(current.uniqueCharacters.toInt()), "Unique chars", Modifier.weight(1f))
                    }
                }
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(formatCount(current.totalWords.toInt()), "Total words", Modifier.weight(1f))
                        Metric(formatCount(current.uniqueWords.toInt()), "Unique words", Modifier.weight(1f))
                    }
                }
                item {
                    val totalW = current.totalWords.toInt()
                    val knownOcc = current.knownWordOccurrences.toInt()
                    val fraction = if (totalW > 0) knownOcc.toFloat() / totalW else 0f
                    val pct = (fraction * 100f).roundToInt()
                    Text("$pct% word coverage (${formatCount(knownOcc)} of ${formatCount(totalW)} occurrences known)", style = MaterialTheme.typography.titleSmall)
                    Text(
                        "${formatCount(current.knownUniqueWords.toInt())} of ${formatCount(current.uniqueWords.toInt())} unique words known",
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    ProgressLine(fraction, p.teal, Modifier.fillMaxWidth().padding(top = 8.dp))
                }
                item { ActionRow("Review words") { tab = AnalysisTab.Words } }
                item {
                    ActionRow("Export unknown study list (.tsv)", glyph = Glyph.Export) {
                        exportStatus = null
                        try {
                            exportLauncher.launch("${book.title.take(32).ifBlank { "book" }}-study.tsv")
                        } catch (_: ActivityNotFoundException) {
                            exportFailed = true
                            exportStatus = "No Android file picker is available."
                        }
                    }
                }
                exportStatus?.let { msg ->
                    item { OperationStatus(msg, failed = exportFailed) }
                }
            }

            AnalysisTab.Characters -> {
                item { AnalysisSearch("Search characters", query, { query = it }) }
                val matches = if (term.isEmpty()) current.characters else current.characters.filter { it.character.contains(term) }
                if (matches.isEmpty()) item { Text("No matching characters", color = p.muted) }
                items(matches, key = { it.character }) { row ->
                    AnalysisCountRow(row.character, formatCount(row.count.toInt()))
                }
            }

            AnalysisTab.Words -> {
                item { AnalysisSearch("Search words", query, { query = it }) }
                val matches = if (term.isEmpty()) {
                    current.words
                } else {
                    current.words.filter { it.word.contains(term) || it.badges.any { b -> b.contains(term, ignoreCase = true) } }
                }
                if (matches.isEmpty()) item { Text("No matching words", color = p.muted) }
                items(matches, key = { it.word }) { row ->
                    val isKnown = row.status == WordKnowledgeStatus.KNOWN_LISTED ||
                        row.status == WordKnowledgeStatus.ANKI_YOUNG ||
                        row.status == WordKnowledgeStatus.ANKI_MATURE
                    val subtitle = buildList {
                        add("${formatCount(row.count.toInt())}×")
                        addAll(row.badges)
                        when (row.status) {
                            WordKnowledgeStatus.ANKI_MATURE -> add("Anki Mature")
                            WordKnowledgeStatus.ANKI_YOUNG -> add("Anki Young")
                            WordKnowledgeStatus.ANKI_LEARNING -> add("Anki Learning")
                            WordKnowledgeStatus.ANKI_NEW -> add("Anki New")
                            else -> Unit
                        }
                    }.joinToString(" · ")
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(row.word, style = MaterialTheme.typography.titleMedium)
                            Text(subtitle, color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        TextButton(onClick = { offlineLibrary.setWordKnown(row.word, isKorean, !isKnown) }) {
                            Text(if (isKnown) "✓ Known" else "Mark known")
                        }
                    }
                    HorizontalDivider(color = p.border)
                }
            }

            AnalysisTab.Sections -> {
                item { SectionHeading("Include in analysis") }
                items(current.sections, key = { it.spine.toInt() }) { section ->
                    val spine = section.spine.toInt()
                    AnalysisCheckRow(
                        title = section.title,
                        detail = "${formatCount(section.characters.toInt())} characters · ${formatCount(section.words.toInt())} words",
                        checked = spine !in excluded,
                    ) { checked ->
                        excluded = if (checked) excluded.filter { it != spine }.toIntArray() else excluded + spine
                    }
                }
            }

            AnalysisTab.Names -> {
                item { SectionHeading("Name suggestions") }
                item {
                    Text(
                        if (isKorean) {
                            "Proper nouns Kiwi found in the included sections. Saved names count as one word and are left out of difficulty in every book."
                        } else {
                            "Words the analyser seems to cut wrongly in this book, mostly names. Saved names count as one word and are left out of difficulty in every book."
                        },
                        color = p.muted,
                    )
                }
                val found = suggestions
                if (found == null) {
                    item { Text("Looking for names in this book…", color = p.muted) }
                } else {
                    val rows = found.filter { it.word !in activeNames }
                    val visible = if (term.isEmpty()) rows else rows.filter { it.word.contains(term) }
                    val selected = ticked.intersect(rows.map { it.word }.toSet())
                    val guesses = rows.count { it.recommended }
                    item {
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Button(
                                onClick = { offlineLibrary.addNames(selected, isKorean) },
                                enabled = selected.isNotEmpty(),
                            ) { Text("Add to names (${selected.size})") }
                            if (guesses > 0) {
                                OutlinedButton(onClick = { ticked = rows.filter { it.recommended }.map { it.word }.toSet() }) {
                                    Text("Tick best guesses")
                                }
                            }
                            OutlinedButton(onClick = { ticked = emptySet() }, enabled = selected.isNotEmpty()) { Text("Untick all") }
                        }
                    }
                    item {
                        Text(
                            "${formatCount(rows.size)} suggestion${if (rows.size == 1) "" else "s"}" +
                                (if (isKorean) "" else " · ${formatCount(guesses)} best guess${if (guesses == 1) "" else "es"}") +
                                (if (activeNames.isEmpty()) "" else " · ${formatCount(activeNames.size)} saved"),
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    if (rows.size > 8) item { AnalysisSearch("Search suggestions", query, { query = it }) }
                    if (rows.isEmpty()) {
                        item { Text("No new name suggestions in these sections", color = p.muted) }
                    }
                    items(visible, key = { it.word }) { row ->
                        AnalysisCheckRow(row.word, suggestionDetail(row, isKorean), row.word in ticked) { checked ->
                            ticked = if (checked) ticked + row.word else ticked - row.word
                        }
                    }
                }
            }

            AnalysisTab.Notes -> {
                item { SectionHeading("Book information") }
                item {
                    val segmenter = when {
                        isKorean && kiwiReady -> "Kiwi"
                        isKorean -> "eojeol count (Kiwi not downloaded)"
                        ltpReady -> "LTP"
                        else -> "jieba (LTP not downloaded)"
                    }
                    Text("${book.format} · $segmenter", color = p.muted)
                }
                val notes = buildList {
                    addAll(session?.notes().orEmpty())
                    if (activeNames.isNotEmpty()) add("Your names: ${formatCount(activeNames.size)} applied.")
                }
                if (notes.isEmpty()) item { Text("Nothing to note about this book's text.", color = p.muted) }
                items(notes) { note -> Text("• $note") }
            }

            AnalysisTab.FromReading -> {
                item { SectionHeading("Words from reading") }
                item {
                    Text(
                        "This book's words that marking books read made known, most frequent first. Take one back if you don't know it after all; levels, lists and Anki can still make it known.",
                        color = p.muted,
                    )
                }
                val rows = readingWords
                if (rows == null) {
                    item { Text("Loading…", color = p.muted) }
                } else if (rows.isEmpty()) {
                    item { Text("None yet. Mark finished books as read to learn their frequent words.", color = p.muted) }
                } else {
                    item {
                        val back = rows.count { it.takenBack }
                        Text(
                            "${formatCount(rows.size)} words" + (if (back > 0) " · ${formatCount(back)} taken back" else ""),
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    item { AnalysisSearch("Search words", query, { query = it }) }
                    val visible = if (term.isEmpty()) rows else rows.filter { it.word.contains(term) }
                    items(visible, key = { "reading/${it.word}" }) { row ->
                        val also = when (row.status) {
                            WordKnowledgeStatus.ANKI_MATURE -> "Anki Mature"
                            WordKnowledgeStatus.ANKI_YOUNG -> "Anki Young"
                            WordKnowledgeStatus.KNOWN_LISTED -> if (row.takenBack) "still known (list, level or mark)" else null
                            else -> null
                        }
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(row.word, style = MaterialTheme.typography.titleMedium, color = if (row.takenBack) p.muted else p.text)
                                Text(
                                    listOfNotNull("${formatCount(row.count.toInt())}×", "taken back".takeIf { row.takenBack }, also).joinToString(" · "),
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                            TextButton(onClick = { offlineLibrary.setLearnedWordTakenBack(row.word, isKorean, !row.takenBack) }) {
                                Text(if (row.takenBack) "Restore" else "Take back")
                            }
                        }
                        HorizontalDivider(color = p.border)
                    }
                }
            }

            AnalysisTab.Grammar -> {
                val matches = current.grammar.filter {
                    query.isBlank() || it.form.contains(query.trim()) || grammarForm(it.form, it.tag).contains(query.trim())
                }
                item { SectionHeading("Particles and endings") }
                item {
                    Text(
                        "Kiwi's particles, endings and constructions in the included sections, with the national curriculum grammar level where the list has one.",
                        color = p.muted,
                    )
                }
                if (current.grammar.isEmpty()) {
                    item { Text(if (kiwiReady) "No grammar counted in these sections" else "Download the Kiwi model to count grammar", color = p.muted) }
                } else {
                    item { AnalysisSearch("Search grammar", query) { query = it } }
                }
                items(matches, key = { "${it.form}/${it.tag}" }) { row -> GrammarCountRow(row) }
            }
        }
    }

    if (optionsOpen) {
        ModalBottomSheet(onDismissRequest = { optionsOpen = false }) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 22.dp, end = 22.dp, bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                SectionHeading("Analysis options", "Done") { optionsOpen = false }
                Text("Language", style = MaterialTheme.typography.titleSmall)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                    FilterChip(override == null, { override = null }, { Text("Auto") })
                    BookLanguage.entries.forEach { choice ->
                        FilterChip(override == choice, { override = choice }, { Text(choice.label) })
                    }
                }
                Text(
                    "Sections are cached per book so toggling chapters re-merges counts immediately.",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SampleBookAnalysisScreen(
    book: LibraryBook,
    known: Set<String>,
    names: Set<String>,
    onKnown: (PreviewWord, Boolean) -> Unit,
    onAddNames: (Set<String>) -> Unit,
) {
    val p = LocalYedu.current
    var tab by rememberSaveable { mutableStateOf(AnalysisTab.Overview) }
    var query by rememberSaveable { mutableStateOf("") }
    var excluded by rememberSaveable { mutableStateOf(intArrayOf()) }
    var unselectedNames by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var optionsOpen by rememberSaveable { mutableStateOf(false) }
    var override by rememberSaveable { mutableStateOf<BookLanguage?>(null) }
    var segmenter by rememberSaveable { mutableStateOf("Auto") }
    var encoding by rememberSaveable { mutableStateOf("Auto") }
    val language = override ?: book.language
    val current by produceState<SampleAnalysis?>(null, book, language, excluded) {
        value = withContext(Dispatchers.Default) { analyzeSample(book, language, excluded.toSet()) }
    }
    val analysis = current
    val term = query.trim()

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                AnalysisTab.entries.filter { it != AnalysisTab.Grammar && it != AnalysisTab.FromReading && it != AnalysisTab.Notes }.forEach { option ->
                    FilterChip(tab == option, { tab = option; query = "" }, { Text(option.title) })
                }
            }
        }
        if (analysis == null) {
            item { Text("Preparing sample analysis…", color = p.muted) }
            return@LazyColumn
        }
        when (tab) {
            AnalysisTab.Overview -> {
                item { SectionHeading(book.title, "Analysis options") { optionsOpen = true } }
                item { Text("Sample analysis · ${language.label}", color = p.muted) }
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(analysis.characters.sumOf { it.second }.toString(), "Characters", Modifier.weight(1f))
                        Metric(analysis.sections.count { it.index !in excluded }.toString(), "Included sections", Modifier.weight(1f))
                    }
                }
                item {
                    val tracked = analysis.words.sumOf { it.count }
                    val knownOccurrences = analysis.words.filter { it.word.id in known }.sumOf { it.count }
                    val fraction = if (tracked > 0) knownOccurrences.toFloat() / tracked else 0f
                    Text("$knownOccurrences of $tracked tracked word occurrences known", style = MaterialTheme.typography.titleSmall)
                    ProgressLine(fraction, p.teal, Modifier.fillMaxWidth().padding(top = 8.dp))
                }
                item { ActionRow("Review tracked words") { tab = AnalysisTab.Words } }
            }
            AnalysisTab.Characters -> {
                item { AnalysisSearch("Search characters", query, { query = it }) }
                val matches = analysis.characters.filter { it.first.contains(term) }
                if (matches.isEmpty()) item { Text("No matching characters", color = p.muted) }
                items(matches, key = { it.first }) { (character, count) ->
                    AnalysisCountRow(character, count.toString())
                }
            }
            AnalysisTab.Words -> {
                item { AnalysisSearch("Search tracked words", query, { query = it }) }
                val matches = analysis.words.filter { it.word.term.contains(term) || it.word.gloss.contains(term, true) }
                if (matches.isEmpty()) item { Text("No matching tracked words", color = p.muted) }
                items(matches, key = { it.word.id }) { (word, count) ->
                    val isKnown = word.id in known
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(word.term, style = MaterialTheme.typography.titleMedium)
                            Text("${word.gloss} · $count", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        TextButton(onClick = { onKnown(word, !isKnown) }) {
                            Text(if (isKnown) "Known" else "Mark known")
                        }
                    }
                    HorizontalDivider(color = p.border)
                }
            }
            AnalysisTab.Sections -> {
                item { SectionHeading("Include in analysis") }
                items(analysis.sections, key = { it.index }) { section ->
                    AnalysisCheckRow(section.title, "${section.characters} characters", section.index !in excluded) { checked ->
                        excluded = if (checked) excluded.filter { it != section.index }.toIntArray() else excluded + section.index
                    }
                }
            }
            AnalysisTab.Names -> {
                val suggestions = analysis.names.filter { it.name !in names }
                val selected = suggestions.map { it.name }.toSet() - unselectedNames.toSet()
                item { SectionHeading("Name suggestions") }
                if (suggestions.isEmpty()) item { Text("No new name suggestions in these sections", color = p.muted) }
                items(suggestions, key = { it.name }) { name ->
                    AnalysisCheckRow(name.name, "${name.count} occurrences", name.name in selected) { checked ->
                        unselectedNames = ArrayList(if (checked) unselectedNames - name.name else unselectedNames + name.name)
                    }
                }
                if (suggestions.isNotEmpty()) item {
                    Button(onClick = { onAddNames(selected) }, enabled = selected.isNotEmpty()) { Text("Add to names and terms") }
                }
            }

            AnalysisTab.Grammar, AnalysisTab.FromReading, AnalysisTab.Notes -> Unit
        }
    }

    if (optionsOpen) {
        ModalBottomSheet(onDismissRequest = { optionsOpen = false }) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 22.dp, end = 22.dp, bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                SectionHeading("Analysis options", "Done") { optionsOpen = false }
                Text("Language", style = MaterialTheme.typography.titleSmall)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                    FilterChip(override == null, { override = null }, { Text("Auto") })
                    BookLanguage.entries.forEach { choice ->
                        FilterChip(override == choice, { override = choice }, { Text(choice.label) })
                    }
                }
                if (language != BookLanguage.Korean) {
                    AnalysisChoices("Segmenter", listOf("Auto", "LTP", "jieba"), segmenter) { segmenter = it }
                }
                if (book.format == "TXT") {
                    AnalysisChoices("TXT encoding", listOf("Auto", "UTF-8", "EUC-KR", "GB18030"), encoding) { encoding = it }
                }
                Text("Model and encoding choices are saved for this preview.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** Occurrences, how often the cut got it wrong, and the desktop's note. */
private fun suggestionDetail(row: SuggestedWord, korean: Boolean): String = buildList {
    add("${formatCount(row.occurrences.toInt())}×")
    if (!korean && row.occurrences > 0u) {
        val pct = (row.splitOccurrences.toDouble() * 100.0 / row.occurrences.toDouble()).roundToInt()
        add("cut wrongly ${formatCount(row.splitOccurrences.toInt())} ($pct%)")
    }
    when {
        row.recommended -> add("best guess")
        row.inDictionary -> add("common word")
        !korean && row.splitOccurrences == row.occurrences -> add("always cut apart")
    }
}.joinToString(" · ")

@Composable
internal fun AnalysisSearch(label: String, text: String, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = text,
        onValueChange = onChange,
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
        label = { Text(label) },
        trailingIcon = if (text.isNotEmpty()) {
            { GlyphButton(Glyph.Close, "Clear") { onChange("") } }
        } else null,
    )
}

@Composable
internal fun AnalysisChoices(title: String, choices: List<String>, selected: String, onChange: (String) -> Unit) {
    Text(title, style = MaterialTheme.typography.titleSmall)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        choices.forEach { choice -> FilterChip(selected == choice, { onChange(choice) }, { Text(choice) }) }
    }
}

@Composable
internal fun AnalysisCheckRow(title: String, detail: String?, checked: Boolean, onChange: (Boolean) -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().toggleable(checked, role = Role.Checkbox, onValueChange = onChange).padding(vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, onCheckedChange = null)
        Column {
            Text(title, style = MaterialTheme.typography.titleSmall)
            detail?.let { Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

@Composable
private fun GrammarCountRow(row: AnalyzedGrammarRow) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().padding(vertical = 7.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(grammarForm(row.form, row.tag), style = MaterialTheme.typography.titleMedium)
            val level = row.level?.let { " · Curriculum ${it.toInt()}" } ?: ""
            Text(grammarTagLabel(row.tag) + level, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Text(formatCount(row.count.toInt()), color = p.muted)
    }
    HorizontalDivider(color = p.border)
}

/** Final consonants U+11A8…U+11C2 as the compatibility jamo people type and read. */
private const val FINAL_JAMO = "ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ"

/**
 * A Kiwi grammar form as a learner reads it: lone final consonants (ᆫ) as
 * ㄴ, and endings marked with hyphens as in textbooks (-었-, -다, -ㄴ).
 */
internal fun grammarForm(form: String, tag: String): String {
    val shown = form.map { c -> if (c in '\u11A8'..'\u11C2') FINAL_JAMO[c - '\u11A8'] else c }.joinToString("")
    val base = tag.removeSuffix("-I")
    return when {
        base == "EP" -> "-$shown-"
        base.startsWith("E") -> "-$shown"
        else -> shown
    }
}

/** Plain-English names for the Kiwi (Sejong) tags that count as grammar. */
private fun grammarTagLabel(tag: String): String = when (tag.removeSuffix("-I")) {
    "construction" -> "Construction"
    "JKS" -> "Subject particle (JKS)"
    "JKC" -> "Complement particle (JKC)"
    "JKG" -> "Possessive particle (JKG)"
    "JKO" -> "Object particle (JKO)"
    "JKB" -> "Adverbial particle (JKB)"
    "JKV" -> "Vocative particle (JKV)"
    "JKQ" -> "Quotative particle (JKQ)"
    "JX" -> "Auxiliary particle (JX)"
    "JC" -> "Conjunctive particle (JC)"
    "EP" -> "Pre-final ending (EP)"
    "EF" -> "Final ending (EF)"
    "EC" -> "Connective ending (EC)"
    "ETN" -> "Nominalizing ending (ETN)"
    "ETM" -> "Adnominal ending (ETM)"
    "XPN" -> "Noun prefix (XPN)"
    "XSN" -> "Noun suffix (XSN)"
    "XSV" -> "Verb suffix (XSV)"
    "XSA" -> "Adjective suffix (XSA)"
    "XSM" -> "Adverb suffix (XSM)"
    "VCP" -> "Copula (VCP)"
    "VCN" -> "Negative copula (VCN)"
    else -> tag
}

@Composable
private fun AnalysisCountRow(text: String, count: String) {
    Row(Modifier.fillMaxWidth().padding(vertical = 7.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(text, style = MaterialTheme.typography.titleMedium)
        Text(count, color = LocalYedu.current.muted)
    }
    HorizontalDivider(color = LocalYedu.current.border)
}

private fun analyzeSample(book: LibraryBook, language: BookLanguage, excluded: Set<Int>): SampleAnalysis {
    val chapters = book.chapters.map { it.paragraphs.joinToString("\n") }
    val sections = chapters.mapIndexed { index, text ->
        SectionCount(index, book.chapters[index].title, text.codePoints().filter(::isReadingCharacter).count().toInt())
    }
    val content = chapters.filterIndexed { index, _ -> index !in excluded }.joinToString("\n")
    val counts = mutableMapOf<Int, Int>()
    content.codePoints().filter(::isReadingCharacter).forEach { code ->
        counts[code] = (counts[code] ?: 0) + 1
    }
    val characters = counts.entries.sortedWith(compareByDescending<Map.Entry<Int, Int>> { it.value }.thenBy { it.key })
        .map { (code, count) -> String(Character.toChars(code)) to count }
    val words = PreviewWords.asSequence().filter { it.language == language }
        .map { WordCount(it, content.countOccurrences(it.term)) }.filter { it.count > 0 }.sortedByDescending { it.count }.toList()
    val candidates = when (book.id) {
        "mist" -> listOf("阿棠")
        "sea" -> listOf("지우")
        else -> emptyList()
    }
    val names = candidates.map { NameCount(it, content.countOccurrences(it)) }.filter { it.count > 0 }
    return SampleAnalysis(characters, words, sections, names)
}

private fun isReadingCharacter(code: Int): Boolean = when (Character.UnicodeScript.of(code)) {
    Character.UnicodeScript.HAN, Character.UnicodeScript.HANGUL -> true
    else -> false
}

internal fun String.countOccurrences(token: String): Int {
    var count = 0
    var found = indexOf(token)
    while (found >= 0) {
        count++
        found = indexOf(token, found + token.length)
    }
    return count
}
