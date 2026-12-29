package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossLineKind
import io.github.caocaochan.hanstat.readerbridge.GlossPill

private data class PopupOption(val key: String, val label: String, val glyph: Glyph, val eInkOnly: Boolean = false)

private val popupOptions = listOf(
    "Word actions" to listOf(
        PopupOption("speak", "Pronounce word", Glyph.Sound),
        PopupOption("known", "Mark known", Glyph.KnownWord),
        PopupOption("name", "Mark as name", Glyph.ProperName),
        PopupOption("save", "Save word", Glyph.SaveWord),
        PopupOption("history", "Word history", Glyph.WordHistory),
        PopupOption("card", "Add or edit card", Glyph.AddCard),
    ),
    "Reading and details" to listOf(
        PopupOption("reading", "Readings and pinyin", Glyph.Languages),
        PopupOption("ipa", "Pronunciation (IPA)", Glyph.Sound),
        PopupOption("forms", "Other written forms", Glyph.Copy),
        PopupOption("article", "Gender article", Glyph.Translate),
        PopupOption("status", "Anki status", Glyph.Flashcard),
        PopupOption("grammar", "Grammar and word breakdown", Glyph.Grammar),
        PopupOption("fields", "Missing word fields", Glyph.TextFile),
    ),
    "Definitions" to listOf(
        PopupOption("tags", "Dictionary tags", Glyph.Tags),
        PopupOption("examples", "Examples", Glyph.Reader),
        PopupOption("notes", "Usage notes", Glyph.Notes),
        PopupOption("sources", "Source credits", Glyph.Info),
        PopupOption("nested", "Look up words in definitions", Glyph.Dictionary),
        PopupOption("fold", "Expand and collapse dictionaries", Glyph.Expand),
        PopupOption("dividers", "Divider lines", Glyph.List),
    ),
    "Read aloud" to listOf(
        PopupOption("replay", "Replay sentence", Glyph.Replay),
        PopupOption("play", "Play and pause", Glyph.Play),
        PopupOption("next", "Next sentence", Glyph.Next),
    ),
    "Navigation and tools" to listOf(
        PopupOption("help", "Help with icons and buttons", Glyph.Help),
        PopupOption("tools", "More tools", Glyph.More),
        PopupOption("resize", "Resize handle", Glyph.Resize),
        PopupOption("previous", "Previous page", Glyph.Previous, eInkOnly = true),
        PopupOption("page", "Page number and list", Glyph.List, eInkOnly = true),
        PopupOption("forward", "Next page", Glyph.Next, eInkOnly = true),
    ),
).map { (name, options) ->
    name to options.filter { !it.eInkOnly || BuildConfig.EREADER_BUILD }
}

private val popupKeys = popupOptions.flatMap { it.second }.map { it.key }.toSet()

@Composable
internal fun PopupControls(settings: PopupSettings, update: ((PopupSettings) -> PopupSettings) -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    val p = LocalYedu.current
    val hidden = popupKeys.count { !settings.shows(it) }
    TextButton(onClick = { open = true }, modifier = Modifier.fillMaxWidth()) {
        Symbol(Glyph.Settings, p.text, 20)
        Spacer(Modifier.width(10.dp))
        Text("Customize popup", Modifier.weight(1f), color = p.text)
        if (hidden > 0) Text("$hidden hidden", color = p.muted)
        Symbol(Glyph.Next, p.text, 18)
    }
    if (!open) return
    YeduSheet(close = { open = false }, color = p.base, whole = true) {
        PopupControlList(settings, update) { open = false }
    }
}

@Composable
internal fun PopupControlList(
    settings: PopupSettings,
    update: ((PopupSettings) -> PopupSettings) -> Unit,
    done: () -> Unit,
) {
    val p = LocalYedu.current
    val hidden = popupKeys.count { !settings.shows(it) }
    Column(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp)) {
        SectionHeading("Popup controls", "Done", done)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(if (hidden == 0) "Only on this device" else "Only on this device · $hidden hidden",
                Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = p.muted)
            TextButton(enabled = hidden > 0, onClick = {
                update { it.copy(hiddenControls = it.hiddenControls - popupKeys) }
            }) { Text("Show all") }
        }
        PagedColumn(Modifier.weight(1f, fill = false).fillMaxWidth()) {
            for ((title, options) in popupOptions) {
                val hide = options.any { settings.shows(it.key) }
                SectionHeading(title, if (hide) "Hide group" else "Show group") {
                    val keys = options.map { it.key }
                    update { it.copy(hiddenControls = if (hide) it.hiddenControls + keys else it.hiddenControls - keys) }
                }
                for (option in options) {
                    val on = settings.shows(option.key)
                    Row(
                        Modifier.fillMaxWidth().pageRow()
                            .toggleable(on, role = Role.Checkbox) { checked ->
                                update { it.withControl(option.key, checked) }
                            }.heightIn(min = 48.dp).padding(horizontal = 6.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Symbol(option.glyph, if (on) p.text else p.muted, 20)
                        Column(Modifier.weight(1f)) {
                            Text(option.label, style = MaterialTheme.typography.titleSmall)
                            val hint = when (option.key) {
                                "fold" -> "Turn off to leave all dictionaries open."
                                "previous", "forward" -> if (!on) "Swipe to turn pages." else null
                                "examples" -> "For dictionaries that mark examples separately."
                                else -> null
                            }
                            if (hint != null) Text(hint, color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        Checkbox(checked = on, onCheckedChange = null)
                    }
                }
                HorizontalDivider(color = p.border)
            }
        }
    }
}

// Filter styled popup rows only. Keep the original glosses intact for cards and nested lookup.
internal fun PopupSettings.visibleGloss(lines: List<GlossLine>): List<GlossLine> {
    if (shows("examples") && shows("notes") && shows("sources") && shows("tags")) return lines
    val filtered = lines.filter { line ->
        line.summary != 0u || when (line.kind) {
            GlossLineKind.EXAMPLE -> shows("examples")
            GlossLineKind.NOTE -> shows("notes")
            GlossLineKind.FOOTER -> shows("sources")
            GlossLineKind.PLAIN -> shows("tags") || line.spans.any {
                it.link != null || when (it.pill) {
                    GlossPill.NONE -> it.text.isNotBlank()
                    GlossPill.OWN, GlossPill.VARIANT, GlossPill.SIMPLIFIED, GlossPill.TRADITIONAL -> true
                    else -> false
                }
            }
        }
    }
    if (filtered.size == lines.size) return lines
    // A summary without loaded children may be deferred. Drop only folds we actually emptied.
    val removed = lines.flatMapTo(mutableSetOf()) { it.folds }
    for (line in filtered) if (line.summary == 0u) removed.removeAll(line.folds)
    return filtered.filterNot { it.summary in removed }
}
