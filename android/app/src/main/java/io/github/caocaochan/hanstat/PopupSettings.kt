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
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.themeGenderColorRgb
import org.json.JSONArray
import kotlin.math.roundToInt

/** Popup dictionary display and ordering preferences, matching desktop PopupConfig. */
internal data class PopupSettings(
    val showCounts: Boolean = true,
    val showLookups: Boolean = true,
    /** HSK / TOCFL / NIKL level badges under the headword. */
    val showLevels: Boolean = true,
    val showDictNames: Boolean = true,
    val showFreq: Boolean = true,
    val harmonicFreq: Boolean = true,
    /** Colour the headword's pinyin syllables by tone. */
    val toneColors: Boolean = true,
    /** Colour the headword's Han characters by tone. */
    val toneColorsWord: Boolean = false,
    /** Custom RGB colours (0xFFRRGGBB) for tones 1–4; null = active popup theme's colours. */
    val customToneColors: List<Int>? = null,
    /** Built-in ReaderTheme id for the popup, or empty to match the reader / app theme. */
    val popupThemeId: String = "",
    /** Custom popup body font size in sp, or null for Auto. */
    val popupFontSizeSp: Float? = null,
    /** Frequency dictionary ID used to order equal-length lookup groups; null = dictionary order. */
    val freqSortDictId: String? = null,
    /** Dictionary IDs whose entries start collapsed in the popup. */
    val collapsedDictIds: Set<String> = emptySet(),
    /** Show Japanese pitch accent downstep contour line over the reading. */
    val pitchLine: Boolean = true,
    /** Colour Japanese reading kana by pitch accent pattern. */
    val pitchColors: Boolean = true,
    /** Colour Japanese headword by pitch accent pattern. */
    val pitchColorsWord: Boolean = false,
    /** Japanese pitch colour palette: 0 = Theme, 1 = Bright, 2 = Pastel. */
    val pitchPalette: Int = 0,
    /** Legacy combined pitch flag (kept in sync with `pitchLine || pitchColors || pitchColorsWord`). */
    val showPitchAccent: Boolean = true,
    /** Show Kanji dictionary info section in the popup when kanji dictionaries are installed. */
    val showKanji: Boolean = true,
    /** Give a word no dictionary has an entry above the others; off: only when there are no others. */
    val showUnlisted: Boolean = true,
    /** Colour German/French noun gender badges (`der`/`die`/`das`, `le`/`la`); off by default. */
    val genderColors: Boolean = false,
    /** Colour the German/French noun headword by grammatical gender; off by default. */
    val genderColorsWord: Boolean = false,
    /** Gender colour palette: 0 = Theme, 1 = Pastel, 2 = Bright. */
    val genderPalette: Int = 0,
    val hiddenControls: Set<String> = emptySet(),
) {
    fun shows(key: String) = key !in hiddenControls

    fun withControl(key: String, on: Boolean) =
        copy(hiddenControls = if (on) hiddenControls - key else hiddenControls + key)
    /** Resolve the effective palette for the dictionary popup (built-in or saved custom theme). */
    fun resolvePalette(
        readerPalette: YeduPalette,
        appPalette: YeduPalette,
        savedThemes: List<SavedReaderTheme> = emptyList(),
    ): YeduPalette {
        if (BuildConfig.EREADER_BUILD) return readerPalette
        if (popupThemeId.isBlank()) return readerPalette
        if (popupThemeId.startsWith("saved:")) {
            val name = popupThemeId.removePrefix("saved:")
            val custom = savedThemes.firstOrNull { it.name == name }
            if (custom != null) return custom.colors.toPalette(appPalette)
        }
        val theme = ReaderTheme.byId(popupThemeId) ?: return readerPalette
        return theme.palette(appPalette)
    }

    /** [groups] as the popup shows them, with or without the words no dictionary has. */
    fun shown(groups: List<DictionaryLookupGroup>): List<DictionaryLookupGroup> =
        if (showUnlisted) groups else groups.filterNot { it.unlisted }.ifEmpty { groups }

    /** Pitch accent colour for `heiban` / `atamadaka` / `nakadaka` / `odaka` in the chosen palette. */
    fun pitchColor(kind: String, palette: YeduPalette): Color = when (pitchPalette) {
        1 -> when (kind) { // Bright
            "heiban" -> Color(0xFF268BD2)
            "atamadaka" -> Color(0xFFDC322F)
            "nakadaka" -> Color(0xFFE68C1E)
            else -> Color(0xFF2EA043)
        }
        2 -> when (kind) { // Pastel
            "heiban" -> Color(0xFF89B4FA)
            "atamadaka" -> Color(0xFFF38BA8)
            "nakadaka" -> Color(0xFFFAB387)
            else -> Color(0xFFA6E3A1)
        }
        else -> when (kind) { // Theme
            "heiban" -> palette.accentText
            "atamadaka" -> palette.red
            "nakadaka" -> palette.yellow
            else -> palette.green
        }
    }

    /** Effective colour for tone 1–4; neutral/other falls back to [neutralColor]. */
    fun toneColor(tone: Int, palette: YeduPalette, neutralColor: Color = palette.muted): Color {
        if (tone !in 1..4) return neutralColor
        val custom = customToneColors?.getOrNull(tone - 1)
        return if (custom != null) Color(custom or 0xFF000000.toInt()) else palette.toneColor(tone)
    }

    /** Optional colour for German/French noun gender (`"m"`, `"f"`, `"n"`, `"mf"`). */
    fun genderColor(gender: String, palette: YeduPalette): Color? {
        val palName = when (genderPalette) {
            1 -> "pastel"
            2 -> "bright"
            else -> "theme"
        }
        themeGenderColorRgb(gender, palName, palette.dark)?.let { rgb ->
            return Color(0xFF000000.toInt() or rgb.toInt())
        }
        return when (gender) {
            "m" -> palette.accentText
            "f" -> palette.red
            "n" -> palette.green
            "mf" -> palette.mauve
            else -> null
        }
    }

    /** Scale multiplier relative to default body text (14 sp) when custom popup font size is set. */
    val fontScale: Float get() = popupFontSizeSp?.let { (it / 14f).coerceIn(0.75f, 1.75f) } ?: 1f

    fun frequencyBadges(
        freqs: List<DictionaryFreqBadge>,
        installedTitles: List<String>,
    ): List<Pair<String, Int?>> {
        if (!showFreq || freqs.isEmpty()) return emptyList()
        if (harmonicFreq) {
            val rank = freqs.harmonicRank() ?: return emptyList()
            return listOf("Rank $rank" to null)
        }
        return freqs.groupBy { it.dictionaryTitle }.entries.mapIndexed { index, (title, values) ->
            val slot = installedTitles.indexOf(title).takeIf { it >= 0 } ?: index
            val label = values.joinToString(", ") { it.display.ifEmpty { it.value.toString() } }
            (if (!showDictNames || title.isEmpty()) label else "$title: $label") to slot
        }
    }

    /**
     * Reorder equal-length lookup groups by the chosen frequency list's best positive rank,
     * preserving unlisted words at the front and dictionary order for ties.
     */
    fun applyFreqSort(
        groups: List<DictionaryLookupGroup>,
        dictionaries: List<InstalledDictionary>,
    ): List<DictionaryLookupGroup> {
        val dictId = freqSortDictId?.takeIf { it.isNotBlank() } ?: return groups
        if (groups.size <= 1) return groups
        val dictTitle = dictionaries.firstOrNull { it.id == dictId }?.title ?: return groups
        val unlisted = groups.filter { it.unlisted }
        val listed = groups.filterNot { it.unlisted }
        val indexed = listed.withIndex()
        val sorted = indexed.sortedWith(
            compareByDescending<IndexedValue<DictionaryLookupGroup>> { it.value.matchedLength }
                .thenBy { entry ->
                    entry.value.freqs
                        .filter { it.dictionaryTitle == dictTitle && it.value > 0 }
                        .minOfOrNull { it.value }
                        ?: Int.MAX_VALUE
                }
                .thenBy { it.index },
        ).map { it.value }
        return unlisted + sorted
    }
}

