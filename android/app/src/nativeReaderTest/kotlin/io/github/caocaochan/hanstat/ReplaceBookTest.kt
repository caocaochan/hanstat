package io.github.caocaochan.hanstat

import android.app.Application
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.net.Uri
import androidx.core.content.edit
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.PlaceFound
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.File
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/** A replaced file takes along everything that was kept for the old one. Only in the scratch app. */
class ReplaceBookTest {
    @Test fun theStartOfABookGivesWay() {
        fun at(chapter: Int, time: Long) = ImportedPlace(SourcePosition(chapter.toUInt(), 0u), 0, time, "r$chapter", null)
        assertEquals(at(5, 20), at(3, 10).orLater(at(5, 20)))
        assertEquals(at(3, 10), at(3, 10).orLater(at(5, 10)))
        for (kept in listOf(at(3, 10).orLater(at(0, 20)), at(0, 20).orLater(at(3, 10)))) {
            assertEquals(3, kept.position.spine.toInt())
            assertEquals(21L, kept.openedAt)
        }
        assertEquals(at(3, 20), at(0, 10).orLater(at(3, 20)))
    }

    private val run = InstrumentationRegistry.getInstrumentation()
    private val app = run.targetContext.applicationContext as Application

    private fun prefs(name: String) = app.getSharedPreferences(name, Context.MODE_PRIVATE)

    private suspend fun until(what: String, done: () -> Boolean) = try {
        withTimeout(60_000) { while (!withContext(Dispatchers.Main) { done() }) delay(50) }
    } catch (failure: TimeoutCancellationException) {
        throw AssertionError("Waited in vain: $what", failure)
    }

