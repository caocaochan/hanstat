package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.view.KeyEvent
import android.view.View
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.FlingBehavior
import androidx.compose.foundation.gestures.ScrollScope
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix as ComposeColorMatrix
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.edit
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

/** Pure high-contrast E-Ink daylight palette: #FFFFFF paper, #000000 ink, crisp solid borders. */
internal val EInkLight = YeduPalette(
    dark = false,
    base = Color(0xFFFFFFFF),
    mantle = Color(0xFFFFFFFF),
    crust = Color(0xFFF5F5F5),
    surface = Color(0xFFEBEBEB),
    border = Color(0xFF000000),
    text = Color(0xFF000000),
    muted = Color(0xFF2B2B2B),
    accent = Color(0xFF000000),
    onAccent = Color(0xFFFFFFFF),
    teal = Color(0xFF000000),
    mauve = Color(0xFF000000),
    red = Color(0xFF000000),
    peach = Color(0xFF000000),
    yellow = Color(0xFF000000),
    green = Color(0xFF000000),
    words = listOf(
        Color(0xFF000000),
        Color(0xFF000000),
        Color(0xFF000000),
        Color(0xFF000000),
        Color(0xFF000000),
    ),
)

/** Optional inverted high-contrast E-Ink night palette: #000000 paper, #FFFFFF ink. */
internal val EInkDark = YeduPalette(
    dark = true,
    base = Color(0xFF000000),
    mantle = Color(0xFF000000),
    crust = Color(0xFF0A0A0A),
    surface = Color(0xFF1A1A1A),
    border = Color(0xFFFFFFFF),
    text = Color(0xFFFFFFFF),
    muted = Color(0xFFD4D4D4),
    accent = Color(0xFFFFFFFF),
    onAccent = Color(0xFF000000),
    teal = Color(0xFFFFFFFF),
    mauve = Color(0xFFFFFFFF),
    red = Color(0xFFFFFFFF),
    peach = Color(0xFFFFFFFF),
    yellow = Color(0xFFFFFFFF),
    green = Color(0xFFFFFFFF),
    words = listOf(
        Color(0xFFFFFFFF),
        Color(0xFFFFFFFF),
        Color(0xFFFFFFFF),
        Color(0xFFFFFFFF),
        Color(0xFFFFFFFF),
    ),
)

/** Zero-ripple Compose indication for E-Ink builds so taps never flash translucent ripples. */
internal object NoIndication : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = object : Modifier.Node(), DrawModifierNode {
        override fun ContentDrawScope.draw() {
            drawContent()
        }
    }

    override fun equals(other: Any?): Boolean = other === this
    override fun hashCode(): Int = 0
}

/** Zero-inertia fling behavior for E-Ink builds so scrolls never animate deceleration frames. */
internal object EInkZeroFling : FlingBehavior {
    override suspend fun ScrollScope.performFling(initialVelocity: Float): Float = 0f
}

/**
 * Computes a single discrete viewport page-jump scroll delta in pixels (~85% of viewport height)
 * so E-Ink lists step cleanly in one frame while keeping ~1–2 lines of visual context.
 */
internal fun computeEInkJumpDelta(
    viewportPx: Int,
    directionDown: Boolean,
    overlapFraction: Float = 0.15f,
): Float {
    val usable = (viewportPx * (1f - overlapFraction.coerceIn(0f, 0.4f))).coerceAtLeast(120f)
    return if (directionDown) usable else -usable
}

/**
 * Intercepts vertical swipes on E-Ink builds so dragging does not smooth-scroll pixel-by-pixel;
 * instead, lifting after a vertical swipe triggers a single instant page jump.
 * Taps, horizontal drags (e.g. sliders), and boundary overswipes (e.g. sheet dismiss) pass through.
 */
internal fun Modifier.einkPageJumpScroll(
    enabled: Boolean,
    canScrollBackward: () -> Boolean,
    canScrollForward: () -> Boolean,
    onJump: (directionDown: Boolean) -> Unit,
): Modifier = if (!enabled) this else pointerInput(onJump) {
    val touchSlop = viewConfiguration.touchSlop
    val jumpThresholdPx = 32.dp.toPx().coerceAtLeast(touchSlop * 1.5f)
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        val pointerId = down.id
        val start = down.position
        var dragging = false
        var totalDy = 0f
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val change = event.changes.firstOrNull { it.id == pointerId } ?: break
            if (!change.pressed) {
                if (dragging) {
                    change.consume()
                    if (abs(totalDy) >= jumpThresholdPx) {
                        onJump(totalDy < 0f)
                    }
                }
                break
            }
            val dx = change.position.x - start.x
            val dy = change.position.y - start.y
            if (!dragging) {
                if (abs(dx) > touchSlop && abs(dx) >= abs(dy)) {
                    break
                }
                if (abs(dy) > touchSlop && abs(dy) > abs(dx) * 1.15f) {
                    val wantsDown = dy < 0f
                    val canMove = if (wantsDown) canScrollForward() else canScrollBackward()
                    if (!canMove) break
                    dragging = true
                    totalDy = dy
                    change.consume()
                }
            } else {
                totalDy = dy
                change.consume()
            }
        }
    }
}

@Composable
internal fun Modifier.einkPageJumpScroll(
    state: LazyListState,
    enabled: Boolean,
    overlapFraction: Float = 0.15f,
): Modifier {
    if (!enabled) return this
    val scope = rememberCoroutineScope()
    return einkPageJumpScroll(
        enabled = true,
        canScrollBackward = { state.canScrollBackward },
        canScrollForward = { state.canScrollForward },
    ) { directionDown ->
        val delta = computeEInkJumpDelta(state.layoutInfo.viewportSize.height, directionDown, overlapFraction)
        scope.launch { state.scrollBy(delta) }
    }
}

@Composable
internal fun Modifier.einkPageJumpScroll(
    state: ScrollState,
    enabled: Boolean,
    overlapFraction: Float = 0.15f,
): Modifier {
    if (!enabled) return this
    val scope = rememberCoroutineScope()
    return einkPageJumpScroll(
        enabled = true,
        canScrollBackward = { state.canScrollBackward },
        canScrollForward = { state.canScrollForward },
    ) { directionDown ->
        val delta = computeEInkJumpDelta(state.viewportSize, directionDown, overlapFraction)
        scope.launch { state.scrollBy(delta) }
    }
}

@Composable
private fun EInkCompactButton(
    label: String,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    leading: Glyph? = null,
    trailing: Glyph? = null,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(6.dp)
    val ink = if (enabled) p.text else p.muted.copy(alpha = 0.45f)
    val stroke = if (enabled) p.border else p.border.copy(alpha = 0.35f)
    Box(
        modifier = modifier
            .clip(shape)
            .border(1.dp, stroke, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center,
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (leading != null) Symbol(leading, ink, 13)
            Text(label, style = MaterialTheme.typography.labelSmall, color = ink, maxLines = 1)
            if (trailing != null) Symbol(trailing, ink, 13)
        }
    }
}

/**
 * Crisp monochrome Page Up / Page Down jump bar for overflowing E-Ink panels (such as long
 * dictionary definitions), stepping one viewport page at a time in a single frame.
 */
@Composable
internal fun EInkScrollJumpBar(
    canScrollUp: Boolean,
    canScrollDown: Boolean,
    onPageUp: () -> Unit,
    onPageDown: () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (!canScrollUp && !canScrollDown) return
    val p = LocalYedu.current
    Column(modifier.fillMaxWidth().background(p.base)) {
        HorizontalDivider(color = p.border)
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 5.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            EInkCompactButton("Up", enabled = canScrollUp, onClick = onPageUp, modifier = Modifier.weight(1f), leading = Glyph.ArrowUp)
            EInkCompactButton("Down", enabled = canScrollDown, onClick = onPageDown, modifier = Modifier.weight(1f), leading = Glyph.ArrowDown)
        }
    }
}

internal enum class EInkTapZonePreset(val title: String, val detail: String) {
    Standard("Left / Center / Right", "Left turns back, center toggles controls, right turns forward"),
    RightHanded("Right-handed", "Right & bottom-right turn forward, left turns back, top-center toggles controls"),
    LeftHanded("Left-handed", "Left turns forward, right turns back, center toggles controls"),
}

internal enum class EInkTapAction { Previous, Next, ToggleControls }

internal enum class BooxRefreshMode(val title: String, val detail: String) {
    SystemDefault("System default", "Follow Boox E-Ink Center settings"),
    Normal("Normal", "16-level grayscale, sharpest text and images"),
    Regal("Regal", "Text-optimized waveform with minimal ghosting"),
    Balanced("Balanced", "Faster page turns with clean text"),
    A2("A2 (Fast)", "High-speed monochrome for scrolling and menus"),
    XMode("X-Mode", "Fastest refresh (falls back to A2 if unsupported)"),
}

internal data class BooxCapabilities(
    val isBooxDevice: Boolean = false,
    val sdkBundled: Boolean = false,
    val deviceLabel: String = "",
    val supportsRegal: Boolean = false,
    val supportsRefreshMode: Boolean = false,
    val supportsGlobalContrast: Boolean = false,
    val maxContrastLevel: Int = 0,
    val supportsCtmFrontLight: Boolean = false,
    val supportsSingleFrontLight: Boolean = false,
    val supportsEacControl: Boolean = false,
    val supportsNightMode: Boolean = false,
    val coldValues: List<Int> = emptyList(),
    val warmValues: List<Int> = emptyList(),
    val brightnessMin: Int = 0,
    val brightnessMax: Int = 0,
)

