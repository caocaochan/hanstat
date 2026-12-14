package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

internal enum class ReaderFont(val title: String, val css: String) {
    Serif("Serif", "serif"), Sans("Sans serif", "sans-serif"),
}

internal enum class ReaderSpacing(val title: String, val lines: Float, val paragraphs: Float) {
    Compact("Compact", 1.6f, .58f),
    Standard("Standard", 1.82f, .84f),
    Open("Open", 2.05f, 1.1f),
}

internal enum class ReaderMargins(val title: String, val horizontal: Int, val vertical: Int) {
    Narrow("Narrow", 12, 12), Standard("Standard", 20, 18), Wide("Wide", 32, 24),
}

internal enum class KoreanLineBreaks(val title: String, val shortTitle: String) {
    Auto("Auto", "Auto"),
    Syllables("Between syllables (음절)", "음절"),
    Words("Between words (어절)", "어절"),
}

internal enum class KoreanParagraphIndent(val title: String, val shortTitle: String) {
    None("None", "None"),
    AfterHeading("After first paragraph", "After first"),
    EveryParagraph("Every paragraph", "Every"),
}

internal data class ReaderLayout(
    val fontSize: Float = 22f,
    val vertical: Boolean = false,
    val spread: Boolean = false,
    val showRuby: Boolean = true,
    val font: ReaderFont = ReaderFont.Serif,
    val spacing: ReaderSpacing = ReaderSpacing.Standard,
    val margins: ReaderMargins = ReaderMargins.Standard,
    val continuousScroll: Boolean = false,
    val squeezePunct: Boolean = true,
    val latinGap: Boolean = true,
    val koBreaks: KoreanLineBreaks = KoreanLineBreaks.Auto,
    val koIndent: KoreanParagraphIndent = KoreanParagraphIndent.None,
    /** Continuous line-height multiplier (1.20..2.60). */
    val lineSpacing: Float = spacing.lines,
    /** Continuous paragraph gap in em (0.0..2.0), or negative for "Book default". */
    val paragraphSpacing: Float = spacing.paragraphs,
    /** Continuous horizontal page margin in dp (4..64). */
    val marginH: Int = margins.horizontal,
    /** Continuous vertical page margin in dp (4..48). */
    val marginV: Int = margins.vertical,
    /** Optional max content width in dp (0 = automatic default; else 360..960). */
    val maxLineWidthDp: Int = 0,
    /** First-class full-screen Visual Novel mode. */
    val visualNovel: Boolean = false,
) {
    val effectiveLineSpacing: Float get() = lineSpacing.coerceIn(1.2f, 2.6f)
    val bookDefaultParagraphSpacing: Boolean get() = paragraphSpacing < 0f
    val effectiveParagraphSpacing: Float get() = if (paragraphSpacing < 0f) 0f else paragraphSpacing.coerceIn(0f, 2.0f)
    val effectiveMarginH: Int get() = marginH.coerceIn(4, 64)
    val effectiveMarginV: Int get() = marginV.coerceIn(4, 48)
    val effectiveMaxLineWidthDp: Int get() = if (maxLineWidthDp <= 0) 0 else maxLineWidthDp.coerceIn(360, 960)
}

internal val ReaderLayoutSaver = listSaver<ReaderLayout, Any>(
    save = {
        listOf(
            it.fontSize, it.vertical, it.spread, it.showRuby,
            it.font.name, it.spacing.name, it.margins.name, it.continuousScroll,
            it.squeezePunct, it.latinGap, it.koBreaks.name, it.koIndent.name,
            it.lineSpacing, it.paragraphSpacing, it.marginH, it.marginV, it.maxLineWidthDp,
            it.visualNovel,
        )
    },
    restore = {
        val spacing = ReaderSpacing.valueOf(it[5] as String)
        val margins = ReaderMargins.valueOf(it[6] as String)
        ReaderLayout(
            it[0] as Float, it[1] as Boolean, it[2] as Boolean, it[3] as Boolean,
            ReaderFont.valueOf(it[4] as String), spacing, margins,
            continuousScroll = it.getOrNull(7) as? Boolean ?: false,
            squeezePunct = it.getOrNull(8) as? Boolean ?: true,
            latinGap = it.getOrNull(9) as? Boolean ?: true,
            koBreaks = (it.getOrNull(10) as? String)?.let { n -> KoreanLineBreaks.entries.firstOrNull { e -> e.name == n } } ?: KoreanLineBreaks.Auto,
            koIndent = (it.getOrNull(11) as? String)?.let { n -> KoreanParagraphIndent.entries.firstOrNull { e -> e.name == n } } ?: KoreanParagraphIndent.None,
            lineSpacing = it.getOrNull(12) as? Float ?: spacing.lines,
            paragraphSpacing = it.getOrNull(13) as? Float ?: spacing.paragraphs,
            marginH = it.getOrNull(14) as? Int ?: margins.horizontal,
            marginV = it.getOrNull(15) as? Int ?: margins.vertical,
            maxLineWidthDp = it.getOrNull(16) as? Int ?: 0,
            visualNovel = it.getOrNull(17) as? Boolean ?: false,
        )
    },
)

/**
 * A built-in theme's colours, as the desktop reader has them (`src/reader/theme.rs` `THEMES`):
 * `page, desk, bar, ink, text, subtle, muted, accent, yellow, cyan, red, orange`, then the word
 * colours (unseen, new, learning, young, mature). Palette colours are used as published, never
 * adjusted for contrast. `tests/android_reader_themes.rs` checks this table against the desktop's.
 */
internal class ReaderColors(c: IntArray, w: IntArray) {
    val page = rgb(c[0])
    val desk = rgb(c[1])
    val bar = rgb(c[2])
    val ink = rgb(c[3])
    val text = rgb(c[4])
    val subtle = rgb(c[5])
    val muted = rgb(c[6])
    val accent = rgb(c[7])
    val yellow = rgb(c[8])
    val cyan = rgb(c[9])
    val red = rgb(c[10])
    val orange = rgb(c[11])
    val words = w.map(::rgb)

    private companion object {
        fun rgb(x: Int) = Color(0xFF000000.toInt() or x)
    }
}

/**
 * Follow app, the desktop reader's built-in themes (light first, then dark, as its chooser lists
 * them), then Custom. Saved by enum name; [id] is the desktop's theme id for LAN sync.
 */
