package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.BottomSheet
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.pinyinToneSpans
import io.github.caocaochan.hanstat.readerbridge.wordLevelBadges

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReaderLookupSheet(
    visible: Boolean,
    groups: List<DictionaryLookupGroup>?,
    selectedText: String,
    language: BookLanguage,
    sample: Boolean,
    knownWords: Set<String>,
    hasDictionaries: Boolean,
    vocabVersion: Int,
    knowledgeStatus: (String, Boolean) -> WordKnowledgeStatus,
    onMarkKnown: (String, Boolean, Boolean) -> Unit,
    isName: (String, Boolean) -> Boolean,
    onToggleName: (String, Boolean) -> Unit,
    wordInfo: (String, Boolean) -> String?,
    wordInfoVersion: Int,
    onSampleMarkKnown: (PreviewWord, Boolean) -> Unit,
    onAnki: (String, String) -> Unit,
    onTools: (() -> Unit)?,
    performance: ReaderPerformance,
    performanceId: Int?,
    onDismiss: () -> Unit,
) {
    val palette = LocalYedu.current
    val korean = language == BookLanguage.Korean
    val maxHeight = (LocalConfiguration.current.screenHeightDp.dp * 0.50f).coerceIn(260.dp, 460.dp)
    var dismissalCount by remember { mutableIntStateOf(0) }
    val sheetState = key(dismissalCount) {
        rememberBottomSheetState(
            initialValue = SheetValue.Expanded,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded),
        )
    }
    val listState = rememberSaveable(visible, selectedText, saver = LazyListState.Saver) { LazyListState() }
    val openFolds = remember(groups) { androidx.compose.runtime.mutableStateMapOf<String, Boolean>() }
    // Measure the shell while reading. An unplaced sheet cannot draw, take focus, or intercept taps.
    Box(Modifier.fillMaxSize().clipToBounds().layout { measurable, constraints ->
        val popup = measurable.measure(constraints)
        layout(popup.width, popup.height) {
            if (visible) popup.placeRelative(0, 0)
        }
    }) {
        Box(
            Modifier.matchParentSize()
                .background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.32f))
                .semantics { contentDescription = "Close sheet" }
                .clickable(interactionSource = null, indication = null, onClick = onDismiss),
        )
        BottomSheet(
            modifier = Modifier.align(Alignment.TopCenter).semantics { if (visible) paneTitle = "Dictionary" },
            state = sheetState,
            onDismissRequest = {
                // Reset the drag anchor while hidden so the next tap can appear immediately.
                dismissalCount++
                onDismiss()
            },
            backHandlerEnabled = visible,
            contentWindowInsets = { BottomSheetDefaults.modalWindowInsets },
        ) {
            LazyColumn(
                Modifier.fillMaxWidth().heightIn(max = maxHeight),
                state = listState,
                contentPadding = PaddingValues(start = 22.dp, end = 22.dp, bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                item {
                    Box(Modifier.padding(bottom = 6.dp)) {
                        SectionHeading("Dictionary", if (onTools != null) "Tools" else null) { onTools?.invoke() }
                    }
                }
                when {
                    groups == null -> item { Text("Looking up…", color = palette.muted) }
                    groups.isNotEmpty() -> groups.forEachIndexed { index, group ->
                        item(contentType = "term") {
                            val term = group.term
                            val status = remember(term, korean, vocabVersion) { knowledgeStatus(term, korean) }
                            val named = remember(term, korean, vocabVersion) { isName(term, korean) }
                            val info = remember(term, korean, wordInfoVersion) { wordInfo(term, korean) }
                            LookupTerm(
                                group, korean, status, named, info,
                                Modifier.measureLookupResult(performance, performanceId.takeIf { index == 0 }),
                                onMarkKnown = { onMarkKnown(term, korean, !status.listedOrStudied) },
                                onToggleName = { onToggleName(term, korean) },
                                onAnki = {
                                    val typed = typedUnlisted[term]
                                    onAnki(term, if (group.unlisted) typed.ankiMeaning() else group.ankiMeaning())
                                },
                            )
                        }
                        if (group.unlisted) {
                            item(contentType = "unlisted") { UnlistedFields(group.term) }
                        }
                        group.senses.forEachIndexed { senseIndex, sense ->
                            item(contentType = "dictionary") {
                                val header = listOf(sense.dictionaryTitle, sense.tags).filter { it.isNotBlank() }.joinToString(" · ")
                                Text(header, style = MaterialTheme.typography.labelSmall, color = palette.muted)
                            }
                            if (sense.lines.isEmpty()) {
                                items(sense.glosses, contentType = { "gloss" }) { gloss ->
                                    Text("• $gloss", style = MaterialTheme.typography.bodyMedium)
                                }
                            } else {
                                // Folds (examples) start closed unless the dictionary opens them; a tap toggles.
                                val foldKey = "$index/$senseIndex"
                                val shown = visibleGlossLines(sense.lines) { fold, open -> openFolds["$foldKey/$fold"] ?: open }
                                items(shown, contentType = { "gloss" }) { line ->
                                    val id = "$foldKey/${line.summary}"
                                    val open = openFolds[id] ?: line.open
                                    GlossLineRow(line, open) { openFolds[id] = !open }
                                }
                            }
                        }
                        item(contentType = "divider") {
                            HorizontalDivider(Modifier.padding(vertical = 6.dp), color = palette.border)
                        }
                    }
                    sample -> {
                        item {
                            Text(
                                selectedText.take(16), Modifier.measureLookupResult(performance, performanceId),
                                style = MaterialTheme.typography.titleMedium,
                            )
                        }
                        val entries = PreviewWords.filter { it.language == language && selectedText.contains(it.term) }
                        items(entries) { word ->
                            val known = word.id in knownWords
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text("${word.term} · ${word.gloss}", Modifier.weight(1f))
                                TextButton(onClick = { onSampleMarkKnown(word, !known) }) { Text(if (known) "Known" else "Mark known") }
                            }
                        }
                        if (entries.isEmpty()) item { Text("No entry in the sample dictionary", color = palette.muted) }
                    }
                    else -> {
                        item {
                            val term = selectedText.trim().take(16)
                            val status = remember(term, korean, vocabVersion) { knowledgeStatus(term, korean) }
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    term, Modifier.weight(1f).measureLookupResult(performance, performanceId),
                                    style = MaterialTheme.typography.titleMedium,
                                )
                                if (term.isNotEmpty()) {
                                    TextButton(onClick = { onMarkKnown(term, korean, !status.listedOrStudied) }) {
                                        Text(if (status.listedOrStudied) "✓ Known" else "Mark known")
                                    }
                                    val named = remember(term, korean, vocabVersion) { isName(term, korean) }
                                    TextButton(onClick = { onToggleName(term, korean) }) { Text(if (named) "✓ Name" else "Name?") }
                                    TextButton(onClick = { onAnki(term, "") }) { Text("+ Anki") }
                                }
                            }
                        }
                        item {
                            Text(
                                if (hasDictionaries) "No matching entry in enabled dictionaries."
                                else "No Yomitan dictionaries installed yet. Import a .zip dictionary in Settings → Dictionaries.",
                                color = palette.muted,
                            )
                        }
                    }
                }
            }
        }
    }
}

