package io.github.caocaochan.hanstat

import android.content.Context
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.syncMergeCustomColumnsJson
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
) {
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
        val minCount = prefs.getInt("read_min_count", 10).coerceIn(1, 50)
        val percent = prefs.getInt("read_percent", 90).coerceIn(10, 100)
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
            putInt("read_min_count", minCount.coerceIn(1, 50))
            putInt("read_percent", percent.coerceIn(10, 100))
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

    private val planFile = File(dir, "plan.json")
    private val overridesFile = File(dir, "analysis_overrides.json")

    fun loadAllBookAnalysisOverrides(): Map<String, BookAnalysisOverrides> = synchronized(lock) {
        if (!overridesFile.isFile) return emptyMap()
        val raw = runCatching { overridesFile.readText(Charsets.UTF_8) }.getOrNull() ?: return emptyMap()
        val json = runCatching { JSONObject(raw) }.getOrNull() ?: return emptyMap()
        val out = LinkedHashMap<String, BookAnalysisOverrides>()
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
            if (!item.isEmpty) out[bookId] = item
        }
        out
    }

    fun loadBookAnalysisOverrides(bookId: String): BookAnalysisOverrides =
        loadAllBookAnalysisOverrides()[bookId] ?: BookAnalysisOverrides()

    fun saveBookAnalysisOverrides(bookId: String, overrides: BookAnalysisOverrides): Map<String, BookAnalysisOverrides> =
        synchronized(lock) {
            val cur = loadAllBookAnalysisOverrides().toMutableMap()
            if (overrides.isEmpty) cur.remove(bookId) else cur[bookId] = overrides
            persistBookAnalysisOverrides(cur)
            cur
        }

    fun rekeyBookAnalysisOverrides(oldId: String, newId: String): Map<String, BookAnalysisOverrides> =
        synchronized(lock) {
            val cur = loadAllBookAnalysisOverrides().toMutableMap()
            val existing = cur.remove(oldId) ?: return cur
            cur[newId] = existing
            persistBookAnalysisOverrides(cur)
            cur
        }

    private fun persistBookAnalysisOverrides(map: Map<String, BookAnalysisOverrides>) {
        dir.mkdirs()
        val root = JSONObject()
        map.forEach { (bookId, item) ->
            val obj = JSONObject()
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

    fun loadCustomColumns(): CustomColumnsState = synchronized(lock) {
        if (!columnsFile.isFile) return CustomColumnsState()
        val raw = runCatching { columnsFile.readText(Charsets.UTF_8) }.getOrNull() ?: return CustomColumnsState()
        return runCatching { parseCustomColumns(JSONObject(raw)) }.getOrDefault(CustomColumnsState())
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
        val next = cur.copy(
            columns = cur.columns + CustomColumnDef(
                id = UUID.randomUUID().toString(),
                name = clean,
                type = type,
                showOnShelf = true,
                createdAt = createdAt,
            ),
            deletedColumns = cur.deletedColumns - key,
        )
        saveCustomColumns(next)
        next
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
        val next = cur.copy(
            columns = cur.columns.map { if (it.id == columnId) it.copy(name = clean) else it },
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
            val delTs = maxOf(System.currentTimeMillis(), removed.createdAt + 1L)
            cur.deletedColumns + (key to maxOf(cur.deletedColumns[key] ?: 0L, delTs))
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
            deletedColumns = cur.deletedColumns - snapshot.column.canonicalKey(),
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
        val row = cur.values[oldId] ?: return cur
        val tsRow = cur.updated[oldId]
        val nextUpdated = if (tsRow != null) cur.updated - oldId + (newId to tsRow) else cur.updated - oldId
        val next = cur.copy(
            values = cur.values - oldId + (newId to row),
            updated = nextUpdated,
        )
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
            LanCustomColumnDef(col.id, col.name, kind, col.createdAt)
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
                LanCustomColumnDef(col.id, col.name, kind, col.createdAt)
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
        return ReadingPathPlanPrefs(
            studyBeforeBook = obj.optBoolean("study_before_book", false),
            useFixedWords = obj.optBoolean("use_fixed_words", false),
            fixedWordsCount = obj.optInt("fixed_words_count", 250).coerceIn(10, 5000),
            targetPercent = obj.optDouble("target_percent", 95.0).toFloat().coerceIn(50f, 100f),
            optimizeTotal = obj.optBoolean("optimize_total", false),
            lookahead = obj.optDouble("lookahead", 2.0).toFloat().coerceIn(0f, 10f),
            incidentalLearning = obj.optBoolean("incidental_learning", false),
            keepSeries = obj.optBoolean("keep_series", false),
            minMeetings = obj.optInt("min_meetings", defaultMin).coerceIn(1, 50),
            retentionPercent = obj.optInt("retention_percent", defaultPct).coerceIn(10, 100),
            excludedByLang = excludedByLang,
            manualOrderByLang = manualOrderByLang,
            duchineseOut = obj.optString("duchinese_out", "articles"),
        )
    }
}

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
    val duchineseOut: String = "articles",
) {
    fun excluded(language: BookLanguage): Set<String> = excludedByLang[language.dictCode].orEmpty()
    fun manualOrder(language: BookLanguage): List<String> = manualOrderByLang[language.dictCode].orEmpty()
    fun withExcluded(language: BookLanguage, next: Set<String>): ReadingPathPlanPrefs =
        copy(excludedByLang = excludedByLang + (language.dictCode to next))
    fun withManualOrder(language: BookLanguage, next: List<String>): ReadingPathPlanPrefs =
        copy(manualOrderByLang = manualOrderByLang + (language.dictCode to next))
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
