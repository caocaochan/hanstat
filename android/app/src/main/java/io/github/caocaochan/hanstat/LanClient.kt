package io.github.caocaochan.hanstat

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
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import org.json.JSONObject

/** One pinned TLS connection. Closing the raw socket also interrupts an outstanding read. */
internal class LanClient(private val code: LanCode) : Closeable {
    private val raw = Socket()
    private lateinit var connection: SSLSocket
    private lateinit var input: DataInputStream
    private lateinit var output: DataOutputStream

    fun connect(): LanManifest {
        raw.connect(InetSocketAddress(code.host, code.port), 7_000)
        raw.soTimeout = 7_000
        val trust = PinnedPeer(code.pin)
        val context = SSLContext.getInstance("TLS")
        context.init(null, arrayOf(trust), null)
        connection = (context.socketFactory.createSocket(raw, code.host, code.port, true) as SSLSocket)
        connection.enabledProtocols = arrayOf("TLSv1.3")
        connection.startHandshake()
        input = DataInputStream(BufferedInputStream(connection.inputStream))
        output = DataOutputStream(BufferedOutputStream(connection.outputStream))
        // The token is sent only after the handshake proved possession of the pinned key.
        write(JSONObject().put("version", LanVersion).put("token", code.token))
        val manifest = read().manifest()
        connection.soTimeout = 240_000
        return manifest
    }

    fun confirm(proposal: LanProposal): LanPlan {
        write(proposal.json())
        val plan = read().confirmedPlan(proposal)
        connection.soTimeout = 90_000
        return plan
    }

    fun incoming(bytes: Long): IncomingBook = IncomingBook(input, bytes)

    fun downloaded(receipt: LanReceipt) = write(receipt.json())

    fun upload(offer: LanOffer, file: File) {
        val bytes = offer.bytes ?: throw IOException("The book file was not offered.")
        file.inputStream().use { source ->
            val digest = MessageDigest.getInstance("SHA-256")
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val count = source.read(buffer)
                if (count < 0) break
                digest.update(buffer, 0, count)
            }
            if (source.channel.size() != bytes || digest.digest().toHexString() != offer.id) {
                throw IOException("A selected local book changed. Pair again.")
            }
            source.channel.position(0)
            val bounded = IncomingBook(source, bytes)
            bounded.copyTo(output, 64 * 1024)
        }
        output.flush()
    }

    fun finish(plan: LanPlan, uploadedSessions: Int = 0): LanReceipt =
        read().receipt(plan.upload, plan.uploadSettings, if (plan.uploadSessions) uploadedSessions else 0)

    private fun read(): JSONObject {
        val bytes = input.readInt()
        if (bytes !in 1..MaxLanFrame) throw IOException("Invalid sync message size.")
        val frame = ByteArray(bytes)
        input.readFully(frame)
        return JSONObject(frame.decodeToString(throwOnInvalidSequence = true))
    }

    private fun write(message: JSONObject) {
        val bytes = message.toString().encodeToByteArray()
        if (bytes.size > MaxLanFrame) throw IOException("Too many books in this transfer.")
        output.writeInt(bytes.size)
        output.write(bytes)
        output.flush()
    }

    override fun close() = raw.close()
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

private class PinnedPeer(private val pin: ByteArray) : X509TrustManager {
    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()

    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        throw CertificateException("Client authentication is not supported.")
    }

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        val leaf = chain?.firstOrNull() ?: throw CertificateException("The desktop did not present a certificate.")
        leaf.checkValidity()
        val digest = MessageDigest.getInstance("SHA-256").digest(leaf.encoded)
        if (!MessageDigest.isEqual(pin, digest)) throw CertificateException("The desktop certificate did not match the QR code.")
    }
}
