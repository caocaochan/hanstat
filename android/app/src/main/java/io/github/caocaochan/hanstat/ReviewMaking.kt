package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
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
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.ReviewDesk
import io.github.caocaochan.hanstat.readerbridge.ReviewEditor
import io.github.caocaochan.hanstat.readerbridge.ReviewFile
import io.github.caocaochan.hanstat.readerbridge.ReviewSource
import io.github.caocaochan.hanstat.readerbridge.ReviewWord
import io.github.caocaochan.hanstat.readerbridge.reviewGoes
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Where the + of the popup puts a card: `make::Goes` of `crates/review`. */
internal enum class Goes(val tag: String, val label: String) { Yedu("yedu", "夜读"), Anki("anki", "Anki"), Both("both", "Both") }

/** "Where should new Chinese cards go?" */
internal class GoesQuestion(val language: BookLanguage, val deck: String, val answer: CompletableDeferred<Goes?>)

/** The files of a card, before they are in its folder. */
internal class CardFiles(val word: ReviewFile?, val sentence: ReviewFile?, val picture: ReviewFile?, val missing: String?)

/** Cards for the reader, the popup and lists of words. None while Review is off. */
internal val LocalCardMaker = staticCompositionLocalOf<CardMaker?> { null }

/** New flashcards, and where they go. The desktop's twin is src/desktop/app/popup_cards.rs. */
internal class CardMaker(private val tab: ReviewTab, private val context: Context, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("review", Context.MODE_PRIVATE)
    private val model get() = tab.model
    private val kept = mutableStateMapOf<String, String>().apply {
        prefs.all.forEach { (k, v) -> if (k.startsWith("goes_") && v is String) put(k.removePrefix("goes_"), v) }
    }

    var question by mutableStateOf<GoesQuestion?>(null)
        private set
    var editor by mutableStateOf<CardEditor?>(null)
        private set

    /** The card of a word, for the popup. 0: it has none. */
    private val notes = mutableStateMapOf<String, Long>()
    /** Goes up when cards were added, changed or deleted. */
    var turn by mutableIntStateOf(0)
        private set

    fun ankiIsSetUp(language: BookLanguage): Boolean {
        val anki = model.anki
        if (!anki.config.enabled) return false
        // AnkiDroid may not have answered yet.
        return anki.resolveCardDestination(language) != null || deck(language).isNotBlank()
    }

    private fun deck(language: BookLanguage): String = model.anki.let { anki ->
        anki.resolveCardDestination(language)?.profile?.deckName
            ?: anki.config.profile(language).deckName.ifBlank { if (language.isChinese) anki.config.deckName else "" }
    }

    /** Null: the user is asked. */
    fun goes(language: BookLanguage): Goes? =
        reviewGoes(kept[language.dictCode], tab.enabled, ankiIsSetUp(language))?.let { tag -> Goes.entries.first { it.tag == tag } }

    fun setGoes(language: BookLanguage, goes: Goes) {
        kept[language.dictCode] = goes.tag
        prefs.edit { putString("goes_${language.dictCode}", goes.tag) }
    }

    /** Where it goes, after asking if need be. Null: the user closed the question. */
    suspend fun where(language: BookLanguage): Goes? {
        goes(language)?.let { return it }
        question?.answer?.complete(null)
        val ask = GoesQuestion(language, deck(language), CompletableDeferred())
        question = ask
        try {
            return ask.answer.await()?.also { setGoes(language, it) }
        } finally {
            if (question === ask) question = null
        }
    }

    // ------------------------------------------------- the + in the popup

    private fun key(language: BookLanguage, word: String) = "${language.dictCode}:$word"

    fun note(language: BookLanguage, word: String): Long? = notes[key(language, word)]?.takeIf { it != 0L }

    /** Reads which of these words have a card: each with its other spellings. */
    suspend fun look(language: BookLanguage, words: List<List<String>>) {
        val desk = tab.desk ?: return
        val now = turn
        val new = words.filter { it.isNotEmpty() && it[0].isNotBlank() && key(language, it[0]) !in notes }
        if (new.isEmpty()) return
        val read = withContext(Dispatchers.IO) { new.associate { key(language, it[0]) to (runCatching { desk.withWord(language.dictCode, it) }.getOrNull() ?: 0L) } }
        if (now == turn) notes.putAll(read)
    }

    fun changed() {
        notes.clear()
        turn++
        tab.refresh()
        tab.syncKnownWords()
        tab.syncProgress()
    }

    /** Makes a card, or asks first where it goes. */
    suspend fun make(card: AnkiCardContext, language: BookLanguage): AnkiAddResult {
        if (!tab.enabled) return model.quickAddAnkiCard(card, language)
        if (card.preview) return AnkiAddResult.Settled.also { preview(card, language) }
        val goes = where(language) ?: return AnkiAddResult.Settled
        return make(card, language, goes)
    }

    private suspend fun make(card: AnkiCardContext, language: BookLanguage, goes: Goes): AnkiAddResult {
        if (goes == Goes.Anki) return model.quickAddAnkiCard(card, language)
        val desk = tab.desk ?: return AnkiAddResult.Failed(tab.problem?.let { "Your cards could not be opened: $it" } ?: "Your cards are still being opened")
        // It goes on when the popup is closed.
        return scope.async {
            val name = card.group?.term?.ifBlank { null } ?: card.word
            // From the list of saved words: the popup shows a ✓ then.
            val there = withContext(Dispatchers.IO) { runCatching { desk.withWord(language.dictCode, listOf(name, card.word).distinct()) }.getOrNull() }
            if (there != null) {
                edit(there)
                tab.notice = "“$name” has a card already" to null
                return@async AnkiAddResult.Settled
            }
            val files = model.cardFiles(card, language)
            val added = withContext(Dispatchers.IO) { runCatching { desk.addWord(word(card, files)) } }
                .getOrElse { return@async AnkiAddResult.Failed("Could not add “$name”: ${tab.said(it)}") }
            val anki = if (goes == Goes.Both) model.quickAddAnkiCard(card, language) else null
            val inAnki = anki is AnkiAddResult.Added
            val createdNotes = added.notes.ifEmpty { listOf(added.note) }
            val countSuffix = if (createdNotes.size > 1) " (${createdNotes.size} cards)" else ""
            val said = buildString {
                append(if (inAnki) "Added “$name”$countSuffix to 夜读 and Anki" else "Added “$name”$countSuffix")
                when (anki) {
                    AnkiAddResult.Duplicate -> append(". It was in Anki already")
                    AnkiAddResult.Waiting -> append(". Its card for Anki waits until AnkiDroid answers")
                    is AnkiAddResult.Failed -> append(". Not in Anki: ${anki.message}")
                    else -> {}
                }
                listOfNotNull(files.missing, added.problem).joinToString(", ").ifEmpty { null }?.let { append(" ($it)") }
            }
            if (goes == Goes.Yedu) {
                val extra = org.json.JSONObject().put("note", added.note)
                card.group?.senses?.firstOrNull()?.dictionaryTitle?.takeIf { it.isNotBlank() }?.let {
                    extra.put("dict", it)
                }
                model.history.event("card", language.dictCode, name, card.bookId.orEmpty(), extra = extra)
            }
            changed()
            tab.syncKnownWords()
            notes[key(language, name)] = added.note
            tab.notice = said to { takeBackMany(createdNotes, name, inAnki) }
            AnkiAddResult.Settled
        }.await()
    }

    fun takeBack(note: Long, name: String, inAnki: Boolean) = takeBackMany(listOf(note), name, inAnki)

    fun takeBackMany(notes: List<Long>, name: String, inAnki: Boolean) {
        val desk = tab.desk ?: return
        scope.launch {
            val done = withContext(Dispatchers.IO) { runCatching { desk.takeBackMany(notes) } }
            tab.notice = done.fold(
                { if (inAnki) "Took “$name” back here. Its card in Anki stays" else "Took “$name” back" }, { "Could not take “$name” back: ${tab.said(it)}" },
            ) to null
            changed()
        }
    }

    private fun word(card: AnkiCardContext, files: CardFiles): ReviewWord {
        // A card shown in a round is not a book.
        val book = card.bookId?.takeIf { it != "review" }
        return ReviewWord(
            card = ankiInput(if (book == null && card.bookId != null) card.copy(bookTitle = "") else card),
            source = if (book != null && card.offset != null && card.chapterSpine != null) ReviewSource(book, card.chapterSpine.toUInt(), card.offset.toULong()) else null,
            chapter = card.chapterSpine?.takeIf { book != null && !card.comic }?.toUInt(),
            picture = files.picture, wordAudio = files.word, sentenceAudio = files.sentence,
        )
    }

    // --------------------------------------------------------- the editor

    private fun open(round: ReviewRound? = null, once: Boolean = false, f: suspend (ReviewDesk) -> ReviewEditor) {
        val desk = tab.desk
        if (desk == null) {
            tab.notice = (tab.problem?.let { "Your cards could not be opened: $it" } ?: "Your cards are still being opened") to null
            return
        }
        round?.player?.stop()
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { f(desk) } }
                .onSuccess { editor?.close(); editor = CardEditor(this@CardMaker, tab, it, scope, context, round, once) }
                .onFailure { tab.notice = tab.said(it) to null }
        }
    }

    fun new() = open { it.newCard() }

    /** The card on the screen of a round stays there. */
    fun edit(note: Long) = open(tab.round?.takeIf { it.card != null && it.view.note == note }) { it.edit(note) }

    /** Shows the card of a word before it is added. */
    fun preview(card: AnkiCardContext, language: BookLanguage) = open(once = true) { it.newWord(word(card, model.cardFiles(card, language))) }

    /** Text the user marked, not a word: its back is still to be written. */
    suspend fun passage(card: AnkiCardContext, goes: Goes) {
        open(once = true) { it.newPassage(word(card, CardFiles(null, null, null, null))) }
        if (goes != Goes.Both) return
        // Anki makes its own card of it.
        val said = when (val done = model.quickAddAnkiCard(card, card.language)) {
            is AnkiAddResult.Added -> "Added to Anki, too"
            AnkiAddResult.Duplicate -> "It was in Anki already"
            AnkiAddResult.Waiting -> "Its card for Anki waits until AnkiDroid answers"
            is AnkiAddResult.Failed -> "Not in Anki: ${done.message}"
            AnkiAddResult.Settled -> return
        }
        tab.notice = said to null
    }

    fun closeEditor() {
        editor?.close()
        editor = null
    }

    /** Review was turned off. */
    fun close() {
        question?.answer?.complete(null)
        closeEditor()
        notes.clear()
    }
}

