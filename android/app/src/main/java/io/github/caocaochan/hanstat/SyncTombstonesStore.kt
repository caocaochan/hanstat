package io.github.caocaochan.hanstat

import android.content.Context
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

internal data class LocalSyncTombstones(
    val synced: LanSyncTombstones = LanSyncTombstones(),
    /** Book SHA-256 IDs removed "from this device only" (never auto-re-downloaded, never synced). */
    val ignoredBooks: Set<String> = emptySet(),
    /** Book SHA-256 ID -> Unix ms when imported/re-imported (or peer's added_at on sync import). */
    val bookAddedAt: Map<String, Long> = emptyMap(),
) {
    fun addedAt(bookId: String): Long = bookAddedAt[bookId] ?: 0L

    fun isAutoDownloadSuppressed(bookId: String, remoteAddedAt: Long): Boolean =
        bookId in ignoredBooks || synced.isBookDeleted(bookId, remoteAddedAt)

    fun shouldDeleteLocalBook(bookId: String): Boolean =
        synced.isBookDeleted(bookId, addedAt(bookId))
}

internal data class TombstoneMergeResult(
    val previous: LocalSyncTombstones,
    val merged: LocalSyncTombstones,
    val changed: Boolean,
)

/**
 * Persistent cross-device sync tombstones, local-only ignore list, and book import timestamps
 * (`<filesDir>/sync-tombstones.json`), mirroring desktop `android_lan_core::tombstones`.
 */
internal class SyncTombstonesStore(context: Context) {
    private val file = File(context.applicationContext.filesDir, "sync-tombstones.json")

    fun load(): LocalSyncTombstones = synchronized(storeLock) {
        loadUnlocked()
    }

