package io.github.caocaochan.hanstat

import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.syncLocalTombstonesMutateJson
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

internal data class LocalSyncTombstones(
    val synced: LanSyncTombstones = LanSyncTombstones(),
    /** Book SHA-256 IDs removed "from this device only" (never auto-re-downloaded, never synced). */
    val ignoredBooks: Set<String> = emptySet(),
    /** Book SHA-256 ID -> Unix ms when imported/re-imported (or peer's added_at on sync import). */
    val bookAddedAt: Map<String, Long> = emptyMap(),
    /** Custom voice 32-hex ID -> Unix ms when saved/imported (preserved across sync). */
    val voiceAddedAt: Map<String, Long> = emptyMap(),
    /** `kind/name` -> Unix ms when a font, background, goal sound or dictionary was added. */
    val assetAddedAt: Map<String, Long> = emptyMap(),
    /** `kind/name` of files deleted on this device only: never fetched again by themselves. */
    val ignoredAssets: Set<String> = emptySet(),
) {
    fun addedAt(bookId: String): Long = bookAddedAt[bookId] ?: 0L

    fun isAutoDownloadSuppressed(bookId: String, remoteAddedAt: Long): Boolean =
        bookId in ignoredBooks || synced.isBookDeleted(bookId, remoteAddedAt)

    /** What the book is now, if its file was replaced. */
    fun replacedBy(bookId: String): String? {
        val mark = synced.rekeyedBooks[bookId] ?: return null
        return synced.resolveRekeyTarget(bookId)?.takeIf { addedAt(bookId) <= mark.at }
    }

    /** One whose file was replaced goes when its data moves to the new file, which may still be on its way. */
    fun shouldDeleteLocalBook(bookId: String): Boolean {
        val new = replacedBy(bookId) ?: return synced.isBookDeleted(bookId, addedAt(bookId))
        // Put back after it was deleted, by a replacement that leads to it.
        val back = synced.rekeyedBooks.values.filter { it.newId == new }.maxOfOrNull { it.at } ?: 0L
        return synced.isBookDeleted(new, maxOf(addedAt(new), back))
    }

    internal fun json(): JSONObject = JSONObject()
        .put("synced", synced.json())
        .apply {
            if (ignoredBooks.isNotEmpty()) {
                put("ignored_books", JSONArray(ignoredBooks.sorted()))
            }
            if (bookAddedAt.isNotEmpty()) {
                put("book_added_at", JSONObject().apply {
                    bookAddedAt.forEach { (k, v) -> if (v > 0L) put(k, v) }
                })
            }
            if (voiceAddedAt.isNotEmpty()) {
                put("voice_added_at", JSONObject().apply {
                    voiceAddedAt.forEach { (k, v) -> if (v > 0L) put(k, v) }
                })
            }
            if (assetAddedAt.isNotEmpty()) {
                put("asset_added_at", JSONObject().apply {
                    assetAddedAt.forEach { (k, v) -> if (v > 0L) put(k, v) }
                })
            }
            if (ignoredAssets.isNotEmpty()) put("ignored_assets", JSONArray(ignoredAssets.sorted()))
        }
}

internal data class TombstoneMergeResult(
    val previous: LocalSyncTombstones,
    val merged: LocalSyncTombstones,
    val changed: Boolean,
)

/**
 * Persistent cross-device sync tombstones, local-only ignore list, and book/voice import timestamps
 * (`<filesDir>/sync-tombstones.json`), backed by shared `hanstat_reading_core::lan::LocalSyncTombstones`.
 */
internal class SyncTombstonesStore(context: Context) {
    private val file = File(context.applicationContext.filesDir, "sync-tombstones.json")

    fun load(): LocalSyncTombstones = synchronized(storeLock) {
        loadUnlocked()
    }

    fun clear() = synchronized(storeLock) {
        saveUnlocked(LocalSyncTombstones())
    }

    private fun mutate(action: String, arg1: String = "", arg2: String = "", tsMs: Long = 0L): LocalSyncTombstones =
        synchronized(storeLock) {
            val cur = loadUnlocked()
            val res = syncLocalTombstonesMutateJson(
                cur.json().toString(),
                action,
                arg1,
                arg2,
                tsMs.coerceAtLeast(0L).toULong(),
            )
            if (!res.changed) return cur
            val next = parseLocal(res.json)
            saveUnlocked(next)
            next
        }