private val WordKnowledgeStatus.listedOrStudied: Boolean
    get() = this == WordKnowledgeStatus.KNOWN_LISTED || this == WordKnowledgeStatus.ANKI_YOUNG ||
        this == WordKnowledgeStatus.ANKI_MATURE

/**
 * What was typed for words no dictionary has, by word: kept while the app runs, not saved
 * (desktop `Popup.typed`). Reading, then definition.
 */
private val typedUnlisted = androidx.compose.runtime.mutableStateMapOf<String, Pair<String, String>>()

private fun Pair<String, String>?.ankiMeaning(): String =
    listOf(this?.first.orEmpty(), this?.second.orEmpty()).filter { it.isNotBlank() }.joinToString("\n").trim()

/** Reading and definition boxes for the book's word that no dictionary has. */
@Composable
private fun UnlistedFields(word: String) {
    val palette = LocalYedu.current
    val typed = typedUnlisted[word]
    Column(Modifier.fillMaxWidth().padding(top = 2.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            "Not in your dictionaries. Type a reading and a definition for an Anki card (both optional).",
            style = MaterialTheme.typography.labelSmall,
            color = palette.muted,
        )
        androidx.compose.material3.OutlinedTextField(
            value = typed?.first.orEmpty(),
            onValueChange = { typedUnlisted[word] = it to typed?.second.orEmpty() },
            modifier = Modifier.fillMaxWidth(),
            label = { Text("Reading") },
            singleLine = true,
        )
        androidx.compose.material3.OutlinedTextField(
            value = typed?.second.orEmpty(),
            onValueChange = { typedUnlisted[word] = typed?.first.orEmpty() to it },
            modifier = Modifier.fillMaxWidth(),
            label = { Text("Definition") },
        )
    }
}

