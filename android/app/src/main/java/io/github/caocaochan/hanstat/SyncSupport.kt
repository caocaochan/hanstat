package io.github.caocaochan.hanstat

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import kotlin.math.abs
import kotlin.math.roundToInt

/** Process-wide hook so standalone preference stores can stamp sync timestamps and wake LAN/Dropbox. */
internal object SyncHooks {
    @Volatile
    var onLocalChange: (() -> Unit)? = null

    fun notifyLocalChange() {
        onLocalChange?.invoke()
    }

    fun touchSettingTs(context: Context, vararg keys: String) {
        if (keys.isEmpty()) return
        val prefs = context.applicationContext.getSharedPreferences("sync_settings_ts", Context.MODE_PRIVATE)
        val now = System.currentTimeMillis()
        prefs.edit {
            for (k in keys) {
                val prev = prefs.getLong(k, 0L)
                putLong(k, maxOf(now, prev + 1L))
            }
        }
        notifyLocalChange()
    }
}

internal fun writeFileAtomically(file: File, text: String) {
    val parent = file.parentFile
    if (parent != null && !parent.exists()) parent.mkdirs()
    val tmp = File(parent, "${file.name}.tmp.${System.nanoTime()}")
    try {
        tmp.writeText(text, Charsets.UTF_8)
        runCatching {
            Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
        }.onFailure {
            Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }
    } finally {
        if (tmp.exists()) {
            try {
                tmp.delete()
            } catch (_: Throwable) {
            }
        }
    }
}

/** Max synced text length (256 KiB, matching Rust `MAX_TEXT_BYTES`). */
internal const val MaxSyncTextBytes = 256 * 1024
internal const val OldSyncTextBytes = 4096

/** Split a long text into a <=[maxBytes] UTF-8 prefix for older peers and its remainder. */
internal fun splitTextUtf8(text: String, maxBytes: Int = OldSyncTextBytes): Pair<String, String> {
    if (text.encodeToByteArray().size <= maxBytes) return text to ""
    val head = truncateUtf8Bytes(text, maxBytes)
    return head to text.substring(head.length)
}

// ---------------------------------------------------------------------------
// Left places (mirrors crates/sync/src/lan/left_places.rs)
// ---------------------------------------------------------------------------

internal data class LeftPlace(
    val bookId: String,
    val title: String,
    val device: String,
    val place: LanPlace,
    /** 1-based chapter the book moved to. */
    val chapter: Int,
    /** Unix milliseconds when left behind. */
    val leftAt: Long,
) {
    fun json(): JSONObject = JSONObject()
        .put("book_id", bookId)
        .put("title", title)
        .put("device", device)
        .put("place", place.json())
        .put("chapter", chapter)
        .put("left_at", leftAt)

    companion object {
        private const val NEAR = 400L

        private fun placesParted(local: LanPlace, incoming: LanPlace): Boolean {
            if (local.revision == incoming.revision) return false
            if (local.hasAncestor(incoming.revision) || incoming.hasAncestor(local.revision)) return false
            return local.position != incoming.position
        }

        fun of(
            local: LanPlace?,
            incoming: LanPlace,
            bookId: String,
            title: String,
            device: String,
            nowMs: Long,
        ): LeftPlace? {
            if (local == null || !placesParted(local, incoming)) return null
            val fromSpine = local.position.spine.toLong()
            val fromSrc = local.position.source.toLong()
            val toSpine = incoming.position.spine.toLong()
            val toSrc = incoming.position.source.toLong()
            val near = fromSpine == toSpine && abs(fromSrc - toSrc) < NEAR
            val start = fromSpine == 0L && fromSrc < NEAR
            if (near || start) return null
            return LeftPlace(
                bookId = bookId,
                title = title,
                device = device,
                place = local,
                chapter = toSpine.toInt() + 1,
                leftAt = nowMs,
            )
        }

        fun fromJson(obj: JSONObject): LeftPlace? {
            val bookId = obj.optString("book_id", "").trim()
            if (bookId.isEmpty()) return null
            val placeObj = obj.optJSONObject("place") ?: return null
            val loc = placeObj.optJSONObject("locator") ?: return null
            val spine = loc.optLong("spine", -1L).takeIf { it >= 0L } ?: return null
            val source = loc.optLong("source", -1L).takeIf { it >= 0L } ?: return null
            val rev = placeObj.optString("revision", "").trim()
            if (rev.isEmpty()) return null
            val base = if (placeObj.isNull("base") || !placeObj.has("base")) null else placeObj.optString("base").takeIf { it.isNotBlank() }
            val passageObj = placeObj.optJSONObject("passage")
            val passage = passageObj?.let {
                LanPassage(
                    encoding = if (it.isNull("encoding") || !it.has("encoding")) null else it.optString("encoding"),
                    chapter = it.optString("chapter", ""),
                    excerpt = it.optString("excerpt", ""),
                )
            }
            val histArr = placeObj.optJSONArray("history")
            val history = if (histArr != null) List(histArr.length()) { histArr.optString(it) }.filter { it.isNotBlank() } else emptyList()
            val place = LanPlace(
                position = SourcePosition(spine.toUInt(), source.toUInt()),
                revision = rev,
                base = base,
                passage = passage,
                history = history,
                updatedAt = placeObj.optLong("updated_at", 0L).coerceAtLeast(0L),
                finished = placeObj.optBoolean("finished", false),
            )
            return LeftPlace(
                bookId = bookId,
                title = obj.optString("title", ""),
                device = obj.optString("device", ""),
                place = place,
                chapter = obj.optInt("chapter", 1).coerceAtLeast(1),
                leftAt = obj.optLong("left_at", 0L).coerceAtLeast(0L),
            )
        }
    }
}

