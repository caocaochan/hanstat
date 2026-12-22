package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.dropboxApiArgHeader
import io.github.caocaochan.hanstat.readerbridge.dropboxAuthorizeUrl
import io.github.caocaochan.hanstat.readerbridge.dropboxBase64urlNoPad
import io.github.caocaochan.hanstat.readerbridge.dropboxCloudAudioPackPath
import io.github.caocaochan.hanstat.readerbridge.dropboxCloudBookPath
import io.github.caocaochan.hanstat.readerbridge.dropboxDeviceStatePath
import io.github.caocaochan.hanstat.readerbridge.dropboxGeneratePkcePair
import io.github.caocaochan.hanstat.readerbridge.dropboxObsoleteAudioPackPaths
import io.github.caocaochan.hanstat.readerbridge.dropboxPkceChallenge
import io.github.caocaochan.hanstat.readerbridge.dropboxSanitizeAndValidateDeviceStateJson
import io.github.caocaochan.hanstat.readerbridge.dropboxValidateDeviceStateJson
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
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
internal const val DropboxAudioFolder = "/audio"
internal const val DropboxAssetsFontsFolder = "/assets/fonts"
internal const val DropboxAssetsVnBgFolder = "/assets/vn-backgrounds"
internal const val DropboxAssetsGoalSoundFolder = "/assets/goal-sound"
internal const val DropboxAssetsDictsFolder = "/assets/dicts"
internal const val DropboxLegacyAndroidDictsFolder = "/assets/dictionaries"
internal const val DropboxMaxStateBytes = 16 * 1024 * 1024L
internal const val DropboxStateSidecarThresholdBytes = 12 * 1024 * 1024
internal const val DropboxMaxFontBytes = 32L * 1024 * 1024
internal const val DropboxMaxVnBgBytes = 16L * 1024 * 1024
internal const val DropboxMaxGoalSoundBytes = 8L * 1024 * 1024
internal const val DropboxMaxDictBundleBytes = 120L * 1024 * 1024
internal const val DropboxMaxAudioPackBytes = 100L * 1024 * 1024
internal const val DropboxMaxAudioPacksPerBook = 64

