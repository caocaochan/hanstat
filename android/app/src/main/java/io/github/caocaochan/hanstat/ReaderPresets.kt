package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.readerPresetMakeId
import io.github.caocaochan.hanstat.readerbridge.readerPresetMatchesJson
import io.github.caocaochan.hanstat.readerbridge.readerPresetSanitizeJson
import io.github.caocaochan.hanstat.readerbridge.readerPresetSummary
import io.github.caocaochan.hanstat.readerbridge.syncMergeReaderPresetsJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

/**
 * Named, syncable Reader Settings Presets for Android Standard and E-Reader.
 *
 * Mirrors `crates/reading-core/src/presets.rs` 1:1 and delegates ID generation,
 * sanitization, active-state match detection, summary formatting, and LWW/tombstone
 * sync merging to the shared Rust UniFFI bridge.
 */
internal enum class PresetDevice(val wire: String, val label: String) {
    Desktop("desktop", "Desktop"),
    Mobile("mobile", "Phone"),
    Ereader("ereader", "E-Reader"),
    ;

    companion object {
        fun fromWire(s: String?): PresetDevice? = entries.firstOrNull { it.wire == s?.trim() }
    }
}

internal enum class PresetLayoutMode(val wire: String) {
    SinglePage("single_page"),
    TwoPageSpread("two_page_spread"),
    ContinuousScroll("continuous_scroll"),
    Vertical("vertical"),
    VisualNovel("visual_novel"),
    ;

    companion object {
        fun fromWire(s: String?): PresetLayoutMode =
            entries.firstOrNull { it.wire == s?.trim() } ?: SinglePage
    }
}

internal data class PresetScriptFonts(
    val script: String,
    val serif: String? = null,
    val sans: String? = null,
    val kai: String? = null,
    val bodyWeight: Int? = null,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("script", script)
        serif?.takeIf { it.isNotBlank() }?.let { put("serif", it) }
        sans?.takeIf { it.isNotBlank() }?.let { put("sans", it) }
        kai?.takeIf { it.isNotBlank() }?.let { put("kai", it) }
        bodyWeight?.takeIf { it in 100..900 }?.let { put("body_weight", it) }
    }

    companion object {
        fun fromJson(o: JSONObject?): PresetScriptFonts? {
            if (o == null) return null
            val sc = o.optString("script", "").trim()
            if (sc.isEmpty()) return null
            return PresetScriptFonts(
                script = sc,
                serif = o.optString("serif", "").trim().takeIf { it.isNotEmpty() },
                sans = o.optString("sans", "").trim().takeIf { it.isNotEmpty() },
                kai = o.optString("kai", "").trim().takeIf { it.isNotEmpty() },
                bodyWeight = if (o.has("body_weight") && !o.isNull("body_weight")) {
                    o.optInt("body_weight", 0).takeIf { it in 100..900 }
                } else null,
            )
        }
    }
}

internal data class PresetTheme(
    val id: String,
    val followAppTheme: Boolean = false,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("id", id)
        if (followAppTheme) put("follow_app_theme", true)
    }

    companion object {
        fun fromJson(o: JSONObject?): PresetTheme? {
            if (o == null) return null
            val id = o.optString("id", "").trim()
            val follow = o.optBoolean("follow_app_theme", false)
            if (id.isEmpty() && !follow) return null
            return PresetTheme(id = id, followAppTheme = follow)
        }
    }
}

internal data class PresetTypography(
    val sansDefault: Boolean = false,
    val fontSize: Int = 22,
    val lineSpacingHundredths: Int = 182,
    val paragraphSpacingHundredths: Int? = null,
    val useBookParagraphSpacing: Boolean = false,
    val noParagraphIndent: Boolean = false,
    val marginsHHundredths: Int = 100,
    val marginsVHundredths: Int = 100,
    val maxLineWidth: Int? = null,
    val showRuby: Boolean = true,
    val squeezePunct: Boolean = true,
    val latinGap: Boolean = true,
    val koBreaks: KoreanLineBreaks = KoreanLineBreaks.Auto,
    val koIndent: KoreanParagraphIndent = KoreanParagraphIndent.None,
    val latinHyphenation: LatinHyphenationMode = LatinHyphenationMode.Auto,
    val latinOpticalMargins: Boolean = true,
    val boldEnhancement: Int = 0,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        if (sansDefault) put("sans_default", true)
        put("font_size", fontSize.coerceIn(8, 96))
        put("line_spacing_hundredths", lineSpacingHundredths.coerceIn(120, 260))
        paragraphSpacingHundredths?.let { put("paragraph_spacing_hundredths", it.coerceIn(0, 250)) }
        if (useBookParagraphSpacing) put("use_book_paragraph_spacing", true)
        if (noParagraphIndent) put("no_paragraph_indent", true)
        put("margins_h_hundredths", marginsHHundredths.coerceIn(20, 320))
        put("margins_v_hundredths", marginsVHundredths.coerceIn(20, 270))
        maxLineWidth?.takeIf { it > 0 }?.let { put("max_line_width", it.coerceIn(360, 1120)) }
        put("show_ruby", showRuby)
        put("squeeze_punct", squeezePunct)
        put("latin_gap", latinGap)
        put("ko_breaks", koBreaks.toWire())
        put("ko_indent", koIndent.toWire())
        put("latin_hyphenation", latinHyphenation.toWire())
        put("latin_optical_margins", latinOpticalMargins)
        val clampedBold = boldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX)
        if (clampedBold > 0) put("bold_enhancement", clampedBold)
    }

    companion object {
        fun fromJson(o: JSONObject?): PresetTypography {
            if (o == null) return PresetTypography()
            return PresetTypography(
                sansDefault = o.optBoolean("sans_default", false),
                fontSize = o.optInt("font_size", 22).coerceIn(8, 96),
                lineSpacingHundredths = o.optInt("line_spacing_hundredths", 182).coerceIn(120, 260),
                paragraphSpacingHundredths = if (o.has("paragraph_spacing_hundredths") && !o.isNull("paragraph_spacing_hundredths")) {
                    o.optInt("paragraph_spacing_hundredths", 84).coerceIn(0, 250)
                } else null,
                useBookParagraphSpacing = o.optBoolean("use_book_paragraph_spacing", false),
                noParagraphIndent = o.optBoolean("no_paragraph_indent", false),
                marginsHHundredths = o.optInt("margins_h_hundredths", 100).coerceIn(20, 320),
                marginsVHundredths = o.optInt("margins_v_hundredths", 100).coerceIn(20, 270),
                maxLineWidth = if (o.has("max_line_width") && !o.isNull("max_line_width")) {
                    o.optInt("max_line_width", 0).takeIf { it > 0 }?.coerceIn(360, 1120)
                } else null,
                showRuby = o.optBoolean("show_ruby", true),
                squeezePunct = o.optBoolean("squeeze_punct", true),
                latinGap = o.optBoolean("latin_gap", true),
                koBreaks = koBreaksFromWire(o.optString("ko_breaks", "auto")),
                koIndent = koIndentFromWire(o.optString("ko_indent", "none")),
                latinHyphenation = latinHyphenationFromWire(o.optString("latin_hyphenation", "auto")),
                latinOpticalMargins = o.optBoolean("latin_optical_margins", true),
                boldEnhancement = o.optInt("bold_enhancement", 0).coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX),
            )
        }
    }
}

