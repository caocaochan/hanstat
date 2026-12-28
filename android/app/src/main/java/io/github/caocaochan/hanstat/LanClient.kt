package io.github.caocaochan.hanstat

import android.os.SystemClock
import io.github.caocaochan.hanstat.readerbridge.DictException
import io.github.caocaochan.hanstat.readerbridge.SyncFilePart
import io.github.caocaochan.hanstat.readerbridge.SyncSink
import io.github.caocaochan.hanstat.readerbridge.SyncSource
import io.github.caocaochan.hanstat.readerbridge.syncJoinManifest
import io.github.caocaochan.hanstat.readerbridge.syncJoinPlan
import io.github.caocaochan.hanstat.readerbridge.syncSplitProposal
import io.github.caocaochan.hanstat.readerbridge.syncWire
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.Closeable
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import kotlin.concurrent.thread
import org.json.JSONArray
import org.json.JSONObject

/** The computer refused this phone, and why. */
internal class LanRejected(val reason: String, private val sentAt: Long) : IOException("The computer refused the sync ($reason).") {
    /** For the user, about the computer called [name]. */
    fun text(name: String): String = when (reason) {
        "clock" -> {
            val minutes = kotlin.math.abs(System.currentTimeMillis() - sentAt) / 60_000L
            val by = if (sentAt > 0L && minutes > 0L) "by $minutes minutes" else "too much"
            "The clocks of this phone and $name differ $by. Set the time automatically on both, then sync again."
        }
        "version" -> "The versions of 夜读 on this phone and $name don't fit together. Update both."
        "busy" -> "$name is still busy with another sync. Try again later."
        else -> "$name doesn't know this phone any more. Pair it again."
    }

    /** Trying again doesn't help before the user does something. */
    val needsUser: Boolean get() = reason != "busy"
}

/** Nothing answers at the address: the computer is off, 夜读 is closed there, or it is another network. */
internal class LanUnreachable(cause: IOException) : IOException(cause.message, cause)

/** One file could not be sent or received. The sync goes on. */
internal class SyncFileException(message: String) : IOException(message)

