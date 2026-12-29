package io.github.caocaochan.hanstat

import android.content.Context
import android.hardware.input.InputManager
import android.view.InputDevice
import android.view.KeyEvent
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.reviewControllerBind
import io.github.caocaochan.hanstat.readerbridge.reviewControllerReset
import org.json.JSONObject

/** Maps an Android hardware gamepad `KeyEvent` to our shared `PadButton` name. */
internal fun gamepadButtonName(keyCode: Int, source: Int = InputDevice.SOURCE_GAMEPAD): String? {
    val fromPad = (source and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD ||
        (source and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
    return when (keyCode) {
        KeyEvent.KEYCODE_BUTTON_A -> "a"
        KeyEvent.KEYCODE_BUTTON_B -> "b"
        KeyEvent.KEYCODE_BUTTON_X -> "x"
        KeyEvent.KEYCODE_BUTTON_Y -> "y"
        KeyEvent.KEYCODE_BUTTON_L1 -> "lb"
        KeyEvent.KEYCODE_BUTTON_R1 -> "rb"
        KeyEvent.KEYCODE_BUTTON_START -> "menu"
        KeyEvent.KEYCODE_BUTTON_SELECT -> "view"
        KeyEvent.KEYCODE_DPAD_LEFT -> if (fromPad) "dpad_left" else null
        KeyEvent.KEYCODE_DPAD_UP -> if (fromPad) "dpad_up" else null
        KeyEvent.KEYCODE_DPAD_RIGHT -> if (fromPad) "dpad_right" else null
        KeyEvent.KEYCODE_DPAD_DOWN -> if (fromPad) "dpad_down" else null
        KeyEvent.KEYCODE_BUTTON_THUMBL -> "left_stick"
        KeyEvent.KEYCODE_BUTTON_THUMBR -> "right_stick"
        else -> null
    }
}

internal fun gamepadButtonLabel(name: String): String = when (name) {
    "a" -> "A"
    "b" -> "B"
    "x" -> "X"
    "y" -> "Y"
    "lb" -> "LB"
    "rb" -> "RB"
    "menu" -> "Menu"
    "view" -> "View"
    "dpad_left" -> "D-pad ←"
    "dpad_up" -> "D-pad ↑"
    "dpad_right" -> "D-pad →"
    "dpad_down" -> "D-pad ↓"
    "left_stick" -> "Left stick"
    "right_stick" -> "Right stick"
    else -> name.uppercase()
}

/** Detects the first connected hardware game controller without polling. */
internal fun connectedGamepadName(context: Context): String? {
    val im = context.getSystemService(Context.INPUT_SERVICE) as? InputManager ?: return null
    for (id in im.inputDeviceIds) {
        val dev = im.getInputDevice(id) ?: continue
        val src = dev.sources
        val isPad = (src and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD ||
            (src and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
        if (isPad && !dev.isVirtual) {
            return dev.name?.takeIf { it.isNotBlank() } ?: "Game controller"
        }
    }
    return null
}

private data class ControlRowSpec(
    val action: String,
    val label: String,
    val keyHint: String,
    val defaultBtn: String,
)

private val MODAL_CONTROLS = listOf(
    ControlRowSpec("show_or_good", "Show answer · Good", "Space", "a"),
    ControlRowSpec("again", "Again", "1", "b"),
    ControlRowSpec("undo", "Undo", "Ctrl+Z", "x"),
    ControlRowSpec("play_audio", "Play audio", "R", "y"),
    ControlRowSpec("open_in_book", "Open in book", "O", "rb"),
    ControlRowSpec("edit_card", "Edit card", "E", "menu"),
    ControlRowSpec("pause_card", "Pause card", "P", "lb"),
    ControlRowSpec("lookup_word", "Look up a word", "tap", "left_stick"),
)

private val FOUR_CONTROLS = listOf(
    ControlRowSpec("hard", "Hard (four buttons)", "2", "dpad_left"),
    ControlRowSpec("good", "Good (four buttons)", "3", "dpad_up"),
    ControlRowSpec("easy", "Easy (four buttons)", "4", "dpad_right"),
)

/** "Controller and keys" modal sheet (`docs/review-mockups/controls.png`). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReviewControlsSheet(tab: ReviewTab, keys: ReaderKeyInput) {
    if (!tab.controlsOpen) return
    val p = LocalYedu.current
    val context = LocalContext.current
    @Suppress("UNUSED_EXPRESSION") tab.ruleTurn

    var connectedName by remember { mutableStateOf(connectedGamepadName(context)) }
    var listeningAction by remember { mutableStateOf<String?>(null) }
    var lastPressed by remember { mutableStateOf<String?>(null) }

    // Listen for controller attach/detach ONLY while this sheet is open (Rule 1).
    DisposableEffect(context) {
        val im = context.getSystemService(Context.INPUT_SERVICE) as? InputManager
        val listener = object : InputManager.InputDeviceListener {
            override fun onInputDeviceAdded(deviceId: Int) { connectedName = connectedGamepadName(context) }
            override fun onInputDeviceRemoved(deviceId: Int) { connectedName = connectedGamepadName(context) }
            override fun onInputDeviceChanged(deviceId: Int) { connectedName = connectedGamepadName(context) }
        }
        im?.registerInputDeviceListener(listener, null)
        onDispose { im?.unregisterInputDeviceListener(listener) }
    }

    fun handlePadEvent(ev: KeyEvent): Boolean {
        val btn = gamepadButtonName(ev.keyCode, ev.source) ?: return false
        if (ev.action == KeyEvent.ACTION_DOWN) {
            lastPressed = btn
            val target = listeningAction
            if (target != null) {
                listeningAction = null
                val currentRules = (tab.rules ?: JSONObject()).toString()
                runCatching { reviewControllerBind(currentRules, target, btn) }.onSuccess { updated ->
                    tab.replaceRulesJson(updated)
                    tab.notice = "Button updated to ${gamepadButtonLabel(btn)}" to null
                }
            }
        }
        return true
    }

    // Intercept hardware gamepad button presses via Activity key input as well as the sheet's own Dialog window.
    DisposableEffect(keys, listeningAction) {
        val prev = keys.handle
        keys.handle = { ev -> handlePadEvent(ev) }
        onDispose { keys.handle = prev }
    }

    val rules = tab.rules ?: tab.summary?.rules ?: JSONObject()
    val ctrl = rules.optJSONObject("controller") ?: JSONObject()
    val four = rules.optBoolean("four", false)
    val rows = remember(four) {
        if (four) MODAL_CONTROLS.take(2) + FOUR_CONTROLS + MODAL_CONTROLS.drop(2) else MODAL_CONTROLS
    }

    val subtitle = when {
        listeningAction != null -> "Press any button on your controller to rebind."
        connectedName != null -> "$connectedName connected. Press a button here to find its row."
        else -> "No controller connected. Connect one to test or change its buttons."
    }

    val highlighted = listeningAction?.let { act ->
        rows.firstOrNull { it.action == act }?.let { ctrl.optString(act, it.defaultBtn) }
    } ?: lastPressed

    YeduSheet({ tab.controlsOpen = false }) {
        val sheetFocus = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { sheetFocus.requestFocus() } }
        PagedColumn(
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(sheetFocus)
                .focusable()
                .onPreviewKeyEvent { handlePadEvent(it.nativeKeyEvent) },
            inner = Modifier
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            SheetTitle("Controller and keys", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            Text(subtitle, color = if (listeningAction != null) p.accentText else p.muted, style = MaterialTheme.typography.bodySmall)

            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                GamepadDiagram(highlighted)
            }

            for (row in rows) {
                val btnName = ctrl.optString(row.action).ifEmpty { row.defaultBtn }
                val isListening = listeningAction == row.action
                val isPressed = !isListening && lastPressed == btnName
                val rowShape = RoundedCornerShape(10.dp)
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(rowShape)
                        .background(if (isListening || isPressed) p.accent.tint(if (p.dark) 0.14f else 0.09f) else Color.Transparent)
                .inkEdge(rowShape, isListening || isPressed)
                        .padding(horizontal = 8.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(row.label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = p.text)
                    val pillShape = RoundedCornerShape(7.dp)
                    Box(
                        Modifier
                            .clip(pillShape)
                            .background(if (isListening) p.accent.tint(0.22f) else p.surface)
                            .border(1.dp, if (isListening || isPressed) p.accent else p.border, pillShape)
                            .clickable(role = Role.Button) { listeningAction = if (isListening) null else row.action }
                            .semantics {
                                contentDescription = if (isListening) {
                                    "${row.label}: listening for controller button"
                                } else {
                                    "${row.label}: ${gamepadButtonLabel(btnName)}. Double tap to rebind"
                                }
                            }
                            .padding(horizontal = 10.dp, vertical = 5.dp),
                    ) {
                        Text(
                            if (isListening) "Press…" else gamepadButtonLabel(btnName),
                            style = MaterialTheme.typography.labelMedium,
                            color = if (isListening) p.accentText else p.text,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                    Box(
                        Modifier
                            .clip(pillShape)
                            .background(p.crust)
                            .border(1.dp, p.border, pillShape)
                            .padding(horizontal = 8.dp, vertical = 5.dp),
                    ) {
                        Text(row.keyHint, style = MaterialTheme.typography.labelSmall, color = p.muted)
                    }
                }
            }

            Row(
                Modifier.fillMaxWidth().padding(top = 6.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ReviewButton("Reset", glyph = Glyph.Refresh) {
                    listeningAction = null
                    val currentRules = (tab.rules ?: JSONObject()).toString()
                    runCatching { reviewControllerReset(currentRules) }.onSuccess { updated ->
                        tab.replaceRulesJson(updated)
                        tab.notice = "Controller buttons reset" to null
                    }
                }
                ReviewButton("Done", main = true) { tab.controlsOpen = false }
            }
        }
    }
}

@Composable
private fun GamepadDiagram(active: String?) {
    val p = LocalYedu.current
    val outline = p.muted.soft(0.75f)
    val padFill = p.surface
    val accent = p.accent
    val cA = p.green
    val cB = p.red
    val cX = p.blue
    val cY = p.yellow

    Box(Modifier.width(230.dp).height(152.dp)) {
        Canvas(Modifier.fillMaxSize()) {
            val w = size.width
            val h = size.height
            fun pt(x: Float, y: Float) = Offset(w * x, h * y)
            // On e-ink a part that is not pressed is an outline.
            val hollow = Stroke(1.5.dp.toPx())
            fun disc(on: Boolean, r: Float, at: Offset, lit: Color = accent) =
                if (p.isEInk && !on) drawCircle(p.text, r, at, style = hollow) else drawCircle(if (on) lit else padFill, r, at)
            fun block(on: Boolean, at: Offset, area: Size, round: Float) =
                if (p.isEInk && !on) drawRoundRect(p.text, at, area, CornerRadius(round), hollow) else drawRoundRect(if (on) accent else padFill, at, area, CornerRadius(round))

            val contour = listOf(
                0.24f to 0.16f, 0.76f to 0.16f, 0.88f to 0.25f, 0.95f to 0.54f,
                0.92f to 0.84f, 0.82f to 0.92f, 0.70f to 0.78f, 0.62f to 0.70f,
                0.38f to 0.70f, 0.30f to 0.78f, 0.18f to 0.92f, 0.08f to 0.84f,
                0.05f to 0.54f, 0.12f to 0.25f, 0.24f to 0.16f,
            )
            val path = Path().apply {
                moveTo(pt(contour[0].first, contour[0].second).x, pt(contour[0].first, contour[0].second).y)
                for (k in 1 until contour.size) {
                    val o = pt(contour[k].first, contour[k].second)
                    lineTo(o.x, o.y)
                }
            }
            drawPath(path, outline, style = Stroke(width = 1.8.dp.toPx()))

            // Shoulders LB / RB
            block(active == "lb", pt(0.16f, 0.07f), Size(w * 0.18f, h * 0.06f), 4.dp.toPx())
            block(active == "rb", pt(0.66f, 0.07f), Size(w * 0.18f, h * 0.06f), 4.dp.toPx())

            // Sticks
            disc(active == "left_stick", 14.dp.toPx(), pt(0.24f, 0.38f), accent.soft(0.45f))
            disc(active == "right_stick", 14.dp.toPx(), pt(0.62f, 0.56f), accent.soft(0.45f))

            // D-pad
            val dLit = active?.startsWith("dpad_") == true
            val dc = pt(0.36f, 0.56f)
            val arm = 13.dp.toPx()
            val thick = 5.dp.toPx()
            block(dLit, Offset(dc.x - arm, dc.y - thick), Size(arm * 2f, thick * 2f), 3.dp.toPx())
            block(dLit, Offset(dc.x - thick, dc.y - arm), Size(thick * 2f, arm * 2f), 3.dp.toPx())

            // View & Menu
            disc(active == "view", 5.dp.toPx(), pt(0.45f, 0.38f))
            disc(active == "menu", 5.dp.toPx(), pt(0.55f, 0.38f))

            // Colored face buttons
            for ((name, x, y, col) in listOf(
                PadFaceButton("y", 0.76f, 0.28f, cY),
                PadFaceButton("x", 0.69f, 0.39f, cX),
                PadFaceButton("b", 0.83f, 0.39f, cB),
                PadFaceButton("a", 0.76f, 0.50f, cA),
            )) {
                val r = if (active == name) 11.5.dp.toPx() else 9.5.dp.toPx()
                drawCircle(col, r, pt(x, y))
            }
        }
        // Labels over A/B/X/Y
        for ((lbl, x, y) in listOf(
            Triple("Y", 0.76f, 0.28f),
            Triple("X", 0.69f, 0.39f),
            Triple("B", 0.83f, 0.39f),
            Triple("A", 0.76f, 0.50f),
        )) {
            Box(
                Modifier
                    .align(Alignment.TopStart)
                    .padding(start = (230f * x - 9f).dp, top = (152f * y - 9f).dp)
                    .size(18.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(lbl, fontSize = 10.sp, fontWeight = FontWeight.Bold, color = p.crust)
            }
        }
    }
}

private data class PadFaceButton(val name: String, val x: Float, val y: Float, val color: Color)
