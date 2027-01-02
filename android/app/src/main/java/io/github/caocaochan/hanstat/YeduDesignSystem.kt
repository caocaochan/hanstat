package io.github.caocaochan.hanstat

import android.provider.Settings
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SecondaryScrollableTabRow
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Shapes
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

/** Standardized Material 3 shape scale shared across the Android app. */
internal val YeduShapes = Shapes(
    extraSmall = RoundedCornerShape(6.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(22.dp),
)

/** Dual-surface visual contract separating OLED/LCD standard builds from E-Ink builds. */
@Immutable
internal data class YeduSurfaceSpec(
    val eink: Boolean,
    val cardRadius: Dp,
    val cardBorderWidth: Dp,
    val useAura: Boolean,
    val useSpineCrease: Boolean,
    val compactPadding: Boolean,
)

internal val StandardSurfaceSpec = YeduSurfaceSpec(
    eink = false,
    cardRadius = 18.dp,
    cardBorderWidth = 1.dp,
    useAura = true,
    useSpineCrease = true,
    compactPadding = false,
)

internal val EInkSurfaceSpec = YeduSurfaceSpec(
    eink = true,
    cardRadius = 10.dp,
    cardBorderWidth = 1.5.dp,
    useAura = false,
    useSpineCrease = false,
    compactPadding = true,
)

internal val LocalYeduSurface = staticCompositionLocalOf { StandardSurfaceSpec }

/** Motion policy that collapses all animations to instant snaps on E-Ink or reduced-motion. */
@Immutable
internal data class YeduMotionSpec(
    val enabled: Boolean,
)

internal val LocalYeduMotion = staticCompositionLocalOf { YeduMotionSpec(enabled = !BuildConfig.EREADER_BUILD) }

@Composable
internal fun rememberYeduMotionSpec(): YeduMotionSpec {
    if (BuildConfig.EREADER_BUILD) return remember { YeduMotionSpec(enabled = false) }
    val context = LocalContext.current
    val scale = remember(context) {
        runCatching {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        }.getOrDefault(1f)
    }
    return remember(scale) { YeduMotionSpec(enabled = scale > 0f) }
}

internal enum class YeduWidthClass { Compact, Medium, Expanded }

@Immutable
internal data class YeduWindowSizeClass(
    val widthClass: YeduWidthClass,
    val widthDp: Dp,
    val heightDp: Dp,
) {
    val isExpanded: Boolean get() = widthClass == YeduWidthClass.Expanded
    val useRail: Boolean get() = widthClass != YeduWidthClass.Compact
}

internal val LocalWindowSizeClass = staticCompositionLocalOf {
    YeduWindowSizeClass(YeduWidthClass.Compact, 412.dp, 915.dp)
}

internal val LocalYeduSnackbar = staticCompositionLocalOf<SnackbarHostState?> { null }

/** Themed Material 3 SnackbarHost matching both Catppuccin Mocha/Latte and E-Ink flavors. */
@Composable
internal fun YeduSnackbarHost(
    hostState: SnackbarHostState,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    SnackbarHost(hostState = hostState, modifier = modifier) { data ->
        val shape = RoundedCornerShape(if (surface.eink) 10.dp else 14.dp)
        val bg = if (surface.eink) p.text else p.surface
        val fg = if (surface.eink) p.onAccent else p.text
        val actionColor = if (surface.eink) p.onAccent else p.accentText
        Row(
            modifier = Modifier
                .padding(horizontal = 16.dp, vertical = 10.dp)
                .fillMaxWidth()
                .clip(shape)
                .background(bg)
                .border(
                    if (surface.eink) 1.5.dp else 1.dp,
                    if (surface.eink) p.border else p.border.soft(0.8f),
                    shape,
                )
                .padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = data.visuals.message,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.bodyMedium,
                color = fg,
            )
            data.visuals.actionLabel?.let { label ->
                TextButton(onClick = { data.performAction() }) {
                    Text(label, color = actionColor, style = MaterialTheme.typography.labelLarge)
                }
            }
            if (data.visuals.withDismissAction) {
                GlyphButton(Glyph.Close, "Dismiss") { data.dismiss() }
            }
        }
    }
}

@Composable
internal fun rememberWindowSizeClass(): YeduWindowSizeClass {
    val container = LocalWindowInfo.current.containerSize
    val density = LocalDensity.current
    return remember(container, density) {
        val w = with(density) { container.width.toDp() }
        val h = with(density) { container.height.toDp() }
        val cls = when {
            w >= 840.dp -> YeduWidthClass.Expanded
            w >= 600.dp -> YeduWidthClass.Medium
            else -> YeduWidthClass.Compact
        }
        YeduWindowSizeClass(cls, w, h)
    }
}

