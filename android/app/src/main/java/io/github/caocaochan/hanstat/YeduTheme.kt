package io.github.caocaochan.hanstat

import android.app.Activity
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.LocalOverscrollFactory
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.LocalRippleConfiguration
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.sp
import androidx.core.graphics.ColorUtils

internal enum class ThemeFamily { Yedu, Catppuccin }

/** Persisted names preserve the original System, Light (Latte) and Dark (Mocha) choices. */
internal enum class Appearance(val title: String, val fixed: ReaderTheme?) {
    YeduDay("Yedu Day", ReaderTheme.YeduDay),
    YeduNight("Yedu Night", ReaderTheme.YeduNight),
    MatchaLinen("Matcha Linen", ReaderTheme.MatchaLinen),
    ApricotTea("Apricot Tea", ReaderTheme.ApricotTea),
    Light("Catppuccin Latte", ReaderTheme.CatppuccinLatte),
    Frappe("Catppuccin Frappé", ReaderTheme.CatppuccinFrappe),
    Macchiato("Catppuccin Macchiato", ReaderTheme.CatppuccinMacchiato),
    Dark("Catppuccin Mocha", ReaderTheme.CatppuccinMocha),
    YeduSystem("System · Yedu", null),
    System("System · Catppuccin", null);

    fun readerTheme(systemDark: Boolean): ReaderTheme = fixed ?: when (this) {
        YeduSystem -> if (systemDark) ReaderTheme.YeduNight else ReaderTheme.YeduDay
        else -> if (systemDark) ReaderTheme.CatppuccinMocha else ReaderTheme.CatppuccinLatte
    }

    fun palette(systemDark: Boolean): YeduPalette = when (val theme = readerTheme(systemDark)) {
        ReaderTheme.CatppuccinLatte -> Latte
        ReaderTheme.CatppuccinFrappe -> FrappePalette
        ReaderTheme.CatppuccinMacchiato -> MacchiatoPalette
        ReaderTheme.CatppuccinMocha -> Mocha
        else -> checkNotNull(theme.yeduPalette) { "Unknown app theme $name" }
    }

    companion object {
        fun saved(name: String?, existingInstall: Boolean = false) =
            entries.firstOrNull { it.name == name } ?: if (existingInstall) System else YeduSystem
    }
}

internal data class YeduPalette(
    val dark: Boolean,
    val base: Color,
    val mantle: Color,
    val crust: Color,
    val surface: Color,
    val border: Color,
    val text: Color,
    val muted: Color,
    val accent: Color,
    val onAccent: Color,
    val teal: Color,
    val mauve: Color,
    val red: Color,
    val peach: Color = if (dark) Color(0xFFFAB387) else Color(0xFFAD4810),
    val yellow: Color = if (dark) Color(0xFFF9E2AF) else Color(0xFF8F5D1C),
    val green: Color = if (dark) Color(0xFFA6E3A1) else Color(0xFF327526),
    /** Informational secondary accent (Catppuccin Blue in app chrome; defaults to [accent] in reader themes). */
    val blue: Color = accent,
    /** WCAG-AA text-safe ink for [accent] on light surfaces; falls back to [text] when unspecified. */
    val accentInk: Color? = null,
    /** WCAG-AA text-safe ink for [blue] on light surfaces. */
    val blueInk: Color? = null,
    /** WCAG-AA text-safe ink for [teal] on light surfaces. */
    val tealInk: Color? = null,
    /** A reader theme's word-status colours (unseen, new, learning, young, mature), if it has its own. */
    val words: List<Color>? = null,
    /** Body text ink colour in the reader viewport when distinct from UI [text]. */
    val ink: Color? = null,
    val gradientEnd: Color? = null,
    /** Chart colours beside [accent]: plain series, and the second of two. */
    val lavender: Color = gradientEnd ?: accent,
    val sapphire: Color = blue,
    val family: ThemeFamily = ThemeFamily.Catppuccin,
) {
    val bodyInk: Color get() = ink ?: text
    val wordColors: List<Color> get() = words ?: listOf(red, blue, yellow, teal, green)

    // Use verified WCAG-AA ink tokens when provided; reader themes fall back safely on light paper.
    val accentText: Color get() = accentInk ?: if (dark) accent else text
    val blueText: Color get() = blueInk ?: if (dark) blue else text
    val tealText: Color get() = tealInk ?: if (dark) teal else text

    /** Pinyin tone colours 1–4 and neutral (index 0..4), matching desktop src/reader/popup.rs. */
    fun toneColor(tone: Int): Color = when (tone) {
        1 -> words?.getOrNull(0) ?: red
        2 -> peach
        3 -> words?.getOrNull(4) ?: green
        4 -> words?.getOrNull(1) ?: if (dark) blue else Color(0xFF1D5EE1)
        else -> muted
    }
}