internal enum class ReaderTheme(
    val title: String,
    val id: String? = null,
    val dark: Boolean = false,
    c: IntArray? = null,
    w: IntArray? = null,
) {
    FollowApp("Follow app"),
    SolarizedLight("Solarized Light", "solarized-light", false,
        intArrayOf(0xfdf6e3, 0xeee8d5, 0xeee8d5, 0x657b83, 0x586e75, 0x657b83, 0x93a1a1, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16),
        intArrayOf(0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900)),
    Ecru("Ecru", "ecru", false,
        intArrayOf(0xf7f6eb, 0xf7f6eb, 0xf7f6eb, 0x20201f, 0x20201f, 0x63625e, 0xa5a59d, 0x979797, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00),
        intArrayOf(0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37)),
    Paper("Paper", "paper", false,
        intArrayOf(0xfdfdfc, 0xe6e6e3, 0xf1f1ef, 0x1b1b1b, 0x3a3a3a, 0x5c5c5c, 0x8c8c8c, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00),
        intArrayOf(0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37)),
    CatppuccinLatte("Catppuccin Latte", "catppuccin-latte", false,
        intArrayOf(0xeff1f5, 0xdce0e8, 0xe6e9ef, 0x4c4f69, 0x4c4f69, 0x5c5f77, 0x8c8fa1, 0x1e66f5, 0xdf8e1d, 0x179299, 0xd20f39, 0xfe640b),
        intArrayOf(0xd20f39, 0x1e66f5, 0xdf8e1d, 0x179299, 0x40a02b)),
    RosePineDawn("Rosé Pine Dawn", "rose-pine-dawn", false,
        intArrayOf(0xfaf4ed, 0xf2e9e1, 0xf2e9e1, 0x464261, 0x464261, 0x797593, 0x9893a5, 0x286983, 0xea9d34, 0x56949f, 0xb4637a, 0xd7827e),
        intArrayOf(0xb4637a, 0x907aa9, 0xea9d34, 0x56949f, 0x286983)),
    GruvboxLight("Gruvbox Light", "gruvbox-light", false,
        intArrayOf(0xfbf1c7, 0xebdbb2, 0xf2e5bc, 0x3c3836, 0x3c3836, 0x665c54, 0x928374, 0x076678, 0xd79921, 0x689d6a, 0x9d0006, 0xaf3a03),
        intArrayOf(0x9d0006, 0x076678, 0xd79921, 0x689d6a, 0x79740e)),
    DarkPaper("Paper (dark)", "paper-dark", true,
        intArrayOf(0x2c1f1b, 0x211713, 0x3d3324, 0xede6d3, 0xede6d3, 0xc4b8a5, 0xae9d87, 0xd4ad75, 0xc19753, 0xa9b5a0, 0xd78a80, 0xd3956d),
        intArrayOf(0xd78a80, 0x9fb3c1, 0xc19753, 0x8db8ad, 0xb2b988)),
    SolarizedDark("Solarized Dark", "solarized-dark", true,
        intArrayOf(0x002b36, 0x073642, 0x073642, 0x839496, 0x93a1a1, 0x839496, 0x586e75, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16),
        intArrayOf(0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900)),
    CatppuccinFrappe("Catppuccin Frappé", "catppuccin-frappe", true,
        intArrayOf(0x303446, 0x232634, 0x292c3c, 0xc6d0f5, 0xc6d0f5, 0xb5bfe2, 0x838ba7, 0x8caaee, 0xe5c890, 0x81c8be, 0xe78284, 0xef9f76),
        intArrayOf(0xe78284, 0x8caaee, 0xe5c890, 0x81c8be, 0xa6d189)),
    CatppuccinMacchiato("Catppuccin Macchiato", "catppuccin-macchiato", true,
        intArrayOf(0x24273a, 0x181926, 0x1e2030, 0xcad3f5, 0xcad3f5, 0xb8c0e0, 0x8087a2, 0x8aadf4, 0xeed49f, 0x8bd5ca, 0xed8796, 0xf5a97f),
        intArrayOf(0xed8796, 0x8aadf4, 0xeed49f, 0x8bd5ca, 0xa6da95)),
    CatppuccinMocha("Catppuccin Mocha", "catppuccin-mocha", true,
        intArrayOf(0x1e1e2e, 0x11111b, 0x181825, 0xcdd6f4, 0xcdd6f4, 0xbac2de, 0x7f849c, 0x89b4fa, 0xf9e2af, 0x94e2d5, 0xf38ba8, 0xfab387),
        intArrayOf(0xf38ba8, 0x89b4fa, 0xf9e2af, 0x94e2d5, 0xa6e3a1)),
    RosePine("Rosé Pine", "rose-pine", true,
        intArrayOf(0x191724, 0x1f1d2e, 0x1f1d2e, 0xe0def4, 0xe0def4, 0x908caa, 0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xebbcba),
        intArrayOf(0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x31748f)),
    RosePineMoon("Rosé Pine Moon", "rose-pine-moon", true,
        intArrayOf(0x232136, 0x2a273f, 0x2a273f, 0xe0def4, 0xe0def4, 0x908caa, 0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xea9a97),
        intArrayOf(0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x3e8fb0)),
    GruvboxDark("Gruvbox Dark", "gruvbox-dark", true,
        intArrayOf(0x282828, 0x1d2021, 0x32302f, 0xebdbb2, 0xebdbb2, 0xd5c4a1, 0x928374, 0x83a598, 0xfabd2f, 0x8ec07c, 0xfb4934, 0xfe8019),
        intArrayOf(0xfb4934, 0x83a598, 0xfabd2f, 0x8ec07c, 0xb8bb26)),
    Nord("Nord", "nord", true,
        intArrayOf(0x2e3440, 0x3b4252, 0x3b4252, 0xd8dee9, 0xe5e9f0, 0xd8dee9, 0x4c566a, 0x88c0d0, 0xebcb8b, 0x8fbcbb, 0xbf616a, 0xd08770),
        intArrayOf(0xbf616a, 0x5e81ac, 0xebcb8b, 0x8fbcbb, 0xa3be8c)),
    TokyoNight("Tokyo Night", "tokyo-night", true,
        intArrayOf(0x1a1b26, 0x16161e, 0x16161e, 0xc0caf5, 0xc0caf5, 0xa9b1d6, 0x565f89, 0x7aa2f7, 0xe0af68, 0x7dcfff, 0xf7768e, 0xff9e64),
        intArrayOf(0xf7768e, 0x7aa2f7, 0xe0af68, 0x73daca, 0x9ece6a)),
    Black("Black", "black", true,
        intArrayOf(0x000000, 0x000000, 0x111111, 0xbdbdbd, 0xc8c8c8, 0x9e9e9e, 0x6e6e6e, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0xff6b6b, 0xff9f43),
        intArrayOf(0xff6b6b, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0x7cc46f)),
    Custom("Custom");

    /** The desktop theme's colours; null for Follow app and Custom. */
    val colors: ReaderColors? = if (c != null && w != null) ReaderColors(c, w) else null

    companion object {
        val builtIn: List<ReaderTheme> get() = entries.filter { it.colors != null }

        /** The built-in theme the desktop saves as [id], if Android has it. */
        fun byId(id: String): ReaderTheme? = entries.firstOrNull { it.id == id && it.colors != null }
    }
}