/** Enables OpenType tabular numerals (`tnum`) so timers, percentages, and counters align cleanly. */
internal fun TextStyle.tabular(): TextStyle = copy(fontFeatureSettings = "tnum")

/** Uppercase quiet editorial section kicker matching desktop's Quiet Literary Studio spec. */
internal fun kickerStyle(): TextStyle = TextStyle(
    fontFamily = Inter,
    fontSize = 11.sp,
    lineHeight = 14.sp,
    fontWeight = FontWeight.SemiBold,
    letterSpacing = 0.08.em,
)

/** Stepped editorial card container that automatically adapts between OLED and E-Ink flavors. */
@Composable
internal fun YeduCard(
    modifier: Modifier = Modifier,
    radius: Dp = LocalYeduSurface.current.cardRadius,
    containerColor: Color = LocalYedu.current.mantle,
    auraColor: Color? = null,
    contentPadding: PaddingValues = PaddingValues(
        horizontal = if (LocalYeduSurface.current.compactPadding) 12.dp else 16.dp,
        vertical = if (LocalYeduSurface.current.compactPadding) 10.dp else 14.dp,
    ),
    verticalSpacing: Dp = if (LocalYeduSurface.current.compactPadding) 8.dp else 12.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val shape = RoundedCornerShape(radius)
    val borderColor = if (surface.eink) p.border else p.border.soft(if (p.dark) 0.55f else 0.72f)
    val topLight = if (!surface.eink) {
        if (p.dark) p.text.copy(alpha = 0.05f) else Color.White.copy(alpha = 0.65f)
    } else {
        Color.Transparent
    }
    Column(
        modifier = modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(shape)
            .background(containerColor)
            .drawBehind {
                if (surface.useAura && auraColor != null) {
                    val radiusPx = size.maxDimension * 0.75f
                    drawCircle(
                        brush = Brush.radialGradient(
                            colors = listOf(auraColor, Color.Transparent),
                            center = Offset(size.width * 0.16f, size.height * 0.22f),
                            radius = radiusPx.coerceAtLeast(1f),
                        ),
                        radius = radiusPx,
                        center = Offset(size.width * 0.16f, size.height * 0.22f),
                    )
                }
                if (!surface.eink) {
                    drawLine(
                        color = topLight,
                        start = Offset(radius.toPx() * 0.6f, 0.75f),
                        end = Offset(size.width - radius.toPx() * 0.6f, 0.75f),
                        strokeWidth = 1.dp.toPx(),
                    )
                }
            }
            .border(surface.cardBorderWidth, borderColor, shape)
            .padding(contentPadding),
        verticalArrangement = Arrangement.spacedBy(verticalSpacing),
        content = content,
    )
}

/**
 * Connected segmented control with a recessed crust track and raised active pill
 * (high-contrast solid inverted pill on E-Ink).
 */
@Composable
internal fun <T> YeduSegmentedControl(
    options: List<T>,
    selectedOption: T,
    label: (T) -> String,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    itemEnabled: (T) -> Boolean = { true },
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val trackShape = RoundedCornerShape(if (surface.eink) 10.dp else 12.dp)
    val pillShape = RoundedCornerShape(if (surface.eink) 7.dp else 9.dp)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(trackShape)
            .background(if (surface.eink) p.base else p.crust)
            .border(
                if (surface.eink) 1.5.dp else 1.dp,
                if (surface.eink) p.border else p.border.soft(0.45f),
                trackShape,
            )
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        options.forEach { option ->
            val isSelected = option == selectedOption
            val canClick = enabled && itemEnabled(option)
            val bg = when {
                isSelected && surface.eink -> p.text
                isSelected -> p.base
                else -> Color.Transparent
            }
            val fg = when {
                !canClick && isSelected && surface.eink -> p.onAccent
                !canClick -> p.muted.copy(alpha = 0.45f)
                isSelected && surface.eink -> p.onAccent
                isSelected -> p.accentText
                else -> p.muted
            }
            Box(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = if (surface.eink) 36.dp else 40.dp)
                    .clip(pillShape)
                    .background(bg)
                    .let { m ->
                        if (isSelected && !surface.eink) {
                            m.border(1.dp, p.border.soft(if (p.dark) 0.5f else 0.7f), pillShape)
                        } else {
                            m
                        }
                    }
                    .clickable(enabled = canClick, role = Role.Tab) { onSelect(option) }
                    .semantics { selected = isSelected }
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                contentAlignment = Alignment.Center,
            ) {
                FitText(
                    text = label(option),
                    style = MaterialTheme.typography.labelLarge.copy(
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                    ),
                    color = fg,
                )
            }
        }
    }
}

