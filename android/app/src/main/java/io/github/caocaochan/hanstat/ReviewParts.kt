package io.github.caocaochan.hanstat

import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.selectAll
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

// What the screens for importing, exporting and options of flashcards are made of.

/** A screen above everything else: a bar, what scrolls, and what stays at the bottom. */
/** The page makes room for the keyboard itself: Android must not push the window up as well. */
@Suppress("DEPRECATION") // Android 10 knows no other way.
@Composable
internal fun OwnKeyboardRoom() {
    val window = LocalActivity.current?.window
    DisposableEffect(window) {
        val before = window?.attributes?.softInputMode ?: 0
        window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        onDispose { window?.setSoftInputMode(before) }
    }
}

@Composable
internal fun ReviewPageFrame(
    title: String, about: String?, back: () -> Unit, action: (@Composable () -> Unit)? = null,
    bottom: (@Composable ColumnScope.() -> Unit)? = null, scrolls: Boolean = true, content: @Composable ColumnScope.() -> Unit,
) {
    val p = LocalYedu.current
    BackHandler(onBack = back)
    OwnKeyboardRoom()
    // Nothing behind it gets a touch or a key.
    val page = remember { FocusRequester() }
    LaunchedEffect(Unit) { quietly { page.requestFocus() } }
    val edges = WindowInsets.safeDrawing.union(WindowInsets.ime)
    Box(
        Modifier.focusRequester(page).focusTarget().fillMaxSize().background(if (p.isEInk) p.base else p.mantle).pointerInput(Unit) { detectTapGestures {} }.windowInsetsPadding(edges),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(Modifier.widthIn(max = 640.dp).fillMaxSize()) {
            Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(start = 4.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                GlyphButton(Glyph.Back, "Back", onClick = back)
                Column(Modifier.weight(1f).padding(start = 4.dp)) {
                    Text(title, Modifier.semantics { heading() }, color = p.text, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (!about.isNullOrEmpty()) Text(about, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                action?.invoke()
            }
            HorizontalDivider(color = p.border.copy(alpha = if (p.isEInk) 1f else 0.5f))
            if (scrolls) PagedColumn(
                Modifier.weight(1f).fillMaxWidth(), Modifier.padding(horizontal = 20.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp), content = content,
            ) else Column(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 20.dp, vertical = 16.dp), Arrangement.spacedBy(12.dp), content = content)
            if (bottom != null) Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(top = 8.dp, bottom = 16.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally, bottom)
        }
        LocalYeduSnackbar.current?.let { YeduSnackbarHost(it, Modifier.align(Alignment.BottomCenter).widthIn(max = 520.dp)) }
    }
}

@Composable
internal fun PartTitle(text: String) = Text(text.uppercase(), Modifier.padding(top = 6.dp).semantics { heading() }, style = kickerStyle(), color = LocalYedu.current.accentText)

@Composable
internal fun ThinLine() = LocalYedu.current.let { p -> HorizontalDivider(thickness = 1.dp, color = if (p.isEInk) p.border else p.border.soft(0.5f)) }

/** A name with a control at its right, and a line below. */
@Composable
internal fun OptionRow(title: String, detail: String? = null, modifier: Modifier = Modifier, control: @Composable RowScope.() -> Unit) {
    val p = LocalYedu.current
    Column {
        Row(modifier.fillMaxWidth().heightIn(min = 60.dp).padding(vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, color = p.text, style = MaterialTheme.typography.titleSmall)
                if (!detail.isNullOrEmpty()) Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            control()
        }
        ThinLine()
    }
}

@Composable
internal fun OptionSwitch(title: String, detail: String?, on: Boolean, set: (Boolean) -> Unit) =
    OptionRow(
        title, detail,
        Modifier.clickable(role = Role.Switch) { set(!on) }.semantics { toggleableState = ToggleableState(on) },
    ) { YeduSwitch(on, null) }

/** A name with a control below it. */
@Composable
internal fun OptionBelow(title: String, detail: String? = null, control: @Composable ColumnScope.() -> Unit) {
    val p = LocalYedu.current
    Column {
        Column(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.spacedBy(8.dp)) {
            Column {
                Text(title, color = p.text, style = MaterialTheme.typography.titleSmall)
                if (!detail.isNullOrEmpty()) Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            control()
        }
        ThinLine()
    }
}

/** − 10 +. Holding goes on. */
@Composable
internal fun NumberStepper(what: String, value: String, less: Boolean, more: Boolean, by: (Int) -> Unit) = Stepper(what, less, more, by) {
    Box(Modifier.widthIn(min = 34.dp).semantics { contentDescription = "$what: $value" }, contentAlignment = Alignment.Center) {
        Text(value, color = LocalYedu.current.text, style = MaterialTheme.typography.titleSmall, maxLines = 1)
    }
}

private const val MOST = 9999

/** − 10 +, with a number from 0 to 9999 that can be typed. [now] reads it anew, for holding. */
@Composable
internal fun NumberField(what: String, now: () -> Int, set: (Int) -> Unit) {
    val p = LocalYedu.current
    val value = now()
    val box = rememberTextFieldState("$value")
    val inside = remember { MutableInteractionSource() }
    val typing by inside.collectIsFocusedAsState()
    val latest by rememberUpdatedState(now)
    val put by rememberUpdatedState(set)
    val focus = LocalFocusManager.current
    // An empty field keeps the number until something is typed.
    LaunchedEffect(value, typing) { if (box.text.toString().toIntOrNull() != value && !(typing && box.text.isEmpty())) box.setTextAndPlaceCursorAtEnd("$value") }
    LaunchedEffect(box) { snapshotFlow { box.text.toString() }.collect { text -> text.toIntOrNull()?.let { if (it != latest()) put(it) } } }
    // After the tap has put the cursor somewhere: typing replaces the number.
    LaunchedEffect(typing) { if (typing) { delay(60); box.edit { selectAll() } } }
    Stepper(what, value > 0, value < MOST, { by -> set((now() + by).coerceIn(0, MOST)) }) {
        BasicTextField(
            box,
            Modifier.width(56.dp).border(1.dp, if (typing) (if (p.isEInk) p.text else p.accent) else p.border, RoundedCornerShape(8.dp)).padding(vertical = 7.dp).semantics { contentDescription = what },
            inputTransformation = { if (length > 4 || !asCharSequence().all { it in '0'..'9' }) revertAllChanges() },
            textStyle = MaterialTheme.typography.titleSmall.copy(color = p.text, textAlign = TextAlign.Center), cursorBrush = SolidColor(p.accent), interactionSource = inside,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done), onKeyboardAction = { focus.clearFocus() },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
    }
}

@Composable
private fun Stepper(what: String, less: Boolean, more: Boolean, by: (Int) -> Unit, number: @Composable () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.clip(shape).background(if (p.isEInk) p.base else p.crust).border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.6f), shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        StepButton(Glyph.Remove, "Less: $what", less) { by(-1) }
        number()
        StepButton(Glyph.Add, "More: $what", more) { by(1) }
    }
}

@Composable
private fun StepButton(glyph: Glyph, said: String, on: Boolean, act: () -> Unit) {
    val p = LocalYedu.current
    val press = remember { MutableInteractionSource() }
    val down by press.collectIsPressedAsState()
    val now by rememberUpdatedState(act)
    val can by rememberUpdatedState(on)
    var held by remember { mutableStateOf(false) }
    LaunchedEffect(down) {
        if (!down) return@LaunchedEffect
        held = false
        delay(450)
        while (can) { held = true; now(); delay(80) }
    }
    Box(
        Modifier.size(46.dp).clickable(press, null, on, role = Role.Button) { if (!held) act() }.semantics { contentDescription = said },
        contentAlignment = Alignment.Center,
    ) { Symbol(glyph, if (on) p.text else p.muted.copy(alpha = 0.45f), 16) }
}

/** One of a list, with the list behind it. */
@Composable
internal fun PickOne(said: String, all: List<String>, at: Int?, none: String, modifier: Modifier = Modifier, pick: (Int) -> Unit) {
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(12.dp)
    val now = at?.let(all::getOrNull) ?: none
    Box(modifier) {
        Row(
            Modifier.fillMaxWidth().clip(shape).background(if (p.isEInk) p.base else p.crust).border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.6f), shape)
                .clickable(role = Role.DropdownList) { open = true }.semantics { contentDescription = "$said: $now" }.heightIn(min = 48.dp).padding(horizontal = 14.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Text(now, Modifier.weight(1f), color = p.text, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Symbol(Glyph.Expand, p.muted, 14)
        }
        DropdownMenu(open, { open = false }, containerColor = if (p.isEInk) p.base else p.surface, border = if (p.isEInk) androidx.compose.foundation.BorderStroke(1.dp, p.border) else null) {
            all.forEachIndexed { i, name ->
                DropdownMenuItem(
                    { Text(name, color = if (i == at) p.accentText else p.text) }, { open = false; pick(i) }, Modifier.semantics { selected = i == at },
                    trailingIcon = if (i == at) ({ Symbol(Glyph.Confirm, p.accentText, 16) }) else null,
                )
            }
        }
    }
}

@Composable
internal fun TickBox(on: Boolean) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(7.dp)
    val fill = if (p.isEInk) p.text else p.accent
    Box(
        Modifier.size(24.dp).background(if (on) fill else p.base, shape).border(1.5.dp, if (on) fill else p.muted, shape),
        contentAlignment = Alignment.Center,
    ) { if (on) Symbol(Glyph.Confirm, if (p.isEInk) p.base else p.onAccent, 15) }
}

