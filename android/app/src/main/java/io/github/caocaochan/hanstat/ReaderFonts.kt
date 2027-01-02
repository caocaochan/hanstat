package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Typeface
import android.graphics.fonts.Font
import android.graphics.fonts.FontFamily as PlatformFontFamily
import android.graphics.fonts.FontStyle
import android.graphics.fonts.SystemFonts
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.FontDownload
import io.github.caocaochan.hanstat.readerbridge.FontFaceInfo
import io.github.caocaochan.hanstat.readerbridge.FontFamilyInfo
import io.github.caocaochan.hanstat.readerbridge.fontDownloads
import io.github.caocaochan.hanstat.readerbridge.scanFontFiles
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.zip.ZipFile

/** Where an installed family's files are. */
internal enum class FontSource { System, Downloaded, Own }

internal class InstalledFont(val info: FontFamilyInfo, val source: FontSource) {
    val name: String get() = info.name
    val label: String get() = info.local?.let { "${info.name} · $it" } ?: info.name
}

/** A family chosen for a slot, with its faces, so the reader needs no scan to draw it. */
internal data class ChosenFont(val family: String, val faces: List<FontFaceInfo>) {
    fun toJson(): JSONObject = JSONObject().put("family", family).put(
        "faces",
        JSONArray().apply {
            for (f in faces) {
                val obj = JSONObject()
                    .put("path", f.path)
                    .put("index", f.index.toInt())
                    .put("weight", f.weight.toInt())
                    .put("italic", f.italic)
                    .put("axisMin", f.axisMin.toInt())
                    .put("axisMax", f.axisMax.toInt())
                if (f.namedWeights.isNotEmpty()) {
                    obj.put("namedWeights", JSONArray(f.namedWeights.map { it.toInt() }))
                }
                put(obj)
            }
        },
    )

    companion object {
        fun fromJson(o: JSONObject): ChosenFont? = runCatching {
            val faces = o.getJSONArray("faces")
            ChosenFont(
                o.getString("family"),
                (0 until faces.length()).map {
                    val f = faces.getJSONObject(it)
                    val namedArr = f.optJSONArray("namedWeights")
                    val namedWeights = buildList {
                        if (namedArr != null) {
                            for (i in 0 until namedArr.length()) {
                                val w = namedArr.optInt(i, 0)
                                if (w in 1..1000) add(w.toUShort())
                            }
                        }
                    }
                    FontFaceInfo(
                        f.getString("path"),
                        f.getInt("index").toUInt(),
                        f.getInt("weight").toUShort(),
                        f.getBoolean("italic"),
                        f.optInt("axisMin").toUShort(),
                        f.optInt("axisMax").toUShort(),
                        namedWeights,
                    )
                },
            )
        }.getOrNull()
    }
}

internal fun availableBodyWeights(faces: List<FontFaceInfo>): List<Int> {
    if (faces.isEmpty()) return emptyList()
    val upright = faces.filterNot { it.italic }.ifEmpty { faces }
    val named = upright.flatMap { it.namedWeights }.map { it.toInt() }.distinct().sorted()
    if (named.isNotEmpty()) return named
    val varFace = upright.firstOrNull { it.axisMax > it.axisMin }
    if (varFace != null) {
        val steps = listOf(300, 350, 400, 450, 500, 600)
            .filter { it in varFace.axisMin.toInt()..varFace.axisMax.toInt() }
        if (steps.isNotEmpty()) return steps
    }
    return upright.map { it.weight.toInt() }.filter { it > 0 }.distinct().sorted()
}

internal fun weightDisplayName(weight: Int): String =
    io.github.caocaochan.hanstat.readerbridge.fontWeightDisplayName(weight.coerceIn(1, 1000).toUShort())

/**
 * The reader's chosen font families, app-wide as on the desktop (`serif`, `sans`, `kai`,
 * `ko_serif`, `ko_sans`, plus separate Simplified / Traditional Chinese slots) and per-family
 * body weights (`body_weights`). No choice draws with the system's serif or sans serif.
 * Typefaces fall back to the system's for characters the chosen font lacks.
 */
internal enum class ReaderFontSlot(val key: String, val title: String) {
    Serif("serif", "Serif"),
    Sans("sans", "Sans serif"),
    Kai("kai", "Kai / FangSong"),
}

internal object ReaderTypefaces {
    private const val PREFS = "reader_fonts"
    private const val RELAY_PREFS = "reader_font_relay"
    private const val WEIGHT_PREFIX = "weight_"
    private const val NAMED_PREFIX = "named_"
    private const val CHINESE_UI_KEY = "zh_ui"
    private val choices = ConcurrentHashMap<String, ChosenFont>()
    private val relayedFonts = ConcurrentHashMap<String, String>()
    private val namedFonts = ConcurrentHashMap<String, ChosenFont>()
    private val bodyWeights = ConcurrentHashMap<String, Int>()
    private val cache = ConcurrentHashMap<String, Typeface>()
    private val uiFamilyCache = ConcurrentHashMap<String, FontFamily>()
    @Volatile private var loaded = false

    internal val SYNC_FONT_SLOTS: List<Triple<String, ReaderFontSlot, BookLanguage>> = listOf(
        Triple("serif", ReaderFontSlot.Serif, BookLanguage.Simplified),
        Triple("sans", ReaderFontSlot.Sans, BookLanguage.Simplified),
        Triple("kai", ReaderFontSlot.Kai, BookLanguage.Simplified),
        Triple("zh_hant_serif", ReaderFontSlot.Serif, BookLanguage.Traditional),
        Triple("zh_hant_sans", ReaderFontSlot.Sans, BookLanguage.Traditional),
        Triple("zh_hant_kai", ReaderFontSlot.Kai, BookLanguage.Traditional),
        Triple("ko_serif", ReaderFontSlot.Serif, BookLanguage.Korean),
        Triple("ko_sans", ReaderFontSlot.Sans, BookLanguage.Korean),
        Triple("ja_serif", ReaderFontSlot.Serif, BookLanguage.Japanese),
        Triple("ja_sans", ReaderFontSlot.Sans, BookLanguage.Japanese),
        Triple("ja_kai", ReaderFontSlot.Kai, BookLanguage.Japanese),
        Triple("latin_serif", ReaderFontSlot.Serif, BookLanguage.English),
        Triple("latin_sans", ReaderFontSlot.Sans, BookLanguage.English),
    )

