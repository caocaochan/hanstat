package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.ReviewWhat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

// Choose cards, Welcome back (after a break), and Leeches ("This one won't stick").
// Desktop twins: views/review/choose.rs, catchup.rs, study.rs (leech_sheet).

internal class ChoicesView(o: JSONObject) {
    val day = o.optInt("day")
    val forgotten = o.values("forgotten").filterIsInstance<Number>().map { it.toLong() }
    val books = o.values("books").filterIsInstance<JSONArray>().map { it.optString(0) to it.optInt(1) }
    val ahead = o.values("ahead").filterIsInstance<Number>().map { it.toLong() }
    val newLeft = o.optInt("new_left")
    val pace = o.num("pace")?.toInt()
    fun minutes(cards: Int): Int? = pace?.let { ((it.toLong() * cards + 59_999) / 60_000).coerceAtLeast(1).toInt() }
}

internal enum class ChooseOption { Forgotten, Book, Ahead, MoreNew, CardsPage }

internal class ReviewChoose(private val tab: ReviewTab, private val scope: CoroutineScope) {
    var open by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var choices by mutableStateOf<ChoicesView?>(null)
        private set
    var pick by mutableStateOf(ChooseOption.Forgotten)
    var bookIdx by mutableIntStateOf(0)
    var moreNew by mutableIntStateOf(10)
    var countAnswers by mutableStateOf(true)

    val effectiveCount get() = pick == ChooseOption.MoreNew || countAnswers

    fun show() {
        val desk = tab.desk ?: return
        open = true
        loading = true
        problem = null
        choices = null
        countAnswers = true
        bookIdx = 0
        scope.launch {
            val res = withContext(Dispatchers.IO) { runCatching { ChoicesView(JSONObject(desk.choices())) } }
            loading = false
            res.onSuccess { c ->
                choices = c
                pick = when {
                    c.forgotten.isNotEmpty() -> ChooseOption.Forgotten
                    c.books.isNotEmpty() -> ChooseOption.Book
                    c.ahead.isNotEmpty() -> ChooseOption.Ahead
                    c.newLeft > 0 -> ChooseOption.MoreNew
                    else -> ChooseOption.CardsPage
                }
                moreNew = minOf(10, c.newLeft.coerceAtLeast(1))
            }.onFailure { problem = tab.said(it) }
        }
    }

    fun close() { open = false }