/** One colour for each of up to eight levels of a list, easiest first. E-ink has none and draws patterns, see [partFill]. */
internal val YeduPalette.levelColors: List<Color>
    get() = listOf(green, teal, blue, mauve, peach, red, sapphire, text)

internal fun YeduPalette.frequencyBadgeColors(slot: Int?): Pair<Color, Color> {
    val pair = io.github.caocaochan.hanstat.readerbridge.themeFrequencyBadgeColors(
        accentRgb = (accent.toArgb() and 0x00FFFFFF).toUInt(),
        wordNewRgb = (wordColors[1].toArgb() and 0x00FFFFFF).toUInt(),
        surfaceRgb = (base.toArgb() and 0x00FFFFFF).toUInt(),
        dark = dark,
        slot = slot?.toUInt(),
    )
    return Color(0xFF000000.toInt() or pair.tintRgb.toInt()) to
        Color(0xFF000000.toInt() or pair.inkRgb.toInt())
}

// Color tokens from https://catppuccin.com/palette/, harmonized with desktop GPUI (Mauve primary, Blue secondary).
private fun rgb(value: UInt) = Color(0xFF000000.toInt() or value.toInt())

private fun io.github.caocaochan.hanstat.readerbridge.SharedReaderTheme.asColors() =
    ReaderColors(colors.map { it.toInt() }.toIntArray(), words.map { it.toInt() }.toIntArray())

private fun darkCatppuccin(theme: ReaderTheme): YeduPalette {
    val p = checkNotNull(io.github.caocaochan.hanstat.readerbridge.themeCatppuccinDark(checkNotNull(theme.id)))
    val c = p.reader.asColors()
    val mauve = rgb(p.mauve)
    return YeduPalette(
        dark = true, base = c.page, mantle = c.bar, crust = c.desk,
        surface = rgb(p.surface), border = rgb(p.border), text = c.text, muted = c.subtle,
        accent = mauve, mauve = mauve, onAccent = c.desk, accentInk = mauve,
        teal = c.cyan, tealInk = c.cyan, blue = c.accent, blueInk = c.accent,
        red = c.red, yellow = c.yellow, peach = c.orange, green = c.words[4], words = c.words,
        lavender = rgb(p.lavender), sapphire = rgb(p.sapphire),
    )
}

internal val Mocha by lazy { darkCatppuccin(ReaderTheme.CatppuccinMocha) }
private val FrappePalette by lazy { darkCatppuccin(ReaderTheme.CatppuccinFrappe) }
private val MacchiatoPalette by lazy { darkCatppuccin(ReaderTheme.CatppuccinMacchiato) }

internal val Latte = YeduPalette(
    dark = false,
    base = Color(0xFFEFF1F5),
    mantle = Color(0xFFE6E9EF),
    crust = Color(0xFFDCE0E8),
    surface = Color(0xFFCCD0DA),
    border = Color(0xFFBCC0CC),
    text = Color(0xFF4C4F69),
    muted = Color(0xFF5C5F77),
    accent = Color(0xFF8839EF),
    onAccent = Color(0xFFEFF1F5),
    teal = Color(0xFF179299),
    mauve = Color(0xFF8839EF),
    red = Color(0xFFCE0F38),
    blue = Color(0xFF1E66F5),
    accentInk = Color(0xFF8438E9),
    blueInk = Color(0xFF1D5EE1),
    tealInk = Color(0xFF16727A),
    lavender = Color(0xFF7287FD),
    sapphire = Color(0xFF209FB5),
    words = listOf(Color(0xFFD20F39), Color(0xFF1E66F5), Color(0xFFDF8E1D), Color(0xFF179299), Color(0xFF327526)),
)

