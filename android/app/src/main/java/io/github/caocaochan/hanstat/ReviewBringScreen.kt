package io.github.caocaochan.hanstat

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.reviewRoles
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONArray

// Bringing cards from Anki and from tables, step by step. The desktop's twin is src/desktop/views/review/import.rs.

/** The keys and names of what a field can hold. */
internal val fieldRoles: List<Pair<String, String>> by lazy {
    val all = JSONArray(reviewRoles())
    List(all.length()) { all.getJSONObject(it).let { o -> o.str("key") to o.str("name") } }
}

private val OWN = listOf("word" to "Word", "write" to "Writing", "sides" to "Front and back", "gaps" to "Cloze")

@Composable
internal fun CardBringScreen(tab: ReviewTab, b: CardBringer) {
    when (b.page ?: return) {
        BringPage.Source -> Source(tab, b)
        BringPage.Reading -> ReviewPageFrame("Import cards", null, b::back) {
            Text("Reading ${b.reading}…", color = LocalYedu.current.muted)
        }
        BringPage.Choose -> Choose(b)
        BringPage.Fields -> Fields(tab, b)
        BringPage.Table -> Table(tab, b)
        BringPage.Run -> Run(b)
        BringPage.Look -> Look(b)
    }
}

// ---------------------------------------------------------------- source

