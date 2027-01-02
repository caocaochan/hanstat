package io.github.caocaochan.hanstat

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.fontDownloads
import io.github.caocaochan.hanstat.readerbridge.reviewSampleCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

// Per-device, per-part flashcard typography (fonts, weights, sizes) with
// 2-tier scoping: Language/Script defaults + sparse Per-Deck overrides.
// Desktop twin: crates/review/src/typography.rs + src/desktop/views/review/typography.rs.

internal const val CARD_MIN_SCALE = 0.75f
internal const val CARD_MAX_SCALE = 1.50f

internal enum class CardPart(
    val tag: String,
    val label: String,
    val shortLabel: String,
    val description: String,
    val defaultSize: Float,
    val minSize: Float,
    val maxSize: Float,
    val stepSize: Float,
    val allowsLatinFonts: Boolean,
) {
    Word("word", "Word", "Word", "Headword (auto-fits long words)", 62f, 28f, 112f, 2f, false),
    Reading("reading", "Reading", "Reading", "Pinyin / kana above word & ruby", 18f, 12f, 40f, 1f, true),
    Meaning("meaning", "Meaning", "Meaning", "Main definition & plain card text", 20f, 12f, 36f, 1f, true),
    Sentence("sentence", "Sentence", "Sentence", "Example sentence & typed answer", 20f, 14f, 44f, 1f, false),
    Dictionary("dictionary", "Dictionary", "Dictionary", "Structured dictionary glossaries", 14.5f, 11f, 30f, 1f, true),
    Notes("notes", "Notes & translation", "Notes", "Translation, source, hints, notes", 15f, 11f, 28f, 1f, true),
    ;

    fun clampSize(sz: Float): Float = if (sz.isNaN() || sz.isInfinite()) defaultSize else sz.coerceIn(minSize, maxSize)

    fun autoUsesReaderFont(script: CardScriptKey): Boolean = when (this) {
        Word, Sentence -> true
        Reading -> script == CardScriptKey.Ja
        Meaning, Dictionary, Notes -> false
    }

    companion object {
        fun fromTag(tag: String): CardPart? = entries.firstOrNull { it.tag == tag }
    }
}

internal enum class CardScriptKey(
    val tag: String,
    val label: String,
    val bookLanguage: BookLanguage,
    val sample: String,
) {
    ZhHans("zh_hans", "简体中文", BookLanguage.Simplified, "他在十字路口彷徨了许久"),
    ZhHant("zh_hant", "繁體中文", BookLanguage.Traditional, "他在十字路口彷徨了許久"),
    Ja("ja", "日本語", BookLanguage.Japanese, "黄昏の空が赤く染まった"),
    Ko("ko", "한국어", BookLanguage.Korean, "붉은 노을이 바다 위로 번졌다"),
    Latin("latin", "Latin", BookLanguage.English, "Soft crepuscular light"),
    ;

    companion object {
        fun of(lang: BookLanguage?): CardScriptKey = when (lang) {
            BookLanguage.Simplified -> ZhHans
            BookLanguage.Traditional -> ZhHant
            BookLanguage.Japanese -> Ja
            BookLanguage.Korean -> Ko
            else -> Latin
        }

        fun fromTag(raw: String?): CardScriptKey = when (raw?.trim()?.lowercase()) {
            "zh_hans", "zh-hans", "zh", "simplified" -> ZhHans
            "zh_hant", "zh-hant", "traditional" -> ZhHant
            "ja", "japanese" -> Ja
            "ko", "korean" -> Ko
            else -> Latin
        }
    }
}

internal sealed class CardFontChoice {
    data object Auto : CardFontChoice()
    data object Reader : CardFontChoice()
    data object Ui : CardFontChoice()
    data class Family(val name: String) : CardFontChoice()

    fun toJson(): JSONObject = when (this) {
        Auto -> JSONObject().put("mode", "auto")
        Reader -> JSONObject().put("mode", "reader")
        Ui -> JSONObject().put("mode", "ui")
        is Family -> JSONObject().put("mode", "family").put("family", name)
    }

    companion object {
        fun fromJson(o: JSONObject?): CardFontChoice? {
            if (o == null) return null
            return when (o.optString("mode")) {
                "auto" -> Auto
                "reader" -> Reader
                "ui" -> Ui
                "family" -> o.optString("family").trim().takeIf { it.isNotEmpty() }?.let(::Family)
                else -> null
            }
        }
    }
}

internal data class PartOverride(
    val font: CardFontChoice? = null,
    val weight: Int? = null,
    val size: Float? = null,
) {
    val isEmpty: Boolean get() = font == null && weight == null && size == null
}

internal data class ScopeTypography(
    val scale: Float? = null,
    val largerQuestion: Boolean? = null,
    val parts: Map<CardPart, PartOverride> = emptyMap(),
) {
    val isEmpty: Boolean get() = scale == null && largerQuestion == null && parts.values.all { it.isEmpty }
    val overrideCount: Int
        get() = (if (scale != null) 1 else 0) +
            (if (largerQuestion != null) 1 else 0) +
            parts.values.count { !it.isEmpty }
}

