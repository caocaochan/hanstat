package io.github.caocaochan.hanstat

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal enum class VocabularyHighlightMode(val label: String) {
    Off("Off"), Unknown("Unknown words"), Anki("Sample Anki status"),
}

internal enum class VocabularyDecoration(val label: String, val wireName: String) {
    Underline("Underline", "underline"), Background("Background", "background"),
}

internal enum class VocabularyMark(val wireName: String) {
    Unseen("yedu-vocab-unseen"), Card("yedu-vocab-card"), Known("yedu-vocab-known"),
}

internal data class VocabularyOverlay(
    val decoration: VocabularyDecoration = VocabularyDecoration.Underline,
    val ranges: Map<VocabularyMark, List<IntRange>> = emptyMap(),
)

private data class MarkedWord(val term: String, val mark: VocabularyMark)
private data class ChapterMarks(
    val chapter: ReaderChapter,
    val words: List<MarkedWord>,
    val ranges: Map<VocabularyMark, List<IntRange>>,
)

@Composable
internal fun VocabularyHighlightPanel(
    mode: VocabularyHighlightMode,
    decoration: VocabularyDecoration,
    onMode: (VocabularyHighlightMode) -> Unit,
    onDecoration: (VocabularyDecoration) -> Unit,
    onBack: () -> Unit,
) {
    SectionHeading("Vocabulary highlighting", "Back", onBack)
    AnalysisChoices("Words to highlight", VocabularyHighlightMode.entries.map { it.label }, mode.label) { label ->
        onMode(VocabularyHighlightMode.entries.first { it.label == label })
    }
    if (mode != VocabularyHighlightMode.Off) {
        AnalysisChoices("Highlight style", VocabularyDecoration.entries.map { it.label }, decoration.label) { label ->
            onDecoration(VocabularyDecoration.entries.first { it.label == label })
        }
    }
}

@Composable
internal fun vocabularyOverlay(
    chapter: ReaderChapter,
    language: BookLanguage,
    mode: VocabularyHighlightMode,
    decoration: VocabularyDecoration,
    known: Set<String>,
    cards: List<PreviewAnkiCard>,
    page: ReaderPage?,
): VocabularyOverlay {
    val words = remember(language, mode, known, cards) {
        val cardWords = cards.mapTo(hashSetOf()) { it.front }
        when (mode) {
            VocabularyHighlightMode.Off -> emptyList()
            VocabularyHighlightMode.Unknown -> PreviewWords.filter { it.language == language && it.id !in known }
                .map { MarkedWord(it.term, VocabularyMark.Unseen) }
            VocabularyHighlightMode.Anki -> PreviewWords.filter { it.language == language }.map { word ->
                val mark = when {
                    word.id in known -> VocabularyMark.Known
                    word.term in cardWords -> VocabularyMark.Card
                    else -> VocabularyMark.Unseen
                }
                MarkedWord(word.term, mark)
            }
        }.sortedByDescending { it.term.length }
    }
    val marks by produceState<ChapterMarks?>(null, chapter, words) {
        value = if (words.isEmpty()) null else withContext(Dispatchers.Default) {
            ChapterMarks(chapter, words, chapter.markWords(words))
        }
    }
    return remember(chapter, words, marks, page, decoration) {
        val ranges = marks?.takeIf { it.chapter == chapter && it.words == words }?.ranges
        if (page == null || ranges == null) VocabularyOverlay(decoration)
        else VocabularyOverlay(decoration, ranges.mapValues { (_, spans) ->
            val after = page.next ?: Int.MAX_VALUE
            spans.filter { it.first < after && it.last >= page.start }
        })
    }
}

private suspend fun ReaderChapter.markWords(words: List<MarkedWord>): Map<VocabularyMark, List<IntRange>> {
    val context = currentCoroutineContext()
    val ranges = mutableMapOf<VocabularyMark, MutableList<IntRange>>()
    forEachParagraph { _, sourceStart, paragraph ->
        context.ensureActive()
        val occupied = BooleanArray(paragraph.length)
        words.forEach { (term, mark) ->
            var start = paragraph.indexOf(term)
            while (start >= 0) {
                val end = start + term.length
                if ((start until end).none { occupied[it] }) {
                    occupied.fill(true, start, end)
                    ranges.getOrPut(mark, ::mutableListOf).add((sourceStart + start) until (sourceStart + end))
                }
                start = paragraph.indexOf(term, end)
            }
        }
    }
    return ranges
}
