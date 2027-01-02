package io.github.caocaochan.hanstat

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

// A deck's options, and the export to Anki. The desktop's twin is src/desktop/views/review/deck.rs.

internal val ORDERS = listOf("book" to "By book first", "added" to "As added", "random" to "Shuffled")
private val SIDES = listOf("word" to "Word", "both" to "Word + sentence", "sentence" to "Sentence", "audio" to "Audio")

internal class ExportDeck(val id: Long, val parent: Long?, val name: String, val depth: Int, val cards: Int, val own: Int)

internal enum class DeckPage { Options, Export }

internal class DeckPages(private val tab: ReviewTab, private val scope: CoroutineScope) {
    var page by mutableStateOf<DeckPage?>(null)
        private set
    private var first = DeckPage.Options
    var id = 0L
        private set
    /** `options::DeckView` of `crates/review`. */
    var deck by mutableStateOf<JSONObject?>(null)
        private set
    private var writes = 0

    var rows by mutableStateOf<List<ExportDeck>>(emptyList())
        private set
    var chosen by mutableStateOf(emptySet<Long>())
        private set
    var onlyCards by mutableStateOf<List<Long>?>(null)
        private set
    var schedule by mutableStateOf(true)
    var media by mutableStateOf(true)
    var older by mutableStateOf(false)
    var whole by mutableStateOf(false)
    /** How large the pictures and sounds are. */
    var size by mutableStateOf("")
        private set
    private var measuring: Job? = null

    val everything get() = onlyCards == null && rows.all { it.id in chosen }
    val cards get() = onlyCards?.size ?: rows.filter { it.id in chosen }.sumOf { it.own }
    /** What the file is called. */
    val file: String get() {
        if (onlyCards != null) return "夜读-cards.apkg"
        val tops = rows.filter { it.id in chosen && it.parent !in chosen }
        val name = tops.singleOrNull()?.name ?: "夜读"
        return name.map { if (it in "\\/:*?\"<>|") '_' else it }.joinToString("") + if (whole) ".colpkg" else ".apkg"
    }

    fun open(id: Long, page: DeckPage) {
        val desk = tab.desk ?: return
        this.id = id
        first = page
        deck = null
        onlyCards = null
        if (page == DeckPage.Export) return export()
        this.page = page
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { JSONObject(desk.deck(id)) } }
                .onSuccess { if (this@DeckPages.id == id) deck = it }.onFailure { close(); tab.notice = tab.said(it) to null }
        }
    }

    fun exportCards(selected: List<Long>) {
        if (selected.isEmpty() || tab.desk == null) return
        first = DeckPage.Export
        deck = null
        rows = emptyList()
        chosen = emptySet()
        onlyCards = selected
        schedule = true
        media = true
        older = false
        whole = false
        page = DeckPage.Export
        measure()
    }

    fun close() { page = null; deck = null; rows = emptyList(); onlyCards = null }
    fun back() { if (page == first) close() else page = first }

    /** Shows the change at once, and writes it. */
    fun change(what: String, value: Any?) {
        val now = deck ?: return
        val given = value ?: JSONObject.NULL
        deck = JSONObject(now.toString()).put(what, given)
        val (of, text) = id to if (given is String) JSONObject.quote(given) else given.toString()
        writes++
        tab.change({
            writes--
            if (what == "known" || what == "lang") {
                tab.syncKnownWords()
                tab.syncProgress()
            }
        }) { desk ->
            val read = runCatching { JSONObject(desk.changeDeck(of, what, text)) }
            scope.launch {
                // What is still to be written is shown already.
                read.onSuccess { if (writes == 0 && id == of && deck != null) deck = it }.onFailure { tab.notice = tab.said(it) to null }
            }
        }
    }

    fun export() {
        val desk = tab.desk ?: return
        schedule = true
        media = true
        older = false
        whole = false
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { JSONArray(desk.exportDecks()) } }.onSuccess { all ->
                rows = List(all.length()) { all.getJSONObject(it) }.map {
                    ExportDeck(it.optLong("id"), (it.opt("parent") as? Number)?.toLong(), it.str("name"), it.optInt("depth"), it.optInt("cards"), it.optInt("own"))
                }
                chosen = inside(id)
                page = DeckPage.Export
                measure()
            }.onFailure { tab.notice = tab.said(it) to null }
        }
    }

    private fun inside(of: Long): Set<Long> {
        val out = hashSetOf(of)
        // Each one comes after the one it is in.
        for (r in rows) if (r.parent in out) out += r.id
        return out
    }

    fun toggle(deck: Long) {
        chosen = if (deck in chosen) chosen - inside(deck) else chosen + inside(deck)
        // A deck isn't whole without what is inside it.
        whole = whole && everything
        measure()
    }

    private fun measure() {
        val desk = tab.desk ?: return
        val only = onlyCards
        val decks = chosen.toList()
        measuring?.cancel()
        measuring = scope.launch {
            val read = withContext(Dispatchers.IO) {
                runCatching { if (only != null) desk.mediaSizeCards(only) else desk.mediaSize(decks) }
            }
            size = read.getOrDefault("")
        }
    }

    fun send(to: Uri) {
        val only = onlyCards
        if (only != null) tab.bringer.exportCards(to, file, only, schedule, media, older)
        else tab.bringer.export(to, file, if (whole) null else chosen.toList(), schedule, media, older)
        close()
    }
}

