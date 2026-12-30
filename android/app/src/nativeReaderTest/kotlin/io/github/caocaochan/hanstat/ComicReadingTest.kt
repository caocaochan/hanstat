package io.github.caocaochan.hanstat

import android.app.Application
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.Log
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.ComicProgress
import io.github.caocaochan.hanstat.readerbridge.ComicShelf
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Reads a comic without a screen: push any with ten or more pages to `/data/local/tmp/yedu-comics/read.cbz`. */
@RunWith(AndroidJUnit4::class)
class ComicReadingTest {
    private val file = File("/data/local/tmp/yedu-comics/read.cbz")
    private val app = InstrumentationRegistry.getInstrumentation().targetContext
    private val root = File(app.cacheDir, "comic-reading-test")
    private val context = object : Application() {
        init { attachBaseContext(app) }
        override fun getFilesDir() = File(root, "data").apply { mkdirs() }
        override fun getCacheDir() = File(root, "cache").apply { mkdirs() }
        override fun getDatabasePath(name: String) = File(root, "databases/$name").apply { parentFile?.mkdirs() }
        override fun getApplicationContext() = this
        override fun getSharedPreferences(name: String, mode: Int) = app.getSharedPreferences("comic-test-$name", mode)
    }
    private val quiet = object : ComicProgress {
        override fun report(done: ULong, total: ULong) = true
    }

    private fun fd() = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).detachFd()

    @After
    fun clean() {
        root.deleteRecursively()
        app.deleteSharedPreferences("comic-test-comic_reader")
    }

    @Test
    fun pagesTurnAndStayInMemoryLimits(): Unit = runBlocking {
        assumeTrue("Push a comic first", file.isFile)
        root.deleteRecursively()
        val shelf = ComicShelf(File(context.filesDir.path).path, File(context.cacheDir, "comics").path)
        val comic = shelf.add(fd(), "read.cbz", "content://test/read.cbz", quiet).comic
        val began = SystemClock.elapsedRealtime()
        val library = withContext(Dispatchers.Main) { OfflineLibraryModel(context) }
        val highlight = ComicHighlighter(library, context)
        val reading = withContext(Dispatchers.IO) {
            ComicReading(
                comic, null, shelf.open(comic.id, fd(), quiet), ComicStore(context), ComicOcrStore(context), ComicReaderSettingsStore(context),
                context, CoroutineScope(SupervisorJob()), 2.6f, highlight,
            )
        }
        suspend fun until(what: String, done: () -> Boolean) = withTimeout(20_000) {
            val start = SystemClock.elapsedRealtime()
            while (!done()) delay(1)
            (SystemClock.elapsedRealtime() - start).also { Log.i("YeduComicReading", "$what: $it ms") }
        }
        fun ready(page: Int) = reading.pictures[page]?.let { it.tiles.size == it.count } == true
        fun held() = reading.pictures.values.sumOf { p -> p.tiles.values.sumOf { it.allocationByteCount.toLong() } }
        withContext(Dispatchers.Main) {
            reading.start()
            reading.resize(Size(1008f, 2244f))
            until("first page drawn from memory") { ready(0) }
            Log.i("YeduComicReading", "open to first page: ${SystemClock.elapsedRealtime() - began} ms, ${comic.pages} pages")
            val waits = (1 until minOf(reading.count, 30)).map { page ->
                delay(250)
                val prepared = ready(page)
                assertTrue(reading.turn(right = !reading.rightToLeft, animate = false))
                assertEquals(page, reading.page)
                until("page $page") { ready(page) }
                assertTrue("${held() shr 20} MB", held() <= 160L shl 20)
                prepared
            }
            Log.i("YeduComicReading", "${waits.count { it }} of ${waits.size} pages were ready, ${held() shr 20} MB held")
            assertTrue(waits.count { it } >= waits.size - 2)

            // Zoomed in, the page moves and gets sharper; then out again.
            reading.toggleZoom(Offset(500f, 1100f))
            assertTrue(reading.zoomed)
            delay(400)
            until("sharper") { ready(reading.page) }
            assertEquals(Offset.Zero, reading.drag(Offset(-40f, 0f)))
            reading.toggleZoom(Offset(500f, 1100f))
            assertFalse(reading.zoomed)

            // To a panel and back, in a page and in a strip, whose own zoom is kept.
            for (mode in listOf(ComicMode.Single, ComicMode.Strip)) {
                reading.change(reading.comic.copy(mode = mode.tag))
                val spots = (1..19).flatMap { y -> listOf(0.25f, 0.5f, 0.75f).map { x -> Offset(1008f * x, 2244f * y / 20) } }
                until("a panel in $mode") { spots.any { reading.panelAt(it) != null } }
                fun at() = reading.places().map { listOf(it.page.toFloat(), it.x0, it.y0, it.x1, it.y1) }
                val (page, place) = reading.page to at()
                reading.approach(spots.firstNotNullOf(reading::panelAt), animate = false)
                assertTrue(reading.nearPanel && reading.zoomed)
                until("sharper panel") { reading.shown.all(::ready) }
                reading.withdraw(animate = false)
                assertFalse(reading.nearPanel || reading.zoomed)
                assertEquals(page, reading.page)
                assertEquals(place, at())

                // Pinched, then to a panel: back to the whole page at once.
                reading.zoom(1.3f, Offset(500f, 1100f))
                val panel = spots.firstNotNullOfOrNull(reading::panelAt)
                if (panel != null) reading.approach(panel, animate = false)
                assertTrue(reading.zoomed)
                reading.resetZoom(animate = false)
                assertFalse(reading.nearPanel || reading.zoomed)
                assertEquals(1f, reading.settings.stripZoom)
            }

            // The same page in every mode, and back.
            val page = reading.page
            for (mode in listOf(ComicMode.Spread, ComicMode.Strip, ComicMode.Single)) {
                reading.change(reading.comic.copy(mode = mode.tag))
                assertTrue("$mode", page in reading.shown)
                until("$mode") { reading.shown.all(::ready) }
            }
            reading.change(reading.comic.copy(mode = ComicMode.Strip.tag))
            reading.jump(3)
            reading.drag(Offset(0f, -300f))
            val (at, down) = reading.place()
            assertTrue("$at $down", at == 3 && down > 0f)
            reading.close()
        }
        delay(500)
        val saved = requireNotNull(shelf.get(comic.id))
        assertEquals(3u, saved.page)
        assertEquals("strip", saved.mode)
    }
}
