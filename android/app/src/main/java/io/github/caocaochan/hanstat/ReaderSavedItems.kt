package io.github.caocaochan.hanstat

import android.util.AtomicFile
import io.github.caocaochan.hanstat.readerbridge.syncMergeSavedItemsJson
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
import androidx.compose.runtime.rememberUpdatedState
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
    private val onChanged: () -> Unit = {},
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
        if (!canEdit) return
        run("Couldn’t save changes. Try again.", {
            val existing = read()
            val removed = existing.firstOrNull { it.id == id }
            val updated = existing.filterNot { it.id == id }
            if (updated != existing) {
                write(updated)
                if (removed != null && bookDigest.isNotEmpty()) {
                    tombstones?.recordSavedItemDeletedItem(
                        bookDigest,
                        LanSavedItem(
                            id = removed.id,
                            spine = removed.position.chapter,
                            start = removed.position.offset,
                            end = removed.endOffset,
                            passage = removed.passage,
                            note = removed.note,
                            updatedAt = removed.updatedAt,
                        ),
                    )
                }
                onChanged()
            }
            updated
        }, onSuccess)
    }

    private fun edit(transform: (List<ReaderSavedItem>) -> List<ReaderSavedItem>, onSuccess: () -> Unit) {
        if (!canEdit) return
        run("Couldn’t save changes. Try again.", {
            val existing = read()
            val updated = transform(existing)
            if (updated != existing) {
                write(updated)
                onChanged()
            }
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

    private fun read(): List<ReaderSavedItem> = readFrom(file)

    private fun write(items: List<ReaderSavedItem>) = writeTo(file, items)

    internal companion object {
        val fileLock = Mutex()

        fun savedFile(context: android.content.Context, bookKey: String): AtomicFile =
            if (bookKey.startsWith("quick-")) AtomicFile(File(context.cacheDir, "quick-read/$bookKey.json"))
            else AtomicFile(File(context.applicationContext.filesDir, "reader-saved/$bookKey.json"))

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

        /** The saved items by book key, and how many books' files could not be read. */
        suspend fun readAll(
            context: android.content.Context,
            bookKeys: List<String>,
        ): Pair<Map<String, List<ReaderSavedItem>>, Int> = withContext(Dispatchers.IO) {
            fileLock.withLock {
                var failed = 0
                val found = HashMap<String, List<ReaderSavedItem>>()
                for (key in bookKeys) {
                    try {
                        readFrom(savedFile(context, key)).let { if (it.isNotEmpty()) found[key] = it }
                    } catch (_: IOException) {
                        failed++
                    } catch (_: JSONException) {
                        failed++
                    }
                }
                found to failed
            }
        }

        /** Writes the note of one saved item. False when the item is gone. */
        suspend fun setNote(context: android.content.Context, bookKey: String, id: String, note: String): Boolean =
            withContext(Dispatchers.IO) {
                fileLock.withLock {
                    val file = savedFile(context, bookKey)
                    val items = readFrom(file)
                    val old = items.firstOrNull { it.id == id } ?: return@withLock false
                    if (old.note != note) {
                        val now = System.currentTimeMillis()
                        writeTo(file, items.map { if (it.id == id) it.copy(note = note, updatedAt = now) else it })
                    }
                    true
                }
            }

        /** Removes one saved item and records its sync tombstone. False when already gone. */
        suspend fun remove(context: android.content.Context, bookKey: String, id: String): Boolean =
            withContext(Dispatchers.IO) {
                fileLock.withLock {
                    val file = savedFile(context, bookKey)
                    val items = readFrom(file)
                    val removed = items.firstOrNull { it.id == id } ?: return@withLock false
                    val next = items.filterNot { it.id == id }
                    writeTo(file, next)
                    val bookDigest = bookKey.substringBefore('/')
                    if (!bookKey.startsWith("quick-") && bookDigest.isNotEmpty()) {
                        SyncTombstonesStore(context).recordSavedItemDeletedItem(
                            bookDigest,
                            LanSavedItem(
                                id = removed.id,
                                spine = removed.position.chapter,
                                start = removed.position.offset,
                                end = removed.endOffset,
                                passage = removed.passage,
                                note = removed.note,
                                updatedAt = removed.updatedAt,
                            ),
                        )
                    }
                    true
                }
            }

        /** Takes the saved items of a replaced book over to its new file. [move] gives each its new place. */
        suspend fun moveBook(
            context: android.content.Context,
            oldKey: String,
            newKey: String,
            move: (List<ReaderSavedItem>) -> List<ReaderSavedItem>,
        ) {
            if (oldKey == newKey) return
            withContext(Dispatchers.IO) {
                fileLock.withLock {
                    val from = savedFile(context, oldKey)
                    val moved = move(readFrom(from))
                    if (moved.isNotEmpty()) {
                        val to = savedFile(context, newKey)
                        val there = readFrom(to)
                        writeTo(to, there + moved.filterNot { item -> there.any(item::matchesItem) })
                    }
                    from.delete()
                    // Holds the notes of its other encodings, if there are any.
                    from.baseFile.parentFile?.delete()
                }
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
                val existing = runCatching { readFrom(file) }.getOrDefault(emptyList())
                fun toWire(items: List<ReaderSavedItem>) = JSONArray(
                    items.map {
                        LanSavedItem(
                            id = it.id,
                            spine = it.position.chapter,
                            start = it.position.offset,
                            end = it.endOffset,
                            passage = it.passage,
                            note = it.note,
                            updatedAt = it.updatedAt,
                        ).json()
                    },
                ).toString()
                val deletedJson = if (deleted.isEmpty()) {
                    null
                } else {
                    JSONObject().apply { deleted.forEach { (k, v) -> put(k, v) } }.toString()
                }
                val res = syncMergeSavedItemsJson(toWire(existing), toWire(incoming), deletedJson)
                if (res.changed) {
                    val merged = JSONArray(res.json).readSavedItems().map {
                        ReaderSavedItem(
                            position = ReaderPosition(it.spine, it.start),
                            endOffset = it.end,
                            passage = it.passage,
                            note = it.note,
                            id = it.id,
                            updatedAt = it.updatedAt,
                        )
                    }
                    writeTo(file, merged)
                }
                res.changed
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
internal fun rememberReaderSavedItems(bookId: String, onChanged: () -> Unit): ReaderSavedItems {
    val changed by rememberUpdatedState(onChanged)
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    val saved = remember(context, bookId, scope) {
        ReaderSavedItems(
            file = ReaderSavedItems.savedFile(context, bookId),
            scope = scope,
            tombstones = if (bookId.startsWith("quick-")) null else SyncTombstonesStore(context),
            bookDigest = bookId.substringBefore('/'),
            onChanged = { scope.launch { changed() } },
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
        leadingIcon = { Symbol(Glyph.Find, p.muted, 18) },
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
    val pageSize = 8
    val totalPages = if (!BuildConfig.EREADER_BUILD && eink.paginatedLists && matching.size > pageSize) {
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
        val glyph = if (item.passage == null) Glyph.Bookmark else Glyph.SavePassage
        ActionRow(if (preview.length > 120) preview.take(119) + "…" else preview, detail, glyph) {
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