internal class LeftPlacesStore(context: Context) {
    private val file = File(context.applicationContext.filesDir, "left-places.json")
    private val lock = Any()

    companion object {
        private const val MAX_LEFT_PLACES = 50
        private const val KEEP_MS = 30L * 86_400_000L
    }

    fun load(nowMs: Long = System.currentTimeMillis()): List<LeftPlace> = synchronized(lock) {
        if (!file.isFile) return emptyList()
        val raw = runCatching { file.readText(Charsets.UTF_8) }.getOrNull() ?: return emptyList()
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
        buildList {
            for (i in 0 until arr.length()) {
                val item = arr.optJSONObject(i)?.let(LeftPlace::fromJson) ?: continue
                if (nowMs - item.leftAt < KEEP_MS) add(item)
            }
        }
    }

    private fun saveLocked(items: List<LeftPlace>) {
        val arr = JSONArray()
        items.forEach { arr.put(it.json()) }
        writeFileAtomically(file, arr.toString())
    }

    fun add(left: LeftPlace, nowMs: Long = System.currentTimeMillis()): List<LeftPlace> = synchronized(lock) {
        val next = load(nowMs).filterNot { it.bookId == left.bookId }.toMutableList()
        next.add(0, left)
        val trimmed = next.take(MAX_LEFT_PLACES)
        saveLocked(trimmed)
        trimmed
    }

    fun remove(bookId: String, nowMs: Long = System.currentTimeMillis()): List<LeftPlace> = synchronized(lock) {
        val cur = load(nowMs)
        val next = cur.filterNot { it.bookId == bookId }
        if (next.size != cur.size) saveLocked(next)
        next
    }
}

// ---------------------------------------------------------------------------
// Uninstalled dictionary relay (mirrors src/desktop/sync_backend/relay.rs)
// ---------------------------------------------------------------------------

