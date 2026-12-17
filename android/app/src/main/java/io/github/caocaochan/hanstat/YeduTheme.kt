package io.github.caocaochan.hanstat

import android.app.Activity
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.LocalOverscrollFactory
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalRippleConfiguration
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.sp
import androidx.core.graphics.ColorUtils

internal enum class Appearance(val title: String) { System("System"), Light("Light"), Dark("Dark") }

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
internal val Mocha = YeduPalette(
    dark = true,
    base = Color(0xFF1E1E2E),
    mantle = Color(0xFF181825),
    crust = Color(0xFF11111B),
    surface = Color(0xFF313244),
    border = Color(0xFF45475A),
    text = Color(0xFFCDD6F4),
    muted = Color(0xFFBAC2DE),
    accent = Color(0xFFCBA6F7),
    onAccent = Color(0xFF11111B),
    teal = Color(0xFF94E2D5),
    mauve = Color(0xFFCBA6F7),
    red = Color(0xFFF38BA8),
    blue = Color(0xFF89B4FA),
    accentInk = Color(0xFFCBA6F7),
    blueInk = Color(0xFF89B4FA),
    tealInk = Color(0xFF94E2D5),
    words = listOf(Color(0xFFF38BA8), Color(0xFF89B4FA), Color(0xFFF9E2AF), Color(0xFF94E2D5), Color(0xFFA6E3A1)),
)
private val Latte = YeduPalette(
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
    words = listOf(Color(0xFFD20F39), Color(0xFF1E66F5), Color(0xFFDF8E1D), Color(0xFF179299), Color(0xFF327526)),
)

internal val LocalYedu = staticCompositionLocalOf { Mocha }
internal val LocalBaseDensity = staticCompositionLocalOf { Density(1f, 1f) }
internal val LocalChineseUiFont = staticCompositionLocalOf<FontFamily?> { null }

internal val Inter = FontFamily(
    Font(R.font.inter_regular), Font(R.font.inter_semibold, FontWeight.SemiBold),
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

private val MochaScheme by lazy { colorScheme(Mocha) }
private val LatteScheme by lazy { colorScheme(Latte) }
private val EInkLightScheme by lazy { colorScheme(EInkLight) }
private val EInkDarkScheme by lazy { colorScheme(EInkDark) }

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
        MaterialTheme(colorScheme = scheme, typography = YeduType, shapes = YeduShapes) {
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

private fun colorScheme(p: YeduPalette) =
    (if (p.dark) darkColorScheme() else lightColorScheme()).copy(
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
        scrim = if (BuildConfig.EREADER_BUILD) Color.Transparent else Mocha.crust,
        primaryFixed = if (BuildConfig.EREADER_BUILD) p.accent else Mocha.accent,
        primaryFixedDim = if (BuildConfig.EREADER_BUILD) p.accent else Mocha.accent,
        onPrimaryFixed = if (BuildConfig.EREADER_BUILD) p.onAccent else Mocha.crust,
        onPrimaryFixedVariant = if (BuildConfig.EREADER_BUILD) p.onAccent else Mocha.base,
        secondaryFixed = if (BuildConfig.EREADER_BUILD) p.teal else Mocha.teal,
        secondaryFixedDim = if (BuildConfig.EREADER_BUILD) p.teal else Mocha.teal,
        onSecondaryFixed = if (BuildConfig.EREADER_BUILD) p.onAccent else Mocha.crust,
        onSecondaryFixedVariant = if (BuildConfig.EREADER_BUILD) p.onAccent else Mocha.base,
        tertiaryFixed = if (BuildConfig.EREADER_BUILD) p.mauve else Mocha.mauve,
        tertiaryFixedDim = if (BuildConfig.EREADER_BUILD) p.mauve else Mocha.mauve,
        onTertiaryFixed = if (BuildConfig.EREADER_BUILD) p.onAccent else Mocha.crust,
        onTertiaryFixedVariant = if (BuildConfig.EREADER_BUILD) p.onAccent else Mocha.base,
    )

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduTheme(
    appearance: Appearance = Appearance.System,
    einkSettings: EInkSettings = EInkSettings(),
    uiScale: Float = 1f,
    content: @Composable () -> Unit,
) {
    val dark = if (BuildConfig.EREADER_BUILD) {
        einkSettings.invertNight
    } else {
        when (appearance) {
            Appearance.System -> isSystemInDarkTheme()
            Appearance.Light -> false
            Appearance.Dark -> true
        }
    }
    val p = when {
        BuildConfig.EREADER_BUILD -> if (dark) EInkDark else EInkLight
        dark -> Mocha
        else -> Latte
    }
    val scheme = when {
        BuildConfig.EREADER_BUILD -> if (dark) EInkDarkScheme else EInkLightScheme
        dark -> MochaScheme
        else -> LatteScheme
    }
    val baseDensity = LocalDensity.current
    val clampedScale = uiScale.coerceIn(0.75f, 1.50f)
    val scaledDensity = remember(baseDensity, clampedScale) {
        Density(baseDensity.density * clampedScale, baseDensity.fontScale)
    }
    val chineseUiFont = ReaderTypefaces.chineseUiFontFamily()
    val surfaceSpec = if (BuildConfig.EREADER_BUILD) EInkSurfaceSpec else StandardSurfaceSpec
    val motionSpec = rememberYeduMotionSpec()
    val windowSizeClass = rememberWindowSizeClass()
    CompositionLocalProvider(
        LocalYedu provides p,
        LocalYeduSurface provides surfaceSpec,
        LocalYeduMotion provides motionSpec,
        LocalWindowSizeClass provides windowSizeClass,
        LocalEInkSettings provides einkSettings,
        LocalBaseDensity provides baseDensity,
        LocalDensity provides scaledDensity,
        LocalChineseUiFont provides chineseUiFont,
    ) {
        MaterialTheme(colorScheme = scheme, typography = YeduType, shapes = YeduShapes) {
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
