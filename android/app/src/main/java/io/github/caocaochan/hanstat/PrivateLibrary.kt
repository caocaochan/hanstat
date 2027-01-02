package io.github.caocaochan.hanstat

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.util.AtomicFile
import androidx.compose.ui.graphics.Color
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.ShelfBookSummary
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.TextEncoding
import io.github.caocaochan.hanstat.readerbridge.TextLanguage
import kotlin.math.roundToInt
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.UUID
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

internal enum class ImportLanguage(val label: String, val language: BookLanguage?, val native: TextLanguage) {
    Auto("Detect automatically", null, TextLanguage.AUTO),
    Simplified("Simplified Chinese", BookLanguage.Simplified, TextLanguage.CHINESE),
    Traditional("Traditional Chinese", BookLanguage.Traditional, TextLanguage.CHINESE),
    Korean("Korean", BookLanguage.Korean, TextLanguage.KOREAN),
    Japanese("Japanese", BookLanguage.Japanese, TextLanguage.JAPANESE),
    English("English", BookLanguage.English, TextLanguage.ENGLISH),
    German("German", BookLanguage.German, TextLanguage.GERMAN),
    French("French", BookLanguage.French, TextLanguage.FRENCH),
    Spanish("Spanish", BookLanguage.Spanish, TextLanguage.SPANISH),
    Indonesian("Indonesian", BookLanguage.Indonesian, TextLanguage.INDONESIAN),
}

internal enum class ImportEncoding(val label: String, val native: TextEncoding, val wire: String) {
    Auto("Detect automatically", TextEncoding.AUTO, "auto"),
    Utf8("UTF-8", TextEncoding.UTF8, "utf8"),
    Windows1252("Windows-1252 / Latin-1", TextEncoding.WINDOWS1252, "windows-1252"),
    Gb18030("GB18030", TextEncoding.GB18030, "gb18030"),
    Big5("Big5", TextEncoding.BIG5, "big5"),
    EucKr("EUC-KR", TextEncoding.EUC_KR, "euc-kr"),
    Utf16Le("UTF-16LE", TextEncoding.UTF16_LE, "utf16-le"),
    Utf16Be("UTF-16BE", TextEncoding.UTF16_BE, "utf16-be");

    companion object {
        fun fromWire(raw: String?): ImportEncoding? =
            entries.firstOrNull { it.wire.equals(raw?.trim(), ignoreCase = true) }
    }
}

internal data class ImportOptions(
    val language: ImportLanguage = ImportLanguage.Auto,
    val encoding: ImportEncoding = ImportEncoding.Auto,
)

internal enum class ImportFormat(val extension: String, val mime: String, val maxMiB: Int) {
    EPUB("epub", "application/epub+zip", 128),
    TXT("txt", "text/plain", 16),
}

internal data class DetectedSeries(val series: String, val indexTenths: Int)

internal fun formatSeriesIndexTenths(tenths: Int): String =
    if (tenths % 10 == 0) (tenths / 10).toString() else "${tenths / 10}.${tenths % 10}"

internal fun parseSeriesIndexTenths(raw: String): Int? {
    val clean = raw.trim().replace(',', '.')
    if (clean.isEmpty()) return null
    val d = clean.toDoubleOrNull() ?: return null
    if (d <= 0.0 || d > 9999.0) return null
    return (d * 10.0).roundToInt().coerceAtLeast(1)
}

/** Normalizes a book title for duplicate/conflict comparison. */
internal fun normalizeTitleForConflict(title: String): String = title
    .trim()
    .removePrefix("《").removeSuffix("》")
    .removePrefix("「").removeSuffix("」")
    .replace(Regex("[\\s　]+"), " ")
    .lowercase()

/**
 * Extracts a series name and volume number (in tenths, e.g. 1.5 -> 15) from
 * book titles via the shared Rust `hanstat_reading_core::series` parser.
 */
internal fun detectSeriesFromTitle(rawTitle: String): DetectedSeries? {
    val hit = io.github.caocaochan.hanstat.readerbridge.seriesDetectFromTitle(rawTitle) ?: return null
    return DetectedSeries(hit.series, hit.indexTenths.toInt())
}