@Composable
private fun Source(tab: ReviewTab, b: CardBringer) {
    var rows by remember { mutableStateOf(false) }
    var how by remember { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? -> uri?.let { b.take(it, rows) } }
    // File apps know no type for .apkg, and few one for .tsv.
    fun open(table: Boolean) {
        rows = table
        runCatching { picker.launch(arrayOf("*/*")) }.onFailure { tab.notice = "No Android file picker is available." to null }
    }
    ReviewPageFrame("Import cards", null, b::back) {
        Said(b.said)
        PreferenceGroupCard {
            SourceRow(Glyph.Flashcard, "AnkiDroid", "In AnkiDroid: Export, with dates and media, then choose the file here", "How") { how = true }
            ThinLine()
            SourceRow(Glyph.Folder, "A file from Anki", ".apkg or .colpkg", "Open…") { open(false) }
            ThinLine()
            SourceRow(Glyph.Table, "A table", ".csv, .tsv or .txt from any other app", "Open…") { open(true) }
        }
        Text("Nothing is changed until you have chosen what to import.", color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
    }
    if (how) AlertDialog(
        { how = false }, title = { Text("From AnkiDroid") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                for ((i, step) in listOf(
                    "Open the menu of AnkiDroid’s deck list and choose Export.",
                    "Choose the whole collection or one deck. Switch on scheduling and media.",
                    "Save the file, or share it with 夜读.",
                    "If you saved it: come back here, and open it with “A file from Anki”.",
                ).withIndex()) Text("${i + 1}. $step")
                Text("AnkiDroid keeps its cards. Studying in both apps counts apart from then on.", color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = { TextButton({ how = false; open(false) }) { Text("Open the file…") } },
        dismissButton = { TextButton({ how = false }) { Text("Close") } },
    )
}

@Composable
private fun SourceRow(glyph: Glyph, title: String, about: String, go: String, act: () -> Unit) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().clickable(onClick = act).padding(horizontal = 14.dp, vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Symbol(glyph, p.accentText, 22)
        Column(Modifier.weight(1f)) {
            Text(title, color = p.text, style = MaterialTheme.typography.titleSmall)
            Text(about, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        ReviewButton(go, onClick = act)
    }
}

// ---------------------------------------------------------------- choose

@Composable
private fun Choose(b: CardBringer) {
    val v = b.packView ?: return
    val t = b.totals
    val none = t == null || t.cards == 0
    ReviewPageFrame("Import from Anki", v.from, b::back, bottom = {
        Text(if (none) "Choose a deck." else "A backup of your 夜读 cards is made first.", color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
        BottomButton("Import ${many(t?.cards ?: 0, "card")}", Glyph.Import, enabled = !none && !b.busy, act = b::begin)
    }) {
        Said(b.said)
        PartTitle("Decks")
        PreferenceGroupCard {
            v.decks.forEachIndexed { i, d -> DeckTick(d.name, d.depth, many(d.cards, "card"), d.id in b.chosen, i > 0) { b.toggle(d.id) } }
        }
        Column {
            OptionSwitch("Keep schedule and history", "${t?.reviews ?: "0 reviews"}. Off: all cards start as new.", b.schedule) { b.schedule = it }
            OptionSwitch("Pictures and audio", t?.media, b.media) { b.media = it }
        }
        PartTitle("Card styles")
        PreferenceGroupCard {
            v.kinds.forEachIndexed { i, k ->
                if (i > 0) ThinLine()
                KindRow(k, k.known || k.cloze || k.kind in b.checked) { b.checkKind(k) }
            }
        }
        InfoBox(Glyph.Theme, "Cards are shown in your 夜读 theme. The original styling is kept only for exporting back to Anki.")
    }
}

@Composable
private fun KindRow(k: NoteFields, fine: Boolean, act: () -> Unit) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().clickable(onClick = act).heightIn(min = 58.dp).padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(k.name, color = p.text, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(k.about, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        StatusBadge(if (fine) "Recognised" else "Check fields", accent = if (fine) p.green else p.yellow)
        Symbol(Glyph.Next, p.muted, 15)
    }
}

// ---------------------------------------------------------------- fields

@Composable
private fun ColumnScope.Halves(preview: Boolean, set: (Boolean) -> Unit) =
    YeduSegmentedControl(listOf(false, true), preview, { if (it) "Preview" else "Fields" }, set)

@Composable
private fun Fields(tab: ReviewTab, b: CardBringer) {
    val c = b.check ?: return
    val k = c.of
    val p = LocalYedu.current
    var preview by remember(c) { mutableStateOf(k.cloze) }
    ReviewPageFrame(k.name, k.about, b::back, action = { BarButton("Done", act = b::useFields) }) {
        Said(b.said)
        Halves(preview) { preview = it }
        if (preview) return@ReviewPageFrame CardPreview(tab, k.notes, k.first, c.roles) { b.previewFields(it, c.roles) }
        if (k.cloze) return@ReviewPageFrame Text("These cards have a cloze. They ask as they do in Anki, so there is nothing to choose.", color = p.muted)
        Text("夜读 guessed these. Change any that are wrong.", color = p.text, style = MaterialTheme.typography.bodyMedium)
        k.fields.forEachIndexed { i, (name, example) ->
            FieldChoice(name, example, fieldRoles.map { it.second }, fieldRoles.indexOfFirst { it.first == c.roles.getOrNull(i) }.takeIf { it >= 0 }, "Not shown") { at ->
                c.roles = c.roles.toMutableList().also { it[i] = fieldRoles[at].first }
            }
        }
        if (c.roles != k.guess) EditLink(Glyph.Refresh, "Use the guess again") { c.roles = k.guess }
        val clipboard = androidx.compose.ui.platform.LocalClipboard.current
        val scope = rememberCoroutineScope()
        EditLink(Glyph.Export, "Report field names (copies names only, no card content)") {
            val report = buildString {
                appendLine("Card type: ${k.name}")
                k.fields.forEachIndexed { idx, (name, _) ->
                    val guessRole = k.guess.getOrNull(idx) ?: "none"
                    val chosenRole = c.roles.getOrNull(idx) ?: "none"
                    appendLine("- $name: guessed=$guessRole, chosen=$chosenRole")
                }
            }
            scope.launch {
                clipboard.setClipEntry(androidx.compose.ui.platform.ClipEntry(android.content.ClipData.newPlainText("Field names", report)))
                tab.notice = "Field names copied (no card content)" to null
            }
        }
    }
}

/** A card as it will be, one note after the other. [key]: what makes it look another way. */
@Composable
private fun CardPreview(tab: ReviewTab, total: Int, first: Int, key: Any?, load: suspend (Int) -> ShownCard?) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val player = remember { CardPlayer(context, scope) }
    DisposableEffect(Unit) { onDispose { player.stop() } }
    var at by remember { mutableIntStateOf(first.coerceIn(0, (total - 1).coerceAtLeast(0))) }
    var answered by remember { mutableStateOf(true) }
    var card by remember { mutableStateOf<ShownCard?>(null) }
    var wrong by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(at, key) {
        player.stop()
        try {
            card = load(at)
            wrong = null
        } catch (e: CancellationException) { throw e } catch (e: Exception) { wrong = tab.said(e) }
    }
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        YeduSegmentedControl(listOf(false, true), answered, { if (it) "Answer" else "Question" }, { answered = it }, Modifier.weight(1f))
        GlyphButton(Glyph.Previous, "Previous note", enabled = at > 0) { at-- }
        Text("${formatCount(at + 1)} / ${formatCount(total)}", color = p.muted, style = MaterialTheme.typography.bodySmall)
        GlyphButton(Glyph.Next, "Next note", enabled = at + 1 < total) { at++ }
    }
    Said(wrong)
    val shape = RoundedCornerShape(18.dp)
    card?.let { c ->
        val state = remember(c, answered) { CardState(answered) }
        val act = remember(c) { CardActions(play = { n -> c.sounds.getOrNull(n)?.let { tab.clip(c, it) }?.let { clip -> player.play(listOf(clip)) { tab.notice = it to null } } }) }
        Box(Modifier.fillMaxWidth().clip(shape).background(p.base).border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.6f), shape)) {
            ReviewCardView(c, state, act, popup = tab.model.popupSettings, font = rememberCardFont(tab.model))
        }
    }
}

// ----------------------------------------------------------------- table

@Composable
private fun Table(tab: ReviewTab, b: CardBringer) {
    val v = b.tableView ?: return
    val p = LocalYedu.current
    var preview by remember { mutableStateOf(false) }
    ReviewPageFrame(v.name, v.about, b::back, bottom = {
        Text(v.leftOut.ifEmpty { "A backup of your 夜读 cards is made first." }, color = p.muted, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
        BottomButton("Import ${many(v.good, "card")}", Glyph.Import, enabled = v.good > 0 && !b.busy, act = b::begin)
    }) {
        Said(b.said)
        Halves(preview) { preview = it }
        if (preview) return@ReviewPageFrame CardPreview(tab, v.rows, 0, v) { b.previewRow(it) }
        Column {
            OptionBelow("Kind of card") {
                YeduSegmentedControl(OWN.indices.toList(), OWN.indexOfFirst { it.first == v.own }, { OWN[it].second }, { n -> b.shape { it.setOwn(OWN[n].first) } })
            }
            OptionRow("Deck") {
                val names = listOf("New deck “${v.deckName}”") + v.decks.map { it.second }
                PickOne("Deck", names, v.deck?.let { d -> v.decks.indexOfFirst { it.first == d } + 1 } ?: 0, "", Modifier.weight(1.4f)) { n ->
                    val to = v.decks.getOrNull(n - 1)?.first
                    b.shape { it.setDeck(to) }
                }
            }
            OptionSwitch("First row is a heading", null, v.head) { on -> b.shape { it.setHead(on) } }
        }
        PartTitle("Columns")
        v.columns.forEachIndexed { i, c -> FieldChoice(c.name, c.example, v.places, c.to, "Not used") { to -> b.shape { it.setColumn(i.toUInt(), to.toUInt()) } } }
    }
}

// ------------------------------------------------------------------- run

@Composable
private fun Run(b: CardBringer) {
    val r = b.run
    val p = LocalYedu.current
    val title = if (r?.export == true) "Export to Anki" else if (r?.running == true) "Import from Anki" else "Import cards"
    when {
        r == null -> ReviewPageFrame(title, null, b::close) { Text("One moment…", color = p.muted) }
        r.running -> ReviewPageFrame(if (b.tableView != null) "Import a table" else title, null, b::close) {
            Text(r.title, color = p.text, style = MaterialTheme.typography.headlineSmall)
            if (r.text.isNotEmpty()) Text(r.text, color = p.text, style = MaterialTheme.typography.bodyLarge)
            LinearProgressIndicator({ r.part }, Modifier.fillMaxWidth(), color = if (p.isEInk) p.text else p.accent, trackColor = if (p.isEInk) p.surface else p.border.copy(alpha = 0.6f), drawStopIndicator = {})
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Text(r.counted, color = p.muted, style = MaterialTheme.typography.bodySmall)
                Text(r.left, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            for (s in r.steps) Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                val done = s.state == "done"
                Symbol(
                    when {
                        done -> Glyph.Complete
                        s.state == "now" -> Glyph.InProgress
                        else -> Glyph.Pending
                    },
                    if (p.isEInk) p.text else if (done) p.green else if (s.state == "now") p.accentText else p.muted,
                    20,
                )
                Text(s.text, color = if (s.state == "later") p.muted else p.text)
            }
            InfoBox(Glyph.Info, "You can keep reading. The ${if (r.export) "export" else "import"} goes on in the background.")
            ReviewButton(r.stop, Modifier.fillMaxWidth(), Glyph.Stop, onClick = b::stop)
        }
        r.state == "failed" -> ReviewPageFrame(title, null, b::close, bottom = { BottomButton("Close", main = false, act = b::close) }) {
            Text(if (r.export) "The export failed" else "The import failed", color = p.text, style = MaterialTheme.typography.headlineSmall)
            Said(r.error)
            if (!r.export) Text("Your cards are as they were before.", color = p.muted)
        }
        else -> ReviewPageFrame(title, null, b::close, bottom = {
            if (r.waiting > 0 && !r.undone && !r.export) BottomButton("Start review", Glyph.Play, enabled = !b.busy, act = b::study)
            BottomButton("Close", main = false, act = b::close)
        }) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(r.title, color = p.text, style = MaterialTheme.typography.headlineSmall)
                if (r.text.isNotEmpty()) Text(r.text, color = p.text)
            }
            Said(b.said)
            if (r.rows.isNotEmpty()) PreferenceGroupCard {
                r.rows.forEachIndexed { i, row ->
                    if (i > 0) ThinLine()
                    ReportRow(row) { b.look(row) }
                }
            }
            if (b.busy) Text("One moment…", color = p.muted)
            else if (r.canUndo) EditLink(Glyph.Undo, "Undo import", b::undo)
        }
    }
}

