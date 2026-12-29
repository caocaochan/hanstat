package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import kotlin.math.max

/** Automatic height is capped at a third on phones. A supplied share can also serve as the e-reader cap. */
internal fun lookupPanelHeight(window: Float, share: Float?): Float {
    if (share == null) return max(window / 3f, minOf(220f, window * 0.6f))
    val most = window * 0.8f
    return (window * share).coerceIn(minOf(LOOKUP_LEAST_HEIGHT, most), most)
}

/** Width of the side panel in dp (tablets, landscape). */
internal fun lookupPanelWidth(window: Float, share: Float?): Float {
    if (share == null) return (window / 3f).coerceIn(LOOKUP_LEAST_WIDTH, 420f)
    return (window * share).coerceIn(LOOKUP_LEAST_WIDTH, max(LOOKUP_LEAST_WIDTH, window * 0.6f))
}

internal const val LOOKUP_LEAST_HEIGHT = 168f
internal const val LOOKUP_LEAST_WIDTH = 320f

/** The size the user dragged the popup to, as a share of the window. This device only: it is not synced. */
internal class LookupPanelSize private constructor(context: Context) {
    private val prefs = context.getSharedPreferences("popup", Context.MODE_PRIVATE)
    private var height by mutableStateOf(read(HEIGHT))
    private var width by mutableStateOf(read(WIDTH))

    fun share(side: Boolean): Float? = if (side) width else height

    fun save(side: Boolean, share: Float?) {
        if (side) width = share else height = share
        val key = if (side) WIDTH else HEIGHT
        prefs.edit { if (share == null) remove(key) else putFloat(key, share) }
    }

    private fun read(key: String): Float? = prefs.getFloat(key, 0f).takeIf { it > 0f && it < 1f }

    companion object {
        private const val HEIGHT = "popup_height_share"
        private const val WIDTH = "popup_side_width_share"
        private var instance: LookupPanelSize? = null

        fun of(context: Context): LookupPanelSize =
            instance ?: LookupPanelSize(context.applicationContext).also { instance = it }
    }
}

/**
 * Where one lookup's popup is and how it is being dragged. Lengths are px along the side that
 * changes: the height, or the width of a side panel.
 */
internal class LookupResize(initialAtStart: Boolean = false) {
    /** The popup is at the top of the screen (or at the left, for a side panel). */
    var atStart by mutableStateOf(initialAtStart)

    /** Once dragged, the popup stays on its side until the next lookup. */
    var placed = false
        private set

    /** Size asked for by the finger; below the least size the rest moves the popup out. */
    var asked by mutableStateOf<Float?>(null)
        private set
    val settle = Animatable(0f)

    /** Measured size and limits of the popup, written by its layout. */
    var shown = 0f
    var least = 0f
    var most = 0f

    private val grows get() = if (atStart) 1f else -1f

    fun start() {
        placed = true
        asked = shown
    }

    fun drag(delta: Float) {
        asked = ((asked ?: shown) + delta * grows).coerceAtMost(most)
    }

    /** How far the popup is pushed out of the screen, with the direction. */
    fun offset(): Float {
        val out = asked?.takeUnless { BuildConfig.EREADER_BUILD }?.let { least - it } ?: 0f
        return (out.coerceAtLeast(0f) + settle.value) * -grows
    }

    /** [keep] gets the new size. False when the popup was swiped away, which keeps the old one. */
    suspend fun stop(velocity: Float, closeDistance: Float, closeVelocity: Float, animate: Boolean, keep: (Float) -> Unit): Boolean {
        val size = asked ?: return true
        val out = (least - size).coerceAtLeast(0f)
        if (out > closeDistance || -velocity * grows > closeVelocity) {
            asked = null
            return false
        }
        keep(size.coerceAtLeast(least))
        settle.snapTo(if (animate) out else 0f)
        asked = null
        if (settle.value > 0f) settle.animateTo(0f, spring(stiffness = Spring.StiffnessMediumLow))
        return true
    }
}

/** Drags along the side that changes resize the popup. */
@Composable
internal fun Modifier.resizesLookup(resize: LookupResize, side: Boolean, onStop: suspend (Float) -> Unit): Modifier =
    draggable(
        rememberDraggableState(resize::drag),
        if (side) Orientation.Horizontal else Orientation.Vertical,
        onDragStarted = { resize.start() },
        onDragStopped = { onStop(it) },
    )

/** Touch area of the drag mark, along and across the popup's edge. [LOOKUP_MARK_OUT] of it is outside. */
internal val LOOKUP_MARK_LONG = 96.dp
internal val LOOKUP_MARK_OUT = 12.dp
internal val LOOKUP_MARK_IN = 16.dp

/** The mark on the edge that faces the page: drag to resize, double tap for the default size. */
@Composable
internal fun LookupMark(resize: LookupResize, side: Boolean, onReset: () -> Unit, onStep: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val color = if (BuildConfig.EREADER_BUILD) p.text else p.muted.copy(alpha = 0.6f)
    val reset by rememberUpdatedState(onReset)
    val across = LOOKUP_MARK_OUT + LOOKUP_MARK_IN
    Box(
        (if (side) Modifier.size(across, LOOKUP_MARK_LONG) else Modifier.size(LOOKUP_MARK_LONG, across))
            .then(modifier)
            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { reset() }) }
            .semantics {
                contentDescription = "Popup size"
                customActions = listOf(
                    CustomAccessibilityAction("Larger") { onStep(true); true },
                    CustomAccessibilityAction("Smaller") { onStep(false); true },
                    CustomAccessibilityAction("Reset size") { onReset(); true },
                )
            }
            .drawBehind {
                val long = 28.dp.toPx()
                val thick = 3.dp.toPx()
                val at = (if (resize.atStart) LOOKUP_MARK_IN - 7.dp else LOOKUP_MARK_OUT + 4.dp).toPx()
                val radius = CornerRadius(thick / 2)
                if (side) drawRoundRect(color, Offset(at, (size.height - long) / 2), Size(thick, long), radius)
                else drawRoundRect(color, Offset((size.width - long) / 2, at), Size(long, thick), radius)
            },
    )
}

