package io.github.caocaochan.hanstat

import android.content.Intent
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.core.net.toUri
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.ReviewWhat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

// Review > Cards: search, filter, sort, preview, and bulk actions.
// The desktop's twin is src/desktop/views/review/cards.rs.

internal data class BrowseRow(
    val card: Long, val note: Long, val word: String, val reading: String, val meaning: String,
    val state: String, val stateName: String, val next: String, val flag: Int,
) {
    companion object {
        fun of(o: JSONObject) = BrowseRow(
            card = o.optLong("card"), note = o.optLong("note"),
            word = o.str("word"), reading = o.str("reading"), meaning = o.str("meaning"),
            state = o.str("state"), stateName = o.str("state_name"),
            next = o.str("next"), flag = o.optInt("flag"),
        )
    }
}

internal data class OfferedFilters(
    val tags: List<Pair<String, Int>> = emptyList(),
    val langs: List<Pair<String, String>> = emptyList(),
    val kinds: List<Pair<Long, String>> = emptyList(),
    val books: List<Pair<String, Int>> = emptyList(),
    val flags: List<Int> = emptyList(),
) {
    companion object {
        fun of(o: JSONObject): OfferedFilters {
            val tags = o.values("tags").filterIsInstance<JSONArray>().map { it.optString(0) to it.optInt(1) }
            val langs = o.parts("langs").map { it.str("code") to it.str("name") }
            val kinds = o.values("kinds").filterIsInstance<JSONArray>().map { it.optLong(0) to it.optString(1) }
            val books = o.values("books").filterIsInstance<JSONArray>().map { it.optString(0) to it.optInt(1) }
            val flags = o.values("flags").filterIsInstance<Number>().map { it.toInt() }
            return OfferedFilters(tags, langs, kinds, books, flags)
        }
    }
}

internal class CardLookView(val card: ShownCard, o: JSONObject) {
    val id = o.optLong("id")
    val note = o.optLong("note")
    val deck = o.optLong("deck")
    val reps = o.optInt("reps")
    val lapses = o.optInt("lapses")
    val paused = o.yes("paused")
    val flag = o.optInt("flag")
    val tags = o.texts("tags")
    val kind = (o.opt("kind") as? Number)?.toLong()
    val source = o.obj("source")?.let { CardSource(it.str("book"), it.optInt("chapter"), it.optInt("offset")) }
    val stateName = o.str("state_name")
    val added = o.optLong("added")
    val now = o.num("now")
}

internal val BROWSE_STATES = listOf(
    "new" to "New",
    "learning" to "Learning",
    "young" to "Young",
    "mature" to "Mature",
    "leech" to "Leeches",
    "paused" to "Paused",
)

internal val BROWSE_SORTS = listOf(
    "newest" to "newest first",
    "oldest" to "oldest first",
    "next" to "next first",
    "word" to "by word",
    "forgotten" to "most forgotten first",
    "weakest" to "weakest first",
)

internal val FLAG_NAMES = listOf("No flag", "Red", "Orange", "Green", "Blue", "Pink", "Turquoise", "Purple")

internal class ReviewBrowse(private val tab: ReviewTab, private val scope: CoroutineScope) {
    var text by mutableStateOf("")
    var deck by mutableStateOf<Long?>(null)
    var state by mutableStateOf<String?>(null)
    var flag by mutableStateOf<Int?>(null)
    var tag by mutableStateOf<String?>(null)
    var lang by mutableStateOf<String?>(null)
    var kind by mutableStateOf<Long?>(null)
    var book by mutableStateOf<String?>(null)
    var sort by mutableStateOf("newest")

    var cards by mutableStateOf<List<Long>>(emptyList())
        private set
    var stateCounts by mutableStateOf(List(6) { 0 })
        private set
    var deckCounts by mutableStateOf<Map<Long, Int>>(emptyMap())
        private set
    var allDecksCount by mutableIntStateOf(0)
        private set
    var offered by mutableStateOf(OfferedFilters())
        private set
    val rows = mutableStateMapOf<Long, BrowseRow>()
    private val fetching = hashSetOf<Long>()

    var selected by mutableStateOf<Set<Long>>(emptySet())
        private set
    var look by mutableStateOf<CardLookView?>(null)
        private set
    var loaded by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    private var findTurn = 0
    private var findJob: Job? = null

    val isFiltered get() = text.isNotBlank() || deck != null || state != null || flag != null || tag != null || lang != null || kind != null || book != null
    val filterCount get() = listOfNotNull(deck, state, flag, tag, lang, kind, book).size
    val sortName get() = BROWSE_SORTS.firstOrNull { it.first == sort }?.second ?: "newest first"

