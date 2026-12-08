package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.text.BreakIterator
import java.util.Locale

internal data class ReaderSentence(val position: ReaderPosition, val text: String) {
    val range: IntRange get() = position.offset until position.offset + text.length
}

internal suspend fun LibraryBook.readerSentences(): List<ReaderSentence> {
    val context = currentCoroutineContext()
    val splitter = BreakIterator.getSentenceInstance(Locale.forLanguageTag(language.tag))
    return buildList {
        chapters.forEachIndexed { chapter, entry ->
            entry.forEachParagraph { _, sourceStart, paragraph ->
                context.ensureActive()
                splitter.setText(paragraph)
                var start = splitter.first()
                var end = splitter.next()
                while (end != BreakIterator.DONE) {
                    val part = paragraph.substring(start, end)
                    val leading = part.indexOfFirst { !it.isWhitespace() }
                    if (leading >= 0) {
                        add(ReaderSentence(ReaderPosition(chapter, sourceStart + start + leading), part.trim()))
                    }
                    start = end
                    end = splitter.next()
                }
            }
        }
    }
}

internal suspend fun chapterSentences(
    chapterIndex: Int,
    chapter: ReaderChapter,
    language: BookLanguage,
): List<ReaderSentence> {
    val context = currentCoroutineContext()
    val splitter = BreakIterator.getSentenceInstance(Locale.forLanguageTag(language.tag))
    return buildList {
        chapter.forEachParagraph { _, sourceStart, paragraph ->
            context.ensureActive()
            splitter.setText(paragraph)
            var start = splitter.first()
            var end = splitter.next()
            while (end != BreakIterator.DONE) {
                val part = paragraph.substring(start, end)
                val leading = part.indexOfFirst { !it.isWhitespace() }
                if (leading >= 0) {
                    add(ReaderSentence(ReaderPosition(chapterIndex, sourceStart + start + leading), part.trim()))
                }
                start = end
                end = splitter.next()
            }
        }
    }
}

internal fun List<ReaderSentence>.near(position: ReaderPosition): Int {
    val result = binarySearch {
        val chapter = it.position.chapter.compareTo(position.chapter)
        if (chapter == 0) it.position.offset.compareTo(position.offset) else chapter
    }
    if (result >= 0) return result
    val next = -result - 1
    if (getOrNull(next - 1)?.position?.chapter == position.chapter) return next - 1
    return next.coerceAtMost(lastIndex)
}