    fun start() {
        val c = choices ?: return
        val count = effectiveCount
        val make: (List<Long>) -> ReviewWhat = { ids -> if (count) ReviewWhat.Cards(ids) else ReviewWhat.Practice(ids) }
        close()
        when (pick) {
            ChooseOption.Forgotten -> if (c.forgotten.isNotEmpty()) tab.study(make(c.forgotten))
            ChooseOption.Book -> {
                val bid = c.books.getOrNull(bookIdx)?.first ?: return
                val desk = tab.desk ?: return
                scope.launch {
                    val ids = withContext(Dispatchers.IO) { runCatching { desk.cardsOfBook(bid) } }
                    ids.onSuccess { list ->
                        if (list.isNotEmpty()) tab.study(make(list))
                        else tab.notice = "No cards from that book" to null
                    }.onFailure { tab.notice = tab.said(it) to null }
                }
            }
            ChooseOption.Ahead -> if (c.ahead.isNotEmpty()) {
                tab.study(if (count) ReviewWhat.Ahead else ReviewWhat.Practice(c.ahead))
            }
            ChooseOption.MoreNew -> {
                val n = minOf(moreNew, c.newLeft)
                if (n > 0) tab.change({ tab.study(ReviewWhat.All) }) { it.moreNew(c.day, n.toUInt()) }
            }
            ChooseOption.CardsPage -> {
                val b = tab.browse
                val ids = when {
                    b.selected.isNotEmpty() -> b.selectedOrdered()
                    b.isFiltered -> b.cards
                    else -> emptyList()
                }
                if (ids.isNotEmpty()) tab.study(make(ids))
                else {
                    tab.page = ReviewPage.Cards
                    b.refresh()
                    tab.notice = "Filter or select cards, then tap Study" to null
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ChooseCardsSheet(tab: ReviewTab) {
    val ch = tab.choose
    if (!ch.open) return
    val p = LocalYedu.current
    val c = ch.choices
    val dailyNew = tab.summary?.rules?.optInt("new", 10) ?: 10
    val cardsPageCount = when {
        tab.browse.selected.isNotEmpty() -> tab.browse.selected.size
        tab.browse.isFiltered -> tab.browse.cards.size
        else -> 0
    }

    YeduSheet(ch::close) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp),
            Arrangement.spacedBy(10.dp),
        ) {
            Text("Choose cards", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            when {
                ch.loading -> Text("Checking your cards…", color = p.muted, modifier = Modifier.padding(vertical = 20.dp))
                ch.problem != null -> Text(ch.problem.orEmpty(), color = p.red)
                c != null -> {
                    val fN = c.forgotten.size
                    RadioCardRow(
                        Glyph.Undo, "Forgotten lately",
                        if (fN == 0) "none forgotten in the last 7 days" else "${many(fN, "card")} you got wrong in the last 7 days",
                        ch.pick == ChooseOption.Forgotten, fN > 0,
                    ) { ch.pick = ChooseOption.Forgotten }

                    val bookSub = c.books.getOrNull(ch.bookIdx)?.let { (bid, n) -> "${tab.bookTitle(bid)}, ${many(n, "card")}" } ?: "no cards linked to a book yet"
                    RadioCardRow(
                        Glyph.Reader, "From one book", bookSub,
                        ch.pick == ChooseOption.Book, c.books.isNotEmpty(),
                    ) { ch.pick = ChooseOption.Book }
                    if (ch.pick == ChooseOption.Book && c.books.size > 1) {
                        PickOne("Book", c.books.map { (bid, n) -> "${tab.bookTitle(bid)} (${many(n, "card")})" }, ch.bookIdx, "", Modifier.fillMaxWidth()) { ch.bookIdx = it }
                    }

                    val aN = c.ahead.size
                    RadioCardRow(
                        Glyph.Time, "Get ahead",
                        if (aN == 0) "no cards coming up yet" else "${many(aN, "card")} nearly due; free up tomorrow",
                        ch.pick == ChooseOption.Ahead, aN > 0,
                    ) { ch.pick = ChooseOption.Ahead }

                    RadioCardRow(
                        Glyph.Add, "More new cards",
                        if (c.newLeft == 0) "no new cards left" else "on top of today's $dailyNew",
                        ch.pick == ChooseOption.MoreNew, c.newLeft > 0,
                    ) { ch.pick = ChooseOption.MoreNew }
                    if (ch.pick == ChooseOption.MoreNew && c.newLeft > 0) {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                            Text("How many", color = p.muted)
                            NumberStepper("More new cards", "${ch.moreNew}", ch.moreNew > 1, ch.moreNew < c.newLeft) { by ->
                                ch.moreNew = (ch.moreNew + by * 5).coerceIn(1, c.newLeft)
                            }
                        }
                    }

                    RadioCardRow(
                        Glyph.Tags, "By tag, state or search",
                        if (cardsPageCount > 0) "${many(cardsPageCount, "card")} from the Cards page" else "any set from the Cards page",
                        ch.pick == ChooseOption.CardsPage, true,
                    ) { ch.pick = ChooseOption.CardsPage }

                    val locked = ch.pick == ChooseOption.MoreNew
                    OptionRow(
                        "Count these answers",
                        if (locked) "New cards always count" else "Off: practise only, dates stay as they are",
                        Modifier.alpha(if (locked) 0.6f else 1f),
                    ) {
                        val onToggle: ((Boolean) -> Unit)? = if (locked) null else { v -> ch.countAnswers = v }
                        YeduSwitch(ch.effectiveCount, onToggle)
                    }

                    val count = when (ch.pick) {
                        ChooseOption.Forgotten -> fN
                        ChooseOption.Book -> c.books.getOrNull(ch.bookIdx)?.second ?: 0
                        ChooseOption.Ahead -> aN
                        ChooseOption.MoreNew -> minOf(ch.moreNew, c.newLeft)
                        ChooseOption.CardsPage -> cardsPageCount
                    }
                    val footer = when {
                        ch.pick == ChooseOption.CardsPage && cardsPageCount == 0 -> "Opens the Cards page"
                        count == 0 -> "No cards to study"
                        else -> c.minutes(count)?.let { "${many(count, "card")}, about ${lasting(it)}" } ?: many(count, "card")
                    }
                    Text(footer, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    val goLabel = if (ch.pick == ChooseOption.CardsPage && cardsPageCount == 0) "Open Cards" else "Start"
                    val canStart = count > 0 || ch.pick == ChooseOption.CardsPage
                    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                        ReviewButton("Cancel", Modifier.weight(1f), onClick = ch::close)
                        ReviewButton(goLabel, Modifier.weight(1f), main = true, enabled = canStart, onClick = ch::start)
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun CatchUpSheet(tab: ReviewTab) {
    val o = tab.catchUpOffer ?: return
    val p = LocalYedu.current
    var way by remember(o) { mutableStateOf("spread") }

    YeduSheet(tab::dismissCatchUp) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp),
            Arrangement.spacedBy(10.dp),
        ) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { MascotPicture(88.dp) }
            Text("Welcome back", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            Text("${many(o.waiting, "card")} are waiting. You don't have to do them all today.", color = p.muted)

            RadioCardRow(
                Glyph.Schedule, "Spread them over ${many(o.days, "day")}",
                "about ${formatCount(o.aDay)} a day, the most urgent first",
                way == "spread", true,
            ) { way = "spread" }

            RadioCardRow(
                Glyph.Backlog, "Do them all now",
                o.minutes?.let { "about ${lastingShort(it)}" } ?: "everything waiting today",
                way == "all", true,
            ) { way = "all" }

            RadioCardRow(
                Glyph.UntilTomorrow, "Only today's most urgent ${formatCount(o.urgent)}",
                "the rest moves one day on",
                way == "urgent", true,
            ) { way = "urgent" }

            Text("No new cards until you have caught up.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            ReviewButton("Start", Modifier.fillMaxWidth(), main = true) { tab.confirmCatchUp(way) }
            ReviewButton("Not now", Modifier.fillMaxWidth()) { tab.dismissCatchUp() }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LeechSheet(round: ReviewRound, leech: CardLeech) {
    val p = LocalYedu.current
    val word = leech.word.ifEmpty { "this card" }
    YeduSheet(round::leechSeen) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp),
            Arrangement.spacedBy(10.dp),
        ) {
            Text("This one won't stick", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            Text("You forgot $word ${leech.forgotten} times. Another way in may help:", color = p.muted)
            if (leech.moreSentences > 0) {
                val sub = if (leech.moreSentences == 1) "1 more in your books" else "${leech.moreSentences} more in your books"
                LeechActionRow(Glyph.Reader, "Show another sentence", sub) { round.showAnotherSentence() }
            }
            LeechActionRow(Glyph.Picture, "Add a picture or your own hint", null) { round.editLeech(leech.note) }
            LeechActionRow(Glyph.Draw, "Practise writing it", "stroke order and freehand pad") { round.practiceWritingLeech(leech.word) }
            LeechActionRow(Glyph.Pause, "Pause this card", "find it under Leeches") { round.pauseLeech() }
            ReviewButton("Keep going", Modifier.fillMaxWidth().padding(top = 4.dp), main = true) { round.leechSeen() }
        }
    }
}

@Composable
private fun LeechActionRow(glyph: Glyph, title: String, sub: String?, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth().clip(shape).background(if (p.isEInk) p.base else p.surface)
            .border(1.dp, p.border, shape).clickable(onClick = onClick).padding(horizontal = 14.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Symbol(glyph, p.accentText, 20)
        Column(Modifier.weight(1f)) {
            Text(title, fontWeight = FontWeight.Medium)
            if (sub != null) Text(sub, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Symbol(Glyph.Next, p.muted, 16)
    }
}

@Composable
private fun RadioCardRow(glyph: Glyph?, title: String, sub: String, selected: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    val bg = when {
        !selected -> if (p.isEInk) p.base else p.surface
        p.isEInk -> p.base
        else -> p.accent.copy(alpha = if (p.dark) 0.16f else 0.10f)
    }
    val border = if (selected) (if (p.isEInk) p.text else p.accent.copy(alpha = 0.6f)) else p.border
    Row(
        Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.45f).clip(shape).background(bg)
            .border(if (selected && p.isEInk) 2.dp else 1.dp, border, shape)
            .then(if (enabled) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        if (glyph != null) Symbol(glyph, if (selected) p.accentText else p.muted, 20)
        Column(Modifier.weight(1f)) {
            Text(title, fontWeight = FontWeight.Medium)
            Text(sub, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Box(
            Modifier.size(20.dp).clip(CircleShape)
                .border(2.dp, if (selected) p.accent else p.muted, CircleShape)
                .background(if (selected) p.accent else Color.Transparent),
            contentAlignment = Alignment.Center,
        ) {
            if (selected) Box(Modifier.size(7.dp).clip(CircleShape).background(p.onAccent))
        }
    }
}