internal class SyncDictRelay(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences("sync_dict_relay", Context.MODE_PRIVATE)

    private fun dictKey(title: String): String =
        io.github.caocaochan.hanstat.readerbridge.syncDictTitleKey(title)

    private fun readList(key: String): List<String> {
        val raw = prefs.getString(key, null) ?: return emptyList()
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
        return List(arr.length()) { arr.optString(it) }.filter { it.isNotBlank() }
    }

    private fun writeList(key: String, list: Collection<String>) {
        prefs.edit { putString(key, JSONArray(list.toList()).toString()) }
    }

    fun takeDictionaries(orderedTitles: List<String>, enabledTitles: List<String>?, applyOrder: Boolean, applyEnabled: Boolean) {
        if (applyOrder) {
            writeList("dict_order", orderedTitles)
        }
        if (applyEnabled && enabledTitles != null) {
            val on = enabledTitles.toHashSet()
            val off = orderedTitles.filterNot { it in on }
            writeList("dicts_off", off)
        }
    }

    fun giveDictionaries(orderedTitles: MutableList<String>, enabledTitles: MutableList<String>) {
        val savedOrder = readList("dict_order")
        if (savedOrder.isEmpty()) return
        val savedOff = readList("dicts_off").toHashSet()
        val here = orderedTitles.mapTo(hashSetOf()) { dictKey(it) }
        var before: String? = null
        for (title in savedOrder) {
            val k = dictKey(title)
            if (k !in here && orderedTitles.size < MaxLanDictionaries) {
                val after = before?.let { b -> orderedTitles.indexOfFirst { dictKey(it) == b }.takeIf { it >= 0 } }
                orderedTitles.add(if (after != null) after + 1 else 0, title)
                if (title !in savedOff) enabledTitles.add(title)
            }
            before = k
        }
    }

    fun takeCollapsed(allCollapsed: List<String>, installedKeys: Set<String>) {
        val foreign = allCollapsed.filter { dictKey(it) !in installedKeys }
        writeList("collapsed", foreign)
    }

    fun giveCollapsed(ownCollapsed: MutableList<String>, installedKeys: Set<String>) {
        val foreign = readList("collapsed").filter { dictKey(it) !in installedKeys }
        for (title in foreign) {
            if (title !in ownCollapsed) ownCollapsed.add(title)
        }
    }
}

// ---------------------------------------------------------------------------
// Visual Novel full settings sync (§6.4, mirrors src/desktop/vn.rs)
// ---------------------------------------------------------------------------

internal fun buildVnSettingsSyncJson(
    settings: VnSettings,
    bookBackgrounds: Map<String, String>,
    gatePositions: Map<String, Float>,
    preservedBase: JSONObject? = null,
): JSONObject {
    val obj = if (preservedBase != null) JSONObject(preservedBase.toString()) else JSONObject()
    obj.put("style", settings.style.name)
    obj.put("nameplates", settings.nameplates)
    obj.put("transitions", settings.transitions)
    obj.put("auto_seconds", settings.autoSeconds.coerceIn(1, 30))
    obj.put("auto_voice", settings.autoVoice)
    obj.put("background", settings.background)
    obj.put("grouping", settings.grouping.name)
    obj.put("keep_dialogue", settings.keepDialogue)
    obj.put("placement", settings.placement.name)
    obj.put("context_lines", settings.contextLines.coerceIn(0, 2))
    obj.put("typewriter", settings.typewriter)
    obj.put("reveal_cps", settings.revealCps.coerceIn(15f, 120f).toDouble())
    obj.put("click_to_advance", settings.clickToAdvance)
    obj.put("scene_illustrations", settings.sceneIllustrations)
    obj.put("voice_on_step", settings.voiceOnStep)
    val bbObj = obj.optJSONObject("book_backgrounds") ?: JSONObject()
    for ((bookId, bg) in bookBackgrounds) {
        bbObj.put(bookId, bg)
    }
    obj.put("book_backgrounds", bbObj)
    val gpObj = obj.optJSONObject("gate_positions") ?: JSONObject()
    for ((key, pos) in gatePositions) {
        gpObj.put(key, pos.coerceIn(0f, 1f).toDouble())
    }
    obj.put("gate_positions", gpObj)
    return obj
}

internal data class ParsedVnSync(
    val settings: VnSettings,
    val bookBackgrounds: Map<String, String>,
    val gatePositions: Map<String, Float>,
    val raw: JSONObject,
)

