package io.github.caocaochan.hanstat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// A dictionary engine group has one reading. Merge only results for the same written
// word and vocabulary key. Distinct forms, matches, pitch contours and grammar stay separate.
internal fun eInkLookupGroups(groups: List<DictionaryLookupGroup>): List<DictionaryLookupGroup> {
    if (groups.size < 2) return groups
    data class Key(val term: String, val vocab: String, val form: String, val written: String,
        val length: Int, val spans: List<Int>, val trace: List<String>, val gender: String, val separate: Int)
    return groups.withIndex().groupBy { (i, g) ->
        Key(g.term, g.vocabWord, g.form, g.written, g.matchedLength, g.extraSpansUtf16, g.trace, g.gender,
            if (g.unlisted || g.pitch.isNotEmpty()) i else -1)
    }.values.map { matches ->
        val first = matches.first().value
        if (matches.size == 1) return@map first
        val entries = matches.map { it.value }
        first.copy(
            readings = entries.flatMap { it.readings }.distinct(),
            senses = entries.flatMap { entry ->
                val single = entry.readings.singleOrNull()
                entry.senses.map { if (it.reading.isBlank() && single != null) it.copy(reading = single) else it }
            },
            forms = entries.flatMap { it.forms }.distinct(),
            pronunciations = entries.flatMap { it.pronunciations }.distinct(),
            freqs = entries.flatMap { it.freqs }.distinct(),
            kanji = entries.flatMap { it.kanji }.distinct(),
        )
    }
}

internal data class LookupSection(val senses: List<IndexedValue<DictionarySense>>) {
    // Count top-level numbered definitions without forcing deferred dictionaries to load.
    fun senseCount(): Int = senses.sumOf { (_, sense) ->
        sense.lines.count { line ->
            line.depth <= 1u && line.folds.isEmpty() && line.summary == 0u &&
                line.marker.removeSuffix(".").toIntOrNull() != null
        }.coerceAtLeast(1)
    }
}

internal fun lookupSections(group: DictionaryLookupGroup, eInk: Boolean): List<LookupSection> {
    val indexed = group.senses.withIndex()
    if (!eInk) return indexed.map { LookupSection(listOf(it)) }
    return indexed.groupBy { it.value.dictionaryId }.values.map { senses ->
        LookupSection(senses.groupBy { it.value.reading }.values.flatten())
    }
}

internal fun PopupSettings.hasPlayback() = shows("play") || shows("replay") || shows("next")

@Composable
private fun FooterIcon(glyph: Glyph, label: String, enabled: Boolean = true, click: () -> Unit) {
    val p = LocalYedu.current
    Box(Modifier.size(42.dp, 46.dp).clickable(enabled = enabled, role = Role.Button, onClick = click)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Symbol(glyph, if (enabled) p.text else p.muted.copy(alpha = 0.4f), 19)
    }
}

