package io.github.caocaochan.hanstat

import android.content.Context
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.syncMergeAnalysisOverridesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeCustomColumnsJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeReadingPlanJson
import io.github.caocaochan.hanstat.readerbridge.SyncedOrder
import io.github.caocaochan.hanstat.readerbridge.syncOrderOf
import io.github.caocaochan.hanstat.readerbridge.syncSetOrderJson
import java.io.File
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

internal enum class CustomColumnType(val label: String, val wire: String) {
    Text("Text", "text"),
    Number("Number", "number"),
    YesNo("Yes / No", "yesno"),
    Rating("Rating ★", "rating"),
    Date("Date", "date");

    fun formatValue(raw: String): String {
        val clean = raw.trim()
        if (clean.isEmpty()) return ""
        return when (this) {
            Text, Number, Date -> clean
            YesNo -> if (clean.equals("yes", true) || clean == "true" || clean == "1") "Yes" else "No"
            Rating -> {
                val n = clean.toIntOrNull()?.coerceIn(1, 5) ?: return clean
                "★".repeat(n) + "☆".repeat(5 - n)
            }
        }
    }

    companion object {
        fun fromWire(value: String): CustomColumnType =
            entries.firstOrNull { it.wire == value } ?: Text
    }
}

internal data class CustomColumnDef(
    val id: String,
    val name: String,
    val type: CustomColumnType,
    val showOnShelf: Boolean = true,
    val createdAt: Long = 0L,
    val uid: String = "",
    val renamedAt: Long = 0L,
) {
    fun layoutKey(): String = if (uid.isBlank()) canonicalKey() else "uid:$uid"

    fun canonicalKey(): String = canonicalColumnKey(
        if (type == CustomColumnType.YesNo) "bool" else type.wire,
        name,
    )
}

internal data class DeletedColumnSnapshot(
    val column: CustomColumnDef,
    val index: Int,
    val bookValues: Map<String, String>,
    val bookUpdated: Map<String, Long>,
)

internal data class CustomColumnsState(
    val columns: List<CustomColumnDef> = emptyList(),
    /** bookId -> (columnId -> rawValue) */
    val values: Map<String, Map<String, String>> = emptyMap(),
    /** bookId -> (columnId -> Unix milliseconds when that cell was last edited or cleared) */
    val updated: Map<String, Map<String, Long>> = emptyMap(),
    /** canonicalColumnKey -> Unix milliseconds when column was deleted */
    val deletedColumns: Map<String, Long> = emptyMap(),
) {
    fun valueFor(bookId: String, columnId: String): String =
        values[bookId]?.get(columnId).orEmpty()

    fun shelfLabelsFor(bookId: String): List<String> {
        val bookValues = values[bookId] ?: return emptyList()
        return columns.mapNotNull { col ->
            if (!col.showOnShelf) return@mapNotNull null
            val raw = bookValues[col.id]?.trim().orEmpty()
            if (raw.isEmpty()) return@mapNotNull null
            "${col.name}: ${col.type.formatValue(raw)}"
        }
    }

    fun textValuesFor(bookId: String): List<String> {
        val bookValues = values[bookId] ?: return emptyList()
        return columns.mapNotNull { col ->
            if (col.type == CustomColumnType.Text) bookValues[col.id]?.takeIf(String::isNotBlank) else null
        }
    }

    fun matchesTextQuery(bookId: String, query: String): Boolean {
        if (query.isBlank()) return false
        val texts = textValuesFor(bookId)
        if (texts.isEmpty()) return false
        return io.github.caocaochan.hanstat.readerbridge.searchQueryMatches(query, texts)
    }

    /** Typed comparison of two raw values for sorting by [col]. Empty values sort last. */
    fun compareValues(col: CustomColumnDef, rawA: String, rawB: String): Int {
        val a = rawA.trim()
        val b = rawB.trim()
        if (a.isEmpty() && b.isEmpty()) return 0
        if (a.isEmpty()) return 1
        if (b.isEmpty()) return -1
        return when (col.type) {
            CustomColumnType.Number -> {
                val na = a.toDoubleOrNull()
                val nb = b.toDoubleOrNull()
                when {
                    na != null && nb != null -> na.compareTo(nb)
                    na != null -> -1
                    nb != null -> 1
                    else -> a.lowercase().compareTo(b.lowercase())
                }
            }
            CustomColumnType.Rating -> {
                val ra = a.toIntOrNull()?.coerceIn(1, 5) ?: 0
                val rb = b.toIntOrNull()?.coerceIn(1, 5) ?: 0
                ra.compareTo(rb)
            }
            CustomColumnType.YesNo -> {
                fun parseBool(s: String) = if (s.equals("yes", true) || s == "true" || s == "1") 1 else 0
                parseBool(a).compareTo(parseBool(b))
            }
            CustomColumnType.Date, CustomColumnType.Text -> a.lowercase().compareTo(b.lowercase())
        }
    }

    /** Typed filter predicate for [col] against [filterValue] (empty = match all). */
    fun matchesTypedFilter(bookId: String, col: CustomColumnDef, filterValue: String): Boolean {
        val q = filterValue.trim()
        if (q.isEmpty()) return true
        val raw = valueFor(bookId, col.id).trim()
        return when (col.type) {
            CustomColumnType.YesNo -> when (q.lowercase()) {
                "yes" -> raw.equals("yes", true) || raw == "true" || raw == "1"
                "no" -> raw.equals("no", true) || raw == "false" || raw == "0"
                "unset" -> raw.isEmpty()
                else -> true
            }
            CustomColumnType.Rating -> {
                val minStars = q.removeSuffix("★").removeSuffix("+").toIntOrNull() ?: return true
                val cur = raw.toIntOrNull()?.coerceIn(1, 5) ?: return false
                cur >= minStars
            }
            CustomColumnType.Number -> {
                val cur = raw.toDoubleOrNull() ?: return false
                if (".." in q) {
                    val parts = q.split("..", limit = 2)
                    val lo = parts[0].trim().toDoubleOrNull()
                    val hi = parts[1].trim().toDoubleOrNull()
                    (lo == null || cur >= lo) && (hi == null || cur <= hi)
                } else if (q.startsWith(">=")) {
                    val v = q.removePrefix(">=").trim().toDoubleOrNull() ?: return true
                    cur >= v
                } else if (q.startsWith("<=")) {
                    val v = q.removePrefix("<=").trim().toDoubleOrNull() ?: return true
                    cur <= v
                } else {
                    val v = q.toDoubleOrNull() ?: return raw.contains(q, ignoreCase = true)
                    cur == v
                }
            }
            CustomColumnType.Date -> raw.isNotEmpty() && raw.contains(q, ignoreCase = true)
            CustomColumnType.Text -> raw.isNotEmpty() &&
                io.github.caocaochan.hanstat.readerbridge.searchQueryMatches(q, listOf(raw))
        }
    }
}

