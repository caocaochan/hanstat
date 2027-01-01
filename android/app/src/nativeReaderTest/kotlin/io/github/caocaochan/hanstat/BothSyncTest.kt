package io.github.caocaochan.hanstat

import android.app.Application
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.DropboxAnswer
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.File
import java.net.Socket
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** LAN and Dropbox sync both on, here and on the computer: `lan_and_dropbox_with_phone` there starts it. */
@RunWith(AndroidJUnit4::class)
class BothSyncTest {
    private val run = InstrumentationRegistry.getInstrumentation()
    private val app = run.targetContext.applicationContext as Application

    private suspend fun until(what: String, seconds: Long = 60, done: suspend () -> Boolean) = try {
        withTimeout(seconds * 1000) { while (!done()) delay(30) }
    } catch (failure: kotlinx.coroutines.TimeoutCancellationException) {
        throw AssertionError("Waited in vain: $what", failure)
    }

    @Test fun lanAndDropboxTogether() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("control") != null && app.packageName.endsWith(".scratch"))
        fun arg(name: String) = requireNotNull(args.getString(name))
        val name = arg("run")
        val root = File(app.filesDir, "dictionaries")
        fun meta(d: File) = File(d, "meta.json").takeIf(File::isFile)?.readText().orEmpty()
        // What an earlier run that failed left behind, in the scratch app only.
        fun tidy() = root.listFiles().orEmpty().filter { "\"both" in meta(it) }.forEach { it.deleteRecursively() }
        tidy()
        LanPeerStore(app).run { list().forEach { remove(it.desktopId) } }
        val account = DropboxSyncStore(app)
        account.save(DropboxSyncConfig(true, "Test", "refresh", autoSync = false, prefs = LanPeerSyncPrefs(dictBundles = true)))
        val https = DropboxHttp.send
        DropboxHttp.send = { url, headers, body, _, _, _ ->
            Socket("127.0.0.1", arg("dropbox").toInt()).use { socket ->
                val head = StringBuilder("POST ${url.substringAfter(".com")} HTTP/1.1\r\nContent-Length: ${body.size}\r\n")
                headers.forEach { (k, v) -> head.append("$k: $v\r\n") }
                socket.getOutputStream().run { write("$head\r\n".encodeToByteArray()); write(body); flush() }
                val all = socket.getInputStream().readBytes()
                val end = (0..all.size - 4).first { all[it] == 13.toByte() && all[it + 1] == 10.toByte() && all[it + 2] == 13.toByte() }
                DropboxAnswer(String(all, 9, 3).toUShort(), all.copyOfRange(end + 4, all.size), null)
            }
        }
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(app) }
        val lan = library.lan
        val dropbox = library.dropbox

        suspend fun pc(vararg ask: Any): JSONObject = withContext(Dispatchers.IO) {
            Socket("127.0.0.1", arg("control").toInt()).use { socket ->
                socket.getOutputStream().run { write("${JSONArray(ask.toList())}\n".encodeToByteArray()); flush() }
                JSONObject(socket.getInputStream().bufferedReader().readLine())
            }
        }
        fun has(title: String) = root.listFiles().orEmpty().any { "\"$name $title\"" in meta(it) }
        fun JSONObject.holds(title: String, where: String = "dictionaries") = "\"$name $title\"" in get(where).toString()
        fun JSONObject.moved() = getJSONArray("moved").let { a -> List(a.length(), a::getString) }
        suspend fun result(key: String, start: () -> Unit): SyncResult {
            val before = SyncResults.all[key]?.atMs ?: 0L
            delay(5)
            start()
            until("the sync with $key") { (SyncResults.all[key]?.atMs ?: 0L) > before && SyncJobs.jobs.isEmpty() }
            return SyncResults.all.getValue(key).also {
                assertTrue(it.text, it.ok)
                assertEquals(emptyList<String>(), it.problems)
            }
        }
        suspend fun lanSync() = result(lan.pairedDesktops.single().desktopId) { lan.syncNow(lan.pairedDesktops.single()) }
        suspend fun dropboxSync() = result(SyncJob.DropboxKey) { dropbox.syncNow(manual = true, appDark = false) }
        suspend fun pcDropbox() = pc("dropbox").also {
            assertEquals(it.toString(), "[]", it.getJSONObject("result").optString("warnings"))
        }

        try {
            runBlocking(Dispatchers.Main) {
                delay(1500) // the library loads
                assertTrue(dropbox.config.connected)
                lan.pair(LanCode("127.0.0.1", arg("port").toInt(), arg("pin").hexToByteArray(), arg("token")))
                until("the computer's list") { lan.state is LanState.Review || lan.state is LanState.Failed }
                val review = lan.state as? LanState.Review ?: throw AssertionError(lan.state.toString())
                lan.send(
                    download = review.offers.filter { name in it.title }.map { LanChoice(it.id, file = true, shelf = true) },
                    upload = emptyList(),
                    downloadSettings = LanSettingsChoice(), uploadSettings = LanSettingsChoice(),
                    downloadSessions = false, uploadSessions = false,
                    appDark = false, rememberDesktop = true, prefs = review.prefs,
                )
                until("the first sync", 90) { lan.state !is LanState.Transferring }
                assertTrue(lan.state.toString(), lan.state is LanState.Finished)
                assertTrue(has("big"))
                val one = library.books.single { it.title == "$name one" }

                // Wait for the analysis produced asynchronously by the import.
                // Its first upload is a local change, even after the book has arrived.
                until("the imported book's analysis") { library.readSyncedAnalysisMeta(one.id) != null }
                // 1. What came over LAN is not fetched again, and the other way round.
                pcDropbox()
                dropboxSync()
                pc("look")
                dropboxSync()
                assertEquals(emptyList<String>(), pc("look").moved())
                pc("book", "two")
                pc("dictionary", "second")
                pcDropbox()
                dropboxSync()
                assertTrue(library.books.any { it.title == "$name two" } && has("second"))
                pc("look")
                lanSync()
                assertEquals("Everything is up to date.", lanSync().text)
                dropboxSync()
                assertEquals(emptyList<String>(), pcDropbox().moved())

                // 2. Deleted on all devices over LAN: Dropbox doesn't bring it back.
                assertTrue(pc("look").holds("second"))
                pc("delete dictionary", "second")
                lanSync()
                assertFalse(has("second"))
                dropboxSync()
                assertFalse(has("second"))
                assertFalse(pcDropbox().holds("second"))
                lanSync()
                assertFalse(has("second"))
                // Only here: neither brings it back, and the computer keeps it.
                library.removeDictionary(library.dictionaries.single { it.title == "$name big" }.id)
                until("the dictionary to go") { !has("big") }
                delay(300)
                dropboxSync()
                lanSync()
                dropboxSync()
                assertFalse(has("big"))
                pcDropbox().let { assertTrue(it.toString(), it.holds("big")) }

                // 3. Dictionaries on for LAN, off for Dropbox.
                dropbox.updatePrefs { it.copy(dictBundles = false) }
                pc("dictionary", "third")
                lanSync()
                assertTrue(has("third"))
                pc("look")
                dropboxSync()
                assertEquals(emptyList<String>(), pcDropboxFree(pc("look").moved()))
                pcDropbox()
                pc("delete dictionary", "third")
                pcDropbox()
                dropboxSync()
                assertTrue("Dropbox leaves dictionaries alone", has("third"))
                lanSync()
                assertFalse(has("third"))
                dropbox.updatePrefs { it.copy(dictBundles = true) }

                // 4. An older position, goal or session from the other one changes nothing.
                fun read(chapter: Int) =
                    library.savePosition(one, SourcePosition(chapter.toUInt(), 0u), chapter * 10, System.currentTimeMillis(), immediate = true)
                fun JSONObject.book(title: String) = getJSONObject("books").getJSONObject("$name $title")
                val start = System.currentTimeMillis() - 600_000L
                library.recordSession(
                    ReadingSessionRecord(
                        "$name-1", one.id, one.title, false, localReadingDayEpoch(library.trackerSettings.dayStartHour, start),
                        start, start + 125_000L, 120, 300, 3,
                    ),
                    sync = true,
                )
                read(1)
                library.updateTrackerSettings { it.copy(dailyGoalMinutes = 37) }
                delay(400)
                dropboxSync()
                read(3)
                library.updateTrackerSettings { it.copy(dailyGoalMinutes = 41) }
                delay(400)
                lanSync()
                suspend fun same(state: JSONObject) {
                    assertEquals(3, state.book("one").getInt("chapter"))
                    assertEquals(120, state.book("one").getInt("seconds"))
                    assertEquals(41, state.getInt("goal"))
                    assertEquals(3, library.currentPlace(one.id)!!.position.spine.toInt())
                    assertEquals(120, library.bookSeconds[one.id])
                    assertEquals(41, library.trackerSettings.dailyGoalMinutes)
                }
                same(pc("look"))
                same(pcDropbox())
                dropboxSync()
                lanSync()
                same(pcDropbox())

                // 5. Divergent reading places: newest move wins and records a left place;
                //    "Go back" moves the book back as a fresh local move across LAN & Dropbox.
                read(2)
                delay(3500) // exceed real-device clock skew between phone and PC
                pc("place", one.id, 6)
                pcDropbox()
                lanSync()
                assertEquals(0, lan.pendingConflicts.size)
                assertEquals(6, library.currentPlace(one.id)!!.position.spine.toInt())
                assertTrue(
                    "expected left place for ${one.id}: ${lan.leftPlaces}",
                    lan.leftPlaces.any { it.bookId == one.id && it.place.position.spine.toInt() == 2 && it.chapter == 7 },
                )
                dropboxSync()
                assertEquals(0, lan.pendingConflicts.size)
                assertEquals(emptyList<DropboxPositionConflict>(), dropbox.pendingConflicts)
                lan.goBackToLeftPlace(one.id)
                until("go back cleared left place") { lan.leftPlaces.none { it.bookId == one.id } }
                delay(200)
                until("the sync after go back") { SyncJobs.jobs.isEmpty() }
                dropboxSync()
                assertEquals(emptyList<DropboxPositionConflict>(), dropbox.pendingConflicts)
                pcDropbox().let {
                    assertEquals(0, it.getJSONObject("result").getInt("conflicts"))
                    assertEquals(2, it.book("one").getInt("chapter"))
                }
                lanSync()
                assertEquals(0, lan.pendingConflicts.size)
                assertEquals(2, library.currentPlace(one.id)!!.position.spine.toInt())

                // 5b. Long notes (> 4 KB), voice speed, VN style, and bottom bar over LAN & Dropbox.
                val phoneLongNote = "长笔记测试-".repeat(400) // ~6400 UTF-8 bytes (> 4096)
                withContext(Dispatchers.IO) {
                    ReaderSavedItems.mergeBookSavedItems(
                        app,
                        one.positionKey,
                        listOf(
                            ReaderSavedItem(
                                position = ReaderPosition(2, 50),
                                endOffset = 50,
                                passage = "",
                                id = "phone-long-$name",
                                note = phoneLongNote,
                                updatedAt = System.currentTimeMillis(),
                            ),
                        ),
                    )
                }
                library.updateReadAloudConfig {
                    it.copy(
                        playbackSpeed = 1.35f,
                        playbackSpeeds = it.playbackSpeeds + (BookLanguage.Simplified to 1.35f),
                    )
                }
                val vnStore = VnSettingsStore(app)
                vnStore.save(vnStore.load().copy(style = VnStyle.MoonGate))
                library.updateBottomBarSettings { it.copy(goalBar = false) }
                delay(300)
                lanSync()
                pc("look").let { pcState ->
                    val pcNotes = pcState.book("one").getJSONArray("notes")
                    val allPcNotes = List(pcNotes.length()) { pcNotes.getString(it) }
                    assertTrue("phone >4KB note arrived whole on desktop", phoneLongNote in allPcNotes)
                    assertEquals(135, pcState.getInt("tts_zh_speed"))
                    assertEquals("MoonGate", pcState.getString("vn_style"))
                    assertFalse(pcState.getBoolean("bottom_bar_goal"))
                }
                delay(3500) // exceed real-device clock skew between phone and PC
                val pcLongNote = "电脑长注测试-".repeat(400) // ~7600 UTF-8 bytes (> 4096)
                pc("note", one.id, 2, pcLongNote)
                pc("tts_speed", 165)
                pc("vn_style", "Afterglow")
                pc("bottom_bar", true)
                pcDropbox()
                dropboxSync()
                val phoneNotes = withContext(Dispatchers.IO) {
                    ReaderSavedItems.readBookSavedItems(app, one.positionKey).map { it.note }
                }
                assertTrue("desktop >4KB note arrived whole on phone", pcLongNote in phoneNotes)
                assertEquals(165, kotlin.math.round(library.readAloudConfig.playbackSpeed * 100f).toInt())
                assertEquals(VnStyle.Afterglow, vnStore.load().style)
                assertTrue(library.bottomBarSettings.goalBar)

                // 6. Places and bookmarks of comics, whose files stay where they are.
                val shelf = library.comicStore.shelf
                val comic = System.currentTimeMillis().toString(16).padStart(64, '0')
                val page = "https://a.example/$name"
                suspend fun place() = withContext(Dispatchers.IO) { shelf.view("", null, "recent").elsewhere.singleOrNull { it.id == comic }?.place }
                fun JSONObject.bookmarked() = page in getJSONObject("comics").getJSONArray("bookmarks").let { a -> List(a.length(), a::getString) }
                pc("comic", comic, 4)
                lanSync()
                assertEquals("Page 5 of 20", place())
                pc("comic", comic, 7)
                withContext(Dispatchers.IO) { shelf.webBookmark(page, "One") }
                pcDropbox()
                dropboxSync()
                assertEquals("Page 8 of 20", place())
                assertTrue(pcDropbox().bookmarked())
                withContext(Dispatchers.IO) { shelf.webBookmark(page, null) }
                lanSync()
                assertFalse(pc("look").bookmarked())
                dropboxSync()
                assertFalse(pcDropbox().bookmarked())
                lan.updatePeerPrefs(lan.pairedDesktops.single().desktopId) { it.copy(comics = false) }
                pc("comic", comic, 9)
                lanSync()
                assertEquals("Page 8 of 20", place())
                withContext(Dispatchers.IO) { shelf.remove(comic) }

                // 7. All at once: one after the other.
                pc("book", "three")
                val peer = lan.pairedDesktops.single()
                val before = System.currentTimeMillis()
                delay(5)
                val there = async { pcDropbox() }
                lan.syncNow(peer)
                dropbox.syncNow(manual = true, appDark = false)
                val keys = listOf(peer.desktopId, SyncJob.DropboxKey)
                until("both") {
                    assertTrue(SyncJobs.jobs.count { it.progress.step != SyncStep.Waiting } <= 1)
                    keys.all { (SyncResults.all[it]?.atMs ?: 0L) > before } && SyncJobs.jobs.isEmpty()
                }
                there.await()
                keys.forEach { assertTrue(SyncResults.all.getValue(it).text, SyncResults.all.getValue(it).ok) }
                assertEquals(1, library.books.count { it.title == "$name three" })
                assertNull(lan.peerErrors[peer.desktopId])

                lan.forgetDesktop(peer)
                until("the pairing to be gone") { lan.pairedDesktops.isEmpty() }
                delay(1000) // the computer hears of it
            }
        } finally {
            DropboxHttp.send = https
            account.clear()
            SyncResults.forget(app, SyncJob.DropboxKey)
            tidy()
        }
    }

    /** Without the computer's own files of the kind that is off here. */
    private fun pcDropboxFree(moved: List<String>) = moved.filter { "/dicts/" in it }
}
