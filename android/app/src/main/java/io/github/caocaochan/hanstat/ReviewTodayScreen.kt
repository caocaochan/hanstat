package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.ReviewWhat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.max
import kotlinx.coroutines.delay

// Review > Today: what waits, the decks, and the days. The desktop's twin is src/desktop/views/review/today.rs.

/** `1 card`, `1,284 cards`. */
internal fun many(n: Int, one: String) = "${formatCount(n)} $one${if (n == 1) "" else "s"}"

/** `9 minutes`, `16 hours`. */
internal fun lasting(minutes: Int) = if (minutes < 120) many(minutes, "minute") else many((minutes + 30) / 60, "hour")

/** `9 min`, `16 h`. */
internal fun lastingShort(minutes: Int) = if (minutes < 120) "$minutes min" else "${(minutes + 30) / 60} h"

/** `Thursday, 10 December`. */
internal fun reviewDate(day: Int): String {
    val d = LocalDate.ofEpochDay(day.toLong())
    return d.format(DateTimeFormatter.ofPattern(if (d.year == LocalDate.now().year) "EEEE, d MMMM" else "EEEE, d MMMM yyyy", Locale.ENGLISH))
}

internal fun reviewClock(ms: Long): String = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("HH:mm"))

/** When there is something to do again. */
internal fun nextTime(s: ReviewSummary): String? = when {
    s.nextAt != null -> "The next card comes back at ${reviewClock(s.nextAt)}."
    s.nextIn == 1 -> "Tomorrow: ${many(s.tomorrow.coerceAtLeast(1), "card")}${s.tomorrowMinutes?.let { ", about ${lasting(it)}" }.orEmpty()}."
    s.nextIn != null -> "The next cards come on ${reviewDate(s.day + s.nextIn)}."
    else -> null
}

internal class AnswerLook(val name: String, val color: Color)

@Composable
internal fun answerLook(rating: Int): AnswerLook? {
    val p = LocalYedu.current
    return when (rating) {
        1 -> AnswerLook("Again", p.red)
        2 -> AnswerLook("Hard", p.peach)
        3 -> AnswerLook("Good", p.green)
        4 -> AnswerLook("Easy", p.blueText)
        else -> null
    }
}

@Composable
internal fun RatingPill(rating: Int) {
    val p = LocalYedu.current
    val look = answerLook(rating) ?: return
    val shape = RoundedCornerShape(7.dp)
    Text(
        look.name, color = if (p.isEInk) p.text else look.color, style = MaterialTheme.typography.labelMedium,
        modifier = (if (p.isEInk) Modifier.border(1.dp, p.border, shape) else Modifier.background(look.color.copy(alpha = 0.16f), shape)).padding(horizontal = 8.dp, vertical = 3.dp),
    )
}

@Composable
internal fun ReviewButton(label: String, modifier: Modifier = Modifier, glyph: Glyph? = null, main: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val p = LocalYedu.current
    val back = if (main) p.accent else if (p.isEInk) p.base else p.surface
    val ink = if (main) p.onAccent else p.text
    Button(
        onClick, modifier.heightIn(min = 48.dp), enabled, shape = RoundedCornerShape(14.dp),
        colors = ButtonDefaults.buttonColors(back, ink, back.copy(alpha = 0.5f), ink.copy(alpha = 0.6f)),
        border = if (p.isEInk) androidx.compose.foundation.BorderStroke(1.5.dp, p.border) else null,
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp),
    ) {
        if (glyph != null) {
            Symbol(glyph, ink, 18)
            Spacer(Modifier.size(8.dp))
        }
        Text(label, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The tab without a round. [settings]: the button of Settings, when it has no place in the bar below. */
@Composable
internal fun ReviewScreen(tab: ReviewTab, settings: (() -> Unit)?, modifier: Modifier = Modifier) {
    val pick = tab.bringer::ask
    val summary = tab.summary
    val day = tab.day
    if (day != null) {
        BackHandler { tab.day = null }
        return OneDay(tab, day, modifier)
    }
    LaunchedEffect(Unit) { tab.open() }
    val empty = summary?.cards == 0
    Column(modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = 6.dp, bottom = 4.dp).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Review", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
            if (summary != null && !empty) {
                if (tab.bringer.importing) Importing(pick) else GlyphButton(Glyph.Import, "Import cards", onClick = pick)
                GlyphButton(Glyph.AddCard, "New card") { tab.maker.new() }
            }
            if (settings != null) GlyphButton(Glyph.Settings, "Settings", onClick = settings)
        }
        when {
            summary == null -> Waiting(tab)
            empty -> FirstVisit(tab, pick)
            else -> {
                Pages(tab)
                when (tab.page) {
                    ReviewPage.Today -> Today(tab, summary)
                    ReviewPage.Cards -> ReviewCardsPage(tab)
                    ReviewPage.Statistics -> ReviewStatsPage(tab)
                }
            }
        }
    }
    ChooseCardsSheet(tab)
    CatchUpSheet(tab)
}