internal data class BookAnalysisOverrides(
    val languageOverride: String? = null,
    val segmenterOverride: String? = null,
    val excludedSections: List<Int> = emptyList(),
    val encodingOverride: String? = null,
) {
    val isEmpty: Boolean
        get() = languageOverride == null && segmenterOverride == null && excludedSections.isEmpty() && encodingOverride == null
}

internal data class ShelfPreferences(
    val sort: ShelfSort = ShelfSort.Recent,
    val sortAscending: Boolean = false,
    val columns: Set<ShelfColumn> = setOf(ShelfColumn.Language, ShelfColumn.Progress, ShelfColumn.Coverage),
    val readMinCount: Int = 10,
    val readPercent: Int = 90,
)

internal class LibraryMetadataStore(context: Context) {
    private val prefs = context.getSharedPreferences("library_prefs", Context.MODE_PRIVATE)
    private val dir = File(context.filesDir, "library")
    private val columnsFile = File(dir, "columns.json")
    private val lock = Any()

    fun loadPreferences(): ShelfPreferences {
        val sortName = prefs.getString("shelf_sort", null)
        val sort = ShelfSort.entries.firstOrNull { it.name == sortName } ?: ShelfSort.Recent
        val defaultAsc = sort == ShelfSort.Title || sort == ShelfSort.UnknownWords
        val sortAscending = if (prefs.contains("shelf_sort_asc")) {
            prefs.getBoolean("shelf_sort_asc", defaultAsc)
        } else {
            defaultAsc
        }
        val colRaw = prefs.getString("shelf_columns", null)
        val cols = if (colRaw == null) {
            setOf(ShelfColumn.Language, ShelfColumn.Progress, ShelfColumn.Coverage)
        } else {
            colRaw.split(',')
                .mapNotNull { token -> ShelfColumn.entries.firstOrNull { it.name == token } }
                .toSet()
        }
        val minCount = prefs.getInt("read_min_count", 10).coerceIn(1, 999)
        val percent = prefs.getInt("read_percent", 90).coerceIn(1, 100)
        return ShelfPreferences(sort, sortAscending, cols, minCount, percent)
    }

    fun saveSort(sort: ShelfSort, ascending: Boolean) {
        prefs.edit {
            putString("shelf_sort", sort.name)
            putBoolean("shelf_sort_asc", ascending)
        }
    }

    fun saveSortAscending(ascending: Boolean) {
        prefs.edit { putBoolean("shelf_sort_asc", ascending) }
    }

    fun saveColumns(columns: Set<ShelfColumn>) {
        prefs.edit { putString("shelf_columns", columns.joinToString(",") { it.name }) }
    }

    fun saveReadRule(minCount: Int, percent: Int) {
        prefs.edit {
            putInt("read_min_count", minCount.coerceIn(1, 999))
            putInt("read_percent", percent.coerceIn(1, 100))
        }
    }

    fun loadSkipHapax(): Boolean = prefs.getBoolean("skip_hapax", false)

    fun saveSkipHapax(skip: Boolean) {
        prefs.edit { putBoolean("skip_hapax", skip) }
    }

    fun loadPreferJieba(): Boolean = prefs.getBoolean("prefer_jieba", false)

    fun savePreferJieba(prefer: Boolean) {
        prefs.edit { putBoolean("prefer_jieba", prefer) }
    }

    fun loadStudiedLanguages(): List<String> {
        val raw = prefs.getString("studied_languages", null).orEmpty()
        if (raw.isBlank()) return emptyList()
        val allowed = BookLanguage.supportedCodeSet
        return raw.split(',').map { it.trim().lowercase() }.filter { it in allowed }.distinct()
    }

    fun saveStudiedLanguages(codes: List<String>) {
        val allowed = BookLanguage.supportedCodeSet
        val clean = codes.map { it.trim().lowercase() }.filter { it in allowed }.distinct()
        prefs.edit { putString("studied_languages", clean.joinToString(",")) }
    }