/** All 17 desktop reader colour roles for a user-created custom theme (`src/reader/theme.rs`). */
internal data class CustomReaderColors(
    val page: String = "#f6eee3",
    val desk: String = "#eae0d2",
    val bar: String = "#efe6d9",
    val ink: String = "#302723",
    val text: String = "#302723",
    val subtle: String = "#63574f",
    val muted: String = "#93857b",
    val accent: String = "#1f6feb",
    val yellow: String = "#df8e1d",
    val cyan: String = "#179299",
    val red: String = "#cf222e",
    val orange: String = "#bc4c00",
    val wordUnseen: String = "#cf222e",
    val wordNew: String = "#1f6feb",
    val wordLearning: String = "#df8e1d",
    val wordYoung: String = "#179299",
    val wordMature: String = "#1a7f37",
) {
    fun valid(): Boolean = listOf(
        page, desk, bar, ink, text, subtle, muted, accent, yellow, cyan, red, orange,
        wordUnseen, wordNew, wordLearning, wordYoung, wordMature,
    ).all { parsePageColor(it) != null }

    fun toJson(): JSONObject = JSONObject()
        .put("page", page).put("desk", desk).put("bar", bar)
        .put("ink", ink).put("text", text).put("subtle", subtle).put("muted", muted)
        .put("accent", accent).put("yellow", yellow).put("cyan", cyan)
        .put("red", red).put("orange", orange)
        .put("words", JSONArray(listOf(wordUnseen, wordNew, wordLearning, wordYoung, wordMature)))

    fun toPalette(app: YeduPalette): YeduPalette {
        val pageC = parsePageColor(page) ?: app.base
        val deskC = parsePageColor(desk) ?: lerp(pageC, parsePageColor(ink) ?: app.text, 0.06f)
        val barC = parsePageColor(bar) ?: lerp(pageC, parsePageColor(ink) ?: app.text, 0.10f)
        val inkC = parsePageColor(ink) ?: app.text
        val textC = parsePageColor(text) ?: inkC
        val subtleC = parsePageColor(subtle) ?: lerp(pageC, inkC, 0.72f)
        val mutedC = parsePageColor(muted) ?: lerp(pageC, inkC, 0.30f)
        val accentC = parsePageColor(accent) ?: app.accent
        val yellowC = parsePageColor(yellow) ?: app.yellow
        val cyanC = parsePageColor(cyan) ?: app.teal
        val redC = parsePageColor(red) ?: app.red
        val orangeC = parsePageColor(orange) ?: app.peach
        val words = listOf(
            parsePageColor(wordUnseen) ?: redC,
            parsePageColor(wordNew) ?: accentC,
            parsePageColor(wordLearning) ?: yellowC,
            parsePageColor(wordYoung) ?: cyanC,
            parsePageColor(wordMature) ?: app.green,
        )
        val isDark = pageC.luminance() < 0.2f
        return app.copy(
            dark = isDark,
            base = pageC,
            mantle = pageC,
            crust = deskC,
            surface = barC,
            border = mutedC,
            text = textC,
            ink = inkC,
            muted = subtleC,
            accent = accentC,
            teal = cyanC,
            mauve = cyanC,
            red = redC,
            peach = orangeC,
            yellow = yellowC,
            green = words[4],
            words = words,
            onAccent = if (isDark) deskC else pageC,
        )
    }

    companion object {
        fun fromBuiltIn(theme: ReaderTheme): CustomReaderColors {
            val c = theme.colors ?: ReaderTheme.Paper.colors!!
            return CustomReaderColors(
                page = c.page.toHex(),
                desk = c.desk.toHex(),
                bar = c.bar.toHex(),
                ink = c.ink.toHex(),
                text = c.text.toHex(),
                subtle = c.subtle.toHex(),
                muted = c.muted.toHex(),
                accent = c.accent.toHex(),
                yellow = c.yellow.toHex(),
                cyan = c.cyan.toHex(),
                red = c.red.toHex(),
                orange = c.orange.toHex(),
                wordUnseen = c.words[0].toHex(),
                wordNew = c.words[1].toHex(),
                wordLearning = c.words[2].toHex(),
                wordYoung = c.words[3].toHex(),
                wordMature = c.words[4].toHex(),
            )
        }

        fun fromPaperInk(paper: String, ink: String): CustomReaderColors {
            val paperC = parsePageColor(paper) ?: Color(0xFFF6EEE3)
            val inkC = parsePageColor(ink) ?: Color(0xFF302723)
            val base = fromBuiltIn(if (paperC.luminance() < 0.2f) ReaderTheme.DarkPaper else ReaderTheme.Paper)
            return base.copy(
                page = paperC.toHex(),
                desk = lerp(paperC, inkC, 0.06f).toHex(),
                bar = lerp(paperC, inkC, 0.10f).toHex(),
                ink = inkC.toHex(),
                text = inkC.toHex(),
                subtle = lerp(paperC, inkC, 0.72f).toHex(),
                muted = lerp(paperC, inkC, 0.30f).toHex(),
            )
        }

        fun fromJson(o: JSONObject?): CustomReaderColors? {
            if (o == null) return null
            val page = o.optString("page").ifBlank { o.optString("paper") }
            val ink = o.optString("ink")
            if (parsePageColor(page) == null || parsePageColor(ink) == null) return null
            val fallback = fromPaperInk(page, ink)
            val words = o.optJSONArray("words")
            fun hexOr(key: String, def: String): String =
                o.optString(key).takeIf { parsePageColor(it) != null } ?: def
            fun wordOr(i: Int, def: String): String =
                words?.optString(i)?.takeIf { parsePageColor(it) != null } ?: def
            return CustomReaderColors(
                page = page,
                desk = hexOr("desk", fallback.desk),
                bar = hexOr("bar", fallback.bar),
                ink = ink,
                text = hexOr("text", fallback.text),
                subtle = hexOr("subtle", fallback.subtle),
                muted = hexOr("muted", fallback.muted),
                accent = hexOr("accent", fallback.accent),
                yellow = hexOr("yellow", fallback.yellow),
                cyan = hexOr("cyan", fallback.cyan),
                red = hexOr("red", fallback.red),
                orange = hexOr("orange", fallback.orange),
                wordUnseen = wordOr(0, fallback.wordUnseen),
                wordNew = wordOr(1, fallback.wordNew),
                wordLearning = wordOr(2, fallback.wordLearning),
                wordYoung = wordOr(3, fallback.wordYoung),
                wordMature = wordOr(4, fallback.wordMature),
            )
        }
    }
}

/**
 * Port of desktop `src/reader/theme.rs` EPUB dark-mode contrast flipping:
 * on dark themes, dark book text colours flip HSL lightness so they stay readable, and light
 * book backgrounds turn dark.
 */
internal object BookColors {
    private fun linear(v: Float): Float =
        if (v <= 0.04045f) v / 12.92f else Math.pow(((v + 0.055f) / 1.055f).toDouble(), 2.4).toFloat()

    fun luminance(argb: Int): Float {
        val r = linear(((argb ushr 16) and 0xFF) / 255f)
        val g = linear(((argb ushr 8) and 0xFF) / 255f)
        val b = linear((argb and 0xFF) / 255f)
        return 0.2126f * r + 0.7152f * g + 0.0722f * b
    }

    fun contrast(a: Int, b: Int): Float {
        val la = luminance(a)
        val lb = luminance(b)
        val hi = maxOf(la, lb)
        val lo = minOf(la, lb)
        return (hi + 0.05f) / (lo + 0.05f)
    }

    fun flip(argb: Int): Int {
        val a = (argb ushr 24) and 0xFF
        val r = ((argb ushr 16) and 0xFF) / 255f
        val g = ((argb ushr 8) and 0xFF) / 255f
        val b = (argb and 0xFF) / 255f
        val max = maxOf(r, g, b)
        val min = minOf(r, g, b)
        val d = max - min
        val l = (max + min) * 0.5f
        val s = if (d == 0f) 0f else d / (1f - kotlin.math.abs(2f * l - 1f))
        val h = when {
            d == 0f -> 0f
            max == r -> ((g - b) / d + if (g < b) 6f else 0f) / 6f
            max == g -> ((b - r) / d + 2f) / 6f
            else -> ((r - g) / d + 4f) / 6f
        }
        val newL = 1f - l
        val c = (1f - kotlin.math.abs(2f * newL - 1f)) * s
        val x = c * (1f - kotlin.math.abs((h * 6f) % 2f - 1f))
        val m = newL - c * 0.5f
        val (rf, gf, bf) = when ((h * 6f).toInt().coerceIn(0, 5)) {
            0 -> Triple(c, x, 0f)
            1 -> Triple(x, c, 0f)
            2 -> Triple(0f, c, x)
            3 -> Triple(0f, x, c)
            4 -> Triple(x, 0f, c)
            else -> Triple(c, 0f, x)
        }
        fun ch(v: Float) = ((v + m).coerceIn(0f, 1f) * 255f + 0.5f).toInt().coerceIn(0, 255)
        return (a shl 24) or (ch(rf) shl 16) or (ch(gf) shl 8) or ch(bf)
    }

    fun bookText(argb: Int, pageArgb: Int, dark: Boolean): Int {
        if (!dark || ((argb ushr 24) and 0xFF) == 0) return argb
        val opaque = argb or 0xFF000000.toInt()
        val before = contrast(opaque, pageArgb)
        if (before >= 3.0f) return argb
        val flipped = flip(argb)
        return if (contrast(flipped or 0xFF000000.toInt(), pageArgb) > before) flipped else argb
    }

    fun bookFill(argb: Int, dark: Boolean): Int = if (dark) flip(argb) else argb
}

internal data class ReaderDisplay(
    val layout: ReaderLayout,
    val theme: ReaderTheme = ReaderTheme.FollowApp,
    val paper: String = "#F6EEE3",
    val ink: String = "#302723",
    val customColors: CustomReaderColors? = null,
)