private fun yeduPalette(theme: ReaderTheme): YeduPalette {
    val p = checkNotNull(io.github.caocaochan.hanstat.readerbridge.themeYeduPalette(checkNotNull(theme.id)))
    val c = p.reader.asColors()
    // Compose paints the window with base and raised cards with mantle.
    return YeduPalette(
        family = ThemeFamily.Yedu, dark = p.reader.dark, base = c.bar, mantle = c.page, crust = c.desk,
        surface = rgb(p.surface), border = rgb(p.border), text = c.text, muted = c.muted,
        accent = c.accent, onAccent = rgb(p.onAccent), accentInk = rgb(p.accentInk),
        mauve = c.accent, gradientEnd = rgb(p.gradientEnd),
        red = c.red, blue = c.words[1], blueInk = c.words[1], green = c.words[4],
        teal = c.cyan, tealInk = rgb(p.tealInk), peach = rgb(p.peachInk), yellow = rgb(p.yellowInk),
        words = c.words, sapphire = lerp(c.cyan, c.words[1], .55f),
    )
}

internal val Wisteria by lazy { yeduPalette(ReaderTheme.YeduDay) }
internal val HarvestMoon by lazy { yeduPalette(ReaderTheme.YeduNight) }
private val MatchaLinenPalette by lazy { yeduPalette(ReaderTheme.MatchaLinen) }
private val ApricotTeaPalette by lazy { yeduPalette(ReaderTheme.ApricotTea) }

internal val ReaderTheme.yeduPalette: YeduPalette?
    get() = when (this) {
        ReaderTheme.YeduDay -> Wisteria
        ReaderTheme.YeduNight -> HarvestMoon
        ReaderTheme.MatchaLinen -> MatchaLinenPalette
        ReaderTheme.ApricotTea -> ApricotTeaPalette
        else -> null
    }

internal val LocalReducedMotion = staticCompositionLocalOf { androidx.compose.runtime.mutableStateOf(false) }
internal val LocalYedu = staticCompositionLocalOf { Mocha }
internal val LocalBaseDensity = staticCompositionLocalOf { Density(1f, 1f) }
internal val LocalChineseUiFont = staticCompositionLocalOf<FontFamily?> { null }

internal val Inter = FontFamily(
    Font(R.font.inter_regular), Font(R.font.inter_medium, FontWeight.Medium), Font(R.font.inter_semibold, FontWeight.SemiBold),
)

private fun textStyle(size: Int, line: Int, weight: FontWeight = FontWeight.Normal) =
    TextStyle(fontFamily = Inter, fontSize = size.sp, lineHeight = line.sp, fontWeight = weight)

private val YeduType = Typography(
    displaySmall = textStyle(34, 42, FontWeight.SemiBold),
    headlineMedium = textStyle(28, 36, FontWeight.SemiBold),
    headlineSmall = textStyle(24, 32, FontWeight.SemiBold),
    titleLarge = textStyle(21, 28, FontWeight.SemiBold),
    titleMedium = textStyle(16, 23, FontWeight.SemiBold),
    titleSmall = textStyle(14, 20, FontWeight.SemiBold),
    bodyLarge = textStyle(16, 24),
    bodyMedium = textStyle(14, 21),
    bodySmall = textStyle(12, 18),
    labelLarge = textStyle(14, 20, FontWeight.SemiBold),
    labelMedium = textStyle(12, 16, FontWeight.SemiBold),
    labelSmall = textStyle(11, 16, FontWeight.SemiBold),
)

