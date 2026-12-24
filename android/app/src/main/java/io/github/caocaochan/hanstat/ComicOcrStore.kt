package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import io.github.caocaochan.hanstat.readerbridge.ComicModelFile
import io.github.caocaochan.hanstat.readerbridge.ComicReader
import io.github.caocaochan.hanstat.readerbridge.ComicText
import io.github.caocaochan.hanstat.readerbridge.comicModelFiles
import java.io.File
import java.nio.ByteBuffer

/**
 * PP-OCRv6 for the text in comics: its models (31 MB, 14 MB for Korean, 23 MB for Japanese) in
 * app-private storage, and the engine while pages are being read.
 */
internal class ComicOcrStore(context: Context) {
    private val dir = File(context.filesDir, "models")
    private var reader: ComicReader? = null

    private fun ComicModelFile.file() = File(File(dir, folder), name)

    /** What [language] (a code such as `ja`) still needs; every language without one. */
    private fun missing(language: String?) =
        comicModelFiles(language).filter { it.file().length() != it.size.toLong() }

    fun isDownloaded(language: String? = null): Boolean = missing(language).isEmpty()

    /** Bytes still to be downloaded. */
    fun downloadBytes(language: String? = null): Long = missing(language).sumOf { it.size.toLong() }

    fun diskSizeBytes(): Long = comicModelFiles(null).sumOf { it.file().length() }

    /** Download what is missing, each file checked by size and SHA-256 before it gets its name. */
    suspend fun download(onProgress: (Float) -> Unit) {
        val files = missing(null)
        val total = files.sumOf { it.size.toLong() }
        var before = 0L
        for (model in files) {
            val file = model.file()
            file.parentFile?.mkdirs()
            val part = File("${file.path}.part")
            downloadVerified(model.url, model.size.toLong(), model.sha256, part) {
                onProgress((before + it * model.size.toLong()) / total)
            }
            if (!part.renameTo(file)) {
                part.delete()
                throw java.io.IOException("${file.name} could not be saved.")
            }
            before += model.size.toLong()
        }
        onProgress(1f)
    }

    /** The engine, or `null` until its models for [language] are downloaded. Loads them in about 0.3 s. */
    @Synchronized
    fun engine(language: String): ComicReader? {
        if (!isDownloaded(language)) return null
        return reader ?: ComicReader(dir.path).also { reader = it }
    }

    /**
     * The text of a picture that is no comic's page, in about a second (blocking; call off the main
     * thread). [picture] must be `ARGB_8888`; [language] is a code such as `ja`.
     */
    fun read(picture: Bitmap, language: String, rightToLeft: Boolean): ComicText {
        require(picture.config == Bitmap.Config.ARGB_8888) { "The picture must be ARGB_8888." }
        val pixels = ByteBuffer.allocate(picture.width * picture.height * 4)
        picture.copyPixelsToBuffer(pixels)
        val engine = checkNotNull(engine(language)) { "The text reader is not downloaded." }
        return engine.readPicture(picture.width.toUInt(), picture.height.toUInt(), pixels.array(), language, rightToLeft)
    }

    /** Give the engine's memory back; the next page loads it again in about 0.3 s. */
    @Synchronized
    fun unload() {
        reader?.close()
        reader = null
    }

    fun remove() {
        unload()
        // The engine puts files of its own beside them.
        comicModelFiles(null).mapTo(HashSet()) { it.folder }.forEach { File(dir, it).deleteRecursively() }
    }
}