internal data class CloudAudioPack(
    val hash: String,
    val bytes: Long,
    val files: List<String> = emptyList(),
) {
    fun json(): JSONObject = JSONObject()
        .put("hash", hash)
        .put("bytes", bytes)
        .put("files", JSONArray(files))

    companion object {
        fun fromJson(obj: JSONObject): CloudAudioPack {
            val hash = obj.optString("hash").trim()
            if (hash.length != 16 || !hash.all { it in '0'..'9' || it in 'a'..'f' }) {
                throw IOException("Invalid Dropbox audio pack hash.")
            }
            val bytes = obj.optLong("bytes", 0L)
            if (bytes !in 1L..DropboxMaxAudioPackBytes) {
                throw IOException("Invalid Dropbox audio pack size.")
            }
            val filesArr = obj.optJSONArray("files")
            val files = buildList {
                if (filesArr != null) {
                    if (filesArr.length() > MaxLanAudioFilesPerBook) {
                        throw IOException("Too many files in Dropbox audio pack.")
                    }
                    for (i in 0 until filesArr.length()) {
                        val rel = filesArr.optString(i)
                        if (!isValidAudioRelPath(rel)) {
                            throw IOException("Invalid audio path in Dropbox audio pack.")
                        }
                        add(rel)
                    }
                }
            }
            return CloudAudioPack(hash, bytes, files)
        }
    }
}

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
    val optionsUpdatedAt: Long = 0L,
    val shelf: LanShelfMeta? = null,
    val savedItems: List<LanSavedItem> = emptyList(),
    val audioPacks: List<CloudAudioPack> = emptyList(),
    val addedAt: Long = 0L,
) {
    fun toOffer(): LanOffer = LanOffer(
        id = id,
        title = title,
        filename = filename,
        format = format,
        bytes = bytes,
        place = place,
        options = options,
        optionsUpdatedAt = optionsUpdatedAt,
        shelf = shelf,
        savedItems = savedItems.takeIf { it.isNotEmpty() },
        addedAt = addedAt,
    )

    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("title", title)
        .put("filename", filename)
        .put("format", format.extension)
        .put("bytes", bytes ?: JSONObject.NULL)
        .put("has_cloud_file", hasCloudFile)
        .put("place", place?.json() ?: JSONObject.NULL)
        .put("options", options?.lanJson(optionsUpdatedAt) ?: JSONObject.NULL)
        .put("shelf", shelf?.json() ?: JSONObject.NULL)
        .put("saved_items", JSONArray(savedItems.map(LanSavedItem::json)))
        .apply {
            if (audioPacks.isNotEmpty()) {
                put("audio_packs", JSONArray(audioPacks.map(CloudAudioPack::json)))
            }
            if (addedAt > 0L) {
                put("added_at", addedAt)
            }
        }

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
            val optionsObj = obj.optJSONObject("options")
            val options = optionsObj?.readOptions()
            val optionsUpdatedAt = optionsObj?.optLong("updated_at", 0L)?.coerceAtLeast(0L) ?: 0L
            val shelf = obj.optJSONObject("shelf")?.readShelfMeta()
            val savedItems = obj.optJSONArray("saved_items")?.readSavedItems().orEmpty()
            val audioPacks = buildList {
                val arr = obj.optJSONArray("audio_packs")
                if (arr != null) {
                    if (arr.length() > DropboxMaxAudioPacksPerBook) {
                        throw IOException("Too many Dropbox audio packs for one book.")
                    }
                    for (i in 0 until arr.length()) {
                        val row = arr.optJSONObject(i) ?: continue
                        add(CloudAudioPack.fromJson(row))
                    }
                }
            }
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
                optionsUpdatedAt = optionsUpdatedAt,
                shelf = shelf,
                savedItems = savedItems,
                audioPacks = audioPacks,
                addedAt = obj.optLong("added_at", 0L).coerceAtLeast(0L),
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
    val tombstones: LanSyncTombstones = LanSyncTombstones(),
    /** Preserve desktop custom `.voice` entries when round-tripping cloud state. */
    val voicesJson: JSONObject? = null,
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
            .apply {
                if (voicesJson != null && voicesJson.length() > 0) put("voices", voicesJson)
                if (!tombstones.isEmpty) put("tombstones", tombstones.json())
            }
    }

    companion object {
        fun fromJson(root: JSONObject): DeviceCloudState {
            try {
                dropboxValidateDeviceStateJson(root.toString())
            } catch (e: Exception) {
                throw IOException(e.message ?: "Invalid Dropbox sync state.", e)
            }
            val version = root.optInt("version", 0)
            val deviceId = root.optString("device_id").trim()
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
            val tombstones = root.optJSONObject("tombstones")?.readSyncTombstones() ?: LanSyncTombstones()
            val voicesJson = root.optJSONObject("voices")
            return DeviceCloudState(
                version = version,
                deviceId = deviceId,
                deviceName = deviceName,
                platform = platform,
                updatedAt = updatedAt,
                books = books,
                settings = settings,
                sessions = sessions,
                tombstones = tombstones,
                voicesJson = voicesJson,
            )
        }
    }
}

internal object DropboxSyncClient {
    fun deviceStatePath(deviceId: String): String = dropboxDeviceStatePath(deviceId)

    fun cloudBookPath(bookId: String, format: ImportFormat): String =
        dropboxCloudBookPath(bookId, format.extension)

    fun cloudAudioPackPath(bookId: String, hash: String): String =
        dropboxCloudAudioPackPath(bookId, hash)

    fun sanitizeAndValidateDeviceState(json: String): String =
        dropboxSanitizeAndValidateDeviceStateJson(json)

