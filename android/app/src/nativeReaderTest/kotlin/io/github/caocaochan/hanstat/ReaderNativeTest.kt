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
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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

    @Test
    fun mixedContentEpubPreservesIllustrationsRulesAndParagraphStyles() {
        val file = File.createTempFile("reader-mixed-", ".epub", cacheDir)
        try {
            writeMixedEpub(file)
            ReaderBook.open(file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val session = NativeBookSession(reader)
                val chapter = session.chapter("第一章", 0)
                val source = requireNotNull(chapter.source)
                assertEquals(4, chapter.paragraphs.size)
                assertEquals(2, source.illustrations.size)
                assertEquals(1, source.rules.size)
                assertTrue(source.illustrations.all { it.bitmap.width > 0 && it.bitmap.height > 0 })

                val quoteStart = source.starts[2]
                assertEquals(quoteStart, source.illustrations[0].offset)
                assertEquals(quoteStart, source.rules[0])
                assertTrue(source.illustrations[1].offset >= source.starts[3])

                assertTrue(source.paragraphStyles[0]?.heading == true)
                assertFalse(source.paragraphStyles[0]?.indent == true)
                assertTrue(source.paragraphStyles[1]?.indent == true)
                assertTrue(source.paragraphStyles[2]?.quote == true)
                assertEquals(io.github.caocaochan.hanstat.readerbridge.TextAlign.CENTER, source.paragraphStyles[3]?.align)
                assertFalse(source.paragraphStyles[3]?.indent == true)
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun shelfMetadataAndLanPortableSettingsRoundTrip() = runBlocking {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val home = Files.createTempDirectory(cacheDir.toPath(), "shelf-lan-test").toFile()
        val preferences = "shelf_lan_test_${UUID.randomUUID()}"
        val context = object : ContextWrapper(target) {
            override fun getFilesDir(): File = home
            override fun getSharedPreferences(name: String, mode: Int) = target.getSharedPreferences(preferences, mode)
        }
        try {
            val input = File(home, "SeriesBook.epub").also(::writeEpub)
            val store = PrivateLibrary(context)
            val book = store.add(PendingImport(Uri.fromFile(input), input.name, ImportFormat.EPUB), ImportOptions())
            val updated = store.updateShelf(book, title = "雾渡 精校版", series = "江南夜行", seriesIndexTenths = 25, read = true)
            assertEquals("雾渡 精校版", updated.title)
            assertEquals("江南夜行", updated.series)
            assertEquals(25, updated.seriesIndexTenths)
            assertTrue(updated.read)

            val reopened = PrivateLibrary(context).readBooks().single()
            assertEquals("雾渡 精校版", reopened.title)
            assertEquals("江南夜行", reopened.series)
            assertEquals(25, reopened.seriesIndexTenths)
            assertTrue(reopened.read)

            val manifestJson = JSONObject()
                .put("offers", JSONArray().put(
                    LanOffer(
                        id = book.id,
                        title = updated.title,
                        filename = updated.filename,
                        format = ImportFormat.EPUB,
                        bytes = null,
                        place = null,
                        options = null,
                        shelf = LanShelfMeta(updated.title, updated.series, updated.seriesIndexTenths, updated.read),
                    ).json(),
                ))
                .put("settings", LanPortableSettings(
                    direction = LanDirectionSettings(vertical = true, spread = false),
                    typography = LanTypographySettings(sansDefault = true, fontSize = 24, lineSpacingHundredths = 205, paragraphSpacingHundredths = 110, marginsHundredths = 145),
                    theme = LanThemeSettings("paper-dark", dark = true, paper = "#2c1f1b", ink = "#ede6d3"),
                ).json())
            val manifest = manifestJson.manifest()
            assertEquals(1, manifest.offers.size)
            assertEquals("江南夜行", manifest.offers.single().shelf?.series)
            assertEquals(true, manifest.settings.direction?.vertical)
            assertEquals(24, manifest.settings.typography?.fontSize)
            assertEquals("paper-dark", manifest.settings.theme?.id)

            val defaults = ReaderDefaultsStore(context)
            defaults.saveDirection(vertical = true, spread = false)
            defaults.saveTypography(ReaderFont.Sans, 24f, ReaderSpacing.Open, ReaderMargins.Wide)
            defaults.saveTheme(ReaderTheme.DarkPaper, "#2c1f1b", "#ede6d3", "paper-dark")
            val loaded = ReaderDisplayStore(context, book.id).get(defaults.get().layout.vertical)
            assertTrue(loaded.layout.vertical)
            assertEquals(ReaderFont.Sans, loaded.layout.font)
            assertEquals(24f, loaded.layout.fontSize, 0.01f)
            assertEquals(ReaderSpacing.Open, loaded.layout.spacing)
            assertEquals(ReaderMargins.Wide, loaded.layout.margins)
            assertEquals(ReaderTheme.DarkPaper, loaded.theme)

            // Verify pairing code validation (valid private IP, expired QR, public IP rejected).
            val hex64 = "a".repeat(64)
            val future = System.currentTimeMillis() / 1000 + 120
            val valid = LanCode.parse("yedu://pair?v=1&host=192.168.1.42&port=54321&cert=$hex64&token=$hex64&expires=$future")
            assertEquals("192.168.1.42", valid.host)
            assertEquals(54321, valid.port)
            assertTrue(runCatching {
                LanCode.parse("yedu://pair?v=1&host=192.168.1.42&port=54321&cert=$hex64&token=$hex64&expires=1")
            }.isFailure)
            assertTrue(runCatching {
                LanCode.parse("yedu://pair?v=1&host=8.8.8.8&port=54321&cert=$hex64&token=$hex64&expires=$future")
            }.isFailure)
        } finally {
            target.deleteSharedPreferences(preferences)
            home.deleteRecursively()
        }
    }

    @Test
    fun readingStatsPersistIdempotentlyAndMatchDesktopStreakRules() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dbName = "reading_stats_test_${UUID.randomUUID()}.db"
        try {
            assertEquals(5, countReadingChars("江面𠀀雾起！ABC 123", korean = false))
            assertEquals(4, countReadingChars("겨울 바다! 雾123", korean = true))

            val store = ReadingStatsStore(target, dbName)
            try {
                val today = 20_500L
                val s1 = ReadingSessionRecord("sess-1", "book-zh", "雾渡", false, today - 2, 100L, 200L, 120, 420, 4)
                val s2 = ReadingSessionRecord("sess-2", "book-ko", "겨울 바다", true, today - 1, 300L, 400L, 90, 310, 3)
                val s3 = ReadingSessionRecord("sess-3", "book-zh", "雾渡", false, today, 500L, 530L, 35, 110, 2)
                store.upsertSession(s1)
                store.upsertSession(s2)
                store.upsertSession(s3)
                // Replaying the same session ID must not double-count totals.
                store.upsertSession(s1)
                store.upsertSession(s3)

                // Today has <60s so yesterday's 2-day bilingual streak still holds.
                val beforeMinute = store.todaySummary(today)
                assertEquals(35, beforeMinute.secondsToday)
                assertEquals(110, beforeMinute.charsToday)
                assertEquals(2, beforeMinute.streakDays)

                // Updating the same session ID past 60s extends the streak to 3 without doubling.
                store.upsertSession(s3.copy(seconds = 75, chars = 240, pageTurns = 5))
                val afterMinute = store.todaySummary(today)
                assertEquals(75, afterMinute.secondsToday)
                assertEquals(240, afterMinute.charsToday)
                assertEquals(3, afterMinute.streakDays)
                assertEquals(3, afterMinute.longestStreakDays)

                val zhDays = store.dailyTotals(korean = false, startEpoch = today - 3, endEpoch = today)
                assertEquals(2, zhDays.size)
                assertEquals(75, zhDays[today]?.seconds)
                assertEquals("雾渡", zhDays[today]?.books?.single()?.bookTitle)

                val totals = store.bookTotals("book-zh")
                assertEquals(195, totals.seconds)
                assertEquals(660, totals.chars)
                assertEquals(9, totals.pageTurns)
                assertEquals(2, totals.sessions)
            } finally {
                store.close()
            }
        } finally {
            target.deleteDatabase(dbName)
        }
    }

    @Test
    fun nativeRendererPaginatesHorizontalVerticalSpreadsRubyAndMixedImages() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("reader-native-layout-", ".epub", cacheDir)
        try {
            writeMixedEpub(file)
            ReaderBook.open(file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val session = NativeBookSession(reader, "layout-test")
                val chapter = session.chapter("第一章", 0)
                val density = target.resources.displayMetrics.density
                val fontScale = target.resources.configuration.fontScale

                val horizontal = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified,
                    chapter = chapter,
                    fullPageBitmap = null,
                    widthPx = 1080,
                    heightPx = 1800,
                    density = density,
                    fontScale = fontScale,
                    layout = ReaderLayout(fontSize = 22f, vertical = false, spread = false, showRuby = true),
                )
                assertTrue(horizontal.pages.isNotEmpty())
                assertEquals(1, horizontal.pagesPerView)
                assertEquals(2, horizontal.pages.sumOf { it.images.size })
                assertTrue(horizontal.pages.any { page -> page.decorations.any { it.isRule } })
                assertTrue(horizontal.pages.any { page -> page.decorations.any { !it.isRule } })
                assertTrue(horizontal.pages.any { page -> page.lines.any { it.ruby.isNotEmpty() } })

                // Exact UTF-16 substring round-trip via laid-out lines.
                val source = requireNotNull(chapter.source)
                val secondParaStart = source.starts[1]
                val secondParaEnd = secondParaStart + chapter.paragraphs[1].length
                assertEquals(chapter.paragraphs[1], horizontal.textBetween(secondParaStart, secondParaEnd))

                // Cache hit returns identical LaidOutChapter instance.
                val cached = NativeReaderLayoutEngine.cachedLayout(
                    BookLanguage.Simplified, chapter, null, 1080, 1800, fontScale,
                    ReaderLayout(fontSize = 22f, vertical = false, spread = false, showRuby = true),
                )
                assertTrue(cached === horizontal)

                // Wide viewport enables two-page spreads.
                val wide = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified,
                    chapter = chapter,
                    fullPageBitmap = null,
                    widthPx = (1000 * density).toInt(),
                    heightPx = (700 * density).toInt(),
                    density = density,
                    fontScale = fontScale,
                    layout = ReaderLayout(fontSize = 20f, vertical = false, spread = true, showRuby = true),
                )
                assertEquals(2, wide.pagesPerView)

                // Vertical-rl pagination preserves images, rules, and ruby.
                val vertical = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified,
                    chapter = chapter,
                    fullPageBitmap = null,
                    widthPx = 1080,
                    heightPx = 1800,
                    density = density,
                    fontScale = fontScale,
                    layout = ReaderLayout(fontSize = 22f, vertical = true, spread = false, showRuby = true),
                )
                assertTrue(vertical.vertical)
                assertEquals(2, vertical.pages.sumOf { it.images.size })
                assertTrue(vertical.pages.any { page -> page.lines.any { it.ruby.isNotEmpty() } })
                assertEquals(chapter.paragraphs[1], vertical.textBetween(secondParaStart, secondParaEnd))

                // Verify NativePageView draws both horizontal and vertical layouts cleanly to Canvas.
                val basePalette = YeduPalette(
                    dark = false,
                    base = androidx.compose.ui.graphics.Color(0xFFF6EEE3),
                    mantle = androidx.compose.ui.graphics.Color(0xFFE6E9EF),
                    crust = androidx.compose.ui.graphics.Color(0xFFDCE0E8),
                    surface = androidx.compose.ui.graphics.Color(0xFFCCD0DA),
                    border = androidx.compose.ui.graphics.Color(0xFFBCC0CC),
                    text = androidx.compose.ui.graphics.Color(0xFF302723),
                    muted = androidx.compose.ui.graphics.Color(0xFF5C5F77),
                    accent = androidx.compose.ui.graphics.Color(0xFF1E66F5),
                    onAccent = androidx.compose.ui.graphics.Color(0xFFEFF1F5),
                    teal = androidx.compose.ui.graphics.Color(0xFF179299),
                    mauve = androidx.compose.ui.graphics.Color(0xFF8839EF),
                    red = androidx.compose.ui.graphics.Color(0xFFD20F39),
                )
                val palette = ReaderTheme.Paper.palette(basePalette, "#F6EEE3", "#302723")
                InstrumentationRegistry.getInstrumentation().runOnMainSync {
                    val view = NativePageView(target)
                    view.measure(
                        android.view.View.MeasureSpec.makeMeasureSpec(1080, android.view.View.MeasureSpec.EXACTLY),
                        android.view.View.MeasureSpec.makeMeasureSpec(1800, android.view.View.MeasureSpec.EXACTLY),
                    )
                    view.layout(0, 0, 1080, 1800)
                    val canvasBitmap = android.graphics.Bitmap.createBitmap(1080, 1800, android.graphics.Bitmap.Config.ARGB_8888)
                    try {
                        val canvas = android.graphics.Canvas(canvasBitmap)
                        view.show(horizontal, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, null, emptyList(), null, VocabularyOverlay())
                        view.draw(canvas)
                        view.show(vertical, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, null, emptyList(), null, VocabularyOverlay())
                        view.draw(canvas)
                    } finally {
                        canvasBitmap.recycle()
                    }
                }
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun yomitanDictionaryImportsStreamsStructuredContentAndFoldsScripts() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dirName = "dict_test_${UUID.randomUUID()}"
        val zipA = File.createTempFile("yomitan-a-", ".zip", cacheDir)
        val zipB = File.createTempFile("yomitan-b-", ".zip", cacheDir)
        try {
            writeYomitanZip(
                zipA,
                title = "Yedu Test Chinese",
                termBank = """[
                    ["渡口","dùkǒu","n","",10,["ferry crossing","river pier"],1,""],
                    ["竹篮","zhúlán","n","",8,[{"type":"structured-content","content":{"tag":"ul","content":[{"tag":"li","content":"bamboo basket"},{"tag":"li","content":"wicker hamper"}]}}],2,""],
                    ["薄霧","bówù","n","",5,["thin mist","light fog"],3,""]
                ]""",
                metaBank = """[["渡口","freq",{"value":1842,"displayValue":"#1842"}]]""",
            )
            writeYomitanZip(
                zipB,
                title = "Secondary Glosses",
                termBank = """[["渡口","dùkǒu","n","",20,["river crossing"],1,""]]""",
                metaBank = null,
            )

            val store = YomitanDictionaryStore(target, dirName)
            try {
                val pfd = android.os.ParcelFileDescriptor.open(zipA, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
                val d1 = store.importZipFd(pfd.detachFd())
                val d2 = store.importZipFile(zipB)
                assertEquals(3, d1.termCount)
                assertEquals(1, d1.freqCount)
                assertEquals(listOf("Yedu Test Chinese", "Secondary Glosses"), store.list().map { it.title })

                // Longest-prefix match with frequency badge and dictionary ordering.
                val ferry = store.lookup("渡口就只剩下")
                assertEquals("渡口", ferry.first().term)
                assertEquals("dùkǒu", ferry.first().readings.single())
                assertEquals("#1842", ferry.first().freqs.single().display)
                assertEquals(listOf("Yedu Test Chinese", "Secondary Glosses"), ferry.first().senses.map { it.dictionaryTitle })

                // Structured-content flattening + OpenCC T->S folding (Traditional query -> Simplified entry).
                val basket = store.lookup("竹籃")
                assertEquals("竹篮", basket.first().term)
                assertEquals(listOf("bamboo basket", "wicker hamper"), basket.first().senses.single().glosses)

                // OpenCC S->T folding (Simplified query -> Traditional entry).
                val mist = store.lookup("薄雾")
                assertEquals("薄霧", mist.first().term)
                assertEquals(listOf("thin mist", "light fog"), mist.first().senses.single().glosses)

                // Reordering swaps lookup sense order.
                store.move(d2.id, -1)
                assertEquals(listOf("Secondary Glosses", "Yedu Test Chinese"), store.list().map { it.title })
                val reordered = store.lookup("渡口")
                assertEquals(listOf("Secondary Glosses", "Yedu Test Chinese"), reordered.first().senses.map { it.dictionaryTitle })

                // Disabling hides a dictionary without removing it.
                store.setEnabled(d1.id, false)
                assertTrue(store.lookup("薄雾").isEmpty())
                store.setEnabled(d1.id, true)
                assertEquals("薄霧", store.lookup("薄雾").first().term)

                // Removing deletes its entries cleanly.
                store.remove(d2.id)
                assertEquals(listOf("Yedu Test Chinese"), store.list().map { it.title })
                assertEquals(1, store.lookup("渡口").first().senses.size)
            } finally {
                store.close()
            }
        } finally {
            zipA.delete()
            zipB.delete()
            File(target.filesDir, dirName).deleteRecursively()
        }
    }

    @Test
    fun yomitanDictionaryLargeScaleImportAndFastLookup() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dirName = "dict_perf_${UUID.randomUUID()}"
        val zipFile = File.createTempFile("yomitan-100k-", ".zip", cacheDir)
        try {
            // Generate a realistic CC-CEDICT-sized Yomitan v3 ZIP: 100,000 terms + 30,000 frequencies.
            val totalTerms = 100_000
            val totalFreqs = 30_000
            val cjkBase = 0x4E00
            ZipOutputStream(zipFile.outputStream().buffered(64 * 1024)).use { zip ->
                zip.putNextEntry(ZipEntry("index.json"))
                zip.write("""{"title":"CEDICT 100K Benchmark","format":3,"revision":"2026.12","sourceLanguage":"zh"}""".toByteArray(Charsets.UTF_8))
                zip.closeEntry()
                for (bank in 1..10) {
                    zip.putNextEntry(ZipEntry("term_bank_$bank.json"))
                    val writer = zip.bufferedWriter(Charsets.UTF_8)
                    writer.append('[')
                    val start = (bank - 1) * 10_000
                    for (i in 0 until 10_000) {
                        if (i > 0) writer.append(',')
                        val idx = start + i
                        val c1 = (cjkBase + (idx % 4096)).toChar()
                        val c2 = (cjkBase + ((idx / 4096) * 13 + (idx % 97)) % 4096).toChar()
                        val expr = if (idx == 42_000) "渡口" else if (idx == 84_000) "薄霧" else "$c1$c2"
                        writer.write("""["$expr","pīn$idx","n","",0,["definition $idx; gloss B"],$idx,""]""")
                    }
                    writer.append(']')
                    writer.flush()
                    zip.closeEntry()
                }
                zip.putNextEntry(ZipEntry("term_meta_bank_1.json"))
                val fWriter = zip.bufferedWriter(Charsets.UTF_8)
                fWriter.append('[')
                for (i in 0 until totalFreqs) {
                    if (i > 0) fWriter.append(',')
                    val expr = if (i == 1234) "渡口" else {
                        val c1 = (cjkBase + (i % 4096)).toChar()
                        val c2 = (cjkBase + ((i / 4096) * 13 + (i % 97)) % 4096).toChar()
                        "$c1$c2"
                    }
                    fWriter.write("""["$expr","freq",{"value":${i + 1},"displayValue":"#${i + 1}"}]""")
                }
                fWriter.append(']')
                fWriter.flush()
                zip.closeEntry()
            }

            val store = YomitanDictionaryStore(target, dirName)
            try {
                val t0 = System.nanoTime()
                val installed = store.importZipFile(zipFile)
                val importMs = (System.nanoTime() - t0) / 1_000_000.0
                assertEquals(totalTerms, installed.termCount)
                assertEquals(totalFreqs, installed.freqCount)

                val queries = (0 until 200).map { k ->
                    val idx = k * 499
                    val c1 = (cjkBase + (idx % 4096)).toChar()
                    val c2 = (cjkBase + ((idx / 4096) * 13 + (idx % 97)) % 4096).toChar()
                    "${c1}${c2}江面起雾时"
                }
                val ferry = store.lookup("渡口就只剩下那盏灯")
                assertEquals("渡口", ferry.first().term)
                assertEquals("#1235", ferry.first().freqs.single().display)
                val mist = store.lookup("薄雾起时")
                assertEquals("薄霧", mist.first().term)

                val samplesMs = DoubleArray(queries.size)
                for (i in queries.indices) {
                    val s = System.nanoTime()
                    val res = store.lookup(queries[i])
                    samplesMs[i] = (System.nanoTime() - s) / 1_000_000.0
                    assertTrue("Expected match for query $i", res.isNotEmpty())
                }
                samplesMs.sort()
                val medianMs = samplesMs[samplesMs.size / 2]
                val p95Ms = samplesMs[(samplesMs.size * 95) / 100]
                android.util.Log.i(
                    "YeduDictBench",
                    "rust_100k_import_ms=${"%.1f".format(importMs)} cold_lookup_median_ms=${"%.3f".format(medianMs)} cold_lookup_p95_ms=${"%.3f".format(p95Ms)}",
                )
                assertTrue("100k lookup median should be < 5 ms, was $medianMs ms", medianMs < 5.0)
                assertTrue("100k lookup p95 should be < 10 ms, was $p95Ms ms", p95Ms < 10.0)
                assertTrue("100k import should be < 5 s, was $importMs ms", importMs < 5_000.0)
            } finally {
                store.close()
            }
        } finally {
            zipFile.delete()
            File(target.filesDir, dirName).deleteRecursively()
        }
    }

    @Test
    fun yomitanMultiDictionaryRealOrScaledBenchmark() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dirName = "dict_multi_${UUID.randomUUID()}"
        val benchDir = File("/data/local/tmp/yedu-dict-bench")
        val realZips = benchDir.listFiles { f -> f.isFile && f.name.endsWith(".zip", ignoreCase = true) }
            ?.sortedBy { it.length() }
            .orEmpty()
        val tempZips = mutableListOf<File>()
        try {
            val store = YomitanDictionaryStore(target, dirName)
            try {
                val zipsToImport = if (realZips.isNotEmpty()) {
                    realZips
                } else {
                    // Fallback when real desktop dictionaries aren't staged: 8 distinct 25k-term dictionaries (200k terms).
                    val cjkBase = 0x4E00
                    (1..8).map { d ->
                        File.createTempFile("multi-dict-$d-", ".zip", cacheDir).also { f ->
                            tempZips.add(f)
                            ZipOutputStream(f.outputStream().buffered(64 * 1024)).use { zip ->
                                zip.putNextEntry(ZipEntry("index.json"))
                                zip.write("""{"title":"Multi Dict $d","format":3,"revision":"2026.12","sourceLanguage":"zh"}""".toByteArray(Charsets.UTF_8))
                                zip.closeEntry()
                                zip.putNextEntry(ZipEntry("term_bank_1.json"))
                                val w = zip.bufferedWriter(Charsets.UTF_8)
                                w.append('[')
                                for (i in 0 until 25_000) {
                                    if (i > 0) w.append(',')
                                    val c1 = (cjkBase + ((i + d * 131) % 4096)).toChar()
                                    val c2 = (cjkBase + ((i / 64 + d * 17) % 4096)).toChar()
                                    val expr = if (i == 100) "渡口" else if (i == 200) "温柔" else "$c1$c2"
                                    w.write("""["$expr","pīn$d","n","",0,["dict $d sense $i"],$i,""]""")
                                }
                                w.append(']')
                                w.flush()
                                zip.closeEntry()
                            }
                        }
                    }
                }

                var totalTerms = 0L
                var totalBytes = 0L
                var totalImportMs = 0.0
                for (zip in zipsToImport) {
                    val t0 = System.nanoTime()
                    val info = store.importZipFile(zip)
                    val ms = (System.nanoTime() - t0) / 1_000_000.0
                    totalImportMs += ms
                    totalTerms += info.termCount
                    totalBytes += info.bytes
                    android.util.Log.i(
                        "YeduDictBench",
                        "import name=${zip.name} title=${info.title} terms=${info.termCount} store_mb=${"%.1f".format(info.bytes / 1_048_576.0)} ms=${"%.1f".format(ms)}",
                    )
                }

                val probes = listOf(
                    "渡口就只剩下那盏灯了", "江面起雾时岸上的声音", "竹篮里传来一阵轻响", "薄雾照亮了石阶上的水珠",
                    "温柔的春风吹过湖面", "仔细听见门外的脚步声", "灯笼隔着薄雾亮着", "河堤旁立着一棵老榆树",
                    "山水之间烟雨朦胧", "画蛇添足这个成语的意思", "莫名其妙地笑了起来", "不可思议的变化发生了",
                    "经济发展的速度很快", "人工智能改变世界", "图书馆里安静极了", "火车站门口人山人海",
                    "早晨的阳光洒在窗台", "突然下起了一阵大雨", "朋友之间互相帮助", "学习语言需要坚持",
                    "没有词条的生僻组合甲乙", "随机字符测试丙丁戊己", "传统文化的传承与发展", "现代汉语语法的特点",
                )
                // Measure 24 strictly first-touch (100% cold block cache) queries + 120 distinct-string queries.
                store.lookup("渡口")
                val coldSamplesMs = DoubleArray(probes.size)
                for (i in probes.indices) {
                    val s = System.nanoTime()
                    store.lookup("${probes[i]}甲")
                    coldSamplesMs[i] = (System.nanoTime() - s) / 1_000_000.0
                }
                coldSamplesMs.sort()
                val firstTouchMedian = coldSamplesMs[coldSamplesMs.size / 2]
                val firstTouchP95 = coldSamplesMs[(coldSamplesMs.size * 95) / 100]

                val samplesMs = DoubleArray(120)
                var matchedCount = 0
                for (i in samplesMs.indices) {
                    val base = probes[i % probes.size]
                    val query = "$base${(0x4E00 + i).toChar()}" // unique query string -> bypasses Kotlin LRU!
                    val s = System.nanoTime()
                    val res = store.lookup(query)
                    samplesMs[i] = (System.nanoTime() - s) / 1_000_000.0
                    if (res.isNotEmpty()) matchedCount++
                }
                samplesMs.sort()
                val medianMs = samplesMs[samplesMs.size / 2]
                val p95Ms = samplesMs[(samplesMs.size * 95) / 100]
                val maxMs = samplesMs.last()
                android.util.Log.i(
                    "YeduDictBench",
                    "MULTI dicts=${zipsToImport.size} total_terms=$totalTerms store_mb=${"%.1f".format(totalBytes / 1_048_576.0)} total_import_ms=${"%.1f".format(totalImportMs)} matched=$matchedCount/120 first_touch_median_ms=${"%.3f".format(firstTouchMedian)} first_touch_p95_ms=${"%.3f".format(firstTouchP95)} warm_block_median_ms=${"%.3f".format(medianMs)} warm_block_p95_ms=${"%.3f".format(p95Ms)} max_ms=${"%.3f".format(maxMs)}",
                )
                assertTrue("Multi-dict first-touch cold lookup median should be < 5 ms, was $firstTouchMedian ms", firstTouchMedian < 5.0)
                assertTrue("Multi-dict warm-block lookup median should be < 5 ms, was $medianMs ms", medianMs < 5.0)
            } finally {
                store.close()
            }
        } finally {
            tempZips.forEach { it.delete() }
            File(target.filesDir, dirName).deleteRecursively()
        }
    }

    private fun writeYomitanZip(file: File, title: String, termBank: String, metaBank: String?) {
        ZipOutputStream(file.outputStream()).use { zip ->
            zip.putNextEntry(ZipEntry("index.json"))
            zip.write("""{"title":"$title","format":3,"revision":"2026.12","sourceLanguage":"zh"}""".toByteArray(Charsets.UTF_8))
            zip.closeEntry()
            zip.putNextEntry(ZipEntry("term_bank_1.json"))
            zip.write(termBank.toByteArray(Charsets.UTF_8))
            zip.closeEntry()
            if (metaBank != null) {
                zip.putNextEntry(ZipEntry("term_meta_bank_1.json"))
                zip.write(metaBank.toByteArray(Charsets.UTF_8))
                zip.closeEntry()
            }
        }
    }

    private fun writeMixedEpub(file: File) {
        val entries = mapOf(
            "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
            "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>图文混合</dc:title><dc:language>zh-Hans</dc:language></metadata>
              <manifest><item id="a" href="chapter.xhtml" media-type="application/xhtml+xml"/>
              <item id="img1" href="art1.png" media-type="image/png"/>
              <item id="img2" href="art2.png" media-type="image/png"/></manifest>
              <spine><itemref idref="a"/></spine></package>""",
            "chapter.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml">
              <body><h2>第一章 渡口</h2><p>正文𠀀<ruby>雾<rt>wù</rt></ruby>起。</p><div><img src="art1.png" style="display:block"/></div><hr/><blockquote style="margin-left:2em"><p>引文一句。</p></blockquote><p style="text-align:center;text-indent:0">尾声</p><div><img src="art2.png" style="display:block"/></div></body></html>""",
        )
        val png = Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==")
        ZipOutputStream(file.outputStream()).use { zip ->
            entries.forEach { (name, content) ->
                zip.putNextEntry(ZipEntry(name))
                zip.write(content.toByteArray(Charsets.UTF_8))
                zip.closeEntry()
            }
            listOf("art1.png", "art2.png").forEach { name ->
                zip.putNextEntry(ZipEntry(name))
                zip.write(png)
                zip.closeEntry()
            }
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
