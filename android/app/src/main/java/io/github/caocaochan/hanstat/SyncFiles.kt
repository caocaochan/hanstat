package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.DictionaryEngine
import io.github.caocaochan.hanstat.readerbridge.Dropbox
import io.github.caocaochan.hanstat.readerbridge.SyncDirs
import io.github.caocaochan.hanstat.readerbridge.SyncFilesResult
import io.github.caocaochan.hanstat.readerbridge.coverPicturesHere
import io.github.caocaochan.hanstat.readerbridge.coverPicturesOf
import io.github.caocaochan.hanstat.readerbridge.syncHasKind
import io.github.caocaochan.hanstat.readerbridge.syncWantedFiles
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

internal const val GoalSoundSyncName = "goal-sound.opus"

/** Where the pictures that covers were cut from are kept, in the app's files. */
internal const val CoverPictures = "covers/custom"

/**
 * Fonts, reader backgrounds, the goal sound and dictionaries in sync. Which copy wins, what a
 * deletion reaches and the Dropbox side are shared with the desktop (`hanstat_dict::sync_files`);
 * this has the phone's folders and records what the user adds and deletes. Blocking.
 */
internal class SyncFiles(context: Context) {
    private val app = context.applicationContext
    private val marks = SyncTombstonesStore(app)
    private val dirs = SyncDirs(app.filesDir.path, app.cacheDir.path)

    class Local(val offer: LanAssetOffer, val file: File)

    /** The choices of every paired desktop, and of Dropbox while it is connected. */
    private fun allPrefs(): List<LanPeerSyncPrefs> =
        LanPeerStore(app).list().map { it.prefs } +
            listOfNotNull(DropboxSyncStore(app).load().takeIf { it.connected }?.prefs)

    /** Whether anything syncs this kind of file ("font", "vn_bg", "goal_sound", "dict"). */
    fun isSynced(kind: String): Boolean = allPrefs().any { syncHasKind(it.json().toString(), kind) }

    /** The user added a file; a dictionary goes by its title. */
    fun noteAdded(kind: String, name: String) {
        if (name.isNotBlank()) marks.recordAsset("asset_added", kind, name)
    }

    /** The user deleted a file, on all devices or only here. */
    fun noteDeleted(kind: String, name: String, everywhere: Boolean) {
        if (name.isBlank()) return
        val action = when {
            !isSynced(kind) -> "asset_forget"
            everywhere -> "asset_deleted_all"
            else -> "asset_deleted_local"
        }
        marks.recordAsset(action, kind, name)
    }

    /** What there is to send. With [pack] dictionaries are packed, for a computer with an older app. */
    fun offers(engine: DictionaryEngine, prefs: LanPeerSyncPrefs, pack: Boolean): List<Local> {
        val rows = JSONArray(engine.syncOffers(dirs, prefs.json().toString(), marks.load().json().toString(), pack))
        return List(rows.length()) { i ->
            val row = rows.getJSONObject(i)
            Local(LanAssetOffer.read(row.getJSONObject("offer")), File(row.getString("path")))
        }
    }

    /** The keys in [theirs] that the device with [ours] should get. */
    fun wanted(
        ours: List<LanAssetOffer>,
        theirs: List<LanAssetOffer>,
        mine: LocalSyncTombstones,
        theirMarks: LanSyncTombstones,
    ): List<String> = syncWantedFiles(
        JSONArray(ours.map(LanAssetOffer::json)).toString(),
        JSONArray(theirs.map(LanAssetOffer::json)).toString(),
        mine.json().toString(),
        theirMarks.json().toString(),
    )

    /** Leaves out pictures of covers that nothing here uses: they would only be deleted again. */
    fun withoutUselessCovers(theirs: List<LanAssetOffer>, shelves: List<LanShelfMeta>, comics: String?): List<LanAssetOffer> {
        if (theirs.none { it.kind == "cover" }) return theirs
        val used = coverPicturesHere(app.filesDir.path).toHashSet()
        used += coverPicturesOf(shelves.map { it.json().toString() }, listOfNotNull(comics))
        return theirs.filter { it.kind != "cover" || it.name.removeSuffix(".jpg") in used }
    }

    /** Where files are received before [place], and what is left of a sync that broke off. On the same disk. */
    val partial: File = File(app.filesDir, ".sync-partial")

    /** Put a received file in place. False if the copy here is as good or better. */
    fun place(engine: DictionaryEngine, offer: LanAssetOffer, file: File): Boolean {
        val placed = engine.syncPlace(dirs, offer.json().toString(), file.path)
        if (placed && offer.kind == "font" && ReaderTypefaces.hasRelayed(app)) {
            val installed = runCatching { ReaderFontStore(app).scan() }.getOrDefault(emptyList())
            ReaderTypefaces.reconcileRelayed(app, installed)
        }
        return placed
    }

    fun noteReceived(offers: List<LanAssetOffer>) {
        if (offers.isNotEmpty()) marks.assetsReceived(offers)
    }

    /** Apply deletion marks to the kinds [here] includes. Returns whether a dictionary went. */
    fun applyMarks(engine: DictionaryEngine, here: LanPeerSyncPrefs): Boolean {
        val result = engine.syncApplyMarks(
            dirs,
            marks.load().json().toString(),
            here.json().toString(),
            allPrefs().map { it.json().toString() },
        )
        marks.absorb(result.marks)
        return result.dictionariesChanged
    }

    /**
     * With [allowed] bytes of dictionaries or less it doesn't ask about the space in Dropbox. [covers] are
     * the pictures of covers other devices use, or `null` when not all of them could be asked.
     */
    fun syncCloud(
        engine: DictionaryEngine, dropbox: Dropbox, prefs: LanPeerSyncPrefs, allowed: Long, covers: List<String>?,
    ): SyncFilesResult {
        val result = engine.syncWithCloud(
            dirs, dropbox, prefs.json().toString(), marks.load().json().toString(), allowed.coerceAtLeast(0L).toULong(), covers,
        )
        marks.absorb(result.marks)
        if (result.downloaded > 0u && ReaderTypefaces.hasRelayed(app)) {
            val installed = runCatching { ReaderFontStore(app).scan() }.getOrDefault(emptyList())
            ReaderTypefaces.reconcileRelayed(app, installed)
        }
        return result
    }
}

/** Asks where to delete a synced file: here (chosen at first) or on all devices. */
@Composable
internal fun DeleteSyncedFileDialog(
    title: String,
    question: String,
    synced: Boolean,
    onDismiss: () -> Unit,
    onConfirm: (everywhere: Boolean) -> Unit,
) {
    var everywhere by remember(title) { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(question)
                if (synced) {
                    DeleteScopeOptionCard(
                        title = "Only on this device",
                        subtitle = "Other devices keep it. It won’t come back here by itself.",
                        selected = !everywhere,
                        destructive = false,
                        onClick = { everywhere = false },
                    )
                    DeleteScopeOptionCard(
                        title = "On all devices",
                        subtitle = "Also deletes it from your other synced devices and Dropbox.",
                        selected = everywhere,
                        destructive = true,
                        onClick = { everywhere = true },
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(synced && everywhere) }) {
                Text(if (everywhere) "Delete everywhere" else "Delete", color = LocalYedu.current.red)
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