/** One TLS 1.3 connection (pinned cert or PAKE-bound cert capture). Closing the raw socket interrupts reads. */
internal class LanClient(
    private val host: String,
    private val port: Int,
    private val pin: ByteArray?,
    private val token: String = "",
    private val pinLabel: String = "QR code",
) : Closeable {
    constructor(code: LanCode) : this(code.host, code.port, code.pin, code.token, "QR code")

    companion object {
        /** The computer first collects what it has to offer. A new one says meanwhile that it is at work. */
        private const val ListTimeoutMs = 240_000

        /** A new computer is never silent for this long. */
        private const val SilenceMs = 60_000
        private const val BusyEveryMs = 5_000L

        /** How long the user may take to choose, and one step to save. */
        private const val BusyLimitMs = 1_200_000L
        private const val NewMaxFrame = 64 * 1024 * 1024

        fun forManualCode(host: String, port: Int): LanClient =
            LanClient(host, port, pin = null, token = "", pinLabel = "pairing code")
    }

    private val raw = Socket()
    private lateinit var connection: SSLSocket
    private lateinit var input: DataInputStream
    private lateinit var output: DataOutputStream

    @Volatile
    private var capturedCertFpHex: String? = null

    /** The messages the computer knows. 0 for an older app. */
    var wire = 0
        private set
    val isNew: Boolean get() = wire >= syncWire().toInt()

    @Volatile
    private var closed = false

    /** Until when this phone says that it is at work (elapsed time). */
    @Volatile
    private var busyUntil = 0L

    private fun openTls(connectTimeoutMs: Int) {
        try {
            raw.connect(InetSocketAddress(host, port), connectTimeoutMs)
        } catch (failure: IOException) {
            throw LanUnreachable(failure)
        }
        // For the handshake too. The first list may take longer.
        raw.soTimeout = maxOf(connectTimeoutMs, 8_000)
        val trust: X509TrustManager = if (pin != null) {
            PinnedPeer(pin, pinLabel)
        } else {
            CapturingPeer { fp -> capturedCertFpHex = fp }
        }
        val context = SSLContext.getInstance("TLS")
        context.init(null, arrayOf(trust), null)
        connection = (context.socketFactory.createSocket(raw, host, port, true) as SSLSocket)
        connection.enabledProtocols = arrayOf("TLSv1.3")
        connection.startHandshake()
        input = DataInputStream(BufferedInputStream(connection.inputStream))
        output = DataOutputStream(BufferedOutputStream(connection.outputStream))
    }

    private fun hello(deviceId: String?, deviceName: String?): JSONObject = JSONObject()
        .put("version", LanVersion)
        .put("wire", syncWire().toInt())
        .put("sent_at", System.currentTimeMillis())
        .put("app", BuildConfig.VERSION_NAME)
        .apply {
            if (!deviceId.isNullOrBlank()) put("device_id", deviceId)
            if (!deviceName.isNullOrBlank()) put("device_name", deviceName)
        }

    private fun readManifest(): LanManifest {
        connection.soTimeout = ListTimeoutMs
        val parts = mutableListOf(readText())
        while (JSONObject(parts.last()).optBoolean("more")) parts.add(readText())
        val manifest = JSONObject(bridge { syncJoinManifest(parts) }).manifest()
        wire = manifest.wire
        manifest.rejected?.let { throw LanRejected(it, manifest.sentAt) }
        if (isNew && !manifest.revoked) {
            connection.soTimeout = SilenceMs
            keepBusy()
        }
        return manifest
    }

    /** From now until the receipt: the computer hears that this phone is still there. */
    private fun keepBusy() {
        busyUntil = SystemClock.elapsedRealtime() + BusyLimitMs
        thread(name = "yedu-sync-busy", isDaemon = true) {
            val message = JSONObject().put("busy", "phone").toString()
            while (!closed && busyUntil != 0L) {
                Thread.sleep(BusyEveryMs)
                val failed = runCatching {
                    synchronized(output) {
                        if (!closed && SystemClock.elapsedRealtime() < busyUntil) writeText(message)
                    }
                }.isFailure
                if (failed) break
            }
        }
    }

    /**
     * Authenticate using a short 3-word danmei pairing code via SPEKE PAKE bound to the
     * desktop's TLS 1.3 leaf certificate fingerprint. Zero offline brute force, zero MITM.
     */
    fun connectWithCode(
        canonicalCode: String,
        deviceId: String? = null,
        deviceName: String? = null,
        wantPersistent: Boolean = true,
    ): LanManifest {
        // Compute client SPEKE ephemeral key before opening socket so server timeout isn't spent on modPow.
        val hs = LanPake.startClient(canonicalCode)
        openTls(8_000)
        val seenFp = capturedCertFpHex
            ?: throw javax.net.ssl.SSLException("The computer did not present a certificate.")
        write(
            hello(deviceId, deviceName)
                .put("token", "")
                .put("pake_pub", hs.clientPubHex)
                .put("want_persistent", wantPersistent),
        )

        val serverHello = read()
        val serverPub = serverHello.optString("pake_pub", "")
        val (clientMac, expectedServerMac) = try {
            hs.finish(seenFp, serverPub)
        } catch (e: IllegalArgumentException) {
            throw javax.net.ssl.SSLException(e.message ?: "Invalid pairing response from the computer.")
        }
        write(JSONObject().put("mac", clientMac))

        val verify = read()
        if (!verify.optBoolean("ok", false)) {
            val remaining = verify.optInt("remaining", -1)
            if (remaining == 0) {
                throw IOException("Too many wrong codes. Click “New code” on the computer and use that one.")
            }
            throw IOException("Wrong code. Check the 3 words on the computer and try again.")
        }
        val serverMac = verify.optString("mac", "")
        if (!LanPake.constantTimeEqualsHex(serverMac, expectedServerMac)) {
            throw javax.net.ssl.SSLException(
                "Could not verify the computer. Click “New code” there and try again.",
            )
        }

        val manifest = readManifest()
        val grant = manifest.persistent
        if (grant != null && !grant.certPin.equals(seenFp, ignoreCase = true)) {
            throw javax.net.ssl.SSLException("The computer’s certificate did not match the verified connection.")
        }
        return manifest
    }

    fun connect(
        deviceId: String? = null,
        deviceName: String? = null,
        wantPersistent: Boolean = false,
    ): LanManifest {
        openTls(7_000)
        // The token is sent only after the handshake proved possession of the pinned key.
        write(hello(deviceId, deviceName).put("token", token).put("want_persistent", wantPersistent))
        return readManifest()
    }

    fun connectPersistent(
        peerId: String,
        desktopId: String,
        secret: String,
        action: String = "sync",
        autoSync: Boolean = true,
        forget: Boolean = false,
        connectTimeoutMs: Int = 5_000,
        prefs: LanPeerSyncPrefs? = null,
        prefsAt: Long = 0L,
    ): LanManifest {
        openTls(connectTimeoutMs)
        val nonceBytes = ByteArray(16)
        SecureRandom().nextBytes(nonceBytes)
        val nonce = nonceBytes.toHexString()
        val timestamp = System.currentTimeMillis() / 1000L
        val message = lanPersistentAuthMessage(action, peerId, desktopId, timestamp, nonce)
        val hello = hello(null, null)
            .put("token", "")
            .put("peer_id", peerId)
            .put("timestamp", timestamp)
            .put("nonce", nonce)
            .put("auth_mac", hmacSha256Hex(secret, message))
            .put("auto_sync", autoSync)
            .put("forget", forget)
        if (prefs != null) hello.put("prefs", prefs.json()).put("prefs_at", prefsAt)
        write(hello)
        return readManifest()
    }

    fun confirm(proposal: LanProposal): LanPlan {
        if (!isNew) {
            write(proposal.json())
            return read().confirmedPlan(proposal)
        }
        for (part in bridge { syncSplitProposal(proposal.json().toString()) }) {
            synchronized(output) { writeText(part) }
        }
        val parts = mutableListOf(readText())
        while (JSONObject(parts.last()).optBoolean("more")) parts.add(readText())
        return JSONObject(bridge { syncJoinPlan(parts) }).confirmedPlan(proposal)
    }

    fun exchangeProgress(mask: Int, store: ProgressHistory, onProgress: (String) -> Unit = {}) {
        onProgress("Syncing progress history")
        store.drain()
        var peerOrigin = ""
        var pages = 0L
        var lastReport = 0L
        fun tick() {
            pages++
            val now = SystemClock.elapsedRealtime()
            if (now - lastReport >= 250L) {
                lastReport = now
                onProgress("Syncing progress history ($pages pages)")
            }
        }
        for (category in listOf(1, 2, 4, 8).filter { (mask and it) != 0 }) {
            while (true) {
                val chunk = read()
                if (chunk.optBoolean("done")) break
                val ack = store.receive(category, chunk)
                if (peerOrigin.isEmpty()) peerOrigin = ack.optString("origin")
                write(ack)
                tick()
            }
            var cursor = 0L
            while (true) {
                val chunk = store.page(category, cursor, skipOrigin = peerOrigin)
                write(chunk)
                if (chunk.optBoolean("done")) break
                require(read().getString("ack") == chunk.getString("checksum"))
                cursor = chunk.getLong("cursor")
                tick()
            }
        }
    }

    private fun writeBlobLocked(bytes: ByteArray) {
        val chunkSize = 1 shl 20
        var offset = 0
        while (offset < bytes.size) {
            val n = minOf(chunkSize, bytes.size - offset)
            output.writeInt(n)
            output.write(bytes, offset, n)
            offset += n
        }
        output.writeInt(0)
        output.flush()
    }

    /** Atomically writes a JSON text header and its binary blob under one lock so `keepBusy()` cannot interleave. */
    private fun writeTextAndBlob(text: String, bytes: ByteArray) {
        synchronized(output) {
            writeText(text)
            writeBlobLocked(bytes)
        }
    }

    private fun writeWithBlob(message: JSONObject, bytes: ByteArray) {
        writeTextAndBlob(message.toString(), bytes)
    }

    private fun readBlob(maxBytes: Long): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        var total = 0L
        while (true) {
            val size = input.readInt()
            if (size == 0) return out.toByteArray()
            if (size !in 1..(4 shl 20) || total + size > maxBytes) {
                throw IOException("Review sync payload exceeded size limit.")
            }
            val buf = ByteArray(size)
            input.readFully(buf)
            out.write(buf)
            total += size
        }
    }

    /** Bidirectional LAN Review exchange matching `hanstat_review::sync::exchange_lan` (client side). */
    fun exchangeReview(mask: Int, dir: File): Pair<Int, Int> {
        if ((mask and 1) == 0) return 0 to 0
        val syncMedia = (mask and 2) != 0
        val local = io.github.caocaochan.hanstat.readerbridge.reviewLanPrepare(dir.path, syncMedia)

        // 1. Handshake & state blobs (desktop speaks first).
        val peerHello = read()
        if (peerHello.optString("kind") != "review_hello") {
            throw IOException("Unexpected review sync handshake.")
        }
        val peerStateZst = readBlob(128L shl 20)
        writeTextAndBlob(local.helloJson, local.stateZst)

        // 2. Receive desktop review packs, then send phone review packs.
        val incomingPacks = mutableListOf<ByteArray>()
        while (true) {
            val msg = read()
            when (msg.optString("kind")) {
                "review_pack" -> incomingPacks.add(readBlob(64L shl 20))
                "review_packs_done" -> break
                else -> throw IOException("Unexpected review pack message.")
            }
        }
        val peerBucketsJson = (peerHello.optJSONArray("buckets") ?: JSONArray()).toString()
        val outgoingPacks = io.github.caocaochan.hanstat.readerbridge.reviewLanExportPacks(
            dir.path,
            local.device,
            local.bucketsJson,
            peerBucketsJson,
        )
        for (pack in outgoingPacks) {
            writeWithBlob(JSONObject().put("kind", "review_pack"), pack)
        }
        write(JSONObject().put("kind", "review_packs_done"))

        // 3. Merge peer state and incoming review packs into local review.db.
        val merged = JSONObject(
            io.github.caocaochan.hanstat.readerbridge.reviewLanMerge(dir.path, peerStateZst, incomingPacks),
        )
        val mergedItems = merged.optInt("total", 0)
        var mediaDownloaded = 0

        // 4. Media exchange (only when bit 2 is agreed).
        if (syncMedia) {
            val peerMediaArr = peerHello.optJSONArray("media") ?: JSONArray()
            val peerOffered = hashSetOf<String>()
            for (i in 0 until peerMediaArr.length()) {
                val h = peerMediaArr.optJSONObject(i)?.optString("hash").orEmpty()
                if (h.length == 64) peerOffered.add(h)
            }
            val peerWantsMsg = read()
            val peerWants = buildList {
                val arr = peerWantsMsg.optJSONArray("hashes")
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val h = arr.optString(i)
                        if (h.length == 64) add(h)
                    }
                }
            }
            val myWants = io.github.caocaochan.hanstat.readerbridge.reviewMediaNeeded(dir.path)
                .filter { it in peerOffered }
            write(JSONObject().put("kind", "review_media_want").put("hashes", JSONArray(myWants)))

            // Receive desktop media first.
            while (true) {
                val msg = read()
                when (msg.optString("kind")) {
                    "review_media_file" -> {
                        val hash = msg.optString("hash")
                        val ending = msg.optString("ending")
                        val bytes = readBlob(50_000_000L)
                        val stored = runCatching {
                            io.github.caocaochan.hanstat.readerbridge.reviewMediaStore(dir.path, hash, ending, bytes)
                        }.getOrDefault(false)
                        if (stored) {
                            mediaDownloaded++
                        }
                    }
                    "review_media_done" -> break
                    else -> throw IOException("Unexpected review media message.")
                }
            }

            // Send media wanted by desktop.
            val localMediaArr = JSONArray(local.mediaJson)
            val localEnding = HashMap<String, String>()
            for (i in 0 until localMediaArr.length()) {
                val o = localMediaArr.optJSONObject(i) ?: continue
                localEnding[o.optString("hash")] = o.optString("ending")
            }
            for (h in peerWants) {
                val ending = localEnding[h] ?: continue
                val bytes = runCatching {
                    io.github.caocaochan.hanstat.readerbridge.reviewMediaRead(dir.path, h)
                }.getOrNull() ?: continue
                writeWithBlob(JSONObject().put("kind", "review_media_file").put("hash", h).put("ending", ending), bytes)
            }
            write(JSONObject().put("kind", "review_media_done"))
        }
        return mergedItems to mediaDownloaded
    }

    /**
     * Receive the next file, or the folder of a dictionary, into [root]. A [SyncFileException] is about
     * this file only; what comes after it can still be read.
     */
    fun receive(root: File, key: String, stamp: String, bytes: Long, onBytes: (Long) -> Unit): File {
        busyUntil = busyUntil.coerceAtLeast(SystemClock.elapsedRealtime() + BusyLimitMs)
        if (!isNew) return receiveOld(root, bytes, onBytes)
        val head = read()
        if (head.optString("key") != key) throw IOException("The computer sent another file than agreed.")
        head.optString("error").takeIf { it.isNotEmpty() }?.let { throw SyncFileException(it) }
        val files = head.optJSONArray("files") ?: JSONArray()
        val parts = List(files.length()) { i ->
            files.getJSONObject(i).let { SyncFilePart(it.getString("name"), it.getLong("bytes").toULong()) }
        }
        val offset = head.optLong("offset")
        return SyncSink.open(root.path, key, stamp, parts, offset.toULong()).use { sink ->
            onBytes(offset)
            while (true) {
                val size = input.readInt()
                if (size == 0) break
                if (size !in 1..(4 shl 20)) throw IOException("Invalid sync message size.")
                val piece = ByteArray(size)
                input.readFully(piece)
                sink.write(piece)
                onBytes(size.toLong())
            }
            val end = read()
            end.optString("error").takeIf { it.isNotEmpty() }?.let { throw SyncFileException(it) }
            try {
                File(sink.finish(end.optString("sha256")))
            } catch (failure: Exception) {
                throw SyncFileException(failure.message ?: "The file did not arrive whole.")
            }
        }
    }

    private fun receiveOld(root: File, bytes: Long, onBytes: (Long) -> Unit): File {
        val file = File(root.apply { mkdirs() }, "received")
        var failed: IOException? = null
        val out = try {
            file.outputStream()
        } catch (failure: IOException) {
            failed = failure
            null
        }
        val source = IncomingBook(input, bytes)
        val buffer = ByteArray(64 * 1024)
        out.use {
            while (true) {
                val count = source.read(buffer)
                if (count < 0) break
                // All of it has to be read, also if this phone has no room for it.
                if (failed == null) {
                    try {
                        out?.write(buffer, 0, count)
                    } catch (failure: IOException) {
                        failed = failure
                    }
                }
                onBytes(count.toLong())
            }
        }
        failed?.let {
            file.delete()
            throw SyncFileException(bookError(it))
        }
        return file
    }

    fun downloaded(receipt: LanReceipt) {
        busyUntil = 0L
        write(receipt.json())
    }

    /** Send a file or a dictionary's folder from [offset], which is what the computer has of it. */
    fun send(key: String, path: File, bytes: Long, offset: Long, onBytes: (Long) -> Unit) {
        if (!isNew) {
            sendOld(path, bytes, onBytes)
            return
        }
        val source = try {
            SyncSource.open(path.path)
        } catch (failure: Exception) {
            write(JSONObject().put("key", key).put("error", failure.message ?: "The file could not be read."))
            throw SyncFileException(failure.message ?: "The file could not be read.")
        }
        source.use {
            val from = if (offset < source.bytes().toLong()) offset else 0L
            bridge { source.skip(from.toULong()) }
            val files = JSONArray(source.parts().map { JSONObject().put("name", it.name).put("bytes", it.bytes.toLong()) })
            write(JSONObject().put("key", key).put("offset", from).put("files", files))
            onBytes(from)
            var failed: Exception? = null
            while (true) {
                val piece = try {
                    source.read()
                } catch (failure: Exception) {
                    failed = failure
                    ByteArray(0)
                }
                synchronized(output) {
                    output.writeInt(piece.size)
                    output.write(piece)
                }
                if (piece.isEmpty()) break
                onBytes(piece.size.toLong())
            }
            write(
                JSONObject()
                    .put("sha256", if (failed == null) bridge { source.finish() } else "")
                    .put("error", failed?.let { it.message ?: "The file could not be read." }.orEmpty()),
            )
            failed?.let { throw SyncFileException(it.message ?: "The file could not be read.") }
        }
    }

    /** An older computer counts on exactly the bytes that were offered. */
    private fun sendOld(file: File, bytes: Long, onBytes: (Long) -> Unit) {
        if (!file.isFile || file.length() != bytes) throw IOException("${file.name} changed during the sync. Sync again.")
        file.inputStream().use { input ->
            val source = IncomingBook(input, bytes)
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val count = source.read(buffer)
                if (count < 0) break
                output.write(buffer, 0, count)
                onBytes(count.toLong())
            }
        }
        output.flush()
    }

    fun finish(plan: LanPlan, uploadedSessions: Int = 0): LanReceipt =
        read().receipt(plan.upload, plan.uploadSettings, if (plan.uploadSessions) uploadedSessions else 0)

    private fun read(): JSONObject = JSONObject(readText())

    /** The next message. Skips the ones that only say that the computer is at work. */
    private fun readText(): String {
        while (true) {
            val bytes = input.readInt()
            if (bytes !in 1..NewMaxFrame) throw IOException("Invalid sync message size.")
            val frame = ByteArray(bytes)
            input.readFully(frame)
            val text = frame.decodeToString(throwOnInvalidSequence = true)
            if (!text.startsWith("{\"busy\":")) return text
        }
    }

    private fun write(message: JSONObject) = synchronized(output) { writeText(message.toString()) }

    private fun writeText(message: String) {
        val bytes = message.encodeToByteArray()
        if (bytes.size > if (isNew) NewMaxFrame else MaxLanFrame) throw IOException("Too much for one sync message.")
        output.writeInt(bytes.size)
        output.write(bytes)
        output.flush()
    }

    private inline fun <T> bridge(block: () -> T): T = try {
        block()
    } catch (failure: DictException) {
        throw IOException(failure.message ?: "The sync message could not be read.")
    }

    override fun close() {
        closed = true
        raw.close()
    }
}

