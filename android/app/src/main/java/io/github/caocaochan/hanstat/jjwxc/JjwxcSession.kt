package io.github.caocaochan.hanstat.jjwxc

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.webkit.CookieManager
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

/**
 * The JJWXC sign-in, kept twice: in the WebView cookie jar (which the site's own scripts need for
 * VIP chapters) and as an encrypted copy in the app's files, so a cleared or lost WebView jar
 * (WebView update, data-saver cleanup, a cookie flush that never happened) doesn't sign the
 * reader out. The copy is encrypted with an Android Keystore key that never leaves the device.
 */
internal class JjwxcSession(context: Context) {
    private val file = AtomicFile(File(context.filesDir, "jjwxc/session.bin"))
    private val cookies: CookieManager get() = CookieManager.getInstance()

    /** Name → value of every cookie the WebView holds for JJWXC (mobile host wins on clashes). */
    fun webCookies(): Map<String, String> {
        val out = LinkedHashMap<String, String>()
        for (host in CookieHosts.reversed()) {
            parseCookieHeader(cookies.getCookie(host)).forEach { (k, v) -> out[k] = v }
        }
        return out
    }

    /** The saved copy, or null when there is none or it can't be decrypted (key gone after a restore). */
    fun saved(): Map<String, String>? = runCatching {
        if (!file.baseFile.exists()) return null
        val plain = decrypt(file.readFully())
        val json = JSONObject(String(plain, Charsets.UTF_8)).getJSONObject("cookies")
        buildMap { json.keys().forEach { put(it, json.getString(it)) } }
    }.getOrNull()

    /** Save what the WebView holds now. Call only after a signed-in check passed. */
    fun saveFromWebView() {
        val current = webCookies()
        if (current.isEmpty()) return
        val payload = JSONObject()
            .put("savedAt", System.currentTimeMillis())
            .put("cookies", JSONObject(current as Map<*, *>))
            .toString().toByteArray(Charsets.UTF_8)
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

    /**
     * Put saved cookies back into the WebView jar where they are missing or differ. Returns true
     * when something was restored. Cookies the site set since then (newer values) are kept when
     * the saved copy lacks them.
     */
    fun restoreIntoWebView(): Boolean {
        val saved = saved() ?: return false
        val current = webCookies()
        val missing = saved.filter { (k, v) -> current[k] != v && k !in current }
        if (missing.isEmpty()) return false
        for ((name, value) in missing) {
            // Max-Age only bounds the local copy; the server decides whether the session is valid.
            cookies.setCookie(RestoreUrl, "$name=$value; Domain=.jjwxc.net; Path=/; Max-Age=${180L * 24 * 3600}")
        }
        cookies.flush()
        return true
    }

    /** Cookie header for an HTTP request to [url]: the WebView jar, topped up from the saved copy. */
    fun cookieHeader(url: String): String {
        val merged = LinkedHashMap<String, String>()
        saved()?.let(merged::putAll)
        parseCookieHeader(cookies.getCookie(url)).forEach { (k, v) -> merged[k] = v }
        return merged.entries.joinToString("; ") { "${it.key}=${it.value}" }
    }

    /** Signed in when the account page answers instead of redirecting to the login page. */
    fun checkSignedIn(userAgent: String): Boolean {
        val url = "https://m.jjwxc.net/my"
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = false
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", userAgent)
            val header = cookieHeader(url)
            if (header.isNotEmpty()) setRequestProperty("Cookie", header)
        }
        try {
            val code = conn.responseCode
            if (code in 300..399) return conn.getHeaderField("Location")?.contains("/login") != true
            if (code !in 200..299) error("JJWXC answered HTTP $code")
            val body = conn.inputStream.use { it.readBytes() }
            return !String(body, charset("GB18030")).contains("id=\"loginname\"")
        } finally {
            conn.disconnect()
        }
    }

    /** Forget the sign-in: the saved copy and every JJWXC cookie in the WebView jar. */
    fun signOut() {
        file.delete()
        for (host in CookieHosts) {
            for (name in parseCookieHeader(cookies.getCookie(host)).keys) {
                for (domain in listOf(".jjwxc.net", host.removePrefix("https://"))) {
                    cookies.setCookie(host, "$name=; Domain=$domain; Path=/; Max-Age=0")
                }
                cookies.setCookie(host, "$name=; Path=/; Max-Age=0")
            }
        }
        cookies.flush()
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
        const val KeyAlias = "yedu-jjwxc-session"
        const val RestoreUrl = "https://m.jjwxc.net/"
        val CookieHosts = listOf("https://m.jjwxc.net", "https://my.jjwxc.net", "https://www.jjwxc.net")
    }
}

internal fun parseCookieHeader(header: String?): Map<String, String> {
    if (header.isNullOrBlank()) return emptyMap()
    val out = LinkedHashMap<String, String>()
    for (part in header.split(';')) {
        val eq = part.indexOf('=')
        if (eq <= 0) continue
        val name = part.substring(0, eq).trim()
        if (name.isNotEmpty()) out[name] = part.substring(eq + 1).trim()
    }
    return out
}