internal class PopupSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("popup", Context.MODE_PRIVATE)
    private val themes = ReaderThemeStore(context)

    fun load(): PopupSettings {
        val custom = prefs.getString("custom_tone_colors", null)?.let { raw ->
            runCatching {
                val arr = JSONArray(raw)
                if (arr.length() == 4) List(4) { i -> arr.getInt(i) or 0xFF000000.toInt() } else null
            }.getOrNull()
        }
        val collapsed = prefs.getStringSet("collapsed_dicts", null)?.toSet() ?: emptySet()
        val fontSize = prefs.getFloat("popup_font_size_sp", 0f).takeIf { it in 10f..28f }
        return PopupSettings(
            hiddenControls = prefs.getStringSet("hidden_controls", null)?.toSet().orEmpty(),
            showCounts = prefs.getBoolean("show_counts", true),
            showLookups = prefs.getBoolean("show_lookups", true),
            showLevels = prefs.getBoolean("show_levels", true),
            showDictNames = prefs.getBoolean("show_dict_names", true),
            showFreq = prefs.getBoolean("show_freq", true),
            harmonicFreq = prefs.getBoolean("harmonic_freq", true),
            toneColors = prefs.getBoolean("tone_colors", true),
            toneColorsWord = prefs.getBoolean("tone_colors_word", false),
            customToneColors = custom,
            popupThemeId = themes.popupThemeFromSync(prefs.getString("popup_theme_id", "").orEmpty()),
            popupFontSizeSp = fontSize,
            freqSortDictId = prefs.getString("freq_sort_dict_id", null)?.takeIf { it.isNotBlank() },
            collapsedDictIds = collapsed,
            pitchLine = prefs.getBoolean("pitch_line", prefs.getBoolean("show_pitch_accent", true)),
            pitchColors = prefs.getBoolean("pitch_colors", prefs.getBoolean("show_pitch_accent", true)),
            pitchColorsWord = prefs.getBoolean("pitch_colors_word", false),
            pitchPalette = prefs.getInt("pitch_palette", 0).coerceIn(0, 2),
            showPitchAccent = prefs.getBoolean("show_pitch_accent", true),
            showKanji = prefs.getBoolean("show_kanji", true),
            showUnlisted = prefs.getBoolean("show_unlisted", true),
            genderColors = prefs.getBoolean("gender_colors", false),
            genderColorsWord = prefs.getBoolean("gender_colors_word", false),
            genderPalette = prefs.getInt("gender_palette", 0).coerceIn(0, 2),
        )
    }

    fun save(settings: PopupSettings) {
        prefs.edit {
            putStringSet("hidden_controls", settings.hiddenControls)
            putBoolean("show_counts", settings.showCounts)
            putBoolean("show_lookups", settings.showLookups)
            putBoolean("show_levels", settings.showLevels)
            putBoolean("show_dict_names", settings.showDictNames)
            putBoolean("show_freq", settings.showFreq)
            putBoolean("harmonic_freq", settings.harmonicFreq)
            putBoolean("tone_colors", settings.toneColors)
            putBoolean("tone_colors_word", settings.toneColorsWord)
            if (settings.customToneColors != null && settings.customToneColors.size == 4) {
                putString("custom_tone_colors", JSONArray(settings.customToneColors).toString())
            } else {
                remove("custom_tone_colors")
            }
            if (settings.popupThemeId.isBlank()) remove("popup_theme_id") else putString("popup_theme_id", settings.popupThemeId)
            if (settings.popupFontSizeSp == null) remove("popup_font_size_sp") else putFloat("popup_font_size_sp", settings.popupFontSizeSp)
            if (settings.freqSortDictId.isNullOrBlank()) remove("freq_sort_dict_id") else putString("freq_sort_dict_id", settings.freqSortDictId)
            putStringSet("collapsed_dicts", settings.collapsedDictIds)
            putBoolean("pitch_line", settings.pitchLine)
            putBoolean("pitch_colors", settings.pitchColors)
            putBoolean("pitch_colors_word", settings.pitchColorsWord)
            putInt("pitch_palette", settings.pitchPalette)
            putBoolean("show_pitch_accent", settings.pitchLine || settings.pitchColors || settings.pitchColorsWord)
            putBoolean("show_kanji", settings.showKanji)
            putBoolean("show_unlisted", settings.showUnlisted)
            putBoolean("gender_colors", settings.genderColors)
            putBoolean("gender_colors_word", settings.genderColorsWord)
            putInt("gender_palette", settings.genderPalette)
        }
    }
}