    fun loadPromptedLanguages(): Set<String> {
        val raw = prefs.getString("language_setup_prompted", null).orEmpty()
        if (raw.isBlank()) return emptySet()
        return raw.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() }.toSet()
    }

    fun savePromptedLanguages(codes: Set<String>) {
        val clean = codes.map { it.trim().lowercase() }.filter { it.isNotEmpty() }.toSet()
        prefs.edit { putString("language_setup_prompted", clean.sorted().joinToString(",")) }
    }

    private val planFile = File(dir, "plan.json")
    private val overridesFile = File(dir, "analysis_overrides.json")

    fun loadAllBookAnalysisOverrides(): Map<String, BookAnalysisOverrides> = synchronized(lock) {
        runCatching { readAnalysisOverrides().activeOverrides() }.getOrDefault(emptyMap())
    }

    // Keep clears in the same file as active overrides. Legacy entries have no clock.
    private data class DatedOverride(val value: BookAnalysisOverrides, val at: Long)


    // Keep the received spelling on disk for re-export. The reader uses enum names
    // and Android encoding labels, while desktop writes lowercase language names.
    private fun Map<String, DatedOverride>.activeOverrides() =
        filterValues { !it.value.isEmpty }.mapValues { (_, record) ->
            val ov = record.value
            val language = ov.languageOverride?.let { raw ->
                BookLanguage.entries.firstOrNull { it.name.equals(raw, ignoreCase = true) }?.name
                    ?: when (val key = raw.lowercase()) {
                        "chinese" -> BookLanguage.Simplified.name
                        "zh-hant", "zh-hans", in BookLanguage.supportedCodeSet -> BookLanguage.fromTag(key).name
                        else -> raw
                    }
            }
            ov.copy(
                languageOverride = language,
                encodingOverride = if (ov.encodingOverride == "windows1252") "windows-1252" else ov.encodingOverride,
            )
        }
    private fun readAnalysisOverrides(): MutableMap<String, DatedOverride> {
        val out = linkedMapOf<String, DatedOverride>()
        if (!overridesFile.isFile) return out
        val json = JSONObject(overridesFile.readText(Charsets.UTF_8))
        val keys = json.keys()
        while (keys.hasNext()) {
            val bookId = keys.next()
            val o = json.optJSONObject(bookId) ?: continue
            val lang = o.optString("language").trim().ifEmpty { null }
            val seg = o.optString("segmenter").trim().ifEmpty { null }
            val enc = o.optString("encoding").trim().ifEmpty { null }
            val exclArr = o.optJSONArray("excluded")
            val excl = buildList {
                if (exclArr != null) {
                    for (i in 0 until exclArr.length()) add(exclArr.optInt(i))
                }
            }.distinct().sorted()
            val item = BookAnalysisOverrides(lang, seg, excl, enc)
            out[bookId] = DatedOverride(item, o.optLong("updated_at", 1L))
        }
        return out
    }

    fun loadBookAnalysisOverrides(bookId: String): BookAnalysisOverrides =
        loadAllBookAnalysisOverrides()[bookId] ?: BookAnalysisOverrides()

    fun saveBookAnalysisOverrides(bookId: String, overrides: BookAnalysisOverrides): Map<String, BookAnalysisOverrides> =
        synchronized(lock) {
            val cur = readAnalysisOverrides()
            val old = cur[bookId]
            if (old?.value != overrides) {
                cur[bookId] = DatedOverride(overrides, maxOf(System.currentTimeMillis(), (old?.at ?: 0L) + 1))
                persistBookAnalysisOverrides(cur)
            }
            cur.activeOverrides()
        }

    /** [chapters]: for each old chapter, the new one with its text. */
    fun rekeyBookAnalysisOverrides(oldId: String, newId: String, chapters: List<Int?>): Map<String, BookAnalysisOverrides> =
        synchronized(lock) {
            val cur = readAnalysisOverrides()
            val existing = cur.remove(oldId) ?: return loadAllBookAnalysisOverrides()
            val moved = existing.value.copy(
                excludedSections = existing.value.excludedSections.mapNotNull(chapters::getOrNull).sorted(),
                encodingOverride = null,
            )
            if (newId !in cur) cur[newId] = existing.copy(value = moved)
            persistBookAnalysisOverrides(cur)
            cur.activeOverrides()
        }

    private fun persistBookAnalysisOverrides(map: Map<String, DatedOverride>) {
        dir.mkdirs()
        val root = JSONObject()
        map.forEach { (bookId, record) ->
            val item = record.value
            val obj = JSONObject().put("updated_at", record.at)
            item.languageOverride?.let { obj.put("language", it) }
            item.segmenterOverride?.let { obj.put("segmenter", it) }
            item.encodingOverride?.let { obj.put("encoding", it) }
            if (item.excludedSections.isNotEmpty()) obj.put("excluded", JSONArray(item.excludedSections))
            root.put(bookId, obj)
        }
        val payload = root.toString()
        val tmp = File(dir, "analysis_overrides.json.tmp")
        tmp.writeText(payload, Charsets.UTF_8)
        if (!tmp.renameTo(overridesFile)) {
            overridesFile.writeText(payload, Charsets.UTF_8)
            tmp.delete()
        }
    }

    fun loadReadingPathPlan(defaultMinCount: Int = 10, defaultPercent: Int = 90): ReadingPathPlanPrefs =
        synchronized(lock) {
            if (!planFile.isFile) {
                return ReadingPathPlanPrefs(minMeetings = defaultMinCount, retentionPercent = defaultPercent)
            }
            val raw = runCatching { planFile.readText(Charsets.UTF_8) }.getOrNull()
                ?: return ReadingPathPlanPrefs(minMeetings = defaultMinCount, retentionPercent = defaultPercent)
            return runCatching { parseReadingPathPlan(JSONObject(raw), defaultMinCount, defaultPercent) }
                .getOrDefault(ReadingPathPlanPrefs(minMeetings = defaultMinCount, retentionPercent = defaultPercent))
        }

    /** Left out of the reading path, and its place in an order set by hand. */
    fun rekeyPlan(oldId: String, newId: String): ReadingPathPlanPrefs = synchronized(lock) {
        val marks = JSONObject(prefs.getString("reading_plan_excluded_marks", null) ?: "{}")
        for (lang in marks.keys()) {
            val books = marks.optJSONObject(lang) ?: continue
            val mark = books.remove(oldId) ?: continue
            if (!books.has(newId)) books.put(newId, mark)
        }
        prefs.edit { putString("reading_plan_excluded_marks", marks.toString()) }
        val cur = loadReadingPathPlan()
        fun moved(ids: Collection<String>) = ids.map { if (it == oldId) newId else it }.distinct()
        val next = cur.copy(
            excludedByLang = cur.excludedByLang.mapValues { moved(it.value).toSet() },
            manualOrderByLang = cur.manualOrderByLang.mapValues { moved(it.value) },
        )
        if (next != cur) saveReadingPathPlan(next)
        next
    }

    fun saveReadingPathPlan(plan: ReadingPathPlanPrefs) = synchronized(lock) {
        dir.mkdirs()
        val payload = serializeReadingPathPlan(plan).toString()
        val tmp = File(dir, "plan.json.tmp")
        tmp.writeText(payload, Charsets.UTF_8)
        if (!tmp.renameTo(planFile)) {
            planFile.writeText(payload, Charsets.UTF_8)
            tmp.delete()
        }
    }

    private var cachedColumns: CustomColumnsState? = null
    private var cachedColumnsStamp: Long = -1L
    private var cachedColumnsLen: Long = -1L

    fun loadCustomColumns(): CustomColumnsState = synchronized(lock) {
        if (!columnsFile.isFile) {
            cachedColumns = CustomColumnsState()
            cachedColumnsStamp = -1L
            cachedColumnsLen = -1L
            return cachedColumns!!
        }
        val stamp = columnsFile.lastModified()
        val len = columnsFile.length()
        cachedColumns?.let { hit ->
            if (stamp == cachedColumnsStamp && len == cachedColumnsLen) return hit
        }
        val raw = runCatching { columnsFile.readText(Charsets.UTF_8) }.getOrNull() ?: return CustomColumnsState()
        val parsed = runCatching { parseCustomColumns(JSONObject(raw)) }.getOrDefault(CustomColumnsState())
        cachedColumns = parsed
        cachedColumnsStamp = stamp
        cachedColumnsLen = len
        return parsed
    }

    private fun saveCustomColumns(state: CustomColumnsState) {
        dir.mkdirs()
        val payload = serializeCustomColumns(state).toString()
        val tmp = File(dir, "columns.json.tmp")
        tmp.writeText(payload, Charsets.UTF_8)
        if (!tmp.renameTo(columnsFile)) {
            columnsFile.writeText(payload, Charsets.UTF_8)
            tmp.delete()
        }
        cachedColumns = state
        cachedColumnsStamp = columnsFile.lastModified()
        cachedColumnsLen = columnsFile.length()
    }

    fun addColumn(name: String, type: CustomColumnType): CustomColumnsState = synchronized(lock) {
        val clean = name.trim()
        if (clean.isEmpty()) return loadCustomColumns()
        if (io.github.caocaochan.hanstat.readerbridge.customColumnIsBuiltinName(clean)) return loadCustomColumns()
        val cur = loadCustomColumns()
        if (cur.columns.any { it.name.equals(clean, ignoreCase = true) }) return cur
        val key = canonicalColumnKey(if (type == CustomColumnType.YesNo) "bool" else type.wire, clean)
        val prevDel = cur.deletedColumns[key] ?: 0L
        val createdAt = maxOf(System.currentTimeMillis(), prevDel + 1L)
        val newId = UUID.randomUUID().toString()
        val next = cur.copy(
            columns = cur.columns + CustomColumnDef(
                id = newId,
                name = clean,
                type = type,
                showOnShelf = true,
                createdAt = createdAt,
                uid = "col-${newId.replace("-", "").take(16)}",
            ),
            deletedColumns = cur.deletedColumns - key,
        )
        saveCustomColumns(next)
        next
    }

    fun applyColumnLayout(order: List<String>, hidden: Set<String>): CustomColumnsState? = synchronized(lock) {
        val cur = loadCustomColumns()
        val columns = cur.columns.toMutableList()
        fun CustomColumnDef.matches(key: String) = layoutKey() == key || canonicalKey() == key ||
            key == name || key == id || key == "Field:$id"
        val ranked = columns.mapIndexedNotNull { i, col ->
            val rank = order.indexOfFirst { col.matches(it) }
            val hide = hidden.any { col.matches(it) }
            if (rank < 0 && !hide) null else Triple(i, if (rank < 0) i else rank, col.copy(showOnShelf = !hide))
        }
        ranked.zip(ranked.sortedBy { it.second }).forEach { (slot, item) -> columns[slot.first] = item.third }
        if (columns == cur.columns) return null
        cur.copy(columns = columns).also(::saveCustomColumns)
    }

    fun setColumnVisible(columnId: String, visible: Boolean): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val next = cur.copy(
            columns = cur.columns.map { if (it.id == columnId) it.copy(showOnShelf = visible) else it },
        )
        saveCustomColumns(next)
        next
    }

    fun renameColumn(columnId: String, newName: String): CustomColumnsState = synchronized(lock) {
        val clean = newName.trim()
        val cur = loadCustomColumns()
        if (clean.isEmpty()) return cur
        if (io.github.caocaochan.hanstat.readerbridge.customColumnIsBuiltinName(clean)) return cur
        if (cur.columns.any { it.id != columnId && it.name.equals(clean, ignoreCase = true) }) return cur
        val target = cur.columns.firstOrNull { it.id == columnId } ?: return cur
        if (target.name == clean) return cur
        val oldKey = target.canonicalKey()
        val newKey = canonicalColumnKey(
            if (target.type == CustomColumnType.YesNo) "bool" else target.type.wire,
            clean,
        )
        val nowMs = maxOf(System.currentTimeMillis(), maxOf(target.createdAt, target.renamedAt) + 1L)
        val stableUid = target.uid.ifBlank { "col-${target.id.replace("-", "").take(16)}" }
        val nextDeleted = (cur.deletedColumns - newKey) +
            if (oldKey != newKey) mapOf(oldKey to maxOf(cur.deletedColumns[oldKey] ?: 0L, nowMs)) else emptyMap()
        val next = cur.copy(
            columns = cur.columns.map {
                if (it.id == columnId) it.copy(name = clean, uid = stableUid, renamedAt = nowMs) else it
            },
            deletedColumns = nextDeleted,
        )
        saveCustomColumns(next)
        next
    }

    fun moveColumn(columnId: String, delta: Int): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val idx = cur.columns.indexOfFirst { it.id == columnId }
        if (idx < 0) return cur
        val target = (idx + delta).coerceIn(0, cur.columns.lastIndex)
        if (target == idx) return cur
        val reordered = cur.columns.toMutableList()
        val moved = reordered.removeAt(idx)
        reordered.add(target, moved)
        val next = cur.copy(columns = reordered)
        saveCustomColumns(next)
        next
    }

    fun deleteColumn(columnId: String): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val removed = cur.columns.firstOrNull { it.id == columnId }
        val nextValues = cur.values.mapValues { (_, row) -> row - columnId }.filterValues { it.isNotEmpty() }
        val nextUpdated = cur.updated.mapValues { (_, row) -> row - columnId }.filterValues { it.isNotEmpty() }
        val nextDeleted = if (removed != null) {
            val key = removed.canonicalKey()
            val delTs = maxOf(System.currentTimeMillis(), maxOf(removed.createdAt, removed.renamedAt) + 1L)
            val m = cur.deletedColumns.toMutableMap()
            m[key] = maxOf(m[key] ?: 0L, delTs)
            if (removed.uid.isNotBlank()) {
                m[removed.uid] = maxOf(m[removed.uid] ?: 0L, delTs)
            }
            m
        } else cur.deletedColumns
        val next = cur.copy(
            columns = cur.columns.filterNot { it.id == columnId },
            values = nextValues,
            updated = nextUpdated,
            deletedColumns = nextDeleted,
        )
        saveCustomColumns(next)
        next
    }

    fun deleteColumnWithSnapshot(columnId: String): Pair<CustomColumnsState, DeletedColumnSnapshot?> = synchronized(lock) {
        val cur = loadCustomColumns()
        val idx = cur.columns.indexOfFirst { it.id == columnId }
        if (idx < 0) return cur to null
        val removed = cur.columns[idx]
        val savedValues = LinkedHashMap<String, String>()
        val savedUpdated = LinkedHashMap<String, Long>()
        for ((bookId, row) in cur.values) {
            row[columnId]?.let { savedValues[bookId] = it }
        }
        for ((bookId, tsRow) in cur.updated) {
            tsRow[columnId]?.let { savedUpdated[bookId] = it }
        }
        val snapshot = DeletedColumnSnapshot(removed, idx, savedValues, savedUpdated)
        val next = deleteColumn(columnId)
        next to snapshot
    }

    fun restoreColumn(snapshot: DeletedColumnSnapshot): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        if (cur.columns.any { it.id == snapshot.column.id }) return cur
        val restoredCols = cur.columns.toMutableList()
        restoredCols.add(snapshot.index.coerceIn(0, restoredCols.size), snapshot.column)
        val nextValues = cur.values.toMutableMap()
        for ((bookId, v) in snapshot.bookValues) {
            nextValues[bookId] = nextValues[bookId].orEmpty() + (snapshot.column.id to v)
        }
        val nextUpdated = cur.updated.toMutableMap()
        for ((bookId, ts) in snapshot.bookUpdated) {
            nextUpdated[bookId] = nextUpdated[bookId].orEmpty() + (snapshot.column.id to ts)
        }
        val next = cur.copy(
            columns = restoredCols,
            values = nextValues,
            updated = nextUpdated,
            deletedColumns = cur.deletedColumns - snapshot.column.canonicalKey() - snapshot.column.uid,
        )
        saveCustomColumns(next)
        next
    }

    fun setBookValue(bookId: String, columnId: String, value: String): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val clean = value.trim()
        val existingRow = cur.values[bookId].orEmpty()
        val nextRow = if (clean.isEmpty()) existingRow - columnId else existingRow + (columnId to clean)
        val nextValues = if (nextRow.isEmpty()) cur.values - bookId else cur.values + (bookId to nextRow)
        val existingTsRow = cur.updated[bookId].orEmpty()
        // Keep the timestamp even when cleared to empty so sync propagates the cleared cell
        // instead of resurrecting the peer's old value.
        val nextTsRow = existingTsRow + (columnId to System.currentTimeMillis())
        val nextUpdated = cur.updated + (bookId to nextTsRow)
        val next = cur.copy(values = nextValues, updated = nextUpdated)
        saveCustomColumns(next)
        next
    }

    fun rekeyBook(oldId: String, newId: String): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        if (oldId !in cur.values && oldId !in cur.updated) return cur
        // A book that was here already keeps what the old one has no value for.
        fun <T> moved(all: Map<String, Map<String, T>>) =
            all - oldId + (newId to all[newId].orEmpty() + all[oldId].orEmpty())
        val next = cur.copy(values = moved(cur.values), updated = moved(cur.updated))
        saveCustomColumns(next)
        next
    }

    fun removeBookValues(bookId: String): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        if (bookId !in cur.values && bookId !in cur.updated) return cur
        val next = cur.copy(values = cur.values - bookId, updated = cur.updated - bookId)
        saveCustomColumns(next)
        next
    }

    fun exportSyncedCustomColumns(): LanCustomColumnsSync {
        val state = loadCustomColumns()
        val defs = state.columns.take(MaxLanCustomColumns).map { col ->
            val kind = if (col.type == CustomColumnType.YesNo) "bool" else col.type.wire
            LanCustomColumnDef(col.id, col.name, kind, col.createdAt, col.uid, col.renamedAt)
        }
        val validIds = defs.mapTo(hashSetOf()) { it.id }
        val values = LinkedHashMap<String, Map<String, String>>()
        val updated = LinkedHashMap<String, Map<String, Long>>()
        for ((bookId, row) in state.values) {
            if (values.size >= MaxLanCustomColumnBooks) break
            if (bookId.length == 64 && bookId.all { it in '0'..'9' || it in 'a'..'f' }) {
                val filtered = row.filterKeys { it in validIds }
                if (filtered.isNotEmpty()) values[bookId] = filtered
            }
        }
        for ((bookId, tsRow) in state.updated) {
            if (updated.size >= MaxLanCustomColumnBooks) break
            if (bookId.length == 64 && bookId.all { it in '0'..'9' || it in 'a'..'f' }) {
                val filtered = tsRow.filter { (colId, ts) -> colId in validIds && ts > 0L }
                if (filtered.isNotEmpty()) updated[bookId] = filtered
            }
        }
        val deleted = state.deletedColumns.entries
            .filter { (k, ts) -> k.isNotBlank() && ts > 0L }
            .take(MaxLanCustomColumns * 4)
            .associate { it.key to it.value }
        return LanCustomColumnsSync(defs, values, updated, deleted)
    }

    fun mergeSyncedCustomColumns(incoming: LanCustomColumnsSync): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val showOnShelfById = cur.columns.associate { it.id to it.showOnShelf }
        val localWire = LanCustomColumnsSync(
            columns = cur.columns.map { col ->
                val kind = if (col.type == CustomColumnType.YesNo) "bool" else col.type.wire
                LanCustomColumnDef(col.id, col.name, kind, col.createdAt, col.uid, col.renamedAt)
            },
            values = cur.values,
            updated = cur.updated,
            deletedColumns = cur.deletedColumns,
        )
        val res = syncMergeCustomColumnsJson(localWire.json().toString(), incoming.json().toString())
        if (!res.changed) return cur
        val mergedWire = JSONObject(res.json).readCustomColumnsSync(filterBookIds = false)
        val cols = mergedWire.columns.map { def ->
            val colType = when (def.kind.lowercase()) {
                "bool", "yesno" -> CustomColumnType.YesNo
                "number" -> CustomColumnType.Number
                "rating" -> CustomColumnType.Rating
                "date" -> CustomColumnType.Date
                else -> CustomColumnType.Text
            }
            CustomColumnDef(
                id = def.id,
                name = def.name,
                type = colType,
                showOnShelf = showOnShelfById[def.id] ?: true,
                createdAt = def.createdAt,
                uid = def.uid,
                renamedAt = def.renamedAt,
            )
        }
        val next = CustomColumnsState(
            columns = cols,
            values = mergedWire.values,
            updated = mergedWire.updated,
            deletedColumns = mergedWire.deletedColumns,
        )
        saveCustomColumns(next)
        next
    }

    private fun serializeCustomColumns(state: CustomColumnsState): JSONObject = JSONObject().apply {
        put("version", 1)
        put("columns", JSONArray().apply {
            state.columns.forEach { col ->
                put(JSONObject().apply {
                    put("id", col.id)
                    put("name", col.name)
                    put("type", col.type.wire)
                    put("showOnShelf", col.showOnShelf)
                    if (col.createdAt > 0L) put("createdAt", col.createdAt)
                    if (col.uid.isNotBlank()) put("uid", col.uid)
                    if (col.renamedAt > 0L) put("renamedAt", col.renamedAt)
                })
            }
        })
        put("values", JSONObject().apply {
            state.values.forEach { (bookId, row) ->
                put(bookId, JSONObject().apply {
                    row.forEach { (colId, v) -> put(colId, v) }
                })
            }
        })
        if (state.updated.isNotEmpty()) {
            put("updated", JSONObject().apply {
                state.updated.forEach { (bookId, row) ->
                    put(bookId, JSONObject().apply {
                        row.forEach { (colId, ts) -> if (ts > 0L) put(colId, ts) }
                    })
                }
            })
        }
        if (state.deletedColumns.isNotEmpty()) {
            put("deletedColumns", JSONObject().apply {
                state.deletedColumns.forEach { (key, ts) -> if (ts > 0L) put(key, ts) }
            })
        }
    }

    private fun parseCustomColumns(json: JSONObject): CustomColumnsState {
        val colsArr = json.optJSONArray("columns")
        val columns = buildList {
            if (colsArr != null) {
                for (i in 0 until colsArr.length()) {
                    val obj = colsArr.optJSONObject(i) ?: continue
                    val id = obj.optString("id").trim()
                    val name = obj.optString("name").trim()
                    if (id.isNotEmpty() && name.isNotEmpty()) {
                        add(
                            CustomColumnDef(
                                id = id,
                                name = name,
                                type = CustomColumnType.fromWire(obj.optString("type", "text")),
                                showOnShelf = obj.optBoolean("showOnShelf", true),
                                createdAt = obj.optLong("createdAt", 0L).coerceAtLeast(0L),
                                uid = obj.optString("uid", "").trim(),
                                renamedAt = obj.optLong("renamedAt", 0L).coerceAtLeast(0L),
                            ),
                        )
                    }
                }
            }
        }
        val valuesObj = json.optJSONObject("values")
        val values = buildMap<String, Map<String, String>> {
            if (valuesObj != null) {
                val keys = valuesObj.keys()
                while (keys.hasNext()) {
                    val bookId = keys.next()
                    val rowObj = valuesObj.optJSONObject(bookId) ?: continue
                    val row = buildMap<String, String> {
                        val rowKeys = rowObj.keys()
                        while (rowKeys.hasNext()) {
                            val colId = rowKeys.next()
                            val v = rowObj.optString(colId).trim()
                            if (v.isNotEmpty()) put(colId, v)
                        }
                    }
                    if (row.isNotEmpty()) put(bookId, row)
                }
            }
        }
        val updatedObj = json.optJSONObject("updated")
        val updated = buildMap<String, Map<String, Long>> {
            if (updatedObj != null) {
                val keys = updatedObj.keys()
                while (keys.hasNext()) {
                    val bookId = keys.next()
                    val rowObj = updatedObj.optJSONObject(bookId) ?: continue
                    val row = buildMap<String, Long> {
                        val rowKeys = rowObj.keys()
                        while (rowKeys.hasNext()) {
                            val colId = rowKeys.next()
                            val ts = rowObj.optLong(colId, 0L)
                            if (ts > 0L) put(colId, ts)
                        }
                    }
                    if (row.isNotEmpty()) put(bookId, row)
                }
            }
        }
        val deletedObj = json.optJSONObject("deletedColumns")
        val deletedColumns = buildMap<String, Long> {
            if (deletedObj != null) {
                val keys = deletedObj.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    val ts = deletedObj.optLong(k, 0L)
                    if (k.isNotBlank() && ts > 0L) put(k, ts)
                }
            }
        }
        return CustomColumnsState(columns, values, updated, deletedColumns)
    }

    fun exportReadingPlanSyncJson(settingsUpdatedAt: Long, bookLangById: Map<String, String>): JSONObject {
        val p = loadReadingPathPlan()
        val nowMs = System.currentTimeMillis().coerceAtLeast(1L)
        val storedExcluded = runCatching { JSONObject(prefs.getString("reading_plan_excluded_marks", "{}") ?: "{}") }
            .getOrDefault(JSONObject())
        val excluded = JSONObject()
        val excludedByLang = JSONObject()
        val allActiveIds = hashSetOf<String>()
        for ((lang, set) in p.excludedByLang) {
            val langObj = JSONObject()
            val storedLang = storedExcluded.optJSONObject(lang) ?: JSONObject()
            for (bid in set) {
                if (bid.length != 64) continue
                allActiveIds.add(bid)
                val prev = storedLang.optJSONObject(bid)
                val at = if (prev != null && prev.optBoolean("value", false)) {
                    prev.optLong("at", nowMs).coerceAtLeast(1L)
                } else {
                    nowMs
                }
                val mark = JSONObject().put("value", true).put("at", at)
                langObj.put(bid, mark)
                excluded.put(bid, mark)
            }
            // Emit `value: false` tombstones for books previously excluded in this language.
            val prevKeys = storedLang.keys()
            while (prevKeys.hasNext()) {
                val bid = prevKeys.next()
                if (bid.length != 64 || bid in set) continue
                val prev = storedLang.optJSONObject(bid) ?: continue
                val at = if (prev.optBoolean("value", false)) nowMs else prev.optLong("at", nowMs).coerceAtLeast(1L)
                val mark = JSONObject().put("value", false).put("at", at)
                langObj.put(bid, mark)
                if (!excluded.has(bid)) excluded.put(bid, mark)
            }
            if (langObj.length() > 0) {
                excludedByLang.put(lang, langObj)
            }
        }
        prefs.edit { putString("reading_plan_excluded_marks", excludedByLang.toString()) }
        // Places carry the moment the order was set, so an older one never wins.
        var orders = prefs.getString("reading_plan_order_marks", null) ?: "{}"
        for (lang in p.manualOrderByLang.keys + p.orderedByLang.keys) {
            val set = p.orderedByLang[lang] ?: ReadingPathOrder(at = 1)
            orders = syncSetOrderJson(orders, lang,
                SyncedOrder(p.manualOrderByLang[lang].orEmpty(), set.days.toUInt(), set.floor.toUByte(), set.at.toULong()), bookLangById)
        }
        prefs.edit { putString("reading_plan_order_marks", orders) }
        val orderMarks = JSONObject(orders)
        return JSONObject()
            .put("mode", if (p.studyBeforeBook) "study" else "read")
            .put("objective", if (p.optimizeTotal) "total" else "peak")
            .put("fixed_books", if (p.useFixedWords) 1 else 0)
            .put("target_pct_tenths", (p.targetPercent * 10f).toInt().coerceIn(0, 1000))
            .put("learn_words", p.fixedWordsCount)
            .put("incidental", p.incidentalLearning)
            .put("lookahead", (p.lookahead * 10f).toInt().coerceIn(0, 500))
            .put("read_percent", p.retentionPercent)
            .put("read_min_count", p.minMeetings)
            .put("keep_series", p.keepSeries)
            .put("duchinese_out", p.duchineseOut != "nothing")
            .put("duchinese_out_mode", p.duchineseOut)
            .put("exact", true)
            .apply {
                if (settingsUpdatedAt > 0L) put("settings_updated_at", settingsUpdatedAt)
                if (excluded.length() > 0) put("excluded", excluded)
                if (excludedByLang.length() > 0) put("excluded_by_lang", excludedByLang)
                for (k in listOf("manual_order", "reinforce")) orderMarks.optJSONObject(k)?.let { put(k, it) }
            }
    }

    fun mergeReadingPlanSyncJson(
        incoming: JSONObject,
        localUpdatedAt: Long,
        bookLangById: Map<String, String>,
    ): Boolean = synchronized(lock) {
        val localJson = exportReadingPlanSyncJson(localUpdatedAt, bookLangById)
        val res = syncMergeReadingPlanJson(localJson.toString(), incoming.toString())
        val merged = JSONObject(res.json)
        val cur = loadReadingPathPlan()
        // Also without news: books can have arrived after their places did.
        val orders = JSONObject().apply {
            for (k in listOf("manual_order", "reinforce")) merged.optJSONObject(k)?.let { put(k, it) }
        }.toString()
        prefs.edit { putString("reading_plan_order_marks", orders) }
        var ordered = cur
        for (lang in bookLangById.values.toSet()) syncOrderOf(orders, lang, bookLangById)?.let {
            ordered = ordered.withOrder(lang, it.books, ReadingPathOrder(it.days.toInt(), it.floor.toInt(), it.at.toLong()))
        }
        if (!res.changed && ordered == cur) return false
        val mode = merged.optString("mode", "")
        val obj = merged.optString("objective", "")
        val nextExcluded = cur.excludedByLang.mapValues { it.value.toMutableSet() }.toMutableMap()
        val excludedByLangObj = merged.optJSONObject("excluded_by_lang")
        if (excludedByLangObj != null && excludedByLangObj.length() > 0) {
            val langKeys = excludedByLangObj.keys()
            while (langKeys.hasNext()) {
                val lang = langKeys.next()
                val booksObj = excludedByLangObj.optJSONObject(lang) ?: continue
                val bKeys = booksObj.keys()
                while (bKeys.hasNext()) {
                    val bid = bKeys.next()
                    val mark = booksObj.optJSONObject(bid) ?: continue
                    if (mark.optBoolean("value", false)) {
                        nextExcluded.getOrPut(lang) { linkedSetOf() }.add(bid)
                    } else {
                        nextExcluded[lang]?.remove(bid)
                    }
                }
            }
            prefs.edit { putString("reading_plan_excluded_marks", excludedByLangObj.toString()) }
        } else {
            val excludedObj = merged.optJSONObject("excluded")
            if (excludedObj != null) {
                val keys = excludedObj.keys()
                while (keys.hasNext()) {
                    val bid = keys.next()
                    val mark = excludedObj.optJSONObject(bid) ?: continue
                    val targetLang = bookLangById[bid] ?: "zh"
                    if (mark.optBoolean("value", false)) {
                        nextExcluded.getOrPut(targetLang) { linkedSetOf() }.add(bid)
                    } else {
                        nextExcluded.values.forEach { it.remove(bid) }
                    }
                }
            }
        }
        val exact = merged.optBoolean("exact", false)
        val rawLookahead = merged.optInt("lookahead", -1)
        val mergedLookahead = when {
            rawLookahead < 0 -> cur.lookahead
            !exact && rawLookahead <= 5 -> rawLookahead.toFloat()
            else -> (rawLookahead / 10f).coerceIn(0f, 5f)
        }
        val modeWire = merged.optString("duchinese_out_mode", "").trim().lowercase()
        val mergedDuchineseOut = when {
            modeWire in setOf("nothing", "articles", "courses", "all") -> modeWire
            merged.has("duchinese_out") -> {
                if (merged.optBoolean("duchinese_out", false)) {
                    cur.duchineseOut.takeIf { it != "nothing" } ?: "articles"
                } else {
                    "nothing"
                }
            }
            else -> cur.duchineseOut
        }
        val nextTargetPct = if (exact || merged.optInt("target_pct_tenths", 0) > 0) {
            merged.optInt("target_pct_tenths", (cur.targetPercent * 10f).toInt()).coerceIn(0, 1000) / 10f
        } else cur.targetPercent
        val nextFixedWords = if (exact || merged.optInt("learn_words", 0) > 0) {
            merged.optInt("learn_words", cur.fixedWordsCount).coerceAtLeast(0)
        } else cur.fixedWordsCount
        val next = cur.copy(
            studyBeforeBook = if (mode.isNotEmpty()) mode == "study" else cur.studyBeforeBook,
            optimizeTotal = if (obj.isNotEmpty()) (obj == "total" || obj == "average") else cur.optimizeTotal,
            useFixedWords = merged.optInt("fixed_books", if (cur.useFixedWords) 1 else 0) != 0,
            targetPercent = nextTargetPct,
            fixedWordsCount = nextFixedWords,
            incidentalLearning = merged.optBoolean("incidental", cur.incidentalLearning),
            lookahead = mergedLookahead,
            retentionPercent = merged.optInt("read_percent", cur.retentionPercent).coerceIn(1, 100),
            minMeetings = merged.optInt("read_min_count", cur.minMeetings).coerceIn(1, 999),
            keepSeries = merged.optBoolean("keep_series", cur.keepSeries),
            duchineseOut = mergedDuchineseOut,
            excludedByLang = nextExcluded.mapValues { it.value.toSet() },
            manualOrderByLang = ordered.manualOrderByLang,
            orderedByLang = ordered.orderedByLang,
        )
        saveReadingPathPlan(next)
        true
    }

    fun exportAnalysisOverridesSyncJson(): JSONObject? = synchronized(lock) {
        val all = readAnalysisOverrides()
        if (all.isEmpty()) return null
        val booksObj = JSONObject()
        all.forEach { (bookId, record) ->
            val ov = record.value
            if (bookId.length == 64) {
                booksObj.put(
                    bookId,
                    JSONObject().apply {
                        ov.languageOverride?.let { put("language", it) }
                        ov.segmenterOverride?.let { put("segmenter", it) }
                        ov.encodingOverride?.let { put("encoding", it) }
                        if (ov.excludedSections.isNotEmpty()) put("excluded_sections", JSONArray(ov.excludedSections))
                        put("updated_at", record.at)
                    },
                )
            }
        }
        if (booksObj.length() == 0) return null
        return JSONObject().put("books", booksObj)
    }

    fun mergeAnalysisOverridesSyncJson(incoming: JSONObject): Map<String, BookAnalysisOverrides>? = synchronized(lock) {
        val localJson = exportAnalysisOverridesSyncJson() ?: JSONObject()
        val res = syncMergeAnalysisOverridesJson(localJson.toString(), incoming.toString())
        if (!res.changed) return null
        val merged = JSONObject(res.json)
        val booksObj = merged.optJSONObject("books") ?: return null
        val next = readAnalysisOverrides()
        val keys = booksObj.keys()
        while (keys.hasNext()) {
            val bid = keys.next()
            val o = booksObj.optJSONObject(bid) ?: continue
            val lang = o.optString("language", "").trim().ifEmpty { null }
            val seg = o.optString("segmenter", "").trim().ifEmpty { null }
            val enc = o.optString("encoding", "").trim().ifEmpty { null }
            val exclArr = o.optJSONArray("excluded_sections")
            val excl = if (exclArr != null) List(exclArr.length()) { exclArr.optInt(it) }.distinct().sorted() else emptyList()
            val item = BookAnalysisOverrides(lang, seg, excl, enc)
            next[bid] = DatedOverride(item, o.optLong("updated_at", 0L))
        }
        persistBookAnalysisOverrides(next)
        next.activeOverrides()
    }

    private fun serializeReadingPathPlan(p: ReadingPathPlanPrefs): JSONObject = JSONObject()
        .put("study_before_book", p.studyBeforeBook)
        .put("use_fixed_words", p.useFixedWords)
        .put("fixed_words_count", p.fixedWordsCount)
        .put("target_percent", p.targetPercent.toDouble())
        .put("optimize_total", p.optimizeTotal)
        .put("lookahead", p.lookahead.toDouble())
        .put("incidental_learning", p.incidentalLearning)
        .put("keep_series", p.keepSeries)
        .put("min_meetings", p.minMeetings)
        .put("retention_percent", p.retentionPercent)
        .put("excluded_zh", JSONArray(p.excludedByLang["zh"].orEmpty().toList()))
        .put("excluded_ko", JSONArray(p.excludedByLang["ko"].orEmpty().toList()))
        .put("excluded_ja", JSONArray(p.excludedByLang["ja"].orEmpty().toList()))
        .put("manual_order_zh", JSONArray(p.manualOrderByLang["zh"].orEmpty()))
        .put("manual_order_ko", JSONArray(p.manualOrderByLang["ko"].orEmpty()))
        .put("manual_order_ja", JSONArray(p.manualOrderByLang["ja"].orEmpty()))
        .put("excluded_by_lang", JSONObject().apply {
            p.excludedByLang.forEach { (k, v) -> if (v.isNotEmpty()) put(k, JSONArray(v.toList())) }
        })
        .put("manual_order_by_lang", JSONObject().apply {
            p.manualOrderByLang.forEach { (k, v) -> if (v.isNotEmpty()) put(k, JSONArray(v)) }
        })
        .put("ordered", JSONObject().apply {
            p.orderedByLang.forEach { (k, v) -> put(k, JSONObject().put("days", v.days).put("floor", v.floor).put("at", v.at)) }
        })
        .put("duchinese_out", p.duchineseOut)

    private fun parseReadingPathPlan(
        obj: JSONObject,
        defaultMin: Int,
        defaultPct: Int,
    ): ReadingPathPlanPrefs {
        fun strList(arr: JSONArray?): List<String> {
            if (arr == null) return emptyList()
            return List(arr.length()) { arr.optString(it) }.filter { it.isNotBlank() }
        }
        val excludedByLang = LinkedHashMap<String, Set<String>>()
        for (code in listOf("zh", "ko", "ja")) {
            val s = strList(obj.optJSONArray("excluded_$code")).toSet()
            if (s.isNotEmpty()) excludedByLang[code] = s
        }
        obj.optJSONObject("excluded_by_lang")?.let { map ->
            map.keys().forEach { k ->
                val s = strList(map.optJSONArray(k)).toSet()
                if (s.isNotEmpty()) excludedByLang[k] = s
            }
        }
        val manualOrderByLang = LinkedHashMap<String, List<String>>()
        for (code in listOf("zh", "ko", "ja")) {
            val l = strList(obj.optJSONArray("manual_order_$code"))
            if (l.isNotEmpty()) manualOrderByLang[code] = l
        }
        obj.optJSONObject("manual_order_by_lang")?.let { map ->
            map.keys().forEach { k ->
                val l = strList(map.optJSONArray(k))
                if (l.isNotEmpty()) manualOrderByLang[k] = l
            }
        }
        val orderedByLang = LinkedHashMap<String, ReadingPathOrder>()
        obj.optJSONObject("ordered")?.let { map ->
            map.keys().forEach { k ->
                map.optJSONObject(k)?.let { orderedByLang[k] = ReadingPathOrder(it.optInt("days"), it.optInt("floor"), it.optLong("at")) }
            }
        }
        return ReadingPathPlanPrefs(
            studyBeforeBook = obj.optBoolean("study_before_book", false),
            useFixedWords = obj.optBoolean("use_fixed_words", false),
            fixedWordsCount = obj.optInt("fixed_words_count", 250).coerceIn(10, 5000),
            targetPercent = obj.optDouble("target_percent", 95.0).toFloat().coerceIn(50f, 100f),
            optimizeTotal = obj.optBoolean("optimize_total", false),
            lookahead = obj.optDouble("lookahead", 2.0).toFloat().coerceIn(0f, 10f),
            incidentalLearning = obj.optBoolean("incidental_learning", false),
            keepSeries = obj.optBoolean("keep_series", false),
            minMeetings = obj.optInt("min_meetings", defaultMin).coerceIn(1, 999),
            retentionPercent = obj.optInt("retention_percent", defaultPct).coerceIn(1, 100),
            excludedByLang = excludedByLang,
            manualOrderByLang = manualOrderByLang,
            orderedByLang = orderedByLang,
            duchineseOut = obj.optString("duchinese_out", "articles"),
        )
    }
}

