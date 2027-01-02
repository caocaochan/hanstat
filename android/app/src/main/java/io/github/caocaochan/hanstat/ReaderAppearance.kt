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
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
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

internal enum class JapaneseFuriganaMode(val prefValue: String, val title: String, val shortTitle: String) {
    UnknownOnly("unknown", "Unknown words", "Unknown"),
    AllKanji("all", "All kanji", "All kanji"),
    Off("off", "Off", "Off"),
    ;
    companion object {
        fun fromPref(raw: String?): JapaneseFuriganaMode = when (raw?.trim()?.lowercase()) {
            "all", "all_kanji" -> AllKanji
            "off", "none" -> Off
            else -> UnknownOnly
        }
    }
}

internal enum class LatinHyphenationMode(val code: Int, val title: String) {
    Auto(0, "Auto"),
    Manual(1, "Manual"),
    Off(2, "Off"),
    ;
    companion object {
        fun fromCode(code: Int): LatinHyphenationMode =
            entries.firstOrNull { it.code == code } ?: Auto
    }
}

/** The text sizes of the reader, the same on every platform (`TEXT_SIZES` in crates/sync). */
internal val ReaderTextSizes = 8f..96f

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
    /** Generated Japanese furigana mode (synced via `"ja_furigana"`). */
    val furiganaMode: JapaneseFuriganaMode = JapaneseFuriganaMode.UnknownOnly,
    /** Latin hyphenation mode (`0=Auto`, `1=Manual`, `2=Off`). */
    val latinHyphenation: LatinHyphenationMode = LatinHyphenationMode.Auto,
    /** Optical margin alignment / hanging punctuation for Latin books. */
    val latinOpticalMargins: Boolean = true,
    /** Force 2-page spread even below the 720 dp automatic threshold. */
    val forceSpread: Boolean = false,
    /** Suppress positive first-line paragraph indents across all scripts. */
    val noParagraphIndent: Boolean = false,
    /** E-reader bold text enhancement (0..30; 0 = off). */
    val boldEnhancement: Int = 0,
) {
    val effectiveLineSpacing: Float get() = lineSpacing.coerceIn(1.2f, 2.6f)
    val bookDefaultParagraphSpacing: Boolean get() = paragraphSpacing < 0f
    val effectiveParagraphSpacing: Float get() = if (paragraphSpacing < 0f) 0f else paragraphSpacing.coerceIn(0f, 2.0f)
    val effectiveMarginH: Int get() = marginH.coerceIn(4, 64)
    val effectiveMarginV: Int get() = marginV.coerceIn(4, 48)
    val effectiveMaxLineWidthDp: Int get() = if (maxLineWidthDp <= 0) 0 else maxLineWidthDp.coerceIn(360, 960)
    val effectiveBoldEnhancement: Int get() = boldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
}

