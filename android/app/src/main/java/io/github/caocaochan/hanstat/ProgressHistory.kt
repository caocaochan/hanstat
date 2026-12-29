package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import io.github.caocaochan.hanstat.readerbridge.isComicId
import io.github.caocaochan.hanstat.readerbridge.progressHistory
import org.json.JSONArray
import org.json.JSONObject
import java.util.TimeZone
import java.util.concurrent.Executors

/** Only a submitted forward turn can qualify its destination as the final page. */
internal class ForwardPageTarget {
    private var target: ReaderPosition? = null

    fun turn(position: ReaderPosition, forward: Boolean) {
        target = position.takeIf { forward }
    }

    fun measured(chapter: Int, start: Int): Boolean {
        val expected = target
        target = null
        return expected != null && expected.chapter == chapter && expected.offset == start
    }
}

/** The tracker is read only here. Replaying a book replaces one complete snapshot atomically. */
/** Where a backup keeps this history. `backup::PROGRESS` in the shared code. */
internal const val ProgressBackup = "progress.jsonl"

/** Said instead of sending what is about to be removed ([ProgressHistory.tidy]). */
internal const val ProgressNotTidy =
    "The progress history of this phone is being cleaned up. That happens only once and can take a few minutes. It is sent with the next sync."

/** What a sync shows meanwhile. [total] is 0 if an older version doesn't tell it. */
internal fun progressMoving(sends: Boolean, done: Long, total: Long): SyncProgress {
    val of = if (total > 0) " of ${"%,d".format(java.util.Locale.US, total)}" else ""
    val label = "${if (sends) "Sending" else "Receiving"} progress history: ${"%,d".format(java.util.Locale.US, done)}$of entries"
    return SyncProgress(SyncStep.Preparing, label, done, total)
}