/** When an order was set, and from which recently learned words. Zero days: by hand, or cleared. */
internal data class ReadingPathOrder(val days: Int = 0, val floor: Int = 0, val at: Long = 0)

/** Persistent Reading Path plan settings (`filesDir/library/plan.json`). */
internal data class ReadingPathPlanPrefs(
    val studyBeforeBook: Boolean = false,
    val useFixedWords: Boolean = false,
    val fixedWordsCount: Int = 250,
    val targetPercent: Float = 95f,
    val optimizeTotal: Boolean = false,
    val lookahead: Float = 2.0f,
    val incidentalLearning: Boolean = false,
    val keepSeries: Boolean = false,
    val minMeetings: Int = 10,
    val retentionPercent: Int = 90,
    val excludedByLang: Map<String, Set<String>> = emptyMap(),
    val manualOrderByLang: Map<String, List<String>> = emptyMap(),
    val orderedByLang: Map<String, ReadingPathOrder> = emptyMap(),
    val duchineseOut: String = "articles",
) {
    fun excluded(language: BookLanguage): Set<String> = excludedByLang[language.dictCode].orEmpty()
    fun manualOrder(language: BookLanguage): List<String> = manualOrderByLang[language.dictCode].orEmpty()
    fun withExcluded(language: BookLanguage, next: Set<String>): ReadingPathPlanPrefs =
        copy(excludedByLang = excludedByLang + (language.dictCode to next))
    fun withManualOrder(language: BookLanguage, next: List<String>): ReadingPathPlanPrefs =
        withOrder(language.dictCode, next, ReadingPathOrder(at = System.currentTimeMillis()))
    /** The order in use repeats recently learned words. */
    fun reinforced(language: BookLanguage) = orderedByLang[language.dictCode]?.takeIf { it.days > 0 }
    fun withOrder(lang: String, next: List<String>, set: ReadingPathOrder) = copy(
        manualOrderByLang = if (next.isEmpty()) manualOrderByLang - lang else manualOrderByLang + (lang to next),
        orderedByLang = orderedByLang + (lang to set),
    )
}

internal fun formatCompactCount(count: Long): String = when {
    count >= 1_000_000L -> String.format(java.util.Locale.US, "%.1fM", count / 1_000_000.0)
    count >= 10_000L -> String.format(java.util.Locale.US, "%.1fk", count / 1_000.0)
    else -> java.text.NumberFormat.getIntegerInstance().format(count)
}

internal fun formatReadingDuration(seconds: Int): String = when {
    seconds < 60 -> "${seconds}s"
    seconds < 3600 -> "${seconds / 60}m"
    else -> {
        val hours = seconds / 3600
        val mins = (seconds % 3600) / 60
        if (mins == 0) "${hours}h" else "${hours}h ${mins}m"
    }
}
