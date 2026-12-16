package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.LanPakeClient
import io.github.caocaochan.hanstat.readerbridge.pakeConstantTimeEq
import io.github.caocaochan.hanstat.readerbridge.pakeDeriveGeneratorHex
import io.github.caocaochan.hanstat.readerbridge.pakeDeriveMacs
import io.github.caocaochan.hanstat.readerbridge.pakeIsValidPublicHex
import java.math.BigInteger

/**
 * SPEKE (Simple Password Exponential Key Exchange) over RFC 3526 Group 14 (2048-bit MODP),
 * channel-bound to the desktop TLS 1.3 leaf certificate SHA-256 fingerprint.
 *
 * Delegates directly to the shared `hanstat_reading_core::pake` implementation so desktop and
 * Android execute identical code.
 */
internal object LanPake {
    internal class ClientHandshake(
        private val native: LanPakeClient,
    ) {
        val clientPubHex: String = native.clientPubHex()

        fun finish(certFpHex: String, serverPubHex: String): Pair<String, String> = try {
            val pair = native.finish(certFpHex, serverPubHex)
            pair.clientMac to pair.serverMac
        } catch (e: Exception) {
            throw IllegalArgumentException(e.message ?: "PAKE handshake failed.", e)
        }
    }

    fun startClient(canonicalCode: String): ClientHandshake =
        ClientHandshake(LanPakeClient.start(canonicalCode))

    internal fun startClientWithExponent(canonicalCode: String, a: BigInteger): ClientHandshake =
        ClientHandshake(LanPakeClient.startWithExponentHex(canonicalCode, a.toString(16)))

    internal fun deriveGenerator(canonicalCode: String): BigInteger =
        BigInteger(pakeDeriveGeneratorHex(canonicalCode), 16)

    internal fun isValidPublic(value: BigInteger): Boolean {
        if (value.signum() <= 0) return false
        return pakeIsValidPublicHex(toFixedHex(value))
    }

    internal fun toFixedHex(value: BigInteger): String {
        val raw = value.toByteArray()
        val padded = ByteArray(256)
        val srcStart = if (raw.size > 256) raw.size - 256 else 0
        val len = raw.size - srcStart
        System.arraycopy(raw, srcStart, padded, 256 - len, len)
        return padded.toHexString()
    }

    internal fun deriveMacs(
        certFpHex: String,
        clientPubHex: String,
        serverPubHex: String,
        sharedHex: String,
    ): Pair<String, String> {
        val pair = pakeDeriveMacs(certFpHex, clientPubHex, serverPubHex, sharedHex)
        return pair.clientMac to pair.serverMac
    }

    fun constantTimeEqualsHex(a: String, b: String): Boolean = pakeConstantTimeEq(a, b)
}
