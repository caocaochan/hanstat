package io.github.caocaochan.hanstat

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.database.Cursor
import android.net.Uri
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.content.edit
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

internal const val ANKI_READ_WRITE_PERMISSION = "com.ichi2.anki.permission.READ_WRITE_DATABASE"
private const val ANKI_AUTHORITY = "com.ichi2.anki.flashcards"
private const val FIELD_SEPARATOR = "\u001f"

internal enum class AnkiConnectionState {
    Unavailable,
    PermissionNeeded,
    Ready,
}

internal data class AnkiDeckInfo(val id: Long, val name: String)
internal data class AnkiModelInfo(val id: Long, val name: String, val fields: List<String>)

/** A note type whose notes count as vocabulary, and the fields holding the word (desktop `anki::NoteTypeSel`; names, since Anki has no stable field ids). */
internal data class AnkiScanNoteType(val id: Long, val name: String, val fields: List<String>)

/** Where duplicate notes are checked when creating new cards (desktop `anki_connect::DuplicateScope`). */
internal enum class AnkiDuplicateScope(val key: String, val label: String, val locationNoun: String) {
    Deck("deck", "Deck", "this deck"),
    Collection("collection", "Collection", "your collection"),
    ;

    companion object {
        fun fromKey(raw: String?): AnkiDuplicateScope = when (raw?.trim()?.lowercase()) {
            "collection" -> Collection
            else -> Deck
        }
    }
}

/** Per-language card creation profile (desktop `dict_popup::AnkiCardProfile`). */
internal data class AnkiCardProfile(
    val deckId: Long = -1L,
    val deckName: String = "",
    val modelId: Long = -1L,
    val modelName: String = "",
    /** Note-type field names in order, each paired with its Yomitan template string. */
    val fields: List<Pair<String, String>> = emptyList(),
    /** Space-separated tags added to new notes. */
    val tags: String = "yedu",
    /** Check duplicates across all note types rather than only [modelId]. */
    val checkAllModels: Boolean = false,
    /** Add directly from the popup + icon without opening the field editor sheet. */
    val quickAdd: Boolean = true,
    /** Where duplicates are checked (destination deck + subdecks vs. entire collection). */
    val duplicateScope: AnkiDuplicateScope = AnkiDuplicateScope.Deck,
    /** Allow adding a note even when a duplicate already exists in [duplicateScope]. */
    val allowDuplicates: Boolean = false,
) {
    val isEmpty: Boolean get() = deckId <= 0L && deckName.isBlank() && modelId <= 0L && modelName.isBlank() && fields.isEmpty()

    fun ready(): Boolean =
        (deckId > 0L || deckName.isNotBlank()) &&
            (modelId > 0L || modelName.isNotBlank()) &&
            (fields.isEmpty() || fields.firstOrNull()?.second?.isNotBlank() == true)
}

/**
 * [scanDecks] / [scanNoteTypes]: where vocabulary counts and card statuses come from (empty = all
 * decks / every note type's sort field; a deck includes its subdecks). [chinese] / [korean]:
 * per-language destinations and Yomitan field templates for new cards from the reader.
 */
