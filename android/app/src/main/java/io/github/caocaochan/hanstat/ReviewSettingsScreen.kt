package io.github.caocaochan.hanstat

import android.Manifest
import android.content.Context
import android.hardware.input.InputManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.DisposableEffect
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.reviewOtherLimit
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

// Settings > Review. The desktop's twin is src/desktop/views/review/settings.rs.

private fun clock(minutes: Int) = "%02d:%02d".format(Locale.ENGLISH, minutes / 60, minutes % 60)

/** What Settings say about memory: `ReviewDesk::memory`. */
internal class MemoryView(o: JSONObject) {
    val work = o.obj("work") ?: JSONObject()
    val fit = o.str("fit").replace("{date}", o.num("fitted")?.let { Instant.ofEpochMilli(it.toLong()).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("d MMM", Locale.ENGLISH)) }.orEmpty())
    val canFit = o.yes("can_fit")
    val moved = o.optInt("moved")
    val movedCards = o.str("moved_cards")
}

@Composable
internal fun ReviewSettings(review: ReviewTab) {
    OptionSwitch(
        "Review (Experimental)",
        "Adds a Review tab with flashcards that come back just before you would forget them. Brings decks from Anki along. It is new: expect mistakes, and parts that still change.",
        review.enabled, review::enable,
    )
    if (!review.enabled) return
    review.problem?.let { return Said("Your cards could not be opened. $it") }
    val rules = review.summary?.rules ?: return
    // Shown at once, before it is written.
    @Suppress("UNUSED_EXPRESSION") review.ruleTurn
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        EveryDay(review, rules)
        Memory(review, rules)
        Answering(review, rules)
        CardAppearance(review)
        Fun(review, rules)
        InPopup(review, rules)
    }
}

@Composable
private fun EveryDay(review: ReviewTab, rules: JSONObject) {
    var clock by remember { mutableStateOf(false) }
    PartTitle("Every day")
    Column {
        val new = rules.optInt("new")
        OptionRow("New cards", "per day, all decks together") {
            NumberField("New cards", { review.rules?.optInt("new") ?: new }) { review.rule("new", it) }
        }
        fun limit() = (review.rules?.opt("repeats") as? Number)?.toInt()?.toUInt()
        val now = limit()
        OptionRow("Most repeats per day", if (now == null) "whatever is due is shown" else "the rest waits until tomorrow") {
            NumberStepper("Most repeats per day", now?.toString() ?: "No limit", reviewOtherLimit(now, -1) != now, now != null) { by ->
                review.rule("repeats", reviewOtherLimit(limit(), by)?.toInt() ?: JSONObject.NULL)
            }
        }
        val starts = rules.optInt("day_starts")
        OptionRow("A new day starts at", "cards you study after midnight still count for the evening", Modifier.clickable(role = Role.Button) { clock = true }) { Text(clock(starts), color = LocalYedu.current.accentText, style = MaterialTheme.typography.titleSmall) }
        // Between midnight and noon: later than that it is another day.
        if (clock) ClockDialog("A new day starts at", starts, { clock = false }) { review.rule("day_starts", it.coerceAtMost(12 * 60)) }
        Reminder(review)
        OptionSwitch("Show cards by book first", "words that come up soon in the book you are reading", rules.str("order") == "book") { review.rule("order", if (it) "book" else "added") }
    }
}

@Composable
private fun Reminder(review: ReviewTab) {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        if (!ok) { review.remind(null); review.notice = "Android doesn’t let 夜读 show notifications" to null }
    }
    fun set(at: Int?) {
        review.remind(at)
        if (at != null && !ReviewReminder.may(context)) ask.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
    val at = review.reminder
    var clock by remember { mutableStateOf(false) }
    if (clock) ClockDialog("Daily reminder", at ?: review.lastReminder, { clock = false }, ::set)
    OptionRow("Daily reminder", if (at == null) "off; tap to choose a time" else "at ${clock(at)}, if cards wait", Modifier.clickable(role = Role.Button) { clock = true }) {
        Symbol(Glyph.Reminder, LocalYedu.current.muted, 20)
        YeduSwitch(at != null, { set(if (it) review.lastReminder else null) }, Modifier.semantics { contentDescription = "Daily reminder" })
    }
}

