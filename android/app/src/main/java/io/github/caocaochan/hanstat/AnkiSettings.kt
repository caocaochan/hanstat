package io.github.caocaochan.hanstat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/**
 * Vocabulary → Anki, once connected: which decks and note types count as vocabulary (desktop
 * `anki::Settings.decks` / `note_types`), and, separately, per-language (Chinese / Korean) card
 * destinations with Yomitan field templates (desktop `src/reader/anki.rs::CardSettings`).
 */
@Composable
internal fun AnkiSourcesAndDestination(anki: AnkiDroidState, offlineLibrary: OfflineLibraryModel) {
    val p = LocalYedu.current
    var pickDecks by remember { mutableStateOf(false) }
    var pickTypes by remember { mutableStateOf(false) }
    var editingLang by rememberSaveable { mutableStateOf("zh") }
    val editingBookLang = when (editingLang) {
        "ko" -> BookLanguage.Korean
        "ja" -> BookLanguage.Japanese
        "en" -> BookLanguage.English
        "de" -> BookLanguage.German
        "fr" -> BookLanguage.French
        "es" -> BookLanguage.Spanish
        else -> BookLanguage.Simplified
    }
    var markerTargetField by remember { mutableStateOf<String?>(null) }
    val config = anki.config

    SectionHeading("Words to count")
    Text(
        "Card statuses for highlights, coverage and the popup come from these notes. A deck includes its subdecks. Sync again after a change.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    ActionRow(
        title = "Decks",
        detail = config.scanDecks.takeIf { it.isNotEmpty() }?.joinToString(", ") { it.name } ?: "All decks",
        onClick = { pickDecks = true },
    )
    ActionRow(
        title = "Note types",
        detail = config.scanNoteTypes.takeIf { it.isNotEmpty() }?.joinToString(", ") { it.name }
            ?: "All note types (sort field)",
        onClick = { pickTypes = true },
    )
    config.scanNoteTypes.forEach { sel ->
        val model = anki.models.firstOrNull { it.id == sel.id } ?: anki.models.firstOrNull { it.name == sel.name }
        if (model != null) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("${model.name}: word fields", style = MaterialTheme.typography.labelLarge)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    model.fields.forEach { field ->
                        val on = field in sel.fields
                        FilterChip(on, {
                            offlineLibrary.updateAnkiConfig { c ->
                                c.copy(scanNoteTypes = c.scanNoteTypes.map { s ->
                                    if (s.id != sel.id) s
                                    else {
                                        val next = if (on) s.fields - field else s.fields + field
                                        // Keep at least one field, in the note type's own order.
                                        s.copy(fields = model.fields.filter { it in next }.ifEmpty { s.fields })
                                    }
                                })
                            }
                        }, { Text(field, maxLines = 1) })
                    }
                }
            }
        }
    }
    AnalysisCheckRow(
        "Include suspended cards",
        "Count suspended cards alongside active ones when syncing statuses",
        config.includeSuspended,
    ) { on -> offlineLibrary.updateAnkiConfig { it.copy(includeSuspended = on) } }
    AnalysisCheckRow(
        "Judge maturity by FSRS stability",
        "Use FSRS stability (prop:s) instead of 21-day interval",
        config.matureByStability,
    ) { on -> offlineLibrary.updateAnkiConfig { it.copy(matureByStability = on) } }
    if (config.matureByStability) {
        val dayChoices = listOf(14, 21, 30, 60, 90)
        AnalysisChoices(
            "Mature stability (days)",
            dayChoices.map { "$it d" },
            "${config.matureStabilityDays} d",
        ) { chosen ->
            val days = chosen.removeSuffix(" d").toIntOrNull() ?: 21
            offlineLibrary.updateAnkiConfig { it.copy(matureStabilityDays = days) }
        }
    }

    SectionHeading("New cards")
    Text(
        "Tap + in the dictionary popup to add a card immediately, or long-press + to customize fields first. Chinese, Korean and Japanese have separate decks, note types and field templates.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(selected = editingLang == "zh", onClick = { editingLang = "zh" }, label = { Text("Chinese") })
        FilterChip(selected = editingLang == "ko", onClick = { editingLang = "ko" }, label = { Text("Korean") })
        FilterChip(selected = editingLang == "ja", onClick = { editingLang = "ja" }, label = { Text("Japanese") })
        FilterChip(selected = editingLang == "en", onClick = { editingLang = "en" }, label = { Text("English") })
        FilterChip(selected = editingLang == "de", onClick = { editingLang = "de" }, label = { Text("Deutsch") })
        FilterChip(selected = editingLang == "fr", onClick = { editingLang = "fr" }, label = { Text("Français") })
        FilterChip(selected = editingLang == "es", onClick = { editingLang = "es" }, label = { Text("Español") })
    }

    val profile = config.profile(editingBookLang)
    if (editingLang != "zh" && profile.isEmpty && !config.chinese.isEmpty) {
        TextButton(onClick = {
            offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { c.chinese.copy() } }
        }) { Text("Copy from Chinese") }
    }

    if (anki.decks.isNotEmpty()) {
        val selectedDeck = anki.decks.firstOrNull { it.id == profile.deckId }?.name
            ?: profile.deckName.ifBlank { "Not set" }
        YeduDropdown(
            label = "Deck",
            options = listOf("Not set") + anki.decks.map { it.name },
            selected = selectedDeck,
            onSelect = { chosen ->
                if (chosen == "Not set") {
                    offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(deckId = -1L, deckName = "") } }
                } else {
                    anki.decks.firstOrNull { it.name == chosen }?.let { found ->
                        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(deckId = found.id, deckName = found.name) } }
                    }
                }
            },
        )
    }

    if (anki.models.isNotEmpty()) {
        val selectedModel = anki.models.firstOrNull { it.id == profile.modelId }
            ?: anki.models.firstOrNull { it.name == profile.modelName }
        YeduDropdown(
            label = "Note type",
            options = listOf("Not set") + anki.models.map { it.name },
            selected = selectedModel?.name ?: "Not set",
            onSelect = { chosen ->
                if (chosen == "Not set") {
                    offlineLibrary.updateAnkiConfig { c ->
                        c.withProfile(editingBookLang) { it.copy(modelId = -1L, modelName = "", fields = emptyList()) }
                    }
                } else {
                    val found = anki.models.firstOrNull { it.name == chosen }
                    if (found != null) {
                        offlineLibrary.updateAnkiConfig { c ->
                            c.withProfile(editingBookLang) {
                                it.copy(
                                    modelId = found.id,
                                    modelName = found.name,
                                    fields = ankiDefaultFields(found.fields),
                                )
                            }
                        }
                    }
                }
            },
        )

        if (selectedModel != null && selectedModel.fields.isNotEmpty()) {
            val fieldMap = remember(profile.fields, selectedModel.fields) {
                if (profile.fields.isEmpty()) ankiDefaultFields(selectedModel.fields).toMap()
                else profile.fields.toMap()
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Field templates", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                TextButton(onClick = {
                    offlineLibrary.updateAnkiConfig { c ->
                        c.withProfile(editingBookLang) { it.copy(fields = ankiDefaultFields(selectedModel.fields)) }
                    }
                }) { Text("Reset defaults") }
            }
            selectedModel.fields.forEach { fieldName ->
                val value = fieldMap[fieldName].orEmpty()
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    OutlinedTextField(
                        value = value,
                        onValueChange = { updated ->
                            offlineLibrary.updateAnkiConfig { c ->
                                c.withProfile(editingBookLang) { cur ->
                                    val base = if (cur.fields.isEmpty()) ankiDefaultFields(selectedModel.fields) else cur.fields
                                    val byName = base.toMap().toMutableMap().apply { put(fieldName, updated) }
                                    cur.copy(fields = selectedModel.fields.map { f -> f to byName[f].orEmpty() })
                                }
                            }
                        },
                        modifier = Modifier.weight(1f),
                        label = { Text(fieldName) },
                        singleLine = true,
                    )
                    TextButton(onClick = { markerTargetField = fieldName }) { Text("+ Marker") }
                }
            }
        }
    }

    OutlinedTextField(
        value = profile.tags,
        onValueChange = { next ->
            offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(tags = next) } }
        },
        modifier = Modifier.fillMaxWidth(),
        label = { Text("Tags (space-separated)") },
        singleLine = true,
    )
    AnalysisChoices(
        "Duplicate check",
        AnkiDuplicateScope.entries.map { it.label },
        profile.duplicateScope.label,
    ) { chosen ->
        val scope = AnkiDuplicateScope.entries.firstOrNull { it.label == chosen } ?: AnkiDuplicateScope.Deck
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(duplicateScope = scope) } }
    }
    AnalysisCheckRow(
        "Check duplicates across all note types",
        if (profile.duplicateScope == AnkiDuplicateScope.Collection) {
            "Match the first field against any note type in your collection"
        } else {
            "Match the first field against any note type in this deck"
        },
        profile.checkAllModels,
    ) { on ->
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(checkAllModels = on) } }
    }
    AnalysisCheckRow(
        "Allow duplicate cards",
        "Allow adding a card even when it already exists (long-press + to customize or add anyway)",
        profile.allowDuplicates,
    ) { on ->
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(allowDuplicates = on) } }
    }
    AnalysisCheckRow(
        "Quick-add from dictionary popup",
        "Tap + in the popup to create a card directly using this template (long-press to edit fields)",
        profile.quickAdd,
    ) { on ->
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(quickAdd = on) } }
    }

    markerTargetField?.let { targetField ->
        val selectedModel = anki.models.firstOrNull { it.id == profile.modelId }
            ?: anki.models.firstOrNull { it.name == profile.modelName }
        val freqMarkers = offlineLibrary.dictionaries
            .filter { it.freqCount > 0 && !it.isPronunciationDict }
            .map { dict ->
                val slug = ankiFreqMarkerName(dict.title)
                AnkiMarkerInfo("{single-frequency-$slug}", "Rank from ${dict.title} (empty if unranked)")
            }
        val allMarkers = ANKI_STANDARD_MARKERS + freqMarkers
        AlertDialog(
            onDismissRequest = { markerTargetField = null },
            title = { Text("Insert marker into $targetField") },
            text = {
                LazyColumn(Modifier.heightIn(max = 420.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    items(allMarkers) { info ->
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .clickable {
                                    markerTargetField = null
                                    if (selectedModel != null) {
                                        offlineLibrary.updateAnkiConfig { c ->
                                            c.withProfile(editingBookLang) { cur ->
                                                val base = if (cur.fields.isEmpty()) ankiDefaultFields(selectedModel.fields) else cur.fields
                                                val byName = base.toMap().toMutableMap()
                                                byName[targetField] = byName[targetField].orEmpty() + info.marker
                                                cur.copy(fields = selectedModel.fields.map { f -> f to byName[f].orEmpty() })
                                            }
                                        }
                                    }
                                }
                                .padding(vertical = 8.dp),
                        ) {
                            Text(info.marker, style = MaterialTheme.typography.labelLarge, color = p.accentText)
                            Text(info.description, style = MaterialTheme.typography.bodySmall, color = p.muted)
                        }
                        HorizontalDivider(color = p.border.copy(alpha = 0.4f))
                    }
                }
            },
            confirmButton = { TextButton(onClick = { markerTargetField = null }) { Text("Close") } },
        )
    }

    if (pickDecks) {
        ChecklistDialog(
            title = "Decks to count",
            emptyMeaning = "None ticked: all decks",
            options = anki.decks.map { it.id to it.name },
            initial = config.scanDecks.mapNotNull { sel -> (anki.decks.firstOrNull { it.id == sel.id } ?: anki.decks.firstOrNull { it.name == sel.name })?.id }.toSet(),
            onDismiss = { pickDecks = false },
            onConfirm = { ids ->
                pickDecks = false
                offlineLibrary.updateAnkiConfig { c -> c.copy(scanDecks = anki.decks.filter { it.id in ids }) }
            },
        )
    }
    if (pickTypes) {
        ChecklistDialog(
            title = "Note types to count",
            emptyMeaning = "None ticked: every note type, by its sort field",
            options = anki.models.map { it.id to it.name },
            initial = config.scanNoteTypes.mapNotNull { sel -> (anki.models.firstOrNull { it.id == sel.id } ?: anki.models.firstOrNull { it.name == sel.name })?.id }.toSet(),
            onDismiss = { pickTypes = false },
            onConfirm = { ids ->
                pickTypes = false
                offlineLibrary.updateAnkiConfig { c ->
                    c.copy(scanNoteTypes = anki.models.filter { it.id in ids }.map { m ->
                        // Keep fields already chosen; a newly ticked type starts with its first field.
                        val kept = c.scanNoteTypes.firstOrNull { it.id == m.id }?.fields?.filter { it in m.fields }.orEmpty()
                        AnkiScanNoteType(m.id, m.name, kept.ifEmpty { listOf(m.fields.first()) })
                    })
                }
            },
        )
    }
}

@Composable
private fun ChecklistDialog(
    title: String,
    emptyMeaning: String,
    options: List<Pair<Long, String>>,
    initial: Set<Long>,
    onDismiss: () -> Unit,
    onConfirm: (Set<Long>) -> Unit,
) {
    val p = LocalYedu.current
    var ticked by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(emptyMeaning, color = p.muted, style = MaterialTheme.typography.bodySmall)
                LazyColumn(Modifier.heightIn(max = 420.dp)) {
                    items(options, key = { it.first }) { (id, name) ->
                        val on = id in ticked
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .toggleable(on, role = Role.Checkbox) { ticked = if (on) ticked - id else ticked + id }
                                .padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Checkbox(on, null)
                            Text(name, Modifier.padding(start = 8.dp))
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton({ onConfirm(ticked) }) { Text("Done") } },
        dismissButton = {
            Row {
                if (ticked.isNotEmpty()) TextButton({ ticked = emptySet() }) { Text("Untick all") }
                TextButton(onDismiss) { Text("Cancel") }
            }
        },
    )
}