    /** Bumped on every change, so composables that read it lay pages out again. */
    var version by mutableIntStateOf(0)
        private set

    private val serifBold: Typeface by lazy { Typeface.create(Typeface.SERIF, Typeface.BOLD) }
    private val sansBold: Typeface by lazy { Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD) }

    fun init(context: Context) {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            for ((key, value) in prefs.all) {
                if (key.startsWith(WEIGHT_PREFIX) && value is Int) {
                    bodyWeights[key.removePrefix(WEIGHT_PREFIX)] = value.coerceIn(100, 900)
                } else if (key.startsWith(NAMED_PREFIX)) {
                    val chosen = (value as? String)?.let { runCatching { ChosenFont.fromJson(JSONObject(it)) }.getOrNull() }
                    if (chosen != null) namedFonts[chosen.family.lowercase()] = chosen
                } else {
                    val chosen = (value as? String)?.let { runCatching { ChosenFont.fromJson(JSONObject(it)) }.getOrNull() }
                    if (chosen != null) choices[key] = chosen
                }
            }
            // Migrate legacy shared zh_serif / zh_sans keys into explicit Simplified & Traditional slots
            // so resetting Traditional Chinese to System default never falls back to a stale legacy key.
            var migrated = false
            for ((legacyKey, slot) in listOf("zh_serif" to ReaderFontSlot.Serif, "zh_sans" to ReaderFontSlot.Sans)) {
                val legacyChosen = choices.remove(legacyKey) ?: continue
                migrated = true
                val hansKey = slotKey(slot, BookLanguage.Simplified)
                val hantKey = slotKey(slot, BookLanguage.Traditional)
                if (!choices.containsKey(hansKey)) choices[hansKey] = legacyChosen
                if (!choices.containsKey(hantKey)) choices[hantKey] = legacyChosen
            }
            if (migrated) {
                prefs.edit {
                    for (slot in listOf(ReaderFontSlot.Serif, ReaderFontSlot.Sans)) {
                        val legacyKey = if (slot == ReaderFontSlot.Serif) "zh_serif" else "zh_sans"
                        remove(legacyKey)
                        val hansKey = slotKey(slot, BookLanguage.Simplified)
                        val hantKey = slotKey(slot, BookLanguage.Traditional)
                        choices[hansKey]?.let { putString(hansKey, it.toJson().toString()) }
                        choices[hantKey]?.let { putString(hantKey, it.toJson().toString()) }
                    }
                }
            }
            val relay = context.applicationContext.getSharedPreferences(RELAY_PREFS, Context.MODE_PRIVATE)
            for ((k, v) in relay.all) {
                val fam = (v as? String)?.trim().orEmpty()
                if (fam.isNotEmpty()) relayedFonts[k] = fam
            }
            loaded = true
        }
    }

    private fun scriptPrefix(language: BookLanguage): String = when {
        language == BookLanguage.Simplified -> "zh_hans_"
        language == BookLanguage.Traditional -> "zh_hant_"
        language == BookLanguage.Korean -> "ko_"
        language == BookLanguage.Japanese -> "ja_"
        language.isLatin -> "latin_"
        else -> "zh_hans_"
    }

    fun slotKey(slot: ReaderFontSlot, language: BookLanguage): String =
        scriptPrefix(language) + slot.key

    private fun legacySlotKey(slot: ReaderFontSlot, language: BookLanguage): String? = when (language) {
        BookLanguage.Simplified, BookLanguage.Traditional -> when (slot) {
            ReaderFontSlot.Serif -> "zh_serif"
            ReaderFontSlot.Sans -> "zh_sans"
            ReaderFontSlot.Kai -> null
        }
        else -> null
    }

    fun chosen(slot: ReaderFontSlot, language: BookLanguage): ChosenFont? =
        choices[slotKey(slot, language)] ?: legacySlotKey(slot, language)?.let { choices[it] }

    /** Synced font family name for this slot when it isn't installed on this device yet. */
    fun relayed(slot: ReaderFontSlot, language: BookLanguage): String? =
        syncFontWireKey(slot, language)?.let { relayedFonts[it] }

    fun hasRelayed(context: Context): Boolean {
        init(context)
        return relayedFonts.isNotEmpty()
    }

    fun setRelayed(context: Context, wireKey: String, family: String?) {
        init(context)
        val clean = family?.trim()?.takeIf { it.isNotEmpty() }
        val prev = relayedFonts[wireKey]
        if (prev == clean) return
        if (clean == null) relayedFonts.remove(wireKey) else relayedFonts[wireKey] = clean
        context.applicationContext.getSharedPreferences(RELAY_PREFS, Context.MODE_PRIVATE).edit {
            if (clean == null) remove(wireKey) else putString(wireKey, clean)
        }
        version++
    }

    /**
     * Promote any relayed synced font that is now installed on this device into [choices]
     * without bumping the local `reader_prefs` sync timestamp.
     */
    fun reconcileRelayed(context: Context, installed: List<InstalledFont>): Boolean {
        init(context)
        if (relayedFonts.isEmpty() || installed.isEmpty()) return false
        var promoted = false
        for ((wireKey, slot, lang) in SYNC_FONT_SLOTS) {
            val wanted = relayedFonts[wireKey] ?: continue
            val matched = installed.firstOrNull { it.name.equals(wanted, ignoreCase = true) } ?: continue
            if (chosen(slot, lang)?.family != matched.info.name) {
                choose(context, slot, lang, ChosenFont(matched.info.name, matched.info.faces), fromSync = true)
            }
            setRelayed(context, wireKey, null)
            promoted = true
        }
        return promoted
    }

    /** Test helper: reset in-memory caches between isolated unit tests. */
    internal fun resetForTest() {
        synchronized(this) {
            choices.clear()
            relayedFonts.clear()
            namedFonts.clear()
            bodyWeights.clear()
            cache.clear()
            uiFamilyCache.clear()
            loaded = false
        }
    }

    fun chosenChineseUi(): ChosenFont? {
        version
        return choices[CHINESE_UI_KEY]
    }

    fun chooseChineseUi(context: Context, family: ChosenFont?) {
        if (family == null) choices.remove(CHINESE_UI_KEY) else choices[CHINESE_UI_KEY] = family
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            if (family == null) remove(CHINESE_UI_KEY) else putString(CHINESE_UI_KEY, family.toJson().toString())
        }
        uiFamilyCache.clear()
        version++
    }

    fun chineseUiFontFamily(): FontFamily? {
        version
        val chosen = choices[CHINESE_UI_KEY] ?: return null
        uiFamilyCache[chosen.family]?.let { return it }
        val tf = build(chosen, serif = false, bold = false) ?: return null
        val ff = FontFamily(tf)
        uiFamilyCache[chosen.family] = ff
        return ff
    }

    fun bodyWeight(family: String): Int = bodyWeights[family.lowercase()] ?: 0

    fun setBodyWeight(context: Context, family: String, weight: Int) {
        val k = family.lowercase()
        val clean = if (weight <= 0 || weight == 400) 0 else weight.coerceIn(100, 900)
        if (clean == 0) bodyWeights.remove(k) else bodyWeights[k] = clean
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            if (clean == 0) remove("$WEIGHT_PREFIX$k") else putInt("$WEIGHT_PREFIX$k", clean)
        }
        cache.keys.removeIf { it.startsWith("$family|") }
        version++
    }

    /** What the layout depends on: the slot's family + kai family + weights. Reads [version]. */
    fun key(font: ReaderFont, language: BookLanguage): String {
        version
        val primary = chosen(if (font == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans, language)
        val kai = if (language != BookLanguage.Korean && !language.isLatin) chosen(ReaderFontSlot.Kai, language) else null
        val w1 = primary?.let { bodyWeight(it.family) } ?: 0
        val w2 = kai?.let { bodyWeight(it.family) } ?: 0
        return "${primary?.family.orEmpty()}:$w1|${kai?.family.orEmpty()}:$w2"
    }

    fun choose(
        context: Context,
        slot: ReaderFontSlot,
        language: BookLanguage,
        family: ChosenFont?,
        fromSync: Boolean = false,
    ) {
        val key = slotKey(slot, language)
        val legacy = legacySlotKey(slot, language)
        var migratedOtherKey: String? = null
        var migratedOtherFont: ChosenFont? = null
        if (family == null) {
            choices.remove(key)
            if (legacy != null) {
                val legacyChosen = choices.remove(legacy)
                if (legacyChosen != null) {
                    val otherLang = if (language == BookLanguage.Simplified) BookLanguage.Traditional else BookLanguage.Simplified
                    val otherKey = slotKey(slot, otherLang)
                    if (!choices.containsKey(otherKey)) {
                        choices[otherKey] = legacyChosen
                        migratedOtherKey = otherKey
                        migratedOtherFont = legacyChosen
                    }
                }
            }
        } else {
            choices[key] = family
        }
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            if (family == null) {
                remove(key)
                if (legacy != null) remove(legacy)
                if (migratedOtherKey != null && migratedOtherFont != null) {
                    putString(migratedOtherKey, migratedOtherFont.toJson().toString())
                }
            } else {
                putString(key, family.toJson().toString())
            }
        }
        if (!fromSync) {
            val wireKey = syncFontWireKey(slot, language)
            if (wireKey != null) {
                relayedFonts.remove(wireKey)
                context.applicationContext.getSharedPreferences(RELAY_PREFS, Context.MODE_PRIVATE)
                    .edit { remove(wireKey) }
            }
        }
        version++
    }

    internal fun syncFontWireKey(slot: ReaderFontSlot, language: BookLanguage): String? = when (language) {
        BookLanguage.Simplified -> when (slot) {
            ReaderFontSlot.Serif -> "serif"
            ReaderFontSlot.Sans -> "sans"
            ReaderFontSlot.Kai -> "kai"
        }
        BookLanguage.Traditional -> when (slot) {
            ReaderFontSlot.Serif -> "zh_hant_serif"
            ReaderFontSlot.Sans -> "zh_hant_sans"
            ReaderFontSlot.Kai -> "zh_hant_kai"
        }
        BookLanguage.Korean -> when (slot) {
            ReaderFontSlot.Serif -> "ko_serif"
            ReaderFontSlot.Sans -> "ko_sans"
            ReaderFontSlot.Kai -> null
        }
        BookLanguage.Japanese -> when (slot) {
            ReaderFontSlot.Serif -> "ja_serif"
            ReaderFontSlot.Sans -> "ja_sans"
            ReaderFontSlot.Kai -> "ja_kai"
        }
        else -> when (slot) {
            ReaderFontSlot.Serif -> "latin_serif"
            ReaderFontSlot.Sans -> "latin_sans"
            ReaderFontSlot.Kai -> null
        }
    }

    /** Forget choices of a family whose files are gone. */
    fun forget(context: Context, family: String) {
        val toClear = choices.entries.filter { it.value.family.equals(family, ignoreCase = true) }.map { it.key }
        if (toClear.isNotEmpty()) {
            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            prefs.edit { for (k in toClear) remove(k) }
            for (k in toClear) choices.remove(k)
            version++
        }
        cache.keys.removeIf { it.startsWith("$family|") }
    }

    fun typeface(font: ReaderFont, bold: Boolean, language: BookLanguage): Typeface =
        typefaceForSlot(if (font == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans, bold, language)

    /** Clean proportional Latin typeface for Pinyin ruby (avoids wide CJK tone-vowel boxes). */
    fun pinyinTypeface(defaultFont: ReaderFont): Typeface =
        if (defaultFont == ReaderFont.Sans) Typeface.SANS_SERIF else Typeface.SERIF

    /** System Latin serif fallback family (e.g. NotoSerif) so missing symbols like `¥` don't fall back to bold CJK sans. */
    private val latinSerifFallback: PlatformFontFamily? by lazy {
        runCatching {
            val serifFonts = SystemFonts.getAvailableFonts().filter { f ->
                val name = f.file?.name?.lowercase().orEmpty()
                name.startsWith("notoserif-") && name.endsWith(".ttf") && !name.contains("cjk")
            }
            val reg = serifFonts.firstOrNull { it.style.weight == 400 && it.style.slant == FontStyle.FONT_SLANT_UPRIGHT }
                ?: return@runCatching null
            val b = PlatformFontFamily.Builder(reg)
            serifFonts.firstOrNull { it.style.weight >= 700 && it.style.slant == FontStyle.FONT_SLANT_UPRIGHT }?.let { quietly { b.addFont(it) } }
            serifFonts.firstOrNull { it.style.weight == 400 && it.style.slant == FontStyle.FONT_SLANT_ITALIC }?.let { quietly { b.addFont(it) } }
            serifFonts.firstOrNull { it.style.weight >= 700 && it.style.slant == FontStyle.FONT_SLANT_ITALIC }?.let { quietly { b.addFont(it) } }
            b.build()
        }.getOrNull()
    }

    private val monoBold: Typeface by lazy { Typeface.create(Typeface.MONOSPACE, Typeface.BOLD) }
    private val cursiveRegular: Typeface by lazy { Typeface.create(Typeface.SERIF, Typeface.ITALIC) }
    private val cursiveBold: Typeface by lazy { Typeface.create(Typeface.SERIF, Typeface.BOLD_ITALIC) }

    /** Resolves CSS `font-family` (`0`=default, `1`=serif, `2`=sans, `3`=kai, `4`=mono, `5`=cursive). */
    fun typefaceForCssFamily(cssFamily: Int, defaultFont: ReaderFont, bold: Boolean, language: BookLanguage): Typeface {
        if (cssFamily == 4) return if (bold) monoBold else Typeface.MONOSPACE
        if (cssFamily == 5) return if (bold) cursiveBold else cursiveRegular
        val slot = when (cssFamily) {
            1 -> ReaderFontSlot.Serif
            2 -> ReaderFontSlot.Sans
            3 -> if (language == BookLanguage.Korean) ReaderFontSlot.Serif else ReaderFontSlot.Kai
            else -> if (defaultFont == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans
        }
        return typefaceForSlot(slot, bold, language)
    }

    fun typefaceForSlot(slot: ReaderFontSlot, bold: Boolean, language: BookLanguage): Typeface {
        val chosen = chosen(slot, language)
            ?: if (slot == ReaderFontSlot.Kai) chosen(ReaderFontSlot.Serif, language) else null
        val serif = slot != ReaderFontSlot.Sans
        if (chosen != null) build(chosen, serif, bold)?.let { return it }
        return when {
            serif && bold -> serifBold
            serif -> Typeface.SERIF
            bold -> sansBold
            else -> Typeface.SANS_SERIF
        }
    }

    /** Persist a family's face metadata so named flashcard fonts render without rescanning. */
    fun rememberNamedFont(context: Context, family: ChosenFont) {
        val k = family.family.lowercase()
        namedFonts[k] = family
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            putString("$NAMED_PREFIX$k", family.toJson().toString())
        }
        cache.keys.removeIf { it.startsWith("${family.family}|") }
        version++
    }

    /** Lookup a saved named family's faces (or null if never picked/deleted). */
    fun namedFont(familyName: String): ChosenFont? {
        version
        val k = familyName.lowercase()
        return namedFonts[k] ?: choices.values.firstOrNull { it.family.equals(familyName, ignoreCase = true) }
    }

    /** Build a typeface for an arbitrary named family with optional explicit upright weight. */
    fun typefaceForFamily(
        familyName: String,
        weightOverride: Int? = null,
        bold: Boolean = false,
        fallbackSerif: Boolean = true,
    ): Typeface? {
        val chosen = namedFont(familyName) ?: return null
        val bw = weightOverride?.takeIf { it in 100..900 } ?: bodyWeight(chosen.family)
        val key = "${chosen.family}|$fallbackSerif|$bold|$bw"
        cache[key]?.let { return it }
        val built = runCatching { buildUncached(chosen.faces, fallbackSerif, bold, bw) }
            .onFailure { android.util.Log.w("ReaderFonts", "Can't load ${chosen.family}", it) }
            .getOrNull() ?: return null
        cache[key] = built
        return built
    }

    /** Build a typeface for any installed family (used by Quote Export and font previews). */
    fun typefaceForInstalled(info: FontFamilyInfo, bold: Boolean = false, fallbackSerif: Boolean = true): Typeface? =
        build(ChosenFont(info.name, info.faces), serif = fallbackSerif, bold = bold)

    /** Returns already-cached preview typeface without disk/parse I/O, or null. */
    fun cachedPreview(info: FontFamilyInfo): Typeface? {
        val bw = bodyWeight(info.name)
        return cache["${info.name}|true|false|$bw"]
    }

    /** The family's own typeface (regular), for previews; null if its files can't be read. */
    fun preview(info: FontFamilyInfo): Typeface? = build(ChosenFont(info.name, info.faces), serif = true, bold = false)

    private fun build(chosen: ChosenFont, serif: Boolean, bold: Boolean): Typeface? {
        val bw = bodyWeight(chosen.family)
        val key = "${chosen.family}|$serif|$bold|$bw"
        cache[key]?.let { return it }
        val built = runCatching { buildUncached(chosen.faces, serif, bold, bw) }
            .onFailure { android.util.Log.w("ReaderFonts", "Can't load ${chosen.family}", it) }
            .getOrNull() ?: return null
        cache[key] = built
        return built
    }

    private fun buildUncached(faces: List<FontFaceInfo>, serif: Boolean, bold: Boolean, bodyWeight: Int): Typeface? {
        val upright = faces.filterNot { it.italic }.ifEmpty { faces }
        fun weightOf(face: FontFaceInfo, wanted: Int): Int =
            if (face.axisMax > 0u) wanted.coerceIn(face.axisMin.toInt(), face.axisMax.toInt()) else face.weight.toInt()
        fun closest(wanted: Int, from: List<FontFaceInfo> = upright) =
            from.minByOrNull { kotlin.math.abs(weightOf(it, wanted) - wanted) }
        val targetReg = if (bodyWeight > 0) bodyWeight else 400
        val targetBold = (targetReg + 300).coerceIn(600, 900)
        val regularFace = closest(targetReg) ?: return null
        fun font(face: FontFaceInfo, wanted: Int): Font {
            val weight = weightOf(face, wanted).coerceIn(1, 1000)
            return Font.Builder(File(face.path)).setTtcIndex(face.index.toInt()).apply {
                if (face.axisMax > 0u) setFontVariationSettings("'wght' $weight")
                setWeight(weight)
                setSlant(if (face.italic && face !in upright) FontStyle.FONT_SLANT_ITALIC else FontStyle.FONT_SLANT_UPRIGHT)
            }.build()
        }
        val regular = font(regularFace, targetReg)
        val family = PlatformFontFamily.Builder(regular)
        val boldFace = closest(targetBold)
        if (boldFace != null && weightOf(boldFace, targetBold) >= 600 && weightOf(boldFace, targetBold) != regular.style.weight) {
            quietly { family.addFont(font(boldFace, targetBold)) }
        }
        // The font's own italics; without them the platform slants the upright.
        val italics = faces.filterNot { it in upright }
        val italicFace = closest(targetReg, italics)
        if (italicFace != null) {
            quietly { family.addFont(font(italicFace, targetReg)) }
            val boldItalic = closest(targetBold, italics)
            if (boldItalic != null && weightOf(boldItalic, targetBold) >= 600 &&
                weightOf(boldItalic, targetBold) != weightOf(italicFace, targetReg)
            ) quietly { family.addFont(font(boldItalic, targetBold)) }
        }
        // Without a bold face the platform makes one (fake bold) for weight 700.
        val builder = Typeface.CustomFallbackBuilder(family.build())
        if (serif) {
            latinSerifFallback?.let { builder.addCustomFallback(it) }
        }
        return builder
            .setSystemFallback(if (serif) "serif" else "sans-serif")
            .setStyle(FontStyle(if (bold) targetBold else regular.style.weight, FontStyle.FONT_SLANT_UPRIGHT))
            .build()
    }
}