internal fun parseVnSettingsSyncJson(raw: JSONObject, current: VnSettings): ParsedVnSync {
    val style = raw.optString("style", "").trim()
        .let { s -> VnStyle.entries.firstOrNull { it.name.equals(s, ignoreCase = true) } }
        ?: current.style
    val grouping = raw.optString("grouping", "").trim()
        .let { g -> VnGrouping.entries.firstOrNull { it.name.equals(g, ignoreCase = true) } }
        ?: current.grouping
    val placement = raw.optString("placement", "").trim()
        .let { p -> VnPlacement.entries.firstOrNull { it.name.equals(p, ignoreCase = true) } }
        ?: current.placement
    val next = current.copy(
        style = style,
        nameplates = if (raw.has("nameplates")) raw.optBoolean("nameplates", current.nameplates) else current.nameplates,
        transitions = if (raw.has("transitions")) raw.optBoolean("transitions", current.transitions) else current.transitions,
        autoSeconds = if (raw.has("auto_seconds")) raw.optInt("auto_seconds", current.autoSeconds).coerceIn(1, 30) else current.autoSeconds,
        autoVoice = if (raw.has("auto_voice")) raw.optBoolean("auto_voice", current.autoVoice) else current.autoVoice,
        background = if (raw.has("background")) raw.optString("background", current.background) else current.background,
        grouping = grouping,
        keepDialogue = if (raw.has("keep_dialogue")) raw.optBoolean("keep_dialogue", current.keepDialogue) else current.keepDialogue,
        placement = placement,
        contextLines = if (raw.has("context_lines")) raw.optInt("context_lines", current.contextLines).coerceIn(0, 2) else current.contextLines,
        typewriter = if (raw.has("typewriter")) raw.optBoolean("typewriter", current.typewriter) else current.typewriter,
        revealCps = if (raw.has("reveal_cps")) raw.optDouble("reveal_cps", current.revealCps.toDouble()).toFloat().coerceIn(15f, 120f) else current.revealCps,
        clickToAdvance = if (raw.has("click_to_advance")) raw.optBoolean("click_to_advance", current.clickToAdvance) else current.clickToAdvance,
        sceneIllustrations = if (raw.has("scene_illustrations")) raw.optBoolean("scene_illustrations", current.sceneIllustrations) else current.sceneIllustrations,
        voiceOnStep = if (raw.has("voice_on_step")) raw.optBoolean("voice_on_step", current.voiceOnStep) else current.voiceOnStep,
    )
    val bookBgs = linkedMapOf<String, String>()
    raw.optJSONObject("book_backgrounds")?.let { bb ->
        val keys = bb.keys()
        while (keys.hasNext()) {
            val k = keys.next()
            // Empty: the book has none of its own any more.
            val v = bb.optString(k, "").trim()
            val id = vnBookId(k)
            if (id.isNotBlank() && (id == k || id !in bb.keys().asSequence())) bookBgs[id] = v
        }
    }
    val gates = linkedMapOf<String, Float>()
    raw.optJSONObject("gate_positions")?.let { gp ->
        val keys = gp.keys()
        while (keys.hasNext()) {
            val k = keys.next()
            val v = gp.optDouble(k, Double.NaN)
            val now = vnBookId(k.substringBefore(':')) + ":" + k.substringAfter(':', "")
            if (k.isNotBlank() && !v.isNaN() && (now == k || !gp.has(now))) gates[now] = v.toFloat().coerceIn(0f, 1f)
        }
    }
    return ParsedVnSync(next, bookBgs, gates, raw)
}

/** The id of a book in a key that may have the encoding behind it, as up to 2027.01.01.01. */
private fun vnBookId(key: String) = key.substringBefore('/')

private const val VnBook = "vn_background.book."
private const val VnGate = ".gate."

/** Pictures were numbered up to 2027.01.01.01; other devices cannot tell which one is meant. */
private val NumberedVnPicture = Regex("""chapter:\d+:-?\d+""")

/**
 * What the visual novel mode keeps per book was under the id and encoding, which no other device
 * has. What was shown here so far stays, before what came from others and was never shown.
 */
internal fun migrateVnBookKeys(prefs: SharedPreferences) {
    val old = prefs.all.filterKeys { it.startsWith(VnBook) && '/' in it.removePrefix(VnBook).substringBefore(VnGate) }
    if (old.isEmpty()) return
    prefs.edit {
        for ((key, value) in old) {
            val rest = key.removePrefix(VnBook)
            val now = VnBook + vnBookId(rest.substringBefore(VnGate)) +
                if (VnGate in rest) VnGate + rest.substringAfter(VnGate) else ""
            when (value) {
                // Saved with every change of the mode, also if no picture was ever chosen.
                is String -> if (value.isNotEmpty()) putString(now, value)
                is Float -> putFloat(now, value)
            }
            remove(key)
        }
    }
}