internal data class PresetLayout(
    val mode: PresetLayoutMode = PresetLayoutMode.SinglePage,
    val forceSpread: Boolean = false,
    val vnVertical: Boolean = false,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("mode", mode.wire)
        if (forceSpread) put("force_spread", true)
        if (vnVertical) put("vn_vertical", true)
    }

    companion object {
        fun fromJson(o: JSONObject?): PresetLayout {
            if (o == null) return PresetLayout()
            return PresetLayout(
                mode = PresetLayoutMode.fromWire(o.optString("mode", "single_page")),
                forceSpread = o.optBoolean("force_spread", false),
                vnVertical = o.optBoolean("vn_vertical", false),
            )
        }
    }
}

internal data class ReaderPreset(
    val id: String,
    val name: String,
    val device: PresetDevice? = null,
    val fonts: PresetScriptFonts? = null,
    val typography: PresetTypography = PresetTypography(),
    val layout: PresetLayout = PresetLayout(),
    val theme: PresetTheme? = null,
    val order: Int = 0,
    val updatedAt: Long = 0L,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("id", id)
        put("name", name)
        device?.let { put("device", it.wire) }
        fonts?.let { put("fonts", it.toJson()) }
        put("typography", typography.toJson())
        put("layout", layout.toJson())
        theme?.let { put("theme", it.toJson()) }
        if (order != 0) put("order", order)
        if (updatedAt != 0L) put("updated_at", updatedAt)
    }

    companion object {
        fun fromJson(o: JSONObject?): ReaderPreset? {
            if (o == null) return null
            val id = o.optString("id", "").trim()
            val name = o.optString("name", "").trim()
            if (id.isEmpty() || name.isEmpty()) return null
            return ReaderPreset(
                id = id,
                name = name,
                device = PresetDevice.fromWire(o.optString("device", "")),
                fonts = PresetScriptFonts.fromJson(o.optJSONObject("fonts")),
                typography = PresetTypography.fromJson(o.optJSONObject("typography")),
                layout = PresetLayout.fromJson(o.optJSONObject("layout")),
                theme = PresetTheme.fromJson(o.optJSONObject("theme")),
                order = o.optInt("order", 0).coerceAtLeast(0),
                updatedAt = o.optLong("updated_at", 0L).coerceAtLeast(0L),
            )
        }
    }
}

internal data class BookPresetMark(val presetId: String?, val at: Long) {
    fun toJson(): JSONObject = JSONObject().apply {
        presetId?.takeIf { it.isNotBlank() }?.let { put("preset_id", it) }
        if (at > 0L) put("at", at)
    }

    companion object {
        fun fromJson(o: JSONObject?): BookPresetMark? {
            if (o == null) return null
            val pid = if (o.has("preset_id") && !o.isNull("preset_id")) {
                o.optString("preset_id", "").trim().takeIf { it.isNotEmpty() }
            } else null
            return BookPresetMark(pid, o.optLong("at", 0L).coerceAtLeast(0L))
        }
    }
}

internal data class ReaderPresetsData(
    val presets: List<ReaderPreset> = emptyList(),
    val deleted: Map<String, Long> = emptyMap(),
    val bookPresets: Map<String, BookPresetMark> = emptyMap(),
) {
    val any: Boolean get() = presets.isNotEmpty() || deleted.isNotEmpty() || bookPresets.isNotEmpty()

    fun toJson(): JSONObject = JSONObject().apply {
        if (presets.isNotEmpty()) {
            put("presets", JSONArray().apply { presets.forEach { put(it.toJson()) } })
        }
        if (deleted.isNotEmpty()) {
            put("deleted", JSONObject().apply { deleted.forEach { (k, v) -> put(k, v) } })
        }
        if (bookPresets.isNotEmpty()) {
            put("book_presets", JSONObject().apply { bookPresets.forEach { (k, v) -> put(k, v.toJson()) } })
        }
    }

    companion object {
        fun fromJson(o: JSONObject?): ReaderPresetsData {
            if (o == null) return ReaderPresetsData()
            val presets = buildList {
                val arr = o.optJSONArray("presets")
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        ReaderPreset.fromJson(arr.optJSONObject(i))?.let(::add)
                    }
                }
            }.sortedWith(compareBy<ReaderPreset>({ it.order }, { it.name.lowercase() }, { it.id }))
            val deleted = buildMap {
                val delObj = o.optJSONObject("deleted")
                if (delObj != null) {
                    val keys = delObj.keys()
                    while (keys.hasNext()) {
                        val k = keys.next().trim()
                        val ts = delObj.optLong(k, 0L)
                        if (k.isNotEmpty() && ts > 0L) put(k, ts)
                    }
                }
            }
            val bookPresets = buildMap {
                val bpObj = o.optJSONObject("book_presets")
                if (bpObj != null) {
                    val keys = bpObj.keys()
                    while (keys.hasNext()) {
                        val k = keys.next().trim()
                        val mark = BookPresetMark.fromJson(bpObj.optJSONObject(k))
                        if (k.isNotEmpty() && mark != null) put(k, mark)
                    }
                }
            }
            return ReaderPresetsData(presets, deleted, bookPresets)
        }
    }
}

private fun KoreanLineBreaks.toWire(): String = when (this) {
    KoreanLineBreaks.Auto -> "auto"
    KoreanLineBreaks.Syllables -> "syllables"
    KoreanLineBreaks.Words -> "words"
}

private fun koBreaksFromWire(s: String): KoreanLineBreaks = when (s.trim().lowercase()) {
    "syllables" -> KoreanLineBreaks.Syllables
    "words" -> KoreanLineBreaks.Words
    else -> KoreanLineBreaks.Auto
}

private fun KoreanParagraphIndent.toWire(): String = when (this) {
    KoreanParagraphIndent.None -> "none"
    KoreanParagraphIndent.AfterHeading -> "after_heading"
    KoreanParagraphIndent.EveryParagraph -> "every_paragraph"
}

private fun koIndentFromWire(s: String): KoreanParagraphIndent = when (s.trim().lowercase()) {
    "after_heading", "afterheading" -> KoreanParagraphIndent.AfterHeading
    "every_paragraph", "everyparagraph" -> KoreanParagraphIndent.EveryParagraph
    else -> KoreanParagraphIndent.None
}

private fun LatinHyphenationMode.toWire(): String = when (this) {
    LatinHyphenationMode.Auto -> "auto"
    LatinHyphenationMode.Manual -> "manual"
    LatinHyphenationMode.Off -> "off"
}

private fun latinHyphenationFromWire(s: String): LatinHyphenationMode = when (s.trim().lowercase()) {
    "manual" -> LatinHyphenationMode.Manual
    "off" -> LatinHyphenationMode.Off
    else -> LatinHyphenationMode.Auto
}

internal fun scriptKeyFor(language: BookLanguage?): String? = when {
    language == null -> null
    language == BookLanguage.Simplified -> "zh-Hans"
    language == BookLanguage.Traditional -> "zh-Hant"
    language == BookLanguage.Japanese -> "ja"
    language == BookLanguage.Korean -> "ko"
    language.isLatin -> "latin"
    else -> null
}

internal fun bookLanguageForScript(script: String): BookLanguage? = when (script) {
    "zh-Hans" -> BookLanguage.Simplified
    "zh-Hant" -> BookLanguage.Traditional
    "ja" -> BookLanguage.Japanese
    "ko" -> BookLanguage.Korean
    "latin" -> BookLanguage.English
    else -> null
}

internal fun presetScriptBadge(script: String?): String = when (script) {
    "zh-Hans" -> "简"
    "zh-Hant" -> "繁"
    "ja" -> "JA"
    "ko" -> "KO"
    "latin" -> "Latin"
    else -> ""
}