internal data class AnkiDroidConfig(
    /** Master Anki integration toggle (when off, Anki cards are excluded from vocab & popup mining). */
    val enabled: Boolean = true,
    val scanDecks: List<AnkiDeckInfo> = emptyList(),
    val scanNoteTypes: List<AnkiScanNoteType> = emptyList(),
    val includeSuspended: Boolean = false,
    val matureByStability: Boolean = false,
    val matureStabilityDays: Int = 21,
    val chinese: AnkiCardProfile = AnkiCardProfile(),
    val korean: AnkiCardProfile = AnkiCardProfile(),
    val japanese: AnkiCardProfile = AnkiCardProfile(),
    val english: AnkiCardProfile = AnkiCardProfile(),
    val german: AnkiCardProfile = AnkiCardProfile(),
    val french: AnkiCardProfile = AnkiCardProfile(),
    val spanish: AnkiCardProfile = AnkiCardProfile(),
    val deckId: Long = -1L,
    val deckName: String = "",
    val modelId: Long = -1L,
    val modelName: String = "",
    val wordFieldIndex: Int = 0,
    val meaningFieldIndex: Int = 1,
    val sentenceFieldIndex: Int = -1,
    val lastSyncedAtMs: Long = 0L,
) {
    fun profile(language: BookLanguage): AnkiCardProfile = when (language) {
        BookLanguage.Korean -> korean
        BookLanguage.Japanese -> japanese
        BookLanguage.English -> english
        BookLanguage.German -> german
        BookLanguage.French -> french
        BookLanguage.Spanish -> spanish
        BookLanguage.Simplified, BookLanguage.Traditional -> chinese
    }

    fun withProfile(language: BookLanguage, transform: (AnkiCardProfile) -> AnkiCardProfile): AnkiDroidConfig =
        when (language) {
            BookLanguage.Korean -> copy(korean = transform(this.korean))
            BookLanguage.Japanese -> copy(japanese = transform(this.japanese))
            BookLanguage.English -> copy(english = transform(this.english))
            BookLanguage.German -> copy(german = transform(this.german))
            BookLanguage.French -> copy(french = transform(this.french))
            BookLanguage.Spanish -> copy(spanish = transform(this.spanish))
            BookLanguage.Simplified, BookLanguage.Traditional -> {
                val next = transform(chinese)
                copy(
                    chinese = next,
                    deckId = next.deckId,
                    deckName = next.deckName,
                    modelId = next.modelId,
                    modelName = next.modelName,
                )
            }
        }
}

internal data class AnkiCardSnapshot(
    val newWords: List<String> = emptyList(),
    val learningWords: List<String> = emptyList(),
    val youngWords: List<String> = emptyList(),
    val matureWords: List<String> = emptyList(),
) {
    val totalCount: Int get() = newWords.size + learningWords.size + youngWords.size + matureWords.size
}

internal data class ResolvedAnkiDestination(
    val profile: AnkiCardProfile,
    val deck: AnkiDeckInfo,
    val model: AnkiModelInfo,
)

internal data class AnkiDroidState(
    val connection: AnkiConnectionState = AnkiConnectionState.Unavailable,
    val decks: List<AnkiDeckInfo> = emptyList(),
    val models: List<AnkiModelInfo> = emptyList(),
    val config: AnkiDroidConfig = AnkiDroidConfig(),
    val snapshot: AnkiCardSnapshot = AnkiCardSnapshot(),
    val syncing: Boolean = false,
    val statusMessage: String? = null,
    val error: String? = null,
) {
    /**
     * Resolve the concrete AnkiDroid deck and note type for new cards in [language].
     * Returns null when AnkiDroid is not connected or no deck/note type is available for the language.
     */
    fun resolveCardDestination(language: BookLanguage): ResolvedAnkiDestination? {
        if (connection != AnkiConnectionState.Ready) return null
        val isChinese = language == BookLanguage.Simplified || language == BookLanguage.Traditional
        val profile = config.profile(language)
        val deck = decks.firstOrNull { it.id == profile.deckId }
            ?: profile.deckName.takeIf { it.isNotBlank() }?.let { name -> decks.firstOrNull { it.name == name } }
            ?: if (isChinese) {
                decks.firstOrNull { it.id == config.deckId }
                    ?: config.deckName.takeIf { it.isNotBlank() }?.let { name -> decks.firstOrNull { it.name == name } }
            } else {
                null
            }
            ?: return null
        val model = models.firstOrNull { it.id == profile.modelId }
            ?: profile.modelName.takeIf { it.isNotBlank() }?.let { name -> models.firstOrNull { it.name == name } }
            ?: if (isChinese) {
                models.firstOrNull { it.id == config.modelId }
                    ?: config.modelName.takeIf { it.isNotBlank() }?.let { name -> models.firstOrNull { it.name == name } }
            } else {
                null
            }
            ?: return null
        val resolvedProfile = profile.copy(
            deckId = deck.id,
            deckName = deck.name,
            modelId = model.id,
            modelName = model.name,
        )
        return ResolvedAnkiDestination(resolvedProfile, deck, model)
    }
}

internal sealed interface AnkiAddResult {
    data object Added : AnkiAddResult
    data object Duplicate : AnkiAddResult
    data class Failed(val message: String) : AnkiAddResult
}