internal data class BooxContrastState(
    val level: Int,
    val maxLevel: Int,
    val highContrast: Boolean,
)

internal data class BooxFrontLightState(
    val isCtm: Boolean,
    val coldIndex: Int = 0,
    val coldMaxIndex: Int = 0,
    val warmIndex: Int = 0,
    val warmMaxIndex: Int = 0,
    val coldOn: Boolean = false,
    val warmOn: Boolean = false,
    val singleBrightness: Int = 0,
    val singleMin: Int = 0,
    val singleMax: Int = 0,
    val singleOn: Boolean = false,
)

internal data class BooxEacState(
    val appOptimizationEnabled: Boolean,
    val refreshConfigEnabled: Boolean,
)

internal const val EINK_BOLD_ENHANCEMENT_MAX = 30

internal enum class StatusBarPosition(val title: String) {
    Top("Top bar"),
    Bottom("Bottom bar"),
}

internal enum class StatusBarAlign(val title: String) {
    Left("Left"),
    Center("Center"),
    Right("Right"),
}

internal enum class StatusBarSlot(
    val bar: StatusBarPosition,
    val align: StatusBarAlign,
    val label: String,
    val shortLabel: String,
) {
    TopLeft(StatusBarPosition.Top, StatusBarAlign.Left, "Top · Left", "Top L"),
    TopCenter(StatusBarPosition.Top, StatusBarAlign.Center, "Top · Center", "Top C"),
    TopRight(StatusBarPosition.Top, StatusBarAlign.Right, "Top · Right", "Top R"),
    BottomLeft(StatusBarPosition.Bottom, StatusBarAlign.Left, "Bottom · Left", "Bot L"),
    BottomCenter(StatusBarPosition.Bottom, StatusBarAlign.Center, "Bottom · Center", "Bot C"),
    BottomRight(StatusBarPosition.Bottom, StatusBarAlign.Right, "Bottom · Right", "Bot R"),
    ;

    companion object {
        fun of(bar: StatusBarPosition, align: StatusBarAlign): StatusBarSlot =
            entries.first { it.bar == bar && it.align == align }
    }
}

internal enum class StatusBarProgressPosition(val title: String) {
    Off("Off"),
    Top("Top bar"),
    Bottom("Bottom bar"),
}

internal enum class FullscreenStatusItemKind(
    val title: String,
    val shortTitle: String,
    val sampleText: String,
    val glyph: Glyph?,
) {
    Location("Page / location", "Page", "1/2", Glyph.TextFile),
    BookPercent("Book progress (%)", "Book %", "38%", Glyph.Reader),
    ChapterTitle("Chapter title", "Chapter", "第二章 · 雾里的人", Glyph.Contents),
    ChapterTimeLeft("Time left in chapter", "Ch time", "4m", Glyph.Duration),
    ChapterRemainingPct("% left in chapter", "Ch % left", "-75%", Glyph.Progress),
    BookTimeLeft("Time left in book", "Book time", "3h 20m", Glyph.BookTime),
    Battery("Battery", "Battery", "80%", Glyph.BatteryFull),
    Clock("Current time", "Clock", "16:15", Glyph.Time),
}

internal fun defaultFullscreenStatusSlots(): Map<FullscreenStatusItemKind, StatusBarSlot> = linkedMapOf(
    FullscreenStatusItemKind.Location to StatusBarSlot.BottomLeft,
    FullscreenStatusItemKind.BookPercent to StatusBarSlot.BottomLeft,
    FullscreenStatusItemKind.ChapterTimeLeft to StatusBarSlot.BottomLeft,
    FullscreenStatusItemKind.Battery to StatusBarSlot.BottomRight,
    FullscreenStatusItemKind.Clock to StatusBarSlot.BottomRight,
)

internal enum class FullscreenStatusPreset(
    val title: String,
    val topBar: Boolean,
    val bottomBar: Boolean,
    val progressBar: StatusBarProgressPosition,
    val slots: Map<FullscreenStatusItemKind, StatusBarSlot>,
) {
    Kindle(
        title = "Kindle (Bottom)",
        topBar = false,
        bottomBar = true,
        progressBar = StatusBarProgressPosition.Off,
        slots = defaultFullscreenStatusSlots(),
    ),
    Split(
        title = "Split (Top & Bottom)",
        topBar = true,
        bottomBar = true,
        progressBar = StatusBarProgressPosition.Bottom,
        slots = linkedMapOf(
            FullscreenStatusItemKind.ChapterTitle to StatusBarSlot.TopLeft,
            FullscreenStatusItemKind.Battery to StatusBarSlot.TopRight,
            FullscreenStatusItemKind.Clock to StatusBarSlot.TopRight,
            FullscreenStatusItemKind.Location to StatusBarSlot.BottomLeft,
            FullscreenStatusItemKind.ChapterTimeLeft to StatusBarSlot.BottomCenter,
            FullscreenStatusItemKind.BookPercent to StatusBarSlot.BottomRight,
        ),
    ),
    Minimal(
        title = "Minimal",
        topBar = false,
        bottomBar = true,
        progressBar = StatusBarProgressPosition.Off,
        slots = linkedMapOf(
            FullscreenStatusItemKind.Location to StatusBarSlot.BottomLeft,
            FullscreenStatusItemKind.BookPercent to StatusBarSlot.BottomCenter,
            FullscreenStatusItemKind.Clock to StatusBarSlot.BottomRight,
        ),
    ),
}

internal data class EInkSettings(
    val invertNight: Boolean = false,
    /** Smooth 0..30 glyph stroke bold enhancement (0 = off, 30 = heaviest). */
    val boldEnhancement: Int = 0,
    val grayscaleImages: Boolean = BuildConfig.EREADER_BUILD,
    /** Tap screen zones to turn pages / toggle controls. */
    val tapZonesEnabled: Boolean = BuildConfig.EREADER_BUILD,
    val tapZonePreset: EInkTapZonePreset = EInkTapZonePreset.Standard,
    /** Only turn pages when there is no word under the tap. */
    val tapWordBeforeTurn: Boolean = true,
    /** Horizontal swipe/fling to turn pages in paged mode. */
    val swipeToTurn: Boolean = true,
    val hardwareKeysEnabled: Boolean = BuildConfig.EREADER_BUILD,
    val swapHardwareKeys: Boolean = false,
    /** Always open books in full-screen mode (off by default). */
    val openReaderFullscreen: Boolean = false,
    /** Persistent full-screen top status bar. */
    val fullscreenTopBar: Boolean = false,
    /** Persistent full-screen bottom status bar. */
    val fullscreenBottomBar: Boolean = BuildConfig.EREADER_BUILD,
    /** Placement of each full-screen status bar item (absent = Off). */
    val fullscreenItemSlots: Map<FullscreenStatusItemKind, StatusBarSlot> = defaultFullscreenStatusSlots(),
    /** Optional thin monochrome progress line on the top or bottom status bar. */
    val fullscreenProgressBar: StatusBarProgressPosition = StatusBarProgressPosition.Off,
    val fullscreenHideTrackingButton: Boolean = false,
    /** Keep the screen awake while reading. */
    val keepScreenOn: Boolean = false,
    /** Full-screen anti-ghosting refresh every N page turns (0 = off). */
    val fullRefreshCadence: Int = if (BuildConfig.EREADER_BUILD) 10 else 0,
    val refreshOnChapter: Boolean = BuildConfig.EREADER_BUILD,
    val refreshAfterIllustration: Boolean = BuildConfig.EREADER_BUILD,
    val useOnyxEpd: Boolean = BuildConfig.EREADER_BUILD,
    val booxRefreshMode: BooxRefreshMode = if (BuildConfig.EREADER_BUILD) BooxRefreshMode.Regal else BooxRefreshMode.SystemDefault,
    /** Fast refresh mode used automatically for menus, sheets, popup dictionary, and non-reader screens. */
    val booxUiRefreshMode: BooxRefreshMode = if (BuildConfig.EREADER_BUILD) BooxRefreshMode.Balanced else BooxRefreshMode.SystemDefault,
    val booxDeepGc: Boolean = false,
    val booxDither: Boolean = false,
    val paginatedLists: Boolean = BuildConfig.EREADER_BUILD,
) {
    /** Backwards-compatible flag: true whenever bold enhancement is > 0. */
    val fontWeightBoost: Boolean get() = boldEnhancement > 0

    /** True if either the top or bottom full-screen status bar is enabled. */
    val fullscreenStatusBar: Boolean get() = fullscreenTopBar || fullscreenBottomBar

    fun itemsIn(bar: StatusBarPosition, align: StatusBarAlign): List<FullscreenStatusItemKind> =
        FullscreenStatusItemKind.entries.filter {
            val slot = fullscreenItemSlots[it]
            slot != null && slot.bar == bar && slot.align == align
        }

    fun hasContentOn(bar: StatusBarPosition): Boolean {
        val barEnabled = if (bar == StatusBarPosition.Top) fullscreenTopBar else fullscreenBottomBar
        if (!barEnabled) return false
        val hasProgress = (bar == StatusBarPosition.Top && fullscreenProgressBar == StatusBarProgressPosition.Top) ||
            (bar == StatusBarPosition.Bottom && fullscreenProgressBar == StatusBarProgressPosition.Bottom)
        return hasProgress || fullscreenItemSlots.values.any { it.bar == bar }
    }

    fun withItemSlot(kind: FullscreenStatusItemKind, slot: StatusBarSlot?): EInkSettings {
        val next = LinkedHashMap(fullscreenItemSlots)
        if (slot == null) next.remove(kind) else next[kind] = slot
        return copy(
            fullscreenItemSlots = next,
            fullscreenTopBar = fullscreenTopBar || slot?.bar == StatusBarPosition.Top,
            fullscreenBottomBar = fullscreenBottomBar || slot?.bar == StatusBarPosition.Bottom,
        )
    }

    fun withPreset(preset: FullscreenStatusPreset): EInkSettings = copy(
        fullscreenTopBar = preset.topBar,
        fullscreenBottomBar = preset.bottomBar,
        fullscreenProgressBar = preset.progressBar,
        fullscreenItemSlots = LinkedHashMap(preset.slots),
    )
}

