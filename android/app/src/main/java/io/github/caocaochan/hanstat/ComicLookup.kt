package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.ComicRect
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

/** Looks up words in a comic with the book reader's popup. A bubble stands for a chapter's text. */
@Stable
internal class ComicLookup(private val model: OfflineLibraryModel, private val scope: CoroutineScope) {
    val state = ReaderLookupState()
    val performance = ReaderPerformance()
    val session = UUID.randomUUID().toString()

    /** Page and bubble of the word. */
    var bubble by mutableStateOf<Pair<Int, Int>?>(null)
        private set
    var chapter = ReaderChapter("")
        private set
    var card by mutableStateOf<AnkiCardContext?>(null)

    fun close() = state.hide()

    /** Where the word is in the picture. */
    fun rects(page: Int, words: ComicWords): List<ComicRect> {
        val (at, number) = bubble ?: return emptyList()
        if (at != page || number >= words.bubbles.size) return emptyList()
        return state.highlightRangesFor(page).flatMap {
            words.text.rects(number.toUInt(), it.first.toUInt(), (it.last + 1).toUInt())
        }
    }

    /** [place] is the bubble on the screen, which the popup leaves free. [heading] is where a saved word is from. */
    fun open(
        page: Int, number: Int, text: String, tapped: Int, language: BookLanguage, place: Rect, heading: String = "Page ${page + 1}",
    ) {
        val offset = wordStart(text, tapped) ?: return close()
        state.pendingJob?.cancel()
        bubble = page to number
        chapter = ReaderChapter(heading, listOf(text))
        val end = minOf(text.length, offset + 16)
        val query = text.substring(offset, end)
        fun show(results: List<DictionaryLookupGroup>, start: Int = offset, stop: Int = end, ranges: List<IntRange> = emptyList()) =
            state.open(
                text = text.substring(start, stop), location = ReaderPosition(page, start), endOffset = stop,
                span = place.top..place.bottom, results = results, perfId = null, tapX = place.center.x,
                resolvedHighlights = ranges,
            )
        val inContext = language.isLatin || language == BookLanguage.Japanese || language == BookLanguage.Korean
        val cached = if (inContext) null else model.cachedLookup(query, language)
        if (cached != null) show(cached)
        state.pendingJob = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            if (inContext) {
                val found = model.lookupLatinContext(text, offset, language)
                val ranges = if (language.isLatin) resolveLatinHighlightRanges(found.firstOrNull(), 0, text.length) else emptyList()
                val first = ranges.firstOrNull()
                if (first != null) show(found, first.first, first.last + 1, ranges) else show(found)
                if (language.isLatin || found.isNotEmpty()) return@launch
            }
            val results = cached ?: model.lookupWord(query, language).also { show(it) }
            if (model.dictionaries.isNotEmpty()) unlisted(page, text, offset, query, language, results)
        }
    }

    /** A word no dictionary has gets an entry of its own, as in a book. */
    private suspend fun unlisted(
        page: Int, text: String, offset: Int, query: String, language: BookLanguage, results: List<DictionaryLookupGroup>,
    ) {
        val word = model.comicWordAt(text, offset, language) ?: return
        val chars = word.word.codePointCount(0, word.word.length)
        val start = word.start.toInt().coerceIn(0, text.length)
        if (chars < 2 || start != offset && results.any { !it.unlisted && it.matchedLength >= 2 }) return
        val whole = text.substring(start, (offset + query.length).coerceIn(start, text.length))
        val found = if (start == offset) results else model.lookupWord(whole, language)
        val listed = if (language == BookLanguage.Korean) found.any { it.term == word.word } else found.any { it.matchedLength >= chars }
        if (listed || !model.popupSettings.showUnlisted && results.isNotEmpty()) return
        if (!state.visible || state.selectedText != query) return
        val entry = DictionaryLookupGroup(
            term = word.word, matchedLength = chars, readings = emptyList(), freqs = emptyList(), senses = emptyList(), unlisted = true,
        )
        state.updateUnlisted(whole, ReaderPosition(page, start), word.end.toInt(), listOf(entry) + found)
    }

    /** Alphabetic words from their first letter, CJK and Hangul from the character under the finger. */
    private fun wordStart(text: String, tapped: Int): Int? {
        val seen = { at: Int -> at in text.indices && NativePageView.isLookupChar(text.codePointAt(at)) }
        var at = listOf(tapped, tapped - 1, tapped + 1).firstOrNull(seen) ?: return null
        if (!NativePageView.isWordToken(text.codePointAt(at))) return at
        while (at > 0) {
            val before = text.codePointBefore(at)
            if (!NativePageView.isWordToken(before)) break
            at -= Character.charCount(before)
        }
        return at
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ComicLookupPopup(
    lookup: ComicLookup, id: String, title: String, language: BookLanguage, model: OfflineLibraryModel, appPalette: YeduPalette,
    onLookedUp: () -> Unit = {}, picture: (page: Int, bubble: Int) -> CardPicture? = { _, _ -> null },
) {
    val state = lookup.state
    val panel = { lookup.bubble?.let { (page, number) -> picture(page, number) } }
    val book = remember(id, title, language) {
        LibraryBook(id, title, "", language, "Comic", "", appPalette.accent, "", 0, "", emptyList())
    }
    fun cloze(length: Int, word: String): AnkiSentenceCloze =
        state.selectionPosition?.let { extractSurroundingCloze(lookup.chapter, it.offset, length, word, language) }
            ?: AnkiSentenceCloze(body = word)
    fun card(word: String, length: Int, group: DictionaryLookupGroup?, reading: String, definition: String, meaning: String) {
        lookup.card = AnkiCardContext(
            word = word, language = language, bookTitle = title, cloze = cloze(length, word), group = group,
            typedReading = reading, typedDefinition = definition, plainMeaningFallback = meaning,
            frequencyDictTitles = model.dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }.map { it.title },
            bookId = id, chapterSpine = state.selectionPosition?.chapter ?: 0, picture = panel(),
        )
        lookup.close()
        model.refreshAnkiConnection()
    }
    ReaderLookupOverlay(
        prepared = false,
        state = state,
        book = book,
        isSample = false,
        knownWords = emptySet(),
        hasDictionaries = model.dictionaries.isNotEmpty(),
        vocabVersion = model.vocabVersion,
        wordKnowledgeStatus = model::wordStatus,
        onSetWordKnown = { word, lang, known -> model.setWordKnown(word, lang, known) },
        isName = model::isName,
        onToggleName = model::toggleName,
        savedWordsVersion = model.savedWordsVersion,
        isWordSaved = model::isWordSaved,
        onWordHistory = { lang, term -> model.vocabularyHistory = lang to progressStart(term) },
        onToggleSaveWord = { group, lang ->
            val term = group.vocabWord.trim()
            val saved = listOf(term, group.term.trim()).distinct().filter(model::isWordSaved)
            if (saved.isNotEmpty()) {
                saved.forEach { model.deleteSavedWord(it, lang.dictCode, id) }
            } else {
                val fields = model.notebookFields(group, lang, id, title)
                fields["chapter"] = lookup.chapter.title
                fields["chapter_number"] = ((state.selectionPosition?.chapter ?: 0) + 1).toString()
                val sentence = cloze(group.matchedLength.coerceAtLeast(1), group.term).full
                if (sentence.isNotBlank()) fields["sentence"] = sentence
                lookup.chapter.paragraphs.firstOrNull()?.let { fields["paragraph"] = it }
                model.saveWordToNotebook(id, term, fields)
            }
        },
        wordInfo = { word, lang -> model.wordInfoLine(word, lang, null) },
        wordInfoVersion = model.lookupsVersion * 31 + model.wordCountsVersion,
        onKnownWord = { _, _ -> },
        history = model.history,
        historySession = model.comicTime.activeSessionId ?: lookup.session,
        onLookedUp = { word, lang ->
            onLookedUp()
            model.recordLookup(word, lang, id)
        },
        cachedLookup = { model.cachedLookup(it, language) },
        lookupWord = { model.lookupWord(it, language) },
        lookupInPopup = { request, lang -> model.lookupInPopup(request, lang) },
        explainKoreanGrammar = { surface, headword, trace -> model.explainKoreanGrammar(surface, headword, trace) },
        ankiState = model.anki,
        onQuickAddAnkiCard = { context, lang ->
            model.review.maker.make(context.copy(picture = panel(), offset = lookup.bubble?.second, chapterSpine = lookup.bubble?.first ?: context.chapterSpine, comic = true), lang)
        },
        onCheckAnkiDuplicate = { word, lang -> model.hasAnkiDuplicate(word, lang) },
        lookupPerformance = lookup.performance,
        popupSettings = model.popupSettings,
        dictionaries = model.dictionaries,
        appPalette = appPalette,
        currentEntry = { lookup.chapter },
        currentChapterIndex = { state.selectionPosition?.chapter ?: 0 },
        playback = null,
        onOpenTools = null,
        onOpenAnki = { word, meaning -> card(word, word.length, null, "", "", meaning) },
        onOpenAnkiGroup = { group, reading, definition ->
            val at = state.selectionPosition
            val length = if (at != null && language.isLatin && state.selectionEnd > at.offset) state.selectionEnd - at.offset
            else group.matchedLength.takeIf { it > 0 } ?: group.term.length
            card(group.term, length, group, reading, definition, "")
        },
        onDismiss = lookup::close,
    )
    lookup.card?.let { context ->
        val back = {
            lookup.card = null
            state.reopen()
        }
        ModalBottomSheet(
            onDismissRequest = back,
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
            containerColor = LocalYedu.current.mantle,
        ) {
            Column(
                Modifier.verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                AnkiDroidCardSheet(
                    cardContext = context,
                    anki = model.anki,
                    onRefreshAnki = model::refreshAnkiConnection,
                    onCheckDuplicate = { word, lang -> model.hasAnkiDuplicate(word, lang) },
                    onAddNoteFields = { lang, fields, headword, ctx, force -> model.addAnkiNoteFields(lang, fields, headword, ctx, force) },
                    onBack = back,
                )
            }
        }
    }
}