internal data class PendingImport(val uri: Uri, val filename: String, val format: ImportFormat, val bundle: File? = null, val comic: Boolean = false)

internal fun io.github.caocaochan.hanstat.readerbridge.BookInfo.bookLanguage(): BookLanguage = when {
    lang == "en" -> BookLanguage.English
    lang == "de" -> BookLanguage.German
    lang == "fr" -> BookLanguage.French
    lang == "es" -> BookLanguage.Spanish
    lang == "id" -> BookLanguage.Indonesian
    lang == "ja" -> BookLanguage.Japanese
    lang == "ko" -> BookLanguage.Korean
    traditional -> BookLanguage.Traditional
    else -> BookLanguage.Simplified
}

internal fun ContentResolver.bookName(uri: Uri): String? =
    query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0)?.takeIf(String::isNotBlank) else null
    } ?: uri.lastPathSegment?.substringAfterLast('/')?.takeIf(String::isNotBlank)

internal fun ContentResolver.describeBook(uri: Uri, name: String? = bookName(uri)): PendingImport {
    val format = ImportFormat.entries.firstOrNull {
        it.extension.equals(name?.substringAfterLast('.', ""), ignoreCase = true)
    } ?: ImportFormat.entries.firstOrNull { it.mime == getType(uri) }
        ?: throw IOException("Choose an EPUB or TXT file.")
    return PendingImport(uri, name ?: "Untitled.${format.extension}", format)
}

internal data class ImportedBook(
    val directory: File,
    val filename: String,
    val format: ImportFormat,
    val options: ImportOptions,
    val title: String,
    val author: String,
    val language: BookLanguage,
    val chapterCount: Int,
    val chapterTitles: Map<Int, String>,
    val series: String = "",
    val seriesIndexTenths: Int? = null,
    val read: Boolean = false,
    /** When the cover it shows was chosen; 0 for the book's own. */
    val coverAt: Long = 0L,
    /** What the file says, once the user gave the book another title or author. */
    val fileTitle: String? = null,
    val fileAuthor: String? = null,
) {
    val id get() = directory.name
    /** Another choice is another file, so that nothing shows an old one. There is none for a title card. */
    val coverFile get() = if (coverAt == 0L) ownCover else File(directory, "cover-$coverAt.jpg")
    val ownCover get() = File(directory, "cover.webp")
    val document get() = File(directory, "book.${format.extension}")
    val positionKey get() = "$id/${options.encoding.name}"
    /** What an open book was read with ([NativeBookSession]). */
    val sessionKey get() = "$positionKey/${options.language.name}"
    val isKoreanTxt get() = format == ImportFormat.TXT && language == BookLanguage.Korean

    fun open(): ReaderBook = ReaderBook.open(document.path, options.encoding.native, options.language.native)

    fun chapterTitle(index: Int) = chapterTitles[index] ?: "Chapter ${index + 1}"

    fun libraryEntry(progress: Int, summary: ShelfBookSummary? = null): LibraryBook = LibraryBook(
        id = id,
        title = title,
        subtitle = author,
        language = language,
        format = format.name,
        coverName = "",
        coverTint = CoverTint,
        duration = "",
        progress = if (read) 100 else progress,
        coverage = summary?.let { "${it.coveragePercent.roundToInt()}%" } ?: "—",
        chapters = object : AbstractList<ReaderChapter>() {
            override val size = chapterCount
            override fun get(index: Int): ReaderChapter {
                if (index !in indices) throw IndexOutOfBoundsException("Chapter $index")
                return ReaderChapter(chapterTitle(index))
            }
        },
        imported = this,
    )
}

internal fun appendPlaceHistory(history: List<String>, rev: String?): List<String> {
    if (rev == null) return history
    return io.github.caocaochan.hanstat.readerbridge.syncPlacePushHistory(history, rev)
}