internal val LocalEInkSettings = staticCompositionLocalOf { EInkSettings() }

internal class EInkSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("eink_prefs", Context.MODE_PRIVATE)

    fun load(): EInkSettings {
        val e = BuildConfig.EREADER_BUILD
        val presetName = prefs.getString("tap_zone_preset", null)
        val preset = EInkTapZonePreset.entries.firstOrNull { it.name == presetName } ?: EInkTapZonePreset.Standard
        val cadence = prefs.getInt("full_refresh_cadence", if (e) 10 else 0)
        val booxModeName = prefs.getString("boox_refresh_mode", null)
        val booxMode = BooxRefreshMode.entries.firstOrNull { it.name == booxModeName }
            ?: if (e) BooxRefreshMode.Regal else BooxRefreshMode.SystemDefault
        val booxUiModeName = prefs.getString("boox_ui_refresh_mode", null)
        val booxUiMode = BooxRefreshMode.entries.firstOrNull { it.name == booxUiModeName }
            ?: if (e) BooxRefreshMode.Balanced else BooxRefreshMode.SystemDefault
        val boldLevel = if (prefs.contains("bold_enhancement")) {
            prefs.getInt("bold_enhancement", 0).coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        } else if (prefs.getBoolean("font_weight_boost", false)) {
            10
        } else {
            0
        }
        val topBar: Boolean
        val bottomBar: Boolean
        val progressPos: StatusBarProgressPosition
        val itemSlots: Map<FullscreenStatusItemKind, StatusBarSlot>
        if (prefs.contains("fullscreen_item_slots")) {
            topBar = prefs.getBoolean("fullscreen_top_bar", false)
            bottomBar = prefs.getBoolean("fullscreen_bottom_bar", e)
            val progName = prefs.getString("fullscreen_progress_bar", null)
            progressPos = StatusBarProgressPosition.entries.firstOrNull { it.name == progName }
                ?: StatusBarProgressPosition.Off
            val raw = prefs.getString("fullscreen_item_slots", "").orEmpty()
            val parsed = LinkedHashMap<FullscreenStatusItemKind, StatusBarSlot>()
            if (raw.isNotBlank()) {
                raw.split(',').forEach { entry ->
                    val eq = entry.indexOf('=')
                    if (eq > 0) {
                        val kind = FullscreenStatusItemKind.entries.firstOrNull { it.name == entry.substring(0, eq) }
                        val slot = StatusBarSlot.entries.firstOrNull { it.name == entry.substring(eq + 1) }
                        if (kind != null && slot != null) parsed[kind] = slot
                    }
                }
            }
            itemSlots = parsed
        } else {
            // Migrate legacy single bottom-bar boolean prefs cleanly.
            topBar = false
            bottomBar = prefs.getBoolean("fullscreen_status_bar", e)
            progressPos = if (prefs.getBoolean("fullscreen_show_progress_line", false)) {
                StatusBarProgressPosition.Bottom
            } else {
                StatusBarProgressPosition.Off
            }
            val migrated = LinkedHashMap<FullscreenStatusItemKind, StatusBarSlot>()
            if (prefs.getBoolean("fullscreen_show_location", true)) migrated[FullscreenStatusItemKind.Location] = StatusBarSlot.BottomLeft
            if (prefs.getBoolean("fullscreen_show_book_percent", true)) migrated[FullscreenStatusItemKind.BookPercent] = StatusBarSlot.BottomLeft
            if (prefs.getBoolean("fullscreen_show_chapter_title", false)) migrated[FullscreenStatusItemKind.ChapterTitle] = StatusBarSlot.BottomLeft
            if (prefs.getBoolean("fullscreen_show_chapter_time_left", true)) migrated[FullscreenStatusItemKind.ChapterTimeLeft] = StatusBarSlot.BottomLeft
            if (prefs.getBoolean("fullscreen_show_chapter_remaining_pct", false)) migrated[FullscreenStatusItemKind.ChapterRemainingPct] = StatusBarSlot.BottomLeft
            if (prefs.getBoolean("fullscreen_show_book_time_left", false)) migrated[FullscreenStatusItemKind.BookTimeLeft] = StatusBarSlot.BottomLeft
            if (prefs.getBoolean("fullscreen_show_battery", true)) migrated[FullscreenStatusItemKind.Battery] = StatusBarSlot.BottomRight
            if (prefs.getBoolean("fullscreen_show_clock", true)) migrated[FullscreenStatusItemKind.Clock] = StatusBarSlot.BottomRight
            itemSlots = migrated
        }
        return EInkSettings(
            invertNight = prefs.getBoolean("invert_night", false),
            boldEnhancement = boldLevel,
            grayscaleImages = prefs.getBoolean("grayscale_images", e),
            tapZonesEnabled = prefs.getBoolean("tap_zones_enabled", e),
            tapZonePreset = preset,
            tapWordBeforeTurn = prefs.getBoolean("tap_word_before_turn", true),
            swipeToTurn = prefs.getBoolean("swipe_to_turn", true),
            hardwareKeysEnabled = prefs.getBoolean("hardware_keys_enabled", e),
            swapHardwareKeys = prefs.getBoolean("swap_hardware_keys", false),
            openReaderFullscreen = prefs.getBoolean("open_reader_fullscreen", false),
            fullscreenTopBar = topBar,
            fullscreenBottomBar = bottomBar,
            fullscreenItemSlots = itemSlots,
            fullscreenProgressBar = progressPos,
            fullscreenHideTrackingButton = prefs.getBoolean("fullscreen_hide_tracking_button", false),
            keepScreenOn = prefs.getBoolean("keep_screen_on", false),
            fullRefreshCadence = if (cadence in setOf(0, 5, 10, 20)) cadence else if (e) 10 else 0,
            refreshOnChapter = prefs.getBoolean("refresh_on_chapter", e),
            refreshAfterIllustration = prefs.getBoolean("refresh_after_illustration", e),
            useOnyxEpd = prefs.getBoolean("use_onyx_epd", e),
            booxRefreshMode = booxMode,
            booxUiRefreshMode = booxUiMode,
            booxDeepGc = prefs.getBoolean("boox_deep_gc", false),
            booxDither = prefs.getBoolean("boox_dither", false),
            paginatedLists = prefs.getBoolean("paginated_lists", e),
        )
    }

    fun save(settings: EInkSettings) {
        val clampedBold = settings.boldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        val encodedSlots = FullscreenStatusItemKind.entries.mapNotNull { kind ->
            settings.fullscreenItemSlots[kind]?.let { slot -> "${kind.name}=${slot.name}" }
        }.joinToString(",")
        prefs.edit {
            putBoolean("invert_night", settings.invertNight)
            putInt("bold_enhancement", clampedBold)
            putBoolean("font_weight_boost", clampedBold > 0)
            putBoolean("grayscale_images", settings.grayscaleImages)
            putBoolean("tap_zones_enabled", settings.tapZonesEnabled)
            putString("tap_zone_preset", settings.tapZonePreset.name)
            putBoolean("tap_word_before_turn", settings.tapWordBeforeTurn)
            putBoolean("swipe_to_turn", settings.swipeToTurn)
            putBoolean("hardware_keys_enabled", settings.hardwareKeysEnabled)
            putBoolean("swap_hardware_keys", settings.swapHardwareKeys)
            putBoolean("open_reader_fullscreen", settings.openReaderFullscreen)
            putBoolean("fullscreen_top_bar", settings.fullscreenTopBar)
            putBoolean("fullscreen_bottom_bar", settings.fullscreenBottomBar)
            putString("fullscreen_item_slots", encodedSlots)
            putString("fullscreen_progress_bar", settings.fullscreenProgressBar.name)
            putBoolean("fullscreen_status_bar", settings.fullscreenStatusBar)
            putBoolean("fullscreen_hide_tracking_button", settings.fullscreenHideTrackingButton)
            putBoolean("keep_screen_on", settings.keepScreenOn)
            putInt("full_refresh_cadence", settings.fullRefreshCadence)
            putBoolean("refresh_on_chapter", settings.refreshOnChapter)
            putBoolean("refresh_after_illustration", settings.refreshAfterIllustration)
            putBoolean("use_onyx_epd", settings.useOnyxEpd)
            putString("boox_refresh_mode", settings.booxRefreshMode.name)
            putString("boox_ui_refresh_mode", settings.booxUiRefreshMode.name)
            putBoolean("boox_deep_gc", settings.booxDeepGc)
            putBoolean("boox_dither", settings.booxDither)
            putBoolean("paginated_lists", settings.paginatedLists)
        }
    }
}