/** A book got another file ([BookMove]). */
internal fun rekeyVnSettings(prefs: SharedPreferences, oldId: String, newId: String) {
    val from = VnBook + oldId
    val old = prefs.all.filterKeys { it == from || it.startsWith(from + VnGate) }
    if (old.isEmpty()) return
    prefs.edit(commit = true) {
        for ((key, value) in old) {
            val now = VnBook + newId + key.removePrefix(from)
            if (!prefs.contains(now)) when (value) {
                is String -> putString(now, value)
                is Float -> putFloat(now, value)
            }
            remove(key)
        }
    }
}

internal fun exportVnSettingsFromPrefs(prefs: SharedPreferences): JSONObject {
    val grouping = prefs.getString("vn_grouping", null)?.let { n -> VnGrouping.entries.firstOrNull { it.name == n } }
        ?: VnGrouping.OneSentence
    val placement = prefs.getString("vn_placement", null)?.let { n -> VnPlacement.entries.firstOrNull { it.name == n } }
        ?: VnPlacement.Bottom
    val settings = VnSettings(
        grouping = grouping,
        keepDialogue = prefs.getBoolean("vn_keep_dialogue", true),
        placement = placement,
        style = VnStyle.entries.firstOrNull { it.name == prefs.getString("vn_style", null) } ?: VnStyle.Wisteria,
        background = prefs.getString("vn_background", "").orEmpty(),
        nameplates = prefs.getBoolean("vn_nameplates", true),
        transitions = prefs.getBoolean("vn_transitions", true),
        autoSeconds = prefs.getInt("vn_seconds", 5).coerceIn(1, 30),
        autoVoice = prefs.getBoolean("vn_auto_voice", false),
        contextLines = prefs.getInt("vn_context_lines", 1).coerceIn(0, 2),
        typewriter = prefs.getBoolean("vn_typewriter", !BuildConfig.EREADER_BUILD),
        revealCps = prefs.getFloat("vn_reveal_cps", 50f).coerceIn(15f, 120f),
        clickToAdvance = prefs.getBoolean("vn_click_to_advance", true),
        sceneIllustrations = prefs.getBoolean("vn_scene_illustrations", true),
        voiceOnStep = prefs.getBoolean("vn_voice_on_step", false),
    )
    val bookBgs = linkedMapOf<String, String>()
    val gates = linkedMapOf<String, Float>()
    for ((k, v) in prefs.all) {
        if (k.startsWith("vn_background.book.") && v is String) {
            val rest = k.removePrefix("vn_background.book.")
            if (!rest.contains(".gate.") && rest.isNotEmpty()) {
                bookBgs[rest] = v
            }
        } else if (k.startsWith("vn_background.gate.") && v is Float) {
            val art = k.removePrefix("vn_background.gate.")
            if (art.isNotEmpty() && !NumberedVnPicture.matches(art)) gates[":$art"] = v
        } else if (k.startsWith("vn_background.book.") && k.contains(".gate.") && v is Float) {
            val rest = k.removePrefix("vn_background.book.")
            val idx = rest.indexOf(".gate.")
            if (idx > 0) {
                val bid = rest.substring(0, idx)
                val art = rest.substring(idx + 6)
                if (art.isNotEmpty() && !NumberedVnPicture.matches(art)) gates["$bid:$art"] = v
            }
        }
    }
    // All books are in the preferences; the received text only keeps what this version doesn't know.
    val preserved = runCatching { JSONObject(prefs.getString("vn_settings_json_full", "{}") ?: "{}") }.getOrNull()
        ?.apply { remove("book_backgrounds"); remove("gate_positions") }
    return buildVnSettingsSyncJson(settings, bookBgs, gates, preserved)
}

