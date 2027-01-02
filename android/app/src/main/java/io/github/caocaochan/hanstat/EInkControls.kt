package io.github.caocaochan.hanstat

import android.view.WindowManager
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialogDefaults
import androidx.compose.material3.ButtonColors
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.SelectableChipColors
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat

/** The header of a panel: its title or the tabs of what is in it, and a button from the first heading inside. */
@Stable
internal class PanelBar(val title: String?, val docked: Boolean) {
    var heading by mutableStateOf<String?>(null)
    var action by mutableStateOf<Pair<String, () -> Unit>?>(null)
    var pager by mutableStateOf<Pager?>(null)

    /** False until it is known whether the title or tabs stand here. */
    var known by mutableStateOf(false)
    private var owner: Any? = null

    /** The heading that names the panel: the one that says the same, or the first one when the panel has no title. */
    fun claim(heading: String, by: Any): Boolean {
        if (title != null) return title == heading
        if (owner == null) owner = by
        return owner === by
    }

    fun leave(by: Any) {
        action = null
        if (owner !== by) return
        owner = null
        heading = null
    }
}

internal val LocalPanelBar = staticCompositionLocalOf<PanelBar?> { null }

/** True when the header of the panel around it shows [title] instead. */
@Composable
internal fun titledByPanel(title: String, action: String?, onAction: () -> Unit): Boolean {
    val bar = LocalPanelBar.current ?: return false
    val me = remember(bar) { Any() }
    if (!remember(bar, title) { bar.claim(title, me) }) return false
    val act by rememberUpdatedState(onAction)
    DisposableEffect(bar, title, action) {
        bar.heading = title
        // Leaving has a button of its own there.
        bar.action = action?.takeIf { it != "Back" && it != "Cancel" && it != "Close" && it != "Done" }?.let { it to { act() } }
        onDispose { bar.leave(me) }
    }
    return true
}

/** The title inside a sheet; in the e-reader edition it stands in the header of the panel. */
@Composable
internal fun SheetTitle(
    text: String,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    style: TextStyle = MaterialTheme.typography.titleLarge,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Clip,
) {
    if (titledByPanel(text, null) {}) return
    Text(text, modifier, color = color, style = style, maxLines = maxLines, overflow = overflow)
}

/** Chips in one line that scrolls sideways; in the e-reader edition in as many lines as they need. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ChipRow(
    modifier: Modifier = Modifier,
    inner: Modifier = Modifier,
    horizontalArrangement: Arrangement.Horizontal = Arrangement.Start,
    verticalAlignment: Alignment.Vertical = Alignment.Top,
    content: @Composable RowScope.() -> Unit,
) {
    if (BuildConfig.EREADER_BUILD) {
        FlowRow(modifier.then(inner), horizontalArrangement, Arrangement.spacedBy(4.dp), itemVerticalAlignment = verticalAlignment) { content() }
    } else {
        Row(modifier.horizontalScroll(rememberScrollState()).then(inner), horizontalArrangement, verticalAlignment, content)
    }
}

/**
 * A panel docked at the foot of the screen, at most [share] of its height, with a button that closes it.
 * With the whole height it is a page of its own, with Back at the top.
 */
