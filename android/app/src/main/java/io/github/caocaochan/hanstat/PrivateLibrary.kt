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
}

internal enum class ImportEncoding(val label: String, val native: TextEncoding, val wire: String) {
    Auto("Detect automatically", TextEncoding.AUTO, "auto"),
    Utf8("UTF-8", TextEncoding.UTF8, "utf8"),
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
    val clean = raw.trim()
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

private fun chineseSmallNumeral(s: String): Int? = when (s) {
    "一" -> 1; "二" -> 2; "三" -> 3; "四" -> 4; "五" -> 5
    "六" -> 6; "七" -> 7; "八" -> 8; "九" -> 9; "十" -> 10
    "十一" -> 11; "十二" -> 12; "十三" -> 13; "十四" -> 14; "十五" -> 15
    "十六" -> 16; "十七" -> 17; "十八" -> 18; "十九" -> 19; "二十" -> 20
    else -> null
}

/**
 * Extracts a series name and volume number (in tenths, e.g. 1.5 -> 15) from common
 * Chinese, Korean, and English book titles (matching desktop `series_index_tenths`).
 */
internal fun detectSeriesFromTitle(rawTitle: String): DetectedSeries? {
    val title = rawTitle.trim().removePrefix("《").removeSuffix("》").trim()
    if (title.length < 3) return null

    // 1. CJK volume markers anywhere with optional subtitle after colon/space:
    //    e.g. "百鬼夜行卷1：林投劫", "三体第2部 黑暗森林", "某某 第3册"
    val cjkMarker = Regex("""^(.+?)\s*(?:第\s*([0-9]+(?:\.[0-9])?|[一二三四五六七八九十]{1,2})\s*[卷部册冊集辑輯季]|([卷部册冊集辑輯])\s*([0-9]+(?:\.[0-9])?|[一二三四五六七八九十]{1,2}))(?:\s*[:：\-—·\s].*)?$""")
    cjkMarker.matchEntire(title)?.let { m ->
        val base = m.groupValues[1].trim().trimEnd('-', '—', '·', ':', '：', '(', '（')
        val numToken = m.groupValues[2].ifEmpty { m.groupValues[4] }
        val tenths = parseSeriesIndexTenths(numToken) ?: chineseSmallNumeral(numToken)?.times(10)
        if (base.length >= 2 && tenths != null) return DetectedSeries(base, tenths)
    }

    // 2. Korean volume suffix: "404호 호러맨스 1권", "어린 왕자 2권"
    val koVol = Regex("""^(.+?)\s+([0-9]+(?:\.[0-9])?)\s*권(?:\s*[:：\-—].*)?$""")
    koVol.matchEntire(title)?.let { m ->
        val base = m.groupValues[1].trim()
        val tenths = parseSeriesIndexTenths(m.groupValues[2])
        if (base.length >= 2 && tenths != null) return DetectedSeries(base, tenths)
    }

    // 3. Explicit Vol / Book / Part / # prefix: "Title Vol. 2", "Title Book 3", "Title #4"
    val explicitVol = Regex("""^(.+?)[\s,:\-—]+(?:vol\.?|volume|book|part|no\.?|#)\s*([0-9]+(?:\.[0-9])?)$""", RegexOption.IGNORE_CASE)
    explicitVol.matchEntire(title)?.let { m ->
        val base = m.groupValues[1].trim().trimEnd('-', '—', ':', '：')
        val tenths = parseSeriesIndexTenths(m.groupValues[2])
        if (base.length >= 2 && tenths != null) return DetectedSeries(base, tenths)
    }

    // 4. Trailing parenthesized number or 上/中/下: "某某(2)", "某某（上）", "某某 上"
    val parenNum = Regex("""^(.+?)\s*[(\[（【]\s*([0-9]+(?:\.[0-9])?)\s*[)\]）】]$""")
    parenNum.matchEntire(title)?.let { m ->
        val base = m.groupValues[1].trim()
        val tenths = parseSeriesIndexTenths(m.groupValues[2])
        if (base.length >= 2 && tenths != null) return DetectedSeries(base, tenths)
    }
    val shangXia = Regex("""^(.+?)(?:\s+|[(\[（【])([上中下])[)\]）】]?$""")
    shangXia.matchEntire(title)?.let { m ->
        val base = m.groupValues[1].trim()
        val tenths = when (m.groupValues[2]) {
            "上" -> 10
            "中" -> 20
            "下" -> 30
            else -> null
        }
        if (base.length >= 2 && tenths != null) return DetectedSeries(base, tenths)
    }

    // 5. Trailing space + small volume number: "药师少女的独语 1", "404호 호러맨스 2" (ignore 4-digit years)
    val trailingNum = Regex("""^(.+?)\s+([0-9]{1,3}(?:\.[0-9])?)$""")
    trailingNum.matchEntire(title)?.let { m ->
        val base = m.groupValues[1].trim()
        val tenths = parseSeriesIndexTenths(m.groupValues[2])
        if (base.length >= 2 && tenths != null && tenths <= 2000) return DetectedSeries(base, tenths)
    }

    return null
}

internal data class PendingImport(val uri: Uri, val filename: String, val format: ImportFormat)

internal fun ContentResolver.describeBook(uri: Uri): PendingImport {
    val name = query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0)?.takeIf(String::isNotBlank) else null
    } ?: uri.lastPathSegment?.substringAfterLast('/')?.takeIf(String::isNotBlank)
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
) {
    val id get() = directory.name
    val coverFile get() = File(directory, "cover.webp")
    val document get() = File(directory, "book.${format.extension}")
    val positionKey get() = "$id/${options.encoding.name}"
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
        coverTint = Color(0xFF415067),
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
    if (rev == null || rev.length != 64 || !rev.all { it in '0'..'9' || it in 'a'..'f' }) return history
    val next = history.filterNot { it == rev } + rev
    return if (next.size > MaxLanPlaceHistory) next.takeLast(MaxLanPlaceHistory) else next
}