internal fun presetScriptLabel(script: String?): String = when (script) {
    "zh-Hans" -> "Simplified Chinese"
    "zh-Hant" -> "Traditional Chinese"
    "ja" -> "Japanese"
    "ko" -> "Korean"
    "latin" -> "Latin"
    else -> "Book"
}

internal fun presetSpecimen(script: String?): String = when (script) {
    "zh-Hant" -> "夜讀 Aa"
    "ja" -> "夜読 あア"
    "ko" -> "야독 가나"
    "latin" -> "Reader Aa"
    else -> "夜读 Aa"
}

/** Persistent store for reader presets and per-book preset assignments. */
internal class ReaderPresetStore(context: Context) {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences("reader_presets", Context.MODE_PRIVATE)

    fun load(): ReaderPresetsData {
        val raw = prefs.getString("data", null) ?: return ReaderPresetsData()
        return runCatching { ReaderPresetsData.fromJson(JSONObject(raw)) }.getOrDefault(ReaderPresetsData())
    }

    fun save(data: ReaderPresetsData) {
        prefs.edit { putString("data", data.toJson().toString()) }
        version++
    }

    fun all(): List<ReaderPreset> = load().presets

    fun get(id: String): ReaderPreset? = load().presets.firstOrNull { it.id == id }

    /** The preset the default settings come from. For the one of a book see [ReaderDisplayStore.presetId]. */
    fun activePresetId(): String? = prefs.getString("active_preset_id", null)?.takeIf { it.isNotBlank() }

    fun setActivePresetId(id: String?) {
        prefs.edit {
            if (id.isNullOrBlank()) remove("active_preset_id") else putString("active_preset_id", id)
        }
        version++
    }

    fun bookPreset(bookId: String): ReaderPreset? {
        val data = load()
        val pid = data.bookPresets[bookId]?.presetId ?: return null
        return data.presets.firstOrNull { it.id == pid }
    }

    fun bookPresetId(bookId: String): String? = bookPreset(bookId)?.id

    fun nextOrder(): Int = (load().presets.maxOfOrNull { it.order } ?: -1) + 1

    fun makeId(name: String): String {
        val existing = load().presets.map { it.id }
        val now = System.currentTimeMillis().coerceAtLeast(1L).toULong()
        return runCatching { readerPresetMakeId(existing, name, now) }
            .getOrElse { "preset-${System.currentTimeMillis()}" }
    }

    fun upsert(rawPreset: ReaderPreset): ReaderPreset? {
        val sanitized = runCatching {
            val cleanedJson = readerPresetSanitizeJson(rawPreset.toJson().toString())
            ReaderPreset.fromJson(JSONObject(cleanedJson))
        }.getOrNull() ?: rawPreset
        if (sanitized.name.isBlank()) return null
        val now = System.currentTimeMillis().coerceAtLeast(1L)
        val id = sanitized.id.ifBlank { makeId(sanitized.name) }
        val stamped = sanitized.copy(id = id, updatedAt = now)
        val data = load()
        val nextPresets = data.presets.filterNot { it.id == id }.toMutableList()
        if (nextPresets.size >= 64) return null
        nextPresets.add(stamped)
        nextPresets.sortWith(compareBy<ReaderPreset>({ it.order }, { it.name.lowercase() }, { it.id }))
        val nextDeleted = data.deleted.toMutableMap().apply { remove(id) }
        save(data.copy(presets = nextPresets, deleted = nextDeleted))
        return stamped
    }

    fun delete(id: String): Boolean {
        val data = load()
        val nextPresets = data.presets.filterNot { it.id == id }
        if (nextPresets.size == data.presets.size) return false
        val nextDeleted = data.deleted.toMutableMap().apply {
            put(id, System.currentTimeMillis().coerceAtLeast(1L))
        }
        save(data.copy(presets = nextPresets, deleted = nextDeleted))
        if (activePresetId() == id) setActivePresetId(null)
        return true
    }

    fun duplicate(id: String): ReaderPreset? {
        val orig = get(id) ?: return null
        val copyName = "${orig.name} (copy)"
        return upsert(orig.copy(id = makeId(copyName), name = copyName, order = nextOrder()))
    }

    fun setBookPreset(bookId: String, presetId: String?) {
        val data = load()
        val nextLinks = data.bookPresets.toMutableMap()
        nextLinks[bookId] = BookPresetMark(presetId, System.currentTimeMillis().coerceAtLeast(1L))
        save(data.copy(bookPresets = nextLinks))
    }

    /** The preset of a book whose file was replaced. Other devices take it from the old one, too. */
    fun rekeyBook(oldId: String, newId: String) {
        val data = load()
        val mark = data.bookPresets[oldId] ?: return
        val links = data.bookPresets.toMutableMap()
        if (mark.presetId == null) links.remove(oldId) else {
            val at = maxOf(System.currentTimeMillis(), mark.at + 1)
            links[oldId] = BookPresetMark(null, at)
            if (links[newId]?.presetId == null) links[newId] = BookPresetMark(mark.presetId, at)
        }
        save(data.copy(bookPresets = links))
    }

    fun clearAll() {
        prefs.edit(commit = true) { clear() }
        version++
    }

    fun exportSyncJson(): JSONObject? {
        val data = load()
        return if (data.any) data.toJson() else null
    }

    fun mergeSyncJson(incoming: JSONObject): Boolean {
        val local = load().toJson().toString()
        val res = runCatching { syncMergeReaderPresetsJson(local, incoming.toString()) }.getOrNull()
            ?: return false
        if (!res.changed) return false
        val merged = runCatching { ReaderPresetsData.fromJson(JSONObject(res.json)) }.getOrNull()
            ?: return false
        save(merged)
        return true
    }

    companion object {
        var version by mutableIntStateOf(0)
            private set
    }
}

internal fun captureScriptFontsFromAndroid(context: Context, language: BookLanguage): PresetScriptFonts? {
    val key = scriptKeyFor(language) ?: return null
    ReaderTypefaces.init(context)
    val serif = ReaderTypefaces.relayed(ReaderFontSlot.Serif, language)?.takeIf { it.isNotBlank() }
        ?: ReaderTypefaces.chosen(ReaderFontSlot.Serif, language)?.family?.takeIf { it.isNotBlank() }
    val sans = ReaderTypefaces.relayed(ReaderFontSlot.Sans, language)?.takeIf { it.isNotBlank() }
        ?: ReaderTypefaces.chosen(ReaderFontSlot.Sans, language)?.family?.takeIf { it.isNotBlank() }
    val kai = if (language == BookLanguage.Simplified || language == BookLanguage.Traditional || language == BookLanguage.Japanese) {
        ReaderTypefaces.relayed(ReaderFontSlot.Kai, language)?.takeIf { it.isNotBlank() }
            ?: ReaderTypefaces.chosen(ReaderFontSlot.Kai, language)?.family?.takeIf { it.isNotBlank() }
    } else null
    val activeFam = serif ?: sans
    val weight = activeFam?.let { ReaderTypefaces.bodyWeight(it).takeIf { w -> w in 100..900 } }
    return PresetScriptFonts(script = key, serif = serif, sans = sans, kai = kai, bodyWeight = weight)
}

internal fun captureThemeFromAndroid(context: Context, display: ReaderDisplay): PresetTheme {
    if (display.theme == ReaderTheme.FollowApp) {
        return PresetTheme(id = "", followAppTheme = true)
    }
    display.theme.id?.let { builtInId ->
        return PresetTheme(id = builtInId, followAppTheme = false)
    }
    val themeStore = ReaderThemeStore(context)
    val matched = themeStore.all().firstOrNull {
        it.paper.equals(display.paper, ignoreCase = true) && it.ink.equals(display.ink, ignoreCase = true)
    }
    val id = matched?.let { themeStore.syncId(it.name) } ?: "paper"
    return PresetTheme(id = id, followAppTheme = false)
}