internal fun applyVnSettingsToPrefs(prefs: SharedPreferences, editor: SharedPreferences.Editor, raw: JSONObject): Boolean {
    val curGrouping = prefs.getString("vn_grouping", null)?.let { n -> VnGrouping.entries.firstOrNull { it.name == n } }
        ?: VnGrouping.OneSentence
    val curPlacement = prefs.getString("vn_placement", null)?.let { n -> VnPlacement.entries.firstOrNull { it.name == n } }
        ?: VnPlacement.Bottom
    val cur = VnSettings(
        grouping = curGrouping,
        keepDialogue = prefs.getBoolean("vn_keep_dialogue", true),
        placement = curPlacement,
        style = VnStyle.entries.firstOrNull { it.name == prefs.getString("vn_style", null) } ?: VnStyle.Wisteria,
        background = prefs.getString("vn_background", "").orEmpty(),
        nameplates = prefs.getBoolean("vn_nameplates", true),
        transitions = prefs.getBoolean("vn_transitions", true),
        autoSeconds = prefs.getInt("vn_seconds", 5).coerceIn(1, 30),
        autoVoice = prefs.getBoolean("vn_auto_voice", false),
        contextLines = prefs.getInt("vn_context_lines", 1).coerceIn(0, 2),
        typewriter = prefs.getBoolean("vn_typewriter", !BuildConfig.EREADER_BUILD),
        revealCps = prefs.getFloat("vn_reveal_cps", 50f).coerceIn(15f, 120f),
        clickToAdvance = prefs.getBoolean("vn_click_to_advance", true),
        sceneIllustrations = prefs.getBoolean("vn_scene_illustrations", true),
        voiceOnStep = prefs.getBoolean("vn_voice_on_step", false),
    )
    val parsed = parseVnSettingsSyncJson(raw, cur)
    val next = parsed.settings
    val kept = JSONObject(raw.toString()).apply { remove("book_backgrounds"); remove("gate_positions") }
    editor.putString("vn_settings_json_full", kept.toString())
    editor.putString("vn_grouping", next.grouping.name)
    editor.putBoolean("vn_keep_dialogue", next.keepDialogue)
    editor.putString("vn_placement", next.placement.name)
    editor.putString("vn_style", next.style.name)
    editor.putString("vn_background", next.background)
    editor.putBoolean("vn_nameplates", next.nameplates)
    editor.putBoolean("vn_transitions", next.transitions)
    editor.putInt("vn_seconds", next.autoSeconds)
    editor.putBoolean("vn_auto_voice", next.autoVoice)
    editor.putInt("vn_context_lines", next.contextLines)
    editor.putBoolean("vn_typewriter", next.typewriter)
    editor.putFloat("vn_reveal_cps", next.revealCps)
    editor.putBoolean("vn_click_to_advance", next.clickToAdvance)
    editor.putBoolean("vn_scene_illustrations", next.sceneIllustrations)
    editor.putBoolean("vn_voice_on_step", next.voiceOnStep)
    for ((bookId, bg) in parsed.bookBackgrounds) {
        editor.putString("vn_background.book.$bookId", bg)
    }
    for ((key, pos) in parsed.gatePositions) {
        val colon = key.indexOf(':')
        if (colon == 0 && key.length > 1) {
            editor.putFloat("vn_background.gate.${key.substring(1)}", pos)
        } else if (colon > 0 && colon + 1 < key.length) {
            val bid = key.substring(0, colon)
            val art = key.substring(colon + 1)
            editor.putFloat("vn_background.book.$bid.gate.$art", pos)
        }
    }
    return next != cur || parsed.bookBackgrounds.isNotEmpty() || parsed.gatePositions.isNotEmpty()
}

// ---------------------------------------------------------------------------
// TTS prefs sync (`langs` wire format + legacy `slots`, §6.5)
// ---------------------------------------------------------------------------

internal data class SyncedTtsLangSpeed(val speedHundredths: Int, val azureRate: Int)

internal data class TtsSyncRelayState(
    val perLang: Map<String, SyncedTtsLangSpeed> = emptyMap(),
    val lastSyncedSharedSpeed: Int? = null,
    val lastSyncedSharedRate: Int? = null,
)

internal val TtsLangTags = listOf("zh-Hans", "zh-Hant", "ko", "ja", "en", "de", "fr", "es", "id")

