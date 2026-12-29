package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.DropboxAnswer
import io.github.caocaochan.hanstat.readerbridge.DropboxHeader
import io.github.caocaochan.hanstat.readerbridge.DropboxHost
import io.github.caocaochan.hanstat.readerbridge.SyncCloudException
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Job

/** The network for the shared Dropbox client, for as long as [job] is active. */
internal class DropboxHttp(val job: Job, private val report: (SyncProgress) -> Unit = {}) : DropboxHost {
    /** What ends each running request. Small files are fetched several at once. */
    private val open = java.util.concurrent.ConcurrentHashMap<Any, () -> Unit>()

    override fun post(url: String, headers: List<DropboxHeader>, body: ByteArray, seconds: UInt, max: ULong): DropboxAnswer {
        val request = Any()
        try {
            return send(url, headers.associate { it.name to it.value }, body, seconds.toLong(), max.toLong()) { open[request] = it }
        } catch (failure: Exception) {
            throw SyncCloudException.Failed(failure.message ?: failure.javaClass.simpleName)
        } finally {
            open.remove(request)
        }
    }

    override fun cancelled(): Boolean = !job.isActive

    override fun progress(sends: Boolean, what: String, done: ULong, total: ULong) =
        report(SyncProgress(if (sends) SyncStep.Sending else SyncStep.Receiving, what, done.toLong(), total.toLong()))

    /** End the running requests. Not on the main thread. */
    fun close() {
        open.values.forEach { end -> runCatching(end) }
    }

    companion object {
        /** Tests put another Dropbox here. */
        @Volatile
        var send: (String, Map<String, String>, ByteArray, Long, Long, (() -> Unit) -> Unit) -> DropboxAnswer = ::https

        private val clock = ScheduledThreadPoolExecutor(1) { Thread(it, "dropbox-timeout").apply { isDaemon = true } }
            .apply { removeOnCancelPolicy = true }

        private fun https(
            url: String, headers: Map<String, String>, body: ByteArray, seconds: Long, max: Long, opened: (() -> Unit) -> Unit,
        ): DropboxAnswer {
            val conn = URL(url).openConnection() as HttpURLConnection
            opened(conn::disconnect)
            // Neither the time to connect nor the one to read covers a line that takes no more data.
            val late = clock.schedule({ runCatching { conn.disconnect() } }, seconds, TimeUnit.SECONDS)
            try {
                conn.requestMethod = "POST"
                conn.connectTimeout = 15_000
                conn.readTimeout = 60_000
                conn.doOutput = true
                for ((k, v) in headers) conn.setRequestProperty(k, v)
                conn.setFixedLengthStreamingMode(body.size)
                conn.outputStream.use { it.write(body) }
                val status = conn.responseCode
                val answer = if (status in 200..299) conn.inputStream else conn.errorStream
                val bytes = answer?.use { read(it, max) } ?: ByteArray(0)
                return DropboxAnswer(
                    status.toUShort(), bytes, conn.getHeaderField("Retry-After")?.trim()?.toULongOrNull(), conn.getHeaderField("Date"),
                )
            } finally {
                late.cancel(false)
                conn.disconnect()
            }
        }

        private fun read(from: InputStream, max: Long): ByteArray {
            val out = ByteArrayOutputStream()
            val part = ByteArray(64 * 1024)
            while (true) {
                val n = from.read(part)
                if (n < 0) return out.toByteArray()
                if (out.size() + n > max) throw IOException("The answer is too long.")
                out.write(part, 0, n)
            }
        }
    }
}
