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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.rememberCoroutineScope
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
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs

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
        Text(label, style = MaterialTheme.typography.labelSmall, color = ink, maxLines = 1)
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
            EInkCompactButton("▲ Up", enabled = canScrollUp, onClick = onPageUp, modifier = Modifier.weight(1f))
            EInkCompactButton("▼ Down", enabled = canScrollDown, onClick = onPageDown, modifier = Modifier.weight(1f))
        }
    }
}

internal enum class EInkTapZonePreset(val title: String, val detail: String) {
    Standard("Left / Center / Right", "Left turns back, center toggles controls, right turns forward"),
    RightHanded("Right-handed", "Right & bottom-right turn forward, left turns back, top-center toggles controls"),
    LeftHanded("Left-handed", "Left turns forward, right turns back, center toggles controls"),
}

internal enum class EInkTapAction { Previous, Next, ToggleControls }

internal data class EInkSettings(
    val invertNight: Boolean = false,
    val fontWeightBoost: Boolean = false,
    val grayscaleImages: Boolean = BuildConfig.EREADER_BUILD,
    val tapZonesEnabled: Boolean = BuildConfig.EREADER_BUILD,
    val tapZonePreset: EInkTapZonePreset = EInkTapZonePreset.Standard,
    val tapWordBeforeTurn: Boolean = true,
    val hardwareKeysEnabled: Boolean = BuildConfig.EREADER_BUILD,
    val swapHardwareKeys: Boolean = false,
    /** Full-screen anti-ghosting refresh every N page turns (0 = off). */
    val fullRefreshCadence: Int = if (BuildConfig.EREADER_BUILD) 10 else 0,
    val refreshOnChapter: Boolean = BuildConfig.EREADER_BUILD,
    val refreshAfterIllustration: Boolean = BuildConfig.EREADER_BUILD,
    val useOnyxEpd: Boolean = BuildConfig.EREADER_BUILD,
    val paginatedLists: Boolean = BuildConfig.EREADER_BUILD,
)

internal val LocalEInkSettings = staticCompositionLocalOf { EInkSettings() }

