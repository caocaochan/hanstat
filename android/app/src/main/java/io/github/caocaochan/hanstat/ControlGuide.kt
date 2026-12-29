package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.caocaochan.hanstat.readerbridge.GuideControl
import io.github.caocaochan.hanstat.readerbridge.controlGuide
import io.github.caocaochan.hanstat.readerbridge.searchControlGuide

internal val LocalOpenGuide = staticCompositionLocalOf<(String) -> Unit> { {} }
internal val LocalGuideVisible = compositionLocalOf { false }

// No callbacks to the reader, sync, or study actions. The only input is the active keymap.
private val guide by lazy { controlGuide() }
private val commands = mapOf(
    "home" to ReaderCommand.GoHome, "library" to ReaderCommand.GoLibrary,
    "path" to ReaderCommand.GoReadingPath, "stats" to ReaderCommand.GoStats,
    "open" to ReaderCommand.OpenBook, "settings" to ReaderCommand.OpenSettings,
    "close-window" to ReaderCommand.Dismiss, "prev-page" to ReaderCommand.Previous,
    "next-page" to ReaderCommand.Next, "filter" to ReaderCommand.Find,
    "contents" to ReaderCommand.Contents, "saved" to ReaderCommand.Saved,
    "bookmark" to ReaderCommand.Bookmark, "pause-timing" to ReaderCommand.PauseTracker,
    "focus-mode" to ReaderCommand.Controls, "tts" to ReaderCommand.TtsPlayPause,
    "tts-prev-sentence" to ReaderCommand.TtsPrevSentence,
    "tts-next-sentence" to ReaderCommand.TtsNextSentence, "quote" to ReaderCommand.QuoteExport,
    "mark-known" to ReaderCommand.MarkWordKnown,
)