@Composable
private fun ReportRow(row: RunRow, look: () -> Unit) {
    val p = LocalYedu.current
    val glyph = when (row.sign) {
        "added" -> Glyph.Complete
        "updated" -> Glyph.Refresh
        "kept" -> Glyph.Edit
        "missing" -> Glyph.Picture
        else -> Glyph.Warning
    }
    val more = row.items.isNotEmpty()
    Row(
        Modifier.fillMaxWidth().then(if (more) Modifier.clickable(onClickLabel = "Look", onClick = look) else Modifier).heightIn(min = 58.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Symbol(glyph, if (p.isEInk) p.text else if (row.sign == "added") p.green else p.muted, 21)
        Column(Modifier.weight(1f)) {
            Text(row.title, color = p.text, style = MaterialTheme.typography.titleSmall)
            if (row.detail.isNotEmpty()) Text(row.detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        if (more) {
            Text("Look", color = p.accentText, style = MaterialTheme.typography.labelLarge)
            Symbol(Glyph.Next, p.accentText, 13)
        }
    }
}

/** What is behind a row of the report. */
@Composable
private fun Look(b: CardBringer) {
    val row = b.look ?: return
    val p = LocalYedu.current
    val all = row.items.mapNotNull { it.guid }
    ReviewPageFrame(row.title, row.detail, b::back, bottom = if (all.size < 2) null else ({ BottomButton("Use Anki’s for all", main = false, enabled = !b.busy) { b.useTheirs(all) } })) {
        Said(b.said)
        PreferenceGroupCard {
            row.items.forEachIndexed { i, item ->
                if (i > 0) ThinLine()
                Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(item.title, color = p.text, style = MaterialTheme.typography.titleSmall)
                        if (item.detail.isNotEmpty()) Text(item.detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    if (item.guid != null) ReviewButton("Use Anki’s", enabled = !b.busy) { b.useTheirs(listOf(item.guid)) }
                }
            }
        }
        if (row.more > 0) Text("and ${formatCount(row.more)} more", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}