internal class EInkSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("eink_prefs", Context.MODE_PRIVATE)

    fun load(): EInkSettings {
        val e = BuildConfig.EREADER_BUILD
        val presetName = prefs.getString("tap_zone_preset", null)
        val preset = EInkTapZonePreset.entries.firstOrNull { it.name == presetName } ?: EInkTapZonePreset.Standard
        val cadence = prefs.getInt("full_refresh_cadence", if (e) 10 else 0)
        return EInkSettings(
            invertNight = prefs.getBoolean("invert_night", false),
            fontWeightBoost = prefs.getBoolean("font_weight_boost", false),
            grayscaleImages = prefs.getBoolean("grayscale_images", e),
            tapZonesEnabled = prefs.getBoolean("tap_zones_enabled", e),
            tapZonePreset = preset,
            tapWordBeforeTurn = prefs.getBoolean("tap_word_before_turn", true),
            hardwareKeysEnabled = prefs.getBoolean("hardware_keys_enabled", e),
            swapHardwareKeys = prefs.getBoolean("swap_hardware_keys", false),
            fullRefreshCadence = if (cadence in setOf(0, 5, 10, 20)) cadence else if (e) 10 else 0,
            refreshOnChapter = prefs.getBoolean("refresh_on_chapter", e),
            refreshAfterIllustration = prefs.getBoolean("refresh_after_illustration", e),
            useOnyxEpd = prefs.getBoolean("use_onyx_epd", e),
            paginatedLists = prefs.getBoolean("paginated_lists", e),
        )
    }

    fun save(settings: EInkSettings) {
        prefs.edit {
            putBoolean("invert_night", settings.invertNight)
            putBoolean("font_weight_boost", settings.fontWeightBoost)
            putBoolean("grayscale_images", settings.grayscaleImages)
            putBoolean("tap_zones_enabled", settings.tapZonesEnabled)
            putString("tap_zone_preset", settings.tapZonePreset.name)
            putBoolean("tap_word_before_turn", settings.tapWordBeforeTurn)
            putBoolean("hardware_keys_enabled", settings.hardwareKeysEnabled)
            putBoolean("swap_hardware_keys", settings.swapHardwareKeys)
            putInt("full_refresh_cadence", settings.fullRefreshCadence)
            putBoolean("refresh_on_chapter", settings.refreshOnChapter)
            putBoolean("refresh_after_illustration", settings.refreshAfterIllustration)
            putBoolean("use_onyx_epd", settings.useOnyxEpd)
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
 * Reflection-guarded Onyx/Boox EPD SDK hook (`com.onyx.android.sdk.api.device.epd.EpdController`).
 * Returns `true` if the Onyx EPD driver handled the full refresh natively; otherwise callers
 * fall back to the generic high-contrast black→white screen flash overlay.
 */
internal object EInkEpdBridge {
    private val epdClass: Class<*>? by lazy {
        runCatching { Class.forName("com.onyx.android.sdk.api.device.epd.EpdController") }.getOrNull()
    }

    val isOnyxAvailable: Boolean get() = epdClass != null

    fun requestFullRefresh(view: View?): Boolean {
        val cls = epdClass ?: return false
        val target = view ?: return false
        return runCatching {
            val updateModeClass = Class.forName("com.onyx.android.sdk.api.device.epd.UpdateMode")
            val gcMode = updateModeClass.enumConstants?.firstOrNull { (it as Enum<*>).name == "GC" }
                ?: return@runCatching false
            val invalidateMethod = runCatching {
                cls.getMethod("invalidate", View::class.java, updateModeClass)
            }.getOrNull()
            if (invalidateMethod != null) {
                invalidateMethod.invoke(null, target, gcMode)
                return@runCatching true
            }
            val repaintMethod = runCatching {
                cls.getMethod("repaintEveryThing", updateModeClass)
            }.getOrNull()
            if (repaintMethod != null) {
                repaintMethod.invoke(null, gcMode)
                return@runCatching true
            }
            false
        }.getOrDefault(false)
    }

    fun applyRegalMode(view: View?) {
        val cls = epdClass ?: return
        val target = view ?: return
        runCatching {
            val updateModeClass = Class.forName("com.onyx.android.sdk.api.device.epd.UpdateMode")
            val regal = updateModeClass.enumConstants?.firstOrNull {
                val n = (it as Enum<*>).name
                n == "REGAL" || n == "REGAL_D"
            } ?: return@runCatching
            val method = cls.getMethod("setViewDefaultUpdateMode", View::class.java, updateModeClass)
            method.invoke(null, target, regal)
        }
    }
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
        if (settings.useOnyxEpd && EInkEpdBridge.requestFullRefresh(view)) {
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
    itemLabel: String = "items",
    onPage: (Int) -> Unit,
    modifier: Modifier = Modifier,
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
            label = "‹ Prev",
            enabled = safePage > 0,
            onClick = { onPage((safePage - 1).coerceAtLeast(0)) },
        )
        Text(
            "${safePage + 1} / $pageCount · $totalItems $itemLabel",
            style = MaterialTheme.typography.labelSmall,
            color = p.text,
            maxLines = 1,
        )
        EInkCompactButton(
            label = "Next ›",
            enabled = safePage < pageCount - 1,
            onClick = { onPage((safePage + 1).coerceAtMost(pageCount - 1)) },
        )
    }
}

@Composable
internal fun EInkSettingsScreen(
    settings: EInkSettings,
    onUpdate: ((EInkSettings) -> EInkSettings) -> Unit,
    onTestFullRefresh: () -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("E-Ink display & controls")
    Text(
        "Monochrome contrast, zero-animation rendering, tap zones, hardware page-turn buttons, and anti-ghosting refresh.",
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
    EInkToggleRow(
        title = "Boost body ink weight",
        detail = "Draw body text at medium/semibold weight for crisper E-Ink strokes",
        checked = settings.fontWeightBoost,
        onCheckedChange = { v -> onUpdate { it.copy(fontWeightBoost = v) } },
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

    HorizontalDivider(color = p.border)
    SectionHeading("Tap zones & hardware keys")

    EInkToggleRow(
        title = "Tap zones for page turns",
        detail = "Tap screen zones to turn pages and open controls without swipe ghosting",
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
                )
            }
        }
        Text(settings.tapZonePreset.detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        EInkToggleRow(
            title = "Tap words to look up in center",
            detail = "Outer edges always turn pages; center taps look up words first. Turn off to use full-screen tap zones (long-press for lookup).",
            checked = settings.tapWordBeforeTurn,
            onCheckedChange = { v -> onUpdate { it.copy(tapWordBeforeTurn = v) } },
        )
    }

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
    EInkToggleRow(
        title = "Onyx / Boox EPD controller",
        detail = if (EInkEpdBridge.isOnyxAvailable) {
            "Detected Boox EPD SDK — uses native GC full refresh and Regal mode"
        } else {
            "Uses native EPD hooks on Boox hardware; generic black-to-white flash fallback on other devices"
        },
        checked = settings.useOnyxEpd,
        onCheckedChange = { v -> onUpdate { it.copy(useOnyxEpd = v) } },
    )
    Button(onClick = onTestFullRefresh) {
        Text("Run full refresh now")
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
        Modifier.fillMaxWidth().padding(vertical = if (BuildConfig.EREADER_BUILD) 1.dp else 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