@Composable
internal fun DeckScreen(tab: ReviewTab, d: DeckPages) {
    when (d.page ?: return) {
        DeckPage.Options -> Options(tab, d)
        DeckPage.Export -> Export(tab, d)
    }
}

/** A slider from 70 to 97 percent. Written where it stops. */
@Composable
internal fun RememberSlider(now: Double, moved: (Int) -> Unit, set: (Double) -> Unit) {
    var at by remember(now) { mutableFloatStateOf((now * 100).toFloat().coerceIn(70f, 97f)) }
    YeduSlider(
        at, { at = it; moved(it.roundToInt()) }, Modifier.fillMaxWidth().semantics { contentDescription = "Remember ${at.roundToInt()} percent of cards" },
        valueRange = 70f..97f, onValueChangeFinished = { if (at.roundToInt() != (now * 100).roundToInt()) set(at.roundToInt() / 100.0) },
    )
}

@Composable
private fun Options(tab: ReviewTab, d: DeckPages) {
    val o = d.deck
    if (o == null) return ReviewPageFrame("Deck", null, d::back) {}
    val language = o.opt("lang") as? String
    val visCodes = LocalVisibleLangCodes.current
    val languages = remember(visCodes, language, tab.summary) {
        val extra = buildList {
            language?.let(::add)
            tab.summary?.decks?.forEach { row -> row.lang?.let(::add) }
        }
        listOf<String?>(null) + visibleLanguageCodes(visCodes, extra)
    }
    fun named(code: String?) = BookLanguage.entries.firstOrNull { it != BookLanguage.Traditional && it.dictCode == code }?.groupLabel ?: "Not set"
    val paused = o.yes("paused")
    var deleting by remember { mutableStateOf(false) }
    val about = listOfNotNull(many(o.optInt("cards"), "card"), language?.let(::named), "paused".takeIf { paused }).joinToString(" · ")
    ReviewPageFrame(o.str("name"), about, d::back) {
        Column {
            val new = o.optInt("new")
            OptionRow("New cards per day", "default: ${o.optInt("new_usual")}, all decks together") {
                NumberField("New cards per day", { d.deck?.optInt("new") ?: new }) { d.change("new", it) }
            }
            val (order, usual) = o.str("order") to o.str("order_usual")
            OptionRow("Order of new cards", if (order == usual) null else "default: ${ORDERS.firstOrNull { it.first == usual }?.second?.lowercase()}") {
                PickOne("Order of new cards", ORDERS.map { it.second }, ORDERS.indexOfFirst { it.first == order }, "", Modifier.weight(1f)) { d.change("order", ORDERS[it].first) }
            }
            val (keep, same) = o.optDouble("retention") to o.optDouble("retention_usual")
            var shown by remember(keep) { mutableStateOf((keep * 100).roundToInt()) }
            val all = "${(same * 100).roundToInt()}%"
            OptionBelow("Remember $shown%", if (keep == same) "as in all decks: $all" else "default: $all") { RememberSlider(keep, { shown = it }) { d.change("retention", it) } }
            val side = o.opt("ask") as? String
            OptionBelow("Question side", if (side == null) "default: as the cards are made" else "tap it again: as the cards are made") {
                // Two rows: four names don't fit beside each other on a phone.
                for (half in SIDES.chunked(2)) YeduSegmentedControl(half.map { it.first }, side.orEmpty(), { s -> half.first { it.first == s }.second }, { d.change("ask", if (it == side) null else it) })
            }
            OptionSwitch("Sibling cards on different days", null, o.yes("apart")) { d.change("apart", it) }
            OptionSwitch("Counts as known words", "same rules as Anki cards", o.yes("known")) { d.change("known", it) }
            val context = androidx.compose.ui.platform.LocalContext.current
            val typoPrefs = CardTypographyStore.prefs(context)
            val dCount = typoPrefs.deckOverrideCount(d.id)
            val deckScript = CardScriptKey.fromTag(language)
            OptionRow(
                "Card fonts & sizes",
                if (dCount > 0) "${many(dCount, "override")} for this deck (on this device)"
                else "inheriting ${deckScript.label} defaults (on this device)",
            ) {
                ReviewButton("Customize…", glyph = Glyph.Type) {
                    tab.typographyEditor = deckScript to d.id
                }
            }
            OptionRow("Language") {
                PickOne("Language", languages.map(::named), languages.indexOf(language).coerceAtLeast(0), "", Modifier.weight(1f)) { d.change("lang", languages[it]) }
            }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            ReviewButton("Export…", Modifier.weight(1f), Glyph.Export) { d.export() }
            ReviewButton(if (paused) "Resume deck" else "Pause deck", Modifier.weight(1f), if (paused) Glyph.Play else Glyph.Pause) {
                tab.change({ d.open(d.id, DeckPage.Options) }) { it.pauseDeck(d.id, !paused) }
            }
        }
        SheetRow(Glyph.Delete, "Delete deck…", LocalYedu.current.red) { deleting = true }
    }
    if (deleting) DeleteDeck(tab, d.id, o.str("name"), o.optInt("cards"), { deleting = false }) { d.close() }
}

