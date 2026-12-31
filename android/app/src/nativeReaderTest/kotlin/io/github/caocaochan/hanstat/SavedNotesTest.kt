package io.github.caocaochan.hanstat

import android.app.Application
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.File
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Writes to the Library, so it runs only in the scratch app. */
class SavedNotesTest {
    private val run = InstrumentationRegistry.getInstrumentation()
    private val target = run.targetContext

    private fun text(name: String, chapters: Int) = File(target.cacheDir, name).apply {
        writeText((1..chapters).joinToString("\n") { "第${it}章 渡口\n江面起雾时，渡口就只剩下那盏灯了。\n" })
    }

    @Test
    fun notesFollowARebuiltBook() = runBlocking {
        assumeTrue(target.packageName.endsWith(".scratch"))
        lateinit var library: OfflineLibraryModel
        run.runOnMainSync { library = OfflineLibraryModel(target.applicationContext as Application) }
        withTimeout(30_000) { while (!library.ready) delay(50) }
        val old = library.importRebuiltEdition(text("old.txt", 3), "rebuilt.txt", null) { null }
        val passage = ReaderSavedItem(ReaderPosition(1, 4), 9, "江面起雾时", "fog", "p", updatedAt = 10L)
        val gone = ReaderSavedItem(ReaderPosition(2, 0), 0, null, "gone", "g", updatedAt = 10L)
        ReaderSavedItems.mergeBookSavedItems(target, old.positionKey, listOf(passage, gone))
        PrivateLibrary(target).savePlace(old, ImportedPlace(SourcePosition(1u, 6u), 40, 10L, "r", null), commit = true)
        // A chapter was put in front, the last one was taken out, and text was put back before the passage.
        val new = library.importRebuiltEdition(
            text("new.txt", 4), "rebuilt.txt", old.id,
            moveText = { spine, start, end -> if (spine == 2) start + 3 to end + 3 else start to end },
        ) { if (it == 2) null else it + 1 }
        try {
            assertTrue(old.id != new.id)
            val (found, failed) = ReaderSavedItems.readAll(target, listOf(old.positionKey, new.positionKey))
            assertEquals(0, failed)
            val (moved, homeless) = found.getValue(new.positionKey)
            assertTrue(moved.updatedAt > 10L)
            assertEquals(passage.copy(position = ReaderPosition(2, 7), endOffset = 12, updatedAt = moved.updatedAt), moved)
            // Its chapter is gone, the note is not.
            assertEquals(gone.copy(position = ReaderPosition(2, 0), updatedAt = homeless.updatedAt), homeless)
            assertEquals(SourcePosition(2u, 9u), PrivateLibrary(target).place(new)?.position)

            assertTrue(ReaderSavedItems.setNote(target, new.positionKey, "p", "lamp"))
            val edited = ReaderSavedItems.readBookSavedItems(target, new.positionKey).first { it.id == "p" }
            assertEquals("lamp", edited.note)
            assertTrue(edited.updatedAt > 10L)
            assertFalse(ReaderSavedItems.setNote(target, new.positionKey, "missing", "x"))

            // Clearing only a bookmark's note keeps the bookmark intact.
            assertTrue(ReaderSavedItems.setNote(target, new.positionKey, "g", ""))
            assertEquals("", ReaderSavedItems.readBookSavedItems(target, new.positionKey).first { it.id == "g" }.note)

            // Deleting a saved passage removes it from disk and records its sync tombstone.
            assertTrue(ReaderSavedItems.remove(target, new.positionKey, "p"))
            assertFalse(ReaderSavedItems.remove(target, new.positionKey, "p"))
            assertFalse(ReaderSavedItems.remove(target, new.positionKey, "missing"))
            val remaining = ReaderSavedItems.readBookSavedItems(target, new.positionKey)
            assertEquals(listOf("g"), remaining.map { it.id })
            val tombstones = SyncTombstonesStore(target).load().synced.deletedSavedItems[new.id].orEmpty()
            assertTrue(tombstones.containsKey("p"))
            assertTrue(tombstones.keys.any { it.startsWith("fp:") })
            assertTrue(tombstones.keys.any { it.startsWith("fpp:") })
        } finally {
            ReaderSavedItems.savedFile(target, new.positionKey).delete()
            PrivateLibrary(target).delete(new)
        }
    }
}