internal data class ImportedPlace(
    val position: SourcePosition,
    val progress: Int,
    val openedAt: Long,
    val revision: String,
    val base: String?,
    val history: List<String> = emptyList(),
    /** Persisted passage excerpt for zero-open sync export and lazy relocation. */
    val passage: LanPassage? = null,
    /** True when accepted lazily from sync without opening the book yet; relocated on first open. */
    val pendingRelocate: Boolean = false,
) {
    val portable get() = LanPlace(
        position = position,
        revision = revision,
        base = base,
        passage = passage,
        history = history,
        updatedAt = openedAt,
        finished = progress >= 100,
        progressBps = progress.coerceIn(0, 100) * 100,
    )

    /** The first page, where a book is that was only looked at. */
    private val isStart get() = position.spine == 0u && position.source == 0u

    /**
     * The place that stays when this one and [other] become one: the later one, but the start of a
     * book gives way to any other place. That one then counts as the later one, also on other devices.
     */
    fun orLater(other: ImportedPlace): ImportedPlace = when {
        isStart == other.isStart -> if (other.openedAt > openedAt) other else this
        isStart -> other.after(this)
        else -> after(other)
    }

    private fun after(start: ImportedPlace) =
        if (openedAt > start.openedAt) this else copy(openedAt = start.openedAt + 1, revision = newPlaceRevision(), base = null)
}

internal fun newPlaceRevision(): String = (UUID.randomUUID().toString() + UUID.randomUUID()).replace("-", "")

/** One private folder per byte-identical edition. An incomplete staging folder never appears on the shelf. */
internal class PrivateLibrary(context: Context) {
    private val root = File(context.filesDir, "books")
    private val scratchRoot = File(context.cacheDir, "quick-read")
    private val places = context.getSharedPreferences("book_places", Context.MODE_PRIVATE)
    private val passages = context.getSharedPreferences("book_place_passages", Context.MODE_PRIVATE)
    private val resolver = context.contentResolver
    private val idPattern = Regex("[0-9a-f]{64}")

    fun readBooks(): List<ImportedBook> = root.listFiles().orEmpty().mapNotNull { directory ->
        if (directory.isDirectory && idPattern.matches(directory.name)) readRecord(directory) else null
    }.sortedBy { it.title }

    fun place(book: ImportedBook): ImportedPlace? {
        val fields = places.getString(book.positionKey, null)?.split(':') ?: return null
        val spine = fields.getOrNull(0)?.toUIntOrNull()?.takeIf { it < book.chapterCount.toUInt() } ?: return null
        val source = fields.getOrNull(1)?.toUIntOrNull() ?: return null
        val progress = fields.getOrNull(2)?.toIntOrNull()?.coerceIn(0, 100) ?: return null
        val opened = fields.getOrNull(3)?.toLongOrNull() ?: return null
        val revision = fields.getOrNull(4)?.takeIf(idPattern::matches)
            ?: MessageDigest.getInstance("SHA-256").digest("${book.positionKey}/$spine/$source/$opened".encodeToByteArray()).toHexString()
        val base = fields.getOrNull(5)?.takeIf(idPattern::matches)
        val history = fields.getOrNull(6)
            ?.split(',')
            ?.filter(idPattern::matches)
            ?.takeLast(MaxLanPlaceHistory)
            .orEmpty()
        val (passage, pendingRelocate) = readStoredPassage(book.positionKey, revision)
        return ImportedPlace(SourcePosition(spine, source), progress, opened, revision, base, history, passage, pendingRelocate)
    }

    private fun readStoredPassage(positionKey: String, expectedRevision: String): Pair<LanPassage?, Boolean> {
        val raw = passages.getString(positionKey, null) ?: return null to false
        return runCatching {
            val obj = JSONObject(raw)
            if (obj.optString("rev") != expectedRevision) return@runCatching null to false
            val encoding = if (obj.isNull("enc") || !obj.has("enc")) null else obj.optString("enc").takeIf { it.isNotEmpty() }
            val chapter = obj.optString("ch", "")
            val excerpt = obj.optString("ex", "")
            val reloc = obj.optBoolean("reloc", false)
            LanPassage(encoding, chapter, excerpt) to reloc
        }.getOrDefault(null to false)
    }

