package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Build
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.TextAlign
import java.io.OutputStream
import kotlin.math.max
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

internal data class ChapterIllustration(
    val offset: Int,
    val bitmap: Bitmap,
    val inline: Boolean,
    val fitPage: Boolean,
)

internal data class ParagraphLayout(
    val heading: Boolean = false,
    val align: TextAlign = TextAlign.START,
    val indent: Boolean = true,
    val quote: Boolean = false,
    val breakBefore: Boolean = false,
)

internal data class ContentsPoint(val entryIndex: Int, val utf16Offset: Int)

/** UTF-16 boundaries taken from the same source string as the Rust chapter tree. */
internal class ImportedChapter(
    val starts: List<Int>,
    val raw: String,
    val illustration: Bitmap?,
    val illustrations: List<ChapterIllustration> = emptyList(),
    val rules: List<Int> = emptyList(),
    val paragraphStyles: Map<Int, ParagraphLayout> = emptyMap(),
) {
    private val sourceLength = raw.length
    // At and beyond each low surrogate, the UTF-16 offset exceeds the Rust offset by one.
    private val lowSurrogates = raw.indices.filter { raw[it].isLowSurrogate() }.toIntArray()

    fun sourceOffset(utf16: Int): UInt {
        val offset = utf16.coerceIn(0, sourceLength)
        val found = lowSurrogates.binarySearch(offset)
        val extra = if (found >= 0) found + 1 else -found - 1
        return (offset - extra).toUInt()
    }
}

internal class NativeBookSession(val reader: ReaderBook, private val cachePrefix: String = "") {
    val contents = reader.info().contents
    private val searchLock = Mutex()
    private val chapterLock = Any()
    @Volatile
    private var lastResumed: Pair<SourcePosition, ReaderPosition>? = null

    suspend fun find(term: String, limit: Int) = searchLock.withLock { reader.find(term, limit.toUInt()) }

    fun contentsIndex(position: ReaderPosition): Int = contents.indexOfLast { entry ->
        val spine = entry.spine.toInt()
        if (spine != position.chapter) return@indexOfLast spine < position.chapter
        val fragment = entry.fragment ?: return@indexOfLast true
        val offset = runCatching { reader.fragmentOffset(entry.spine, fragment) }.getOrNull()
        offset != null && offset.toInt() <= position.offset
    }

    fun contentsPoints(chapter: Int): List<ContentsPoint> = buildList {
        val previous = contents.indexOfLast { it.spine.toInt() < chapter }
        if (previous >= 0) add(ContentsPoint(previous, 0))
        for (index in previous + 1 until contents.size) {
            val entry = contents[index]
            if (entry.spine.toInt() != chapter) break
            val fragment = entry.fragment
            val offset = if (fragment == null) 0u else reader.fragmentOffset(entry.spine, fragment)
            if (offset != null) add(ContentsPoint(index, offset.toInt()))
        }
    }

    fun resume(position: SourcePosition?): ReaderPosition {
        if (position == null) return ReaderPosition(0)
        if (position.source == 0u) return ReaderPosition(position.spine.toInt(), 0)
        lastResumed?.takeIf { it.first == position }?.let { return it.second }
        val offset = reader.utf16Offset(position)?.toInt() ?: 0
        return ReaderPosition(position.spine.toInt(), offset).also { lastResumed = position to it }
    }

    fun cachedChapter(spine: Int): ReaderChapter? {
        if (cachePrefix.isEmpty()) return null
        val key = "$cachePrefix#$spine"
        return synchronized(chapterCache) { chapterCache[key] }
    }

    fun chapter(title: String, spine: Int): ReaderChapter {
        val key = if (cachePrefix.isNotEmpty()) "$cachePrefix#$spine" else ""
        if (key.isNotEmpty()) {
            synchronized(chapterCache) {
                chapterCache[key]?.let { return it }
            }
        }
        val built = synchronized(chapterLock) { buildChapter(title, spine) }
        if (key.isNotEmpty()) {
            synchronized(chapterCache) {
                chapterCache[key] = built
                while (chapterCache.size > 6) {
                    val oldest = chapterCache.keys.firstOrNull() ?: break
                    chapterCache.remove(oldest)
                }
            }
        }
        return built
    }

