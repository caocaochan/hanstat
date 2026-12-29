package io.github.caocaochan.hanstat

import android.app.Application
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.CoverPicture
import io.github.caocaochan.hanstat.readerbridge.coverPlain
import io.github.caocaochan.hanstat.readerbridge.coverSame
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Writes to the Library, so it runs only in the scratch app. */
class EditBookTest {
    private val run = InstrumentationRegistry.getInstrumentation()
    private val target = run.targetContext

    private fun picture(color: Int, width: Int = 400, height: Int = 600): ByteArray {
        val image = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
        return ByteArrayOutputStream().also { image.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    private fun epub(name: String, chapters: Int) = File(target.cacheDir, name).apply {
        ZipOutputStream(outputStream()).use { zip ->
            fun put(path: String, bytes: ByteArray) {
                zip.putNextEntry(ZipEntry(path))
                zip.write(bytes)
                zip.closeEntry()
            }
            put("mimetype", "application/epub+zip".toByteArray())
            put(
                "META-INF/container.xml",
                """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="a.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""".toByteArray(),
            )
            val all = 1..chapters
            put(
                "a.opf",
                """<package version="3.0" unique-identifier="i" xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">edit-test</dc:identifier><dc:title>渡口 第2卷</dc:title><dc:creator>沈灯</dc:creator><dc:language>zh</dc:language></metadata><manifest><item id="c" href="c.png" media-type="image/png" properties="cover-image"/>${all.joinToString("") { """<item id="p$it" href="p$it.xhtml" media-type="application/xhtml+xml"/>""" }}</manifest><spine>${all.joinToString("") { """<itemref idref="p$it"/>""" }}</spine></package>""".toByteArray(),
            )
            put("c.png", picture(Color.RED))
            for (n in all) put("p$n.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"><head><title>$n</title></head><body><p>江面起雾时，渡口就只剩下那盏灯了。$n</p></body></html>""".toByteArray())
        }
    }

    private fun middle(cover: File): Int = BitmapFactory.decodeFile(cover.path).let { it.getPixel(it.width / 2, it.height / 2) }

    @Test
    fun editsStayAndCanBeUndone() = runBlocking {
        assumeTrue(target.packageName.endsWith(".scratch"))
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(target.applicationContext as Application) }
        suspend fun until(what: String, done: () -> Boolean) = try {
            withTimeout(30_000) { while (!withContext(Dispatchers.Main) { done() }) delay(30) }
        } catch (failure: kotlinx.coroutines.TimeoutCancellationException) {
            throw AssertionError("Waited in vain: $what", failure)
        }
        until("the Library") { library.ready }
        var last = library.importRebuiltEdition(epub("one.epub", 2), "edit-test.epub", null) { null }
        try {
            fun book(id: String = last.id) = library.books.first { it.id == id }
            assertEquals(listOf("渡口 第2卷", "沈灯", 0L), book().run { listOf(title, author, coverAt) })
            assertTrue("a series from the title", library.isSeriesFromTitle(book()))
            assertTrue(Color.red(middle(book().coverFile)) > 200)

            // Everything at once, with a green picture.
            val files = target.filesDir.path
            val green = CoverPicture.read(picture(Color.GREEN, 900, 600)).use { it.choice(files, null, it.start(false), false) }
            withContext(Dispatchers.Main) { library.editBook(last.id, BookEdit("灯下", "", BookSeries("夜航", 15), green)) }
            until("the new cover") { library.edited != null && book().coverAt > 0 }
            val changed = book()
            assertEquals(listOf("灯下", "", "夜航", 15), changed.run { listOf(title, author, series, seriesIndexTenths) })
            assertEquals(listOf<String?>("渡口 第2卷", "沈灯"), changed.run { listOf(fileTitle, fileAuthor) })
            assertTrue(Color.green(middle(changed.coverFile)) > 200 && Color.red(middle(changed.coverFile)) < 60)
            assertTrue("the book's own cover stays", changed.ownCover.isFile)
            // Reads its records from the disk.
            assertEquals(changed, PrivateLibrary(target).readBooks().first { it.id == last.id })

            // What is sent, and what an older choice from another device does.
            val sent = library.shelfMeta(changed)
            assertEquals(listOf("灯下", ""), listOf(sent.title, sent.author))
            assertTrue(coverSame(green, sent.cover) && sent.authorAt > 0)
            library.applyShelf(last.id, sent.copy(title = "old", titleAt = 5, author = "old", authorAt = 5, cover = null))
            assertEquals(listOf("灯下", ""), book().run { listOf(title, author) })

            // Another language reads the file again.
            library.applyOptions(last.id, changed.options.copy(language = ImportLanguage.Traditional), System.currentTimeMillis())
            assertEquals(listOf("灯下", "", "夜航"), book().run { listOf(title, author, series) })

            // A new edition of the book takes all of it along.
            val undo = requireNotNull(library.edited)
            val next = library.importRebuiltEdition(epub("two.epub", 3), "edit-test.epub", last.id) { it }
            assertTrue(next.id != last.id)
            last = next
            until("the cover of the new edition") { book().coverAt > 0 }
            assertEquals(listOf("灯下", "", "夜航", 15), book().run { listOf(title, author, series, seriesIndexTenths) })
            assertTrue(Color.green(middle(book().coverFile)) > 200)
            assertEquals("Book updated", undo.text)

            // A title card has no picture, and the original comes back.
            withContext(Dispatchers.Main) {
                library.edited = null
                library.editBook(last.id, BookEdit(cover = coverPlain(true)))
            }
            until("the title card") { library.edited != null && !book().coverFile.isFile }
            assertEquals("Cover changed", library.edited?.text)
            withContext(Dispatchers.Main) { library.edited?.undo?.invoke() }
            until("the picture again") { book().coverFile.let { it.isFile && Color.green(middle(it)) > 200 } }
            withContext(Dispatchers.Main) { library.editBook(last.id, BookEdit(title = "渡口 第3卷", cover = coverPlain(false))) }
            until("the original") { book().coverFile == book().ownCover }
            assertTrue(Color.red(middle(book().coverFile)) > 200)
            assertEquals("a chosen series stays", "夜航", book().series)
            assertNull(last.directory.listFiles { f -> f.name.startsWith("cover-") }?.firstOrNull())
        } finally {
            PrivateLibrary(target).delete(last)
        }
        assertFalse(last.directory.exists())
    }
}
