package io.github.caocaochan.hanstat

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Process
import android.os.SystemClock
import android.util.Log
import androidx.core.content.edit
import androidx.activity.ComponentActivity
import androidx.lifecycle.lifecycleScope
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Fills the measuring app with books, dictionaries, sessions and known words, and sets how it starts.
 * Only in test builds. `android/benchmarks/measure-startup.ps1` drives it:
 *
 * `am start -n <app>/io.github.caocaochan.hanstat.StartupBench --es do seed`
 * `am start -n <app>/io.github.caocaochan.hanstat.StartupBench --es do pages --ei chapters 8`
 * `am start -n <app>/io.github.caocaochan.hanstat.StartupBench --es do set --es last <part of a title> --ez open true --ez slow true`
 */
class StartupBench : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val ask = intent
        lifecycleScope.launch {
            try {
                withContext(Dispatchers.IO) { 
                    when (ask.getStringExtra("do")) {
                        "seed" -> seed()
                        "pages" -> pages(ask.getIntExtra("chapters", 8))
                        else -> set(ask)
                    }
                }
                Log.i("YeduBench", "done")
            } catch (failure: Exception) {
                Log.e("YeduBench", "failed", failure)
            }
            finish()
        }
    }

    private suspend fun seed() {
        val files = requireNotNull(File(FROM).listFiles()) { "Push books to $FROM first" }.sorted()
        val shelf = PrivateLibrary(this)
        for (file in files.filter { it.extension in setOf("epub", "txt") }) {
            val book = runCatching { shelf.addFile(file, file.name) }.onFailure { Log.w("YeduBench", "${file.name}: $it") }.getOrNull() ?: continue
            Log.i("YeduBench", "book ${book.title} ${book.chapterCount}")
        }
        val dictionaries = YomitanDictionaryStore(this)
        if (dictionaries.list().isEmpty()) for (file in files.filter { it.extension == "zip" }) {
            Log.i("YeduBench", "dictionary ${dictionaries.importZipFile(file).title}")
        }
        dictionaries.close()
        val books = shelf.readBooks()
        val day = 86_400_000L
        val now = System.currentTimeMillis()
        val sessions = List(400) { i ->
            val book = books[i % books.size]
            val start = now - (i / 2) * day - 3_600_000L * (1 + i % 2)
            ReadingSessionRecord(
                id = "bench-$i", bookId = book.id, bookTitle = book.title, korean = book.language == BookLanguage.Korean,
                dayEpoch = localReadingDayEpoch(4, start), startedMs = start, endedMs = start + 1_500_000L,
                seconds = 1_500, chars = 6_000, pageTurns = 40, lang = book.language.dictCode,
            )
        }
        ReadingStatsStore(this).use { it.mergeSessions(sessions) }
        VocabularyStore(this).setLevels(CurriculumKind.HSK2025, setOf(1, 2, 3, 4))
        markFirstRunWizardCompleted(getSharedPreferences("reader", MODE_PRIVATE))
        books.forEachIndexed { i, book -> place(shelf, book, now - (i + 1) * day) }
    }

    private fun place(shelf: PrivateLibrary, book: ImportedBook, at: Long) = shelf.savePlace(
        book,
        ImportedPlace(SourcePosition((book.chapterCount / 2).toUInt(), 900u), 50, at, newPlaceRevision(), null),
        commit = true,
    )

    private fun set(ask: Intent) {
        // What `broken` did.
        filesDir.walk().filter { it.name.endsWith(".away") }.toList().forEach { check(it.renameTo(File(it.path.removeSuffix(".away")))) }
        ask.getStringExtra("last")?.let { part ->
            val shelf = PrivateLibrary(this)
            val books = shelf.readBooks()
            val book = books.first { part in it.title || part in it.filename }
            val now = System.currentTimeMillis()
            books.forEachIndexed { i, other -> if (other != book) place(shelf, other, now - (i + 1) * 86_400_000L) }
            place(shelf, book, now)
            read(book, ask.getStringExtra("mode"))
            Log.i("YeduBench", "last ${book.title}: ${book.chapterCount} chapters")
        }
        // Nothing asks a question over what is measured.
        markFirstRunWizardCompleted(getSharedPreferences("reader", MODE_PRIVATE))
        getSharedPreferences("review", MODE_PRIVATE).edit(commit = true) { putBoolean("asked", true) }
        val ink = EInkSettingsStore(this)
        ink.save(ink.load().copy(
            openLastBookOnStart = ask.getBooleanExtra("open", true),
            openReaderFullscreen = ask.getBooleanExtra("full", false),
        ))
        File(filesDir, SlowCores.MARK).let { if (ask.getBooleanExtra("slow", false)) it.createNewFile() else it.delete() }
    }

    /** How the book is read: `vertical`, `scroll`, `vn`, `script` (the other script), `broken` (its file is gone), else as set out first. */
    private fun read(book: ImportedBook, mode: String?) {
        val display = ReaderDisplayStore(this, book.id)
        val plain = ReaderLayout()
        display.save(display.get(false).copy(layout = when (mode) {
            "vertical" -> plain.copy(vertical = true)
            "scroll" -> plain.copy(continuousScroll = true)
            "vn" -> plain.copy(visualNovel = true)
            else -> plain
        }))
        ReaderScriptStore(this).set(book.id, mode == "script")
        if (mode == "broken") check(book.document.renameTo(File(book.document.path + ".away")))
    }

    /**
     * Lays out [count] chapters of every book in four ways and writes a digest of each result to
     * `pages.txt` in the app's folder on the shared storage: two builds must write the same digests.
     */
    private fun pages(count: Int) {
        ReaderTypefaces.init(this)
        val plain = ReaderLayout()
        val ways = mapOf(
            "plain" to plain,
            "spread" to plain.copy(
                fontSize = 15f, spread = true, forceSpread = true, font = ReaderFont.Sans, paragraphSpacing = -1f,
                koIndent = KoreanParagraphIndent.AfterHeading, squeezePunct = false,
            ),
            "scroll" to plain.copy(fontSize = 27f, continuousScroll = true, koIndent = KoreanParagraphIndent.EveryParagraph, koBreaks = KoreanLineBreaks.Words),
            "vertical" to plain.copy(vertical = true, koIndent = KoreanParagraphIndent.AfterHeading),
        )
        val spent = ways.keys.associateWith { 0L }.toMutableMap()
        val out = StringBuilder()
        for (book in PrivateLibrary(this).readBooks().sortedBy { it.id }) {
            val session = NativeBookSession(book.open(), book.sessionKey)
            for (k in 0 until minOf(count, book.chapterCount)) {
                val at = k * book.chapterCount / minOf(count, book.chapterCount)
                val chapter = session.chapter(book.chapterTitle(at), at)
                for ((way, layout) in ways) {
                    val from = System.nanoTime()
                    val laid = NativeReaderLayoutEngine.layout(book.language, chapter, chapter.source?.illustration, 1344, 2761, 3f, 1f, layout)
                    val took = System.nanoTime() - from
                    spent[way] = spent.getValue(way) + took
                    val digest = java.security.MessageDigest.getInstance("SHA-1")
                    digest.update(laid.copy(pages = emptyList()).toString().toByteArray())
                    for (page in laid.pages) {
                        digest.update("${page.startOffset} ${page.endOffset} ${page.decorations} ${page.boxes}".toByteArray())
                        for (image in page.images) digest.update("${image.dest} ${image.offset} ${image.bitmap.width}x${image.bitmap.height}".toByteArray())
                        // Arrays too: a data class prints what is in them.
                        for (line in page.lines) digest.update(line.toString().toByteArray())
                    }
                    val hex = digest.digest().joinToString("") { "%02x".format(it) }
                    out.append("${book.id.take(8)} $at $way ${laid.pages.size} ${laid.pages.sumOf { it.lines.size }} $hex\n")
                }
            }
            session.reader.destroy()
        }
        File(requireNotNull(getExternalFilesDir(null)), "pages.txt").writeText(out.toString())
        Log.i("YeduBench", "pages ${out.count { it == '\n' }} " + spent.entries.joinToString { "${it.key} ${it.value / 1_000_000} ms" })
    }

    private companion object { const val FROM = "/data/local/tmp/yedu-bench" }
}

/**
 * Keeps this app on the phone's four small cores (Cortex-A510), which are about as fast as an
 * e-reader's. It runs before the first activity; threads started later inherit the choice.
 */
class SlowCores : ContentProvider() {
    override fun onCreate(): Boolean {
        val app = requireNotNull(context)
        if (!File(app.filesDir, MARK).exists()) return true
        val from = SystemClock.elapsedRealtime()
        val code = ProcessBuilder("/system/bin/taskset", "-ap", "f", "${Process.myPid()}").redirectErrorStream(true).start().run {
            val _ = inputStream.readBytes()
            waitFor()
        }
        val cores = File("/proc/self/status").readLines().first { it.startsWith("Cpus_allowed_list") }
        Log.i("YeduStart", "slow ${SystemClock.elapsedRealtime() - from} $code $cores")
        return true
    }

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, selectionArgs: Array<String>?, sortOrder: String?) = null
    override fun getType(uri: Uri) = null
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?) = 0

    companion object { const val MARK = "slow-cores" }
}