private val EInkType = Typography(
    displaySmall = textStyle(36, 44, FontWeight.SemiBold),
    headlineMedium = textStyle(30, 38, FontWeight.SemiBold),
    headlineSmall = textStyle(26, 34, FontWeight.SemiBold),
    titleLarge = textStyle(23, 31, FontWeight.SemiBold),
    titleMedium = textStyle(19, 26, FontWeight.SemiBold),
    titleSmall = textStyle(16, 23, FontWeight.SemiBold),
    bodyLarge = textStyle(18, 26),
    bodyMedium = textStyle(16, 23),
    bodySmall = textStyle(14, 20),
    labelLarge = textStyle(16, 22, FontWeight.SemiBold),
    labelMedium = textStyle(14, 20, FontWeight.SemiBold),
    labelSmall = textStyle(13, 18, FontWeight.SemiBold),
)

private val ActiveYeduType: Typography
    get() = if (BuildConfig.EREADER_BUILD) EInkType else YeduType


/**
 * The reader's own colours for its bars, sheets and popup, as the desktop reader's theme colours
 * its bar and menus. Light/dark system-bar icons follow the page while the reader is open.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReaderChrome(palette: YeduPalette, content: @Composable () -> Unit) {
    val effective = if (BuildConfig.EREADER_BUILD) {
        if (palette.dark) EInkDark else EInkLight
    } else {
        palette
    }
    val app = LocalYedu.current
    val view = LocalView.current
    if (!view.isInEditMode) {
        DisposableEffect(effective.dark, app.dark) {
            val window = (view.context as? Activity)?.window
            val insets = window?.let { WindowCompat.getInsetsController(it, view) }
            insets?.isAppearanceLightStatusBars = !effective.dark
            insets?.isAppearanceLightNavigationBars = !effective.dark
            onDispose {
                insets?.isAppearanceLightStatusBars = !app.dark
                insets?.isAppearanceLightNavigationBars = !app.dark
            }
        }
    }
    if (effective == app) {
        content()
        return
    }
    val scheme = remember(effective) { colorScheme(effective) }
    CompositionLocalProvider(LocalYedu provides effective) {
        MaterialTheme(colorScheme = scheme, typography = ActiveYeduType, shapes = YeduShapes) {
            if (BuildConfig.EREADER_BUILD) {
                CompositionLocalProvider(
                    LocalContentColor provides effective.text,
                    LocalIndication provides NoIndication,
                    LocalRippleConfiguration provides null,
                    LocalOverscrollFactory provides null,
                    content = content,
                )
            } else {
                CompositionLocalProvider(LocalContentColor provides effective.text, content = content)
            }
        }
    }
}

private fun colorScheme(p: YeduPalette): ColorScheme {
    val fixed = when {
        BuildConfig.EREADER_BUILD -> p
        p.family == ThemeFamily.Yedu -> HarvestMoon
        p.dark -> p
        else -> Mocha
    }
    return (if (p.dark) darkColorScheme() else lightColorScheme()).copy(
        primary = p.accent,
        onPrimary = p.onAccent,
        primaryContainer = p.surface,
        onPrimaryContainer = p.accentText,
        inversePrimary = p.base,
        secondary = p.blueText,
        onSecondary = p.onAccent,
        secondaryContainer = p.surface,
        onSecondaryContainer = p.text,
        tertiary = p.tealText,
        onTertiary = p.onAccent,
        tertiaryContainer = p.surface,
        onTertiaryContainer = p.text,
        background = p.base,
        onBackground = p.text,
        surface = p.mantle,
        onSurface = p.text,
        surfaceVariant = p.surface,
        onSurfaceVariant = p.muted,
        surfaceTint = p.accent,
        inverseSurface = p.text,
        inverseOnSurface = p.base,
        surfaceBright = p.surface,
        surfaceDim = p.crust,
        surfaceContainer = p.mantle,
        surfaceContainerHigh = p.surface,
        surfaceContainerHighest = p.surface,
        surfaceContainerLow = p.base,
        surfaceContainerLowest = p.crust,
        outline = p.border,
        outlineVariant = p.border,
        error = p.red,
        onError = p.onAccent,
        errorContainer = p.surface,
        onErrorContainer = p.text,
        scrim = if (BuildConfig.EREADER_BUILD) Color.Transparent else fixed.crust,
        primaryFixed = fixed.accent, primaryFixedDim = fixed.accent,
        onPrimaryFixed = fixed.onAccent, onPrimaryFixedVariant = if (BuildConfig.EREADER_BUILD) p.onAccent else fixed.base,
        secondaryFixed = fixed.teal, secondaryFixedDim = fixed.teal,
        onSecondaryFixed = fixed.onAccent, onSecondaryFixedVariant = if (BuildConfig.EREADER_BUILD) p.onAccent else fixed.base,
        tertiaryFixed = fixed.mauve, tertiaryFixedDim = fixed.mauve,
        onTertiaryFixed = fixed.onAccent, onTertiaryFixedVariant = if (BuildConfig.EREADER_BUILD) p.onAccent else fixed.base,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduTheme(
    appearance: Appearance = Appearance.YeduSystem,
    einkSettings: EInkSettings = EInkSettings(),
    uiScale: Float = 1f,
    content: @Composable () -> Unit,
) {
    val p = if (BuildConfig.EREADER_BUILD) {
        if (einkSettings.invertNight) EInkDark else EInkLight
    } else {
        appearance.palette(isSystemInDarkTheme())
    }
    val scheme = remember(p) { colorScheme(p) }
    val baseDensity = LocalDensity.current
    val clampedScale = uiScale.coerceIn(0.75f, 2.00f)
    val scaledDensity = remember(baseDensity, clampedScale) {
        Density(baseDensity.density * clampedScale, baseDensity.fontScale)
    }
    val chineseUiFont = ReaderTypefaces.chineseUiFontFamily()
    val surfaceSpec = if (BuildConfig.EREADER_BUILD) EInkSurfaceSpec else StandardSurfaceSpec
    val context = androidx.compose.ui.platform.LocalContext.current
    val reducedMotion = remember(context) {
        androidx.compose.runtime.mutableStateOf(context.getSharedPreferences("reader", 0).getBoolean("reduced_motion", false))
    }
    val motionSpec = if (reducedMotion.value) YeduMotionSpec(enabled = false) else rememberYeduMotionSpec()
    val windowSizeClass = rememberWindowSizeClass()
    CompositionLocalProvider(
        LocalYedu provides p,
        LocalYeduSurface provides surfaceSpec,
        LocalReducedMotion provides reducedMotion,
        LocalYeduMotion provides motionSpec,
        LocalWindowSizeClass provides windowSizeClass,
        LocalEInkSettings provides einkSettings,
        LocalBaseDensity provides baseDensity,
        LocalDensity provides scaledDensity,
        LocalChineseUiFont provides chineseUiFont,
    ) {
        MaterialTheme(colorScheme = scheme, typography = ActiveYeduType, shapes = YeduShapes) {
            if (BuildConfig.EREADER_BUILD) {
                CompositionLocalProvider(
                    LocalContentColor provides p.text,
                    LocalIndication provides NoIndication,
                    LocalRippleConfiguration provides null,
                    LocalOverscrollFactory provides null,
                    content = content,
                )
            } else {
                CompositionLocalProvider(LocalContentColor provides p.text, content = content)
            }
        }
    }
}

/**
 * Every switch of the app. Material draws the knob and outline of one that is off in the colour of
 * card borders, which is so faint here that it looks disabled.
 */
@Composable
internal fun YeduSwitch(
    checked: Boolean,
    onCheckedChange: ((Boolean) -> Unit)?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val off = MaterialTheme.colorScheme.onSurfaceVariant
    Switch(
        checked = checked,
        onCheckedChange = onCheckedChange,
        modifier = modifier,
        enabled = enabled,
        colors = SwitchDefaults.colors(uncheckedThumbColor = off, uncheckedBorderColor = off),
    )
}
