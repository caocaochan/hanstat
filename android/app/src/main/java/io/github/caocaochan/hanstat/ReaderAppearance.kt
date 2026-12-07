package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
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

internal data class ReaderLayout(
    val fontSize: Float = 22f,
    val vertical: Boolean = false,
    val spread: Boolean = false,
    val showRuby: Boolean = true,
    val font: ReaderFont = ReaderFont.Serif,
    val spacing: ReaderSpacing = ReaderSpacing.Standard,
    val margins: ReaderMargins = ReaderMargins.Standard,
    val continuousScroll: Boolean = false,
)

internal val ReaderLayoutSaver = listSaver<ReaderLayout, Any>(
    save = {
        listOf(
            it.fontSize, it.vertical, it.spread, it.showRuby,
            it.font.name, it.spacing.name, it.margins.name, it.continuousScroll,
        )
    },
    restore = {
        ReaderLayout(
            it[0] as Float, it[1] as Boolean, it[2] as Boolean, it[3] as Boolean,
            ReaderFont.valueOf(it[4] as String), ReaderSpacing.valueOf(it[5] as String), ReaderMargins.valueOf(it[6] as String),
            continuousScroll = it.getOrNull(7) as? Boolean ?: false,
        )
    },
)

internal enum class ReaderTheme(val title: String) {
    FollowApp("Follow app"), Paper("Paper"), DarkPaper("Paper (dark)"), Custom("Custom"),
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
        preferences.edit { putBoolean("default_ruby", layout.showRuby) }
    }

    fun saveTheme(display: ReaderDisplay) {
        val themeId = when (display.theme) {
            ReaderTheme.Paper -> "paper"
            ReaderTheme.DarkPaper -> "paper-dark"
            ReaderTheme.FollowApp -> null
            ReaderTheme.Custom -> desktopThemeId()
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
            putString("theme", display.theme.name)
            putString("paper", display.paper)
            putString("ink", display.ink)
        }
        globalDefaults.saveDirection(display.layout.vertical, display.layout.spread, display.layout.continuousScroll)
        globalDefaults.saveTypography(display.layout.font, display.layout.fontSize, display.layout.spacing, display.layout.margins)
        globalDefaults.saveTheme(display)
    }
}

internal fun ReaderTheme.palette(app: YeduPalette, custom: String, ink: String): YeduPalette = when (this) {
    ReaderTheme.FollowApp -> app
    ReaderTheme.Paper -> app.copy(
        dark = false, base = Color(0xFFFDFDFC), mantle = Color(0xFFFDFDFC),
        text = Color(0xFF1B1B1B), muted = Color(0xFF5C5C5C), accent = Color(0xFF1F6FEB),
        teal = Color(0xFF2A9D9D), border = Color(0xFFE6E6E3),
    )
    ReaderTheme.DarkPaper -> app.copy(
        dark = true, base = Color(0xFF2C1F1B), mantle = Color(0xFF2C1F1B),
        text = Color(0xFFEDE6D3), muted = Color(0xFFC4B8A5), accent = Color(0xFFD4AD75),
        teal = Color(0xFFA9B5A0), border = Color(0xFF756658),
    )
    ReaderTheme.Custom -> {
        val paper = parsePageColor(custom) ?: app.base
        val text = parsePageColor(ink) ?: app.text
        app.copy(
            dark = paper.luminance() < 0.4f, base = paper, mantle = paper,
            text = text, muted = lerp(paper, text, .76f), border = lerp(paper, text, .22f),
        )
    }
}

private val HexColor = Regex("#?[0-9a-fA-F]{6}")
private fun parsePageColor(value: String): Color? {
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
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        YeduDropdown(
            label = "Typeface",
            options = ReaderFont.entries.map { it.title },
            selected = layout.font.title,
            onSelect = { label -> onLayout(layout.copy(font = ReaderFont.entries.first { it.title == label })) },
            modifier = Modifier.weight(1f),
        )
        YeduDropdown(
            label = "Spacing",
            options = ReaderSpacing.entries.map { it.title },
            selected = layout.spacing.title,
            onSelect = { label -> onLayout(layout.copy(spacing = ReaderSpacing.entries.first { it.title == label })) },
            modifier = Modifier.weight(1f),
        )
    }
    YeduDropdown(
        label = "Margins",
        options = ReaderMargins.entries.map { it.title },
        selected = layout.margins.title,
        onSelect = { label -> onLayout(layout.copy(margins = ReaderMargins.entries.first { it.title == label })) },
    )
    ReaderSwitch(
        "Two pages on wide screens",
        layout.spread,
        { onLayout(layout.copy(spread = it)) },
        enabled = !layout.vertical && !layout.continuousScroll,
    )
    ReaderSwitch("Show pronunciation guides", layout.showRuby, { onLayout(layout.copy(showRuby = it)) })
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
) {
    val app = LocalYedu.current
    val context = LocalContext.current
    val store = remember(context) { ReaderThemeStore(context) }
    var saved by remember(store) { mutableStateOf(store.all()) }
    var paper by rememberSaveable { mutableStateOf(pageColor) }
    var ink by rememberSaveable { mutableStateOf(textColor) }
    var themeName by rememberSaveable { mutableStateOf("") }
    SectionHeading("Page colours", "Back", onBack)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        ReaderTheme.entries.forEach { theme ->
            FilterChip(selected == theme, { onTheme(theme) }, { Text(theme.title) })
        }
    }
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
