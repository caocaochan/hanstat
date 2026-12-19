package io.github.caocaochan.hanstat

import android.content.SharedPreferences
import android.view.KeyEvent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit

private val ShortcutModifiers = listOf(
    KeyEvent.META_CTRL_ON to "Ctrl", KeyEvent.META_ALT_ON to "Alt",
    KeyEvent.META_SHIFT_ON to "Shift", KeyEvent.META_META_ON to "Meta",
)
private val ShortcutModifierMask = ShortcutModifiers.fold(0) { mask, (flag, _) -> mask or flag }
private val NavigationKeys = mapOf(
    KeyEvent.KEYCODE_DPAD_LEFT to "Left arrow", KeyEvent.KEYCODE_DPAD_RIGHT to "Right arrow",
    KeyEvent.KEYCODE_DPAD_UP to "Up arrow", KeyEvent.KEYCODE_DPAD_DOWN to "Down arrow",
    KeyEvent.KEYCODE_PAGE_UP to "Page Up", KeyEvent.KEYCODE_PAGE_DOWN to "Page Down",
    KeyEvent.KEYCODE_MOVE_HOME to "Home", KeyEvent.KEYCODE_MOVE_END to "End",
    KeyEvent.KEYCODE_SPACE to "Space", KeyEvent.KEYCODE_ENTER to "Enter",
    KeyEvent.KEYCODE_ESCAPE to "Escape", KeyEvent.KEYCODE_TAB to "Tab",
    KeyEvent.KEYCODE_COMMA to ",", KeyEvent.KEYCODE_PERIOD to ".",
    KeyEvent.KEYCODE_SLASH to "/", KeyEvent.KEYCODE_SEMICOLON to ";",
    KeyEvent.KEYCODE_APOSTROPHE to "'", KeyEvent.KEYCODE_LEFT_BRACKET to "[",
    KeyEvent.KEYCODE_RIGHT_BRACKET to "]", KeyEvent.KEYCODE_MINUS to "-",
    KeyEvent.KEYCODE_EQUALS to "=", KeyEvent.KEYCODE_GRAVE to "`",
    KeyEvent.KEYCODE_BACKSLASH to "\\",
)
private val ShortcutKeys = NavigationKeys.keys + (KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z) +
    (KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9)

private fun keyLabel(code: Int): String = NavigationKeys[code] ?: KeyEvent.keyCodeToString(code).removePrefix("KEYCODE_")

internal data class ReaderKey(val code: Int, val modifiers: Int = 0) {
    val label: String
        get() = (ShortcutModifiers.filter { (flag, _) -> modifiers and flag != 0 }.map { it.second } +
            keyLabel(code)).joinToString("+")

    fun matches(event: KeyEvent): Boolean =
        event.keyCode == code && (KeyEvent.normalizeMetaState(event.metaState) and ShortcutModifierMask) == modifiers
}

internal enum class ReaderCommand(val label: String, val default: ReaderKey?) {
    // Workspace navigation (7 commands)
    GoHome("Go to Home", ReaderKey(KeyEvent.KEYCODE_1, KeyEvent.META_CTRL_ON)),
    GoLibrary("Go to Library", ReaderKey(KeyEvent.KEYCODE_2, KeyEvent.META_CTRL_ON)),
    GoReadingPath("Go to Reading Path", ReaderKey(KeyEvent.KEYCODE_3, KeyEvent.META_CTRL_ON)),
    GoStats("Go to Stats", ReaderKey(KeyEvent.KEYCODE_4, KeyEvent.META_CTRL_ON)),
    OpenBook("Open book", ReaderKey(KeyEvent.KEYCODE_O, KeyEvent.META_CTRL_ON)),
    OpenSettings("Open Settings", ReaderKey(KeyEvent.KEYCODE_COMMA, KeyEvent.META_CTRL_ON)),
    Dismiss("Close panel / Back", ReaderKey(KeyEvent.KEYCODE_ESCAPE)),
    // Reader navigation & tools (8 commands)
    Previous("Previous page", ReaderKey(KeyEvent.KEYCODE_DPAD_LEFT)),
    Next("Next page", ReaderKey(KeyEvent.KEYCODE_DPAD_RIGHT)),
    Find("Find in book", ReaderKey(KeyEvent.KEYCODE_F, KeyEvent.META_CTRL_ON)),
    Contents("Open contents", ReaderKey(KeyEvent.KEYCODE_C)),
    Saved("Open saved items", ReaderKey(KeyEvent.KEYCODE_B, KeyEvent.META_SHIFT_ON)),
    Bookmark("Toggle bookmark", ReaderKey(KeyEvent.KEYCODE_B)),
    PauseTracker("Pause / resume tracker", ReaderKey(KeyEvent.KEYCODE_P)),
    Controls("Show or hide reading controls", ReaderKey(KeyEvent.KEYCODE_F11.takeIf { it in ShortcutKeys } ?: KeyEvent.KEYCODE_F)),
    // Read Aloud & dictionary (4 commands)
    TtsPlayPause("Read aloud play / pause", ReaderKey(KeyEvent.KEYCODE_SPACE)),
    TtsPrevSentence("Previous spoken sentence", ReaderKey(KeyEvent.KEYCODE_LEFT_BRACKET)),
    TtsNextSentence("Next spoken sentence", ReaderKey(KeyEvent.KEYCODE_RIGHT_BRACKET)),
    QuoteExport("Export quote card", ReaderKey(KeyEvent.KEYCODE_Q, KeyEvent.META_CTRL_ON)),
    MarkWordKnown("Mark looked-up word known", ReaderKey(KeyEvent.KEYCODE_K)),
}

