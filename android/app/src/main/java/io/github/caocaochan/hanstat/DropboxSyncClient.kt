package io.github.caocaochan.hanstat

import android.net.Uri
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.MessageDigest
import java.security.SecureRandom
import org.json.JSONArray
import org.json.JSONObject

internal const val DropboxAppKey = "7uvxsvd5x9vuysi"
internal const val DropboxAndroidRedirectUri = "yedu://dropbox/callback"
internal const val DropboxOAuthAuthorizeUrl = "https://www.dropbox.com/oauth2/authorize"
internal const val DropboxOAuthTokenUrl = "https://api.dropboxapi.com/oauth2/token"
internal const val DropboxOAuthScopes = "files.metadata.read files.content.read files.content.write"
internal const val DropboxStateVersion = 1
internal const val DropboxDevicesFolder = "/devices"
internal const val DropboxBooksFolder = "/books"
internal const val DropboxMaxStateBytes = 16 * 1024 * 1024L

internal class DropboxAuthExpiredException(message: String) : IOException(message)

internal data class DropboxTokenPair(
    val accessToken: String,
    val refreshToken: String,
)

internal data class CloudBookState(
    val id: String,
    val title: String,
    val filename: String,
    val format: ImportFormat,
    val bytes: Long?,
    val hasCloudFile: Boolean,
    val place: LanPlace?,
    val options: ImportOptions? = null,
    val shelf: LanShelfMeta? = null,
    val savedItems: List<LanSavedItem> = emptyList(),
) {
    fun toOffer(): LanOffer = LanOffer(
        id = id,
        title = title,
        filename = filename,
        format = format,
        bytes = bytes,
        place = place,
        options = options,
        shelf = shelf,
        savedItems = savedItems.takeIf { it.isNotEmpty() },
    )

    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("title", title)
        .put("filename", filename)
        .put("format", format.extension)
        .put("bytes", bytes ?: JSONObject.NULL)
        .put("has_cloud_file", hasCloudFile)
        .put("place", place?.json() ?: JSONObject.NULL)
        .put("options", options?.lanJson() ?: JSONObject.NULL)
        .put("shelf", shelf?.json() ?: JSONObject.NULL)
        .put("saved_items", JSONArray(savedItems.map(LanSavedItem::json)))

    companion object {
        fun fromJson(expectedId: String, obj: JSONObject): CloudBookState {
            val id = obj.digest("id")
            if (id != expectedId) throw IOException("Mismatched Dropbox book ID.")
            val title = obj.getString("title")
            val filename = obj.getString("filename")
            val format = ImportFormat.entries.firstOrNull { it.extension == obj.getString("format") }
                ?: throw IOException("Unsupported Dropbox book format.")
            val bytes = if (obj.isNull("bytes")) null else obj.getLong("bytes")
            val hasCloudFile = obj.optBoolean("has_cloud_file", false)
            val place = obj.optJSONObject("place")?.readLanPlace()
            val options = obj.optJSONObject("options")?.readOptions()
            val shelf = obj.optJSONObject("shelf")?.readShelfMeta()
            val savedItems = obj.optJSONArray("saved_items")?.readSavedItems().orEmpty()
            if (title.encodeToByteArray().size > 1024 ||
                filename.encodeToByteArray().size > 255 ||
                filename.isBlank() ||
                filename.any { it.isISOControl() || it in "/\\:" } ||
                bytes?.let { it !in 1..format.maxMiB.toLong() * 1024 * 1024 } == true
            ) {
                throw IOException("Invalid Dropbox book state entry.")
            }
            return CloudBookState(
                id = id,
                title = title,
                filename = filename,
                format = format,
                bytes = bytes,
                hasCloudFile = hasCloudFile,
                place = place,
                options = options,
                shelf = shelf,
                savedItems = savedItems,
            )
        }
    }
}