internal interface AnkiContentGateway {
    fun query(uri: Uri, projection: Array<String>?, selection: String?): Cursor?
    fun insert(uri: Uri, values: ContentValues): Uri?
    fun update(uri: Uri, values: ContentValues): Int
}

private class ContentResolverAnkiGateway(private val resolver: ContentResolver) : AnkiContentGateway {
    override fun query(uri: Uri, projection: Array<String>?, selection: String?): Cursor? =
        resolver.query(uri, projection, selection, null, null)

    override fun insert(uri: Uri, values: ContentValues): Uri? =
        resolver.insert(uri, values)

    override fun update(uri: Uri, values: ContentValues): Int =
        resolver.update(uri, values, null, null)
}

internal class AnkiDroidStore(
    private val context: Context,
    private val gateway: AnkiContentGateway = ContentResolverAnkiGateway(context.contentResolver),
    private val connectionOverride: (() -> AnkiConnectionState)? = null,
) {
    private val prefs = context.getSharedPreferences("ankidroid", Context.MODE_PRIVATE)
    private val cacheDir = File(context.filesDir, "vocabulary")
    private val snapshotFile = File(cacheDir, "anki_snapshot.json")
    private val lock = Any()

    private val decksUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/decks")
    private val modelsUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/models")
    private val notesUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/notes")
    private val mediaUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/media")

    fun connectionState(): AnkiConnectionState {
        connectionOverride?.let { return it() }
        val provider = runCatching {
            context.packageManager.resolveContentProvider(ANKI_AUTHORITY, 0)
        }.getOrNull()
        if (provider == null) return AnkiConnectionState.Unavailable
        val granted = ContextCompat.checkSelfPermission(context, ANKI_READ_WRITE_PERMISSION) ==
            PackageManager.PERMISSION_GRANTED
        return if (granted) AnkiConnectionState.Ready else AnkiConnectionState.PermissionNeeded
    }

    fun loadConfig(): AnkiDroidConfig {
        val base = loadCardConfig()
        if (!prefs.contains("scan_sources")) {
            // Before 2026-12-08 one deck and note type served both the scan and new cards. The note
            // type isn't carried over: an unset one silently became the first in the list, which
            // scanned no cards when that wasn't the reader's (seen on the Pixel: "Basic").
            return base.copy(
                scanDecks = if (base.deckId > 0L && base.deckName.isNotBlank()) listOf(AnkiDeckInfo(base.deckId, base.deckName)) else emptyList(),
                scanNoteTypes = emptyList(),
            )
        }
        return runCatching {
            val json = JSONObject(prefs.getString("scan_sources", "{}").orEmpty())
            val decks = json.optJSONArray("decks") ?: JSONArray()
            val types = json.optJSONArray("note_types") ?: JSONArray()
            base.copy(
                scanDecks = (0 until decks.length()).mapNotNull { i ->
                    decks.optJSONObject(i)?.let { AnkiDeckInfo(it.optLong("id", -1L), it.optString("name")) }
                }.filter { it.name.isNotBlank() },
                scanNoteTypes = (0 until types.length()).mapNotNull { i ->
                    types.optJSONObject(i)?.let { o ->
                        val f = o.optJSONArray("fields") ?: JSONArray()
                        AnkiScanNoteType(o.optLong("id", -1L), o.optString("name"), (0 until f.length()).map { f.optString(it) }.filter(String::isNotEmpty))
                    }
                },
            )
        }.getOrDefault(base)
    }

    /** False until the scan sources were saved once (configs from before 2026-12-08). */
    fun hasScanSources(): Boolean = prefs.contains("scan_sources")

    private fun parseProfile(obj: JSONObject?): AnkiCardProfile {
        if (obj == null) return AnkiCardProfile()
        val fArr = obj.optJSONArray("fields") ?: JSONArray()
        val fields = buildList {
            for (i in 0 until fArr.length()) {
                val item = fArr.optJSONObject(i) ?: continue
                val name = item.optString("name")
                if (name.isNotEmpty()) add(name to item.optString("template"))
            }
        }
        return AnkiCardProfile(
            deckId = obj.optLong("deck_id", -1L),
            deckName = obj.optString("deck_name"),
            modelId = obj.optLong("model_id", -1L),
            modelName = obj.optString("model_name"),
            fields = fields,
            tags = obj.optString("tags", "yedu"),
            duplicateScope = AnkiDuplicateScope.fromKey(obj.optString("duplicate_scope", "deck")),
            checkAllModels = obj.optBoolean("check_all_models", false),
            allowDuplicates = obj.optBoolean("allow_duplicates", false),
            quickAdd = obj.optBoolean("quick_add", true),
        )
    }

    private fun serializeProfile(profile: AnkiCardProfile): JSONObject = JSONObject().apply {
        put("deck_id", profile.deckId)
        put("deck_name", profile.deckName)
        put("model_id", profile.modelId)
        put("model_name", profile.modelName)
        put("fields", JSONArray(profile.fields.map { (name, tmpl) -> JSONObject().put("name", name).put("template", tmpl) }))
        put("tags", profile.tags)
        put("duplicate_scope", profile.duplicateScope.key)
        put("check_all_models", profile.checkAllModels)
        put("allow_duplicates", profile.allowDuplicates)
        put("quick_add", profile.quickAdd)
    }

    private fun loadCardConfig(): AnkiDroidConfig {
        val legacyDeckId = prefs.getLong("deck_id", -1L)
        val legacyDeckName = prefs.getString("deck_name", "").orEmpty()
        val legacyModelId = prefs.getLong("model_id", -1L)
        val legacyModelName = prefs.getString("model_name", "").orEmpty()
        val legacyWordIdx = prefs.getInt("word_field_index", 0)
        val legacyMeaningIdx = prefs.getInt("meaning_field_index", 1)
        val legacySentenceIdx = prefs.getInt("sentence_field_index", -1)

        val profilesJson = prefs.getString("card_profiles", null)?.let { raw ->
            runCatching { JSONObject(raw) }.getOrNull()
        }
        val chinese = if (profilesJson != null) {
            parseProfile(profilesJson.optJSONObject("chinese"))
        } else {
            AnkiCardProfile(
                deckId = legacyDeckId,
                deckName = legacyDeckName,
                modelId = legacyModelId,
                modelName = legacyModelName,
            )
        }
        val korean = if (profilesJson != null) parseProfile(profilesJson.optJSONObject("korean")) else AnkiCardProfile()
        val japanese = if (profilesJson != null) parseProfile(profilesJson.optJSONObject("japanese")) else AnkiCardProfile()
        val english = if (profilesJson != null) parseProfile(profilesJson.optJSONObject("english")) else AnkiCardProfile()
        val german = if (profilesJson != null) parseProfile(profilesJson.optJSONObject("german")) else AnkiCardProfile()
        val french = if (profilesJson != null) parseProfile(profilesJson.optJSONObject("french")) else AnkiCardProfile()
        val spanish = if (profilesJson != null) parseProfile(profilesJson.optJSONObject("spanish")) else AnkiCardProfile()

        return AnkiDroidConfig(
            enabled = prefs.getBoolean("anki_enabled", true),
            includeSuspended = prefs.getBoolean("include_suspended", false),
            matureByStability = prefs.getBoolean("mature_by_stability", false),
            matureStabilityDays = prefs.getInt("mature_stability_days", 21).coerceIn(1, 365),
            chinese = chinese,
            korean = korean,
            japanese = japanese,
            english = english,
            german = german,
            french = french,
            spanish = spanish,
            deckId = chinese.deckId.takeIf { it > 0L } ?: legacyDeckId,
            deckName = chinese.deckName.ifBlank { legacyDeckName },
            modelId = chinese.modelId.takeIf { it > 0L } ?: legacyModelId,
            modelName = chinese.modelName.ifBlank { legacyModelName },
            wordFieldIndex = legacyWordIdx,
            meaningFieldIndex = legacyMeaningIdx,
            sentenceFieldIndex = legacySentenceIdx,
            lastSyncedAtMs = prefs.getLong("last_synced_at", 0L),
        )
    }

    fun saveConfig(config: AnkiDroidConfig) {
        val sources = JSONObject().apply {
            put("decks", JSONArray(config.scanDecks.map { JSONObject().put("id", it.id).put("name", it.name) }))
            put("note_types", JSONArray(config.scanNoteTypes.map { JSONObject().put("id", it.id).put("name", it.name).put("fields", JSONArray(it.fields)) }))
        }
        val profiles = JSONObject().apply {
            put("chinese", serializeProfile(config.chinese))
            put("korean", serializeProfile(config.korean))
            put("japanese", serializeProfile(config.japanese))
            put("english", serializeProfile(config.english))
            put("german", serializeProfile(config.german))
            put("french", serializeProfile(config.french))
            put("spanish", serializeProfile(config.spanish))
        }
        prefs.edit {
            putBoolean("anki_enabled", config.enabled)
            putString("scan_sources", sources.toString())
            putString("card_profiles", profiles.toString())
            putBoolean("include_suspended", config.includeSuspended)
            putBoolean("mature_by_stability", config.matureByStability)
            putInt("mature_stability_days", config.matureStabilityDays.coerceIn(1, 365))
            putLong("deck_id", config.chinese.deckId.takeIf { it > 0L } ?: config.deckId)
            putString("deck_name", config.chinese.deckName.ifBlank { config.deckName })
            putLong("model_id", config.chinese.modelId.takeIf { it > 0L } ?: config.modelId)
            putString("model_name", config.chinese.modelName.ifBlank { config.modelName })
            putInt("word_field_index", config.wordFieldIndex)
            putInt("meaning_field_index", config.meaningFieldIndex)
            putInt("sentence_field_index", config.sentenceFieldIndex)
            putLong("last_synced_at", config.lastSyncedAtMs)
        }
    }

    fun loadCachedSnapshot(): AnkiCardSnapshot = synchronized(lock) {
        if (!snapshotFile.isFile) return AnkiCardSnapshot()
        val raw = runCatching { snapshotFile.readText(Charsets.UTF_8) }.getOrNull() ?: return AnkiCardSnapshot()
        return runCatching {
            val json = JSONObject(raw)
            fun list(key: String): List<String> {
                val arr = json.optJSONArray(key) ?: return emptyList()
                return buildList(arr.length()) {
                    for (i in 0 until arr.length()) {
                        val s = arr.optString(i).trim()
                        if (s.isNotEmpty()) add(s)
                    }
                }
            }
            AnkiCardSnapshot(
                newWords = list("new"),
                learningWords = list("learning"),
                youngWords = list("young"),
                matureWords = list("mature"),
            )
        }.getOrDefault(AnkiCardSnapshot())
    }

    fun saveCachedSnapshot(snapshot: AnkiCardSnapshot) = synchronized(lock) {
        cacheDir.mkdirs()
        val json = JSONObject().apply {
            put("new", JSONArray(snapshot.newWords))
            put("learning", JSONArray(snapshot.learningWords))
            put("young", JSONArray(snapshot.youngWords))
            put("mature", JSONArray(snapshot.matureWords))
        }
        val tmp = File(cacheDir, "anki_snapshot.json.tmp")
        tmp.writeText(json.toString(), Charsets.UTF_8)
        if (!tmp.renameTo(snapshotFile)) {
            snapshotFile.writeText(json.toString(), Charsets.UTF_8)
            tmp.delete()
        }
    }

    fun clearCachedSnapshot() = synchronized(lock) {
        snapshotFile.delete()
        saveConfig(loadConfig().copy(lastSyncedAtMs = 0L))
    }

    fun queryDecks(): List<AnkiDeckInfo> {
        val out = mutableListOf<AnkiDeckInfo>()
        context.contentResolver.query(
            decksUri,
            arrayOf("deck_id", "deck_name"),
            null,
            null,
            null,
        )?.use { cursor ->
            val idIdx = cursor.getColumnIndex("deck_id")
            val nameIdx = cursor.getColumnIndex("deck_name")
            if (idIdx >= 0 && nameIdx >= 0) {
                while (cursor.moveToNext()) {
                    val id = cursor.getLong(idIdx)
                    val name = cursor.getString(nameIdx)?.trim().orEmpty()
                    if (name.isNotEmpty()) out.add(AnkiDeckInfo(id, name))
                }
            }
        }
        return out.sortedBy { it.name.lowercase() }
    }

    fun queryModels(): List<AnkiModelInfo> {
        val out = mutableListOf<AnkiModelInfo>()
        context.contentResolver.query(
            modelsUri,
            arrayOf("_id", "name", "field_names"),
            null,
            null,
            null,
        )?.use { cursor ->
            val idIdx = cursor.getColumnIndex("_id")
            val nameIdx = cursor.getColumnIndex("name")
            val fieldsIdx = cursor.getColumnIndex("field_names")
            if (idIdx >= 0 && nameIdx >= 0 && fieldsIdx >= 0) {
                while (cursor.moveToNext()) {
                    val id = cursor.getLong(idIdx)
                    val name = cursor.getString(nameIdx)?.trim().orEmpty()
                    val fieldsRaw = cursor.getString(fieldsIdx).orEmpty()
                    val fields = fieldsRaw.split(FIELD_SEPARATOR).map(String::trim).filter(String::isNotEmpty)
                    if (name.isNotEmpty() && fields.isNotEmpty()) {
                        out.add(AnkiModelInfo(id, name, fields))
                    }
                }
            }
        }
        return out.sortedBy { it.name.lowercase() }
    }

    /**
     * Sync word statuses from AnkiDroid using Anki's native search predicates on
     * `FlashCardsContract.Note.CONTENT_URI` (`is:new`, `is:learn`,
     * `is:review prop:ivl<21`, `is:review prop:ivl>=21`), keeping parity with
     * desktop's 21-day maturity rule.
     */
    fun syncCardStatuses(config: AnkiDroidConfig, models: List<AnkiModelInfo>): AnkiCardSnapshot {
        val deckPrefix = scanDeckQuery(config.scanDecks)
        // Note type id → the indices of its word fields, by name (Anki has no stable field ids).
        val fieldsByModel: Map<Long, List<Int>>? = config.scanNoteTypes.takeIf { it.isNotEmpty() }?.associate { sel ->
            val model = models.firstOrNull { it.id == sel.id } ?: models.firstOrNull { it.name == sel.name }
            val idx = model?.let { m -> sel.fields.map { m.fields.indexOf(it) }.filter { it >= 0 } }.orEmpty()
            (model?.id ?: sel.id) to idx.ifEmpty { listOf(0) }
        }

        fun queryWords(searchQuery: String): List<String> {
            val words = LinkedHashSet<String>()
            context.contentResolver.query(
                notesUri,
                arrayOf("mid", "flds", "sfld"),
                searchQuery,
                null,
                null,
            )?.use { cursor ->
                val midIdx = cursor.getColumnIndex("mid")
                val fldsIdx = cursor.getColumnIndex("flds")
                val sfldIdx = cursor.getColumnIndex("sfld")
                while (cursor.moveToNext()) {
                    if (fieldsByModel == null) {
                        val raw = if (sfldIdx >= 0) cursor.getString(sfldIdx).orEmpty()
                        else if (fldsIdx >= 0) cursor.getString(fldsIdx).orEmpty().substringBefore(FIELD_SEPARATOR)
                        else ""
                        // Raw: the shared rules clean fields and cut their words.
                        raw.trim().takeIf { it.isNotEmpty() }?.let(words::add)
                        continue
                    }
                    if (midIdx < 0 || fldsIdx < 0) continue
                    val wanted = fieldsByModel[cursor.getLong(midIdx)] ?: continue
                    val fields = cursor.getString(fldsIdx).orEmpty().split(FIELD_SEPARATOR)
                    for (i in wanted) {
                        fields.getOrNull(i)?.trim()?.takeIf { it.isNotEmpty() }?.let(words::add)
                    }
                }
            }
            return words.toList()
        }

        val suspendedPrefix = if (config.includeSuspended) "" else "-is:suspended "
        val prefix = "$deckPrefix$suspendedPrefix"
        val matureThreshold = config.matureStabilityDays.coerceIn(1, 365)
        val mature = if (config.matureByStability) {
            (queryWords("${prefix}is:review prop:s>=$matureThreshold") +
                queryWords("${prefix}is:review -prop:s>=0 prop:ivl>=21")).distinct()
        } else {
            queryWords("${prefix}is:review prop:ivl>=21")
        }
        val young = if (config.matureByStability) {
            (queryWords("${prefix}is:review prop:s<$matureThreshold") +
                queryWords("${prefix}is:review -prop:s>=0 prop:ivl<21")).distinct()
        } else {
            queryWords("${prefix}is:review prop:ivl<21")
        }
        val learning = queryWords("${prefix}is:learn")
        val newWords = queryWords("${prefix}is:new")
        val snapshot = AnkiCardSnapshot(
            newWords = newWords,
            learningWords = learning,
            youngWords = young,
            matureWords = mature,
        )
        saveCachedSnapshot(snapshot)
        saveConfig(config.copy(lastSyncedAtMs = System.currentTimeMillis()))
        return snapshot
    }

    fun hasDuplicate(word: String, config: AnkiDroidConfig, language: BookLanguage): Boolean {
        val profile = config.profile(language)
        return hasDuplicateForProfile(word, profile, fallbackWordFieldIndex = config.wordFieldIndex)
    }

    fun hasDuplicateForProfile(
        word: String,
        profile: AnkiCardProfile,
        fallbackWordFieldIndex: Int = 0,
    ): Boolean {
        val target = stripAnkiMarkup(word)
        if (target.isEmpty() || connectionState() != AnkiConnectionState.Ready) return false
        val escaped = target.replace("\"", "\\\"")
        val deckPrefix = if (profile.duplicateScope == AnkiDuplicateScope.Deck && profile.deckName.isNotBlank()) {
            "deck:\"${profile.deckName.replace("\"", "\\\"")}\" "
        } else {
            ""
        }
        val query = "$deckPrefix\"$escaped\""
        val fieldIdx = if (profile.fields.isNotEmpty()) 0 else fallbackWordFieldIndex.coerceAtLeast(0)
        return runCatching {
            var found = false
            gateway.query(
                notesUri,
                arrayOf("mid", "flds", "sfld"),
                query,
            )?.use { cursor ->
                val midIdx = cursor.getColumnIndex("mid")
                val fldsIdx = cursor.getColumnIndex("flds")
                val sfldIdx = cursor.getColumnIndex("sfld")
                while (cursor.moveToNext()) {
                    if (!profile.checkAllModels && profile.modelId > 0L && midIdx >= 0 && cursor.getLong(midIdx) != profile.modelId) {
                        continue
                    }
                    val raw = if (fldsIdx >= 0) {
                        cursor.getString(fldsIdx).orEmpty().split(FIELD_SEPARATOR).getOrNull(fieldIdx).orEmpty()
                    } else if (sfldIdx >= 0) {
                        cursor.getString(sfldIdx).orEmpty()
                    } else {
                        ""
                    }
                    if (stripAnkiMarkup(raw) == target) {
                        found = true
                        break
                    }
                }
            }
            found
        }.getOrDefault(false)
    }

    /**
     * Copy [file] (must live under `cacheDir/anki-audio/`) into AnkiDroid's collection.media via
     * ContentProvider (`addMediaFromUri` protocol) and return `[sound:<filename>]` on success.
     */
    fun addMediaFile(file: File, preferredBaseName: String): String? {
        if (!file.isFile || file.length() <= 0L || connectionState() != AnkiConnectionState.Ready) return null
        return runCatching {
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", file)
            context.grantUriPermission("com.ichi2.anki", uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            val stem = preferredBaseName.substringBeforeLast('.').ifBlank { preferredBaseName }
            val safeName = stem.replace(Regex("[^A-Za-z0-9._-]"), "_").take(64).ifBlank { "yedu_audio" }
            val values = ContentValues().apply {
                put("file_uri", uri.toString())
                put("preferred_name", safeName)
            }
            val inserted = context.contentResolver.insert(mediaUri, values)
            val storedName = inserted?.lastPathSegment?.takeIf { it.isNotBlank() } ?: return@runCatching null
            "[sound:$storedName]"
        }.getOrNull()
    }

    fun addNoteFields(
        profile: AnkiCardProfile,
        model: AnkiModelInfo,
        fields: List<String>,
        forceDuplicate: Boolean = false,
    ): AnkiAddResult {
        if (connectionState() != AnkiConnectionState.Ready) {
            return AnkiAddResult.Failed("Grant AnkiDroid database access first.")
        }
        val firstVal = fields.firstOrNull()?.trim().orEmpty()
        if (firstVal.isEmpty()) return AnkiAddResult.Failed("First field cannot be empty.")
        if (!forceDuplicate && !profile.allowDuplicates && hasDuplicateForProfile(firstVal, profile)) {
            return AnkiAddResult.Duplicate
        }

        val sized = List(model.fields.size) { idx ->
            fields.getOrElse(idx) { "" }.replace(FIELD_SEPARATOR, " ")
        }
        val cleanTags = profile.tags.trim().split(Regex("\\s+")).filter { it.isNotBlank() }.joinToString(" ")
        return runCatching {
            val values = ContentValues().apply {
                put("mid", model.id)
                put("flds", sized.joinToString(FIELD_SEPARATOR))
                put("tags", cleanTags)
            }
            val noteUri = gateway.insert(notesUri, values)
                ?: return AnkiAddResult.Failed("AnkiDroid did not accept the note.")
            if (profile.deckId > 0L) {
                // AnkiDroid's CardContentProvider rejects updates on /notes/<id>/cards; move each
                // generated card via /notes/<id>/cards/<ord> (matching AddContentApi.addNote).
                val cardsUri = Uri.withAppendedPath(noteUri, "cards")
                val cardValues = ContentValues().apply { put("deck_id", profile.deckId) }
                gateway.query(cardsUri, arrayOf("ord", "deck_id"), null)?.use { cursor ->
                    val ordIdx = cursor.getColumnIndex("ord")
                    val deckIdx = cursor.getColumnIndex("deck_id")
                    if (ordIdx >= 0) {
                        while (cursor.moveToNext()) {
                            val currentDeckId = if (deckIdx >= 0) cursor.getLong(deckIdx) else -1L
                            if (currentDeckId == profile.deckId) continue
                            val ord = cursor.getString(ordIdx)?.takeIf { it.isNotBlank() } ?: continue
                            val cardUri = Uri.withAppendedPath(cardsUri, ord)
                            gateway.update(cardUri, cardValues)
                        }
                    }
                }
            }
            AnkiAddResult.Added
        }.getOrElse { err ->
            AnkiAddResult.Failed(err.message ?: "Failed to add card to AnkiDroid.")
        }
    }

    fun addNote(
        config: AnkiDroidConfig,
        model: AnkiModelInfo,
        frontWord: String,
        meaning: String,
        sentence: String,
    ): AnkiAddResult {
        val fields = MutableList(model.fields.size) { "" }
        val wIdx = config.wordFieldIndex.coerceIn(0, fields.lastIndex)
        fields[wIdx] = frontWord.trim()
        val mIdx = config.meaningFieldIndex.takeIf { it in fields.indices && it != wIdx }
            ?: fields.indices.firstOrNull { it != wIdx }
        if (mIdx != null) {
            fields[mIdx] = meaning.trim().replace("\n", "<br>")
        }
        val sIdx = config.sentenceFieldIndex.takeIf { it in fields.indices && it != wIdx && it != mIdx }
        if (sIdx != null && sentence.isNotBlank()) {
            fields[sIdx] = sentence.trim()
        }
        val profile = config.chinese.copy(
            deckId = config.chinese.deckId.takeIf { it > 0L } ?: config.deckId,
            deckName = config.chinese.deckName.ifBlank { config.deckName },
            modelId = model.id,
            modelName = model.name,
        )
        return addNoteFields(profile, model, fields)
    }
}

private fun ankiQuote(text: String) = "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

/** `(deck:"A" OR deck:"B") ` for the scan's decks (Anki's deck search includes subdecks); empty = all decks. */
internal fun scanDeckQuery(decks: List<AnkiDeckInfo>): String = when (decks.size) {
    0 -> ""
    1 -> "deck:${ankiQuote(decks[0].name)} "
    else -> decks.joinToString(" OR ", "(", ") ") { "deck:${ankiQuote(it.name)}" }
}

internal fun stripAnkiMarkup(raw: String): String =
    io.github.caocaochan.hanstat.readerbridge.ankiCleanField(raw)