/**
 * Resolves a screen tap at ([x], [y]) inside ([width] × [height]) into a page-turn or menu action.
 * Vertical-rl books automatically mirror left/right page direction so tapping left turns forward.
 */
internal fun resolveEInkTapZone(
    x: Float,
    y: Float,
    width: Float,
    height: Float,
    vertical: Boolean,
    preset: EInkTapZonePreset,
): EInkTapAction {
    if (width <= 0f || height <= 0f) return EInkTapAction.ToggleControls
    val nx = (x / width).coerceIn(0f, 1f)
    val ny = (y / height).coerceIn(0f, 1f)
    val raw = when (preset) {
        EInkTapZonePreset.Standard -> when {
            nx < 0.28f -> EInkTapAction.Previous
            nx > 0.72f -> EInkTapAction.Next
            else -> EInkTapAction.ToggleControls
        }
        EInkTapZonePreset.RightHanded -> when {
            nx < 0.26f -> EInkTapAction.Previous
            nx > 0.66f || (ny > 0.68f && nx >= 0.34f) -> EInkTapAction.Next
            else -> EInkTapAction.ToggleControls
        }
        EInkTapZonePreset.LeftHanded -> when {
            nx < 0.34f -> EInkTapAction.Next
            nx > 0.74f -> EInkTapAction.Previous
            else -> EInkTapAction.ToggleControls
        }
    }
    return if (!vertical) raw else when (raw) {
        EInkTapAction.Previous -> EInkTapAction.Next
        EInkTapAction.Next -> EInkTapAction.Previous
        EInkTapAction.ToggleControls -> EInkTapAction.ToggleControls
    }
}

/** Whether a tap lies inside the outer page-turn edge strip (always turns pages even when word-tap priority is on). */
internal fun isEInkOuterEdgeTap(x: Float, width: Float): Boolean {
    if (width <= 0f) return false
    val nx = x / width
    return nx < 0.18f || nx > 0.82f
}

/**
 * Maps standard E-Ink hardware page-turn buttons (Volume keys, Page Up/Down, D-Pad,
 * Bluetooth page-turners, Boox/Bigme/Meebook side buttons) to Next/Previous commands.
 */
internal fun resolveEInkHardwareKey(keyCode: Int, swap: Boolean): ReaderCommand? {
    val base = when (keyCode) {
        KeyEvent.KEYCODE_VOLUME_UP,
        KeyEvent.KEYCODE_PAGE_UP,
        KeyEvent.KEYCODE_DPAD_UP,
        KeyEvent.KEYCODE_DPAD_LEFT,
        KeyEvent.KEYCODE_MEDIA_PREVIOUS,
        KeyEvent.KEYCODE_F1,
        -> ReaderCommand.Previous
        KeyEvent.KEYCODE_VOLUME_DOWN,
        KeyEvent.KEYCODE_PAGE_DOWN,
        KeyEvent.KEYCODE_DPAD_DOWN,
        KeyEvent.KEYCODE_DPAD_RIGHT,
        KeyEvent.KEYCODE_MEDIA_NEXT,
        KeyEvent.KEYCODE_F2,
        KeyEvent.KEYCODE_SPACE,
        -> ReaderCommand.Next
        else -> null
    } ?: return null
    if (!swap) return base
    return if (base == ReaderCommand.Previous) ReaderCommand.Next else ReaderCommand.Previous
}

/** Grayscale + gentle contrast normalization filter for Android Canvas bitmap blits. */
internal val EInkAndroidGrayscaleFilter: ColorMatrixColorFilter by lazy {
    val sat = ColorMatrix().apply { setSaturation(0f) }
    val contrast = ColorMatrix(
        floatArrayOf(
            1.12f, 0f, 0f, 0f, -14f,
            0f, 1.12f, 0f, 0f, -14f,
            0f, 0f, 1.12f, 0f, -14f,
            0f, 0f, 0f, 1f, 0f,
        ),
    )
    sat.postConcat(contrast)
    ColorMatrixColorFilter(sat)
}

/** Grayscale + gentle contrast normalization filter for Compose Image composables (covers, art). */
internal val EInkComposeGrayscaleFilter: ColorFilter by lazy {
    val sat = ComposeColorMatrix().apply { setToSaturation(0f) }
    val contrast = ComposeColorMatrix(
        floatArrayOf(
            1.10f, 0f, 0f, 0f, -12f,
            0f, 1.10f, 0f, 0f, -12f,
            0f, 0f, 1.10f, 0f, -12f,
            0f, 0f, 0f, 1f, 0f,
        ),
    )
    sat.timesAssign(contrast)
    ColorFilter.colorMatrix(sat)
}

/**
 * Onyx / Boox EPD, frontlight, contrast, and EAC bridge delegating to the flavor-specific
 * [BooxPlatform] implementation (`onyxsdk-device` AAR on `ereader`, reflection fallback on `standard`).
 */
internal object EInkEpdBridge {
    val isOnyxAvailable: Boolean get() = BooxPlatform.isBooxDevice

    fun probe(context: Context): BooxCapabilities = BooxPlatform.probe(context)

    fun requestFullRefresh(view: View?, deep: Boolean = false): Boolean =
        BooxPlatform.requestFullRefresh(view, deep)

    fun applyRefreshMode(view: View?, mode: BooxRefreshMode): Boolean =
        BooxPlatform.applyRefreshMode(view, mode)

    fun clearRefreshMode(view: View?) = BooxPlatform.clearRefreshMode(view)

    fun applyDither(enabled: Boolean) = BooxPlatform.applyDither(enabled)

    fun requestRegalRepaint(view: View?): Boolean = BooxPlatform.requestRegalRepaint(view)
}

/**
 * Tracks page turns, chapter transitions, and leaving illustrated pages to schedule
 * anti-ghosting full refreshes.
 */
internal class EInkRefreshState {
    var pagesSinceRefresh: Int = 0
        private set
    var flashNonce by mutableIntStateOf(0)
        private set

    fun recordTurn(
        settings: EInkSettings,
        chapterChanged: Boolean,
        leftIllustration: Boolean,
        view: View?,
    ): Boolean {
        pagesSinceRefresh += 1
        val cadenceHit = settings.fullRefreshCadence > 0 && pagesSinceRefresh >= settings.fullRefreshCadence
        val chapterHit = settings.refreshOnChapter && chapterChanged
        val imageHit = settings.refreshAfterIllustration && leftIllustration
        if (cadenceHit || chapterHit || imageHit) {
            triggerFullRefresh(settings, view)
            return true
        }
        return false
    }

    fun triggerFullRefresh(settings: EInkSettings, view: View?) {
        pagesSinceRefresh = 0
        if (settings.useOnyxEpd && EInkEpdBridge.requestFullRefresh(view, deep = settings.booxDeepGc)) {
            return
        }
        flashNonce += 1
    }
}

/**
 * Generic E-Ink anti-ghosting flash overlay: flashes pure black then pure white for ~150 ms
 * total to clear EPD microcapsule residue on any Android e-reader without vendor SDK hooks.
 */
@Composable
internal fun EInkFullRefreshOverlay(nonce: Int) {
    var phase by androidx.compose.runtime.remember { mutableIntStateOf(0) }
    LaunchedEffect(nonce) {
        if (nonce <= 0) return@LaunchedEffect
        phase = 1
        delay(85)
        phase = 2
        delay(70)
        phase = 0
    }
    if (phase != 0) {
        Box(
            Modifier
                .fillMaxSize()
                .background(if (phase == 1) Color.Black else Color.White),
        )
    }
}

/**
 * High-contrast Prev / Next pagination bar for long lists on E-Ink screens (Library,
 * Table of Contents, Saved items, and Dictionary lookup) so readers can step cleanly
 * without continuous scrolling ghosting.
 */
@Composable
internal fun EInkPagerBar(
    pageIndex: Int,
    pageCount: Int,
    totalItems: Int,
    onPage: (Int) -> Unit,
    modifier: Modifier = Modifier,
    itemLabel: String = "items",
) {
    if (pageCount <= 1) return
    val p = LocalYedu.current
    val safePage = pageIndex.coerceIn(0, pageCount - 1)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(vertical = 2.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        EInkCompactButton(
            label = "Prev",
            enabled = safePage > 0,
            onClick = { onPage((safePage - 1).coerceAtLeast(0)) },
            leading = Glyph.Previous,
        )
        Text(
            "${safePage + 1} / $pageCount · $totalItems $itemLabel",
            style = MaterialTheme.typography.labelSmall,
            color = p.text,
            maxLines = 1,
        )
        EInkCompactButton(
            label = "Next",
            enabled = safePage < pageCount - 1,
            onClick = { onPage((safePage + 1).coerceAtMost(pageCount - 1)) },
            trailing = Glyph.Next,
        )
    }
}