internal fun captureTypographyFromAndroid(layout: ReaderLayout): PresetTypography = PresetTypography(
    sansDefault = layout.font == ReaderFont.Sans,
    fontSize = layout.fontSize.roundToInt().coerceIn(8, 96),
    lineSpacingHundredths = (layout.effectiveLineSpacing * 100f).roundToInt().coerceIn(120, 260),
    paragraphSpacingHundredths = if (layout.bookDefaultParagraphSpacing) null
    else (layout.effectiveParagraphSpacing * 100f).roundToInt().coerceIn(0, 250),
    useBookParagraphSpacing = layout.bookDefaultParagraphSpacing,
    noParagraphIndent = layout.noParagraphIndent,
    marginsHHundredths = ((layout.effectiveMarginH / 20f) * 100f).roundToInt().coerceIn(20, 320),
    marginsVHundredths = ((layout.effectiveMarginV / 18f) * 100f).roundToInt().coerceIn(20, 270),
    maxLineWidth = layout.effectiveMaxLineWidthDp.takeIf { it > 0 }?.coerceIn(360, 1120),
    showRuby = layout.showRuby,
    squeezePunct = layout.squeezePunct,
    latinGap = layout.latinGap,
    koBreaks = layout.koBreaks,
    koIndent = layout.koIndent,
    latinHyphenation = layout.latinHyphenation,
    latinOpticalMargins = layout.latinOpticalMargins,
    boldEnhancement = if (BuildConfig.EREADER_BUILD) layout.effectiveBoldEnhancement else 0,
)

internal fun captureLayoutFromAndroid(layout: ReaderLayout): PresetLayout {
    val mode = when {
        layout.visualNovel -> PresetLayoutMode.VisualNovel
        layout.vertical -> PresetLayoutMode.Vertical
        layout.continuousScroll -> PresetLayoutMode.ContinuousScroll
        layout.spread -> PresetLayoutMode.TwoPageSpread
        else -> PresetLayoutMode.SinglePage
    }
    return PresetLayout(
        mode = mode,
        forceSpread = layout.forceSpread,
        vnVertical = layout.visualNovel && layout.vertical,
    )
}

internal fun capturePresetFromAndroid(
    context: Context,
    display: ReaderDisplay,
    language: BookLanguage?,
    name: String,
    includeTheme: Boolean,
    includeFonts: Boolean,
    device: PresetDevice?,
    existing: ReaderPreset? = null,
    order: Int = existing?.order ?: ReaderPresetStore(context).nextOrder(),
): ReaderPreset {
    val fonts = if (includeFonts && language != null) {
        val captured = captureScriptFontsFromAndroid(context, language)
        val activeFam = if (display.layout.font == ReaderFont.Sans) captured?.sans else captured?.serif
        val w = activeFam?.let { ReaderTypefaces.bodyWeight(it).takeIf { bw -> bw in 100..900 } }
        captured?.copy(bodyWeight = w)
    } else if (existing != null && includeFonts) {
        existing.fonts
    } else null

    // On E-Reader, preserve existing preset's colour theme untouched on update!
    val theme = when {
        BuildConfig.EREADER_BUILD -> existing?.theme
        includeTheme -> captureThemeFromAndroid(context, display)
        else -> null
    }
    // On Standard Android, preserve existing preset's e-reader bold enhancement untouched on update!
    val typography = captureTypographyFromAndroid(display.layout).let { t ->
        if (BuildConfig.EREADER_BUILD) t else t.copy(boldEnhancement = existing?.typography?.boldEnhancement ?: 0)
    }

    return ReaderPreset(
        id = existing?.id ?: ReaderPresetStore(context).makeId(name),
        name = name.trim(),
        device = device,
        fonts = fonts,
        typography = typography,
        layout = captureLayoutFromAndroid(display.layout),
        theme = theme,
        order = order,
        updatedAt = System.currentTimeMillis().coerceAtLeast(1L),
    )
}

/**
 * Apply [preset] onto [base] display (returning the new [ReaderDisplay]).
 * Also applies [preset.fonts] into [ReaderTypefaces] when [applyFonts] is true,
 * returning any font family names that were not installed on this device.
 */
internal fun applyPresetToAndroidDisplay(
    context: Context,
    preset: ReaderPreset,
    base: ReaderDisplay,
    installedFonts: List<InstalledFont>? = null,
    applyFonts: Boolean = true,
): Pair<ReaderDisplay, List<String>> {
    val t = preset.typography
    val l = preset.layout
    val marginH = ((t.marginsHHundredths / 100f) * 20f).roundToInt().coerceIn(4, 64)
    val marginV = ((t.marginsVHundredths / 100f) * 18f).roundToInt().coerceIn(4, 48)
    val spacingBucket = when {
        t.lineSpacingHundredths <= 170 -> ReaderSpacing.Compact
        t.lineSpacingHundredths >= 195 -> ReaderSpacing.Open
        else -> ReaderSpacing.Standard
    }
    val marginsBucket = when {
        t.marginsHHundredths <= 82 -> ReaderMargins.Narrow
        t.marginsHHundredths >= 122 -> ReaderMargins.Wide
        else -> ReaderMargins.Standard
    }
    val nextLayout = base.layout.copy(
        font = if (t.sansDefault) ReaderFont.Sans else ReaderFont.Serif,
        fontSize = t.fontSize.toFloat().coerceIn(ReaderTextSizes),
        spacing = spacingBucket,
        margins = marginsBucket,
        lineSpacing = (t.lineSpacingHundredths / 100f).coerceIn(1.2f, 2.6f),
        paragraphSpacing = if (t.useBookParagraphSpacing) -1f
        else ((t.paragraphSpacingHundredths ?: (spacingBucket.paragraphs * 100f).roundToInt()) / 100f).coerceIn(0f, 2.0f),
        marginH = marginH,
        marginV = marginV,
        maxLineWidthDp = t.maxLineWidth?.coerceIn(360, 960) ?: 0,
        vertical = l.mode == PresetLayoutMode.Vertical || (l.mode == PresetLayoutMode.VisualNovel && l.vnVertical),
        spread = l.mode == PresetLayoutMode.TwoPageSpread,
        continuousScroll = l.mode == PresetLayoutMode.ContinuousScroll,
        visualNovel = l.mode == PresetLayoutMode.VisualNovel,
        forceSpread = l.forceSpread,
        showRuby = t.showRuby,
        squeezePunct = t.squeezePunct,
        latinGap = t.latinGap,
        koBreaks = t.koBreaks,
        koIndent = t.koIndent,
        latinHyphenation = t.latinHyphenation,
        latinOpticalMargins = t.latinOpticalMargins,
        noParagraphIndent = t.noParagraphIndent,
        boldEnhancement = if (BuildConfig.EREADER_BUILD) t.boldEnhancement.coerceIn(0, EINK_BOLD_ENHANCEMENT_MAX) else base.layout.boldEnhancement,
    )

    val missingFonts = mutableListOf<String>()
    if (applyFonts && preset.fonts != null) {
        val lang = bookLanguageForScript(preset.fonts.script)
        if (lang != null) {
            ReaderTypefaces.init(context)
            val avail = installedFonts ?: runCatching { ReaderFontStore(context).scan() }.getOrDefault(emptyList())
            val slots = listOf(
                ReaderFontSlot.Serif to preset.fonts.serif,
                ReaderFontSlot.Sans to preset.fonts.sans,
                ReaderFontSlot.Kai to preset.fonts.kai,
            )
            var fontsChanged = false
            for ((slot, fam) in slots) {
                if (slot == ReaderFontSlot.Kai && lang != BookLanguage.Simplified && lang != BookLanguage.Traditional && lang != BookLanguage.Japanese) continue
                if (fam.isNullOrBlank()) {
                    if (ReaderTypefaces.chosen(slot, lang) != null || ReaderTypefaces.relayed(slot, lang) != null) fontsChanged = true
                    ReaderTypefaces.choose(context, slot, lang, null)
                } else {
                    val matched = avail.firstOrNull { it.name.equals(fam, ignoreCase = true) }
                    if (matched != null) {
                        if (ReaderTypefaces.chosen(slot, lang)?.family != matched.info.name || ReaderTypefaces.relayed(slot, lang) != null) fontsChanged = true
                        ReaderTypefaces.choose(context, slot, lang, ChosenFont(matched.info.name, matched.info.faces))
                    } else {
                        ReaderTypefaces.syncFontWireKey(slot, lang)?.let { wk ->
                            if (ReaderTypefaces.relayed(slot, lang) != fam) fontsChanged = true
                            ReaderTypefaces.setRelayed(context, wk, fam)
                        }
                        if (avail.isNotEmpty() && fam !in missingFonts) {
                            missingFonts.add(fam)
                        }
                    }
                }
            }
            if (fontsChanged) SyncHooks.touchSettingTs(context, "reader_prefs")
            val activeFam = if (t.sansDefault) preset.fonts.sans else preset.fonts.serif
            if (!activeFam.isNullOrBlank()) {
                ReaderTypefaces.setBodyWeight(context, activeFam, preset.fonts.bodyWeight ?: 0)
            }
        }
    }

    var nextDisplay = base.copy(layout = nextLayout)
    if (!BuildConfig.EREADER_BUILD && preset.theme != null) {
        val th = preset.theme
        nextDisplay = when {
            th.followAppTheme -> nextDisplay.copy(theme = ReaderTheme.FollowApp)
            else -> {
                val builtIn = ReaderTheme.byId(th.id)
                if (builtIn != null) {
                    nextDisplay.copy(theme = builtIn)
                } else {
                    val custom = ReaderThemeStore(context).all().firstOrNull {
                        ReaderThemeStore(context).syncId(it.name) == th.id
                    }
                    if (custom != null) {
                        nextDisplay.copy(
                            theme = ReaderTheme.Custom,
                            paper = custom.paper,
                            ink = custom.ink,
                            customColors = custom.colors,
                        )
                    } else nextDisplay
                }
            }
        }
    }
    return nextDisplay to missingFonts
}