/** Global default reading appearance, synced as portable reader settings. */
internal class ReaderDefaultsStore(context: Context) {
    private val preferences = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun get(): ReaderDisplay {
        val defaults = ReaderDisplay(ReaderLayout())
        fun <T : Enum<T>> enumValue(key: String, values: List<T>, default: T): T {
            val saved = preferences.getString(key, null)
            return values.firstOrNull { it.name == saved } ?: default
        }
        val spacing = enumValue("default_spacing", ReaderSpacing.entries, defaults.layout.spacing)
        val margins = enumValue("default_margins", ReaderMargins.entries, defaults.layout.margins)
        val lineSpacing = if (preferences.contains("default_line_spacing")) {
            preferences.getFloat("default_line_spacing", spacing.lines).coerceIn(1.2f, 2.6f)
        } else spacing.lines
        val paragraphSpacing = if (preferences.contains("default_paragraph_spacing")) {
            val raw = preferences.getFloat("default_paragraph_spacing", spacing.paragraphs)
            if (raw < 0f) -1f else raw.coerceIn(0f, 2.0f)
        } else spacing.paragraphs
        val marginH = if (preferences.contains("default_margin_h")) {
            preferences.getInt("default_margin_h", margins.horizontal).coerceIn(4, 64)
        } else margins.horizontal
        val marginV = if (preferences.contains("default_margin_v")) {
            preferences.getInt("default_margin_v", margins.vertical).coerceIn(4, 48)
        } else margins.vertical
        val maxLineW = preferences.getInt("default_max_line_width", 0).let { if (it <= 0) 0 else it.coerceIn(360, 960) }
        val paper = preferences.getString("default_paper", defaults.paper) ?: defaults.paper
        val ink = preferences.getString("default_ink", defaults.ink) ?: defaults.ink
        val customColors = preferences.getString("default_custom_colors", null)?.let { raw ->
            runCatching { CustomReaderColors.fromJson(JSONObject(raw)) }.getOrNull()
        }
        return ReaderDisplay(
            ReaderLayout(
                fontSize = preferences.getFloat("default_font_size", defaults.layout.fontSize).coerceIn(16f, 35f),
                vertical = preferences.getBoolean("default_vertical", defaults.layout.vertical),
                spread = preferences.getBoolean("default_spread", defaults.layout.spread),
                showRuby = preferences.getBoolean("default_ruby", defaults.layout.showRuby),
                font = enumValue("default_font", ReaderFont.entries, defaults.layout.font),
                spacing = spacing,
                margins = margins,
                continuousScroll = preferences.getBoolean("default_continuous_scroll", defaults.layout.continuousScroll),
                squeezePunct = preferences.getBoolean("default_squeeze_punct", defaults.layout.squeezePunct),
                latinGap = preferences.getBoolean("default_latin_gap", defaults.layout.latinGap),
                koBreaks = enumValue("default_ko_breaks", KoreanLineBreaks.entries, defaults.layout.koBreaks),
                koIndent = enumValue("default_ko_indent", KoreanParagraphIndent.entries, defaults.layout.koIndent),
                lineSpacing = lineSpacing,
                paragraphSpacing = paragraphSpacing,
                marginH = marginH,
                marginV = marginV,
                maxLineWidthDp = maxLineW,
                visualNovel = preferences.getBoolean("default_visual_novel", false),
            ),
            enumValue("default_theme", ReaderTheme.entries, defaults.theme),
            paper,
            ink,
            customColors,
        )
    }

    private val syncTsPrefs = context.applicationContext.getSharedPreferences("sync_settings_ts", Context.MODE_PRIVATE)

    private fun touchSyncTs(key: String) {
        syncTsPrefs.edit { putLong(key, System.currentTimeMillis()) }
    }

    fun desktopThemeId(): String? = preferences.getString("default_theme_id", null)

    fun saveDirection(
        vertical: Boolean,
        spread: Boolean,
        continuousScroll: Boolean = false,
        recordSyncTs: Boolean = true,
    ) {
        preferences.edit {
            putBoolean("default_vertical", vertical)
            putBoolean("default_spread", spread)
            putBoolean("default_continuous_scroll", continuousScroll)
        }
        if (recordSyncTs) touchSyncTs("direction")
    }

    fun saveTypography(
        font: ReaderFont,
        fontSize: Float,
        spacing: ReaderSpacing,
        margins: ReaderMargins,
        lineSpacing: Float = spacing.lines,
        paragraphSpacing: Float = spacing.paragraphs,
        marginH: Int = margins.horizontal,
        marginV: Int = margins.vertical,
        recordSyncTs: Boolean = true,
    ) {
        preferences.edit {
            putString("default_font", font.name)
            putFloat("default_font_size", fontSize.coerceIn(16f, 35f))
            putString("default_spacing", spacing.name)
            putString("default_margins", margins.name)
            putFloat("default_line_spacing", lineSpacing.coerceIn(1.2f, 2.6f))
            putFloat("default_paragraph_spacing", if (paragraphSpacing < 0f) -1f else paragraphSpacing.coerceIn(0f, 2.0f))
            putInt("default_margin_h", marginH.coerceIn(4, 64))
            putInt("default_margin_v", marginV.coerceIn(4, 48))
        }
        if (recordSyncTs) touchSyncTs("typography")
    }

    fun saveLayout(layout: ReaderLayout) {
        saveDirection(layout.vertical, layout.spread, layout.continuousScroll)
        saveTypography(
            layout.font, layout.fontSize, layout.spacing, layout.margins,
            layout.lineSpacing, layout.paragraphSpacing, layout.marginH, layout.marginV,
        )
        preferences.edit {
            putBoolean("default_ruby", layout.showRuby)
            putBoolean("default_squeeze_punct", layout.squeezePunct)
            putBoolean("default_latin_gap", layout.latinGap)
            putString("default_ko_breaks", layout.koBreaks.name)
            putString("default_ko_indent", layout.koIndent.name)
            putInt("default_max_line_width", layout.effectiveMaxLineWidthDp)
            putBoolean("default_visual_novel", layout.visualNovel)
        }
    }

    fun saveTheme(display: ReaderDisplay) {
        val themeId = when (display.theme) {
            ReaderTheme.FollowApp -> null
            // Keep the id of a custom theme received from the desktop, never a built-in's.
            ReaderTheme.Custom -> desktopThemeId()?.takeIf { ReaderTheme.byId(it) == null }
            else -> display.theme.id
        }
        saveTheme(display.theme, display.paper, display.ink, themeId, display.customColors)
    }

    fun saveTheme(
        theme: ReaderTheme,
        paper: String,
        ink: String,
        desktopThemeId: String?,
        customColors: CustomReaderColors? = null,
        recordSyncTs: Boolean = true,
    ) {
        preferences.edit {
            putString("default_theme", theme.name)
            putString("default_paper", paper)
            putString("default_ink", ink)
            if (desktopThemeId == null) remove("default_theme_id") else putString("default_theme_id", desktopThemeId)
            if (customColors == null) remove("default_custom_colors") else putString("default_custom_colors", customColors.toJson().toString())
        }
        if (recordSyncTs) touchSyncTs("theme")
    }
}

/** Reading appearance belongs to a book even when its encoding is changed. */
internal class ReaderDisplayStore(context: Context, id: String) {
    private val preferences = context.getSharedPreferences("reader_display_$id", Context.MODE_PRIVATE)
    private val globalDefaults = ReaderDefaultsStore(context)

    fun get(defaultVertical: Boolean): ReaderDisplay {
        val base = globalDefaults.get()
        val defaults = base.copy(layout = base.layout.copy(vertical = defaultVertical))
        fun <T : Enum<T>> enumValue(key: String, values: List<T>, default: T): T {
            val saved = preferences.getString(key, null)
            return values.firstOrNull { it.name == saved } ?: default
        }
        val spacing = enumValue("spacing", ReaderSpacing.entries, defaults.layout.spacing)
        val margins = enumValue("margins", ReaderMargins.entries, defaults.layout.margins)
        val lineSpacing = if (preferences.contains("line_spacing")) {
            preferences.getFloat("line_spacing", defaults.layout.lineSpacing).coerceIn(1.2f, 2.6f)
        } else if (preferences.contains("spacing")) spacing.lines else defaults.layout.lineSpacing
        val paragraphSpacing = if (preferences.contains("paragraph_spacing")) {
            val raw = preferences.getFloat("paragraph_spacing", defaults.layout.paragraphSpacing)
            if (raw < 0f) -1f else raw.coerceIn(0f, 2.0f)
        } else if (preferences.contains("spacing")) spacing.paragraphs else defaults.layout.paragraphSpacing
        val marginH = if (preferences.contains("margin_h")) {
            preferences.getInt("margin_h", defaults.layout.marginH).coerceIn(4, 64)
        } else if (preferences.contains("margins")) margins.horizontal else defaults.layout.marginH
        val marginV = if (preferences.contains("margin_v")) {
            preferences.getInt("margin_v", defaults.layout.marginV).coerceIn(4, 48)
        } else if (preferences.contains("margins")) margins.vertical else defaults.layout.marginV
        val maxLineW = if (preferences.contains("max_line_width")) {
            preferences.getInt("max_line_width", 0).let { if (it <= 0) 0 else it.coerceIn(360, 960) }
        } else defaults.layout.maxLineWidthDp
        val customColors = preferences.getString("custom_colors", null)?.let { raw ->
            runCatching { CustomReaderColors.fromJson(JSONObject(raw)) }.getOrNull()
        } ?: defaults.customColors
        return ReaderDisplay(
            ReaderLayout(
                fontSize = preferences.getFloat("font_size", defaults.layout.fontSize).coerceIn(16f, 35f),
                vertical = preferences.getBoolean("vertical", defaultVertical),
                spread = preferences.getBoolean("spread", defaults.layout.spread),
                showRuby = preferences.getBoolean("ruby", defaults.layout.showRuby),
                font = enumValue("font", ReaderFont.entries, defaults.layout.font),
                spacing = spacing,
                margins = margins,
                continuousScroll = preferences.getBoolean("continuous_scroll", defaults.layout.continuousScroll),
                squeezePunct = preferences.getBoolean("squeeze_punct", defaults.layout.squeezePunct),
                latinGap = preferences.getBoolean("latin_gap", defaults.layout.latinGap),
                koBreaks = enumValue("ko_breaks", KoreanLineBreaks.entries, defaults.layout.koBreaks),
                koIndent = enumValue("ko_indent", KoreanParagraphIndent.entries, defaults.layout.koIndent),
                lineSpacing = lineSpacing,
                paragraphSpacing = paragraphSpacing,
                marginH = marginH,
                marginV = marginV,
                maxLineWidthDp = maxLineW,
                visualNovel = preferences.getBoolean("visual_novel", defaults.layout.visualNovel),
            ),
            enumValue("theme", ReaderTheme.entries, defaults.theme),
            preferences.getString("paper", defaults.paper) ?: defaults.paper,
            preferences.getString("ink", defaults.ink) ?: defaults.ink,
            customColors,
        )
    }