@Composable
private fun Memory(review: ReviewTab, rules: JSONObject) {
    val p = LocalYedu.current
    val keep = rules.optDouble("retention", 0.9)
    LaunchedEffect(review.desk, keep, rules.optInt("new"), rules.optBoolean("fuzz")) {
        if (review.memory != null) delay(400)
        review.readMemory()
    }
    val m = review.memory
    var shown by remember(keep) { mutableIntStateOf((keep * 100).roundToInt()) }
    PartTitle("Memory")
    Column {
        OptionBelow("Remember $shown% of cards", m?.work?.str("$shown")) { RememberSlider(keep, { shown = it }) { review.rule("retention", it) } }
        OptionRow("Fit to your memory", m?.fit) {
            ReviewButton(if (review.fitting) "Working…" else "Update", enabled = m?.canFit == true && !review.fitting) { review.fit() }
        }
        OptionSwitch("Move dates by a few days", "so that cards learned together don't pile up", rules.optBoolean("fuzz")) { review.rule("fuzz", it) }
        val learnAhead = (rules.opt("learn_ahead") as? Number)?.toInt()?.takeIf { it > 0 }
        OptionSwitch(
            "Study learning cards early",
            if (learnAhead == null) "learn ahead: show same-day learning cards early when no other cards are ready"
            else "learn ahead: up to $learnAhead min early when no other cards are ready",
            learnAhead != null,
        ) { review.rule("learn_ahead", if (it) 20 else JSONObject.NULL) }
        if (learnAhead != null) OptionRow("Learn ahead limit") {
            NumberStepper("Learn ahead limit", "$learnAhead min", learnAhead > 5, learnAhead < 60) { by ->
                (review.rules?.opt("learn_ahead") as? Number)?.let {
                    review.rule("learn_ahead", (it.toInt() + by * 5).coerceIn(5, 60))
                }
            }
        }
        WarningBox(
            "Not standard FSRS-7",
            "Showing learning cards before their step has elapsed deviates from official FSRS-7. Answering from short-term working memory weakens spacing and can lead to more lapses the next day. Because FSRS-7 records real elapsed time for same-day reviews, early answers can also skew stability estimates and \"Fit to your memory\" optimization.",
            Modifier.padding(vertical = 10.dp),
        )
        ThinLine()
        if (m != null) OptionRow(
            "Dates of the cards you have",
            if (m.moved == 0) "They all fit these settings." else "With these settings, ${m.movedCards} would come back on another day. Without this, each changes with its next answer.",
        ) { ReviewButton("Move dates", enabled = m.moved > 0 && !review.fitting) { review.moveDates() } }
    }
}