/** Read exactly one file from the wire without consuming the next frame. */
internal class IncomingBook(private val input: InputStream, private var remaining: Long) : InputStream() {
    override fun read(): Int {
        if (remaining == 0L) return -1
        val value = input.read()
        if (value < 0) throw EOFException("Book transfer ended early.")
        remaining--
        return value
    }

    override fun read(bytes: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (remaining == 0L) return -1
        val count = input.read(bytes, offset, minOf(length.toLong(), remaining).toInt())
        if (count < 0) throw EOFException("Book transfer ended early.")
        remaining -= count
        return count
    }
}

private class PinnedPeer(
    private val pin: ByteArray,
    private val label: String = "QR code",
) : X509TrustManager {
    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()

    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        throw CertificateException("Client authentication is not supported.")
    }

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        val leaf = chain?.firstOrNull() ?: throw CertificateException("The computer did not present a certificate.")
        leaf.checkValidity()
        val digest = MessageDigest.getInstance("SHA-256").digest(leaf.encoded)
        if (!MessageDigest.isEqual(pin, digest)) throw CertificateException("The computer’s certificate did not match the $label.")
    }
}

/**
 * Captures the server's leaf certificate SHA-256 fingerprint during TLS handshake so SPEKE PAKE
 * can cryptographically bind key confirmation to that exact certificate (preventing MITM).
 */
private class CapturingPeer(
    private val onFingerprint: (String) -> Unit,
) : X509TrustManager {
    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()

    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        throw CertificateException("Client authentication is not supported.")
    }

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        val leaf = chain?.firstOrNull() ?: throw CertificateException("The computer did not present a certificate.")
        leaf.checkValidity()
        val digest = MessageDigest.getInstance("SHA-256").digest(leaf.encoded)
        onFingerprint(digest.toHexString())
    }
}