internal class ProgressHistory(
    context: Context,
    private val stats: ReadingStatsStore,
    internal val dir: java.io.File = context.noBackupFilesDir,
) : AutoCloseable {
    override fun close() {
        writer.shutdown()
    }

    /** IO only. Reconciliation, export and sync must observe previously queued writes. */
    fun drain() {
        writer.submit {}.get()
    }
    private val writer = Executors.newSingleThreadExecutor()
    @Volatile var problem: String? = null
    @Volatile var hour = 0
    @Volatile var detailed = false
    var cutter: ((ImportedBook) -> io.github.caocaochan.hanstat.readerbridge.ChineseCutter?)? = null

    /** The counts of a language, or with none only whether history is recorded, which is quick. */
    fun status(lang: String? = null): JSONObject {
        val query = JSONObject().put("op", "status")
        if (lang == null) query.put("brief", true) else query.put("lang", lang)
        val result = JSONObject(request(query))
        detailed = result.getBoolean("detail") && !result.getBoolean("paused")
        return result
    }

    /** A layout measurement (including restore and seek) is never a forward turn. */
    enum class Commit { Page, Scroll, Slide, Audio }

    fun span(
        book: LibraryBook, session: String, chapter: Int, entry: ReaderChapter,
        from: Int, to: Int, units: Int, layout: ReaderLayout, commit: Commit,
        foreground: Boolean, preview: Boolean, paused: Boolean, idle: Boolean,
        completed: CompletedSpokenSentence? = null,
    ) {
        if (!detailed || units <= 0 || book.imported == null || !foreground || preview || paused || idle) return
        if (from < 0 || to <= from || session.isBlank()) return
        when (commit) {
            Commit.Page -> if (layout.visualNovel || (layout.continuousScroll && !layout.vertical)) return
            Commit.Scroll -> if (layout.visualNovel || !layout.continuousScroll || layout.vertical) return
            Commit.Slide -> if (!layout.visualNovel) return
            Commit.Audio -> if (completed == null || completed.bookId != book.id || completed.chapter != chapter ||
                completed.text.isEmpty() || completed.audioSecondsAtSpeed <= 0.0) return
        }
        val audio = completed?.text
        val duration = ((completed?.audioSecondsAtSpeed ?: 0.0) * 1000).toInt()
        val stamp = clock()
        queue {
            val text = entry.source?.original ?: entry.paragraphs.joinToString("\n")
            val start = from.coerceIn(0, text.length)
            val end = to.coerceIn(start, text.length)
            val language = book.language.dictCode
            val zh = if (language == "zh") cutter?.invoke(book.imported) else null
            // One row per paragraph, batched into one FFI call and one SQLite transaction.
            val parts = if (audio != null) listOf(start to audio) else slices(text, entry.source?.starts, start, end)
            val total = parts.sumOf { it.second.length }.coerceAtLeast(1)
            // Guarantee every non-blank slice gets at least 1 unit so short paragraphs aren't dropped by Store::spans.
            val extra = (units - parts.size).coerceAtLeast(0)
            var done = 0
            val requests = ArrayList<String>(parts.size)
            val texts = ArrayList<String>(parts.size)
            for ((at, slice) in parts) {
                val before = extra * done / total
                done += slice.length
                val sliceUnits = 1 + (extra * done / total - before)
                val (paragraph, offset) = place(entry, at)
                val input = JSONObject().put("op", "event").put("kind", "span").put("clock", stamp)
                    .put("lang", language).put("session", session).put("book", book.id)
                    .put("extra", JSONObject().put("chapter", chapter).put("paragraph", paragraph)
                        .put("start", offset).put("units", sliceUnits).put("duration", duration)
                        .put("reason", if (audio == null) "read" else "audio"))
                requests.add(input.toString())
                texts.add(slice)
            }
            io.github.caocaochan.hanstat.readerbridge.progressSpans(dir.absolutePath, requests, texts, zh)
        }
    }

    /** The non-blank paragraphs of [start]..[end], each with where it begins. */
    private fun slices(text: String, starts: List<Int>?, start: Int, end: Int): List<Pair<Int, String>> {
        val cuts = starts?.filter { it in (start + 1)..<end }
            ?: text.indices.filter { it in (start + 1)..<end && text[it - 1] == '\n' }
        return (listOf(start) + cuts).zip(cuts + end) { a, b -> a to text.substring(a, b).trimEnd('\n') }
            .filter { it.second.isNotBlank() }
    }

    /** Paragraph and UTF-8 offset of a position in a chapter's own text. */
    fun place(entry: ReaderChapter, position: Int): Pair<Int, Int> {
        val text = entry.source?.original ?: entry.paragraphs.joinToString("\n")
        val at = position.coerceIn(0, text.length)
        val starts = entry.source?.starts
        val paragraph = if (!starts.isNullOrEmpty()) {
            starts.binarySearch(at).let { if (it >= 0) it else (-it - 2).coerceAtLeast(0) }
        } else text.take(at).count { it == '\n' }
        val from = starts?.getOrNull(paragraph) ?: (text.lastIndexOf('\n', at - 1) + 1)
        return paragraph to text.substring(from.coerceIn(0, at), at).toByteArray().size
    }

    fun request(input: JSONObject): String {
        val result = progressHistory(dir.absolutePath, input.toString())
        val op = input.optString("op")
        if (op == "settings" || op == "backup_read" || op == "erase" ||
            input.optJSONObject("command")?.optString("do") == "record"
        ) {
            runCatching { status() }
        }
        return result
    }

    /** IO only. */
    fun writeBackup(file: java.io.File) {
        drain()
        request(JSONObject().put("op", "backup_write").put("path", file.path))
    }

    /** IO only. A backup made before version 2 has no such file and leaves this history alone. */
    fun readBackup(file: java.io.File, replace: Boolean) {
        drain()
        if (file.isFile) request(JSONObject().put("op", "backup_read").put("path", file.path).put("replace", replace))
    }

    /**
     * Removes what versions up to 2026.12.28.01 recorded by mistake: all words as gone and then as back.
     * In small steps, so that others can write between them.
     */
    fun tidy(): Unit = queue { if (tidyStep() != null) tidy() }

    /** IO only. The same before a sync, for a few seconds. True only if all of it is done. */
    fun tidyNow(report: (SyncProgress) -> Unit = {}): Boolean {
        val end = android.os.SystemClock.elapsedRealtime() + 5_000L
        while (true) {
            val step = runCatching { tidyStep() }
            if (step.isFailure) return false
            val percent = step.getOrNull() ?: return true
            report(SyncProgress(SyncStep.Preparing, "Cleaning up progress history, only this once: $percent%", percent, 100L))
            if (android.os.SystemClock.elapsedRealtime() > end) return false
        }
    }

    /** How many percent are done, or null if all of it is. */
    private fun tidyStep(): Long? =
        JSONObject(request(JSONObject().put("op", "tidy"))).let { if (it.optBoolean("more")) it.getLong("percent") else null }

    /** IO only. How far this phone has the history of the other devices. */
    fun held(): JSONObject = JSONObject(request(JSONObject().put("op", "held")))

    /** IO only. Where to go on for a device that has [held], and the `total` of entries that makes. */
    fun resume(held: JSONObject?, mask: Int = 15): JSONObject =
        JSONObject(request(JSONObject().put("op", "resume").put("held", held ?: JSONObject.NULL).put("mask", mask)))

    var goalVersion by androidx.compose.runtime.mutableIntStateOf(0)
        private set

    fun invalidateGoals() { goalVersion++ }

    fun receive(category: Int, chunk: JSONObject): JSONObject {
        val result = JSONObject(request(JSONObject().put("op", "receive")
            .put("category", category).put("chunk", chunk)))
        if (category == 1 || category == 8 || category == 4) invalidateGoals()
        return result
    }

    fun page(
        category: Int,
        cursor: Long,
        lang: String = "",
        skipOrigin: String = "",
        skipOrigins: JSONArray? = null,
    ) = JSONObject(request(JSONObject()
        .put("op", "page").put("category", category).put("cursor", cursor).put("lang", lang).apply {
            if (skipOrigin.isNotEmpty()) put("skip_origin", skipOrigin)
            if (skipOrigins != null && skipOrigins.length() > 0) put("skip_origins", skipOrigins)
        }))

    fun syncCloud(
        dropbox: io.github.caocaochan.hanstat.readerbridge.Dropbox,
        mask: Int,
        report: (SyncProgress) -> Unit,
    ): List<String> {
        drain()
        // Files in the cloud stay there, so nothing that is about to be removed.
        val tidy = tidyNow(report)
        return syncPages(mask, dropbox.list("/progress-v1", false).map { it.path }, { dropbox.get(it, 1048576u) }, dropbox::put, tidy, report) +
            listOfNotNull(ProgressNotTidy.takeIf { !tidy })
    }

    /** Returns what was left out. One damaged page doesn't stop the others. */
    internal fun syncPages(
        mask: Int,
        paths: List<String>,
        download: (String) -> ByteArray,
        upload: (String, ByteArray) -> Unit,
        send: Boolean = true,
        report: (SyncProgress) -> Unit = {},
    ): List<String> {
        val folder = "/progress-v1"
        val names = paths.map { it.substringAfterLast('/') }
        val manifest = JSONObject(request(JSONObject().put("op", "cloud").put("names", JSONArray(names)).put("mask", mask)))
        val downloads = manifest.getJSONArray("download")
        val failed = PageProblems()
        var inARow = 0
        // Each file is small, so most of the time goes by waiting for Dropbox.
        val threads = Executors.newFixedThreadPool(PagesAtOnce)
        val fetched = (0 until downloads.length()).map(downloads::getString).chunked(PagesAtOnce).asSequence().flatMap { names ->
            names.map { name -> name to threads.submit<ByteArray> { download("$folder/$name") } }
        }
        try {
            for ((i, file) in fetched.withIndex()) {
                val (name, data) = file
                val (done, total) = (i + 1L) to downloads.length().toLong()
                report(SyncProgress(SyncStep.Preparing, "Receiving progress history: file $done of $total", done, total))
                val ack = failed.page {
                    val chunk = JSONObject(
                        try { data.get() } catch (e: java.util.concurrent.ExecutionException) { throw (e.cause as? Exception) ?: e }.decodeToString(),
                    )
                    require(name.endsWith("-" + chunk.getString("checksum") + ".json")) { "Progress file mismatch" }
                    receive(name.substringBefore('-').toInt(), chunk)
                }
                if (ack != null) failed.skipped(ack)
                inARow = if (ack == null) inARow + 1 else 0
                // Not the pages, but the connection or the storage.
                if (inARow == 5) break
            }
        } finally {
            threads.shutdown()
        }
        var sent = 0L
        val device = manifest.getString("device")
        val skipOrigins = manifest.optJSONArray("skip_origins")
        for (category in listOf(1, 2, 4, 8).filter { send && (mask and it) != 0 }) {
            var cursor = manifest.getJSONObject("cursor").optLong(category.toString(), 0)
            while (true) {
                val chunk = page(category, cursor, skipOrigins = skipOrigins)
                if (chunk.optBoolean("done")) break
                cursor = chunk.getLong("cursor")
                val hash = chunk.getString("checksum")
                upload("$folder/$category-$device-$cursor-$hash.json", chunk.toString().encodeToByteArray())
                sent += chunk.optLong("entries")
                report(progressMoving(true, sent, 0L))
            }
        }
        return failed.told()
    }

    fun queue(job: () -> Unit) {
        writer.execute {
            runCatching(job).onFailure {
                problem = it.told
                android.util.Log.w("Progress", "History update failed", it)
            }
        }
    }

    fun send(input: JSONObject) = queue { request(input) }

    fun clock(at: Long = System.currentTimeMillis()): JSONObject = JSONObject()
        .put("at", at).put("offset", TimeZone.getDefault().getOffset(at) / 1000).put("hour", hour)

    fun event(kind: String, lang: String, word: String, book: String = "", session: String = "", extra: JSONObject = JSONObject()) {
        send(JSONObject().put("op", "event").put("clock", clock()).put("kind", kind).put("lang", lang)
            .put("word", word).put("book", book).put("session", session).put("extra", extra))
    }

    private val lastVocabStamp = mutableMapOf<String, Int>()

    fun vocabulary(v: VocabularyState, state: AnkiDroidState, refreshed: Boolean = false) {
        // Every word would count as gone, and as back once the lists are loaded.
        if (v === VocabularyState.NotLoaded) return
        val stamp = clock()
        queue {
            val books = JSONObject()
            val active = state.config.enabled
            val config = state.config
            stamp.put("threshold", "${config.matureByStability}/${config.matureStabilityDays}")
                .put("selections", JSONObject().apply {
                    ALL_VOCAB_LANGS.forEach { put(it, "${config.source(it)}/${config.includeSuspended}") }
                })
            val availability = when {
                !state.loaded -> "off"
                !active -> "clear"
                refreshed && state.snapshot.totalCount == 0 && state.error == null -> "clear"
                !refreshed && state.snapshot.totalCount == 0 -> "off"
                state.error != null -> "failed"
                // The statuses last read still count while AnkiDroid isn't answering.
                state.connection != AnkiConnectionState.Ready && (refreshed || state.connection != AnkiConnectionState.NotAnswering) -> "failed"
                else -> "ready"
            }
            val full = v.toSnapshotInput(if (active) state.snapshot else AnkiCardSnapshot())
            val pendingStamps = mutableMapOf<String, Int>()
            val changed = full.perLang.filter { bucket ->
                val code = bucket.lang
                val credits = v.readBooks.filter { it.lang == code && !it.noWords }
                val lists = v.wordLists.filter { it.lang == code && it.enabled }
                val across = v.acrossByLang[code].orEmpty()
                val sig = listOf(
                    bucket, full.matchScriptVariants, availability,
                    if (code == "zh") listOf(full.hsk2025Levels, full.hsk2021Levels, full.hsk2Levels, full.tocflLevels) else emptyList<Any>(),
                    config.source(code), config.includeSuspended, config.matureByStability, config.matureStabilityDays,
                    credits.map { it.bookId to it.words },
                    lists.map { Triple(it.id, it.name, it.words) },
                    across,
                ).hashCode()
                if (lastVocabStamp[code] == sig) return@filter false
                pendingStamps[code] = sig
                val creditJson = credits.map {
                    JSONObject().put("id", it.bookId).put("status", "Listed").put("words", JSONArray(it.words))
                }
                val listJson = lists.map {
                    JSONObject().put("id", it.id.ifBlank { it.name }).put("status", "Listed").put("words", JSONArray(it.words))
                }
                books.put(code, JSONObject().put("books", JSONArray(creditJson)).put("lists", JSONArray(listJson))
                    .put("across", JSONArray(across)))
                true
            }
            if (changed.isEmpty()) return@queue
            val pausedNow = runCatching { status().optBoolean("paused") }.getOrDefault(false)
            val filtered = full.copy(perLang = changed)
            io.github.caocaochan.hanstat.readerbridge.progressVocabulary(dir.absolutePath, filtered, stamp.toString(), availability, books.toString())
            if (!pausedNow) lastVocabStamp.putAll(pendingStamps)
        }
    }

    fun reconcile(book: String? = null) = queue { reconcileNow(book) }

    fun reconcileNow(book: String? = null) {
        val ids = if (book == null) stats.historyBookIds() else setOf(book)
        for (id in ids) snapshot(id, stats.bookSessions(id))
        if (book == null) request(JSONObject().put("op", "retain").put("books", JSONArray(ids)))
    }

    fun snapshot(id: String, records: List<ReadingSessionRecord>) {
        val rows = JSONArray()
        for ((day, items) in records.groupBy { it.dayEpoch }) {
            rows.put(JSONObject().put("day", day)
                .put("ms", items.sumOf { it.seconds * 1000L }).put("listening", items.sumOf { it.listenSeconds * 1000L })
                .put("units", items.sumOf { it.chars.toLong() }).put("heard", items.sumOf { it.listenChars.toLong() }))
            for (s in items) rows.put(JSONObject().put("day", day).put("session", s.id)
                .put("started", s.startedMs).put("ended", maxOf(s.startedMs, s.endedMs))
                .put("ms", s.seconds * 1000L).put("listening", s.listenSeconds * 1000L)
                .put("units", s.chars.toLong()).put("heard", s.listenChars.toLong()))
        }
        val native = JSONObject().put("op", "native").put("book", id)
            .put("lang", records.firstOrNull()?.lang ?: "zh").put("rows", rows)
        // The Library has the titles of books, not of comics.
        if (isComicId(id)) native.put("title", records.lastOrNull()?.bookTitle.orEmpty())
        request(native)
    }
}

private const val PagesAtOnce = 8

/** What could not be synced of the progress history, in one line. */
internal class PageProblems {
    private var pages = 0
    private var entries = 0
    private var first = ""

    /** What [work] gives, or null if this page fails. */
    fun <T : Any> page(work: () -> T): T? = try {
        work()
    } catch (failure: Exception) {
        pages++
        if (first.isEmpty()) first = failure.told ?: failure.javaClass.simpleName
        null
    }

    /** The entries that were left out of a page that is saved. */
    fun skipped(ack: JSONObject) {
        entries += ack.optInt("skipped")
        if (first.isEmpty()) first = ack.optString("problem")
    }

    fun told(): List<String> {
        val what = when {
            pages == 0 && entries == 0 -> return emptyList()
            pages == 0 -> "$entries entries"
            entries == 0 -> "$pages parts"
            else -> "$pages parts and $entries entries"
        }
        return listOf("$what of the progress history were not synced: $first")
    }
}