/**
 * Shared 0–30 bold enhancement control (matches Boox NeoReader's 0–30 scale) used in both
 * E-Ink Settings and the in-reader Reading Appearance sheet.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BoldEnhancementControl(
    level: Int,
    onChange: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val clamped = level.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
    var draft by remember(clamped) { mutableIntStateOf(clamped) }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Symbol(Glyph.BoldText, p.accent, size = 20)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Bold enhancement", style = MaterialTheme.typography.titleSmall, color = p.text)
                Text(
                    if (draft == 0) "Off · 0–30 smooth stroke thickening" else "Level $draft / $EINK_BOLD_ENHANCEMENT_MAX",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
            OutlinedButton(
                onClick = {
                    val next = (draft - 1).coerceAtLeast(0)
                    draft = next
                    onChange(next)
                },
                enabled = draft > 0,
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                modifier = Modifier.minimumInteractiveComponentSize().semantics { contentDescription = "Decrease bold enhancement" },
            ) { Symbol(Glyph.Remove, if (draft > 0) p.accentText else p.muted.copy(alpha = 0.45f), 16) }
            Text(
                "$draft",
                style = MaterialTheme.typography.titleSmall.tabular(),
                textAlign = TextAlign.Center,
                modifier = Modifier.widthIn(min = 32.dp),
            )
            OutlinedButton(
                onClick = {
                    val next = (draft + 1).coerceAtMost(EINK_BOLD_ENHANCEMENT_MAX)
                    draft = next
                    onChange(next)
                },
                enabled = draft < EINK_BOLD_ENHANCEMENT_MAX,
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                modifier = Modifier.minimumInteractiveComponentSize().semantics { contentDescription = "Increase bold enhancement" },
            ) { Symbol(Glyph.Add, if (draft < EINK_BOLD_ENHANCEMENT_MAX) p.accentText else p.muted.copy(alpha = 0.45f), 16) }
        }
        Slider(
            state = rememberSyncedSliderState(draft.toFloat(), 0f..EINK_BOLD_ENHANCEMENT_MAX.toFloat()),
            onValueChange = { draft = it.roundToInt().coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX) },
            onValueChangeFinished = { onChange(draft) },
        )
    }
}

@Composable
private fun einkChipColors() = if (BuildConfig.EREADER_BUILD) {
    val p = LocalYedu.current
    FilterChipDefaults.filterChipColors(
        selectedContainerColor = p.text,
        selectedLabelColor = p.onAccent,
        selectedLeadingIconColor = p.onAccent,
    )
} else {
    FilterChipDefaults.filterChipColors()
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun EInkSettingsScreen(
    settings: EInkSettings,
    onUpdate: ((EInkSettings) -> EInkSettings) -> Unit,
    onTestFullRefresh: () -> Unit,
    onBack: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val booxCaps = remember(context) { EInkEpdBridge.probe(context) }
    var editingStatusBars by rememberSaveable { mutableStateOf(false) }

    if (editingStatusBars) {
        StatusBarDesignerDialog(
            settings = settings,
            onUpdate = onUpdate,
            onDismiss = { editingStatusBars = false },
        )
    }

    SectionHeading("E-Ink display & controls", action = if (onBack != null) "Back" else null, onAction = onBack ?: {})
    Text(
        "Monochrome contrast, zero-animation rendering, page-turn controls, full-screen status bar, and anti-ghosting refresh.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )

    if (BuildConfig.EREADER_BUILD) {
        EInkToggleRow(
            title = "Inverted night mode",
            detail = "Pure black background with pure white ink",
            checked = settings.invertNight,
            onCheckedChange = { v -> onUpdate { it.copy(invertNight = v) } },
        )
    }
    BoldEnhancementControl(
        level = settings.boldEnhancement,
        onChange = { lvl -> onUpdate { it.copy(boldEnhancement = lvl) } },
    )
    EInkToggleRow(
        title = "Grayscale & contrast-normalized images",
        detail = "Desaturate book covers and illustrations for cleaner E-Ink dithering",
        checked = settings.grayscaleImages,
        onCheckedChange = { v -> onUpdate { it.copy(grayscaleImages = v) } },
    )
    EInkToggleRow(
        title = if (BuildConfig.EREADER_BUILD) "Page-jump scrolling & pagination" else "Paginated list controls",
        detail = if (BuildConfig.EREADER_BUILD) {
            "Jump one screen at a time instead of smooth scrolling, and show Prev / Next page buttons in lists and dictionary lookup"
        } else {
            "Show Prev / Next page buttons in Library, Table of Contents, Saved items, and Dictionary lookup"
        },
        checked = settings.paginatedLists,
        onCheckedChange = { v -> onUpdate { it.copy(paginatedLists = v) } },
    )
    EInkToggleRow(
        title = "Keep screen awake while reading",
        detail = "Prevent the screen from sleeping while a book is open",
        checked = settings.keepScreenOn,
        onCheckedChange = { v -> onUpdate { it.copy(keepScreenOn = v) } },
    )

    HorizontalDivider(color = p.border)
    SectionHeading("Page turn controls")

    EInkToggleRow(
        title = "Tap to turn pages",
        detail = if (BuildConfig.EREADER_BUILD) {
            "Tap screen zones to turn pages. Turn off to disable all tap page turns."
        } else {
            "Tap screen zones to turn pages and toggle controls. Turn off to disable all tap page turns."
        },
        checked = settings.tapZonesEnabled,
        onCheckedChange = { v -> onUpdate { it.copy(tapZonesEnabled = v) } },
    )
    if (settings.tapZonesEnabled) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            EInkTapZonePreset.entries.forEach { preset ->
                FilterChip(
                    selected = settings.tapZonePreset == preset,
                    onClick = { onUpdate { it.copy(tapZonePreset = preset) } },
                    label = { Text(preset.title) },
                    colors = einkChipColors(),
                )
            }
        }
        val presetDetail = if (BuildConfig.EREADER_BUILD) {
            when (settings.tapZonePreset) {
                EInkTapZonePreset.Standard -> "Left turns back, right turns forward (center does not toggle full screen)"
                EInkTapZonePreset.RightHanded -> "Right & bottom-right turn forward, left turns back"
                EInkTapZonePreset.LeftHanded -> "Left turns forward, right turns back"
            }
        } else {
            settings.tapZonePreset.detail
        }
        Text(presetDetail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        EInkToggleRow(
            title = "Only turn pages on empty space",
            detail = "Tapping any word opens dictionary lookup; tap margins or blank space to turn pages. Turn off for full-screen tap zones (long-press to look up).",
            checked = settings.tapWordBeforeTurn,
            onCheckedChange = { v -> onUpdate { it.copy(tapWordBeforeTurn = v) } },
        )
    }

    EInkToggleRow(
        title = "Swipe to turn pages",
        detail = "Swipe left or right across the page to turn pages. Turn off to prevent accidental swipe turns.",
        checked = settings.swipeToTurn,
        onCheckedChange = { v -> onUpdate { it.copy(swipeToTurn = v) } },
    )

    EInkToggleRow(
        title = "Hardware page-turn buttons",
        detail = "Use Volume, Page Up/Down, D-Pad, and Boox/Bigme/Bluetooth page-turner keys",
        checked = settings.hardwareKeysEnabled,
        onCheckedChange = { v -> onUpdate { it.copy(hardwareKeysEnabled = v) } },
    )
    if (settings.hardwareKeysEnabled) {
        EInkToggleRow(
            title = "Swap previous / next hardware keys",
            detail = "Reverse button direction for left-handed or inverted grip",
            checked = settings.swapHardwareKeys,
            onCheckedChange = { v -> onUpdate { it.copy(swapHardwareKeys = v) } },
        )
    }

    HorizontalDivider(color = p.border)
    SectionHeading("Full screen & status bars")

    EInkToggleRow(
        title = "Always open reader in full screen",
        detail = "Hide the top and bottom toolbars automatically when opening a book. Tap a status bar to enter or exit full screen.",
        checked = settings.openReaderFullscreen,
        onCheckedChange = { v -> onUpdate { it.copy(openReaderFullscreen = v) } },
    )
    FullscreenStatusBarMiniPreview(
        settings = settings,
        onToggleBar = null,
        onClickCard = { editingStatusBars = true },
    )
    EInkToggleRow(
        title = "Top status bar",
        detail = "Show a compact header bar at the top edge in full screen",
        checked = settings.fullscreenTopBar,
        onCheckedChange = { v -> onUpdate { it.copy(fullscreenTopBar = v) } },
    )
    EInkToggleRow(
        title = "Bottom status bar",
        detail = "Show a compact footer bar at the bottom edge in full screen",
        checked = settings.fullscreenBottomBar,
        onCheckedChange = { v -> onUpdate { it.copy(fullscreenBottomBar = v) } },
    )
    val topCount = settings.fullscreenItemSlots.values.count { it.bar == StatusBarPosition.Top }
    val bottomCount = settings.fullscreenItemSlots.values.count { it.bar == StatusBarPosition.Bottom }
    ActionRow(
        title = "Customize status bars & items",
        detail = buildString {
            append(if (settings.fullscreenTopBar) "Top: $topCount" else "Top: off")
            append(" · ")
            append(if (settings.fullscreenBottomBar) "Bottom: $bottomCount" else "Bottom: off")
            append(" · Place items left, center, or right")
        },
        glyph = Glyph.PageLayout,
        onClick = { editingStatusBars = true },
    )
    EInkToggleRow(
        title = "Hide floating timer button in full screen",
        detail = "Hide the top-right reading timer toggle while in full screen for an uncluttered page",
        checked = settings.fullscreenHideTrackingButton,
        onCheckedChange = { v -> onUpdate { it.copy(fullscreenHideTrackingButton = v) } },
    )

    HorizontalDivider(color = p.border)
    SectionHeading("Anti-ghosting full refresh")

    Text("Full-screen refresh cadence", style = MaterialTheme.typography.titleSmall)
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        listOf(0 to "Off", 5 to "Every 5 pages", 10 to "Every 10 pages", 20 to "Every 20 pages").forEach { (cadence, label) ->
            FilterChip(
                selected = settings.fullRefreshCadence == cadence,
                onClick = { onUpdate { it.copy(fullRefreshCadence = cadence) } },
                label = { Text(label) },
                colors = einkChipColors(),
            )
        }
    }
    EInkToggleRow(
        title = "Refresh on chapter change",
        detail = "Run a full anti-ghosting refresh when entering a new chapter",
        checked = settings.refreshOnChapter,
        onCheckedChange = { v -> onUpdate { it.copy(refreshOnChapter = v) } },
    )
    EInkToggleRow(
        title = "Refresh after illustrated pages",
        detail = "Clear image residue when turning away from a page with illustrations",
        checked = settings.refreshAfterIllustration,
        onCheckedChange = { v -> onUpdate { it.copy(refreshAfterIllustration = v) } },
    )
    Button(onClick = onTestFullRefresh) {
        Text("Run full refresh now")
    }

    HorizontalDivider(color = p.border)
    SectionHeading("Onyx / Boox hardware")

    EInkToggleRow(
        title = "Onyx / Boox EPD controller",
        detail = if (booxCaps.isBooxDevice) {
            "Detected ${booxCaps.deviceLabel} · Native EPD waveforms and full refresh active"
        } else {
            "No Onyx Boox hardware detected on this device (generic flash fallback is used)"
        },
        checked = settings.useOnyxEpd,
        onCheckedChange = { v -> onUpdate { it.copy(useOnyxEpd = v) } },
    )

    if (settings.useOnyxEpd && booxCaps.isBooxDevice) {
        BooxHardwareControls(
            settings = settings,
            caps = booxCaps,
            onUpdate = onUpdate,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BooxHardwareControls(
    settings: EInkSettings,
    caps: BooxCapabilities,
    onUpdate: ((EInkSettings) -> EInkSettings) -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current

    Column(
        Modifier
            .fillMaxWidth()
            .border(1.dp, p.border, RoundedCornerShape(10.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Reading refresh mode", style = MaterialTheme.typography.titleSmall, color = p.text)
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            BooxRefreshMode.entries.forEach { mode ->
                FilterChip(
                    selected = settings.booxRefreshMode == mode,
                    onClick = { onUpdate { it.copy(booxRefreshMode = mode) } },
                    label = { Text(mode.title) },
                    colors = einkChipColors(),
                )
            }
        }
        Text(settings.booxRefreshMode.detail, color = p.muted, style = MaterialTheme.typography.bodySmall)

        Text("Menus & popup dictionary refresh mode", style = MaterialTheme.typography.titleSmall, color = p.text)
        val uiModes = listOf(
            BooxRefreshMode.Balanced to "Balanced (crisp & fast)",
            BooxRefreshMode.A2 to "A2 (Fast)",
            BooxRefreshMode.XMode to "X-Mode",
            BooxRefreshMode.SystemDefault to "Same as reading",
        )
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            uiModes.forEach { (mode, label) ->
                FilterChip(
                    selected = settings.booxUiRefreshMode == mode,
                    onClick = { onUpdate { it.copy(booxUiRefreshMode = mode) } },
                    label = { Text(label) },
                    colors = einkChipColors(),
                )
            }
        }
        Text(
            if (settings.booxUiRefreshMode == BooxRefreshMode.SystemDefault) {
                "Keeps your reading refresh mode across menus and popups"
            } else {
                "Automatically uses ${settings.booxUiRefreshMode.title} in Library, Settings, sheets, and the popup dictionary, then restores ${settings.booxRefreshMode.title} for reading"
            },
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )

        EInkToggleRow(
            title = "Deep full refresh (DEEP_GC)",
            detail = "Use a stronger hardware full-clear waveform when anti-ghosting refresh runs",
            checked = settings.booxDeepGc,
            onCheckedChange = { v -> onUpdate { it.copy(booxDeepGc = v) } },
        )
        EInkToggleRow(
            title = "Hardware dithering",
            detail = "Enable Boox panel dithering for smoother grayscale illustrations",
            checked = settings.booxDither,
            onCheckedChange = { v ->
                EInkEpdBridge.applyDither(v)
                onUpdate { it.copy(booxDither = v) }
            },
        )

        if (caps.supportsGlobalContrast) {
            var contrastState by remember { mutableStateOf(BooxPlatform.readContrast()) }
            contrastState?.let { st ->
                HorizontalDivider(color = p.border)
                var contrastDraft by remember(st.level) { mutableIntStateOf(st.level) }
                Text("Boox display contrast ($contrastDraft / ${st.maxLevel})", style = MaterialTheme.typography.titleSmall)
                Slider(
                    state = rememberSyncedSliderState(contrastDraft.toFloat(), 0f..st.maxLevel.toFloat()),
                    onValueChange = {
                        val next = it.roundToInt().coerceIn(0, st.maxLevel)
                        if (next != contrastDraft) {
                            contrastDraft = next
                            BooxPlatform.setContrast(next)
                        }
                    },
                    onValueChangeFinished = { contrastState = BooxPlatform.readContrast() },
                )
                EInkToggleRow(
                    title = "Boox high-contrast mode",
                    detail = "Toggle Boox system global high-contrast enhancement",
                    checked = st.highContrast,
                    onCheckedChange = { v ->
                        if (BooxPlatform.setHighContrast(v)) {
                            contrastState = st.copy(highContrast = v)
                        }
                    },
                )
            }
        }

        if (caps.supportsCtmFrontLight || caps.supportsSingleFrontLight) {
            var lightState by remember(context, caps) { mutableStateOf(BooxPlatform.readFrontLight(context, caps)) }
            lightState?.let { fl ->
                HorizontalDivider(color = p.border)
                Text("Boox frontlight", style = MaterialTheme.typography.titleSmall, color = p.text)
                if (fl.isCtm) {
                    if (fl.coldMaxIndex > 0) {
                        var coldDraft by remember(fl.coldIndex) { mutableIntStateOf(fl.coldIndex) }
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Symbol(Glyph.Brightness, p.text, size = 16)
                            Text("Cold light ($coldDraft / ${fl.coldMaxIndex})", style = MaterialTheme.typography.bodySmall, color = p.muted)
                        }
                        Slider(
                            state = rememberSyncedSliderState(coldDraft.toFloat(), 0f..fl.coldMaxIndex.toFloat()),
                            onValueChange = {
                                val next = it.roundToInt().coerceIn(0, fl.coldMaxIndex)
                                if (next != coldDraft) {
                                    coldDraft = next
                                    BooxPlatform.setColdLightIndex(context, caps, next)
                                }
                            },
                            onValueChangeFinished = { lightState = BooxPlatform.readFrontLight(context, caps) },
                        )
                    }
                    if (fl.warmMaxIndex > 0) {
                        var warmDraft by remember(fl.warmIndex) { mutableIntStateOf(fl.warmIndex) }
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Symbol(Glyph.Warmth, p.text, size = 16)
                            Text("Warm light ($warmDraft / ${fl.warmMaxIndex})", style = MaterialTheme.typography.bodySmall, color = p.muted)
                        }
                        Slider(
                            state = rememberSyncedSliderState(warmDraft.toFloat(), 0f..fl.warmMaxIndex.toFloat()),
                            onValueChange = {
                                val next = it.roundToInt().coerceIn(0, fl.warmMaxIndex)
                                if (next != warmDraft) {
                                    warmDraft = next
                                    BooxPlatform.setWarmLightIndex(context, caps, next)
                                }
                            },
                            onValueChangeFinished = { lightState = BooxPlatform.readFrontLight(context, caps) },
                        )
                    }
                } else if (fl.singleMax > fl.singleMin) {
                    var briDraft by remember(fl.singleBrightness) { mutableIntStateOf(fl.singleBrightness) }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Symbol(Glyph.Brightness, p.text, size = 16)
                        Text("Brightness ($briDraft / ${fl.singleMax})", style = MaterialTheme.typography.bodySmall, color = p.muted)
                    }
                    Slider(
                        state = rememberSyncedSliderState(briDraft.toFloat(), fl.singleMin.toFloat()..fl.singleMax.toFloat()),
                        onValueChange = {
                            val next = it.roundToInt().coerceIn(fl.singleMin, fl.singleMax)
                            if (next != briDraft) {
                                briDraft = next
                                BooxPlatform.setSingleBrightness(context, caps, next)
                            }
                        },
                        onValueChangeFinished = { lightState = BooxPlatform.readFrontLight(context, caps) },
                    )
                }
            }
        }

        if (caps.supportsEacControl) {
            var eacState by remember(context) { mutableStateOf(BooxPlatform.readEacState(context)) }
            eacState?.let { eac ->
                HorizontalDivider(color = p.border)
                Text("Boox App Optimization (E-Ink Center)", style = MaterialTheme.typography.titleSmall, color = p.text)
                EInkToggleRow(
                    title = "Enable Boox App Optimization",
                    detail = "Turn off if Boox's E-Ink Center overrides Yedu's native contrast or refresh modes",
                    checked = eac.appOptimizationEnabled,
                    onCheckedChange = { v ->
                        if (BooxPlatform.setAppEacEnabled(context, v)) {
                            eacState = BooxPlatform.readEacState(context) ?: eac.copy(appOptimizationEnabled = v)
                        }
                    },
                )
                EInkToggleRow(
                    title = "Let Boox E-Ink Center override refresh",
                    detail = "Turn off so Yedu's Boox refresh mode selector takes priority",
                    checked = eac.refreshConfigEnabled,
                    onCheckedChange = { v ->
                        if (BooxPlatform.setEacRefreshConfigEnabled(context, v)) {
                            eacState = BooxPlatform.readEacState(context) ?: eac.copy(refreshConfigEnabled = v)
                        }
                    },
                )
            }
        }

        Text(
            "Tip: Leave Boox's system Bold Font off when using Yedu's 0–30 Bold enhancement to avoid double-bolding.",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

@Composable
private fun EInkToggleRow(
    title: String,
    detail: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().padding(vertical = if (BuildConfig.EREADER_BUILD) 3.dp else 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        YeduSwitch(checked = checked, onCheckedChange = onCheckedChange)
    }
}

internal data class FullscreenStatusItem(
    val glyph: Glyph?,
    val text: String,
    val ellipsize: Boolean = false,
)

@Composable
internal fun FullscreenStatusChip(
    item: FullscreenStatusItem,
    color: Color,
    modifier: Modifier = Modifier,
    iconSize: Int = 14,
) {
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        if (item.glyph != null) {
            Symbol(item.glyph, color, size = iconSize)
        }
        Text(
            text = item.text,
            color = color,
            style = MaterialTheme.typography.labelSmall.tabular(),
            maxLines = 1,
            softWrap = false,
            overflow = if (item.ellipsize) TextOverflow.Ellipsis else TextOverflow.Clip,
        )
    }
}

/**
 * Three-slot (Left / Center / Right) status bar layout. Keeps the Center slot truly centered
 * whenever space permits, and gracefully clamps widths so slots never overlap.
 */