@Composable
internal fun EInkPanel(
    close: () -> Unit,
    color: Color,
    contentColor: Color,
    share: Float,
    title: String?,
    /** Goes to the panel this one was opened from. */
    back: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val size = LocalDensity.current
    val p = LocalYedu.current
    Dialog(back ?: close, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        (LocalView.current.parent as? DialogWindowProvider)?.window?.let { window ->
            SideEffect {
                window.setWindowAnimations(0)
                window.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
                // Without it Android fills the places of its bars with black.
                window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS)
                @Suppress("DEPRECATION")
                window.statusBarColor = android.graphics.Color.TRANSPARENT
                @Suppress("DEPRECATION")
                window.navigationBarColor = android.graphics.Color.TRANSPARENT
                WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = !p.dark
                    isAppearanceLightNavigationBars = !p.dark
                }
                window.setLayout(WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT)
            }
        }
        CompositionLocalProvider(LocalDensity provides size, LocalContentColor provides contentColor) {
            val page = share >= 1f
            val tall = LocalConfiguration.current.screenHeightDp.dp * (LocalBaseDensity.current.density / size.density) * share
            Box(
                Modifier.fillMaxSize().pointerInput(close) { detectTapGestures { close() } }
                    .then(if (page) Modifier.background(color) else Modifier),
                contentAlignment = Alignment.BottomCenter,
            ) {
                Column(
                    Modifier.fillMaxWidth().then(if (page) Modifier.fillMaxHeight() else Modifier.heightIn(max = tall))
                        .background(color).pointerInput(Unit) { detectTapGestures {} }
                        .windowInsetsPadding(if (page) WindowInsets.safeDrawing else WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal)).imePadding(),
                ) {
                    if (!page) Box(Modifier.fillMaxWidth().height(3.dp).background(p.border))
                    val bar = remember(title, page) { PanelBar(title, docked = !page) }
                    LaunchedEffect(bar) {
                        withFrameNanos {}
                        bar.known = true
                    }
                    val shown = bar.known && bar.pager?.ready != false
                    val inTabs = bar.pager?.takeIf { it.tabs.size > 1 }
                    Row(Modifier.fillMaxWidth().heightIn(min = if (page) 56.dp else 48.dp), verticalAlignment = Alignment.CenterVertically) {
                        if (page || back != null) GlyphButton(Glyph.Back, "Back", onClick = back ?: close)
                        if (!shown) Spacer(Modifier.weight(1f))
                        else if (inTabs != null) PageTabs(inTabs.tabs, inTabs.tab, Modifier.weight(1f), line = false) {
                            inTabs.choosing = false
                            inTabs.openTab(it)
                        } else Text(
                            title ?: bar.heading.orEmpty(), Modifier.weight(1f).padding(start = if (page || back != null) 4.dp else 16.dp).semantics { heading() },
                            style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        bar.action?.let { (name, act) -> TextButton(act) { Text(name, color = p.text) } }
                        if (!page) GlyphButton(Glyph.Close, "Close", onClick = close)
                    }
                    Box(Modifier.fillMaxWidth().height(if (inTabs != null) 2.dp else 1.dp).background(p.border))
                    CompositionLocalProvider(LocalPanelBar provides bar) {
                        Column(Modifier.fillMaxWidth().weight(1f, fill = page), content = content)
                    }
                }
            }
        }
    }
}

/** A square button of 48 dp for − and +. */
@Composable
internal fun EInkStepButton(more: Boolean, enabled: Boolean, name: String, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(8.dp)
    val ink = if (enabled) p.text else p.muted.copy(alpha = 0.35f)
    Box(
        Modifier.size(48.dp).clip(shape).border(1.5.dp, if (enabled) p.border else p.border.soft(0.35f), shape)
            .clickable(enabled, role = Role.Button, onClick = onClick).semantics { contentDescription = name },
        contentAlignment = Alignment.Center,
    ) { Symbol(if (more) Glyph.Add else Glyph.Remove, ink, 22) }
}

/** A name, its value between − and +. */
@Composable
internal fun EInkStepper(
    title: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    step: Float,
    show: (Float) -> String,
    detail: String? = null,
    enabled: Boolean = true,
    /** Tapping the name, for going back to the usual value. */
    onTitle: (() -> Unit)? = null,
    /** For steps that grow with the value. */
    next: (value: Float, more: Boolean) -> Float = { at, more -> snapTo(at + if (more) step else -step, range, step) },
    onChange: (Float) -> Unit,
) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().pageRow().padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).then(if (onTitle != null) Modifier.clickable(role = Role.Button, onClick = onTitle) else Modifier)) {
            Text(title, style = MaterialTheme.typography.titleSmall, color = p.text)
            if (detail != null) Text(detail, style = MaterialTheme.typography.bodySmall, color = p.muted)
        }
        EInkStepButton(false, enabled && value > range.start + step / 100, "Less: $title") { onChange(next(value, false)) }
        Text(show(value), Modifier.widthIn(min = 58.dp), textAlign = TextAlign.Center, style = MaterialTheme.typography.titleSmall.tabular(), color = p.text)
        EInkStepButton(true, enabled && value < range.endInclusive - step / 100, "More: $title") { onChange(next(value, true)) }
    }
}