@Composable
internal fun VisualNovelCard(
    sentence: ReaderSentence,
    chapter: String,
    index: Int,
    count: Int,
    onPrevious: () -> Unit,
    onNext: () -> Unit,
    onBacklog: () -> Unit,
    onContinue: () -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Visual Novel", "Backlog", onBacklog)
    Column(
        Modifier.fillMaxWidth().background(p.crust, RoundedCornerShape(16.dp)).padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(chapter, color = p.muted, style = MaterialTheme.typography.labelLarge)
        Text(
            sentence.text,
            style = MaterialTheme.typography.headlineSmall.copy(fontFamily = FontFamily.Serif),
        )
        Text("Card ${index + 1} of $count", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        TextButton(onClick = onPrevious, enabled = index > 0) { Text("Previous card") }
        TextButton(onClick = onNext, enabled = index + 1 < count) { Text("Next card") }
    }
    Button(onClick = onContinue) { Text("Read here") }
}

@Composable
internal fun NovelBacklog(
    book: LibraryBook,
    cards: List<ReaderSentence>,
    history: IntArray,
    onBack: () -> Unit,
    onOpen: (Int) -> Unit,
) {
    SectionHeading("Backlog", "Back", onBack)
    history.reversed().forEach { index ->
        val line = cards.getOrNull(index) ?: return@forEach
        ActionRow(line.text, book.chapters[line.position.chapter].title) { onOpen(index) }
    }
}

@Composable
internal fun ReadAloudPreview(
    sentence: ReaderSentence,
    speed: Float,
    onSpeed: (Float) -> Unit,
    onPlay: () -> Unit,
) {
    val p = LocalYedu.current
    var unavailable by rememberSaveable { mutableStateOf(false) }
    SectionHeading("Read aloud")
    Text("Sample playback", style = MaterialTheme.typography.labelLarge, color = p.accentText)
    Text(sentence.text)
    if (unavailable) {
        OperationStatus("The sample voice is unavailable", failed = true)
        Text("Reconnect to use the online voice, or choose another voice in Settings.", color = p.muted)
        Button(onClick = { unavailable = false }) { Text("Retry sample playback") }
        return
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf(0.75f, 1f, 1.25f, 1.5f).forEach { rate ->
            FilterChip(speed == rate, { onSpeed(rate) }, { Text("${rate.toString().removeSuffix(".0")}×") })
        }
    }
    Button(onClick = onPlay) { Text("Play preview") }
    TextButton(onClick = { unavailable = true }) { Text("Preview unavailable voice") }
}

@Composable
internal fun LiveReadAloudSheet(
    state: ReadAloudState,
    onSpeed: (Float) -> Unit,
    onPlayPause: () -> Unit,
    onPrevious: () -> Unit,
    onRestart: () -> Unit,
    onNext: () -> Unit,
    onStop: () -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Read aloud")
    if (state.sourceLabel.isNotBlank()) {
        val countLabel = if (state.totalSentences > 0) " · Sentence ${state.sentenceIndex + 1} of ${state.totalSentences}" else ""
        Text("${state.sourceLabel}$countLabel", style = MaterialTheme.typography.labelLarge, color = p.accentText)
    }
    if (state.sentenceText.isNotBlank()) {
        Text(state.sentenceText)
    }
    state.error?.let { OperationStatus(it, failed = true) }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf(0.75f, 1f, 1.25f, 1.5f, 1.75f, 2f).forEach { rate ->
            FilterChip(
                selected = kotlin.math.abs(state.speed - rate) < 0.01f,
                onClick = { onSpeed(rate) },
                label = { Text("${rate.toString().removeSuffix(".0")}×") },
            )
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        TextButton(onClick = onPrevious, enabled = state.sentenceIndex > 0) { Text("Previous") }
        TextButton(onClick = onRestart, enabled = state.totalSentences > 0) { Text("Restart") }
        Button(onClick = onPlayPause) {
            Text(when {
                state.loading -> "Loading…"
                state.playing -> "Pause"
                state.error != null -> "Retry"
                else -> "Resume"
            })
        }
        TextButton(onClick = onNext, enabled = state.sentenceIndex + 1 < state.totalSentences) { Text("Next") }
        TextButton(onClick = onStop) { Text("Stop", color = p.red) }
    }
}

@Composable
internal fun LivePlaybackControls(
    state: ReadAloudState,
    onPrevious: () -> Unit,
    onRestart: () -> Unit,
    onPlayPause: () -> Unit,
    onNext: () -> Unit,
    onSettings: () -> Unit,
    onStop: () -> Unit,
) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth()) {
        state.error?.let { err ->
            Text(
                err,
                color = p.red,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(horizontal = 14.dp, vertical = 4.dp),
            )
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Previous, "Previous sentence", state.sentenceIndex > 0, onClick = onPrevious)
            GlyphButton(Glyph.Restart, "Restart sentence", state.totalSentences > 0, onClick = onRestart)
            GlyphButton(
                if (state.playing) Glyph.Pause else Glyph.Play,
                if (state.playing) "Pause read aloud" else "Play read aloud",
                onClick = onPlayPause,
            )
            GlyphButton(Glyph.Next, "Next sentence", state.sentenceIndex + 1 < state.totalSentences, onClick = onNext)
            TextButton(onClick = onSettings, modifier = Modifier.weight(1f)) {
                val statusText = buildString {
                    append(if (state.loading) "Loading…" else state.sourceLabel.ifBlank { "Read aloud" })
                    if (state.totalSentences > 0) {
                        append(" · ${state.sentenceIndex + 1}/${state.totalSentences}")
                    }
                    if (kotlin.math.abs(state.speed - 1f) > 0.01f) {
                        append(" · ${state.speed.toString().removeSuffix(".0")}×")
                    }
                }
                Text(statusText, color = p.accentText, maxLines = 1)
            }
            GlyphButton(Glyph.Close, "Stop read aloud", onClick = onStop)
        }
    }
}