@Composable
internal fun ThreeSlotStatusBarRow(
    left: List<FullscreenStatusItem>,
    center: List<FullscreenStatusItem>,
    right: List<FullscreenStatusItem>,
    modifier: Modifier = Modifier,
    leftColor: Color = LocalYedu.current.muted,
    centerColor: Color = LocalYedu.current.text,
    rightColor: Color = LocalYedu.current.text,
    trailing: (@Composable () -> Unit)? = null,
) {
    Layout(
        modifier = modifier.fillMaxWidth(),
        content = {
            Row(
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                left.forEach { item ->
                    FullscreenStatusChip(
                        item = item,
                        color = leftColor,
                        modifier = if (item.ellipsize) Modifier.weight(1f, fill = false) else Modifier,
                    )
                }
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                center.forEach { item ->
                    FullscreenStatusChip(
                        item = item,
                        color = centerColor,
                        modifier = if (item.ellipsize) Modifier.weight(1f, fill = false) else Modifier,
                    )
                }
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                right.forEach { item ->
                    FullscreenStatusChip(
                        item = item,
                        color = rightColor,
                        modifier = if (item.ellipsize) Modifier.weight(1f, fill = false) else Modifier,
                    )
                }
                if (trailing != null) trailing()
            }
        },
    ) { measurables, constraints ->
        val maxW = constraints.maxWidth
        val gap = 10.dp.roundToPx()
        val loose = Constraints(minWidth = 0, maxWidth = maxW, minHeight = 0, maxHeight = constraints.maxHeight)

        // Measure right first (typically compact clock/battery), then center, then left into remaining space.
        val rightP = measurables[2].measure(loose)
        val hasRight = rightP.width > 0
        val availAfterRight = (maxW - rightP.width - if (hasRight) gap else 0).coerceAtLeast(0)

        val centerMaxW = if (center.isEmpty()) 0 else (availAfterRight).coerceAtLeast(0)
        val centerP = measurables[1].measure(loose.copy(maxWidth = centerMaxW))
        val hasCenter = centerP.width > 0

        val leftMaxW = if (hasCenter) {
            // Try to let center sit truly centered; if left needs more room, share remaining space.
            val idealHalfLeft = ((maxW - centerP.width) / 2 - gap).coerceAtLeast(0)
            val maxPossibleLeft = (availAfterRight - centerP.width - gap).coerceAtLeast(0)
            maxOf(idealHalfLeft, maxPossibleLeft).coerceAtMost(maxPossibleLeft)
        } else {
            availAfterRight
        }
        val leftP = measurables[0].measure(loose.copy(maxWidth = leftMaxW.coerceAtLeast(0)))
        val hasLeft = leftP.width > 0

        val height = maxOf(constraints.minHeight, leftP.height, centerP.height, rightP.height)
        layout(maxW, height) {
            if (hasLeft) {
                leftP.placeRelative(0, (height - leftP.height) / 2)
            }
            if (hasRight) {
                rightP.placeRelative((maxW - rightP.width).coerceAtLeast(0), (height - rightP.height) / 2)
            }
            if (hasCenter) {
                val minCenterX = if (hasLeft) leftP.width + gap else 0
                val maxCenterX = (maxW - rightP.width - (if (hasRight) gap else 0) - centerP.width).coerceAtLeast(minCenterX)
                val idealX = (maxW - centerP.width) / 2
                val centerX = idealX.coerceIn(minCenterX, maxCenterX)
                centerP.placeRelative(centerX, (height - centerP.height) / 2)
            }
        }
    }
}