    private suspend fun open(): OfflineLibraryModel {
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(app) }
        until("the Library") { library.ready && library.vocabulary !== VocabularyState.NotLoaded }
        return library
    }

    /** A made-up novel. [bad]: one chapter has private characters in its text, one lacks its first lines. */
    private fun novel(name: String, bad: Boolean) = File(app.cacheDir, name).apply {
        writeText(buildString {
            if (!bad) append("新版说明\n\n这是修订后的版本，补上了缺少的文字。\n\n")
            for (chapter in 1..12) {
                append("第${chapter}章 旅途\n\n")
                for (line in 0 until 60) {
                    if (bad && chapter == 5 && line < 3) continue
                    append("　　")
                    for (i in 0 until 24) {
                        val seed = chapter * 100_003L + line * 211 + i * i * 17 + i
                        append(if (bad && chapter == 7 && i % 3 == 0) '\uE0AA' else (0x4E00 + (seed * 7919 % 12_000).toInt()).toChar())
                    }
                    append("。\n")
                }
                append("\n")
            }
        })
    }

    private fun spine(book: ImportedBook, title: String) = book.chapterTitles.entries.first { title in it.value }.key

    private fun text(book: ImportedBook, spine: Int) = book.open().use { it.chapter(spine.toUInt()).text }

    /** Files, preferences and rows that still name book [id]. */
    private fun leftOver(id: String): List<String> = buildList {
        // Marks that tell other devices, and the history, what became of the book.
        val marks = listOf("sync-tombstones", "progress", "sync_", "dropbox", "library_prefs")
        for (file in app.dataDir.walkTopDown().onEnter { it.name !in listOf("cache", "code_cache", "lib") }) {
            val name = file.relativeTo(app.dataDir).path
            if (marks.any { it in name } || name.endsWith("-journal") || name.endsWith("-wal") || name.endsWith("-shm")) continue
            if (id in name) add(name)
            if (!file.isFile) continue
            if ("databases/" in name || name.endsWith(".sqlite") || name.endsWith(".db")) {
                SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.OPEN_READONLY).use { db ->
                    fun list(sql: String) = db.rawQuery(sql, null).use { rows -> buildList { while (rows.moveToNext()) add(rows.getString(0)) } }
                    for (table in list("SELECT name FROM sqlite_master WHERE type='table' AND sql NOT LIKE 'CREATE VIRTUAL%'")) {
                        for (column in list("SELECT name FROM pragma_table_info('$table')")) {
                            if (list("SELECT 1 FROM \"$table\" WHERE CAST(\"$column\" AS TEXT) LIKE '%$id%' LIMIT 1").isNotEmpty()) add("$name: $table.$column")
                        }
                    }
                }
            } else if (file.length() < 5_000_000 && id in file.readText(Charsets.ISO_8859_1)) add(name)
        }
    }

    @Test
    fun everythingGoesToTheNewFile() = runBlocking {
        assumeTrue(app.packageName.endsWith(".scratch"))
        val first = open()
        val was = first.importRebuiltEdition(novel("old.txt", true), "旅途.txt", null) { null }
        val old = was.id
        var last = was
        var mood = ""
        try {
            val at = spine(was, "第9章")
            val chapter = text(was, at)
            val passage = chapter.substring(400, 430)
            // Everything that keeps something per book.
            PrivateLibrary(app).savePlace(was, ImportedPlace(SourcePosition(at.toUInt(), 400u), 70, 5_000L, "a".repeat(64), null), commit = true)
            ReadingStatsStore(app).run {
                mergeSessions(listOf(ReadingSessionRecord(
                    id = "replace-1", bookId = old, bookTitle = "旅途", korean = false, dayEpoch = 20_000,
                    startedMs = 20_000 * 86_400_000L, endedMs = 20_000 * 86_400_000L + 1_200_000,
                    seconds = 1200, chars = 3000, pageTurns = 3, listenSeconds = 60, listenChars = 90,
                )))
                recordLookup("旅途", "旅途", old, "zh")
                close()
            }
            BookStarts(app).set(old, 19_990)
            prefs("book_finished_dates").edit(commit = true) { putLong(old, 1_760_000_000L).putLong("${old}_at", 7L) }
            prefs("home_prefs").edit(commit = true) { putStringSet("hidden_recent", setOf(old)) }
            prefs("hidden_recent_marks").edit(commit = true) {
                putString("marks", JSONObject().put(old, JSONObject().put("value", true).put("at", 7)).toString())
            }
            VocabularyStore(app).recordReadBook(
                ReadBookRecord(old, "旅途", "zh", 1, 90, listOf("旅途"), 1_700_000_000_000L), emptyList(),
            )
            PrivateLibrary(app).updateShelf(was, series = "旅途三部曲", seriesIndexTenths = 10, read = true)
            LibraryMetadataStore(app).run {
                val added = addColumn("Replace test", CustomColumnType.Text)
                mood = added.columns.single { it.name == "Replace test" }.id
                setBookValue(old, mood, "good")
                saveReadingPathPlan(ReadingPathPlanPrefs(
                    excludedByLang = mapOf("zh" to setOf(old)), manualOrderByLang = mapOf("zh" to listOf("f".repeat(64), old)),
                ))
            }
            SavedWordsStore(app).mergeSyncJson(JSONObject().put("items", JSONArray().put(
                JSONObject().put("word", "旅途").put("book_id", old).put("fields_json", "{}").put("updated_at", 7),
            )))
            ReaderPresetStore(app).setBookPreset(old, "night")
            prefs("reader_display_$old").edit(commit = true) { putFloat("font_size", 30f).putString("spacing", "Wide") }
            prefs("reader").edit(commit = true) {
                putString("vn_background.book.$old", "moon").putFloat("vn_background.book.$old.gate.moon", .25f)
            }
            File(app.filesDir, "book-style-ratings.json").writeText(
                JSONObject().put("books", JSONObject().put(old, JSONObject().put("score", 5.5))).toString(),
            )
            val audio = BookAudioStore(app)
            audio.setPreferredVoiceProfile(old, "p")
            val dir = audio.bookAudioDir(old)
            File(dir, "native").mkdirs()
            File(dir, "0123456789abcdef.mp3").writeText("clip")
            for (n in listOf(at, spine(was, "第7章"))) File(dir, "native/$n.mp3").writeText("said")
            ReaderSavedItems.mergeBookSavedItems(app, was.positionKey, listOf(
                ReaderSavedItem(ReaderPosition(at, 400), 430, passage, "注", "note", 7),
                ReaderSavedItem(ReaderPosition(at, 400), 400, null, "", "mark", 7),
            ))
            val before = leftOver(old)
            assertTrue("$before", before.size >= 13)

            // The dialog, as the menu opens it.
            val library = open()
            val file = novel("旅途 修订.txt", false)
            withContext(Dispatchers.Main) { library.replaceFile(library.books.first { it.id == old }, Uri.fromFile(file)) }
            until("the comparison") { library.replacement?.run { found != null || error != null } == true }
            val open = requireNotNull(library.replacement)
            assertNull(open.error)
            val found = requireNotNull(open.found)
            assertTrue(requireNotNull(found.text).shared() in 0.85f..0.99f && !found.otherBook)
            assertEquals(2 to 2, found.notes)
            assertTrue("${found.place}", found.place?.let { "第9章" in it.first && it.second == PlaceFound.SAME } == true)
            assertTrue(found.inLibrary == null)
            withContext(Dispatchers.Main) { library.confirmReplacement() }
            until("the new file") { library.replacement == null }
            assertNull(library.error)
            val new = library.books.single { it.title.startsWith("旅途") }
            last = new
            assertTrue(new.id != old && library.movedBooks[old] == new.id)
            // Other devices are told that the old book lost its preset.
            ReaderPresetStore(app).run {
                val data = load()
                assertNull(data.bookPresets.getValue(old).presetId)
                assertEquals("night", data.bookPresets[new.id]?.presetId)
                save(data.copy(bookPresets = data.bookPresets - old))
            }
            delay(500)
            assertEquals(emptyList<String>(), leftOver(old))
            assertFalse(file.name in app.cacheDir.list().orEmpty().filter { it.startsWith("replace-") })

            // And all of it is with the new one.
            val to = spine(new, "第9章")
            val now = text(new, to)
            val place = requireNotNull(PrivateLibrary(app).place(new))
            assertEquals(to, place.position.spine.toInt())
            assertEquals(chapter[400], now[place.position.source.toInt()])
            assertTrue(place.progress in 60..80 && place.openedAt == 5_000L)
            val items = ReaderSavedItems.readBookSavedItems(app, new.positionKey).associateBy { it.id }
            assertEquals(passage, items.getValue("note").run { now.substring(position.offset, endOffset) })
            assertEquals(chapter[400], items.getValue("mark").run { now[position.offset] })
            assertEquals(listOf<Any?>("旅途三部曲", 10, true), new.run { listOf(series, seriesIndexTenths, read) })
            assertEquals(listOf("旅途"), library.vocabulary.readBooks.single { it.bookId == new.id }.words)
            assertEquals("good", library.customColumns.values[new.id]?.get(mood))
            assertEquals(setOf(new.id), library.readingPathPlan.excludedByLang["zh"])
            assertEquals(new.id, library.readingPathPlan.manualOrderByLang["zh"]?.last())
            assertEquals(19_990L, BookStarts(app).days[new.id])
            assertEquals(1_760_000_000L, prefs("book_finished_dates").getLong(new.id, 0))
            assertTrue(new.id in library.hiddenRecentIds && library.bookSeconds[new.id] == 1200)
            assertEquals(30f, prefs("reader_display_${new.id}").getFloat("font_size", 0f))
            assertEquals("moon", prefs("reader").getString("vn_background.book.${new.id}", null))
            assertEquals(.25f, prefs("reader").getFloat("vn_background.book.${new.id}.gate.moon", 0f))
            assertEquals("p", BookAudioStore(app).preferredVoiceProfile(new.id))
            val moved = BookAudioStore(app).bookAudioDir(new.id)
            assertTrue(File(moved, "0123456789abcdef.mp3").isFile)
            // The recording of a chapter whose text changed would not fit it.
            assertEquals(listOf("$to.mp3"), File(moved, "native").list()?.toList())
            val marks = SyncTombstonesStore(app).load()
            assertEquals(new.id, marks.replacedBy(old))

            // Another device put the first file back. Nothing goes before it is here.
            val later = System.currentTimeMillis() + 1_000
            library.applyRemoteTombstones(LanSyncTombstones(
                deletedBooks = mapOf(new.id to later), rekeyedBooks = mapOf(new.id to LanRekeyTombstone(old, later)),
            ))
            delay(500)
            assertTrue(library.books.any { it.id == new.id })
            assertFalse(SyncTombstonesStore(app).load().shouldDeleteLocalBook(new.id))
            val file2 = novel("old.txt", true)
            val sha = PrivateLibrary(app).copyBook(file2.inputStream(), ImportFormat.TXT, File(app.cacheDir, "copy.txt"))
            assertEquals(old, sha)
            val offer = LanOffer(
                id = old, title = "旅途", filename = "旅途.txt", format = ImportFormat.TXT, bytes = file2.length(), place = null, addedAt = later,
            )
            library.receive(offer, IncomingBook(file2.inputStream(), file2.length()), null)
            until("the first file") { library.books.none { it.id == new.id } }
            last = library.books.single { it.id == old }
            assertNotNull(PrivateLibrary(app).place(last))
            assertEquals(2, ReaderSavedItems.readBookSavedItems(app, last.positionKey).size)
            assertEquals("旅途三部曲", last.series)
            SyncTombstonesStore(app).load().run {
                assertNull(replacedBy(old))
                assertEquals(old, replacedBy(new.id))
            }
        } finally {
            ReaderSavedItems.savedFile(app, last.positionKey).delete()
            PrivateLibrary(app).delete(last)
            BookAudioStore(app).clearBookAudio(last.id)
            LibraryMetadataStore(app).deleteColumn(mood)
        }
    }
}
