package io.github.caocaochan.hanstat

import android.content.ContextWrapper
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.ComicDocument
import io.github.caocaochan.hanstat.readerbridge.ComicDocuments
import io.github.caocaochan.hanstat.readerbridge.ComicProgress
import io.github.caocaochan.hanstat.readerbridge.ComicShelf
import io.github.caocaochan.hanstat.readerbridge.ReaderException
import java.io.File
import java.util.zip.ZipFile
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * One comic of every format on the device, in a folder of its own. The files come from
 * `write_samples` in `crates/comics/src/book_tests.rs`, pushed to `/data/local/tmp/yedu-comics`.
 */
@RunWith(AndroidJUnit4::class)
class ComicFilesTest {
    private val samples = File("/data/local/tmp/yedu-comics")
    private val app = InstrumentationRegistry.getInstrumentation().targetContext
    private val root = File(app.cacheDir, "comic-files-test")
    private val context = object : ContextWrapper(app) {
        override fun getFilesDir() = File(root, "data").apply { mkdirs() }
        override fun getCacheDir() = File(root, "cache").apply { mkdirs() }
    }
    private val quiet = object : ComicProgress {
        override fun report(done: ULong, total: ULong) = true
    }

    private fun fd(file: File) = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).detachFd()

    @Before
    fun start() {
        assumeTrue("Push the samples first", samples.isDirectory)
        root.deleteRecursively()
    }

    @After
    fun clean() {
        root.deleteRecursively()
    }

    @Test
    fun everyFormatOpensWithEveryPicture() {
        val shelf = ComicShelf(context.filesDir.path, context.cacheDir.path)
        val pages = listOf("zip.cbz", "tar.cbt", "seven.cb7", "rar.cbr").map { name ->
            val file = File(samples, name)
            val comic = shelf.add(fd(file), name, "content://test/$name", quiet).comic
            assertTrue(name, File(comic.cover).length() > 0)
            val book = shelf.open(comic.id, fd(file), quiet)
            for (page in 0u until book.pages()) {
                val start = System.nanoTime()
                val pixels = book.pixels(page)
                assertEquals(pixels.width.toInt() * pixels.height.toInt() * 4, pixels.rgba.size)
                Log.i("YeduComicFiles", "$name $page ${pixels.width}x${pixels.height} ${(System.nanoTime() - start) / 1_000_000} ms")
            }
            book.close()
            comic.pages
        }
        assertEquals(1, pages.toSet().size)
        assertTrue(pages[0] >= 8u)
        val saved = requireNotNull(shelf.backup())
        val restored = ComicShelf(File(root, "other").path, context.cacheDir.path)
        assertNull(restored.backup())
        restored.restore(saved, false)
        assertEquals(shelf.list().map { it.id }.toSet(), restored.list().map { it.id }.toSet())
    }

    @Test
    fun foldersOpenAndDamagedFilesOnlyFail() {
        val shelf = ComicShelf(context.filesDir.path, context.cacheDir.path)
        val folder = File(root, "folder").apply { mkdirs() }
        ZipFile(File(samples, "zip.cbz")).use { zip ->
            for (entry in zip.entries()) if (!entry.isDirectory) {
                File(folder, entry.name.substringAfterLast('/')).outputStream().use { zip.getInputStream(entry).copyTo(it) }
            }
        }
        val files = requireNotNull(folder.listFiles()).toList()
        val list = files.map { ComicDocument(it.name, it.length().toULong()) }
        val documents = object : ComicDocuments {
            override fun open(index: UInt) = fd(files[index.toInt()])
        }
        val comic = shelf.addFolder(list, documents, "folder", "content://test/folder", quiet).comic
        assertEquals(comic.pages, shelf.openFolder(comic.id, list, documents).pages())

        val whole = File(samples, "rar.cbr").readBytes()
        val damaged = File(root, "damaged.cbr").apply { writeBytes(whole.copyOf(40)) }
        assertThrows(ReaderException::class.java) { shelf.add(fd(damaged), "damaged.cbr", "x", quiet) }
        assertThrows(ReaderException::class.java) { shelf.add(-1, "gone.cbz", "x", quiet) }
        assertEquals(1, shelf.list().size)
    }

    /** A file whose permission cannot be kept, as another app lends it. */
    @Test
    fun aLentFileIsCopiedAndItsCopyRemoved() {
        val store = ComicStore(context)
        val lent = File(root, "本 第2巻.cbz").apply { parentFile?.mkdirs() }
        File(samples, "zip.cbz").copyTo(lent)
        val uri = Uri.fromFile(lent)
        assertNull(store.add(uri))
        val waiting = store.needsCopy(uri)
        assertEquals(lent.length(), waiting.bytes)
        val comic = store.addCopy(waiting).comic
        assertTrue(comic.copied && lent.delete())
        assertEquals("Volume 2", comic.volume)
        assertEquals(comic.pages, store.open(comic).use { it.pages() })
        val backup = File(root, "backup").apply { mkdirs() }
        assertTrue(requireNotNull(store.writeBackup(backup)).isFile)
        store.remove(comic)
        assertFalse(File(comic.location).exists())
        assertTrue(store.list().isEmpty())
        assertNull(store.writeBackup(backup))
        store.readBackup(backup, replace = false)
        assertEquals(comic.id, store.list().single().id)
    }
}