    fun recordBookDeletedAll(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        mutate("book_deleted_all", arg1 = bookId, tsMs = nowMs)

    fun recordBookDeletedLocal(bookId: String): LocalSyncTombstones =
        mutate("book_deleted_local", arg1 = bookId)

    fun recordBookAddedManual(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        mutate("book_added_manual", arg1 = bookId, tsMs = nowMs)

    fun recordBookSyncedImport(bookId: String, peerAddedAt: Long): LocalSyncTombstones =
        mutate("book_synced_import", arg1 = bookId, tsMs = peerAddedAt)

    fun recordBookReset(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        mutate("book_reset", arg1 = bookId, tsMs = nowMs)

    fun recordStatsReset(nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        mutate("stats_reset", tsMs = nowMs)

    fun recordSavedItemDeleted(
        bookId: String,
        itemId: String,
        nowMs: Long = System.currentTimeMillis(),
    ): LocalSyncTombstones = mutate("saved_item_deleted", arg1 = bookId, arg2 = itemId, tsMs = nowMs)

    /** Record both ID and content-fingerprint tombstones so content-matched items delete across divergent IDs. */
    fun recordSavedItemDeletedItem(
        bookId: String,
        item: LanSavedItem,
        nowMs: Long = System.currentTimeMillis(),
    ): LocalSyncTombstones = mutate("saved_item_deleted_item", arg1 = bookId, arg2 = item.json().toString(), tsMs = nowMs)

    fun recordSessionDeleted(
        sessionId: String,
        nowMs: Long = System.currentTimeMillis(),
    ): LocalSyncTombstones = mutate("session_deleted", arg1 = sessionId, tsMs = nowMs)

    fun recordAudioDeleted(
        bookId: String,
        relPath: String = "*",
        nowMs: Long = System.currentTimeMillis(),
    ): LocalSyncTombstones = mutate("audio_deleted", arg1 = bookId, arg2 = relPath, tsMs = nowMs)

    fun recordBookRekeyed(
        oldId: String,
        newId: String,
        nowMs: Long = System.currentTimeMillis(),
    ): LocalSyncTombstones = mutate("book_rekeyed", arg1 = oldId, arg2 = newId, tsMs = nowMs)

    /** A book's read mark taken away, so a synced device that still has it can't bring it back. */
    fun recordReadUnmarked(bookId: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        mutate("read_unmarked", arg1 = bookId, tsMs = nowMs)

    /** The user added or deleted a font, background, goal sound (by file name) or dictionary (by title). */
    fun recordAsset(action: String, kind: String, name: String, nowMs: Long = System.currentTimeMillis()): LocalSyncTombstones =
        mutate(action, arg1 = kind, arg2 = name, tsMs = nowMs)

    fun assetsReceived(offers: List<LanAssetOffer>): LocalSyncTombstones =
        mutate("assets_received", arg1 = JSONArray(offers.map(LanAssetOffer::json)).toString())

    /** Take in what a sync that started from an earlier state recorded. */
    fun absorb(synced: String): LocalSyncTombstones = mutate("absorb", arg1 = synced)

    fun mergeRemote(incoming: LanSyncTombstones): TombstoneMergeResult = synchronized(storeLock) {
        val prev = loadUnlocked()
        if (incoming.isEmpty) return TombstoneMergeResult(prev, prev, false)
        val mergedSynced = prev.synced.mergedWith(incoming)
        val changed = mergedSynced != prev.synced
        val next = if (changed) prev.copy(synced = mergedSynced) else prev
        if (changed) saveUnlocked(next)
        TombstoneMergeResult(prev, next, changed)
    }

    private fun parseLocal(raw: String): LocalSyncTombstones {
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
        val voiceAdded = linkedMapOf<String, Long>()
        val voiceObj = obj.optJSONObject("voice_added_at")
        if (voiceObj != null) {
            val keys = voiceObj.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                val v = voiceObj.optLong(k, 0L)
                if (voiceDigestRegex.matches(k) && v > 0L) voiceAdded[k] = v
            }
        }
        val assetAdded = linkedMapOf<String, Long>()
        obj.optJSONObject("asset_added_at")?.let { map ->
            for (k in map.keys()) map.optLong(k, 0L).takeIf { it > 0L }?.let { assetAdded[k] = it }
        }
        val ignoredAssets = linkedSetOf<String>()
        obj.optJSONArray("ignored_assets")?.let { arr ->
            for (i in 0 until arr.length()) arr.optString(i).takeIf { it.isNotBlank() }?.let(ignoredAssets::add)
        }
        return LocalSyncTombstones(synced, ignored, added, voiceAdded, assetAdded, ignoredAssets)
    }

    private fun loadUnlocked(): LocalSyncTombstones {
        if (!file.isFile) return LocalSyncTombstones()
        val raw = runCatching { file.readText(Charsets.UTF_8) }.getOrNull() ?: return LocalSyncTombstones()
        return parseLocal(raw)
    }

    private fun saveUnlocked(state: LocalSyncTombstones) {
        file.parentFile?.mkdirs()
        val payload = state.json().toString()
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
        private val voiceDigestRegex = Regex("[0-9a-f]{32}")
        private fun isBookDigest(s: String): Boolean = digestRegex.matches(s)
    }
}