internal fun buildTtsPrefsSyncJson(
    cfg: ReadAloudConfig,
    updatedAt: Long,
    relay: TtsSyncRelayState = TtsSyncRelayState(),
): JSONObject {
    val curSharedSpeed = (cfg.playbackSpeed * 100f).roundToInt().coerceIn(50, 250)
    val curSharedRate = cfg.azureRate.coerceIn(-50, 100)
    val curKoSpeed = (cfg.playbackSpeedKo * 100f).roundToInt().coerceIn(50, 250)
    val curKoRate = cfg.azureRateKo.coerceIn(-50, 100)
    val sharedSpeedChanged = relay.lastSyncedSharedSpeed == null || curSharedSpeed != relay.lastSyncedSharedSpeed
    val sharedRateChanged = relay.lastSyncedSharedRate == null || curSharedRate != relay.lastSyncedSharedRate

    fun langObj(tag: String, voice: String): JSONObject {
        val (speed, rate) = when (tag) {
            "ko" -> curKoSpeed to curKoRate
            "zh-Hans" -> curSharedSpeed to curSharedRate
            else -> {
                val kept = relay.perLang[tag]
                val s = if (!sharedSpeedChanged && kept != null && kept.speedHundredths in 50..250) kept.speedHundredths else curSharedSpeed
                val r = if (!sharedRateChanged && kept != null) kept.azureRate.coerceIn(-50, 100) else curSharedRate
                s to r
            }
        }
        return JSONObject()
            .put("azure_voice", voice)
            .put("playback_speed_hundredths", speed)
            .put("azure_rate", rate)
            .put("pause_for_popup", cfg.pauseOnLookup)
            .put("prefer_duchinese_audio", cfg.preferNativeAudio)
    }

    val langs = JSONObject()
        .put("zh-Hans", langObj("zh-Hans", cfg.voiceZhSimp))
        .put("zh-Hant", langObj("zh-Hant", cfg.voiceZhTrad))
        .put("ko", langObj("ko", cfg.voiceKo))
        .put("ja", langObj("ja", cfg.voiceJa))
        .put("en", langObj("en", cfg.voiceEn))
        .put("de", langObj("de", cfg.voiceDe))
        .put("fr", langObj("fr", cfg.voiceFr))
        .put("es", langObj("es", cfg.voiceEs))
        .put("id", langObj("id", cfg.voiceId))

    return JSONObject()
        .put("langs", langs)
        .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }
}