private fun DictionaryLookupGroup.ankiMeaning(): String = buildString {
    if (readings.isNotEmpty()) appendLine(readings.joinToString(" · "))
    append(senses.firstOrNull()?.glosses?.take(3).orEmpty().joinToString("; "))
}.trim()

@Composable
private fun LookupTerm(
    group: DictionaryLookupGroup,
    korean: Boolean,
    status: WordKnowledgeStatus,
    named: Boolean,
    info: String?,
    termModifier: Modifier,
    onMarkKnown: () -> Unit,
    onToggleName: () -> Unit,
    onAnki: () -> Unit,
) {
    val palette = LocalYedu.current
    val levels = remember(group.term, korean) { wordLevelBadges(group.term, korean) }
    val statusBadge = when (status) {
        WordKnowledgeStatus.ANKI_MATURE -> "Anki Mature"
        WordKnowledgeStatus.ANKI_YOUNG -> "Anki Young"
        WordKnowledgeStatus.ANKI_LEARNING -> "Anki Learning"
        WordKnowledgeStatus.ANKI_NEW -> "Anki New"
        else -> null
    }
    val badges = buildList {
        addAll(levels)
        statusBadge?.let { add(it) }
        group.freqs.forEach { add("${it.dictionaryTitle} ${it.display}") }
    }
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(group.term, termModifier, style = MaterialTheme.typography.titleMedium)
                if (group.readings.isNotEmpty()) {
                    if (korean) {
                        Text(group.readings.joinToString(" · "), style = MaterialTheme.typography.bodyMedium, color = palette.accentText)
                    } else {
                        val colored = remember(group.term, group.readings, palette) {
                            toneColoredReadings(group.readings, group.term, palette)
                        }
                        Text(colored, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
            if (group.trace.isNotEmpty()) {
                Text(group.trace.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = palette.muted)
            }
            if (badges.isNotEmpty()) {
                Text(badges.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = palette.tealText)
            }
            if (info != null) {
                Text(info, style = MaterialTheme.typography.labelSmall, color = palette.muted)
            }
        }
        val padding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
        TextButton(onClick = onMarkKnown, contentPadding = padding) { Text(if (status.listedOrStudied) "✓ Known" else "Known?") }
        TextButton(onClick = onToggleName, contentPadding = padding) { Text(if (named) "✓ Name" else "Name?") }
        TextButton(onClick = onAnki, contentPadding = padding) { Text("+ Anki") }
    }
}

private fun toneColoredReadings(
    readings: List<String>,
    headword: String,
    palette: YeduPalette,
): AnnotatedString = buildAnnotatedString {
    readings.forEachIndexed { idx, reading ->
        if (idx > 0) {
            pushStyle(SpanStyle(color = palette.muted))
            append(" · ")
            pop()
        }
        val spans = pinyinToneSpans(reading, headword)
        if (spans.isEmpty()) {
            pushStyle(SpanStyle(color = palette.accentText))
            append(reading)
            pop()
        } else {
            var cursor = 0
            for (span in spans) {
                val start = span.start.toInt().coerceIn(cursor, reading.length)
                val end = span.end.toInt().coerceIn(start, reading.length)
                if (start > cursor) {
                    pushStyle(SpanStyle(color = palette.muted))
                    append(reading.substring(cursor, start))
                    pop()
                }
                if (end > start) {
                    pushStyle(SpanStyle(color = palette.toneColor(span.tone.toInt())))
                    append(reading.substring(start, end))
                    pop()
                }
                cursor = end
            }
            if (cursor < reading.length) {
                pushStyle(SpanStyle(color = palette.muted))
                append(reading.substring(cursor))
                pop()
            }
        }
    }
}
