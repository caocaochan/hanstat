package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import io.github.caocaochan.hanstat.readerbridge.syncMergeSavedWordsJson
import org.json.JSONArray
import org.json.JSONObject

internal data class SavedWordEntry(
    val word: String,
    val bookId: String,
    val fields: Map<String, String>,
    val updatedAt: Long,
)

/**
 * Android Saved Words notebook (`saved_words.db`), matching Desktop's `saved-words.sqlite3`
 * schema and CSV export format, with LWW deletion tombstones for cross-device sync (Decision D5).
 */
internal class SavedWordsStore(context: Context, name: String = "saved_words.db") :
    SQLiteOpenHelper(context.applicationContext, name, null, 1) {

    override fun onConfigure(db: SQLiteDatabase) {
        super.onConfigure(db)
        db.enableWriteAheadLogging()
    }

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS saved_words (
                word TEXT PRIMARY KEY NOT NULL,
                book_id TEXT NOT NULL,
                fields_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_saved_words_book ON saved_words(book_id)")
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS deleted_saved_words (
                word TEXT PRIMARY KEY NOT NULL,
                deleted_at INTEGER NOT NULL
            )
            """.trimIndent(),
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    private class CacheSnapshot(
        val wordLangs: Map<String, String>,
        val bookCounts: Map<String, Int>,
        val total: Int,
    )

    @Volatile
    private var cache: CacheSnapshot? = null

    fun warmCache() {
        if (cache == null) ensureCache()
    }

    @Synchronized
    private fun ensureCache(): CacheSnapshot {
        cache?.let { return it }
        val wordLangs = HashMap<String, String>()
        val bookCounts = HashMap<String, Int>()
        readableDatabase.rawQuery(
            "SELECT word, book_id, fields_json FROM saved_words",
            null,
        ).use { c ->
            while (c.moveToNext()) {
                val word = c.getString(0)
                val bid = c.getString(1)
                val lang = parseFields(c.getString(2))["language"].orEmpty()
                wordLangs[word] = lang
                if (bid.isNotEmpty()) {
                    bookCounts[bid] = (bookCounts[bid] ?: 0) + 1
                }
            }
        }
        return CacheSnapshot(wordLangs, bookCounts, wordLangs.size).also { cache = it }
    }

    private fun invalidateCache() {
        cache = null
    }

    fun isSaved(word: String, lang: String? = null): Boolean {
        val clean = word.trim()
        if (clean.isEmpty()) return false
        val snap = cache ?: ensureCache()
        val savedLang = snap.wordLangs[clean] ?: return false
        if (lang.isNullOrBlank()) return true
        return savedLang.isEmpty() || savedLang == lang
    }

    fun count(bookId: String? = null): Int {
        val snap = cache ?: ensureCache()
        return if (bookId.isNullOrBlank()) snap.total else (snap.bookCounts[bookId] ?: 0)
    }

    @Synchronized
    fun list(bookId: String? = null): List<SavedWordEntry> {
        val (sql, args) = if (bookId.isNullOrBlank()) {
            "SELECT word, book_id, fields_json, updated_at FROM saved_words ORDER BY updated_at DESC, word ASC" to null
        } else {
            "SELECT word, book_id, fields_json, updated_at FROM saved_words WHERE book_id = ? ORDER BY updated_at DESC, word ASC" to arrayOf(bookId)
        }
        val out = mutableListOf<SavedWordEntry>()
        readableDatabase.rawQuery(sql, args).use { c ->
            while (c.moveToNext()) {
                val word = c.getString(0)
                val bid = c.getString(1)
                val fieldsJson = c.getString(2)
                val updatedAt = c.getLong(3)
                out.add(SavedWordEntry(word, bid, parseFields(fieldsJson), updatedAt))
            }
        }
        return out
    }

    @Synchronized
    fun saveWord(
        bookId: String,
        word: String,
        fields: Map<String, String>,
        nowMs: Long = System.currentTimeMillis(),
    ): Boolean {
        val clean = word.trim()
        if (clean.isEmpty()) return false
        val db = writableDatabase
        val obj = JSONObject()
        fields.forEach { (k, v) -> if (k.isNotBlank() && v.isNotBlank()) obj.put(k, v) }
        db.beginTransaction()
        try {
            val prevDel = db.rawQuery(
                "SELECT deleted_at FROM deleted_saved_words WHERE word = ?",
                arrayOf(clean),
            ).use { c -> if (c.moveToFirst()) c.getLong(0) else 0L }
            val ts = maxOf(nowMs, prevDel + 1L)
            db.delete("deleted_saved_words", "word = ?", arrayOf(clean))
            val cv = ContentValues().apply {
                put("word", clean)
                put("book_id", bookId)
                put("fields_json", obj.toString())
                put("updated_at", ts)
            }
            db.insertWithOnConflict("saved_words", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        invalidateCache()
        return true
    }

    @Synchronized
    fun deleteWord(word: String, nowMs: Long = System.currentTimeMillis()): Boolean {
        val clean = word.trim()
        if (clean.isEmpty()) return false
        val db = writableDatabase
        var removed = false
        db.beginTransaction()
        try {
            val prevTs = db.rawQuery(
                "SELECT updated_at FROM saved_words WHERE word = ?",
                arrayOf(clean),
            ).use { c -> if (c.moveToFirst()) c.getLong(0) else 0L }
            removed = db.delete("saved_words", "word = ?", arrayOf(clean)) > 0
            val delTs = maxOf(nowMs, prevTs + 1L)
            val cv = ContentValues().apply {
                put("word", clean)
                put("deleted_at", delTs)
            }
            db.insertWithOnConflict("deleted_saved_words", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        if (removed) invalidateCache()
        return removed
    }

    @Synchronized
    fun clearAll() {
        val db = writableDatabase
        db.beginTransaction()
        try {
            db.delete("saved_words", null, null)
            db.delete("deleted_saved_words", null, null)
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        cache = CacheSnapshot(emptyMap(), emptyMap(), 0)
    }

    @Synchronized
    fun rekeyBook(oldId: String, newId: String) {
        if (oldId.isBlank() || newId.isBlank() || oldId == newId) return
        val cv = ContentValues().apply {
            put("book_id", newId)
            put("updated_at", System.currentTimeMillis().coerceAtLeast(1L))
        }
        writableDatabase.update("saved_words", cv, "book_id = ?", arrayOf(oldId))
        invalidateCache()
    }

    /** Export saved words as RFC 4180 UTF-8 CSV with BOM (matching Desktop's `saved_words::csv`). */
    @Synchronized
    fun exportCsv(bookId: String? = null): String? = exportEntriesCsv(list(bookId))

    fun exportEntriesCsv(entries: List<SavedWordEntry>): String? {
        if (entries.isEmpty()) return null
        val preferredOrder = listOf(
            "headword", "pronunciation", "pinyin", "reading", "definition", "sentence",
            "book", "chapter", "chapter_number", "paragraph", "language", "saved_at",
        )
        val allKeys = linkedSetOf<String>()
        for (k in preferredOrder) {
            if (entries.any { it.fields.containsKey(k) }) allKeys.add(k)
        }
        val extraKeys = entries.flatMap { it.fields.keys }.filter { it !in allKeys }.distinct().sorted()
        allKeys.addAll(extraKeys)
        val columns = listOf("word") + allKeys
        val sb = StringBuilder()
        sb.append('\uFEFF')
        sb.append(columns.joinToString(",") { csvCell(it) }).append("\r\n")
        for (entry in entries) {
            val row = listOf(entry.word) + allKeys.map { entry.fields[it].orEmpty() }
            sb.append(row.joinToString(",") { csvCell(it) }).append("\r\n")
        }
        return sb.toString()
    }

    @Synchronized
    fun exportSyncJson(): JSONObject? {
        val items = JSONArray()
        readableDatabase.rawQuery(
            "SELECT word, book_id, fields_json, updated_at FROM saved_words ORDER BY updated_at DESC LIMIT 50000",
            null,
        ).use { c ->
            while (c.moveToNext()) {
                items.put(
                    JSONObject()
                        .put("word", c.getString(0))
                        .put("book_id", c.getString(1))
                        .put("fields_json", c.getString(2))
                        .put("updated_at", c.getLong(3)),
                )
            }
        }
        val deleted = JSONObject()
        readableDatabase.rawQuery(
            "SELECT word, deleted_at FROM deleted_saved_words",
            null,
        ).use { c ->
            while (c.moveToNext()) {
                val ts = c.getLong(1)
                if (ts > 0L) deleted.put(c.getString(0), ts)
            }
        }
        if (items.length() == 0 && deleted.length() == 0) return null
        return JSONObject()
            .put("items", items)
            .apply { if (deleted.length() > 0) put("deleted", deleted) }
    }

    @Synchronized
    fun mergeSyncJson(incoming: JSONObject): Boolean {
        val localJson = exportSyncJson() ?: JSONObject()
        val res = syncMergeSavedWordsJson(localJson.toString(), incoming.toString())
        if (!res.changed) return false
        val merged = JSONObject(res.json)
        val itemsArr = merged.optJSONArray("items")
        val deletedObj = merged.optJSONObject("deleted")
        val db = writableDatabase
        db.beginTransaction()
        try {
            db.delete("saved_words", null, null)
            if (itemsArr != null) {
                for (i in 0 until itemsArr.length()) {
                    val o = itemsArr.optJSONObject(i) ?: continue
                    val word = o.optString("word").trim()
                    if (word.isEmpty()) continue
                    val cv = ContentValues().apply {
                        put("word", word)
                        put("book_id", o.optString("book_id", ""))
                        put("fields_json", o.optString("fields_json", "{}"))
                        put("updated_at", o.optLong("updated_at", 0L).coerceAtLeast(0L))
                    }
                    db.insertWithOnConflict("saved_words", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
                }
            }
            db.delete("deleted_saved_words", null, null)
            if (deletedObj != null) {
                val keys = deletedObj.keys()
                while (keys.hasNext()) {
                    val w = keys.next().trim()
                    val ts = deletedObj.optLong(w, 0L)
                    if (w.isNotEmpty() && ts > 0L) {
                        val cv = ContentValues().apply {
                            put("word", w)
                            put("deleted_at", ts)
                        }
                        db.insertWithOnConflict("deleted_saved_words", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
                    }
                }
            }
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        invalidateCache()
        return true
    }

    private fun parseFields(raw: String): Map<String, String> {
        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return emptyMap()
        val out = LinkedHashMap<String, String>()
        val keys = obj.keys()
        while (keys.hasNext()) {
            val k = keys.next()
            val v = obj.optString(k, "")
            if (v.isNotEmpty()) out[k] = v
        }
        return out
    }

    private fun csvCell(raw: String): String {
        val needsQuote = raw.any { it == ',' || it == '"' || it == '\r' || it == '\n' }
        return if (!needsQuote) raw else "\"" + raw.replace("\"", "\"\"") + "\""
    }
}
