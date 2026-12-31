package io.github.caocaochan.hanstat.myrics

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import io.github.caocaochan.hanstat.readerbridge.myricsIsLoginPage
import io.github.caocaochan.hanstat.readerbridge.myricsPageLooksSignedIn
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

internal data class SavedMyricsSession(
    val cookies: Map<String, String> = emptyMap(),
    val email: String = "",
) {
    fun hasSession(): Boolean = cookies["sessionid"].orEmpty().isNotEmpty()
}

/**
 * The Myrics (米國度) sign-in, encrypted at rest with an Android Keystore
 * AES-256-GCM key (`filesDir/myrics/session.bin`). Only session cookies and
 * the display email are stored — the password is sent once to myrics.com and
 * never persisted.
 */
internal class MyricsSession(context: Context) {
    private val file = AtomicFile(File(context.filesDir, "myrics/session.bin"))

    fun saved(): SavedMyricsSession? = runCatching {
        if (!file.baseFile.exists()) return null
        val plain = decrypt(file.readFully())
        val json = JSONObject(String(plain, Charsets.UTF_8))
        val cObj = json.optJSONObject("cookies")
        val cookieMap = buildMap {
            cObj?.keys()?.forEach { put(it, cObj.getString(it)) }
        }
        SavedMyricsSession(
            cookies = cookieMap,
            email = json.optString("email"),
        ).takeIf { it.hasSession() }
    }.getOrNull()

    fun save(session: SavedMyricsSession) {
        if (!session.hasSession()) return
        val payload = JSONObject()
            .put("savedAt", System.currentTimeMillis())
            .put("email", session.email)
            .put("cookies", JSONObject(session.cookies as Map<*, *>))
            .toString()
            .toByteArray(Charsets.UTF_8)
        file.baseFile.parentFile?.mkdirs()
        val out = file.startWrite()
        try {
            out.write(encrypt(payload))
            file.finishWrite(out)
        } catch (e: Exception) {
            file.failWrite(out)
            throw e
        }
    }

    fun signOut() {
        file.delete()
    }

    /**
     * Checks whether the given cookie map corresponds to an active Myrics session.
     * Returns `true` if signed in, `false` if signed out/expired. Throws on network error.
     */
    fun verifyCookies(cookies: MutableMap<String, String>, userAgent: String): Boolean {
        if (cookies["sessionid"].orEmpty().isEmpty()) return false
        val probe = MyricsHttp.getPage("$MyricsBaseUrl/novels/4384/buychapters", MyricsBaseUrl, cookies, userAgent)
        if (myricsIsLoginPage(probe.finalUrl, probe.body)) return false
        if (probe.status in 200..299) return true
        val home = MyricsHttp.getPage(MyricsBaseUrl, MyricsBaseUrl, cookies, userAgent)
        if (home.status !in 200..299) error("Myrics answered HTTP ${home.status}")
        if (myricsIsLoginPage(home.finalUrl, home.body)) return false
        return myricsPageLooksSignedIn(home.body)
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getEntry(KeyAlias, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(KeyAlias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun encrypt(plain: ByteArray): ByteArray {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val iv = cipher.iv
        return byteArrayOf(iv.size.toByte()) + iv + cipher.doFinal(plain)
    }

    private fun decrypt(blob: ByteArray): ByteArray {
        val ivLen = blob[0].toInt()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, blob, 1, ivLen))
        return cipher.doFinal(blob, 1 + ivLen, blob.size - 1 - ivLen)
    }

    private companion object {
        const val KeyAlias = "yedu-myrics-session"
    }
}