    fun reset() {
        findJob?.cancel()
        cards = emptyList()
        rows.clear()
        fetching.clear()
        selected = emptySet()
        look = null
        loaded = false
        loading = false
        problem = null
    }

    fun clearFilters() {
        text = ""
        deck = null
        state = null
        flag = null
        tag = null
        lang = null
        kind = null
        book = null
        refresh()
    }

    fun clearSelection() { selected = emptySet() }

    fun toggleSelected(id: Long) {
        selected = if (id in selected) selected - id else selected + id
    }

    fun toggleSelectAll() {
        selected = if (selected.size == cards.size && cards.isNotEmpty()) emptySet() else cards.toSet()
    }

    fun selectedOrdered(): List<Long> = cards.filter { it in selected }

    private fun filterJson(): String {
        val q = text.trim().lowercase()
        val titles = if (q.isEmpty()) emptyList() else tab.model.books.filter { it.title.lowercase().contains(q) }.map { it.id }
        return JSONObject().apply {
            put("text", text)
            put("titles", JSONArray(titles))
            deck?.let { put("deck", it) }
            state?.let { put("state", it) }
            flag?.let { put("flag", it) }
            tag?.let { put("tag", it) }
            lang?.let { put("lang", it) }
            kind?.let { put("kind", it) }
            book?.let { put("book", it) }
            put("sort", sort)
        }.toString()
    }

    fun refresh(reloadFilters: Boolean = !loaded, debounceMs: Long = 0L) {
        val desk = tab.desk ?: return
        val json = filterJson()
        val turn = ++findTurn
        loading = true
        findJob?.cancel()
        findJob = scope.launch {
            if (debounceMs > 0L) kotlinx.coroutines.delay(debounceMs)
            val timed = android.util.Log.isLoggable("Review", android.util.Log.DEBUG)
            val since = if (timed) System.nanoTime() else 0L
            val res = withContext(Dispatchers.IO) {
                runCatching {
                    val found = JSONObject(desk.findCards(json))
                    val ids = found.values("cards").filterIsInstance<Number>().map { it.toLong() }
                    val firstIds = ids.take(50)
                    val firstRows = if (firstIds.isEmpty()) emptyList() else {
                        val arr = JSONArray(desk.cardRows(firstIds))
                        List(arr.length()) { BrowseRow.of(arr.getJSONObject(it)) }
                    }
                    val off = if (reloadFilters) OfferedFilters.of(JSONObject(desk.offeredFilters())) else null
                    Triple(found, ids to firstRows, off)
                }
            }
            if (timed) android.util.Log.d("Review", "search (${if (text.isBlank()) "all" else "q"}): %.1f ms".format(Locale.ENGLISH, (System.nanoTime() - since) / 1e6))
            if (findTurn != turn) return@launch
            loading = false
            loaded = true
            res.onSuccess { (found, pair, off) ->
                val (ids, firstRows) = pair
                problem = null
                cards = ids
                stateCounts = found.values("states").filterIsInstance<Number>().map { it.toInt() }.let { if (it.size == 6) it else List(6) { 0 } }
                allDecksCount = found.optInt("all_decks")
                val dm = hashMapOf<Long, Int>()
                found.obj("decks")?.let { dObj ->
                    val it = dObj.keys()
                    while (it.hasNext()) {
                        val k = it.next()
                        k.toLongOrNull()?.let { id -> dm[id] = dObj.optInt(k) }
                    }
                }
                deckCounts = dm
                if (off != null) offered = off
                rows.clear()
                fetching.clear()
                for (r in firstRows) rows[r.card] = r
                val valid = ids.toHashSet()
                selected = selected.filterTo(hashSetOf()) { it in valid }
                if (look != null && look!!.id !in valid) look = null
            }.onFailure { problem = tab.said(it) }
        }
    }

    fun ensureRow(index: Int) {
        val desk = tab.desk ?: return
        val start = (index / 40) * 40
        val end = minOf(cards.size, start + 40)
        val missing = (start until end).map { cards[it] }.filter { it !in rows && it !in fetching }
        if (missing.isEmpty()) return
        fetching.addAll(missing)
        val turn = findTurn
        scope.launch {
            val fetched = withContext(Dispatchers.IO) {
                runCatching {
                    val arr = JSONArray(desk.cardRows(missing))
                    List(arr.length()) { BrowseRow.of(arr.getJSONObject(it)) }
                }.getOrNull()
            }
            if (findTurn != turn) return@launch
            fetching.removeAll(missing.toSet())
            fetched?.forEach { rows[it.card] = it }
        }
    }