internal fun resolvePresetThemeName(context: Context, preset: ReaderPreset): String? {
    if (BuildConfig.EREADER_BUILD) return null
    val th = preset.theme ?: return null
    if (th.followAppTheme) return "Follow app"
    ReaderTheme.byId(th.id)?.let { return it.title }
    val store = ReaderThemeStore(context)
    store.all().firstOrNull { store.syncId(it.name) == th.id }?.let { return it.name }
    return th.id.takeIf { it.isNotBlank() }
}

internal fun resolvePresetPreviewColors(
    context: Context,
    preset: ReaderPreset,
    fallbackPage: Color,
    fallbackInk: Color,
    fallbackAccent: Color,
    appDark: Boolean,
): Triple<Color, Color, Color> {
    if (BuildConfig.EREADER_BUILD || preset.theme == null) {
        return Triple(fallbackPage, fallbackInk, fallbackAccent)
    }
    val th = preset.theme
    if (th.followAppTheme) {
        val r = (if (appDark) ReaderTheme.CatppuccinMocha else ReaderTheme.CatppuccinLatte).colors
        if (r != null) return Triple(r.page, r.ink, r.accent)
    }
    ReaderTheme.byId(th.id)?.colors?.let { return Triple(it.page, it.ink, it.accent) }
    val store = ReaderThemeStore(context)
    val custom = store.all().firstOrNull { store.syncId(it.name) == th.id }
    if (custom != null) {
        val page = parsePageColor(custom.paper) ?: fallbackPage
        val ink = parsePageColor(custom.ink) ?: fallbackInk
        val accent = parsePageColor(custom.colors.accent) ?: fallbackAccent
        return Triple(page, ink, accent)
    }
    return Triple(fallbackPage, fallbackInk, fallbackAccent)
}

internal fun presetMatchesAndroidDisplay(
    context: Context,
    preset: ReaderPreset,
    display: ReaderDisplay,
    language: BookLanguage?,
    installedFamilies: List<String>,
): Boolean {
    val activeFonts = language?.let { lang ->
        captureScriptFontsFromAndroid(context, lang)?.let { f ->
            val activeFam = if (display.layout.font == ReaderFont.Sans) f.sans else f.serif
            val w = activeFam?.let { ReaderTypefaces.bodyWeight(it).takeIf { bw -> bw in 100..900 } }
            f.copy(bodyWeight = w)
        }
    }
    val activeObj = JSONObject().apply {
        put("typography", captureTypographyFromAndroid(display.layout).toJson())
        put("layout", captureLayoutFromAndroid(display.layout).toJson())
        put("theme", captureThemeFromAndroid(context, display).toJson())
        activeFonts?.let { put("fonts", it.toJson()) }
        if (installedFamilies.isNotEmpty()) put("installed_families", JSONArray(installedFamilies))
    }
    return runCatching {
        readerPresetMatchesJson(preset.toJson().toString(), activeObj.toString(), BuildConfig.EREADER_BUILD)
    }.getOrDefault(false)
}

internal fun presetSummaryForAndroid(context: Context, preset: ReaderPreset): String {
    val themeName = resolvePresetThemeName(context, preset)
    return runCatching { readerPresetSummary(preset.toJson().toString(), themeName) }
        .getOrElse { "${preset.typography.fontSize} · ${preset.layout.mode.wire}" }
}

/**
 * Standard Android presets strip rendered at the top of `ReadingAppearancePanel`.
 */
