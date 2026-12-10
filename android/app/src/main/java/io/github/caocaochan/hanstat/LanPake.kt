package io.github.caocaochan.hanstat

import java.math.BigInteger
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * SPEKE (Simple Password Exponential Key Exchange) over RFC 3526 Group 14 (2048-bit MODP),
 * channel-bound to the desktop TLS 1.3 leaf certificate SHA-256 fingerprint.
 *
 * Byte-for-byte wire-compatible with `src/android_lan/pake.rs` on desktop.
 */
internal object LanPake {
    private const val MODP_2048_P_HEX =
        "ffffffffffffffffc90fdaa22168c234c4c6628b80dc1cd1" +
            "29024e088a67cc74020bbea63b139b22514a08798e3404dd" +
            "ef9519b3cd3a431b302b0a6df25f14374fe1356d6d51c245" +
            "e485b576625e7ec6f44c42e9a637ed6b0bff5cb6f406b7ed" +
            "ee386bfb5a899fa5ae9f24117c4b1fe649286651ece45b3d" +
            "c2007cb8a163bf0598da48361c55d39a69163fa8fd24cf5f" +
            "83655d23dca3ad961c62f356208552bb9ed529077096966d" +
            "670c354e4abc9804f1746c08ca18217c32905e462e36ce3b" +
            "e39e772c180e86039b2783a2ec07a28fb5c55df06f4c52c9" +
            "de2bcbf6955817183995497cea956ae515d2261898fa0510" +
            "15728e5a8aacaa68ffffffffffffffff"

    private const val GROUP_BYTES = 256
    private const val GROUP_HEX_LEN = GROUP_BYTES * 2
    private val HEX_RE = Regex("[0-9a-f]{$GROUP_HEX_LEN}")

    private val P = BigInteger(MODP_2048_P_HEX, 16)
    private val ONE = BigInteger.ONE
    private val TWO = BigInteger.valueOf(2L)
    private val P_MINUS_1 = P.subtract(ONE)
    private val P_MINUS_3 = P.subtract(BigInteger.valueOf(3L))
    private val Q = P_MINUS_1.shiftRight(1)

    internal class ClientHandshake(
        val clientPubHex: String,
        private val a: BigInteger,
    ) {
        fun finish(certFpHex: String, serverPubHex: String): Pair<String, String> {
            val serverPub = fromFixedHex(serverPubHex)
                ?: throw IllegalArgumentException("Invalid server PAKE key.")
            if (!isValidPublic(serverPub)) {
                throw IllegalArgumentException("Server PAKE key failed subgroup validation.")
            }
            val shared = serverPub.modPow(a, P)
            val sharedHex = toFixedHex(shared)
            return deriveMacs(certFpHex.lowercase(), clientPubHex, serverPubHex, sharedHex)
        }
    }

    fun startClient(canonicalCode: String): ClientHandshake {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        var a = BigInteger(1, bytes)
        if (a < TWO) a = a.add(TWO)
        return startClientWithExponent(canonicalCode, a)
    }

    internal fun startClientWithExponent(canonicalCode: String, a: BigInteger): ClientHandshake {
        val g = deriveGenerator(canonicalCode)
        val clientPub = g.modPow(a, P)
        return ClientHandshake(toFixedHex(clientPub), a)
    }

    internal fun deriveGenerator(canonicalCode: String): BigInteger {
        val buf = ByteArray(GROUP_BYTES)
        val prefix = "yedu-pake-v1-gen|".toByteArray(Charsets.UTF_8)
        val codeBytes = canonicalCode.toByteArray(Charsets.UTF_8)
        val sha = MessageDigest.getInstance("SHA-256")
        for (i in 0 until 8) {
            sha.reset()
            sha.update(prefix)
            sha.update(codeBytes)
            sha.update(i.toByte())
            val block = sha.digest()
            System.arraycopy(block, 0, buf, i * 32, 32)
        }
        val hRaw = BigInteger(1, buf)
        val h = hRaw.mod(P_MINUS_3).add(TWO)
        return h.modPow(TWO, P)
    }

    internal fun isValidPublic(value: BigInteger): Boolean =
        value > ONE && value < P_MINUS_1 && value.modPow(Q, P) == ONE

    internal fun toFixedHex(value: BigInteger): String {
        val raw = value.toByteArray()
        val padded = ByteArray(GROUP_BYTES)
        // BigInteger.toByteArray() may have a leading 0x00 sign byte when top bit is set.
        val srcStart = if (raw.size > GROUP_BYTES) raw.size - GROUP_BYTES else 0
        val len = raw.size - srcStart
        System.arraycopy(raw, srcStart, padded, GROUP_BYTES - len, len)
        return padded.toHexString()
    }

    internal fun fromFixedHex(hexStr: String): BigInteger? {
        if (!HEX_RE.matches(hexStr)) return null
        return BigInteger(1, hexStr.hexToByteArray())
    }

    internal fun deriveMacs(
        certFpHex: String,
        clientPubHex: String,
        serverPubHex: String,
        sharedHex: String,
    ): Pair<String, String> {
        val sha = MessageDigest.getInstance("SHA-256")
        val transcript = "yedu-pake-v1-key|$certFpHex|$clientPubHex|$serverPubHex|$sharedHex"
        val sessionKey = sha.digest(transcript.toByteArray(Charsets.UTF_8))
        val clientMac = hmacSha256RawKey(sessionKey, "client-confirm")
        val serverMac = hmacSha256RawKey(sessionKey, "server-confirm")
        return clientMac to serverMac
    }

    private fun hmacSha256RawKey(keyBytes: ByteArray, message: String): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(keyBytes, "HmacSHA256"))
        return mac.doFinal(message.toByteArray(Charsets.UTF_8)).toHexString()
    }

    fun constantTimeEqualsHex(a: String, b: String): Boolean =
        a.length == b.length && MessageDigest.isEqual(
            a.toByteArray(Charsets.UTF_8),
            b.toByteArray(Charsets.UTF_8),
        )
}