/** A deck to take along, or not. */
@Composable
internal fun DeckTick(name: String, depth: Int, about: String, on: Boolean, line: Boolean, toggle: () -> Unit) {
    val p = LocalYedu.current
    if (line) ThinLine()
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Checkbox, onClick = toggle).semantics(mergeDescendants = true) { toggleableState = ToggleableState(on) }
            .padding(start = (14 + 20 * depth.coerceAtMost(6)).dp, end = 14.dp).heightIn(min = 52.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        TickBox(on)
        Text(name, Modifier.weight(1f).padding(vertical = 8.dp), color = p.text, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(about, color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

/** Something to know, in a quiet box. */
@Composable
internal fun InfoBox(glyph: Glyph, text: String, bad: Boolean = false) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(14.dp)
    val tint = if (bad) p.red else p.accent
    Row(
        Modifier.fillMaxWidth().clip(shape).background(if (p.isEInk) p.base else tint.copy(alpha = 0.12f)).border(1.dp, if (p.isEInk) p.border else tint.copy(alpha = 0.4f), shape).padding(horizontal = 14.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Symbol(glyph, if (p.isEInk) p.text else if (bad) p.red else p.accentText, 20)
        Text(text, Modifier.weight(1f), color = if (bad) p.text else p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

/** A caution banner with a warning icon, title, and explanation. */
@Composable
internal fun WarningBox(title: String, body: String, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(14.dp)
    val tint = p.yellow
    Row(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (p.isEInk) p.base else tint.copy(alpha = 0.12f))
            .border(1.dp, if (p.isEInk) p.border else tint.copy(alpha = 0.4f), shape)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.Top,
    ) {
        Symbol(Glyph.Warning, if (p.isEInk) p.text else tint, 20)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(title, color = p.text, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold)
            Text(body, color = if (p.isEInk) p.text else p.muted, style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** What a field or a column is called, what is in it, and what it is used for. */
@Composable
internal fun FieldChoice(name: String, example: String, all: List<String>, at: Int?, none: String, pick: (Int) -> Unit) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(0.42f)) {
            Text(name, color = p.text, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(example.ifEmpty { "—" }, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Symbol(Glyph.Next, p.muted, 14)
        PickOne(name, all, at, none, Modifier.weight(0.58f), pick)
    }
}

/** Asks for a time of day, in minutes after midnight. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ClockDialog(title: String, at: Int, close: () -> Unit, pick: (Int) -> Unit) {
    val p = LocalYedu.current
    val state = rememberTimePickerState(at / 60, at % 60, is24Hour = true)
    AlertDialog(
        onDismissRequest = close,
        title = { Text(title) },
        text = { Box(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), Alignment.Center) { TimePicker(state) } },
        dismissButton = { TextButton(close) { Text("Cancel", color = p.accentText) } },
        confirmButton = { TextButton({ close(); pick(state.hour * 60 + state.minute) }) { Text("Set", color = p.accentText) } },
    )
}

/** The main button at the bottom of a page. */
@Composable
internal fun BottomButton(label: String, glyph: Glyph? = null, main: Boolean = true, enabled: Boolean = true, act: () -> Unit) =
    ReviewButton(label, Modifier.fillMaxWidth().heightIn(min = 54.dp), glyph, main, enabled, act)

@Composable
internal fun BarButton(label: String, enabled: Boolean = true, act: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Box(
        Modifier.clip(shape).background(p.accent.copy(alpha = if (enabled) 1f else 0.5f)).clickable(enabled, role = Role.Button, onClick = act).heightIn(min = 44.dp).padding(horizontal = 18.dp),
        contentAlignment = Alignment.Center,
    ) { Text(label, color = p.onAccent, fontWeight = FontWeight.SemiBold) }
}

@Composable
internal fun Said(text: String?) { if (text != null) InfoBox(Glyph.Warning, text, true) }