private fun colorToHex(color: Color): String {
    val rgb = color.toArgb() and 0xFFFFFF
    return "#%06X".format(rgb)
}

private val TonePreviewSamples = listOf(
    Triple("妈", "mā", 1),
    Triple("麻", "má", 2),
    Triple("马", "mǎ", 3),
    Triple("骂", "mà", 4),
    Triple("吗", "ma", 5),
)

private val QuickToneSwatches = listOf(
    // Catppuccin Mocha / Latte / vivid tone classics
    0xFFF38BA8.toInt(), 0xFFD20F39.toInt(), 0xFFE64553.toInt(), 0xFFFB4934.toInt(),
    0xFFFAB387.toInt(), 0xFFFE640B.toInt(), 0xFFDF8E1D.toInt(), 0xFFF9E2AF.toInt(),
    0xFFA6E3A1.toInt(), 0xFF40A02B.toInt(), 0xFF179299.toInt(), 0xFF94E2D5.toInt(),
    0xFF89B4FA.toInt(), 0xFF1E66F5.toInt(), 0xFFCBA6F7.toInt(), 0xFF8839EF.toInt(),
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PopupDictionarySettingsSection(
    settings: PopupSettings,
    dictionaries: List<InstalledDictionary>,
    onUpdate: ((PopupSettings) -> PopupSettings) -> Unit,
) {
    val appPalette = LocalYedu.current
    val themeContext = androidx.compose.ui.platform.LocalContext.current
    val previewPalette = remember(settings.popupThemeId, appPalette) {
        settings.resolvePalette(appPalette, appPalette, ReaderThemeStore(themeContext).all())
    }
    var editingTone by rememberSaveable { mutableIntStateOf(0) } // 1..4 when editing
    var pickTheme by rememberSaveable { mutableStateOf(false) }

    SectionHeading("Popup dictionary")
    PopupControls(settings, onUpdate)

    // Frequency ordering
    val freqDicts = remember(dictionaries) {
        dictionaries.filter { it.freqCount > 0 && !it.isPronunciationDict }
    }
    if (freqDicts.isNotEmpty()) {
        val currentLabel = settings.freqSortDictId
            ?.let { id -> freqDicts.firstOrNull { it.id == id }?.let { "${it.title} ranks" } }
            ?: "Dictionary order"
        YeduDropdown(
            label = "Order entries by",
            options = listOf("Dictionary order") + freqDicts.map { "${it.title} ranks" },
            selected = currentLabel,
            onSelect = { chosen ->
                val id = if (chosen == "Dictionary order") null
                else freqDicts.firstOrNull { "${it.title} ranks" == chosen }?.id
                onUpdate { it.copy(freqSortDictId = id) }
            },
        )
    }

    AnalysisCheckRow(
        "Show dictionary names",
        "Label definition sections and frequency badges with their dictionary names",
        settings.showDictNames,
    ) { on -> onUpdate { it.copy(showDictNames = on) } }

    AnalysisCheckRow(
        "Show frequency ranks",
        "Display frequency badges under the headword",
        settings.showFreq,
    ) { on -> onUpdate { it.copy(showFreq = on) } }
    if (settings.showFreq) {
        AnalysisCheckRow(
            "Use harmonic mean",
            "Show one combined rank using the first positive rank from each dictionary",
            settings.harmonicFreq,
        ) { on -> onUpdate { it.copy(harmonicFreq = on) } }
    }

    val visFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)

    if (visFlags.hasJa) {
        AnalysisCheckRow(
            "Pitch accent downstep line (Japanese)",
            "Draw high/low mora contour lines over Japanese readings",
            settings.pitchLine,
        ) { on -> onUpdate { it.copy(pitchLine = on, showPitchAccent = on || it.pitchColors || it.pitchColorsWord) } }

        if (!BuildConfig.EREADER_BUILD) {
            AnalysisCheckRow(
                "Colour reading by pitch accent (Japanese)",
                "Tint Japanese reading kana by accent pattern (平板, 頭高, 中高, 尾高)",
                settings.pitchColors,
            ) { on -> onUpdate { it.copy(pitchColors = on, showPitchAccent = it.pitchLine || on || it.pitchColorsWord) } }

            AnalysisCheckRow(
                "Colour headword by pitch accent (Japanese)",
                "Tint the Japanese headword itself by its primary accent pattern",
                settings.pitchColorsWord,
            ) { on -> onUpdate { it.copy(pitchColorsWord = on, showPitchAccent = it.pitchLine || it.pitchColors || on) } }

            if (settings.pitchColors || settings.pitchColorsWord) {
                val pitchPalLabels = listOf("Theme", "Bright", "Pastel")
                AnalysisChoices(
                    "Pitch accent palette",
                    pitchPalLabels,
                    pitchPalLabels.getOrElse(settings.pitchPalette) { "Theme" },
                ) { chosen ->
                    val idx = pitchPalLabels.indexOf(chosen).coerceAtLeast(0)
                    onUpdate { it.copy(pitchPalette = idx) }
                }
            }
        }
    }

    if (visFlags.hasZhOrJa) {
        AnalysisCheckRow(
            "Show kanji info",
            "Show character readings, meanings and stats from installed kanji dictionaries",
            settings.showKanji,
        ) { on -> onUpdate { it.copy(showKanji = on) } }
    }

    AnalysisCheckRow(
        "Show words your dictionaries don't have",
        "Put the book's word on top as an entry of its own, to mark it known or add it to Anki. When off, it only shows if nothing else is found",
        settings.showUnlisted,
    ) { on -> onUpdate { it.copy(showUnlisted = on) } }

    if (!BuildConfig.EREADER_BUILD) {
        if (visFlags.hasZh) {
            AnalysisCheckRow(
                "Colour pinyin by tone",
                "The headword's reading in the colours for tones 1–4 below",
                settings.toneColors,
            ) { on -> onUpdate { it.copy(toneColors = on) } }

            AnalysisCheckRow(
                "Colour the word by tone",
                "Each character of the headword in its syllable's tone colour",
                settings.toneColorsWord,
            ) { on -> onUpdate { it.copy(toneColorsWord = on) } }
        }

        if (visFlags.hasGenderLang) {
            AnalysisCheckRow(
                "Colour noun gender badge (DE/FR/ES)",
                "Optional colours for der / die / das, le / la & el / la badges",
                settings.genderColors,
            ) { on -> onUpdate { it.copy(genderColors = on) } }

            AnalysisCheckRow(
                "Colour headword by gender (DE/FR/ES)",
                "Colour German, French, and Spanish noun headwords by grammatical gender",
                settings.genderColorsWord,
            ) { on -> onUpdate { it.copy(genderColorsWord = on) } }

            if (settings.genderColors || settings.genderColorsWord) {
                val paletteNames = listOf("Theme", "Pastel", "Bright")
                YeduDropdown(
                    label = "Noun gender colour palette",
                    options = paletteNames,
                    selected = paletteNames.getOrElse(settings.genderPalette) { "Theme" },
                    onSelect = { chosen ->
                        val idx = paletteNames.indexOf(chosen).coerceAtLeast(0)
                        onUpdate { it.copy(genderPalette = idx) }
                    },
                )
            }
        }

        if (visFlags.hasZh) {
        // Tone colours 1–4 swatches + live preview + Reset to default
        Column(
            Modifier
                .fillMaxWidth()
                .pageGroup()
                .clip(RoundedCornerShape(14.dp))
                .background(previewPalette.base)
                .border(1.dp, appPalette.border.soft(0.6f), RoundedCornerShape(14.dp))
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Tone colours", style = MaterialTheme.typography.titleSmall, color = previewPalette.text)
                    Text(
                        "Tap a tone to customise. The neutral tone keeps the usual text colour.",
                        style = MaterialTheme.typography.bodySmall,
                        color = previewPalette.muted,
                    )
                }
                if (settings.customToneColors != null) {
                    TextButton(onClick = { onUpdate { it.copy(customToneColors = null) } }) {
                        Text("Reset to default")
                    }
                }
            }
            // Live preview line
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                for ((hanzi, pinyin, tone) in TonePreviewSamples) {
                    val wordCol = if (settings.toneColorsWord) {
                        settings.toneColor(tone, previewPalette, previewPalette.text)
                    } else {
                        previewPalette.text
                    }
                    val pyCol = if (settings.toneColors) {
                        settings.toneColor(tone, previewPalette, previewPalette.muted)
                    } else {
                        previewPalette.muted
                    }
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(hanzi, style = MaterialTheme.typography.titleMedium, color = wordCol)
                        Text(pinyin, style = MaterialTheme.typography.bodySmall, color = pyCol)
                    }
                }
            }
            // 4 tone buttons
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (tone in 1..4) {
                    val color = settings.toneColor(tone, previewPalette)
                    val shape = RoundedCornerShape(10.dp)
                    Row(
                        Modifier
                            .weight(1f)
                            .clip(shape)
                            .background(previewPalette.mantle)
                            .border(1.dp, previewPalette.border.soft(0.6f), shape)
                            .clickable(role = Role.Button) { editingTone = tone }
                            .padding(horizontal = 8.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.Center,
                    ) {
                        Box(
                            Modifier
                                .size(16.dp)
                                .clip(CircleShape)
                                .background(color)
                                .border(1.dp, previewPalette.text.soft(0.25f), CircleShape),
                        )
                        Spacer(Modifier.size(6.dp))
                        Text("$tone", style = MaterialTheme.typography.labelLarge, color = previewPalette.text)
                    }
                }
            }
        }
        }

        // Popup theme
        val popupThemeName = remember(settings.popupThemeId) {
            ReaderThemeStore(themeContext).all().firstOrNull { "saved:${it.name}" == settings.popupThemeId }?.name
                ?: settings.popupThemeId.takeIf { it.isNotBlank() }?.let(ReaderTheme::byId)?.title
        }
        ActionRow(
            title = "Popup theme",
            detail = popupThemeName ?: "Match reader",
            glyph = Glyph.Theme,
            onClick = { pickTheme = true },
        )
    }

    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(Modifier.weight(1f)) {
                NumericSliderHeader(
                    label = "Popup text size",
                    displayValue = settings.popupFontSizeSp?.let { "${it.roundToInt()} sp" } ?: "Auto",
                    initialInput = "${(settings.popupFontSizeSp ?: 14f).roundToInt()}",
                    rangeHint = "11–22 sp",
                    min = 11f,
                    max = 22f,
                    step = 1f,
                    allowDecimal = false,
                    onCommit = { v -> onUpdate { it.copy(popupFontSizeSp = v) } },
                )
            }
            if (settings.popupFontSizeSp != null) {
                TextButton(onClick = { onUpdate { it.copy(popupFontSizeSp = null) } }) { Text("Auto") }
            }
        }
        YeduSlider(
            state = rememberSyncedSliderState(settings.popupFontSizeSp ?: 14f, 11f..22f, steps = 10),
            onValueChange = { value -> onUpdate { it.copy(popupFontSizeSp = value.roundToInt().toFloat()) } },
        )
    }

    SectionHeading("Popup header")
    val levelExamples = buildList {
        if (visFlags.hasZh) {
            add("\"HSK 5\"")
            add("\"TOCFL Level 1\"")
        }
        if (visFlags.hasJa) add("\"JLPT N3\"")
        if (visFlags.hasKo) add("\"NIKL 2\"")
        if (visFlags.hasLatin) add("\"CEFR B1\"")
    }
    AnalysisCheckRow(
        "Show vocabulary levels",
        if (levelExamples.isEmpty()) "Curriculum level badges under the headword"
        else "Level badges such as ${levelExamples.joinToString(", ")} under the headword",
        settings.showLevels,
    ) { on -> onUpdate { it.copy(showLevels = on) } }
    AnalysisCheckRow(
        "Show how often books use the word",
        "\"12× in this book · 340× in 25 books\", from the Library's analysis",
        settings.showCounts,
    ) { on -> onUpdate { it.copy(showCounts = on) } }
    AnalysisCheckRow(
        "Show how often you looked it up",
        "Lookups are still recorded for Vocabulary → Looked up",
        settings.showLookups,
    ) { on -> onUpdate { it.copy(showLookups = on) } }

    if (!BuildConfig.EREADER_BUILD && editingTone in 1..4) {
        val initial = settings.toneColor(editingTone, previewPalette)
        ToneColorPickerDialog(
            tone = editingTone,
            initial = initial,
            defaultColor = previewPalette.toneColor(editingTone),
            onDismiss = { editingTone = 0 },
            onConfirm = { chosen ->
                val toneIdx = editingTone - 1
                editingTone = 0
                onUpdate { current ->
                    val base = current.customToneColors ?: List(4) { i ->
                        previewPalette.toneColor(i + 1).toArgb()
                    }
                    val updated = base.toMutableList().apply { this[toneIdx] = chosen.toArgb() }
                    current.copy(customToneColors = updated)
                }
            },
        )
    }

    if (!BuildConfig.EREADER_BUILD && pickTheme) {
        val ctx = androidx.compose.ui.platform.LocalContext.current
        val savedCustomThemes: List<SavedReaderTheme> = remember(ctx, pickTheme) { ReaderThemeStore(ctx).all() }
        val activePopupTheme = settings.popupThemeId.takeIf { it.isNotBlank() && !it.startsWith("saved:") }?.let(ReaderTheme::byId)
        val activeSavedName = settings.popupThemeId.takeIf { it.startsWith("saved:") }?.removePrefix("saved:")
        YeduSheet(
            close = { pickTheme = false },
            color = LocalYedu.current.base,
            whole = true,
        ) {
            PagedColumn(
                modifier = Modifier
                    .fillMaxWidth(),
                inner = Modifier
                    .padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                SectionHeading("Popup theme", "Done") { pickTheme = false }
                FilterChip(
                    selected = activePopupTheme == null && activeSavedName == null,
                    onClick = {
                        onUpdate { it.copy(popupThemeId = "") }
                        pickTheme = false
                    },
                    label = { Text("Match reader") },
                )
                if (savedCustomThemes.isNotEmpty()) {
                    Text("Saved custom themes", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = appPalette.muted)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (st in savedCustomThemes) {
                            val sp = st.colors.toPalette(appPalette)
                            val isSel = activeSavedName == st.name
                            val shape = RoundedCornerShape(10.dp)
                            Row(
                                Modifier
                                    .clip(shape)
                                    .background(sp.base)
                                    .border(if (isSel) 2.dp else 1.dp, if (isSel) appPalette.accent else appPalette.border, shape)
                                    .clickable(role = Role.RadioButton) {
                                        onUpdate { it.copy(popupThemeId = "saved:${st.name}") }
                                        pickTheme = false
                                    }
                                    .padding(horizontal = 10.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(st.name, style = MaterialTheme.typography.labelMedium, color = sp.text)
                                Box(Modifier.size(8.dp).background(sp.accent, CircleShape))
                            }
                        }
                    }
                }
                Text("Light", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = appPalette.muted)
                PopupThemeChips(ReaderTheme.builtIn.filterNot { it.dark }, activePopupTheme, appPalette) { theme ->
                    onUpdate { it.copy(popupThemeId = theme.id.orEmpty()) }
                    pickTheme = false
                }
                Text("Dark", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = appPalette.muted)
                PopupThemeChips(ReaderTheme.builtIn.filter { it.dark }, activePopupTheme, appPalette) { theme ->
                    onUpdate { it.copy(popupThemeId = theme.id.orEmpty()) }
                    pickTheme = false
                }
            }
        }
    }
}