@Composable
private fun FullscreenStatusBarMiniPreview(
    settings: EInkSettings,
    onToggleBar: ((StatusBarPosition) -> Unit)?,
    onClickCard: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    fun sampleItems(bar: StatusBarPosition, align: StatusBarAlign): List<FullscreenStatusItem> =
        settings.itemsIn(bar, align).map { kind ->
            FullscreenStatusItem(kind.glyph, kind.sampleText, ellipsize = kind == FullscreenStatusItemKind.ChapterTitle)
        }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.base)
            .border(1.5.dp, p.border, shape)
            .let { m -> if (onClickCard != null) m.clickable(role = Role.Button, onClick = onClickCard) else m },
    ) {
        // Top bar preview strip
        val topActive = settings.fullscreenTopBar
        val topClick = onToggleBar?.let { cb -> Modifier.clickable(role = Role.Switch) { cb(StatusBarPosition.Top) } } ?: Modifier
        Column(Modifier.fillMaxWidth().then(topClick)) {
            if (topActive) {
                if (settings.fullscreenProgressBar == StatusBarProgressPosition.Top) {
                    Box(Modifier.fillMaxWidth().height(2.dp).background(p.border.copy(alpha = 0.25f))) {
                        Box(Modifier.fillMaxWidth(0.38f).height(2.dp).background(p.accent))
                    }
                }
                val tl = sampleItems(StatusBarPosition.Top, StatusBarAlign.Left)
                val tc = sampleItems(StatusBarPosition.Top, StatusBarAlign.Center)
                val tr = sampleItems(StatusBarPosition.Top, StatusBarAlign.Right)
                if (tl.isEmpty() && tc.isEmpty() && tr.isEmpty()) {
                    Box(
                        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("Top bar on · assign items below", style = MaterialTheme.typography.labelSmall, color = p.muted)
                    }
                } else {
                    ThreeSlotStatusBarRow(
                        left = tl,
                        center = tc,
                        right = tr,
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    )
                }
            } else {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .background(p.surface.copy(alpha = 0.55f))
                        .padding(horizontal = 12.dp, vertical = 5.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        if (onToggleBar != null) "Top bar off · tap to enable" else "Top bar off",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                    )
                }
            }
            HorizontalDivider(thickness = 0.75.dp, color = p.border.copy(alpha = 0.45f))
        }

        // Mini book page body
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            Text(
                "小船驶进雾里，岸上的声音一下子远了。",
                style = MaterialTheme.typography.bodySmall,
                color = p.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                "阿棠看不见河堤，只能从竹篙入水的声音里分辨。",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        // Bottom bar preview strip
        val bottomActive = settings.fullscreenBottomBar
        val bottomClick = onToggleBar?.let { cb -> Modifier.clickable(role = Role.Switch) { cb(StatusBarPosition.Bottom) } } ?: Modifier
        Column(Modifier.fillMaxWidth().then(bottomClick)) {
            HorizontalDivider(thickness = 0.75.dp, color = p.border.copy(alpha = 0.45f))
            if (bottomActive) {
                val bl = sampleItems(StatusBarPosition.Bottom, StatusBarAlign.Left)
                val bc = sampleItems(StatusBarPosition.Bottom, StatusBarAlign.Center)
                val br = sampleItems(StatusBarPosition.Bottom, StatusBarAlign.Right)
                if (bl.isEmpty() && bc.isEmpty() && br.isEmpty()) {
                    Box(
                        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("Bottom bar on · assign items below", style = MaterialTheme.typography.labelSmall, color = p.muted)
                    }
                } else {
                    ThreeSlotStatusBarRow(
                        left = bl,
                        center = bc,
                        right = br,
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    )
                }
                if (settings.fullscreenProgressBar == StatusBarProgressPosition.Bottom) {
                    Box(Modifier.fillMaxWidth().height(2.dp).background(p.border.copy(alpha = 0.25f))) {
                        Box(Modifier.fillMaxWidth(0.38f).height(2.dp).background(p.accent))
                    }
                }
            } else {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .background(p.surface.copy(alpha = 0.55f))
                        .padding(horizontal = 12.dp, vertical = 5.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        if (onToggleBar != null) "Bottom bar off · tap to enable" else "Bottom bar off",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                    )
                }
            }
        }
    }
}