/** Font files the reader can use: the system's, downloaded ones and the user's own. */
internal class ReaderFontStore(context: Context) {
    private val app = context.applicationContext
    private val root = File(app.filesDir, "fonts")
    val downloads = File(root, "downloads")
    val own = File(root, "own")

    /** Families that draw Chinese or Hangul (blocking). */
    fun scan(): List<InstalledFont> {
        val system = runCatching { SystemFonts.getAvailableFonts().mapNotNull { it.file?.path } }.getOrDefault(emptyList())
        val mine = listOf(downloads, own).flatMap { dir -> dir.walkTopDown().filter { it.isFile && it.isFontFile() }.map { it.path } }
        return scanFontFiles((system + mine).distinct()).map { InstalledFont(it, sourceOf(it)) }
    }

    private fun sourceOf(info: FontFamilyInfo): FontSource {
        val path = info.faces.firstOrNull()?.path.orEmpty()
        return when {
            path.startsWith(own.path) -> FontSource.Own
            path.startsWith(downloads.path) -> FontSource.Downloaded
            else -> FontSource.System
        }
    }

    /** Download [font]'s files, each checked by size and SHA-256 (blocking, cancellable). */
    suspend fun download(font: FontDownload, onProgress: (Float) -> Unit) {
        val dir = File(downloads, font.id)
        val part = File(downloads, "${font.id}.part").apply { deleteRecursively(); mkdirs() }
        val total = font.files.sumOf { it.size.toLong() }.coerceAtLeast(1)
        var done = 0L
        try {
            for (f in font.files) {
                val partFile = File(part, "${f.name}.part")
                downloadVerified(f.url, f.size.toLong(), f.sha256, partFile) { onProgress((done + it * f.size.toLong()) / total) }
                if (f.members.isEmpty()) {
                    if (!partFile.renameTo(File(part, f.name))) throw IOException("Could not save ${f.name}.")
                } else {
                    ZipFile(partFile).use { zip ->
                        for (m in f.members) {
                            val entry = zip.getEntry(m.path)?.takeIf { it.size == m.size.toLong() }
                                ?: throw IOException("${f.name} has no ${m.name}.")
                            File(part, m.name).outputStream().use { out -> zip.getInputStream(entry).use { it.copyTo(out) } }
                        }
                    }
                    partFile.delete()
                }
                done += f.size.toLong()
            }
            dir.deleteRecursively()
            if (!part.renameTo(dir)) throw IOException("Could not save the font.")
        } catch (err: Throwable) {
            part.deleteRecursively()
            throw err
        }
    }