@Composable
internal fun ControlGuideDialog(start: String, keys: ReaderKeymap, dismiss: () -> Unit) {
    val p = LocalYedu.current
    val topics = remember { guide.distinctBy { it.topic } }
    val bindings = remember(keys) { commands.mapValues { keys[it.value]?.label.orEmpty() } }
    var topic by rememberSaveable { mutableStateOf(start.ifEmpty { topics.first().topic }) }
    var group by rememberSaveable { mutableStateOf(guide.first { it.topic == topic }.group) }
    var index by rememberSaveable { mutableStateOf(start.isEmpty()) }
    var selected by rememberSaveable { mutableIntStateOf(-1) }
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var returnToResults by rememberSaveable { mutableStateOf(false) }
    val results = rememberLazyListState()
    val categories = rememberLazyListState()
    val focus = remember { FocusRequester() }
    var focusSearch by remember { mutableStateOf(false) }
    val hits = remember(query, bindings) { searchControlGuide(query, bindings) }
    fun choose(id: Int, expand: Boolean) {
        val item = guide[id]
        returnToResults = searching && expand && query.isNotBlank()
        if (!returnToResults) query = ""
        searching = false
        index = false
        topic = item.topic
        group = item.group
        selected = if (expand) id else -1
    }
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        NoDim()
        BoxWithConstraints(Modifier.fillMaxSize().background(p.base).safeDrawingPadding().imePadding()) {
            val wide = maxWidth >= 720.dp
            val rail = wide || (index && !searching)
            fun back() {
                when {
                    searching -> { searching = false; query = "" }
                    returnToResults -> { focusSearch = false; searching = true; returnToResults = false }
                    !wide && !index && start.isEmpty() -> index = true
                    else -> dismiss()
                }
            }
            BackHandler { back() }
            Column(Modifier.fillMaxSize()) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (searching || returnToResults || !rail) {
                        val label = if (returnToResults) "Back to results" else if (searching) "Close search" else "All categories"
                        GlyphButton(Glyph.Back, label) {
                            if (returnToResults || searching) back() else index = true
                        }
                    }
                    if (searching) {
                        OutlinedTextField(
                            value = query, onValueChange = { query = it; results.requestScrollToItem(0) },
                            placeholder = { Text("Search all categories") }, singleLine = true,
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                            keyboardActions = KeyboardActions(onSearch = { hits.firstOrNull()?.let { choose(it, true) } }),
                            modifier = Modifier.weight(1f).padding(vertical = 6.dp).focusRequester(focus),
                            trailingIcon = { if (query.isNotEmpty()) GlyphButton(Glyph.Close, "Clear search") { query = "" } },
                        )
                        LaunchedEffect(Unit) { if (focusSearch) focus.requestFocus() }
                    } else {
                        Text("Icons & buttons", Modifier.weight(1f).padding(start = 10.dp), color = p.text,
                            style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        GlyphButton(Glyph.Find, "Search all categories") {
                            focusSearch = true
                            searching = true
                            returnToResults = false
                        }
                    }
                    GlyphButton(Glyph.Close, "Close help", onClick = dismiss)
                }
                HorizontalDivider(color = p.border)
                Row(Modifier.weight(1f)) {
                    if (rail) {
                        PagedLazyColumn(
                            modifier = (if (wide) Modifier.width(222.dp) else Modifier.fillMaxWidth()).fillMaxHeight().background(p.mantle),
                            state = categories,
                            contentPadding = PaddingValues(12.dp),
                        ) {
                            topics.groupBy { it.section }.forEach { (heading, pages) ->
                                item { Text(heading.uppercase(), Modifier.padding(10.dp), style = MaterialTheme.typography.labelMedium, color = p.muted) }
                                items(pages, key = { it.topic }) { page ->
                                    val active = wide && !searching && page.topic == topic
                                    Row(Modifier.fillMaxWidth().guideMark(active).clickable(role = Role.Button) {
                                        choose(guide.indexOf(page), false)
                                    }.heightIn(min = 48.dp).padding(horizontal = 10.dp),
                                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                        Symbol(Glyph.named(page.topic), if (active) p.accentText else p.text, 20, active)
                                        Text(page.category, Modifier.weight(1f), color = if (active) p.accentText else p.text,
                                            fontWeight = if (active) FontWeight.Bold else FontWeight.Normal)
                                        if (!wide) Symbol(Glyph.Next, p.muted, 16)
                                    }
                                }
                            }
                        }
                    }
                    if (searching) {
                        PagedLazyColumn(
                            modifier = Modifier.weight(1f),
                            state = results,
                            contentPadding = PaddingValues(16.dp),
                        ) {
                            item {
                                Text(when {
                                    query.isBlank() -> "Search by name, shortcut or shape, such as “clock”."
                                    hits.isEmpty() -> "No matches. Try “save” or “bookmark”."
                                    else -> "Results (${hits.size})"
                                }, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = p.muted)
                            }
                            items(hits, key = { it }) { id ->
                                val c = guide[id]
                                GuideRow(c, false, true, bindings[c.shortcut]) { choose(id, true) }
                            }
                        }
                    } else if (wide || !index) {
                        val sections = remember(topic) { guide.filter { it.topic == topic }.distinctBy { it.group } }
                        val rows = remember(topic, group) { guide.indices.filter { guide[it].topic == topic && guide[it].group == group } }
                        val list = key(topic, group) { rememberLazyListState() }
                        val example = topic == "dictionary"
                        LaunchedEffect(topic, group, selected) {
                            val i = rows.indexOf(selected)
                            if (i >= 0) {
                                val target = i + 1
                                val info = list.layoutInfo
                                if (info.visibleItemsInfo.none { it.index == target && it.offset >= 0 && it.offset + it.size <= info.viewportEndOffset }) {
                                    list.scrollToItem(target)
                                }
                            }
                        }
                        PagedLazyColumn(
                            modifier = Modifier.weight(1f),
                            state = list,
                            contentPadding = PaddingValues(16.dp),
                        ) {
                            item {
                                Text(sections.first().category, color = p.text, style = MaterialTheme.typography.titleLarge,
                                    fontWeight = FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
                                if (example) {
                                    Text("Tap an icon in the example to see what it does.", Modifier.padding(vertical = 8.dp),
                                        color = p.muted, style = MaterialTheme.typography.bodyMedium)
                                    GuideExample(group, selected) { id -> group = guide[id].group; selected = id }
                                }
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                    sections.forEach { section ->
                                        val current = group == section.group
                                        Column(Modifier.clickable(role = Role.Tab) { group = section.group; selected = -1 }
                                            .semantics { this.selected = current }.heightIn(min = 48.dp), verticalArrangement = Arrangement.Center) {
                                            Text(section.group, color = if (current) p.accentText else p.muted,
                                                style = MaterialTheme.typography.labelLarge,
                                                fontWeight = if (current) FontWeight.Bold else FontWeight.Medium,
                                                textDecoration = if (current) androidx.compose.ui.text.style.TextDecoration.Underline else null)
                                        }
                                    }
                                }
                                HorizontalDivider(color = p.border)
                            }
                            items(rows, key = { it }) { id ->
                                val c = guide[id]
                                GuideRow(c, id == selected, false, bindings[c.shortcut]) { selected = if (selected == id) -1 else id }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Modifier.guideMark(active: Boolean): Modifier {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(10.dp)
    return clip(shape).then(if (active) Modifier.background(p.surface).border(1.5.dp, p.accentText, shape) else Modifier)
}

@Composable
private fun GuideRow(c: GuideControl, expanded: Boolean, result: Boolean, binding: String?, select: () -> Unit) {
    val p = LocalYedu.current
    val active = expanded && !result
    val fg = if (active) p.accentText else p.text
    val action = if (result || c.detail.isNotEmpty()) Modifier.clickable(
        role = Role.Button, onClickLabel = if (result) "Show in category" else if (active) "Collapse" else "Expand", onClick = select
    ) else Modifier
    Row(Modifier.fillMaxWidth().guideMark(active).then(action).heightIn(min = 48.dp).padding(10.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        if (c.icons != "-") Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
            c.icons.split(' ').forEach { key ->
                when (key) {
                    "anki-logo" -> AnkiIcon(20.dp, fg)
                    "lastingtales-logo" -> LastingTalesIcon(20.dp, fg)
                    else -> Symbol(Glyph.named(key), fg, 20, active)
                }
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            if (result) Text("${c.category}  ›  ${c.group}", color = p.accentText, style = MaterialTheme.typography.labelSmall)
            Text(c.label, color = fg, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(c.effect, color = p.text, style = MaterialTheme.typography.bodyMedium)
            if (!binding.isNullOrEmpty()) Text("Shortcut  $binding", color = p.muted, style = MaterialTheme.typography.labelMedium)
            if (active && c.detail.isNotEmpty()) {
                Text(c.detail, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = p.accentText,
                    style = MaterialTheme.typography.bodyMedium)
            }
        }
        if (result || c.detail.isNotEmpty()) Symbol(if (result) Glyph.Next else if (active) Glyph.Collapse else Glyph.Expand, p.muted, 16)
    }
    HorizontalDivider(color = p.border)
}

@Composable
private fun GuideExample(group: String, selected: Int, pick: (Int) -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(14.dp)
    val actions = remember { guide.indices.filter { guide[it].topic == "dictionary" }.associateBy { guide[it].icons.substringBefore(' ') } }
    @Composable fun action(key: String) {
        val id = actions.getValue(key)
        val active = id == selected
        Box(Modifier.size(48.dp).guideMark(active).clickable(role = Role.Button) { pick(id) }
            .semantics { contentDescription = "Explain ${guide[id].label}"; this.selected = active },
            contentAlignment = Alignment.Center) {
            Symbol(Glyph.named(key), if (active) p.accentText else p.text, 21, active)
        }
    }
    Column(Modifier.fillMaxWidth().background(p.mantle, shape).border(1.dp, p.border, shape).padding(horizontal = 8.dp)) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Box(Modifier.size(96.dp, 48.dp).clickable(role = Role.Button) {
                pick(guide.indexOfFirst { it.topic == "dictionary" && it.label == "Popup size" })
            }.semantics { contentDescription = "Explain popup size" }, contentAlignment = Alignment.Center) {
                Box(Modifier.size(28.dp, 4.dp).background(p.muted, RoundedCornerShape(2.dp)))
            }
            Box(Modifier.align(Alignment.CenterStart)) { action("help") }
        }
        if (group == "Playback") {
            FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
                listOf("replay", "pause", "next", "more").forEach { action(it) }
            }
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Column(Modifier.padding(horizontal = 4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text("yuè guāng", color = p.accentText, style = MaterialTheme.typography.labelMedium)
                Text("月光", color = p.text, style = MaterialTheme.typography.headlineSmall)
            }
            FlowRow { listOf("known-word", "proper-name", "save-word", "word-history", "add-card").forEach { action(it) } }
        }
        Text("moonlight", Modifier.padding(start = 4.dp, bottom = 10.dp), color = p.text, style = MaterialTheme.typography.bodyMedium)
    }
}