@Composable
private fun StatusBarSlotPill(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(8.dp)
    val bg = if (selected) p.text else p.base
    val fg = if (selected) p.onAccent else p.text
    Box(
        modifier = modifier
            .clip(shape)
            .background(bg)
            .border(if (selected) 1.5.dp else 1.dp, if (selected) p.text else p.border.copy(alpha = 0.65f), shape)
            .clickable(role = Role.RadioButton, onClick = onClick)
            .heightIn(min = 36.dp)
            .padding(horizontal = 10.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            color = fg,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun StatusBarDesignerDialog(
    settings: EInkSettings,
    onUpdate: ((EInkSettings) -> EInkSettings) -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalYedu.current
    val scaledDensity = LocalDensity.current
    var expandedItem by rememberSaveable { mutableStateOf<String?>(FullscreenStatusItemKind.Location.name) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
        ),
    ) {
        CompositionLocalProvider(LocalDensity provides scaledDensity) {
            Surface(
                modifier = Modifier.fillMaxSize(),
                color = p.base,
                contentColor = p.text,
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .statusBarsPadding()
                        .navigationBarsPadding(),
                ) {
                    // Fixed top bar
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 4.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        IconButton(onClick = onDismiss) {
                            Symbol(Glyph.Back, p.text, size = 22)
                        }
                        Text(
                            "Full-screen status bars",
                            style = MaterialTheme.typography.titleLarge,
                            color = p.text,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(onClick = onDismiss) {
                            Text("Done", style = MaterialTheme.typography.titleSmall, color = p.text)
                        }
                    }

                    // Pinned live mini-page preview (stays visible while scrolling items below)
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(p.base)
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        FullscreenStatusBarMiniPreview(
                            settings = settings,
                            onToggleBar = { bar ->
                                onUpdate { cur ->
                                    if (bar == StatusBarPosition.Top) cur.copy(fullscreenTopBar = !cur.fullscreenTopBar)
                                    else cur.copy(fullscreenBottomBar = !cur.fullscreenBottomBar)
                                }
                            },
                        )
                    }
                    HorizontalDivider(color = p.border)

                    // Scrollable designer controls starting cleanly at top
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text(
                            "Choose top and/or bottom bars and place each item on the left, center, or right. Multiple items can share a side. Tap either bar while reading to enter or exit full screen.",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )

                        // Quick layout presets
                        Text("Quick layouts", style = MaterialTheme.typography.titleSmall, color = p.text)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            FullscreenStatusPreset.entries.forEach { preset ->
                                val matches = settings.fullscreenTopBar == preset.topBar &&
                                    settings.fullscreenBottomBar == preset.bottomBar &&
                                    settings.fullscreenProgressBar == preset.progressBar &&
                                    settings.fullscreenItemSlots == preset.slots
                                FilterChip(
                                    selected = matches,
                                    onClick = { onUpdate { it.withPreset(preset) } },
                                    label = { Text(preset.title) },
                                    colors = einkChipColors(),
                                )
                            }
                        }

                        // Top & Bottom bar toggles + Progress line placement
                        HorizontalDivider(color = p.border)
                        EInkToggleRow(
                            title = "Top status bar",
                            detail = "Show header strip at the top of the screen in full screen",
                            checked = settings.fullscreenTopBar,
                            onCheckedChange = { v -> onUpdate { it.copy(fullscreenTopBar = v) } },
                        )
                        EInkToggleRow(
                            title = "Bottom status bar",
                            detail = "Show footer strip at the bottom of the screen in full screen",
                            checked = settings.fullscreenBottomBar,
                            onCheckedChange = { v -> onUpdate { it.copy(fullscreenBottomBar = v) } },
                        )

                        Text("Progress line", style = MaterialTheme.typography.titleSmall, color = p.text)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            StatusBarProgressPosition.entries.forEach { pos ->
                                FilterChip(
                                    selected = settings.fullscreenProgressBar == pos,
                                    onClick = {
                                        onUpdate { cur ->
                                            cur.copy(
                                                fullscreenProgressBar = pos,
                                                fullscreenTopBar = cur.fullscreenTopBar || pos == StatusBarProgressPosition.Top,
                                                fullscreenBottomBar = cur.fullscreenBottomBar || pos == StatusBarProgressPosition.Bottom,
                                            )
                                        }
                                    },
                                    label = { Text(pos.title) },
                                    colors = einkChipColors(),
                                )
                            }
                        }

                        // Per-item placement list
                        HorizontalDivider(color = p.border)
                        Text("Items & placement", style = MaterialTheme.typography.titleSmall, color = p.text)
                        Text(
                            "Tap any item to place it on the top or bottom bar, or turn it off.",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )

                        Column(
                            Modifier
                                .fillMaxWidth()
                                .border(1.dp, p.border, RoundedCornerShape(10.dp)),
                        ) {
                            FullscreenStatusItemKind.entries.forEachIndexed { index, kind ->
                                if (index > 0) HorizontalDivider(color = p.border.copy(alpha = 0.45f))
                                val assigned = settings.fullscreenItemSlots[kind]
                                val isExpanded = expandedItem == kind.name
                                val activeOnDisabledBar = assigned != null && (
                                    (assigned.bar == StatusBarPosition.Top && !settings.fullscreenTopBar) ||
                                        (assigned.bar == StatusBarPosition.Bottom && !settings.fullscreenBottomBar)
                                    )
                                Column(Modifier.fillMaxWidth()) {
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clickable(role = Role.Button) {
                                                expandedItem = if (isExpanded) null else kind.name
                                            }
                                            .padding(horizontal = 12.dp, vertical = 10.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    ) {
                                        if (kind.glyph != null) {
                                            Symbol(kind.glyph, if (assigned != null) p.text else p.muted, size = 18)
                                        } else {
                                            Symbol(Glyph.Contents, if (assigned != null) p.text else p.muted, size = 18)
                                        }
                                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                                            Text(kind.title, style = MaterialTheme.typography.titleSmall, color = p.text)
                                            if (activeOnDisabledBar) {
                                                Text(
                                                    "${assigned.bar.title} is currently off",
                                                    style = MaterialTheme.typography.labelSmall,
                                                    color = p.muted,
                                                )
                                            }
                                        }
                                        val badgeShape = RoundedCornerShape(7.dp)
                                        val badgeBg = if (assigned != null && !activeOnDisabledBar) p.text else p.base
                                        val badgeFg = if (assigned != null && !activeOnDisabledBar) p.onAccent else p.muted
                                        Box(
                                            modifier = Modifier
                                                .clip(badgeShape)
                                                .background(badgeBg)
                                                .border(
                                                    1.dp,
                                                    if (assigned != null) p.border else p.border.copy(alpha = 0.45f),
                                                    badgeShape,
                                                )
                                                .padding(horizontal = 8.dp, vertical = 4.dp),
                                        ) {
                                            Text(
                                                assigned?.label ?: "Off",
                                                style = MaterialTheme.typography.labelSmall,
                                                color = badgeFg,
                                                maxLines = 1,
                                            )
                                        }
                                    }
                                    if (isExpanded) {
                                        Column(
                                            modifier = Modifier
                                                .fillMaxWidth()
                                                .background(p.surface.copy(alpha = 0.45f))
                                                .padding(horizontal = 12.dp, vertical = 8.dp),
                                            verticalArrangement = Arrangement.spacedBy(6.dp),
                                        ) {
                                            Row(
                                                Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Text(
                                                    "Top",
                                                    style = MaterialTheme.typography.labelMedium,
                                                    color = p.muted,
                                                    modifier = Modifier.widthIn(min = 52.dp),
                                                )
                                                StatusBarAlign.entries.forEach { align ->
                                                    val slot = StatusBarSlot.of(StatusBarPosition.Top, align)
                                                    StatusBarSlotPill(
                                                        label = align.title,
                                                        selected = assigned == slot,
                                                        onClick = {
                                                            onUpdate { it.withItemSlot(kind, if (assigned == slot) null else slot) }
                                                        },
                                                        modifier = Modifier.weight(1f),
                                                    )
                                                }
                                            }
                                            Row(
                                                Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Text(
                                                    "Bottom",
                                                    style = MaterialTheme.typography.labelMedium,
                                                    color = p.muted,
                                                    modifier = Modifier.widthIn(min = 52.dp),
                                                )
                                                StatusBarAlign.entries.forEach { align ->
                                                    val slot = StatusBarSlot.of(StatusBarPosition.Bottom, align)
                                                    StatusBarSlotPill(
                                                        label = align.title,
                                                        selected = assigned == slot,
                                                        onClick = {
                                                            onUpdate { it.withItemSlot(kind, if (assigned == slot) null else slot) }
                                                        },
                                                        modifier = Modifier.weight(1f),
                                                    )
                                                }
                                            }
                                            Row(
                                                Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.End,
                                            ) {
                                                StatusBarSlotPill(
                                                    label = "Off (hide item)",
                                                    selected = assigned == null,
                                                    onClick = { onUpdate { it.withItemSlot(kind, null) } },
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
