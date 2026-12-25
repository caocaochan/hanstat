package io.github.caocaochan.hanstat

import android.app.Application
import androidx.test.platform.app.InstrumentationRegistry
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
        // A chapter was put in front, and the last one was taken out.
        val new = library.importRebuiltEdition(text("new.txt", 4), "rebuilt.txt", old.id) { if (it == 2) null else it + 1 }
        try {
            assertTrue(old.id != new.id)
            val (found, failed) = ReaderSavedItems.readAll(target, listOf(old.positionKey, new.positionKey))
            assertEquals(0, failed)
            assertEquals(mapOf(new.positionKey to listOf(passage.copy(position = ReaderPosition(2, 4)))), found)

            assertTrue(ReaderSavedItems.setNote(target, new.positionKey, "p", "lamp"))
            val edited = ReaderSavedItems.readBookSavedItems(target, new.positionKey).single()
            assertEquals("lamp", edited.note)
            assertTrue(edited.updatedAt > 10L)
            assertFalse(ReaderSavedItems.setNote(target, new.positionKey, "missing", "x"))
        } finally {
            ReaderSavedItems.savedFile(target, new.positionKey).delete()
            PrivateLibrary(target).delete(new)
        }
    }
}
