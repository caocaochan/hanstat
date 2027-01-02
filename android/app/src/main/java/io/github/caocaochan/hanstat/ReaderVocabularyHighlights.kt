package io.github.caocaochan.hanstat

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.HighlightSpan
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal enum class VocabularyHighlightMode(val label: String) {
    Off("Off"), Unknown("Unknown words"), Anki("Anki status"),
}

internal enum class VocabularyDecoration(val label: String, val wireName: String) {
    Underline("Underline", "underline"), Background("Background", "background"),
}

internal enum class VocabularyMark(val wireName: String, val label: String) {
    Unseen("yedu-vocab-unseen", "Not in Anki"),
    New("yedu-vocab-new", "New"),
    Learning("yedu-vocab-learning", "Learning"),
    Young("yedu-vocab-young", "Young"),
    Mature("yedu-vocab-mature", "Mature"),
}

internal val DEFAULT_ANKI_HIGHLIGHT_MARKS: Set<VocabularyMark> = setOf(
    VocabularyMark.Unseen,
    VocabularyMark.New,
    VocabularyMark.Learning,
    VocabularyMark.Young,
)

internal data class VocabularyOverlay(
    val decoration: VocabularyDecoration = VocabularyDecoration.Underline,
    val ranges: Map<VocabularyMark, List<IntRange>> = emptyMap(),
)

private data class MarkedWord(val term: String, val mark: VocabularyMark)
private data class ChapterMarks(
    val key: Any,
    val ranges: Map<VocabularyMark, List<IntRange>>,
)

internal fun loadVocabHighlightMode(prefs: SharedPreferences): VocabularyHighlightMode {
    val name = prefs.getString("vocab_highlight_mode", null)
    return VocabularyHighlightMode.entries.firstOrNull { it.name == name } ?: VocabularyHighlightMode.Off
}

internal fun loadVocabHighlightDecoration(prefs: SharedPreferences): VocabularyDecoration {
    val name = prefs.getString("vocab_highlight_decoration", null)
    return VocabularyDecoration.entries.firstOrNull { it.name == name } ?: VocabularyDecoration.Underline
}

internal fun loadVocabAnkiMarks(prefs: SharedPreferences): Set<VocabularyMark> {
    val raw = prefs.getString("vocab_anki_marks", null) ?: return DEFAULT_ANKI_HIGHLIGHT_MARKS
    if (raw.isBlank()) return emptySet()
    return raw.split(',')
        .mapNotNull { token -> VocabularyMark.entries.firstOrNull { it.name == token } }
        .toSet()
}

internal fun saveVocabAnkiMarks(prefs: SharedPreferences, marks: Set<VocabularyMark>, context: Context? = null) {
    val prev = loadVocabAnkiMarks(prefs)
    prefs.edit { putString("vocab_anki_marks", marks.joinToString(",") { it.name }) }
    if (context != null && marks != prev) {
        SyncHooks.touchSettingTs(context, "reader_prefs")
    }
}

internal fun saveVocabHighlightPrefs(
    prefs: SharedPreferences,
    mode: VocabularyHighlightMode,
    decoration: VocabularyDecoration,
    context: Context? = null,
) {
    val prevMode = loadVocabHighlightMode(prefs)
    val prevDec = loadVocabHighlightDecoration(prefs)
    prefs.edit {
        putString("vocab_highlight_mode", mode.name)
        putString("vocab_highlight_decoration", decoration.name)
    }
    if (context != null && (mode != prevMode || decoration != prevDec)) {
        SyncHooks.touchSettingTs(context, "reader_prefs")
    }
}

