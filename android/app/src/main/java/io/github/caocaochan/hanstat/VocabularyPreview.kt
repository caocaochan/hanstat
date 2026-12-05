package io.github.caocaochan.hanstat

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

private enum class VocabularyTab(val label: String) {
    Known("Known words"), Levels("Levels"), Lists("Lists"), Names("Names & terms"), Matching("Matching"), Anki("Anki"),
}

private enum class KnownFilter(val label: String) { Known("Known"), All("All words"), Marked("Marked known") }

@Composable
internal fun VocabularyPreview(
    known: Set<String>,
    names: Set<String>,
    cards: List<PreviewAnkiCard>,
    onKnown: (PreviewWord, Boolean) -> Unit,
    onNames: (Set<String>) -> Unit,
) {
    val p = LocalYedu.current
    var tab by rememberSaveable { mutableStateOf(VocabularyTab.Known) }
    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(KnownFilter.Known) }
    var levelSystem by rememberSaveable { mutableStateOf("HSK 3.0") }
    var levels by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var sampleList by rememberSaveable { mutableStateOf(false) }
    var listEnabled by rememberSaveable { mutableStateOf(true) }
    var termInput by rememberSaveable { mutableStateOf("") }
    var matchScripts by rememberSaveable { mutableStateOf(true) }
    var matchInflections by rememberSaveable { mutableStateOf(true) }
    var ankiConnected by rememberSaveable { mutableStateOf(false) }
    var ankiDeck by rememberSaveable { mutableStateOf("Reading") }
    var ankiField by rememberSaveable { mutableStateOf("Expression") }

    PreviewPanel {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            VocabularyTab.entries.forEach { option ->
                FilterChip(tab == option, { tab = option }, { Text(option.label) })
            }
        }
        when (tab) {
            VocabularyTab.Known -> {
                AnalysisSearch("Search vocabulary", query, { query = it })
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    KnownFilter.entries.forEach { option ->
                        FilterChip(filter == option, { filter = option }, { Text(option.label) })
                    }
                }
                val matching = PreviewWords.filter { word ->
                    val inFilter = when (filter) {
                        KnownFilter.Known -> word.id in known
                        KnownFilter.All -> true
                        KnownFilter.Marked -> word.id in known && !word.initiallyKnown
                    }
                    inFilter && (word.term.contains(query.trim()) || word.gloss.contains(query.trim(), true))
                }
                if (matching.isEmpty()) Text("No matching words", color = p.muted)
                matching.forEach { word ->
                    val isKnown = word.id in known
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(word.term, style = MaterialTheme.typography.titleMedium)
                            Text(word.gloss, color = p.muted)
                        }
                        TextButton(onClick = { onKnown(word, !isKnown) }) {
                            Text(if (isKnown) "Known" else "Mark known")
                        }
                    }
                    HorizontalDivider(color = p.border)
                }
            }
            VocabularyTab.Levels -> {
                SectionHeading("Vocabulary levels")
                AnalysisChoices("Curriculum", listOf("HSK 3.0", "TOCFL", "Korean"), levelSystem) { levelSystem = it }
                val labels = if (levelSystem == "TOCFL") listOf("Band A", "Band B", "Band C") else (1..6).map { "Level $it" }
                labels.forEach { level ->
                    val key = "$levelSystem/$level"
                    AnalysisCheckRow(level, null, key in levels) { enabled ->
                        levels = ArrayList(if (enabled) levels + key else levels - key)
                    }
                }
            }
            VocabularyTab.Lists -> {
                SectionHeading("Imported lists")
                if (sampleList) {
                    AnalysisCheckRow("Travel vocabulary", "3 sample terms", listEnabled) { listEnabled = it }
                    TextButton(onClick = { sampleList = false }) { Text("Remove list") }
                } else {
                    Text("No imported lists", color = p.muted)
                    Button(onClick = { sampleList = true; listEnabled = true }) { Text("Add sample list") }
                }
            }
            VocabularyTab.Names -> {
                SectionHeading("Names and terms")
                AnalysisSearch("Name or term", termInput, { termInput = it })
                val term = termInput.trim()
                Button(
                    onClick = { onNames(names + term); termInput = "" },
                    enabled = term.isNotEmpty() && term !in names,
                ) { Text("Add term") }
                if (names.isEmpty()) Text("No names or terms saved", color = p.muted)
                names.sorted().forEach { name ->
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(name, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                        TextButton(onClick = { onNames(names - name) }) { Text("Remove") }
                    }
                }
            }
            VocabularyTab.Matching -> {
                SectionHeading("Matching rules")
                AnalysisCheckRow("Match Chinese script variants", "Treat Simplified and Traditional spellings as equivalent", matchScripts) {
                    matchScripts = it
                }
                AnalysisCheckRow("Match Korean dictionary forms", "Count inflected forms under the base word", matchInflections) {
                    matchInflections = it
                }
            }
            VocabularyTab.Anki -> {
                SectionHeading("AnkiDroid")
                if (!ankiConnected) {
                    Text("No collection connected", color = p.muted)
                    Button(onClick = { ankiConnected = true }) { Text("Use sample collection") }
                } else {
                    AnalysisChoices("Deck", listOf("Reading", "Vocabulary"), ankiDeck) { ankiDeck = it }
                    AnalysisChoices("Word field", listOf("Expression", "Front"), ankiField) { ankiField = it }
                    val inDeck = cards.filter { it.deck == ankiDeck }
                    if (inDeck.isEmpty()) Text("No sample cards in this deck", color = p.muted)
                    inDeck.forEach { card ->
                        Text(card.front, style = MaterialTheme.typography.titleSmall)
                        Text(card.back, color = p.muted)
                        if (card.includeAudio) Text("Sample sentence audio", color = p.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    TextButton(onClick = { ankiConnected = false }) { Text("Disconnect sample collection") }
                }
            }
        }
    }
}
