package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Build
import android.util.Base64
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.ByteArrayOutputStream
import java.io.OutputStream
import kotlin.math.max
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** UTF-16 boundaries taken from the same source string as the Rust chapter tree. */
internal class ImportedChapter(
    val starts: List<Int>,
    text: String,
    val illustration: String?,
) {
    private val sourceLength = text.length
    // At and beyond each low surrogate, the UTF-16 offset exceeds the Rust offset by one.
    private val lowSurrogates = text.indices.filter { text[it].isLowSurrogate() }.toIntArray()

    fun sourceOffset(utf16: Int): UInt {
        val offset = utf16.coerceIn(0, sourceLength)
        val found = lowSurrogates.binarySearch(offset)
        val extra = if (found >= 0) found + 1 else -found - 1
        return (offset - extra).toUInt()
    }
}

internal class NativeBookSession(val reader: ReaderBook) {
    val contents = reader.info().contents
    private val searchLock = Mutex()

    suspend fun find(term: String, limit: Int) = searchLock.withLock { reader.find(term, limit.toUInt()) }

    fun resume(position: SourcePosition?): ReaderPosition {
        if (position == null) return ReaderPosition(0)
        val offset = reader.utf16Offset(position)?.toInt() ?: 0
        return ReaderPosition(position.spine.toInt(), offset)
    }

    fun chapter(title: String, spine: Int): ReaderChapter {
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
                reader.image(image.path)?.let { encoded ->
                    val webp = ByteArrayOutputStream()
                    if (writeBookImage(encoded, 1536, webp)) Base64.encodeToString(webp.toByteArray(), Base64.NO_WRAP)
                    else null
                }
            }
        } else null
        return ReaderChapter(title, paragraphs, readings, source = ImportedChapter(starts, chapter.text, image))
    }
}

/** Decode raster artwork at a bounded size and pass only re-encoded pixels to WebView. */
@Suppress("DEPRECATION")
internal fun writeBookImage(bytes: ByteArray, maxSide: Int, output: OutputStream): Boolean {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    val longest = max(options.outWidth, options.outHeight)
    if (options.outWidth <= 0 || options.outHeight <= 0) return false
    var sample = 1
    while (longest / sample > maxSide) sample *= 2
    options.inSampleSize = sample
    options.inJustDecodeBounds = false
    val image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return false
    try {
        val format = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
        return image.compress(format, 88, output)
    } finally {
        image.recycle()
    }
}
