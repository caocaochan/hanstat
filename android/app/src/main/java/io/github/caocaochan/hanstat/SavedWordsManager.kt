package io.github.caocaochan.hanstat

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun SavedWordsManager(model: OfflineLibraryModel, language: BookLanguage) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var query by rememberSaveable { mutableStateOf("") }
    var book by rememberSaveable { mutableStateOf("") }
    var from by rememberSaveable { mutableStateOf("") }
    var through by rememberSaveable { mutableStateOf("") }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var detail by remember { mutableStateOf<SavedWordEntry?>(null) }
    var note by rememberSaveable { mutableStateOf("") }
    var status by remember { mutableStateOf<String?>(null) }
    var revision by remember { mutableIntStateOf(0) }
    val entries by produceState(emptyList<SavedWordEntry>(), model.savedWordsVersion, revision) {
        value = withContext(Dispatchers.IO) { model.savedWordsStore.list() }
    }
    val shown = remember(entries, query, book, from, through, language) {
        entries.filter { e ->
            val date = e.fields["saved_at"].orEmpty().take(10)
            e.fields["language"] == language.dictCode &&
                (query.isBlank() || e.word.contains(query, true) || e.fields.values.any { it.contains(query, true) }) &&
                (book.isBlank() || e.bookId == book || e.fields["book"].orEmpty().contains(book, true)) &&
                (from.isBlank() || date >= from) &&
                (through.isBlank() || (date.isNotEmpty() && date <= through))
        }
    }
    var exportEntries by remember { mutableStateOf(emptyList<SavedWordEntry>()) }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri: Uri? ->
        if (uri != null) scope.launch {
            status = withContext(Dispatchers.IO) { runCatching {
                val csv = model.savedWordsStore.exportEntriesCsv(exportEntries) ?: error("No saved words match.")
                requireNotNull(context.contentResolver.openOutputStream(uri)).use { it.write(csv.toByteArray(Charsets.UTF_8)) }
                "Exported saved words."
            }.getOrElse { it.message ?: "Export failed." } }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Saved words · ${shown.size}", style = MaterialTheme.typography.titleLarge)
                OutlinedTextField(query, { query = it }, label = { Text("Search words, readings, context or definitions") }, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(book, { book = it }, label = { Text("Book title or ID") }, modifier = Modifier.fillMaxWidth())
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(from, { from = it }, label = { Text("From YYYY-MM-DD") }, modifier = Modifier.weight(1f))
                    OutlinedTextField(through, { through = it }, label = { Text("Through YYYY-MM-DD") }, modifier = Modifier.weight(1f))
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton({ selected = shown.map { it.word }.toSet() }) { Text("Select shown") }
                    TextButton({ selected = emptySet() }) { Text("Clear") }
                    TextButton({ scope.launch {
                        withContext(Dispatchers.IO) { selected.forEach { model.savedWordsStore.deleteWord(it) } }
                        selected = emptySet()
                        model.notifySavedWordsChanged()
                        revision++
                    } }, enabled = selected.isNotEmpty()) { Text("Delete selected") }
                }
                OutlinedButton({ exportEntries = shown; exporter.launch("saved-words.csv") }, enabled = shown.isNotEmpty()) { Text("Export filtered CSV") }
                status?.let { Text(it) }
            }
        }
        items(shown, key = { it.word }) { e ->
            Row(Modifier.fillMaxWidth()) {
                Checkbox(e.word in selected, { selected = if (it) selected + e.word else selected - e.word })
                TextButton({ detail = e; note = e.fields["custom_definition"].orEmpty() }) {
                    Column { Text(e.word); Text(e.fields["book"].orEmpty(), style = MaterialTheme.typography.bodySmall) }
                }
            }
        }
    }
    detail?.let { entry ->
        val lookupCount by produceState(0, entry.word, language) {
            value = withContext(Dispatchers.IO) { model.savedWordLookupCount(entry.word, language) }
        }
        AlertDialog(onDismissRequest = { detail = null }, title = { Text(entry.word) },
            text = { Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (lookupCount > 0) {
                    Text("Looked up ${lookupCount}×", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
                entry.fields.forEach { (key, value) ->
                    Text(key.replace('_', ' '), style = MaterialTheme.typography.labelMedium)
                    Text(value)
                }
                OutlinedTextField(note, { note = it }, label = { Text("Personal note / custom definition") })
                OutlinedButton({ scope.launch {
                    status = runCatching { model.quickAddAnkiCard(AnkiCardContext(
                        word = entry.fields["headword"] ?: entry.word,
                        language = language, bookTitle = entry.fields["book"].orEmpty(),
                        cloze = AnkiSentenceCloze(body = entry.fields["sentence"].orEmpty()),
                        typedReading = entry.fields["reading"] ?: entry.fields["pronunciation"].orEmpty(),
                        typedDefinition = note.ifBlank { entry.fields["definition"].orEmpty() },
                        bookId = entry.bookId,
                    ), language).let { result -> when (result) {
                        AnkiAddResult.Added -> "Added to Anki."
                        is AnkiAddResult.Failed -> result.message
                        else -> result.toString()
                    } } }.getOrElse { it.message }
                } }) { Text("Send to Anki") }
                TextButton({ scope.launch {
                    withContext(Dispatchers.IO) { model.savedWordsStore.deleteWord(entry.word) }
                    model.notifySavedWordsChanged()
                    detail = null; revision++
                } }) { Text("Delete word") }
            } },
            confirmButton = { TextButton({ scope.launch {
                withContext(Dispatchers.IO) { model.savedWordsStore.saveWord(entry.bookId, entry.word,
                    entry.fields + ("custom_definition" to note), maxOf(System.currentTimeMillis(), entry.updatedAt + 1)) }
                model.notifySavedWordsChanged()
                detail = null; revision++
            } }) { Text("Save note") } },
            dismissButton = { TextButton({ detail = null }) { Text("Close") } })
    }
}