@Composable
internal fun DeleteDeck(tab: ReviewTab, id: Long, name: String, cards: Int, close: () -> Unit, gone: () -> Unit = {}) = AlertDialog(
    close, title = { Text("Delete “$name”?") }, text = { Text("Everything inside it goes too: ${many(cards, "card")}.") },
    confirmButton = {
        TextButton({ close(); gone(); tab.change({ tab.notice = "Deleted “$name”" to tab::undoLast }) { it.deleteDeck(id) } }) { Text("Delete", color = LocalYedu.current.red) }
    },
    dismissButton = { TextButton(close) { Text("Cancel") } },
)

@Composable
private fun Export(tab: ReviewTab, d: DeckPages) {
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri -> uri?.let(d::send) }
    ReviewPageFrame("Export to Anki", null, d::back, bottom = {
        BottomButton("Export ${many(d.cards, "card")}", Glyph.Export, enabled = d.cards > 0 && !tab.bringer.importing) {
            runCatching { saver.launch(d.file) }.onFailure { tab.notice = "No Android file picker is available." to null }
        }
    }) {
        PartTitle("What")
        PreferenceGroupCard {
            val only = d.onlyCards
            if (only != null) DeckTick("Selected cards", 0, many(only.size, "card"), true, false) {}
            else d.rows.forEachIndexed { i, r -> DeckTick(r.name, r.depth, many(r.cards, "card"), r.id in d.chosen, i > 0) { d.toggle(r.id) } }
        }
        Column {
            OptionSwitch("Review history", "so Anki knows when each card is due", d.schedule) { d.schedule = it }
            OptionSwitch("Pictures and audio", d.size, d.media) { d.media = it }
            OptionSwitch("For Anki older than 2.1.50", "larger file", d.older) { d.older = it }
            if (d.everything) OptionSwitch("Replace the whole collection in Anki", "a .colpkg file: Anki then has these cards and no others", d.whole) { d.whole = it }
        }
        InfoBox(
            Glyph.Info,
            if (d.whole) "Opening this file in Anki removes everything Anki has now, and puts these cards with their dates and history in its place."
            else "Anki adds new cards with their dates. For cards it already has, it takes your text but keeps its own dates and reviews. To take everything back to Anki, choose all decks and replace the whole collection.",
        )
        InfoBox(Glyph.Info, "Anki works out its own memory figures from the history. Dates can differ a little.")
    }
}