    fun applyDirection(vertical: Boolean, spread: Boolean, continuousScroll: Boolean = false) {
        preferences.edit {
            putBoolean("vertical", vertical)
            putBoolean("spread", spread)
            putBoolean("continuous_scroll", continuousScroll)
        }
    }

    fun applyTypography(
        font: ReaderFont,
        fontSize: Float,
        spacing: ReaderSpacing,
        margins: ReaderMargins,
        lineSpacing: Float = spacing.lines,
        paragraphSpacing: Float = spacing.paragraphs,
        marginH: Int = margins.horizontal,
        marginV: Int = margins.vertical,
    ) {
        preferences.edit {
            putString("font", font.name)
            putFloat("font_size", fontSize.coerceIn(16f, 35f))
            putString("spacing", spacing.name)
            putString("margins", margins.name)
            putFloat("line_spacing", lineSpacing.coerceIn(1.2f, 2.6f))
            putFloat("paragraph_spacing", if (paragraphSpacing < 0f) -1f else paragraphSpacing.coerceIn(0f, 2.0f))
            putInt("margin_h", marginH.coerceIn(4, 64))
            putInt("margin_v", marginV.coerceIn(4, 48))
        }
    }

    fun applyTheme(theme: ReaderTheme, paper: String, ink: String, customColors: CustomReaderColors? = null) {
        preferences.edit {
            putString("theme", theme.name)
            putString("paper", paper)
            putString("ink", ink)
            if (customColors == null) remove("custom_colors") else putString("custom_colors", customColors.toJson().toString())
        }
    }

    fun save(display: ReaderDisplay) {
        preferences.edit {
            putFloat("font_size", display.layout.fontSize)
            putBoolean("vertical", display.layout.vertical)
            putBoolean("spread", display.layout.spread)
            putBoolean("continuous_scroll", display.layout.continuousScroll)
            putBoolean("visual_novel", display.layout.visualNovel)
            putBoolean("ruby", display.layout.showRuby)
            putString("font", display.layout.font.name)
            putString("spacing", display.layout.spacing.name)
            putString("margins", display.layout.margins.name)
            putFloat("line_spacing", display.layout.effectiveLineSpacing)
            putFloat("paragraph_spacing", if (display.layout.bookDefaultParagraphSpacing) -1f else display.layout.effectiveParagraphSpacing)
            putInt("margin_h", display.layout.effectiveMarginH)
            putInt("margin_v", display.layout.effectiveMarginV)
            putInt("max_line_width", display.layout.effectiveMaxLineWidthDp)
            putBoolean("squeeze_punct", display.layout.squeezePunct)
            putBoolean("latin_gap", display.layout.latinGap)
            putString("ko_breaks", display.layout.koBreaks.name)
            putString("ko_indent", display.layout.koIndent.name)
            putString("theme", display.theme.name)
            putString("paper", display.paper)
            putString("ink", display.ink)
            if (display.customColors == null) remove("custom_colors") else putString("custom_colors", display.customColors.toJson().toString())
        }
        globalDefaults.saveLayout(display.layout)
        globalDefaults.saveTheme(display)
    }
}

internal fun ReaderTheme.palette(
    app: YeduPalette,
    custom: String = "#F6EEE3",
    ink: String = "#302723",
    customColors: CustomReaderColors? = null,
): YeduPalette {
    colors?.let { c ->
        // Desktop roles onto the reader's: secondary text (ruby, muted lines) is `subtle`,
        // rules and the chapter-end buttons `muted`, saved passages and the sentence read
        // aloud `cyan` (the desktop's read-aloud colour), word marks the theme's own.
        return app.copy(
            dark = dark, base = c.page, mantle = c.page, crust = c.desk, surface = c.bar,
            border = c.muted, text = c.text, ink = c.ink, muted = c.subtle, accent = c.accent,
            teal = c.cyan, mauve = c.cyan, red = c.red, peach = c.orange, yellow = c.yellow,
            green = c.words[4], words = c.words, onAccent = if (dark) c.desk else c.page,
        )
    }
    return when (this) {
        ReaderTheme.Custom -> {
            if (customColors != null) return customColors.toPalette(app)
            val paper = parsePageColor(custom) ?: app.base
            val text = parsePageColor(ink) ?: app.text
            app.copy(
                dark = paper.luminance() < 0.4f, base = paper, mantle = paper,
                text = text, muted = lerp(paper, text, .76f), border = lerp(paper, text, .22f),
                crust = lerp(paper, text, .06f), surface = lerp(paper, text, .1f),
            )
        }
        else -> app
    }
}

internal fun Color.toHex(): String = "#%06x".format(toArgb() and 0xFFFFFF)

private val HexColor = Regex("#?[0-9a-fA-F]{6}")
internal fun parsePageColor(value: String): Color? {
    val text = value.trim()
    if (!HexColor.matches(text)) return null
    return Color(0xFF000000.toInt() or text.removePrefix("#").toInt(16))
}

internal data class SavedReaderTheme(
    val name: String,
    val paper: String,
    val ink: String,
    val colors: CustomReaderColors = CustomReaderColors.fromPaperInk(paper, ink),
)

/** Presets are device-local. A book keeps its copied colours if a preset is removed. */
internal class ReaderThemeStore(context: Context) {
    private val preferences = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun all(): List<SavedReaderTheme> {
        val raw = preferences.getString("custom_themes", null) ?: return emptyList()
        val rows = try {
            JSONArray(raw)
        } catch (_: JSONException) {
            return emptyList()
        }
        return buildList {
            for (index in 0 until rows.length()) {
                val row = rows.optJSONObject(index) ?: continue
                val name = row.optString("name")
                val paper = row.optString("paper").ifBlank { row.optString("page") }
                val ink = row.optString("ink")
                if (name.isNotBlank() && parsePageColor(paper) != null && parsePageColor(ink) != null) {
                    val colors = CustomReaderColors.fromJson(row.optJSONObject("colors") ?: row)
                        ?: CustomReaderColors.fromPaperInk(paper, ink)
                    add(SavedReaderTheme(name, paper, ink, colors))
                }
            }
        }
    }

    fun save(theme: SavedReaderTheme): List<SavedReaderTheme> = synchronized(ReaderThemeStore::class.java) {
        val themes = all().toMutableList()
        val clean = SavedReaderTheme(
            name = theme.name.trim(),
            paper = theme.colors.page.trim(),
            ink = theme.colors.ink.trim(),
            colors = theme.colors,
        )
        if (clean.name.isEmpty() || !clean.colors.valid()) {
            return@synchronized themes
        }
        val at = themes.indexOfFirst { it.name.equals(clean.name, ignoreCase = true) }
        if (at == -1) themes.add(clean) else themes[at] = clean
        store(themes)
    }

    fun remove(name: String): List<SavedReaderTheme> = synchronized(ReaderThemeStore::class.java) {
        store(all().filterNot { it.name.equals(name, ignoreCase = true) })
    }