    fun obsoleteAudioPackPaths(
        bookId: String,
        oldPacks: List<CloudAudioPack>,
        newPacks: List<CloudAudioPack>,
        otherDevicePacks: List<CloudAudioPack>,
    ): List<String> = dropboxObsoleteAudioPackPaths(
        bookId,
        JSONArray(oldPacks.map(CloudAudioPack::json)).toString(),
        JSONArray(newPacks.map(CloudAudioPack::json)).toString(),
        JSONArray(otherDevicePacks.map(CloudAudioPack::json)).toString(),
    )

    fun base64UrlNoPad(bytes: ByteArray): String = dropboxBase64urlNoPad(bytes)

    /** Generate RFC 7636 PKCE `(codeVerifier, codeChallenge)` using S256 via shared Rust core. */
    fun generatePkcePair(): Pair<String, String> {
        val pair = dropboxGeneratePkcePair()
        return pair.verifier to pair.challenge
    }

    fun pkceChallenge(verifier: String): String = dropboxPkceChallenge(verifier)

    fun generateState(): String {
        val bytes = ByteArray(16)
        SecureRandom().nextBytes(bytes)
        return bytes.toHexString()
    }

    fun authorizeUrl(
        codeChallenge: String,
        state: String,
        redirectUri: String = DropboxAndroidRedirectUri,
    ): String = dropboxAuthorizeUrl(redirectUri, codeChallenge, state)

    /** Dropbox-API-Arg header requires ASCII-safe JSON (non-ASCII escaped as \uXXXX). */
    fun apiArgHeader(json: JSONObject): String = dropboxApiArgHeader(json.toString())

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

    fun listFolderPaths(accessToken: String, folder: String, recursive: Boolean = false): List<String> =
        listFolderEntriesWithSize(accessToken, folder, recursive).map { it.first }

    fun deviceExtraStatePath(deviceId: String): String =
        "$DropboxDevicesFolder/${deviceId}_extra.json"

    fun listFolderEntriesWithSize(
        accessToken: String,
        folder: String,
        recursive: Boolean = false,
    ): List<Pair<String, Long>> =
        listPages(folder, recursive) { endpoint, payload ->
            postBytesWithRetry(
                url = endpoint,
                headers = mapOf(
                    "Authorization" to "Bearer $accessToken",
                    "Content-Type" to "application/json",
                ),
                body = payload.toString().toByteArray(Charsets.UTF_8),
            )
        }

    internal fun listPages(
        folder: String,
        recursive: Boolean,
        post: (String, JSONObject) -> Pair<Int, ByteArray>,
    ): List<Pair<String, Long>> {
        val out = mutableListOf<Pair<String, Long>>()
        var cursor: String? = null
        var relisted = false
        while (true) {
            val endpoint = if (cursor == null) {
                "https://api.dropboxapi.com/2/files/list_folder"
            } else {
                "https://api.dropboxapi.com/2/files/list_folder/continue"
            }
            val payload = if (cursor == null) {
                JSONObject().put("path", folder).apply {
                    if (recursive) put("recursive", true)
                }
            } else {
                JSONObject().put("cursor", cursor)
            }
            val (status, body) = post(endpoint, payload)
            val text = String(body, Charsets.UTF_8)
            if (status == 401) {
                throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
            }
            if (status == 409 && cursor != null && !relisted && text.contains("reset")) {
                relisted = true
                cursor = null
                out.clear()
                continue
            }
            if (status == 409 && text.contains("not_found")) {
                return emptyList()
            }
            if (status !in 200..299) {
                throw IOException("Dropbox list failed (HTTP $status).")
            }
            val json = JSONObject(text)
            val entries = json.getJSONArray("entries")
            for (i in 0 until entries.length()) {
                val row = entries.optJSONObject(i) ?: continue
                if (row.optString(".tag") == "file") {
                    val path = row.optString("path_display", row.optString("path_lower")).trim()
                    val size = row.optLong("size", 0L)
                    if (path.isNotEmpty()) out.add(path to size)
                }
            }
            if (json.getBoolean("has_more")) {
                val next = json.optString("cursor").trim()
                if (next.isEmpty() || next == cursor) throw IOException("Invalid Dropbox continuation cursor.")
                cursor = next
            } else {
                break
            }
        }
        return out
    }

