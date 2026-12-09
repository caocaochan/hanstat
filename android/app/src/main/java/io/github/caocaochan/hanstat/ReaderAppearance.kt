package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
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
)

internal val ReaderLayoutSaver = listSaver<ReaderLayout, Any>(
    save = {
        listOf(
            it.fontSize, it.vertical, it.spread, it.showRuby,
            it.font.name, it.spacing.name, it.margins.name, it.continuousScroll,
            it.squeezePunct, it.latinGap, it.koBreaks.name, it.koIndent.name,
        )
    },
    restore = {
        ReaderLayout(
            it[0] as Float, it[1] as Boolean, it[2] as Boolean, it[3] as Boolean,
            ReaderFont.valueOf(it[4] as String), ReaderSpacing.valueOf(it[5] as String), ReaderMargins.valueOf(it[6] as String),
            continuousScroll = it.getOrNull(7) as? Boolean ?: false,
            squeezePunct = it.getOrNull(8) as? Boolean ?: true,
            latinGap = it.getOrNull(9) as? Boolean ?: true,
            koBreaks = (it.getOrNull(10) as? String)?.let { n -> KoreanLineBreaks.entries.firstOrNull { e -> e.name == n } } ?: KoreanLineBreaks.Auto,
            koIndent = (it.getOrNull(11) as? String)?.let { n -> KoreanParagraphIndent.entries.firstOrNull { e -> e.name == n } } ?: KoreanParagraphIndent.None,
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

internal data class ReaderDisplay(
    val layout: ReaderLayout,
    val theme: ReaderTheme = ReaderTheme.FollowApp,
    val paper: String = "#F6EEE3",
    val ink: String = "#302723",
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
        return ReaderDisplay(
            ReaderLayout(
                fontSize = preferences.getFloat("default_font_size", defaults.layout.fontSize).coerceIn(16f, 35f),
                vertical = preferences.getBoolean("default_vertical", defaults.layout.vertical),
                spread = preferences.getBoolean("default_spread", defaults.layout.spread),
                showRuby = preferences.getBoolean("default_ruby", defaults.layout.showRuby),
                font = enumValue("default_font", ReaderFont.entries, defaults.layout.font),
                spacing = enumValue("default_spacing", ReaderSpacing.entries, defaults.layout.spacing),
                margins = enumValue("default_margins", ReaderMargins.entries, defaults.layout.margins),
                continuousScroll = preferences.getBoolean("default_continuous_scroll", defaults.layout.continuousScroll),
                squeezePunct = preferences.getBoolean("default_squeeze_punct", defaults.layout.squeezePunct),
                latinGap = preferences.getBoolean("default_latin_gap", defaults.layout.latinGap),
                koBreaks = enumValue("default_ko_breaks", KoreanLineBreaks.entries, defaults.layout.koBreaks),
                koIndent = enumValue("default_ko_indent", KoreanParagraphIndent.entries, defaults.layout.koIndent),
            ),
            enumValue("default_theme", ReaderTheme.entries, defaults.theme),
            preferences.getString("default_paper", defaults.paper) ?: defaults.paper,
            preferences.getString("default_ink", defaults.ink) ?: defaults.ink,
        )
    }

    fun desktopThemeId(): String? = preferences.getString("default_theme_id", null)

    fun saveDirection(vertical: Boolean, spread: Boolean, continuousScroll: Boolean = false) {
        preferences.edit {
            putBoolean("default_vertical", vertical)
            putBoolean("default_spread", spread)
            putBoolean("default_continuous_scroll", continuousScroll)
        }
    }

    fun saveTypography(font: ReaderFont, fontSize: Float, spacing: ReaderSpacing, margins: ReaderMargins) {
        preferences.edit {
            putString("default_font", font.name)
            putFloat("default_font_size", fontSize.coerceIn(16f, 35f))
            putString("default_spacing", spacing.name)
            putString("default_margins", margins.name)
        }
    }

    fun saveLayout(layout: ReaderLayout) {
        saveDirection(layout.vertical, layout.spread, layout.continuousScroll)
        saveTypography(layout.font, layout.fontSize, layout.spacing, layout.margins)
        preferences.edit {
            putBoolean("default_ruby", layout.showRuby)
            putBoolean("default_squeeze_punct", layout.squeezePunct)
            putBoolean("default_latin_gap", layout.latinGap)
            putString("default_ko_breaks", layout.koBreaks.name)
            putString("default_ko_indent", layout.koIndent.name)
        }
    }

    fun saveTheme(display: ReaderDisplay) {
        val themeId = when (display.theme) {
            ReaderTheme.FollowApp -> null
            // Keep the id of a custom theme received from the desktop, never a built-in's.
            ReaderTheme.Custom -> desktopThemeId()?.takeIf { ReaderTheme.byId(it) == null }
            else -> display.theme.id
        }
        saveTheme(display.theme, display.paper, display.ink, themeId)
    }

    fun saveTheme(theme: ReaderTheme, paper: String, ink: String, desktopThemeId: String?) {
        preferences.edit {
            putString("default_theme", theme.name)
            putString("default_paper", paper)
            putString("default_ink", ink)
            if (desktopThemeId == null) remove("default_theme_id") else putString("default_theme_id", desktopThemeId)
        }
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
        return ReaderDisplay(
            ReaderLayout(
                fontSize = preferences.getFloat("font_size", defaults.layout.fontSize).coerceIn(16f, 35f),
                vertical = preferences.getBoolean("vertical", defaultVertical),
                spread = preferences.getBoolean("spread", defaults.layout.spread),
                showRuby = preferences.getBoolean("ruby", defaults.layout.showRuby),
                font = enumValue("font", ReaderFont.entries, defaults.layout.font),
                spacing = enumValue("spacing", ReaderSpacing.entries, defaults.layout.spacing),
                margins = enumValue("margins", ReaderMargins.entries, defaults.layout.margins),
                continuousScroll = preferences.getBoolean("continuous_scroll", defaults.layout.continuousScroll),
                squeezePunct = preferences.getBoolean("squeeze_punct", defaults.layout.squeezePunct),
                latinGap = preferences.getBoolean("latin_gap", defaults.layout.latinGap),
                koBreaks = enumValue("ko_breaks", KoreanLineBreaks.entries, defaults.layout.koBreaks),
                koIndent = enumValue("ko_indent", KoreanParagraphIndent.entries, defaults.layout.koIndent),
            ),
            enumValue("theme", ReaderTheme.entries, defaults.theme),
            preferences.getString("paper", defaults.paper) ?: defaults.paper,
            preferences.getString("ink", defaults.ink) ?: defaults.ink,
        )
    }

    fun applyDirection(vertical: Boolean, spread: Boolean, continuousScroll: Boolean = false) {
        preferences.edit {
            putBoolean("vertical", vertical)
            putBoolean("spread", spread)
            putBoolean("continuous_scroll", continuousScroll)
        }
    }

    fun applyTypography(font: ReaderFont, fontSize: Float, spacing: ReaderSpacing, margins: ReaderMargins) {
        preferences.edit {
            putString("font", font.name)
            putFloat("font_size", fontSize.coerceIn(16f, 35f))
            putString("spacing", spacing.name)
            putString("margins", margins.name)
        }
    }

    fun applyTheme(theme: ReaderTheme, paper: String, ink: String) {
        preferences.edit {
            putString("theme", theme.name)
            putString("paper", paper)
            putString("ink", ink)
        }
    }

    fun save(display: ReaderDisplay) {
        preferences.edit {
            putFloat("font_size", display.layout.fontSize)
            putBoolean("vertical", display.layout.vertical)
            putBoolean("spread", display.layout.spread)
            putBoolean("continuous_scroll", display.layout.continuousScroll)
            putBoolean("ruby", display.layout.showRuby)
            putString("font", display.layout.font.name)
            putString("spacing", display.layout.spacing.name)
            putString("margins", display.layout.margins.name)
            putBoolean("squeeze_punct", display.layout.squeezePunct)
            putBoolean("latin_gap", display.layout.latinGap)
            putString("ko_breaks", display.layout.koBreaks.name)
            putString("ko_indent", display.layout.koIndent.name)
            putString("theme", display.theme.name)
            putString("paper", display.paper)
            putString("ink", display.ink)
        }
        globalDefaults.saveLayout(display.layout)
        globalDefaults.saveTheme(display)
    }
}

internal fun ReaderTheme.palette(
    app: YeduPalette,
    custom: String = "#F6EEE3",
    ink: String = "#302723",
): YeduPalette {
    colors?.let { c ->
        // Desktop roles onto the reader's: secondary text (ruby, muted lines) is `subtle`,
        // rules and the chapter-end buttons `muted`, saved passages and the sentence read
        // aloud `cyan` (the desktop's read-aloud colour), word marks the theme's own.
        return app.copy(
            dark = dark, base = c.page, mantle = c.page, crust = c.desk, surface = c.bar,
            border = c.muted, text = c.ink, muted = c.subtle, accent = c.accent,
            teal = c.cyan, mauve = c.cyan, red = c.red, peach = c.orange, yellow = c.yellow,
            green = c.words[4], words = c.words, onAccent = if (dark) c.desk else c.page,
        )
    }
    return when (this) {
        ReaderTheme.Custom -> {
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

internal data class SavedReaderTheme(val name: String, val paper: String, val ink: String)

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
                val theme = SavedReaderTheme(row.optString("name"), row.optString("paper"), row.optString("ink"))
                if (theme.name.isNotBlank() && parsePageColor(theme.paper) != null && parsePageColor(theme.ink) != null) {
                    add(theme)
                }
            }
        }
    }

    fun save(theme: SavedReaderTheme): List<SavedReaderTheme> = synchronized(ReaderThemeStore::class.java) {
        val themes = all().toMutableList()
        val clean = SavedReaderTheme(theme.name.trim(), theme.paper.trim(), theme.ink.trim())
        if (clean.name.isEmpty() || parsePageColor(clean.paper) == null || parsePageColor(clean.ink) == null) {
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
            rows.put(JSONObject().put("name", theme.name).put("paper", theme.paper).put("ink", theme.ink))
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
) {
    SectionHeading(title)
    val size = remember { SliderState(layout.fontSize, steps = 18, trackRange = 16f..35f) }
    Text("Text size · ${size.value.toInt()}", style = MaterialTheme.typography.labelLarge)
    Slider(
        state = size,
        onValueChange = { size.value = it },
        onValueChangeFinished = { onLayout(layout.copy(fontSize = size.value)) },
    )
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        // One three-way choice: vertical text is paged, scrolling is horizontal only.
        FilterChip(!layout.continuousScroll && !layout.vertical, { onLayout(layout.copy(continuousScroll = false, vertical = false)) }, { Text("Pages") })
        FilterChip(layout.continuousScroll, { onLayout(layout.copy(continuousScroll = true, vertical = false)) }, { Text("Scroll") })
        FilterChip(layout.vertical, { onLayout(layout.copy(vertical = true, continuousScroll = false)) }, { Text("Vertical") })
    }
    ActionRow("Font", readerFontLabel(layout.font, language), Glyph.Layout, onClick = onFonts)
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        YeduDropdown(
            label = "Spacing",
            options = ReaderSpacing.entries.map { it.title },
            selected = layout.spacing.title,
            onSelect = { label -> onLayout(layout.copy(spacing = ReaderSpacing.entries.first { it.title == label })) },
            modifier = Modifier.weight(1f),
        )
        YeduDropdown(
            label = "Margins",
            options = ReaderMargins.entries.map { it.title },
            selected = layout.margins.title,
            onSelect = { label -> onLayout(layout.copy(margins = ReaderMargins.entries.first { it.title == label })) },
            modifier = Modifier.weight(1f),
        )
    }
    ReaderSwitch(
        "Two pages on wide screens",
        layout.spread,
        { onLayout(layout.copy(spread = it)) },
        enabled = !layout.vertical && !layout.continuousScroll,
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
    ActionRow("Page colours", theme.title, Glyph.Layout, onClick = onTheme)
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
) {
    val context = LocalContext.current
    val store = remember(context) { ReaderThemeStore(context) }
    var saved by remember(store) { mutableStateOf(store.all()) }
    var paper by rememberSaveable { mutableStateOf(pageColor) }
    var ink by rememberSaveable { mutableStateOf(textColor) }
    var themeName by rememberSaveable { mutableStateOf("") }
    SectionHeading("Page colours", "Back", onBack)
    val swatch: @Composable RowScope.(ReaderTheme) -> Unit = { theme ->
        ThemeSwatch(theme, selected == theme, theme.palette(app, paper, ink)) { onTheme(theme) }
    }
    ThemeGrid(listOf(ReaderTheme.FollowApp, ReaderTheme.Custom), swatch)
    Text("Light", style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
    ThemeGrid(ReaderTheme.builtIn.filterNot { it.dark }, swatch)
    Text("Dark", style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
    ThemeGrid(ReaderTheme.builtIn.filter { it.dark }, swatch)
    val palette = selected.palette(app, paper, ink)
    Column(Modifier.fillMaxWidth().background(palette.base, RoundedCornerShape(12.dp)).padding(18.dp)) {
        Text(sample, color = palette.text, style = MaterialTheme.typography.bodyLarge)
    }
    if (selected == ReaderTheme.Custom) {
        AnalysisSearch("Paper color (#RRGGBB)", paper, { paper = it })
        AnalysisSearch("Text color (#RRGGBB)", ink, { ink = it })
        val valid = parsePageColor(paper) != null && parsePageColor(ink) != null
        Button(
            enabled = valid,
            onClick = { onColors(paper.trim(), ink.trim()) },
        ) { Text("Apply colours") }
        AnalysisSearch("Theme name", themeName, { themeName = it })
        val existing = saved.firstOrNull { it.name.equals(themeName.trim(), ignoreCase = true) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(enabled = valid && themeName.isNotBlank(), onClick = {
                saved = store.save(SavedReaderTheme(themeName, paper, ink))
                onColors(paper.trim(), ink.trim())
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
                paper = preset.paper
                ink = preset.ink
                onColors(preset.paper, preset.ink)
            }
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
            .padding(vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), color = if (enabled) p.text else p.muted)
        Switch(checked, onCheckedChange = null, enabled = enabled)
    }
}