@Composable
internal fun ReaderPresetsStrip(
    display: ReaderDisplay,
    language: BookLanguage?,
    bookId: String?,
    onApplyGlobal: (ReaderPreset, List<String>) -> Unit,
    onToggleBookPreset: ((ReaderPreset) -> Unit)? = null,
    onClearBookPreset: (() -> Unit)? = null,
    onToast: ((String) -> Unit)? = null,
) {
    val context = LocalContext.current
    val p = LocalYedu.current
    val store = remember(context) { ReaderPresetStore(context) }
    val version = ReaderPresetStore.version
    val fontVersion = ReaderTypefaces.version
    val data = remember(store, version) { store.load() }
    val presets = data.presets
    val bookPresetId = remember(data, bookId) { bookId?.let(store::bookPresetId) }
    val activePreset = remember(data, version, display, bookId) {
        val id = if (bookId != null) ReaderDisplayStore(context, bookId).presetId() else store.activePresetId()
        presets.firstOrNull { it.id == id }
    }
    val isBookBound = bookPresetId != null && activePreset?.id == bookPresetId

    var installedFonts by remember { mutableStateOf<List<InstalledFont>>(emptyList()) }
    LaunchedEffect(context, fontVersion) {
        installedFonts = withContext(Dispatchers.IO) {
            runCatching { ReaderFontStore(context).scan() }.getOrDefault(emptyList())
        }
    }
    val installedNames = remember(installedFonts) { installedFonts.map { it.name } }
    val isModified = remember(activePreset, display, language, installedNames, fontVersion) {
        activePreset != null && !presetMatchesAndroidDisplay(context, activePreset, display, language, installedNames)
    }

    var filterThisDevice by rememberSaveable { mutableStateOf(false) }
    var editorTarget by remember { mutableStateOf<PresetDialogMode?>(null) }

    val hasDeviceTags = remember(presets) { presets.any { it.device != null } }
    val visiblePresets = remember(presets, filterThisDevice) {
        if (!filterThisDevice) presets
        else presets.filter { it.device == null || it.device == PresetDevice.Mobile }
    }

    Column(
        modifier = Modifier.fillMaxWidth().padding(bottom = 6.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Presets", style = MaterialTheme.typography.titleSmall, color = p.text)
                if (isBookBound) {
                    Text(
                        "Book",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.accentText,
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(p.accent.copy(alpha = 0.16f))
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    )
                }
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (hasDeviceTags) {
                    Text(
                        if (filterThisDevice) "Phone" else "All",
                        style = MaterialTheme.typography.labelMedium,
                        color = if (filterThisDevice) p.accentText else p.muted,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .background(p.surface)
                            .border(1.dp, if (filterThisDevice) p.accent else p.border, RoundedCornerShape(8.dp))
                            .clickable(role = Role.Button) { filterThisDevice = !filterThisDevice }
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }
                Row(
                    modifier = Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .background(p.accent.copy(alpha = 0.15f))
                        .border(1.dp, p.accent, RoundedCornerShape(8.dp))
                        .clickable(role = Role.Button) { editorTarget = PresetDialogMode.Create }
                        .padding(horizontal = 9.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Symbol(Glyph.Add, p.accentText, 14)
                    Text("Save", style = MaterialTheme.typography.labelMedium, color = p.accentText)
                }
            }
        }

        if (presets.isEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(p.surface)
                    .border(1.dp, p.border, RoundedCornerShape(12.dp))
                    .clickable(role = Role.Button) { editorTarget = PresetDialogMode.Create }
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Symbol(Glyph.PageLayout, p.muted, 18)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text("Save current as preset", style = MaterialTheme.typography.titleSmall, color = p.text)
                    Text(
                        "Save font, size, spacing, layout, and optional theme to switch in one tap.",
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                    )
                }
                Symbol(Glyph.Add, p.accentText, 18)
            }
        } else {
            LazyRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                contentPadding = PaddingValues(vertical = 2.dp),
            ) {
                items(visiblePresets, key = { it.id }) { preset ->
                    val isSelected = activePreset?.id == preset.id
                    val isThisBook = bookPresetId == preset.id
                    val (cardBg, cardInk, cardAccent) = resolvePresetPreviewColors(
                        context, preset, p.base, p.text, p.accent, p.dark,
                    )
                    val summary = remember(preset, version) { presetSummaryForAndroid(context, preset) }
                    var menuOpen by remember { mutableStateOf(false) }

                    Box {
                        Column(
                            modifier = Modifier
                                .width(158.dp)
                                .clip(RoundedCornerShape(12.dp))
                                .background(p.surface)
                                .border(
                                    width = if (isSelected) 2.dp else 1.dp,
                                    color = if (isSelected) p.accent else p.border,
                                    shape = RoundedCornerShape(12.dp),
                                )
                                .clickable(role = Role.Button) {
                                    val (next, missing) = applyPresetToAndroidDisplay(
                                        context, preset, display, installedFonts,
                                    )
                                    store.setActivePresetId(preset.id)
                                    onApplyGlobal(preset, missing)
                                    if (missing.isNotEmpty()) {
                                        onToast?.invoke("Applied “${preset.name}” (font ${missing.joinToString()} not installed)")
                                    }
                                    // Trigger display update handled by callback
                                    val _unused = next
                                }
                                .padding(10.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Box(
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(cardBg)
                                        .border(1.dp, if (preset.theme != null) cardAccent else p.border, RoundedCornerShape(6.dp))
                                        .padding(horizontal = 8.dp, vertical = 3.dp),
                                ) {
                                    Text(
                                        presetSpecimen(preset.fonts?.script),
                                        style = MaterialTheme.typography.labelMedium,
                                        fontWeight = FontWeight.SemiBold,
                                        color = cardInk,
                                        maxLines = 1,
                                    )
                                }
                                Box(
                                    modifier = Modifier
                                        .size(26.dp)
                                        .clip(RoundedCornerShape(6.dp))
                                        .clickable(role = Role.Button) { menuOpen = true },
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Symbol(Glyph.More, p.muted, 15)
                                }
                            }
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    preset.name,
                                    style = MaterialTheme.typography.titleSmall,
                                    color = if (isSelected) p.accentText else p.text,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f, fill = false),
                                )
                                val sb = presetScriptBadge(preset.fonts?.script)
                                if (sb.isNotEmpty()) {
                                    Text(sb, style = MaterialTheme.typography.labelSmall, color = p.muted)
                                }
                            }
                            Text(
                                if (isThisBook) "This book · $summary" else summary,
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }

                        DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                            if (bookId != null && onToggleBookPreset != null) {
                                DropdownMenuItem(
                                    text = { Text(if (isThisBook) "Use global defaults" else "Use for this book") },
                                    onClick = {
                                        menuOpen = false
                                        if (isThisBook) onClearBookPreset?.invoke()
                                        else onToggleBookPreset(preset)
                                    },
                                )
                            }
                            DropdownMenuItem(
                                text = { Text("Update from current") },
                                onClick = {
                                    menuOpen = false
                                    val updated = capturePresetFromAndroid(
                                        context, display, language, preset.name,
                                        includeTheme = preset.theme != null,
                                        includeFonts = preset.fonts != null && (language == null || scriptKeyFor(language) == preset.fonts.script),
                                        device = preset.device,
                                        existing = preset,
                                    )
                                    store.upsert(updated)
                                    onToast?.invoke("Updated “${preset.name}”")
                                },
                            )
                            DropdownMenuItem(
                                text = { Text("Edit name & options") },
                                onClick = {
                                    menuOpen = false
                                    editorTarget = PresetDialogMode.Edit(preset)
                                },
                            )
                            DropdownMenuItem(
                                text = { Text("Duplicate") },
                                onClick = {
                                    menuOpen = false
                                    store.duplicate(preset.id)?.let { onToast?.invoke("Duplicated as “${it.name}”") }
                                },
                            )
                            DropdownMenuItem(
                                text = { Text("Delete", color = p.red) },
                                onClick = {
                                    menuOpen = false
                                    store.delete(preset.id)
                                    if (isThisBook) onClearBookPreset?.invoke()
                                    onToast?.invoke("Deleted “${preset.name}”")
                                },
                            )
                        }
                    }
                }
            }
        }

        if (activePreset != null && (isModified || isBookBound)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(p.surface)
                    .border(1.dp, p.border, RoundedCornerShape(10.dp))
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    buildString {
                        append(activePreset.name)
                        if (isModified) append(" · Modified")
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = p.text,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (isModified) {
                    Text(
                        "Update",
                        style = MaterialTheme.typography.labelMedium,
                        color = p.accentText,
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(p.accent.copy(alpha = 0.16f))
                            .clickable(role = Role.Button) {
                                val updated = capturePresetFromAndroid(
                                    context, display, language, activePreset.name,
                                    includeTheme = activePreset.theme != null,
                                    includeFonts = activePreset.fonts != null && (language == null || scriptKeyFor(language) == activePreset.fonts.script),
                                    device = activePreset.device,
                                    existing = activePreset,
                                )
                                store.upsert(updated)
                                onToast?.invoke("Updated “${activePreset.name}”")
                            }
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }
                if (isBookBound && onClearBookPreset != null) {
                    Text(
                        "Use global",
                        style = MaterialTheme.typography.labelMedium,
                        color = p.muted,
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .clickable(role = Role.Button) { onClearBookPreset() }
                            .padding(horizontal = 6.dp, vertical = 4.dp),
                    )
                }
            }
        }
    }

    editorTarget?.let { mode ->
        ReaderPresetEditorDialog(
            mode = mode,
            display = display,
            language = language,
            bookId = bookId,
            store = store,
            onDismiss = { editorTarget = null },
            onSaved = { saved, assignedToBook ->
                editorTarget = null
                if (assignedToBook && bookId != null && onToggleBookPreset != null) {
                    onToggleBookPreset(saved)
                } else if (mode is PresetDialogMode.Create) {
                    if (bookId != null) ReaderDisplayStore(context, bookId).adoptPreset(saved.id, display)
                    else store.setActivePresetId(saved.id)
                }
                onToast?.invoke("Saved preset “${saved.name}”")
            },
        )
    }
}