    /**
     * Copy a font file the user picked into the app; it must draw a script of the reader.
     * Returns the families it has.
     */
    fun import(uri: Uri): List<FontFamilyInfo> {
        own.mkdirs()
        val name = displayName(uri)?.replace(Regex("[^\\p{L}\\p{N}._ -]"), "_")?.takeIf { it.isNotBlank() } ?: "font.ttf"
        val tmp = File(own, ".import.part")
        app.contentResolver.openInputStream(uri)?.use { input ->
            tmp.outputStream().use { out -> input.copyTo(out); out.fd.sync() }
        } ?: throw IOException("Could not read the file.")
        val found = scanFontFiles(listOf(tmp.path))
        if (found.isEmpty()) {
            tmp.delete()
            throw IOException("That file isn't a font with the letters or characters of your languages.")
        }
        val ext = if (name.substringAfterLast('.', "").lowercase() in FONT_EXTENSIONS) "" else ".ttf"
        var target = File(own, name + ext)
        var n = 2
        while (target.exists()) target = File(own, "${name.substringBeforeLast('.')} ($n).${(name + ext).substringAfterLast('.')}").also { n++ }
        if (!tmp.renameTo(target)) {
            tmp.delete()
            throw IOException("Could not save the font.")
        }
        SyncFiles(app).noteAdded("font", target.name)
        val imported = scanFontFiles(listOf(target.path))
        if (imported.isNotEmpty() && ReaderTypefaces.hasRelayed(app)) {
            ReaderTypefaces.reconcileRelayed(app, imported.map { InstalledFont(it, FontSource.Own) })
        }
        return imported
    }