    fun openLook(cardId: Long) {
        val desk = tab.desk ?: return
        scope.launch {
            val res = withContext(Dispatchers.IO) {
                runCatching {
                    desk.lookCard(cardId)?.let { CardLookView(ShownCard.of(it.card), JSONObject(it.json)) }
                }
            }
            res.onSuccess { look = it }.onFailure { tab.notice = tab.said(it) to null }
        }
    }

    fun closeLook() { look = null }

    fun applyChange(ids: List<Long>, changeJson: String, label: String, clearSel: Boolean = false) {
        if (ids.isEmpty()) return
        if (clearSel) clearSelection()
        tab.change({
            tab.notice = label to tab::undoLast
            refresh(reloadFilters = true)
            tab.syncKnownWords()
            tab.syncProgress()
            look?.let { l -> if (l.id in ids) openLook(l.id) }
        }) { it.changeCards(ids, changeJson) }
    }
}

@Composable
internal fun statePillColors(state: String): Pair<Color, Color> {
    val p = LocalYedu.current
    if (p.isEInk) return p.base to p.text
    return when (state) {
        "new" -> p.blue.copy(alpha = 0.16f) to p.blueText
        "learning" -> p.yellow.copy(alpha = 0.18f) to p.yellow
        "young" -> p.teal.copy(alpha = 0.16f) to p.teal
        "mature" -> p.green.copy(alpha = 0.16f) to p.green
        "leech" -> p.red.copy(alpha = 0.16f) to p.red
        else -> p.surface to p.muted
    }
}

