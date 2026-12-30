package io.github.caocaochan.hanstat

import android.os.SystemClock
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The word history at the size it has on the phone of a reader, and what must never be written into it. */
class HistorySyncTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun withStores(work: (ProgressHistory, ProgressHistory) -> Unit) {
        val name = "history-sync-" + UUID.randomUUID()
        val root = File(context.cacheDir, name)
        val dirs = listOf("one", "two").map { File(root, it).also { dir -> check(dir.mkdirs()) } }
        try {
            ReadingStatsStore(context, name).use { stats ->
                ProgressHistory(context, stats, dirs[0]).use { one ->
                    ProgressHistory(context, stats, dirs[1]).use { two -> work(one, two) }
                }
            }
        } finally {
            context.deleteDatabase(name)
            root.deleteRecursively()
        }
    }

    private fun ProgressHistory.events(): Int = status("zh").getInt("events")

    private fun ProgressHistory.scan(at: Long, fold: Boolean, words: List<String>) {
        request(JSONObject().put("op", "scan").put("source", "manual").put("lang", "zh").put("fold", fold)
            .put("clock", JSONObject().put("at", at))
            .put("groups", JSONArray().put(JSONObject().put("status", "Listed").put("words", JSONArray(words)))))
    }

    /** All pages for a device that has [held], as over the network. */
    private fun ProgressHistory.pagesFor(held: JSONObject): List<Pair<Int, JSONObject>> {
        val start = resume(held).getJSONObject("cursor")
        return listOf(1, 2, 4, 8).flatMap { category ->
            var cursor = start.getLong(category.toString())
            generateSequence {
                page(category, cursor, skipOrigin = held.getString("device")).takeIf { !it.optBoolean("done") }
                    ?.also { cursor = it.getLong("cursor") }
            }.map { category to it }.toList()
        }
    }

    @Test fun wordsThatAreNotLoadedAreNotRecordedAsGone() = withStores { store, _ ->
        val words = VocabularyState(markedKnownByLang = mapOf("zh" to listOf("灯塔", "远航")), matchScriptVariants = false)
        store.vocabulary(VocabularyState.NotLoaded, AnkiDroidState())
        store.drain()
        assertEquals(0, store.events())
        store.vocabulary(words, AnkiDroidState())
        store.drain()
        val before = store.events()
        assertTrue(before >= 2)
        repeat(3) {
            store.vocabulary(VocabularyState.NotLoaded, AnkiDroidState())
            store.vocabulary(words, AnkiDroidState())
        }
        store.drain()
        assertEquals(before, store.events())
        // Anki state before Phase 2 finishes must never clear already-recorded AnkiDroid words.
        val anki = AnkiDroidState(
            connection = AnkiConnectionState.Ready,
            config = AnkiDroidConfig(enabled = true),
            snapshot = AnkiCardSnapshot(mapOf("zh" to AnkiStatusWords(matureWords = listOf("灯塔", "远航")))),
        )
        store.vocabulary(words, anki)
        store.drain()
        val withAnki = store.events()
        assertTrue(withAnki > before)
        store.vocabulary(words, AnkiDroidState(loaded = false))
        store.drain()
        assertEquals(withAnki, store.events())
        // One that was loaded and is empty says that they are gone.
        store.vocabulary(VocabularyState(), AnkiDroidState())
        store.drain()
        assertTrue(store.events() > withAnki)
    }

    @Test fun aWordFileThatCannotBeReadIsKept() {
        val root = File(context.cacheDir, "words-" + UUID.randomUUID())
        val files = object : android.content.ContextWrapper(context) {
            override fun getFilesDir() = root
        }
        val file = File(root, "vocabulary/state.json")
        try {
            VocabularyStore(files).setWordKnown("灯塔", "zh", true)
            assertEquals(listOf("灯塔"), VocabularyStore(files).load().markedKnown("zh"))
            val cut = file.readText().dropLast(20)
            file.writeText(cut)
            val store = VocabularyStore(files)
            assertTrue(store.load() === VocabularyState.NotLoaded)
            assertEquals(cut, file.readText())
            store.setWordKnown("远航", "zh", true)
            assertEquals(listOf("远航"), store.load().markedKnown("zh"))
            val kept = file.parentFile!!.listFiles().orEmpty().single { "unreadable" in it.name }
            assertEquals(cut, kept.readText())
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun cleansUpAndSendsOnlyWhatIsNew() = withStores { one, two ->
        fun <T> timed(what: String, work: () -> T): T {
            val start = SystemClock.elapsedRealtime()
            return work().also { Log.i("HistorySyncTest", "$what: ${SystemClock.elapsedRealtime() - start} ms") }
        }
        val words = List(10_000) { "词$it" }
        val start = 1_750_000_000_000L
        one.scan(start, false, words)
        repeat(3) {
            one.scan(start + 100_000L * (it + 1), true, emptyList())
            one.scan(start + 100_000L * (it + 1) + 800, false, words)
        }
        assertEquals(70_000, one.events())
        timed("remove 60000 entries") { while (!one.tidyNow()) { /* goes on */ } }
        assertEquals(10_000, one.events())

        val first = timed("make first pages") { one.pagesFor(two.held()) }
        timed("save ${first.size} pages") { first.forEach { (category, page) -> two.receive(category, page) } }
        assertEquals(10_000, two.events())
        assertTrue(timed("next sync") { one.pagesFor(two.held()) }.isEmpty())
        assertTrue(two.pagesFor(one.held()).isEmpty())
        one.scan(start + 900_000, false, words + "灯塔")
        assertEquals(1, one.pagesFor(two.held()).size)
        assertFalse(two.held().getJSONObject("at").length() == 0)
    }
}