    /** Delete a downloaded or own family's files. [everywhere]: own ones on all synced devices too. */
    fun remove(font: InstalledFont, everywhere: Boolean = false) {
        if (font.source == FontSource.System) return
        for (face in font.info.faces) {
            val file = File(face.path)
            if (font.source == FontSource.Downloaded) file.parentFile?.takeIf { it.parentFile == downloads }?.deleteRecursively()
            else if (file.delete()) SyncFiles(app).noteDeleted("font", file.name, everywhere)
        }
        ReaderTypefaces.forget(app, font.name)
    }

    private fun displayName(uri: Uri): String? = runCatching {
        app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull()

    private fun File.isFontFile() = extension.lowercase() in FONT_EXTENSIONS

    companion object {
        val FONT_EXTENSIONS = setOf("ttf", "otf", "ttc", "otc")
        val MIME_TYPES = arrayOf(
            "font/*", "application/x-font-ttf", "application/x-font-otf", "application/font-sfnt",
            "application/vnd.ms-opentype", "application/x-font-truetype", "application/octet-stream",
        )
    }
}

/** Font downloads in progress, app-wide, so closing the sheet doesn't stop one. */
internal object FontDownloads {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    val progress = mutableStateMapOf<String, Float>()
    val errors = mutableStateMapOf<String, String>()
    /** Bumped when one finishes, to scan again. */
    var finished by mutableIntStateOf(0)
        private set
    val catalogue: List<FontDownload> by lazy { fontDownloads() }

