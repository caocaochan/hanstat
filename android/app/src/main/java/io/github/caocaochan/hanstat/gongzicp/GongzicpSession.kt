package io.github.caocaochan.hanstat.gongzicp

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.webkit.CookieManager
import io.github.caocaochan.hanstat.jjwxc.parseCookieHeader
import io.github.caocaochan.hanstat.readerbridge.gongzicpParseUserInfo
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

internal data class SavedGongzicpSession(
    val token: String = "",
    val refreshToken: String = "",
    val cookies: Map<String, String> = emptyMap(),
    val nickname: String = "",
) {
    fun hasCredentials(): Boolean =
        token.isNotEmpty() || refreshToken.isNotEmpty() || cookies.isNotEmpty()
}

/**
 * The Gongzicp (长佩文学) sign-in, encrypted at rest with an Android Keystore
 * AES-256-GCM key (`filesDir/gongzicp/session.bin`) and mirrored into the
 * WebView's cookie jar + `localStorage.refresh_token` / `sessionStorage.token`.
 */
internal class GongzicpSession(context: Context) {
    private val file = AtomicFile(File(context.filesDir, "gongzicp/session.bin"))
    private val cookies: CookieManager get() = CookieManager.getInstance()

    fun webCookies(): Map<String, String> {
        val out = LinkedHashMap<String, String>()
        for (host in CookieHosts.reversed()) {
            parseCookieHeader(cookies.getCookie(host)).forEach { (k, v) -> out[k] = v }
        }
        return out
    }

    fun saved(): SavedGongzicpSession? = runCatching {
        if (!file.baseFile.exists()) return null
        val plain = decrypt(file.readFully())
        val json = JSONObject(String(plain, Charsets.UTF_8))
        val cObj = json.optJSONObject("cookies")
        val cookieMap = buildMap {
            cObj?.keys()?.forEach { put(it, cObj.getString(it)) }
        }
        SavedGongzicpSession(
            token = json.optString("token"),
            refreshToken = json.optString("refreshToken"),
            cookies = cookieMap,
            nickname = json.optString("nickname"),
        ).takeIf { it.hasCredentials() }
    }.getOrNull()

    fun save(session: SavedGongzicpSession) {
        if (!session.hasCredentials()) return
        val payload = JSONObject()
            .put("savedAt", System.currentTimeMillis())
            .put("token", session.token)
            .put("refreshToken", session.refreshToken)
            .put("nickname", session.nickname)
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

    fun restoreCookiesIntoWebView(): Boolean {
        val saved = saved() ?: return false
        val current = webCookies()
        val missing = saved.cookies.filter { (k, v) -> current[k] != v && k !in current }
        if (missing.isEmpty()) return false
        for ((name, value) in missing) {
            cookies.setCookie(
                RestoreUrl,
                "$name=$value; Domain=.gongzicp.com; Path=/; Max-Age=${180L * 24 * 3600}",
            )
        }
        cookies.flush()
        return true
    }

    fun cookieHeader(url: String): String {
        val merged = LinkedHashMap<String, String>()
        saved()?.cookies?.let(merged::putAll)
        parseCookieHeader(cookies.getCookie(url)).forEach { (k, v) -> merged[k] = v }
        return merged.entries.joinToString("; ") { "${it.key}=${it.value}" }
    }

    fun currentToken(): String = saved()?.token.orEmpty()

    /**
     * Returns the account nickname (possibly empty string) when signed in, or `null` when
     * signed out / token expired (`code == 9996`). Throws on network/HTTP errors.
     */
    fun checkSignedIn(userAgent: String, tokenOverride: String? = null, extraCookies: Map<String, String> = emptyMap()): String? {
        val tok = tokenOverride ?: currentToken()
        val mergedCookies = LinkedHashMap<String, String>()
        saved()?.cookies?.let(mergedCookies::putAll)
        parseCookieHeader(cookies.getCookie(RestoreUrl)).forEach { (k, v) -> mergedCookies[k] = v }
        mergedCookies.putAll(extraCookies)
        if (tok.isEmpty() && mergedCookies.isEmpty()) return null

        val url = "https://www.gongzicp.com/webapi/user/getUserInfo"
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", userAgent)
            setRequestProperty("Accept", "application/json, text/plain, */*")
            setRequestProperty("Client", "pc")
            setRequestProperty("Lang", "cn")
            setRequestProperty("Authorization", GongzicpAuthBasic)
            setRequestProperty("Referer", RestoreUrl)
            if (tok.isNotEmpty()) {
                setRequestProperty("Token", tok)
                setRequestProperty("token", tok)
            }
            if (mergedCookies.isNotEmpty()) {
                setRequestProperty("Cookie", mergedCookies.entries.joinToString("; ") { "${it.key}=${it.value}" })
            }
        }
        try {
            val code = conn.responseCode
            if (code !in 200..299) error("Gongzicp answered HTTP $code")
            val body = conn.inputStream.use { it.readBytes() }.toString(Charsets.UTF_8)
            return gongzicpParseUserInfo(body)
        } finally {
            conn.disconnect()
        }
    }

    fun signOut() {
        file.delete()
        for (host in CookieHosts) {
            for (name in parseCookieHeader(cookies.getCookie(host)).keys) {
                for (domain in listOf(".gongzicp.com", host.removePrefix("https://"))) {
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
        const val KeyAlias = "yedu-gongzicp-session"
        const val RestoreUrl = "https://www.gongzicp.com/"
        val CookieHosts = listOf(
            "https://www.gongzicp.com",
            "https://m.gongzicp.com",
            "https://webapi.gongzicp.com",
        )
    }
}
