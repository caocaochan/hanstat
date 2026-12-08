package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import androidx.core.content.ContextCompat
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

/**
 * [scanDecks] / [scanNoteTypes]: where vocabulary counts and card statuses come from (empty = all
 * decks / every note type's sort field; a deck includes its subdecks). [deckId] / [modelId] and the
 * field indices: where new cards from the reader go, independent of the scan.
 */
internal data class AnkiDroidConfig(
    val scanDecks: List<AnkiDeckInfo> = emptyList(),
    val scanNoteTypes: List<AnkiScanNoteType> = emptyList(),
    val deckId: Long = -1L,
    val deckName: String = "",
    val modelId: Long = -1L,
    val modelName: String = "",
    val wordFieldIndex: Int = 0,
    val meaningFieldIndex: Int = 1,
    val sentenceFieldIndex: Int = -1,
    val lastSyncedAtMs: Long = 0L,
)

internal data class AnkiCardSnapshot(
    val newWords: List<String> = emptyList(),
    val learningWords: List<String> = emptyList(),
    val youngWords: List<String> = emptyList(),
    val matureWords: List<String> = emptyList(),
) {
    val totalCount: Int get() = newWords.size + learningWords.size + youngWords.size + matureWords.size
}

internal data class AnkiDroidState(
    val connection: AnkiConnectionState = AnkiConnectionState.Unavailable,
    val decks: List<AnkiDeckInfo> = emptyList(),
    val models: List<AnkiModelInfo> = emptyList(),
    val config: AnkiDroidConfig = AnkiDroidConfig(),
    val snapshot: AnkiCardSnapshot = AnkiCardSnapshot(),
    val syncing: Boolean = false,
    val statusMessage: String? = null,
    val error: String? = null,
)

internal sealed interface AnkiAddResult {
    data object Added : AnkiAddResult
    data object Duplicate : AnkiAddResult
    data class Failed(val message: String) : AnkiAddResult
}

internal class AnkiDroidStore(private val context: Context) {
    private val prefs = context.getSharedPreferences("ankidroid", Context.MODE_PRIVATE)
    private val cacheDir = File(context.filesDir, "vocabulary")
    private val snapshotFile = File(cacheDir, "anki_snapshot.json")
    private val lock = Any()

    private val decksUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/decks")
    private val modelsUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/models")
    private val notesUri: Uri = Uri.parse("content://$ANKI_AUTHORITY/notes")