    private fun store(themes: List<SavedReaderTheme>): List<SavedReaderTheme> {
        val rows = JSONArray()
        for (theme in themes) {
            rows.put(
                JSONObject()
                    .put("name", theme.name)
                    .put("paper", theme.paper)
                    .put("ink", theme.ink)
                    .put("colors", theme.colors.toJson()),
            )
        }
        preferences.edit { putString("custom_themes", rows.toString()) }
        return themes
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReadingAppearancePanel(
    layout: ReaderLayout,
    onLayout: (ReaderLayout) -> Unit,
    theme: ReaderTheme,
    onTheme: () -> Unit,
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
    title: String = "Reading appearance",
    /** The open book's language; null in Settings (fonts for Chinese books first). */
    language: BookLanguage? = null,
    onFonts: () -> Unit = {},
    onVnSettings: (() -> Unit)? = null,
    /** Shown right under the reading modes (the open book's 简/繁 switch). */
    afterModes: @Composable () -> Unit = {},
) {
    val p = LocalYedu.current
    SectionHeading(title)
    var showFineLayout by rememberSaveable { mutableStateOf(false) }
    val size = remember(layout.fontSize) { SliderState(layout.fontSize, steps = 18, trackRange = 16f..35f) }
    NumericSliderHeader(
        label = "Text size",
        displayValue = "${size.value.toInt()}",
        initialInput = "${size.value.toInt()}",
        rangeHint = "16–35 sp",
        min = 16f,
        max = 35f,
        step = 1f,
        allowDecimal = false,
        onCommit = { onLayout(layout.copy(fontSize = it)) },
    )
    Slider(
        state = size,
        onValueChange = { size.value = it },
        onValueChangeFinished = { onLayout(layout.copy(fontSize = size.value)) },
    )
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        // First-class reading modes: Pages, Scroll, Vertical, Visual Novel.
        FilterChip(
            selected = !layout.continuousScroll && !layout.vertical && !layout.visualNovel,
            onClick = { onLayout(layout.copy(continuousScroll = false, vertical = false, visualNovel = false)) },
            label = { Text("Pages") },
        )
        FilterChip(
            selected = layout.continuousScroll && !layout.visualNovel,
            onClick = { onLayout(layout.copy(continuousScroll = true, vertical = false, visualNovel = false)) },
            label = { Text("Scroll") },
        )
        FilterChip(
            selected = layout.vertical && !layout.visualNovel,
            onClick = { onLayout(layout.copy(vertical = true, continuousScroll = false, visualNovel = false)) },
            label = { Text("Vertical") },
        )
        FilterChip(
            selected = layout.visualNovel,
            onClick = { onLayout(layout.copy(visualNovel = true, continuousScroll = false)) },
            label = { Text("Visual Novel") },
        )
    }
    if (layout.visualNovel && onVnSettings != null) {
        ActionRow("Visual Novel options", if (layout.vertical) "Vertical cards" else "Horizontal cards", Glyph.Layout, onClick = onVnSettings)
    }
    afterModes()
    ActionRow("Font", readerFontLabel(layout.font, language), Glyph.Layout, onClick = onFonts)
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        YeduDropdown(
            label = "Spacing",
            options = ReaderSpacing.entries.map { it.title },
            selected = layout.spacing.title,
            onSelect = { label ->
                val preset = ReaderSpacing.entries.first { it.title == label }
                onLayout(layout.copy(spacing = preset, lineSpacing = preset.lines, paragraphSpacing = preset.paragraphs))
            },
            modifier = Modifier.weight(1f),
        )
        YeduDropdown(
            label = "Margins",
            options = ReaderMargins.entries.map { it.title },
            selected = layout.margins.title,
            onSelect = { label ->
                val preset = ReaderMargins.entries.first { it.title == label }
                onLayout(layout.copy(margins = preset, marginH = preset.horizontal, marginV = preset.vertical))
            },
            modifier = Modifier.weight(1f),
        )
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(if (BuildConfig.EREADER_BUILD) p.base else p.surface)
            .border(1.dp, if (showFineLayout) p.accent else p.border, RoundedCornerShape(12.dp))
            .clickable(role = Role.Button) { showFineLayout = !showFineLayout }
            .padding(horizontal = 14.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                if (showFineLayout) "Hide fine layout sliders" else "Fine-tune spacing, margins & line width",
                style = MaterialTheme.typography.titleSmall,
                color = if (showFineLayout) p.accentText else p.text,
            )
            Text(
                "${"%.2f".format(layout.effectiveLineSpacing)}× line spacing · ${layout.effectiveMarginH} dp margins",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Symbol(
            if (showFineLayout) Glyph.CaretUp else Glyph.CaretDown,
            if (showFineLayout) p.accentText else p.muted,
            16,
        )
    }
    if (showFineLayout) {
        Column(
            Modifier.fillMaxWidth()
                .let { m ->
                    if (BuildConfig.EREADER_BUILD) m.border(1.dp, p.border, RoundedCornerShape(12.dp))
                    else m.background(p.crust, RoundedCornerShape(12.dp))
                }
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            var lineDraft by remember(layout.effectiveLineSpacing) { mutableStateOf(layout.effectiveLineSpacing) }
            NumericSliderHeader(
                label = "Line spacing",
                displayValue = "${"%.2f".format(lineDraft)}×",
                initialInput = "%.2f".format(lineDraft),
                rangeHint = "1.20–2.60×",
                min = 1.2f,
                max = 2.6f,
                step = 0.05f,
                allowDecimal = true,
                small = true,
                onCommit = {
                    lineDraft = it
                    onLayout(layout.copy(lineSpacing = it))
                },
            )
            Slider(
                state = rememberSyncedSliderState(lineDraft, 1.2f..2.6f),
                onValueChange = { lineDraft = (kotlin.math.round(it * 20f) / 20f).coerceIn(1.2f, 2.6f) },
                onValueChangeFinished = { onLayout(layout.copy(lineSpacing = lineDraft)) },
            )

            ReaderSwitch(
                "Use book's paragraph spacing",
                layout.bookDefaultParagraphSpacing,
                { useBook ->
                    onLayout(layout.copy(paragraphSpacing = if (useBook) -1f else layout.spacing.paragraphs))
                },
            )
            if (!layout.bookDefaultParagraphSpacing) {
                var paraDraft by remember(layout.effectiveParagraphSpacing) { mutableStateOf(layout.effectiveParagraphSpacing) }
                NumericSliderHeader(
                    label = "Paragraph spacing",
                    displayValue = "${"%.2f".format(paraDraft)} em",
                    initialInput = "%.2f".format(paraDraft),
                    rangeHint = "0.00–2.00 em",
                    min = 0f,
                    max = 2.0f,
                    step = 0.05f,
                    allowDecimal = true,
                    small = true,
                    onCommit = {
                        paraDraft = it
                        onLayout(layout.copy(paragraphSpacing = it))
                    },
                )
                Slider(
                    state = rememberSyncedSliderState(paraDraft, 0f..2.0f),
                    onValueChange = { paraDraft = (kotlin.math.round(it * 20f) / 20f).coerceIn(0f, 2.0f) },
                    onValueChangeFinished = { onLayout(layout.copy(paragraphSpacing = paraDraft)) },
                )
            }

            var mhDraft by remember(layout.effectiveMarginH) { mutableStateOf(layout.effectiveMarginH.toFloat()) }
            NumericSliderHeader(
                label = "Side margins",
                displayValue = "${mhDraft.toInt()} dp",
                initialInput = "${mhDraft.toInt()}",
                rangeHint = "4–64 dp",
                min = 4f,
                max = 64f,
                step = 1f,
                allowDecimal = false,
                small = true,
                onCommit = {
                    mhDraft = it
                    onLayout(layout.copy(marginH = it.toInt()))
                },
            )
            Slider(
                state = rememberSyncedSliderState(mhDraft, 4f..64f),
                onValueChange = { mhDraft = kotlin.math.round(it).coerceIn(4f, 64f) },
                onValueChangeFinished = { onLayout(layout.copy(marginH = mhDraft.toInt())) },
            )

            var mvDraft by remember(layout.effectiveMarginV) { mutableStateOf(layout.effectiveMarginV.toFloat()) }
            NumericSliderHeader(
                label = "Top & bottom margins",
                displayValue = "${mvDraft.toInt()} dp",
                initialInput = "${mvDraft.toInt()}",
                rangeHint = "4–48 dp",
                min = 4f,
                max = 48f,
                step = 1f,
                allowDecimal = false,
                small = true,
                onCommit = {
                    mvDraft = it
                    onLayout(layout.copy(marginV = it.toInt()))
                },
            )
            Slider(
                state = rememberSyncedSliderState(mvDraft, 4f..48f),
                onValueChange = { mvDraft = kotlin.math.round(it).coerceIn(4f, 48f) },
                onValueChangeFinished = { onLayout(layout.copy(marginV = mvDraft.toInt())) },
            )

            var maxWDraft by remember(layout.effectiveMaxLineWidthDp) {
                mutableStateOf(if (layout.effectiveMaxLineWidthDp == 0) 320f else layout.effectiveMaxLineWidthDp.toFloat())
            }
            val maxWLabel = if (maxWDraft <= 340f) "Auto" else "${maxWDraft.toInt()} dp"
            NumericSliderHeader(
                label = "Maximum line width",
                displayValue = maxWLabel,
                initialInput = if (maxWDraft <= 340f) "0" else "${maxWDraft.toInt()}",
                rangeHint = "0 for Auto, or 360–960 dp",
                min = 0f,
                max = 960f,
                step = 20f,
                allowDecimal = false,
                small = true,
                onCommit = { raw ->
                    val snapped = if (raw <= 340f) 0 else raw.toInt().coerceIn(360, 960)
                    maxWDraft = if (snapped == 0) 320f else snapped.toFloat()
                    onLayout(layout.copy(maxLineWidthDp = snapped))
                },
            )
            Slider(
                state = rememberSyncedSliderState(maxWDraft, 320f..960f),
                onValueChange = { maxWDraft = (kotlin.math.round(it / 20f) * 20f).coerceIn(320f, 960f) },
                onValueChangeFinished = {
                    val v = if (maxWDraft <= 340f) 0 else maxWDraft.toInt()
                    onLayout(layout.copy(maxLineWidthDp = v))
                },
            )
        }
    }
    ReaderSwitch(
        "Two pages on wide screens",
        layout.spread,
        { onLayout(layout.copy(spread = it)) },
        enabled = !layout.vertical && !layout.continuousScroll && !layout.visualNovel,
    )
    ReaderSwitch("Show pronunciation guides", layout.showRuby, { onLayout(layout.copy(showRuby = it)) })
    ReaderSwitch(
        if (language == BookLanguage.Korean) "Bracket and middle-dot spacing" else "Squeeze marks side by side",
        layout.squeezePunct,
        { onLayout(layout.copy(squeezePunct = it)) },
    )
    ReaderSwitch(
        "Space around Latin and digits",
        layout.latinGap,
        { onLayout(layout.copy(latinGap = it)) },
    )
    if (language == BookLanguage.Korean || language == null) {
        Text("Korean line breaks", style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            KoreanLineBreaks.entries.forEach { opt ->
                FilterChip(
                    selected = layout.koBreaks == opt,
                    onClick = { onLayout(layout.copy(koBreaks = opt)) },
                    label = { Text(opt.shortTitle) },
                )
            }
        }
        Text("Korean paragraph indent", style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            KoreanParagraphIndent.entries.forEach { opt ->
                FilterChip(
                    selected = layout.koIndent == opt,
                    onClick = { onLayout(layout.copy(koIndent = opt)) },
                    label = { Text(opt.shortTitle) },
                )
            }
        }
    }
    ReaderSwitch("Tap blank space to show or hide controls", tapToToggle, onTapToToggle)
    if (!BuildConfig.EREADER_BUILD) {
        ActionRow("Page colours", theme.title, Glyph.Layout, onClick = onTheme)
    }
}

@Composable
internal fun ReaderThemePanel(
    selected: ReaderTheme,
    pageColor: String,
    textColor: String,
    sample: String,
    onTheme: (ReaderTheme) -> Unit,
    onColors: (String, String) -> Unit,
    onBack: () -> Unit,
    /** The app's own palette, for Follow app's swatch (the reader may provide its theme's). */
    app: YeduPalette = LocalYedu.current,
    customColors: CustomReaderColors? = null,
    onCustomColors: ((CustomReaderColors) -> Unit)? = null,
) {
    val context = LocalContext.current
    val store = remember(context) { ReaderThemeStore(context) }
    var saved by remember(store) { mutableStateOf(store.all()) }
    var draft by remember(pageColor, textColor, customColors) {
        mutableStateOf(customColors ?: CustomReaderColors.fromPaperInk(pageColor, textColor))
    }
    var themeName by rememberSaveable { mutableStateOf("") }
    var activeGroup by rememberSaveable { mutableStateOf(0) } // 0=Surface & Text, 1=Accents, 2=Word marks
    var editingRole by rememberSaveable { mutableStateOf<String?>(null) }

    SectionHeading("Page colours", "Back", onBack)
    val swatch: @Composable RowScope.(ReaderTheme) -> Unit = { theme ->
        ThemeSwatch(theme, selected == theme, theme.palette(app, draft.page, draft.ink, draft)) { onTheme(theme) }
    }
    ThemeGrid(listOf(ReaderTheme.FollowApp, ReaderTheme.Custom), swatch)
    Text("Light", style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
    ThemeGrid(ReaderTheme.builtIn.filterNot { it.dark }, swatch)
    Text("Dark", style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
    ThemeGrid(ReaderTheme.builtIn.filter { it.dark }, swatch)

    val palette = selected.palette(app, draft.page, draft.ink, draft)
    // Rich multi-role preview showing page, desk, body text, accent link, lookup/read-aloud highlights & 5 word marks.
    Column(
        Modifier.fillMaxWidth().background(palette.crust, RoundedCornerShape(14.dp)).padding(8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Column(
            Modifier.fillMaxWidth().background(palette.base, RoundedCornerShape(10.dp)).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(sample, color = palette.bodyInk, style = MaterialTheme.typography.bodyLarge)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Subtle", color = palette.muted, style = MaterialTheme.typography.labelSmall)
                Text("Link", color = palette.accent, style = MaterialTheme.typography.labelSmall)
                Text(
                    "Lookup", color = palette.text, style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.background(palette.yellow.copy(alpha = 0.35f), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
                )
                Text(
                    "Search", color = palette.text, style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.background(palette.peach.copy(alpha = 0.34f), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
                )
                Text(
                    "Read aloud", color = palette.text, style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.background(palette.teal.copy(alpha = 0.28f), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
                )
            }
            val wordLabels = listOf("Unknown", "New", "Learning", "Young", "Mature")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                wordLabels.forEachIndexed { idx, lbl ->
                    val wc = palette.wordColors.getOrElse(idx) { palette.accent }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Box(Modifier.size(8.dp).background(wc, CircleShape))
                        Text(lbl, color = palette.muted, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
    }

    if (selected == ReaderTheme.Custom) {
        YeduDropdown(
            label = "Copy starting colours from",
            options = ReaderTheme.builtIn.map { it.title },
            selected = "Choose built-in theme…",
            onSelect = { label ->
                ReaderTheme.builtIn.firstOrNull { it.title == label }?.let { base ->
                    draft = CustomReaderColors.fromBuiltIn(base)
                }
            },
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(activeGroup == 0, { activeGroup = 0 }, { Text("Surface & text (7)") })
            FilterChip(activeGroup == 1, { activeGroup = 1 }, { Text("Accents (5)") })
            FilterChip(activeGroup == 2, { activeGroup = 2 }, { Text("Word marks (5)") })
        }
        val roles: List<Triple<String, String, (String) -> CustomReaderColors>> = when (activeGroup) {
            0 -> listOf(
                Triple("Page background", draft.page) { v -> draft.copy(page = v) },
                Triple("Desk / outer margin", draft.desk) { v -> draft.copy(desk = v) },
                Triple("Toolbar & panels", draft.bar) { v -> draft.copy(bar = v) },
                Triple("Body ink", draft.ink) { v -> draft.copy(ink = v) },
                Triple("UI text", draft.text) { v -> draft.copy(text = v) },
                Triple("Secondary / ruby", draft.subtle) { v -> draft.copy(subtle = v) },
                Triple("Muted / borders", draft.muted) { v -> draft.copy(muted = v) },
            )
            1 -> listOf(
                Triple("Accent & links", draft.accent) { v -> draft.copy(accent = v) },
                Triple("Lookup highlight", draft.yellow) { v -> draft.copy(yellow = v) },
                Triple("Read aloud & saved", draft.cyan) { v -> draft.copy(cyan = v) },
                Triple("Warning / red", draft.red) { v -> draft.copy(red = v) },
                Triple("Search match / orange", draft.orange) { v -> draft.copy(orange = v) },
            )
            else -> listOf(
                Triple("Unknown / not in Anki", draft.wordUnseen) { v -> draft.copy(wordUnseen = v) },
                Triple("Anki New", draft.wordNew) { v -> draft.copy(wordNew = v) },
                Triple("Anki Learning", draft.wordLearning) { v -> draft.copy(wordLearning = v) },
                Triple("Anki Young", draft.wordYoung) { v -> draft.copy(wordYoung = v) },
                Triple("Anki Mature", draft.wordMature) { v -> draft.copy(wordMature = v) },
            )
        }
        for ((label, hex, update) in roles) {
            CustomColorRoleRow(
                label = label,
                hex = hex,
                expanded = editingRole == label,
                onToggle = { editingRole = if (editingRole == label) null else label },
                onChange = { draft = update(it) },
            )
        }
        val valid = draft.valid()
        Button(
            enabled = valid,
            onClick = {
                onCustomColors?.invoke(draft)
                onColors(draft.page.trim(), draft.ink.trim())
            },
        ) { Text("Apply colours") }
        AnalysisSearch("Theme name", themeName, { themeName = it })
        val existing = saved.firstOrNull { it.name.equals(themeName.trim(), ignoreCase = true) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(enabled = valid && themeName.isNotBlank(), onClick = {
                saved = store.save(SavedReaderTheme(themeName, draft.page, draft.ink, draft))
                onCustomColors?.invoke(draft)
                onColors(draft.page.trim(), draft.ink.trim())
            }) { Text(if (existing == null) "Save theme" else "Update theme") }
            if (existing != null) {
                TextButton(onClick = {
                    saved = store.remove(existing.name)
                    themeName = ""
                }) { Text("Remove saved theme") }
            }
        }
    }
    if (saved.isNotEmpty()) {
        SectionHeading("Saved themes")
        for (preset in saved) {
            ActionRow(preset.name, "${preset.paper} · ${preset.ink}") {
                themeName = preset.name
                draft = preset.colors
                onCustomColors?.invoke(preset.colors)
                onColors(preset.paper, preset.ink)
            }
        }
    }
}

@Composable
private fun CustomColorRoleRow(
    label: String,
    hex: String,
    expanded: Boolean,
    onToggle: () -> Unit,
    onChange: (String) -> Unit,
) {
    val p = LocalYedu.current
    val parsed = parsePageColor(hex)
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
            .border(1.dp, if (expanded) p.accent else p.border, RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            Modifier.fillMaxWidth().selectable(expanded, role = Role.Button, onClick = onToggle),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Box(
                Modifier.size(22.dp).clip(CircleShape)
                    .background(parsed ?: p.border)
                    .border(1.dp, p.border, CircleShape),
            )
            Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Text(hex.uppercase(), color = if (parsed != null) p.muted else p.red, style = MaterialTheme.typography.labelSmall)
        }
        if (expanded) {
            val rgb = parsed?.toArgb() ?: 0xFF888888.toInt()
            var r = ((rgb ushr 16) and 0xFF).toFloat()
            var g = ((rgb ushr 8) and 0xFF).toFloat()
            var b = (rgb and 0xFF).toFloat()
            fun emit() {
                onChange("#%02x%02x%02x".format(r.toInt().coerceIn(0, 255), g.toInt().coerceIn(0, 255), b.toInt().coerceIn(0, 255)))
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("R", style = MaterialTheme.typography.labelSmall, color = p.muted)
                Slider(state = rememberSyncedSliderState(r, 0f..255f), onValueChange = { r = it; emit() }, modifier = Modifier.weight(1f))
                Text(r.toInt().toString(), style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("G", style = MaterialTheme.typography.labelSmall, color = p.muted)
                Slider(state = rememberSyncedSliderState(g, 0f..255f), onValueChange = { g = it; emit() }, modifier = Modifier.weight(1f))
                Text(g.toInt().toString(), style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("B", style = MaterialTheme.typography.labelSmall, color = p.muted)
                Slider(state = rememberSyncedSliderState(b, 0f..255f), onValueChange = { b = it; emit() }, modifier = Modifier.weight(1f))
                Text(b.toInt().toString(), style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
            AnalysisSearch("Hex (#RRGGBB)", hex, onChange)
        }
    }
}

/** Rows of three equal tiles; a short last row keeps the tile width. */
@Composable
private fun ThemeGrid(themes: List<ReaderTheme>, item: @Composable RowScope.(ReaderTheme) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (row in themes.chunked(3)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (theme in row) item(theme)
                repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

/** A theme's page with its name in its ink, and dots of its link, highlight and read-aloud colours (as on the desktop). */
@Composable
private fun RowScope.ThemeSwatch(
    theme: ReaderTheme,
    selected: Boolean,
    p: YeduPalette,
    onClick: () -> Unit,
) {
    val chrome = LocalYedu.current
    val shape = RoundedCornerShape(10.dp)
    Column(
        Modifier.weight(1f).clip(shape).background(p.base)
            .border(if (selected) 2.dp else 1.dp, if (selected) chrome.accent else chrome.border, shape)
            .selectable(selected, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            theme.title, color = p.text, style = MaterialTheme.typography.labelMedium,
            minLines = 2, maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            for (c in listOf(p.accent, p.yellow, p.teal)) Box(Modifier.size(8.dp).background(c, CircleShape))
        }
    }
}

@Composable
private fun ReaderSwitch(label: String, checked: Boolean, onChange: (Boolean) -> Unit, enabled: Boolean = true) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange)
            .padding(vertical = if (BuildConfig.EREADER_BUILD) 2.dp else 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), color = if (enabled) p.text else p.muted)
        Switch(checked, onCheckedChange = null, enabled = enabled)
    }
}

/**
 * Parse a direct numeric input for a slider, accepting decimal comma or period,
 * clamping to `[min, max]`, and snapping to `step` when `step > 0`.
 */
internal fun parseNumericSliderValue(raw: String, min: Float, max: Float, step: Float = 0f): Float? {
    val cleaned = raw.trim().replace(',', '.')
    val parsed = cleaned.toFloatOrNull() ?: return null
    if (!parsed.isFinite()) return null
    val clamped = parsed.coerceIn(min, max)
    return if (step > 0f) {
        (kotlin.math.round((clamped - min) / step) * step + min).coerceIn(min, max)
    } else {
        clamped
    }
}

@Composable
internal fun NumericSliderHeader(
    label: String,
    displayValue: String,
    initialInput: String,
    rangeHint: String,
    min: Float,
    max: Float,
    step: Float,
    allowDecimal: Boolean,
    small: Boolean = false,
    onCommit: (Float) -> Unit,
) {
    val p = LocalYedu.current
    var editing by rememberSaveable(label) { mutableStateOf(false) }
    var draft by rememberSaveable(label) { mutableStateOf(initialInput) }
    var invalid by remember(label) { mutableStateOf(false) }
    val pillShape = RoundedCornerShape(8.dp)

    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = if (small) MaterialTheme.typography.labelMedium else MaterialTheme.typography.labelLarge,
            color = p.text,
            modifier = Modifier.weight(1f),
        )
        Box(
            Modifier
                .clip(pillShape)
                .background(p.mantle)
                .border(1.dp, p.border.copy(alpha = 0.8f), pillShape)
                .clickable(role = Role.Button) {
                    draft = initialInput
                    invalid = false
                    editing = true
                }
                .padding(horizontal = 10.dp, vertical = 4.dp),
        ) {
            Text(
                displayValue,
                style = MaterialTheme.typography.labelMedium,
                color = p.accentText,
            )
        }
    }

    if (editing) {
        AlertDialog(
            onDismissRequest = { editing = false },
            title = { Text(label) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = draft,
                        onValueChange = {
                            draft = it
                            invalid = false
                        },
                        singleLine = true,
                        label = { Text("Value ($rangeHint)") },
                        isError = invalid,
                        keyboardOptions = KeyboardOptions(
                            keyboardType = if (allowDecimal) KeyboardType.Decimal else KeyboardType.Number,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (invalid) {
                        Text("Enter a number ($rangeHint).", color = p.red, style = MaterialTheme.typography.bodySmall)
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    val parsed = parseNumericSliderValue(draft, min, max, step)
                    if (parsed == null) {
                        invalid = true
                    } else {
                        editing = false
                        onCommit(parsed)
                    }
                }) { Text("Apply") }
            },
            dismissButton = {
                TextButton(onClick = { editing = false }) { Text("Cancel") }
            },
        )
    }
}
