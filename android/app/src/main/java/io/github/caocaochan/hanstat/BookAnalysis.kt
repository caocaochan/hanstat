package io.github.caocaochan.hanstat

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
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
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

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
    Overview("Overview"), Characters("Characters"), Words("Words"), Sections("Sections"), Names("Names"),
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
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                AnalysisTab.entries.forEach { option ->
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
                    AnalysisChoices("Segmenter", listOf("Auto", "LTP", "CKIP"), segmenter) { segmenter = it }
                }
                if (book.format == "TXT") {
                    AnalysisChoices("TXT encoding", listOf("Auto", "UTF-8", "EUC-KR", "GB18030"), encoding) { encoding = it }
                }
                Text("Model and encoding choices are saved for this preview.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
internal fun AnalysisSearch(label: String, text: String, onChange: (String) -> Unit) {
    OutlinedTextField(text, onChange, Modifier.fillMaxWidth(), singleLine = true, label = { Text(label) })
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