@Composable
private fun Answering(review: ReviewTab, rules: JSONObject) {
    PartTitle("Answering")
    Column {
        OptionRow("Buttons", "two are enough: how long you know a card is worked out from them") {
            YeduSegmentedControl(listOf(false, true), rules.yes("four"), { if (it) "Four" else "Two" }, { review.rule("four", it) }, Modifier.width(150.dp))
        }
        OptionSwitch("Swipe to answer", "left: again, right: good, down: the menu", review.swipes, review::swipe)
        OptionSwitch("Answer with the volume keys", "down shows the answer and then means Good, up means Again", review.volumeKeys, review::useVolumeKeys)
        OptionSwitch("Show the next date on buttons", "how long until the card comes back", rules.optBoolean("dates", true)) { review.rule("dates", it) }
        OptionSwitch("Play audio by itself", "the word first, then the sentence", rules.optBoolean("sound", true)) { review.rule("sound", it) }
        val slow = (rules.opt("slow") as? Number)?.toInt()
        OptionSwitch("Tell me when I take long", if (slow == null) "a short note when a card has been on the screen for a while" else "after $slow seconds", slow != null) { review.rule("slow", if (it) 30 else JSONObject.NULL) }
        if (slow != null) OptionRow("Long is") {
            NumberStepper("Long is", "$slow s", slow > 5, slow < 300) { by -> (review.rules?.opt("slow") as? Number)?.let { review.rule("slow", (it.toInt() + by * 5).coerceIn(5, 300)) } }
        }
        OptionSwitch("Fresh sentences", "now and then, another sentence from your books", rules.optBoolean("fresh_sentences", true)) { review.rule("fresh_sentences", it) }
        OptionSwitch("Snap strokes to guide", "straightens each accepted stroke; turn off to keep your own handwriting", rules.optBoolean("snap_strokes", true)) { review.rule("snap_strokes", it) }
        OptionSwitch("Writing cards count as known", "off by default so writing practice stays separate from reading knowledge", rules.optBoolean("writing_counts_as_known", false)) {
            review.rule("writing_counts_as_known", it)
            review.syncKnownWords()
        }
        val context = LocalContext.current
        var padName by remember(context) { mutableStateOf(connectedGamepadName(context)) }
        DisposableEffect(context) {
            val im = context.getSystemService(Context.INPUT_SERVICE) as? InputManager
            val listener = object : InputManager.InputDeviceListener {
                override fun onInputDeviceAdded(deviceId: Int) { padName = connectedGamepadName(context) }
                override fun onInputDeviceRemoved(deviceId: Int) { padName = connectedGamepadName(context) }
                override fun onInputDeviceChanged(deviceId: Int) { padName = connectedGamepadName(context) }
            }
            im?.registerInputDeviceListener(listener, null)
            onDispose { im?.unregisterInputDeviceListener(listener) }
        }
        OptionRow("Game controller", padName?.let { "$it connected" } ?: "answer and navigate with a gamepad") {
            ReviewButton("Buttons…", glyph = Glyph.GameController) { review.controlsOpen = true }
        }
    }
}

@Composable
private fun CardAppearance(review: ReviewTab) {
    val context = LocalContext.current
    val prefs = CardTypographyStore.prefs(context)
    val customLangs = CardScriptKey.entries.count { prefs.isScriptModified(it) }
    val customDecks = prefs.byDeck.size
    val summary = when {
        customLangs == 0 && customDecks == 0 -> "Set individual fonts, weights, and sizes for each part of a card (per device)."
        customDecks == 0 -> "Customized for ${many(customLangs, "language")} · on this device."
        customLangs == 0 -> "${many(customDecks, "deck")} with custom overrides · on this device."
        else -> "Customized for ${many(customLangs, "language")} and ${many(customDecks, "deck")} · on this device."
    }
    PartTitle("Card appearance")
    Column {
        OptionRow("Card fonts & sizes", summary) {
            ReviewButton("Customize…", glyph = Glyph.Type) {
                val defaultScript = CardScriptKey.fromTag(review.model.studiedLanguages.firstOrNull() ?: "zh")
                review.typographyEditor = defaultScript to null
            }
        }
    }
}

@Composable
private fun Fun(review: ReviewTab, rules: JSONObject) {
    PartTitle("Fun")
    Column {
        OptionSwitch("Mascot", "celebrates with you when you finish a round", rules.optBoolean("mascot", true)) { review.rule("mascot", it) }
        OptionSwitch("Medals", "milestones for streaks, reviews, and words learned", rules.optBoolean("medals", true)) { review.rule("medals", it) }
        OptionSwitch("Confetti when done", "a short burst after your last card; never on E-Ink or reduced motion", rules.optBoolean("confetti", true)) { review.rule("confetti", it) }
    }
}

