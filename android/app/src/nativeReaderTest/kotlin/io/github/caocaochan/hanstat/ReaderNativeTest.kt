package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.Context
import android.content.ContextWrapper
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import androidx.compose.ui.graphics.toArgb
import androidx.core.graphics.ColorUtils
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisSession
import io.github.caocaochan.hanstat.readerbridge.AcrossReading
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.DictionaryEngine
import io.github.caocaochan.hanstat.readerbridge.DuChineseChapterInput
import io.github.caocaochan.hanstat.readerbridge.NativeAudioClip
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.ReadingPathBookInput
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.TextEncoding
import io.github.caocaochan.hanstat.readerbridge.TextLanguage
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import io.github.caocaochan.hanstat.readerbridge.WordCounts
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.azureClipFilename
import io.github.caocaochan.hanstat.readerbridge.buildAndSaveBookProfile
import io.github.caocaochan.hanstat.readerbridge.buildDuchineseEpub
import io.github.caocaochan.hanstat.readerbridge.buildSlowChineseEpub
import io.github.caocaochan.hanstat.readerbridge.chapterNativeNarration
import io.github.caocaochan.hanstat.readerbridge.chapterSpokenSentences
import io.github.caocaochan.hanstat.readerbridge.computeAcrossBooksLearned
import io.github.caocaochan.hanstat.readerbridge.libraryStats
import io.github.caocaochan.hanstat.readerbridge.computeReadingPath
import io.github.caocaochan.hanstat.readerbridge.curriculumLevelMetas
import io.github.caocaochan.hanstat.readerbridge.duruCatalogueEntries
import io.github.caocaochan.hanstat.readerbridge.exportHbook
import io.github.caocaochan.hanstat.readerbridge.importHbook
import io.github.caocaochan.hanstat.readerbridge.inspectHbook
import io.github.caocaochan.hanstat.readerbridge.parseImportedWordList
import io.github.caocaochan.hanstat.readerbridge.parseSlowChineseArchive
import io.github.caocaochan.hanstat.readerbridge.parseSlowChineseTranscript
import io.github.caocaochan.hanstat.readerbridge.pinyinToneSpans
import io.github.caocaochan.hanstat.readerbridge.previewMarkRead
import io.github.caocaochan.hanstat.readerbridge.readingPathStepStudyTsv
import io.github.caocaochan.hanstat.readerbridge.recordAzureProfile
import io.github.caocaochan.hanstat.readerbridge.scanBookAudio
import io.github.caocaochan.hanstat.readerbridge.summarizeCachedProfiles
import io.github.caocaochan.hanstat.readerbridge.wordLevelBadgesForLang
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
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import kotlinx.coroutines.runBlocking

@RunWith(AndroidJUnit4::class)
class ReaderNativeTest {
    private val cacheDir = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir

    @Test
    fun aBookReadToTheEndCountsAsReadOnBothSides() {
        // Only the last page is 100, not the last chapter of a long book.
        assertEquals(99, bookPercent(299, 0f, 300))
        assertEquals(99, bookPercent(299, 0.99f, 300))
        assertEquals(100, bookPercent(299, 1f, 300))
        assertEquals(50, bookPercent(0, 1f, 2))

        val rev = "1".repeat(64)
        fun place(percent: Int) = ImportedPlace(SourcePosition(9u, 120u), percent, 1_000L, rev, null).portable
        assertEquals(LanPlaceChange.Apply, comparePlaces(place(97), place(100)))
        assertEquals(LanPlaceChange.Older, comparePlaces(place(100), place(97)))
        assertEquals(LanPlaceChange.Same, comparePlaces(place(100), place(100)))
        assertTrue(place(100).json().readLanPlace().finished)
        assertFalse(place(99).json().has("finished"))

        val book = PreviewLibrary.books.first()
        fun shown(percent: Int) = listOf(ShelfStatusFilter.Unread, ShelfStatusFilter.Reading, ShelfStatusFilter.Read)
            .filter {
                ShelfFilter(
                    listOf(book.copy(progress = percent)), ShelfSort.Title, query = "", language = null, statusFilter = it,
                    series = emptyMap(), summaries = emptyMap(), bookSeconds = emptyMap(), customColumns = CustomColumnsState(),
                ).apply().isNotEmpty()
            }
        assertEquals(listOf(ShelfStatusFilter.Unread), shown(0))
        assertEquals(listOf(ShelfStatusFilter.Reading), shown(99))
        assertEquals(listOf(ShelfStatusFilter.Read), shown(100))
    }

    @Test
    fun syncSpeedsAndRevertedGoalsSurviveReplay() {
        val local = ReadingTrackerSettings(manualChineseCpm = 200, manualEnglishWpm = 250, dailyGoalMinutes = 30)
        val clear = JSONObject().put("cleared_speeds", JSONArray(listOf("zh")))
        val next = local.withSyncedSpeeds(clear)
        assertEquals(0, next.manualChineseCpm)
        assertEquals(250, next.manualEnglishWpm)
        assertEquals(next, local.withSyncedSpeeds(JSONObject(next.syncSpeeds().toString())))
        assertEquals(0, local.withSyncedSpeeds(ReadingTrackerSettings().syncSpeeds()).manualEnglishWpm)
        val first = local.copy(dailyGoalMinutes = 40).withRecordedGoalChange(15, local)
        val reverted = local.withRecordedGoalChange(15, first)
        assertEquals(30, reverted.goalForDay(15).first)
        assertTrue(reverted.goalHistory.last().updatedAt > first.goalHistory.last().updatedAt)
    }

    @Test
    fun syncPrefsRoundTripEverySwitchIndependently() {
        val keys = LanPeerSyncPrefs().json().keys().asSequence().toList()
        assertEquals(46, keys.size)
        for (enabled in keys) {
            val input = JSONObject()
            for (key in keys) {
                if (key == "progress") input.put(key, if (enabled == key) 15 else 0)
                else input.put(key, enabled == key)
            }
            val decoded = LanPeerSyncPrefs.fromJson(input)
            val actual = decoded.json()
            for (key in keys) assertEquals("$enabled / $key", input.get(key), actual.get(key))
            val choices = decoded.settingsChoice()
            val offered = choices.json()
            assertEquals(33, offered.length())
            for (key in offered.keys()) {
                val pref = if (key == "dict_manifest") "dict_bundles" else key
                val localOnly = BuildConfig.EREADER_BUILD && key in setOf("theme", "app_appearance")
                assertEquals("$enabled / $key", enabled == pref && !localOnly, offered.getBoolean(key))
            }
            assertEquals(choices, choices.and(choices))
            assertTrue(choices.within(choices))
        }
    }