    private fun buildChapter(title: String, spine: Int): ReaderChapter {
        val chapter = reader.chapter(spine.toUInt())
        val starts = mutableListOf<Int>()
        val paragraphs = mutableListOf<String>()
        var start = 0
        while (start < chapter.text.length) {
            val stop = chapter.text.indexOf('\u0000', start).takeIf { it >= 0 } ?: chapter.text.length
            if (start < stop) {
                starts.add(start)
                paragraphs.add(chapter.text.substring(start, stop))
            }
            start = stop + 1
        }
        val readings = mutableMapOf<Int, MutableList<ReaderRuby>>()
        for (ruby in chapter.ruby) {
            val baseStart = ruby.start.toInt()
            val baseEnd = ruby.end.toInt()
            val found = starts.binarySearch(baseStart)
            val paragraph = if (found >= 0) found else -found - 2
            if (paragraph < 0 || baseEnd <= baseStart || baseEnd > starts[paragraph] + paragraphs[paragraph].length) continue
            readings.getOrPut(paragraph, ::mutableListOf).add(
                ReaderRuby(chapter.text.substring(baseStart, baseEnd), ruby.reading, baseStart - starts[paragraph]),
            )
        }
        val image = if (paragraphs.isEmpty()) {
            chapter.images.firstNotNullOfOrNull { image ->
                reader.image(image.path)?.let { decodeBookBitmap(it, 1536) }
            }
        } else null
        val mixedImages = if (paragraphs.isNotEmpty() && chapter.images.isNotEmpty()) {
            val decodedByPath = HashMap<String, Bitmap?>()
            val out = mutableListOf<ChapterIllustration>()
            var budget = 16 * 1024 * 1024
            for (img in chapter.images) {
                if (out.size >= 16) break
                val bmp = decodedByPath.getOrPut(img.path) {
                    if (budget <= 0) return@getOrPut null
                    reader.image(img.path)?.let { raw ->
                        decodeBookBitmap(raw, 1024)?.let { decoded ->
                            val bytes = decoded.allocationByteCount
                            if (bytes <= budget) {
                                budget -= bytes
                                decoded
                            } else {
                                decoded.recycle()
                                null
                            }
                        }
                    }
                }
                if (bmp != null) {
                    out.add(ChapterIllustration(img.offset.toInt(), bmp, img.inline, img.fitPage))
                }
            }
            out
        } else emptyList()
        val paragraphStyles = buildMap {
            for (style in chapter.paragraphs) {
                val idx = starts.binarySearch(style.start.toInt())
                if (idx >= 0) {
                    put(idx, ParagraphLayout(style.heading, style.align, style.indent, style.quote, style.breakBefore))
                }
            }
        }
        val rules = chapter.rules.map { it.toInt() }
        return ReaderChapter(
            title, paragraphs, readings,
            source = ImportedChapter(starts, chapter.text, image, mixedImages, rules, paragraphStyles),
        )
    }

    companion object {
        private val chapterCache = LinkedHashMap<String, ReaderChapter>(8, 0.75f, true)

        fun evict(prefix: String) {
            synchronized(chapterCache) {
                chapterCache.keys.removeAll { it.startsWith(prefix) }
            }
        }
    }
}

/** Decode raster artwork directly to an in-memory Bitmap bounded to maxSide. */
internal fun decodeBookBitmap(bytes: ByteArray, maxSide: Int): Bitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    val longest = max(options.outWidth, options.outHeight)
    if (options.outWidth <= 0 || options.outHeight <= 0) return null
    var sample = 1
    while (longest / sample > maxSide) sample *= 2
    options.inSampleSize = sample
    options.inJustDecodeBounds = false
    options.inPreferredConfig = Bitmap.Config.ARGB_8888
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
}

/** Decode raster artwork at a bounded size and write compressed WebP bytes (e.g. for book covers). */
@Suppress("DEPRECATION")
internal fun writeBookImage(bytes: ByteArray, maxSide: Int, output: OutputStream): Boolean {
    val image = decodeBookBitmap(bytes, maxSide) ?: return false
    try {
        val format = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
        return image.compress(format, 88, output)
    } finally {
        image.recycle()
    }
}