    fun recordBookDeletedAll(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        synchronized(storeLock) {
            if (!isBookDigest(bookId) || nowMs <= 0L) return loadUnlocked()
            val cur = loadUnlocked()
            val prevAdded = cur.bookAddedAt[bookId] ?: 0L
            val eff = maxOf(nowMs, prevAdded + 1L)
            val nextDel = cur.synced.deletedBooks.toMutableMap()
            nextDel[bookId] = maxOf(nextDel[bookId] ?: 0L, eff)
            val next = cur.copy(
                synced = cur.synced.copy(deletedBooks = nextDel),
                ignoredBooks = cur.ignoredBooks - bookId,
                bookAddedAt = cur.bookAddedAt - bookId,
            )
            saveUnlocked(next)
            next
        }

    fun recordBookDeletedLocal(bookId: String): LocalSyncTombstones = synchronized(storeLock) {
        if (!isBookDigest(bookId)) return loadUnlocked()
        val cur = loadUnlocked()
        if (bookId in cur.ignoredBooks) return cur
        val next = cur.copy(ignoredBooks = cur.ignoredBooks + bookId)
        saveUnlocked(next)
        next
    }

    fun recordBookAddedManual(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        synchronized(storeLock) {
            if (!isBookDigest(bookId)) return loadUnlocked()
            val cur = loadUnlocked()
            val prevDel = cur.synced.deletedBooks[bookId] ?: 0L
            val eff = maxOf(nowMs, prevDel + 1L)
            val nextAdded = cur.bookAddedAt.toMutableMap()
            nextAdded[bookId] = maxOf(nextAdded[bookId] ?: 0L, eff)
            val next = cur.copy(
                ignoredBooks = cur.ignoredBooks - bookId,
                bookAddedAt = nextAdded,
            )
            saveUnlocked(next)
            next
        }

    fun recordBookSyncedImport(bookId: String, peerAddedAt: Long): LocalSyncTombstones =
        synchronized(storeLock) {
            if (!isBookDigest(bookId)) return loadUnlocked()
            val cur = loadUnlocked()
            val nextAdded = cur.bookAddedAt.toMutableMap()
            if (peerAddedAt > 0L) {
                nextAdded[bookId] = maxOf(nextAdded[bookId] ?: 0L, peerAddedAt)
            }
            val next = cur.copy(
                ignoredBooks = cur.ignoredBooks - bookId,
                bookAddedAt = nextAdded,
            )
            if (next != cur) saveUnlocked(next)
            next
        }

    fun recordBookReset(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        synchronized(storeLock) {
            if (!isBookDigest(bookId) || nowMs <= 0L) return loadUnlocked()
            val cur = loadUnlocked()
            val nextResets = cur.synced.bookResets.toMutableMap()
            nextResets[bookId] = maxOf(nextResets[bookId] ?: 0L, nowMs)
            val next = cur.copy(synced = cur.synced.copy(bookResets = nextResets))
            saveUnlocked(next)
            next
        }

    fun recordStatsReset(nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        synchronized(storeLock) {
            if (nowMs <= 0L) return loadUnlocked()
            val cur = loadUnlocked()
            val nextTs = maxOf(cur.synced.statsResetAt, nowMs)
            if (nextTs == cur.synced.statsResetAt) return cur
            val next = cur.copy(synced = cur.synced.copy(statsResetAt = nextTs))
            saveUnlocked(next)
            next
        }

    fun recordSavedItemDeleted(
        bookId: String,
        itemId: String,
        nowMs: Long = System.currentTimeMillis(),
    ): LocalSyncTombstones = synchronized(storeLock) {
        if (!isBookDigest(bookId) || itemId.isBlank() || itemId.length > 64 || nowMs <= 0L) {
            return loadUnlocked()
        }
        val cur = loadUnlocked()
        val nextOuter = cur.synced.deletedSavedItems.mapValues { it.value.toMutableMap() }.toMutableMap()
        val inner = nextOuter.getOrPut(bookId) { LinkedHashMap() }
        inner[itemId] = maxOf(inner[itemId] ?: 0L, nowMs)
        val next = cur.copy(
            synced = cur.synced.copy(deletedSavedItems = nextOuter.mapValues { it.value.toMap() }),
        )
        saveUnlocked(next)
        next
    }

    /** A book's read mark taken away, so a synced device that still has it can't bring it back. */
    fun recordReadUnmarked(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        synchronized(storeLock) {
            if (!isBookDigest(bookId) || nowMs <= 0L) return loadUnlocked()
            val cur = loadUnlocked()
            val nextUnmarked = cur.synced.unmarkedRead.toMutableMap()
            nextUnmarked[bookId] = maxOf(nextUnmarked[bookId] ?: 0L, nowMs)
            val next = cur.copy(synced = cur.synced.copy(unmarkedRead = nextUnmarked))
            saveUnlocked(next)
            next
        }

    fun mergeRemote(incoming: LanSyncTombstones): TombstoneMergeResult = synchronized(storeLock) {
        val prev = loadUnlocked()
        if (incoming.isEmpty) return TombstoneMergeResult(prev, prev, false)
        val mergedSynced = prev.synced.mergedWith(incoming)
        val changed = mergedSynced != prev.synced
        val next = if (changed) prev.copy(synced = mergedSynced) else prev
        if (changed) saveUnlocked(next)
        TombstoneMergeResult(prev, next, changed)
    }

    private fun loadUnlocked(): LocalSyncTombstones {
        if (!file.isFile) return LocalSyncTombstones()
        val raw = runCatching { file.readText(Charsets.UTF_8) }.getOrNull() ?: return LocalSyncTombstones()
        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return LocalSyncTombstones()
        val synced = runCatching { obj.optJSONObject("synced")?.readSyncTombstones() }.getOrNull()
            ?: LanSyncTombstones()
        val ignored = linkedSetOf<String>()
        val ignArr = obj.optJSONArray("ignored_books")
        if (ignArr != null) {
            for (i in 0 until ignArr.length()) {
                val id = ignArr.optString(i).trim()
                if (isBookDigest(id)) ignored.add(id)
            }
        }
        val added = linkedMapOf<String, Long>()
        val addedObj = obj.optJSONObject("book_added_at")
        if (addedObj != null) {
            val keys = addedObj.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                val v = addedObj.optLong(k, 0L)
                if (isBookDigest(k) && v > 0L) added[k] = v
            }
        }
        return LocalSyncTombstones(synced, ignored, added)
    }

    private fun saveUnlocked(state: LocalSyncTombstones) {
        file.parentFile?.mkdirs()
        val root = JSONObject()
            .put("synced", state.synced.json())
        if (state.ignoredBooks.isNotEmpty()) {
            root.put("ignored_books", JSONArray(state.ignoredBooks.sorted()))
        }
        if (state.bookAddedAt.isNotEmpty()) {
            root.put("book_added_at", JSONObject().apply {
                state.bookAddedAt.forEach { (k, v) -> if (v > 0L) put(k, v) }
            })
        }
        val payload = root.toString()
        val tmp = File(file.parentFile, "sync-tombstones.json.tmp")
        tmp.writeText(payload, Charsets.UTF_8)
        if (!tmp.renameTo(file)) {
            file.writeText(payload, Charsets.UTF_8)
            tmp.delete()
        }
    }

    companion object {
        private val storeLock = Any()
        private val digestRegex = Regex("[0-9a-f]{64}")
        private fun isBookDigest(s: String): Boolean = digestRegex.matches(s)
    }
}
