package io.github.caocaochan.hanstat

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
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
    val p = LocalYedu.current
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
    var filtersOpen by rememberSaveable { mutableStateOf(false) }
    var sort by rememberSaveable { mutableStateOf(NamesListSort.Recent) }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var detail by remember { mutableStateOf<SavedWordEntry?>(null) }
    var note by rememberSaveable { mutableStateOf("") }
    var status by remember { mutableStateOf<String?>(null) }
    var revision by remember { mutableIntStateOf(0) }
    val entries by produceState(emptyList<SavedWordEntry>(), model.savedWordsVersion, revision) {
        value = withContext(Dispatchers.IO) { model.savedWordsStore.list() }
    }
    val activeExtraFilters = listOf(book, from, through).count { it.isNotBlank() }
    val showFilters = filtersOpen || activeExtraFilters > 0
    val shown = remember(entries, query, book, from, through, language, sort) {
        val filtered = entries.filter { e ->
            val date = e.fields["saved_at"].orEmpty().take(10)
            e.fields["language"] == language.dictCode &&
                (query.isBlank() || e.word.contains(query, true) || e.fields.values.any { it.contains(query, true) }) &&
                (book.isBlank() || e.bookId == book || e.fields["book"].orEmpty().contains(book, true)) &&
                (from.isBlank() || date >= from) &&
                (through.isBlank() || (date.isNotEmpty() && date <= through))
        }
        when (sort) {
            NamesListSort.Recent -> filtered
            NamesListSort.Alpha -> filtered.sortedWith(compareBy<SavedWordEntry>({ it.word.lowercase() }, { it.word }))
        }
    }
    val activeSelection = selected.intersect(shown.map { it.word }.toSet())
    val allShownSelected = shown.isNotEmpty() && activeSelection.size == shown.size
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
    PagedLazyColumn(
        modifier = Modifier.fillMaxSize().minding(visit),
        contentPadding = PaddingValues(
            horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
            vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 16.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 6.dp else 10.dp),
    ) {
        item(key = "saved-header") {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "Saved words (${formatCount(shown.size)})",
                        Modifier.weight(1f),
                        style = MaterialTheme.typography.titleMedium,
                    )
                    if (shown.isNotEmpty()) {
                        OutlinedButton(onClick = { exportEntries = shown; exporter.launch("saved-words.csv") }) {
                            Symbol(Glyph.Export, p.accentText, 16)
                            Spacer(Modifier.width(6.dp))
                            Text("Export CSV")
                        }
                    }
                }
                AnalysisSearch("Search words, readings, context or definitions", query, { query = it })
                ChipRow(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    FilterChip(
                        showFilters,
                        { filtersOpen = !showFilters },
                        {
                            Text(
                                if (activeExtraFilters > 0) "Filters ($activeExtraFilters)" else "Filters",
                                maxLines = 1,
                            )
                        },
                    )
                    NamesListSort.entries.forEach { option ->
                        FilterChip(
                            sort == option,
                            { sort = option },
                            { Text(option.label, maxLines = 1) },
                        )
                    }
                    if (shown.isNotEmpty()) {
                        FilterChip(
                            allShownSelected,
                            {
                                selected = if (allShownSelected) {
                                    selected - shown.map { it.word }.toSet()
                                } else {
                                    selected + shown.map { it.word }
                                }
                            },
                            { Text(if (allShownSelected) "Unselect all" else "Select shown", maxLines = 1) },
                        )
                    }
                }
                if (showFilters) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(p.mantle)
                            .border(1.dp, p.border, RoundedCornerShape(12.dp))
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OutlinedTextField(book, { book = it }, label = { Text("Book title or ID") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(from, { from = it }, label = { Text("From YYYY-MM-DD") }, singleLine = true, modifier = Modifier.weight(1f))
                            OutlinedTextField(through, { through = it }, label = { Text("Through YYYY-MM-DD") }, singleLine = true, modifier = Modifier.weight(1f))
                        }
                        if (activeExtraFilters > 0) {
                            TextButton(onClick = { book = ""; from = ""; through = ""; filtersOpen = false }) {
                                Text("Reset filters")
                            }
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
                            val toDelete = activeSelection.toList()
                            scope.launch {
                                withContext(Dispatchers.IO) {
                                    toDelete.forEach {
                                        if (model.savedWordsStore.deleteWord(it)) model.history.event("remove", language.dictCode, it)
                                    }
                                }
                                selected = selected - activeSelection
                                model.notifySavedWordsChanged()
                                revision++
                            }
                        }) { Text("Delete (${activeSelection.size})", color = p.red) }
                        TextButton(onClick = { selected = emptySet() }) { Text("Clear") }
                    }
                }
                status?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
            }
        }
        if (shown.isEmpty()) {
            item(key = "saved-empty") {
                Text(
                    if (query.isBlank() && activeExtraFilters == 0) {
                        "No saved words yet. Bookmark words in the Reader lookup popup to collect them here."
                    } else {
                        "No saved words match the current filters."
                    },
                    color = p.muted,
                )
            }
        } else {
            items(shown, key = { it.word }) { e ->
                val reading = (e.fields["reading"] ?: e.fields["pronunciation"]).orEmpty().trim()
                val bookTitle = e.fields["book"].orEmpty().trim()
                val savedDate = e.fields["saved_at"].orEmpty().trim().take(10)
                val subtitle = listOf(reading, bookTitle, savedDate).filter { it.isNotEmpty() }.joinToString(" · ")
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable { detail = e; note = e.fields["custom_definition"].orEmpty() }
                        .padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(
                        e.word in selected,
                        { selected = if (it) selected + e.word else selected - e.word },
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            e.word,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (subtitle.isNotEmpty()) {
                            Text(
                                subtitle,
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    Symbol(Glyph.Next, p.muted, 14)
                }
                HorizontalDivider(color = p.border)
            }
        }
    }
    detail?.let { entry ->
        val lookupCount by produceState(0, entry.word, language) {
            value = withContext(Dispatchers.IO) { model.savedWordLookupCount(entry.word, language) }
        }
        AlertDialog(onDismissRequest = { detail = null }, title = { Text(entry.word) },
            text = { PagedColumn(
                modifier = Modifier.minding(visit),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (lookupCount > 0) {
                    Text("Looked up ${lookupCount}×", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
                entry.fields.forEach { (key, value) ->
                    val trimmed = value.trim()
                    if (trimmed.isNotEmpty() && key != "language" && key != "headword") {
                        Text(
                            when (key) {
                                "saved_at" -> "Saved"
                                "custom_definition" -> "Note"
                                else -> key.replace('_', ' ').replaceFirstChar { it.uppercase() }
                            },
                            style = MaterialTheme.typography.labelMedium,
                            color = p.muted,
                        )
                        Text(trimmed)
                    }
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
                } }) { Text("Delete word", color = p.red) }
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