internal data class ImportedPlace(
    val position: SourcePosition,
    val progress: Int,
    val openedAt: Long,
    val revision: String,
    val base: String?,
    val history: List<String> = emptyList(),
) {
    val portable get() = LanPlace(position, revision, base, history = history, updatedAt = openedAt)
}

internal fun newPlaceRevision(): String = (UUID.randomUUID().toString() + UUID.randomUUID()).replace("-", "")

/** One private folder per byte-identical edition. An incomplete staging folder never appears on the shelf. */
internal class PrivateLibrary(context: Context) {
    private val root = File(context.filesDir, "books")
    private val places = context.getSharedPreferences("book_places", Context.MODE_PRIVATE)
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
        return ImportedPlace(SourcePosition(spine, source), progress, opened, revision, base, history)
    }

    fun savePlace(book: ImportedBook, place: ImportedPlace, commit: Boolean = false) {
        val (spine, source) = place.position
        val histStr = place.history.takeLast(MaxLanPlaceHistory).joinToString(",")
        places.edit(commit = commit) {
            putString(book.positionKey, "$spine:$source:${place.progress}:${place.openedAt}:${place.revision}:${place.base.orEmpty()}:$histStr")
        }
    }

    fun clearPlace(book: ImportedBook, commit: Boolean = false) {
        places.edit(commit = commit) { remove(book.positionKey) }
    }

    suspend fun add(pick: PendingImport, options: ImportOptions): ImportedBook =
        importBook(pick.filename, pick.format, options, null) {
            resolver.openInputStream(pick.uri) ?: throw IOException("Android could not open this document.")
        }

    suspend fun receive(offer: LanOffer, input: IncomingBook, options: ImportOptions?): ImportedBook =
        importBook(offer.filename, offer.format, options ?: ImportOptions(), offer.id) { input }

    suspend fun addFile(file: File, filename: String, expectedId: String? = null): ImportedBook {
        val format = if (filename.endsWith(".txt", ignoreCase = true)) ImportFormat.TXT else ImportFormat.EPUB
        return importBook(filename, format, ImportOptions(), expectedId) { file.inputStream() }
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

    fun update(book: ImportedBook, options: ImportOptions): ImportedBook {
        val updated = inspect(book.directory, book.filename, book.format, options, extractCover = false).copy(
            series = book.series,
            seriesIndexTenths = book.seriesIndexTenths,
            read = book.read,
        )
        writeRecord(updated)
        return updated
    }

    fun updateShelf(
        book: ImportedBook,
        title: String? = null,
        series: String? = null,
        seriesIndexTenths: Int? = null,
        read: Boolean? = null,
    ): ImportedBook {
        val cleanTitle = title?.trim()?.takeIf(String::isNotEmpty) ?: book.title
        val cleanSeries = series?.trim() ?: book.series
        val nextIndex = if (series != null) {
            if (cleanSeries.isEmpty()) null else seriesIndexTenths ?: book.seriesIndexTenths
        } else book.seriesIndexTenths
        val updated = book.copy(
            title = cleanTitle,
            series = cleanSeries,
            seriesIndexTenths = nextIndex,
            read = read ?: book.read,
        )
        if (updated != book) writeRecord(updated)
        return updated
    }

    fun delete(book: ImportedBook) {
        book.directory.deleteRecursively()
        places.edit { remove(book.positionKey) }
    }

    private suspend fun copyBook(from: InputStream, format: ImportFormat, target: File): String {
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
            val language = options.language.language ?: when {
                info.korean -> BookLanguage.Korean
                info.traditional -> BookLanguage.Traditional
                else -> BookLanguage.Simplified
            }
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
