package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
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
    YeduSegmentedControl(
        options = listOf(0.75f, 1f, 1.25f, 1.5f),
        selectedOption = speed,
        label = { "${it.toString().removeSuffix(".0")}×" },
        onSelect = onSpeed,
    )
    Button(onClick = onPlay) { Text("Play preview") }
    TextButton(onClick = { unavailable = true }) { Text("Preview unavailable voice") }
}

@Composable
internal fun LiveReadAloudSheet(
    state: ReadAloudState,
    nativeAudioLabel: String? = null,
    tapToJump: Boolean = false,
    onTapToJump: ((Boolean) -> Unit)? = null,
    voiceProfiles: List<io.github.caocaochan.hanstat.readerbridge.AudioProfileSummary> = emptyList(),
    selectedProfileId: String? = null,
    onSelectProfile: ((String?) -> Unit)? = null,
    chapterLabels: List<Pair<Int, String>> = emptyList(),
    canPregenerate: Boolean = false,
    onPregenerateChapters: (suspend (Set<Int>, (Int, Int) -> Unit) -> Result<Int>)? = null,
    onSleepTimer: ((SleepTimerPreset) -> Unit)? = null,
    onSpeed: (Float) -> Unit,
    onPlayPause: () -> Unit,
    onPrevious: () -> Unit,
    onRestart: () -> Unit,
    onNext: () -> Unit,
    onStop: () -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Read aloud")
    val isDeviceTts = state.sourceLabel.startsWith("TTS ·") || state.sourceLabel == "Device TTS"
    val usingNative = nativeAudioLabel != null && selectedProfileId == null && !isDeviceTts &&
        (state.sourceLabel == nativeAudioLabel || state.sourceLabel.contains("audio", ignoreCase = true) || state.sourceLabel.contains("narration", ignoreCase = true))
    val activeSource = state.sourceLabel.ifBlank { nativeAudioLabel.orEmpty() }
    if (activeSource.isNotBlank()) {
        val countLabel = if (state.totalSentences > 0) " · Sentence ${state.sentenceIndex + 1} of ${state.totalSentences}" else ""
        Text("$activeSource$countLabel", style = MaterialTheme.typography.labelLarge, color = p.accentText)
        if (usingNative) {
            Text(
                "Using built-in $activeSource instead of TTS for this chapter.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        }
    }
    if (state.sentenceText.isNotBlank()) {
        Text(state.sentenceText)
    }
    state.error?.let { OperationStatus(it, failed = true) }
    ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf(0.75f, 1f, 1.25f, 1.5f, 1.75f, 2f).forEach { rate ->
            FilterChip(
                selected = kotlin.math.abs(state.speed - rate) < 0.01f,
                onClick = { onSpeed(rate) },
                label = { Text("${rate.toString().removeSuffix(".0")}×", maxLines = 1) },
            )
        }
    }
    if (onTapToJump != null) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = tapToJump,
                onClick = { onTapToJump(!tapToJump) },
                label = { Text(if (tapToJump) "Tap text to jump: On" else "Tap text to jump") },
                showCheckmark = true,
            )
        }
    }
    if ((voiceProfiles.size > 1 || (nativeAudioLabel != null && voiceProfiles.isNotEmpty())) && onSelectProfile != null) {
        Text("Audio source", style = MaterialTheme.typography.labelMedium, color = p.muted)
        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = selectedProfileId == null,
                onClick = { onSelectProfile(null) },
                label = { Text(nativeAudioLabel ?: "Auto", maxLines = 1) },
            )
            voiceProfiles.forEach { profile ->
                FilterChip(
                    selected = selectedProfileId == profile.profileId,
                    onClick = { onSelectProfile(profile.profileId) },
                    label = { Text("${profile.label} (${profile.cachedClips})", maxLines = 1) },
                )
            }
        }
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        TextButton(onClick = onPrevious, enabled = state.sentenceIndex > 0) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Symbol(Glyph.Previous, if (state.sentenceIndex > 0) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                Text("Previous")
            }
        }
        TextButton(onClick = onRestart, enabled = state.totalSentences > 0) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Symbol(Glyph.Replay, if (state.totalSentences > 0) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                Text("Restart")
            }
        }
        Button(onClick = onPlayPause) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                val playGlyph = when {
                    state.loading -> null
                    state.playing -> Glyph.Pause
                    state.error != null -> Glyph.Refresh
                    else -> Glyph.Play
                }
                if (playGlyph != null) Symbol(playGlyph, p.onAccent, 16)
                Text(when {
                    state.loading -> "Loading…"
                    state.playing -> "Pause"
                    state.error != null -> "Retry"
                    else -> "Resume"
                })
            }
        }
        TextButton(onClick = onNext, enabled = state.sentenceIndex + 1 < state.totalSentences) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Next")
                Symbol(Glyph.Next, if (state.sentenceIndex + 1 < state.totalSentences) p.accentText else p.muted.copy(alpha = 0.45f), 16)
            }
        }
        TextButton(onClick = onStop) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Symbol(Glyph.Stop, p.red, 16)
                Text("Stop", color = p.red)
            }
        }
    }
    if (onSleepTimer != null) {
        var customMins by rememberSaveable { mutableStateOf("") }
        HorizontalDivider(color = p.border.soft(0.6f))
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Sleep timer", style = MaterialTheme.typography.labelMedium, color = p.muted)
            state.sleepTimerBadge?.let { badge ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Symbol(Glyph.SleepTimer, p.accentText, 14)
                    Text(badge, style = MaterialTheme.typography.labelMedium, color = p.accentText)
                }
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            val presets: List<Pair<String, SleepTimerPreset>> = listOf(
                "Off" to SleepTimerPreset.Off,
                "15 min" to SleepTimerPreset.Minutes(15),
                "30 min" to SleepTimerPreset.Minutes(30),
                "45 min" to SleepTimerPreset.Minutes(45),
                "60 min" to SleepTimerPreset.Minutes(60),
                "End of chapter" to SleepTimerPreset.EndOfChapter,
            )
            presets.forEach { (lbl, preset) ->
                FilterChip(
                    selected = state.sleepTimerPreset == preset,
                    onClick = { onSleepTimer(preset) },
                    label = { Text(lbl) },
                )
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            androidx.compose.material3.OutlinedTextField(
                value = customMins,
                onValueChange = { customMins = it.filter(Char::isDigit).take(3) },
                label = { Text("Custom minutes (1–180)") },
                singleLine = true,
                modifier = Modifier.weight(1f),
                shape = RoundedCornerShape(10.dp),
            )
            TextButton(
                enabled = customMins.toIntOrNull()?.let { it in 1..180 } == true,
                onClick = {
                    customMins.toIntOrNull()?.takeIf { it in 1..180 }?.let { mins ->
                        onSleepTimer(SleepTimerPreset.Minutes(mins))
                        customMins = ""
                    }
                },
            ) { Text("Set") }
        }
    }
    if (canPregenerate && onPregenerateChapters != null && chapterLabels.isNotEmpty()) {
        val scope = androidx.compose.runtime.rememberCoroutineScope()
        var showPregen by rememberSaveable { mutableStateOf(false) }
        var pickedSpines by rememberSaveable { mutableStateOf(listOf(state.spine)) }
        var genRunning by rememberSaveable { mutableStateOf(false) }
        var genDone by rememberSaveable { mutableStateOf(0) }
        var genTotal by rememberSaveable { mutableStateOf(0) }
        var genMsg by rememberSaveable { mutableStateOf<String?>(null) }
        HorizontalDivider(color = p.border.soft(0.6f))
        TextButton(onClick = { showPregen = !showPregen }) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Symbol(if (showPregen) Glyph.Collapse else Glyph.Expand, p.accentText, 16)
                Text(if (showPregen) "Hide chapter pre-generation" else "Pre-generate chapters (${pickedSpines.size} selected)")
            }
        }
        if (genRunning) {
            val frac = if (genTotal > 0) genDone.toFloat() / genTotal else 0f
            Text("Generating: $genDone / $genTotal sentences…", style = MaterialTheme.typography.bodySmall, color = p.muted)
            androidx.compose.material3.LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth())
        }
        genMsg?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = p.accentText) }
        if (showPregen) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onClick = { pickedSpines = chapterLabels.map { it.first } }) { Text("All") }
                TextButton(onClick = { pickedSpines = emptyList() }) { Text("None") }
                androidx.compose.foundation.layout.Spacer(Modifier.weight(1f))
                Button(
                    enabled = !genRunning && pickedSpines.isNotEmpty(),
                    onClick = {
                        genRunning = true
                        genDone = 0
                        genTotal = 0
                        genMsg = null
                        val targets = pickedSpines.toSet()
                        scope.launch {
                            val res = onPregenerateChapters(targets) { d, t ->
                                genDone = d
                                genTotal = t
                            }
                            genRunning = false
                            genMsg = res.fold(
                                onSuccess = { added -> "Ready · Synthesized $added new clips." },
                                onFailure = { err -> err.localizedMessage ?: "Pre-generation failed." },
                            )
                        }
                    },
                ) { Text("Generate (${pickedSpines.size})") }
            }
            chapterLabels.forEach { (spine, title) ->
                val checked = spine in pickedSpines
                AnalysisCheckRow(title, null, checked) { on ->
                    pickedSpines = if (on) (pickedSpines + spine).distinct() else pickedSpines - spine
                }
            }
        }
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
            GlyphButton(Glyph.Previous, "Previous sentence", enabled = state.sentenceIndex > 0, onClick = onPrevious)
            GlyphButton(Glyph.Replay, "Restart sentence", enabled = state.totalSentences > 0, onClick = onRestart)
            GlyphButton(
                if (state.playing) Glyph.Pause else Glyph.Play,
                if (state.playing) "Pause read aloud" else "Play read aloud",
                onClick = onPlayPause,
            )
            GlyphButton(Glyph.Next, "Next sentence", enabled = state.sentenceIndex + 1 < state.totalSentences, onClick = onNext)
            TextButton(
                onClick = onSettings,
                modifier = Modifier.weight(1f),
                contentPadding = PaddingValues(horizontal = 4.dp),
            ) {
                val statusText = buildString {
                    append(if (state.loading) "Loading…" else state.sourceLabel.ifBlank { "Read aloud" })
                    if (state.totalSentences > 0) {
                        append(" · ${state.sentenceIndex + 1}/${state.totalSentences}")
                    }
                    if (kotlin.math.abs(state.speed - 1f) > 0.01f) {
                        append(" · ${state.speed.toString().removeSuffix(".0")}×")
                    }
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(statusText, Modifier.weight(1f, fill = false), color = p.accentText, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    state.sleepTimerBadge?.let { badge ->
                        Text("·", color = p.accentText, maxLines = 1)
                        Symbol(Glyph.SleepTimer, p.accentText, 13)
                        Text(badge, color = p.accentText, maxLines = 1)
                    }
                }
            }
            GlyphButton(Glyph.Stop, "Stop read aloud", onClick = onStop)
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
        GlyphButton(Glyph.Previous, "Previous sentence", enabled = hasPrevious, onClick = onPrevious)
        GlyphButton(if (playing) Glyph.Pause else Glyph.Play, if (playing) "Pause preview" else "Resume preview", onClick = onPlayPause)
        GlyphButton(Glyph.Next, "Next sentence", enabled = hasNext, onClick = onNext)
        TextButton(
            onClick = onSettings,
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(horizontal = 4.dp),
        ) {
            Text("Sample playback", color = p.accentText, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        GlyphButton(Glyph.Stop, "Stop preview", onClick = onStop)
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
    ActionRow("Open in reader", glyph = Glyph.Reader, onClick = onOpen)
}

@Composable
internal fun ReaderSessionStats(
    seconds: Int,
    chars: Int,
    pages: Int,
    chapter: Int,
    total: Int,
    bookTotals: BookReadingTotals,
    language: BookLanguage = BookLanguage.Simplified,
    listenSeconds: Int = 0,
    listenChars: Int = 0,
    audioSeconds: Double = 0.0,
    audioChars: Int = 0,
    todaySummary: TodayReadingSummary = TodayReadingSummary(),
    languageTotals: LanguageReadingTotals = LanguageReadingTotals(),
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(),
    bottomBarSettings: ReaderBottomBarSettings = ReaderBottomBarSettings(),
    timerPaused: Boolean = false,
    onTogglePause: () -> Unit = {},
    onDiscardSession: () -> Unit = {},
    onUpdateTrackerSettings: ((ReadingTrackerSettings) -> ReadingTrackerSettings) -> Unit = {},
    onUpdateBottomBarSettings: ((ReaderBottomBarSettings) -> ReaderBottomBarSettings) -> Unit = {},
) {
    val p = LocalYedu.current
    val nf = java.text.NumberFormat.getIntegerInstance()
    val unit = language.countUnitShort
    val unitShort = language.speedUnitShort
    val speedAudio = trackerSettings.speedAudio
    val goalListening = trackerSettings.goalListening
    var confirmDiscard by rememberSaveable { mutableStateOf(false) }
    var showSettings by rememberSaveable { mutableStateOf(false) }

    SectionHeading("Reading statistics", if (showSettings) "Done" else "Settings") { showSettings = !showSettings }

    // Manual pause / resume & discard controls
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        FilterChip(
            selected = !timerPaused,
            onClick = onTogglePause,
            leadingIcon = {
                Symbol(if (timerPaused) Glyph.Play else Glyph.Pause, if (!timerPaused) p.accentText else p.text, 16)
            },
            label = { Text(if (timerPaused) "Resume timer" else "Pause timer") },
        )
        if (seconds > 0 || chars > 0 || listenSeconds > 0 || audioChars > 0) {
            TextButton(onClick = { confirmDiscard = true }) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Symbol(Glyph.Delete, p.red, 16)
                    Text("Discard session", color = p.red)
                }
            }
        }
    }

    // Live summary rows: This session / Today / This book / All books
    val sessionEffSecs = if (goalListening) seconds + listenSeconds else seconds
    val sessionEffChars = if (goalListening) chars + listenChars else chars
    val sessionSpeed = if (speedAudio) {
        computeSpeedCpm(chars + audioChars, seconds.toDouble() + audioSeconds)
    } else {
        computeSpeedCpm(chars, seconds.toDouble())
    }
    val sessionReadOnlySpeed = computeSpeedCpm(chars, seconds.toDouble())
    val sessionAudioOnlySpeed = computeSpeedCpm(audioChars, audioSeconds)
    val anyListening = listenSeconds > 0 || todaySummary.listenSecondsToday > 0 ||
        bookTotals.listenSeconds > 0 || languageTotals.listenSeconds > 0

    StatsTableRow(
        label = "This session",
        time = formatReadingDuration(sessionEffSecs),
        chars = nf.format(sessionEffChars),
        speed = sessionSpeed?.let { "${nf.format(it)} $unitShort" } ?: "—",
        speedSplit = if (speedAudio && sessionReadOnlySpeed != null && sessionAudioOnlySpeed != null) {
            "Read ${nf.format(sessionReadOnlySpeed)} · Audio ${nf.format(sessionAudioOnlySpeed)}"
        } else null,
        listening = if (anyListening && listenSeconds > 0) formatReadingDuration(listenSeconds) else null,
    )
    HorizontalDivider(color = p.border.soft(0.4f))
    val todayEffSecs = todaySummary.effectiveSeconds(goalListening)
    val todayEffChars = todaySummary.effectiveChars(goalListening)
    StatsTableRow(
        label = "Today",
        time = formatReadingDuration(todayEffSecs),
        chars = nf.format(todayEffChars),
        speed = todaySummary.speedCpm(speedAudio)?.let { "${nf.format(it)} $unitShort" } ?: "—",
        listening = if (anyListening && todaySummary.listenSecondsToday > 0) formatReadingDuration(todaySummary.listenSecondsToday) else null,
    )
    HorizontalDivider(color = p.border.soft(0.4f))
    StatsTableRow(
        label = "This book",
        time = formatReadingDuration(bookTotals.effectiveSeconds(goalListening)),
        chars = nf.format(bookTotals.effectiveChars(goalListening)),
        speed = bookTotals.speedCpm(speedAudio)?.let { "${nf.format(it)} $unitShort" } ?: "—",
        listening = if (anyListening && bookTotals.listenSeconds > 0) formatReadingDuration(bookTotals.listenSeconds) else null,
    )
    HorizontalDivider(color = p.border.soft(0.4f))
    StatsTableRow(
        label = "All ${language.groupLabel} books",
        time = formatReadingDuration(languageTotals.effectiveSeconds(goalListening)),
        chars = nf.format(languageTotals.effectiveChars(goalListening)),
        speed = languageTotals.speedCpm(speedAudio)?.let { "${nf.format(it)} $unitShort" } ?: "—",
        listening = if (anyListening && languageTotals.listenSeconds > 0) formatReadingDuration(languageTotals.listenSeconds) else null,
    )

    // Today's goal progress & streaks
    val hasTimeGoal = trackerSettings.dailyGoalMinutes > 0
    val hasCharGoal = trackerSettings.dailyGoalChars > 0
    if (hasTimeGoal || hasCharGoal) {
        val progress = dailyGoalProgress(
            todayEffSecs, todayEffChars, trackerSettings.dailyGoalMinutes, trackerSettings.dailyGoalChars,
        )
        val goalDesc = buildList {
            if (hasTimeGoal) add("${todayEffSecs / 60} / ${trackerSettings.dailyGoalMinutes} min")
            if (hasCharGoal) add("${nf.format(todayEffChars)} / ${nf.format(trackerSettings.dailyGoalChars)} $unit")
        }.joinToString(" · ")
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Daily goal · $goalDesc", style = MaterialTheme.typography.labelSmall, color = p.muted)
                val streak = if (todaySummary.longestStreakDays > todaySummary.streakDays) {
                    "${todaySummary.streakDays}d streak (best ${todaySummary.longestStreakDays}d)"
                } else {
                    "${todaySummary.streakDays}d streak"
                }
                Text(streak, style = MaterialTheme.typography.labelSmall, color = p.tealText)
            }
            ProgressLine(progress, p.teal, Modifier.fillMaxWidth())
        }
    }

    // Measured speed & book metadata
    val measured = languageTotals.measuredCpm30d
    val manual = trackerSettings.manualCpm(language)
    val speedNote = when {
        manual > 0 -> "Reading time estimates use manual speed (${nf.format(manual)} $unitShort)."
        measured != null -> "30-day measured speed: ${nf.format(measured)} $unitShort${if (speedAudio) " (including read aloud)" else ""}."
        else -> "Chapter ${chapter + 1} of $total · $pages page turns this session."
    }
    Text(speedNote, style = MaterialTheme.typography.bodySmall, color = p.muted)
    if (bookTotals.firstDayEpoch != null) {
        val started = java.time.LocalDate.ofEpochDay(bookTotals.firstDayEpoch).toString()
        Text(
            "Book started $started · ${bookTotals.daysRead} ${if (bookTotals.daysRead == 1) "day" else "days"} read · Chapter ${chapter + 1} of $total",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
    }

    if (showSettings) {
        SectionHeading("Reading speed & timer")
        AnalysisCheckRow(
            "Include read aloud in reading speed",
            "Add each completed read-aloud sentence's characters and audio length at playback speed",
            trackerSettings.speedAudio,
        ) { on -> onUpdateTrackerSettings { it.copy(speedAudio = on) } }
        AnalysisCheckRow(
            "Count listening (read aloud) as reading time",
            "Include Read Aloud time toward your daily goal and totals",
            trackerSettings.goalListening,
        ) { on -> onUpdateTrackerSettings { it.copy(goalListening = on) } }
        AnalysisCheckRow(
            "Start timer when a book opens",
            "When off, start timing manually from this panel",
            trackerSettings.autoStartTimer,
        ) { on -> onUpdateTrackerSettings { it.copy(autoStartTimer = on) } }
        AnalysisCheckRow(
            "Reading session summary popup",
            "Show a summary card when you stop tracking or leave the reader after more than 5 minutes",
            trackerSettings.sessionSummaryPopup,
        ) { on -> onUpdateTrackerSettings { it.copy(sessionSummaryPopup = on) } }

        SectionHeading("Bottom bar items")
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            FilterChip(bottomBarSettings.pageNumber, { onUpdateBottomBarSettings { it.copy(pageNumber = !it.pageNumber) } }, { Text("Page number") }, showCheckmark = true)
            FilterChip(bottomBarSettings.goalBar, { onUpdateBottomBarSettings { it.copy(goalBar = !it.goalBar) } }, { Text("Goal hairline") }, showCheckmark = true)
            FilterChip(bottomBarSettings.sessionTime, { onUpdateBottomBarSettings { it.copy(sessionTime = !it.sessionTime) } }, { Text("Session time") }, showCheckmark = true)
            FilterChip(bottomBarSettings.sessionChars, { onUpdateBottomBarSettings { it.copy(sessionChars = !it.sessionChars) } }, { Text("Session chars") }, showCheckmark = true)
            FilterChip(bottomBarSettings.sessionSpeed, { onUpdateBottomBarSettings { it.copy(sessionSpeed = !it.sessionSpeed) } }, { Text("Session speed") }, showCheckmark = true)
            FilterChip(bottomBarSettings.chapterTimeLeft, { onUpdateBottomBarSettings { it.copy(chapterTimeLeft = !it.chapterTimeLeft) } }, { Text("Chapter time left") }, showCheckmark = true)
            FilterChip(bottomBarSettings.bookTimeLeft, { onUpdateBottomBarSettings { it.copy(bookTimeLeft = !it.bookTimeLeft) } }, { Text("Book time left") }, showCheckmark = true)
            FilterChip(bottomBarSettings.chapterChars, { onUpdateBottomBarSettings { it.copy(chapterChars = !it.chapterChars) } }, { Text("Chapter chars") }, showCheckmark = true)
            FilterChip(bottomBarSettings.bookChars, { onUpdateBottomBarSettings { it.copy(bookChars = !it.bookChars) } }, { Text("Book chars") }, showCheckmark = true)
            FilterChip(bottomBarSettings.chapterPercent, { onUpdateBottomBarSettings { it.copy(chapterPercent = !it.chapterPercent) } }, { Text("Chapter %") }, showCheckmark = true)
            FilterChip(bottomBarSettings.bookPercent, { onUpdateBottomBarSettings { it.copy(bookPercent = !it.bookPercent) } }, { Text("Book %") }, showCheckmark = true)
        }
    }

    if (confirmDiscard) {
        AlertDialog(
            onDismissRequest = { confirmDiscard = false },
            title = { Text("Discard this session?") },
            text = { Text("Removes this session's reading time, characters, and listening stats from Today and this book.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDiscard = false
                    onDiscardSession()
                }) { Text("Discard") }
            },
            dismissButton = {
                TextButton(onClick = { confirmDiscard = false }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun StatsTableRow(
    label: String,
    time: String,
    chars: String,
    speed: String,
    speedSplit: String? = null,
    listening: String? = null,
) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(label, Modifier.weight(1.3f), style = MaterialTheme.typography.labelLarge)
            Text(time, Modifier.weight(0.9f), style = MaterialTheme.typography.bodySmall)
            Text(chars, Modifier.weight(0.9f), style = MaterialTheme.typography.bodySmall)
            Text(speed, Modifier.weight(1.0f), style = MaterialTheme.typography.bodySmall, color = p.accentText)
        }
        if (speedSplit != null || listening != null) {
            val sub = listOfNotNull(
                speedSplit,
                listening?.let { "Listened $it" },
            ).joinToString(" · ")
            Text(sub, style = MaterialTheme.typography.labelSmall, color = p.muted)
        }
    }
}