    private fun encodeStoredPassage(place: ImportedPlace): String? {
        val p = place.passage ?: return null
        return JSONObject()
            .put("rev", place.revision)
            .put("enc", p.encoding ?: JSONObject.NULL)
            .put("ch", p.chapter)
            .put("ex", p.excerpt)
            .apply { if (place.pendingRelocate) put("reloc", true) }
            .toString()
    }

    /** As [lastReadBookToResume] finds it on the shelf, from the one record. */
    fun lastOpened(hidden: Set<String>): Pair<ImportedBook, ImportedPlace>? = places.all.entries
        .mapNotNull { (key, value) -> (value as? String)?.split(':')?.getOrNull(3)?.toLongOrNull()?.takeIf { it > 0L }?.let { key to it } }
        .sortedByDescending { it.second }
        .firstNotNullOfOrNull { (key, _) ->
            val id = key.substringBefore('/')
            if (id in hidden || !idPattern.matches(id)) return@firstNotNullOfOrNull null
            val book = readRecord(File(root, id))?.takeIf { it.positionKey == key } ?: return@firstNotNullOfOrNull null
            place(book)?.let { book to it }
        }

    fun savePlace(book: ImportedBook, place: ImportedPlace, commit: Boolean = false) {
        savePlacesBatch(listOf(book to place), commit = commit)
    }

    /** Persist many updated places in a single SharedPreferences transaction. */
    fun savePlacesBatch(updates: List<Pair<ImportedBook, ImportedPlace>>, commit: Boolean = false) {
        if (updates.isEmpty()) return
        places.edit(commit = commit) {
            for ((book, place) in updates) {
                val (spine, source) = place.position
                val histStr = place.history.takeLast(MaxLanPlaceHistory).joinToString(",")
                putString(
                    book.positionKey,
                    "$spine:$source:${place.progress}:${place.openedAt}:${place.revision}:${place.base.orEmpty()}:$histStr",
                )
            }
        }
        passages.edit(commit = commit) {
            for ((book, place) in updates) {
                val encoded = encodeStoredPassage(place)
                if (encoded != null) {
                    putString(book.positionKey, encoded)
                } else {
                    remove(book.positionKey)
                }
            }
        }
    }

    fun clearPlace(book: ImportedBook, commit: Boolean = false) {
        places.edit(commit = commit) { remove(book.positionKey) }
        passages.edit(commit = commit) { remove(book.positionKey) }
    }

    suspend fun add(pick: PendingImport, options: ImportOptions): ImportedBook =
        importBook(pick.filename, pick.format, options, null) {
            resolver.openInputStream(pick.uri) ?: throw IOException("Android could not open this document.")
        }

    fun quickRead(text: String, title: String, language: ImportLanguage): ImportedBook {
        Files.createDirectories(scratchRoot.toPath())
        val dir = Files.createTempDirectory(scratchRoot.toPath(), "quick-").toFile()
        try {
            val options = ImportOptions(language, ImportEncoding.Utf8)
            File(dir, "book.txt").writeText(text)
            return inspect(dir, "$title.txt", ImportFormat.TXT, options, false)
        } catch (e: Exception) {
            dir.deleteRecursively()
            throw e
        }
    }

    suspend fun saveText(book: ImportedBook) =
        importBook(book.filename, book.format, book.options, null) { book.document.inputStream() }

    suspend fun addBundle(pick: PendingImport, options: ImportOptions, expectedId: String): ImportedBook =
        java.util.zip.ZipFile(requireNotNull(pick.bundle)).use { zip ->
            val entry = zip.getEntry("book") ?: throw IOException("The package requires the original book.")
            importBook(pick.filename, pick.format, options, expectedId) { zip.getInputStream(entry) }
        }

    suspend fun receive(offer: LanOffer, input: IncomingBook, options: ImportOptions?): ImportedBook =
        importBook(offer.filename, offer.format, options ?: ImportOptions(), offer.id) { input }