@Composable
internal fun PreviewPlaybackControls(
    playing: Boolean,
    hasPrevious: Boolean,
    hasNext: Boolean,
    onPrevious: () -> Unit,
    onPlayPause: () -> Unit,
    onNext: () -> Unit,
    onSettings: () -> Unit,
    onStop: () -> Unit,
) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        GlyphButton(Glyph.Previous, "Previous sentence", hasPrevious, onClick = onPrevious)
        GlyphButton(if (playing) Glyph.Pause else Glyph.Play, if (playing) "Pause preview" else "Resume preview", onClick = onPlayPause)
        GlyphButton(Glyph.Next, "Next sentence", hasNext, onClick = onNext)
        TextButton(onClick = onSettings, modifier = Modifier.weight(1f)) {
            Text("Sample playback", color = p.accentText, maxLines = 1)
        }
        GlyphButton(Glyph.Close, "Stop preview", onClick = onStop)
    }
}

private val SampleTranslations = mapOf(
    "江面起雾时，渡口就只剩下那盏灯了。" to "When fog settled on the river, only that one lamp remained at the crossing.",
    "小船驶进雾里，岸上的声音一下子远了。" to "The little boat slipped into the mist, and the sounds from shore suddenly seemed far away.",
    "阿棠看不见河堤，只能从竹篙入水的声音里分辨船走得有多快。" to "A-Tang could no longer see the riverbank. She could only tell how fast the boat was moving by the sound of the bamboo pole entering the water.",
    "院子裡的桂花還沒開，風已經帶著一點甜味了。" to "The osmanthus in the courtyard had yet to flower, but the wind already carried a trace of sweetness.",
    "새벽이 되자 바다는 어제와는 다른 빛을 띠었다." to "At dawn the sea took on a different color from the day before.",
    "길 끝의 등대만이 아직 밤을 기억하는 듯했다." to "Only the lighthouse at the end of the road seemed to remember the night.",
)

@Composable
internal fun ReaderTranslationPreview(sentence: ReaderSentence, onOpen: () -> Unit) {
    val p = LocalYedu.current
    var unavailable by rememberSaveable(sentence.position.chapter, sentence.position.offset) { mutableStateOf(false) }
    val ready by produceState(false, sentence, unavailable) {
        value = false
        if (!unavailable) {
            delay(300)
            value = true
        }
    }
    SectionHeading("Sentence translation")
    Text(sentence.text, color = p.muted)
    val translation = SampleTranslations[sentence.text]
    when {
        unavailable -> {
            OperationStatus("The sample translation model is unavailable", failed = true)
            TextButton(onClick = { unavailable = false }) { Text("Retry sample translation") }
        }
        !ready -> Text("Preparing translation…", color = p.muted)
        translation == null -> Text("No sample translation for this sentence.", color = p.muted)
        else -> Text(translation, style = MaterialTheme.typography.bodyLarge)
    }
    if (ready && !unavailable) TextButton(onClick = { unavailable = true }) { Text("Preview missing model") }
    ActionRow("Open in reader", glyph = Glyph.Open, onClick = onOpen)
}

@Composable
internal fun ReaderSessionStats(
    seconds: Int,
    chars: Int,
    pages: Int,
    chapter: Int,
    total: Int,
    bookTotals: BookReadingTotals,
) {
    val numberFormat = java.text.NumberFormat.getIntegerInstance()
    val formatDuration: (Int) -> String = { s ->
        when {
            s < 60 -> "${s}s"
            s < 3600 -> "${s / 60}m ${s % 60}s"
            else -> "${s / 3600}h ${(s % 3600) / 60}m"
        }
    }
    SectionHeading("Reading session")
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Metric(formatDuration(seconds), "Time reading", Modifier.weight(1f))
        Metric(numberFormat.format(chars), "Characters", Modifier.weight(1f))
        Metric(pages.toString(), "Page turns", Modifier.weight(1f))
    }
    if (seconds >= 15 && chars > 0) {
        val cpm = ((chars.toDouble() * 60.0) / seconds).toInt()
        Text("Session speed · ${numberFormat.format(cpm)} chars/min", color = LocalYedu.current.muted)
    }
    if (bookTotals.seconds > 0 || bookTotals.chars > 0) {
        SectionHeading("This book")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Metric(formatDuration(bookTotals.seconds), "Total time", Modifier.weight(1f))
            Metric(numberFormat.format(bookTotals.chars), "Total chars", Modifier.weight(1f))
        }
    }
    Text("Chapter ${chapter + 1} of $total", color = LocalYedu.current.muted)
}