/** Steps of 1 up to 32, of 2 up to 48, then of 4: a button is pressed once for each, and 1 isn't seen in large text. */
internal fun nextTextSize(size: Float, more: Boolean): Float {
    val step = if (more) (if (size < 32f) 1f else if (size < 48f) 2f else 4f) else if (size <= 32f) 1f else if (size <= 48f) 2f else 4f
    val on = size / step
    return (step * if (more) kotlin.math.floor(on + 1.001f) else kotlin.math.ceil(on - 1.001f)).coerceIn(ReaderTextSizes)
}

/** [value] on the grid of [step] that begins at the start of [range]. */
internal fun snapTo(value: Float, range: ClosedFloatingPointRange<Float>, step: Float): Float {
    val steps = kotlin.math.round((value - range.start) / step)
    return (range.start + steps * step).coerceIn(range.start, range.endInclusive)
}

/** All choices at once; the chosen one is black. */
@Composable
internal fun <T> EInkChoices(
    title: String?,
    options: List<Pair<T, String>>,
    chosen: T?,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    onChoose: (T) -> Unit,
) {
    val p = LocalYedu.current
    Column(modifier.fillMaxWidth().pageRow().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (title != null) Text(title, style = MaterialTheme.typography.titleSmall, color = if (enabled) p.text else p.muted)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            options.forEach { (key, name) -> EInkChoice(name, key == chosen, enabled) { onChoose(key) } }
        }
    }
}