    fun connectionState(): AnkiConnectionState {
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

    private fun loadCardConfig(): AnkiDroidConfig = AnkiDroidConfig(
        deckId = prefs.getLong("deck_id", -1L),
        deckName = prefs.getString("deck_name", "").orEmpty(),
        modelId = prefs.getLong("model_id", -1L),
        modelName = prefs.getString("model_name", "").orEmpty(),
        wordFieldIndex = prefs.getInt("word_field_index", 0),
        meaningFieldIndex = prefs.getInt("meaning_field_index", 1),
        sentenceFieldIndex = prefs.getInt("sentence_field_index", -1),
        lastSyncedAtMs = prefs.getLong("last_synced_at", 0L),
    )

    fun saveConfig(config: AnkiDroidConfig) {
        val sources = JSONObject().apply {
            put("decks", JSONArray(config.scanDecks.map { JSONObject().put("id", it.id).put("name", it.name) }))
            put("note_types", JSONArray(config.scanNoteTypes.map { JSONObject().put("id", it.id).put("name", it.name).put("fields", JSONArray(it.fields)) }))
        }
        prefs.edit {
            putString("scan_sources", sources.toString())
            putLong("deck_id", config.deckId)
            putString("deck_name", config.deckName)
            putLong("model_id", config.modelId)
            putString("model_name", config.modelName)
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
                        stripAnkiMarkup(raw).takeIf { it.isNotEmpty() }?.let(words::add)
                        continue
                    }
                    if (midIdx < 0 || fldsIdx < 0) continue
                    val wanted = fieldsByModel[cursor.getLong(midIdx)] ?: continue
                    val fields = cursor.getString(fldsIdx).orEmpty().split(FIELD_SEPARATOR)
                    for (i in wanted) {
                        stripAnkiMarkup(fields.getOrNull(i).orEmpty()).takeIf { it.isNotEmpty() }?.let(words::add)
                    }
                }
            }
            return words.toList()
        }

        val mature = queryWords("${deckPrefix}is:review prop:ivl>=21")
        val young = queryWords("${deckPrefix}is:review prop:ivl<21")
        val learning = queryWords("${deckPrefix}is:learn")
        val newWords = queryWords("${deckPrefix}is:new")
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

    fun hasDuplicate(word: String, config: AnkiDroidConfig): Boolean {
        val target = stripAnkiMarkup(word)
        if (target.isEmpty() || connectionState() != AnkiConnectionState.Ready) return false
        val escaped = target.replace("\"", "\\\"")
        val deckPrefix = if (config.deckName.isNotBlank()) {
            "deck:\"${config.deckName.replace("\"", "\\\"")}\" "
        } else {
            ""
        }
        val query = "$deckPrefix\"$escaped\""
        val fieldIdx = config.wordFieldIndex.coerceAtLeast(0)
        return runCatching {
            var found = false
            context.contentResolver.query(
                notesUri,
                arrayOf("mid", "flds", "sfld"),
                query,
                null,
                null,
            )?.use { cursor ->
                val midIdx = cursor.getColumnIndex("mid")
                val fldsIdx = cursor.getColumnIndex("flds")
                val sfldIdx = cursor.getColumnIndex("sfld")
                while (cursor.moveToNext()) {
                    if (config.modelId > 0L && midIdx >= 0 && cursor.getLong(midIdx) != config.modelId) {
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

    fun addNote(
        config: AnkiDroidConfig,
        model: AnkiModelInfo,
        frontWord: String,
        meaning: String,
        sentence: String,
    ): AnkiAddResult {
        if (connectionState() != AnkiConnectionState.Ready) {
            return AnkiAddResult.Failed("Grant AnkiDroid database access first.")
        }
        val cleanWord = frontWord.trim()
        if (cleanWord.isEmpty()) return AnkiAddResult.Failed("Word cannot be empty.")
        if (hasDuplicate(cleanWord, config)) return AnkiAddResult.Duplicate

        val fields = MutableList(model.fields.size) { "" }
        val wIdx = config.wordFieldIndex.coerceIn(0, fields.lastIndex)
        fields[wIdx] = cleanWord
        val mIdx = config.meaningFieldIndex.takeIf { it in fields.indices && it != wIdx }
            ?: fields.indices.firstOrNull { it != wIdx }
        if (mIdx != null) {
            fields[mIdx] = meaning.trim().replace("\n", "<br>")
        }
        val sIdx = config.sentenceFieldIndex.takeIf { it in fields.indices && it != wIdx && it != mIdx }
        if (sIdx != null && sentence.isNotBlank()) {
            fields[sIdx] = sentence.trim()
        }

        return runCatching {
            val values = ContentValues().apply {
                put("mid", model.id)
                put("flds", fields.joinToString(FIELD_SEPARATOR))
                put("tags", "yedu")
            }
            val noteUri = context.contentResolver.insert(notesUri, values)
                ?: return AnkiAddResult.Failed("AnkiDroid did not accept the note.")
            if (config.deckId > 0L) {
                val cardsUri = Uri.withAppendedPath(noteUri, "cards")
                val cardValues = ContentValues().apply { put("deck_id", config.deckId) }
                context.contentResolver.update(cardsUri, cardValues, null, null)
            }
            AnkiAddResult.Added
        }.getOrElse { err ->
            AnkiAddResult.Failed(err.message ?: "Failed to add card to AnkiDroid.")
        }
    }
}

private val HTML_TAG_RE = Regex("<[^>]+>")
private val BRACKET_READING_RE = Regex("\\[[^\\]]*\\]")

private fun ankiQuote(text: String) = "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

/** `(deck:"A" OR deck:"B") ` for the scan's decks (Anki's deck search includes subdecks); empty = all decks. */
internal fun scanDeckQuery(decks: List<AnkiDeckInfo>): String = when (decks.size) {
    0 -> ""
    1 -> "deck:${ankiQuote(decks[0].name)} "
    else -> decks.joinToString(" OR ", "(", ") ") { "deck:${ankiQuote(it.name)}" }
}

internal fun stripAnkiMarkup(raw: String): String =
    raw.replace(HTML_TAG_RE, "")
        .replace(BRACKET_READING_RE, "")
        .replace("&nbsp;", " ")
        .trim()
        .lineSequence()
        .firstOrNull()
        ?.trim()
        .orEmpty()