/** Fixed strip above the entries: read aloud and Tools, or the way back from a nested lookup. */
@Composable
internal fun LookupStrip(
    playback: LookupPlayback?,
    onTools: (() -> Unit)?,
    backTo: String?,
    depth: String,
    onBack: () -> Unit,
    settings: PopupSettings,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val openGuide = LocalOpenGuide.current
    val audio = playback != null && settings.hasPlayback()
    if (backTo == null && !audio && !settings.shows("help") && (playback == null || onTools == null || !settings.shows("tools"))) {
        if (settings.shows("resize")) Box(modifier.fillMaxWidth().height(LOOKUP_MARK_IN))
        return
    }
    Column {
        // The buttons start below the mark's touch area.
        Box(modifier.fillMaxWidth().height(48.dp).padding(horizontal = 6.dp)) {
            if (backTo == null && settings.shows("help")) {
                GlyphButton(Glyph.Help, "Icons & buttons", Modifier.align(Alignment.CenterStart)) {
                    openGuide("dictionary")
                }
            }
            if (backTo != null) {
                Row(
                    Modifier.align(Alignment.CenterStart).fillMaxHeight().widthIn(max = 220.dp)
                        .clickable(role = Role.Button, onClick = onBack)
                        .padding(horizontal = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Symbol(Glyph.Back, p.accentText, 16)
                    Text(
                        backTo, Modifier.semantics { contentDescription = "Back to $backTo" },
                        style = MaterialTheme.typography.labelLarge, color = p.accentText,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(
                    depth, Modifier.align(Alignment.CenterEnd).padding(end = 8.dp),
                    style = MaterialTheme.typography.labelSmall, color = p.muted,
                )
            } else if (playback != null) {
                if (audio) Row(Modifier.align(Alignment.Center).padding(top = LOOKUP_MARK_IN), verticalAlignment = Alignment.CenterVertically) {
                    if (settings.shows("replay")) LookupStripButton(Glyph.Replay, "Replay sentence", playback.onReplay)
                    if (settings.shows("play")) if (playback.loading) {
                        Box(Modifier.size(40.dp, 24.dp), contentAlignment = Alignment.Center) {
                            if (BuildConfig.EREADER_BUILD) {
                                Symbol(Glyph.Duration, p.muted, 15)
                            } else {
                                CircularProgressIndicator(Modifier.size(16.dp), color = p.text, strokeWidth = 2.dp)
                            }
                        }
                    } else {
                        LookupStripButton(
                            if (playback.playing) Glyph.Pause else Glyph.Play,
                            if (playback.playing) "Pause read aloud" else "Play read aloud",
                            playback.onPlayPause,
                        )
                    }
                    if (settings.shows("next")) LookupStripButton(Glyph.Next, "Next sentence", playback.onNext)
                }
                if (onTools != null && settings.shows("tools")) {
                    Box(Modifier.align(Alignment.CenterEnd)) { LookupStripButton(Glyph.More, "Tools", onTools, filled = false) }
                }
            }
        }
        if (backTo == null && audio) playback.error?.let {
            Text(it, Modifier.padding(horizontal = 14.dp), color = p.red, style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable
private fun LookupStripButton(glyph: Glyph, label: String, onClick: (() -> Unit)?, filled: Boolean = true) {
    val p = LocalYedu.current
    Box(
        Modifier.width(40.dp).height(24.dp)
            .semantics { contentDescription = label }
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = lookupRipple(),
                enabled = onClick != null, role = Role.Button,
            ) { onClick?.invoke() },
        contentAlignment = Alignment.Center,
    ) {
        Symbol(glyph, if (onClick != null) p.text else p.muted.copy(alpha = 0.45f), 18, filled = filled)
    }
}

@Composable
private fun lookupRipple() = if (BuildConfig.EREADER_BUILD) null else ripple(bounded = false, radius = 18.dp)

/** One icon beside the word. Without [onClick] it only shows a state. */
@Composable
internal fun LookupIcon(
    glyph: Glyph,
    label: String,
    onClick: (() -> Unit)?,
    on: Boolean? = null,
    tint: Color? = null,
    enabled: Boolean = true,
    onLongClick: (() -> Unit)? = null,
    longClickLabel: String? = null,
) {
    val p = LocalYedu.current
    val size = Modifier.size(if (BuildConfig.EREADER_BUILD) 41.dp else 32.dp, 40.dp).semantics {
        contentDescription = label
        if (on != null) stateDescription = if (on) "On" else "Off"
    }
    Box(
        if (onClick == null) size else size.combinedClickable(
            interactionSource = remember { MutableInteractionSource() },
            indication = lookupRipple(),
            enabled = enabled,
            role = Role.Button,
            onLongClickLabel = longClickLabel,
            onLongClick = onLongClick,
            onClick = onClick,
        ),
        contentAlignment = Alignment.Center,
    ) {
        // The glyph is a letter of the icon font.
        DisableSelection { Symbol(glyph, tint ?: if (on == true) p.accentText else p.text, 20, filled = on == true) }
    }
}