@Composable
private fun Importing(look: () -> Unit) = Box(Modifier.size(48.dp).clip(RoundedCornerShape(24.dp)).clickable(onClick = look).semantics { contentDescription = "Importing. Show how far it is" }, contentAlignment = Alignment.Center) {
    if (BuildConfig.EREADER_BUILD) Symbol(Glyph.Duration, LocalYedu.current.text) else CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
}

@Composable
private fun Waiting(tab: ReviewTab) {
    val p = LocalYedu.current
    val why = tab.problem
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { delay(500); slow = true }
    Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (why != null) {
            Symbol(Glyph.Warning, p.red, 28)
            Text("Your cards could not be opened", style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
            Text(why, color = p.muted, textAlign = TextAlign.Center)
            ReviewButton("Try again") { tab.open(); tab.refresh() }
        } else if (slow) Text("Opening your cards…", color = p.muted)
    }
}

@Composable
private fun NotYet(glyph: Glyph, title: String, text: String) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.spacedBy(10.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Symbol(glyph, p.muted, 28)
        Text(title, style = MaterialTheme.typography.titleMedium)
        Text(text, color = p.muted, textAlign = TextAlign.Center, modifier = Modifier.widthIn(max = 420.dp))
    }
}

@Composable
private fun Pages(tab: ReviewTab) {
    val p = LocalYedu.current
    ChipRow(Modifier.fillMaxWidth(), Modifier.padding(horizontal = 20.dp, vertical = 6.dp), Arrangement.spacedBy(8.dp)) {
        for (page in ReviewPage.entries) {
            val on = tab.page == page
            val shape = RoundedCornerShape(10.dp)
            Row(
                Modifier.heightIn(min = 36.dp).clip(shape)
                    .background(if (!on) Color.Transparent else if (p.isEInk) p.text else p.accent.copy(alpha = 0.18f))
                    .border(if (p.isEInk) 1.5.dp else 1.dp, if (on && !p.isEInk) p.accent.soft(0.5f) else p.border, shape)
                    .clickable {
                        tab.page = page
                        if (page == ReviewPage.Cards && !tab.browse.loaded) tab.browse.refresh()
                        if (page == ReviewPage.Statistics && tab.stats.stats == null) tab.stats.refresh()
                    }.semantics { selected = on }.padding(horizontal = 14.dp, vertical = 7.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                val ink = if (!on) p.text else if (p.isEInk) p.base else p.accentText
                if (on && !p.isEInk) Symbol(Glyph.Confirm, ink, 16)
                Text(page.title, color = ink, style = MaterialTheme.typography.labelLarge)
            }
        }
    }
}

@Composable
private fun FirstVisit(tab: ReviewTab, pick: () -> Unit) {
    val p = LocalYedu.current
    val back = if (p.isEInk) p.base else p.mantle
    PagedColumn(
        modifier = Modifier.fillMaxSize(),
        inner = Modifier.padding(horizontal = 20.dp, vertical = 28.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        MascotPicture(132.dp)
        Text("Remember the words you read", Modifier.padding(top = 10.dp), style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
        Text("A few minutes a day. 夜读 shows each card just before you would forget it.", color = p.muted, textAlign = TextAlign.Center, modifier = Modifier.widthIn(max = 420.dp))
        Column(Modifier.padding(top = 6.dp).widthIn(max = 440.dp), Arrangement.spacedBy(12.dp)) {
            ReviewButton(if (tab.bringer.importing) "Importing…" else "Import Anki decks", Modifier.fillMaxWidth(), Glyph.Import, main = true, onClick = pick)
            for ((label, glyph, act) in listOf(Triple("Start from a book", Glyph.Reader, tab.prepare::openFromHero), Triple("New card", Glyph.AddCard, tab.maker::new))) {
                val shape = RoundedCornerShape(14.dp)
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(shape).background(back).border(if (p.isEInk) 1.5.dp else 1.dp, p.border, shape).clickable { act() }.padding(12.dp),
                    Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
                ) {
                    Symbol(glyph, p.text, 18)
                    Text(label, style = MaterialTheme.typography.labelLarge)
                }
            }
        }
        Text("Your cards stay on your own devices.", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

// ---------------------------------------------------------------- today

@Composable
private fun Today(tab: ReviewTab, s: ReviewSummary) {
    val p = LocalYedu.current
    PagedColumn(
        modifier = Modifier.fillMaxSize(),
        inner = Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        YeduCard(contentPadding = PaddingValues(16.dp)) { WhatWaits(tab, s) }
        if (!p.isEInk) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            val time = if (s.tookMs > 0) ((s.tookMs + 30_000) / 60_000).coerceAtLeast(1).toInt() else 0
            Fact(Glyph.Streak, many(s.streak, "day"), "Streak: ${many(s.streak, "day")}, best ${many(s.best, "day")}")
            s.remembered?.let { Fact(Glyph.Accuracy, "%.1f%%".format(Locale.ENGLISH, it * 100), "%.1f%% remembered this month".format(Locale.ENGLISH, it * 100)) }
            Fact(Glyph.Time, lastingShort(time), "Time today: ${lasting(time)}")
        }
        Decks(tab, s)
        if (!p.isEInk) Activity(tab, s)
    }
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.Fact(glyph: Glyph, text: String, said: String) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.weight(1f).heightIn(min = 38.dp).border(1.dp, p.border.soft(0.7f), shape).semantics(mergeDescendants = true) { contentDescription = said }.padding(horizontal = 8.dp, vertical = 8.dp),
        Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        Symbol(glyph, p.text, 16)
        FitText(text, MaterialTheme.typography.labelLarge, color = p.text)
    }
}

@Composable
private fun ColumnScope.WhatWaits(tab: ReviewTab, s: ReviewSummary) {
    val p = LocalYedu.current
    val all = s.counts.all
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
            Text(if (all > 0) many(all, "card") else if (s.nextAt != null) "Done for now" else "Done for today", fontSize = 28.sp, lineHeight = 34.sp, fontWeight = FontWeight.SemiBold)
            val line = if (all == 0) nextTime(s) else s.minutes?.let { "About ${lasting(it)}" }
            if (line != null) Text(line, color = p.text.copy(alpha = if (p.isEInk) 1f else 0.85f))
            if (all > 0) {
                if (p.isEInk) Text("${s.counts.new} new · ${s.counts.learning} learning · ${s.counts.repeats} repeat")
                else FlowRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    Number(s.counts.new, "new", p.blueText)
                    Number(s.counts.learning, "learning", p.yellow)
                    Number(s.counts.repeats, "repeat", p.green)
                }
                if (s.catchingUp) {
                    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                        Text("No new cards while catching up.", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        Text(
                            "Bring them back", color = p.accentText, style = MaterialTheme.typography.labelMedium,
                            modifier = Modifier.clickable { tab.newCardsAgain() }.padding(vertical = 2.dp),
                        )
                    }
                } else if (s.behind) Text("New cards wait until fewer repeats are left.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            } else if (s.catchingUp) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Text("No new cards while catching up.", color = p.muted, style = MaterialTheme.typography.bodySmall)
                    Text(
                        "Bring them back", color = p.accentText, style = MaterialTheme.typography.labelMedium,
                        modifier = Modifier.clickable { tab.newCardsAgain() }.padding(vertical = 2.dp),
                    )
                }
            }
        }
        MascotPicture(104.dp)
    }
    if (all > 0) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            ReviewButton("Start review", Modifier.weight(1f), if (p.isEInk) null else Glyph.Play, main = true) { tab.study(ReviewWhat.All) }
            ReviewButton("Choose cards", glyph = Glyph.Filter) { tab.choose.show() }
        }
    } else {
        if (s.nextAt != null || s.nextIn != null) ReviewButton("Get ahead", Modifier.fillMaxWidth(), Glyph.Time) { tab.study(ReviewWhat.Ahead) }
        if (s.newLeft > 0) ReviewButton("10 more new cards", Modifier.fillMaxWidth(), Glyph.Add) { tab.moreNew() }
        ReviewButton("Choose cards", Modifier.fillMaxWidth(), Glyph.Filter) { tab.choose.show() }
    }
}

