package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.content.ContextWrapper
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Cards made while AnkiDroid does not answer. Reads and writes nothing in the real AnkiDroid. */
class AnkiWaitingTest {
    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val prefsName = "anki-waiting-" + UUID.randomUUID()
    private val root = File(ctx.cacheDir, prefsName).also { check(it.mkdirs()) }
    private val isolated = object : ContextWrapper(ctx) {
        override fun getFilesDir(): File = root
        override fun getSharedPreferences(name: String, mode: Int) = ctx.getSharedPreferences(prefsName, mode)
    }

    private class FakeAnki : AnkiContentGateway {
        var answering = true
        val notes = mutableListOf<String>()
        val media = mutableListOf<String>()

        override fun query(uri: Uri, projection: Array<String>?, selection: String?): Cursor? = when {
            !answering -> null
            uri.lastPathSegment == "decks" -> MatrixCursor(checkNotNull(projection)).apply { addRow(arrayOf<Any>(7L, "中文")) }
            uri.lastPathSegment == "models" ->
                MatrixCursor(checkNotNull(projection)).apply { addRow(arrayOf<Any>(3L, "Lapis", "Word\u001fAudio\u001fPicture")) }
            uri.lastPathSegment == "notes" -> notes.filter { "\"${it.substringBefore('\u001f')}\"" in selection.orEmpty() }
                .takeIf { it.isNotEmpty() }
                ?.let { found -> MatrixCursor(checkNotNull(projection)).apply { found.forEach { addRow(arrayOf<Any>(3L, it, it)) } } }
            else -> null
        }

        override fun insert(uri: Uri, values: ContentValues): Uri {
            require(answering) { "Unknown URL $uri" }
            if (uri.lastPathSegment == "media") {
                media += values.getAsString("preferred_name")
                return Uri.withAppendedPath(uri, values.getAsString("preferred_name") + ".bin")
            }
            notes += values.getAsString("flds")
            return Uri.withAppendedPath(uri, "${notes.size}")
        }

        override fun update(uri: Uri, values: ContentValues): Int = 1
    }

    private val fake = FakeAnki()
    private val state = { if (fake.answering) AnkiConnectionState.Ready else AnkiConnectionState.NotAnswering }
    private val anki = AnkiDroidStore(isolated, fake, state)

    @After fun clean() {
        root.deleteRecursively()
        ctx.deleteSharedPreferences(prefsName)
    }

    private fun card(word: String, media: List<AnkiWaitingMedia> = emptyList()) = AnkiWaitingCard(
        id = UUID.randomUUID().toString(),
        language = BookLanguage.Simplified,
        word = word,
        headword = word,
        fields = listOf(word, media.firstOrNull { !it.picture }?.mark.orEmpty(), media.firstOrNull { it.picture }?.mark.orEmpty()),
        fieldNames = listOf("Word", "Audio", "Picture"),
        profile = AnkiCardProfile(deckId = 7, deckName = "中文", modelId = 3, modelName = "Lapis", fields = listOf("Word" to "{expression}")),
        media = media,
        bookId = "book",
        dictionary = "CC-CEDICT",
    )

    @Test fun waitingCardsAreKeptAndAdded() {
        // In the app's real folder, for the FileProvider: it keeps the folders of the first context that asks,
        // so an isolated one would break it for the whole process. Taken away again below.
        val anki = AnkiDroidStore(ctx, fake, state)
        val waitingDir = File(ctx.filesDir, "anki-waiting")
        val store = AnkiWaitingStore(ctx.filesDir, anki)
        val before = store.cards()
        val sound = File(root, "clip.mp3").apply { writeText("sound") }
        val picture = File(root, "panel.jpg").apply { writeText("picture") }
        val waiting = card("渡口", listOf(store.keepMedia(sound, "yedu_a", false), store.keepMedia(picture, "yedu_b", true)))
        sound.delete()
        try {
            store.put(waiting)
            // As after a restart.
            val reopened = AnkiWaitingStore(ctx.filesDir, anki)
            assertEquals(before + waiting, reopened.cards())

            val state = AnkiDroidState(AnkiConnectionState.Ready, anki.queryDecks(), anki.queryModels())
            fake.answering = false
            assertEquals(true, (reopened.deliver(waiting, state) as AnkiAddResult.Failed).openAnki)
            assertTrue(fake.notes.isEmpty())
            fake.answering = true
            assertEquals(AnkiAddResult.Added(1), reopened.deliver(waiting, state))
            val fields = fake.notes.single().split('\u001f')
            assertEquals(listOf("渡口", "[sound:yedu_a.bin]"), fields.take(2))
            assertTrue(fields[2], "yedu_b.bin" in fields[2] && "yedu-media" !in fields[2])
            // Had it been added just before AnkiDroid was ended, it is not added twice.
            assertEquals(AnkiAddResult.Duplicate, reopened.deliver(waiting, state))
            assertTrue(reopened.deliver(waiting, state.copy(decks = emptyList())) is AnkiAddResult.Failed)
        } finally {
            store.remove(waiting)
        }
        assertEquals(before, store.cards())
        assertTrue(waiting.media.none { File(waitingDir, it.file).exists() })
    }

    @Test fun unreadableListIsSetAside() {
        val dir = File(root, "anki-waiting").also { it.mkdirs() }
        File(dir, "cards.json").writeText("{broken")
        val store = AnkiWaitingStore(root, anki)
        assertTrue(store.cards().isEmpty())
        store.put(card("可惜"))
        assertEquals("可惜", store.cards().single().word)
        assertEquals("{broken", dir.listFiles()!!.single { it.name.startsWith("cards-unreadable") }.readText())
    }

    @Test fun decksAreRememberedWhileAnkiDroidIsNotAnswering() {
        val decks = anki.queryDecks()
        val models = anki.queryModels()
        anki.rememberCollection(decks, models)
        fake.answering = false
        assertTrue(runCatching { anki.queryDecks() }.isFailure)
        assertEquals(decks to models, anki.lastCollection())
        val state = AnkiDroidState(
            AnkiConnectionState.NotAnswering, decks, models,
            AnkiDroidConfig(chinese = AnkiCardProfile(deckId = 7, deckName = "中文", modelId = 3, modelName = "Lapis")),
        )
        assertEquals(3L, state.resolveCardDestination(BookLanguage.Simplified)?.model?.id)
        assertNull(state.copy(connection = AnkiConnectionState.Unavailable).resolveCardDestination(BookLanguage.Simplified))
    }

    /** With AnkiDroid installed and allowed: it starts without being opened and stays in use while held. */
    @Test fun heldAnkiDroidIsInUse() {
        val real = AnkiDroidStore(ctx)
        assumeTrue(real.connectionState() == AnkiConnectionState.Ready)
        fun connected(): Boolean {
            val dump = InstrumentationRegistry.getInstrumentation().uiAutomation
                .executeShellCommand("dumpsys activity providers")
            val text = ParcelFileDescriptor.AutoCloseInputStream(dump).bufferedReader().readText()
            val anki = text.split("* ContentProviderRecord{").filter { "com.ichi2.anki/.provider.CardContentProvider}" in it.lineSequence().first() }
            return anki.any { "${ctx.packageName}/" in it.substringAfter("Connections:", "") }
        }
        try {
            real.hold(true)
            Thread.sleep(2_000)
            assertTrue(connected())
        } finally {
            real.hold(false)
        }
        // Android lets go with some seconds of delay.
        val end = System.nanoTime() + 20_000_000_000
        while (connected() && System.nanoTime() < end) Thread.sleep(500)
        assertFalse(connected())
    }
}