/** The clips and the picture of a card as files, in a folder of their own. */
internal class CardFolder(context: Context) {
    private val dir = File(context.cacheDir, "review-new")

    /** What an hour ago was still in use isn't any more. */
    fun fresh(): File {
        dir.listFiles()?.forEach { if (System.currentTimeMillis() - it.lastModified() > 3_600_000) it.deleteRecursively() }
        return File(dir, System.nanoTime().toString()).apply { mkdirs() }
    }
}

@Composable
internal fun RadioDot(on: Boolean) {
    val p = LocalYedu.current
    Box(
        Modifier.size(20.dp).then(if (on) Modifier.background(p.accent, CircleShape) else Modifier.border(2.dp, p.muted, CircleShape)),
        contentAlignment = Alignment.Center,
    ) { if (on) Box(Modifier.size(8.dp).background(p.onAccent, CircleShape)) }
}

/** One of a few choices, with a line about it. */
@Composable
internal fun ChoiceRow(on: Boolean, label: String, about: String?, glyph: Glyph? = null, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth().clip(shape).background(if (on && !p.isEInk) p.accent.copy(alpha = 0.14f) else p.mantle)
            .border(if (p.isEInk) 1.5.dp else 1.dp, if (on) p.accent else p.border, shape)
            .clickable(role = Role.RadioButton, onClick = onClick).semantics { selected = on }.heightIn(min = 56.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        if (glyph != null) Symbol(glyph, p.text, 20)
        Column(Modifier.weight(1f)) {
            Text(label, color = p.text, style = MaterialTheme.typography.titleSmall)
            if (about != null) Text(about, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        RadioDot(on)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun GoesSheet(ask: GoesQuestion) {
    val p = LocalYedu.current
    var choice by remember(ask) { mutableStateOf(Goes.Yedu) }
    YeduSheet({ ask.answer.complete(null) }, p.base, whole = true) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 20.dp), Arrangement.spacedBy(10.dp)) {
            Text("Where should new ${ask.language.groupLabel} cards go?", Modifier.padding(bottom = 4.dp).semantics { heading() }, color = p.text, style = MaterialTheme.typography.titleMedium)
            ChoiceRow(choice == Goes.Yedu, "夜读", "Review them here", Glyph.Review) { choice = Goes.Yedu }
            ChoiceRow(choice == Goes.Anki, "Anki", ask.deck.ifBlank { null }?.let { "Deck: $it" }, Glyph.Flashcard) { choice = Goes.Anki }
            ChoiceRow(choice == Goes.Both, "Both", null, Glyph.BothTargets) { choice = Goes.Both }
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Text("Asked once. Change it in Settings.", Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodySmall)
                ReviewButton("Add card", main = true) { ask.answer.complete(choice) }
            }
        }
    }
}