internal fun parseTtsPrefsSyncJson(
    incoming: JSONObject,
    cur: ReadAloudConfig,
    prevRelay: TtsSyncRelayState = TtsSyncRelayState(),
): Pair<ReadAloudConfig, TtsSyncRelayState> {
    val mapObj = incoming.optJSONObject("langs") ?: incoming.optJSONObject("slots")

    fun slotObj(vararg keys: String): JSONObject? {
        if (mapObj == null) return null
        for (k in keys) {
            mapObj.optJSONObject(k)?.let { return it }
        }
        return null
    }

    fun voiceFor(fallback: String, vararg keys: String): String =
        slotObj(*keys)?.optString("azure_voice", "")?.trim()?.takeIf { it.isNotEmpty() } ?: fallback

    val zhSlot = slotObj("zh-Hans", "zh-hans", "zh")
    val koSlot = slotObj("ko")

    fun firstBool(field: String, fallback: Boolean): Boolean {
        if (zhSlot != null && zhSlot.has(field)) return zhSlot.optBoolean(field, fallback)
        if (koSlot != null && koSlot.has(field)) return koSlot.optBoolean(field, fallback)
        if (mapObj != null) {
            val keys = mapObj.keys()
            while (keys.hasNext()) {
                val o = mapObj.optJSONObject(keys.next())
                if (o != null && o.has(field)) return o.optBoolean(field, fallback)
            }
        }
        return if (incoming.has(field)) incoming.optBoolean(field, fallback) else fallback
    }

    val nextSharedSpeed = zhSlot?.optInt("playback_speed_hundredths", 0)
        ?.takeIf { it in 50..250 }?.div(100f) ?: cur.playbackSpeed
    val nextKoSpeed = koSlot?.optInt("playback_speed_hundredths", 0)
        ?.takeIf { it in 50..250 }?.div(100f) ?: cur.playbackSpeedKo
    val nextSharedRate = if (zhSlot != null && zhSlot.has("azure_rate")) {
        zhSlot.optInt("azure_rate", cur.azureRate).coerceIn(-50, 100)
    } else cur.azureRate
    val nextKoRate = if (koSlot != null && koSlot.has("azure_rate")) {
        koSlot.optInt("azure_rate", cur.azureRateKo).coerceIn(-50, 100)
    } else cur.azureRateKo

    val next = cur.copy(
        voiceZhSimp = voiceFor(cur.voiceZhSimp, "zh-Hans", "zh-hans", "zh"),
        voiceZhTrad = voiceFor(cur.voiceZhTrad, "zh-Hant", "zh-hant"),
        voiceKo = voiceFor(cur.voiceKo, "ko"),
        voiceJa = voiceFor(cur.voiceJa, "ja"),
        voiceEn = voiceFor(cur.voiceEn, "en"),
        voiceDe = voiceFor(cur.voiceDe, "de"),
        voiceFr = voiceFor(cur.voiceFr, "fr"),
        voiceEs = voiceFor(cur.voiceEs, "es"),
        voiceId = voiceFor(cur.voiceId, "id"),
        playbackSpeed = nextSharedSpeed,
        playbackSpeedKo = nextKoSpeed,
        azureRate = nextSharedRate,
        azureRateKo = nextKoRate,
        pauseOnLookup = firstBool("pause_for_popup", cur.pauseOnLookup),
        preferNativeAudio = firstBool("prefer_duchinese_audio", cur.preferNativeAudio),
    )

    val perLang = prevRelay.perLang.toMutableMap()
    for (tag in TtsLangTags) {
        val o = when (tag) {
            "zh-Hans" -> slotObj("zh-Hans", "zh-hans", "zh")
            "zh-Hant" -> slotObj("zh-Hant", "zh-hant")
            else -> slotObj(tag)
        } ?: continue
        val sp = o.optInt("playback_speed_hundredths", 0).takeIf { it in 50..250 } ?: continue
        val rt = o.optInt("azure_rate", 0).coerceIn(-50, 100)
        perLang[tag] = SyncedTtsLangSpeed(sp, rt)
    }
    val nextRelay = TtsSyncRelayState(
        perLang = perLang,
        lastSyncedSharedSpeed = (next.playbackSpeed * 100f).roundToInt().coerceIn(50, 250),
        lastSyncedSharedRate = next.azureRate.coerceIn(-50, 100),
    )
    return next to nextRelay
}

internal fun loadTtsSyncRelay(context: Context): TtsSyncRelayState {
    val prefs = context.applicationContext.getSharedPreferences("read_aloud_sync_relay", Context.MODE_PRIVATE)
    val perLang = linkedMapOf<String, SyncedTtsLangSpeed>()
    val raw = prefs.getString("per_lang", null)
    if (raw != null) {
        try {
            val obj = JSONObject(raw)
            val keys = obj.keys()
            while (keys.hasNext()) {
                val tag = keys.next()
                val o = obj.optJSONObject(tag) ?: continue
                val sp = o.optInt("s", 0).takeIf { it in 50..250 } ?: continue
                val rt = o.optInt("r", 0).coerceIn(-50, 100)
                perLang[tag] = SyncedTtsLangSpeed(sp, rt)
            }
        } catch (_: Throwable) {
        }
    }
    val lastSp = if (prefs.contains("last_speed")) prefs.getInt("last_speed", 100) else null
    val lastRt = if (prefs.contains("last_rate")) prefs.getInt("last_rate", 0) else null
    return TtsSyncRelayState(perLang, lastSp, lastRt)
}

internal fun saveTtsSyncRelay(context: Context, state: TtsSyncRelayState) {
    val prefs = context.applicationContext.getSharedPreferences("read_aloud_sync_relay", Context.MODE_PRIVATE)
    val obj = JSONObject()
    for ((tag, v) in state.perLang) {
        obj.put(tag, JSONObject().put("s", v.speedHundredths).put("r", v.azureRate))
    }
    prefs.edit {
        putString("per_lang", obj.toString())
        if (state.lastSyncedSharedSpeed != null) putInt("last_speed", state.lastSyncedSharedSpeed) else remove("last_speed")
        if (state.lastSyncedSharedRate != null) putInt("last_rate", state.lastSyncedSharedRate) else remove("last_rate")
    }
}