/**
 * Monochrome paged Presets section for Android E-Reader (`EInkAppearanceTabs`).
 * Never renders colour swatches, animations, or dimmed scrims; preserves any
 * preset colour theme verbatim on update so Desktop/Phone themes survive sync.
 */
@Composable
internal fun EInkPresetsContent(
    display: ReaderDisplay,
    language: BookLanguage?,
    bookId: String?,
    onApplyGlobal: (ReaderPreset, List<String>) -> Unit,
    onToggleBookPreset: ((ReaderPreset) -> Unit)? = null,
    onClearBookPreset: (() -> Unit)? = null,
) {
    val context = LocalContext.current
    val p = LocalYedu.current
    val store = remember(context) { ReaderPresetStore(context) }
    val version = ReaderPresetStore.version
    val fontVersion = ReaderTypefaces.version
    val data = remember(store, version) { store.load() }
    val presets = data.presets
    val bookPresetId = remember(data, bookId) { bookId?.let(store::bookPresetId) }
    val activePreset = remember(data, version, display, bookId) {
        val id = if (bookId != null) ReaderDisplayStore(context, bookId).presetId() else store.activePresetId()
        presets.firstOrNull { it.id == id }
    }
    val isBookBound = bookPresetId != null && activePreset?.id == bookPresetId

    var installedFonts by remember { mutableStateOf<List<InstalledFont>>(emptyList()) }
    LaunchedEffect(context, fontVersion) {
        installedFonts = withContext(Dispatchers.IO) {
            runCatching { ReaderFontStore(context).scan() }.getOrDefault(emptyList())
        }
    }
    val installedNames = remember(installedFonts) { installedFonts.map { it.name } }
    val isModified = remember(activePreset, display, language, installedNames, fontVersion) {
        activePreset != null && !presetMatchesAndroidDisplay(context, activePreset, display, language, installedNames)
    }

    var filterEreader by rememberSaveable { mutableStateOf(false) }
    var editorTarget by remember { mutableStateOf<PresetDialogMode?>(null) }
    var managingPreset by remember { mutableStateOf<ReaderPreset?>(null) }

    val hasDeviceTags = remember(presets) { presets.any { it.device != null } }
    val visiblePresets = remember(presets, filterEreader) {
        if (!filterEreader) presets
        else presets.filter { it.device == null || it.device == PresetDevice.Ereader }
    }

    Row(
        modifier = Modifier.fillMaxWidth().pageRow(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .weight(1f)
                .clip(RoundedCornerShape(8.dp))
                .background(p.text)
                .clickable(role = Role.Button) { editorTarget = PresetDialogMode.Create }
                .padding(horizontal = 12.dp, vertical = 10.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text("Save current as preset", style = MaterialTheme.typography.labelLarge, color = p.base)
        }
        if (activePreset != null && isModified) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .border(2.dp, p.text, RoundedCornerShape(8.dp))
                    .clickable(role = Role.Button) {
                        val updated = capturePresetFromAndroid(
                            context, display, language, activePreset.name,
                            includeTheme = activePreset.theme != null,
                            includeFonts = activePreset.fonts != null && (language == null || scriptKeyFor(language) == activePreset.fonts.script),
                            device = activePreset.device,
                            existing = activePreset,
                        )
                        store.upsert(updated)
                    }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    "Update “${activePreset.name}”",
                    Modifier.widthIn(max = 180.dp),
                    style = MaterialTheme.typography.labelLarge, color = p.text,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }

    if (isBookBound && onClearBookPreset != null) {
        ActionRow(
            "Book preset: ${activePreset.name}",
            "Tap to return this book to global defaults",
            Glyph.Pin,
            showChevron = false,
            onClick = onClearBookPreset,
        )
    }

    if (hasDeviceTags) {
        EInkChoices("Show", listOf(false to "All", true to "E-Reader"), filterEreader) {
            filterEreader = it
        }
    }

    if (visiblePresets.isEmpty()) {
        Text(
            "No presets saved yet. Tune your text size, font, spacing, and layout, then tap “Save current as preset”.",
            style = MaterialTheme.typography.bodyMedium,
            color = p.muted,
            modifier = Modifier.fillMaxWidth().pageRow().padding(vertical = 8.dp),
        )
    } else {
        for (preset in visiblePresets) {
            val isSelected = activePreset?.id == preset.id
            val isThisBook = bookPresetId == preset.id
            val summary = presetSummaryForAndroid(context, preset)
            val badgeParts = buildList {
                val sb = presetScriptBadge(preset.fonts?.script)
                if (sb.isNotEmpty()) add(sb)
                preset.device?.label?.let(::add)
                if (isThisBook) add("This book")
                if (isSelected && isModified) add("Modified")
            }
            val bg = if (isSelected) p.text else p.base
            val fg = if (isSelected) p.base else p.text
            val subFg = if (isSelected) p.base else p.muted
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .pageRow()
                    .clip(RoundedCornerShape(8.dp))
                    .background(bg)
                    .border(if (isSelected) 2.dp else 1.dp, p.text, RoundedCornerShape(8.dp))
                    .clickable(role = Role.Button) {
                        val (_, missing) = applyPresetToAndroidDisplay(context, preset, display, installedFonts)
                        store.setActivePresetId(preset.id)
                        onApplyGlobal(preset, missing)
                    }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        if (badgeParts.isEmpty()) preset.name else "${preset.name} (${badgeParts.joinToString(" · ")})",
                        style = MaterialTheme.typography.titleSmall,
                        color = fg,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        summary,
                        style = MaterialTheme.typography.bodySmall,
                        color = subFg,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .border(1.dp, fg, RoundedCornerShape(6.dp))
                        .clickable(role = Role.Button) { managingPreset = preset }
                        .padding(horizontal = 8.dp, vertical = 6.dp),
                ) {
                    Text("Edit", style = MaterialTheme.typography.labelMedium, color = fg)
                }
            }
        }
    }

    managingPreset?.let { target ->
        val isThisBook = bookPresetId == target.id
        Dialog(
            onDismissRequest = { managingPreset = null },
            properties = DialogProperties(usePlatformDefaultWidth = true),
        ) {
            NoDim()
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(p.base)
                    .border(2.dp, p.text, RoundedCornerShape(10.dp))
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(target.name, style = MaterialTheme.typography.titleMedium, color = p.text)
                if (bookId != null && onToggleBookPreset != null) {
                    ActionRow(
                        if (isThisBook) "Use global defaults for this book" else "Use for this book only",
                        null,
                        Glyph.Pin,
                        showChevron = false,
                        onClick = {
                            managingPreset = null
                            if (isThisBook) onClearBookPreset?.invoke() else onToggleBookPreset(target)
                        },
                    )
                }
                ActionRow(
                    "Update from current settings",
                    if (target.theme != null) "Keeps colour theme for desktop & phone" else null,
                    Glyph.Refresh,
                    showChevron = false,
                    onClick = {
                        managingPreset = null
                        val updated = capturePresetFromAndroid(
                            context, display, language, target.name,
                            includeTheme = target.theme != null,
                            includeFonts = target.fonts != null && (language == null || scriptKeyFor(language) == target.fonts.script),
                            device = target.device,
                            existing = target,
                        )
                        store.upsert(updated)
                    },
                )
                ActionRow(
                    "Rename & device tag",
                    null,
                    Glyph.Edit,
                    showChevron = false,
                    onClick = {
                        managingPreset = null
                        editorTarget = PresetDialogMode.Edit(target)
                    },
                )
                ActionRow(
                    "Duplicate",
                    null,
                    Glyph.Copy,
                    showChevron = false,
                    onClick = {
                        managingPreset = null
                        store.duplicate(target.id)
                    },
                )
                ActionRow(
                    "Delete preset",
                    null,
                    Glyph.Delete,
                    showChevron = false,
                    onClick = {
                        managingPreset = null
                        store.delete(target.id)
                        if (isThisBook) onClearBookPreset?.invoke()
                    },
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    OutlinedButton(onClick = { managingPreset = null }) { Text("Close") }
                }
            }
        }
    }

    editorTarget?.let { mode ->
        ReaderPresetEditorDialog(
            mode = mode,
            display = display,
            language = language,
            bookId = bookId,
            store = store,
            onDismiss = { editorTarget = null },
            onSaved = { saved, assignedToBook ->
                editorTarget = null
                if (assignedToBook && bookId != null && onToggleBookPreset != null) {
                    onToggleBookPreset(saved)
                } else if (mode is PresetDialogMode.Create) {
                    if (bookId != null) ReaderDisplayStore(context, bookId).adoptPreset(saved.id, display)
                    else store.setActivePresetId(saved.id)
                }
            },
        )
    }
}