    fun downloadBytes(accessToken: String, path: String, maxBytes: Long): ByteArray {
        val arg = apiArgHeader(JSONObject().put("path", path))
        val (status, body) = postBytesWithRetry(
            url = "https://content.dropboxapi.com/2/files/download",
            headers = mapOf(
                "Authorization" to "Bearer $accessToken",
                "Dropbox-API-Arg" to arg,
            ),
            body = ByteArray(0),
            maxResponseBytes = maxBytes,
            readTimeoutMs = 120_000,
        )
        if (status == 401) {
            throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
        }
        if (status !in 200..299) {
            throw IOException("Dropbox download failed for $path (HTTP $status).")
        }
        return body
    }

    fun downloadToFile(accessToken: String, path: String, destFile: File, maxBytes: Long): Long {
        val arg = apiArgHeader(JSONObject().put("path", path))
        var attempt = 0
        while (true) {
            attempt++
            val conn = (URL("https://content.dropboxapi.com/2/files/download").openConnection() as HttpURLConnection).apply {
                requestMethod = "POST"
                connectTimeout = 20_000
                readTimeout = 120_000
                doInput = true
                doOutput = true
                setRequestProperty("Authorization", "Bearer $accessToken")
                setRequestProperty("Dropbox-API-Arg", arg)
            }
            try {
                conn.setFixedLengthStreamingMode(0)
                conn.outputStream.use { }
                val code = conn.responseCode
                if (code == 401) {
                    throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
                }
                if ((code == 429 || code == 503) && attempt < 3) {
                    val waitSec = conn.getHeaderField("Retry-After")?.trim()?.toLongOrNull()?.coerceIn(1L, 15L)
                        ?: attempt.toLong()
                    Thread.sleep(waitSec * 1000L)
                    continue
                }
                if (code !in 200..299) {
                    throw IOException("Dropbox download failed for $path (HTTP $code).")
                }
                destFile.parentFile?.mkdirs()
                var total = 0L
                conn.inputStream.use { input ->
                    destFile.outputStream().buffered().use { out ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            total += n
                            if (total > maxBytes) {
                                throw IOException("Dropbox download exceeded size limit for $path.")
                            }
                            out.write(buf, 0, n)
                        }
                    }
                }
                return total
            } finally {
                conn.disconnect()
            }
        }
    }

    fun uploadBytes(accessToken: String, path: String, data: ByteArray) {
        val arg = apiArgHeader(
            JSONObject()
                .put("path", path)
                .put("mode", "overwrite")
                .put("autorename", false)
                .put("mute", true),
        )
        val (status, _) = postBytesWithRetry(
            url = "https://content.dropboxapi.com/2/files/upload",
            headers = mapOf(
                "Authorization" to "Bearer $accessToken",
                "Dropbox-API-Arg" to arg,
                "Content-Type" to "application/octet-stream",
            ),
            body = data,
            readTimeoutMs = 120_000,
        )
        if (status == 401) {
            throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
        }
        if (status !in 200..299) {
            throw IOException("Dropbox upload failed for $path (HTTP $status).")
        }
    }

    fun uploadFile(accessToken: String, path: String, file: File) {
        val len = file.length()
        if (len <= 0L) throw IOException("Cannot upload empty file to Dropbox.")
        val arg = apiArgHeader(
            JSONObject()
                .put("path", path)
                .put("mode", "overwrite")
                .put("autorename", false)
                .put("mute", true),
        )
        var attempt = 0
        while (true) {
            attempt++
            val conn = (URL("https://content.dropboxapi.com/2/files/upload").openConnection() as HttpURLConnection).apply {
                requestMethod = "POST"
                connectTimeout = 20_000
                readTimeout = 120_000
                doInput = true
                doOutput = true
                setRequestProperty("Authorization", "Bearer $accessToken")
                setRequestProperty("Dropbox-API-Arg", arg)
                setRequestProperty("Content-Type", "application/octet-stream")
                setFixedLengthStreamingMode(len)
            }
            try {
                conn.outputStream.use { out ->
                    file.inputStream().buffered().use { ins ->
                        ins.copyTo(out, 64 * 1024)
                    }
                }
                val code = conn.responseCode
                if (code == 401) {
                    throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
                }
                if ((code == 429 || code == 503) && attempt < 3) {
                    val waitSec = conn.getHeaderField("Retry-After")?.trim()?.toLongOrNull()?.coerceIn(1L, 15L)
                        ?: attempt.toLong()
                    Thread.sleep(waitSec * 1000L)
                    continue
                }
                if (code !in 200..299) {
                    throw IOException("Dropbox upload failed for $path (HTTP $code).")
                }
                return
            } finally {
                conn.disconnect()
            }
        }
    }

    /** Best-effort `/2/files/delete_v2` call. Treats `409 not_found` as idempotent success. */
    fun deletePath(accessToken: String, path: String) {
        val body = JSONObject().put("path", path).toString().toByteArray(Charsets.UTF_8)
        val (code, resp) = postBytesWithRetry(
            url = "https://api.dropboxapi.com/2/files/delete_v2",
            headers = mapOf(
                "Authorization" to "Bearer $accessToken",
                "Content-Type" to "application/json",
            ),
            body = body,
        )
        if (code == 401) throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
        if (code in 200..299) return
        val text = String(resp, Charsets.UTF_8)
        if (code == 409 && text.contains("not_found")) return
        throw IOException("Dropbox delete failed for $path (HTTP $code).")
    }

    /** Move a file via `/2/files/move_v2`. Returns `true` if moved, `false` on conflict/not_found. */
    fun movePath(accessToken: String, fromPath: String, toPath: String): Boolean {
        val body = JSONObject()
            .put("from_path", fromPath)
            .put("to_path", toPath)
            .put("autorename", false)
            .toString()
            .toByteArray(Charsets.UTF_8)
        val (code, resp) = postBytesWithRetry(
            url = "https://api.dropboxapi.com/2/files/move_v2",
            headers = mapOf(
                "Authorization" to "Bearer $accessToken",
                "Content-Type" to "application/json",
            ),
            body = body,
        )
        if (code == 401) throw DropboxAuthExpiredException("Dropbox authorization expired. Tap Reconnect.")
        if (code in 200..299) return true
        val text = String(resp, Charsets.UTF_8)
        if (code == 409 && (text.contains("not_found") || text.contains("conflict"))) return false
        throw IOException("Dropbox move failed from $fromPath to $toPath (HTTP $code).")
    }

    private fun postBytesWithRetry(
        url: String,
        headers: Map<String, String>,
        body: ByteArray,
        maxResponseBytes: Long = 2 * 1024 * 1024L,
        readTimeoutMs: Int = 30_000,
    ): Pair<Int, ByteArray> {
        var attempt = 0
        while (true) {
            attempt++
            val (code, bytes, retryAfter) = postBytesInner(url, headers, body, maxResponseBytes, readTimeoutMs)
            if ((code == 429 || code == 503) && attempt < 3) {
                val waitSec = retryAfter?.coerceIn(1L, 15L) ?: attempt.toLong()
                Thread.sleep(waitSec * 1000L)
                continue
            }
            return code to bytes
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
        val (code, bytes, _) = postBytesInner(url, headers, body, maxResponseBytes, readTimeoutMs)
        return code to bytes
    }

    private fun postBytesInner(
        url: String,
        headers: Map<String, String>,
        body: ByteArray,
        maxResponseBytes: Long = 2 * 1024 * 1024L,
        readTimeoutMs: Int = 30_000,
    ): Triple<Int, ByteArray, Long?> {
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
            val retryAfter = conn.getHeaderField("Retry-After")?.trim()?.toLongOrNull()
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            if (stream == null) return Triple(code, ByteArray(0), retryAfter)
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
                return Triple(code, out.toByteArray(), retryAfter)
            }
        } finally {
            conn.disconnect()
        }
    }
}