internal data class CardTypographyPrefs(
    val byScript: Map<CardScriptKey, ScopeTypography> = emptyMap(),
    val byDeck: Map<Long, ScopeTypography> = emptyMap(),
) {
    fun deckOverrideCount(deckId: Long): Int = byDeck[deckId]?.overrideCount ?: 0
    fun hasDeckOverride(deckId: Long): Boolean = deckOverrideCount(deckId) > 0
    fun isScriptModified(script: CardScriptKey): Boolean = byScript[script]?.isEmpty == false

    fun resolve(script: CardScriptKey, deckChain: List<Long>): ResolvedCardTypographyData {
        val langScope = byScript[script]
        val deckScale = deckChain.firstNotNullOfOrNull { byDeck[it]?.scale }
        val scale = clampCardScale(deckScale ?: langScope?.scale ?: 1f)
        val deckLarger = deckChain.firstNotNullOfOrNull { byDeck[it]?.largerQuestion }
        val largerQuestion = deckLarger ?: langScope?.largerQuestion ?: true

        val resolved = CardPart.entries.associateWith { part ->
            val lp = langScope?.parts?.get(part)
            val dFont = deckChain.firstNotNullOfOrNull { byDeck[it]?.parts?.get(part)?.font }
            val dWeight = deckChain.firstNotNullOfOrNull { byDeck[it]?.parts?.get(part)?.weight }
            val dSize = deckChain.firstNotNullOfOrNull { byDeck[it]?.parts?.get(part)?.size }
            ResolvedPartData(
                font = dFont ?: lp?.font ?: CardFontChoice.Auto,
                weight = dWeight ?: lp?.weight,
                size = part.clampSize(dSize ?: lp?.size ?: part.defaultSize),
                fromDeck = dFont != null || dWeight != null || dSize != null,
                fontFromDeck = dFont != null,
                weightFromDeck = dWeight != null,
                sizeFromDeck = dSize != null,
            )
        }
        return ResolvedCardTypographyData(
            script = script,
            scale = scale,
            scaleFromDeck = deckScale != null,
            largerQuestion = largerQuestion,
            largerQuestionFromDeck = deckLarger != null,
            parts = resolved,
        )
    }

    fun copySizesToAllLanguages(from: CardScriptKey): CardTypographyPrefs {
        val src = resolve(from, emptyList())
        val next = byScript.toMutableMap()
        for (sk in CardScriptKey.entries) {
            if (sk == from) continue
            val cur = next[sk] ?: ScopeTypography()
            val newParts = cur.parts.toMutableMap()
            for (part in CardPart.entries) {
                val sz = src.part(part).size
                val po = newParts[part] ?: PartOverride()
                val updated = po.copy(size = if (abs(sz - part.defaultSize) < 0.05f) null else sz)
                if (updated.isEmpty) newParts.remove(part) else newParts[part] = updated
            }
            val updatedScope = ScopeTypography(
                scale = if (abs(src.scale - 1f) < 0.001f) null else src.scale,
                largerQuestion = if (src.largerQuestion) null else false,
                parts = newParts,
            )
            if (updatedScope.isEmpty) next.remove(sk) else next[sk] = updatedScope
        }
        return copy(byScript = next)
    }

    fun toJson(): JSONObject {
        fun scopeJson(s: ScopeTypography): JSONObject {
            val o = JSONObject()
            s.scale?.let { o.put("scale", it.toDouble()) }
            s.largerQuestion?.let { o.put("larger_question", it) }
            if (s.parts.isNotEmpty()) {
                val pObj = JSONObject()
                for ((part, po) in s.parts) {
                    if (po.isEmpty) continue
                    val item = JSONObject()
                    po.font?.let { item.put("font", it.toJson()) }
                    po.weight?.let { item.put("weight", it) }
                    po.size?.let { item.put("size", it.toDouble()) }
                    pObj.put(part.tag, item)
                }
                if (pObj.length() > 0) o.put("parts", pObj)
            }
            return o
        }
        val root = JSONObject()
        val scriptsObj = JSONObject()
        for ((k, v) in byScript) if (!v.isEmpty) scriptsObj.put(k.tag, scopeJson(v))
        if (scriptsObj.length() > 0) root.put("by_script", scriptsObj)
        val decksObj = JSONObject()
        for ((k, v) in byDeck) if (!v.isEmpty) decksObj.put(k.toString(), scopeJson(v))
        if (decksObj.length() > 0) root.put("by_deck", decksObj)
        return root
    }

    companion object {
        fun fromJson(raw: String): CardTypographyPrefs = runCatching {
            val root = JSONObject(raw)
            fun parseScope(o: JSONObject): ScopeTypography {
                val scale = if (o.has("scale")) clampCardScale(o.optDouble("scale", 1.0).toFloat()) else null
                val larger = if (o.has("larger_question")) o.optBoolean("larger_question", true) else null
                val pMap = mutableMapOf<CardPart, PartOverride>()
                val partsObj = o.optJSONObject("parts")
                if (partsObj != null) {
                    for (part in CardPart.entries) {
                        val item = partsObj.optJSONObject(part.tag) ?: continue
                        val po = PartOverride(
                            font = CardFontChoice.fromJson(item.optJSONObject("font")),
                            weight = if (item.has("weight")) item.optInt("weight").coerceIn(100, 900) else null,
                            size = if (item.has("size")) part.clampSize(item.optDouble("size").toFloat()) else null,
                        )
                        if (!po.isEmpty) pMap[part] = po
                    }
                }
                return ScopeTypography(scale, larger, pMap)
            }
            val byScript = mutableMapOf<CardScriptKey, ScopeTypography>()
            root.optJSONObject("by_script")?.let { obj ->
                for (sk in CardScriptKey.entries) {
                    obj.optJSONObject(sk.tag)?.let(::parseScope)?.takeIf { !it.isEmpty }?.let { byScript[sk] = it }
                }
            }
            val byDeck = mutableMapOf<Long, ScopeTypography>()
            root.optJSONObject("by_deck")?.let { obj ->
                val it = obj.keys()
                while (it.hasNext()) {
                    val k = it.next()
                    val id = k.toLongOrNull() ?: continue
                    obj.optJSONObject(k)?.let(::parseScope)?.takeIf { !it.isEmpty }?.let { byDeck[id] = it }
                }
            }
            CardTypographyPrefs(byScript, byDeck)
        }.getOrDefault(CardTypographyPrefs())
    }
}

internal data class ResolvedPartData(
    val font: CardFontChoice,
    val weight: Int?,
    val size: Float,
    val fromDeck: Boolean,
    val fontFromDeck: Boolean,
    val weightFromDeck: Boolean,
    val sizeFromDeck: Boolean,
)

internal data class ResolvedCardTypographyData(
    val script: CardScriptKey,
    val scale: Float,
    val scaleFromDeck: Boolean,
    val largerQuestion: Boolean,
    val largerQuestionFromDeck: Boolean,
    val parts: Map<CardPart, ResolvedPartData>,
) {
    fun part(p: CardPart): ResolvedPartData = parts[p] ?: ResolvedPartData(CardFontChoice.Auto, null, p.defaultSize, false, false, false, false)

    fun effectiveSizeSp(p: CardPart, question: Boolean): Float {
        val base = part(p).size
        val boost = if (question && largerQuestion && (p == CardPart.Sentence || p == CardPart.Meaning)) 1.2f else 1f
        return (base * boost * scale).coerceIn(9f, 180f)
    }
}

internal fun clampCardScale(scale: Float): Float {
    if (scale.isNaN() || scale.isInfinite() || scale <= 0f) return 1f
    return ((scale * 20f).roundToInt() / 20f).coerceIn(CARD_MIN_SCALE, CARD_MAX_SCALE)
}

/** Per-device store backed by SharedPreferences (`review_typography`), migrating legacy `study_zoom`. */
internal object CardTypographyStore {
    private const val PREFS = "review_typography"
    private const val KEY_JSON = "prefs_json"
    private const val KEY_MIGRATED_ZOOM = "migrated_study_zoom"