    @Test
    fun syncAnalysisClearSurvivesReloadAndStalePeer() {
        val root = File(cacheDir, "analysis-sync-${UUID.randomUUID()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(InstrumentationRegistry.getInstrumentation().targetContext) {
            override fun getFilesDir(): File = root
        }
        try {
            val store = LibraryMetadataStore(isolated)
            val id = "ab".repeat(32)
            val old = BookAnalysisOverrides("Simplified", excludedSections = listOf(2))
            store.saveBookAnalysisOverrides(id, old)
            val before = store.exportAnalysisOverridesSyncJson()!!
            store.saveBookAnalysisOverrides(id, BookAnalysisOverrides())
            val reloaded = LibraryMetadataStore(isolated)
            val clear = reloaded.exportAnalysisOverridesSyncJson()!!
            fun time(snapshot: JSONObject) = snapshot.getJSONObject("books").getJSONObject(id).getLong("updated_at")
            assertTrue(time(clear) > time(before))
            assertNull(reloaded.mergeAnalysisOverridesSyncJson(before))
            assertTrue(reloaded.loadAllBookAnalysisOverrides().isEmpty())
            reloaded.saveBookAnalysisOverrides(id, old)
            assertNull(reloaded.mergeAnalysisOverridesSyncJson(clear))
            assertEquals(old, reloaded.loadBookAnalysisOverrides(id))
            val desktop = JSONObject().put("language", "english").put("encoding", "windows1252")
                .put("updated_at", time(reloaded.exportAnalysisOverridesSyncJson()!!) + 1)
            val snapshot = JSONObject().put("books", JSONObject().put(id, desktop))
            val received = reloaded.mergeAnalysisOverridesSyncJson(snapshot)!!.getValue(id)
            assertEquals(BookLanguage.English.name, received.languageOverride)
            assertEquals(ImportEncoding.Windows1252, ImportEncoding.fromWire(received.encodingOverride))
            assertNull(reloaded.mergeAnalysisOverridesSyncJson(snapshot))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun syncLayoutFollowsColumnThroughRenameAndReload() {
        val root = File(cacheDir, "layout-sync-${UUID.randomUUID()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(InstrumentationRegistry.getInstrumentation().targetContext) {
            override fun getFilesDir(): File = root
        }
        try {
            val store = LibraryMetadataStore(isolated)
            val a = store.addColumn("My cycle", CustomColumnType.Text).columns.single()
            val b = store.addColumn("Publication year", CustomColumnType.Number).columns.single { it.id != a.id }
            val order = listOf(b.layoutKey(), a.layoutKey())
            store.renameColumn(a.id, "Collection")
            store.applyColumnLayout(order, setOf(a.layoutKey()))
            val saved = LibraryMetadataStore(isolated).loadCustomColumns().columns
            assertEquals(order, saved.map { it.layoutKey() })
            assertFalse(saved.last().showOnShelf)
            assertNull(store.applyColumnLayout(order, setOf(a.layoutKey())))
            assertTrue(store.applyColumnLayout(order, emptySet())!!.columns.last().showOnShelf)
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun existingMarksRecoverAcrossAndRestoredWordsWithoutProfiles() {
        val root = File(cacheDir, "across-sync-${UUID.randomUUID()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(InstrumentationRegistry.getInstrumentation().targetContext) {
            override fun getFilesDir(): File = root
        }
        try {
            val store = VocabularyStore(isolated)
            val old = LanVocabularyConfig(readBooks = listOf(
                LanReadBook("ab".repeat(32), false, "A", 500L, 90, 10, listOf("花")),
                LanReadBook("cd".repeat(32), false, "B", 501L, 90, 10, emptyList()),
            ), takenBackZh = listOf("河堤"), takenBackStates = mapOf("zh" to mapOf("河堤" to 10L)))
            val before = store.mergeLanVocabularyConfig(old)
            assertTrue(before.across("zh").isEmpty())
            assertFalse(store.toWireConfig(before).readBooks.last().noWords)
            val newer = old.copy(across = mapOf("zh" to AcrossReading(listOf("河堤"), 2u, 10u, true)),
                takenBackZh = emptyList(), takenBackStates = mapOf("zh" to mapOf("河堤" to -20L)))
            val wire = LanPortableSettings(vocabulary = newer).json().readPortableSettings().vocabulary!!
            val repaired = store.mergeLanVocabularyConfig(wire)
            assertEquals(before.readBooks, repaired.readBooks)
            assertEquals(listOf("花", "河堤"), repaired.learnedWords("zh"))
            assertTrue(repaired.takenBack("zh").isEmpty())
            assertEquals(repaired, VocabularyStore(isolated).load())
            assertEquals(newer.across, store.toWireConfig(repaired).across)
            assertEquals(repaired, store.mergeLanVocabularyConfig(old))
            assertEquals(repaired, store.mergeLanVocabularyConfig(wire))

            store.setWordKnown("學習", "zh", false)
            val stale = store.toWireConfig(store.setTakenBack("寶劍", "zh", true))
            store.setWordKnown("学习", "zh", true)
            store.setTakenBack("宝剑", "zh", false)
            val restored = store.mergeLanVocabularyConfig(stale)
            assertEquals(listOf("学习"), restored.markedKnown("zh"))
            assertTrue(restored.markedUnknown("zh").isEmpty())
            assertTrue(restored.takenBack("zh").isEmpty())
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun readingDatesBackfillAndTimedTotals() {
        val today = localReadingDayEpoch(4)
        val day = today - 4
        val mark = ReadBookRecord("a", "Book", "zh", 1, 50, emptyList(), System.currentTimeMillis(), han = 101)
        val timed = mapOf(day to DailyReading(day, 120, 30,
            books = listOf(BookDayReading("a", "Book", 120, 30, 60, 10)), listenSeconds = 60, listenChars = 10))
        val legacy = withDatedBooks(timed, listOf(mark))
        assertEquals(71, legacy.getValue(today).manualChars)
        val dated = mark.copy(started = day, finished = day + 2)
        val joined = withDatedBooks(timed, listOf(dated, dated))
        assertEquals(101, joined.values.sumOf { it.chars })
        assertEquals(24, joined.getValue(day).manualChars)
        assertEquals(23, joined.getValue(day + 2).chars)
        assertEquals(120, joined.values.sumOf { it.seconds })
        assertFalse(dailyGoalMet(joined[day], 0, 40))
        val listened = withDatedBooks(timed, listOf(dated), goalListening = true)
        assertEquals(101, listened.values.sumOf { it.chars + it.listenChars })
        assertEquals(timed, withDatedBooks(timed, listOf(dated.copy(han = 20))))
        assertTrue(validReadingDates(null, today, today))
        assertFalse(validReadingDates(today, day, today))
        assertFalse(validReadingDates(null, today + 1, today))

        val root = File(cacheDir, "reading-dates-${UUID.randomUUID()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(InstrumentationRegistry.getInstrumentation().targetContext) {
            override fun getFilesDir(): File = root
        }
        try {
            val store = VocabularyStore(isolated)
            store.recordReadBook(mark.copy(words = listOf("花园")), listOf("渡口"))
            store.updateReadingDates(dated)
            val saved = VocabularyStore(isolated).load()
            assertEquals(dated.copy(words = listOf("花园")), saved.readBooks.single())
            assertEquals(listOf("渡口"), saved.across("zh"))
        } finally {
            root.deleteRecursively()
        }
    }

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
    fun koreanTxtContentsLinksResolveWithoutMovingSavedPositions() {
        val file = File.createTempFile("reader-korean-", ".txt", cacheDir)
        try {
            file.writeText("프롤로그\n\n어느 밤이었다.\n\n제1화: 마을\n\n그가 길을 걸었다.\n\n2화 — 귀가\n\n집에 돌아왔다.")
            val saved = ReaderBook.open(file.path, TextEncoding.UTF8, TextLanguage.CHINESE).use { legacy ->
                val match = legacy.find("돌아왔다", 1u).single()
                SourcePosition(match.spine, match.start)
            }
            ReaderBook.open(file.path, TextEncoding.UTF8, TextLanguage.KOREAN).use { book ->
                val contents = book.info().contents
                assertEquals(listOf("프롤로그", "제1화: 마을", "2화 — 귀가"), contents.map { it.label })
                assertEquals(listOf(0u, 0u, 0u), contents.map { it.spine })
                val chapter = book.chapter(0u)
                for (entry in contents) {
                    val start = requireNotNull(book.fragmentOffset(entry.spine, requireNotNull(entry.fragment)))
                    assertTrue(chapter.text.startsWith(entry.label, start.toInt()))
                }
                val start = requireNotNull(book.utf16Offset(saved)).toInt()
                assertTrue(chapter.text.startsWith("돌아왔다", start))
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun customGoalAudioRejectsInvalidReplacementAndCanBeReset() = runBlocking {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val home = Files.createTempDirectory(cacheDir.toPath(), "goal-sound-").toFile()
        val context = object : ContextWrapper(target) {
            override fun getFilesDir(): File = home
        }
        try {
            val store = GoalClipStore(context)
            assertFalse(store.hasCustom)
            val clip = target.resources.openRawResource(R.raw.goal_met).use { it.readBytes() }
            clip.inputStream().use { store.install(it) }
            assertTrue(store.hasCustom)
            val invalid = runCatching { "plain text".byteInputStream().use { store.install(it) } }
            assertTrue(invalid.isFailure)
            assertTrue(clip.contentEquals(store.file.readBytes()))
            GoalClipStore(context).reset()
            assertFalse(store.hasCustom)
        } finally {
            home.deleteRecursively()
        }
    }

    @Test
    fun namedReaderThemesPersistAndRejectInvalidUpdates() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val preferences = "theme_test_${UUID.randomUUID()}"
        val context = object : ContextWrapper(target) {
            override fun getSharedPreferences(name: String, mode: Int) = target.getSharedPreferences(preferences, mode)
        }
        try {
            val store = ReaderThemeStore(context)
            val day = SavedReaderTheme("Day", "#FFFBF0", "#241B11")
            val dusk = SavedReaderTheme("Dusk", "#212330", "#F8EEDD")
            assertEquals(listOf(day), store.save(day))
            assertEquals(listOf(day, dusk), store.save(dusk))
            assertEquals(listOf(day, dusk), ReaderThemeStore(context).all())
            assertEquals(listOf(day, dusk), store.save(dusk.copy(ink = "invalid")))
            val updated = dusk.copy(name = "dusk", ink = "#ECDFC3")
            assertEquals(listOf(day, updated), store.save(updated))
            assertEquals(listOf(day), store.remove("DUSK"))
            assertEquals(listOf(day), ReaderThemeStore(context).all())
        } finally {
            target.deleteSharedPreferences(preferences)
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
                assertEquals(quoteStart, source.rules[0].offset)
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
            assertEquals(5, countReadingChars("江面𠀀雾起！ABC 123", BookLanguage.Simplified))
            assertEquals(4, countReadingChars("겨울 바다! 雾123", BookLanguage.Korean))
            assertEquals(3, countReadingChars("Hello, bright world!", BookLanguage.English))
            assertEquals(6, countReadingChars("古い本を読む。", BookLanguage.Japanese))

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

                val zhDays = store.dailyTotalsForLang("zh", startEpoch = today - 3, endEpoch = today)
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
                        view.show(horizontal, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
                        view.draw(canvas)
                        view.show(vertical, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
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

    /** The book's CSS reaches the page: sizes, weight, opacity, letter spacing, margins, inline runs, rules. */
    @Test
    fun jjwxcVolumeBannerIsCentredAndDashRunsStayWhole() {
        val banner = "————【第一卷·血雨探花·启】————"
        val dashes = "一二三——".repeat(40)
        val info = io.github.caocaochan.hanstat.jjwxc.JjwxcChapterInfo(2, "破烂仙人三登仙京", "【第一卷·启】", 3000, false, true)
        val novel = io.github.caocaochan.hanstat.jjwxc.JjwxcNovel(
            "1", "天官赐福", "墨香铜臭", null, "", emptyList(), emptyList(), "", listOf(info),
        )
        val dir = Files.createTempDirectory(cacheDir.toPath(), "jjwxc-banner").toFile()
        try {
            val epub = io.github.caocaochan.hanstat.jjwxc.JjwxcEpub.write(
                File(dir, "book.epub"), novel, null,
                listOf(io.github.caocaochan.hanstat.jjwxc.JjwxcEpubChapter(info, listOf(banner, "“太子殿下，恭喜你了。”", dashes, "——————"))),
                0L,
            )
            ReaderBook.open(epub.file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val chapter = NativeBookSession(reader).chapter("第二章", epub.spine.indexOf("ch0002"))
                val body = 20f
                for (width in 1000..1080 step 3) {
                    val laid = NativeReaderLayoutEngine.layout(
                        language = BookLanguage.Simplified,
                        chapter = chapter,
                        fullPageBitmap = null,
                        widthPx = width,
                        heightPx = 2400,
                        density = 1f,
                        fontScale = 1f,
                        layout = ReaderLayout(fontSize = body),
                    )
                    val lines = laid.pages.flatMap { it.lines }
                    // The frame becomes short 破折号 around the title, on one centred, unindented line.
                    val frame = lines.single { "【第一卷·血雨探花·启】" in it.text }
                    assertEquals("——　【第一卷·血雨探花·启】　——", frame.text.trim())
                    assertEquals(body * 0.9f, frame.fontSize, 0.5f)
                    assertEquals(laid.pageWidth / 2f, frame.x + (frame.width - frame.letterSpacing * frame.fontSize) / 2f, 1.5f)
                    // A dashes-only line is a scene break.
                    assertTrue(lines.any { it.text.trim() == "※" })
                    assertFalse(lines.any { it.text.trim() == "——————" })
                    // No 破折号 is split across two lines.
                    lines.zipWithNext().forEach { (a, b) ->
                        assertFalse("split —— at width $width: ${a.text} / ${b.text}", a.text.endsWith("—") && b.text.startsWith("—"))
                    }
                }
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    /** A JJWXC author's blank line is room before the next paragraph: no text, no counts, none at a page's top. */
    @Test
    fun jjwxcBlankLinesSpaceGroupsOfParagraphs() {
        val info = io.github.caocaochan.hanstat.jjwxc.JjwxcChapterInfo(2, "初遇", "", 3000, false, true)
        val novel = io.github.caocaochan.hanstat.jjwxc.JjwxcNovel("1", "书", "作者", null, "", emptyList(), emptyList(), "", listOf(info))
        val grouped = (1..60).flatMap { listOf("第${it}组第一行。", "第${it}组第二行。", "") }.dropLast(1)
        val dir = Files.createTempDirectory(cacheDir.toPath(), "jjwxc-blank").toFile()
        fun chapterOf(name: String, paragraphs: List<String>): ReaderChapter {
            val epub = io.github.caocaochan.hanstat.jjwxc.JjwxcEpub.write(
                File(dir, name), novel, null, listOf(io.github.caocaochan.hanstat.jjwxc.JjwxcEpubChapter(info, paragraphs)), 0L,
            )
            return ReaderBook.open(epub.file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                NativeBookSession(reader).chapter("第一章", epub.spine.indexOf("ch0002"))
            }
        }
        try {
            val chapter = chapterOf("gaps.epub", grouped)
            val plain = chapterOf("plain.epub", grouped.filter { it.isNotEmpty() })
            assertEquals(plain.paragraphs, chapter.paragraphs)
            assertEquals(plain.source!!.raw, chapter.source!!.raw)
            for (vertical in listOf(false, true)) {
                val body = 20f
                val laid = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified, chapter = chapter, fullPageBitmap = null,
                    widthPx = 1000, heightPx = 1400, density = 1f, fontScale = 1f,
                    layout = ReaderLayout(fontSize = body, vertical = vertical),
                )
                assertTrue("several pages", laid.pages.size > 1)
                if (vertical) continue
                val within = ArrayList<Float>()
                val between = ArrayList<Float>()
                laid.pages.forEach { page ->
                    page.lines.zipWithNext().forEach { (a, b) ->
                        if (a.text.endsWith("第一行。") && b.text.endsWith("第二行。")) within += b.baseline - a.baseline
                        if (a.text.endsWith("第二行。") && b.text.endsWith("第一行。")) between += b.baseline - a.baseline
                    }
                }
                assertTrue(within.isNotEmpty() && between.isNotEmpty())
                val extra = between.min() - within.max()
                assertTrue("a line more between groups: $extra", extra in body * 1.2f..body * 2.4f)
                // The groups cut by a page end start at its top like any other text.
                val tops = laid.pages.drop(1).mapNotNull { it.lines.firstOrNull()?.baseline }
                assertEquals(tops.min(), tops.max(), 1f)
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    /** Author's notes are set apart (quote bar, smaller, softer) and never counted; split words are joined. */
    @Test
    fun jjwxcAuthorNoteIsShownButNeverCounted() {
        val j = io.github.caocaochan.hanstat.jjwxc.JjwxcChapterInfo(1, "楔子", "", 100, false, true)
        val info = io.github.caocaochan.hanstat.jjwxc.JjwxcChapterInfo(2, "初遇", "", 3000, false, true)
        val numbered = io.github.caocaochan.hanstat.jjwxc.numberChapters(listOf(j, info))
        assertEquals(listOf(1, 1), numbered.map { it.ordinal })
        assertEquals("第一章　初遇", io.github.caocaochan.hanstat.jjwxc.ChapterHeading.of(numbered[1]).tocLabel)
        assertEquals("他们做爱了，共产党，他/她，男/女", io.github.caocaochan.hanstat.jjwxc.uncensorJjwxc("他们做/爱了，共 / 产｜党，他/她，男/女"))
        val split = io.github.caocaochan.hanstat.jjwxc.JjwxcFontDecoder(InstrumentationRegistry.getInstrumentation().targetContext)
            .cleanChapter("正\uE001<br><br>作者有话要说：谢谢<br>再见", "新的", mapOf('\uE001' to '文'))
        assertEquals(listOf("正文"), split.paragraphs)
        assertEquals(listOf("谢谢", "再见", "新的"), split.note)
        val page = """<ul class="content_ul"><li>x</li></ul><div id="note_str" style="display: none">一<br>二<br></div><div>"""
        assertEquals(listOf("一", "二"), io.github.caocaochan.hanstat.jjwxc.htmlLines(io.github.caocaochan.hanstat.jjwxc.jjwxcNoteHtml(page)))

        val novel = io.github.caocaochan.hanstat.jjwxc.JjwxcNovel("1", "书", "作者", null, "", emptyList(), emptyList(), "", listOf(numbered[1]))
        val dir = Files.createTempDirectory(cacheDir.toPath(), "jjwxc-note").toFile()
        try {
            val epub = io.github.caocaochan.hanstat.jjwxc.JjwxcEpub.write(
                File(dir, "book.epub"), novel, null,
                listOf(io.github.caocaochan.hanstat.jjwxc.JjwxcEpubChapter(numbered[1], listOf("正文第一段。", "正文第二段。"), listOf("感谢大家的营养液和雷。"))),
                0L,
            )
            ReaderBook.open(epub.file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val chapter = NativeBookSession(reader).chapter("第一章", epub.spine.indexOf("ch0002"))
                val styles = chapter.source!!.paragraphStyles
                val noteIdx = chapter.paragraphs.indexOfFirst { "营养液" in it }
                val labelIdx = chapter.paragraphs.indexOf("作者有话说")
                assertTrue(noteIdx >= 0 && labelIdx >= 0)
                for (i in listOf(noteIdx, labelIdx)) {
                    val st = styles[i]!!
                    assertTrue("uncounted $i", st.uncounted)
                    assertTrue("quote bar $i", st.quote)
                    assertTrue("softer $i", st.look.opacity < 0.9f)
                }
                assertFalse(styles[chapter.paragraphs.indexOf("正文第一段。")]!!.uncounted)
                val all = countChapterCharsInRange(chapter, 0, chapter.source.raw.length, BookLanguage.Simplified)
                // 初遇 + 正文第一段 + 正文第二段 + 第一章 label; nothing of the note.
                assertEquals("初遇正文第一段正文第二段第一章".length, all)
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun bookCssSetsSizesSpacingRunsAndRules() {
        val file = File.createTempFile("reader-css-", ".epub", cacheDir)
        val css = """p { margin: 0; text-indent: 2em; }
            section.title { margin-top: 28%; text-align: center; }
            span.by { font-size: 0.85em; opacity: 0.6; }
            header { margin: 2.6em 0 2.4em; text-align: center; }
            p.label { margin: 0 0 0.9em; font-size: 0.8em; letter-spacing: 0.4em; opacity: 0.55; text-indent: 0; }
            h2 { margin: 0 1em; font-size: 1.4em; font-weight: bold; line-height: 1.45; }
            hr.rule { width: 2.4em; margin: 1.5em auto 0; border: 0; border-top: 1px solid currentColor; opacity: 0.3; height: 0; }"""
        val entries = mapOf(
            "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
            "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>样式</dc:title><dc:language>zh-Hans</dc:language></metadata>
              <manifest><item id="a" href="chapter.xhtml" media-type="application/xhtml+xml"/><item id="s" href="s.css" media-type="text/css"/></manifest>
              <spine><itemref idref="a"/></spine></package>""",
            "chapter.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><head><link rel="stylesheet" href="s.css"/></head>
              <body><section class="title"><p>酱子贝<span class="by">　著</span></p></section><header><p class="label">第一章</p><h2>标题</h2><hr class="rule"/></header><p>正文一。</p><p>　　</p><p>正文二。</p></body></html>""",
            "s.css" to css,
        )
        try {
            ZipOutputStream(file.outputStream()).use { zip ->
                entries.forEach { (name, content) ->
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(content.toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                }
            }
            ReaderBook.open(file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val chapter = NativeBookSession(reader).chapter("样式", 0)
                val body = 20f
                val spacing = ReaderLayout().spacing
                val laid = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified,
                    chapter = chapter,
                    fullPageBitmap = null,
                    widthPx = 1080,
                    heightPx = 2400,
                    density = 1f,
                    fontScale = 1f,
                    layout = ReaderLayout(fontSize = body),
                )
                val page = laid.pages.first()
                fun line(text: String) = page.lines.first { text in it.text }
                val tolerance = 0.5f

                // Title page: 28% of the page width down; 著 a smaller, fainter run.
                val author = line("酱子贝")
                assertEquals(laid.pageWidth * 0.28f, author.y, tolerance)
                val runs = requireNotNull(author.runs)
                val by = runs.single { author.text.substring(it.start, it.end) == "　著" }
                assertEquals(body * 0.85f, by.fontSize, tolerance)
                assertEquals(0.6f, by.alpha, 0.01f)
                assertEquals(body, author.fontSize, tolerance)

                // Label: the header's 2.6em after the author's paragraph spacing; small, spaced, faint, centred.
                val label = line("第一章")
                assertEquals(body * 0.8f, label.fontSize, tolerance)
                assertEquals(0.55f, label.alpha, 0.01f)
                assertEquals(0.4f, label.letterSpacing, 0.01f)
                assertEquals(author.y + author.height + maxOf(body * spacing.paragraphs, body * 2.6f), label.y, tolerance)
                val labelInk = label.width - 0.4f * label.fontSize
                assertEquals(laid.pageWidth / 2f, label.x + labelInk / 2f, 1f)

                // Title: bold, 1.4×, its own line height; the label's reader spacing before it.
                val title = line("标题")
                assertTrue(title.bold)
                assertEquals(body * 1.4f, title.fontSize, tolerance)
                assertEquals(body * 1.4f * 1.45f, title.height, tolerance)
                assertEquals(label.y + label.height + body * spacing.paragraphs, title.y, tolerance)

                // The rule: 2.4em wide, centred, faded, 1.5em below the title.
                val rule = page.decorations.single { it.isRule }
                assertEquals(body * 2.4f, rule.right - rule.left, tolerance)
                assertEquals(laid.pageWidth / 2f, (rule.left + rule.right) / 2f, tolerance)
                assertEquals(0.3f, rule.inkAlpha, 0.01f)
                assertTrue(rule.top >= title.y + title.height + body * 1.5f - tolerance)

                // Body: the header's 2.4em bottom margin, then the reader's own spacing; the blank
                // line between the two paragraphs takes no room.
                val first = line("正文一")
                val second = line("正文二")
                assertTrue(first.y >= rule.bottom + body * 2.4f - tolerance)
                assertEquals(first.y + first.height + body * spacing.paragraphs, second.y, tolerance)
                assertEquals(body, first.fontSize, tolerance)
                assertEquals(1f, first.alpha, 0f)
                assertEquals(null, first.runs)
                assertTrue(page.lines.none { it.text.isNotEmpty() && it.text.all { c -> c == '\u3000' } })
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun nativeCjkBreaksKeepPunctuationAndSupplementaryHanTogether() {
        val text = "甲乙丙丁戊𠀀。」己庚辛壬《癸子》丑寅卯辰。"
        val chapter = ReaderChapter(
            "CJK wrapping", listOf(text),
            source = ImportedChapter(listOf(0), text, null),
        )
        for (vertical in listOf(false, true)) {
            for (axisSize in 140..230 step 5) {
                val layout = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Traditional,
                    chapter = chapter,
                    fullPageBitmap = null,
                    widthPx = if (vertical) 440 else axisSize,
                    heightPx = if (vertical) axisSize else 440,
                    density = 1f,
                    fontScale = 1f,
                    layout = ReaderLayout(fontSize = 20f, vertical = vertical),
                )
                val lines = layout.pages.flatMap { it.lines }
                assertTrue(lines.size > 1)
                assertEquals(text, lines.joinToString("") { it.text })
                assertTrue(lines.drop(1).none { it.text.first() in "。」》" || it.text.first().isLowSurrogate() })
                assertTrue(lines.dropLast(1).none { it.text.last() == '《' || it.text.last().isHighSurrogate() })
                for (line in lines) {
                    assertEquals(text.substring(line.utf16Start, line.utf16End), line.text)
                }
            }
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
                assertEquals(listOf("thin mist; light fog"), mist.first().senses.single().glosses)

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
    fun importZipFdHandlesUnlinkedRegularFileAndPipeFrequencyDict() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dirName = "dict_fd_test_${UUID.randomUUID()}"
        val zipA = File.createTempFile("yomitan-freq-unlinked-", ".zip", cacheDir)
        val zipB = File.createTempFile("yomitan-freq-pipe-", ".zip", cacheDir)
        try {
            writeYomitanZip(
                zipA,
                title = "Unlinked Freq Dict",
                termBank = null,
                metaBank = """[["猫","freq",{"reading":"ねこ","frequency":{"value":412,"displayValue":"412"}}]]""",
            )
            writeYomitanZip(
                zipB,
                title = "Pipe Freq Dict",
                termBank = null,
                metaBank = """[["犬","freq",{"reading":"いぬ","frequency":{"value":515,"displayValue":"515"}}]]""",
            )

            val store = YomitanDictionaryStore(target, dirName)
            try {
                // Unlinking the file before import makes /proc/self/fd/N un-openable by path,
                // mirroring Android scoped storage SAF descriptors where open("/proc/self/fd/N") fails.
                val pfd = android.os.ParcelFileDescriptor.open(zipA, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
                assertTrue(zipA.delete())
                val d1 = store.importZipFd(pfd.detachFd())
                assertEquals("Unlinked Freq Dict", d1.title)
                assertEquals(0, d1.termCount)
                assertEquals(1, d1.freqCount)

                // A pipe descriptor is neither regular nor mappable and must fall back cleanly.
                val pipeBytes = zipB.readBytes()
                val pipe = android.os.ParcelFileDescriptor.createPipe()
                val writer = Thread {
                    android.os.ParcelFileDescriptor.AutoCloseOutputStream(pipe[1]).use { out ->
                        out.write(pipeBytes)
                    }
                }
                writer.start()
                val d2 = store.importZipFd(pipe[0].detachFd())
                writer.join(10_000)
                assertEquals("Pipe Freq Dict", d2.title)
                assertEquals(0, d2.termCount)
                assertEquals(1, d2.freqCount)

                // DictException errors should unwrap cleanly without a raw "detail=" prefix.
                val err = runCatching { store.importZipFd(-1) }.exceptionOrNull() as Exception
                val msg = bookError(err)
                assertFalse("Unexpected raw UniFFI prefix: $msg", msg.startsWith("detail="))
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
    fun stage2cLanSyncDictionariesSavedItemsAndIdempotentSessions() = runBlocking {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dirName = "dict_sync_2c_${UUID.randomUUID()}"
        val dbName = "stats_sync_2c_${UUID.randomUUID()}.db"
        val bookKey = "b".repeat(64)
        val zipA = File.createTempFile("yomitan-sync-a-", ".zip", cacheDir)
        val zipB = File.createTempFile("yomitan-sync-b-", ".zip", cacheDir)
        val savedFile = File(target.filesDir, "reader-saved/$bookKey.json")
        try {
            writeYomitanZip(zipA, "Dict Alpha", """[["渡口","dùkǒu","n","",10,["ferry"],1,""]]""", null)
            writeYomitanZip(zipB, "Dict Beta", """[["渡口","dùkǒu","n","",10,["pier"],1,""]]""", null)

            // 1. Dictionary list & order sync keeps enablement local by default.
            val dictStore = YomitanDictionaryStore(target, dirName)
            try {
                val a = dictStore.importZipFile(zipA)
                val b = dictStore.importZipFile(zipB)
                dictStore.setEnabled(b.id, false)
                assertEquals(listOf("Dict Alpha", "Dict Beta"), dictStore.list().map { it.title })
                assertEquals(listOf(true, false), dictStore.list().map { it.enabled })

                // Sync order only (enabledTitles = null): reorders Beta before Alpha, keeps Beta disabled locally!
                val reordered = dictStore.applySyncedConfig(listOf("Dict Beta", "Dict Alpha"), enabledTitles = null)
                assertEquals(listOf("Dict Beta", "Dict Alpha"), reordered.map { it.title })
                assertEquals(listOf(false, true), reordered.map { it.enabled })

                // Explicit enablement sync turns Beta on and Alpha off.
                val withEnabled = dictStore.applySyncedConfig(listOf("Dict Beta", "Dict Alpha"), enabledTitles = listOf("Dict Beta"))
                assertEquals(listOf(true, false), withEnabled.map { it.enabled })
            } finally {
                dictStore.close()
            }

            // 2. Saved passages & notes merge idempotently and round-trip through LAN manifest JSON.
            val item1 = ReaderSavedItem(ReaderPosition(0, 10), endOffset = 16, passage = "渡口就只剩下", note = "", id = "saved-1")
            val item1WithNote = item1.copy(note = "opening ferry")
            val item2 = ReaderSavedItem(ReaderPosition(1, 0), endOffset = 0, passage = null, note = "ch2 mark", id = "saved-2")
            assertTrue(ReaderSavedItems.mergeBookSavedItems(target, bookKey, listOf(item1)))
            // Replaying same item is a no-op.
            assertFalse(ReaderSavedItems.mergeBookSavedItems(target, bookKey, listOf(item1)))
            // Merging filled note + new bookmark updates in place without duplicating.
            assertTrue(ReaderSavedItems.mergeBookSavedItems(target, bookKey, listOf(item1WithNote, item2)))
            val mergedSaved = ReaderSavedItems.readBookSavedItems(target, bookKey)
            assertEquals(2, mergedSaved.size)
            assertEquals("opening ferry", mergedSaved.first { it.id == "saved-1" }.note)
            assertFalse(ReaderSavedItems.mergeBookSavedItems(target, bookKey, listOf(item1WithNote, item2)))

            // 3. LAN manifest JSON round-trip for dictionary config, saved items, and reading sessions.
            val wireSession = LanSyncSession(
                id = "desk-sess-uuid-1",
                bookId = bookKey,
                bookTitle = "雾渡",
                korean = false,
                dayEpoch = 20_500L,
                startedSecs = 1_770_000_000L,
                endedSecs = 1_770_000_180L,
                readSecs = 180,
                readChars = 640L,
                pageTurns = 5,
            )
            val manifestJson = JSONObject()
                .put("offers", JSONArray().put(
                    LanOffer(
                        id = bookKey, title = "雾渡", filename = "wudu.epub", format = ImportFormat.EPUB,
                        bytes = null, place = null, options = null, shelf = null,
                        savedItems = listOf(LanSavedItem("saved-1", 0, 10, 16, "渡口就只剩下", "opening ferry")),
                    ).json(),
                ))
                .put("settings", LanPortableSettings(
                    dictionaries = LanDictionaryConfig(listOf("Dict Beta", "Dict Alpha"), listOf("Dict Beta")),
                ).json())
                .put("sessions", JSONArray().put(wireSession.json()))
            val parsedManifest = manifestJson.manifest()
            assertEquals(1, parsedManifest.offers.single().savedItems?.size)
            assertEquals(listOf("Dict Beta", "Dict Alpha"), parsedManifest.settings.dictionaries?.orderedTitles)
            assertEquals("desk-sess-uuid-1", parsedManifest.sessions.single().id)

            // 4. Replaying synced sessions into SQLite leaves reading totals unchanged.
            val statsStore = ReadingStatsStore(target, dbName)
            try {
                val rec = ReadingSessionRecord(
                    id = wireSession.id, bookId = wireSession.bookId, bookTitle = wireSession.bookTitle,
                    korean = wireSession.korean, dayEpoch = wireSession.dayEpoch,
                    startedMs = wireSession.startedSecs * 1000L, endedMs = wireSession.endedSecs * 1000L,
                    seconds = wireSession.readSecs, chars = wireSession.readChars.toInt(), pageTurns = wireSession.pageTurns,
                )
                assertEquals(1, statsStore.mergeSessions(listOf(rec)))
                val totalsAfterFirst = statsStore.bookTotals(bookKey)
                assertEquals(180, totalsAfterFirst.seconds)
                assertEquals(640, totalsAfterFirst.chars)
                assertEquals(1, totalsAfterFirst.sessions)

                // Replaying the exact same sync must leave totals unchanged.
                statsStore.mergeSessions(listOf(rec))
                val totalsAfterReplay = statsStore.bookTotals(bookKey)
                assertEquals(totalsAfterFirst, totalsAfterReplay)
            } finally {
                statsStore.close()
            }
        } finally {
            zipA.delete()
            zipB.delete()
            savedFile.delete()
            target.deleteDatabase(dbName)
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

    /**
     * The reader's popup lookup as the app runs it, on real dictionaries
     * staged by hand (skipped otherwise): Chinese with the book's word ends
     * (words written apart and doubled), Korean through deinflection.
     * Chinese: zips in /data/local/tmp/yedu-dict-bench; Korean: zips in
     * /data/local/tmp/yedu-dict-bench-ko.
     */
    @Test
    fun popupLookupLatencyChineseAndKorean() {
        val zips = { dir: String ->
            File(dir).listFiles { f -> f.isFile && f.name.endsWith(".zip", ignoreCase = true) }
                ?.sortedBy { it.length() }
                .orEmpty()
        }
        val zh = zips("/data/local/tmp/yedu-dict-bench")
        val ko = zips("/data/local/tmp/yedu-dict-bench-ko")
        org.junit.Assume.assumeTrue("real dictionaries not staged", zh.isNotEmpty() && ko.isNotEmpty())
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dirName = "dict_popup_${UUID.randomUUID()}"
        val store = YomitanDictionaryStore(target, dirName)
        try {
            for (zip in zh + ko) store.importZipFile(zip)
            val matcher = VocabMatcher(VocabularyState().toSnapshotInput(AnkiCardSnapshot()))
            val zhProbes = listOf(
                "说了梦话就醒了", "高高兴兴地回家去", "他帮了我一个大忙", "睡不着觉的晚上",
                "渡口就只剩下那盏灯了", "江面起雾时岸上的声音", "竹篮里传来一阵轻响", "喜不喜欢都要吃",
                "温柔的春风吹过湖面", "仔细听见门外的脚步声", "莫名其妙地笑了起来", "见了一面就走了",
                "经济发展的速度很快", "图书馆里安静极了", "火车站门口人山人海", "突然下起了一阵大雨",
                "朋友之间互相帮助", "学习语言需要坚持", "看看这本书怎么样", "传统文化的传承与发展",
            )
            val koProbes = listOf(
                "먹었어요", "눈을 떴다", "공부하셨겠습니다", "추워서 집에", "들어오는 어슴푸레한 빛이",
                "확인할 수 있었다", "파악되지 않았다", "친하다고 하더라도", "내려다볼 일이 뭐가",
                "생겼나 싶어 그의", "살피려 해도", "등지고 역광을", "보이지 않았다", "분명한 건 룸메이트",
                "앉아 저를 내려다보고", "있다는 점이었다", "걸치고 앉아 있는", "비추고 있어 그",
                "어렵지 않게", "같이 쓰고 있는",
            )
            store.lookup("渡口")
            store.lookup("먹다")
            matcher.wordEnds("渡口") // jieba's dictionary loads once per process
            // Where the Chinese time goes: the cut alone, and the lookup without it.
            run {
                val cut = DoubleArray(zhProbes.size)
                val plain = DoubleArray(zhProbes.size)
                for ((i, probe) in zhProbes.withIndex()) {
                    val q = "$probe${(0x5E00 + i).toChar()}"
                    var t = System.nanoTime()
                    matcher.wordEnds(q)
                    cut[i] = (System.nanoTime() - t) / 1_000_000.0
                    t = System.nanoTime()
                    store.lookup(q)
                    plain[i] = (System.nanoTime() - t) / 1_000_000.0
                }
                cut.sort()
                plain.sort()
                android.util.Log.i(
                    "YeduPopupBench",
                    "zh cut median=${"%.3f".format(cut[cut.size / 2])} max=${"%.3f".format(cut.last())} | plain lookup median=${"%.2f".format(plain[plain.size / 2])} max=${"%.2f".format(plain.last())}",
                )
            }
            fun measure(probes: List<String>, korean: Boolean): DoubleArray {
                val samples = DoubleArray(probes.size * 5)
                var n = 0
                for (round in 0 until 5) {
                    for ((i, probe) in probes.withIndex()) {
                        // A distinct string each time: past the Kotlin cache.
                        val q = if (korean) "$probe ${(0xAC00 + round * 97 + i).toChar()}" else "$probe${(0x4E00 + round * 97 + i).toChar()}"
                        val t = System.nanoTime()
                        val groups = store.lookup(q, matcher)
                        samples[n++] = (System.nanoTime() - t) / 1_000_000.0
                        if (round == 0 && i < 4) {
                            android.util.Log.i("YeduPopupBench", "probe=$probe first=${groups.firstOrNull()?.term} trace=${groups.firstOrNull()?.trace}")
                        }
                    }
                }
                samples.sort()
                return samples
            }
            val zhMs = measure(zhProbes, false)
            val koMs = measure(koProbes, true)
            fun p(a: DoubleArray, q: Int) = a[minOf(a.size - 1, a.size * q / 100)]
            android.util.Log.i(
                "YeduPopupBench",
                "zh dicts=${zh.size} median=${"%.2f".format(p(zhMs, 50))} p95=${"%.2f".format(p(zhMs, 95))} max=${"%.2f".format(zhMs.last())} | " +
                    "ko dicts=${ko.size} median=${"%.2f".format(p(koMs, 50))} p95=${"%.2f".format(p(koMs, 95))} max=${"%.2f".format(koMs.last())}",
            )
            assertEquals("说梦话", store.lookup("说了梦话就醒了", matcher).first().term)
            assertTrue("Chinese popup lookup median ${p(zhMs, 50)} ms", p(zhMs, 50) < 8.0)
            // Korean pays ~1 ms per styled sense (KRDICT's structured entries): the first 3 are
            // styled in the lookup, the rest when the popup shows them (2026-12-08: 9.2 ms).
            assertTrue("Korean popup lookup median ${p(koMs, 50)} ms", p(koMs, 50) < 12.0)
        } finally {
            store.close()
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

    private fun writeYomitanZip(file: File, title: String, termBank: String?, metaBank: String?) {
        ZipOutputStream(file.outputStream()).use { zip ->
            zip.putNextEntry(ZipEntry("index.json"))
            zip.write("""{"title":"$title","format":3,"revision":"2026.12","sourceLanguage":"zh"}""".toByteArray(Charsets.UTF_8))
            zip.closeEntry()
            if (termBank != null) {
                zip.putNextEntry(ZipEntry("term_bank_1.json"))
                zip.write(termBank.toByteArray(Charsets.UTF_8))
                zip.closeEntry()
            }
            if (metaBank != null) {
                zip.putNextEntry(ZipEntry("term_meta_bank_1.json"))
                zip.write(metaBank.toByteArray(Charsets.UTF_8))
                zip.closeEntry()
            }
        }
    }

    @Test
    fun tablesKeepTheirTextHeadersAndImagesOnEveryPage() {
        val rows = (1..60).joinToString("") { "<tr><td>第${it}行</td><td><p>这一格的文字比较长，所以要分成好几行才放得下，行号是$it。</p><p>第二段。</p></td></tr>" }
        val long = "很长的一格，比一页还要高，应该在两行之间断开。".repeat(120)
        val body = "<p>表前。</p><table><thead><tr><th>编号</th><th>内容</th></tr></thead><tbody>$rows" +
            "<tr><td>长<a href=\"#end\"><img src=\"art1.png\"/></a></td><td>$long</td></tr></tbody></table><p id=\"end\">表后。</p>"
        val file = File.createTempFile("reader-tables-", ".epub", cacheDir)
        try {
            writeMixedEpub(file, body)
            ReaderBook.open(file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val chapter = NativeBookSession(reader, "table-test").chapter("表", 0)
                val source = requireNotNull(chapter.source)
                val table = source.tables.single()
                assertEquals(1, table.headerRows)
                val density = InstrumentationRegistry.getInstrumentation().targetContext.resources.displayMetrics.density
                fun lay(scroll: Boolean) = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified, chapter = chapter, fullPageBitmap = null, widthPx = 1080, heightPx = 1800,
                    density = density, fontScale = 1f, layout = ReaderLayout(fontSize = 20f, vertical = false, spread = false, continuousScroll = scroll),
                )
                for (laid in listOf(false, true).map(::lay)) {
                    val lines = laid.pages.flatMap { it.lines }
                    // Every letter of the table is there once.
                    val shown = lines.filterNot { it.repeated }.sortedBy { it.utf16Start }
                    shown.zipWithNext().forEach { (a, b) -> assertTrue("${a.text}|${b.text}", a.utf16End <= b.utf16Start) }
                    val letters = shown.sumOf { line -> line.text.count { !it.isWhitespace() } }
                    assertEquals(chapter.paragraphs.sumOf { text -> text.count { !it.isWhitespace() } }, letters)
                    assertEquals(1, laid.pages.sumOf { it.images.size })
                    assertEquals("end", laid.pages.flatMap { it.images }.single().link?.fragment)
                }
                // Scrolling draws every line that is on the screen, though cells stand side by side.
                val scrolled = lay(true)
                val all = scrolled.pages.single().lines
                for (top in 0..scrolled.contentHeight.toInt() step 400) {
                    val drawn = scrolled.visibleLineRange(top.toFloat(), 1800f)
                    all.forEachIndexed { i, line -> if (line.y < top + 1800f && line.y + line.height > top) assertTrue("$top: ${line.text}", i in drawn) }
                }
                val paged = lay(false)
                assertTrue(paged.pages.size > 3)
                paged.pages.zipWithNext().forEach { (a, b) -> assertTrue(a.startOffset < b.startOffset) }
                for ((number, page) in paged.pages.withIndex()) {
                    for (line in page.lines) assertTrue("page $number: ${line.text}", line.y + line.height <= 1800f)
                    // Pages with more of the table begin with its header.
                    val inTable = page.lines.first().utf16Start in table.offset until table.endOffset
                    if (number > 0 && inTable) assertTrue("page $number", page.lines.first().repeated)
                }
            }
        } finally {
            file.delete()
        }
    }

    private fun writeMixedEpub(
        file: File,
        body: String = """<h2>第一章 渡口</h2><p>正文𠀀<ruby>雾<rt>wù</rt></ruby>起。</p><div><img src="art1.png" style="display:block"/></div><hr/><blockquote style="margin-left:2em"><p>引文一句。</p></blockquote><p style="text-align:center;text-indent:0">尾声</p><div><img src="art2.png" style="display:block"/></div>""",
    ) {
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
              <body>$body</body></html>""",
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

    @Test
    fun smallPicturesStandInTheLineAndOthersKeepTheirMargins() = runBlocking {
        val file = File.createTempFile("reader-pictures-", ".epub", cacheDir)
        try {
            writeMixedEpub(
                file,
                """<p>先点<img src="art1.png" style="height:1em"/>再继续。</p>
                <p style="text-align:center"><img src="art1.png" style="height:1em"/>开头</p>
                <div style="margin-left:4em;margin-right:2em"><img src="art2.png" style="display:block;width:100%"/></div>
                <p>""" + "江面有灯。".repeat(60) + "</p>",
            )
            ReaderBook.open(file.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val chapter = NativeBookSession(reader).chapter("第一章", 0)
                val illustrations = requireNotNull(chapter.source).illustrations
                assertEquals(listOf(1f, 1f, 0f), illustrations.map { it.lineHeight })
                for (vertical in listOf(false, true)) {
                    val laid = NativeReaderLayoutEngine.layout(
                        language = BookLanguage.Simplified,
                        chapter = chapter,
                        fullPageBitmap = null,
                        widthPx = 1080,
                        heightPx = 1800,
                        density = 3f,
                        fontScale = 1f,
                        layout = ReaderLayout(vertical = vertical),
                    )
                    val page = laid.pages.first()
                    val (inText, atStart, block) = laid.pages.flatMap { it.images }
                    // Every page can be turned to, also one with only a picture.
                    laid.pages.forEachIndexed { number, one -> assertEquals(number, laid.pageIndexForOffset(one.startOffset)) }
                    val line = page.lines.first { it.text.contains("再继续") }
                    assertTrue(line.text.contains("先点再继续"))
                    val k = line.text.indexOf('再')
                    if (vertical) {
                        assertTrue(inText.dest.top >= line.y + line.charOffsets[k - 1] + line.fontSize * 0.9f)
                        assertTrue(inText.dest.bottom <= line.y + line.charOffsets[k] + 0.1f)
                        assertTrue(atStart.dest.bottom <= page.lines.first { it.text == "开头" }.y + 0.1f)
                    } else {
                        assertTrue(inText.dest.left >= line.x + line.charOffsets[k - 1] + line.fontSize * 0.9f)
                        assertTrue(inText.dest.right <= line.x + line.charOffsets[k] + 0.1f)
                        assertTrue(inText.dest.top >= line.y && inText.dest.bottom <= line.y + line.height)
                        val start = page.lines.first { it.text == "开头" }
                        assertTrue(atStart.dest.right <= start.x + 0.1f)
                        // Centred with the picture.
                        assertEquals(laid.pageWidth - (start.x + start.width), atStart.dest.left, 4f)
                        assertEquals(line.fontSize * 4f, block.dest.left, 1f)
                        assertTrue(block.dest.right <= laid.pageWidth - line.fontSize * 2f + 1f)
                    }
                }
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun pagesLeaveNoLineAlone() {
        for (vertical in listOf(false, true)) {
            for (length in 20..400 step 19) {
                val chapter = ReaderChapter("第一章", List(12) { "江面有灯火远山含烟水平如镜".repeat(40).take(length + it * 7) })
                val laid = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified,
                    chapter = chapter,
                    fullPageBitmap = null,
                    widthPx = 1080,
                    heightPx = 1800,
                    density = 3f,
                    fontScale = 1f,
                    layout = ReaderLayout(vertical = vertical),
                )
                var start = 0
                for (paragraph in chapter.paragraphs) {
                    val end = start + paragraph.length
                    val perPage = laid.pages.map { page -> page.lines.count { it.utf16End > start && it.utf16Start < end } }.filter { it > 0 }
                    if (perPage.size > 1) assertTrue("$vertical $length: $perPage", perPage.first() > 1 && perPage.last() > 1)
                    start = end + 1
                }
            }
        }
    }

    @Test
    fun continuousScrollLayoutReflowProgressAndStats() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val paragraphs = List(40) { i ->
            "第${i + 1}段：春江潮水连海平，海上明月共潮生。滟滟随波千万里，何处春江无月明。"
        }
        val chapter = ReaderChapter("第一章", paragraphs)
        val portraitLayout = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 1080,
            heightPx = 1800,
            density = 3f,
            fontScale = 1f,
            layout = ReaderLayout(fontSize = 22f, continuousScroll = true),
        )
        assertTrue(portraitLayout.continuous)
        assertEquals(1, portraitLayout.pages.size)
        assertTrue(
            "continuous chapter must overflow one viewport: ${portraitLayout.contentHeight} vs ${portraitLayout.pageHeight}",
            portraitLayout.contentHeight > portraitLayout.pageHeight * 1.5f,
        )

        // Scroll partway down, verify O(visible) line range is bounded and top offset advances.
        val midY = portraitLayout.contentHeight * 0.45f
        val visibleRange = portraitLayout.visibleLineRange(midY, portraitLayout.pageHeight)
        assertFalse(visibleRange.isEmpty())
        assertTrue(
            "visibleLineRange should cull offscreen lines",
            visibleRange.count() < portraitLayout.pages.first().lines.size,
        )
        val anchorOffset = portraitLayout.topVisibleOffset(midY)
        assertTrue("topVisibleOffset should advance when scrolled", anchorOffset > 100)

        // Reflow to landscape + larger font and verify anchor sentence maps back to the same offset.
        val reflowed = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 2200,
            heightPx = 900,
            density = 3f,
            fontScale = 1f,
            layout = ReaderLayout(fontSize = 30f, continuousScroll = true),
        )
        val reflowY = reflowed.scrollYForOffset(anchorOffset, reflowed.pageHeight)
        val reflowAnchor = reflowed.topVisibleOffset(reflowY)
        assertTrue(
            "reflow must keep reading anchor close: $reflowAnchor vs $anchorOffset",
            kotlin.math.abs(reflowAnchor - anchorOffset) <= 32,
        )

        // Verify monotonic character counting: forward counts, back-and-forth never double-counts.
        val highWater = HashMap<Int, Int>()
        var charsRead = 0
        highWater[0] = 0
        fun simulateScroll(toOffset: Int) {
            val hw = highWater[0] ?: 0
            if (toOffset > hw) {
                charsRead += countChapterCharsInRange(chapter, hw, toOffset, BookLanguage.Simplified)
                highWater[0] = toOffset
            }
        }
        simulateScroll(anchorOffset)
        val charsOnce = charsRead
        assertTrue("scrolling forward must credit Han chars", charsOnce > 50)
        // Scroll back up to start and back down to anchorOffset -> 0 extra chars.
        simulateScroll(0)
        simulateScroll(anchorOffset)
        assertEquals("re-scrolling back and forth must never double-count", charsOnce, charsRead)

        // Verify durable synchronous place commit + idempotent SQLite session flush survive fresh store reopen.
        val dbName = "continuous_scroll_test_${System.nanoTime()}.db"
        val store = ReadingStatsStore(context, dbName)
        try {
            val sessionId = "continuous-scroll-session-1"
            val rec1 = ReadingSessionRecord(
                id = sessionId,
                bookId = "scroll-book-1",
                bookTitle = "长卷测试",
                korean = false,
                dayEpoch = 20_790L,
                startedMs = 1_796_000_000_000L,
                endedMs = 1_796_000_010_000L,
                seconds = 10,
                chars = charsOnce,
                pageTurns = 0,
            )
            store.upsertSession(rec1)
            // Crash-safe periodic update of the same session replaces in place (no duplicate rows).
            store.upsertSession(rec1.copy(endedMs = 1_796_000_020_000L, seconds = 20, chars = charsOnce + 40))
            val reopened = ReadingStatsStore(context, dbName)
            try {
                val totals = reopened.bookTotals("scroll-book-1")
                assertEquals(1, totals.sessions)
                assertEquals(20, totals.seconds)
                assertEquals(charsOnce + 40, totals.chars)
            } finally {
                reopened.close()
            }
        } finally {
            store.close()
            context.deleteDatabase(dbName)
        }

        // Verify ReaderLayoutSaver and ReaderDefaultsStore persist continuousScroll cleanly.
        val defaults = ReaderDefaultsStore(context)
        val before = defaults.get()
        try {
            defaults.saveDirection(vertical = false, spread = false, continuousScroll = true)
            assertTrue(defaults.get().layout.continuousScroll)
            defaults.saveDirection(vertical = false, spread = false, continuousScroll = false)
            assertFalse(defaults.get().layout.continuousScroll)
        } finally {
            defaults.saveDirection(before.layout.vertical, before.layout.spread, before.layout.continuousScroll)
        }
    }

    @Test
    fun wordTapHitboxAccuracyAndGenerousArea() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        // 1. Exact glyph box mapping: right side (85%) of each char must still select that char.
        val sample = "你好世界"
        val offsets = floatArrayOf(0f, 60f, 120f, 180f, 240f)
        assertEquals(0, NativePageView.findTapCharIndex(offsets, sample, 5f))
        assertEquals(0, NativePageView.findTapCharIndex(offsets, sample, 30f))
        assertEquals(0, NativePageView.findTapCharIndex(offsets, sample, 55f))
        assertEquals(1, NativePageView.findTapCharIndex(offsets, sample, 65f))
        assertEquals(1, NativePageView.findTapCharIndex(offsets, sample, 115f))
        assertEquals(3, NativePageView.findTapCharIndex(offsets, sample, 235f))

        // 2. Generous line hit area + closest-line selection + punctuation snapping on NativePageView.
        val chapter = ReaderChapter("测试", listOf("春江，潮水连海平。", "海上明月共潮生。"))
        val laidOut = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 1080,
            heightPx = 1800,
            density = 3f,
            fontScale = 1f,
            layout = ReaderLayout(fontSize = 22f),
        )
        val basePalette = YeduPalette(
            dark = false,
            base = androidx.compose.ui.graphics.Color(0xFFEFF1F5),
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
            val view = NativePageView(context)
            view.measure(
                android.view.View.MeasureSpec.makeMeasureSpec(1080, android.view.View.MeasureSpec.EXACTLY),
                android.view.View.MeasureSpec.makeMeasureSpec(1800, android.view.View.MeasureSpec.EXACTLY),
            )
            view.layout(0, 0, 1080, 1800)
            view.show(
                chapter = laidOut,
                sourceOffset = 0,
                language = BookLanguage.Simplified,
                font = ReaderFont.Serif,
                palette = palette,
                match = null,
                saved = emptyList(),
                spoken = null,
                vocabulary = VocabularyOverlay(),
            )
            val firstLine = laidOut.pages.first().lines.first { it.utf16End > it.utf16Start }
            val midY = laidOut.marginTop + firstLine.baseline - firstLine.fontSize * 0.4f

            // Tap 10dp to the left of the first character -> still hits first character ("春").
            val leftEdgeTap = view.buildTapLookupSelection(laidOut.marginLeft + firstLine.x - 10f * 3f, midY)
            assertNotNull("tapping slightly left of line start should hit first word", leftEdgeTap)
            assertTrue(leftEdgeTap!!.text.startsWith("春"))

            // Tap slightly above the first line (10dp above glyph top) -> still hits first line.
            val aboveLineTap = view.buildTapLookupSelection(
                laidOut.marginLeft + firstLine.x + firstLine.charOffsets[1] * 0.8f,
                laidOut.marginTop + firstLine.baseline - firstLine.fontSize * 0.95f - 10f * 3f,
            )
            assertNotNull("tapping slightly above line should still hit word", aboveLineTap)
            assertTrue(aboveLineTap!!.text.startsWith("春"))

            // Tap directly on the comma '，' (index 2) -> snaps cleanly to adjacent Han character.
            val commaMidX = laidOut.marginLeft + firstLine.x + (firstLine.charOffsets[2] + firstLine.charOffsets[3]) * 0.5f
            val commaTap = view.buildTapLookupSelection(commaMidX, midY)
            assertNotNull("grazing punctuation should snap to adjacent word", commaTap)
            assertFalse("snapped lookup should not start with comma", commaTap!!.text.startsWith("，"))
        }
    }

    @Test
    fun koreanTapLookupSelectsExactSyllableIncludingParticles() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val chapter = ReaderChapter("계곡으로", listOf("계곡으로 걸어갔다."))
        val laidOut = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Korean,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 1080,
            heightPx = 1800,
            density = 3f,
            fontScale = 1f,
            layout = ReaderLayout(fontSize = 24f),
        )
        val basePalette = YeduPalette(
            dark = false,
            base = androidx.compose.ui.graphics.Color(0xFFEFF1F5),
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
            val view = NativePageView(context)
            view.measure(
                android.view.View.MeasureSpec.makeMeasureSpec(1080, android.view.View.MeasureSpec.EXACTLY),
                android.view.View.MeasureSpec.makeMeasureSpec(1800, android.view.View.MeasureSpec.EXACTLY),
            )
            view.layout(0, 0, 1080, 1800)
            view.show(
                chapter = laidOut,
                sourceOffset = 0,
                language = BookLanguage.Korean,
                font = ReaderFont.Serif,
                palette = palette,
                match = null,
                saved = emptyList(),
                spoken = null,
                vocabulary = VocabularyOverlay(),
            )
            val line = laidOut.pages.first().lines.first { it.utf16End > it.utf16Start && it.text.startsWith("계곡으로") }
            val midY = laidOut.marginTop + line.baseline - line.fontSize * 0.4f
            fun tapAt(charIdx: Int): ViewportSelection? {
                val x = laidOut.marginLeft + line.x + (line.charOffsets[charIdx] + line.charOffsets[charIdx + 1]) * 0.5f
                return view.buildTapLookupSelection(x, midY)
            }

            val tap0 = tapAt(0)
            assertEquals(line.utf16Start + 0, tap0?.offset)
            assertTrue(tap0?.text?.startsWith("계곡으로") == true)

            val tap1 = tapAt(1)
            assertEquals(line.utf16Start + 1, tap1?.offset)
            assertTrue(tap1?.text?.startsWith("곡으로") == true)

            val tap2 = tapAt(2)
            assertEquals(line.utf16Start + 2, tap2?.offset)
            assertTrue(tap2?.text?.startsWith("으로") == true)

            val tap3 = tapAt(3)
            assertEquals(line.utf16Start + 3, tap3?.offset)
            assertTrue(tap3?.text?.startsWith("로") == true)
        }
    }

    @Test
    fun fastRepeatedContinuousScrollNeverResetsToTopOnRecomposition() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val paragraphs = List(60) { i ->
            "第${i + 1}段：春江潮水连海平，海上明月共潮生。滟滟随波千万里，何处春江无月明。"
        }
        val chapter = ReaderChapter("长章", paragraphs)
        val laidOut = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 1080,
            heightPx = 1800,
            density = 3f,
            fontScale = 1f,
            layout = ReaderLayout(fontSize = 22f, continuousScroll = true),
        )
        val basePalette = YeduPalette(
            dark = false,
            base = androidx.compose.ui.graphics.Color(0xFFEFF1F5),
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
            val view = NativePageView(context)
            view.measure(
                android.view.View.MeasureSpec.makeMeasureSpec(1080, android.view.View.MeasureSpec.EXACTLY),
                android.view.View.MeasureSpec.makeMeasureSpec(1800, android.view.View.MeasureSpec.EXACTLY),
            )
            view.layout(0, 0, 1080, 1800)
            var latestReported = 0
            view.onScrollProgress = { sp -> latestReported = sp.topOffset }
            view.show(laidOut, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
            assertEquals(0, view.currentScrollOffset())

            // Scroll down twice rapidly before Compose has updated sourceOffset from 0.
            assertTrue(view.scrollByPage(true))
            val afterFirst = view.currentScrollOffset()!!
            assertTrue("first scroll must move down", afterFirst > 100)

            // Simulate an unrelated Compose recomposition (e.g. 1s timer tick) echoing stale sourceOffset = 0.
            view.show(laidOut, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
            assertEquals("stale recomposition must NEVER reset scroll to top", afterFirst, view.currentScrollOffset())

            // Scroll down again, then deliver out-of-order echo of afterFirst followed by afterSecond.
            assertTrue(view.scrollByPage(true))
            val afterSecond = view.currentScrollOffset()!!
            assertTrue("second scroll must advance further", afterSecond > afterFirst)
            view.show(laidOut, afterFirst, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
            assertEquals("out-of-order echo of earlier scroll must NOT jump backward", afterSecond, view.currentScrollOffset())
            view.show(laidOut, afterSecond, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
            assertEquals(afterSecond, view.currentScrollOffset())
            assertEquals(afterSecond, latestReported)

            // Genuine external navigation back to chapter start (e.g. Contents jump to 0) MUST work.
            view.show(laidOut, 0, BookLanguage.Simplified, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
            assertEquals("explicit external jump to 0 must move to top", 0, view.currentScrollOffset())
        }
    }

    @Test
    fun punctuationSqueezeSharesBlankHalves() {
        val text = "说「好。」（走）。"
        val chapter = ReaderChapter("挤标点", listOf(text), source = ImportedChapter(listOf(0), text, null))
        val baseLayout = ReaderLayout(fontSize = 24f, squeezePunct = true, latinGap = false)
        val squeezed = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 1200,
            heightPx = 800,
            density = 1f,
            fontScale = 1f,
            layout = baseLayout,
        )
        val unsqueezed = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = chapter,
            fullPageBitmap = null,
            widthPx = 1200,
            heightPx = 800,
            density = 1f,
            fontScale = 1f,
            layout = baseLayout.copy(squeezePunct = false),
        )
        val sqLine = squeezed.pages.first().lines.first()
        val unsqLine = unsqueezed.pages.first().lines.first()
        assertEquals(text, sqLine.text)
        assertTrue(
            "Squeezed width (${sqLine.width}) must not exceed unsqueezed width (${unsqLine.width})",
            sqLine.width <= unsqLine.width + 0.5f,
        )
        // Nothing adjacent: squeezePunct leaves width unchanged.
        val plain = "他说好。走了"
        val plainChapter = ReaderChapter("普通", listOf(plain), source = ImportedChapter(listOf(0), plain, null))
        val plainSq = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = plainChapter,
            fullPageBitmap = null,
            widthPx = 1200,
            heightPx = 800,
            density = 1f,
            fontScale = 1f,
            layout = baseLayout,
        ).pages.first().lines.first()
        val plainUnsq = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = plainChapter,
            fullPageBitmap = null,
            widthPx = 1200,
            heightPx = 800,
            density = 1f,
            fontScale = 1f,
            layout = baseLayout.copy(squeezePunct = false),
        ).pages.first().lines.first()
        assertEquals(plainUnsq.width, plainSq.width, 0.5f)
    }

    @Test
    fun stage3VocabularyHighlightsAnalysisAnkiAndLanMerge() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = File(cacheDir, "stage3-vocab-${UUID.randomUUID()}")
        tempRoot.mkdirs()
        val isolated = object : ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
        }
        try {
            // 1. Pinyin tone coloring & HSK/TOCFL/Korean level badges.
            val tones = pinyinToneSpans("shuō huà", "说话")
            assertEquals(2, tones.size)
            assertEquals(1u.toUByte(), tones[0].tone)
            assertEquals(4u.toUByte(), tones[1].tone)
            assertTrue(wordLevelBadgesForLang("說話", "zh").any { it.startsWith("HSK") })
            assertTrue(wordLevelBadgesForLang("가게", "ko").any { it.contains("Korean 1") })
            assertTrue(curriculumLevelMetas(CurriculumKind.HSK2025).sumOf { it.wordCount.toInt() } > 10_000)

            // 2. Persistent VocabularyStore + custom list + script folding + LAN merge.
            val store = VocabularyStore(isolated)
            store.toggleLevel(CurriculumKind.HSK2025, 1, true)
            store.setWordKnown("渡口", "zh", known = true)
            store.addNames(listOf("白柳"), "zh")
            val parsedWords = parseImportedWordList("# comment\nword\tcount\n灯笼\t9\n石阶\t4\n")
            assertEquals(listOf("灯笼", "石阶"), parsedWords)
            store.addWordList("Harbor", "zh", words = parsedWords)
            val reloaded = store.load()
            assertTrue(1 in reloaded.hsk2025Levels)
            assertTrue("渡口" in reloaded.markedKnown("zh"))
            assertTrue("白柳" in reloaded.names("zh"))
            assertEquals(1, reloaded.wordLists.size)

            // 3. VocabMatcher highlights + Anki status mapping + script-variant folding.
            val ankiSnap = AnkiCardSnapshot(
                mapOf(
                    "zh" to AnkiStatusWords(
                        newWords = listOf("缆桩"),
                        learningWords = listOf("竹篙"),
                        youngWords = listOf("清晨"),
                        matureWords = listOf("说话", "印度"),
                    ),
                ),
            )
            val matcher = VocabMatcher(reloaded.toSnapshotInput(ankiSnap))
            // Chinese cards give no Japanese words.
            assertEquals("", matcher.exportKnownWords("ja", false))
            assertTrue(matcher.isKnown("燈籠", "zh")) // Traditional folds to 灯笼 from imported list.
            assertEquals(WordKnowledgeStatus.ANKI_NEW, matcher.wordStatus("缆桩", "zh"))
            assertEquals(WordKnowledgeStatus.ANKI_MATURE, matcher.wordStatus("說話", "zh"))
            val text = "白柳在渡口拿着竹篙看着缆桩和灯笼。"
            val unknownSpans = matcher.highlightChapter(text, "zh", 1u)
            val unknownTerms = unknownSpans.map { text.substring(it.start.toInt(), it.end.toInt()) }
            assertTrue("竹篙 should be highlighted unknown, got $unknownTerms", "竹篙" in unknownTerms)
            assertTrue("缆桩 should be highlighted unknown, got $unknownTerms", "缆桩" in unknownTerms)
            assertFalse("渡口 is marked known", "渡口" in unknownTerms)
            assertFalse("灯笼 is in imported list", "灯笼" in unknownTerms)
            assertFalse("白柳 is a saved name", "白柳" in unknownTerms)
            val ankiSpans = matcher.highlightChapter(text, "zh", 2u)
            assertTrue("Anki mode should classify 缆桩 as status=1 (New)", ankiSpans.any {
                text.substring(it.start.toInt(), it.end.toInt()) == "缆桩" && it.status == 1u.toUByte()
            })

            // 4. Real BookAnalysisSession + section toggle + UTF-8 study list TSV export.
            val txtFile = File(tempRoot, "stage3-sample.txt")
            txtFile.writeText(
                "第一章 雾渡\n白柳在渡口看着缆桩，缆桩旁边挂着灯笼。\n缆桩被雨水打湿了。\n\n" +
                    "第二章 竹篙\n竹篙靠在石阶上，石阶通向渡口。\n",
                Charsets.UTF_8,
            )
            ReaderBook.open(txtFile.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use { book ->
                val session = BookAnalysisSession.build(book, matcher, "zh")
                val fullReport = session.report(matcher, emptyList(), 200u)
                assertEquals(2u, fullReport.includedSections)
                assertTrue(fullReport.totalCharacters > 20u)
                assertTrue(fullReport.totalWords > 10u)
                assertTrue(fullReport.knownWordOccurrences > 0u)
                val chapter1Only = session.report(matcher, listOf(1u), 200u)
                assertEquals(1u, chapter1Only.includedSections)
                assertTrue(chapter1Only.totalCharacters < fullReport.totalCharacters)
                val tsv = WordCounts.ofProfiles(emptyList()).use { library ->
                    DictionaryEngine.open(File(tempRoot, "study-dictionaries").path).use { dicts ->
                        session.studyListTsv(matcher, emptyList(), library, dicts)
                    }
                }
                assertTrue(tsv.startsWith("word\tcount\tlevel\tlibrary_count\tfrequency\tparagraph\n"))
                val rain = tsv.lines().first { it.startsWith("雨水\t") }.split("\t")
                assertEquals("缆桩被雨水打湿了。", rain[5])
                // Desktop analysis: the rare out-of-dictionary 缆桩 is split again (缆/桩).
                assertTrue(tsv.contains("雨水\t"))
                assertTrue(tsv.contains("\n缆\t"))
                assertFalse("known word 渡口 must not appear in unknown study list", tsv.contains("\n渡口\t"))
            }

            // 5. AnkiDroidStore markup stripping + cache round trip + connection check.
            assertEquals("渡口", stripAnkiMarkup("<b>渡口</b>[dùkǒu]&nbsp;"))
            val ankiStore = AnkiDroidStore(isolated)
            ankiStore.saveCachedSnapshot(ankiSnap)
            assertEquals(ankiSnap, ankiStore.loadCachedSnapshot())
            // On Pixel 8 Pro with AnkiDroid installed, connectionState must be PermissionNeeded or Ready.
            val conn = AnkiDroidStore(baseContext).connectionState()
            assertNotNull(conn)

            // 6. LAN vocabulary protocol round trip + merge.
            val lanVocab = LanVocabularyConfig(
                hsk2025 = listOf(1, 2),
                markedZh = listOf("河堤"),
                namesZh = listOf("阿棠"),
                lists = listOf(LanVocabularyListSync("Synced", false, listOf("晨雾"))),
                readBooks = listOf(
                    LanReadBook("ab".repeat(32), false, "雾渡", 1_700_000_000, 90, 10, listOf("渡船", "河堤"), started = 20_000, finished = 20_004, han = 5_000),
                ),
                takenBackZh = listOf("河堤"),
                lookups = listOf(LanLookup("渡船", false, 3, 1_700_000_000, 1_700_000_500, "ab".repeat(32))),
            )
            val settingsJson = LanPortableSettings(vocabulary = lanVocab).json()
            val roundTripped = JSONObject()
                .put("offers", JSONArray())
                .put("settings", settingsJson)
                .manifest()
            assertEquals(lanVocab, roundTripped.settings.vocabulary)
            val merged = store.mergeLanVocabularyConfig(lanVocab)
            assertTrue(2 in merged.hsk2025Levels)
            assertTrue("河堤" in merged.markedKnown("zh"))
            assertTrue("阿棠" in merged.names("zh"))
            assertTrue(merged.wordLists.any { it.name == "Synced" && "晨雾" in it.words })

            // 7. Desktop-shaped JSON (serde field names, null dates) parses.
            val desktopVocab = JSONObject(
                """{"hsk2025":[],"read_books":[{"id":"${"cd".repeat(32)}","korean":true,"title":"t","read":5,"percent":80,""" +
                    """"min_count":3,"words":["사람"],"no_words":false,"started":null,"finished":null,"han":0}],""" +
                    """"taken_back_ko":["사람"],"lookups":[{"word":"사람","korean":true,"count":2,"first":1,"last":2,"book":""}]}""",
            )
            val desktopParsed = JSONObject().put("offers", JSONArray())
                .put("settings", JSONObject().put("vocabulary", desktopVocab)).manifest().settings.vocabulary!!
            assertEquals(null, desktopParsed.readBooks.single().started)
            assertEquals(listOf("사람"), desktopParsed.takenBackKo)
            assertEquals(2, desktopParsed.lookups.single().count)

            // 8. Read marks and exclusions use the same Rust merge as the desktop.
            val incomingBook = lanVocab.readBooks.single()
            val noAcross: (List<ReadBookRecord>, String, VocabularyState) -> AcrossReading =
                { _, _, _ -> AcrossReading(emptyList(), 0u, 0u, false) }
            val withRead = store.mergeLanVocabularyConfig(lanVocab)
            assertEquals(listOf("渡船", "河堤"), withRead.readBooks.single { it.bookId == incomingBook.id }.words)
            assertTrue("河堤" in withRead.takenBack("zh"))
            assertEquals(withRead, store.mergeLanVocabularyConfig(lanVocab))
            val remarked = incomingBook.copy(read = incomingBook.read + 1, words = listOf("渡船"), started = null, finished = null)
            val afterRemark = store.mergeLanVocabularyConfig(lanVocab.copy(readBooks = listOf(remarked)))
            val kept = afterRemark.readBooks.single { it.bookId == incomingBook.id }
            assertEquals(listOf("渡船"), kept.words)
            assertEquals(20_000L, kept.started)

            // 8b. A mark taken away on another device after it was made is dropped; an earlier one isn't.
            val olderUnmark = LanSyncTombstones(unmarkedRead = mapOf(kept.bookId to kept.markedAt - 1000))
            assertNull(store.pruneReadBooks({ olderUnmark.isReadUnmarked(it.bookId, it.markedAt) }, noAcross))
            val laterUnmark = LanSyncTombstones(unmarkedRead = mapOf(kept.bookId to kept.markedAt + 500))
            val pruned = store.pruneReadBooks({ laterUnmark.isReadUnmarked(it.bookId, it.markedAt) }, noAcross)!!
            assertTrue(pruned.readBooks.none { it.bookId == kept.bookId })
            assertTrue(store.load().readBooks.none { it.bookId == kept.bookId })

            // 9. Lookups merge per word: max count, earliest first, latest last; a repeat changes nothing.
            val lookupDb = "lan-lookups-test.db"
            val lookupStats = ReadingStatsStore(baseContext, lookupDb)
            try {
                lookupStats.recordLookup(lookupKey("渡船", "zh"), "渡船", "x", "zh", nowS = 1_700_000_100)
                assertEquals(1, lookupStats.mergeLookups(lanVocab.lookups))
                val row = lookupStats.lookupOf(lookupKey("渡船", "zh"))!!
                assertEquals(3, row.count)
                assertEquals(1_700_000_000L, row.firstS)
                assertEquals(1_700_000_500L, row.lastS)
                assertEquals(0, lookupStats.mergeLookups(lanVocab.lookups))
            } finally {
                lookupStats.close()
                baseContext.deleteDatabase(lookupDb)
            }
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun stage3dShelfCacheCustomColumnsMarkReadCollectionAndReadingPath() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = File(baseContext.cacheDir, "stage3d_test_${System.nanoTime()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
        }
        try {
            // 1. Custom columns persistence & formatting.
            val meta = LibraryMetadataStore(isolated)
            var cols = meta.addColumn("Genre", CustomColumnType.Text)
            cols = meta.addColumn("Rating", CustomColumnType.Rating)
            cols = meta.addColumn("Completed", CustomColumnType.YesNo)
            // Built-in desktop Library column names are rejected to prevent sync collisions.
            cols = meta.addColumn("Finished", CustomColumnType.YesNo)
            cols = meta.addColumn("Series", CustomColumnType.Text)
            assertEquals(3, cols.columns.size)
            val genreId = cols.columns.first { it.name == "Genre" }.id
            val ratingId = cols.columns.first { it.name == "Rating" }.id
            val completedId = cols.columns.first { it.name == "Completed" }.id
            cols = meta.setBookValue("book-a", genreId, "Fantasy")
            cols = meta.setBookValue("book-a", ratingId, "4")
            cols = meta.setBookValue("book-a", completedId, "yes")
            val reloadedCols = meta.loadCustomColumns()
            assertEquals("Fantasy", reloadedCols.valueFor("book-a", genreId))
            assertTrue(reloadedCols.matchesTextQuery("book-a", "fant"))
            val labels = reloadedCols.shelfLabelsFor("book-a")
            assertTrue("expected star rating label, got $labels", labels.any { it == "Rating: ★★★★☆" })
            assertTrue("expected yes/no label, got $labels", labels.any { it == "Completed: Yes" })

            // 2. Build & persist compressed profiles for 3 Chinese TXT books.
            val vocabStore = VocabularyStore(isolated)
            var vocab = vocabStore.setWordKnown("渡口", "zh", known = true)
            val initialMatcher = VocabMatcher(vocab.toSnapshotInput(AnkiCardSnapshot()))

            val b1 = File(tempRoot, "b1.txt").apply {
                writeText("第一章 启程\n" + "渡口 灯笼 竹篙 ".repeat(12) + "河堤 ".repeat(6), Charsets.UTF_8)
            }
            val b2 = File(tempRoot, "b2.txt").apply {
                writeText("第一章 雾起\n" + "灯笼 石阶 ".repeat(12) + "河堤 ".repeat(5) + "缆桩 ".repeat(4), Charsets.UTF_8)
            }
            val b3 = File(tempRoot, "b3.txt").apply {
                // Long enough that its heading's words (counted, as on the desktop) stay under 10%.
                writeText("第一章 归航\n" + "灯笼 石阶 竹篙 ".repeat(20), Charsets.UTF_8)
            }
            val p1 = File(tempRoot, "cache/b1.bin")
            val p2 = File(tempRoot, "cache/b2.bin")
            val p3 = File(tempRoot, "cache/b3.bin")

            val s1 = ReaderBook.open(b1.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use {
                buildAndSaveBookProfile(it, initialMatcher, p1.absolutePath, "zh")
            }
            val s2 = ReaderBook.open(b2.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use {
                buildAndSaveBookProfile(it, initialMatcher, p2.absolutePath, "zh")
            }
            val s3 = ReaderBook.open(b3.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use {
                buildAndSaveBookProfile(it, initialMatcher, p3.absolutePath, "zh")
            }
            assertTrue(p1.isFile && p2.isFile && p3.isFile)
            assertTrue(s1.coveragePercent > s2.coveragePercent)

            val reloadedSummaries = summarizeCachedProfiles(listOf(p1.absolutePath, p2.absolutePath, p3.absolutePath), initialMatcher)
            assertEquals(3, reloadedSummaries.filterNotNull().size)

            // 3. Collection report aggregates union unique words across all 3 books.
            val collection = libraryStats(listOf(p1.absolutePath, p2.absolutePath, p3.absolutePath), initialMatcher, "zh", 50u)
            assertEquals(3u, collection.books)
            assertTrue(collection.charsTotal > 100uL)
            assertTrue(collection.vocab >= 5uL)
            assertTrue(collection.widespread.any { it.word == "灯笼" })

            // 4. Reading path: Learn while reading (series order + cumulative learning) & Study before book + TSV export.
            val pathInputs = listOf(
                ReadingPathBookInput("b3", "雾渡 第二部", p3.absolutePath, "雾渡", 20, 0u, 0L, 0.0),
                ReadingPathBookInput("b1", "独本", p1.absolutePath, "", null, 0u, 0L, 0.0),
                ReadingPathBookInput("b2", "雾渡 第一部", p2.absolutePath, "雾渡", 10, 0u, 0L, 0.0),
            )
            val lwr = computeReadingPath(pathInputs, initialMatcher, false, 95f, 10u, 90u)
            assertEquals(listOf("b1", "b2", "b3"), lwr.steps.map { it.bookId })
            assertTrue("path vocab counts should be populated", lwr.pathVocabTotal >= 5u)
            assertTrue("later book b3 should start with high coverage after b1+b2 teach its words", lwr.steps[2].beforeCoveragePercent > 90f)

            val study = computeReadingPath(pathInputs, initialMatcher, true, 95f, 10u, 90u)
            assertEquals(3, study.steps.size)
            val idxB2 = study.steps.indexOfFirst { it.bookId == "b2" }
            val idxB3 = study.steps.indexOfFirst { it.bookId == "b3" }
            assertTrue("series volume 1 must precede volume 2", idxB2 < idxB3)
            val b1Session = ReaderBook.open(b1.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use {
                BookAnalysisSession.build(it, initialMatcher, "zh")
            }
            val tsv = WordCounts.ofProfiles(listOf(p1, p2, p3).map { it.absolutePath }).use { library ->
                DictionaryEngine.open(File(tempRoot, "study-dictionaries").path).use { dicts ->
                    readingPathStepStudyTsv(pathInputs, initialMatcher, "b1", 95f, b1Session, library, dicts)
                }
            }
            assertTrue(tsv.startsWith("word\tcount\tlevel\tlibrary_count\tfrequency\tparagraph\n"))
            val lantern = tsv.lines().first { it.startsWith("灯笼\t") }.split("\t")
            assertTrue("Library count covers the other books", lantern[3].toInt() >= lantern[1].toInt())
            assertTrue("the paragraph has the word: ${lantern[5]}", "灯笼" in lantern[5])

            // 5. Mark books read -> words learned individually and across books, plus take back & restore.
            val prev1 = previewMarkRead(p1.absolutePath, initialMatcher, 90u, 10u)
            val prev2 = previewMarkRead(p2.absolutePath, initialMatcher, 90u, 10u)
            assertTrue("灯笼" in prev1.selectedWords)
            assertTrue("石阶" in prev2.selectedWords)
            val across = computeAcrossBooksLearned(
                listOf(p1.absolutePath, p2.absolutePath),
                listOf(prev1.selectedWords, prev2.selectedWords),
                10u,
                true,
            )
            assertTrue("河堤 appears 6+5=11 times across 2 read books -> learned across books: $across", "河堤" in across)

            vocab = vocabStore.recordReadBook(
                ReadBookRecord("b1", "Book 1", "zh", 10, 90, prev1.selectedWords, 1L),
                across,
            )
            val afterReadMatcher = VocabMatcher(vocab.toSnapshotInput(AnkiCardSnapshot()))
            assertTrue(afterReadMatcher.isKnown("灯笼", "zh"))
            assertTrue(afterReadMatcher.isKnown("河堤", "zh"))

            vocab = vocabStore.setTakenBack("河堤", "zh", true)
            val afterTakeBackMatcher = VocabMatcher(vocab.toSnapshotInput(AnkiCardSnapshot()))
            assertFalse("taken-back word should no longer count as known", afterTakeBackMatcher.isKnown("河堤", "zh"))
            vocab = vocabStore.setTakenBack("河堤", "zh", false)
            val restoredMatcher = VocabMatcher(vocab.toSnapshotInput(AnkiCardSnapshot()))
            assertTrue("restored learned word should count as known again", restoredMatcher.isKnown("河堤", "zh"))
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun stage4aHbookImportExportScanAndAudioStoreRoundTrip() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = File(baseContext.cacheDir, "stage4a_test_${System.nanoTime()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
            override fun getCacheDir(): File = File(tempRoot, "cache").apply { mkdirs() }
        }
        try {
            val txtFile = File(tempRoot, "ferry.txt").apply {
                writeText("第一章 渡口\n江面起雾时，渡口就只剩下那盏灯了。「快上船！」他说。\n", Charsets.UTF_8)
            }
            val sha = java.security.MessageDigest.getInstance("SHA-256")
                .digest(txtFile.readBytes())
                .joinToString("") { "%02x".format(it) }

            val srcAudio = File(tempRoot, "src_audio").apply { mkdirs() }
            val profileId = recordAzureProfile(srcAudio.absolutePath, "zh-CN-XiaoxiaoNeural", 0, true)
            assertEquals(16, profileId.length)

            val sentences = ReaderBook.open(txtFile.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use { reader ->
                chapterSpokenSentences(reader, 0u, null, null)
            }
            assertTrue("expected >= 3 spoken sentences, got ${sentences.size}", sentences.size >= 3)
            sentences.forEach { s ->
                val clipName = azureClipFilename("zh-CN-XiaoxiaoNeural", 0, s.text)
                assertTrue(clipName.endsWith(".mp3"))
                File(srcAudio, clipName).writeBytes("FAKE_MP3_CLIP_${s.index}".toByteArray())
            }

            // Export desktop-compatible .hbook including the book bytes.
            val bundle = File(tempRoot, "ferry.hbook")
            val exportedCount = exportHbook(
                bookId = sha,
                bookFilename = "ferry.txt",
                bookFilePath = txtFile.absolutePath,
                audioDir = srcAudio.absolutePath,
                destPath = bundle.absolutePath,
                includeBook = true,
            )
            assertEquals(sentences.size.toUInt(), exportedCount)

            val info = inspectHbook(bundle.absolutePath)
            assertEquals(sha, info.bookId)
            assertEquals("ferry.txt", info.filename)
            assertTrue(info.includesBook)
            assertEquals(sentences.size.toUInt(), info.clipCount)

            // Import into isolated BookAudioStore & verify scan + clip path resolution.
            val prefsName = "read_aloud_test_${System.nanoTime()}"
            val store = BookAudioStore(isolated, prefsName)
            try {
            val imported = store.importPackage(bundle, null)
            assertEquals(sha, imported.bookId)
            assertNotNull(imported.extractedBookPath)
            assertTrue(File(imported.extractedBookPath!!).isFile)

            ReaderBook.open(imported.extractedBookPath!!, TextEncoding.UTF8, TextLanguage.CHINESE).use { reader ->
                val summary = store.scan(reader, sha)
                assertEquals(sentences.size.toUInt(), summary.cachedFiles)
                assertEquals(1, summary.profiles.size)
                assertEquals(sentences.size.toUInt(), summary.profiles[0].cachedClips)
                assertTrue(summary.profiles[0].preferred)

                val resolved = store.chapterSentences(reader, 0, sha)
                assertEquals(sentences.size, resolved.size)
                assertTrue("every sentence should resolve to its imported offline clip", resolved.all { it.clipPath != null && File(it.clipPath!!).isFile })
            }

            // Verify config round trip and validAzureRegion helper.
            assertTrue(validAzureRegion("eastus"))
            assertFalse(validAzureRegion("east us!"))
            store.saveConfig(ReadAloudConfig(azureRegion = "westeurope", azureKey = "test-key", playbackSpeed = 1.25f))
            val loadedCfg = store.loadConfig()
            assertEquals("westeurope", loadedCfg.azureRegion)
            assertEquals("test-key", loadedCfg.azureKey)
            assertEquals(1.25f, loadedCfg.playbackSpeed)
            assertTrue(loadedCfg.hasAzure)
            } finally {
                baseContext.deleteSharedPreferences(prefsName)
            }
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun stage4bCataloguesAndNativeNarration() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = File(cacheDir, "stage4b-catalogues-${UUID.randomUUID()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(baseContext) {
            override fun getApplicationContext(): Context = this
            override fun getFilesDir(): File = File(tempRoot, "files").apply { mkdirs() }
            override fun getCacheDir(): File = File(tempRoot, "cache").apply { mkdirs() }
        }
        val duPrefsName = "duchinese_test_${System.nanoTime()}"
        val audioPrefsName = "read_aloud_4b_${System.nanoTime()}"
        try {
            // 1. 두루책방 verified catalogue loads all 124 editions with valid SHA-256 checksums.
            val duru = duruCatalogueEntries()
            assertEquals(124, duru.size)
            assertTrue(duru.all { it.tier in 1u..6u && it.sha256.length == 64 && it.bytes > 0uL })

            // 2. Slow Chinese archive + transcript parsing + EPUB 3 build.
            val archiveHtml = """
                <div class="post-container"><ul class="posts">
                  <li><a href="https://kitchenknif.github.io/SlowChinese/history-and-tradition/001-duan-wu-jie.html">1 端午节</a></li>
                </ul></div>
            """.trimIndent()
            val episodes = parseSlowChineseArchive(archiveHtml)
            assertEquals(1, episodes.size)
            assertEquals("history-and-tradition/001-duan-wu-jie.html", episodes[0].path)

            val epHtml = """
                <html><head><meta name="author" content="Andrew"/></head><body>
                <article class="post-container">
                  <h1>1 端午节</h1>
                  <p>大家好，我是Andrew。</p>
                  <p>今天我们来聊聊端午节。</p>
                  <div class="post-date">April 1, 2009</div>
                </article></body></html>
            """.trimIndent()
            val transcript = parseSlowChineseTranscript(epHtml)
            assertTrue(transcript.paragraphs.any { it.contains("端午节") })
            val slowEpub = File(tempRoot, "slow.epub")
            buildSlowChineseEpub(
                path = episodes[0].path,
                title = episodes[0].title,
                author = transcript.author,
                modified = transcript.modified,
                paragraphs = transcript.paragraphs,
                audioUrl = transcript.audioUrl,
                audioBytes = "FAKE_SC_MP3".toByteArray(),
                destPath = slowEpub.absolutePath,
            )
            ReaderBook.open(slowEpub.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                assertEquals(1u, reader.info().chapterCount)
                val smilDir = File(tempRoot, "smil_out").apply { mkdirs() }
                val native = chapterNativeNarration(reader, 0u, null, smilDir.absolutePath)
                assertNotNull("Slow Chinese EPUB with audio must expose SMIL narration", native)
                assertEquals("Slow Chinese audio", native!!.label)
                assertTrue(native.clips.isNotEmpty())
                assertTrue(File(native.clips[0].audioPath).isFile)
            }

            // 3. DuChinese published catalogue, form token, article JSON, EPUB build & native timing alignment.
            val publishedJson = """
                {
                  "format": 1,
                  "fetched": 1765000000,
                  "courses": [
                    {
                      "id": 42,
                      "title": "雾渡",
                      "description": "A ferry story",
                      "group": "short_stories",
                      "levels": ["intermediate"],
                      "lesson_count": 3,
                      "placeholder_count": 0,
                      "lessons_url": "/lessons/courses/42/lessons.json"
                    }
                  ],
                  "articles": [
                    {
                      "id": "T039",
                      "title": "街角书店",
                      "free": true,
                      "has_course": false,
                      "canonical_url": "https://duchinese.net/lessons/T039",
                      "level": "elementary",
                      "synopsis": "A corner bookshop"
                    }
                  ]
                }
            """.trimIndent()
            val (fetched, courses) = CataloguesStore.parsePublishedDuCatalogue(publishedJson)
            assertEquals(1765000000L, fetched)
            assertEquals(2, courses.size)
            assertEquals(DuChineseLevel.Intermediate, courses[0].level)
            assertEquals("T039", courses[1].articleLessonId)

            val tokenHtml = """<form action="/accounts/sign_in"><input name="authenticity_token" value="tok&amp;123&#x2F;abc"/></form>"""
            assertEquals("tok&123/abc", CataloguesStore.extractFormToken(tokenHtml))

            val articleHtml = """<script>window.lesson = {"id":"T039","title":"街角书店","free":true,"crd_url":"https://static.duchinese.net/a.crd","audio_url":"https://static.duchinese.net/a.mp3"};</script>"""
            val parsedArticle = CataloguesStore.parseDuArticleLesson(articleHtml, "T039")
            assertNotNull(parsedArticle)
            assertTrue(parsedArticle!!.readable && parsedArticle.hasAudio)

            val crdBytes = """
                {
                  "version": "2",
                  "words": [
                    {"hanzi": "渡口", "tc_hanzi": "渡口", "pinyin": "du4 kou3"},
                    {"hanzi": "起雾", "tc_hanzi": "起霧", "pinyin": "qi3 wu4"},
                    {"hanzi": "了。", "tc_hanzi": "了。", "pinyin": "le5"},
                    {"hanzi": "小船", "tc_hanzi": "小船", "pinyin": "xiao3 chuan2"},
                    {"hanzi": "回来", "tc_hanzi": "回來", "pinyin": "hui2 lai2"},
                    {"hanzi": "了。", "tc_hanzi": "了。", "pinyin": "le5"}
                  ],
                  "syllable_times": [0.4, 0.8, 1.2, 1.6, 2.5, 2.9, 3.3, 3.7, 4.1, 4.6],
                  "sentence_indices": [3],
                  "sentence_translations": ["Fog rose at the ferry.", "The boat returned."]
                }
            """.trimIndent().toByteArray(Charsets.UTF_8)

            val duEpub = File(tempRoot, "duchinese.epub")
            val built = buildDuchineseEpub(
                courseId = 42uL,
                title = "雾渡",
                description = "A ferry story",
                sourceUrl = "https://duchinese.net/lessons/courses/42",
                traditional = false,
                translations = false,
                modified = "2026-12-07",
                coverBytes = null,
                chapters = listOf(DuChineseChapterInput("4201", "第一章", crdBytes)),
                destPath = duEpub.absolutePath,
            )
            assertEquals(1u, built)

            val audioStore = BookAudioStore(isolated, audioPrefsName)
            val bookId = "a".repeat(64)
            val tmpMp3 = File(tempRoot, "ch0.mp3").apply { writeBytes("FAKE_DU_MP3_BYTES".toByteArray()) }
            audioStore.saveNativeChapterAudio(bookId, 0, tmpMp3, crdBytes)
            ReaderBook.open(duEpub.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val duNative = audioStore.nativeChapterNarration(reader, 0, bookId)
                assertNotNull("DuChinese native narration must resolve", duNative)
                assertEquals("DuChinese audio", duNative!!.label)
                val first = duNative.clips.first { it.text.contains("渡口起雾") }
                val second = duNative.clips.first { it.text.contains("小船回来") }
                assertEquals(0uL, first.beginMs)
                assertEquals(2500uL, second.beginMs)
            }

            // 4. Edition tracking persists cleanly.
            val catStore = CataloguesStore(isolated, duPrefsName)
            catStore.recordEdition("duchinese:42:simp", CatalogueEditionRecord(bookId, 123456L, 1, true))
            val loadedEditions = catStore.loadEditions()
            assertEquals(bookId, loadedEditions["duchinese:42:simp"]?.bookId)
            assertTrue(loadedEditions["duchinese:42:simp"]?.hasAudio == true)
        } finally {
            baseContext.deleteSharedPreferences(duPrefsName)
            baseContext.deleteSharedPreferences(audioPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun popupGlossLookupUsesTheTappedGlyphAndPrefersExplicitLinks() {
        val text = "• 从渡口出发。\n看见灯光"
        assertEquals("渡口出发", glossLookupQuery(text, text.indexOf('渡')))
        assertEquals("口出发", glossLookupQuery(text, text.indexOf('口')))
        assertNull(glossLookupQuery(text, text.indexOf('。')))
        assertNull(glossLookupQuery("English gloss", 1, allowLatin = false))
        assertEquals("English", glossLookupQuery("English gloss", 1, allowLatin = true))
        assertEquals("Médor", glossLookupQuery("Le chien Médor dort.", 11, allowLatin = true))
        assertEquals("l'homme", glossLookupQuery("Voir l'homme ici", 7, allowLatin = true))
        assertEquals("well-known", glossLookupQuery("a well-known fact", 6, allowLatin = true))
        assertEquals("Straße", glossLookupQuery("Die Straße ist lang.", 6, allowLatin = true))
        val tapReq = glossTapRequest(
            text = "1. to call\nEr ruft seine Mutter an.",
            offset = "1. to call\nEr ruft".length - 2,
            sourceDictId = "dict-de",
            isExampleLine = true,
            allowLatin = true,
        )
        assertEquals("Er ruft seine Mutter an.", tapReq?.text)
        assertEquals("ruft", tapReq?.displayQuery)
        assertEquals(true, tapReq?.isLatinTap)
        assertEquals(true, tapReq?.isExampleLine)
        assertEquals("dict-de", tapReq?.sourceDictId)
        assertEquals("먹었어요", glossLookupQuery("• 먹었어요!", 2))
        assertEquals("어요", glossLookupQuery("• 먹었어요!", 4))
        assertEquals("으로", glossLookupQuery("• 계곡으로!", 4))
        assertEquals("𠀀山", glossLookupQuery("看𠀀山！", 1))
        assertEquals("渡口", glossLookupQuery("ferry", 4, listOf(GlossLinkRange(0, 5, "渡口"))))
        assertEquals(3, MAX_NESTED_LOOKUP_DEPTH)
    }

    @Test
    fun popupPlaybackRespectsTheActiveSentenceBounds() {
        var started = false
        val idle = lookupPlayback(null) { started = true }
        assertNull(idle.onReplay)
        assertNull(idle.onNext)
        idle.onPlayPause()
        assertTrue(started)

        val first = ReadAloudState(active = true, playing = true, totalSentences = 2)
        val playing = lookupPlayback(first) {}
        assertTrue(playing.playing)
        assertNotNull(playing.onReplay)
        assertNotNull(playing.onNext)
        val last = lookupPlayback(first.copy(playing = false, sentenceIndex = 1)) {}
        assertFalse(last.playing)
        assertNotNull(last.onReplay)
        assertNull(last.onNext)
    }

    @Test
    fun popupFrequencyBadgesUseAllListsAndKeepTheirColours() {
        val titles = (0..6).map { "List $it" }
        val freqs = listOf(
            DictionaryFreqBadge(titles[1], "?", 0),
            DictionaryFreqBadge(titles[1], "#100", 100),
            DictionaryFreqBadge(titles[1], "#1", 1),
        ) + listOf(100, 100, 100, 200, -1).mapIndexed { i, rank ->
            DictionaryFreqBadge(titles[i + 2], "#$rank", rank)
        }
        assertTrue("one combined rank by default, as on desktop", PopupSettings().harmonicFreq)
        val individual = PopupSettings(harmonicFreq = false).frequencyBadges(freqs, titles)
        assertEquals(6, individual.size)
        assertEquals("List 5: #200" to 5, individual[4])
        assertEquals("#200" to 5, PopupSettings(showDictNames = false, harmonicFreq = false).frequencyBadges(freqs, titles)[4])
        val combined = PopupSettings(harmonicFreq = true)
        assertEquals(listOf("Rank 111" to null), combined.frequencyBadges(freqs, titles))
        assertTrue(combined.frequencyBadges(freqs.takeLast(1), titles).isEmpty())
        assertTrue(combined.copy(showFreq = false).frequencyBadges(freqs, titles).isEmpty())
        for (count in listOf(1, 2, 7, 100)) {
            assertEquals(93, List(count) { DictionaryFreqBadge("List $it", "#93", 93) }.harmonicRank())
        }

        for (theme in ReaderTheme.builtIn) {
            val palette = theme.palette(Mocha)
            val tints = mutableSetOf<Int>()
            for (slot in (0..15).toList() + listOf(null)) {
                val (tint, ink) = palette.frequencyBadgeColors(slot)
                val bg = ColorUtils.blendARGB(palette.base.toArgb(), tint.toArgb(), if (palette.dark) 0.16f else 0.12f)
                assertTrue(theme.title, BookColors.contrast(ink.toArgb(), bg) >= 4.5f)
                if (slot != null) assertTrue(theme.title, tints.add(tint.toArgb()))
            }
        }
    }

    @Test
    fun parityBatchToneColorsAnkiTemplatesAndReadAloudSpeed() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = Files.createTempDirectory(cacheDir.toPath(), "parity-batch-test-").toFile()
        val popupPrefsName = "popup_test_${UUID.randomUUID()}"
        val ankiPrefsName = "anki_test_${UUID.randomUUID()}"
        val readerPrefsName = "reader_test_${UUID.randomUUID()}"
        val dbName = "stats_parity_${UUID.randomUUID()}.db"
        val isolated = object : ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String, mode: Int) = when (name) {
                "popup" -> baseContext.getSharedPreferences(popupPrefsName, mode)
                "ankidroid" -> baseContext.getSharedPreferences(ankiPrefsName, mode)
                "reader" -> baseContext.getSharedPreferences(readerPrefsName, mode)
                else -> baseContext.getSharedPreferences("${name}_${UUID.randomUUID()}", mode)
            }
        }
        try {
            // 1. PopupSettings: custom tone colours (tones 1-4), neutral unchanged, freq sort, persistence
            val popupStore = PopupSettingsStore(isolated)
            assertTrue(popupStore.load().harmonicFreq)
            assertTrue(popupStore.load().showDictNames)
            val customColors = listOf(0xFFFF1111.toInt(), 0xFF22CC22.toInt(), 0xFF3366FF.toInt(), 0xFFAA44EE.toInt())
            val savedPopup = PopupSettings(
                showCounts = false,
                showLookups = true,
                showFreq = false,
                showDictNames = false,
                harmonicFreq = true,
                toneColors = true,
                toneColorsWord = true,
                customToneColors = customColors,
                popupThemeId = "nord",
                popupFontSizeSp = 18f,
                freqSortDictId = "subtlex",
                collapsedDictIds = setOf("d2"),
            )
            popupStore.save(savedPopup)
            val loadedPopup = popupStore.load()
            assertEquals(savedPopup, loadedPopup)

            // The popup's theme under the names other devices use
            val popupThemes = ReaderThemeStore(isolated)
            popupThemes.save(SavedReaderTheme("Ink", "#ffffff", "#111111"))
            assertEquals("saved:Ink", popupThemes.popupThemeFromSync(popupThemes.popupThemeToSync("saved:Ink")))
            assertEquals("", popupThemes.popupThemeFromSync(popupThemes.popupThemeToSync("")))
            assertEquals("nord", popupThemes.popupThemeFromSync(popupThemes.popupThemeToSync("nord")))

            // Start dates: tracking sets one once, a day given by hand stays, sync brings both over
            val starts = BookStarts(isolated)
            val startId = "c".repeat(64)
            starts.clear()
            starts.startWithTracking(startId, 20)
            starts.startWithTracking(startId, 21)
            assertEquals(20L, starts.days[startId])
            starts.set(startId, 5)
            starts.startWithTracking(startId, 22)
            assertEquals(5L, starts.days[startId])
            val startSync = starts.toSync()
            starts.rekey(startId, "d".repeat(64))
            assertEquals(mapOf("d".repeat(64) to 5L), starts.days)
            starts.clear()
            starts.fromSync(startSync)
            assertEquals(mapOf(startId to 5L), starts.days)
            starts.set(startId, null)
            assertEquals(emptyMap<String, Long>(), BookStarts(isolated).days)
            assertFalse(starts.toSync().getJSONObject(startId).has("day"))

            // Words no dictionary has: left out only next to others
            val listed = DictionaryLookupGroup("桌", matchedLength = 1, readings = emptyList(), freqs = emptyList(), senses = emptyList())
            val unlisted = listed.copy(term = "桌肚", matchedLength = 2, unlisted = true)
            val withoutUnlisted = PopupSettings(showUnlisted = false)
            assertEquals(listOf(unlisted, listed), PopupSettings().shown(listOf(unlisted, listed)))
            assertEquals(listOf(listed), withoutUnlisted.shown(listOf(unlisted, listed)))
            assertEquals(listOf(unlisted), withoutUnlisted.shown(listOf(unlisted)))

            val basePal = YeduPalette(
                true, androidx.compose.ui.graphics.Color(0xFF1E1E2E), androidx.compose.ui.graphics.Color(0xFF181825),
                androidx.compose.ui.graphics.Color(0xFF11111B), androidx.compose.ui.graphics.Color(0xFF313244),
                androidx.compose.ui.graphics.Color(0xFF45475A), androidx.compose.ui.graphics.Color(0xFFCDD6F4),
                androidx.compose.ui.graphics.Color(0xFFBAC2DE), androidx.compose.ui.graphics.Color(0xFF89B4FA),
                androidx.compose.ui.graphics.Color(0xFF11111B), androidx.compose.ui.graphics.Color(0xFF94E2D5),
                androidx.compose.ui.graphics.Color(0xFFCBA6F7), androidx.compose.ui.graphics.Color(0xFFF38BA8),
            )
            val nordPalette = ReaderTheme.Nord.palette(basePal)
            assertEquals(androidx.compose.ui.graphics.Color(0xFFFF1111.toInt()), loadedPopup.toneColor(1, nordPalette))
            assertEquals(androidx.compose.ui.graphics.Color(0xFFAA44EE.toInt()), loadedPopup.toneColor(4, nordPalette))
            assertEquals(nordPalette.text, loadedPopup.toneColor(5, nordPalette, neutralColor = nordPalette.text))
            val headwordStyled = toneColoredHeadword("妈妈", "māma", nordPalette, loadedPopup)
            assertEquals("妈妈", headwordStyled.text)
            assertEquals(2, headwordStyled.spanStyles.size)
            assertEquals(androidx.compose.ui.graphics.Color(0xFFFF1111.toInt()), headwordStyled.spanStyles[0].item.color)
            assertEquals(nordPalette.text, headwordStyled.spanStyles[1].item.color)

            val freqDicts = listOf(
                InstalledDictionary(
                    id = "subtlex",
                    title = "SUBTLEX",
                    revision = "",
                    author = "",
                    sourceLanguage = "zh",
                    enabled = true,
                    position = 0,
                    termCount = 0,
                    freqCount = 1000,
                    maxLen = 4,
                ),
            )
            val g1 = DictionaryLookupGroup("过", emptyList(), 1, listOf("guō"), listOf(DictionaryFreqBadge("SUBTLEX", "5000", 5000)), emptyList())
            val g2 = DictionaryLookupGroup("过", emptyList(), 1, listOf("guò"), listOf(DictionaryFreqBadge("SUBTLEX", "42", 42)), emptyList())
            val sorted = loadedPopup.applyFreqSort(listOf(g1, g2), freqDicts)
            assertEquals(listOf("guò", "guō"), sorted.map { it.readings.first() })

            // 2. Per-language Anki config + full Yomitan field templates & markers
            assertEquals("{expression-simplified}", defaultAnkiTemplate("Simplified", false))
            assertEquals("{expression-traditional}", defaultAnkiTemplate("Traditional", false))
            assertEquals("{frequency-harmonic-rank}", defaultAnkiTemplate("FreqSort", false))
            assertEquals("subtlex-ch", ankiFreqMarkerName("SUBTLEX (CH)"))
            assertEquals("這般", foldChineseS2t("这般"))

            val cloze = extractSentenceCloze("她觉得这般景色真美。", 3, 2, "这般")
            assertEquals("她觉得", cloze.prefix)
            assertEquals("这般", cloze.body)
            assertEquals("景色真美。", cloze.suffix)

            val lookupGroup = DictionaryLookupGroup(
                term = "干",
                matchedLength = 1,
                readings = listOf("qián"),
                freqs = listOf(
                    DictionaryFreqBadge("SUBTLEX", "100", 100),
                    DictionaryFreqBadge("BLCU", "200", 200),
                ),
                senses = listOf(
                    DictionarySense("d1", "CC-CEDICT", "qián", "noun", listOf("heaven", "first trigram"), 10),
                ),
                forms = listOf("乾"),
            )
            val cardCtx = AnkiCardContext(
                word = "干",
                language = BookLanguage.Simplified,
                bookTitle = "雾渡",
                cloze = cloze,
                group = lookupGroup,
                frequencyDictTitles = listOf("SUBTLEX", "BLCU", "Unused List"),
            )
            assertEquals("干", fillAnkiTemplate("{expression}", cardCtx))
            assertEquals("干", fillAnkiTemplate("{expression-simplified}", cardCtx))
            assertEquals("乾", fillAnkiTemplate("{expression-traditional}", cardCtx))
            assertEquals("qián", fillAnkiTemplate("{reading}", cardCtx))
            assertEquals("她觉得<b>这般</b>景色真美。", fillAnkiTemplate("{sentence}", cardCtx))
            assertEquals("雾渡", fillAnkiTemplate("{document-title}", cardCtx))
            assertEquals("133", fillAnkiTemplate("{frequency-harmonic-rank}", cardCtx))
            assertEquals("100", fillAnkiTemplate("{single-frequency-subtlex}", cardCtx))
            assertEquals("", fillAnkiTemplate("{single-frequency-unused-list}", cardCtx))
            assertEquals("", fillAnkiTemplate("{single-frequency-unknown}", cardCtx))
            assertTrue(fillAnkiTemplate("{main-definition}", cardCtx).contains("yomitan-glossary"))

            val ankiStore = AnkiDroidStore(isolated)
            val cfg = AnkiDroidConfig(
                includeSuspended = true,
                matureByStability = true,
                matureStabilityDays = 30,
                chinese = AnkiCardProfile(10L, "Chinese", 100L, "Lapis", listOf("Expression" to "{expression}", "Simplified" to "{expression-simplified}"), "yedu zh", true),
                korean = AnkiCardProfile(20L, "Korean", 200L, "KoNote", listOf("Word" to "{expression}", "Sentence" to "{sentence}"), "yedu ko", false),
            )
            ankiStore.saveConfig(cfg)
            val loadedCfg = ankiStore.loadConfig()
            assertTrue(loadedCfg.includeSuspended)
            assertTrue(loadedCfg.matureByStability)
            assertEquals(30, loadedCfg.matureStabilityDays)
            assertEquals("Chinese", loadedCfg.profile(BookLanguage.Simplified).deckName)
            assertEquals("Korean", loadedCfg.profile(BookLanguage.Korean).deckName)
            assertEquals("{expression-simplified}", loadedCfg.profile(BookLanguage.Simplified).fields[1].second)
            assertEquals("{sentence}", loadedCfg.profile(BookLanguage.Korean).fields[1].second)
            assertTrue(loadedCfg.profile(BookLanguage.Simplified).checkAllModels)

            // 3. ReadingTrackerSettings & ReadingStatsStore v3 (speed_audio, listening, day_start_hour)
            val trackerStore = ReadingTrackerSettingsStore(isolated)
            val tSettings = ReadingTrackerSettings(
                dailyGoalMinutes = 30,
                dailyGoalChars = 5000,
                idleMinutes = 5,
                dayStartHour = 4,
                autoStartTimer = false,
                goalListening = true,
                speedAudio = true,
                manualChineseCpm = 350,
                manualKoreanCpm = 220,
            )
            trackerStore.save(tSettings)
            assertEquals(tSettings, trackerStore.load())

            val bar = ReaderBottomBarSettings(pageNumber = true, goalBar = true, sessionTime = true, sessionSpeed = true, bookTimeLeft = true)
            trackerStore.saveBottomBar(bar)
            assertEquals(bar, trackerStore.loadBottomBar())

            val utc = java.time.ZoneOffset.UTC
            val day2am = java.time.ZonedDateTime.of(2026, 12, 9, 2, 0, 0, 0, utc).toInstant().toEpochMilli()
            val day5am = java.time.ZonedDateTime.of(2026, 12, 9, 5, 0, 0, 0, utc).toInstant().toEpochMilli()
            assertEquals(java.time.LocalDate.of(2026, 12, 8).toEpochDay(), localReadingDayEpoch(4, day2am, utc))
            assertEquals(java.time.LocalDate.of(2026, 12, 9).toEpochDay(), localReadingDayEpoch(4, day5am, utc))

            val statsDb = ReadingStatsStore(baseContext, dbName)
            try {
                val today = java.time.LocalDate.of(2026, 12, 9).toEpochDay()
                statsDb.upsertSession(
                    ReadingSessionRecord(
                        id = "s-audio-1",
                        bookId = "book-1",
                        bookTitle = "雾渡",
                        korean = false,
                        dayEpoch = today,
                        startedMs = day5am,
                        endedMs = day5am + 600_000L,
                        seconds = 60,
                        chars = 200,
                        pageTurns = 3,
                        listenSeconds = 120,
                        listenChars = 600,
                        audioSeconds = 60.0,
                        audioChars = 400,
                    ),
                )
                val todayNoListen = statsDb.todaySummary(today, goalListening = false)
                val todayWithListen = statsDb.todaySummary(today, goalListening = true)
                assertEquals(60, todayNoListen.effectiveSeconds(false))
                assertEquals(180, todayWithListen.effectiveSeconds(true))
                assertEquals(200, todayNoListen.effectiveChars(false))
                assertEquals(800, todayWithListen.effectiveChars(true))

                val bookTot = statsDb.bookTotals("book-1")
                // Reading only: 200 chars / 60s = 200 cpm; With read aloud: (200+400)/(60+60) = 300 cpm
                assertEquals(200, bookTot.speedCpm(speedAudio = false))
                assertEquals(300, bookTot.speedCpm(speedAudio = true))

                val langReadOnly = statsDb.languageTotals("zh", speedAudio = false, todayEpoch = today)
                val langWithAudio = statsDb.languageTotals("zh", speedAudio = true, todayEpoch = today)
                assertEquals(200, langReadOnly.measuredCpm30d)
                assertEquals(300, langWithAudio.measuredCpm30d)

                statsDb.deleteSession("s-audio-1")
                assertEquals(0, statsDb.bookTotals("book-1").seconds)
            } finally {
                statsDb.close()
                baseContext.deleteDatabase(dbName)
            }
        } finally {
            baseContext.deleteSharedPreferences(popupPrefsName)
            baseContext.deleteSharedPreferences(ankiPrefsName)
            baseContext.deleteSharedPreferences(readerPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun stage1cPersistentLanSyncAuthPeerStoreAndExtendedSettings() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(cacheDir, "stage1c_test_$suffix").apply { mkdirs() }
        val idPrefsName = "lan_id_test_$suffix"
        val libPrefsName = "lib_prefs_test_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences = when (name) {
                "lan_sync_identity" -> baseContext.getSharedPreferences(idPrefsName, mode)
                "library_prefs" -> baseContext.getSharedPreferences(libPrefsName, mode)
                else -> super.getSharedPreferences(name, mode)
            }
        }
        try {
            // 1. RFC 4231 test vector #2 & canonical persistent auth payload
            assertEquals(
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
                hmacSha256Hex("Jefe", "what do ya want for nothing?"),
            )
            assertEquals(
                "yedu-lan-v1|sync|peer1|desk1|1700000000|deadbeef",
                lanPersistentAuthMessage("sync", "peer1", "desk1", 1700000000L, "deadbeef"),
            )

            // 2. Private IPv4 filtering
            assertTrue(isPrivateIpv4("192.168.1.42"))
            assertTrue(isPrivateIpv4("10.0.0.5"))
            assertTrue(isPrivateIpv4("172.16.4.9"))
            assertTrue(isPrivateIpv4("169.254.1.2"))
            assertFalse(isPrivateIpv4("8.8.8.8"))
            assertFalse(isPrivateIpv4("127.0.0.1"))

            // 3. LanPeerStore persistence + encrypted secret on disk
            val store = LanPeerStore(isolated)
            val deviceId = store.deviceId()
            assertEquals(32, deviceId.length)
            assertEquals(deviceId, store.deviceId())
            val secret = "a".repeat(64)
            val pin = "b".repeat(64)
            val peer = PairedDesktop(
                desktopId = "desktop-test-1",
                desktopName = "Workstation",
                certPin = pin,
                secret = secret,
                lastHost = "192.168.1.50",
                lastPort = LanDefaultPersistentPort,
                lastSyncMs = 1_700_000_000_000L,
                autoSync = true,
                prefs = LanPeerSyncPrefs(bookFiles = true, theme = true, tracker = true),
            )
            store.upsert(peer)
            val onDisk = File(tempRoot, "lan/peers.json").readText(Charsets.UTF_8)
            assertFalse("Secret should be encrypted via Android Keystore on disk", onDisk.contains(secret))
            val loaded = store.list()
            assertEquals(1, loaded.size)
            assertEquals(peer, loaded.single())
            store.update("desktop-test-1") { it.copy(autoSync = false) }
            assertFalse(store.list().single().autoSync)
            store.remove("desktop-test-1")
            assertTrue(store.list().isEmpty())

            // 4. Extended Manifest (PairingGrant, revoked, tracker, custom_columns, skip_hapax, audio sessions)
            val bookId = "c".repeat(64)
            val manifestJson = org.json.JSONObject(
                """
                {
                  "offers": [],
                  "persistent": {
                    "desktop_id": "desk-99",
                    "desktop_name": "Studio PC",
                    "cert_pin": "$pin",
                    "secret": "$secret",
                    "persistent_port": 41835
                  },
                  "settings": {
                    "tracker": {
                      "daily_goal_minutes": 45,
                      "daily_goal_chars": 15000,
                      "idle_minutes": 5,
                      "day_start_hour": 3,
                      "auto_start": false,
                      "goal_listening": true,
                      "speed_audio": true
                    },
                    "custom_columns": {
                      "columns": [
                        {"id": "1", "name": "Finished", "kind": "bool"},
                        {"id": "2", "name": "Source", "kind": "text"}
                      ],
                      "values": {
                        "$bookId": {"1": "true", "2": "JJWXC"}
                      }
                    },
                    "skip_hapax": true
                  },
                  "sessions": [
                    {
                      "id": "sess-1",
                      "book_id": "$bookId",
                      "book_title": "渡口",
                      "korean": false,
                      "day_epoch": 20796,
                      "started_secs": 1700000000,
                      "ended_secs": 1700000600,
                      "read_secs": 120,
                      "read_chars": 500,
                      "listen_secs": 90,
                      "listen_chars": 350,
                      "page_turns": 4,
                      "audio_secs_ms": 60000,
                      "audio_chars": 300
                    }
                  ]
                }
                """.trimIndent(),
            )
            val parsed = manifestJson.manifest()
            assertFalse(parsed.revoked)
            assertEquals("desk-99", parsed.persistent?.desktopId)
            assertEquals(41835, parsed.persistent?.persistentPort)
            assertEquals(45, parsed.settings.tracker?.dailyGoalMinutes)
            assertEquals(15000, parsed.settings.tracker?.dailyGoalChars)
            assertEquals(true, parsed.settings.tracker?.speedAudio)
            assertEquals(true, parsed.settings.skipHapax)
            assertEquals(60_000L, parsed.sessions.single().audioSecsMs)
            assertEquals(300L, parsed.sessions.single().audioChars)

            val revokedParsed = org.json.JSONObject("""{"revoked": true}""").manifest()
            assertTrue(revokedParsed.revoked)

            // 5. Custom columns sync merge & bool <-> YesNo mapping
            val metaStore = LibraryMetadataStore(isolated)
            val mergedCols = metaStore.mergeSyncedCustomColumns(parsed.settings.customColumns!!)
            assertEquals(2, mergedCols.columns.size)
            assertEquals(CustomColumnType.YesNo, mergedCols.columns.first { it.name == "Finished" }.type)
            assertEquals("JJWXC", mergedCols.valueFor(bookId, "2"))
            val exportedCols = metaStore.exportSyncedCustomColumns()
            assertEquals("bool", exportedCols.columns.first { it.name == "Finished" }.kind)
        } finally {
            baseContext.deleteSharedPreferences(idPrefsName)
            baseContext.deleteSharedPreferences(libPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun stage2ReaderParityAnkiMarksTypographySpoilersTocAndCardAudio() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(cacheDir, "stage2_reader_test_$suffix").apply { mkdirs() }
        val readerPrefsName = "reader_s2_$suffix"
        val ankiPrefsName = "anki_s2_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences = when (name) {
                "reader" -> baseContext.getSharedPreferences(readerPrefsName, mode)
                "ankidroid" -> baseContext.getSharedPreferences(ankiPrefsName, mode)
                else -> super.getSharedPreferences(name, mode)
            }
        }
        val epubFile = File(tempRoot, "duchinese_spoiler.epub")
        try {
            // 1. Per-status Anki highlight filter defaults & round-trip
            val prefs = isolated.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
            val defaultMarks = loadVocabAnkiMarks(prefs)
            assertTrue(VocabularyMark.Unseen in defaultMarks)
            assertTrue(VocabularyMark.Young in defaultMarks)
            assertFalse(VocabularyMark.Mature in defaultMarks)
            val customMarks = setOf(VocabularyMark.New, VocabularyMark.Mature)
            saveVocabAnkiMarks(prefs, customMarks)
            assertEquals(customMarks, loadVocabAnkiMarks(prefs))

            // 2. CLREQ / KLREQ typography: latinGap quarter-em spacing & squeezePunct toggle + persistence
            val mixed = "中文123测试"
            val mixedChapter = ReaderChapter("中西混排", listOf(mixed), source = ImportedChapter(listOf(0), mixed, null))
            val noGapLine = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Simplified,
                chapter = mixedChapter,
                fullPageBitmap = null,
                widthPx = 1200,
                heightPx = 800,
                density = 1f,
                fontScale = 1f,
                layout = ReaderLayout(fontSize = 40f, squeezePunct = false, latinGap = false),
            ).pages.first().lines.first()
            val withGapLine = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Simplified,
                chapter = mixedChapter,
                fullPageBitmap = null,
                widthPx = 1200,
                heightPx = 800,
                density = 1f,
                fontScale = 1f,
                layout = ReaderLayout(fontSize = 40f, squeezePunct = false, latinGap = true),
            ).pages.first().lines.first()
            assertTrue(
                "Expected quarter-em Latin gap to widen mixed CJK-Latin line (noGap=${noGapLine.width}, withGap=${withGapLine.width})",
                withGapLine.width >= noGapLine.width + 15f,
            )

            val defaultsStore = ReaderDefaultsStore(isolated)
            defaultsStore.saveLayout(
                ReaderLayout(
                    squeezePunct = false,
                    latinGap = false,
                    koBreaks = KoreanLineBreaks.Words,
                    koIndent = KoreanParagraphIndent.AfterHeading,
                ),
            )
            val reloadedLayout = defaultsStore.get().layout
            assertFalse(reloadedLayout.squeezePunct)
            assertFalse(reloadedLayout.latinGap)
            assertEquals(KoreanLineBreaks.Words, reloadedLayout.koBreaks)
            assertEquals(KoreanParagraphIndent.AfterHeading, reloadedLayout.koIndent)

            // 3. Chapter character counts & DuChinese spoiler ranges from Rust ReaderBook
            ZipOutputStream(epubFile.outputStream()).use { zip ->
                val entries = mapOf(
                    "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                      <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
                    "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
                      <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier>urn:hanstat:duchinese:test</dc:identifier><dc:title>DuChinese Test</dc:title><dc:language>zh-Hans</dc:language></metadata>
                      <manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>
                      <spine><itemref idref="c1"/></spine></package>""",
                    "c1.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><body>
                      <p>今天天气很好。</p>
                      <p class="tr" lang="en">The weather is nice today.</p>
                      </body></html>""",
                )
                entries.forEach { (name, content) ->
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(content.toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                }
            }
            ReaderBook.open(epubFile.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { rb ->
                val counts = rb.chapterCharCounts()
                assertEquals(1, counts.size)
                assertEquals(6u, counts[0])
                val ch = rb.chapter(0u)
                assertTrue("Expected DuChinese translation spoiler range", ch.spoilerRanges.isNotEmpty())
                val sp = ch.spoilerRanges.first()
                assertTrue(ch.text.substring(sp.start.toInt(), sp.end.toInt()).contains("weather"))
            }

            // 4. Anki card audio markers + quickAdd persistence
            val model = AnkiModelInfo(1L, "Lapis", listOf("Expression", "ExpressionAudio", "SentenceAudio"))
            val profile = AnkiCardProfile(
                deckId = 10L,
                deckName = "Chinese",
                modelId = 1L,
                modelName = "Lapis",
                fields = listOf("Expression" to "{expression}", "ExpressionAudio" to "{audio}", "SentenceAudio" to "{sentence-audio}"),
                quickAdd = true,
            )
            assertEquals(true to true, profileNeedsAnkiAudio(profile, model))
            val filled = buildAnkiFields(
                profile,
                model,
                AnkiCardContext(
                    word = "渡口",
                    language = BookLanguage.Simplified,
                    bookTitle = "雾渡",
                    wordAudioTag = "[sound:yedu_word.mp3]",
                    sentenceAudioTag = "[sound:yedu_sent.mp3]",
                ),
            )
            assertEquals("[sound:yedu_word.mp3]", filled[1])
            assertEquals("[sound:yedu_sent.mp3]", filled[2])
            // Mixed template `{sentence} {sentence-audio}` + `{book}` + `{glossary-brief}`
            val mixedModel = AnkiModelInfo(2L, "Mixed", listOf("Expression", "Sentence", "Source", "Brief"))
            val mixedProfile = AnkiCardProfile(
                deckId = 10L,
                deckName = "Chinese",
                modelId = 2L,
                modelName = "Mixed",
                fields = listOf(
                    "Expression" to "{expression}",
                    "Sentence" to "{sentence} {sentence-audio}",
                    "Source" to "{book}",
                    "Brief" to "{glossary-brief}",
                ),
            )
            val mixedCtx = AnkiCardContext(
                word = "渡口",
                language = BookLanguage.Simplified,
                bookTitle = "雾渡",
                cloze = AnkiSentenceCloze(prefix = "在", body = "渡口", suffix = "等船。"),
                plainMeaningFallback = "ferry crossing; ford",
            )
            val initialMixed = buildAnkiFields(mixedProfile, mixedModel, mixedCtx)
            assertEquals("雾渡", initialMixed[2])
            assertEquals("ferry crossing", initialMixed[3])
            val withAudio = applyAnkiAudioTags(
                mixedProfile,
                mixedModel,
                initialMixed,
                mixedCtx,
                wordTag = "",
                sentenceTag = "[sound:yedu_du.mp3]",
            )
            assertEquals("在<b>渡口</b>等船。 [sound:yedu_du.mp3]", withAudio[1])
            val ankiStore = AnkiDroidStore(isolated)
            ankiStore.saveConfig(AnkiDroidConfig(chinese = profile))
            assertTrue(ankiStore.loadConfig().chinese.quickAdd)
        } finally {
            baseContext.deleteSharedPreferences(readerPrefsName)
            baseContext.deleteSharedPreferences(ankiPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun stage1dDropboxSyncPkceStoreAndStateRoundTrip() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val tempFile = File(cacheDir, "dropbox_test_${UUID.randomUUID()}.json")
        try {
            // 1. RFC 7636 PKCE verifier + S256 challenge & authorize URL.
            val (verifier, challenge) = DropboxSyncClient.generatePkcePair()
            assertEquals(43, verifier.length)
            assertEquals(43, challenge.length)
            assertFalse(verifier.contains("="))
            assertFalse(challenge.contains("="))
            assertEquals(challenge, DropboxSyncClient.pkceChallenge(verifier))
            val authUrl = DropboxSyncClient.authorizeUrl(challenge, "st-42")
            assertTrue(authUrl.contains("client_id=$DropboxAppKey"))
            assertTrue(authUrl.contains("token_access_type=offline"))
            assertTrue(authUrl.contains("code_challenge_method=S256"))
            assertTrue(authUrl.contains("code_challenge=$challenge"))
            assertTrue(authUrl.contains("state=st-42"))
            assertTrue(authUrl.contains("yedu%3A%2F%2Fdropbox%2Fcallback"))

            // 2. Dropbox-API-Arg header escapes non-ASCII safely as \uXXXX.
            val argHeader = DropboxSyncClient.apiArgHeader(JSONObject().put("path", "/books/雾渡.epub"))
            assertTrue(argHeader.all { it.code < 0x80 })
            assertTrue(argHeader.contains("\\u96fe\\u6e21"))

            // 3. DropboxSyncStore Keystore AES-GCM encrypted refresh token round-trip.
            val store = DropboxSyncStore(target, tempFile)
            val savedConfig = DropboxSyncConfig(
                connected = true,
                accountLabel = "Test Reader (reader@example.com)",
                refreshToken = "sl.refresh_secret_token_value_12345",
                lastSyncMs = 1_770_000_000_000L,
                autoSync = true,
                prefs = LanPeerSyncPrefs(places = true, sessions = true, vocabulary = true, customColumns = false),
                uploadedBookIds = setOf("a".repeat(64)),
            )
            store.save(savedConfig)
            val rawOnDisk = tempFile.readText(Charsets.UTF_8)
            assertFalse("Refresh token must not be written in plaintext", rawOnDisk.contains("sl.refresh_secret_token_value_12345"))
            val reloaded = store.load()
            assertTrue(reloaded.connected)
            assertEquals(savedConfig.accountLabel, reloaded.accountLabel)
            assertEquals(savedConfig.refreshToken, reloaded.refreshToken)
            assertEquals(savedConfig.uploadedBookIds, reloaded.uploadedBookIds)
            assertFalse(reloaded.prefs.customColumns)

            // 4. DeviceCloudState JSON round-trip compatible with desktop schema.
            val bookId = "c".repeat(64)
            val rev = "d".repeat(64)
            val state = DeviceCloudState(
                version = DropboxStateVersion,
                deviceId = "pixel_8_pro",
                deviceName = "Pixel 8 Pro",
                platform = "android",
                updatedAt = 1_770_000_123L,
                books = mapOf(
                    bookId to CloudBookState(
                        id = bookId,
                        title = "雾渡",
                        filename = "wudu.epub",
                        format = ImportFormat.EPUB,
                        bytes = 12_345L,
                        hasCloudFile = true,
                        place = LanPlace(SourcePosition(2u, 14u), rev, null, LanPassage("UTF-8", "第二章", "江面起雾")),
                        shelf = LanShelfMeta(title = "雾渡", series = "雾", seriesIndexTenths = 10, read = false),
                        savedItems = listOf(LanSavedItem("s1", 2, 10, 14, "江面起雾", "opening")),
                        audioPacks = listOf(CloudAudioPack("0123456789abcdef", 4096L, listOf("native/0.mp3", "native/0.json"))),
                    ),
                ),
                settings = LanPortableSettings(
                    skipHapax = true,
                    lastingtales = LanLastingTalesSync(
                        links = mapOf(bookId to LanLastingTalesLinkSync("m1", "j1", "雾渡", "web_novel", 12, 100, null, 100, null, 0, null, 1_770_000_000L)),
                        removed = emptyMap(),
                        postMode = "on_book_close",
                        fetchJourneysOnStart = true,
                        settingsUpdatedAt = 1_770_000_000L,
                    ),
                    updatedAt = mapOf("skip_hapax" to 1_770_000_100L),
                ),
                sessions = listOf(
                    LanSyncSession("sess-1", bookId, "雾渡", false, 20_500L, 1_770_000_000L, 1_770_000_120L, 120, 420L, 4),
                ),
            )
            val parsed = DeviceCloudState.fromJson(state.json())
            assertEquals("pixel_8_pro", parsed.deviceId)
            assertEquals("android", parsed.platform)
            assertEquals(true, parsed.books[bookId]?.hasCloudFile)
            assertEquals(SourcePosition(2u, 14u), parsed.books[bookId]?.place?.position)
            assertEquals("opening", parsed.books[bookId]?.savedItems?.single()?.note)
            assertEquals("0123456789abcdef", parsed.books[bookId]?.audioPacks?.single()?.hash)
            assertEquals(listOf("native/0.mp3", "native/0.json"), parsed.books[bookId]?.audioPacks?.single()?.files)
            assertEquals(true, parsed.settings.skipHapax)
            assertEquals("on_book_close", parsed.settings.lastingtales?.postMode)
            assertEquals(1_770_000_100L, parsed.settings.updatedAt["skip_hapax"])
            assertEquals("sess-1", parsed.sessions.single().id)

            // 5. Default prefs sync everything; an old Dropbox config keeps what was chosen and gets only newer categories ON.
            val defaultPrefs = LanPeerSyncPrefs()
            assertTrue(defaultPrefs.bookFiles)
            assertTrue(defaultPrefs.audio)
            assertTrue(defaultPrefs.places)
            assertTrue(defaultPrefs.sessions)
            assertTrue(defaultPrefs.lastingtales)
            assertEquals(!BuildConfig.EREADER_BUILD, defaultPrefs.theme)

            val legacyV1 = File(cacheDir, "dropbox_v1_${UUID.randomUUID()}.json")
            try {
                legacyV1.writeText(
                    """{"version":1,"connected":true,"refresh_token":"plain:tok1","prefs":{"book_files":false,"custom_columns":false,"saved_words":false}}""",
                    Charsets.UTF_8,
                )
                val migrated = DropboxSyncStore(target, legacyV1).load()
                assertFalse(migrated.prefs.bookFiles)
                assertFalse(migrated.prefs.customColumns)
                assertTrue(migrated.prefs.audio)
                assertTrue(migrated.prefs.lastingtales)
                assertTrue(migrated.prefs.savedWords)
                assertTrue(migrated.prefs.ttsPrefs)
                assertFalse("opt-in categories stay off", migrated.prefs.dictBundles)
                assertEquals("the migration is saved", migrated.prefs, DropboxSyncStore(target, legacyV1).load().prefs)
            } finally {
                legacyV1.delete()
            }

            // 6. Multi-step offline place fast-forward via Place.history + audio path validation.
            val r1 = "1".repeat(64)
            val r2 = "2".repeat(64)
            val r3 = "3".repeat(64)
            val localPlace = LanPlace(SourcePosition(1u, 0u), r1, null, null, emptyList())
            val multiStepRemote = LanPlace(SourcePosition(4u, 20u), r3, r2, null, listOf(r1, r2))
            assertEquals(LanPlaceChange.Apply, comparePlaces(localPlace, multiStepRemote))
            assertTrue(isValidAudioRelPath("native/0.mp3"))
            assertTrue(isValidAudioRelPath("native/0.json"))
            assertTrue(isValidAudioRelPath("profiles/0123456789abcdef.json"))
            assertTrue(isValidAudioRelPath("imported-voice.json"))
            assertFalse(isValidAudioRelPath("../secret.mp3"))
            assertFalse(isValidAudioRelPath("evil/0.mp3"))

            // 7. Monotonic session merge preserves pageTurns & returns 0 on idempotent replay.
            val dbName = "sync_monotonic_${UUID.randomUUID()}.db"
            val statsStore = ReadingStatsStore(target, dbName)
            try {
                val baseRec = ReadingSessionRecord(
                    id = "s-mono-1", bookId = bookId, bookTitle = "雾渡", korean = false,
                    dayEpoch = 20_500L, startedMs = 1_770_000_000_000L, endedMs = 1_770_000_120_000L,
                    seconds = 120, chars = 400, pageTurns = 12,
                )
                assertEquals(1, statsStore.mergeSessions(listOf(baseRec)))
                // Desktop sync sends pageTurns = 0 and larger seconds/chars; pageTurns=12 must NOT be lost!
                val desktopRec = baseRec.copy(seconds = 180, chars = 650, pageTurns = 0, endedMs = 1_770_000_180_000L)
                assertEquals(1, statsStore.mergeSessions(listOf(desktopRec)))
                val merged = statsStore.allSessions().single { it.id == "s-mono-1" }
                assertEquals(180, merged.seconds)
                assertEquals(650, merged.chars)
                assertEquals(12, merged.pageTurns)
                assertEquals(0, statsStore.mergeSessions(listOf(desktopRec)))
            } finally {
                statsStore.close()
                target.deleteDatabase(dbName)
            }
        } finally {
            tempFile.delete()
        }
    }

    @Test
    fun vnPlaybackStopsAtCardBoundary() {
        val card = VnSlide.Text(0, 3, 9, 3, 9, "你好。再见。")
        assertTrue(card.containsOffset(3))
        assertFalse(card.containsOffset(9))
        val clips = List(4) { i ->
            NativeAudioClip("chapter.mp3", i.toULong() * 1000uL, null, (i * 3).toUInt(), (i * 3 + 3).toUInt(), "你好。")
        }
        val audio = NativeChapterAudio("Test", clips)
        val selected = audio.forSlide(card)
        assertEquals(listOf(3u, 6u), selected.clips.map { it.utf16Start })
        assertEquals(3000uL, selected.clips.last().endMs)
        assertNull(audio.clips[2].endMs)
        val timed = audio.copy(clips = clips.map { it.copy(endMs = it.beginMs + 900uL) })
        assertEquals(2900uL, timed.forSlide(card).clips.last().endMs)
        assertTrue(audio.forSlide(card.copy(utf16Start = 12, utf16End = 15)).clips.isEmpty())
    }

    @Test
    fun stage2ReaderParityCssThemeLinksQuoteAndVisualNovel() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext

        // 1. EPUB dark-mode colour contrast flipping matches desktop BookColors rules.
        val darkPage = 0xFF1E1E2E.toInt()
        val darkInk = 0xFF111122.toInt()
        val flippedText = BookColors.bookText(darkInk, darkPage, dark = true)
        assertTrue("Dark text on dark page must flip brighter", BookColors.contrast(flippedText, darkPage) > 4.0f)
        val lightBox = 0xFFF4F6FA.toInt()
        val flippedFill = BookColors.bookFill(lightBox, dark = true)
        assertTrue("Light box on dark page must flip darker", BookColors.luminance(flippedFill) < 0.2f)

        // 2. Continuous layout sliders + Book default paragraph spacing + 17-colour CustomReaderColors persistence.
        val defaults = ReaderDefaultsStore(target)
        val prevDefaults = defaults.get()
        val themeStore = ReaderThemeStore(target)
        val testThemeName = "__stage2_parity_17_test__"
        try {
            val custom17 = CustomReaderColors.fromBuiltIn(ReaderTheme.CatppuccinMocha).copy(
                page = "#1c1e2a",
                accent = "#ff79c6",
                wordUnseen = "#ff5555",
            )
            assertTrue(custom17.valid())
            val savedList = themeStore.save(SavedReaderTheme(testThemeName, custom17.page, custom17.ink, custom17))
            val reloadedTheme = savedList.firstOrNull { it.name == testThemeName }
            assertNotNull(reloadedTheme)
            assertEquals("#ff79c6", reloadedTheme!!.colors.accent)
            assertEquals("#ff5555", reloadedTheme.colors.wordUnseen)

            val customLayout = ReaderLayout(
                fontSize = 24f,
                lineSpacing = 1.95f,
                paragraphSpacing = -1f, // Book default
                marginH = 28,
                marginV = 22,
                maxLineWidthDp = 640,
                visualNovel = true,
            )
            defaults.saveLayout(customLayout)
            defaults.saveTheme(ReaderDisplay(customLayout, ReaderTheme.Custom, custom17.page, custom17.ink, custom17))
            val roundTripped = defaults.get()
            assertEquals(1.95f, roundTripped.layout.effectiveLineSpacing, 0.01f)
            assertTrue(roundTripped.layout.bookDefaultParagraphSpacing)
            assertEquals(28, roundTripped.layout.effectiveMarginH)
            assertEquals(22, roundTripped.layout.effectiveMarginV)
            assertEquals(640, roundTripped.layout.effectiveMaxLineWidthDp)
            assertTrue(roundTripped.layout.visualNovel)
            assertEquals("#ff79c6", roundTripped.customColors?.accent)
        } finally {
            themeStore.remove(testThemeName)
            defaults.saveLayout(prevDefaults.layout)
            defaults.saveTheme(prevDefaults)
        }

        // 3. Extended EPUB CSS + internal <a href> links + NativeReaderLayoutEngine block boxes & runs.
        val epubFile = File(target.cacheDir, "stage2-parity-ext-css.epub")
        try {
            ZipOutputStream(epubFile.outputStream()).use { zip ->
                val entries = mapOf(
                    "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                      <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
                    "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
                      <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>样式与链接</dc:title><dc:creator>测试作者</dc:creator><dc:language>zh-Hans</dc:language></metadata>
                      <manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/><item id="s" href="s.css" media-type="text/css"/></manifest>
                      <spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>""",
                    "s.css" to """div.card { background: #eef2f6; border: 2px solid #268bd2; border-radius: 6px; padding: 0.5em; }
                      span.em { color: #b42318; text-decoration: underline line-through; text-emphasis: filled dot; }
                      p.after { page-break-after: always; }""",
                    "c1.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><head><link rel="stylesheet" href="s.css"/></head>
                      <body><div class="card"><p>卡片内的<span class="em">重点</span>文字与<a href="c2.xhtml#note1">脚注</a>。</p></div>
                      <p class="after">“第一句对话。第二句也在引号内。”旁白句。</p><p>分页后的第二页。</p></body></html>""",
                    "c2.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><body><p id="note1">这里是目标脚注内容。</p></body></html>""",
                )
                entries.forEach { (name, body) ->
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(body.toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                }
            }
            val readerBook = ReaderBook.open(epubFile.path, TextEncoding.AUTO, TextLanguage.AUTO)
            val session = NativeBookSession(readerBook)
            val ch = session.chapter("第一章", 0)
            val src = ch.source!!
            assertEquals(1, src.links.size)
            assertEquals(1, src.links[0].spine)
            assertEquals("note1", src.links[0].fragment)
            assertEquals(0, readerBook.fragmentOffset(1u, "note1")?.toInt())

            val laid = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Simplified,
                chapter = ch,
                fullPageBitmap = null,
                widthPx = 1080,
                heightPx = 1920,
                density = 3f,
                fontScale = 1f,
                layout = ReaderLayout(),
            )
            assertTrue("page-break-after should produce at least 2 pages", laid.pages.size >= 2)
            assertTrue("CSS box should be laid out on page 0", laid.pages[0].boxes.isNotEmpty())
            val firstLineRuns = laid.pages[0].lines.first().runs.orEmpty()
            assertTrue("Styled span should carry underline, strike & emphasis", firstLineRuns.any { it.underline && it.strike && it.emphasis.isNotEmpty() })

            // 4. Visual Novel slide slicing, dialogue grouping, and settings persistence.
            val vnStore = VnSettingsStore(target)
            val prevVn = vnStore.load()
            try {
                val customVn = VnSettings(
                    grouping = VnGrouping.OneSentence,
                    keepDialogue = true,
                    placement = VnPlacement.Bottom,
                    contextLines = 2,
                    typewriter = false,
                    revealCps = 80f,
                    clickToAdvance = false,
                    sceneIllustrations = false,
                    voiceOnStep = true,
                )
                vnStore.save(customVn)
                assertEquals(customVn, vnStore.load())
            } finally {
                vnStore.save(prevVn)
            }
            val dialogueSplit = splitVnParagraphSentences("“第一句对话。第二句也在引号内。”旁白句。", keepDialogue = true)
            assertEquals(2, dialogueSplit.size)
            val slides = buildVnSlides(ch, VnSettings(grouping = VnGrouping.OneSentence, keepDialogue = true))
            assertTrue("VN should build slides for chapter", slides.size >= 3)
            val textSlide = slides.filterIsInstance<VnSlide.Text>().first()
            val sliced = sliceChapterForVnSlide(ch, textSlide)
            assertEquals(textSlide.utf16Start, sliced.source!!.starts.single())
            assertEquals(textSlide.text, sliced.paragraphs.single())

            // 5. Quote Export persistence + 17-theme palette resolution + author/date card rendering.
            val qStore = QuoteOptionsStore(target)
            val prevQ = qStore.load()
            try {
                val qOpts = QuoteOptions(
                    layout = QuoteLayout.Landscape,
                    direction = QuoteDirection.Horizontal,
                    themeId = "tokyo-night",
                    quoteFontFamily = "serif",
                    titleFontFamily = QUOTE_TITLE_SAME_AS_QUOTE,
                    showAuthor = true,
                    showChapter = true,
                    showDate = true,
                )
                qStore.save(qOpts)
                assertEquals(qOpts, qStore.load())
            } finally {
                qStore.save(prevQ)
            }
            val basePalette = YeduPalette(
                dark = false,
                base = androidx.compose.ui.graphics.Color.White,
                mantle = androidx.compose.ui.graphics.Color.White,
                crust = androidx.compose.ui.graphics.Color.LightGray,
                surface = androidx.compose.ui.graphics.Color.LightGray,
                border = androidx.compose.ui.graphics.Color.Gray,
                text = androidx.compose.ui.graphics.Color.Black,
                muted = androidx.compose.ui.graphics.Color.DarkGray,
                accent = androidx.compose.ui.graphics.Color.Blue,
                teal = androidx.compose.ui.graphics.Color.Cyan,
                mauve = androidx.compose.ui.graphics.Color.Magenta,
                red = androidx.compose.ui.graphics.Color.Red,
                peach = androidx.compose.ui.graphics.Color.Yellow,
                yellow = androidx.compose.ui.graphics.Color.Yellow,
                green = androidx.compose.ui.graphics.Color.Green,
                onAccent = androidx.compose.ui.graphics.Color.White,
            )
            val tokyoPalette = resolveQuotePalette("tokyo-night", basePalette, basePalette, emptyList())
            val quoteBmp = renderQuoteCardForTest(
                text = "夜深了，还想再读一页。",
                bookTitle = "样式与链接",
                author = "测试作者",
                chapter = "第一章",
                date = "2026-12-09",
                language = BookLanguage.Simplified,
                layout = QuoteLayout.Landscape,
                vertical = false,
                palette = tokyoPalette,
            )
            assertNotNull(quoteBmp)
            assertEquals(1024, quoteBmp!!.width)
            assertEquals(640, quoteBmp.height)
            quoteBmp.recycle()
        } finally {
            epubFile.delete()
        }
    }

    @Test
    fun dailyGoalRequiresEveryEnabledTarget() {
        val day = DailyReading(dayEpoch = 20_000L, seconds = 1800, chars = 5000)
        assertTrue(dailyGoalMet(day, 30, 5000))
        assertTrue(dailyGoalMet(day.copy(seconds = 2100, chars = 6000), 30, 5000))
        assertFalse(dailyGoalMet(day.copy(chars = 4999), 30, 5000))
        assertFalse(dailyGoalMet(day.copy(seconds = 1799), 30, 5000))
        assertFalse(dailyGoalMet(day.copy(seconds = 1200, chars = 3000), 30, 5000))
        assertEquals(0.6f, dailyGoalProgress(2100, 3000, 30, 5000), 0.0001f)
        assertEquals(2f / 3f, dailyGoalProgress(1200, 6000, 30, 5000), 0.0001f)
        assertEquals(1f, dailyGoalProgress(2100, 6000, 30, 5000), 0f)

        val listening = day.copy(seconds = 1500, chars = 4500, listenSeconds = 300, listenChars = 500)
        assertFalse(dailyGoalMet(listening, 30, 5000))
        assertTrue(dailyGoalMet(listening, 30, 5000, goalListening = true))
        assertFalse(dailyGoalMet(listening.copy(manualChars = 1), 30, 5000, goalListening = true))
    }

    @Test
    fun zeroGoalActivityProgressDoesNotProduceNaN() {
        // Regression test: desktop LAN sync can set daily_goal_minutes = 0, which previously caused
        // 0f / 0f = Float.NaN in ActivityPreview -> ProgressLine -> ProgressBarRangeInfo crash.
        assertEquals(0f, clampProgress(Float.NaN), 0f)
        assertEquals(0f, clampProgress(Float.NEGATIVE_INFINITY), 0f)
        assertEquals(1f, clampProgress(Float.POSITIVE_INFINITY), 0f)
        assertEquals(0.4f, clampProgress(0.4f), 0.0001f)

        val noGoalZero = dailyGoalProgress(seconds = 0, chars = 0, goalMinutes = 0, goalChars = 0)
        assertFalse(noGoalZero.isNaN())
        assertEquals(0f, noGoalZero, 0f)
        assertEquals(0f, dailyGoalProgress(seconds = 600, chars = 1500, goalMinutes = 0, goalChars = 0), 0f)
        assertEquals(0.5f, dailyGoalProgress(seconds = 0, chars = 2500, goalMinutes = 0, goalChars = 5000), 0.0001f)
        assertEquals(0.5f, dailyGoalProgress(seconds = 750, chars = 0, goalMinutes = 25, goalChars = 0), 0.0001f)

        assertFalse(dailyGoalMet(DailyReading(dayEpoch = 20_000L, seconds = 0, chars = 0), goalMinutes = 0, goalChars = 0))
        assertFalse(dailyGoalMet(DailyReading(dayEpoch = 20_000L, seconds = 3600, chars = 10_000), goalMinutes = 0, goalChars = 0))
        assertTrue(dailyGoalMet(DailyReading(dayEpoch = 20_000L, seconds = 0, chars = 5000), goalMinutes = 0, goalChars = 5000))
        assertTrue(dailyGoalMet(DailyReading(dayEpoch = 20_000L, seconds = 1500, chars = 0), goalMinutes = 25, goalChars = 0))
    }

    @Test
    fun desktopParity20261210SpokenFilterAnkiStorageStatsMascotAndChangelog() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = File(ctx.cacheDir, "parity_1210_${System.nanoTime()}").apply { mkdirs() }
        try {
            // 1. Target-language Read Aloud sentence filtering (skips English-only & numbers).
            val mixedZh = File(tempRoot, "mixed_zh.txt").apply {
                writeText("Chapter 1\n爸爸笑了，说：“一块钱。”\nWhen I was small.\n42\n小船驶进雾里。\n")
            }
            val zhSents = ReaderBook.open(mixedZh.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use { reader ->
                chapterSpokenSentences(reader, 0u, null, null)
            }
            assertEquals(listOf("爸爸笑了，说：“一块钱。”", "小船驶进雾里。"), zhSents.map { it.text })

            // 2. Popup Anki status & duplicate helpers.
            assertTrue(isWordAnkiStudied(WordKnowledgeStatus.ANKI_MATURE))
            assertTrue(isWordAnkiStudied(WordKnowledgeStatus.ANKI_YOUNG))
            assertFalse(isWordAnkiStudied(WordKnowledgeStatus.ANKI_LEARNING))
            assertFalse(isWordAnkiStudied(WordKnowledgeStatus.KNOWN_LISTED))
            assertFalse(isWordInAnki(WordKnowledgeStatus.ANKI_NEW, ankiDuplicate = false))
            assertTrue(isWordInAnki(WordKnowledgeStatus.ANKI_NEW, ankiDuplicate = true))
            assertTrue(isWordInAnki(WordKnowledgeStatus.UNKNOWN, ankiDuplicate = true))
            assertFalse(isWordInAnki(WordKnowledgeStatus.UNKNOWN, ankiDuplicate = false))

            // 3. Per-book reset stats + all-time totals in ReadingStatsStore.
            val dbName = "parity_stats_${System.nanoTime()}.db"
            val store = ReadingStatsStore(ctx, dbName)
            try {
                store.upsertSession(
                    ReadingSessionRecord(
                        id = "s1", bookId = "bookA", bookTitle = "A", korean = false,
                        dayEpoch = 20_500L, seconds = 300, chars = 1200, pageTurns = 5,
                        startedMs = 1_750_000_000_000L, endedMs = 1_750_000_300_000L,
                    ),
                )
                store.upsertSession(
                    ReadingSessionRecord(
                        id = "s2", bookId = "bookB", bookTitle = "B", korean = false,
                        dayEpoch = 20_501L, seconds = 600, chars = 2400, pageTurns = 9,
                        startedMs = 1_750_086_400_000L, endedMs = 1_750_087_000_000L,
                    ),
                )
                val before = store.allTimeTotals()
                assertEquals(900, before.seconds)
                assertEquals(3600, before.chars)
                assertEquals(2, before.readingDays)

                store.resetBookStats("bookA")
                val after = store.allTimeTotals()
                assertEquals(600, after.seconds)
                assertEquals(2400, after.chars)
                assertEquals(1, after.readingDays)
            } finally {
                store.close()
                ctx.deleteDatabase(dbName)
            }

            // 4. Storage formatter, relative read age, and mascot scale steps.
            assertEquals("0 B", formatStorageBytes(0L))
            assertEquals("512 B", formatStorageBytes(512L))
            assertEquals("2 KB", formatStorageBytes(2048L))
            assertEquals("1.5 MB", formatStorageBytes((1.5 * 1024 * 1024).toLong()))

            val now = 1_750_000_000_000L
            assertEquals("today", formatRelativeReadAge(now - 3_600_000L, now))
            assertEquals("yesterday", formatRelativeReadAge(now - 30 * 3_600_000L, now))
            assertEquals("5d ago", formatRelativeReadAge(now - 5 * 24 * 3_600_000L, now))

            assertEquals(1.0f, mascotDpPerPixel(1), 0.001f)
            assertEquals(1.5f, mascotDpPerPixel(2), 0.001f)
            assertEquals(3.0f, mascotDpPerPixel(5), 0.001f)

            // 5. Bundled CHANGELOG.md parsing & releasesSince filtering.
            val bundled = loadBundledChangelog(ctx)
            assertTrue("Bundled CHANGELOG.md should parse releases", bundled.isNotEmpty())
            assertTrue(bundled.first().sections.isNotEmpty())
            val synthetic = parseChangelogMarkdown(
                """
                # Changelog
                ## [2026.12.10.03] - 2026-12-10
                ### Added
                - **Feature A.** Details.
                ## [2026.12.10.02] - 2026-12-10
                ### Fixed
                - Bug B.
                ## [2026.12.10.01] - 2026-12-10
                ### Fixed
                - Bug C.
                """.trimIndent(),
            )
            assertEquals(3, synthetic.size)
            val delta = releasesSince(synthetic, previousVersion = "2026.12.10.01", currentVersion = "2026.12.10.03-preview")
            assertEquals(listOf("2026.12.10.03", "2026.12.10.02"), delta.map { it.version })
            assertTrue(releasesSince(synthetic, previousVersion = "2026.12.10.03", currentVersion = "2026.12.10.03").isEmpty())
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun batchBBookAnalysisExportsVocabAndActivityParity() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val tempRoot = File(ctx.cacheDir, "batch_b_${System.nanoTime()}").apply { mkdirs() }
        val isolated = object : ContextWrapper(ctx) {
            override fun getFilesDir(): File = tempRoot
            override fun getCacheDir(): File = File(tempRoot, "cache").apply { mkdirs() }
        }
        try {
            // 1. Uncapped BookAnalysisReport, milestones, Anki breakdown, word lengths & all exports.
            val txt = File(tempRoot, "story.txt").apply {
                writeText("渡口起雾了。渡口亮着灯笼。渡口的小船驶进雾里。灯笼照亮河堤。\n")
            }
            val vocabStore = VocabularyStore(isolated)
            var state = vocabStore.setWordKnown("渡口", "zh", known = true)
            state = vocabStore.setWordKnown("雾里", "zh", known = false)
            assertTrue("雾里" in state.markedUnknown("zh"))
            state = vocabStore.restoreMarkedUnknown("雾里", "zh")
            assertFalse("雾里" in state.markedUnknown("zh"))

            val snap = AnkiCardSnapshot(mapOf("zh" to AnkiStatusWords(youngWords = listOf("灯笼"))))
            val matcher = VocabMatcher(state.toSnapshotInput(snap))
            ReaderBook.open(txt.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use { reader ->
                val session = BookAnalysisSession.build(reader, matcher, "zh")
                val rep = session.report(matcher, emptyList(), 0u)
                assertEquals(rep.uniqueWords.toInt(), rep.words.size)
                assertEquals(rep.uniqueCharacters.toInt(), rep.characters.size)
                assertEquals(5, rep.coverageMilestones.size)
                assertEquals(5, rep.wordLengthCounts.size)
                assertTrue(rep.ankiBreakdown.youngUnique >= 1u)

                val wcsv = session.wordsCsv(matcher, emptyList())
                assertTrue(wcsv.startsWith("\uFEFFrank,word,count,percent,cumulative_percent,status,levels\n"))
                assertTrue(wcsv.contains("渡口"))
                val ccsv = session.charactersCsv(matcher, emptyList())
                assertTrue(ccsv.startsWith("\uFEFFrank,character,unicode,count,percent,cumulative_percent\n"))
                assertTrue(ccsv.contains("U+"))
                val unk = session.unknownWordsTxt(matcher, emptyList())
                assertFalse(unk.lines().any { it == "渡口" })
                val json = session.fullReportJson("雾渡", matcher, emptyList())
                assertTrue(json.contains("\"coverage_milestones\""))
                assertTrue(session.uniqueWordsText(emptyList()).contains("渡口"))
                assertTrue(session.uniqueCharsText(matcher, emptyList()).contains("渡"))
            }

            // 2. Difficulty bands (canonical 5-band scale shared with desktop), batch names parsing, clear manual marks & clear all names.
            assertEquals("Easy", difficultyBandForCoverage(98.5f).first)
            assertEquals("Moderate", difficultyBandForCoverage(96.0f).first)
            assertEquals("Challenging", difficultyBandForCoverage(92.0f).first)
            assertEquals("Hard", difficultyBandForCoverage(85.0f).first)
            assertEquals("Very hard", difficultyBandForCoverage(72.0f).first)

            // The computer's offsets have the style weight in them: it counts once, and a changed weight counts at once.
            val rated = JSONObject("{\"books\":{\"b\":{\"score_hundredths\":795,\"style_offset_hundredths\":400}}}")
            assertEquals(4.0, readBookStyleRatings(rated, null).getValue("b").styleOffset, 1e-4)
            assertEquals(4.0, readBookStyleRatings(rated, 2f).getValue("b").styleOffset, 1e-4)
            assertEquals(1.0, readBookStyleRatings(rated, 0.5f).getValue("b").styleOffset, 1e-4)
            assertEquals(BookDifficultyBand.Challenging, effectiveDifficultyBand(96f, 4.0))

            val parsedNames = parseBatchNamesInput("林黛玉，贾宝玉\n薛宝钗、王熙凤,林黛玉")
            assertEquals(listOf("林黛玉", "贾宝玉", "薛宝钗", "王熙凤"), parsedNames)
            state = vocabStore.addNames(parsedNames, "zh")
            assertEquals(4, state.names("zh").size)
            state = vocabStore.clearAllNames("zh")
            assertTrue(state.names("zh").isEmpty())
            state = vocabStore.clearManualMarks("zh")
            assertTrue(state.markedKnown("zh").isEmpty() && state.markedUnknown("zh").isEmpty())

            // 3. Activity aggregateBooksReadInReader sorting & totals.
            val allTime = mapOf(
                20_500L to DailyReading(
                    dayEpoch = 20_500L, seconds = 600, chars = 2000,
                    books = listOf(
                        BookDayReading("b1", "Book One", 400, 1400),
                        BookDayReading("b2", "Book Two", 200, 600),
                    ),
                ),
                20_501L to DailyReading(
                    dayEpoch = 20_501L, seconds = 500, chars = 1800,
                    books = listOf(BookDayReading("b2", "Book Two", 500, 1800)),
                ),
            )
            val agg = aggregateBooksReadInReader(allTime)
            assertEquals(listOf("b2", "b1"), agg.map { it.bookId })
            assertEquals(700, agg[0].seconds)
            assertEquals(2400, agg[0].chars)
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun batchCVnPolishAaNumericAndDictionaryManagerParity() {
        // 1. Visual Novel Gaussian cloud spoiler blob layout
        val (blobs, lines) = computeVnSpoilerBlobs(
            text = "Fog rose softly over the ferry dock as the wooden boat returned at dusk.",
            maxWidthPx = 420f,
            fontSizePx = 28f,
            lineHeightPx = 42f,
            darkTheme = false,
            maxLines = 3,
        )
        assertTrue("Expected non-empty spoiler blobs", blobs.isNotEmpty())
        assertTrue("Expected multi-line wrapping within maxLines", lines in 2..3)
        assertTrue("All blob alphas must be softly translucent", blobs.all { it.alpha in 0.14f..0.72f })
        assertTrue("All blob widths must be positive", blobs.all { it.right > it.left && it.bottom > it.top })
        assertTrue("Blank spoiler produces no blobs", computeVnSpoilerBlobs("   ", 400f, 28f, 42f, true).first.isEmpty())

        // 1b. Horizontal (64x32) and transposed vertical (32x64) Gaussian cloud bitmaps
        val hCloud = SpoilerBlur.cloudBitmap
        val vCloud = SpoilerBlur.cloudBitmapVertical
        assertEquals(64, hCloud.width)
        assertEquals(32, hCloud.height)
        assertEquals(32, vCloud.width)
        assertEquals(64, vCloud.height)
        assertTrue("Vertical cloud center must be opaque", android.graphics.Color.alpha(vCloud.getPixel(16, 32)) > 200)
        assertEquals("Vertical cloud corner must fade to zero", 0, android.graphics.Color.alpha(vCloud.getPixel(0, 0)))

        // 2. Reader Aa direct numeric slider entry parsing, step snapping & clamping
        assertEquals(22f, parseNumericSliderValue("22", 16f, 35f, 1f)!!, 0.001f)
        assertEquals(16f, parseNumericSliderValue("8", 16f, 35f, 1f)!!, 0.001f)
        assertEquals(35f, parseNumericSliderValue("99", 16f, 35f, 1f)!!, 0.001f)
        assertEquals(1.85f, parseNumericSliderValue("1,84", 1.2f, 2.6f, 0.05f)!!, 0.001f)
        assertEquals(0.50f, parseNumericSliderValue("0.51", 0f, 2.0f, 0.05f)!!, 0.001f)
        assertEquals(600f, parseNumericSliderValue("595", 0f, 960f, 20f)!!, 0.001f)
        assertNull(parseNumericSliderValue("abc", 16f, 35f, 1f))
        assertNull(parseNumericSliderValue("", 16f, 35f, 1f))

        // 3. Dictionary manager language grouping, global-index preservation & byte totals
        val dicts = listOf(
            InstalledDictionary("ko1", "KRDICT", "2026", "NIKL", "ko", true, 0, 50_000, 0, 8, bytes = 8_000_000L),
            InstalledDictionary("zh1", "CC-CEDICT [2026-10-30]", "2026", "MDBG", "", true, 1, 120_000, 0, 12, bytes = 12_000_000L),
            InstalledDictionary("ja1", "JMdict", "2026", "EDRDG", "ja", true, 2, 200_000, 0, 10, bytes = 25_000_000L),
            InstalledDictionary("zh2", "MoeDict", "2025", "g0v", "zh-TW", true, 3, 160_000, 10_000, 14, bytes = 18_000_000L),
        )
        val grouped = groupDictionariesByLanguage(dicts)
        assertEquals(listOf("Chinese", "Korean", "Japanese"), grouped.map { it.languageLabel })
        val zhGroup = grouped[0]
        assertEquals(listOf("zh1", "zh2"), zhGroup.items.map { it.dictionary.id })
        assertEquals(listOf(1, 3), zhGroup.items.map { it.globalIndex })
        assertEquals(30_000_000L, zhGroup.totalBytes)
        // Moving zh2 up past zh1 uses global delta = 1 - 3 = -2
        assertEquals(-2, zhGroup.items[0].globalIndex - zhGroup.items[1].globalIndex)
    }

    @Test
    fun batchDGlossaryLinksDefaultDictsKeystoreAzureAndAudioProfiles() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val audioPrefsName = "read_aloud_d_$suffix"
        try {
            // 1. Starter default dictionary matching
            val installed = listOf(
                InstalledDictionary("d1", "CC-CEDICT [2026-10-30]", "2026", "MDBG", "", true, 0, 200_000, 0, 12, 18_000_000L),
                InstalledDictionary("d2", "한국어기초사전 영어", "2026", "NIKL", "ko", true, 1, 60_000, 0, 10, 31_000_000L),
            )
            val defaults = DefaultDictionaries.associateBy { it.id }
            assertEquals(DefaultDictionaries.size, defaults.size)
            assertEquals(
                setOf("cc-cedict", "krdict-en"),
                defaults.values.filter { isDefaultDictionaryInstalled(it, installed) }.map { it.id }.toSet(),
            )
            for (id in listOf("ko-ipa", "jitendex", "wty-en-en", "wty-de-en", "wty-fr-en", "wty-es-en")) assertTrue(id, id in defaults)

            // 2. BookAudioStore Keystore AES-GCM encryption & legacy plaintext migration + per-language settings
            val store = BookAudioStore(baseContext, audioPrefsName)
            val rawPrefs = baseContext.getSharedPreferences(audioPrefsName, android.content.Context.MODE_PRIVATE)
            val secret = "test-azure-subscription-key-987654321"
            val cfg = ReadAloudConfig(
                azureRegion = "eastus",
                azureKey = secret,
                azureRate = 10,
                azureRateKo = -10,
                playbackSpeed = 1.25f,
                playbackSpeedKo = 0.75f,
                pauseOnLookup = false,
                preferNativeAudio = false,
            )
            store.saveConfig(cfg)
            assertNull("Plaintext azure_key must be removed after Keystore encryption", rawPrefs.getString("azure_key", null))
            val sealed = rawPrefs.getString("azure_key_enc", null)
            assertNotNull("Encrypted azure_key_enc should be stored", sealed)
            assertFalse("Sealed value must not contain plaintext key", sealed!!.contains(secret))

            val loaded = store.loadConfig()
            assertEquals("eastus", loaded.azureRegion)
            assertEquals(secret, loaded.azureKey)
            assertEquals(10, loaded.rateFor(BookLanguage.Simplified))
            assertEquals(-10, loaded.rateFor(BookLanguage.Korean))
            assertEquals(1.25f, loaded.speedFor(BookLanguage.Simplified), 0.001f)
            assertEquals(0.75f, loaded.speedFor(BookLanguage.Korean), 0.001f)
            assertFalse(loaded.pauseOnLookup)
            assertFalse(loaded.preferNativeAudio)

            // Legacy plaintext migration on loadConfig()
            rawPrefs.edit().remove("azure_key_enc").putString("azure_key", "legacy-plain-key-123").commit()
            val migrated = store.loadConfig()
            assertEquals("legacy-plain-key-123", migrated.azureKey)
            assertNull("Legacy plaintext azure_key must be cleared after migration", rawPrefs.getString("azure_key", null))
            assertNotNull("Migrated azure_key_enc must be written", rawPrefs.getString("azure_key_enc", null))

            // Per-book preferred voice profile persistence
            assertNull(store.preferredVoiceProfile("book-abc"))
            store.setPreferredVoiceProfile("book-abc", "azure_zh_xiaoxiao_0")
            assertEquals("azure_zh_xiaoxiao_0", store.preferredVoiceProfile("book-abc"))
            store.setPreferredVoiceProfile("book-abc", null)
            assertNull(store.preferredVoiceProfile("book-abc"))
        } finally {
            baseContext.deleteSharedPreferences(audioPrefsName)
        }
    }

    @Test
    fun batchEReadingPathPlanSkipHapaxAndPreferJieba() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(cacheDir, "batche_test_$suffix").apply { mkdirs() }
        val libPrefsName = "lib_prefs_e_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences =
                if (name == "library_prefs") baseContext.getSharedPreferences(libPrefsName, mode)
                else super.getSharedPreferences(name, mode)
        }
        try {
            val meta = LibraryMetadataStore(isolated)
            val savedPlan = ReadingPathPlanPrefs(
                studyBeforeBook = true,
                useFixedWords = true,
                fixedWordsCount = 150,
                targetPercent = 92f,
                optimizeTotal = true,
                lookahead = 0.6f,
                incidentalLearning = true,
                keepSeries = false,
                minMeetings = 12,
                retentionPercent = 85,
                excludedByLang = mapOf("zh" to setOf("book-x"), "ko" to setOf("book-ko-1"), "en" to setOf("book-en-1")),
                manualOrderByLang = mapOf("zh" to listOf("b2", "b1"), "ko" to listOf("k1"), "en" to listOf("e1")),
                orderedByLang = mapOf("zh" to ReadingPathOrder(60, 85, 9)),
            )
            meta.saveReadingPathPlan(savedPlan)
            assertEquals(savedPlan, meta.loadReadingPathPlan())

            assertFalse(meta.loadSkipHapax())
            meta.saveSkipHapax(true)
            assertTrue(meta.loadSkipHapax())

            assertFalse(meta.loadPreferJieba())
            meta.savePreferJieba(true)
            assertTrue(meta.loadPreferJieba())

            io.github.caocaochan.hanstat.readerbridge.setPreferJieba(true)
            assertTrue(io.github.caocaochan.hanstat.readerbridge.preferJieba())
            assertEquals("jieba", io.github.caocaochan.hanstat.readerbridge.chineseSegmenterLabel())
            io.github.caocaochan.hanstat.readerbridge.setPreferJieba(false)
            assertFalse(io.github.caocaochan.hanstat.readerbridge.preferJieba())
        } finally {
            baseContext.deleteSharedPreferences(libPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun batchFHomeHeatmapSpeedMarkReadOverridesAndDiagnostics() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(cacheDir, "batchf_test_$suffix").apply { mkdirs() }
        val libPrefsName = "lib_prefs_batchf_$suffix"
        val updatesPrefsName = "updates_batchf_$suffix"
        val dbName = "stats_batchf_$suffix.db"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences = when (name) {
                "library_prefs" -> baseContext.getSharedPreferences(libPrefsName, mode)
                "updates" -> baseContext.getSharedPreferences(updatesPrefsName, mode)
                else -> super.getSharedPreferences(name, mode)
            }
        }
        try {
            // 1. Estimated time left on Home covers
            assertEquals("~2h left", estimateBookTimeLeftLabel(24_000, 0, 200))
            assertEquals("~1h 30m left", estimateBookTimeLeftLabel(36_000, 50, 200))
            assertEquals("~45m left", estimateBookTimeLeftLabel(9_000, 0, 200))
            assertNull(estimateBookTimeLeftLabel(10_000, 100, 200))
            assertNull(estimateBookTimeLeftLabel(0, 10, 200))

            // 2. Combined daily totals (zh + ko), listening breakdown, and reading speed over time
            val statsDb = ReadingStatsStore(baseContext, dbName)
            try {
                val day1 = java.time.LocalDate.of(2026, 12, 8).toEpochDay()
                val day2 = java.time.LocalDate.of(2026, 12, 9).toEpochDay()
                statsDb.upsertSession(
                    ReadingSessionRecord(
                        id = "bf-zh-1",
                        bookId = "b-zh",
                        bookTitle = "雾渡",
                        korean = false,
                        dayEpoch = day1,
                        startedMs = 1000L,
                        endedMs = 121_000L,
                        seconds = 120,
                        chars = 400,
                        pageTurns = 5,
                        listenSeconds = 60,
                        listenChars = 250,
                        audioSeconds = 60.0,
                        audioChars = 300,
                    ),
                )
                statsDb.upsertSession(
                    ReadingSessionRecord(
                        id = "bf-ko-1",
                        bookId = "b-ko",
                        bookTitle = "바다",
                        korean = true,
                        dayEpoch = day1,
                        startedMs = 200_000L,
                        endedMs = 380_000L,
                        seconds = 180,
                        chars = 900,
                        pageTurns = 8,
                    ),
                )
                statsDb.upsertSession(
                    ReadingSessionRecord(
                        id = "bf-zh-2",
                        bookId = "b-zh",
                        bookTitle = "雾渡",
                        korean = false,
                        dayEpoch = day2,
                        startedMs = 400_000L,
                        endedMs = 430_000L,
                        seconds = 30,
                        chars = 100,
                        pageTurns = 1,
                    ),
                )
                val zhDaily = statsDb.dailyTotalsForLang("zh", day1, day2)
                assertEquals(120, zhDaily[day1]?.seconds)
                assertEquals(60, zhDaily[day1]?.listenSeconds)
                assertEquals(250, zhDaily[day1]?.listenChars)
                assertEquals(300, zhDaily[day1]?.audioChars)

                val combined = statsDb.combinedDailyTotals(day1, day2)
                assertEquals(300, combined[day1]?.seconds)
                assertEquals(1300, combined[day1]?.chars)
                assertEquals(60, combined[day1]?.listenSeconds)
                assertEquals(30, combined[day2]?.seconds)

                val speedNoAudio = computeDailySpeedPoints(zhDaily, speedAudio = false)
                assertEquals(1, speedNoAudio.size) // day2 has < 60s so skipped
                assertEquals(200, speedNoAudio.single().cpm) // 400 chars / 2 min

                val speedWithAudio = computeDailySpeedPoints(zhDaily, speedAudio = true)
                assertEquals(233, speedWithAudio.single().cpm) // (400+300) chars / 3 min = 233
            } finally {
                statsDb.close()
                baseContext.deleteDatabase(dbName)
            }

            // 3. Per-book analysis overrides persistence + Rust BookAnalysisSession.buildWithOptions
            val meta = LibraryMetadataStore(isolated)
            val overrides = BookAnalysisOverrides(
                languageOverride = BookLanguage.Traditional.name,
                segmenterOverride = "jieba",
                excludedSections = listOf(0, 3),
            )
            meta.saveBookAnalysisOverrides("book-override-1", overrides)
            assertEquals(overrides, meta.loadBookAnalysisOverrides("book-override-1"))

            val epub = File(tempRoot, "override_test.epub")
            writeEpub(epub)
            ReaderBook.open(epub.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { book ->
                val matcher = VocabMatcher(VocabularyState().toSnapshotInput(AnkiCardSnapshot()))
                val session = BookAnalysisSession.buildWithOptions(book, matcher, "zh", "jieba")
                val report = session.report(matcher, emptyList(), 0u)
                assertTrue(report.totalCharacters > 0u)
            }

            // 4. ReadBookRecord.noWords persistence
            val vocabStore = VocabularyStore(isolated)
            val noWordsRec = ReadBookRecord(
                bookId = "b-nowords",
                title = "No Words Book",
                lang = "zh",
                minCount = 10,
                percent = 90,
                words = emptyList(),
                markedAt = 123456L,
                started = 20700L,
                finished = 20705L,
                han = 12000L,
                noWords = true,
            )
            val savedVocab = vocabStore.recordReadBook(noWordsRec, emptyList())
            assertTrue(savedVocab.readBooks.single().noWords)
            assertTrue(vocabStore.load().readBooks.single().noWords)

            // 5. CrashLogStore & Auto-update preference round-trip
            assertNull(CrashLogStore.read(isolated))
            CrashLogStore.writeSampleForTest(isolated, "SampleCrashException: test")
            assertEquals("SampleCrashException: test", CrashLogStore.read(isolated))
            val diag = CrashLogStore.buildDiagnosticsText(isolated, "jieba", "Kiwi", CrashLogStore.read(isolated))
            assertTrue(diag.contains("SampleCrashException: test"))
            assertTrue(diag.contains(BuildConfig.VERSION_NAME))
            CrashLogStore.clear(isolated)
            assertNull(CrashLogStore.read(isolated))

            assertTrue(isAutoUpdateCheckEnabled(isolated))
            setAutoUpdateCheckEnabled(isolated, false)
            assertFalse(isAutoUpdateCheckEnabled(isolated))
        } finally {
            baseContext.deleteSharedPreferences(libPrefsName)
            baseContext.deleteSharedPreferences(updatesPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun batchGSeriesDetectionTitleConflictPngExportsAndJjwxcPrefs() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(cacheDir, "batchg_test_$suffix").apply { mkdirs() }
        val jjwxcPrefsName = "jjwxc_prefs_test_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences = when (name) {
                "jjwxc_prefs" -> baseContext.getSharedPreferences(jjwxcPrefsName, mode)
                else -> super.getSharedPreferences(name, mode)
            }
        }
        try {
            // 1. Series & volume detection
            assertEquals(DetectedSeries("百鬼夜行", 10), detectSeriesFromTitle("百鬼夜行卷1：林投劫"))
            assertEquals(DetectedSeries("药师少女的独语", 10), detectSeriesFromTitle("药师少女的独语 1"))
            assertEquals(DetectedSeries("三体", 20), detectSeriesFromTitle("三体第2部 黑暗森林"))
            assertEquals(DetectedSeries("天官赐福", 30), detectSeriesFromTitle("天官赐福（下）"))
            assertEquals(DetectedSeries("404호 호러맨스", 10), detectSeriesFromTitle("404호 호러맨스 1권"))
            assertEquals(DetectedSeries("Dune", 15), detectSeriesFromTitle("Dune Vol. 1.5"))
            assertNull(detectSeriesFromTitle("放学等我"))
            assertEquals("1.5", formatSeriesIndexTenths(15))
            assertEquals("2", formatSeriesIndexTenths(20))
            assertEquals(15, parseSeriesIndexTenths("1.5"))

            // 2. Title conflict normalization
            assertEquals(normalizeTitleForConflict("《放学等我》"), normalizeTitleForConflict(" 放学等我 "))

            // 3. Book Overview PNG & Library PNG rendering
            val epub = File(tempRoot, "png_test.epub")
            writeEpub(epub)
            ReaderBook.open(epub.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { rb ->
                val matcher = VocabMatcher(VocabularyState().toSnapshotInput(AnkiCardSnapshot()))
                val session = BookAnalysisSession.build(rb, matcher, "zh")
                val report = session.report(matcher, emptyList(), 0u)
                val sampleBook = LibraryBook(
                    id = "png-1",
                    title = "雾渡",
                    subtitle = "Author",
                    language = BookLanguage.Simplified,
                    format = "EPUB",
                    coverName = "",
                    coverTint = androidx.compose.ui.graphics.Color(0xFF415067),
                    duration = "",
                    progress = 42,
                    coverage = "88%",
                    chapters = listOf(ReaderChapter("Ch 1")),
                )
                val overviewBmp = renderBookOverviewImage(sampleBook, report, 220, Mocha)
                try {
                    assertEquals(1024, overviewBmp.width)
                    assertTrue(overviewBmp.height >= 560)
                } finally {
                    overviewBmp.recycle()
                }
                val collectionBmp = renderCollectionImage("Chinese", listOf(sampleBook), null, emptyMap(), Mocha)
                try {
                    assertEquals(1024, collectionBmp.width)
                    assertTrue(collectionBmp.height >= 300)
                } finally {
                    collectionBmp.recycle()
                }
            }

            // 4. JJWXC persisted author's notes preference
            val jjwxcStore = io.github.caocaochan.hanstat.jjwxc.JjwxcNovelStore(isolated)
            assertFalse(jjwxcStore.lastIncludeNotes())
            jjwxcStore.saveLastIncludeNotes(true)
            assertTrue(jjwxcStore.lastIncludeNotes())
            jjwxcStore.saveLastIncludeNotes(false)
            assertFalse(jjwxcStore.lastIncludeNotes())
            // The author's blank lines are kept unless the user says otherwise.
            assertTrue(jjwxcStore.lastBlankLines())
            jjwxcStore.saveLastBlankLines(false)
            assertFalse(jjwxcStore.lastBlankLines())
            // Chapters with the author's blank lines, and one saved by an earlier version.
            val novelId = "blank$suffix"
            try {
                jjwxcStore.saveChapter(novelId, 1, listOf("一", "", "二"))
                File(jjwxcStore.dir(novelId), "ch_2.json").writeText("[\"一\",\"二\"]")
                assertEquals(listOf("一", "", "二"), jjwxcStore.chapter(novelId, 1))
                assertEquals(listOf("一", "二"), jjwxcStore.chapter(novelId, 2))
                assertEquals(listOf(true, false, false), (1..3).map { jjwxcStore.isComplete(novelId, it) })
                val saved = io.github.caocaochan.hanstat.jjwxc.JjwxcBookState(novelId, "书", "", "id", listOf(1, 2, 3), emptyList(), blankLines = true)
                jjwxcStore.saveState(saved)
                assertEquals(saved, jjwxcStore.state(novelId))
                val listed = (1..3).map { io.github.caocaochan.hanstat.jjwxc.JjwxcChapterInfo(it, "", "", 0, false, available = it < 3) }
                val listing = io.github.caocaochan.hanstat.jjwxc.JjwxcNovel(novelId, "书", "", null, "", emptyList(), emptyList(), "", listed)
                assertEquals(listOf(2), jjwxcStore.incomplete(saved, listing))
                fun version(text: String) = io.github.caocaochan.hanstat.jjwxc.JjwxcEpubChapter(listed[0], listOf(text))
                val moves = io.github.caocaochan.hanstat.jjwxc.JjwxcEpub.textMoves(version("他抬头，走了。"), version("他抬头，笑着走了。"))
                val at = moves.single().from.toInt()
                assertEquals(at - 1 to at, io.github.caocaochan.hanstat.jjwxc.JjwxcEpub.moved(moves, at - 1, at))
                assertEquals(at + 2 to at + 4, io.github.caocaochan.hanstat.jjwxc.JjwxcEpub.moved(moves, at, at + 2))
                val vip = listing.copy(chapters = listed.map { it.copy(vip = it.number == 2) })
                val without = saved.copy(blankLines = false)
                assertEquals(listOf(1, 2), without.fetchAgain(listOf(1, 2), vip, adding = true, notes = false, blankLines = true))
                assertEquals(listOf(2), without.fetchAgain(listOf(1, 2), vip, adding = false, notes = false, blankLines = false))
                assertEquals(emptyList<Int>(), saved.fetchAgain(listOf(1, 2), vip, adding = true, notes = false, blankLines = true))
            } finally {
                jjwxcStore.dir(novelId).deleteRecursively()
            }
        } finally {
            baseContext.deleteSharedPreferences(jjwxcPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun batchHMascotFirefliesDragReaderCheerAndContinuousVoiceSliders() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val readerPrefsName = "reader_batchh_$suffix"
        val audioPrefsName = "audio_batchh_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences = when (name) {
                "reader" -> baseContext.getSharedPreferences(readerPrefsName, mode)
                "read_aloud" -> baseContext.getSharedPreferences(audioPrefsName, mode)
                else -> super.getSharedPreferences(name, mode)
            }
        }
        try {
            // 1. Night fireflies math stays bounded and animates over time
            val f0a = computeFireflySample(0, 0.0)
            val f0b = computeFireflySample(0, 2.5)
            assertTrue(f0a.normX in 0f..1f && f0a.normY in 0f..1f && f0a.alpha in 0f..1f)
            assertTrue(f0a.normX != f0b.normX || f0a.normY != f0b.normY)

            // 2. Mascot custom Home drag position & inReader persistence
            val initial = MascotPrefs.load(isolated)
            assertFalse("only comes out for the goal by default, as on desktop", initial.inReader)
            assertFalse(initial.hasCustomPosition)
            MascotPrefs.savePosition(isolated, -84.5f, -120f)
            isolated.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
                .edit().putBoolean("mascot_in_reader", true).apply()
            val moved = MascotPrefs.load(isolated)
            assertTrue(moved.hasCustomPosition)
            assertEquals(-84.5f, moved.offsetXDp, 0.01f)
            assertEquals(-120f, moved.offsetYDp, 0.01f)
            assertTrue(moved.inReader)

            // 3. Continuous speed (0.50-2.00x) & wide Azure rate (-50%..+100%)
            val audioStore = BookAudioStore(isolated)
            audioStore.saveConfig(
                ReadAloudConfig(
                    playbackSpeed = 1.35f,
                    playbackSpeedKo = 0.85f,
                    azureRate = -45,
                    azureRateKo = 75,
                ),
            )
            val loaded = audioStore.loadConfig()
            assertEquals(1.35f, loaded.playbackSpeed, 0.001f)
            assertEquals(0.85f, loaded.playbackSpeedKo, 0.001f)
            assertEquals(-45, loaded.rateFor(BookLanguage.Simplified))
            assertEquals(75, loaded.rateFor(BookLanguage.Korean))
        } finally {
            baseContext.deleteSharedPreferences(readerPrefsName)
            baseContext.deleteSharedPreferences(audioPrefsName)
        }
    }

    @Test
    fun batchIDictUpdatesLibraryFiltersAndFvarWeights() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(baseContext.cacheDir, "batchi_test_$suffix").apply { mkdirs() }
        val libPrefsName = "lib_batchi_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences =
                if (name == "library_prefs") baseContext.getSharedPreferences(libPrefsName, mode)
                else super.getSharedPreferences(name, mode)
        }
        try {
            // 1. Dictionary revision natural comparison
            assertTrue(isDictionaryRevisionNewer("2026.04.09", "2026.04.10"))
            assertTrue(isDictionaryRevisionNewer("v2.2", "v2.10"))
            assertFalse(isDictionaryRevisionNewer("2026.04.10", "2026.04.10"))
            assertFalse(isDictionaryRevisionNewer("2026.04.10", "2026.04.09"))
            assertFalse(isDictionaryRevisionNewer("2026.04.10", ""))

            // 2. Sort direction + custom column rename & reorder persistence
            val meta = LibraryMetadataStore(isolated)
            meta.saveSort(ShelfSort.Title, ascending = false)
            assertEquals(ShelfSort.Title, meta.loadPreferences().sort)
            assertFalse(meta.loadPreferences().sortAscending)
            meta.saveSortAscending(true)
            assertTrue(meta.loadPreferences().sortAscending)

            var cols = meta.addColumn("Author", CustomColumnType.Text)
            cols = meta.addColumn("Mood", CustomColumnType.Text)
            cols = meta.addColumn("Score", CustomColumnType.Rating)
            assertEquals(listOf("Author", "Mood", "Score"), cols.columns.map { it.name })
            val moodId = cols.columns[1].id
            cols = meta.renameColumn(moodId, "Vibe")
            assertEquals(listOf("Author", "Vibe", "Score"), cols.columns.map { it.name })
            // Duplicate rename rejected
            cols = meta.renameColumn(moodId, "author")
            assertEquals(listOf("Author", "Vibe", "Score"), cols.columns.map { it.name })
            // Reorder up
            cols = meta.moveColumn(moodId, -1)
            assertEquals(listOf("Vibe", "Author", "Score"), meta.loadCustomColumns().columns.map { it.name })
            // Reorder down twice
            cols = meta.moveColumn(moodId, 1)
            cols = meta.moveColumn(moodId, 1)
            assertEquals(listOf("Author", "Score", "Vibe"), meta.loadCustomColumns().columns.map { it.name })

            // 3. ShelfFilter status/coverage filters & asc/desc sort
            val sampleBooks = listOf(
                LibraryBook("b1", "Alpha", "", BookLanguage.Simplified, "EPUB", "a", Mocha.accent, "", 0, "97%", listOf(ReaderChapter("C1", listOf("一")))),
                LibraryBook("b2", "Beta", "", BookLanguage.Simplified, "EPUB", "b", Mocha.accent, "", 45, "92%", listOf(ReaderChapter("C1", listOf("一")))),
                LibraryBook("b3", "Gamma", "", BookLanguage.Simplified, "EPUB", "c", Mocha.accent, "", 100, "84%", listOf(ReaderChapter("C1", listOf("一")))),
            )
            val ascTitles = ShelfFilter(
                sampleBooks, ShelfSort.Title, sortAscending = true, query = "", language = null,
                statusFilter = ShelfStatusFilter.All, coverageFilter = ShelfCoverageFilter.All,
                series = emptyMap(), summaries = emptyMap(), bookSeconds = emptyMap(), customColumns = CustomColumnsState(),
            ).apply().map { it.title }
            assertEquals(listOf("Alpha", "Beta", "Gamma"), ascTitles)
            val descTitles = ShelfFilter(
                sampleBooks, ShelfSort.Title, sortAscending = false, query = "", language = null,
                statusFilter = ShelfStatusFilter.All, coverageFilter = ShelfCoverageFilter.All,
                series = emptyMap(), summaries = emptyMap(), bookSeconds = emptyMap(), customColumns = CustomColumnsState(),
            ).apply().map { it.title }
            assertEquals(listOf("Gamma", "Beta", "Alpha"), descTitles)
            val readingOnly = ShelfFilter(
                sampleBooks, ShelfSort.Recent, sortAscending = false, query = "", language = null,
                statusFilter = ShelfStatusFilter.Reading, coverageFilter = ShelfCoverageFilter.All,
                series = emptyMap(), summaries = emptyMap(), bookSeconds = emptyMap(), customColumns = CustomColumnsState(),
            ).apply().map { it.id }
            assertEquals(listOf("b2"), readingOnly)
            val highCov = ShelfFilter(
                sampleBooks, ShelfSort.Recent, sortAscending = false, query = "", language = null,
                statusFilter = ShelfStatusFilter.All, coverageFilter = ShelfCoverageFilter.High,
                series = emptyMap(), summaries = emptyMap(), bookSeconds = emptyMap(), customColumns = CustomColumnsState(),
            ).apply().map { it.id }
            assertEquals(listOf("b1"), highCov)

            // 4. ChosenFont namedWeights JSON round-trip + upright fvar weight selection
            val varFont = ChosenFont(
                family = "TestVar",
                faces = listOf(
                    io.github.caocaochan.hanstat.readerbridge.FontFaceInfo(
                        path = "/tmp/var.ttf",
                        index = 0u,
                        weight = 400u,
                        italic = false,
                        axisMin = 200u,
                        axisMax = 900u,
                        namedWeights = listOf(300u, 400u, 500u, 700u),
                    ),
                ),
            )
            val roundTripped = ChosenFont.fromJson(varFont.toJson())!!
            assertEquals(listOf(300, 400, 500, 700), availableBodyWeights(roundTripped.faces))
            val singleWeight = listOf(
                io.github.caocaochan.hanstat.readerbridge.FontFaceInfo(
                    path = "/tmp/static.ttf",
                    index = 0u,
                    weight = 400u,
                    italic = false,
                    axisMin = 0u,
                    axisMax = 0u,
                    namedWeights = emptyList(),
                ),
            )
            assertEquals(listOf(400), availableBodyWeights(singleWeight))
        } finally {
            tempRoot.deleteRecursively()
            baseContext.deleteSharedPreferences(libPrefsName)
        }
    }

    @Test
    fun batchJBookAnalysisOverviewAndCataloguePolish() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val catPrefsName = "cat_batchj_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences =
                if (name == "catalogue_prefs") baseContext.getSharedPreferences(catPrefsName, mode)
                else super.getSharedPreferences(name, mode)
        }
        try {
            // 1. Projected coverage when excluding likely names & difficulty explanations
            val proj = projectedCoverageExcludingNames(totalWords = 1000L, knownOccurrences = 900L, excludedNameOccurrences = 50L)
            assertEquals(94.7368f, proj, 0.05f)
            val explain = difficultyExplanation(
                bandIdx = 2,
                milestones = listOf(
                    io.github.caocaochan.hanstat.readerbridge.CoverageMilestone(80u, 0u, true, totalBookWords = 1000u),
                    io.github.caocaochan.hanstat.readerbridge.CoverageMilestone(90u, 1u, false, totalBookWords = 1000u),
                ),
            )
            assertTrue(explain.contains("Challenging"))
            assertTrue(explain.contains("1 more frequent word to reach 90%"))

            // 2. Slow Chinese synced paths bundled via Rust
            val synced = io.github.caocaochan.hanstat.readerbridge.slowChineseSyncedPaths()
            assertTrue("expected bundled Slow Chinese timing paths", synced.isNotEmpty())
            assertTrue(synced.all { it.endsWith(".html") })

            // 3. Persistent multi-level catalogue prefs round-trip
            val store = CataloguesStore(isolated, accountPrefsName = "du_acc_batchj_$suffix")
            val saved = CataloguePrefs(
                source = "Duru",
                duLevels = setOf("Intermediate", "Upper intermediate"),
                duKind = "Stories",
                duSort = "Newest",
                duHideImported = true,
                duTraditional = true,
                duTranslations = true,
                duIncludeAudio = false,
                slowIncludeAudio = false,
                duruTier = 3,
                duruHideImported = true,
            )
            store.savePrefs(saved)
            val reloaded = store.loadPrefs()
            assertEquals(saved, reloaded)
        } finally {
            baseContext.deleteSharedPreferences(catPrefsName)
            baseContext.deleteSharedPreferences("du_acc_batchj_$suffix")
        }
    }

    @Test
    fun batchKAudioIpaSessionSplitAndAudiobookExport() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(baseContext.cacheDir, "batchk_test_$suffix").apply { mkdirs() }
        val dbName = "stats_batchk_$suffix.db"
        try {
            // 1. Live reading session split across day_start_hour = 4
            val utc = java.time.ZoneOffset.UTC
            val startMs = java.time.ZonedDateTime.of(2026, 12, 10, 3, 40, 0, 0, utc).toInstant().toEpochMilli()
            val endMs = java.time.ZonedDateTime.of(2026, 12, 10, 4, 20, 0, 0, utc).toInstant().toEpochMilli()
            val rawSession = ReadingSessionRecord(
                id = "sess-split-1",
                bookId = "book-1",
                bookTitle = "Night Ferry",
                korean = false,
                dayEpoch = java.time.LocalDate.of(2026, 12, 9).toEpochDay(),
                startedMs = startMs,
                endedMs = endMs,
                seconds = 2400,
                chars = 4000,
                pageTurns = 20,
                listenSeconds = 600,
                listenChars = 1000,
                audioSeconds = 600.0,
                audioChars = 1000,
            )
            val slices = splitSessionAcrossDayBoundary(rawSession, dayStartHour = 4, zone = utc)
            assertEquals(2, slices.size)
            assertEquals(java.time.LocalDate.of(2026, 12, 9).toEpochDay(), slices[0].dayEpoch)
            assertEquals(java.time.LocalDate.of(2026, 12, 10).toEpochDay(), slices[1].dayEpoch)
            assertEquals(2400, slices.sumOf { it.seconds })
            assertEquals(4000, slices.sumOf { it.chars })
            assertEquals(20, slices.sumOf { it.pageTurns })
            assertEquals(600, slices.sumOf { it.listenSeconds })
            assertEquals(1000, slices.sumOf { it.audioChars })

            val stats = ReadingStatsStore(baseContext, name = dbName)
            try {
                stats.upsertSessionSplit(rawSession, dayStartHour = 4, zone = utc)
                assertEquals(2, stats.allSessions().size)
                // Idempotent re-upsert updates the same 2 rows without duplicating
                stats.upsertSessionSplit(rawSession.copy(chars = 4200), dayStartHour = 4, zone = utc)
                val all = stats.allSessions()
                assertEquals(2, all.size)
                assertEquals(4200, all.sumOf { it.chars })
            } finally {
                stats.close()
                baseContext.deleteDatabase(dbName)
            }

            // 2. Korean IPA pronunciation fallback in {reading} and {ipa} templates
            val koGroup = DictionaryLookupGroup(
                term = "국물",
                matchedLength = 2,
                readings = emptyList(),
                freqs = emptyList(),
                senses = listOf(DictionarySense("d1", "KRDICT", "", "", listOf("broth"), 100)),
                pronunciations = listOf("kuŋmuɭ"),
            )
            val ctx = AnkiCardContext(word = "국물", language = BookLanguage.Korean, bookTitle = "Test", group = koGroup)
            assertEquals("kuŋmuɭ", fillAnkiTemplate("{reading}", ctx))
            assertEquals("kuŋmuɭ", fillAnkiTemplate("{ipa}", ctx))

            // 3. Pure-Rust MP3 clip slicing & chaptered audiobook + SRT/VTT export via UniFFI
            fun makeTestMp3(frames: Int): ByteArray {
                val out = ByteArray(frames * 417)
                for (i in 0 until frames) {
                    val off = i * 417
                    out[off] = 0xFF.toByte()
                    out[off + 1] = 0xFB.toByte()
                    out[off + 2] = 0x90.toByte()
                    out[off + 3] = 0xC0.toByte()
                }
                return out
            }
            val srcMp3 = File(tempRoot, "chapter.mp3").apply { writeBytes(makeTestMp3(40)) }
            val clipMp3 = File(tempRoot, "clip.mp3")
            assertTrue(
                io.github.caocaochan.hanstat.readerbridge.extractMp3Clip(
                    srcMp3.absolutePath, 200uL, 700uL, clipMp3.absolutePath,
                ),
            )
            assertTrue(clipMp3.isFile && clipMp3.length() > 417L * 10)

            val txtBook = File(tempRoot, "ferry.txt").apply {
                writeText("第一章 渡口\n江面起雾了。小船靠岸。\n", Charsets.UTF_8)
            }
            val audioDir = File(tempRoot, "audio").apply { mkdirs() }
            recordAzureProfile(audioDir.absolutePath, "zh-CN-XiaoxiaoNeural", 0, true)
            ReaderBook.open(txtBook.absolutePath, TextEncoding.UTF8, TextLanguage.CHINESE).use { reader ->
                val sents = chapterSpokenSentences(reader, 0u, null, null)
                assertEquals(3, sents.size)
                for (s in sents) {
                    File(audioDir, azureClipFilename("zh-CN-XiaoxiaoNeural", 0, s.text)).writeBytes(makeTestMp3(15))
                }
                val outMp3 = File(tempRoot, "out.mp3")
                val outSrt = File(tempRoot, "out.srt")
                val outVtt = File(tempRoot, "out.vtt")
                val exp = io.github.caocaochan.hanstat.readerbridge.exportAudiobookMp3(
                    book = reader,
                    title = "渡口物语",
                    audioDir = audioDir.absolutePath,
                    preferredProfileId = null,
                    destMp3Path = outMp3.absolutePath,
                    destSrtPath = outSrt.absolutePath,
                    destVttPath = outVtt.absolutePath,
                )
                assertEquals(1u, exp.chapters)
                assertEquals(3u, exp.cues)
                assertTrue(outMp3.isFile && outMp3.readBytes().copyOfRange(0, 3).contentEquals("ID3".toByteArray()))
                assertTrue(outSrt.readText(Charsets.UTF_8).contains("江面起雾了。"))
                assertTrue(outVtt.readText(Charsets.UTF_8).startsWith("WEBVTT\n\n"))
            }
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun batchLGoalHistoryEncodingDailyDictAndCatalogueAudio() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(baseContext.cacheDir, "batchl_test_$suffix").apply { mkdirs() }
        val readerPrefs = "reader_batchl_$suffix"
        val dictPrefs = "dict_batchl_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getApplicationContext(): android.content.Context = this
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences = when (name) {
                "reader" -> baseContext.getSharedPreferences(readerPrefs, mode)
                "dict_prefs" -> baseContext.getSharedPreferences(dictPrefs, mode)
                else -> super.getSharedPreferences(name, mode)
            }
        }
        try {
            // 1. Historical dated goal changes (from_day) preserve past days' goal
            val store = ReadingTrackerSettingsStore(isolated)
            val day1 = java.time.LocalDate.of(2026, 12, 1).toEpochDay()
            val day10 = java.time.LocalDate.of(2026, 12, 10).toEpochDay()
            val baseSettings = ReadingTrackerSettings(dailyGoalMinutes = 20, dailyGoalChars = 0)
            val updated = baseSettings
                .copy(dailyGoalMinutes = 45, dailyGoalChars = 5000)
                .withRecordedGoalChange(day10, baseSettings)
            store.save(updated)
            val reloaded = store.load()
            assertEquals(20 to 0, reloaded.goalForDay(day1))
            assertEquals(45 to 5000, reloaded.goalForDay(day10))
            assertEquals(45 to 5000, reloaded.goalForDay(day10 + 2))

            // 2. Persisted TXT encoding override in BookAnalysisOverrides + ImportEncoding.fromWire
            val meta = LibraryMetadataStore(isolated)
            val ov = BookAnalysisOverrides(
                languageOverride = "Simplified",
                segmenterOverride = "jieba",
                excludedSections = listOf(0),
                encodingOverride = "gb18030",
            )
            meta.saveBookAnalysisOverrides("book-enc", ov)
            val loadedOv = meta.loadBookAnalysisOverrides("book-enc")
            assertEquals("gb18030", loadedOv.encodingOverride)
            assertEquals(ImportEncoding.Gb18030, ImportEncoding.fromWire(loadedOv.encodingOverride))

            // 3. Daily auto-check preference persistence in YomitanDictionaryStore
            val dStore = YomitanDictionaryStore(isolated, dirName = "dicts_batchl_$suffix")
            try {
                assertFalse(dStore.loadAutoCheckUpdates())
                dStore.saveAutoCheckUpdates(true)
                assertTrue(dStore.loadAutoCheckUpdates())
                dStore.markAutoCheckedNow(1_700_000_000_000L)
                assertEquals(1_700_000_000_000L, dStore.lastAutoCheckMs())
            } finally {
                dStore.close()
            }
        } finally {
            tempRoot.deleteRecursively()
            baseContext.deleteSharedPreferences(readerPrefs)
            baseContext.deleteSharedPreferences(dictPrefs)
        }
    }

    @Test
    fun stage6EInkFlavorSettingsTapZonesHardwareKeysAndLowRamCache() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(baseContext.cacheDir, "stage6-eink-$suffix").apply { mkdirs() }
        val einkPrefs = "eink_stage6_$suffix"
        val isolated = object : android.content.ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
            override fun getApplicationContext(): android.content.Context = this
            override fun getSharedPreferences(name: String?, mode: Int): android.content.SharedPreferences =
                baseContext.getSharedPreferences(if (name == "eink_prefs") einkPrefs else "${name}_$suffix", mode)
        }
        try {
            // 1. Monochrome palettes are strict high-contrast #FFFFFF / #000000
            assertEquals(androidx.compose.ui.graphics.Color(0xFFFFFFFF), EInkLight.base)
            assertEquals(androidx.compose.ui.graphics.Color(0xFF000000), EInkLight.text)
            assertEquals(androidx.compose.ui.graphics.Color(0xFF000000), EInkDark.base)
            assertEquals(androidx.compose.ui.graphics.Color(0xFFFFFFFF), EInkDark.text)

            // 2. E-Ink settings defaults, legacy migration & persistence
            val store = EInkSettingsStore(isolated)
            val defaults = store.load()
            assertEquals(BuildConfig.EREADER_BUILD, defaults.tapZonesEnabled)
            assertEquals(true, defaults.swipeToTurn)
            assertEquals(false, defaults.openReaderFullscreen)
            assertEquals(false, defaults.openLastBookOnStart)
            assertEquals(BuildConfig.EREADER_BUILD, defaults.fullscreenStatusBar)
            assertEquals(0, defaults.boldEnhancement)
            assertEquals(BuildConfig.EREADER_BUILD, defaults.hardwareKeysEnabled)
            assertEquals(BuildConfig.EREADER_BUILD, defaults.paginatedLists)
            assertEquals(if (BuildConfig.EREADER_BUILD) 10 else 0, defaults.fullRefreshCadence)

            // Legacy boolean font_weight_boost migrates cleanly to boldEnhancement = 10
            isolated.getSharedPreferences("eink_prefs", android.content.Context.MODE_PRIVATE)
                .edit()
                .remove("bold_enhancement")
                .putBoolean("font_weight_boost", true)
                .apply()
            assertEquals(10, store.load().boldEnhancement)

            val custom = EInkSettings(
                invertNight = true,
                boldEnhancement = 18,
                grayscaleImages = true,
                tapZonesEnabled = false,
                tapZonePreset = EInkTapZonePreset.RightHanded,
                tapWordBeforeTurn = false,
                swipeToTurn = false,
                hardwareKeysEnabled = true,
                swapHardwareKeys = true,
                openReaderFullscreen = true,
                openLastBookOnStart = true,
                fullscreenTopBar = true,
                fullscreenBottomBar = true,
                fullscreenItemSlots = linkedMapOf(
                    FullscreenStatusItemKind.ChapterTitle to StatusBarSlot.TopLeft,
                    FullscreenStatusItemKind.Battery to StatusBarSlot.TopRight,
                    FullscreenStatusItemKind.Clock to StatusBarSlot.TopRight,
                    FullscreenStatusItemKind.Location to StatusBarSlot.BottomLeft,
                    FullscreenStatusItemKind.ChapterTimeLeft to StatusBarSlot.BottomCenter,
                    FullscreenStatusItemKind.BookPercent to StatusBarSlot.BottomRight,
                ),
                fullscreenProgressBar = StatusBarProgressPosition.Bottom,
                fullscreenHideTrackingButton = true,
                keepScreenOn = true,
                fullRefreshCadence = 5,
                refreshOnChapter = true,
                refreshAfterIllustration = true,
                useOnyxEpd = true,
                booxRefreshMode = BooxRefreshMode.Balanced,
                booxUiRefreshMode = BooxRefreshMode.A2,
                booxDeepGc = true,
                booxDither = true,
                paginatedLists = true,
            )
            store.save(custom)
            assertEquals(custom, store.load())

            // 2b. Dual Top + Bottom 3-slot status bar formatting & Boox capability probe safety
            assertTrue(hasAnyFullscreenStatusItem(custom))
            assertTrue(custom.hasContentOn(StatusBarPosition.Top))
            assertTrue(custom.hasContentOn(StatusBarPosition.Bottom))
            assertFalse(
                hasAnyFullscreenStatusItem(
                    EInkSettings(
                        fullscreenTopBar = false,
                        fullscreenBottomBar = false,
                    ),
                ),
            )
            assertEquals(Glyph.BatteryCharging, batteryGlyphFor(50, charging = true))
            assertEquals(Glyph.BatteryLow, batteryGlyphFor(15, charging = false))
            assertEquals(Glyph.BatteryHalf, batteryGlyphFor(50, charging = false))
            assertEquals(Glyph.BatteryFull, batteryGlyphFor(88, charging = false))
            assertEquals(Glyph.Battery, batteryGlyphFor(null, charging = false))

            val topSlots = formatFullscreenBarSlots(
                eink = custom,
                bar = StatusBarPosition.Top,
                locationLabel = "4/18",
                chapterTitle = "第1章",
                chapterTimeLeftSec = 720,
                chapterPct = 25,
                bookPct = 42,
                bookTimeLeftSec = 3600,
                batteryPercent = 88,
                batteryCharging = false,
                clockText = "14:56",
            )
            assertEquals(listOf(FullscreenStatusItem(null, "第1章", ellipsize = true)), topSlots.left)
            assertTrue(topSlots.center.isEmpty())
            assertEquals(
                listOf(
                    FullscreenStatusItem(Glyph.BatteryFull, "88%"),
                    FullscreenStatusItem(Glyph.Time, "14:56"),
                ),
                topSlots.right,
            )
            val bottomSlots = formatFullscreenBarSlots(
                eink = custom,
                bar = StatusBarPosition.Bottom,
                locationLabel = "4/18",
                chapterTitle = "第1章",
                chapterTimeLeftSec = 720,
                chapterPct = 25,
                bookPct = 42,
                bookTimeLeftSec = 3600,
                batteryPercent = 88,
                batteryCharging = false,
                clockText = "14:56",
            )
            assertEquals(listOf(FullscreenStatusItem(Glyph.TextFile, "4/18")), bottomSlots.left)
            assertEquals(listOf(FullscreenStatusItem(Glyph.Duration, "12m")), bottomSlots.center)
            assertEquals(listOf(FullscreenStatusItem(Glyph.Reader, "42%")), bottomSlots.right)
            val booxCaps = EInkEpdBridge.probe(isolated)
            assertEquals(BuildConfig.EREADER_BUILD, booxCaps.sdkBundled)

            // 3. Tap-zone math across presets and vertical-rl direction
            assertEquals(EInkTapAction.Previous, resolveEInkTapZone(100f, 500f, 1000f, 1500f, false, EInkTapZonePreset.Standard))
            assertEquals(EInkTapAction.ToggleControls, resolveEInkTapZone(500f, 500f, 1000f, 1500f, false, EInkTapZonePreset.Standard))
            assertEquals(EInkTapAction.Next, resolveEInkTapZone(900f, 500f, 1000f, 1500f, false, EInkTapZonePreset.Standard))
            // Vertical-rl mirrors Previous/Next
            assertEquals(EInkTapAction.Next, resolveEInkTapZone(100f, 500f, 1000f, 1500f, true, EInkTapZonePreset.Standard))
            assertEquals(EInkTapAction.Previous, resolveEInkTapZone(900f, 500f, 1000f, 1500f, true, EInkTapZonePreset.Standard))
            // Right-handed bottom-center turns Next
            assertEquals(EInkTapAction.Next, resolveEInkTapZone(500f, 1200f, 1000f, 1500f, false, EInkTapZonePreset.RightHanded))
            assertEquals(EInkTapAction.Next, resolveEInkTapZone(150f, 500f, 1000f, 1500f, false, EInkTapZonePreset.LeftHanded))
            assertTrue(isEInkOuterEdgeTap(50f, 1000f))
            assertTrue(isEInkOuterEdgeTap(950f, 1000f))
            assertFalse(isEInkOuterEdgeTap(500f, 1000f))

            // 4. Hardware page-turn keys & left-handed swap
            assertEquals(ReaderCommand.Previous, resolveEInkHardwareKey(android.view.KeyEvent.KEYCODE_VOLUME_UP, false))
            assertEquals(ReaderCommand.Next, resolveEInkHardwareKey(android.view.KeyEvent.KEYCODE_VOLUME_DOWN, false))
            assertEquals(ReaderCommand.Next, resolveEInkHardwareKey(android.view.KeyEvent.KEYCODE_VOLUME_UP, true))
            assertEquals(ReaderCommand.Previous, resolveEInkHardwareKey(android.view.KeyEvent.KEYCODE_PAGE_DOWN, true))
            assertNull(resolveEInkHardwareKey(android.view.KeyEvent.KEYCODE_BACK, false))

            // 5. Anti-ghosting refresh cadence, chapter change & illustration leave
            val refresh = EInkRefreshState()
            val refreshCfg = EInkSettings(fullRefreshCadence = 5, refreshOnChapter = true, refreshAfterIllustration = true, useOnyxEpd = false)
            repeat(4) { assertFalse(refresh.recordTurn(refreshCfg, chapterChanged = false, leftIllustration = false, view = null)) }
            assertTrue(refresh.recordTurn(refreshCfg, chapterChanged = false, leftIllustration = false, view = null))
            assertEquals(1, refresh.flashNonce)
            assertTrue(refresh.recordTurn(refreshCfg, chapterChanged = true, leftIllustration = false, view = null))
            assertEquals(2, refresh.flashNonce)
            assertTrue(refresh.recordTurn(refreshCfg, chapterChanged = false, leftIllustration = true, view = null))
            assertEquals(3, refresh.flashNonce)

            // 6. Flavor-specific RAM gating, color lockout; an empty dictionary store opens
            if (BuildConfig.EREADER_BUILD) {
                val kiwiStore = KiwiModelStore(isolated)
                assertEquals(
                    "E-Reader Kiwi support must match ABI and >= 4 GB RAM gate",
                    kiwiStore.isAbiSupported() && ereaderAllowsKiwi(deviceTotalRamBytes(isolated)),
                    kiwiStore.isSupported(),
                )
                assertFalse("E-Reader flavor must disable animated mascot", mascotEnabled(isolated))
                assertEquals(EInkLight, PopupSettings(popupThemeId = "nord").resolvePalette(EInkLight, EInkLight))
                assertEquals(EInkLight, resolveQuotePalette("tokyo-night", EInkLight, EInkLight, emptyList()))
            }
            val dictDir = File(tempRoot, "dicts_eink").apply { mkdirs() }
            val engine = io.github.caocaochan.hanstat.readerbridge.DictionaryEngine.open(dictDir.path)
            assertTrue(engine.list().isEmpty())
            engine.close()
        } finally {
            tempRoot.deleteRecursively()
            baseContext.deleteSharedPreferences(einkPrefs)
        }
    }

    @Test
    fun desktopParityTypographyDpJustifyVerticalSqueezeAndLineGrid() {
        val body = 20f
        val layoutCfg = ReaderLayout(fontSize = body, lineSpacing = 1.75f, marginH = 20, marginV = 20)

        // 1. Desktop-parity kinsoku sweep across 31 column widths (10..40em): NO_START never starts a line,
        // NO_END never ends a line, and wrapped non-final lines justify cleanly to the right edge.
        val sentence = "池唐抬眼看了她一眼，没有动弹，连到了她该下车的那一站她也没动，等到那大妈下车了，她才跟着下车，然后甩着包慢吞吞往回走，走了两个站回去。"
        val zhChapter = ReaderChapter("排版", listOf(sentence), source = ImportedChapter(listOf(0), sentence, null))
        for (cols in 10..40) {
            val widthPx = cols * body.toInt() + 40
            val laid = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Simplified,
                chapter = zhChapter,
                fullPageBitmap = null,
                widthPx = widthPx,
                heightPx = 2400,
                density = 1f,
                fontScale = 1f,
                layout = layoutCfg,
            )
            val lines = laid.pages.flatMap { it.lines }
            assertEquals("width=${cols}em must preserve exact paragraph text", sentence, lines.joinToString("") { it.text })
            for (i in lines.indices) {
                val t = lines[i].text
                assertFalse(
                    "width=${cols}em started line $i with NO_START '${t.first()}'",
                    testIsNoStart(t.codePointAt(0)),
                )
                val lastCp = t.codePointBefore(t.length)
                assertFalse(
                    "width=${cols}em ended line $i with NO_END '${String(Character.toChars(lastCp))}'",
                    testIsNoEnd(lastCp),
                )
                // Wrapped non-final Chinese lines justify cleanly to the page right edge whenever
                // remaining room fits within desktop's MAX_GAP (0.125em) per legal gap (all widths >= 14em).
                if (i < lines.lastIndex) {
                    val rightEdge = lines[i].x + lines[i].width
                    if (cols >= 14) {
                        assertEquals(
                            "width=${cols}em line $i should justify to pageWidth=${laid.pageWidth}",
                            laid.pageWidth,
                            rightEdge,
                            2.5f,
                        )
                    } else {
                        assertTrue("width=${cols}em line $i should not overflow measure", rightEdge <= laid.pageWidth + 2.5f)
                    }
                }
            }
            // Global DP avoids a lonely 1-character orphan on the final line when multi-line.
            if (lines.size >= 2) {
                val lastText = lines.last().text
                val alnumCount = lastText.codePoints().filter { Character.isLetterOrDigit(it) }.count()
                assertTrue(
                    "width=${cols}em left 1-char orphan last line: '$lastText'",
                    alnumCount != 1L,
                )
            }
        }

        // 2. Pure English text stays ragged-right (never stretched with CJK inter-letter gaps).
        val enText = "The quick brown fox jumps over the lazy dog in a quiet library near the river at twilight."
        val enChapter = ReaderChapter("EN", listOf(enText), source = ImportedChapter(listOf(0), enText, null))
        val enLaid = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = enChapter,
            fullPageBitmap = null,
            widthPx = 360,
            heightPx = 1200,
            density = 1f,
            fontScale = 1f,
            layout = layoutCfg,
        )
        val enLines = enLaid.pages.flatMap { it.lines }
        assertTrue("Expected wrapped English lines", enLines.size >= 2)
        assertNull("Pure English should not inject CJK justification pieces", enLines.first().squeezeStarts)

        // 3. Inline CSS styled runs still receive punctuation squeeze and CJK-Latin quarter-em spacing.
        val styledEpub = File.createTempFile("typo-styled-", ".epub", cacheDir)
        try {
            ZipOutputStream(styledEpub.outputStream()).use { zip ->
                val entries = mapOf(
                    "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                      <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
                    "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
                      <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>混排</dc:title><dc:language>zh-Hans</dc:language></metadata>
                      <manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>
                      <spine><itemref idref="c1"/></spine></package>""",
                    "c1.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><body>
                      <h1>第一章　网格与混排</h1><hr/>
                      <p>他说「好。」<b>（走）</b>看了123本书，然后慢慢往回走去，心里一直想着这件事。</p>
                      <p>第二段正文，检查行网格对齐是否精确落在行高整数倍上。</p>
                      </body></html>""",
                )
                entries.forEach { (name, content) ->
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(content.toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                }
            }
            ReaderBook.open(styledEpub.path, TextEncoding.AUTO, TextLanguage.AUTO).use { rb ->
                val ch = NativeBookSession(rb).chapter("第一章", 0)
                val gridLayout = ReaderLayout(
                    fontSize = body,
                    lineSpacing = 1.75f,
                    paragraphSpacing = -1f, // Book default: full line-grid lock
                    marginH = 20,
                    marginV = 20,
                    // Lines meet across facing pages; a single page keeps the book's spacing.
                    spread = true,
                    forceSpread = true,
                )
                val laid = NativeReaderLayoutEngine.layout(
                    language = BookLanguage.Simplified,
                    chapter = ch,
                    fullPageBitmap = null,
                    widthPx = 900,
                    heightPx = 2400,
                    density = 1f,
                    fontScale = 1f,
                    layout = gridLayout,
                )
                val pageLines = laid.pages.first().lines
                val styledLine = pageLines.first { "123" in it.text }
                assertNotNull("Inline styled line should preserve styled runs", styledLine.runs)
                assertNotNull("Inline styled line should apply squeeze/latinGap/justification pieces", styledLine.squeezeStarts)

                // Strict CSS line grid: body paragraph after off-grid <h1> + <hr> lands on exact multiple of baseLineHeight.
                val pitch = body * gridLayout.effectiveLineSpacing
                val body1 = pageLines.first { "他说" in it.text }
                val body2 = pageLines.first { "第二段正文" in it.text }
                val mod1 = body1.y % pitch
                val dist1 = minOf(mod1, pitch - mod1)
                assertTrue("Body after h1+hr should snap to CSS line grid (y=${body1.y}, pitch=$pitch)", dist1 < 0.5f)
                val mod2 = body2.y % pitch
                val dist2 = minOf(mod2, pitch - mod2)
                assertTrue("Second body para in Book-default spacing should stay on line grid (y=${body2.y}, pitch=$pitch)", dist2 < 0.5f)
            }
        } finally {
            styledEpub.delete()
        }

        // 4. KLREQ Korean justification + Auto / Words / Syllables line breaking.
        val koText = "어느 겨울 아침 작은 항구 마을의 부두 끝에서 사람들은 천천히 배를 기다리며 조용히 이야기를 나누고 있었다."
        val koChapter = ReaderChapter("한국어", listOf(koText), source = ImportedChapter(listOf(0), koText, null))
        for (mode in listOf(KoreanLineBreaks.Auto, KoreanLineBreaks.Words, KoreanLineBreaks.Syllables)) {
            val koLaid = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Korean,
                chapter = koChapter,
                fullPageBitmap = null,
                widthPx = 380,
                heightPx = 1800,
                density = 1f,
                fontScale = 1f,
                layout = layoutCfg.copy(koBreaks = mode),
            )
            val koLines = koLaid.pages.flatMap { it.lines }
            assertEquals("Korean $mode must preserve text", koText, koLines.joinToString("") { it.text })
            assertTrue("Korean $mode should wrap into multiple lines", koLines.size >= 2)
            if (mode == KoreanLineBreaks.Words) {
                for (i in 0 until koLines.lastIndex) {
                    val endCh = koLines[i].text.last()
                    val nextCh = koLines[i + 1].text.first()
                    assertFalse(
                        "Words mode should not break mid-eojeol: '${koLines[i].text}' | '${koLines[i + 1].text}'",
                        (endCh.code in 0xAC00..0xD7A3) && (nextCh.code in 0xAC00..0xD7A3),
                    )
                }
            }
            // Non-final Korean lines justify cleanly.
            val rightEdge = koLines.first().x + koLines.first().width
            assertTrue(
                "Korean $mode first line should justify close to measure (right=$rightEdge, pageWidth=${koLaid.pageWidth})",
                rightEdge >= koLaid.pageWidth - body * 1.5f,
            )
        }

        // 5. Vertical-axis punctuation squeeze + vertical column justification + kinsoku.
        val vertText = "说「好。」（走）。池唐抬眼看了她一眼，没有动弹，然后慢吞吞往回走去。"
        val vertChapter = ReaderChapter("竖排", listOf(vertText), source = ImportedChapter(listOf(0), vertText, null))
        val vertSqueezed = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = vertChapter,
            fullPageBitmap = null,
            widthPx = 600,
            heightPx = 900,
            density = 1f,
            fontScale = 1f,
            layout = layoutCfg.copy(vertical = true, squeezePunct = true),
        )
        val vertUnsqueezed = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = vertChapter,
            fullPageBitmap = null,
            widthPx = 600,
            heightPx = 900,
            density = 1f,
            fontScale = 1f,
            layout = layoutCfg.copy(vertical = true, squeezePunct = false),
        )
        val sqCol = vertSqueezed.pages.first().lines.first()
        val unsqCol = vertUnsqueezed.pages.first().lines.first()
        assertNotNull("Vertical squeezed column should provide verticalCenterOffsets", sqCol.verticalCenterOffsets)
        assertTrue(
            "Vertical punctuation squeeze must shorten column height (squeezed=${sqCol.height}, unsqueezed=${unsqCol.height})",
            sqCol.height < unsqCol.height - body * 0.5f,
        )
        // Wrapped vertical columns justify cleanly and respect kinsoku.
        val vertWrapped = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = vertChapter,
            fullPageBitmap = null,
            widthPx = 600,
            heightPx = 300,
            density = 1f,
            fontScale = 1f,
            layout = layoutCfg.copy(vertical = true, squeezePunct = true),
        )
        val vCols = vertWrapped.pages.flatMap { it.lines }
        assertTrue("Expected multiple vertical columns", vCols.size >= 2)
        assertEquals(vertText, vCols.joinToString("") { it.text })
        for (i in vCols.indices) {
            assertFalse(testIsNoStart(vCols[i].text.codePointAt(0)))
            assertFalse(testIsNoEnd(vCols[i].text.codePointBefore(vCols[i].text.length)))
        }
        val firstColBottom = vCols.first().y + vCols.first().height
        assertEquals("Wrapped vertical column should justify to pageHeight", vertWrapped.pageHeight, firstColBottom, 2.5f)
        // Upright full-height ！ / ？ must keep their full vertical cell advance (never collide with following ﹂).
        val exclamChapter = ReaderChapter("竖排叹号", listOf("别弄破！”"), source = ImportedChapter(listOf(0), "别弄破！”", null))
        val exclamCol = NativeReaderLayoutEngine.layout(
            language = BookLanguage.Simplified,
            chapter = exclamChapter,
            fullPageBitmap = null,
            widthPx = 600,
            heightPx = 900,
            density = 1f,
            fontScale = 1f,
            layout = layoutCfg.copy(vertical = true, squeezePunct = true),
        ).pages.first().lines.first()
        val bangAdv = exclamCol.charOffsets[4] - exclamCol.charOffsets[3]
        assertEquals("Upright ！ in vertical mode must retain full cell height", body * 1.04f, bangAdv, 0.5f)
    }

    @Test
    fun danmeiPairingWordlistAndPakeCrossPlatformVector() {
        assertEquals(256, LanPairingWords.WORDS.size)
        assertEquals(256, LanPairingWords.WORDS.toSet().size)
        for (w in LanPairingWords.WORDS) {
            assertTrue("word $w outside 3..6 length", w.length in 3..6)
            assertTrue("word $w not lowercase ASCII", w.all { it in 'a'..'z' })
        }
        val wordlistHash = java.security.MessageDigest.getInstance("SHA-256")
            .digest(LanPairingWords.WORDS.joinToString(",").toByteArray(Charsets.UTF_8))
            .toHexString()
        assertEquals(
            "9dcb171c9b9eeebd5b5db50b07fb6e3cd9f70d3562bb631f266590c70d7cdaf8",
            wordlistHash,
        )

        val parsed = LanPairingWords.parse("  JADE   lotus · Shizun ")
        assertTrue(parsed is LanPairingWords.ParseResult.Valid)
        assertEquals("jade-lotus-shizun", (parsed as LanPairingWords.ParseResult.Valid).canonical)

        val typo = LanPairingWords.parse("jade louts shizun")
        assertTrue(typo is LanPairingWords.ParseResult.Invalid)
        assertTrue((typo as LanPairingWords.ParseResult.Invalid).message.contains("lotus"))

        val suggestions = LanPairingWords.suggestionsForInput("jade lo")
        assertTrue(suggestions.contains("lotus"))
        assertEquals("jade lotus ", LanPairingWords.applySuggestion("jade lo", "lotus"))
        assertEquals("jade lotus shizun", LanPairingWords.applySuggestion("jade lotus shi", "shizun"))

        // Deterministic SPEKE PAKE vector matching Rust `android_lan_core::pake::tests::cross_platform_test_vector`.
        val code = "jade-lotus-shizun"
        val cert = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        val a = java.math.BigInteger("123456789abcdef0", 16)
        val b = java.math.BigInteger("fedcba9876543210", 16)
        val client = LanPake.startClientWithExponent(code, a)
        val server = LanPake.startClientWithExponent(code, b)
        val (cMac, sMac) = client.finish(cert, server.clientPubHex)
        assertEquals("f0365a751ca3c990e1c53d922457a0863dac4c334abc0a24b80d8a3c3eb7020b", cMac)
        assertEquals("23e81442707bdc0954347458e0a2df459fc258256181fbb4eee487d4371deb6d", sMac)

        // Mismatched cert fingerprint (MITM) produces different MACs.
        val (mitmC, mitmS) = client.finish("ff".repeat(32), server.clientPubHex)
        assertTrue(mitmC != cMac && mitmS != sMac)
    }

    @Test
    fun lastingTalesAuthApiCoverStoreAndChapters() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext

        // 1. PKCE RFC 7636 S256 vector, verifier charset, authorize URL, and callback parsing.
        val rfcVerifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
        val rfcExpected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        assertEquals(rfcExpected, LtPkcePair.challengeFor(rfcVerifier))

        val pair = LtPkcePair.generate()
        assertEquals(43, pair.codeVerifier.length)
        assertFalse(pair.codeVerifier.contains('='))
        assertFalse(pair.codeChallenge.contains('='))
        assertFalse(pair.toString().contains(pair.codeVerifier))
        val authUrl = pair.authorizeUrl()
        assertTrue(authUrl.startsWith(LastingTalesAuthorizeUrl))
        assertTrue(authUrl.contains("client_id=$LastingTalesClientId"))
        assertTrue(authUrl.contains("redirect_uri=yedu%3A%2F%2Flastingtales%2Fcallback"))
        assertTrue(authUrl.contains("code_challenge_method=S256"))

        assertEquals(
            LtCallbackOutcome.Code("abc123"),
            parseLtCallbackParams("abc123", "st-1", null, null, "st-1"),
        )
        assertEquals(
            LtCallbackOutcome.StateMismatch,
            parseLtCallbackParams("abc123", "wrong", null, null, "st-1"),
        )
        assertEquals(
            LtCallbackOutcome.Denied,
            parseLtCallbackParams(null, "st-1", "access_denied", null, "st-1"),
        )

        // 2. Android Keystore encrypted token store round-trip (no plaintext on disk).
        val tokFile = File(target.cacheDir, "lt_tok_test_${UUID.randomUUID()}.enc")
        val alias = "yedu-lt-test-${UUID.randomUUID()}"
        try {
            val ksStore = AndroidKeystoreLtTokenStore(target, tokFile, alias)
            assertNull(ksStore.loadRefreshToken())
            val secretRefresh = "rt_super_secret_token_987654321"
            ksStore.saveRefreshToken(secretRefresh)
            val diskText = tokFile.readText(Charsets.UTF_8)
            assertTrue("Must be Keystore-encrypted", diskText.startsWith("enc:"))
            assertFalse("Refresh token must never appear in plaintext", diskText.contains(secretRefresh))
            assertEquals(secretRefresh, ksStore.loadRefreshToken())
            ksStore.clearRefreshToken()
            assertNull(ksStore.loadRefreshToken())
            assertFalse(tokFile.exists())
        } finally {
            tokFile.delete()
            quietly {
                java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null); deleteEntry(alias) }
            }
        }

        // 3. Single-flight parallel rotating refresh (6 concurrent threads -> exactly 1 refresh).
        var memRefresh: String? = null
        val memStore = object : LtTokenStore {
            override fun loadRefreshToken(): String? = memRefresh
            override fun saveRefreshToken(refreshToken: String) { memRefresh = refreshToken }
            override fun clearRefreshToken() { memRefresh = null }
        }
        val refreshCount = java.util.concurrent.atomic.AtomicInteger(0)
        val failInvalidGrant = java.util.concurrent.atomic.AtomicBoolean(false)
        val mockEndpoint = object : LtTokenEndpoint {
            override fun exchangeCode(code: String, codeVerifier: String): LtTokenResult =
                LtTokenResult.Ok(LtTokenResponse("acc-0", "ref-0", 3600L))
            override fun refresh(refreshToken: String): LtTokenResult {
                if (failInvalidGrant.get()) return LtTokenResult.Err(LtTokenError.InvalidGrant)
                val n = refreshCount.incrementAndGet()
                Thread.sleep(40L)
                return LtTokenResult.Ok(LtTokenResponse("acc-$n", "ref-$n", 3600L))
            }
        }
        val tokenMgr = LastingTalesTokenManager(mockEndpoint, memStore)
        assertTrue(tokenMgr.completeSignIn("code1", "ver1").isSuccess)
        assertEquals("ref-0", memRefresh)
        tokenMgr.forceExpiryForTest()

        val results = java.util.Collections.synchronizedList(mutableListOf<String>())
        val threads = List(6) {
            Thread {
                val tok = tokenMgr.getValidToken().getOrThrow().accessToken
                results.add(tok)
            }.also { it.start() }
        }
        threads.forEach { it.join() }
        assertEquals(1, refreshCount.get())
        assertEquals(6, results.size)
        assertTrue(results.all { it == "acc-1" })
        assertEquals("ref-1", memRefresh)

        // 4. API client: 401 retry-once, PATCH tri-state (no includeExtras), finish half-stars, 409/429 errors, multipart suggestion.
        val recordedRequests = mutableListOf<LtHttpRequest>()
        val responses = ArrayDeque<LtHttpResponse>()
        val mockTransport = object : LtHttpTransport {
            override fun send(request: LtHttpRequest): LtHttpResponse {
                recordedRequests.add(request)
                return responses.removeFirst()
            }
        }
        val api = LastingTalesApiClient(tokenMgr, mockTransport, "https://example.test/api/v1")

        // 4a. GET /journeys with 401 -> refresh -> retry once -> 200
        responses.addLast(LtHttpResponse(401, """{"error":{"code":"unauthorized","message":"Expired"}}"""))
        responses.addLast(
            LtHttpResponse(
                200,
                """{"journeys":[{"journeyId":"j1","mediaId":"m1","title":"诡秘之主","mediaType":"web_novel","status":"in_progress","startedOn":"2026-12-01","progress":87,"total":1394,"characterCount":4460000,"mainChapterCount":1394,"extraChapterCount":38}]}""",
            ),
        )
        val jList = (api.listJourneys() as LtResult.Ok).value
        assertEquals(1, jList.size)
        assertEquals(1394, jList.single().mainChapterCount)
        assertEquals(38, jList.single().extraChapterCount)
        assertEquals(2, refreshCount.get())
        assertEquals("Bearer acc-2", recordedRequests.last().authHeader)

        // 4b. PATCH /journeys/j1 omits Unchanged, sends null for Clear, sends int for Set, never sends includeExtras
        responses.addLast(
            LtHttpResponse(
                200,
                """{"journey":{"journeyId":"j1","mediaId":"m1","title":"诡秘之主","mediaType":"web_novel","status":"in_progress","startedOn":"2026-12-01","progress":87,"total":1400,"characterCount":null,"mainChapterCount":1400,"extraChapterCount":40}}""",
            ),
        )
        val patched = (api.patchJourney(
            "j1",
            LtPatchJourneyRequest(
                characterCount = LtPatchField.Clear,
                mainChapterCount = LtPatchField.Set(1400),
                extraChapterCount = LtPatchField.Unchanged,
            ),
        ) as LtResult.Ok).value
        assertEquals(1400, patched.mainChapterCount)
        val patchBody = String(recordedRequests.last().body, Charsets.UTF_8)
        assertTrue(patchBody.contains("\"characterCount\":null"))
        assertTrue(patchBody.contains("\"mainChapterCount\":1400"))
        assertFalse(patchBody.contains("extraChapterCount"))
        assertFalse(patchBody.contains("includeExtras"))

        // 4c. POST /journeys/j1/finish with 4.5 stars and omitted progress
        responses.addLast(LtHttpResponse(201, """{"eventId":"ev-fin-1"}"""))
        val fin = (api.finishJourney(
            "j1",
            LtFinishJourneyRequest(progress = null, comment = "Great", ratingHalfStars = 9, review = "Loved it."),
        ) as LtResult.Ok).value
        assertEquals("ev-fin-1", fin.eventId)
        val finJson = org.json.JSONObject(String(recordedRequests.last().body, Charsets.UTF_8))
        assertFalse(finJson.has("progress"))
        assertEquals(4.5, finJson.getDouble("rating"), 0.001)
        assertEquals("Great", finJson.getString("comment"))
        assertEquals("Loved it.", finJson.getString("review"))

        // 4d. 409 progress_above_total & 429 monthly_limit_reached
        responses.addLast(LtHttpResponse(409, """{"error":{"code":"progress_above_total","message":"Too high","total":1432}}"""))
        val capErr = (api.postProgress("j1", 2000, null) as LtResult.Err).error as LtApiError.Remote
        assertEquals(LtApiErrorCode.ProgressAboveTotal(1432), capErr.code)

        responses.addLast(LtHttpResponse(429, """{"error":{"code":"monthly_limit_reached","message":"Limit reached"}}"""))
        val rlErr = (api.search("tianguan", "", 1) as LtResult.Err).error as LtApiError.Remote
        assertEquals(LtApiErrorCode.MonthlyLimitReached, rlErr.code)

        // 4e. Cover compression on noisy 1400x1800 bitmap <= 256_000 bytes + multipart suggestion < 300_000 bytes
        val noisy = android.graphics.Bitmap.createBitmap(1400, 1800, android.graphics.Bitmap.Config.ARGB_8888)
        val pixels = IntArray(1400 * 1800)
        for (i in pixels.indices) {
            val h = i * 2654435761L
            pixels[i] = (0xFF shl 24) or ((h.toInt() and 0xFFFFFF))
        }
        noisy.setPixels(pixels, 0, 1400, 0, 0, 1400, 1800)
        val pngOut = java.io.ByteArrayOutputStream()
        noisy.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, pngOut)
        noisy.recycle()
        val prepared = prepareLtCover(pngOut.toByteArray()).getOrThrow()
        assertTrue("Cover must be <= 250 KB, got ${prepared.bytes.size}", prepared.bytes.size <= LtMaxCoverBytes)
        assertTrue(prepared.width in 1..LtMaxCoverSidePx && prepared.height in 1..LtMaxCoverSidePx)

        responses.addLast(LtHttpResponse(201, """{"id":"sug-1","status":"pending","imageAdded":true}"""))
        val sug = (api.suggestTitle(
            LtSuggestionRequest(
                mediaType = LtMediaType.WebNovel,
                name = "Test Novel",
                language = "zh-Hans",
                author = "Author",
                region = "CN",
                characterCount = 123456,
                mainChapterCount = 50,
                extraChapterCount = 2,
                cover = prepared,
            ),
        ) as LtResult.Ok).value
        assertEquals("sug-1", sug.id)
        assertEquals(true, sug.imageAdded)
        assertTrue(recordedRequests.last().contentType!!.startsWith("multipart/form-data; boundary="))
        assertTrue(recordedRequests.last().body.size <= LtMaxMultipartBytes)

        // 4f. invalid_grant on refresh disconnects and clears token
        failInvalidGrant.set(true)
        tokenMgr.forceExpiryForTest()
        val ended = (api.listJourneys() as LtResult.Err).error
        assertTrue(ended.isSessionEnded)
        assertNull(memRefresh)
        assertFalse(tokenMgr.isConnected())

        // 5. Chapter regex detection (3-tier + 番外 extra chapters) & store rekey/calibration.
        val toc = listOf(
            io.github.caocaochan.hanstat.readerbridge.ContentsEntry("封面", 0u, 0u, null),
            io.github.caocaochan.hanstat.readerbridge.ContentsEntry("序章", 0u, 1u, null),
            io.github.caocaochan.hanstat.readerbridge.ContentsEntry("第一章 初遇", 0u, 2u, null),
            io.github.caocaochan.hanstat.readerbridge.ContentsEntry("第二章 离别", 0u, 3u, null),
            io.github.caocaochan.hanstat.readerbridge.ContentsEntry("番外一 重逢", 0u, 4u, null),
        )
        val detected = detectLtChaptersFromToc(toc)
        assertEquals(2, detected.mainChapters)
        assertEquals(1, detected.extraChapters)
        assertEquals(2, detected.firstMainSpine)

        val syncFile = File(target.cacheDir, "lt_sync_${UUID.randomUUID()}.json")
        val cacheFile = File(target.cacheDir, "lt_cache_${UUID.randomUUID()}.json")
        try {
            val dataStore = LastingTalesDataStore(target, syncFile, cacheFile)
            val b1 = "a".repeat(64)
            val b2 = "b".repeat(64)
            val link = ltLinkFromJourney(jList.single(), chapterOffset = -1)
            assertEquals(1, link.chapterForSpine(2))
            val cal = link.calibrated(spine = 2, chapter = 5)
            assertEquals(5, cal.chapterForSpine(2))
            dataStore.saveSync(LanLastingTalesSync(links = mapOf(b1 to cal), postMode = "on_book_close", settingsUpdatedAt = 100L))
            assertTrue(dataStore.rekey(b1, b2))
            val reloaded = dataStore.loadSync()
            assertNull(reloaded.links[b1])
            assertEquals(cal.journeyId, reloaded.links[b2]?.journeyId)
            assertEquals("on_book_close", reloaded.postMode)
        } finally {
            syncFile.delete()
            cacheFile.delete()
        }
    }

    @Test
    fun lanSyncSessionSanitizationAndUtf8TitleTruncation() {
        // 280 CJK characters = 840 UTF-8 bytes; must truncate on codepoint boundary to <= 512 bytes (170 chars = 510 bytes).
        val longCjk = "天官赐福".repeat(70)
        val truncCjk = truncateUtf8Bytes(longCjk, 512)
        assertTrue(truncCjk.encodeToByteArray().size <= 512)
        assertEquals(510, truncCjk.encodeToByteArray().size)
        assertEquals(170, truncCjk.length)

        // 4-byte supplementary CJK characters (UTF-16 surrogate pairs) must never split a surrogate pair.
        val longSupp = "𠀀".repeat(200) // 800 UTF-8 bytes
        val truncSupp = truncateUtf8Bytes(longSupp, 512)
        assertEquals(512, truncSupp.encodeToByteArray().size)
        assertEquals(128, truncSupp.codePointCount(0, truncSupp.length))
        assertEquals(0, truncSupp.length % 2)

        // Truncated session passes strict readSyncSessions() validation.
        val bookId = "c".repeat(64)
        val valid = LanSyncSession(
            id = "sess-utf8-1",
            bookId = bookId,
            bookTitle = truncCjk,
            korean = false,
            dayEpoch = 20_500L,
            startedSecs = 1_796_850_000L,
            endedSecs = 1_796_850_120L,
            readSecs = 120,
            readChars = 500L,
        )
        val parsed = JSONArray().put(valid.json()).readSyncSessions()
        assertEquals(1, parsed.size)
        assertEquals(truncCjk, parsed.single().bookTitle)

        // Oversized UTF-8 title (>512 bytes) is rejected with a specific error message.
        val oversized = valid.copy(bookTitle = "天".repeat(171))
        val titleEx = runCatching { JSONArray().put(oversized.json()).readSyncSessions() }.exceptionOrNull()
        assertNotNull(titleEx)
        assertTrue(titleEx?.message?.contains("title", ignoreCase = true) == true)

        // Duplicate IDs are rejected with a specific error message.
        val dupEx = runCatching {
            JSONArray().put(valid.json()).put(valid.json()).readSyncSessions()
        }.exceptionOrNull()
        assertNotNull(dupEx)
        assertTrue(dupEx?.message?.contains("duplicate", ignoreCase = true) == true)
    }

    @Test
    fun syncTombstonesPreventResurrectionForBooksResetsSavedItemsAndColumns() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val bookA = "a".repeat(64)
        val bookB = "b".repeat(64)

        // 1. LanSyncTombstones JSON round-trip in DeviceCloudState and LanManifest/LanProposal.
        val tomb = LanSyncTombstones(
            deletedBooks = mapOf(bookA to 10_000L),
            bookResets = mapOf(bookB to 20_000L),
            statsResetAt = 15_000L,
            deletedSavedItems = mapOf(bookB to mapOf("bm-1" to 25_000L)),
            unmarkedRead = mapOf(bookA to 10_500L),
        )
        val state = DeviceCloudState(
            deviceId = "android-test",
            deviceName = "Pixel",
            updatedAt = 1_770_000_000L,
            books = mapOf(
                bookB to CloudBookState(
                    id = bookB,
                    title = "雾渡",
                    filename = "wudu.epub",
                    format = ImportFormat.EPUB,
                    bytes = 1024L,
                    hasCloudFile = true,
                    place = LanPlace(SourcePosition(2u, 10u), "1".repeat(64), null, updatedAt = 30_000L),
                    savedItems = listOf(LanSavedItem("bm-2", 1, 0, 0, null, "note", updatedAt = 30_000L)),
                    addedAt = 5_000L,
                ),
            ),
            settings = LanPortableSettings(),
            sessions = emptyList(),
            tombstones = tomb,
        )
        val parsedState = DeviceCloudState.fromJson(state.json())
        assertEquals(tomb, parsedState.tombstones)
        assertEquals(5_000L, parsedState.books[bookB]?.addedAt)
        assertEquals(30_000L, parsedState.books[bookB]?.place?.updatedAt)
        assertEquals(30_000L, parsedState.books[bookB]?.savedItems?.single()?.updatedAt)

        // 1b. Read-mark tombstones: a mark made before the unmarking (compared in whole seconds, as
        // marks travel) is dropped; a new mark is dated after it; merging is LWW.
        assertTrue(tomb.isReadUnmarked(bookA, 10_000L))
        assertTrue(tomb.isReadUnmarked(bookA, 10_999L))
        assertFalse(tomb.isReadUnmarked(bookA, 11_000L))
        assertFalse(tomb.isReadUnmarked(bookB, 0L))
        assertEquals(11_000L, tomb.readMarkAtMs(bookA, 10_200L))
        assertEquals(10_200L, tomb.readMarkAtMs(bookB, 10_200L))
        val laterUnmark = LanSyncTombstones(unmarkedRead = mapOf(bookA to 40_000L, "not-a-hash" to 1L))
        assertEquals(mapOf(bookA to 40_000L), tomb.mergedWith(laterUnmark).unmarkedRead)
        assertEquals(mapOf(bookA to 40_000L), laterUnmark.copy(unmarkedRead = mapOf(bookA to 40_000L)).mergedWith(tomb).unmarkedRead)

        // 2. Book deletion & local ignore suppression vs re-import resurrection.
        val localTomb = LocalSyncTombstones(
            synced = tomb,
            ignoredBooks = setOf("c".repeat(64)),
            bookAddedAt = mapOf(bookA to 5_000L),
        )
        assertTrue(localTomb.shouldDeleteLocalBook(bookA))
        assertTrue(localTomb.isAutoDownloadSuppressed(bookA, 9_999L))
        assertFalse(localTomb.isAutoDownloadSuppressed(bookA, 10_001L))
        assertTrue(localTomb.isAutoDownloadSuppressed("c".repeat(64), 999_999L))

        // 3. ReadingStatsStore session pruning by book reset & global stats reset.
        val dbName = "tombstone_prune_${UUID.randomUUID()}.db"
        val statsStore = ReadingStatsStore(target, dbName)
        try {
            statsStore.mergeSessions(
                listOf(
                    ReadingSessionRecord("s1", bookA, "A", false, 20_500L, 1_000L, 5_000L, 60, 200, 2),
                    ReadingSessionRecord("s2", bookA, "A", false, 20_501L, 25_000L, 30_000L, 90, 300, 3),
                    ReadingSessionRecord("s3", bookB, "B", false, 20_500L, 2_000L, 6_000L, 45, 150, 1),
                ),
            )
            assertTrue(statsStore.pruneBookSessionsBefore(bookA, 10_000L))
            assertEquals(listOf("s3", "s2"), statsStore.allSessions().map { it.id })
            assertTrue(statsStore.pruneAllSessionsBefore(15_000L))
            assertEquals(listOf("s2"), statsStore.allSessions().map { it.id })
        } finally {
            statsStore.close()
            target.deleteDatabase(dbName)
        }

        // 4. ReaderSavedItems tombstone deletion + LWW note edit merge.
        val savedKey = "tomb_test_${UUID.randomUUID()}"
        val savedFile = File(target.filesDir, "reader-saved/$savedKey.json")
        try {
            runBlocking {
                assertTrue(
                    ReaderSavedItems.mergeBookSavedItems(
                        target,
                        savedKey,
                        listOf(
                            ReaderSavedItem(ReaderPosition(0, 0), 0, null, "old note", "bm-1", updatedAt = 10_000L),
                            ReaderSavedItem(ReaderPosition(1, 0), 0, null, "first note", "bm-2", updatedAt = 10_000L),
                        ),
                    ),
                )
                // Delete bm-1 at 20_000 and edit bm-2 at 25_000.
                assertTrue(
                    ReaderSavedItems.mergeBookSavedItems(
                        target,
                        savedKey,
                        listOf(
                            ReaderSavedItem(ReaderPosition(0, 0), 0, null, "stale bm-1", "bm-1", updatedAt = 15_000L),
                            ReaderSavedItem(ReaderPosition(1, 0), 0, null, "edited note", "bm-2", updatedAt = 25_000L),
                        ),
                        deleted = mapOf("bm-1" to 20_000L),
                    ),
                )
                val items = ReaderSavedItems.readBookSavedItems(target, savedKey)
                assertEquals(1, items.size)
                assertEquals("bm-2", items.single().id)
                assertEquals("edited note", items.single().note)
            }
        } finally {
            savedFile.delete()
        }

        // 5. Custom columns sync: deleted columns & cleared cells do not resurrect.
        val canonicalKey = canonicalColumnKey("yesno", "My Flag")
        assertEquals("bool|my flag", canonicalKey)
        val syncCols = LanCustomColumnsSync(
            columns = listOf(LanCustomColumnDef("c1", "Status", "text", createdAt = 1_000L)),
            values = emptyMap(),
            updated = mapOf(bookB to mapOf("c1" to 5_000L)),
            deletedColumns = mapOf(canonicalKey to 6_000L),
        )
        assertTrue(syncCols.any)
        val roundTrippedSettings = JSONObject()
            .put("custom_columns", syncCols.json())
            .readPortableSettings()
        assertEquals(6_000L, roundTrippedSettings.customColumns?.deletedColumns?.get(canonicalKey))
        assertEquals(5_000L, roundTrippedSettings.customColumns?.updated?.get(bookB)?.get("c1"))
    }

    @Test
    fun ankiAddNoteMovesCardsByOrdinalAndResolvesDestination() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val ankiPrefsName = "anki_ipc_test_${UUID.randomUUID()}"
        val tempRoot = Files.createTempDirectory("yedu-anki-ipc-").toFile()
        val isolated = object : ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
            override fun getSharedPreferences(name: String?, mode: Int) =
                baseContext.getSharedPreferences(ankiPrefsName, mode)
        }
        try {
            val insertedNotes = mutableListOf<Triple<Long, String, String>>()
            val cardDecks = mutableMapOf<Int, Long>()
            val updatedUris = mutableListOf<String>()
            val noteQueries = mutableListOf<String?>()
            val fakeGateway = object : AnkiContentGateway {
                override fun query(
                    uri: Uri,
                    projection: Array<String>?,
                    selection: String?,
                ): Cursor? {
                    val segs = uri.pathSegments
                    if (segs.size == 1 && segs[0] == "notes") {
                        noteQueries.add(selection)
                        val cursor = MatrixCursor(arrayOf("mid", "flds", "sfld"))
                        for ((mid, flds, _) in insertedNotes) {
                            val first = flds.substringBefore('\u001f')
                            if (selection == null || selection.contains("\"$first\"")) {
                                cursor.addRow(arrayOf<Any>(mid, flds, first))
                            }
                        }
                        return cursor
                    }
                    if (segs.size == 3 && segs[0] == "notes" && segs[2] == "cards") {
                        val cursor = MatrixCursor(arrayOf("ord", "deck_id"))
                        cardDecks.entries.sortedBy { it.key }.forEach { (ord, deckId) ->
                            cursor.addRow(arrayOf<Any>(ord, deckId))
                        }
                        return cursor
                    }
                    return null
                }

                override fun insert(uri: Uri, values: ContentValues): Uri {
                    assertEquals("notes", uri.lastPathSegment)
                    val mid = values.getAsLong("mid")!!
                    val flds = values.getAsString("flds")!!
                    val tags = values.getAsString("tags")!!
                    val splitFields = flds.split('\u001f')
                    assertEquals("AnkiDroid rejects mismatched field count", 3, splitFields.size)
                    insertedNotes.add(Triple(mid, flds, tags))
                    cardDecks.clear()
                    cardDecks[0] = 1L
                    cardDecks[1] = 1L
                    return Uri.withAppendedPath(uri, "9001")
                }

                override fun update(uri: Uri, values: ContentValues): Int {
                    val segs = uri.pathSegments
                    // Enforce real AnkiDroid CardContentProvider behavior: /notes/<id>/cards throws!
                    if (segs.size == 3 && segs[0] == "notes" && segs[2] == "cards") {
                        throw UnsupportedOperationException("Not yet implemented")
                    }
                    if (segs.size == 4 && segs[0] == "notes" && segs[2] == "cards") {
                        val ord = segs[3].toInt()
                        val deckId = values.getAsLong("deck_id")!!
                        cardDecks[ord] = deckId
                        updatedUris.add(uri.toString())
                        return 1
                    }
                    throw IllegalArgumentException("Unexpected URI: $uri")
                }
            }

            val store = AnkiDroidStore(isolated, gateway = fakeGateway, connectionOverride = { AnkiConnectionState.Ready })

            val model = AnkiModelInfo(100L, "Lapis", listOf("Expression", "Reading", "Meaning"))
            val profile = AnkiCardProfile(
                deckId = 42L,
                deckName = "Chinese::Mining",
                modelId = 100L,
                modelName = "Lapis",
                fields = listOf("Expression" to "{expression}", "Reading" to "{reading}", "Meaning" to "{main-definition}"),
                tags = "yedu mining",
            )
            // Include a stray U+001F in the meaning to ensure sanitization preserves the 3-field count.
            val firstRes = store.addNoteFields(profile, model, listOf("渡口", "dùkǒu", "ferry\u001fcrossing"))
            assertEquals(AnkiAddResult.Added(9001), firstRes)
            assertEquals(1, insertedNotes.size)
            assertEquals("yedu mining", insertedNotes.single().third)
            assertEquals(42L, cardDecks[0])
            assertEquals(42L, cardDecks[1])
            assertEquals(
                listOf(
                    "content://com.ichi2.anki.flashcards/notes/9001/cards/0",
                    "content://com.ichi2.anki.flashcards/notes/9001/cards/1",
                ),
                updatedUris,
            )

            // Duplicate check should prevent inserting the same headword a second time (deck-scoped by default).
            val dupRes = store.addNoteFields(profile, model, listOf("渡口", "dùkǒu", "ferry crossing"))
            assertEquals(AnkiAddResult.Duplicate, dupRes)
            assertEquals(1, insertedNotes.size)
            assertEquals("deck:\"Chinese::Mining\" \"渡口\"", noteQueries.last())

            // Collection scope omits the deck: prefix.
            val collProfile = profile.copy(duplicateScope = AnkiDuplicateScope.Collection)
            assertTrue(store.hasDuplicateForProfile("渡口", collProfile))
            assertEquals("\"渡口\"", noteQueries.last())

            // forceDuplicate and allowDuplicates both allow creating a duplicate note.
            val forcedRes = store.addNoteFields(profile, model, listOf("渡口", "dùkǒu", "ferry crossing"), forceDuplicate = true)
            assertTrue(forcedRes is AnkiAddResult.Added)
            assertEquals(2, insertedNotes.size)

            val allowDupProfile = profile.copy(allowDuplicates = true)
            val allowedRes = store.addNoteFields(allowDupProfile, model, listOf("渡口", "dùkǒu", "another sentence"))
            assertTrue(allowedRes is AnkiAddResult.Added)
            assertEquals(3, insertedNotes.size)

            // Config persistence round-trips duplicateScope and allowDuplicates.
            store.saveConfig(
                AnkiDroidConfig(
                    chinese = collProfile.copy(allowDuplicates = true),
                    japanese = profile.copy(duplicateScope = AnkiDuplicateScope.Deck, allowDuplicates = false),
                ),
            )
            val reloaded = store.loadConfig()
            assertEquals(AnkiDuplicateScope.Collection, reloaded.chinese.duplicateScope)
            assertTrue(reloaded.chinese.allowDuplicates)
            assertEquals(AnkiDuplicateScope.Deck, reloaded.japanese.duplicateScope)
            assertFalse(reloaded.japanese.allowDuplicates)

            // Destination resolution & ready() check (including default-template empty fields).
            val deckZh = AnkiDeckInfo(42L, "Chinese::Mining")
            val deckKo = AnkiDeckInfo(77L, "Korean")
            val modelKo = AnkiModelInfo(200L, "KoNote", listOf("Word", "Meaning"))
            val readyState = AnkiDroidState(
                connection = AnkiConnectionState.Ready,
                decks = listOf(deckZh, deckKo),
                models = listOf(model, modelKo),
                config = AnkiDroidConfig(
                    chinese = AnkiCardProfile(deckId = 42L, deckName = "Chinese::Mining", modelId = 100L, modelName = "Lapis"),
                    korean = AnkiCardProfile(),
                ),
            )
            assertTrue(readyState.config.chinese.ready())
            assertFalse(readyState.config.korean.ready())
            val zhDest = readyState.resolveCardDestination(BookLanguage.Simplified)
            assertNotNull(zhDest)
            assertEquals(42L, zhDest!!.deck.id)
            assertEquals(100L, zhDest.model.id)
            assertNull(readyState.resolveCardDestination(BookLanguage.Korean))

            val disconnected = readyState.copy(connection = AnkiConnectionState.PermissionNeeded)
            assertNull(disconnected.resolveCardDestination(BookLanguage.Simplified))
        } finally {
            baseContext.deleteSharedPreferences(ankiPrefsName)
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun readingTimerEngineOptionAIdleTrimDefaultsAndSplitSessionDelete() {
        // Default idle timeout is 10 minutes across local settings and LAN sync protocol.
        assertEquals(10, ReadingTrackerSettings().idleMinutes)
        assertEquals(10, LanTrackerSettings().idleMinutes)

        // Option A: active 120s with periodic interactions (e.g. page turns / word lookups),
        // then 10m idle -> trims ONLY the 600 idle seconds, keeping all 120s of earlier reading.
        var nowMs = 1_000_000L
        val engine = ReadingTimerEngine(initialSeconds = 0, nowMs = nowMs)
        for (sec in 1..120) {
            nowMs += 1_000L
            val r = engine.tick(nowMs, idleMinutes = 10)
            assertFalse(r.idlePaused)
            if (sec % 30 == 0) engine.noteInteraction(nowMs)
        }
        assertEquals(120, engine.seconds)

        var trimmed = false
        for (sec in 1..600) {
            nowMs += 1_000L
            val r = engine.tick(nowMs, idleMinutes = 10)
            if (r.trimmedNow) trimmed = true
        }
        assertTrue("Expected idle trim at 10 minutes", trimmed)
        assertTrue(engine.idlePaused)
        assertEquals(120, engine.seconds)

        // Resume, read 25s, then simulate a 15-minute Doze/sleep jump without ticks:
        // must rewind ONLY the 25s actually ticked since interaction, never 900s of wall clock.
        engine.noteInteraction(nowMs)
        for (sec in 1..25) {
            nowMs += 1_000L
            engine.tick(nowMs, idleMinutes = 10)
        }
        assertEquals(145, engine.seconds)
        nowMs += 900_000L
        val afterSleep = engine.tick(nowMs, idleMinutes = 10)
        assertTrue(afterSleep.trimmedNow)
        assertTrue(afterSleep.idlePaused)
        assertEquals(925_000L, afterSleep.idleElapsedMs)
        assertEquals(120, engine.seconds)

        // Boox e-ink CPU suspend while RESUMED: 5s of normal ticks, then 25s CPU sleep while
        // reading a page, then page turn via noteInteractionWhileRunning -> full 30s credited.
        engine.noteInteraction(nowMs)
        for (sec in 1..5) {
            nowMs += 1_000L
            engine.tick(nowMs, idleMinutes = 10)
        }
        nowMs += 25_000L
        val pageTurn = engine.noteInteractionWhileRunning(nowMs, idleMinutes = 10)
        assertFalse(pageTurn.idlePaused)
        assertFalse(pageTurn.trimmedNow)
        assertEquals(150, pageTurn.seconds)
        assertEquals(150, engine.seconds)

        // If CPU sleeps past idleMinutes without ticking and user wakes with a tap,
        // noteInteractionWhileRunning trims pre-sleep idle ticks and reports idleElapsedMs.
        for (sec in 1..5) {
            nowMs += 1_000L
            engine.tick(nowMs, idleMinutes = 10)
        }
        nowMs += 900_000L
        val wake = engine.noteInteractionWhileRunning(nowMs, idleMinutes = 10)
        assertTrue(wake.trimmedNow)
        assertTrue(wake.idlePaused)
        assertEquals(5_000L, wake.trimmedMs)
        assertEquals(905_000L, wake.idleElapsedMs)
        assertEquals(150, wake.seconds)
        assertFalse(engine.idlePaused)

        // idleMinutes = 0 disables idle pause and preserves throttled foreground reading time.
        val noIdleEngine = ReadingTimerEngine(initialSeconds = 0, nowMs = nowMs)
        nowMs += 20 * 60_000L
        val noIdleTick = noIdleEngine.tick(nowMs, idleMinutes = 0)
        assertFalse(noIdleTick.idlePaused)
        assertFalse(noIdleTick.trimmedNow)
        assertEquals(20 * 60, noIdleTick.seconds)

        // deleteSession removes both the primary row and any day-boundary-split `_d*` slices.
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val dbName = "reading_timer_test_${UUID.randomUUID().toString().take(8)}.db"
        val store = ReadingStatsStore(ctx, dbName)
        try {
            val zone = java.time.ZoneId.of("UTC")
            val startMs = java.time.ZonedDateTime.of(2026, 12, 11, 3, 50, 0, 0, zone).toInstant().toEpochMilli()
            val endMs = java.time.ZonedDateTime.of(2026, 12, 11, 4, 10, 0, 0, zone).toInstant().toEpochMilli()
            val parts = store.upsertSessionSplit(
                ReadingSessionRecord(
                    id = "split-sess-1",
                    bookId = "b".repeat(64),
                    bookTitle = "Split Test",
                    korean = false,
                    dayEpoch = localReadingDayEpoch(4, startMs, zone),
                    startedMs = startMs,
                    endedMs = endMs,
                    seconds = 1200,
                    chars = 2400,
                    pageTurns = 10,
                ),
                dayStartHour = 4,
                zone = zone,
            )
            assertEquals(2, parts.size)
            assertEquals(2, store.allSessions().size)
            store.deleteSession("split-sess-1")
            assertEquals(0, store.allSessions().size)
        } finally {
            store.close()
            ctx.deleteDatabase(dbName)
        }
    }

    @Test
    fun japaneseParitySudachiFuriganaLemmaHighlightsAndMemory() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val spec = io.github.caocaochan.hanstat.readerbridge.sudachiModelSpec()
        assertEquals("system_core.dic", spec.dicName)
        assertEquals(76_937_904uL, spec.zipSize)
        assertEquals(202_236_003uL, spec.dicSize)

        // 1. JLPT curriculum metadata & Jiten frequency band badges.
        val jlpt = curriculumLevelMetas(CurriculumKind.JLPT)
        assertEquals(5, jlpt.size)
        assertEquals("N5", jlpt.first().label)
        assertEquals("N1", jlpt.last().label)
        assertEquals(
            listOf("JLPT N5"),
            io.github.caocaochan.hanstat.readerbridge.wordLevelBadgesForLang("出来る", "ja"),
        )
        assertEquals(
            listOf("≈ N4"),
            io.github.caocaochan.hanstat.readerbridge.wordLevelBadgesForLang("しまう", "ja"),
        )
        assertEquals(
            "食[た]べる",
            io.github.caocaochan.hanstat.readerbridge.japaneseFormatAnkiFurigana("食べる", "タベル"),
        )

        // 2. Japanese EPUB detection (`info.lang == "ja"`), ruby preservation, and JLREQ typeset flag.
        val jaEpub = File(ctx.cacheDir, "ja_parity_test.epub")
        try {
            val entries = mapOf(
                "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
                "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
                  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>羅生門テスト</dc:title><dc:language>ja</dc:language></metadata>
                  <manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest>
                  <spine page-progression-direction="rtl"><itemref idref="c1"/></spine></package>""",
                "ch1.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><body>
                  <p>田中は<ruby>林檎<rt>りんご</rt></ruby>を食べていた。</p>
                  <p>昨日も図書館で古い本を読んだ。</p></body></html>""",
            )
            ZipOutputStream(jaEpub.outputStream()).use { zip ->
                entries.forEach { (name, content) ->
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(content.toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                }
            }
            ReaderBook.open(jaEpub.path, TextEncoding.AUTO, TextLanguage.AUTO).use { rb ->
                val info = rb.info()
                assertEquals("ja", info.lang)
                val ch = rb.chapter(0u)
                assertTrue(ch.text.contains("林檎"))
                assertEquals(1, ch.ruby.size)
                assertEquals("りんご", ch.ruby[0].reading)
            }

            // 3. When `system_core.dic` is staged in cacheDir, load Sudachi on arm64,
            //    verify highlights, furigana, lemma search, and measure VmRSS resident memory.
            val stagedDic = File(ctx.cacheDir, "sudachi_test.dic")
            if (stagedDic.isFile) {
                fun readVmRssKb(): Long {
                    val status = File("/proc/self/status").readText()
                    return Regex("""VmRSS:\s+(\d+)\s+kB""").find(status)?.groupValues?.get(1)?.toLong() ?: -1L
                }
                val rssBeforeKb = readVmRssKb()
                val t0 = System.nanoTime()
                io.github.caocaochan.hanstat.readerbridge.loadSudachiModel(stagedDic.path)
                val loadMs = (System.nanoTime() - t0) / 1_000_000.0
                assertTrue(io.github.caocaochan.hanstat.readerbridge.sudachiModelLoaded())

                val sample = "田中は林檎を食べていた。図書館で古い本を読んだ。"
                // Furigana: book ruby covers 林檎 (3..5), 食べる is known -> 田中 & 図書館 & 古 & 本 & 読 get furigana.
                val furi = io.github.caocaochan.hanstat.readerbridge.japaneseGenerateFuriganaUtf16(
                    text = sample,
                    knownWords = listOf("食べる"),
                    mode = "Unknown",
                    bookRubyStarts = listOf(3u),
                    bookRubyEnds = listOf(5u),
                )
                assertTrue("Expected generated furigana spans, got $furi", furi.isNotEmpty())
                assertTrue("Book ruby on 林檎 must win", furi.none { it.start < 5u && it.end > 3u })
                assertTrue("Known verb 食べる must be skipped", furi.none { sample.substring(it.start.toInt(), it.end.toInt()) == "食" })
                assertTrue("Name 田中 must get furigana until known", furi.any { sample.substring(it.start.toInt(), it.end.toInt()) == "田中" && it.reading == "たなか" })

                // Lemma search: searching 食べる finds 食べていた.
                val lemmaHits = io.github.caocaochan.hanstat.readerbridge.japaneseSearchLemmaUtf16(sample, "食べる")
                assertEquals(1, lemmaHits.size)
                assertEquals("食べていた", sample.substring(lemmaHits[0].start.toInt(), lemmaHits[0].end.toInt()))

                // Highlights: unknown 食べる highlights 食べていた; 田中 (proper name) skipped.
                val hl = io.github.caocaochan.hanstat.readerbridge.japaneseHighlightChapterUtf16(
                    text = sample,
                    knownWords = listOf("林檎", "図書館", "古い", "本", "読む"),
                    forcedNames = emptyList(),
                    mode = 1u,
                )
                val hlWords = hl.map { sample.substring(it.start.toInt(), it.end.toInt()) }
                assertEquals(listOf("食べていた"), hlWords)

                // Run a larger chunk through Sudachi to touch mapped pages and read resident memory.
                val bigPara = sample.repeat(200)
                io.github.caocaochan.hanstat.readerbridge.japaneseGenerateFuriganaUtf16(
                    bigPara, emptyList(), "All", emptyList(), emptyList(),
                )
                val rssAfterKb = readVmRssKb()
                android.util.Log.i(
                    "YeduJaBench",
                    "Sudachi Pixel arm64: load=${"%.1f".format(loadMs)}ms VmRSS_before=${rssBeforeKb / 1024}MB VmRSS_after=${rssAfterKb / 1024}MB delta=${(rssAfterKb - rssBeforeKb) / 1024}MB",
                )
                io.github.caocaochan.hanstat.readerbridge.unloadSudachiModel()
            }
        } finally {
            jaEpub.delete()
        }
    }

    @Test
    fun illustrationOnlyChapterPreservesVerticalDirection() {
        val bitmap = android.graphics.Bitmap.createBitmap(600, 900, android.graphics.Bitmap.Config.ARGB_8888)
        try {
            val chapter = ReaderChapter("表紙", emptyList(), source = ImportedChapter(emptyList(), "", null))
            val verticalLaidOut = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Japanese,
                chapter = chapter,
                fullPageBitmap = bitmap,
                widthPx = 1080,
                heightPx = 2200,
                density = 3f,
                fontScale = 1f,
                layout = ReaderLayout(vertical = true),
            )
            assertTrue("Illustration-only chapter in vertical mode must keep vertical=true for RTL page turns", verticalLaidOut.vertical)
            assertEquals(1, verticalLaidOut.pages.size)
            assertEquals(1, verticalLaidOut.pages.first().images.size)

            val horizontalLaidOut = NativeReaderLayoutEngine.layout(
                language = BookLanguage.Japanese,
                chapter = chapter,
                fullPageBitmap = bitmap,
                widthPx = 1080,
                heightPx = 2200,
                density = 3f,
                fontScale = 1f,
                layout = ReaderLayout(vertical = false),
            )
            assertFalse("Illustration-only chapter in horizontal mode must keep vertical=false", horizontalLaidOut.vertical)
        } finally {
            bitmap.recycle()
        }
    }

    @Test
    fun sixLanguageVocabStatsLanAnkiAndHighlights() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val tempRoot = File(baseContext.cacheDir, "sixlang_test_$suffix").apply { mkdirs() }
        val isolated = object : ContextWrapper(baseContext) {
            override fun getFilesDir(): File = tempRoot
        }
        val dbName = "sixlang_stats_$suffix.db"
        try {
            // 1. VocabularyStore 6-language isolation (ja/en/de/fr stay isolated from zh and T2S fold).
            val vocabStore = VocabularyStore(isolated)
            vocabStore.setWordKnown("reading", "en", true)
            vocabStore.setWordKnown("lesen", "de", true)
            vocabStore.setWordKnown("lire", "fr", true)
            vocabStore.setWordKnown("読む", "ja", true)
            vocabStore.addNames(listOf("Sherlock"), "en")
            val v = vocabStore.load()
            assertTrue("reading" in v.markedKnown("en"))
            assertFalse("reading" in v.markedKnown("zh"))
            assertTrue("lesen" in v.markedKnown("de"))
            assertTrue("lire" in v.markedKnown("fr"))
            assertTrue("読む" in v.markedKnown("ja"))
            assertTrue("Sherlock" in v.names("en"))
            assertFalse("Sherlock" in v.names("zh"))

            val matcher = VocabMatcher(v.toSnapshotInput(AnkiCardSnapshot()))
            assertTrue(matcher.isKnown("reading", "en"))
            assertFalse(matcher.isKnown("reading", "de"))
            assertTrue(matcher.isKnown("lesen", "de"))
            assertTrue(matcher.isKnown("lire", "fr"))
            assertTrue(matcher.isKnown("読む", "ja"))
            val enText = "Sherlock likes reading books."
            val enUnknown = matcher.highlightChapter(enText, "en", 1u)
                .map { enText.substring(it.start.toInt(), it.end.toInt()).lowercase() }
            assertFalse("known English word should not be unknown", "reading" in enUnknown)
            assertFalse("saved English name should not be unknown", "sherlock" in enUnknown)
            assertTrue("unknown English word should be highlighted", "books" in enUnknown)

            // 2. ReadingStatsStore 6-language sessions, lookups, and merge preservation.
            val stats = ReadingStatsStore(baseContext, dbName)
            try {
                val today = 20_800L
                stats.mergeSessions(
                    listOf(
                        ReadingSessionRecord("s-en", "b-en", "Dune", false, today, 1000L, 2000L, 120, 400, 4, lang = "en"),
                        ReadingSessionRecord("s-de", "b-de", "Faust", false, today, 3000L, 4000L, 120, 300, 3, lang = "de"),
                        ReadingSessionRecord("s-fr", "b-fr", "Germinal", false, today, 5000L, 6000L, 120, 350, 3, lang = "fr"),
                        ReadingSessionRecord("s-ja", "b-ja", "羅生門", false, today, 7000L, 8000L, 120, 500, 5, lang = "ja"),
                    ),
                )
                assertEquals(400, stats.dailyTotalsForLang("en", today - 1, today)[today]?.chars)
                assertEquals(300, stats.dailyTotalsForLang("de", today - 1, today)[today]?.chars)
                assertEquals(350, stats.dailyTotalsForLang("fr", today - 1, today)[today]?.chars)
                assertEquals(500, stats.dailyTotalsForLang("ja", today - 1, today)[today]?.chars)
                assertTrue(stats.dailyTotalsForLang("zh", today - 1, today).isEmpty())

                stats.mergeLookups(
                    listOf(
                        LanLookup("ephemeral", false, 3, 100L, 200L, "b-en", lang = "en"),
                        LanLookup("fernweh", false, 2, 100L, 200L, "b-de", lang = "de"),
                    ),
                )
                assertEquals(listOf("ephemeral"), stats.lookups("en").map { it.word })
                assertEquals(listOf("fernweh"), stats.lookups("de").map { it.word })
                assertTrue(stats.lookups("zh").isEmpty())
            } finally {
                stats.close()
                baseContext.deleteDatabase(dbName)
            }

            // 3. LanProtocol ImportOptions for EN/DE/FR and LanVocabularyConfig.langs round-trip.
            assertEquals(ImportLanguage.English, JSONObject("""{"language":"english","encoding":"auto"}""").readOptions().language)
            assertEquals(ImportLanguage.German, JSONObject("""{"language":"german","encoding":"auto"}""").readOptions().language)
            assertEquals(ImportLanguage.French, JSONObject("""{"language":"french","encoding":"auto"}""").readOptions().language)
            val lanVocab = LanVocabularyConfig(
                langs = mapOf(
                    "ja" to LanVocabLangSync(levels = listOf(5, 4), marked = listOf("読む")),
                    "en" to LanVocabLangSync(levels = listOf(1, 2), marked = listOf("reading"), names = listOf("Sherlock")),
                ),
            )
            val parsedVocab = JSONObject()
                .put("offers", JSONArray())
                .put("settings", LanPortableSettings(vocabulary = lanVocab).json())
                .manifest().settings.vocabulary!!
            assertEquals(lanVocab.langs, parsedVocab.langs)

            // 4. Chapter word/char counting & English sentence cloze extraction.
            val enChapter = ReaderChapter("Ch 1", listOf("Hello bright world. Second sentence here."))
            assertEquals(3, countChapterCharsInRange(enChapter, 0, "Hello bright world.".length, BookLanguage.English))
            val enCloze = extractSentenceCloze("First sentence. Hello bright world! Next one.", 22, 6, "bright", BookLanguage.English)
            assertEquals("Hello ", enCloze.prefix)
            assertEquals("bright", enCloze.body)
            assertEquals(" world!", enCloze.suffix)

            // 5. AnkiCardContext with EN/DE/FR/JA profiles & script resolution.
            val deDeck = AnkiDeckInfo(33L, "German")
            val deModel = AnkiModelInfo(333L, "DeNote", listOf("Word", "Sentence"))
            val state = AnkiDroidState(
                connection = AnkiConnectionState.Ready,
                decks = listOf(deDeck),
                models = listOf(deModel),
                config = AnkiDroidConfig(german = AnkiCardProfile(33L, "German", 333L, "DeNote")),
            )
            assertEquals(33L, state.resolveCardDestination(BookLanguage.German)?.deck?.id)
            assertNull(state.resolveCardDestination(BookLanguage.French))
            val jaScripts = io.github.caocaochan.hanstat.readerbridge.ankiResolveScripts("読む", emptyList(), "ja")
            assertEquals("読む", jaScripts.simplified)
            assertEquals("読む", jaScripts.traditional)
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun readingStatsStoreMigrationFromV4BackfillsLookupsAndSessions() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val suffix = UUID.randomUUID().toString().replace("-", "").take(10)
        val dbName = "v4_migration_$suffix.db"
        val freshName = "v4_migration_fresh_$suffix.db"
        val day = 20_810L
        try {
            // Create a legacy v4 database: `sessions` has `lang = ''` and `lookups` has no `lang` column.
            val legacyDbFile = baseContext.getDatabasePath(dbName)
            legacyDbFile.parentFile?.mkdirs()
            val raw = android.database.sqlite.SQLiteDatabase.openOrCreateDatabase(legacyDbFile, null)
            try {
                raw.execSQL(
                    """
                    CREATE TABLE sessions (
                        id TEXT PRIMARY KEY NOT NULL,
                        book_id TEXT NOT NULL,
                        book_title TEXT NOT NULL,
                        korean INTEGER NOT NULL,
                        day_epoch INTEGER NOT NULL,
                        started_ms INTEGER NOT NULL,
                        ended_ms INTEGER NOT NULL,
                        seconds INTEGER NOT NULL,
                        chars INTEGER NOT NULL,
                        page_turns INTEGER NOT NULL,
                        listen_secs INTEGER NOT NULL DEFAULT 0,
                        listen_chars INTEGER NOT NULL DEFAULT 0,
                        audio_secs REAL NOT NULL DEFAULT 0.0,
                        audio_chars INTEGER NOT NULL DEFAULT 0,
                        lang TEXT NOT NULL DEFAULT ''
                    )
                    """.trimIndent(),
                )
                raw.execSQL(
                    """
                    CREATE TABLE lookups (
                        key TEXT PRIMARY KEY NOT NULL,
                        word TEXT NOT NULL,
                        book TEXT NOT NULL,
                        korean INTEGER NOT NULL,
                        count INTEGER NOT NULL,
                        first_s INTEGER NOT NULL,
                        last_s INTEGER NOT NULL
                    )
                    """.trimIndent(),
                )
                raw.execSQL(
                    "INSERT INTO sessions VALUES ('s-zh','b-zh','三体',0,$day,1000,2000,120,600,6,0,0,0.0,0,'')",
                )
                raw.execSQL(
                    "INSERT INTO sessions VALUES ('s-ko','b-ko','터널',1,$day,3000,4000,120,450,5,0,0,0.0,0,'')",
                )
                raw.execSQL(
                    "INSERT INTO lookups VALUES ('书','书','b-zh',0,3,100,200)",
                )
                raw.execSQL(
                    "INSERT INTO lookups VALUES ('ko:책','책','b-ko',1,2,100,200)",
                )
                raw.version = 4
            } finally {
                raw.close()
            }

            // Opening ReadingStatsStore upgrades it to what a new install has.
            fun columns(db: android.database.sqlite.SQLiteDatabase, table: String) =
                db.rawQuery("PRAGMA table_info($table)", null).use { c ->
                    val idx = c.getColumnIndexOrThrow("name")
                    buildSet { while (c.moveToNext()) add(c.getString(idx)) }
                }
            val store = ReadingStatsStore(baseContext, dbName)
            try {
                val db = store.readableDatabase
                val fresh = ReadingStatsStore(baseContext, freshName)
                try {
                    val new = fresh.readableDatabase
                    assertEquals(new.version, db.version)
                    for (table in listOf("sessions", "lookups", "lookup_removed")) {
                        assertTrue(table, columns(new, table).isNotEmpty())
                        assertEquals(table, columns(new, table), columns(db, table))
                    }
                } finally {
                    fresh.close()
                }
                assertTrue("lookups must have lang column", "lang" in columns(db, "lookups"))

                // Verify idx_sessions_lang_day index exists.
                val hasIdx = db.rawQuery(
                    "SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_sessions_lang_day'",
                    null,
                ).use { it.moveToFirst() }
                assertTrue("idx_sessions_lang_day index must exist", hasIdx)

                // Verify sessions and lookups query cleanly via per-language APIs.
                assertEquals(600, store.dailyTotalsForLang("zh", day - 1, day)[day]?.chars)
                assertEquals(450, store.dailyTotalsForLang("ko", day - 1, day)[day]?.chars)
                assertEquals(listOf("书"), store.lookups("zh").map { it.word })
                assertEquals(listOf("책"), store.lookups("ko").map { it.word })
                assertTrue(store.lookups("en").isEmpty())
            } finally {
                store.close()
            }
        } finally {
            baseContext.deleteDatabase(dbName)
            baseContext.deleteDatabase(freshName)
        }
    }

    @Test
    fun deviceTtsEngineSelectionAndDiscovery() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        val prefsName = "tts_engine_test_${UUID.randomUUID()}"
        try {
            val store = BookAudioStore(baseContext, prefsName)
            assertEquals("", store.loadConfig().systemTtsEngine)

            store.saveConfig(ReadAloudConfig(systemTtsEngine = "  com.k2fsa.sherpa.onnx.tts.engine  "))
            assertEquals("com.k2fsa.sherpa.onnx.tts.engine", store.loadConfig().systemTtsEngine)

            store.saveConfig(ReadAloudConfig(systemTtsEngine = ""))
            assertEquals("", store.loadConfig().systemTtsEngine)

            // Verify Android 11+ <queries> TTS_SERVICE visibility on device.
            val installed = queryInstalledTtsEngines(baseContext)
            assertTrue("Expected at least one installed Android TTS engine via TTS_SERVICE query", installed.isNotEmpty())
            assertTrue("Every discovered engine must have a non-blank package and label", installed.all { it.packageName.isNotBlank() && it.label.isNotBlank() })

            // Verify dropdown item formatting: default label, duplicate disambiguation, missing selected app.
            val sampleEngines = listOf(
                SystemTtsEngineInfo("com.example.tts.one", "SherpaTTS"),
                SystemTtsEngineInfo("com.example.tts.two", "SherpaTTS"),
                SystemTtsEngineInfo("com.google.android.tts", "Speech Recognition and Synthesis from Google"),
            )
            val items = buildTtsEngineDropdownItems(
                installed = sampleEngines,
                systemDefaultPkg = "com.example.tts.one",
                selectedPkg = "com.example.removed.tts",
            )
            assertEquals("" to "System default (SherpaTTS)", items[0])
            assertEquals("com.example.tts.one" to "SherpaTTS (com.example.tts.one)", items[1])
            assertEquals("com.example.tts.two" to "SherpaTTS (com.example.tts.two)", items[2])
            assertEquals("com.google.android.tts" to "Speech Recognition and Synthesis from Google", items[3])
            assertEquals("com.example.removed.tts" to "com.example.removed.tts (not installed)", items[4])

            val fallbackDefault = buildTtsEngineDropdownItems(
                installed = sampleEngines,
                systemDefaultPkg = "",
                selectedPkg = "",
            )
            assertEquals("" to "System default", fallbackDefault[0])
            assertEquals(4, fallbackDefault.size)

            // Verify compact mini-bar source labels.
            assertEquals("TTS · Google", compactTtsEngineSourceLabel("com.google.android.tts", "Speech Recognition and Synthesis from Google"))
            assertEquals("TTS · Samsung", compactTtsEngineSourceLabel("com.samsung.SMT", "Samsung text-to-speech engine"))
            assertEquals("TTS · SherpaTTS", compactTtsEngineSourceLabel("com.k2fsa.sherpa.onnx.tts.engine", "SherpaTTS"))
            assertEquals("Device TTS", compactTtsEngineSourceLabel("", ""))
            assertEquals("TTS · Very Long Offline…", compactTtsEngineSourceLabel("com.example.long", "Very Long Offline Neural Engine"))
        } finally {
            baseContext.deleteSharedPreferences(prefsName)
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

    @Test
    fun gongzicpParseDecryptStoreAndEpubRoundTrip() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        assertEquals("273600", io.github.caocaochan.hanstat.gongzicp.parseGongzicpNovelId("https://www.gongzicp.com/novel-273600.html"))
        assertEquals("273600", io.github.caocaochan.hanstat.gongzicp.parseGongzicpNovelId("CP273600"))
        assertNull(io.github.caocaochan.hanstat.gongzicp.parseGongzicpNovelId("https://example.com/"))

        val cap = io.github.caocaochan.hanstat.readerbridge.gongzicpParseChapterInfo(
            """{"code":200,"data":{"check":2,"chapterInfo":{"isSub":1,"chapterPrice":0,"lock":0,"status":1,"content":"K0+6A7kw8NJQDwGfBBGjKg=="}}}""",
        )
        assertEquals("captcha", cap.kind)
        assertEquals(2u, cap.check)

        val unbought = io.github.caocaochan.hanstat.readerbridge.gongzicpParseChapterInfo(
            """{"code":200,"data":{"check":1,"chapterInfo":{"isSub":0,"chapterPrice":11,"lock":0,"status":1,"content":""}}}""",
        )
        assertEquals("unbought", unbought.kind)

        val ch = io.github.caocaochan.hanstat.gongzicp.GongzicpChapterInfo(
            cid = 1896248L,
            order = 1,
            ordinal = 1,
            name = "丑闻",
            volume = "正文",
            words = 3674,
            vip = false,
            owned = true,
            available = true,
            appOnly = false,
            price = 0,
        )
        assertEquals("第一章　丑闻", io.github.caocaochan.hanstat.gongzicp.GongzicpEpub.headingLabel(ch))

        val novel = io.github.caocaochan.hanstat.gongzicp.GongzicpNovel(
            id = "273600",
            title = "有名",
            author = "木更木更",
            coverUrl = null,
            tagline = "无实。",
            intro = listOf("文案第一行"),
            tags = listOf("纯爱", "甜宠"),
            status = "完结",
            pageViewStatus = true,
            chapters = listOf(ch),
        )
        val dir = Files.createTempDirectory(baseContext.cacheDir.toPath(), "gongzicp-epub").toFile()
        try {
            val out1 = File(dir, "a.epub")
            val out2 = File(dir, "b.epub")
            val epubCh = io.github.caocaochan.hanstat.gongzicp.GongzicpEpubChapter(
                info = ch,
                paragraphs = listOf("第一段。", "", "第二段。"),
                note = listOf("作者后记。"),
            )
            val r1 = io.github.caocaochan.hanstat.gongzicp.GongzicpEpub.write(out1, novel, null, listOf(epubCh), 1_700_000_000_000L)
            val r2 = io.github.caocaochan.hanstat.gongzicp.GongzicpEpub.write(out2, novel, null, listOf(epubCh), 1_700_000_000_000L)
            assertEquals(listOf("titlepage", "intro", "ch_1896248"), r1.spine)
            assertEquals(r1.spine, r2.spine)
            assertTrue("EPUB bytes must be deterministic across runs", out1.readBytes().contentEquals(out2.readBytes()))

            ReaderBook.open(out1.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { book ->
                assertEquals("有名", book.info().title)
                val chapterText = book.chapter(2u).text
                assertTrue("Expected story paragraph in EPUB", "第一段。" in chapterText)
                assertTrue("Expected author note in EPUB", "作者后记。" in chapterText)
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun myricsParseStoreAndEpubRoundTrip() {
        val baseContext = InstrumentationRegistry.getInstrumentation().targetContext
        assertEquals("5881", io.github.caocaochan.hanstat.myrics.parseMyricsNovelId("https://www.myrics.com/novels/5881"))
        assertEquals("4384", io.github.caocaochan.hanstat.myrics.parseMyricsNovelId("https://www.myrics.club/novels/4384/menu"))
        assertNull(io.github.caocaochan.hanstat.myrics.parseMyricsNovelId("https://www.myrics.com/comics/5881"))

        val unbought = io.github.caocaochan.hanstat.readerbridge.myricsParseMobileChapter(
            """{"isSuccess":true,"message":"","data":{"type":1,"coin":3}}""",
            false,
        )
        assertEquals("unbought", unbought.kind)

        val adultDenied = io.github.caocaochan.hanstat.readerbridge.myricsParseMobileChapter(
            """{"isSuccess":false,"message":"格式錯誤","data":""}""",
            true,
        )
        assertEquals("adult_restricted", adultDenied.kind)

        val ok = io.github.caocaochan.hanstat.readerbridge.myricsParseMobileChapter(
            """{"isSuccess":true,"message":"","data":{"type":0,"read_type":"chapter","content":"<h1>1. 觉悟</h1><p>第一段&hellip;&hellip;&mdash;&ldquo;你好&rdquo;</p><p><br/></p><p>第二段。</p>"}}""",
            false,
        )
        assertEquals("ok", ok.kind)
        assertEquals(listOf("第一段……—“你好”", "", "第二段。"), ok.lines)

        val ch = io.github.caocaochan.hanstat.myrics.MyricsChapterInfo(
            cid = 110236L,
            order = 1,
            ordinal = 1,
            part = 1,
            name = "觉悟",
            words = 619,
            coinType = 0,
            coin = 0,
            vip = false,
            owned = true,
            adult = false,
            available = true,
        )
        assertEquals("第一章　觉悟", io.github.caocaochan.hanstat.myrics.MyricsEpub.headingLabel(ch))

        val novel = io.github.caocaochan.hanstat.myrics.MyricsNovel(
            id = "5881",
            title = "測試小說",
            author = "作者",
            coverUrl = null,
            tagline = "一句話",
            intro = listOf("簡介第一行"),
            tags = listOf("青文學"),
            status = "連載中",
            hasCoinChapter = true,
            chapters = listOf(ch),
        )
        val dir = Files.createTempDirectory(baseContext.cacheDir.toPath(), "myrics-epub").toFile()
        try {
            val out1 = File(dir, "a.epub")
            val out2 = File(dir, "b.epub")
            val epubCh = io.github.caocaochan.hanstat.myrics.MyricsEpubChapter(
                info = ch,
                paragraphs = listOf("第一段。", "", "第二段。"),
            )
            val r1 = io.github.caocaochan.hanstat.myrics.MyricsEpub.write(out1, novel, null, listOf(epubCh), 1_700_000_000_000L)
            val r2 = io.github.caocaochan.hanstat.myrics.MyricsEpub.write(out2, novel, null, listOf(epubCh), 1_700_000_000_000L)
            assertEquals(listOf("titlepage", "intro", "ch_110236"), r1.spine)
            assertEquals(r1.spine, r2.spine)
            assertTrue("EPUB bytes must be deterministic across runs", out1.readBytes().contentEquals(out2.readBytes()))

            ReaderBook.open(out1.absolutePath, TextEncoding.AUTO, TextLanguage.AUTO).use { book ->
                assertEquals("測試小說", book.info().title)
                val chapterText = book.chapter(2u).text
                assertTrue("Expected story paragraph in EPUB", "第一段。" in chapterText)
                assertTrue("Expected second paragraph in EPUB", "第二段。" in chapterText)
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    private fun testIsNoStart(cp: Int): Boolean =
        cp in setOf(
            '，'.code, '。'.code, '、'.code, '；'.code, '：'.code, '？'.code, '！'.code,
            '」'.code, '』'.code, '）'.code, '】'.code, '》'.code, '〉'.code, '”'.code, '’'.code,
            '…'.code, '—'.code, '.'.code, ','.code, '!'.code, '?'.code, ';'.code, ':'.code, ')'.code, ']'.code,
        )

    private fun testIsNoEnd(cp: Int): Boolean =
        cp in setOf(
            '「'.code, '『'.code, '（'.code, '【'.code, '《'.code, '〈'.code, '“'.code, '‘'.code,
            '('.code, '['.code,
        )
}