@Composable
private fun PopupThemeChips(
    themes: List<ReaderTheme>,
    selected: ReaderTheme?,
    app: YeduPalette,
    onSelect: (ReaderTheme) -> Unit,
) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (theme in themes) {
            val p = theme.palette(app)
            val isSelected = selected == theme
            val shape = RoundedCornerShape(10.dp)
            Row(
                Modifier
                    .clip(shape)
                    .background(p.base)
                    .border(if (isSelected) 2.dp else 1.dp, if (isSelected) app.accent else app.border, shape)
                    .clickable(role = Role.RadioButton) { onSelect(theme) }
                    .padding(horizontal = 10.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(theme.title, style = MaterialTheme.typography.labelMedium, color = p.text)
                Box(Modifier.size(8.dp).background(p.accent, CircleShape))
            }
        }
    }
}

@Composable
private fun ToneColorPickerDialog(
    tone: Int,
    initial: Color,
    defaultColor: Color,
    onDismiss: () -> Unit,
    onConfirm: (Color) -> Unit,
) {
    val startArgb = initial.toArgb()
    var r by remember { mutableFloatStateOf(((startArgb shr 16) and 0xFF).toFloat()) }
    var g by remember { mutableFloatStateOf(((startArgb shr 8) and 0xFF).toFloat()) }
    var b by remember { mutableFloatStateOf((startArgb and 0xFF).toFloat()) }
    var hex by remember { mutableStateOf(colorToHex(initial)) }

    fun setFromColor(c: Color) {
        val argb = c.toArgb()
        r = ((argb shr 16) and 0xFF).toFloat()
        g = ((argb shr 8) and 0xFF).toFloat()
        b = (argb and 0xFF).toFloat()
        hex = colorToHex(c)
    }

    val current = Color(r.roundToInt(), g.roundToInt(), b.roundToInt())

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(
                    Modifier
                        .size(24.dp)
                        .clip(CircleShape)
                        .background(current)
                        .border(1.dp, LocalYedu.current.border, CircleShape),
                )
                Text("Tone $tone colour")
            }
        },
        text = {
            PagedColumn(
                modifier = Modifier,
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val sample = TonePreviewSamples[tone - 1]
                Text(
                    buildAnnotatedString {
                        pushStyle(SpanStyle(color = current, fontWeight = FontWeight.SemiBold))
                        append("${sample.first}  ${sample.second}")
                        pop()
                    },
                    style = MaterialTheme.typography.titleMedium,
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (swatch in QuickToneSwatches) {
                        val c = Color(swatch)
                        Box(
                            Modifier
                                .size(28.dp)
                                .clip(CircleShape)
                                .background(c)
                                .border(
                                    if (c.toArgb() == current.toArgb()) 2.dp else 1.dp,
                                    if (c.toArgb() == current.toArgb()) LocalYedu.current.text else LocalYedu.current.border,
                                    CircleShape,
                                )
                                .clickable { setFromColor(c) },
                        )
                    }
                }
                Spacer(Modifier.height(2.dp))
                Text("Red · ${r.roundToInt()}", style = MaterialTheme.typography.labelSmall)
                YeduSlider(state = rememberSyncedSliderState(r, 0f..255f), onValueChange = { r = it; hex = colorToHex(Color(r.roundToInt(), g.roundToInt(), b.roundToInt())) })
                Text("Green · ${g.roundToInt()}", style = MaterialTheme.typography.labelSmall)
                YeduSlider(state = rememberSyncedSliderState(g, 0f..255f), onValueChange = { g = it; hex = colorToHex(Color(r.roundToInt(), g.roundToInt(), b.roundToInt())) })
                Text("Blue · ${b.roundToInt()}", style = MaterialTheme.typography.labelSmall)
                YeduSlider(state = rememberSyncedSliderState(b, 0f..255f), onValueChange = { b = it; hex = colorToHex(Color(r.roundToInt(), g.roundToInt(), b.roundToInt())) })
                OutlinedTextField(
                    value = hex,
                    onValueChange = { next ->
                        hex = next
                        parsePageColor(next)?.let { parsed ->
                            val argb = parsed.toArgb()
                            r = ((argb shr 16) and 0xFF).toFloat()
                            g = ((argb shr 8) and 0xFF).toFloat()
                            b = (argb and 0xFF).toFloat()
                        }
                    },
                    label = { Text("Hex (#RRGGBB)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(current) }) { Text("Apply") }
        },
        dismissButton = {
            Row {
                TextButton(onClick = { setFromColor(defaultColor) }) { Text("Theme default") }
                TextButton(onClick = onDismiss) { Text("Cancel") }
            }
        },
    )
}