    @Volatile
    private var loaded = false
    private var _prefs = CardTypographyPrefs()

    var version by mutableIntStateOf(0)
        private set

    fun prefs(context: Context): CardTypographyPrefs {
        init(context)
        version
        return _prefs
    }

    fun init(context: Context) {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            val sp = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val raw = sp.getString(KEY_JSON, null)
            var p = if (raw != null) CardTypographyPrefs.fromJson(raw) else CardTypographyPrefs()
            if (!sp.getBoolean(KEY_MIGRATED_ZOOM, false)) {
                val legacy = context.getSharedPreferences("review", Context.MODE_PRIVATE).getFloat("study_zoom", 1f)
                val clean = clampCardScale(legacy)
                if (abs(clean - 1f) >= 0.001f && p.byScript.isEmpty()) {
                    val seeded = CardScriptKey.entries.associateWith { ScopeTypography(scale = clean) }
                    p = p.copy(byScript = seeded)
                    sp.edit { putString(KEY_JSON, p.toJson().toString()) }
                }
                sp.edit { putBoolean(KEY_MIGRATED_ZOOM, true) }
            }
            _prefs = p
            loaded = true
        }
    }

    fun update(context: Context, transform: (CardTypographyPrefs) -> CardTypographyPrefs) {
        init(context)
        val next = transform(_prefs)
        _prefs = next
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            putString(KEY_JSON, next.toJson().toString())
        }
        version++
    }
}

internal fun updateScope(
    prefs: CardTypographyPrefs,
    script: CardScriptKey,
    deckScope: Long?,
    transform: (ScopeTypography) -> ScopeTypography,
): CardTypographyPrefs {
    return if (deckScope != null) {
        val next = prefs.byDeck.toMutableMap()
        val updated = transform(next[deckScope] ?: ScopeTypography())
        if (updated.isEmpty) next.remove(deckScope) else next[deckScope] = updated
        prefs.copy(byDeck = next)
    } else {
        val next = prefs.byScript.toMutableMap()
        val updated = transform(next[script] ?: ScopeTypography())
        if (updated.isEmpty) next.remove(script) else next[script] = updated
        prefs.copy(byScript = next)
    }
}

internal fun updatePartOverride(
    scope: ScopeTypography,
    part: CardPart,
    transform: (PartOverride) -> PartOverride,
): ScopeTypography {
    val nextParts = scope.parts.toMutableMap()
    val updated = transform(nextParts[part] ?: PartOverride())
    if (updated.isEmpty) nextParts.remove(part) else nextParts[part] = updated
    return scope.copy(parts = nextParts)
}

internal fun formatSizeSp(size: Float): String =
    if (abs(size - size.roundToInt()) < 0.05f) "${size.roundToInt()} sp" else "%.1f sp".format(size)

internal fun fontChoiceShortLabel(choice: CardFontChoice, readerFont: ReaderFont, script: CardScriptKey): String = when (choice) {
    CardFontChoice.Auto -> "Default"
    CardFontChoice.Reader -> "Reader (${readerFontLabel(readerFont, script.bookLanguage)})"
    CardFontChoice.Ui -> "App UI"
    is CardFontChoice.Family -> choice.name
}

internal fun fontChoiceFullLabel(choice: CardFontChoice, part: CardPart, readerFont: ReaderFont, script: CardScriptKey): String = when (choice) {
    CardFontChoice.Auto -> when {
        part == CardPart.Dictionary -> "Default · Dictionary"
        part.autoUsesReaderFont(script) -> "Default · Reader (${readerFontLabel(readerFont, script.bookLanguage)})"
        else -> "Default · App UI"
    }
    CardFontChoice.Reader -> "Follow reader font (${readerFontLabel(readerFont, script.bookLanguage)})"
    CardFontChoice.Ui -> "Follow app UI font"
    is CardFontChoice.Family -> {
        val has = ReaderTypefaces.namedFont(choice.name) != null
        if (has) choice.name else "${choice.name} (not installed)"
    }
}

