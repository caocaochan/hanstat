package io.github.caocaochan.hanstat

import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.nio.file.Files
import java.util.UUID
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class IncomingReadTest {
    private val target = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun manifestAcceptsBooksAndTextButNotArbitraryBinaryFiles() {
        fun resolves(intent: Intent) = target.packageManager.queryIntentActivities(
            intent.setPackage(target.packageName), PackageManager.MATCH_DEFAULT_ONLY,
        ).any { it.activityInfo.name == MainActivity::class.java.name }
        fun view(name: String, mime: String) = resolves(
            Intent(Intent.ACTION_VIEW).setDataAndType(Uri.parse("content://example.org/books/$name"), mime),
        )
        assertTrue(resolves(Intent(Intent.ACTION_SEND).setType("text/plain")))
        assertTrue(view("123", "application/epub+zip"))
        assertTrue(view("123", "text/plain"))
        for (ext in listOf("txt", "epub", "hbook")) {
            assertTrue(view("book.$ext", "application/octet-stream"))
            assertTrue(view("book.v2.$ext", "application/octet-stream"))
        }
        assertFalse(view("unrelated.zip", "application/octet-stream"))
    }

    @Test
    fun quickReadUsesCacheUntilExplicitSave() = runBlocking {
        val home = Files.createTempDirectory(target.cacheDir.toPath(), "shared-text-test").toFile()
        val prefs = "quick_read_test_${UUID.randomUUID()}"
        val context = object : ContextWrapper(target) {
            override fun getFilesDir() = File(home, "files")
            override fun getCacheDir() = File(home, "cache")
            override fun getSharedPreferences(name: String, mode: Int) = target.getSharedPreferences(prefs, mode)
        }
        try {
            val text = "\n  First line\nSecond line"
            assertEquals("First line", sharedTitle(null, text))
            val title = sharedTitle("  Edited title  ", text)
            assertEquals("Edited title", title)
            val store = PrivateLibrary(context)
            val temporary = store.quickRead(text, title, ImportLanguage.English)
            assertTrue(temporary.document.toPath().startsWith(context.cacheDir.toPath()))
            assertTrue(store.readBooks().isEmpty())
            val saved = store.saveText(temporary)
            assertEquals(title, saved.title)
            assertEquals(BookLanguage.English, saved.language)
            assertEquals(text, saved.document.readText())
            assertEquals(saved.id, store.saveText(temporary).id)
            assertEquals(saved.id, store.readBooks().single().id)
        } finally {
            target.deleteSharedPreferences(prefs)
            home.deleteRecursively()
        }
    }
}