internal typealias ReaderKeymap = Map<ReaderCommand, ReaderKey?>

internal val DefaultReaderKeymap: ReaderKeymap = ReaderCommand.entries.associateWith { it.default }

internal fun loadReaderKeymap(preferences: SharedPreferences): ReaderKeymap = ReaderCommand.entries.associateWith { command ->
    val saved = preferences.getString("shortcut_${command.name}", null)
    if (saved == null) command.default
    else {
        val code = saved.substringBefore(':').toIntOrNull()
        val modifiers = saved.substringAfter(':', "0").toIntOrNull()
        if (code != null && code in ShortcutKeys && modifiers != null && (modifiers and ShortcutModifierMask) == modifiers) {
            ReaderKey(code, modifiers)
        } else null
    }
}

internal fun saveReaderKeymap(preferences: SharedPreferences, bindings: ReaderKeymap) {
    preferences.edit {
        bindings.forEach { (command, key) ->
            val name = "shortcut_${command.name}"
            if (key == command.default) remove(name)
            else putString(name, key?.let { "${it.code}:${it.modifiers}" }.orEmpty())
        }
    }
}

internal class ReaderKeyInput {
    var handle: ((KeyEvent) -> Boolean)? = null
}

@Composable
internal fun ReaderShortcutSettings(bindings: ReaderKeymap, onChange: (ReaderKeymap) -> Unit) {
    var editing by rememberSaveable { mutableStateOf<ReaderCommand?>(null) }
    SectionHeading("Reader keyboard shortcuts")
    ReaderCommand.entries.forEach { command ->
        ActionRow(command.label, bindings[command]?.label ?: "Unassigned") { editing = command }
    }
    TextButton(onClick = { onChange(DefaultReaderKeymap) }, enabled = bindings != DefaultReaderKeymap) {
        Text("Restore default shortcuts")
    }
    editing?.let { command ->
        ShortcutEditor(command, bindings, { editing = null }) { key ->
            onChange(bindings + (command to key))
            editing = null
        }
    }
}

@Composable
private fun ShortcutEditor(command: ReaderCommand, bindings: ReaderKeymap, onClose: () -> Unit, onSave: (ReaderKey?) -> Unit) {
    val p = LocalYedu.current
    val previous = bindings[command]
    var code by rememberSaveable(command) { mutableIntStateOf(previous?.code ?: KeyEvent.KEYCODE_UNKNOWN) }
    var modifiers by rememberSaveable(command) { mutableIntStateOf(previous?.modifiers ?: 0) }
    var pickerOpen by remember { mutableStateOf(false) }
    val key = if (code == KeyEvent.KEYCODE_UNKNOWN) null else ReaderKey(code, modifiers)
    val conflict = key?.let { bindings.entries.firstOrNull { (action, assigned) -> action != command && assigned == key } }
    AlertDialog(
        modifier = Modifier.onPreviewKeyEvent { keyEv ->
            if (keyEv.type == KeyEventType.KeyDown) {
                val native = keyEv.nativeKeyEvent
                if (native.keyCode in ShortcutKeys) {
                    code = native.keyCode
                    modifiers = KeyEvent.normalizeMetaState(native.metaState) and ShortcutModifierMask
                    pickerOpen = false
                    return@onPreviewKeyEvent true
                }
            }
            false
        },
        title = { Text(command.label) },
        onDismissRequest = onClose,
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Press any hardware key combination now, or choose below:",
                    color = p.muted,
                )
                Box {
                    TextButton(onClick = { pickerOpen = true }) {
                        Text(key?.let { keyLabel(it.code) } ?: "Choose a key")
                    }
                    DropdownMenu(pickerOpen, { pickerOpen = false }, Modifier.heightIn(max = 300.dp)) {
                        ShortcutKeys.forEach { choice ->
                            DropdownMenuItem(
                                text = { Text(keyLabel(choice)) },
                                onClick = {
                                    code = choice
                                    pickerOpen = false
                                },
                            )
                        }
                    }
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    ShortcutModifiers.forEach { (flag, label) ->
                        FilterChip(
                            selected = (modifiers and flag) != 0,
                            onClick = { modifiers = modifiers xor flag },
                            label = { Text(label) },
                        )
                    }
                }
                if (key != null && conflict != null) {
                    Text(
                        "${key.label} is assigned to ${conflict.key.label}.",
                        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                        color = p.red,
                    )
                }
                if (previous != null) TextButton(onClick = { onSave(null) }) { Text("Remove shortcut") }
            }
        },
        confirmButton = {
            TextButton(onClick = { onSave(key) }, enabled = key != null && conflict == null) { Text("Save shortcut") }
        },
        dismissButton = { TextButton(onClick = onClose) { Text("Cancel") } },
    )
}