@Composable
private fun Number(n: Int, what: String, color: Color) = Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
    Text(formatCount(n), Modifier.alignByBaseline(), color = color, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
    Text(what, Modifier.alignByBaseline(), color = LocalYedu.current.text.soft(0.85f), fontSize = 14.sp)
}

// ---------------------------------------------------------------- decks

private enum class DeckAsk { Menu, PlusLang, Rename, Move, Delete }

@Composable
private fun Decks(tab: ReviewTab, s: ReviewSummary) {
    val p = LocalYedu.current
    var asked by remember { mutableStateOf<Pair<DeckRow, DeckAsk>?>(null) }
    Row(Modifier.fillMaxWidth().padding(top = 6.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text("Decks", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
        if (!p.isEInk) Text("new · learning · repeat", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
    PreferenceGroupCard {
        s.shown.forEachIndexed { i, r ->
            if (i > 0) HorizontalDivider(thickness = 1.dp, color = if (p.isEInk) p.border else p.border.soft(0.5f))
            Deck(tab, r) { asked = r to DeckAsk.Menu }
        }
    }
    val (row, ask) = asked ?: return
    val close = { asked = null }
    when (ask) {
        DeckAsk.Menu -> DeckMenu(tab, row, close) { asked = row to it }
        DeckAsk.PlusLang -> DeckPlusLang(tab, row, close)
        DeckAsk.Rename -> Rename(row, close) { name -> close(); tab.change { it.renameDeck(row.id, name) } }
        DeckAsk.Move -> Move(s, row, close) { to -> close(); tab.change { it.moveDeck(row.id, to) } }
        DeckAsk.Delete -> DeleteDeck(tab, row.id, row.name, row.cards, close)
    }
}

@Composable
private fun Deck(tab: ReviewTab, r: DeckRow, menu: () -> Unit) {
    val p = LocalYedu.current
    val quiet = r.paused || r.counts.all == 0
    val about = many(r.cards, "card") + if (r.paused) " · paused" else if (quiet && r.cards > 0) " · done for today" else ""
    val fade = if (quiet && !p.isEInk) 0.62f else 1f
    Row(
        Modifier.fillMaxWidth().combinedClickable(
            onClickLabel = if (quiet) "More" else "Start", onLongClickLabel = "More", onLongClick = menu,
        ) { if (quiet) menu() else tab.study(ReviewWhat.Deck(r.id)) }
            .padding(start = (14 + 16 * r.depth.coerceAtMost(6)).dp, end = 14.dp).heightIn(min = 56.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(vertical = 9.dp).alpha(fade), Arrangement.spacedBy(1.dp)) {
            Text(r.name, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(about, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        if (r.inside) GlyphButton(if (r.open) Glyph.Collapse else Glyph.Expand, if (r.open) "Hide the decks inside ${r.name}" else "Show the decks inside ${r.name}") {
            tab.change { it.foldDeck(r.id, !r.open) }
        }
        if (p.isEInk) {
            if (r.paused) Text("–") else if (quiet) Symbol(Glyph.Confirm, p.text, 16) else Text(formatCount(r.counts.all), fontWeight = FontWeight.SemiBold)
        } else Row(Modifier.alpha(fade).semantics(mergeDescendants = true) { contentDescription = "${r.counts.new} new, ${r.counts.learning} learning, ${r.counts.repeats} to repeat" }) {
            for ((n, color) in listOf(r.counts.new to p.blueText, r.counts.learning to p.yellow, r.counts.repeats to p.green))
                Text(formatCount(n), Modifier.widthIn(min = with(LocalDensity.current) { 32.sp.toDp() }), color = color, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center, maxLines = 1)
        }
    }
}

private fun resolveDeckLang(decks: List<DeckRow>, r: DeckRow): String? {
    if (r.lang != null) return r.lang
    var cur = r.parent
    repeat(20) {
        val parent = decks.firstOrNull { it.id == cur } ?: return null
        if (parent.lang != null) return parent.lang
        cur = parent.parent
    }
    return null
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DeckMenu(tab: ReviewTab, r: DeckRow, close: () -> Unit, ask: (DeckAsk) -> Unit) = YeduSheet(close) {
    val s = tab.summary
    val deckLang = s?.let { resolveDeckLang(it.decks, r) }
    val langObj = deckLang?.let { code -> BookLanguage.entries.firstOrNull { it != BookLanguage.Traditional && it.dictCode == code } }
    SheetTitle(r.name, Modifier.padding(horizontal = 24.dp, vertical = 4.dp), style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
    PagedColumn(
        modifier = Modifier,
        inner = Modifier.padding(bottom = 16.dp),
    ) {
        if (langObj != null) {
            val isTarget = s.plusDeck(langObj.dictCode) == r.id
            SheetRow(
                if (isTarget) Glyph.Confirm else Glyph.Add,
                "Use for new ${langObj.groupLabel} cards (+)",
            ) {
                close()
                tab.setPlusDeck(
                    langObj.dictCode,
                    if (isTarget) null else r.id,
                    if (isTarget) "New ${langObj.groupLabel} cards will use the default deck"
                    else "New ${langObj.groupLabel} cards (+) will go to “${r.name}”",
                )
            }
        } else {
            SheetRow(Glyph.Add, "Use for new cards (+)…") { ask(DeckAsk.PlusLang) }
        }
        SheetRow(Glyph.Edit, "Rename") { ask(DeckAsk.Rename) }
        SheetRow(Glyph.Move, "Move…") { ask(DeckAsk.Move) }
        SheetRow(if (r.paused) Glyph.Play else Glyph.Pause, if (r.paused) "Resume" else "Pause") { close(); tab.change { it.pauseDeck(r.id, !r.paused) } }
        SheetRow(Glyph.Settings, "Options…") { close(); tab.decks.open(r.id, DeckPage.Options) }
        SheetRow(Glyph.Export, "Export…") { close(); tab.decks.open(r.id, DeckPage.Export) }
        SheetRow(Glyph.Delete, "Delete…", LocalYedu.current.red) { ask(DeckAsk.Delete) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DeckPlusLang(tab: ReviewTab, r: DeckRow, close: () -> Unit) = YeduSheet(close) {
    val s = tab.summary
    val visCodes = LocalVisibleLangCodes.current
    val plusLangs = remember(visCodes, s, r.id) {
        val extra = buildList {
            s?.decks?.forEach { d -> d.lang?.let(::add) }
            BookLanguage.languageGroups.forEach { l -> if (s?.plusDeck(l.dictCode) == r.id) add(l.dictCode) }
        }
        visibleBookLanguages(visCodes, extra, BookLanguage.languageGroups)
    }
    SheetTitle("Use “${r.name}” for new cards (+)", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
    Column(Modifier.padding(bottom = 16.dp)) {
        for (lang in plusLangs) {
            val on = s?.plusDeck(lang.dictCode) == r.id
            SheetRow(if (on) Glyph.Confirm else null, lang.groupLabel) {
                close()
                tab.setPlusDeck(
                    lang.dictCode,
                    if (on) null else r.id,
                    if (on) "New ${lang.groupLabel} cards will use the default deck"
                    else "New ${lang.groupLabel} cards (+) will go to “${r.name}”",
                )
            }
        }
    }
}

@Composable
internal fun SheetRow(
    glyph: Glyph?,
    label: String,
    color: Color = LocalYedu.current.text,
    inset: Dp = 0.dp,
    trailing: (@Composable () -> Unit)? = null,
    onClick: () -> Unit,
) = Row(
    Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 24.dp).padding(start = inset).heightIn(min = 52.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    if (glyph != null) Symbol(glyph, color, 20)
    Text(label, Modifier.weight(1f), color = color, style = MaterialTheme.typography.bodyLarge)
    trailing?.invoke()
}

@Composable
private fun Rename(r: DeckRow, close: () -> Unit, save: (String) -> Unit) {
    var name by remember { mutableStateOf(TextFieldValue(r.name, TextRange(0, r.name.length))) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        close, title = { Text("Rename deck") },
        text = { OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth().focusRequester(focus), singleLine = true) },
        confirmButton = { TextButton({ save(name.text.trim()) }, enabled = name.text.isNotBlank()) { Text("Rename") } },
        dismissButton = { TextButton(close) { Text("Cancel") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Move(s: ReviewSummary, r: DeckRow, close: () -> Unit, to: (Long?) -> Unit) = YeduSheet(close) {
    SheetTitle("Move “${r.name}” into", Modifier.padding(horizontal = 24.dp, vertical = 4.dp), style = MaterialTheme.typography.titleMedium)
    // Not into itself, or anything inside it.
    val inside = hashSetOf(r.id)
    val places = s.decks.filter { d ->
        if (d.parent in inside) inside += d.id
        d.id !in inside && d.id != r.parent
    }
    PagedLazyColumn(
        contentPadding = PaddingValues(bottom = 16.dp),
    ) {
        if (r.parent != null) item { SheetRow(null, "No other deck") { to(null) } }
        items(places, { it.id }) { d -> SheetRow(null, d.name, inset = (14 * d.depth.coerceAtMost(8)).dp) { to(d.id) } }
        if (r.parent == null && places.isEmpty()) item { Text("There is no other deck.", Modifier.padding(24.dp), color = LocalYedu.current.muted) }
    }
}

// ----------------------------------------------------------------- days

private val SQUARE = 14.dp
private val GAP = 3.dp

@Composable
private fun Activity(tab: ReviewTab, s: ReviewSummary) = YeduCard {
    val p = LocalYedu.current
    val fill = { d: CalendarDay -> if (d.day > s.day) p.blue.copy(alpha = listOf(0f, .16f, .32f, .5f, .72f)[d.level.coerceIn(0, 4)]) else p.heat(d.level) }
    Text("Activity", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
    val ws = tab.model.trackerSettings.weekStartDay.coerceIn(0, 6)
    val lead = s.calendar.firstOrNull()?.let { d ->
        val dow = java.time.LocalDate.ofEpochDay(d.day.toLong()).dayOfWeek.value - 1
        ((dow - ws) + 7) % 7
    } ?: 0
    val padded: List<CalendarDay?> = List(lead) { null } + s.calendar
    val weeks = padded.chunked(7)
    val density = LocalDensity.current
    val labelH = 16.dp
    val sideW = 16.dp
    val step = with(density) { (SQUARE + GAP).toPx() }
    val scroll = rememberScrollState()
    val measurer = rememberTextMeasurer()
    val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted, fontSize = 10.sp)
    val monthFmt = remember { java.time.format.DateTimeFormatter.ofPattern("MMM", Locale.ENGLISH) }
    val dayInitials = listOf("M", "T", "W", "T", "F", "S", "S")
    // Today with some weeks to come at the right edge.
    LaunchedEffect(weeks.size, scroll.maxValue) {
        val now = weeks.indexOfFirst { w -> w.any { it?.day == s.day } }
        scroll.scrollTo((((now + 5) * step).toInt() - scroll.viewportSize).coerceIn(0, scroll.maxValue))
    }
    Row(Modifier.fillMaxWidth().semantics { contentDescription = "Your days of studying. Best: ${many(s.best, "day")} in a row." }) {
        Column(Modifier.width(sideW).padding(top = labelH), verticalArrangement = Arrangement.spacedBy(GAP)) {
            repeat(7) { r ->
                Box(Modifier.height(SQUARE), Alignment.CenterStart) {
                    if (r % 2 == 0) Text(dayInitials[(ws + r) % 7], style = axisStyle, maxLines = 1)
                }
            }
        }
        Box(Modifier.weight(1f).horizontalScroll(scroll)) {
            Canvas(
                Modifier.size((SQUARE + GAP) * weeks.size - GAP, labelH + (SQUARE + GAP) * 7 - GAP).pointerInput(weeks) {
                    detectTapGestures { at ->
                        val yOff = at.y - labelH.toPx()
                        if (yOff < 0f) return@detectTapGestures
                        weeks.getOrNull((at.x / step).toInt())?.getOrNull((yOff / step).toInt())?.let { if (it.count > 0) tab.openDay(it.day) }
                    }
                },
            ) {
                val (side, round) = SQUARE.toPx() to CornerRadius(3.5.dp.toPx())
                val topPx = labelH.toPx()
                val line = 1.dp.toPx()
                val eink = p.isEInk
                var lastMRight = -1f
                weeks.forEachIndexed { x, week ->
                    val firstOfMonth = week.filterNotNull().firstOrNull { java.time.LocalDate.ofEpochDay(it.day.toLong()).dayOfMonth == 1 }
                        ?: if (x == 0) week.filterNotNull().firstOrNull() else null
                    if (firstOfMonth != null) {
                        val m = measurer.measure(monthFmt.format(java.time.LocalDate.ofEpochDay(firstOfMonth.day.toLong())), axisStyle, maxLines = 1)
                        val lx = x * step
                        if (lx >= lastMRight && lx + m.size.width <= size.width) {
                            drawText(m, topLeft = Offset(lx, 0f))
                            lastMRight = lx + m.size.width + 4.dp.toPx()
                        }
                    }
                    week.forEachIndexed { y, d ->
                        if (d == null) return@forEachIndexed
                        val at = Offset(x * step, topPx + y * step)
                        if (eink) {
                            // Days to come have a frame, today one around its cell.
                            val ahead = d.day > s.day
                            heatMark(if (ahead && d.level == 0) -1 else d.level, at, Size(side, side), p.text, if (ahead) line else 0f)
                            if (d.day == s.day) (step - side).let { inkFrame(Offset(max(0f, at.x - it), max(0f, at.y - it)), Size(side + 2 * it, side + 2 * it), line, p.text) }
                            return@forEachIndexed
                        }
                        drawRoundRect(fill(d), at, Size(side, side), round)
                        val edge = if (d.day == s.day) p.text else if (d.day > s.day) p.blue.copy(alpha = if (d.level == 0) .22f else .55f) else null
                        if (edge != null) drawRoundRect(edge, at + Offset(line / 2, line / 2), Size(side - line, side - line), round, Stroke(line))
                    }
                }
            }
        }
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(5.dp), itemVerticalAlignment = Alignment.CenterVertically) {
        val small = MaterialTheme.typography.bodySmall
        val shape = RoundedCornerShape(3.dp)
        Text("Less", color = p.muted, style = small)
        for (l in 0..4) HeatSwatch(l, p.heat(l), 11.dp, 3.dp)
        Text("More", color = p.muted, style = small)
        Spacer(Modifier.size(10.dp))
        Text("Coming up", color = p.muted, style = small)
        for (l in listOf(1, 3, 4)) HeatSwatch(l, fill(CalendarDay(Int.MAX_VALUE, 1, l)), 11.dp, 3.dp, ring = true, edge = p.blue.copy(alpha = .55f))
    }
}

@Composable
private fun OneDay(tab: ReviewTab, d: ReviewDay, modifier: Modifier) {
    val p = LocalYedu.current
    val about = listOfNotNull(
        many(d.count, "card"), "coming back".takeIf { d.coming }, lastingShort((d.tookMs / 60_000).coerceAtLeast(1).toInt()).takeIf { d.tookMs > 0 },
        d.remembered?.let { "%.0f%% remembered".format(Locale.ENGLISH, it * 100) },
    )
    Column(modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 20.dp, top = 6.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Back, "Back") { tab.day = null }
            Column {
                Text(reviewDate(d.day), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                Text(about.joinToString(" · "), color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        HorizontalDivider(color = p.border.copy(alpha = if (p.isEInk) 1f else 0.5f))
        PagedLazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(horizontal = 20.dp, vertical = 6.dp),
        ) {
            items(d.cards) { b ->
                Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(b.word.ifEmpty { "–" }, Modifier.weight(1f, false).alignByBaseline(), fontSize = 17.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(b.reading, Modifier.weight(1f, false).alignByBaseline(), color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        if (b.meaning.isNotEmpty()) Text(b.meaning, color = p.text.soft(0.8f), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    RatingPill(b.rating)
                }
                HorizontalDivider(color = p.border.copy(alpha = if (p.isEInk) 1f else 0.4f))
            }
            if (d.count > d.cards.size) item { Text("and ${formatCount(d.count - d.cards.size)} more", Modifier.padding(vertical = 12.dp), color = p.muted) }
        }
        val n = d.forgotten.size
        if (n > 0) ReviewButton(if (n == 1) "Practise the forgotten one" else "Practise the $n forgotten", Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp), main = true) {
            tab.study(ReviewWhat.Practice(d.forgotten))
        }
    }
}
