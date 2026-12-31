package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.dropboxApiArgHeader
import io.github.caocaochan.hanstat.readerbridge.dropboxAuthorizeUrl
import io.github.caocaochan.hanstat.readerbridge.dropboxBase64urlNoPad
import io.github.caocaochan.hanstat.readerbridge.dropboxCloudAnalysisPath
import io.github.caocaochan.hanstat.readerbridge.dropboxCloudAudioPackPath
import io.github.caocaochan.hanstat.readerbridge.dropboxCloudBookPath
import io.github.caocaochan.hanstat.readerbridge.dropboxDeviceStatePath
import io.github.caocaochan.hanstat.readerbridge.dropboxGeneratePkcePair
import io.github.caocaochan.hanstat.readerbridge.dropboxObsoleteAudioPackPaths
import io.github.caocaochan.hanstat.readerbridge.dropboxPkceChallenge
import io.github.caocaochan.hanstat.readerbridge.dropboxReadDeviceState
import io.github.caocaochan.hanstat.readerbridge.dropboxSanitizeAndValidateDeviceStateJson
import java.io.IOException
import java.net.URLEncoder
import java.security.SecureRandom
import org.json.JSONArray
import org.json.JSONObject

internal const val DropboxAppKey = "7uvxsvd5x9vuysi"
internal const val DropboxAndroidRedirectUri = "yedu://dropbox/callback"
internal const val DropboxOAuthAuthorizeUrl = "https://www.dropbox.com/oauth2/authorize"
internal const val DropboxOAuthTokenUrl = "https://api.dropboxapi.com/oauth2/token"
internal const val DropboxStateVersion = 1
internal const val DropboxDevicesFolder = "/devices"
internal const val DropboxBooksFolder = "/books"
internal const val DropboxAnalysisFolder = "/analysis"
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
internal const val DropboxMaxAnalysisBytes = 16L * 1024 * 1024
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
    val analysisMetaJson: JSONObject? = null,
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
        analysisMetaJson = analysisMetaJson,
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
            if (analysisMetaJson != null) {
                put("analysis", analysisMetaJson)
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
                analysisMetaJson = obj.optJSONObject("analysis"),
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
        /**
         * What a device wrote, and [extra], its second file if it has one. What can't be read or is not
         * valid is told in [notes] and left out.
         */
        fun read(json: ByteArray, extra: ByteArray?, notes: MutableList<String>): DeviceCloudState {
            val state = dropboxReadDeviceState(json, extra)
            notes += state.notes
            return fromJson(JSONObject(state.json), notes)
        }

        /** Without [notes], anything that is not valid is an error. */
        fun fromJson(root: JSONObject, notes: MutableList<String>? = null): DeviceCloudState {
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
                    if (books.size >= MaxLanBooks) {
                        if (notes == null) throw IOException("Too many books in Dropbox state.")
                        break
                    }
                    val key = keys.next()
                    val row = booksObj.optJSONObject(key) ?: continue
                    try {
                        books[key] = CloudBookState.fromJson(key, row)
                    } catch (failure: Exception) {
                        if (notes == null) throw failure
                        notes += "“${row.optString("title").take(80)}” was left out: ${failure.message}"
                    }
                }
            }
            val settings = root.optJSONObject("settings")?.readPortableSettings(notes) ?: LanPortableSettings()
            val sessions = root.optJSONArray("sessions")?.readSyncSessions(notes).orEmpty()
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

    /** The refresh token for the account the user has signed in to. */
    fun exchangeCode(code: String, codeVerifier: String): String {
        val form = listOf(
            "code" to code,
            "grant_type" to "authorization_code",
            "client_id" to DropboxAppKey,
            "code_verifier" to codeVerifier,
            "redirect_uri" to DropboxAndroidRedirectUri,
        ).joinToString("&") { (k, v) -> "$k=${URLEncoder.encode(v, "UTF-8")}" }
        val answer = DropboxHttp.send(
            DropboxOAuthTokenUrl, mapOf("Content-Type" to "application/x-www-form-urlencoded"), form.encodeToByteArray(), 60, 1L shl 20,
        ) {}
        if (answer.status.toInt() !in 200..299) throw IOException("Dropbox refused the sign-in (${answer.status}).")
        return JSONObject(answer.body.decodeToString()).optString("refresh_token").trim()
            .ifEmpty { throw IOException("Dropbox did not finish the sign-in. Try again.") }
    }

    fun deviceExtraStatePath(deviceId: String): String =
        "$DropboxDevicesFolder/${deviceId}_extra.json"

    fun cloudAnalysisPath(bookId: String, hash: String): String =
        dropboxCloudAnalysisPath(bookId, hash)
}
