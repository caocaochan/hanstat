package io.github.caocaochan.hanstat

import android.content.Context
import androidx.core.content.edit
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
)

internal data class CustomColumnsState(
    val columns: List<CustomColumnDef> = emptyList(),
    /** bookId -> (columnId -> rawValue) */
    val values: Map<String, Map<String, String>> = emptyMap(),
    /** bookId -> (columnId -> Unix milliseconds when that cell was last edited) */
    val updated: Map<String, Map<String, Long>> = emptyMap(),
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

    fun matchesTextQuery(bookId: String, query: String): Boolean {
        if (query.isBlank()) return false
        val bookValues = values[bookId] ?: return false
        return columns.any { col ->
            col.type == CustomColumnType.Text && bookValues[col.id]?.contains(query, ignoreCase = true) == true
        }
    }
}

internal data class ShelfPreferences(
    val sort: ShelfSort = ShelfSort.Recent,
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
        return ShelfPreferences(sort, cols, minCount, percent)
    }

    fun saveSort(sort: ShelfSort) {
        prefs.edit { putString("shelf_sort", sort.name) }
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
        val cur = loadCustomColumns()
        if (cur.columns.any { it.name.equals(clean, ignoreCase = true) }) return cur
        val next = cur.copy(
            columns = cur.columns + CustomColumnDef(
                id = UUID.randomUUID().toString(),
                name = clean,
                type = type,
                showOnShelf = true,
            ),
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

    fun deleteColumn(columnId: String): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val nextValues = cur.values.mapValues { (_, row) -> row - columnId }.filterValues { it.isNotEmpty() }
        val nextUpdated = cur.updated.mapValues { (_, row) -> row - columnId }.filterValues { it.isNotEmpty() }
        val next = cur.copy(
            columns = cur.columns.filterNot { it.id == columnId },
            values = nextValues,
            updated = nextUpdated,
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
        val nextTsRow = if (clean.isEmpty()) {
            existingTsRow - columnId
        } else {
            existingTsRow + (columnId to System.currentTimeMillis())
        }
        val nextUpdated = if (nextTsRow.isEmpty()) cur.updated - bookId else cur.updated + (bookId to nextTsRow)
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
            LanCustomColumnDef(col.id, col.name, kind)
        }
        val values = LinkedHashMap<String, Map<String, String>>()
        val updated = LinkedHashMap<String, Map<String, Long>>()
        for ((bookId, row) in state.values) {
            if (values.size >= MaxLanCustomColumnBooks) break
            if (bookId.length == 64 && bookId.all { it in '0'..'9' || it in 'a'..'f' } && row.isNotEmpty()) {
                values[bookId] = row
                val tsRow = state.updated[bookId]?.filter { (colId, ts) -> colId in row && ts > 0L }
                if (!tsRow.isNullOrEmpty()) updated[bookId] = tsRow
            }
        }
        return LanCustomColumnsSync(defs, values, updated)
    }

    fun mergeSyncedCustomColumns(incoming: LanCustomColumnsSync): CustomColumnsState = synchronized(lock) {
        val cur = loadCustomColumns()
        val cols = cur.columns.toMutableList()
        val idMap = LinkedHashMap<String, String>()
        for (inc in incoming.columns.take(MaxLanCustomColumns)) {
            val cleanName = inc.name.trim()
            if (cleanName.isEmpty()) continue
            val existing = cols.firstOrNull { it.id == inc.id || it.name.equals(cleanName, ignoreCase = true) }
            if (existing != null) {
                idMap[inc.id] = existing.id
            } else if (cols.size < MaxLanCustomColumns) {
                val colType = when (inc.kind.lowercase()) {
                    "bool", "yesno" -> CustomColumnType.YesNo
                    "number" -> CustomColumnType.Number
                    "rating" -> CustomColumnType.Rating
                    "date" -> CustomColumnType.Date
                    else -> CustomColumnType.Text
                }
                val newId = inc.id.takeIf { it.isNotBlank() && cols.none { c -> c.id == it } }
                    ?: UUID.randomUUID().toString()
                cols.add(CustomColumnDef(newId, cleanName, colType, showOnShelf = true))
                idMap[inc.id] = newId
            }
        }
        val nextValues = cur.values.mapValues { it.value.toMutableMap() }.toMutableMap()
        val nextUpdated = cur.updated.mapValues { it.value.toMutableMap() }.toMutableMap()
        for ((bookId, row) in incoming.values) {
            val target = nextValues.getOrPut(bookId) { LinkedHashMap() }
            val targetTs = nextUpdated.getOrPut(bookId) { LinkedHashMap() }
            val incTsRow = incoming.updated[bookId]
            for ((incColId, rawVal) in row) {
                val localColId = idMap[incColId] ?: incColId
                val clean = rawVal.trim()
                if (clean.isEmpty()) continue
                val incTs = incTsRow?.get(incColId) ?: 0L
                val localVal = target[localColId]
                val localTs = targetTs[localColId] ?: 0L
                if (localVal == null) {
                    target[localColId] = clean
                    if (incTs > 0L) targetTs[localColId] = incTs
                } else if (localVal == clean) {
                    if (incTs > localTs) targetTs[localColId] = incTs
                } else if (incTs >= localTs) {
                    // Newer desktop edit wins; on tie (including untimestamped 0 == 0),
                    // desktop wins so both peers converge identically instead of swapping values.
                    target[localColId] = clean
                    if (incTs > 0L) targetTs[localColId] = incTs else targetTs.remove(localColId)
                }
            }
        }
        val next = CustomColumnsState(
            columns = cols,
            values = nextValues.filterValues { it.isNotEmpty() }.mapValues { it.value.toMap() },
            updated = nextUpdated.filterValues { it.isNotEmpty() }.mapValues { it.value.toMap() },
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
        return CustomColumnsState(columns, values, updated)
    }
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