/**
 * Material 3 secondary tab strip for switching peer views of a screen.
 * Uses [SecondaryScrollableTabRow] when [scrollable] is true (default for 4+ tabs)
 * and [SecondaryTabRow] for 2–3 short tabs, delegating to [PageTabs] on E-Ink builds.
 */
@Composable
internal fun <T> YeduTabRow(
    tabs: List<T>,
    selectedTab: T,
    label: (T) -> String,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    scrollable: Boolean = tabs.size > 3,
    containerColor: Color = LocalYedu.current.base,
    trailingIcon: (@Composable (T, Boolean) -> Unit)? = null,
) {
    if (tabs.isEmpty()) return
    val p = LocalYedu.current
    val selectedIndex = tabs.indexOf(selectedTab).coerceAtLeast(0)
    if (BuildConfig.EREADER_BUILD) {
        PageTabs(tabs.map(label), selectedIndex, modifier) { idx ->
            if (enabled && idx != selectedIndex) onSelect(tabs[idx])
        }
        return
    }
    val divider: @Composable () -> Unit = {
        HorizontalDivider(color = p.border.soft(0.65f))
    }
    val tabContent: @Composable () -> Unit = {
        tabs.forEachIndexed { idx, tab ->
            val isSelected = idx == selectedIndex
            val titleStyle = MaterialTheme.typography.titleSmall.copy(
                fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
            )
            Tab(
                selected = isSelected,
                onClick = { if (enabled && !isSelected) onSelect(tab) },
                enabled = enabled,
                text = {
                    if (trailingIcon != null) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                        ) {
                            Text(
                                text = label(tab),
                                style = titleStyle,
                                maxLines = 1,
                                softWrap = false,
                                overflow = TextOverflow.Ellipsis,
                            )
                            trailingIcon(tab, isSelected)
                        }
                    } else if (scrollable) {
                        Text(
                            text = label(tab),
                            style = titleStyle,
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    } else {
                        FitText(label(tab), titleStyle)
                    }
                },
                selectedContentColor = p.accentText,
                unselectedContentColor = p.muted,
            )
        }
    }
    if (scrollable) {
        SecondaryScrollableTabRow(
            selectedTabIndex = selectedIndex,
            modifier = modifier.fillMaxWidth(),
            containerColor = containerColor,
            contentColor = p.accentText,
            edgePadding = 16.dp,
            divider = divider,
            tabs = tabContent,
        )
    } else {
        SecondaryTabRow(
            selectedTabIndex = selectedIndex,
            modifier = modifier.fillMaxWidth(),
            containerColor = containerColor,
            contentColor = p.accentText,
            divider = divider,
            tabs = tabContent,
        )
    }
}

/** Uppercase section label above a [PreferenceGroupCard]. */
@Composable
internal fun PreferenceSectionHeader(title: String, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    Text(
        text = title.uppercase(),
        style = kickerStyle(),
        color = p.muted,
        modifier = modifier
            .padding(horizontal = 6.dp)
            .semantics { heading() },
    )
}

/** M3 Expressive grouped settings card with crisp inner hairlines. */
@Composable
internal fun PreferenceGroupCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val shape = RoundedCornerShape(if (surface.eink) 10.dp else 16.dp)
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.mantle)
            .border(
                surface.cardBorderWidth,
                if (surface.eink) p.border else p.border.soft(if (p.dark) 0.52f else 0.72f),
                shape,
            ),
        content = content,
    )
}

@Composable
internal fun PreferenceDivider() {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    HorizontalDivider(
        modifier = Modifier.padding(start = if (surface.eink) 12.dp else 58.dp),
        // Greys vanish in the fast refresh modes.
        color = if (surface.eink) p.border else p.border.soft(0.42f),
    )
}