internal val ReaderLayoutSaver = listSaver<ReaderLayout, Any>(
    save = {
        listOf(
            it.fontSize, it.vertical, it.spread, it.showRuby,
            it.font.name, it.spacing.name, it.margins.name, it.continuousScroll,
            it.squeezePunct, it.latinGap, it.koBreaks.name, it.koIndent.name,
            it.lineSpacing, it.paragraphSpacing, it.marginH, it.marginV, it.maxLineWidthDp,
            it.visualNovel, it.furiganaMode.name, it.latinHyphenation.code,
            it.latinOpticalMargins, it.forceSpread, it.noParagraphIndent,
            it.boldEnhancement,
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
            furiganaMode = (it.getOrNull(18) as? String)?.let { n -> JapaneseFuriganaMode.entries.firstOrNull { e -> e.name == n } } ?: JapaneseFuriganaMode.UnknownOnly,
            latinHyphenation = LatinHyphenationMode.fromCode(it.getOrNull(19) as? Int ?: 0),
            latinOpticalMargins = it.getOrNull(20) as? Boolean ?: true,
            forceSpread = it.getOrNull(21) as? Boolean ?: false,
            noParagraphIndent = it.getOrNull(22) as? Boolean ?: false,
            boldEnhancement = (it.getOrNull(23) as? Int ?: 0).coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX),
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
) {
    FollowApp("Follow app"),
    SolarizedLight("Solarized Light", "solarized-light", false),
    Ecru("Ecru", "ecru", false),
    Paper("Paper", "paper", false),
    CatppuccinLatte("Catppuccin Latte", "catppuccin-latte", false),
    RosePineDawn("Rosé Pine Dawn", "rose-pine-dawn", false),
    GruvboxLight("Gruvbox Light", "gruvbox-light", false),
    YeduDay("Yedu Day", "yedu-day", false),
    MatchaLinen("Matcha Linen", "matcha-linen", false),
    ApricotTea("Apricot Tea", "apricot-tea", false),
    YeduNight("Yedu Night", "yedu-night", true),
    DarkPaper("Paper (dark)", "paper-dark", true),
    SolarizedDark("Solarized Dark", "solarized-dark", true),
    CatppuccinFrappe("Catppuccin Frappé", "catppuccin-frappe", true),
    CatppuccinMacchiato("Catppuccin Macchiato", "catppuccin-macchiato", true),
    CatppuccinMocha("Catppuccin Mocha", "catppuccin-mocha", true),
    RosePine("Rosé Pine", "rose-pine", true),
    RosePineMoon("Rosé Pine Moon", "rose-pine-moon", true),
    GruvboxDark("Gruvbox Dark", "gruvbox-dark", true),
    Nord("Nord", "nord", true),
    TokyoNight("Tokyo Night", "tokyo-night", true),
    Black("Black", "black", true),
    Custom("Custom");

    /** The shared theme's colours from `hanstat_reading_core::theme`; null for Follow app and Custom. */
    val colors: ReaderColors? by lazy {
        val themeId = id ?: return@lazy null
        sharedColorsById[themeId]
    }

    companion object {
        private val sharedColorsById: Map<String, ReaderColors> by lazy {
            io.github.caocaochan.hanstat.readerbridge.themeBuiltInList().associate { t ->
                t.id to ReaderColors(
                    t.colors.map { it.toInt() }.toIntArray(),
                    t.words.map { it.toInt() }.toIntArray(),
                )
            }
        }

        val builtIn: List<ReaderTheme> get() = entries.filter { it.id != null }

        /** The built-in theme the desktop saves as [id] (including legacy `"oled-black"`), if Android has it. */
        fun byId(id: String): ReaderTheme? {
            val resolved = if (id == "oled-black") "black" else id
            return entries.firstOrNull { it.id == resolved }
        }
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
        val isDark = io.github.caocaochan.hanstat.readerbridge.themeIsDarkSurface(pageC.toArgb().toUInt())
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
 * Shared EPUB dark-mode contrast flipping (`hanstat_reading_core::theme`):
 * on dark themes, dark book text colours flip HSL lightness so they stay readable, and light
 * book backgrounds turn dark.
 */
internal object BookColors {
    fun luminance(argb: Int): Float =
        io.github.caocaochan.hanstat.readerbridge.themeLuminance(argb.toUInt())

    fun contrast(a: Int, b: Int): Float =
        io.github.caocaochan.hanstat.readerbridge.themeContrast(a.toUInt(), b.toUInt())

    fun flip(argb: Int): Int =
        io.github.caocaochan.hanstat.readerbridge.themeFlipArgb(argb.toUInt()).toInt()

    fun bookText(argb: Int, pageArgb: Int, dark: Boolean): Int =
        io.github.caocaochan.hanstat.readerbridge.themeBookTextArgb(argb.toUInt(), pageArgb.toUInt(), dark).toInt()

    fun bookFill(argb: Int, dark: Boolean): Int =
        io.github.caocaochan.hanstat.readerbridge.themeBookFillArgb(argb.toUInt(), dark).toInt()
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
        val boldEnhancement = if (preferences.contains("default_bold_enhancement")) {
            preferences.getInt("default_bold_enhancement", 0).coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        } else if (BuildConfig.EREADER_BUILD) {
            EInkSettingsStore(appContext).load().boldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        } else {
            0
        }
        val paper = preferences.getString("default_paper", defaults.paper) ?: defaults.paper
        val ink = preferences.getString("default_ink", defaults.ink) ?: defaults.ink
        val customColors = preferences.getString("default_custom_colors", null)?.let { raw ->
            runCatching { CustomReaderColors.fromJson(JSONObject(raw)) }.getOrNull()
        }
        return ReaderDisplay(
            ReaderLayout(
                fontSize = preferences.getFloat("default_font_size", defaults.layout.fontSize).coerceIn(ReaderTextSizes),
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
                furiganaMode = JapaneseFuriganaMode.fromPref(preferences.getString("ja_furigana", null)),
                latinHyphenation = LatinHyphenationMode.fromCode(
                    if (preferences.contains("default_latin_hyphenation_mode")) {
                        preferences.getInt("default_latin_hyphenation_mode", 0)
                    } else if (preferences.getBoolean("default_latin_hyphenation", true)) 0 else 2
                ),
                latinOpticalMargins = preferences.getBoolean("default_latin_optical_margins", true),
                forceSpread = preferences.getBoolean("default_force_spread", false),
                noParagraphIndent = preferences.getBoolean("default_no_paragraph_indent", false),
                boldEnhancement = boldEnhancement,
            ),
            enumValue("default_theme", ReaderTheme.entries, defaults.theme),
            paper,
            ink,
            customColors,
        )
    }

    private val appContext = context.applicationContext
    private val syncTsPrefs = appContext.getSharedPreferences("sync_settings_ts", Context.MODE_PRIVATE)

    private fun localFormKey(): String =
        if (BuildConfig.EREADER_BUILD) "layout:ereader" else "layout:mobile"

    private fun touchSyncTs(vararg keys: String) {
        if (keys.isEmpty()) return
        val now = System.currentTimeMillis()
        syncTsPrefs.edit {
            for (key in keys) {
                putLong(key, maxOf(now, syncTsPrefs.getLong(key, 0L) + 1L))
            }
        }
        SyncHooks.notifyLocalChange()
    }

    fun desktopThemeId(): String? = preferences.getString("default_theme_id", null)

    fun saveDirection(
        vertical: Boolean,
        spread: Boolean,
        continuousScroll: Boolean = false,
        recordSyncTs: Boolean = true,
    ) {
        val prev = if (recordSyncTs) get().layout else null
        preferences.edit {
            putBoolean("default_vertical", vertical)
            putBoolean("default_spread", spread)
            putBoolean("default_continuous_scroll", continuousScroll)
        }
        if (recordSyncTs && (prev == null || prev.vertical != vertical || prev.spread != spread || prev.continuousScroll != continuousScroll)) {
            touchSyncTs("direction", localFormKey())
        }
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
        val prev = if (recordSyncTs) get().layout else null
        val clampedSize = fontSize.coerceIn(ReaderTextSizes)
        val clampedLine = lineSpacing.coerceIn(1.2f, 2.6f)
        val clampedPara = if (paragraphSpacing < 0f) -1f else paragraphSpacing.coerceIn(0f, 2.0f)
        val clampedMarginH = marginH.coerceIn(4, 64)
        val clampedMarginV = marginV.coerceIn(4, 48)
        preferences.edit {
            putString("default_font", font.name)
            putFloat("default_font_size", clampedSize)
            putString("default_spacing", spacing.name)
            putString("default_margins", margins.name)
            putFloat("default_line_spacing", clampedLine)
            putFloat("default_paragraph_spacing", clampedPara)
            putInt("default_margin_h", clampedMarginH)
            putInt("default_margin_v", clampedMarginV)
        }
        val changed = prev == null ||
            prev.font != font ||
            kotlin.math.abs(prev.fontSize - clampedSize) > 0.01f ||
            prev.spacing != spacing ||
            prev.margins != margins ||
            kotlin.math.abs(prev.effectiveLineSpacing - clampedLine) > 0.005f ||
            (prev.bookDefaultParagraphSpacing != (clampedPara < 0f)) ||
            (clampedPara >= 0f && kotlin.math.abs(prev.effectiveParagraphSpacing - clampedPara) > 0.005f) ||
            prev.effectiveMarginH != clampedMarginH ||
            prev.effectiveMarginV != clampedMarginV
        if (recordSyncTs && changed) {
            touchSyncTs("typography", localFormKey())
        }
    }

    fun saveLayout(layout: ReaderLayout) {
        val prev = get().layout
        saveDirection(layout.vertical, layout.spread, layout.continuousScroll, recordSyncTs = false)
        saveTypography(
            layout.font, layout.fontSize, layout.spacing, layout.margins,
            layout.lineSpacing, layout.paragraphSpacing, layout.marginH, layout.marginV,
            recordSyncTs = false,
        )
        preferences.edit {
            putBoolean("default_ruby", layout.showRuby)
            putBoolean("default_squeeze_punct", layout.squeezePunct)
            putBoolean("default_latin_gap", layout.latinGap)
            putString("default_ko_breaks", layout.koBreaks.name)
            putString("default_ko_indent", layout.koIndent.name)
            putInt("default_max_line_width", layout.effectiveMaxLineWidthDp)
            putBoolean("default_visual_novel", layout.visualNovel)
            putString("ja_furigana", layout.furiganaMode.prefValue)
            putInt("default_latin_hyphenation_mode", layout.latinHyphenation.code)
            putBoolean("default_latin_hyphenation", layout.latinHyphenation != LatinHyphenationMode.Off)
            putBoolean("default_latin_optical_margins", layout.latinOpticalMargins)
            putBoolean("default_force_spread", layout.forceSpread)
            putBoolean("default_no_paragraph_indent", layout.noParagraphIndent)
            putInt("default_bold_enhancement", layout.effectiveBoldEnhancement)
        }
        val dirChanged = prev.vertical != layout.vertical ||
            prev.spread != layout.spread ||
            prev.continuousScroll != layout.continuousScroll
        val typoChanged = prev.font != layout.font ||
            kotlin.math.abs(prev.fontSize - layout.fontSize.coerceIn(ReaderTextSizes)) > 0.01f ||
            prev.spacing != layout.spacing ||
            prev.margins != layout.margins ||
            kotlin.math.abs(prev.effectiveLineSpacing - layout.effectiveLineSpacing) > 0.005f ||
            prev.bookDefaultParagraphSpacing != layout.bookDefaultParagraphSpacing ||
            (!layout.bookDefaultParagraphSpacing && kotlin.math.abs(prev.effectiveParagraphSpacing - layout.effectiveParagraphSpacing) > 0.005f) ||
            prev.effectiveMarginH != layout.effectiveMarginH ||
            prev.effectiveMarginV != layout.effectiveMarginV
        val learningChanged = prev.showRuby != layout.showRuby ||
            prev.squeezePunct != layout.squeezePunct ||
            prev.latinGap != layout.latinGap ||
            prev.koBreaks != layout.koBreaks ||
            prev.koIndent != layout.koIndent ||
            prev.furiganaMode != layout.furiganaMode ||
            prev.latinHyphenation != layout.latinHyphenation ||
            prev.latinOpticalMargins != layout.latinOpticalMargins ||
            prev.noParagraphIndent != layout.noParagraphIndent
        val keys = buildList {
            if (dirChanged) add("direction")
            if (typoChanged) add("typography")
            if (dirChanged || typoChanged) add(localFormKey())
            if (learningChanged) add("reader_prefs")
        }
        if (keys.isNotEmpty()) touchSyncTs(*keys.toTypedArray())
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
        val prev = if (recordSyncTs) get() else null
        val prevId = if (recordSyncTs) desktopThemeId() else null
        preferences.edit {
            putString("default_theme", theme.name)
            putString("default_paper", paper)
            putString("default_ink", ink)
            if (desktopThemeId == null) remove("default_theme_id") else putString("default_theme_id", desktopThemeId)
            if (customColors == null) remove("default_custom_colors") else putString("default_custom_colors", customColors.toJson().toString())
        }
        val changed = prev == null ||
            prev.theme != theme ||
            !prev.paper.equals(paper, ignoreCase = true) ||
            !prev.ink.equals(ink, ignoreCase = true) ||
            prevId != desktopThemeId ||
            prev.customColors != customColors
        if (recordSyncTs && changed) touchSyncTs("theme")
    }
}

/** The reading appearance of a book whose file was replaced. */
internal fun rekeyReaderDisplay(context: Context, oldId: String, newId: String) {
    val from = context.getSharedPreferences("reader_display_$oldId", Context.MODE_PRIVATE)
    val to = context.getSharedPreferences("reader_display_$newId", Context.MODE_PRIVATE)
    if (to.all.isEmpty() && from.all.isNotEmpty()) to.edit(commit = true) {
        for ((key, value) in from.all) when (value) {
            is Boolean -> putBoolean(key, value)
            is Float -> putFloat(key, value)
            is Int -> putInt(key, value)
            is Long -> putLong(key, value)
            is String -> putString(key, value)
        }
    }
    context.deleteSharedPreferences("reader_display_$oldId")
}

/** Reading appearance belongs to a book even when its encoding is changed. */
internal class ReaderDisplayStore(context: Context, id: String) {
    private val appContext = context.applicationContext
    private val bookId = id
    private val preferences = context.getSharedPreferences("reader_display_$id", Context.MODE_PRIVATE)
    private val globalDefaults = ReaderDefaultsStore(context)
    private val presets = ReaderPresetStore(context)

    /**
     * The preset this book's settings come from: the one pinned to it, else the one last applied to it. A book
     * that was never changed follows the defaults, and so their preset. It may have been deleted since.
     */
    fun presetId(): String? = presets.bookPresetId(bookId)
        ?: preferences.getString("preset_id", null)
        ?: if (preferences.contains("font_size")) null else presets.activePresetId()

    /** After [display] of this book was saved as the new preset [id]. A preset pinned to the book stays. */
    fun adoptPreset(id: String, display: ReaderDisplay) {
        if (presets.bookPresetId(bookId) != null) return
        preferences.edit { putString("preset_id", id) }
        save(display)
    }

    fun get(defaultVertical: Boolean): ReaderDisplay {
        val base = globalDefaults.get()
        val defaults = base.copy(layout = base.layout.copy(vertical = defaultVertical))
        val boundPreset = presets.bookPreset(bookId)
        if (boundPreset != null) {
            return applyPresetToAndroidDisplay(appContext, boundPreset, defaults, applyFonts = false).first
        }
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
                fontSize = preferences.getFloat("font_size", defaults.layout.fontSize).coerceIn(ReaderTextSizes),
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
                furiganaMode = defaults.layout.furiganaMode,
                latinHyphenation = LatinHyphenationMode.fromCode(
                    preferences.getInt("latin_hyphenation_mode", defaults.layout.latinHyphenation.code)
                ),
                latinOpticalMargins = preferences.getBoolean("latin_optical_margins", defaults.layout.latinOpticalMargins),
                forceSpread = preferences.getBoolean("force_spread", defaults.layout.forceSpread),
                noParagraphIndent = preferences.getBoolean("no_paragraph_indent", defaults.layout.noParagraphIndent),
                boldEnhancement = preferences.getInt("bold_enhancement", defaults.layout.effectiveBoldEnhancement)
                    .coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX),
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
            putFloat("font_size", fontSize.coerceIn(ReaderTextSizes))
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
        val preset = presetId()
        preferences.edit {
            if (preset == null) remove("preset_id") else putString("preset_id", preset)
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
            putInt("latin_hyphenation_mode", display.layout.latinHyphenation.code)
            putBoolean("latin_optical_margins", display.layout.latinOpticalMargins)
            putBoolean("force_spread", display.layout.forceSpread)
            putBoolean("no_paragraph_indent", display.layout.noParagraphIndent)
            putInt("bold_enhancement", display.layout.effectiveBoldEnhancement)
            putString("theme", display.theme.name)
            putString("paper", display.paper)
            putString("ink", display.ink)
            if (display.customColors == null) remove("custom_colors") else putString("custom_colors", display.customColors.toJson().toString())
        }
        // When a per-book preset is assigned to this book, tweaks stay scoped to this book
        // (and trigger Modified -> Update / Save new) instead of clobbering global defaults.
        if (presets.bookPresetId(bookId) == null) {
            globalDefaults.saveLayout(display.layout)
            globalDefaults.saveTheme(display)
            // The defaults are this book's settings now, so they come from its preset too.
            if (presets.activePresetId() != preset) presets.setActivePresetId(preset)
        }
    }

    fun clearPerBookOverrides() {
        preferences.edit { clear() }
    }
}

internal fun ReaderTheme.palette(
    app: YeduPalette,
    custom: String = "#F6EEE3",
    ink: String = "#302723",
    customColors: CustomReaderColors? = null,
): YeduPalette {
    val palette = if (this == ReaderTheme.FollowApp) app else yeduPalette
    if (palette != null) {
        return if (palette.family == ThemeFamily.Yedu) palette.copy(base = palette.mantle) else palette
    }
    // Independent reader themes must not inherit the app's primary ink or gradient.
    val fallback = if (app.family != ThemeFamily.Yedu) app else if (app.dark) Mocha else Latte
    colors?.let { c ->
        // Desktop roles onto the reader's: secondary text (ruby, muted lines) is `subtle`,
        // rules and the chapter-end buttons `muted`, saved passages and the sentence read
        // aloud `cyan` (the desktop's read-aloud colour), word marks the theme's own.
        return fallback.copy(
            dark = dark, base = c.page, mantle = c.page, crust = c.desk, surface = c.bar,
            border = c.muted, text = c.text, ink = c.ink, muted = c.subtle, accent = c.accent,
            teal = c.cyan, mauve = c.cyan, red = c.red, peach = c.orange, yellow = c.yellow,
            green = c.words[4], words = c.words, onAccent = if (dark) c.desk else c.page,
        )
    }
    return when (this) {
        ReaderTheme.Custom -> {
            if (customColors != null) return customColors.toPalette(fallback)
            val paper = parsePageColor(custom) ?: fallback.base
            val text = parsePageColor(ink) ?: fallback.text
            fallback.copy(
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
    private val syncMetaPrefs = context.applicationContext.getSharedPreferences("custom_themes_sync_meta", Context.MODE_PRIVATE)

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

    /** What other devices call the custom theme [name]. */
    fun syncId(name: String): String =
        syncMetaPrefs.getString("id:$name", null)?.takeIf { it.isNotBlank() }
            ?: "android-${name.lowercase().replace(Regex("[^a-z0-9]+"), "-")}"

    /** [PopupSettings.popupThemeId] as other devices know it. */
    fun popupThemeToSync(id: String): String = when {
        id.isBlank() -> "pages"
        id.startsWith("saved:") -> syncId(id.removePrefix("saved:"))
        else -> id
    }

    /** The [PopupSettings.popupThemeId] for one from another device; an unknown one stays as it is. */
    fun popupThemeFromSync(id: String): String = when {
        id.isBlank() || id == "pages" || id == "same" -> ""
        id.startsWith("saved:") || ReaderTheme.byId(id) != null -> id
        else -> all().firstOrNull { syncId(it.name) == id }?.let { "saved:${it.name}" } ?: id
    }

    fun save(theme: SavedReaderTheme, recordSyncMeta: Boolean = true): List<SavedReaderTheme> = synchronized(ReaderThemeStore::class.java) {
        val themes = all().toMutableList()
        val paperHex = theme.paper.trim()
        val inkHex = theme.ink.trim()
        if (theme.name.trim().isEmpty() || parsePageColor(paperHex) == null || parsePageColor(inkHex) == null || !theme.colors.valid()) {
            return@synchronized themes
        }
        val clean = SavedReaderTheme(
            name = theme.name.trim(),
            paper = paperHex,
            ink = inkHex,
            colors = theme.colors,
        )
        val at = themes.indexOfFirst { it.name.equals(clean.name, ignoreCase = true) }
        if (at == -1) themes.add(clean) else themes[at] = clean
        if (recordSyncMeta) {
            val sid = syncId(clean.name)
            val deleted = runCatching { JSONObject(syncMetaPrefs.getString("deleted", "{}") ?: "{}") }.getOrDefault(JSONObject())
            deleted.remove(sid)
            syncMetaPrefs.edit {
                putString("id:${clean.name}", sid)
                putLong("ts:$sid", System.currentTimeMillis())
                putString("deleted", deleted.toString())
            }
        }
        store(themes)
    }

    fun remove(name: String, recordSyncMeta: Boolean = true): List<SavedReaderTheme> = synchronized(ReaderThemeStore::class.java) {
        if (recordSyncMeta) {
            val sid = syncId(name)
            val deleted = runCatching { JSONObject(syncMetaPrefs.getString("deleted", "{}") ?: "{}") }.getOrDefault(JSONObject())
            deleted.put(sid, System.currentTimeMillis())
            syncMetaPrefs.edit { putString("deleted", deleted.toString()) }
        }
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
    /** E-reader edition: the row that opens the marking of words. */
    einkMarking: @Composable () -> Unit = {},
    /** Presets strip (Standard) or Presets tab content (E-Reader). */
    presets: (@Composable () -> Unit)? = null,
) {
    if (BuildConfig.EREADER_BUILD) {
        EInkAppearanceTabs(layout, onLayout, language, onFonts, onVnSettings, afterModes, einkMarking, presets)
        return
    }
    val p = LocalYedu.current
    SectionHeading(title)
    presets?.invoke()
    var showFineLayout by rememberSaveable { mutableStateOf(false) }
    val size = remember(layout.fontSize) { SliderState(layout.fontSize, steps = 87, trackRange = ReaderTextSizes) }
    NumericSliderHeader(
        label = "Text size",
        displayValue = "${size.value.toInt()}",
        initialInput = "${size.value.toInt()}",
        rangeHint = "8–96 sp",
        min = ReaderTextSizes.start,
        max = ReaderTextSizes.endInclusive,
        step = 1f,
        allowDecimal = false,
        onCommit = { onLayout(layout.copy(fontSize = it)) },
    )
    YeduSlider(
        state = size,
        onValueChange = { size.value = it },
        onValueChangeFinished = { onLayout(layout.copy(fontSize = size.value)) },
    )
    // First-class reading modes: Pages, Scroll, Vertical, Visual Novel.
    val activeMode = when {
        layout.visualNovel -> 3
        layout.vertical -> 2
        layout.continuousScroll -> 1
        else -> 0
    }
    YeduSegmentedControl(
        options = listOf(0, 1, 2, 3),
        selectedOption = activeMode,
        label = {
            when (it) {
                0 -> "Pages"
                1 -> "Scroll"
                2 -> "Vertical"
                else -> "Visual Novel"
            }
        },
        onSelect = { mode ->
            when (mode) {
                0 -> onLayout(layout.copy(continuousScroll = false, vertical = false, visualNovel = false))
                1 -> onLayout(layout.copy(continuousScroll = true, vertical = false, visualNovel = false))
                2 -> onLayout(layout.copy(vertical = true, continuousScroll = false, visualNovel = false))
                else -> onLayout(layout.copy(visualNovel = true, continuousScroll = false))
            }
        },
    )
    if (layout.visualNovel && onVnSettings != null) {
        ActionRow("Visual Novel options", if (layout.vertical) "Vertical cards" else "Horizontal cards", Glyph.VisualNovel, onClick = onVnSettings)
    }
    afterModes()
    ActionRow("Font", readerFontLabel(layout.font, language), Glyph.Type, onClick = onFonts)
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
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(p.surface)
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
            if (showFineLayout) Glyph.Collapse else Glyph.Expand,
            if (showFineLayout) p.accentText else p.muted,
            16,
        )
    }
    if (showFineLayout) {
        Column(
            Modifier.fillMaxWidth().tile(p.crust, RoundedCornerShape(12.dp)).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            var lineDraft by remember(layout.effectiveLineSpacing) { mutableFloatStateOf(layout.effectiveLineSpacing) }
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
            YeduSlider(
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
                var paraDraft by remember(layout.effectiveParagraphSpacing) { mutableFloatStateOf(layout.effectiveParagraphSpacing) }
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
                YeduSlider(
                    state = rememberSyncedSliderState(paraDraft, 0f..2.0f),
                    onValueChange = { paraDraft = (kotlin.math.round(it * 20f) / 20f).coerceIn(0f, 2.0f) },
                    onValueChangeFinished = { onLayout(layout.copy(paragraphSpacing = paraDraft)) },
                )
            }

            var mhDraft by remember(layout.effectiveMarginH) { mutableFloatStateOf(layout.effectiveMarginH.toFloat()) }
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
            YeduSlider(
                state = rememberSyncedSliderState(mhDraft, 4f..64f),
                onValueChange = { mhDraft = kotlin.math.round(it).coerceIn(4f, 64f) },
                onValueChangeFinished = { onLayout(layout.copy(marginH = mhDraft.toInt())) },
            )

            var mvDraft by remember(layout.effectiveMarginV) { mutableFloatStateOf(layout.effectiveMarginV.toFloat()) }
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
            YeduSlider(
                state = rememberSyncedSliderState(mvDraft, 4f..48f),
                onValueChange = { mvDraft = kotlin.math.round(it).coerceIn(4f, 48f) },
                onValueChangeFinished = { onLayout(layout.copy(marginV = mvDraft.toInt())) },
            )

            var maxWDraft by remember(layout.effectiveMaxLineWidthDp) {
                mutableFloatStateOf(if (layout.effectiveMaxLineWidthDp == 0) 320f else layout.effectiveMaxLineWidthDp.toFloat())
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
            YeduSlider(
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
        "Remove paragraph indent",
        layout.noParagraphIndent,
        { onLayout(layout.copy(noParagraphIndent = it)) },
    )
    ReaderSwitch(
        "Two pages on wide screens",
        layout.spread,
        { onLayout(layout.copy(spread = it)) },
        enabled = !layout.vertical && !layout.continuousScroll && !layout.visualNovel,
    )
    if (layout.spread && !layout.vertical && !layout.continuousScroll && !layout.visualNovel) {
        ReaderSwitch(
            "Force 2-page spread on narrow screens",
            layout.forceSpread,
            { onLayout(layout.copy(forceSpread = it)) },
        )
    }
    val visFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
    val showRubyToggle = when (language) {
        null -> visFlags.hasZhOrJa
        else -> language.isChinese || language == BookLanguage.Japanese
    }
    if (showRubyToggle) {
        ReaderSwitch("Show pronunciation guides", layout.showRuby, { onLayout(layout.copy(showRuby = it)) })
    }
    if ((language == BookLanguage.Japanese || (language == null && visFlags.hasJa)) && layout.showRuby) {
        Text("Japanese furigana (generated)", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
        YeduSegmentedControl(
            options = JapaneseFuriganaMode.entries,
            selectedOption = layout.furiganaMode,
            label = { it.shortTitle },
            onSelect = { onLayout(layout.copy(furiganaMode = it)) },
        )
    }
    if (language?.isLatin == true || (language == null && visFlags.hasLatin)) {
        Text("Latin hyphenation", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
        YeduSegmentedControl(
            options = LatinHyphenationMode.entries,
            selectedOption = layout.latinHyphenation,
            label = { it.title },
            onSelect = { onLayout(layout.copy(latinHyphenation = it)) },
        )
        ReaderSwitch(
            "Optical margins (hanging punctuation)",
            layout.latinOpticalMargins,
            { onLayout(layout.copy(latinOpticalMargins = it)) },
        )
    }
    if (language != null && !language.isLatin || (language == null && visFlags.hasCjk)) {
        ReaderSwitch(
            if (language == BookLanguage.Korean || (language == null && visFlags.hasKo && !visFlags.hasZhOrJa)) {
                "Bracket and middle-dot spacing"
            } else {
                "Squeeze marks side by side"
            },
            layout.squeezePunct,
            { onLayout(layout.copy(squeezePunct = it)) },
        )
    }
    if ((language != null && !language.isLatin && language != BookLanguage.Korean) || (language == null && visFlags.hasZhOrJa)) {
        ReaderSwitch(
            "Space around Latin and digits",
            layout.latinGap,
            { onLayout(layout.copy(latinGap = it)) },
        )
    }
    if (language == BookLanguage.Korean || (language == null && visFlags.hasKo)) {
        Text("Korean line breaks", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
        YeduSegmentedControl(
            options = KoreanLineBreaks.entries,
            selectedOption = layout.koBreaks,
            label = { it.shortTitle },
            onSelect = { onLayout(layout.copy(koBreaks = it)) },
        )
        Text("Korean paragraph indent", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
        YeduSegmentedControl(
            options = KoreanParagraphIndent.entries,
            selectedOption = layout.koIndent,
            label = { it.shortTitle },
            onSelect = { onLayout(layout.copy(koIndent = it)) },
        )
    }
    ReaderSwitch("Tap blank space to show or hide controls", tapToToggle, onTapToToggle)
    ActionRow("Page colours", theme.title, Glyph.Theme, onClick = onTheme)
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
    var activeGroup by rememberSaveable { mutableIntStateOf(0) } // 0=Surface & Text, 1=Accents, 2=Word marks
    var editingRole by rememberSaveable { mutableStateOf<String?>(null) }

    SectionHeading("Page colours", "Back", onBack)
    val swatch: @Composable RowScope.(ReaderTheme) -> Unit = { theme ->
        ThemeSwatch(theme, selected == theme, theme.palette(app, draft.page, draft.ink, draft)) { onTheme(theme) }
    }
    ThemeGrid(listOf(ReaderTheme.FollowApp, ReaderTheme.Custom), swatch)
    Text("Light", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
    ThemeGrid(ReaderTheme.builtIn.filterNot { it.dark }, swatch)
    Text("Dark", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = LocalYedu.current.muted)
    ThemeGrid(ReaderTheme.builtIn.filter { it.dark }, swatch)

    val palette = selected.palette(app, draft.page, draft.ink, draft)
    // Rich multi-role preview showing page, desk, body text, accent link, lookup/read-aloud highlights & 5 word marks.
    Column(
        Modifier.fillMaxWidth().tile(palette.crust, RoundedCornerShape(14.dp)).padding(8.dp),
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
                    modifier = Modifier.tile(palette.yellow.copy(alpha = 0.35f), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
                )
                Text(
                    "Search", color = palette.text, style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.tile(palette.peach.copy(alpha = 0.34f), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
                )
                Text(
                    "Read aloud", color = palette.text, style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.tile(palette.teal.copy(alpha = 0.28f), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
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
        YeduSegmentedControl(
            options = listOf(0, 1, 2),
            selectedOption = activeGroup,
            label = {
                when (it) {
                    0 -> "Surface (7)"
                    1 -> "Accents (5)"
                    else -> "Marks (5)"
                }
            },
            onSelect = { activeGroup = it },
        )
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
            ActionRow(preset.name, "${preset.paper} · ${preset.ink}", Glyph.Theme) {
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
            Symbol(if (expanded) Glyph.Collapse else Glyph.Expand, p.muted, 16)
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
                YeduSlider(state = rememberSyncedSliderState(r, 0f..255f), onValueChange = { r = it; emit() }, modifier = Modifier.weight(1f))
                Text(r.toInt().toString(), style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("G", style = MaterialTheme.typography.labelSmall, color = p.muted)
                YeduSlider(state = rememberSyncedSliderState(g, 0f..255f), onValueChange = { g = it; emit() }, modifier = Modifier.weight(1f))
                Text(g.toInt().toString(), style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("B", style = MaterialTheme.typography.labelSmall, color = p.muted)
                YeduSlider(state = rememberSyncedSliderState(b, 0f..255f), onValueChange = { b = it; emit() }, modifier = Modifier.weight(1f))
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
internal fun ReaderSwitch(label: String, checked: Boolean, onChange: (Boolean) -> Unit, enabled: Boolean = true) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange)
            .padding(vertical = if (BuildConfig.EREADER_BUILD) 5.dp else 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), color = if (enabled) p.text else p.muted)
        YeduSwitch(checked, onCheckedChange = null, enabled = enabled)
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
                .border(1.dp, p.border.soft(0.8f), pillShape)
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
