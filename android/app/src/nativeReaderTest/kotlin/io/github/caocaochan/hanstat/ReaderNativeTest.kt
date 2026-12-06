package io.github.caocaochan.hanstat

import android.content.ContextWrapper
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.TextEncoding
import io.github.caocaochan.hanstat.readerbridge.TextLanguage
import java.io.File
import java.nio.file.Files
import java.util.Base64
import java.util.UUID
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import kotlinx.coroutines.runBlocking

@RunWith(AndroidJUnit4::class)
class ReaderNativeTest {
    private val cacheDir = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir

    @Test
    fun epubPositionsRoundTripFromSharedChapterTree() {
        val file = File.createTempFile("reader-position-", ".epub", cacheDir)
        try {
            writeEpub(file)
            val book = ReaderBook.open(file.path, TextEncoding.AUTO, TextLanguage.AUTO)
            try {
                assertEquals(2u, book.info().chapterCount)
                val chapter = book.chapter(0u)
                val ruby = chapter.ruby.single()
                assertEquals("𠀀", chapter.text.substring(ruby.start.toInt(), ruby.end.toInt()))
                assertEquals("hē", ruby.reading)
                assertEquals(chapter.text.indexOf("𠀀", chapter.text.indexOf("𠀀") + 2), ruby.start.toInt())
                val fragment = requireNotNull(book.fragmentOffset(0u, "fog")).toInt()
                assertEquals(chapter.text.indexOf("進"), fragment)
                assertTrue(requireNotNull(book.sourceExcerpt(book.sourcePosition(0u, fragment.toUInt())!!)).contains("進 雾"))
                assertNotNull(book.cover())

                val source = requireNotNull(book.sourcePosition(0u, ruby.start + 1u))
                assertEquals(ruby.start, book.utf16Offset(source))
                for (offset in 0u..chapter.text.codePointCount(0, chapter.text.length).toUInt()) {
                    val locator = SourcePosition(0u, offset)
                    val position = requireNotNull(book.utf16Offset(locator))
                    assertEquals(locator, book.sourcePosition(0u, position))
                }

                val hit = book.find("进雾", 10u).single()
                assertEquals(0u, hit.spine)
                val hitStart = requireNotNull(book.utf16Offset(SourcePosition(hit.spine, hit.start))).toInt()
                val hitEnd = requireNotNull(book.utf16Offset(SourcePosition(hit.spine, hit.end))).toInt()
                assertEquals("進 雾", chapter.text.substring(hitStart, hitEnd))

                assertEquals("art.png", book.chapter(1u).images.single().path)
                assertEquals(SourcePosition(1u, 0u), book.sourcePosition(1u, 0u))
                assertEquals(0u, book.utf16Offset(SourcePosition(1u, 0u)))
            } finally {
                book.destroy()
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun offlineLibraryImportsAndDeduplicatesByBytesAndRetainsTheSourcePlace() = runBlocking {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val home = Files.createTempDirectory(cacheDir.toPath(), "offline-reader-test").toFile()
        val preferences = "offline_reader_test_${UUID.randomUUID()}"
        val context = object : ContextWrapper(target) {
            override fun getFilesDir(): File = home
            override fun getSharedPreferences(name: String, mode: Int) = target.getSharedPreferences(preferences, mode)
        }
        try {
            val input = File(home, "Original.epub").also(::writeEpub)
            val copy = input.copyTo(File(home, "Another name.epub"))
            val store = PrivateLibrary(context)
            val book = store.add(PendingImport(Uri.fromFile(input), input.name, ImportFormat.EPUB), ImportOptions())
            val duplicate = store.add(PendingImport(Uri.fromFile(copy), copy.name, ImportFormat.EPUB), ImportOptions())
            assertEquals(book.id, duplicate.id)
            assertTrue(input.delete())
            assertTrue(copy.delete())
            val position = book.open().use { reader ->
                val offset = requireNotNull(reader.fragmentOffset(0u, "fog"))
                requireNotNull(reader.sourcePosition(0u, offset))
            }
            val saved = ImportedPlace(position, 30, 1234L, newPlaceRevision(), null)
            store.savePlace(book, saved)
            val reopened = PrivateLibrary(context)
            val entry = reopened.readBooks().single()
            assertEquals(book.filename, entry.filename)
            assertEquals(saved, reopened.place(entry))
            entry.open().use { reader ->
                assertEquals(reader.fragmentOffset(0u, "fog"), reader.utf16Offset(saved.position))
            }
        } finally {
            target.deleteSharedPreferences(preferences)
            home.deleteRecursively()
        }
    }

    @Test
    fun txtReaderUsesExplicitInputsAndChapterPositions() {
        val file = File.createTempFile("reader-encoding-", ".txt", cacheDir)
        try {
            file.writeText("第一章 渡口\n\n她走在江边。\n\n第二章 灯火\n\n江面有灯。", Charsets.UTF_16LE)
            val book = ReaderBook.open(file.path, TextEncoding.UTF16_LE, TextLanguage.CHINESE)
            try {
                assertEquals(2u, book.info().chapterCount)
                assertTrue(book.chapter(1u).text.contains("江面有灯"))
                val match = book.find("江面", 1u).single()
                assertEquals(1u, match.spine)
                assertNotNull(book.utf16Offset(SourcePosition(1u, match.start)))
            } finally {
                book.destroy()
            }
        } finally {
            file.delete()
        }
    }

    private fun writeEpub(file: File) {
        val entries = mapOf(
            "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
            "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>位置信标</dc:title><dc:language>zh-Hans</dc:language></metadata>
              <manifest><item id="a" href="chapter.xhtml" media-type="application/xhtml+xml"/>
              <item id="b" href="illustration.xhtml" media-type="application/xhtml+xml"/>
              <item id="img" href="art.png" properties="cover-image" media-type="image/png"/></manifest>
              <spine><itemref idref="a"/><itemref idref="b"/></spine></package>""",
            "chapter.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml">
              <body><p>门𠀀<ruby>𠀀<rt>hē</rt></ruby>e&#x301;</p><p id="fog">進 雾。</p></body></html>""",
            "illustration.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml">
              <body><img src="art.png" alt="渡口"/></body></html>""",
        )
        ZipOutputStream(file.outputStream()).use { zip ->
            entries.forEach { (name, content) ->
                zip.putNextEntry(ZipEntry(name))
                zip.write(content.toByteArray(Charsets.UTF_8))
                zip.closeEntry()
            }
            zip.putNextEntry(ZipEntry("art.png"))
            zip.write(Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg=="))
            zip.closeEntry()
        }
    }
}
