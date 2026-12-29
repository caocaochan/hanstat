package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.DictionaryEngine
import io.github.caocaochan.hanstat.readerbridge.Dropbox
import io.github.caocaochan.hanstat.readerbridge.DropboxAnswer
import io.github.caocaochan.hanstat.readerbridge.DropboxHeader
import io.github.caocaochan.hanstat.readerbridge.DropboxHost
import io.github.caocaochan.hanstat.readerbridge.SyncCloudException
import io.github.caocaochan.hanstat.readerbridge.SyncDirs
import io.github.caocaochan.hanstat.readerbridge.syncLocalTombstonesMutateJson
import java.io.File
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The bridge to the shared file sync, in folders of its own. Its rules are tested in `hanstat_dict`. */
@RunWith(AndroidJUnit4::class)
class SyncFilesTest {
    private val prefs = LanPeerSyncPrefs(customFonts = true, vnBackgrounds = true, mascotSound = true, dictBundles = true).json().toString()

    /** Just enough of Dropbox. The client for it is tested in `hanstat_dict`. */
    private class Cloud : DropboxHost {
        val files = sortedMapOf<String, ByteArray>()
        var failing = false
        private fun sha(b: ByteArray) = java.security.MessageDigest.getInstance("SHA-256").digest(b)
        private fun entry(path: String) = files.getValue(path).let {
            JSONObject().put(".tag", "file").put("path_display", path).put("size", it.size).put("content_hash", sha(sha(it)).toHexString())
        }
        override fun cancelled() = false
        override fun progress(sends: Boolean, what: String, done: ULong, total: ULong) = Unit
        override fun post(url: String, headers: List<DropboxHeader>, body: ByteArray, seconds: UInt, max: ULong): DropboxAnswer {
            if (failing) throw SyncCloudException.Failed("no answer")
            val json = headers.firstOrNull { it.name == "Dropbox-API-Arg" }?.value ?: body.decodeToString().takeIf { it.startsWith("{") }
            val arg = JSONObject(json ?: "{}")
            val path = arg.optString("path")
            val answer = when (url.substringAfterLast('/')) {
                "token" -> """{"access_token":"a"}""".encodeToByteArray()
                "list_folder" -> JSONObject().put("has_more", false).put("cursor", "c")
                    .put("entries", JSONArray(files.keys.filter { it.startsWith("$path/") }.map(::entry))).toString().encodeToByteArray()
                "upload" -> { files[path] = body; entry(path).toString().encodeToByteArray() }
                "download" -> {
                    val all = files.getValue(path)
                    val range = headers.firstOrNull { it.name == "Range" }?.value?.substringAfter('=')?.split('-')
                    if (range == null) all else all.copyOfRange(range[0].toInt(), minOf(all.size, (range[1].toIntOrNull() ?: Int.MAX_VALUE - 1) + 1))
                }
                "delete_v2" -> { files.remove(path); "{}".encodeToByteArray() }
                else -> return DropboxAnswer(409u, "{}".encodeToByteArray(), null)
            }
            return DropboxAnswer(200u, answer, null)
        }
    }

    private class Phone(home: File) {
        val files = File(home, "files").apply { mkdirs() }
        val dirs = SyncDirs(files.path, File(home, "cache").apply { mkdirs() }.path)
        val dictionaries = File(files, "dictionaries").apply { mkdirs() }
        var marks = "{}"

        fun dictionary(title: String) {
            val dir = File(dictionaries, "d1").apply { mkdirs() }
            File(dir, "meta.json").writeText(JSONObject().put("version", 1).put("title", title).put("revision", "1").toString())
            File(dictionaries, "dictionaries.json").writeText(
                JSONObject().put("dicts", JSONArray().put(JSONObject().put("id", "d1").put("enabled", true))).toString(),
            )
        }

        fun mark(action: String, kind: String, name: String, at: Long) {
            marks = syncLocalTombstonesMutateJson(marks, action, kind, name, at.toULong()).json
        }
    }

    @Test
    fun filesGoThroughTheSharedEngine() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val home = File(context.cacheDir, "sync-files-test").apply { deleteRecursively() }
        try {
            val a = Phone(File(home, "a"))
            val b = Phone(File(home, "b"))
            val cloud = Cloud()
            a.dictionary("Moe")
            File(a.files, "goal-sound").writeBytes("ID3 a sound".toByteArray())
            File(a.files, "fonts").apply { mkdirs() }.resolve("Kai.ttf").writeText("font")
            DictionaryEngine.open(a.dictionaries.path).use { engine ->
                val r = engine.syncWithCloud(a.dirs, Dropbox(cloud, "r", a.files.path), prefs, a.marks, 0u, null)
                assertEquals(r.warnings.toString(), 3, r.uploaded.toInt())
            }
            assertTrue("moved to where the reader looks", File(a.files, "fonts/own/Kai.ttf").isFile)
            DictionaryEngine.open(b.dictionaries.path).use { engine ->
                val r = engine.syncWithCloud(b.dirs, Dropbox(cloud, "r", b.files.path), prefs, b.marks, 0u, null)
                assertEquals(r.warnings.toString(), 3, r.downloaded.toInt())
                assertTrue(r.dictionariesChanged)
                assertEquals(listOf("Moe"), engine.list().map { it.title })
                b.marks = r.marks
                assertEquals("ID3 a sound", File(b.files, "goal-sound").readText())
                assertEquals("font", File(b.files, "fonts/own/Kai.ttf").readText())

                // Deleted on all devices, then only of kinds that are synced.
                b.mark("asset_deleted_all", "dict", "Moe", System.currentTimeMillis() + 60_000L)
                val off = engine.syncApplyMarks(b.dirs, b.marks, LanPeerSyncPrefs().json().toString(), listOf(prefs))
                assertFalse(off.dictionariesChanged)
                assertEquals(1, engine.list().size)
                val on = engine.syncApplyMarks(b.dirs, b.marks, prefs, listOf(prefs))
                assertTrue(on.dictionariesChanged)
                assertEquals(0, engine.list().size)

                cloud.failing = true
                val failed = engine.syncWithCloud(b.dirs, Dropbox(cloud, "r", b.files.path), prefs, b.marks, 0u, null)
                assertEquals(5, failed.warnings.size)
                assertTrue(failed.warnings.toString(), failed.warnings.all { "can’t be reached" in it })
            }
        } finally {
            home.deleteRecursively()
        }
    }

    @Test
    fun marksKeepWhatTheSharedCodeRecords() {
        val state = LocalSyncTombstones(assetAddedAt = mapOf("font/kai.ttf" to 5L), ignoredAssets = setOf("vn_bg/a.jpg"))
        val json = syncLocalTombstonesMutateJson(state.json().toString(), "asset_deleted_local", "font", "Kai.ttf", 0UL).json
        assertEquals("""["font\/kai.ttf","vn_bg\/a.jpg"]""", JSONObject(json).getJSONArray("ignored_assets").toString())
        assertFalse(JSONObject(json).optJSONObject("asset_added_at")?.has("font/kai.ttf") == true)
    }
}
