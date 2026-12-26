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
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** Moments of input on this page. Leaving it stores the visit, with pauses trimmed by the shared rules. */
internal class MiningVisit(private val history: ProgressHistory, private val lang: String) {
    private val touches = ArrayList<Long>()
    fun touch() {
        val now = System.currentTimeMillis()
        if (touches.lastOrNull().let { it == null || now - it >= 1000 }) touches += now
    }
    fun end() {
        if (touches.size > 1) history.send(JSONObject().put("op", "mining").put("lang", lang)
            .put("source", "saved words").put("touches", JSONArray(touches)).put("clock", history.clock()))
        touches.clear()
    }
}
internal fun Modifier.minding(visit: MiningVisit) = pointerInput(visit) {
    awaitPointerEventScope { while (true) { awaitPointerEvent(PointerEventPass.Initial); visit.touch() } }
}

@Composable
internal fun SavedWordsManager(model: OfflineLibraryModel, language: BookLanguage) {
    val context = LocalContext.current
    val visit = remember(language) { MiningVisit(model.history, language.dictCode) }
    LifecycleResumeEffect(visit) {
        visit.touch()
        onPauseOrDispose { visit.end() }
    }
    val scope = rememberCoroutineScope()
    var query by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(model.savedWordAsked) { model.savedWordAsked?.let { query = it; model.savedWordAsked = null } }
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
    LaunchedEffect(query, book, from, through, note, detail) { visit.touch() }
    LazyColumn(Modifier.fillMaxSize().minding(visit), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
                        withContext(Dispatchers.IO) { selected.forEach { if (model.savedWordsStore.deleteWord(it)) model.history.event("remove", language.dictCode, it) } }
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
            text = { Column(Modifier.minding(visit).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (lookupCount > 0) {
                    Text("Looked up ${lookupCount}×", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
                entry.fields.forEach { (key, value) ->
                    Text(key.replace('_', ' '), style = MaterialTheme.typography.labelMedium)
                    Text(value)
                }
                OutlinedTextField(note, { note = it }, label = { Text("Personal note / custom definition") })
                val cards = LocalCardMaker.current?.takeIf { it.goes(language) != Goes.Anki }
                OutlinedButton({ scope.launch {
                    val word = entry.fields["headword"] ?: entry.word
                    val definition = note.ifBlank { entry.fields["definition"].orEmpty() }
                    status = runCatching { model.review.maker.make(AnkiCardContext(
                        word = word,
                        language = language, bookTitle = entry.fields["book"].orEmpty(),
                        cloze = clozeAround(entry.fields["sentence"].orEmpty(), word, entry.word),
                        // Only the word is known: the rest is looked up.
                        group = if (cards == null) null else model.lookupWord(word, language).firstOrNull { it.term == word },
                        typedReading = entry.fields["reading"] ?: entry.fields["pronunciation"].orEmpty(),
                        typedDefinition = definition,
                        plainMeaningFallback = if (cards == null) "" else definition,
                        bookId = entry.bookId,
                    ), language).let { result -> when (result) {
                        is AnkiAddResult.Added -> "Added to Anki" + result.warning?.let { " ($it)" }.orEmpty() + "."
                        AnkiAddResult.Duplicate -> "Already in Anki."
                        AnkiAddResult.Waiting -> "$ANKI_NOT_ANSWERING. The card waits: open AnkiDroid once, then come back."
                        is AnkiAddResult.Failed -> result.message
                        AnkiAddResult.Settled -> { detail = null; null }
                    } } }.getOrElse { it.message }
                } }) { Text(if (cards != null) "Make a card" else "Send to Anki") }
                TextButton({ scope.launch {
                    withContext(Dispatchers.IO) { if (model.savedWordsStore.deleteWord(entry.word)) model.history.event("remove", language.dictCode, entry.word, entry.bookId) }
                    model.notifySavedWordsChanged()
                    detail = null; revision++
                } }) { Text("Delete word") }
            } },
            confirmButton = { TextButton({ scope.launch {
                withContext(Dispatchers.IO) { if (model.savedWordsStore.saveWord(entry.bookId, entry.word,
                    entry.fields + ("custom_definition" to note), maxOf(System.currentTimeMillis(), entry.updatedAt + 1))) model.history.event("edit", language.dictCode, entry.word, entry.bookId) }
                model.notifySavedWordsChanged()
                detail = null; revision++
            } }) { Text("Save note") } },
            dismissButton = { TextButton({ detail = null }) { Text("Close") } })
    }
}

/** The sentence with the word marked in it, as it is written there. */
private fun clozeAround(sentence: String, vararg words: String): AnkiSentenceCloze {
    for (word in words) {
        val at = if (word.isEmpty()) -1 else sentence.indexOf(word)
        if (at >= 0) return AnkiSentenceCloze(sentence.substring(0, at), word, sentence.substring(at + word.length))
    }
    return AnkiSentenceCloze(body = sentence)
}