@Composable
internal fun EInkLookupFooter(
    pager: Pager?, playback: LookupPlayback?, tools: (() -> Unit)?, settings: PopupSettings,
) {
    val p = LocalYedu.current
    val guide = LocalOpenGuide.current
    val audio = playback != null && settings.hasPlayback()
    val pages = pager != null && pager.overflows &&
        (settings.shows("previous") || settings.shows("page") || settings.shows("forward"))
    val options = settings.shows("help") || (tools != null && settings.shows("tools"))
    if (!audio && !pages && !options) return
    DisableSelection {
        Column(Modifier.fillMaxWidth()) {
            if (settings.shows("dividers")) HorizontalDivider(color = p.border)
            if (audio) playback.error?.let {
                Text(it, Modifier.padding(horizontal = 12.dp), style = MaterialTheme.typography.bodySmall)
            }
            val left: @Composable () -> Unit = {
                if (playback != null && audio) Row {
                    if (settings.shows("replay")) FooterIcon(Glyph.Replay, "Replay sentence", playback.onReplay != null) {
                        playback.onReplay?.invoke()
                    }
                    if (settings.shows("play")) FooterIcon(
                        when { playback.loading -> Glyph.Duration; playback.playing -> Glyph.Pause; else -> Glyph.Play },
                        if (playback.playing) "Pause read aloud" else "Play read aloud",
                        !playback.loading,
                    ) { playback.onPlayPause() }
                    if (settings.shows("next")) FooterIcon(Glyph.Next, "Next sentence", playback.onNext != null) {
                        playback.onNext?.invoke()
                    }
                }
            }
            val center: @Composable () -> Unit = {
                if (pager != null && pages) Row(verticalAlignment = Alignment.CenterVertically) {
                    if (settings.shows("previous")) FooterIcon(Glyph.Previous, "Previous page", pager.canBack) { pager.turn(false) }
                    if (settings.shows("page")) Box(
                        Modifier.widthIn(min = 60.dp, max = 96.dp).height(46.dp)
                            .clickable(role = Role.Button, onClickLabel = "List the pages") { pager.choosing = true },
                        contentAlignment = Alignment.Center,
                    ) {
                        FitText("${pager.page + 1} of ${pager.count}",
                            MaterialTheme.typography.labelLarge.tabular(), color = p.text)
                    }
                    if (settings.shows("forward")) FooterIcon(Glyph.Next, "Next page", pager.canForward) { pager.turn(true) }
                }
            }
            val right: @Composable () -> Unit = {
                if (options) Row {
                    if (settings.shows("help")) FooterIcon(Glyph.Help, "Icons & buttons") { guide("dictionary") }
                    if (tools != null && settings.shows("tools")) FooterIcon(Glyph.More, "Tools", click = tools)
                }
            }
            BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 6.dp)) {
            val audioWidth = if (audio) 42.dp * listOf("replay", "play", "next").count(settings::shows) else 0.dp
            val toolsWidth = (if (settings.shows("help")) 42.dp else 0.dp) +
                (if (tools != null && settings.shows("tools")) 42.dp else 0.dp)
            val pageWidth = (if (settings.shows("page")) 96.dp else 0.dp) +
                42.dp * listOf("previous", "forward").count(settings::shows)
            if (pages && maxWidth < pageWidth + maxOf(audioWidth, toolsWidth) * 2) {
                // Leave enough room on both sides for the pager to stay centered.
                    Column {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            left()
                            right()
                        }
                        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { center() }
                    }
                } else {
                    Box(Modifier.align(Alignment.CenterStart)) { left() }
                    Box(Modifier.align(Alignment.Center)) { center() }
                    Box(Modifier.align(Alignment.CenterEnd)) { right() }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun EInkTermHeading(
    word: AnnotatedString, reading: String, levels: String, article: String?, forms: String,
    modifier: Modifier, latin: Boolean, lookup: ((NestedLookupRequest) -> Unit)?,
    pitch: (@Composable () -> Unit)?, actions: @Composable () -> Unit,
    speak: (@Composable () -> Unit)? = null,
    details: @Composable () -> Unit,
) {
    val type = MaterialTheme.typography
    val p = LocalYedu.current
    val heading: @Composable (Modifier) -> Unit = { space ->
        FlowRow(space.then(modifier), horizontalArrangement = Arrangement.spacedBy(9.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            if (article != null) PopupText(article, style = type.labelLarge, end = CopySpace)
            LookupText(word, lookup, allowLatinLookup = latin, style = type.titleLarge.copy(fontSize = 25.sp, lineHeight = 31.sp),
                end = if (reading.isEmpty()) CopyLine else CopySpace)
            speak?.invoke()
            pitch?.invoke()
            if (reading.isNotBlank()) PopupText(reading, style = type.titleSmall)
            if (levels.isNotBlank()) PopupText(levels, style = type.labelSmall.copy(fontWeight = FontWeight.Medium), color = p.muted)
            if (forms.isNotBlank()) PopupText(forms, style = type.titleSmall, color = p.muted)
            details()
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val scale = LocalDensity.current.fontScale
        if (maxWidth < 390.dp && (word.length >= 5 || scale > 1.2f)) {
            Column {
                heading(Modifier.fillMaxWidth())
                Row(Modifier.align(Alignment.End)) { actions() }
            }
        } else {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                heading(Modifier.weight(1f).padding(end = 4.dp))
                actions()
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun EInkDictionaryBar(
    title: String, info: String?, open: Boolean, fold: Boolean, count: Int, toggle: () -> Unit,
) {
    val selection = LocalLookupSelection.current
    val p = LocalYedu.current
    val type = MaterialTheme.typography.labelSmall
    val click = { if (selection?.end() != true) toggle() }
    val trailing = if (!open && count > 1) "$count senses" else info?.substringBefore(HiddenInfo).orEmpty()
    if (!fold && title.isBlank() && trailing.isBlank()) return
    val action = if (!fold) Modifier.semantics { if (open) heading() } else Modifier.clickable(role = Role.Button,
        onClickLabel = if (open) "Collapse definitions" else "Expand definitions", onClick = click)
        .semantics {
            if (title.isBlank()) contentDescription = if (open) "Collapse definitions" else "Expand definitions"
            if (open) heading()
        }
    FlowRow(Modifier.fillMaxWidth().then(action).heightIn(min = 28.dp),
        horizontalArrangement = Arrangement.SpaceBetween, verticalArrangement = Arrangement.Center,
        itemVerticalAlignment = Alignment.CenterVertically) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (fold) Symbol(if (open) Glyph.Expand else Glyph.Next, p.text, 14)
            if (title.isNotBlank()) PopupText(title, style = type, onTap = if (fold) ({ click(); true }) else null)
        }
        if (trailing.isNotBlank()) PopupText(trailing, color = p.muted, style = type.copy(fontWeight = FontWeight.Normal))
    }
}

@Composable
internal fun LookupDivider() {
    val extra = if (BuildConfig.EREADER_BUILD) with(LocalDensity.current) { 4.toDp() } else 0.dp
    HorizontalDivider(Modifier.padding(vertical = 1.dp + extra), color = LocalYedu.current.border)
}

/** The first chunk owns the pronunciation. Subsequent lazy rows keep its indent. */
@Composable
internal fun ReadingColumn(label: String?, first: Boolean, body: @Composable () -> Unit) {
    if (label.isNullOrBlank()) {
        body()
    } else if (label.length > 9 || LocalDensity.current.fontScale > 1.35f) {
        Column {
            if (first) PopupText(label, style = MaterialTheme.typography.labelSmall)
            body()
        }
    } else {
        Row(Modifier.fillMaxWidth().padding(start = 18.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Box(Modifier.width(68.dp)) {
                if (first) PopupText(label, style = MaterialTheme.typography.labelSmall.copy(lineHeight = 23.sp), end = CopySpace)
            }
            Column(Modifier.weight(1f)) { body() }
        }
    }
}