private fun defaultWordsDeckLabel(lang: BookLanguage): String {
    val native = when (lang.dictCode) {
        "zh" -> "中文"
        "ja" -> "日本語"
        "ko" -> "한국어"
        "en" -> "English"
        "es" -> "Español"
        "de" -> "Deutsch"
        "fr" -> "Français"
        else -> lang.groupLabel
    }
    return "$native · Words from books"
}

private fun deckPathLabel(id: Long, decks: List<DeckRow>): String? {
    val byId = decks.associateBy { it.id }
    val parts = ArrayList<String>()
    val seen = HashSet<Long>()
    var cur = byId[id] ?: return null
    while (seen.add(cur.id)) {
        parts += cur.name
        val pid = cur.parent ?: break
        cur = byId[pid] ?: break
    }
    return parts.asReversed().joinToString(" · ")
}

/** What `+` in the reader popup creates: card types, per-language decks, and Anki destination. */
@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
private fun InPopup(review: ReviewTab, rules: JSONObject) {
    val p = LocalYedu.current
    val options = listOf("word" to "Word", "write" to "Writing", "sides" to "Front and back", "gaps" to "Cloze")
    val activeKinds = review.summary?.plusKinds ?: listOf("word")
    val decks = review.summary?.decks.orEmpty()
    val allLangs = remember { BookLanguage.entries.filter { it != BookLanguage.Traditional } }
    val studied = review.model.studiedLanguages
    val langs = allLangs.filter { lang ->
        val code = lang.dictCode
        code in studied ||
            (studied.isEmpty() && code == (review.model.books.firstOrNull()?.language?.dictCode ?: "zh")) ||
            review.summary?.plusDeck(code) != null ||
            decks.any { it.lang == code } ||
            review.maker.ankiIsSetUp(lang) ||
            code in review.plusDeckLangs
    }
    val remaining = allLangs.filter { it !in langs }

    var pickingDeckFor by remember { mutableStateOf<BookLanguage?>(null) }
    var creatingDeckFor by remember { mutableStateOf<BookLanguage?>(null) }
    var pickingLang by remember { mutableStateOf(false) }

    PartTitle("+ in the popup")
    Column {
        OptionBelow("Card types to create", "pick one or more types created when you press + in the popup") {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val shape = RoundedCornerShape(10.dp)
                for ((tag, label) in options) {
                    val on = tag in activeKinds
                    Row(
                        Modifier
                            .clip(shape)
                            .background(if (!on) Color.Transparent else if (p.isEInk) p.text else p.accent.copy(alpha = 0.18f))
                            .border(1.dp, if (on && !p.isEInk) p.accent.copy(alpha = 0.55f) else p.border, shape)
                            .clickable(role = Role.Checkbox) {
                                val next = activeKinds.toMutableList()
                                if (on) {
                                    if (next.size > 1) next.remove(tag)
                                } else {
                                    next.add(tag)
                                }
                                review.rule("plus_kinds", JSONArray(next))
                            }
                            .semantics(mergeDescendants = true) {
                                toggleableState = ToggleableState(on)
                            }
                            .padding(horizontal = 12.dp, vertical = 7.dp),
                        Arrangement.spacedBy(6.dp),
                        Alignment.CenterVertically,
                    ) {
                        val fg = if (!on) p.text else if (p.isEInk) p.base else p.accentText
                        val glyph = when (tag) {
                            "word" -> Glyph.Words
                            "write" -> Glyph.Draw
                            "gaps", "cloze" -> Glyph.MakeCloze
                            else -> Glyph.CardType
                        }
                        Symbol(glyph, fg, 14)
                        Text(label, color = fg, style = MaterialTheme.typography.labelMedium)
                    }
                }
            }
        }

        for (language in langs) {
            val ankiOn = review.maker.ankiIsSetUp(language)
            val goes = review.maker.goes(language)
            val showYeduDeck = !ankiOn || goes != Goes.Anki
            val chosenId = review.summary?.plusDeck(language.dictCode)?.takeIf { id -> decks.any { it.id == id } }
            val deckLabel = chosenId?.let { deckPathLabel(it, decks) } ?: defaultWordsDeckLabel(language)
            val about = when {
                ankiOn && goes == null -> "You will be asked with your next card."
                showYeduDeck -> "Deck for new cards added from the popup."
                else -> "New cards go to Anki."
            }
            OptionBelow(language.groupLabel, about) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (showYeduDeck) {
                        val shape = RoundedCornerShape(12.dp)
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(shape)
                                .background(if (p.isEInk) p.base else p.surface)
                                .border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.7f), shape)
                                .clickable(role = Role.Button) { pickingDeckFor = language }
                                .heightIn(min = 44.dp)
                                .padding(horizontal = 12.dp),
                            Arrangement.spacedBy(8.dp),
                            Alignment.CenterVertically,
                        ) {
                            Symbol(Glyph.Decks, p.text, 16)
                            Text(deckLabel, Modifier.weight(1f), color = p.text, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Symbol(Glyph.Expand, p.muted, 13)
                        }
                    }
                    if (ankiOn) {
                        YeduSegmentedControl<Goes?>(Goes.entries, goes, { it?.label.orEmpty() }, { if (it != null) review.maker.setGoes(language, it) })
                    }
                }
            }
        }

        if (remaining.isNotEmpty()) {
            OptionRow("Add language…", "configure a deck for another language", Modifier.clickable(role = Role.Button) { pickingLang = true }) {
                Symbol(Glyph.Add, p.accentText, 18)
            }
        }
    }

    pickingDeckFor?.let { lang ->
        val chosenId = review.summary?.plusDeck(lang.dictCode)?.takeIf { id -> decks.any { it.id == id } }
        val defLabel = defaultWordsDeckLabel(lang)
        YeduSheet({ pickingDeckFor = null }) {
            Text("${lang.groupLabel} deck for +", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
                SheetRow(if (chosenId == null) Glyph.Confirm else null, "Default ($defLabel)") {
                    pickingDeckFor = null
                    review.setPlusDeck(lang.dictCode, null)
                }
                if (decks.isNotEmpty()) HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 4.dp), color = p.border.copy(alpha = 0.5f))
                for (d in decks) {
                    val on = chosenId == d.id
                    SheetRow(if (on) Glyph.Confirm else null, d.name, inset = (d.depth.coerceAtMost(6) * 14).dp) {
                        pickingDeckFor = null
                        review.setPlusDeck(lang.dictCode, d.id)
                    }
                }
                HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 4.dp), color = p.border.copy(alpha = 0.5f))
                SheetRow(Glyph.Add, "New deck…") {
                    pickingDeckFor = null
                    creatingDeckFor = lang
                }
            }
        }
    }

    creatingDeckFor?.let { lang ->
        var name by remember { mutableStateOf("") }
        AlertDialog(
            { creatingDeckFor = null },
            title = { Text("New ${lang.groupLabel} deck") },
            text = { OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Deck name") }) },
            confirmButton = {
                TextButton({
                    val clean = name.trim()
                    creatingDeckFor = null
                    if (clean.isNotEmpty()) review.addPlusDeck(lang.dictCode, clean, lang.groupLabel)
                }, enabled = name.isNotBlank()) { Text("Create") }
            },
            dismissButton = { TextButton({ creatingDeckFor = null }) { Text("Cancel") } },
        )
    }

    if (pickingLang) {
        YeduSheet({ pickingLang = false }) {
            Text("Add language", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), style = MaterialTheme.typography.titleMedium)
            Column(Modifier.padding(bottom = 16.dp)) {
                for (lang in remaining) {
                    SheetRow(null, lang.groupLabel) {
                        pickingLang = false
                        if (lang.dictCode !in review.plusDeckLangs) review.plusDeckLangs.add(lang.dictCode)
                    }
                }
            }
        }
    }
}