@Composable
internal fun VocabularyHighlightPanel(
    mode: VocabularyHighlightMode,
    decoration: VocabularyDecoration,
    ankiMarks: Set<VocabularyMark> = DEFAULT_ANKI_HIGHLIGHT_MARKS,
    onMode: (VocabularyHighlightMode) -> Unit,
    onDecoration: (VocabularyDecoration) -> Unit,
    onAnkiMarks: (Set<VocabularyMark>) -> Unit = {},
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Vocabulary highlighting", "Back", onBack)
    AnalysisChoices("Words to highlight", VocabularyHighlightMode.entries.map { it.label }, mode.label) { label ->
        onMode(VocabularyHighlightMode.entries.first { it.label == label })
    }
    if (mode == VocabularyHighlightMode.Anki) {
        Text("Statuses to mark", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = p.muted)
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            val colors = p.wordColors
            VocabularyMark.entries.forEachIndexed { idx, mark ->
                val selected = mark in ankiMarks
                val dot = colors.getOrElse(idx) { p.accent }
                FilterChip(
                    selected = selected,
                    onClick = {
                        val next = if (selected) ankiMarks - mark else ankiMarks + mark
                        onAnkiMarks(next)
                    },
                    showCheckmark = true,
                    label = {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            if (!BuildConfig.EREADER_BUILD) {
                                Box(Modifier.size(8.dp).background(dot, CircleShape))
                            }
                            Text(mark.label)
                        }
                    },
                )
            }
        }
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
    vocabVersion: Int,
    highlightChapter: (suspend (String, BookLanguage, VocabularyHighlightMode) -> List<HighlightSpan>)?,
    known: Set<String>,
    cards: List<PreviewAnkiCard>,
    page: ReaderPage?,
    continuous: Boolean = false,
    ankiMarks: Set<VocabularyMark> = DEFAULT_ANKI_HIGHLIGHT_MARKS,
    unrevealedSpoilers: List<IntRange> = emptyList(),
): VocabularyOverlay {
    val useRust = chapter.source != null && highlightChapter != null
    val fallbackWords = remember(useRust, language, mode, known, cards) {
        if (useRust) return@remember emptyList()
        val cardWords = cards.mapTo(hashSetOf()) { it.front }
        when (mode) {
            VocabularyHighlightMode.Off -> emptyList()
            VocabularyHighlightMode.Unknown -> PreviewWords.filter { it.language == language && it.id !in known }
                .map { MarkedWord(it.term, VocabularyMark.Unseen) }
            VocabularyHighlightMode.Anki -> PreviewWords.filter { it.language == language }.map { word ->
                val mark = when {
                    word.id in known -> VocabularyMark.Young
                    word.term in cardWords -> VocabularyMark.New
                    else -> VocabularyMark.Unseen
                }
                MarkedWord(word.term, mark)
            }
        }.sortedByDescending { it.term.length }
    }
    val key: Any = remember(chapter, mode, vocabVersion, useRust, fallbackWords) {
        if (useRust) Triple(chapter, mode, vocabVersion) else Pair(chapter, fallbackWords)
    }
    val marks by produceState<ChapterMarks?>(null, key) {
        if (mode == VocabularyHighlightMode.Off) {
            value = null
            return@produceState
        }
        value = if (useRust) {
            val rawText = chapter.source.original
            if (rawText.isEmpty()) {
                null
            } else {
                val spans = highlightChapter.invoke(rawText, language, mode)
                ChapterMarks(key, groupHighlightSpans(spans))
            }
        } else if (fallbackWords.isEmpty()) {
            null
        } else {
            withContext(Dispatchers.Default) {
                ChapterMarks(key, chapter.markWords(fallbackWords))
            }
        }
    }
    // Hoist status & spoiler filtering out of the per-page dependency so page turns never re-scan all spans.
    val spoilerFiltered = remember(key, marks, ankiMarks, unrevealedSpoilers) {
        val raw = marks?.takeIf { it.key == key }?.ranges
        if (raw == null || raw.isEmpty()) {
            emptyMap()
        } else {
            val statusFiltered = if (mode == VocabularyHighlightMode.Anki) {
                raw.filterKeys { it in ankiMarks }
            } else {
                raw
            }
            if (unrevealedSpoilers.isEmpty()) {
                statusFiltered
            } else {
                statusFiltered.mapValues { (_, spans) ->
                    spans.filter { span ->
                        unrevealedSpoilers.none { sp -> span.first <= sp.last && span.last >= sp.first }
                    }
                }.filterValues { it.isNotEmpty() }
            }
        }
    }
    return remember(spoilerFiltered, decoration) {
        if (spoilerFiltered.isEmpty()) {
            VocabularyOverlay(decoration)
        } else {
            // NativePageView binary-searches the chapter's sorted spans directly per line
            // in both paged and continuous modes, so page turns never re-filter or invalidate
            // the page RenderNode cache.
            VocabularyOverlay(decoration, spoilerFiltered)
        }
    }
}

private fun groupHighlightSpans(spans: List<HighlightSpan>): Map<VocabularyMark, List<IntRange>> {
    if (spans.isEmpty()) return emptyMap()
    val grouped = HashMap<VocabularyMark, MutableList<IntRange>>(5)
    for (span in spans) {
        val start = span.start.toInt()
        val endExclusive = span.end.toInt()
        if (endExclusive <= start) continue
        val mark = when (span.status.toInt()) {
            0 -> VocabularyMark.Unseen
            1 -> VocabularyMark.New
            2 -> VocabularyMark.Learning
            3 -> VocabularyMark.Young
            4 -> VocabularyMark.Mature
            else -> continue
        }
        grouped.getOrPut(mark, ::ArrayList).add(start until endExclusive)
    }
    return grouped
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
    return ranges.mapValues { (_, list) -> list.sortedBy { it.first } }
}