    suspend fun addFile(
        file: File, filename: String, expectedId: String? = null, options: ImportOptions = ImportOptions(),
    ): ImportedBook {
        val format = if (filename.endsWith(".txt", ignoreCase = true)) ImportFormat.TXT else ImportFormat.EPUB
        return importBook(filename, format, options, expectedId) { file.inputStream() }
    }

    private suspend fun importBook(
        filename: String,
        format: ImportFormat,
        options: ImportOptions,
        expected: String?,
        open: () -> InputStream,
    ): ImportedBook {
        Files.createDirectories(root.toPath())
        val working = Files.createTempDirectory(root.toPath(), ".import-").toFile()
        try {
            val bookPath = File(working, "book.${format.extension}")
            val id = open().use { copyBook(it, format, bookPath) }
            if (expected != null && id != expected) throw IOException("Book file did not match its SHA-256 ID.")
            val destination = File(root, id)
            readRecord(destination)?.let { return it }
            val record = inspect(working, filename, format, options, extractCover = true)
            writeRecord(record)
            currentCoroutineContext().ensureActive()
            Files.move(working.toPath(), destination.toPath(), StandardCopyOption.ATOMIC_MOVE)
            return record.copy(directory = destination)
        } finally {
            working.deleteRecursively()
        }
    }

    /** A title or author the user chose stays. */
    fun update(given: ImportedBook, options: ImportOptions, keepTitle: Boolean, keepAuthor: Boolean): ImportedBook = synchronized(records) {
        val book = readRecord(given.directory) ?: given
        val file = inspect(book.directory, book.filename, book.format, options, extractCover = false)
        val updated = file.copy(
            title = if (keepTitle) book.title else file.title,
            author = if (keepAuthor) book.author else file.author,
            fileTitle = file.title.takeIf { keepTitle },
            fileAuthor = file.author.takeIf { keepAuthor },
            series = book.series,
            seriesIndexTenths = book.seriesIndexTenths,
            read = book.read,
            coverAt = book.coverAt,
        )
        writeRecord(updated)
        updated
    }

    /** Several changes can be on their way: each starts from what is kept, not from what its caller saw. */
    private val records = Any()

    /** `null` leaves as it is; a new series comes with its volume. */
    fun updateShelf(
        given: ImportedBook,
        title: String? = null,
        series: String? = null,
        seriesIndexTenths: Int? = null,
        read: Boolean? = null,
        author: String? = null,
        coverAt: Long? = null,
    ): ImportedBook = synchronized(records) {
        val book = readRecord(given.directory) ?: given
        val cleanTitle = title?.trim()?.takeIf(String::isNotEmpty) ?: book.title
        val cleanSeries = series?.trim() ?: book.series
        val nextIndex = if (series != null) {
            if (cleanSeries.isEmpty()) null else seriesIndexTenths
        } else book.seriesIndexTenths
        val cleanAuthor = author?.trim() ?: book.author
        val updated = book.copy(
            title = cleanTitle,
            author = cleanAuthor,
            fileTitle = book.fileTitle ?: book.title.takeIf { cleanTitle != it },
            fileAuthor = book.fileAuthor ?: book.author.takeIf { cleanAuthor != it },
            series = cleanSeries,
            seriesIndexTenths = nextIndex,
            read = read ?: book.read,
            coverAt = coverAt ?: book.coverAt,
        )
        if (updated != book) writeRecord(updated)
        updated
    }

    fun delete(book: ImportedBook) {
        book.directory.deleteRecursively()
        places.edit { remove(book.positionKey) }
        passages.edit { remove(book.positionKey) }
    }

    /** Copies a book file and gives its ID. */
    suspend fun copyBook(from: InputStream, format: ImportFormat, target: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val limit = format.maxMiB.toLong() * 1024 * 1024
        val job = currentCoroutineContext()
        val buffer = ByteArray(64 * 1024)
        var total = 0L
        target.outputStream().use { to ->
            while (true) {
                job.ensureActive()
                val count = from.read(buffer)
                if (count < 0) break
                total += count
                if (total > limit) throw IOException("This ${format.name} exceeds the ${format.maxMiB} MiB import limit.")
                digest.update(buffer, 0, count)
                to.write(buffer, 0, count)
            }
            to.fd.sync()
        }
        return digest.digest().toHexString()
    }