internal sealed class PresetDialogMode {
    data object Create : PresetDialogMode()
    data class Edit(val preset: ReaderPreset) : PresetDialogMode()
}

@Composable
private fun ReaderPresetEditorDialog(
    mode: PresetDialogMode,
    display: ReaderDisplay,
    language: BookLanguage?,
    bookId: String?,
    store: ReaderPresetStore,
    onDismiss: () -> Unit,
    onSaved: (ReaderPreset, Boolean) -> Unit,
) {
    val context = LocalContext.current
    val p = LocalYedu.current
    val existing = (mode as? PresetDialogMode.Edit)?.preset
    val isEdit = existing != null
    var name by remember(mode) {
        mutableStateOf(existing?.name ?: "Preset ${store.all().size + 1}")
    }
    var includeTheme by remember(mode) {
        mutableStateOf(existing?.let { it.theme != null } ?: !BuildConfig.EREADER_BUILD)
    }
    var includeFonts by remember(mode) {
        mutableStateOf(existing?.let { it.fonts != null } ?: (language != null))
    }
    var device by remember(mode) { mutableStateOf(existing?.device) }
    var assignToBook by remember(mode) { mutableStateOf(false) }

    val scriptLabel = presetScriptLabel(scriptKeyFor(language) ?: existing?.fonts?.script)

    fun commit() {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) return
        val preset = if (existing != null) {
            val nextTheme = when {
                BuildConfig.EREADER_BUILD -> existing.theme
                includeTheme -> existing.theme ?: captureThemeFromAndroid(context, display)
                else -> null
            }
            val nextFonts = when {
                !includeFonts -> null
                existing.fonts != null -> existing.fonts
                language != null -> captureScriptFontsFromAndroid(context, language)
                else -> null
            }
            existing.copy(
                name = trimmed,
                device = device,
                theme = nextTheme,
                fonts = nextFonts,
            )
        } else {
            capturePresetFromAndroid(
                context = context,
                display = display,
                language = language,
                name = trimmed,
                includeTheme = includeTheme,
                includeFonts = includeFonts,
                device = device,
            )
        }
        val saved = store.upsert(preset) ?: return
        onSaved(saved, !isEdit && assignToBook)
    }

    if (BuildConfig.EREADER_BUILD) {
        Dialog(onDismissRequest = onDismiss) {
            NoDim()
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(p.base)
                    .border(2.dp, p.text, RoundedCornerShape(10.dp))
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    if (isEdit) "Edit preset" else "Save current as preset",
                    style = MaterialTheme.typography.titleMedium,
                    color = p.text,
                )
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Preset name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (language != null || existing?.fonts != null) {
                    EInkToggleRow("Include $scriptLabel fonts", null, includeFonts) { includeFonts = it }
                }
                EInkChoices(
                    "Device label",
                    listOf(
                        null to "All",
                        PresetDevice.Desktop to "Desktop",
                        PresetDevice.Mobile to "Phone",
                        PresetDevice.Ereader to "E-Reader",
                    ),
                    device,
                ) { device = it }
                if (!isEdit && bookId != null) {
                    EInkToggleRow("Assign to this book only", null, assignToBook) { assignToBook = it }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                ) {
                    OutlinedButton(onClick = onDismiss) { Text("Cancel") }
                    Button(onClick = ::commit, enabled = name.isNotBlank()) { Text("Save") }
                }
            }
        }
    } else {
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text(if (isEdit) "Edit preset" else "Save current as preset") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it },
                        label = { Text("Preset name") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    ReaderSwitch("Include colour theme", includeTheme, { includeTheme = it })
                    if (language != null || existing?.fonts != null) {
                        ReaderSwitch("Include $scriptLabel fonts", includeFonts, { includeFonts = it })
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text("Device label (optional)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            for ((dev, lbl) in listOf(
                                null to "All",
                                PresetDevice.Desktop to "PC",
                                PresetDevice.Mobile to "Phone",
                                PresetDevice.Ereader to "E-Ink",
                            )) {
                                val on = device == dev
                                Box(
                                    modifier = Modifier
                                        .weight(1f)
                                        .clip(RoundedCornerShape(8.dp))
                                        .background(if (on) p.accent.copy(alpha = 0.16f) else p.surface)
                                        .border(1.dp, if (on) p.accent else p.border, RoundedCornerShape(8.dp))
                                        .clickable(role = Role.RadioButton) { device = dev }
                                        .padding(vertical = 6.dp),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Text(
                                        lbl,
                                        style = MaterialTheme.typography.labelMedium,
                                        color = if (on) p.accentText else p.muted,
                                        maxLines = 1,
                                    )
                                }
                            }
                        }
                    }
                    if (!isEdit && bookId != null) {
                        ReaderSwitch("Assign to this book only", assignToBook, { assignToBook = it })
                    }
                }
            },
            confirmButton = {
                Button(onClick = ::commit, enabled = name.isNotBlank()) { Text("Save") }
            },
            dismissButton = {
                TextButton(onClick = onDismiss) { Text("Cancel") }
            },
        )
    }
}