/**
 * Compact non-blocking bottom panel docked over the bottom of ReviewStudyScreen so the
 * live flashcard stays visible and tappable above it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun CardTypographyStudyPanel(
    tab: ReviewTab,
    script: CardScriptKey,
    deckId: Long,
    deckName: String,
    selectedPart: CardPart,
    deckScope: Long?,
    onSelectPart: (CardPart) -> Unit,
    onSetDeckScope: (Long?) -> Unit,
    onBackToMenu: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val readerFont = rememberCardFont(tab.model)
    val prefs = CardTypographyStore.prefs(context)
    val isDeck = deckScope != null
    val chain = remember(deckScope, tab.summary) { tab.deckChain(deckScope) }
    val resolved = remember(prefs, script, chain) { prefs.resolve(script, chain) }
    var pickingFont by remember { mutableStateOf(false) }

    BackHandler { onClose() }

    val panelShape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp)
    val accent = if (p.isEInk) p.text else if (isDeck) p.teal else p.accent
    val accentText = if (p.isEInk) p.text else if (isDeck) p.teal else p.accentText
    val accentSoft = if (p.isEInk) p.surface else accent.copy(alpha = if (p.dark) 0.18f else 0.12f)
    val dCount = prefs.deckOverrideCount(deckId)
    val scalePct = (resolved.scale * 100f).roundToInt()

    PagedColumn(
        modifier = modifier
            .fillMaxWidth()
            .clip(panelShape)
            .background(p.base)
            .border(if (p.isEInk) 2.dp else 1.dp, p.border, panelShape)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        // Grab handle
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Spacer(Modifier.size(36.dp, 4.dp).clip(CircleShape).background(p.border))
        }

        // Header: Back to ... menu | Title | Overall scale | Close
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                GlyphButton(Glyph.Back, "Back to menu", onClick = onBackToMenu)
                Text("Card fonts & sizes", style = MaterialTheme.typography.titleSmall, color = p.text)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                CompactStepButton(Glyph.Remove, "Decrease overall scale", enabled = resolved.scale > CARD_MIN_SCALE + 0.001f) {
                    val next = clampCardScale(resolved.scale - 0.05f)
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            sc.copy(scale = if (deckScope == null && abs(next - 1f) < 0.001f) null else next)
                        }
                    }
                }
                Text(
                    "$scalePct%",
                    Modifier
                        .clickable {
                            CardTypographyStore.update(context) { pr ->
                                updateScope(pr, script, deckScope) { sc -> sc.copy(scale = null) }
                            }
                        }
                        .padding(horizontal = 6.dp, vertical = 4.dp),
                    style = MaterialTheme.typography.labelMedium,
                    color = if (scalePct != 100) accentText else p.muted,
                    fontWeight = FontWeight.SemiBold,
                )
                CompactStepButton(Glyph.Add, "Increase overall scale", enabled = resolved.scale < CARD_MAX_SCALE - 0.001f) {
                    val next = clampCardScale(resolved.scale + 0.05f)
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            sc.copy(scale = if (deckScope == null && abs(next - 1f) < 0.001f) null else next)
                        }
                    }
                }
                GlyphButton(Glyph.Close, "Close", onClick = onClose)
            }
        }

        // Scope Switcher: Language (all decks) vs This deck
        YeduSegmentedControl(
            listOf(false, true),
            isDeck,
            { deck ->
                if (!deck) "${script.label} · All"
                else if (dCount > 0) "This deck ($dCount)"
                else "This deck"
            },
            { wantDeck -> onSetDeckScope(if (wantDeck) deckId else null) },
            Modifier.fillMaxWidth(),
        )

        if (isDeck) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Text("Overrides for $deckName", style = MaterialTheme.typography.labelSmall, color = p.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                Text("Inherits ${script.label}", style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
        }

        // Scrollable 6-part chip strip
        ChipRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            for (part in CardPart.entries) {
                val active = selectedPart == part
                val mod = if (isDeck) prefs.byDeck[deckId]?.parts?.get(part)?.isEmpty == false
                else prefs.byScript[script]?.parts?.get(part)?.isEmpty == false
                val sz = resolved.part(part).size
                val chipShape = RoundedCornerShape(10.dp)
                Row(
                    Modifier
                        .clip(chipShape)
                        .background(if (!active) p.mantle else if (p.isEInk) p.text else accentSoft)
                        .border(if (active) 1.5.dp else 1.dp, if (active) accent else p.border, chipShape)
                        .clickable(role = Role.Tab) { onSelectPart(part) }
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val fg = if (!active) p.text else if (p.isEInk) p.base else accentText
                    if (mod) Spacer(Modifier.size(5.dp).clip(CircleShape).background(if (active && p.isEInk) p.base else accent))
                    Text(part.shortLabel, style = MaterialTheme.typography.labelMedium, color = fg, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium)
                    Text(
                        if (abs(sz - sz.roundToInt()) < 0.05f) "${sz.roundToInt()}" else "%.1f".format(sz),
                        style = MaterialTheme.typography.labelSmall,
                        color = fg.soft(0.78f),
                    )
                }
            }
        }

        // Selected part controls card
        PartEditorCard(
            prefs = prefs,
            script = script,
            deckScope = deckScope,
            studyDeckId = deckId,
            studyDeckName = deckName,
            part = selectedPart,
            resolved = resolved,
            readerFont = readerFont,
            onOpenFontPicker = { pickingFont = true },
            onJumpToDeck = { onSetDeckScope(deckId) },
        )

        // Footer: Larger on front + Reset / Copy sizes
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Row(
                Modifier.clickable(role = Role.Switch) {
                    val next = !resolved.largerQuestion
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            sc.copy(largerQuestion = if (deckScope == null && next) null else next)
                        }
                    }
                },
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                YeduSwitch(resolved.largerQuestion, { next ->
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            sc.copy(largerQuestion = if (deckScope == null && next) null else next)
                        }
                    }
                })
                Text("Larger on front", style = MaterialTheme.typography.labelMedium, color = p.text)
            }
            if (isDeck) {
                TextButton(
                    onClick = {
                        CardTypographyStore.update(context) { pr -> pr.copy(byDeck = pr.byDeck - deckId) }
                        tab.notice = "Cleared overrides for $deckName" to null
                    },
                    enabled = dCount > 0,
                ) { Text("Clear deck") }
            } else {
                Row {
                    TextButton(
                        onClick = {
                            CardTypographyStore.update(context) { pr -> pr.copySizesToAllLanguages(script) }
                            tab.notice = "Copied card sizes to all languages" to null
                        },
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                            Symbol(Glyph.Copy, p.accentText, 16)
                            Text("Copy sizes")
                        }
                    }
                    TextButton(
                        onClick = {
                            CardTypographyStore.update(context) { pr -> pr.copy(byScript = pr.byScript - script) }
                            tab.notice = "Reset ${script.label} card typography" to null
                        },
                        enabled = prefs.isScriptModified(script),
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                            Symbol(Glyph.Refresh, if (prefs.isScriptModified(script)) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                            Text("Reset")
                        }
                    }
                }
            }
        }
    }

    if (pickingFont) {
        CardFontPickerSheet(
            prefs = prefs,
            script = script,
            deckScope = deckScope,
            part = selectedPart,
            readerFont = readerFont,
            onDismiss = { pickingFont = false },
        )
    }
}

@Composable
private fun CompactStepButton(glyph: Glyph, description: String, enabled: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(8.dp)
    Box(
        Modifier
            .size(30.dp)
            .clip(shape)
            .background(if (p.isEInk) p.base else p.surface)
            .border(1.dp, p.border, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        Symbol(
            glyph,
            if (enabled) p.text else p.muted.copy(alpha = 0.45f),
            16,
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PartEditorCard(
    prefs: CardTypographyPrefs,
    script: CardScriptKey,
    deckScope: Long?,
    studyDeckId: Long?,
    studyDeckName: String?,
    part: CardPart,
    resolved: ResolvedCardTypographyData,
    readerFont: ReaderFont,
    onOpenFontPicker: () -> Unit,
    onJumpToDeck: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val isDeck = deckScope != null
    val rPart = resolved.part(part)
    val langPart = remember(prefs, script, part) { prefs.resolve(script, emptyList()).part(part) }
    val deckPo = deckScope?.let { prefs.byDeck[it]?.parts?.get(part) }
    val langPo = prefs.byScript[script]?.parts?.get(part)
    val canReset = if (isDeck) deckPo?.isEmpty == false else langPo?.isEmpty == false
    val accent = if (p.isEInk) p.text else if (isDeck) p.teal else p.accent
    val accentText = if (p.isEInk) p.text else if (isDeck) p.teal else p.accentText
    val boxShape = RoundedCornerShape(14.dp)

    val fontLabel = if (isDeck && deckPo?.font == null) {
        "Inherited · ${fontChoiceShortLabel(langPart.font, readerFont, script)}"
    } else {
        fontChoiceFullLabel(rPart.font, part, readerFont, script)
    }

    val weights = remember(rPart.font, ReaderTypefaces.version, readerFont, script) {
        val famName = when (val f = rPart.font) {
            is CardFontChoice.Family -> f.name
            CardFontChoice.Reader -> ReaderTypefaces.chosen(
                if (readerFont == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans,
                script.bookLanguage,
            )?.family
            CardFontChoice.Auto -> if (part.autoUsesReaderFont(script)) {
                ReaderTypefaces.chosen(
                    if (readerFont == ReaderFont.Serif) ReaderFontSlot.Serif else ReaderFontSlot.Sans,
                    script.bookLanguage,
                )?.family
            } else null
            CardFontChoice.Ui -> null
        }
        val faces = famName?.let { ReaderTypefaces.namedFont(it)?.faces }
        val real = faces?.let(::availableBodyWeights).orEmpty()
        if (real.size > 1) real else listOf(400, 500, 600)
    }
    val effectiveWeight = rPart.weight ?: if (part == CardPart.Reading) 500 else 400

    Column(
        Modifier
            .fillMaxWidth()
            .clip(boxShape)
            .background(if (p.isEInk) p.base else p.mantle)
            .border(1.dp, p.border, boxShape)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        // Notice if editing Language while current study deck overrides this part
        if (!isDeck && studyDeckId != null && studyDeckName != null && prefs.byDeck[studyDeckId]?.parts?.get(part)?.isEmpty == false) {
            val bannerShape = RoundedCornerShape(8.dp)
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(bannerShape)
                    .background(if (p.isEInk) p.base else p.teal.copy(alpha = 0.14f))
                    .border(1.dp, if (p.isEInk) p.text else p.teal.soft(0.5f), bannerShape)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                Arrangement.SpaceBetween,
                Alignment.CenterVertically,
            ) {
                Text("$studyDeckName overrides this", style = MaterialTheme.typography.labelSmall, color = if (p.isEInk) p.text else p.teal, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    "Edit deck",
                    Modifier.clickable(onClick = onJumpToDeck).padding(start = 8.dp),
                    style = MaterialTheme.typography.labelSmall,
                    color = if (p.isEInk) p.text else p.teal,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }

        // Font selector row
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Text(
                if (isDeck && deckPo?.font != null) "Font · deck override" else "Font",
                style = MaterialTheme.typography.labelSmall,
                color = p.muted,
            )
            if (canReset) {
                Text(
                    if (isDeck) "Inherit ${script.label}" else "Reset ${part.shortLabel.lowercase()}",
                    Modifier.clickable {
                        CardTypographyStore.update(context) { pr ->
                            updateScope(pr, script, deckScope) { sc -> sc.copy(parts = sc.parts - part) }
                        }
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = accentText,
                    fontWeight = FontWeight.Medium,
                )
            }
        }
        val rowShape = RoundedCornerShape(10.dp)
        Row(
            Modifier
                .fillMaxWidth()
                .clip(rowShape)
                .background(p.base)
                .border(1.dp, p.border, rowShape)
                .clickable(role = Role.Button, onClick = onOpenFontPicker)
                .heightIn(min = 42.dp)
                .padding(horizontal = 12.dp),
            Arrangement.SpaceBetween,
            Alignment.CenterVertically,
        ) {
            Text(fontLabel, style = MaterialTheme.typography.bodyMedium, color = p.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            Symbol(Glyph.Expand, p.muted, 13)
        }

        // Weight pills
        if (weights.size > 1) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Text("Weight", style = MaterialTheme.typography.labelSmall, color = p.muted)
                Text("$effectiveWeight · ${weightDisplayName(effectiveWeight)}", style = MaterialTheme.typography.labelSmall, color = p.muted)
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for (w in weights) {
                    val on = effectiveWeight == w
                    val wShape = RoundedCornerShape(8.dp)
                    Box(
                        Modifier
                            .clip(wShape)
                            .background(if (!on) p.base else if (p.isEInk) p.text else accent.copy(alpha = 0.16f))
                            .border(1.dp, if (on) accent else p.border, wShape)
                            .clickable {
                                CardTypographyStore.update(context) { pr ->
                                    updateScope(pr, script, deckScope) { sc ->
                                        updatePartOverride(sc, part) { po -> po.copy(weight = w) }
                                    }
                                }
                            }
                            .padding(horizontal = 10.dp, vertical = 5.dp),
                    ) {
                        Text(
                            weightDisplayName(w),
                            style = MaterialTheme.typography.labelSmall,
                            color = if (!on) p.text else if (p.isEInk) p.base else accentText,
                            fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                        )
                    }
                }
            }
        }

        // Size stepper + slider (slider hidden on E-Ink for clean ghost-free interaction)
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Text(
                if (part == CardPart.Word) "Size (back target)" else "Size",
                style = MaterialTheme.typography.labelSmall,
                color = p.muted,
            )
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                CompactStepButton(Glyph.Remove, "Decrease size", enabled = rPart.size > part.minSize + 0.05f) {
                    val next = part.clampSize(((rPart.size - part.stepSize) / part.stepSize).roundToInt() * part.stepSize)
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            updatePartOverride(sc, part) { po ->
                                po.copy(size = if (deckScope == null && abs(next - part.defaultSize) < 0.05f) null else next)
                            }
                        }
                    }
                }
                Text(
                    formatSizeSp(rPart.size),
                    Modifier.width(56.dp),
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.labelLarge,
                    color = p.text,
                    fontWeight = FontWeight.SemiBold,
                )
                CompactStepButton(Glyph.Add, "Increase size", enabled = rPart.size < part.maxSize - 0.05f) {
                    val next = part.clampSize(((rPart.size + part.stepSize) / part.stepSize).roundToInt() * part.stepSize)
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            updatePartOverride(sc, part) { po ->
                                po.copy(size = if (deckScope == null && abs(next - part.defaultSize) < 0.05f) null else next)
                            }
                        }
                    }
                }
            }
        }
        if (!p.isEInk) {
            YeduSlider(
                value = rPart.size,
                onValueChange = { raw ->
                    val snapped = part.clampSize((raw / part.stepSize).roundToInt() * part.stepSize)
                    if (abs(snapped - rPart.size) >= 0.05f) {
                        CardTypographyStore.update(context) { pr ->
                            updateScope(pr, script, deckScope) { sc ->
                                updatePartOverride(sc, part) { po ->
                                    po.copy(size = if (deckScope == null && abs(snapped - part.defaultSize) < 0.05f) null else snapped)
                                }
                            }
                        }
                    }
                },
                valueRange = part.minSize..part.maxSize,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (part == CardPart.Word && resolved.largerQuestion) {
            val qMax = (rPart.size * resolved.scale * (112f / 62f)).coerceIn(22f, 180f).roundToInt()
            Text(
                "Question side auto-scales up to $qMax sp (shrinks to fit long words).",
                style = MaterialTheme.typography.labelSmall,
                color = p.muted,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CardFontPickerSheet(
    prefs: CardTypographyPrefs,
    script: CardScriptKey,
    deckScope: Long?,
    part: CardPart,
    readerFont: ReaderFont,
    onDismiss: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val store = remember(context) { ReaderFontStore(context) }
    var installed by remember { mutableStateOf<List<InstalledFont>?>(null) }
    val dlVersion = FontDownloads.finished
    LaunchedEffect(dlVersion) {
        installed = withContext(Dispatchers.IO) { store.scan() }
    }

    val isDeck = deckScope != null
    val deckFont = deckScope?.let { prefs.byDeck[it]?.parts?.get(part)?.font }
    val langFont = prefs.resolve(script, emptyList()).part(part).font

    fun pick(choice: CardFontChoice?, faces: ChosenFont? = null) {
        if (faces != null) ReaderTypefaces.rememberNamedFont(context, faces)
        CardTypographyStore.update(context) { pr ->
            updateScope(pr, script, deckScope) { sc ->
                updatePartOverride(sc, part) { po ->
                    val clean = if (!isDeck && choice == CardFontChoice.Auto) null else choice
                    po.copy(font = clean, weight = null)
                }
            }
        }
        onDismiss()
    }

    YeduSheet(onDismiss) {
        PagedColumn(
            modifier = Modifier
                .fillMaxWidth(),
            inner = Modifier
                .padding(bottom = 24.dp),
        ) {
            Text(
                "${part.label} font · ${script.label}",
                Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                style = MaterialTheme.typography.titleMedium,
            )

            if (isDeck) {
                SheetRow(
                    if (deckFont == null) Glyph.Confirm else null,
                    "Inherit from ${script.label} (${fontChoiceShortLabel(langFont, readerFont, script)})",
                ) { pick(null) }
            }
            SheetRow(
                if ((isDeck && deckFont == CardFontChoice.Auto) || (!isDeck && langFont == CardFontChoice.Auto)) Glyph.Confirm else null,
                fontChoiceFullLabel(CardFontChoice.Auto, part, readerFont, script),
            ) { pick(CardFontChoice.Auto) }
            SheetRow(
                if ((isDeck && deckFont == CardFontChoice.Reader) || (!isDeck && langFont == CardFontChoice.Reader)) Glyph.Confirm else null,
                fontChoiceFullLabel(CardFontChoice.Reader, part, readerFont, script),
            ) { pick(CardFontChoice.Reader) }
            SheetRow(
                if ((isDeck && deckFont == CardFontChoice.Ui) || (!isDeck && langFont == CardFontChoice.Ui)) Glyph.Confirm else null,
                "Follow app UI font",
            ) { pick(CardFontChoice.Ui) }

            val allFonts = installed
            if (allFonts == null) {
                Text("Scanning installed fonts…", Modifier.padding(horizontal = 24.dp, vertical = 12.dp), color = p.muted, style = MaterialTheme.typography.bodySmall)
            } else {
                val wantLang = script.bookLanguage
                val matching = allFonts.filter { fontFitsBookLanguage(it.info, wantLang) }
                if (matching.isNotEmpty()) {
                    HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 6.dp), color = p.border.soft(0.5f))
                    Text("${script.label.uppercase()} FONTS", Modifier.padding(horizontal = 24.dp, vertical = 4.dp), style = kickerStyle(), color = p.muted)
                    for (fam in matching) {
                        val active = if (isDeck) (deckFont as? CardFontChoice.Family)?.name?.equals(fam.name, true) == true
                        else (langFont as? CardFontChoice.Family)?.name?.equals(fam.name, true) == true
                        FontOptionRow(fam, script.sample, active) {
                            pick(CardFontChoice.Family(fam.name), ChosenFont(fam.name, fam.info.faces))
                        }
                    }
                }
                if (!wantLang.isLatin && part.allowsLatinFonts) {
                    val latin = allFonts.filter { fontFitsBookLanguage(it.info, BookLanguage.English) && matching.none { m -> m.name == it.name } }.take(20)
                    if (latin.isNotEmpty()) {
                        HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 6.dp), color = p.border.soft(0.5f))
                        Text("LATIN / BILINGUAL FONTS", Modifier.padding(horizontal = 24.dp, vertical = 4.dp), style = kickerStyle(), color = p.muted)
                        for (fam in latin) {
                            val active = if (isDeck) (deckFont as? CardFontChoice.Family)?.name?.equals(fam.name, true) == true
                            else (langFont as? CardFontChoice.Family)?.name?.equals(fam.name, true) == true
                            FontOptionRow(fam, "twilight; dusk; evening", active) {
                                pick(CardFontChoice.Family(fam.name), ChosenFont(fam.name, fam.info.faces))
                            }
                        }
                    }
                }
                // Curated downloadable fonts
                val offers = remember(matching, wantLang) {
                    fontDownloads().filter { dl ->
                        val langMatch = when (wantLang) {
                            BookLanguage.Simplified, BookLanguage.Traditional -> dl.lang == "zh"
                            BookLanguage.Japanese -> dl.lang == "ja"
                            BookLanguage.Korean -> dl.lang == "ko"
                            else -> dl.lang !in setOf("zh", "ja", "ko")
                        }
                        langMatch && matching.none { it.name.equals(dl.family, ignoreCase = true) }
                    }
                }
                if (offers.isNotEmpty()) {
                    HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 6.dp), color = p.border.soft(0.5f))
                    Text("DOWNLOADABLE FONTS", Modifier.padding(horizontal = 24.dp, vertical = 4.dp), style = kickerStyle(), color = p.muted)
                    for (dl in offers) {
                        val prog = FontDownloads.progress[dl.id]
                        val mb = dl.files.sumOf { it.size.toLong() } / 1_000_000.0
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .clickable(enabled = prog == null) {
                                    FontDownloads.start(context, dl) { info ->
                                        if (info != null) {
                                            pick(CardFontChoice.Family(info.name), ChosenFont(info.name, info.faces))
                                        }
                                    }
                                }
                                .padding(horizontal = 24.dp, vertical = 10.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                                Text(dl.label, style = MaterialTheme.typography.bodyMedium, color = p.text, modifier = Modifier.weight(1f))
                                if (prog != null) {
                                    Text(
                                        "${(prog * 100).roundToInt()}%",
                                        style = MaterialTheme.typography.labelMedium,
                                        color = p.accentText,
                                    )
                                } else {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                        Symbol(Glyph.Download, p.accentText, 14)
                                        Text(
                                            "%.1f MB".format(mb),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = p.accentText,
                                        )
                                    }
                                }
                            }
                            if (prog != null) LinearProgressIndicator(progress = { prog }, modifier = Modifier.fillMaxWidth())
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun FontOptionRow(fam: InstalledFont, sample: String, active: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    val previewFf = remember(fam.name) { ReaderTypefaces.preview(fam.info)?.let(::FontFamily) }
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 24.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                fam.label,
                style = MaterialTheme.typography.bodyMedium,
                color = if (active) p.accentText else p.text,
                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                sample,
                fontFamily = previewFf,
                fontSize = 14.sp,
                color = p.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (active) Symbol(Glyph.Confirm, p.accentText, 18)
    }
}

private fun fontFitsBookLanguage(info: io.github.caocaochan.hanstat.readerbridge.FontFamilyInfo, lang: BookLanguage): Boolean =
    when {
        lang == BookLanguage.Simplified || lang == BookLanguage.Traditional -> info.chinese
        lang == BookLanguage.Japanese -> info.japanese
        lang == BookLanguage.Korean -> info.hangul
        lang.isLatin -> info.latin
        else -> info.latin
    }

/**
 * Full-screen Card Appearance editor (opened from Settings > Review or Deck Options),
 * featuring Language pills, Scope selector (Language default vs Deck override),
 * live tappable ReviewCardView preview, and per-part controls.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun CardTypographyEditorOverlay(tab: ReviewTab) {
    val target = tab.typographyEditor ?: return
    val p = LocalYedu.current
    val context = LocalContext.current
    val readerFont = rememberCardFont(tab.model)
    var script by remember(target) { mutableStateOf(target.first) }
    var deckScope by remember(target) { mutableStateOf(target.second) }
    var selectedPart by remember { mutableStateOf(CardPart.Word) }
    var previewAnswer by remember { mutableStateOf(true) }
    var pickingFont by remember { mutableStateOf(false) }
    var pickingDeck by remember { mutableStateOf(false) }

    val prefs = CardTypographyStore.prefs(context)
    val isDeck = deckScope != null
    val chain = remember(deckScope, tab.summary) { tab.deckChain(deckScope) }
    val resolved = remember(prefs, script, chain) { prefs.resolve(script, chain) }
    val decks = tab.summary?.decks.orEmpty()
    val scalePct = (resolved.scale * 100f).roundToInt()

    // Load rich sample card from Rust for live preview
    val sampleCard = remember(script) {
        runCatching { ShownCard.of(reviewSampleCard(script.tag)) }.getOrNull()
    }
    val cardState = remember(script, previewAnswer) { CardState(answered = previewAnswer) }

    ReviewPageFrame(
        title = "Card fonts & sizes",
        about = "Per device",
        back = { tab.typographyEditor = null },
    ) {
        // Language pills (filtered to scripts of visible languages + existing decks + active script)
        val visCodes = LocalVisibleLangCodes.current
        val visibleScripts = remember(visCodes, script, tab.summary) {
            val extra = tab.summary?.decks?.mapNotNull { it.lang }.orEmpty()
            val flags = visibleLanguageFlags(visibleLanguageCodes(visCodes, extra))
            CardScriptKey.entries.filter { sk ->
                sk == script || when (sk) {
                    CardScriptKey.ZhHans, CardScriptKey.ZhHant -> flags.hasZh
                    CardScriptKey.Ja -> flags.hasJa
                    CardScriptKey.Ko -> flags.hasKo
                    CardScriptKey.Latin -> flags.hasLatin
                }
            }
        }
        ChipRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            for (sk in visibleScripts) {
                val on = sk == script
                val mod = prefs.isScriptModified(sk)
                val shape = RoundedCornerShape(10.dp)
                Row(
                    Modifier
                        .clip(shape)
                        .background(if (!on) p.base else if (p.isEInk) p.text else p.accent.copy(alpha = 0.16f))
                        .border(if (on) 1.5.dp else 1.dp, if (on) (if (p.isEInk) p.text else p.accent) else p.border, shape)
                        .clickable {
                            script = sk
                            deckScope = null
                        }
                        .padding(horizontal = 12.dp, vertical = 7.dp),
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val fg = if (!on) p.text else if (p.isEInk) p.base else p.accentText
                    if (mod) Spacer(Modifier.size(5.dp).clip(CircleShape).background(if (on && p.isEInk) p.base else p.accent))
                    Text(sk.label, style = MaterialTheme.typography.labelMedium, color = fg, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal)
                }
            }
        }

        // Scope picker (All <Lang> decks vs specific Deck override)
        val scopeLabel = deckScope?.let { id ->
            val name = tab.deckName(id)
            val cnt = prefs.deckOverrideCount(id)
            if (cnt > 0) "Deck override · $name ($cnt custom)" else "Deck override · $name"
        } ?: "All ${script.label} decks (language default)"
        val scopeShape = RoundedCornerShape(12.dp)
        Row(
            Modifier
                .fillMaxWidth()
                .clip(scopeShape)
                .background(if (isDeck && !p.isEInk) p.teal.copy(alpha = 0.12f) else p.base)
                .border(1.dp, if (isDeck) (if (p.isEInk) p.text else p.teal) else p.border, scopeShape)
                .clickable(role = Role.Button) { pickingDeck = true }
                .heightIn(min = 44.dp)
                .padding(horizontal = 12.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Symbol(Glyph.Decks, if (isDeck && !p.isEInk) p.teal else p.muted, 16)
            Text(scopeLabel, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = if (isDeck && !p.isEInk) p.teal else p.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Symbol(Glyph.Expand, p.muted, 13)
        }

        // Live preview card (Question / Answer toggle + tap-to-select part)
        if (sampleCard != null) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Text("LIVE PREVIEW · TAP ANY PART", style = kickerStyle(), color = p.muted)
                YeduSegmentedControl(
                    listOf(false, true),
                    previewAnswer,
                    { if (it) "Answer" else "Question" },
                    { previewAnswer = it },
                    Modifier.width(176.dp),
                )
            }
            val stageShape = RoundedCornerShape(16.dp)
            Box(
                Modifier
                    .fillMaxWidth()
                    .clip(stageShape)
                    .background(if (p.isEInk) p.base else p.mantle)
                    .border(1.dp, p.border, stageShape)
                    .padding(10.dp),
                contentAlignment = Alignment.Center,
            ) {
                ReviewCardView(
                    card = sampleCard,
                    state = cardState,
                    act = CardActions(),
                    popup = tab.model.popupSettings,
                    font = readerFont,
                    typography = resolved,
                    highlightPart = selectedPart,
                    highlightDeckScope = isDeck,
                    onSelectPart = { selectedPart = it },
                )
            }
        }

        // Overall scale + Larger on front
        OptionRow(
            if (isDeck && deckScope?.let { prefs.byDeck[it]?.scale } == null) "Overall scale (inherited)" else "Overall scale",
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                CompactStepButton(Glyph.Remove, "Decrease overall scale", enabled = resolved.scale > CARD_MIN_SCALE + 0.001f) {
                    val next = clampCardScale(resolved.scale - 0.05f)
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            sc.copy(scale = if (deckScope == null && abs(next - 1f) < 0.001f) null else next)
                        }
                    }
                }
                Text(
                    "$scalePct%",
                    Modifier.clickable {
                        CardTypographyStore.update(context) { pr ->
                            updateScope(pr, script, deckScope) { sc -> sc.copy(scale = null) }
                        }
                    }.width(46.dp),
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.labelLarge,
                    color = if (scalePct != 100) p.accentText else p.text,
                )
                CompactStepButton(Glyph.Add, "Increase overall scale", enabled = resolved.scale < CARD_MAX_SCALE - 0.001f) {
                    val next = clampCardScale(resolved.scale + 0.05f)
                    CardTypographyStore.update(context) { pr ->
                        updateScope(pr, script, deckScope) { sc ->
                            sc.copy(scale = if (deckScope == null && abs(next - 1f) < 0.001f) null else next)
                        }
                    }
                }
            }
        }
        OptionSwitch("Larger on question side", "boosts word, sentence, and meaning on the front", resolved.largerQuestion) { next ->
            CardTypographyStore.update(context) { pr ->
                updateScope(pr, script, deckScope) { sc ->
                    sc.copy(largerQuestion = if (deckScope == null && next) null else next)
                }
            }
        }

        // Part chips
        ChipRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            val accent = if (p.isEInk) p.text else if (isDeck) p.teal else p.accent
            val accentText = if (p.isEInk) p.text else if (isDeck) p.teal else p.accentText
            for (part in CardPart.entries) {
                val active = selectedPart == part
                val mod = if (isDeck) deckScope?.let { prefs.byDeck[it]?.parts?.get(part)?.isEmpty == false } == true
                else prefs.byScript[script]?.parts?.get(part)?.isEmpty == false
                val sz = resolved.part(part).size
                val shape = RoundedCornerShape(10.dp)
                Row(
                    Modifier
                        .clip(shape)
                        .background(if (!active) p.base else if (p.isEInk) p.text else accent.copy(alpha = 0.16f))
                        .border(if (active) 1.5.dp else 1.dp, if (active) accent else p.border, shape)
                        .clickable { selectedPart = part }
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val fg = if (!active) p.text else if (p.isEInk) p.base else accentText
                    if (mod) Spacer(Modifier.size(5.dp).clip(CircleShape).background(if (active && p.isEInk) p.base else accent))
                    Text(part.shortLabel, style = MaterialTheme.typography.labelMedium, color = fg, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium)
                    Text(if (abs(sz - sz.roundToInt()) < 0.05f) "${sz.roundToInt()}" else "%.1f".format(sz), style = MaterialTheme.typography.labelSmall, color = fg.soft(0.78f))
                }
            }
        }

        PartEditorCard(
            prefs = prefs,
            script = script,
            deckScope = deckScope,
            studyDeckId = null,
            studyDeckName = null,
            part = selectedPart,
            resolved = resolved,
            readerFont = readerFont,
            onOpenFontPicker = { pickingFont = true },
            onJumpToDeck = {},
        )

        // Actions
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            if (isDeck) {
                val did = deckScope!!
                ReviewButton(
                    "Clear deck overrides",
                    Modifier.weight(1f),
                    enabled = prefs.hasDeckOverride(did),
                ) {
                    CardTypographyStore.update(context) { pr -> pr.copy(byDeck = pr.byDeck - did) }
                    tab.notice = "Cleared deck typography overrides" to null
                }
            } else {
                ReviewButton("Copy sizes to all", Modifier.weight(1f), Glyph.Copy) {
                    CardTypographyStore.update(context) { pr -> pr.copySizesToAllLanguages(script) }
                    tab.notice = "Copied card sizes to all languages" to null
                }
                ReviewButton(
                    "Reset ${script.label}",
                    Modifier.weight(1f),
                    Glyph.Refresh,
                    enabled = prefs.isScriptModified(script),
                ) {
                    CardTypographyStore.update(context) { pr -> pr.copy(byScript = pr.byScript - script) }
                    tab.notice = "Reset ${script.label} card typography" to null
                }
            }
        }
    }

    if (pickingFont) {
        CardFontPickerSheet(
            prefs = prefs,
            script = script,
            deckScope = deckScope,
            part = selectedPart,
            readerFont = readerFont,
            onDismiss = { pickingFont = false },
        )
    }

    if (pickingDeck) {
        YeduSheet({ pickingDeck = false }) {
            SheetTitle("Typography scope", Modifier.padding(horizontal = 24.dp, vertical = 8.dp), style = MaterialTheme.typography.titleMedium)
            PagedColumn(
                modifier = Modifier,
                inner = Modifier.padding(bottom = 16.dp),
            ) {
                SheetRow(if (deckScope == null) Glyph.Confirm else null, "All ${script.label} decks (language default)") {
                    deckScope = null
                    pickingDeck = false
                }
                if (decks.isNotEmpty()) HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 4.dp), color = p.border.soft(0.5f))
                for (d in decks) {
                    val cnt = prefs.deckOverrideCount(d.id)
                    val label = if (cnt > 0) "${d.name} ($cnt custom)" else d.name
                    SheetRow(if (deckScope == d.id) Glyph.Confirm else null, label, inset = (d.depth.coerceAtMost(5) * 12).dp) {
                        if (d.lang != null) script = CardScriptKey.fromTag(d.lang)
                        deckScope = d.id
                        pickingDeck = false
                    }
                }
            }
        }
    }
}