/** Single row inside a [PreferenceGroupCard] with leading icon tile, status badge, and TalkBack grouping. */
@Composable
internal fun PreferenceRow(
    title: String,
    detail: String? = null,
    glyph: Glyph? = null,
    leadingCustomIcon: (@Composable () -> Unit)? = null,
    badge: String? = null,
    badgeColor: Color = LocalYedu.current.accentText,
    selected: Boolean = false,
    showChevron: Boolean = true,
    onClick: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val rowBg = when {
        selected && surface.eink -> p.surface
        selected -> p.accent.copy(alpha = if (p.dark) 0.16f else 0.12f)
        else -> Color.Transparent
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = if (surface.eink) 48.dp else 56.dp)
            .pageRow()
            .background(rowBg)
            .inkEdge(RoundedCornerShape(10.dp), selected)
            .let { m -> if (onClick != null) m.clickable(role = Role.Button, onClick = onClick) else m }
            .semantics(mergeDescendants = true) {}
            .padding(
                horizontal = if (surface.eink) 12.dp else 14.dp,
                vertical = if (surface.eink) 8.dp else 11.dp,
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(if (surface.eink) 10.dp else 12.dp),
    ) {
        if (leadingCustomIcon != null || glyph != null) {
            val tileShape = RoundedCornerShape(if (surface.eink) 7.dp else 9.dp)
            Box(
                modifier = Modifier
                    .size(if (surface.eink) 30.dp else 34.dp)
                    .clip(tileShape)
                    .background(if (surface.eink) p.base else p.accent.copy(alpha = if (p.dark) 0.16f else 0.11f))
                    .let { m -> if (surface.eink) m.border(1.dp, p.border, tileShape) else m },
                contentAlignment = Alignment.Center,
            ) {
                if (leadingCustomIcon != null) leadingCustomIcon()
                else if (glyph != null) Symbol(glyph, p.accentText, if (surface.eink) 16 else 18)
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleSmall,
                color = p.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (!detail.isNullOrBlank()) {
                Text(
                    text = detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (!badge.isNullOrBlank()) {
            StatusBadge(text = badge, accent = badgeColor)
        }
        if (showChevron && onClick != null) {
            Symbol(Glyph.Next, p.muted, if (surface.eink) 15 else 16)
        }
    }
}

/** Compact semantic status pill (e.g., Synced, Connected, 1 update, difficulty band). */
@Composable
internal fun StatusBadge(
    text: String,
    modifier: Modifier = Modifier,
    accent: Color = LocalYedu.current.accentText,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val shape = CircleShape
    Box(
        modifier = modifier
            .clip(shape)
            .background(if (surface.eink) p.base else accent.copy(alpha = if (p.dark) 0.18f else 0.13f))
            .let { m ->
                if (surface.eink) m.border(1.dp, p.border, shape)
                else m.border(1.dp, accent.soft(if (p.dark) 0.30f else 0.25f), shape)
            }
            .padding(horizontal = 8.dp, vertical = 3.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelSmall.tabular(),
            color = if (surface.eink) p.text else accent,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** Coverage percentage + difficulty band pill backed by the shared Rust band thresholds. */
@Composable
internal fun DifficultyPill(
    coveragePercent: Float,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val (bandLabel, bandIdx) = remember(coveragePercent) { difficultyBandForCoverage(coveragePercent) }
    val bandColor = when (bandIdx) {
        0 -> p.green
        1 -> p.tealText
        2 -> p.yellow
        3 -> p.peach
        else -> p.red
    }
    StatusBadge(
        text = "${coveragePercent.roundToInt()}% · $bandLabel",
        accent = bandColor,
        modifier = modifier,
    )
}

/** Animated (or instant on E-Ink) circular daily reading goal progress ring. */
@Composable
internal fun DailyGoalRing(
    progress: Float,
    primaryValue: String,
    subtitle: String,
    modifier: Modifier = Modifier,
    diameter: Dp = 84.dp,
    goalMet: Boolean = progress >= 1f,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val motion = LocalYeduMotion.current
    val target = clampProgress(progress)
    val animatedProgress by animateFloatAsState(
        targetValue = target,
        animationSpec = if (motion.enabled) {
            spring(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = Spring.StiffnessLow)
        } else {
            snap()
        },
        label = "dailyGoalRing",
    )
    val trackColor = if (surface.eink) p.border else p.surface
    val arcColor = when {
        surface.eink -> p.text
        goalMet -> p.green
        else -> p.accent
    }
    Box(
        modifier = modifier.size(diameter),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size(diameter)) {
            val strokePx = (if (surface.eink) 6.dp else 7.dp).toPx()
            val inset = strokePx / 2f
            val arcSize = Size(size.width - strokePx, size.height - strokePx)
            drawArc(
                color = trackColor,
                startAngle = 0f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = arcSize,
                // On e-ink a thin circle, for the arc to stand out.
                style = Stroke(width = if (surface.eink) 1.dp.toPx() else strokePx, cap = StrokeCap.Round),
            )
            if (animatedProgress > 0.005f) {
                drawArc(
                    color = arcColor,
                    startAngle = -90f,
                    sweepAngle = 360f * animatedProgress,
                    useCenter = false,
                    topLeft = Offset(inset, inset),
                    size = arcSize,
                    style = Stroke(width = strokePx, cap = StrokeCap.Round),
                )
            }
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            FitText(
                text = primaryValue,
                style = MaterialTheme.typography.titleMedium.tabular().copy(fontWeight = FontWeight.SemiBold),
                color = p.text,
                modifier = Modifier.padding(horizontal = 8.dp),
            )
            FitText(
                text = subtitle,
                style = MaterialTheme.typography.labelSmall.tabular(),
                color = p.muted,
                modifier = Modifier.padding(horizontal = 8.dp),
            )
        }
    }
}
