package io.github.caocaochan.hanstat

import android.os.Process
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/** A book that crashes the app while it is analysed is left out on the next start. */
class AnalysisCrashTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun inFolder(test: (File) -> Unit) {
        val dir = File(context.cacheDir, "guard-${UUID.randomUUID()}").apply { mkdirs() }
        try { test(dir) } finally { dir.deleteRecursively() }
    }

    @Test
    fun onlyACrashLeavesABookOut() = inFolder { dir ->
        // Two processes that ended in the middle of a book: 1 crashed, 2 was closed.
        File(dir, "running-crashed").writeText("1\n7|ltp-kiwi")
        File(dir, "running-closed").writeText("2\n7|ltp-kiwi")
        val guard = AnalysisGuard(dir) { it == 1 }
        assertEquals(listOf("crashed"), guard.leftOut())
        assertTrue(guard.isLeftOut("crashed", "7|ltp-kiwi"))
        assertFalse(guard.isLeftOut("closed", "7|ltp-kiwi"))
        // A new version or another segmenter gets another chance, and so does Reanalyse.
        assertFalse(guard.isLeftOut("crashed", "8|ltp-kiwi"))
        assertEquals(emptyList<String>(), AnalysisGuard(dir) { true }.leftOut())
        guard.tryAgain("crashed")
        assertFalse(guard.isLeftOut("crashed", "7|ltp-kiwi"))
    }

    @Test
    fun aFinishedOrFailedAnalysisLeavesNothingBehind() = inFolder { dir ->
        val guard = AnalysisGuard(dir) { true }
        guard.analysing("a", "k") {
            assertEquals("${Process.myPid()}\nk", File(dir, "running-a").readText())
            // The same book twice at once: the mark stays until both are done.
            guard.analysing("a", "k") { }
            assertTrue(File(dir, "running-a").isFile)
        }
        assertTrue(runCatching { guard.analysing("b", "k") { error("broken book") } }.isFailure)
        assertEquals(emptyList<String>(), dir.list().orEmpty().toList())
    }

    @Test
    fun readsAndroidsRecordOfANativeCrash() {
        fun varint(n: Long): ByteArray {
            var rest = n
            val out = mutableListOf<Byte>()
            do {
                val more = rest ushr 7 != 0L
                out += ((rest and 0x7f) or if (more) 0x80 else 0).toByte()
                rest = rest ushr 7
            } while (more)
            return out.toByteArray()
        }
        fun number(field: Int, n: Long) = varint(field * 8L) + varint(n)
        fun bytes(field: Int, b: ByteArray) = varint(field * 8L + 2) + varint(b.size.toLong()) + b
        fun text(field: Int, s: String) = bytes(field, s.encodeToByteArray())
        val frame = number(1, 0x857f24) + text(4, "analyze") + number(5, 12) + text(6, "/data/app/x/lib/arm64/libKiwiJava.so") + text(8, "0123456789abcdef")
        val crashed = number(1, 42) + text(2, "worker-3") + bytes(4, frame)
        val other = number(1, 41) + text(2, "main") + bytes(4, number(1, 1) + text(6, "libc.so"))
        val tombstone = number(6, 42) +
            bytes(10, number(1, 11) + text(2, "SIGSEGV") + text(4, "SEGV_MAPERR") + number(9, 0x10)) +
            bytes(15, text(1, "null pointer dereference")) +
            bytes(16, number(1, 41) + bytes(2, other)) + bytes(16, number(1, 42) + bytes(2, crashed))
        assertEquals(
            "SIGSEGV (SEGV_MAPERR) at 0x10 in thread worker-3\nCause: null pointer dereference\n" +
                "#00 libKiwiJava.so+0x857f24 (analyze+12) [0123456789ab]",
            nativeCrashTrace(tombstone),
        )
        assertNull(nativeCrashTrace("not a record".encodeToByteArray()))
    }

    /** Lazy load defers native build, unload frees the single native instance, and the next call rebuilds cleanly. */
    @Test
    fun kiwiUnloadsNativeInstanceAndRebuildsOnNextUse() {
        val store = KiwiModelStore(context)
        assumeTrue("needs the Kiwi model", store.isDownloaded() && store.isSupported())
        store.unload()
        store.load(verify = false)
        assertTrue(store.isLoaded())
        assertFalse("Lazy load must not eagerly allocate a native Kiwi instance", store.hasActiveNativeInstance())

        val matcher = VocabMatcher(VocabularyState().toSnapshotInput(AnkiCardSnapshot()))
        val line = "밤이 깊었지만 한 페이지만 더 읽고 싶었다."
        assertTrue(matcher.highlightChapter(line, "ko", 1u).isNotEmpty())
        assertTrue("First Korean call should allocate a single active Kiwi instance", store.hasActiveNativeInstance())

        store.unload()
        assertFalse("unload() must release the resident native Kiwi instance", store.hasActiveNativeInstance())
        assertTrue("Bridge remains registered for transparent rebuild", store.isLoaded())

        assertTrue(matcher.highlightChapter(line, "ko", 1u).isNotEmpty())
        assertTrue("Subsequent Korean call should transparently rebuild Kiwi", store.hasActiveNativeInstance())
        store.unload()
    }

    /** Each change of names builds another Kiwi. Closing the one another thread was using crashed the app. */
    @Test
    fun koreanAnalysisSurvivesOtherNamesAtTheSameTime() {
        val store = KiwiModelStore(context)
        assumeTrue("needs the Kiwi model", store.isDownloaded() && store.isSupported())
        store.load(verify = true)
        val line = "진혼기의 연하남은 어두운 방에서 책을 읽었다. 같이 가고 싶어요."
        fun matcher(name: String) =
            VocabMatcher(VocabularyState(namesByLang = mapOf("ko" to listOf(name))).toSnapshotInput(AnkiCardSnapshot()))
        // As long as a book, so that the others are built and closed while this one is analysed.
        val book = List(25_000) { line }.joinToString("\n")
        val pool = Executors.newSingleThreadExecutor()
        val whole = pool.submit<Int> { matcher("진혼기").highlightChapter(book, "ko", 1u).size }
        val others = listOf("연하남", "최연상").map(::matcher)
        var built = 0
        while (!whole.isDone) assertTrue(others[built++ % others.size].highlightChapter(line, "ko", 1u).isNotEmpty())
        assertTrue(whole.get(90, TimeUnit.SECONDS) >= 25_000)
        assertTrue("Only $built other Kiwis in that time", built >= 2)
        pool.shutdown()
    }
}