internal data class DeviceCloudState(
    val version: Int = DropboxStateVersion,
    val deviceId: String,
    val deviceName: String,
    val platform: String = "android",
    val updatedAt: Long,
    val books: Map<String, CloudBookState>,
    val settings: LanPortableSettings,
    val sessions: List<LanSyncSession>,
) {
    fun json(): JSONObject {
        val booksObj = JSONObject()
        for ((id, book) in books) {
            booksObj.put(id, book.json())
        }
        return JSONObject()
            .put("version", version)
            .put("device_id", deviceId)
            .put("device_name", deviceName)
            .put("platform", platform)
            .put("updated_at", updatedAt)
            .put("books", booksObj)
            .put("settings", settings.json())
            .put("sessions", JSONArray(sessions.map(LanSyncSession::json)))
    }

    companion object {
        fun fromJson(root: JSONObject): DeviceCloudState {
            val version = root.optInt("version", 0)
            if (version != DropboxStateVersion) {
                throw IOException("Unsupported Dropbox sync state version ($version).")
            }
            val deviceId = root.optString("device_id").trim()
            if (deviceId.isEmpty() || deviceId.length > 64 ||
                deviceId.any { !(it.isLetterOrDigit() || it == '-' || it == '_') }
            ) {
                throw IOException("Invalid Dropbox device identifier.")
            }
            val deviceName = root.optString("device_name").trim().ifEmpty { "Device" }.take(80)
            val platform = root.optString("platform").trim().ifEmpty { "unknown" }.take(32)
            val updatedAt = root.optLong("updated_at", 0L).coerceAtLeast(0L)
            val books = linkedMapOf<String, CloudBookState>()
            val booksObj = root.optJSONObject("books")
            if (booksObj != null) {
                val keys = booksObj.keys()
                while (keys.hasNext()) {
                    if (books.size >= MaxLanBooks) throw IOException("Too many books in Dropbox state.")
                    val key = keys.next()
                    val row = booksObj.optJSONObject(key) ?: continue
                    books[key] = CloudBookState.fromJson(key, row)
                }
            }
            val settings = root.optJSONObject("settings")?.readPortableSettings() ?: LanPortableSettings()
            val sessions = root.optJSONArray("sessions")?.readSyncSessions().orEmpty()
            return DeviceCloudState(
                version = version,
                deviceId = deviceId,
                deviceName = deviceName,
                platform = platform,
                updatedAt = updatedAt,
                books = books,
                settings = settings,
                sessions = sessions,
            )
        }
    }
}

internal object DropboxSyncClient {
    fun deviceStatePath(deviceId: String): String = "$DropboxDevicesFolder/$deviceId.json"

    fun cloudBookPath(bookId: String, format: ImportFormat): String =
        "$DropboxBooksFolder/$bookId.${format.extension}"

