package io.github.caocaochan.hanstat

import android.util.AtomicFile
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.util.UUID

internal data class ReaderSavedItem(
    val position: ReaderPosition,
    val endOffset: Int = position.offset,
    val passage: String? = null,
    val note: String = "",
    val id: String = UUID.randomUUID().toString(),
    val updatedAt: Long = 0L,
) {
    val label: String get() = if (passage == null) "Bookmark" else "Saved passage"

    fun matchesSelection(location: ReaderPosition, end: Int, text: String): Boolean =
        position == location && endOffset == end && passage == text

    fun matchesItem(other: ReaderSavedItem): Boolean =
        id == other.id || position == other.position && endOffset == other.endOffset && passage == other.passage
}

internal class ReaderSavedItems(
    private val file: AtomicFile,
    private val scope: CoroutineScope,
    private val tombstones: SyncTombstonesStore? = null,
    private val bookDigest: String = "",
) {
    var items by mutableStateOf<List<ReaderSavedItem>?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    val canEdit get() = items != null && !busy

    fun reload() {
        run("Couldn’t load saved items.", { read() })
    }

    fun add(item: ReaderSavedItem, onSuccess: () -> Unit = {}) {
        val nowMs = System.currentTimeMillis()
        val stamped = if (item.updatedAt > 0L) item else item.copy(updatedAt = nowMs)
        edit({ entries -> if (entries.any(stamped::matchesItem)) entries else entries + stamped }, onSuccess)
    }

    fun saveNote(item: ReaderSavedItem, note: String, onSuccess: () -> Unit) {
        val nowMs = System.currentTimeMillis()
        edit({ entries ->
            val existing = entries.firstOrNull(item::matchesItem)
            if (existing == null) entries + item.copy(note = note, updatedAt = nowMs)
            else entries.map { if (it.id == existing.id) it.copy(note = note, updatedAt = nowMs) else it }
        }, onSuccess)
    }

    fun remove(id: String, onSuccess: () -> Unit) {
        edit({ entries ->
            val next = entries.filterNot { it.id == id }
            if (next.size != entries.size && bookDigest.isNotEmpty()) {
                tombstones?.recordSavedItemDeleted(bookDigest, id)
            }
            next
        }, onSuccess)
    }

    private fun edit(transform: (List<ReaderSavedItem>) -> List<ReaderSavedItem>, onSuccess: () -> Unit) {
        if (!canEdit) return
        run("Couldn’t save changes. Try again.", {
            val existing = read()
            val updated = transform(existing)
            if (updated != existing) write(updated)
            updated
        }, onSuccess)
    }

    private fun run(failureText: String, operation: () -> List<ReaderSavedItem>, onSuccess: () -> Unit = {}) {
        if (busy) return
        busy = true
        error = null
        scope.launch {
            try {
                items = withContext(Dispatchers.IO) { fileLock.withLock { operation() } }
            } catch (_: IOException) {
                error = failureText
            } catch (_: JSONException) {
                error = failureText
            } finally {
                busy = false
            }
            if (error == null) onSuccess()
        }
    }

    private fun read(): List<ReaderSavedItem> {
        val bytes = try {
            file.readFully()
        } catch (missing: FileNotFoundException) {
            if (file.baseFile.exists()) throw missing
            return emptyList()
        }
        val document = JSONObject(bytes.toString(Charsets.UTF_8))
        if (document.getInt("version") != 1) throw IOException("Unsupported saved-item format")
        val entries = document.getJSONArray("items")
        return List(entries.length()) { index ->
            val entry = entries.getJSONObject(index)
            val chapter = entry.getInt("chapter")
            val offset = entry.getInt("offset")
            val end = entry.getInt("end")
            if (chapter < 0 || offset < 0 || end < offset) throw IOException("Invalid saved position")
            ReaderSavedItem(
                position = ReaderPosition(chapter, offset),
                endOffset = end,
                passage = if (entry.isNull("passage")) null else entry.getString("passage"),
                note = entry.getString("note"),
                id = entry.getString("id"),
                updatedAt = entry.optLong("updated_at", 0L).coerceAtLeast(0L),
            )
        }
    }

    private fun write(items: List<ReaderSavedItem>) {
        val entries = JSONArray()
        for (item in items) {
            entries.put(JSONObject()
                .put("id", item.id)
                .put("chapter", item.position.chapter)
                .put("offset", item.position.offset)
                .put("end", item.endOffset)
                .put("passage", item.passage ?: JSONObject.NULL)
                .put("note", item.note)
                .apply {
                    if (item.updatedAt > 0L) put("updated_at", item.updatedAt)
                })
        }
        val bytes = JSONObject().put("version", 1).put("items", entries).toString().toByteArray(Charsets.UTF_8)
        val output = file.startWrite()
        try {
            output.write(bytes)
        } catch (failure: IOException) {
            file.failWrite(output)
            throw failure
        }
        file.finishWrite(output)
    }

    internal companion object {
        val fileLock = Mutex()

        private fun savedFile(context: android.content.Context, bookKey: String): AtomicFile =
            AtomicFile(File(context.applicationContext.filesDir, "reader-saved/$bookKey.json"))

        private fun readFrom(file: AtomicFile): List<ReaderSavedItem> {
            val bytes = try {
                file.readFully()
            } catch (missing: FileNotFoundException) {
                if (file.baseFile.exists()) throw missing
                return emptyList()
            }
            val document = JSONObject(bytes.toString(Charsets.UTF_8))
            if (document.getInt("version") != 1) throw IOException("Unsupported saved-item format")
            val entries = document.getJSONArray("items")
            return List(entries.length()) { index ->
                val entry = entries.getJSONObject(index)
                val chapter = entry.getInt("chapter")
                val offset = entry.getInt("offset")
                val end = entry.getInt("end")
                if (chapter < 0 || offset < 0 || end < offset) throw IOException("Invalid saved position")
                ReaderSavedItem(
                    position = ReaderPosition(chapter, offset),
                    endOffset = end,
                    passage = if (entry.isNull("passage")) null else entry.getString("passage"),
                    note = entry.getString("note"),
                    id = entry.getString("id"),
                    updatedAt = entry.optLong("updated_at", 0L).coerceAtLeast(0L),
                )
            }
        }

        private fun writeTo(file: AtomicFile, items: List<ReaderSavedItem>) {
            file.baseFile.parentFile?.mkdirs()
            val entries = JSONArray()
            for (item in items) {
                entries.put(JSONObject()
                    .put("id", item.id)
                    .put("chapter", item.position.chapter)
                    .put("offset", item.position.offset)
                    .put("end", item.endOffset)
                    .put("passage", item.passage ?: JSONObject.NULL)
                    .put("note", item.note)
                    .apply {
                        if (item.updatedAt > 0L) put("updated_at", item.updatedAt)
                    })
            }
            val bytes = JSONObject().put("version", 1).put("items", entries).toString().toByteArray(Charsets.UTF_8)
            val output = file.startWrite()
            try {
                output.write(bytes)
            } catch (failure: IOException) {
                file.failWrite(output)
                throw failure
            }
            file.finishWrite(output)
        }

        suspend fun readBookSavedItems(context: android.content.Context, bookKey: String): List<ReaderSavedItem> =
            withContext(Dispatchers.IO) {
                fileLock.withLock {
                    runCatching { readFrom(savedFile(context, bookKey)) }.getOrDefault(emptyList())
                }
            }

        suspend fun mergeBookSavedItems(
            context: android.content.Context,
            bookKey: String,
            incoming: List<ReaderSavedItem>,
            deleted: Map<String, Long> = emptyMap(),
        ): Boolean = withContext(Dispatchers.IO) {
            if (incoming.isEmpty() && deleted.isEmpty()) return@withContext false
            fileLock.withLock {
                val file = savedFile(context, bookKey)
                val existing = runCatching { readFrom(file) }.getOrDefault(emptyList()).toMutableList()
                var changed = false
                if (deleted.isNotEmpty()) {
                    val before = existing.size
                    existing.removeAll { cur ->
                        val delTs = deleted[cur.id] ?: 0L
                        delTs > 0L && delTs >= cur.updatedAt
                    }
                    if (existing.size != before) changed = true
                }
                for (item in incoming) {
                    val delTs = deleted[item.id] ?: 0L
                    if (delTs > 0L && delTs >= item.updatedAt) continue
                    val idx = existing.indexOfFirst(item::matchesItem)
                    if (idx < 0) {
                        existing.add(item)
                        changed = true
                    } else {
                        val cur = existing[idx]
                        if (item.updatedAt > cur.updatedAt) {
                            if (cur.note != item.note || cur.updatedAt != item.updatedAt) {
                                existing[idx] = cur.copy(note = item.note, updatedAt = item.updatedAt)
                                changed = true
                            }
                        } else if (item.updatedAt == 0L && cur.updatedAt == 0L &&
                            cur.note.isBlank() && item.note.isNotBlank()
                        ) {
                            existing[idx] = cur.copy(note = item.note)
                            changed = true
                        }
                    }
                }
                if (changed) writeTo(file, existing)
                changed
            }
        }

        suspend fun pruneDeletedBookSavedItems(
            context: android.content.Context,
            bookKey: String,
            deleted: Map<String, Long>,
        ): Boolean = mergeBookSavedItems(context, bookKey, emptyList(), deleted)
    }
}

