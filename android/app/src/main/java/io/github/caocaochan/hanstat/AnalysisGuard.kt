package io.github.caocaochan.hanstat

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.os.Process
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Remembers which books are being analysed, so that one that crashes the app is left out afterwards.
 * The library is analysed on every start: without this, such a book closes the app each time.
 */
internal class AnalysisGuard(
    private val dir: File,
    /** Whether the process with this id crashed, rather than being closed or stopped. */
    private val crashed: (pid: Int) -> Boolean,
) {
    private val running = ConcurrentHashMap<String, AtomicInteger>()

    /** The books being analysed when the app last crashed. Call once, before the first analysis. */
    fun leftOut(): List<String> {
        val found = dir.listFiles { file -> file.name.startsWith(RUNNING) }.orEmpty().mapNotNull { file ->
            val (pid, key) = file.readText().split('\n', limit = 2).let { it[0].toIntOrNull() to it.getOrElse(1) { "" } }
            val book = file.name.removePrefix(RUNNING)
            val stop = pid != null && pid != Process.myPid() && crashed(pid)
            if (stop) File(dir, STOPPED + book).writeText(key)
            file.delete()
            book.takeIf { stop }
        }
        return found
    }

    /** [key] names the app version and segmenters: with others the book gets another chance. */
    fun isLeftOut(book: String, key: String): Boolean =
        File(dir, STOPPED + book).let { it.isFile && runCatching { it.readText() }.getOrNull() == key }

    fun tryAgain(book: String) {
        File(dir, STOPPED + book).delete()
    }

    inline fun <T> analysing(book: String, key: String, work: () -> T): T {
        begin(book, key)
        try {
            return work()
        } finally {
            end(book)
        }
    }

    fun begin(book: String, key: String) = synchronized(running) {
        if (running.getOrPut(book) { AtomicInteger() }.getAndIncrement() == 0) quietly {
            dir.mkdirs()
            File(dir, RUNNING + book).writeText("${Process.myPid()}\n$key")
        }
    }

    fun end(book: String) = synchronized(running) {
        if (running[book]?.decrementAndGet() == 0) {
            running.remove(book)
            File(dir, RUNNING + book).delete()
        }
    }

    companion object {
        private const val RUNNING = "running-"
        private const val STOPPED = "stopped-"

        fun of(context: Context) = AnalysisGuard(File(context.filesDir, "analysis_guard")) { pid ->
            // Android 10 does not tell why the app ended. A book left out by mistake can be analysed again by hand.
            if (Build.VERSION.SDK_INT < 30) return@AnalysisGuard true
            val exits = context.getSystemService(ActivityManager::class.java)
                ?.getHistoricalProcessExitReasons(context.packageName, pid, 1).orEmpty()
            exits.any { it.reason == ApplicationExitInfo.REASON_CRASH_NATIVE || it.reason == ApplicationExitInfo.REASON_CRASH }
        }
    }
}
