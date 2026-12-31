package io.github.caocaochan.hanstat

import android.app.Application
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The whole app against the desktop's own server: `lan_phone_sync` on the computer starts it. */
@RunWith(AndroidJUnit4::class)
class LanPhoneTest {
    private val run = InstrumentationRegistry.getInstrumentation()
    private val app = run.targetContext.applicationContext as Application

    private suspend fun until(what: String, seconds: Long = 60, done: suspend () -> Boolean) = try {
        withTimeout(seconds * 1000) { while (!done()) delay(50) }
    } catch (failure: kotlinx.coroutines.TimeoutCancellationException) {
        throw AssertionError("Waited in vain: $what", failure)
    }

    @Test fun pairsAndSyncs() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("token") != null && app.packageName.endsWith(".scratch"))
        fun arg(name: String) = requireNotNull(args.getString(name))
        val code = LanCode("127.0.0.1", arg("port").toInt(), arg("pin").hexToByteArray(), arg("token"))
        val run1 = arg("run")
        val root = File(app.filesDir, "dictionaries")
        // What an earlier run that failed left behind, in the scratch app only.
        fun tidy() = root.listFiles().orEmpty()
            .filter { d -> File(d, "meta.json").takeIf(File::isFile)?.readText()?.contains("\"run1") == true }
            .forEach { it.deleteRecursively() }
        tidy()
        LanPeerStore(app).run { list().forEach { remove(it.desktopId) } }
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(app) }
        val lan = library.lan
        fun dictionary(title: String) = root.listFiles().orEmpty().firstOrNull { File(it, "meta.json").takeIf(File::isFile)?.readText()?.contains(title) == true }
        runBlocking(Dispatchers.Main) {
            delay(1500) // the library loads
            library.review.enable(true)
            lan.pair(code)
            until("the computer's list") { lan.state is LanState.Review || lan.state is LanState.Failed }
            val review = lan.state as? LanState.Review ?: throw AssertionError(lan.state.toString())
            assertEquals(2, review.wire)
            val offers = review.offers.filter { it.title.contains(run1) }
            assertEquals(2, offers.size)
            assertTrue("on for a new pair", review.prefs.dictBundles)
            assertTrue(review.dictionaries.any { it.label.contains(run1) })
            val seen = hashSetOf<SyncStep>()
            suspend fun history() = withContext(Dispatchers.IO) { library.history.status("zh").getInt("events") }
            val historyBefore = history()
            lan.send(
                download = offers.map { LanChoice(it.id, file = true, shelf = true) },
                upload = emptyList(),
                downloadSettings = LanSettingsChoice(), uploadSettings = LanSettingsChoice(),
                downloadSessions = false, uploadSessions = false,
                appDark = false, rememberDesktop = true, prefs = review.prefs.copy(progress = 15),
            )
            until("the first sync", 120) {
                SyncJobs.current?.progress?.let { if (it.done > 0) seen.add(it.step) }
                lan.state !is LanState.Transferring
            }
            val done = lan.state as? LanState.Finished ?: throw AssertionError(lan.state.toString())
            assertEquals(emptyList<String>(), done.phone.errors + done.desktop.errors)
            // The answers of the computer, whose checksums broke the sync up to 2026.12.28.00.
            assertTrue("${done.phone.reviewItems} flashcard entries", done.phone.reviewItems >= arg("reviews").toInt())
            assertTrue("showed how far it is", SyncStep.Receiving in seen)
            assertTrue("${history()} entries", history() - historyBefore >= arg("history").toInt())
            assertTrue(offers.all { o -> library.books.any { it.id == o.id } })
            // One came with a cover chosen on the computer. The other gets one here.
            val (green, plain) = offers.sortedBy { it.title }.map { it.id }
            fun cover(id: String) = library.books.first { it.id == id }.takeIf { it.coverAt > 0 && it.coverFile.isFile }?.let {
                android.graphics.BitmapFactory.decodeFile(it.coverFile.path).run { getPixel(width / 2, height / 2) }
            }
            until("the cover from the computer") { cover(green)?.let { android.graphics.Color.green(it) > 200 } == true }
            assertEquals(null, cover(plain))
            val picture = java.io.ByteArrayOutputStream().also {
                android.graphics.Bitmap.createBitmap(400, 600, android.graphics.Bitmap.Config.ARGB_8888)
                    .apply { eraseColor(android.graphics.Color.BLUE) }.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
            }.toByteArray()
            val blue = io.github.caocaochan.hanstat.readerbridge.CoverPicture.read(picture).use { it.choice(app.filesDir.path, null, it.start(false), false) }
            library.editBook(plain, BookEdit(title = "$run1 renamed", author = "Phone", cover = blue))
            until("the cover chosen here") { cover(plain)?.let { android.graphics.Color.blue(it) > 200 } == true }
            val big = requireNotNull(dictionary("$run1 big"))
            assertEquals(arg("bytes").toLong(), File(big, "gloss.bin").length())
            val paired = lan.pairedDesktops.single()
            assertTrue(paired.wire == 2 && paired.lastSyncMs > 0 && SyncResults.all.getValue(paired.desktopId).ok)

            // The computer has a second dictionary by now, or soon. This is an ordinary "Sync now".
            until("the second dictionary") {
                lan.syncNow(lan.pairedDesktops.single())
                delay(100)
                until("a sync to end") { SyncJobs.jobs.isEmpty() }
                assertEquals(emptyMap<String, String>(), lan.peerErrors)
                SyncResults.all.getValue(paired.desktopId).let { assertTrue(it.text, it.ok) }
                delay(200)
                withContext(Dispatchers.IO) { dictionary("$run1 later") } != null
            }
            // A choice made here is the computer's too.
            lan.updatePeerPrefs(paired.desktopId) { it.copy(customFonts = !it.customFonts) }
            delay(300)
            val fonts = lan.pairedDesktops.single().prefs.customFonts
            lan.syncNow(lan.pairedDesktops.single())
            delay(100)
            until("the last sync") { SyncJobs.jobs.isEmpty() }
            assertEquals(fonts, lan.pairedDesktops.single().prefs.customFonts)
            assertEquals(null, lan.pairedDesktops.single().differed)
            assertEquals(emptyMap<String, String>(), lan.peerErrors)

            lan.forgetDesktop(lan.pairedDesktops.single())
            until("the pairing to be gone") { lan.pairedDesktops.isEmpty() }
            delay(1500) // the computer hears of it
        }
        tidy()
    }

    /** `lan_phone_replaced`: a book gets another file on the computer, then its first one again here. */
    @Test fun followsReplacements() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("old") != null && app.packageName.endsWith(".scratch"))
        fun arg(name: String) = requireNotNull(args.getString(name))
        val code = LanCode("127.0.0.1", arg("port").toInt(), arg("pin").hexToByteArray(), arg("token"))
        val old = arg("old")
        LanPeerStore(app).run { list().forEach { remove(it.desktopId) } }
        // What an earlier run that failed left behind, in the scratch app only.
        PrivateLibrary(app).run { readBooks().filter { it.title.matches(Regex("run\\d+ 旅途")) }.forEach(::delete) }
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(app) }
        val lan = library.lan
        val first = File(app.cacheDir, "first.txt")
        runBlocking(Dispatchers.Main) {
            until("the Library") { library.ready && library.vocabulary !== VocabularyState.NotLoaded }
            lan.pair(code)
            until("the computer's list") { lan.state is LanState.Review || lan.state is LanState.Failed }
            val review = lan.state as? LanState.Review ?: throw AssertionError(lan.state.toString())
            lan.send(
                download = listOf(LanChoice(old, file = true, shelf = true)), upload = emptyList(),
                downloadSettings = LanSettingsChoice(), uploadSettings = LanSettingsChoice(),
                downloadSessions = false, uploadSessions = false,
                appDark = false, rememberDesktop = true, prefs = review.prefs,
            )
            until("the first sync") { lan.state !is LanState.Transferring }
            assertTrue(lan.state.toString(), lan.state is LanState.Finished)
            val was = library.books.single { it.id == old }
            fun text(book: ImportedBook, spine: Int) = book.open().use { it.chapter(spine.toUInt()).text }
            val at = was.chapterTitles.entries.first { "第9章" in it.value }.key
            val passage = text(was, at).substring(400, 430)
            withContext(Dispatchers.IO) {
                was.document.copyTo(first, overwrite = true)
                ReaderSavedItems.mergeBookSavedItems(app, was.positionKey, listOf(
                    ReaderSavedItem(ReaderPosition(at, 400), 430, passage, arg("run"), "note-${arg("run")}", System.currentTimeMillis()),
                ))
            }
            suspend fun sync() {
                lan.syncNow(lan.pairedDesktops.single())
                delay(100)
                until("a sync to end") { SyncJobs.jobs.isEmpty() }
                assertEquals(emptyMap<String, String>(), lan.peerErrors)
            }
            until("the second file") {
                sync()
                delay(400)
                library.books.none { it.id == old }
            }
            val new = library.books.single { it.id == library.movedBooks[old] }
            val note = withContext(Dispatchers.IO) { ReaderSavedItems.readBookSavedItems(app, new.positionKey) }.single()
            assertEquals(at + 1, note.position.chapter)
            assertEquals(passage, text(new, note.position.chapter).substring(note.position.offset, note.endOffset))

            library.replaceFile(new, android.net.Uri.fromFile(first))
            until("the comparison") { library.replacement?.run { found != null || error != null } == true }
            library.confirmReplacement()
            until("the first file") { library.replacement == null }
            assertEquals(listOf(old), library.books.filter { it.id == old || it.id == new.id }.map { it.id })
            sync()
            delay(2500)
            sync()
            assertEquals(listOf(old), library.books.filter { it.id == old || it.id == new.id }.map { it.id })
            lan.forgetDesktop(lan.pairedDesktops.single())
            until("the pairing to be gone") { lan.pairedDesktops.isEmpty() }
            delay(1500)
            val book = library.books.single { it.id == old }
            ReaderSavedItems.savedFile(app, book.positionKey).delete()
            PrivateLibrary(app).delete(book)
        }
        first.delete()
    }

    /**
     * The dictionaries of a real computer (`lan_phone_real_dictionaries`), with the screen off: stopped
     * by the user, broken off by the computer, then finished.
     */
    @Test fun realDictionaries() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("dictionaries") != null && app.packageName.endsWith(".scratch"))
        fun arg(name: String) = requireNotNull(args.getString(name))
        val code = LanCode("127.0.0.1", arg("port").toInt(), arg("pin").hexToByteArray(), arg("token"))
        val root = File(app.filesDir, "dictionaries")
        fun dirs() = root.listFiles().orEmpty().filter { File(it, "meta.json").isFile }.toSet()
        fun shell(command: String) = run.uiAutomation.executeShellCommand(command).close()
        LanPeerStore(app).run { list().forEach { remove(it.desktopId) } }
        val before = dirs()
        val bytes = arg("bytes").toLong()
        fun say(what: String) = android.util.Log.i("LanPhoneTest", what)
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(app) }
        val lan = library.lan
        try {
            runBlocking(Dispatchers.Main) {
                delay(1500)
                lan.pair(code)
                until("the computer's list") { lan.state is LanState.Review || lan.state is LanState.Failed }
                val review = lan.state as? LanState.Review ?: throw AssertionError(lan.state.toString())
                assertEquals(arg("dictionaries").toInt(), review.dictionaries.size)
                shell("input keyevent KEYCODE_SLEEP")
                lan.send(
                    download = emptyList(), upload = emptyList(),
                    downloadSettings = LanSettingsChoice(), uploadSettings = LanSettingsChoice(),
                    downloadSessions = false, uploadSessions = false,
                    appDark = false, rememberDesktop = true, prefs = review.prefs,
                )
                fun moved() = SyncJobs.current?.progress?.takeIf { it.step == SyncStep.Receiving }
                until("a fifth of it", 600) { (moved()?.done ?: 0) > bytes / 5 }
                say("stopped by the user at ${SyncJobs.current?.text}")
                SyncJobs.cancel(SyncJobs.current!!.key)
                until("the sync to stop", 10) { SyncJobs.jobs.isEmpty() }
                val peer = lan.pairedDesktops.single()
                val part = dirs().size - before.size
                assertTrue("kept what had arrived: $part", part > 0)

                // The computer goes away in the middle.
                delay(1500)
                lan.syncNow(lan.pairedDesktops.single())
                until("the second try") { moved() != null }
                assertTrue("not from the start", moved()!!.total < bytes - bytes / 10)
                var last = 0L to System.currentTimeMillis()
                until("the computer to go", 600) {
                    val done = moved()?.done ?: last.first
                    if (done != last.first) last = done to System.currentTimeMillis()
                    SyncJobs.jobs.isEmpty()
                }
                val waited = System.currentTimeMillis() - last.second
                val broken = SyncResults.all.getValue(peer.desktopId)
                say("after $waited ms: ${broken.text}")
                assertTrue(broken.text, !broken.ok)
                assertTrue("told after $waited ms", waited < 10_000)

                until("the computer to be back", 60) {
                    lan.syncNow(lan.pairedDesktops.single())
                    delay(1000)
                    moved() != null
                }
                val rest = moved()!!.total
                say("the rest: ${syncSize(rest)} of ${syncSize(bytes)}")
                assertTrue("not from the start", rest < bytes / 2 + bytes / 4)
                until("all of them", 900) { SyncJobs.jobs.isEmpty() }
                SyncResults.all.getValue(peer.desktopId).let {
                    say(it.text)
                    assertTrue(it.text, it.ok)
                    assertEquals(emptyList<String>(), it.problems)
                }
                val new = withContext(Dispatchers.IO) { dirs() - before }
                assertEquals(arg("dictionaries").toInt(), new.size)
                val size = withContext(Dispatchers.IO) {
                    new.sumOf { d -> d.walk().filter { it.isFile }.sumOf { it.length() } }
                }
                assertTrue("$size of $bytes", size >= bytes * 99 / 100)
                until("the list", 60) { library.dictionaries.size >= new.size }

                lan.forgetDesktop(lan.pairedDesktops.single())
                until("the pairing to be gone") { lan.pairedDesktops.isEmpty() }
                delay(1500)
            }
        } finally {
            shell("input keyevent KEYCODE_WAKEUP")
            // Only what this test brought, in the scratch app.
            (dirs() - before).forEach { it.deleteRecursively() }
        }
    }

    /** A computer with 2026.12.22.01, which knows neither `wire` nor the shared choices. */
    @Test fun olderComputer() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue(args.getString("older") != null && app.packageName.endsWith(".scratch"))
        fun arg(name: String) = requireNotNull(args.getString(name))
        val code = LanCode("127.0.0.1", arg("port").toInt(), arg("pin").hexToByteArray(), arg("token"))
        val root = File(app.filesDir, "dictionaries")
        fun dictionary() = root.listFiles().orEmpty()
            .firstOrNull { File(it, "meta.json").takeIf(File::isFile)?.readText()?.contains(arg("run")) == true }
        LanPeerStore(app).run { list().forEach { remove(it.desktopId) } }
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(app) }
        val lan = library.lan
        runBlocking(Dispatchers.Main) {
            delay(1500)
            lan.pair(code)
            until("the computer's list") { lan.state is LanState.Review || lan.state is LanState.Failed }
            val review = lan.state as? LanState.Review ?: throw AssertionError(lan.state.toString())
            assertEquals(0, review.wire)
            val offers = review.offers.filter { it.title.contains(arg("run")) }
            assertEquals(2, offers.size)
            lan.send(
                download = offers.map { LanChoice(it.id, file = true, shelf = true) }, upload = emptyList(),
                downloadSettings = LanSettingsChoice(), uploadSettings = LanSettingsChoice(),
                downloadSessions = true, uploadSessions = true,
                appDark = false, rememberDesktop = true, prefs = review.prefs.copy(dictBundles = true),
            )
            until("the first sync") { lan.state !is LanState.Transferring }
            val done = lan.state as? LanState.Finished ?: throw AssertionError(lan.state.toString())
            assertEquals(emptyList<String>(), done.phone.errors + done.desktop.errors)
            assertTrue(offers.all { o -> library.books.any { it.id == o.id } })
            // The computer turns dictionaries on as well.
            repeat(4) {
                lan.syncNow(lan.pairedDesktops.single())
                delay(200)
                until("a sync to end") { SyncJobs.jobs.isEmpty() }
                SyncResults.all.getValue(lan.pairedDesktops.single().desktopId).let { assertTrue(it.text, it.ok) }
            }
            assertTrue("the dictionary", withContext(Dispatchers.IO) { dictionary() } != null)
            lan.forgetDesktop(lan.pairedDesktops.single())
            until("the pairing to be gone") { lan.pairedDesktops.isEmpty() }
            delay(1500)
        }
        dictionary()?.deleteRecursively()
    }
}