@Composable
internal fun ReviewCardsPage(tab: ReviewTab) {
    val b = tab.browse
    val p = LocalYedu.current
    var showFilters by remember { mutableStateOf(false) }
    var showSort by remember { mutableStateOf(false) }
    var bulkSheet by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(tab.desk) { if (!b.loaded && !b.loading) b.refresh() }

    Column(Modifier.fillMaxSize()) {
        // Search + Filter + Sort bar
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            OutlinedTextField(
                value = b.text,
                onValueChange = { b.text = it; b.refresh(reloadFilters = false, debounceMs = 200L) },
                modifier = Modifier.weight(1f),
                singleLine = true,
                placeholder = { Text("Word, meaning, tag or book", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                leadingIcon = { Symbol(Glyph.Find, p.muted, 18) },
                trailingIcon = if (b.text.isNotEmpty()) {
                    { GlyphButton(Glyph.Close, "Clear search") { b.text = ""; b.refresh() } }
                } else null,
                shape = RoundedCornerShape(12.dp),
            )
            Box {
                GlyphButton(Glyph.Filter, "Filters") { showFilters = true }
                if (b.filterCount > 0) Box(
                    Modifier.align(Alignment.TopEnd).padding(top = 8.dp, end = 8.dp).size(8.dp).clip(CircleShape).background(p.accent),
                )
            }
            GlyphButton(Glyph.Sort, "Sort") { showSort = true }
        }

        // Active filter chips
        ActiveFilterChips(tab, b)

        // Count + sort summary row
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 4.dp),
            Arrangement.SpaceBetween, Alignment.CenterVertically,
        ) {
            val summary = if (b.selected.isNotEmpty()) "${many(b.cards.size, "card")} · ${b.selected.size} selected"
            else "${many(b.cards.size, "card")} · ${b.sortName}"
            Text(summary, color = p.muted, style = MaterialTheme.typography.bodySmall)
            if (b.selected.isNotEmpty()) {
                Text(
                    if (b.selected.size == b.cards.size) "Clear" else "Select all",
                    color = p.accentText, style = MaterialTheme.typography.labelMedium,
                    modifier = Modifier.clickable { b.toggleSelectAll() }.padding(horizontal = 6.dp, vertical = 4.dp),
                )
            } else if (b.isFiltered && b.cards.isNotEmpty()) {
                Text(
                    "Study these",
                    color = p.accentText, style = MaterialTheme.typography.labelMedium,
                    modifier = Modifier.clickable { tab.study(ReviewWhat.Cards(b.cards)) }.padding(horizontal = 6.dp, vertical = 4.dp),
                )
            }
        }

        // List body
        when {
            b.problem != null -> Column(Modifier.weight(1f).fillMaxWidth().padding(28.dp), Arrangement.spacedBy(10.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
                Symbol(Glyph.Warning, p.red, 26)
                Text("Could not load cards", style = MaterialTheme.typography.titleMedium)
                Text(b.problem.orEmpty(), color = p.muted, textAlign = TextAlign.Center)
                ReviewButton("Try again") { b.refresh() }
            }
            b.cards.isEmpty() -> Column(Modifier.weight(1f).fillMaxWidth().padding(28.dp), Arrangement.spacedBy(10.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
                Symbol(Glyph.Find, p.muted, 26)
                Text(if (b.loading) "Searching…" else "No cards match", style = MaterialTheme.typography.titleMedium)
                if (b.isFiltered) ReviewButton("Clear filters") { b.clearFilters() }
            }
            else -> PagedLazyColumn(
                modifier = Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(bottom = 16.dp),
            ) {
                itemsIndexed(b.cards, key = { _, id -> id }) { idx, id ->
                    LaunchedEffect(idx, id) { b.ensureRow(idx) }
                    val row = b.rows[id]
                    val isSel = id in b.selected
                    val selecting = b.selected.isNotEmpty()
                    CardListRow(
                        row = row, selected = isSel, selecting = selecting,
                        onClick = { if (selecting) b.toggleSelected(id) else b.openLook(id) },
                        onLongClick = { b.toggleSelected(id) },
                    )
                    HorizontalDivider(Modifier.padding(horizontal = 20.dp), color = p.border.copy(alpha = if (p.isEInk) 1f else 0.35f))
                }
            }
        }

        // Bulk action bar when cards are selected
        if (b.selected.isNotEmpty()) BulkActionBar(tab, b) { bulkSheet = it }
    }

    if (showFilters) FilterSheet(tab, b) { showFilters = false }
    if (showSort) SortSheet(b) { showSort = false }
    b.look?.let { CardLookSheet(tab, b, it) }
    bulkSheet?.let { BulkSheetDialog(tab, b, it) { bulkSheet = null } }
}

@Composable
private fun ActiveFilterChips(tab: ReviewTab, b: ReviewBrowse) {
    val p = LocalYedu.current
    val chips = buildList<Triple<String, Pair<Glyph, Color>?, () -> Unit>> {
        b.deck?.let { id -> add(Triple(tab.deckName(id).ifEmpty { "Deck" }, Glyph.Decks to p.accentText) { b.deck = null; b.refresh() }) }
        b.state?.let { s -> add(Triple(BROWSE_STATES.firstOrNull { it.first == s }?.second ?: s, null) { b.state = null; b.refresh() }) }
        b.flag?.let { f -> add(Triple("Flag: ${FLAG_NAMES.getOrElse(f) { "" }}", Glyph.Flag to flagColor(f)) { b.flag = null; b.refresh() }) }
        b.tag?.let { t -> add(Triple("Tag: $t", Glyph.Tags to p.accentText) { b.tag = null; b.refresh() }) }
        b.lang?.let { l -> add(Triple(b.offered.langs.firstOrNull { it.first == l }?.second ?: l, Glyph.Languages to p.accentText) { b.lang = null; b.refresh() }) }
        b.kind?.let { k -> add(Triple(b.offered.kinds.firstOrNull { it.first == k }?.second ?: "Card type", null) { b.kind = null; b.refresh() }) }
        b.book?.let { bk -> add(Triple(tab.bookTitle(bk), Glyph.Reader to p.accentText) { b.book = null; b.refresh() }) }
    }
    if (chips.isEmpty()) return
    ChipRow(
        Modifier.fillMaxWidth(), Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        val shape = RoundedCornerShape(18.dp)
        for ((label, iconPair, remove) in chips) {
            Row(
                Modifier.clip(shape).background(if (p.isEInk) p.base else p.accent.copy(alpha = 0.14f))
                    .border(1.dp, if (p.isEInk) p.border else p.accent.soft(0.4f), shape)
                    .clickable(onClick = remove).padding(horizontal = 10.dp, vertical = 6.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                iconPair?.let { (g, c) -> Symbol(g, c, 14) }
                Text(label, style = MaterialTheme.typography.labelMedium, color = p.text)
                Symbol(Glyph.Close, p.muted, 12)
            }
        }
        Text(
            "Clear all", color = p.accentText, style = MaterialTheme.typography.labelMedium,
            modifier = Modifier.clickable { b.clearFilters() }.padding(horizontal = 6.dp, vertical = 6.dp),
        )
    }
}

@Composable
private fun CardListRow(row: BrowseRow?, selected: Boolean, selecting: Boolean, onClick: () -> Unit, onLongClick: () -> Unit) {
    val p = LocalYedu.current
    val bg = if (selected) p.accent.copy(alpha = if (p.dark) 0.16f else 0.10f) else Color.Transparent
    Row(
        Modifier.fillMaxWidth().background(if (p.isEInk) Color.Transparent else bg).inkEdge(RectangleShape, selected).combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .padding(horizontal = 20.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        if (selecting) {
            val shape = RoundedCornerShape(5.dp)
            Box(
                Modifier.size(20.dp).clip(shape)
                    .background(if (selected) p.accent else Color.Transparent)
                    .border(2.dp, if (selected) p.accent else p.muted, shape),
                contentAlignment = Alignment.Center,
            ) { if (selected) Symbol(Glyph.Confirm, p.onAccent, 13) }
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    row?.word?.ifEmpty { "—" } ?: "…",
                    Modifier.weight(1f, false),
                    fontSize = 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (row != null && row.reading.isNotEmpty()) {
                    Text(row.reading, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (row != null && row.flag > 0) {
                    Symbol(Glyph.Flag, flagColor(row.flag), 14)
                }
            }
            if (row != null && row.meaning.isNotEmpty()) {
                Text(row.meaning, color = p.text.soft(0.78f), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (row != null) {
            val (pillBg, pillInk) = statePillColors(row.state)
            val shape = RoundedCornerShape(7.dp)
            Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(
                    row.stateName, color = pillInk, style = MaterialTheme.typography.labelSmall,
                    modifier = (if (p.isEInk) Modifier.border(1.dp, p.border, shape) else Modifier.background(pillBg, shape))
                        .padding(horizontal = 8.dp, vertical = 2.dp),
                )
                Text(row.next, color = p.muted, style = MaterialTheme.typography.labelSmall)
            }
        }
    }
}

@Composable
private fun BulkActionBar(tab: ReviewTab, b: ReviewBrowse, openSheet: (String) -> Unit) {
    val p = LocalYedu.current
    val ids = b.selectedOrdered()
    val allPaused = ids.isNotEmpty() && ids.all { b.rows[it]?.state == "paused" }
    Column(Modifier.fillMaxWidth().background(if (p.isEInk) p.base else p.mantle)) {
        HorizontalDivider(color = p.border)
        ChipRow(
            Modifier.fillMaxWidth(), Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            BulkChip(Glyph.Move, "Move") { openSheet("move") }
            BulkChip(Glyph.Tags, "Tags") { openSheet("tags") }
            BulkChip(Glyph.Flag, "Flag") { openSheet("flag") }
            BulkChip(Glyph.CardType, "Card type") { openSheet("kind") }
            BulkChip(if (allPaused) Glyph.Play else Glyph.Pause, if (allPaused) "Resume" else "Pause") {
                b.applyChange(ids, JSONObject().put("pause", !allPaused).toString(), if (allPaused) "Cards resumed" else "Cards paused")
            }
            BulkChip(Glyph.ResetCard, "Start over") { openSheet("reset") }
            BulkChip(Glyph.Export, "Export") { b.clearSelection(); tab.decks.exportCards(ids) }
            BulkChip(Glyph.Play, "Study") { b.clearSelection(); tab.study(ReviewWhat.Cards(ids)) }
            BulkChip(Glyph.Delete, "Delete", p.red) { openSheet("delete") }
            GlyphButton(Glyph.Close, "Clear selection") { b.clearSelection() }
        }
    }
}

@Composable
private fun BulkChip(glyph: Glyph, label: String, color: Color = LocalYedu.current.text, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(10.dp)
    Row(
        Modifier.heightIn(min = 38.dp).clip(shape).background(if (p.isEInk) p.base else p.surface)
            .border(1.dp, p.border, shape).clickable(onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Symbol(glyph, color, 16)
        Text(label, color = color, style = MaterialTheme.typography.labelMedium)
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun FilterSheet(tab: ReviewTab, b: ReviewBrowse, close: () -> Unit) = YeduSheet(close) {
    val p = LocalYedu.current
    val s = tab.summary
    PagedColumn(
        modifier = Modifier.fillMaxWidth(),
        inner = Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            SheetTitle("Filter cards", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            if (b.isFiltered) TextButton({ b.clearFilters(); close() }) { Text("Clear all") }
        }
        PartTitle("State")
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            BROWSE_STATES.forEachIndexed { idx, (key, name) ->
                val on = b.state == key
                val count = b.stateCounts.getOrElse(idx) { 0 }
                FilterChipPill("$name (${formatCount(count)})", on) { b.state = if (on) null else key; b.refresh() }
            }
        }
        PartTitle("Flag")
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
            for (n in 1..7) {
                val on = b.flag == n
                val color = flagColor(n)
                val shape = RoundedCornerShape(10.dp)
                Box(
                    Modifier.size(40.dp).clip(shape)
                        .background(if (on) color.tint(0.22f) else Color.Transparent)
                        .border(if (on && p.isEInk) 3.dp else 1.dp, if (on) color else p.border, shape)
                        .clickable { b.flag = if (on) null else n; b.refresh() }
                        .semantics { contentDescription = "${FLAG_NAMES[n]} flag"; selected = on },
                    contentAlignment = Alignment.Center,
                ) { Symbol(Glyph.Flag, color, 18) }
            }
        }
        if (s != null && s.decks.isNotEmpty()) {
            PartTitle("Deck")
            Column {
                FilterListRow("All decks", formatCount(b.allDecksCount), b.deck == null, 0) { b.deck = null; b.refresh() }
                for (r in s.decks) {
                    val cnt = b.deckCounts[r.id] ?: 0
                    FilterListRow(r.name, formatCount(cnt), b.deck == r.id, r.depth) { b.deck = r.id; b.refresh() }
                }
            }
        }
        if (b.offered.langs.isNotEmpty()) {
            PartTitle("Language")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((code, name) in b.offered.langs) {
                    val on = b.lang == code
                    FilterChipPill(name, on) { b.lang = if (on) null else code; b.refresh() }
                }
            }
        }
        if (b.offered.tags.isNotEmpty()) {
            PartTitle("Tags")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((t, n) in b.offered.tags.take(30)) {
                    val on = b.tag == t
                    FilterChipPill("$t ($n)", on) { b.tag = if (on) null else t; b.refresh() }
                }
            }
        }
        if (b.offered.kinds.isNotEmpty()) {
            PartTitle("Card type")
            Column {
                for ((kid, name) in b.offered.kinds) {
                    val on = b.kind == kid
                    FilterListRow(name, "", on, 0) { b.kind = if (on) null else kid; b.refresh() }
                }
            }
        }
        if (b.offered.books.isNotEmpty()) {
            PartTitle("Book")
            Column {
                for ((bid, n) in b.offered.books) {
                    val on = b.book == bid
                    FilterListRow(tab.bookTitle(bid), formatCount(n), on, 0) { b.book = if (on) null else bid; b.refresh() }
                }
            }
        }
        ReviewButton("Done", Modifier.fillMaxWidth(), main = true, onClick = close)
    }
}

@Composable
private fun FilterChipPill(label: String, on: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(10.dp)
    Text(
        label,
        color = if (!on) p.text else if (p.isEInk) p.base else p.accentText,
        style = MaterialTheme.typography.labelMedium,
        modifier = Modifier.clip(shape)
            .background(if (!on) Color.Transparent else if (p.isEInk) p.text else p.accent.copy(alpha = 0.18f))
            .border(1.dp, if (on && !p.isEInk) p.accent.soft(0.55f) else p.border, shape)
            .clickable(onClick = onClick).padding(horizontal = 12.dp, vertical = 7.dp),
    )
}

@Composable
private fun FilterListRow(label: String, right: String, on: Boolean, depth: Int, onClick: () -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick)
            .padding(start = (depth.coerceAtMost(5) * 14).dp, top = 8.dp, bottom = 8.dp),
        Arrangement.SpaceBetween, Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), color = if (on) p.accentText else p.text, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (right.isNotEmpty()) Text(right, color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SortSheet(b: ReviewBrowse, close: () -> Unit) = YeduSheet(close) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth().padding(bottom = 16.dp)) {
        SheetTitle("Sort cards", Modifier.padding(horizontal = 24.dp, vertical = 6.dp).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
        for ((key, name) in BROWSE_SORTS) {
            Row(
                Modifier.fillMaxWidth().clickable { b.sort = key; b.refresh(); close() }
                    .padding(horizontal = 24.dp).heightIn(min = 48.dp),
                Arrangement.SpaceBetween, Alignment.CenterVertically,
            ) {
                Text(name, color = if (b.sort == key) p.accentText else p.text, fontWeight = if (b.sort == key) FontWeight.SemiBold else FontWeight.Normal)
                if (b.sort == key) Symbol(Glyph.Confirm, p.accentText, 18)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CardLookSheet(tab: ReviewTab, b: ReviewBrowse, look: CardLookView) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val player = remember(look.id) { CardPlayer(context, scope) }
    DisposableEffect(player) { onDispose { player.stop() } }
    val lookup = remember(look.id) { ComicLookup(tab.model, scope) }
    var corner by remember { mutableStateOf(Offset.Zero) }
    var enlarged by remember { mutableStateOf<ShownPicture?>(null) }
    val state = remember(look.id) { CardState().apply { answered = true } }
    val marks = lookup.state.highlightRangesFor(0)
    LaunchedEffect(state, marks) {
        state.marked = lookup.chapter.paragraphs.firstOrNull()?.takeIf { marks.isNotEmpty() }?.let { it to marks }
    }
    val act = remember(look.id) {
        CardActions(
            play = { n ->
                val sound = look.card.sounds.getOrNull(n)
                val clip = sound?.let { tab.clip(look.card, it) }
                if (clip != null) {
                    player.play(listOf(clip)) { tab.notice = it to null }
                } else {
                    tab.notice = "This sound is missing" to null
                }
            },
            link = { to ->
                if (to.startsWith("https://") || to.startsWith("http://")) {
                    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, to.toUri())) }
                }
            },
            enlarge = { enlarged = it },
            entered = {},
            look = { text, at, place ->
                lookup.open(0, 0, text, at, look.card.language ?: BookLanguage.Simplified, place.translate(-corner), "")
            },
            beside = { if (lookup.state.visible) lookup.close() },
        )
    }
    var confirmReset by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    var pickKind by remember { mutableStateOf(false) }
    val addedStr = remember(look.added) {
        Instant.ofEpochMilli(look.added).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH))
    }

    YeduSheet(b::closeLook) {
        Box(Modifier.fillMaxWidth().onPlaced { corner = it.localToRoot(Offset.Zero) }) {
            PagedColumn(
                modifier = Modifier.fillMaxWidth(),
                inner = Modifier.padding(horizontal = 20.dp).padding(bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("CARD", style = kickerStyle(), color = p.accentText)
                        if (look.flag > 0) Symbol(Glyph.Flag, flagColor(look.flag), 16)
                    }
                    Row {
                        GlyphButton(Glyph.Edit, "Edit card") { b.closeLook(); tab.maker.edit(look.note) }
                        GlyphButton(Glyph.Close, "Close") { b.closeLook() }
                    }
                }
                val lookTypo = CardTypographyStore.prefs(context).resolve(CardScriptKey.of(look.card.language), tab.deckChain(look.deck))
                ReviewCardView(look.card, state, act, popup = tab.model.popupSettings, font = rememberCardFont(tab.model), typography = lookTypo)
                ThinLine()
                look.now?.let { MetaRow("Chance you know it now", "${(it * 100).toInt()}%") }
                MetaRow("Reviews · forgotten", "${look.reps} · ${look.lapses}")
                MetaRow("Added", addedStr)
                if (look.tags.isNotEmpty()) MetaRow("Tags", look.tags.joinToString(", "))
                ThinLine()
                SheetRow(Glyph.CardType, "Change card type…") { pickKind = true }
                SheetRow(if (look.paused) Glyph.Play else Glyph.Pause, if (look.paused) "Resume card" else "Pause card") {
                    b.applyChange(listOf(look.id), JSONObject().put("pause", !look.paused).toString(), if (look.paused) "Card resumed" else "Card paused")
                }
                SheetRow(Glyph.ResetCard, "Start over") { confirmReset = true }
                SheetRow(Glyph.Export, "Export card…") { b.closeLook(); tab.decks.exportCards(listOf(look.id)) }
                look.kind?.let { kid -> SheetRow(Glyph.List, "Check fields…") { b.closeLook(); tab.bringer.checkHere(kid, look.note) } }
                SheetRow(Glyph.Delete, "Delete card", p.red) { confirmDelete = true }
            }
            ComicLookupPopup(lookup, "review", "", look.card.language ?: BookLanguage.Simplified, tab.model, p)
        }
    }
    enlarged?.let { pic ->
        AlertDialog(
            onDismissRequest = { enlarged = null },
            confirmButton = { TextButton({ enlarged = null }) { Text("Close") } },
            text = {
                pic.file?.let { file ->
                    val img by cardImage(file, pic.svg, 900, false)
                    img.image?.let { bmp ->
                        Image(
                            bmp,
                            pic.name,
                            Modifier.fillMaxWidth().heightIn(max = 420.dp),
                            contentScale = ContentScale.Fit,
                        )
                    }
                }
            },
        )
    }
    if (pickKind) YeduSheet({ pickKind = false }) {
        SheetTitle("Change card type", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
        Column(Modifier.padding(bottom = 16.dp)) {
            for ((tag, label) in listOf("word" to "Word", "write" to "Writing", "sides" to "Front and back", "gaps" to "Cloze")) {
                val glyph = when (tag) {
                    "word" -> Glyph.Words
                    "write" -> Glyph.Draw
                    "gaps", "cloze" -> Glyph.MakeCloze
                    else -> Glyph.CardType
                }
                SheetRow(glyph, label) {
                    pickKind = false
                    b.applyChange(listOf(look.id), JSONObject().put("kind", tag).toString(), "Changed card type to $label")
                }
            }
        }
    }
    if (confirmReset) AlertDialog(
        { confirmReset = false },
        title = { Text("Start card over?") },
        text = { Text("The card becomes new again. Past reviews stay in your history.") },
        confirmButton = {
            TextButton({
                confirmReset = false
                b.applyChange(listOf(look.id), "\"start_over\"", "Card started over")
            }) { Text("Start over") }
        },
        dismissButton = { TextButton({ confirmReset = false }) { Text("Cancel") } },
    )
    if (confirmDelete) AlertDialog(
        { confirmDelete = false },
        title = { Text("Delete this card?") },
        text = { Text("You can undo this right away.") },
        confirmButton = {
            TextButton({
                confirmDelete = false
                b.closeLook()
                b.applyChange(listOf(look.id), "\"delete\"", "Card deleted")
            }) { Text("Delete", color = p.red) }
        },
        dismissButton = { TextButton({ confirmDelete = false }) { Text("Cancel") } },
    )
}

@Composable
private fun MetaRow(k: String, v: String) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
    Text(k, color = LocalYedu.current.muted, style = MaterialTheme.typography.bodyMedium)
    Text(v, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BulkSheetDialog(tab: ReviewTab, b: ReviewBrowse, which: String, close: () -> Unit) {
    val p = LocalYedu.current
    val ids = b.selectedOrdered()
    when (which) {
        "move" -> YeduSheet(close) {
            SheetTitle("Move ${many(ids.size, "card")} into", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
            PagedColumn(
                modifier = Modifier,
                inner = Modifier.padding(bottom = 16.dp),
            ) {
                for (r in tab.summary?.decks.orEmpty()) {
                    SheetRow(null, r.name, inset = (r.depth.coerceAtMost(6) * 14).dp) {
                        close()
                        b.applyChange(ids, JSONObject().put("move", r.id).toString(), "Moved ${many(ids.size, "card")}", clearSel = true)
                    }
                }
            }
        }
        "tags" -> {
            var input by remember { mutableStateOf("") }
            AlertDialog(
                close,
                title = { Text("Add tags") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(input, { input = it }, Modifier.fillMaxWidth(), singleLine = true, placeholder = { Text("Tags, apart by spaces") })
                        if (b.offered.tags.isNotEmpty()) {
                            Text("Or tap a tag to remove it:", color = p.muted, style = MaterialTheme.typography.bodySmall)
                            PagedColumn(
                                modifier = Modifier.heightIn(max = 160.dp),
                            ) {
                                for ((t, _) in b.offered.tags.take(20)) {
                                    TextButton({
                                        close()
                                        b.applyChange(ids, JSONObject().put("remove_tag", t).toString(), "Removed tag $t")
                                    }) { Text("Remove “$t”", color = p.red) }
                                }
                            }
                        }
                    }
                },
                confirmButton = {
                    TextButton({
                        val t = input.trim()
                        close()
                        if (t.isNotEmpty()) b.applyChange(ids, JSONObject().put("add_tags", t).toString(), "Tags updated")
                    }, enabled = input.isNotBlank()) { Text("Add") }
                },
                dismissButton = { TextButton(close) { Text("Cancel") } },
            )
        }
        "flag" -> YeduSheet(close) {
            SheetTitle("Flag ${many(ids.size, "card")}", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
            Column(Modifier.padding(bottom = 16.dp)) {
                for (n in 0..7) {
                    SheetRow(Glyph.Flag, FLAG_NAMES[n], if (n == 0) p.muted else flagColor(n)) {
                        close()
                        b.applyChange(ids, JSONObject().put("flag", n).toString(), "Flags updated")
                    }
                }
            }
        }
        "kind" -> YeduSheet(close) {
            SheetTitle("Change card type (${many(ids.size, "card")})", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
            Column(Modifier.padding(bottom = 16.dp)) {
                for ((tag, label) in listOf("word" to "Word", "write" to "Writing", "sides" to "Front and back", "gaps" to "Cloze")) {
                    val glyph = when (tag) {
                        "word" -> Glyph.Words
                        "write" -> Glyph.Draw
                        "gaps", "cloze" -> Glyph.MakeCloze
                        else -> Glyph.CardType
                    }
                    SheetRow(glyph, label) {
                        close()
                        b.applyChange(ids, JSONObject().put("kind", tag).toString(), "Changed card type to $label", clearSel = true)
                    }
                }
            }
        }
        "reset" -> AlertDialog(
            close,
            title = { Text("Start ${many(ids.size, "card")} over?") },
            text = { Text("Selected cards become new again. Past reviews stay in your history.") },
            confirmButton = {
                TextButton({
                    close()
                    b.applyChange(ids, "\"start_over\"", "Started over ${many(ids.size, "card")}", clearSel = true)
                }) { Text("Start over") }
            },
            dismissButton = { TextButton(close) { Text("Cancel") } },
        )
        "delete" -> AlertDialog(
            close,
            title = { Text("Delete ${many(ids.size, "card")}?") },
            text = { Text("You can undo this right away.") },
            confirmButton = {
                TextButton({
                    close()
                    b.applyChange(ids, "\"delete\"", "Deleted ${many(ids.size, "card")}", clearSel = true)
                }) { Text("Delete", color = p.red) }
            },
            dismissButton = { TextButton(close) { Text("Cancel") } },
        )
    }
}