    fun base64UrlNoPad(bytes: ByteArray): String =
        Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)

    /** Generate RFC 7636 PKCE `(codeVerifier, codeChallenge)` using S256. */
    fun generatePkcePair(): Pair<String, String> {
        val random = ByteArray(32)
        SecureRandom().nextBytes(random)
        val verifier = base64UrlNoPad(random)
        val challenge = pkceChallenge(verifier)
        return verifier to challenge
    }

    fun pkceChallenge(verifier: String): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(verifier.toByteArray(Charsets.US_ASCII))
        return base64UrlNoPad(digest)
    }

    fun generateState(): String {
        val bytes = ByteArray(16)
        SecureRandom().nextBytes(bytes)
        return bytes.toHexString()
    }

    fun authorizeUrl(
        codeChallenge: String,
        state: String,
        redirectUri: String = DropboxAndroidRedirectUri,
    ): String = Uri.parse(DropboxOAuthAuthorizeUrl).buildUpon()
        .appendQueryParameter("client_id", DropboxAppKey)
        .appendQueryParameter("response_type", "code")
        .appendQueryParameter("token_access_type", "offline")
        .appendQueryParameter("code_challenge_method", "S256")
        .appendQueryParameter("code_challenge", codeChallenge)
        .appendQueryParameter("redirect_uri", redirectUri)
        .appendQueryParameter("scope", DropboxOAuthScopes)
        .appendQueryParameter("state", state)
        .build()
        .toString()

    /** Dropbox-API-Arg header requires ASCII-safe JSON (non-ASCII escaped as \uXXXX). */
    fun apiArgHeader(json: JSONObject): String {
        val raw = json.toString()
        val sb = StringBuilder(raw.length)
        for (ch in raw) {
            if (ch.code < 0x80) {
                sb.append(ch)
            } else {
                sb.append("\\u").append(ch.code.toString(16).padStart(4, '0'))
            }
        }
        return sb.toString()
    }

    fun exchangeCode(code: String, codeVerifier: String): DropboxTokenPair {
        val form = formBody(
            "code" to code,
            "grant_type" to "authorization_code",
            "client_id" to DropboxAppKey,
            "code_verifier" to codeVerifier,
            "redirect_uri" to DropboxAndroidRedirectUri,
        )
        val (status, body) = postBytes(
            url = DropboxOAuthTokenUrl,
            headers = mapOf("Content-Type" to "application/x-www-form-urlencoded"),
            body = form.toByteArray(Charsets.UTF_8),
        )
        if (status !in 200..299) {
            throw IOException("Dropbox sign-in was rejected (HTTP $status).")
        }
        val json = JSONObject(String(body, Charsets.UTF_8))
        val access = json.optString("access_token").trim()
        val refresh = json.optString("refresh_token").trim()
        if (access.isEmpty() || refresh.isEmpty()) {
            throw IOException("Dropbox did not return an offline refresh token.")
        }
        return DropboxTokenPair(access, refresh)
    }

    fun refreshAccessToken(refreshToken: String): String {
        val form = formBody(
            "grant_type" to "refresh_token",
            "refresh_token" to refreshToken,
            "client_id" to DropboxAppKey,
        )
        val (status, body) = postBytes(
            url = DropboxOAuthTokenUrl,
            headers = mapOf("Content-Type" to "application/x-www-form-urlencoded"),
            body = form.toByteArray(Charsets.UTF_8),
        )
        if (status == 400 || status == 401) {
            throw DropboxAuthExpiredException("Dropbox authorization expired or was revoked. Tap Reconnect.")
        }
        if (status !in 200..299) {
            throw IOException("Dropbox token refresh failed (HTTP $status).")
        }
        val access = JSONObject(String(body, Charsets.UTF_8)).optString("access_token").trim()
        if (access.isEmpty()) throw IOException("Invalid Dropbox token response.")
        return access
    }

    fun fetchAccountLabel(accessToken: String): String {
        val (status, body) = postBytes(
            url = "https://api.dropboxapi.com/2/users/get_current_account",
            headers = mapOf("Authorization" to "Bearer $accessToken"),
            body = ByteArray(0),
        )
        if (status !in 200..299) return "Dropbox account"
        val json = JSONObject(String(body, Charsets.UTF_8))
        val name = json.optJSONObject("name")?.optString("display_name")?.trim().orEmpty()
        val email = json.optString("email").trim()
        return when {
            name.isNotEmpty() && email.isNotEmpty() -> "$name ($email)"
            name.isNotEmpty() -> name
            email.isNotEmpty() -> email
            else -> "Dropbox account"
        }
    }

    fun listFolderPaths(accessToken: String, folder: String): List<String> {
        val out = mutableListOf<String>()
        var cursor: String? = null
        while (true) {
            val endpoint = if (cursor == null) {
                "https://api.dropboxapi.com/2/files/list_folder"
            } else {
                "https://api.dropboxapi.com/2/files/list_folder/continue"
            }
            val payload = if (cursor == null) {
                JSONObject().put("path", folder)
            } else {
                JSONObject().put("cursor", cursor)
            }
            val (status, body) = postBytes(
                url = endpoint,
                headers = mapOf(
                    "Authorization" to "Bearer $accessToken",
                    "Content-Type" to "application/json",
                ),
                body = payload.toString().toByteArray(Charsets.UTF_8),
            )
            val text = String(body, Charsets.UTF_8)
            if (status == 401) {
                throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
            }
            if (status == 409 && text.contains("not_found")) {
                return out
            }
            if (status !in 200..299) {
                throw IOException("Dropbox list failed (HTTP $status).")
            }
            val json = JSONObject(text)
            val entries = json.optJSONArray("entries")
            if (entries != null) {
                for (i in 0 until entries.length()) {
                    val row = entries.optJSONObject(i) ?: continue
                    if (row.optString(".tag") == "file") {
                        val path = row.optString("path_display").trim()
                        if (path.isNotEmpty()) out.add(path)
                    }
                }
            }
            if (json.optBoolean("has_more", false)) {
                val next = json.optString("cursor").trim()
                if (next.isEmpty()) break
                cursor = next
            } else {
                break
            }
        }
        return out
    }

    fun downloadBytes(accessToken: String, path: String, maxBytes: Long): ByteArray {
        val arg = apiArgHeader(JSONObject().put("path", path))
        val (status, body) = postBytes(
            url = "https://content.dropboxapi.com/2/files/download",
            headers = mapOf(
                "Authorization" to "Bearer $accessToken",
                "Dropbox-API-Arg" to arg,
            ),
            body = ByteArray(0),
            maxResponseBytes = maxBytes,
        )
        if (status == 401) {
            throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
        }
        if (status !in 200..299) {
            throw IOException("Dropbox download failed for $path (HTTP $status).")
        }
        return body
    }

    fun uploadBytes(accessToken: String, path: String, data: ByteArray) {
        val arg = apiArgHeader(
            JSONObject()
                .put("path", path)
                .put("mode", "overwrite")
                .put("autorename", false)
                .put("mute", true),
        )
        val (status, _) = postBytes(
            url = "https://content.dropboxapi.com/2/files/upload",
            headers = mapOf(
                "Authorization" to "Bearer $accessToken",
                "Dropbox-API-Arg" to arg,
                "Content-Type" to "application/octet-stream",
            ),
            body = data,
            readTimeoutMs = 60_000,
        )
        if (status == 401) {
            throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
        }
        if (status !in 200..299) {
            throw IOException("Dropbox upload failed for $path (HTTP $status).")
        }
    }

    private fun formBody(vararg pairs: Pair<String, String>): String =
        pairs.joinToString("&") { (k, v) ->
            "${URLEncoder.encode(k, "UTF-8")}=${URLEncoder.encode(v, "UTF-8")}"
        }

    private fun postBytes(
        url: String,
        headers: Map<String, String>,
        body: ByteArray,
        maxResponseBytes: Long = 2 * 1024 * 1024L,
        readTimeoutMs: Int = 30_000,
    ): Pair<Int, ByteArray> {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            connectTimeout = 15_000
            readTimeout = readTimeoutMs
            doInput = true
            doOutput = true
            for ((k, v) in headers) setRequestProperty(k, v)
        }
        try {
            if (body.isNotEmpty()) {
                conn.setFixedLengthStreamingMode(body.size)
                conn.outputStream.use { it.write(body) }
            } else {
                conn.setFixedLengthStreamingMode(0)
                conn.outputStream.use { }
            }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            if (stream == null) return code to ByteArray(0)
            stream.use { input ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(16 * 1024)
                var total = 0L
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > maxResponseBytes) {
                        throw IOException("Dropbox response exceeded size limit.")
                    }
                    out.write(buf, 0, n)
                }
                return code to out.toByteArray()
            }
        } finally {
            conn.disconnect()
        }
    }
}