    private fun inspect(
        directory: File,
        filename: String,
        format: ImportFormat,
        options: ImportOptions,
        extractCover: Boolean,
    ): ImportedBook {
        val path = File(directory, "book.${format.extension}").path
        val native = ReaderBook.open(path, options.encoding.native, options.language.native)
        try {
            val info = native.info()
            val language = options.language.language ?: info.bookLanguage()
            val displayName = filename.substringBeforeLast('.', filename).ifBlank { filename }
            val resolvedTitle = info.title.ifBlank { displayName }
            val detected = detectSeriesFromTitle(resolvedTitle)
            val record = ImportedBook(
                directory, filename, format, options, resolvedTitle, info.author,
                language, info.chapterCount.toInt(),
                info.contents.distinctBy { it.spine }.associate { it.spine.toInt() to it.label },
                series = detected?.series.orEmpty(),
                seriesIndexTenths = detected?.indexTenths,
            )
            if (extractCover) native.cover()?.let { bytes ->
                val written = record.coverFile.outputStream().use { writeBookImage(bytes, 384, it) }
                if (!written) record.coverFile.delete()
            }
            return record
        } finally {
            native.destroy()
        }
    }

    private fun readRecord(directory: File): ImportedBook? {
        try {
            val record = JSONObject(AtomicFile(File(directory, "metadata.json")).readFully().decodeToString())
            val chapters = record.getJSONArray("toc")
            return ImportedBook(
                directory, record.getString("filename"), ImportFormat.valueOf(record.getString("format")),
                ImportOptions(ImportLanguage.valueOf(record.getString("languageOverride")), ImportEncoding.valueOf(record.getString("encoding"))),
                record.getString("title"), record.getString("author"), BookLanguage.valueOf(record.getString("language")),
                record.getInt("chapterCount"),
                (0 until chapters.length()).associate {
                    val chapter = chapters.getJSONArray(it)
                    chapter.getInt(0) to chapter.getString(1)
                },
                series = record.optString("series", ""),
                seriesIndexTenths = if (record.has("seriesIndexTenths") && !record.isNull("seriesIndexTenths")) {
                    record.optInt("seriesIndexTenths")
                } else null,
                read = record.optBoolean("read", false),
                coverAt = record.optLong("coverAt", 0L),
                fileTitle = if (record.has("fileTitle")) record.getString("fileTitle") else null,
                fileAuthor = if (record.has("fileAuthor")) record.getString("fileAuthor") else null,
            ).takeIf { it.chapterCount > 0 && it.document.isFile }
        } catch (_: IOException) {
            return null
        } catch (_: JSONException) {
            return null
        } catch (_: IllegalArgumentException) {
            return null
        }
    }

    private fun writeRecord(record: ImportedBook) {
        val toc = JSONArray()
        record.chapterTitles.forEach { (spine, title) -> toc.put(JSONArray().put(spine).put(title)) }
        val data = JSONObject()
            .put("filename", record.filename)
            .put("format", record.format.name)
            .put("languageOverride", record.options.language.name)
            .put("encoding", record.options.encoding.name)
            .put("title", record.title)
            .put("author", record.author)
            .put("language", record.language.name)
            .put("chapterCount", record.chapterCount)
            .put("toc", toc)
            .put("series", record.series)
            .put("seriesIndexTenths", record.seriesIndexTenths ?: JSONObject.NULL)
            .put("read", record.read)
        if (record.coverAt != 0L) data.put("coverAt", record.coverAt)
        record.fileTitle?.let { data.put("fileTitle", it) }
        record.fileAuthor?.let { data.put("fileAuthor", it) }
        val file = AtomicFile(File(record.directory, "metadata.json"))
        val stream = file.startWrite()
        try {
            stream.write(data.toString().encodeToByteArray())
            file.finishWrite(stream)
        } catch (error: IOException) {
            file.failWrite(stream)
            throw error
        }
    }
}
