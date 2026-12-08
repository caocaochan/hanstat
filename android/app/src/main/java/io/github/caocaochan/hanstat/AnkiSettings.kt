package io.github.caocaochan.hanstat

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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/**
 * Vocabulary → Anki, once connected: which decks and note types count as vocabulary (desktop
 * `anki::Settings.decks` / `note_types`), and, separately, where the reader's new cards go.
 */
@Composable
internal fun AnkiSourcesAndDestination(anki: AnkiDroidState, offlineLibrary: OfflineLibraryModel) {
    val p = LocalYedu.current
    var pickDecks by remember { mutableStateOf(false) }
    var pickTypes by remember { mutableStateOf(false) }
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

    SectionHeading("New cards")
    Text(
        "Cards made with + in the dictionary popup.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    if (anki.decks.isNotEmpty()) {
        val selectedDeck = anki.decks.firstOrNull { it.id == config.deckId }?.name ?: config.deckName.ifBlank { anki.decks.first().name }
        YeduDropdown(
            label = "Deck",
            options = anki.decks.map { it.name },
            selected = selectedDeck,
            onSelect = { chosen ->
                anki.decks.firstOrNull { it.name == chosen }?.let { found ->
                    offlineLibrary.updateAnkiConfig { it.copy(deckId = found.id, deckName = found.name) }
                }
            },
        )
    }
    if (anki.models.isNotEmpty()) {
        val selectedModel = anki.models.firstOrNull { it.id == config.modelId } ?: anki.models.first()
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
            YeduDropdown(
                label = "Word field",
                options = selectedModel.fields,
                selected = selectedModel.fields.getOrElse(config.wordFieldIndex) { selectedModel.fields.first() },
                onSelect = { chosen ->
                    val idx = selectedModel.fields.indexOf(chosen).coerceAtLeast(0)
                    offlineLibrary.updateAnkiConfig { it.copy(wordFieldIndex = idx) }
                },
            )
            YeduDropdown(
                label = "Meaning field",
                options = selectedModel.fields,
                selected = selectedModel.fields.getOrElse(config.meaningFieldIndex) {
                    selectedModel.fields.getOrElse(1) { selectedModel.fields.first() }
                },
                onSelect = { chosen ->
                    val idx = selectedModel.fields.indexOf(chosen).coerceAtLeast(0)
                    offlineLibrary.updateAnkiConfig { it.copy(meaningFieldIndex = idx) }
                },
            )
            YeduDropdown(
                label = "Sentence field",
                options = listOf("None") + selectedModel.fields,
                selected = selectedModel.fields.getOrNull(config.sentenceFieldIndex) ?: "None",
                onSelect = { chosen ->
                    val idx = if (chosen == "None") -1 else selectedModel.fields.indexOf(chosen)
                    offlineLibrary.updateAnkiConfig { it.copy(sentenceFieldIndex = idx) }
                },
            )
        }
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
