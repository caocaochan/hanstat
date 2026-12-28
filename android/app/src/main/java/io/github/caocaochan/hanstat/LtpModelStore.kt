package io.github.caocaochan.hanstat

import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.loadLtpModel
import io.github.caocaochan.hanstat.readerbridge.ltpModelLoaded
import io.github.caocaochan.hanstat.readerbridge.ltpModelSpec
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/** Where the LTP Chinese segmenter model is, and whether it is ready. */
internal sealed interface LtpModelState {
    data object Missing : LtpModelState
    data class Downloading(val fraction: Float) : LtpModelState
    data object Loading : LtpModelState
    data object Ready : LtpModelState
    data class Failed(val message: String) : LtpModelState
}

/**
 * The desktop's LTP model (`cws_model.bin`, 32 MB, pinned by SHA-256), kept in
 * app-private storage. Chinese analysis uses it once loaded, so counts match
 * the desktop; until then it falls back to jieba through the same pipeline.
 */
internal class LtpModelStore(context: Context) {
    private val spec by lazy { ltpModelSpec() }
    private val dir = File(context.filesDir, "models")
    val file: File by lazy { File(dir, spec.fileName) }
    val sizeBytes: Long get() = spec.size.toLong()

    fun isDownloaded(): Boolean = file.isFile && file.length() == sizeBytes

    fun isLoaded(): Boolean = ltpModelLoaded()

    /** Load the downloaded model (blocking; call off the main thread). */
    fun load() {
        loadLtpModel(file.path)
    }

    /** Download and verify the model, then move it into place (blocking). */
    suspend fun download(onProgress: (Float) -> Unit) {
        dir.mkdirs()
        val part = File(dir, "${spec.fileName}.part")
        downloadVerified(spec.url, sizeBytes, spec.sha256, part, onProgress)
        if (!part.renameTo(file)) {
            part.delete()
            throw IOException("Could not save the model.")
        }
    }

    fun diskSizeBytes(): Long = if (file.isFile) file.length() else 0L

    fun remove() {
        file.delete()
    }
}

/**
 * Download [url] to [part], checking its size and SHA-256; [part] is deleted
 * on any failure. Cancellable between reads.
 */
internal suspend fun downloadVerified(
    url: String,
    sizeBytes: Long,
    sha256: String,
    part: File,
    onProgress: (Float) -> Unit,
) {
    val digest = MessageDigest.getInstance("SHA-256")
    var total = 0L
    val conn = (URL(url).openConnection() as HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 30_000
        instanceFollowRedirects = true
        setRequestProperty("User-Agent", "Yedu-Android")
    }
    try {
        val code = conn.responseCode
        if (code !in 200..299) throw IOException("The model server returned HTTP $code.")
        val buf = ByteArray(64 * 1024)
        conn.inputStream.use { input ->
            part.outputStream().use { out ->
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > sizeBytes) throw IOException("The download is larger than the model.")
                    digest.update(buf, 0, n)
                    out.write(buf, 0, n)
                    onProgress(total.toFloat() / sizeBytes)
                }
                out.fd.sync()
            }
        }
    } catch (err: Exception) {
        part.delete()
        throw err
    } finally {
        conn.disconnect()
    }
    val sha = digest.digest().joinToString("") { "%02x".format(it) }
    if (total != sizeBytes || !sha.equals(sha256, ignoreCase = true)) {
        part.delete()
        throw IOException("The downloaded model failed its checksum.")
    }
}