@Composable
internal fun rememberReaderSavedItems(bookId: String): ReaderSavedItems {
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    val saved = remember(context, bookId, scope) {
        ReaderSavedItems(
            file = AtomicFile(File(context.filesDir, "reader-saved/$bookId.json")),
            scope = scope,
            tombstones = SyncTombstonesStore(context),
            bookDigest = bookId.substringBefore('/'),
        )
    }
    LaunchedEffect(saved) { saved.reload() }
    return saved
}

@Composable
internal fun ReaderSavedItemsStatus(saved: ReaderSavedItems) {
    val p = LocalYedu.current
    val error = saved.error
    if (error != null) {
        Text(error, color = p.red)
        if (saved.items == null) TextButton(onClick = saved::reload) { Text("Retry") }
    } else if (saved.items == null) {
        Text("Loading saved items…", color = p.muted)
    }
}

@Composable
internal fun ReaderSavedItemsList(
    book: LibraryBook,
    saved: ReaderSavedItems,
    query: String,
    onQuery: (String) -> Unit,
    onOpen: (ReaderSavedItem) -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Saved passages and bookmarks")
    ReaderSavedItemsStatus(saved)
    val items = saved.items ?: return
    if (items.isEmpty()) {
        Text("No saved items in this book yet", color = p.muted)
        return
    }
    OutlinedTextField(
        query, onQuery, Modifier.fillMaxWidth(), singleLine = true,
        label = { Text("Search saved items") },
        trailingIcon = if (query.isNotEmpty()) {
            { GlyphButton(Glyph.Close, "Clear search") { onQuery("") } }
        } else null,
    )
    val term = query.trim()
    val matching = items.asReversed().filter { item ->
        val chapter = book.chapters.getOrNull(item.position.chapter)?.title.orEmpty()
        (item.passage ?: item.label).contains(term, ignoreCase = true) ||
            chapter.contains(term, ignoreCase = true) || item.note.contains(term, ignoreCase = true)
    }
    if (matching.isEmpty()) Text("No matching saved items", color = p.muted)
    val eink = LocalEInkSettings.current
    val pageSize = if (BuildConfig.EREADER_BUILD) 12 else 8
    val totalPages = if (eink.paginatedLists && matching.size > pageSize) {
        (matching.size + pageSize - 1) / pageSize
    } else {
        1
    }
    var savedPage by androidx.compose.runtime.saveable.rememberSaveable(book.id, term) {
        androidx.compose.runtime.mutableIntStateOf(0)
    }
    val safePage = savedPage.coerceIn(0, (totalPages - 1).coerceAtLeast(0))
    val displayed = if (totalPages > 1) matching.drop(safePage * pageSize).take(pageSize) else matching
    if (totalPages > 1) {
        EInkPagerBar(
            pageIndex = safePage,
            pageCount = totalPages,
            totalItems = matching.size,
            itemLabel = "saved",
            onPage = { savedPage = it },
        )
    }
    displayed.forEach { item ->
        val chapter = book.chapters.getOrNull(item.position.chapter)?.title.orEmpty()
        val preview = item.passage?.replace('\n', ' ') ?: item.label
        val detail = if (item.note.isBlank()) chapter else "$chapter · ${item.note.take(90)}"
        ActionRow(if (preview.length > 120) preview.take(119) + "…" else preview, detail, Glyph.Bookmark) {
            onOpen(item)
        }
    }
    if (totalPages > 1) {
        EInkPagerBar(
            pageIndex = safePage,
            pageCount = totalPages,
            totalItems = matching.size,
            itemLabel = "saved",
            onPage = { savedPage = it },
        )
    }
}
