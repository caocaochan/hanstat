package io.github.caocaochan.hanstat

import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.installSudachiModel
import io.github.caocaochan.hanstat.readerbridge.loadSudachiModel
import io.github.caocaochan.hanstat.readerbridge.sudachiModelLoaded
import io.github.caocaochan.hanstat.readerbridge.sudachiModelSpec
import io.github.caocaochan.hanstat.readerbridge.unloadSudachiModel
import java.io.File

/**
 * The desktop's SudachiDict core dictionary (`system_core.dic`, unpacked from
 * the pinned 77 MB ZIP by SHA-256), kept in app-private storage. Japanese book
 * analysis, reader highlights, generated furigana, lemma search, and context-ranked
 * dictionary lookups use it once loaded.
 */
internal class SudachiModelStore(context: Context) {
    private val spec by lazy { sudachiModelSpec() }
    private val dir = File(context.filesDir, "models/sudachidict-core-20261015")
    val file: File by lazy { File(dir, spec.dicName) }
    val zipSizeBytes: Long get() = spec.zipSize.toLong()
    val unpackedSizeBytes: Long get() = spec.dicSize.toLong()

    fun isDownloaded(): Boolean = file.isFile && file.length() == unpackedSizeBytes

    fun isLoaded(): Boolean = sudachiModelLoaded()

    /** Memory-map `system_core.dic` (blocking; call off the main thread). */
    fun load() {
        loadSudachiModel(file.path)
    }

    /** Download, checksum-verify, and unpack `system_core.dic` atomically via shared Rust unpacker. */
    suspend fun download(onProgress: (Float) -> Unit) {
        dir.mkdirs()
        val zipPart = File(dir, "${spec.fileName}.part")
        try {
            downloadVerified(spec.url, zipSizeBytes, spec.sha256, zipPart) { frac ->
                onProgress(frac * 0.85f)
            }
            installSudachiModel(zipPart.path, dir.path)
            onProgress(1f)
        } finally {
            zipPart.delete()
        }
    }

    fun diskSizeBytes(): Long = if (file.isFile) file.length() else 0L

    fun remove() {
        unloadSudachiModel()
        file.delete()
    }
}