    fun start(context: Context, font: FontDownload, onDone: (FontFamilyInfo?) -> Unit) {
        if (font.id in progress) return
        val store = ReaderFontStore(context)
        errors.remove(font.id)
        progress[font.id] = 0f
        scope.launch {
            val result = runCatching {
                store.download(font) { f -> scope.launch(Dispatchers.Main) { if (font.id in progress) progress[font.id] = f } }
                scanFontFiles(File(store.downloads, font.id).listFiles().orEmpty().map { it.path })
                    .firstOrNull { it.name.equals(font.family, ignoreCase = true) }
            }
            result.getOrNull()?.let { downloaded ->
                if (ReaderTypefaces.hasRelayed(context)) {
                    ReaderTypefaces.reconcileRelayed(context, listOf(InstalledFont(downloaded, FontSource.Downloaded)))
                }
            }
            withContext(Dispatchers.Main) {
                progress.remove(font.id)
                result.exceptionOrNull()?.let { errors[font.id] = it.message ?: "Download failed." }
                finished++
                onDone(result.getOrNull())
            }
        }
    }
}

/**
 * A family to offer for a book's language: delegates to shared
 * `hanstat_reading_core::fonts::fits_language_family_full`.
 */
internal fun fitsLanguage(info: FontFamilyInfo, language: BookLanguage): Boolean =
    io.github.caocaochan.hanstat.readerbridge.fontFitsLanguageFamily(
        info.name, info.chinese, info.hangul, info.japanese, info.latin, language.dictCode,
    )

private const val SAMPLE_ZH = "夜深了，还想再读一页。"
private const val SAMPLE_ZH_TC = "夜深了，還想再讀一頁。"
private const val SAMPLE_KO = "밤이 깊었지만 한 페이지만 더."
private const val SAMPLE_JA = "夜が更けても、もう一頁だけ。"
private const val SAMPLE_LATIN = "Quick foxes, œuvre, Übermaß, señor"

/**
 * Aa → Fonts: the typeface the book uses, and the family for it among the installed fonts that
 * draw the book's script, downloads (previewed from PNGs rendered beforehand by
 * `fonts::preview` in crates/android-reader) and the user's own font files.
 */
@Composable
internal fun ReaderFontPanel(
    layout: ReaderLayout,
    onLayout: (ReaderLayout) -> Unit,
    language: BookLanguage?,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val store = remember(context) { ReaderFontStore(context) }
    val visCodes = LocalVisibleLangCodes.current
    val visFlags = remember(visCodes) { visibleLanguageFlags(visCodes) }
    val fontLangSlots = remember(language, visFlags) {
        if (language != null) {
            when {
                language.isChinese -> listOf(
                    BookLanguage.Simplified to "Simplified Chinese",
                    BookLanguage.Traditional to "Traditional Chinese",
                )
                language == BookLanguage.Korean -> listOf(BookLanguage.Korean to "Korean")
                language == BookLanguage.Japanese -> listOf(BookLanguage.Japanese to "Japanese")
                else -> listOf(BookLanguage.English to "Latin")
            }
        } else {
            buildList {
                if (visFlags.hasZh) {
                    add(BookLanguage.Simplified to "Simplified Chinese")
                    add(BookLanguage.Traditional to "Traditional Chinese")
                }
                if (visFlags.hasKo) add(BookLanguage.Korean to "Korean")
                if (visFlags.hasJa) add(BookLanguage.Japanese to "Japanese")
                if (visFlags.hasLatin) add(BookLanguage.English to "Latin")
            }.ifEmpty {
                listOf(
                    BookLanguage.Simplified to "Simplified Chinese",
                    BookLanguage.Traditional to "Traditional Chinese",
                    BookLanguage.Korean to "Korean",
                    BookLanguage.Japanese to "Japanese",
                    BookLanguage.English to "Latin",
                )
            }
        }
    }
    val initialFontLang = remember(language, fontLangSlots) {
        language ?: fontLangSlots.first().first
    }
    var selectedLang by rememberSaveable(language) { mutableStateOf(initialFontLang) }
    val activeFontLang = if (selectedLang.isLatin) BookLanguage.English else selectedLang
    val effectiveSelectedLang = if (fontLangSlots.any { it.first == activeFontLang }) selectedLang else fontLangSlots.first().first
    val korean = effectiveSelectedLang == BookLanguage.Korean
    val latin = effectiveSelectedLang.isLatin
    var selectedSlot by rememberSaveable {
        mutableStateOf(if (layout.font == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans)
    }
    if ((korean || latin) && selectedSlot == ReaderFontSlot.Kai) selectedSlot = ReaderFontSlot.Serif
    var families by remember { mutableStateOf<List<InstalledFont>?>(null) }
    var rescan by remember { mutableIntStateOf(0) }
    var message by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    ReaderTypefaces.version
    LaunchedEffect(rescan, FontDownloads.finished) {
        val scanned = withContext(Dispatchers.IO) { store.scan() }
        if (ReaderTypefaces.hasRelayed(context)) {
            ReaderTypefaces.reconcileRelayed(context, scanned)
        }
        families = scanned
    }
    val chosen = ReaderTypefaces.chosen(selectedSlot, effectiveSelectedLang)
    val relayed = ReaderTypefaces.relayed(selectedSlot, effectiveSelectedLang)
    fun choose(info: FontFamilyInfo?) {
        ReaderTypefaces.choose(context, selectedSlot, effectiveSelectedLang, info?.let { ChosenFont(it.name, it.faces) })
        SyncHooks.touchSettingTs(context, "reader_prefs")
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val result = withContext(Dispatchers.IO) { runCatching { store.import(uri) } }
            result.onSuccess { found ->
                val matches: (FontFamilyInfo) -> Boolean = { fitsLanguage(it, effectiveSelectedLang) }
                val fit = found.firstOrNull(matches) ?: found.first()
                if (matches(fit)) choose(fit)
                message = "Added ${fit.name}." to false
                rescan++
            }.onFailure { message = (it.message ?: "Could not add the font.") to true }
        }
    }
    suspend fun remove(font: InstalledFont, everywhere: Boolean) {
        withContext(Dispatchers.IO) { store.remove(font, everywhere) }
        message = "Removed ${font.name}." to false
        rescan++
    }
    var confirmRemove by remember { mutableStateOf<InstalledFont?>(null) }
    confirmRemove?.let { font ->
        DeleteSyncedFileDialog(
            title = "Delete ${font.name}?",
            question = "Books that use it change to another font.",
            synced = true,
            onDismiss = { confirmRemove = null },
            onConfirm = { everywhere ->
                confirmRemove = null
                scope.launch { remove(font, everywhere) }
            },
        )
    }
    val sample = when {
        effectiveSelectedLang == BookLanguage.Korean -> SAMPLE_KO
        effectiveSelectedLang == BookLanguage.Japanese -> SAMPLE_JA
        effectiveSelectedLang == BookLanguage.Traditional -> SAMPLE_ZH_TC
        effectiveSelectedLang == BookLanguage.Simplified -> SAMPLE_ZH
        effectiveSelectedLang.isLatin -> SAMPLE_LATIN
        else -> SAMPLE_ZH
    }

    SectionHeading("Fonts", "Back", onBack)
    if (fontLangSlots.size > 1) {
        val dropdownKey = if (effectiveSelectedLang.isLatin) BookLanguage.English else effectiveSelectedLang
        YeduKeyedDropdown(
            label = "Language",
            items = fontLangSlots,
            selectedKey = dropdownKey,
            onSelect = { selectedLang = it },
        )
    }
    Text("Font slot", style = MaterialTheme.typography.labelLarge)
    if (relayed != null) {
        Text(
            "Synced choice: $relayed (not installed here — showing ${chosen?.family ?: "System default"}). Choosing another font here replaces the synced choice.",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }
    val slots = if (korean || latin) listOf(ReaderFontSlot.Serif, ReaderFontSlot.Sans) else ReaderFontSlot.entries
    YeduSegmentedControl(
        options = slots,
        selectedOption = selectedSlot,
        label = { it.title },
        onSelect = { slot ->
            selectedSlot = slot
            when (slot) {
                ReaderFontSlot.Serif -> onLayout(layout.copy(font = ReaderFont.Serif))
                ReaderFontSlot.Sans -> onLayout(layout.copy(font = ReaderFont.Sans))
                ReaderFontSlot.Kai -> Unit
            }
        },
    )
    val langLabel = when {
        effectiveSelectedLang == BookLanguage.Simplified -> "Simplified Chinese"
        effectiveSelectedLang == BookLanguage.Traditional -> "Traditional Chinese"
        effectiveSelectedLang == BookLanguage.Korean -> "Korean"
        effectiveSelectedLang == BookLanguage.Japanese -> "Japanese"
        effectiveSelectedLang.isLatin -> "Latin-script"
        else -> "Simplified Chinese"
    }
    val slotDesc = if (selectedSlot == ReaderFontSlot.Kai) {
        "Used for EPUB Kai / FangSong passages (letters, epigraphs, citations) in $langLabel books."
    } else {
        "Pick the ${selectedSlot.title.lowercase()} font for $langLabel books. Characters it lacks come from the system font."
    }
    Text(slotDesc, color = p.muted, style = MaterialTheme.typography.bodySmall)

    // Per-family body weight selector driven by upright fvar named instances or static OS/2 weights.
    if (chosen != null) {
        val liveFaces = families?.firstOrNull { it.name.equals(chosen.family, ignoreCase = true) }?.info?.faces
            ?: chosen.faces
        val weightOptions = availableBodyWeights(liveFaces)
        if (weightOptions.size >= 2) {
            val savedWeight = ReaderTypefaces.bodyWeight(chosen.family).takeIf { it > 0 } ?: 400
            val currentWeight = if (savedWeight in weightOptions) {
                savedWeight
            } else {
                weightOptions.minByOrNull { kotlin.math.abs(it - savedWeight) } ?: savedWeight
            }
            Text(
                "Body weight · ${chosen.family} (${weightDisplayName(currentWeight)})",
                style = MaterialTheme.typography.labelLarge,
            )
            if (weightOptions.size in 2..4) {
                YeduSegmentedControl(
                    options = weightOptions,
                    selectedOption = currentWeight,
                    label = { weightDisplayName(it) },
                    onSelect = { ReaderTypefaces.setBodyWeight(context, chosen.family, it) },
                )
            } else {
                ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (w in weightOptions) {
                        FilterChip(
                            selected = currentWeight == w,
                            onClick = { ReaderTypefaces.setBodyWeight(context, chosen.family, w) },
                            label = { Text(weightDisplayName(w), maxLines = 1) },
                        )
                    }
                }
            }
        } else if (weightOptions.size == 1) {
            Text(
                "Body weight · ${chosen.family}: ${weightDisplayName(weightOptions.first())} (only weight)",
                color = p.muted,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }

    message?.let { (text, failed) -> OperationStatus(text, failed) }

    // Order (user, 2026-12-07): your own fonts, then downloads, then the device's.
    val list = families
    val fitting = list.orEmpty().filter { fitsLanguage(it.info, effectiveSelectedLang) }
    val installedRow: @Composable (InstalledFont) -> Unit = { f ->
        val cachedTf = remember(f.name, f.info.faces, ReaderTypefaces.version) { ReaderTypefaces.cachedPreview(f.info) }
        val asyncTf by produceState(cachedTf, f.name, f.info.faces, ReaderTypefaces.version) {
            if (value == null) {
                value = withContext(Dispatchers.IO) { ReaderTypefaces.preview(f.info) }
            }
        }
        FontOption(
            selected = chosen?.family.equals(f.name, ignoreCase = true),
            label = f.label,
            detail = null,
            sample = sample,
            typeface = asyncTf,
            onClick = { choose(f.info) },
            onRemove = if (f.source == FontSource.System) null else {
                {
                    scope.launch {
                        val ask = f.source == FontSource.Own && withContext(Dispatchers.IO) { SyncFiles(context).isSynced("font") }
                        if (ask) confirmRemove = f else remove(f, false)
                    }
                }
            },
        )
    }

    SectionHeading("Your fonts")
    for (f in fitting.filter { it.source == FontSource.Own }) key(f.name) { installedRow(f) }
    OutlinedButton({ pick.launch(ReaderFontStore.MIME_TYPES) }, Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Symbol(Glyph.Import, LocalYedu.current.accentText, 18)
            Text("Add a font file…")
        }
    }

    val selectedLangCode = when {
        effectiveSelectedLang == BookLanguage.Korean -> "ko"
        effectiveSelectedLang == BookLanguage.Japanese -> "ja"
        effectiveSelectedLang.isLatin -> "en"
        else -> "zh"
    }
    val installedNames = list.orEmpty().map { it.name.lowercase() }.toSet()
    val offers = FontDownloads.catalogue.filter { it.lang == selectedLangCode && it.family.lowercase() !in installedNames }
    val downloaded = fitting.filter { it.source == FontSource.Downloaded }
    if (list != null && (offers.isNotEmpty() || downloaded.isNotEmpty())) {
        SectionHeading("Downloads")
        for (f in downloaded) key(f.name) { installedRow(f) }
        for (d in offers) {
            FontDownloadRow(d, onDownload = {
                FontDownloads.start(context, d) { info ->
                    if (info != null) {
                        ReaderTypefaces.choose(
                            context, selectedSlot, effectiveSelectedLang, ChosenFont(info.name, info.faces),
                        )
                        SyncHooks.touchSettingTs(context, "reader_prefs")
                    }
                }
            })
        }
    }

    SectionHeading("On this device")
    FontOption(
        selected = chosen == null,
        label = if (selectedSlot == ReaderFontSlot.Kai) "Fall back to Serif" else "System default",
        detail = if (selectedSlot == ReaderFontSlot.Kai) {
            "Uses the $langLabel serif font for Kai / FangSong text"
        } else {
            "This device's own ${selectedSlot.title.lowercase()} font"
        },
        sample = sample,
        typeface = if (selectedSlot == ReaderFontSlot.Sans) Typeface.SANS_SERIF else Typeface.SERIF,
        onClick = { choose(null) },
    )
    if (list == null) {
        Text("Looking for fonts…", color = p.muted)
    } else {
        for (f in fitting.filter { it.source == FontSource.System }) key(f.name) { installedRow(f) }
    }
}

@Composable
private fun FontOption(
    selected: Boolean,
    label: String,
    detail: String?,
    sample: String,
    typeface: Typeface?,
    onClick: () -> Unit,
    onRemove: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val family = remember(typeface) { typeface?.let { FontFamily(it) } }
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp))
            .border(1.dp, if (selected) p.accent else p.border, RoundedCornerShape(12.dp))
            .clickable(role = Role.RadioButton, onClick = onClick)
            .padding(start = 4.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected, onClick)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(label, fontFamily = family, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(sample, fontFamily = family, fontSize = 21.sp, lineHeight = 28.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (detail != null) Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        if (onRemove != null) GlyphButton(Glyph.Close, "Remove $label", onClick = onRemove)
    }
}

@Composable
private fun FontDownloadRow(font: FontDownload, onDownload: () -> Unit) = key(font.id) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val cachedPreview = remember(font.id) { previewCache.get(font.id) }
    val preview by produceState(cachedPreview, font.id) {
        if (value == null) {
            value = withContext(Dispatchers.IO) { fontPreview(context, font.id) }
        }
    }
    val progress = FontDownloads.progress[font.id]
    val error = FontDownloads.errors[font.id]
    val megabytes = font.files.sumOf { it.size.toLong() } / 1_000_000.0
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).border(1.dp, p.border, RoundedCornerShape(12.dp))
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (preview != null) {
            // Rendered at 4 px per dp in the font itself; tinted with the sheet's text colour.
            Image(
                preview, contentDescription = font.label,
                colorFilter = ColorFilter.tint(p.text),
                contentScale = ContentScale.Fit,
                alignment = Alignment.CenterStart,
                modifier = Modifier.widthIn(max = (preview.width / 4f).dp)
                    .size((preview.width / 4f).dp, (preview.height / 4f).dp),
            )
        } else {
            Text(font.label, style = MaterialTheme.typography.titleSmall)
        }
        Text(
            "${font.note} · ${"%.1f".format(megabytes)} MB · ${font.licence}",
            color = p.muted, style = MaterialTheme.typography.bodySmall,
        )
        when {
            progress != null -> {
                LinearProgressIndicator({ progress }, Modifier.fillMaxWidth().padding(vertical = 6.dp))
                Text("Downloading… ${(progress * 100).toInt()}%", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            else -> {
                if (error != null) OperationStatus(error, failed = true)
                TextButton(onDownload, Modifier.semantics { contentDescription = "Download ${font.family}" }) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Symbol(if (error != null) Glyph.Refresh else Glyph.Download, p.accentText, 17)
                        Text(if (error != null) "Try again" else "Download")
                    }
                }
            }
        }
    }
}

private val previewCache = android.util.LruCache<String, ImageBitmap>(24)

internal fun trimFontPreviewCache() {
    previewCache.evictAll()
}

private fun fontPreview(context: Context, id: String): ImageBitmap? = previewCache.get(id) ?: runCatching {
    context.assets.open("font-previews/$id.png").use { BitmapFactory.decodeStream(it) }?.asImageBitmap()
}.getOrNull()?.also { previewCache.put(id, it) }

/** The label shown in Aa for the slot the book uses. */
internal fun readerFontLabel(font: ReaderFont, language: BookLanguage?): String {
    ReaderTypefaces.version
    val lang = language ?: BookLanguage.Simplified
    val slot = if (font == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans
    val chosen = ReaderTypefaces.chosen(slot, lang)
    val relayed = ReaderTypefaces.relayed(slot, lang)
    return if (relayed != null) {
        "${font.title} · $relayed (not installed · using ${chosen?.family ?: "System default"})"
    } else {
        "${font.title} · ${chosen?.family ?: "System default"}"
    }
}