@Composable
internal fun EInkChoice(name: String, on: Boolean, enabled: Boolean = true, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(8.dp)
    Box(
        Modifier.heightIn(min = 44.dp).clip(shape).background(if (on) p.text else p.base).border(1.5.dp, p.border, shape)
            .clickable(enabled, role = Role.RadioButton, onClick = onClick).semantics { selected = on }.padding(horizontal = 14.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) { Text(name, color = if (on) p.base else p.text, style = MaterialTheme.typography.labelLarge) }
}

/** A dropdown for e-ink: a few short choices stand there at once, more of them open in a panel of pages. */
@Composable
internal fun <T> EInkDropdown(label: String, options: List<Pair<T, String>>, chosen: T?, enabled: Boolean, modifier: Modifier, onChoose: (T) -> Unit) {
    if (options.size <= 4 && options.sumOf { it.second.length } <= 34) {
        return EInkChoices(label, options, chosen, enabled, modifier, onChoose)
    }
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(8.dp)
    Row(
        modifier.fillMaxWidth().clip(shape).border(1.5.dp, p.border, shape).clickable(enabled, role = Role.Button) { open = true }
            .heightIn(min = 52.dp).padding(horizontal = 12.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodySmall, color = p.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(options.firstOrNull { it.first == chosen }?.second.orEmpty(), style = MaterialTheme.typography.titleSmall, color = p.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Symbol(Glyph.Expand, p.text, 18)
    }
    if (open) EInkPanel({ open = false }, p.base, p.text, 0.8f, label) {
        PagedColumn(Modifier.fillMaxWidth()) {
            options.forEach { (key, name) ->
                val on = key == chosen
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 52.dp).background(if (on) p.text else p.base)
                        .clickable(role = Role.RadioButton) { open = false; onChoose(key) }.semantics { selected = on }.padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) { Text(name, color = if (on) p.base else p.text, style = MaterialTheme.typography.titleSmall) }
                Box(Modifier.fillMaxWidth().height(1.dp).background(p.border))
            }
        }
    }
}

/** How far one tap on − or + goes when the slider has no steps of its own. */
internal fun sliderStep(range: ClosedFloatingPointRange<Float>, steps: Int): Float {
    val span = range.endInclusive - range.start
    return when {
        steps > 0 -> span / (steps + 1)
        span <= 3f -> 0.05f
        span <= 5f -> 0.25f
        span <= 100f -> 1f
        span <= 255f -> 5f
        else -> 10f
    }
}

/** A slider; in the e-reader edition − and + with the place between them, as nothing there needs dragging. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduSlider(
    state: SliderState,
    onValueChange: (Float) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    step: Float = sliderStep(state.trackRange, state.steps),
    onValueChangeFinished: (() -> Unit)? = null,
) {
    if (!BuildConfig.EREADER_BUILD) {
        Slider(state = state, onValueChange = onValueChange, modifier = modifier, enabled = enabled, onValueChangeFinished = onValueChangeFinished)
        return
    }
    EInkSlider(state.value, state.trackRange, step, modifier, enabled) {
        onValueChange(it)
        onValueChangeFinished?.invoke()
    }
}

@Composable
internal fun YeduSlider(
    value: Float,
    onValueChange: (Float) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    valueRange: ClosedFloatingPointRange<Float> = 0f..1f,
    steps: Int = 0,
    step: Float = sliderStep(valueRange, steps),
    onValueChangeFinished: (() -> Unit)? = null,
) {
    if (!BuildConfig.EREADER_BUILD) {
        @Suppress("DEPRECATION")
        Slider(value, onValueChange, modifier, enabled, valueRange, steps, onValueChangeFinished)
        return
    }
    EInkSlider(value, valueRange, step, modifier, enabled) {
        onValueChange(it)
        onValueChangeFinished?.invoke()
    }
}

@Composable
private fun EInkSlider(value: Float, range: ClosedFloatingPointRange<Float>, step: Float, modifier: Modifier, enabled: Boolean, set: (Float) -> Unit) {
    val p = LocalYedu.current
    val part = ((value - range.start) / (range.endInclusive - range.start).coerceAtLeast(0.0001f)).coerceIn(0f, 1f)
    Row(
        modifier.fillMaxWidth().pageRow().semantics { progressBarRangeInfo = ProgressBarRangeInfo(value.coerceIn(range), range) },
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        EInkStepButton(false, enabled && value > range.start + step / 100, "Less") { set(snapTo(value - step, range, step)) }
        Box(Modifier.weight(1f).height(10.dp).border(1.5.dp, p.border, RoundedCornerShape(5.dp)).padding(2.dp)) {
            Box(Modifier.fillMaxWidth(part).fillMaxHeight().background(p.text, RoundedCornerShape(3.dp)))
        }
        EInkStepButton(true, enabled && value < range.endInclusive - step / 100, "More") { set(snapTo(value + step, range, step)) }
    }
}

/**
 * Yedu-styled Material 3 filter chip: soft pill with accent-tinted selected state on
 * standard displays, and high-contrast inverted fill on E-Ink. Pass [showCheckmark] = true
 * on multi-select toggles so active filters are unmistakably indicated.
 */
@Composable
internal fun FilterChip(
    selected: Boolean,
    onClick: () -> Unit,
    label: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    leadingIcon: (@Composable () -> Unit)? = null,
    trailingIcon: (@Composable () -> Unit)? = null,
    showCheckmark: Boolean = false,
    shape: Shape = if (LocalYedu.current.isEInk) FilterChipDefaults.shape else CircleShape,
    colors: SelectableChipColors = LocalYedu.current.let { p ->
        if (p.isEInk) FilterChipDefaults.filterChipColors(
            selectedContainerColor = p.text, selectedLabelColor = p.base,
            selectedLeadingIconColor = p.base, selectedTrailingIconColor = p.base,
        ) else FilterChipDefaults.filterChipColors(
            containerColor = p.mantle.copy(alpha = if (p.dark) 0.55f else 0.7f),
            labelColor = p.muted,
            iconColor = p.muted,
            selectedContainerColor = p.accent.copy(alpha = if (p.dark) 0.16f else 0.14f),
            selectedLabelColor = p.accentText,
            selectedLeadingIconColor = p.accentText,
            selectedTrailingIconColor = p.accentText,
        )
    },
    border: BorderStroke? = LocalYedu.current.let { p ->
        if (p.isEInk) FilterChipDefaults.filterChipBorder(enabled, selected)
        else FilterChipDefaults.filterChipBorder(
            enabled = enabled,
            selected = selected,
            borderColor = p.border.soft(0.65f),
            selectedBorderColor = p.accent.soft(if (p.dark) 0.55f else 0.5f),
            borderWidth = 1.dp,
            selectedBorderWidth = 1.dp,
        )
    },
) {
    val p = LocalYedu.current
    val resolvedLeading: (@Composable () -> Unit)? = leadingIcon ?: if (showCheckmark && selected) {
        { Symbol(Glyph.Complete, if (p.isEInk) p.base else p.accentText, 14) }
    } else {
        null
    }
    androidx.compose.material3.FilterChip(selected, onClick, label, modifier, enabled, resolvedLeading, trailingIcon, shape, colors, border = border)
}

/** Material's dialog; with an outline on e-readers, which have no shade behind it. */
@Composable
internal fun AlertDialog(
    onDismissRequest: () -> Unit,
    confirmButton: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    dismissButton: (@Composable () -> Unit)? = null,
    icon: (@Composable () -> Unit)? = null,
    title: (@Composable () -> Unit)? = null,
    text: (@Composable () -> Unit)? = null,
    shape: Shape = AlertDialogDefaults.shape,
    containerColor: Color = AlertDialogDefaults.containerColor,
    properties: DialogProperties = DialogProperties(),
) = androidx.compose.material3.AlertDialog(
    onDismissRequest, { NoDim(); confirmButton() }, modifier.inkEdge(shape), dismissButton, icon, title, text, shape, containerColor, properties = properties,
)

/** Material's menu; on e-readers an outline stands for its shadow. */
@Composable
internal fun DropdownMenu(
    expanded: Boolean,
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    shape: Shape = MenuDefaults.shape,
    containerColor: Color = MenuDefaults.containerColor,
    border: BorderStroke? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val p = LocalYedu.current
    androidx.compose.material3.DropdownMenu(
        expanded, onDismissRequest, modifier, shape = shape, containerColor = containerColor,
        shadowElevation = if (p.isEInk) 0.dp else MenuDefaults.ShadowElevation,
        border = border ?: if (p.isEInk) BorderStroke(1.5.dp, p.border) else null, content = content,
    )
}

/** Material's tonal button; outlined on e-readers. */
@Composable
internal fun FilledTonalButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    shape: Shape = ButtonDefaults.filledTonalShape,
    colors: ButtonColors = ButtonDefaults.filledTonalButtonColors(),
    contentPadding: PaddingValues = ButtonDefaults.ContentPadding,
    content: @Composable RowScope.() -> Unit,
) = androidx.compose.material3.FilledTonalButton(
    onClick, modifier, enabled, shape, colors, border = LocalYedu.current.let { if (it.isEInk) BorderStroke(1.5.dp, it.border) else null },
    contentPadding = contentPadding, content = content,
)

/** Inside a dialog: on e-readers the screen behind it stays as it is. Android would draw all of it again in grey. */
@Composable
internal fun NoDim() {
    if (!BuildConfig.EREADER_BUILD) return
    val window = dialogWindow(LocalView.current) ?: return
    SideEffect { window.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND) }
}

private fun dialogWindow(view: android.view.View): android.view.Window? {
    var at: Any? = view
    while (at is android.view.View) {
        if (at is DialogWindowProvider) return at.window
        at = at.parent
    }
    return null
}
