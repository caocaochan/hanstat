package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.LruCache
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.DuChineseChapterInput
import io.github.caocaochan.hanstat.readerbridge.DuruEditionEntry
import io.github.caocaochan.hanstat.readerbridge.SlowChineseEpisodeEntry
import io.github.caocaochan.hanstat.readerbridge.buildDuchineseEpub
import io.github.caocaochan.hanstat.readerbridge.buildSlowChineseEpub
import io.github.caocaochan.hanstat.readerbridge.duchineseCrdHash
import io.github.caocaochan.hanstat.readerbridge.duchineseEpubChapterLabel
import io.github.caocaochan.hanstat.readerbridge.duchineseEpubModified
import io.github.caocaochan.hanstat.readerbridge.duchineseExtractCsrfToken
import io.github.caocaochan.hanstat.readerbridge.duchineseParseArticleLesson
import io.github.caocaochan.hanstat.readerbridge.duchineseParsePastedCookies
import io.github.caocaochan.hanstat.readerbridge.duchineseParsePublishedCatalogue
import io.github.caocaochan.hanstat.readerbridge.duchineseResolveUrl
import io.github.caocaochan.hanstat.readerbridge.duruCatalogueEntries
import io.github.caocaochan.hanstat.readerbridge.duruVerifyFile
import io.github.caocaochan.hanstat.readerbridge.parseSlowChineseArchive
import io.github.caocaochan.hanstat.readerbridge.parseSlowChineseTranscript
import io.github.caocaochan.hanstat.readerbridge.slowChineseSyncedPaths
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONObject

internal enum class DuChineseLevel(val label: String, val rank: Int) {
    Newbie("Newbie", 0),
    Elementary("Elementary", 1),
    Intermediate("Intermediate", 2),
    UpperIntermediate("Upper intermediate", 3),
    Advanced("Advanced", 4),
    Master("Master", 5),
    Unknown("Other", 6),
    ;

    companion object {
        fun parse(raw: String): DuChineseLevel = when (raw.trim().lowercase().replace('_', ' ').replace('-', ' ')) {
            "newbie" -> Newbie
            "elementary" -> Elementary
            "intermediate" -> Intermediate
            "upper intermediate" -> UpperIntermediate
            "advanced" -> Advanced
            "master" -> Master
            else -> Unknown
        }
    }
}

internal data class DuChineseCourse(
    val id: ULong,
    val title: String,
    val description: String,
    val group: String,
    val levels: List<String>,
    val lessonCount: Int,
    val placeholderCount: Int,
    val lessonsUrl: String,
    val imageUrl: String?,
    val releaseAt: String?,
    val articleLessonId: String? = null,
    val articleFree: Boolean = false,
    val largeImageUrl: String? = null,
) {
    val level: DuChineseLevel
        get() = levels.map(DuChineseLevel::parse).minByOrNull { it.rank } ?: DuChineseLevel.Unknown

    val groupLabel: String
        get() = when (group) {
            "short_stories" -> "Story"
            "courses" -> "Course"
            "article_collections" -> "Collection"
            "articles" -> "Article"
            else -> "Reading"
        }

    val pageUrl: String
        get() {
            val clean = lessonsUrl.removeSuffix(".json").removeSuffix("/lessons")
            return if (clean.startsWith("http")) clean else "https://duchinese.net$clean"
        }

    /** Canonical `<dc:source>` URL matching desktop's `duchinese::epub_source_url`. */
    val epubSourceUrl: String
        get() = if (lessonsUrl.startsWith("http")) lessonsUrl else "https://duchinese.net$lessonsUrl"

    /** Canonical EPUB cover URL matching desktop (`large_image_url` preferred over `medium_image_url`). */
    val epubCoverUrl: String?
        get() = largeImageUrl?.takeIf { it.isNotBlank() } ?: imageUrl?.takeIf { it.isNotBlank() }

    fun catalogueKey(traditional: Boolean): String =
        "duchinese:$id:${if (traditional) "trad" else "simp"}"
}

internal data class DuChineseLesson(
    val id: String,
    val title: String,
    val coursePosition: Int,
    val free: Boolean,
    val crdUrl: String?,
    val audioUrl: String?,
    val releaseAt: String? = null,
) {
    val readable: Boolean get() = !crdUrl.isNullOrBlank()
    val hasAudio: Boolean get() = !audioUrl.isNullOrBlank()
}

internal data class DuChineseAccountState(
    val signedIn: Boolean = false,
    val email: String = "",
    val hasCookies: Boolean = false,
)

internal data class CatalogueEditionRecord(
    val bookId: String,
    val updatedAt: Long,
    val chapterCount: Int,
    val hasAudio: Boolean,
    val optionsJson: String = "",
)

internal data class SlowChineseDownloadResult(
    val epubFile: File,
    val filename: String,
    val hasAudio: Boolean,
    val hasExactTimings: Boolean,
)

internal data class DuChineseDownloadResult(
    val epubFile: File,
    val filename: String,
    val importedChapters: Int,
    val totalChapters: Int,
    val nativeChapters: Map<Int, Pair<File, ByteArray>>,
)

internal data class CataloguePrefs(
    val source: String = "DuChinese",
    val duLevels: Set<String> = emptySet(),
    val duKind: String = "All",
    val duSort: String = "Level",
    val duHideImported: Boolean = false,
    val duTraditional: Boolean = false,
    val duTranslations: Boolean = false,
    val duIncludeAudio: Boolean = true,
    val duEstimateAll: Boolean = false,
    val slowIncludeAudio: Boolean = true,
    val duruTier: Int = 0,
    val duruHideImported: Boolean = false,
)

internal data class DuChineseEstimate(
    val key: String,
    val coveragePercent: Float,
    val chapter: Int,
    val totalCharacters: Long = 0L,
    val unknownUniqueWords: Int = 0,
) {
    fun matches(inputsKey: String): Boolean =
        inputsKey.isNotEmpty() && key.startsWith("$inputsKey|")
}

internal data class DuruCoverageEstimate(
    val coveragePercent: Float,
    val totalCharacters: Long,
    val uniqueWords: Int,
    val unknownUniqueWords: Int,
)

internal class CataloguesStore(context: Context, accountPrefsName: String = "duchinese_account") {
    private val appContext = context.applicationContext
    private val dir = File(appContext.filesDir, "catalogues").apply { mkdirs() }
    private val stagingDir = File(appContext.cacheDir, "catalogue_downloads").apply { mkdirs() }
    private val duruPreviewDir = File(appContext.cacheDir, "duru_preview").apply { mkdirs() }
    private val coverCacheDir = File(appContext.cacheDir, "du_covers").apply { mkdirs() }
    private val duEstimateCacheDir = File(appContext.cacheDir, "du_estimates").apply { mkdirs() }
    private val duLessonsCacheDir = File(duEstimateCacheDir, "lessons").apply { mkdirs() }
    private val duCrdCacheDir = File(duEstimateCacheDir, "crd").apply { mkdirs() }
    private val duEstimatesFile = File(duEstimateCacheDir, "estimates.json")
    private val coverMemCache = LruCache<String, Bitmap>(if (BuildConfig.EREADER_BUILD) 16 else 48)

    fun trimMemory() {
        coverMemCache.evictAll()
    }
    private val accountPrefs = appContext.getSharedPreferences(accountPrefsName, Context.MODE_PRIVATE)
    private val cataloguePrefs = appContext.getSharedPreferences("catalogue_prefs", Context.MODE_PRIVATE)
    private val editionsFile = File(dir, "editions.json")
    private val slowArchiveCache = File(dir, "slow_chinese_archive.html")
    private val duCatalogueCache = File(dir, "duchinese_catalogue.json")

    fun loadPrefs(): CataloguePrefs = CataloguePrefs(
        source = cataloguePrefs.getString("source", "DuChinese") ?: "DuChinese",
        duLevels = cataloguePrefs.getStringSet("du_levels", emptySet()).orEmpty().toSet(),
        duKind = cataloguePrefs.getString("du_kind", "All") ?: "All",
        duSort = cataloguePrefs.getString("du_sort", "Level") ?: "Level",
        duHideImported = cataloguePrefs.getBoolean("du_hide_imported", false),
        duTraditional = cataloguePrefs.getBoolean("du_traditional", false),
        duTranslations = cataloguePrefs.getBoolean("du_translations", false),
        duIncludeAudio = cataloguePrefs.getBoolean("du_include_audio", true),
        duEstimateAll = cataloguePrefs.getBoolean("du_estimate_all", false),
        slowIncludeAudio = cataloguePrefs.getBoolean("slow_include_audio", true),
        duruTier = cataloguePrefs.getInt("duru_tier", 0).coerceIn(0, 6),
        duruHideImported = cataloguePrefs.getBoolean("duru_hide_imported", false),
    )

    fun savePrefs(prefs: CataloguePrefs) {
        cataloguePrefs.edit {
            putString("source", prefs.source)
            putStringSet("du_levels", prefs.duLevels)
            putString("du_kind", prefs.duKind)
            putString("du_sort", prefs.duSort)
            putBoolean("du_hide_imported", prefs.duHideImported)
            putBoolean("du_traditional", prefs.duTraditional)
            putBoolean("du_translations", prefs.duTranslations)
            putBoolean("du_include_audio", prefs.duIncludeAudio)
            putBoolean("du_estimate_all", prefs.duEstimateAll)
            putBoolean("slow_include_audio", prefs.slowIncludeAudio)
            putInt("duru_tier", prefs.duruTier.coerceIn(0, 6))
            putBoolean("duru_hide_imported", prefs.duruHideImported)
        }
    }

    fun loadSlowChineseSyncedPaths(): Set<String> = slowChineseSyncedPaths().toSet()

    fun loadDuCoverBitmap(url: String): Bitmap? {
        val clean = url.trim()
        if (!clean.startsWith("https://") && !clean.startsWith("http://")) return null
        coverMemCache.get(clean)?.let { return it }
        val key = sha256HexString(clean).take(24)
        val cached = File(coverCacheDir, "$key.img")
        val bytes = if (cached.isFile && cached.length() in 64L..(2L * 1024 * 1024)) {
            runCatching { cached.readBytes() }.getOrNull()
        } else {
            runCatching {
                val conn = openConnection(clean, accept = "image/*", includeDuCookies = false)
                try {
                    if (conn.responseCode !in 200..299) return@runCatching null
                    val out = ByteArrayOutputStream()
                    val buf = ByteArray(16 * 1024)
                    conn.inputStream.use { input ->
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            if (out.size() + n > 2 * 1024 * 1024) return@runCatching null
                            out.write(buf, 0, n)
                        }
                    }
                    val data = out.toByteArray()
                    coverCacheDir.mkdirs()
                    quietly { cached.writeBytes(data) }
                    data
                } finally {
                    conn.disconnect()
                }
            }.getOrNull()
        } ?: return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
        var sample = 1
        while (maxDim / sample > 240) sample *= 2
        val decoded = BitmapFactory.decodeByteArray(
            bytes, 0, bytes.size,
            BitmapFactory.Options().apply { inSampleSize = sample },
        ) ?: return null
        coverMemCache.put(clean, decoded)
        return decoded
    }

    private fun sha256HexString(text: String): String =
        MessageDigest.getInstance("SHA-256")
            .digest(text.toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }

    // -----------------------------------------------------------------------
    // Edition tracking (for Open / Update edition & reading position carry-over)
    // -----------------------------------------------------------------------

    fun loadEditions(): Map<String, CatalogueEditionRecord> {
        if (!editionsFile.isFile) return emptyMap()
        return runCatching {
            val root = JSONObject(editionsFile.readText(Charsets.UTF_8))
            buildMap {
                val keys = root.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    val obj = root.optJSONObject(key) ?: continue
                    val bookId = obj.optString("bookId").trim()
                    if (bookId.length == 64) {
                        put(
                            key,
                            CatalogueEditionRecord(
                                bookId = bookId,
                                updatedAt = obj.optLong("updatedAt", 0L),
                                chapterCount = obj.optInt("chapterCount", 1),
                                hasAudio = obj.optBoolean("hasAudio", false),
                                optionsJson = obj.optString("optionsJson", ""),
                            ),
                        )
                    }
                }
            }
        }.getOrDefault(emptyMap())
    }

    fun recordEdition(key: String, record: CatalogueEditionRecord): Map<String, CatalogueEditionRecord> {
        val current = loadEditions().toMutableMap()
        current[key] = record
        val root = JSONObject()
        current.forEach { (k, v) ->
            root.put(
                k,
                JSONObject().apply {
                    put("bookId", v.bookId)
                    put("updatedAt", v.updatedAt)
                    put("chapterCount", v.chapterCount)
                    put("hasAudio", v.hasAudio)
                    if (v.optionsJson.isNotEmpty()) put("optionsJson", v.optionsJson)
                },
            )
        }
        dir.mkdirs()
        editionsFile.writeText(root.toString(), Charsets.UTF_8)
        return current
    }

    // -----------------------------------------------------------------------
    // 두루책방 (Duru) — 124 verified Korean picture-book EPUB 3 editions
    // -----------------------------------------------------------------------

    fun loadDuruEntries(): List<DuruEditionEntry> = duruCatalogueEntries()

    private fun duruPreviewFile(entry: DuruEditionEntry): File =
        File(duruPreviewDir, "duru_${entry.id}_${entry.sha256.take(12)}.epub")

    private fun verifyDuruFile(file: File, entry: DuruEditionEntry): Boolean =
        file.isFile && duruVerifyFile(file.absolutePath, entry.bytes, entry.sha256)

    suspend fun downloadDuruForEstimate(
        entry: DuruEditionEntry,
        onProgress: (String) -> Unit = {},
    ): File {
        val cached = duruPreviewFile(entry)
        if (verifyDuruFile(cached, entry)) return cached
        val downloaded = downloadDuruEdition(entry, onProgress)
        duruPreviewDir.mkdirs()
        if (!downloaded.renameTo(cached)) {
            downloaded.copyTo(cached, overwrite = true)
            downloaded.delete()
        }
        return cached
    }

    suspend fun downloadDuruEdition(
        entry: DuruEditionEntry,
        onProgress: (String) -> Unit = {},
    ): File {
        stagingDir.mkdirs()
        val dest = File(stagingDir, "duru_${entry.id}_${System.nanoTime()}.epub")
        val cached = duruPreviewFile(entry)
        if (verifyDuruFile(cached, entry)) {
            cached.copyTo(dest, overwrite = true)
            return dest
        }
        onProgress("Downloading ${entry.title}…")
        val digest = MessageDigest.getInstance("SHA-256")
        var total = 0L
        val conn = openConnection(entry.downloadUrl, accept = "*/*", includeDuCookies = false)
        try {
            val code = conn.responseCode
            if (code !in 200..299) {
                throw IOException("두루책방 returned HTTP $code for ${entry.title}.")
            }
            val expected = entry.bytes.toLong()
            val buf = ByteArray(32 * 1024)
            conn.inputStream.use { input ->
                dest.outputStream().use { out ->
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val n = input.read(buf)
                        if (n < 0) break
                        total += n
                        if (total > expected + 1024L * 1024L) {
                            throw IOException("Downloaded file exceeded expected size for ${entry.title}.")
                        }
                        digest.update(buf, 0, n)
                        out.write(buf, 0, n)
                        if (expected > 0) {
                            val pct = ((total * 100L) / expected).coerceIn(0L, 100L)
                            onProgress("Downloading ${entry.title}… $pct%")
                        }
                    }
                }
            }
        } catch (err: Exception) {
            dest.delete()
            throw err
        } finally {
            conn.disconnect()
        }
        val sha = digest.digest().joinToString("") { "%02x".format(it) }
        if (total != entry.bytes.toLong() || !sha.equals(entry.sha256, ignoreCase = true)) {
            dest.delete()
            throw IOException("Verified checksum mismatch for ${entry.title}. The publisher file may have changed.")
        }
        return dest
    }

    // -----------------------------------------------------------------------
    // Slow Chinese — live archive + transcript + archive.org MP3 + SMIL
    // -----------------------------------------------------------------------

    fun loadCachedSlowChinese(): List<SlowChineseEpisodeEntry> {
        if (!slowArchiveCache.isFile) return emptyList()
        return runCatching {
            parseSlowChineseArchive(slowArchiveCache.readText(Charsets.UTF_8))
        }.getOrDefault(emptyList())
    }

    suspend fun fetchSlowChineseArchive(): List<SlowChineseEpisodeEntry> {
        val html = fetchText(SLOW_ARCHIVE_URL)
        val parsed = parseSlowChineseArchive(html)
        if (parsed.isEmpty()) {
            throw IOException("Slow Chinese archive loaded, but no episodes were found.")
        }
        dir.mkdirs()
        slowArchiveCache.writeText(html, Charsets.UTF_8)
        return parsed
    }

    suspend fun downloadSlowChineseEpisode(
        episode: SlowChineseEpisodeEntry,
        includeAudio: Boolean,
        onProgress: (String) -> Unit = {},
    ): SlowChineseDownloadResult {
        onProgress("Fetching transcript for ${episode.title}…")
        val html = fetchText(episode.url)
        val transcript = parseSlowChineseTranscript(html)
        if (transcript.paragraphs.isEmpty()) {
            throw IOException("No Chinese transcript paragraphs were found for ${episode.title}.")
        }
        val scAudioUrl = transcript.audioUrl
        val audioBytes = if (includeAudio && !scAudioUrl.isNullOrBlank()) {
            onProgress("Downloading Slow Chinese audio…")
            runCatching { fetchBytes(scAudioUrl, maxBytes = 40 * 1024 * 1024) { pct ->
                onProgress("Downloading Slow Chinese audio… $pct%")
            } }.getOrNull()
        } else {
            null
        }
        onProgress("Building EPUB…")
        stagingDir.mkdirs()
        val dest = File(stagingDir, "slow_${System.nanoTime()}.epub")
        val hasTimings = buildSlowChineseEpub(
            path = episode.path,
            title = episode.title,
            author = transcript.author,
            modified = transcript.modified,
            paragraphs = transcript.paragraphs,
            audioUrl = transcript.audioUrl,
            audioBytes = audioBytes,
            destPath = dest.absolutePath,
        )
        val safeName = sanitizeFilename(episode.title, "slow-chinese") + ".epub"
        return SlowChineseDownloadResult(
            epubFile = dest,
            filename = safeName,
            hasAudio = audioBytes != null,
            hasExactTimings = hasTimings,
        )
    }

    // -----------------------------------------------------------------------
    // DuChinese — published catalogue, account session, lessons, .crd + MP3
    // -----------------------------------------------------------------------

    fun accountState(): DuChineseAccountState {
        val cookies = loadCookies()
        return DuChineseAccountState(
            signedIn = cookies.isNotEmpty() && accountPrefs.getBoolean("verified", false),
            email = accountPrefs.getString("email", "").orEmpty(),
            hasCookies = cookies.isNotEmpty(),
        )
    }

    private fun duCookieKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val existing = ks.getKey(DU_COOKIE_KEY_ALIAS, null) as? SecretKey
        if (existing != null) return existing
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(
                DU_COOKIE_KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    private fun sealCookiePayload(plain: String): String = runCatching {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, duCookieKey())
        val iv = cipher.iv
        val ct = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        val blob = ByteArray(1 + iv.size + ct.size)
        blob[0] = iv.size.toByte()
        System.arraycopy(iv, 0, blob, 1, iv.size)
        System.arraycopy(ct, 0, blob, 1 + iv.size, ct.size)
        "enc:" + Base64.encodeToString(blob, Base64.NO_WRAP)
    }.getOrElse { "plain:$plain" }

    private fun unsealCookiePayload(stored: String): String? = when {
        stored.startsWith("enc:") -> runCatching {
            val blob = Base64.decode(stored.removePrefix("enc:"), Base64.NO_WRAP)
            val ivLen = blob[0].toInt() and 0xFF
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, duCookieKey(), GCMParameterSpec(128, blob, 1, ivLen))
            String(cipher.doFinal(blob, 1 + ivLen, blob.size - 1 - ivLen), Charsets.UTF_8)
        }.getOrNull()
        stored.startsWith("plain:") -> stored.removePrefix("plain:")
        else -> stored
    }

    private fun loadCookies(): MutableMap<String, String> {
        val sealed = accountPrefs.getString("cookies_enc", null)
        val raw = if (sealed != null) {
            unsealCookiePayload(sealed)
        } else {
            // Migrate legacy plaintext cookies_json into Keystore-sealed storage.
            val legacy = accountPrefs.getString("cookies_json", null)
            if (legacy != null) {
                accountPrefs.edit {
                    putString("cookies_enc", sealCookiePayload(legacy))
                    remove("cookies_json")
                }
            }
            legacy
        } ?: return linkedMapOf()
        return runCatching {
            val obj = JSONObject(raw)
            linkedMapOf<String, String>().apply {
                val keys = obj.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    val v = obj.optString(k)
                    if (k.isNotBlank() && v.isNotBlank()) put(k, v)
                }
            }
        }.getOrDefault(linkedMapOf())
    }

    private fun saveCookies(cookies: Map<String, String>, email: String? = null, verified: Boolean? = null) {
        val obj = JSONObject()
        cookies.forEach { (k, v) -> obj.put(k, v) }
        accountPrefs.edit {
            putString("cookies_enc", sealCookiePayload(obj.toString()))
            remove("cookies_json")
            if (email != null) putString("email", email)
            if (verified != null) putBoolean("verified", verified)
        }
    }

    fun signOutDuChinese() {
        accountPrefs.edit {
            remove("cookies_enc")
            remove("cookies_json")
            remove("email")
            putBoolean("verified", false)
        }
    }

    suspend fun signInDuChineseWithPassword(email: String, password: String): DuChineseAccountState {
        val cleanEmail = email.trim()
        if (cleanEmail.isEmpty() || password.isEmpty()) {
            throw IOException("Enter both your DuChinese email and password.")
        }
        val cookies = linkedMapOf<String, String>()
        val (getCode, getBody) = duGet("/accounts/sign_in", "text/html", cookies)
        if (getCode != 200) {
            throw IOException("DuChinese sign-in page returned HTTP $getCode.")
        }
        val token = extractFormToken(String(getBody, Charsets.UTF_8))
            ?: throw IOException("Could not find DuChinese's sign-in token. Try pasting your session cookie instead.")

        val form = listOf(
            "authenticity_token" to token,
            "account[email]" to cleanEmail,
            "account[password]" to password,
        ).joinToString("&") { (k, v) ->
            "${URLEncoder.encode(k, "UTF-8")}=${URLEncoder.encode(v, "UTF-8")}"
        }
        val postConn = openConnection("$DU_BASE/accounts/sign_in", accept = "text/html", includeDuCookies = false).apply {
            requestMethod = "POST"
            doOutput = true
            instanceFollowRedirects = false
            setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
            setRequestProperty("Origin", DU_BASE)
            setRequestProperty("Referer", "$DU_BASE/accounts/sign_in")
            val header = cookieHeader(cookies)
            if (header.isNotEmpty()) setRequestProperty("Cookie", header)
        }
        val postCode: Int
        val location: String
        try {
            currentCoroutineContext().ensureActive()
            postConn.outputStream.use { it.write(form.toByteArray(Charsets.UTF_8)) }
            postCode = postConn.responseCode
            absorbSetCookies(postConn, cookies)
            location = postConn.getHeaderField("Location").orEmpty()
        } finally {
            postConn.disconnect()
        }
        val accepted = postCode in 300..399 && !location.contains("/accounts/sign_in")
        if (!accepted) {
            throw IOException(
                when {
                    postCode == 429 -> "DuChinese rate-limited sign-in attempts. Wait a little before retrying."
                    postCode >= 500 -> "DuChinese returned HTTP $postCode. Try again later."
                    else -> "DuChinese did not accept that email and password."
                },
            )
        }
        val verified = verifyDuSession(cookies)
        if (!verified) {
            throw IOException("DuChinese accepted sign-in, but did not confirm an active session.")
        }
        saveCookies(cookies, email = cleanEmail, verified = true)
        return accountState()
    }

    suspend fun signInDuChineseWithCookie(rawInput: String): DuChineseAccountState {
        if (rawInput.isBlank()) {
            throw IOException("Paste your DuChinese session cookie or Cookie header.")
        }
        val cookies = linkedMapOf<String, String>()
        duchineseParsePastedCookies(rawInput).forEach { cookies[it.name] = it.value }
        if (cookies.isEmpty()) {
            throw IOException("No valid cookie pairs found in that input.")
        }
        val verified = verifyDuSession(cookies)
        if (!verified) {
            throw IOException("DuChinese did not recognize that session cookie (expired or incomplete).")
        }
        saveCookies(cookies, email = "Cookie session", verified = true)
        return accountState()
    }

    suspend fun checkDuChineseSession(): Boolean {
        val cookies = loadCookies()
        if (cookies.isEmpty()) return false
        val ok = verifyDuSession(cookies)
        saveCookies(cookies, verified = ok)
        return ok
    }

    private suspend fun verifyDuSession(cookies: MutableMap<String, String>): Boolean {
        if (cookies.isEmpty()) return false
        val (code, _) = duGet("/flashcards/status.json", "application/json", cookies)
        return code == 200
    }

    fun loadCachedDuChinese(): Pair<Long, List<DuChineseCourse>>? {
        if (!duCatalogueCache.isFile) return null
        return runCatching {
            parsePublishedDuCatalogue(duCatalogueCache.readText(Charsets.UTF_8))
        }.getOrNull()
    }

    suspend fun fetchDuChineseCatalogue(): Pair<Long, List<DuChineseCourse>> {
        val text = fetchText(DU_PUBLISHED_URL, maxBytes = 20 * 1024 * 1024)
        val parsed = parsePublishedDuCatalogue(text)
        dir.mkdirs()
        duCatalogueCache.writeText(text, Charsets.UTF_8)
        return parsed
    }

    suspend fun downloadDuChineseCourse(
        course: DuChineseCourse,
        traditional: Boolean,
        includeTranslations: Boolean,
        includeAudio: Boolean,
        onProgress: (String) -> Unit = {},
    ): DuChineseDownloadResult {
        val cookies = loadCookies()
        onProgress("Fetching chapter list for ${course.title}…")
        val lessons = fetchDuLessons(course, cookies)
        val readable = lessons.filter { it.readable }
        if (readable.isEmpty()) {
            val hint = if (cookies.isEmpty()) {
                "Sign in to your DuChinese account to import paid chapters."
            } else {
                "Your DuChinese account does not currently have access to any chapters of ${course.title}."
            }
            throw IOException(hint)
        }
        if (cookies.isNotEmpty()) saveCookies(cookies)

        val coverBytes = course.epubCoverUrl
            ?.takeIf { it.startsWith(DU_STATIC) }
            ?.let { url -> runCatching { fetchBytes(url, maxBytes = 4 * 1024 * 1024) }.getOrNull() }

        stagingDir.mkdirs()
        val chapterInputs = ArrayList<DuChineseChapterInput>(readable.size)
        val nativeChapters = LinkedHashMap<Int, Pair<File, ByteArray>>()

        readable.forEachIndexed { idx, lesson ->
            currentCoroutineContext().ensureActive()
            onProgress("Downloading chapter ${idx + 1} of ${readable.size}: ${lesson.title.ifBlank { "#${idx + 1}" }}")
            val crdUrl = lesson.crdUrl ?: return@forEachIndexed
            if (!crdUrl.startsWith(DU_STATIC)) {
                throw IOException("Unexpected DuChinese text URL: $crdUrl")
            }
            val crdHash = duchineseCrdHash(crdUrl)
            val crdBytes = readCachedDuCrd(lesson.id, crdHash) ?: fetchBytes(crdUrl, maxBytes = 8 * 1024 * 1024).also {
                writeCachedDuCrd(lesson.id, crdHash, it)
            }
            chapterInputs.add(
                DuChineseChapterInput(
                    lessonId = lesson.id,
                    label = duchineseEpubChapterLabel(idx.toUInt(), lesson.title),
                    crdJson = crdBytes,
                ),
            )
            if (includeAudio && !lesson.audioUrl.isNullOrBlank() && lesson.audioUrl.startsWith(DU_STATIC)) {
                onProgress("Downloading audio ${idx + 1} of ${readable.size}…")
                quietly {
                    val mp3Bytes = fetchBytes(lesson.audioUrl, maxBytes = 30 * 1024 * 1024)
                    val tmpMp3 = File(stagingDir, "du_audio_${course.id}_${idx}_${System.nanoTime()}.mp3")
                    tmpMp3.writeBytes(mp3Bytes)
                    nativeChapters[idx] = tmpMp3 to crdBytes
                }
            }
        }

        if (chapterInputs.isEmpty()) {
            throw IOException("No readable chapters could be downloaded for ${course.title}.")
        }
        onProgress("Building EPUB for ${course.title}…")
        val epubFile = File(stagingDir, "du_${course.id}_${System.nanoTime()}.epub")
        val modified = duchineseEpubModified(lessons.map { it.releaseAt })
        val builtCount = buildDuchineseEpub(
            courseId = course.id,
            title = course.title,
            description = course.description,
            sourceUrl = course.epubSourceUrl,
            traditional = traditional,
            translations = includeTranslations,
            modified = modified,
            coverBytes = coverBytes,
            chapters = chapterInputs,
            destPath = epubFile.absolutePath,
        ).toInt()
        val suffix = if (traditional) " (Traditional)" else ""
        val filename = sanitizeFilename("${course.title}$suffix", "duchinese-${course.id}") + ".epub"
        return DuChineseDownloadResult(
            epubFile = epubFile,
            filename = filename,
            importedChapters = builtCount,
            totalChapters = lessons.size.coerceAtLeast(builtCount),
            nativeChapters = nativeChapters,
        )
    }

    /** Download missing DuChinese native chapter MP3s + timing JSONs without rebuilding the EPUB. */
    suspend fun downloadDuChineseMissingAudio(
        course: DuChineseCourse,
        bookId: String,
        audioStore: BookAudioStore,
        onProgress: (String) -> Unit = {},
    ): Int {
        val cookies = loadCookies()
        onProgress("Checking chapter audio for ${course.title}…")
        val lessons = fetchDuLessons(course, cookies).filter { it.readable }
        if (lessons.isEmpty()) {
            throw IOException("No readable chapters found for ${course.title}.")
        }
        if (cookies.isNotEmpty()) saveCookies(cookies)
        stagingDir.mkdirs()
        val nativeDir = File(audioStore.bookAudioDir(bookId), "native")
        var downloaded = 0
        lessons.forEachIndexed { idx, lesson ->
            currentCoroutineContext().ensureActive()
            val existingMp3 = File(nativeDir, "$idx.mp3")
            val existingJson = File(nativeDir, "$idx.json")
            if (existingMp3.isFile && existingMp3.length() > 128L && existingJson.isFile) {
                return@forEachIndexed
            }
            val crdUrl = lesson.crdUrl ?: return@forEachIndexed
            val audioUrl = lesson.audioUrl ?: return@forEachIndexed
            if (!crdUrl.startsWith(DU_STATIC) || !audioUrl.startsWith(DU_STATIC)) return@forEachIndexed
            onProgress("Downloading audio ${idx + 1} of ${lessons.size}…")
            val crdBytes = fetchBytes(crdUrl, maxBytes = 8 * 1024 * 1024)
            val mp3Bytes = fetchBytes(audioUrl, maxBytes = 30 * 1024 * 1024)
            val tmpMp3 = File(stagingDir, "du_fill_${course.id}_${idx}_${System.nanoTime()}.mp3")
            tmpMp3.writeBytes(mp3Bytes)
            audioStore.saveNativeChapterAudio(bookId, idx, tmpMp3, crdBytes)
            downloaded++
        }
        return downloaded
    }

    fun loadDuChineseEstimates(): Map<ULong, DuChineseEstimate> {
        if (!duEstimatesFile.isFile) return emptyMap()
        return runCatching {
            val root = JSONObject(duEstimatesFile.readText(Charsets.UTF_8))
            val out = LinkedHashMap<ULong, DuChineseEstimate>()
            val keys = root.keys()
            while (keys.hasNext()) {
                val idStr = keys.next()
                val id = idStr.toULongOrNull() ?: continue
                val obj = root.optJSONObject(idStr) ?: continue
                val key = obj.optString("key").takeIf { it.isNotBlank() } ?: continue
                val pct = obj.optDouble("percent", Double.NaN)
                if (pct.isNaN()) continue
                out[id] = DuChineseEstimate(
                    key = key,
                    coveragePercent = pct.toFloat(),
                    chapter = obj.optInt("chapter", 1).coerceAtLeast(1),
                    totalCharacters = obj.optLong("total_chars", 0L).coerceAtLeast(0L),
                    unknownUniqueWords = obj.optInt("unknown_unique", 0).coerceAtLeast(0),
                )
            }
            out
        }.getOrDefault(emptyMap())
    }

    fun saveDuChineseEstimates(estimates: Map<ULong, DuChineseEstimate>) {
        quietly {
            duEstimateCacheDir.mkdirs()
            val root = JSONObject()
            estimates.forEach { (id, est) ->
                root.put(
                    id.toString(),
                    JSONObject()
                        .put("key", est.key)
                        .put("percent", est.coveragePercent.toDouble())
                        .put("chapter", est.chapter)
                        .put("total_chars", est.totalCharacters)
                        .put("unknown_unique", est.unknownUniqueWords),
                )
            }
            val tmp = File(duEstimateCacheDir, "estimates.json.tmp")
            tmp.writeText(root.toString(), Charsets.UTF_8)
            if (!tmp.renameTo(duEstimatesFile)) {
                duEstimatesFile.writeText(root.toString(), Charsets.UTF_8)
                tmp.delete()
            }
        }
    }

    private fun cleanCacheSegment(s: String): String =
        s.filter { it.isLetterOrDigit() || it == '-' }.take(80)

    private fun duCrdCacheFile(lessonId: String, hash: String): File =
        File(duCrdCacheDir, "${cleanCacheSegment(lessonId)}-${cleanCacheSegment(hash)}.json")

    private fun readCachedDuCrd(lessonId: String, hash: String): ByteArray? {
        if (lessonId.isBlank() || hash.isBlank()) return null
        val f = duCrdCacheFile(lessonId, hash)
        return if (f.isFile && f.length() > 16L) runCatching { f.readBytes() }.getOrNull() else null
    }

    private fun writeCachedDuCrd(lessonId: String, hash: String, bytes: ByteArray) {
        if (lessonId.isBlank() || hash.isBlank()) return
        quietly {
            duCrdCacheDir.mkdirs()
            val f = duCrdCacheFile(lessonId, hash)
            val tmp = File(duCrdCacheDir, "${f.name}.tmp")
            tmp.writeBytes(bytes)
            if (!tmp.renameTo(f)) {
                f.writeBytes(bytes)
                tmp.delete()
            }
        }
    }

    private fun loadCachedDuLessons(courseId: ULong): Pair<Long, List<DuChineseLesson>>? {
        val f = File(duLessonsCacheDir, "$courseId.json")
        if (!f.isFile) return null
        return runCatching {
            val obj = JSONObject(f.readText(Charsets.UTF_8))
            val fetched = obj.optLong("fetched", 0L)
            val arr = obj.optJSONArray("lessons") ?: return@runCatching null
            val list = buildList(arr.length()) {
                for (i in 0 until arr.length()) {
                    val item = arr.optJSONObject(i) ?: continue
                    add(
                        DuChineseLesson(
                            id = item.optString("id"),
                            title = item.optString("title"),
                            coursePosition = item.optInt("course_position", i),
                            free = item.optBoolean("free", false),
                            crdUrl = item.optString("crd_url").takeIf { it.isNotBlank() && it != "null" },
                            audioUrl = item.optString("audio_url").takeIf { it.isNotBlank() && it != "null" },
                            releaseAt = item.optString("release_at").takeIf { it.isNotBlank() && it != "null" },
                        ),
                    )
                }
            }
            fetched to list
        }.getOrNull()
    }

    private fun saveCachedDuLessons(courseId: ULong, fetchedSec: Long, lessons: List<DuChineseLesson>) {
        quietly {
            duLessonsCacheDir.mkdirs()
            val arr = JSONArray()
            lessons.forEach { l ->
                arr.put(
                    JSONObject()
                        .put("id", l.id)
                        .put("title", l.title)
                        .put("course_position", l.coursePosition)
                        .put("free", l.free)
                        .put("crd_url", l.crdUrl ?: JSONObject.NULL)
                        .put("audio_url", l.audioUrl ?: JSONObject.NULL)
                        .put("release_at", l.releaseAt ?: JSONObject.NULL),
                )
            }
            val obj = JSONObject().put("fetched", fetchedSec).put("lessons", arr)
            val f = File(duLessonsCacheDir, "$courseId.json")
            val tmp = File(duLessonsCacheDir, "${f.name}.tmp")
            tmp.writeText(obj.toString(), Charsets.UTF_8)
            if (!tmp.renameTo(f)) {
                f.writeText(obj.toString(), Charsets.UTF_8)
                tmp.delete()
            }
        }
    }

    /**
     * Fetch (or load from disk cache) the first readable chapter's `.crd` JSON for a
     * DuChinese course/article. Returns `(chapter1Based, crdHash, crdBytes)` or `null`
     * when unavailable without network / subscription.
     */
    suspend fun fetchDuChineseFirstReadableCrd(
        course: DuChineseCourse,
        allowNetwork: Boolean,
        background: Boolean,
    ): Triple<Int, String, ByteArray>? {
        val nowSec = System.currentTimeMillis() / 1000L
        val cookies = loadCookies()
        val signedIn = cookies.isNotEmpty()
        val kept = loadCachedDuLessons(course.id)
        val keptFresh = kept?.let { (fetched, list) ->
            val firstReadable = list.firstOrNull { it.readable }
            when {
                firstReadable != null -> {
                    val h = duchineseCrdHash(firstReadable.crdUrl.orEmpty())
                    readCachedDuCrd(firstReadable.id, h) != null ||
                        (nowSec - fetched) < DU_LESSONS_CACHE_SECS
                }
                else -> !signedIn && (nowSec - fetched) < DU_LESSONS_CACHE_SECS
            }
        } ?: false

        val lessons = when {
            kept != null && (!allowNetwork || keptFresh) -> kept.second
            !allowNetwork -> return null
            else -> {
                val fetched = fetchDuLessons(course, cookies, background = background)
                if (cookies.isNotEmpty()) saveCookies(cookies)
                saveCachedDuLessons(course.id, nowSec, fetched)
                fetched
            }
        }

        val idx = lessons.indexOfFirst { it.readable }
        if (idx < 0) return null
        val first = lessons[idx]
        val crdUrl = first.crdUrl ?: return null
        if (!crdUrl.startsWith(DU_STATIC)) return null
        val hash = duchineseCrdHash(crdUrl)
        val cachedBytes = readCachedDuCrd(first.id, hash)
        val bytes = when {
            cachedBytes != null -> cachedBytes
            !allowNetwork -> return null
            else -> {
                if (background) paceDuRequest(background = true)
                fetchBytes(crdUrl, maxBytes = 8 * 1024 * 1024).also {
                    writeCachedDuCrd(first.id, hash, it)
                }
            }
        }
        return Triple(idx + 1, hash, bytes)
    }

    fun clearDuHold() {
        synchronized(duPaceLock) {
            duHoldUntilMs = 0L
        }
    }

    private suspend fun fetchDuLessons(
        course: DuChineseCourse,
        cookies: MutableMap<String, String>,
        background: Boolean = false,
    ): List<DuChineseLesson> {
        if (course.articleLessonId != null) {
            val (code, body) = duGet(course.lessonsUrl, "text/html", cookies, background = background)
            if (code == 401) throw IOException("DuChinese session expired. Sign in again.")
            if (code != 200) throw IOException("DuChinese returned HTTP $code for ${course.title}.")
            val html = String(body, Charsets.UTF_8)
            val lesson = parseDuArticleLesson(html, course.articleLessonId)
                ?: throw IOException("Could not read DuChinese article ${course.title}.")
            return listOf(lesson)
        }
        if (!course.lessonsUrl.startsWith("/")) {
            throw IOException("${course.title} has no chapter list on DuChinese.")
        }
        val (code, body) = duGet(course.lessonsUrl, "application/json", cookies, background = background)
        if (code == 401) throw IOException("DuChinese session expired. Sign in again.")
        if (code != 200) throw IOException("DuChinese returned HTTP $code for ${course.title}.")
        val root = JSONObject(String(body, Charsets.UTF_8))
        val arr = root.optJSONArray("lessons") ?: JSONArray()
        return buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                add(parseDuLessonObject(obj, i))
            }
        }.sortedBy { it.coursePosition }
    }

    @Volatile private var duNextRequestAtMs: Long = 0L
    @Volatile private var duHoldUntilMs: Long = 0L
    private val duPaceLock = Any()

    private suspend fun paceDuRequest(background: Boolean = false) {
        val waitMs = synchronized(duPaceLock) {
            val now = System.currentTimeMillis()
            if (duHoldUntilMs > now) {
                val secs = ((duHoldUntilMs - now + 999L) / 1000L).coerceAtLeast(1L)
                throw IOException("DuChinese asked to slow down — please wait ${secs}s before retrying.")
            }
            val delayFor = (duNextRequestAtMs - now).coerceAtLeast(0L)
            val gap = if (background) {
                2000L + (System.nanoTime().ushr(4) % 1000L)
            } else {
                350L
            }
            duNextRequestAtMs = maxOf(now, duNextRequestAtMs) + gap
            delayFor
        }
        if (waitMs > 0L) {
            kotlinx.coroutines.delay(waitMs)
        }
    }

    private fun parseRetryAfterSeconds(header: String?): Long? {
        val clean = header?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        clean.toLongOrNull()?.let { return it.coerceIn(5L, 600L) }
        return runCatching {
            val dt = java.time.ZonedDateTime.parse(clean, java.time.format.DateTimeFormatter.RFC_1123_DATE_TIME)
            val diff = java.time.Duration.between(java.time.Instant.now(), dt.toInstant()).seconds
            diff.coerceIn(5L, 600L)
        }.getOrNull()
    }

    private fun recordDuHold(code: Int, retryAfterHeader: String?): Long {
        val secs = parseRetryAfterSeconds(retryAfterHeader) ?: when (code) {
            429 -> 60L
            503 -> 30L
            else -> 45L
        }
        duHoldUntilMs = System.currentTimeMillis() + secs * 1000L
        return secs
    }

    private suspend fun duGet(
        pathOrUrl: String,
        accept: String,
        cookies: MutableMap<String, String>,
        background: Boolean = false,
    ): Pair<Int, ByteArray> {
        var current = resolveDuUrl(pathOrUrl)
        var retriedBackoff = false
        repeat(6) {
            currentCoroutineContext().ensureActive()
            paceDuRequest(background = background)
            val onSite = current.startsWith("$DU_BASE/")
            val conn = openConnection(current, accept = accept, includeDuCookies = false).apply {
                instanceFollowRedirects = false
                if (onSite) {
                    val hdr = cookieHeader(cookies)
                    if (hdr.isNotEmpty()) setRequestProperty("Cookie", hdr)
                }
            }
            try {
                val code = conn.responseCode
                if (onSite) absorbSetCookies(conn, cookies)
                if (code == 429 || code == 503 || code == 403) {
                    val secs = recordDuHold(code, conn.getHeaderField("Retry-After"))
                    if (!retriedBackoff && secs <= 15L && code != 403) {
                        retriedBackoff = true
                        duHoldUntilMs = 0L
                        kotlinx.coroutines.delay(secs * 1000L)
                        return@repeat
                    }
                    throw IOException("DuChinese rate-limited requests (HTTP $code). Please wait ${secs}s before trying again.")
                }
                if (code in 300..399) {
                    val loc = conn.getHeaderField("Location")
                    if (!loc.isNullOrBlank()) {
                        val next = resolveDuUrl(loc)
                        if (next.contains("/accounts/sign_in")) {
                            return 401 to ByteArray(0)
                        }
                        current = next
                        return@repeat
                    }
                }
                val stream = if (code in 200..299) conn.inputStream else conn.errorStream
                val bytes = stream?.use { readStreamBounded(it, 25 * 1024 * 1024) } ?: ByteArray(0)
                return code to bytes
            } finally {
                conn.disconnect()
            }
        }
        throw IOException("DuChinese redirected too many times.")
    }

    // -----------------------------------------------------------------------
    // HTTP helpers
    // -----------------------------------------------------------------------

    private fun openConnection(urlStr: String, accept: String, includeDuCookies: Boolean): HttpURLConnection {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 15_000
            readTimeout = 35_000
            setRequestProperty("User-Agent", USER_AGENT)
            setRequestProperty("Accept", accept)
            if (includeDuCookies) {
                val hdr = cookieHeader(loadCookies())
                if (hdr.isNotEmpty()) setRequestProperty("Cookie", hdr)
            }
        }
        return conn
    }

    private suspend fun fetchText(urlStr: String, maxBytes: Int = 10 * 1024 * 1024): String =
        String(fetchBytes(urlStr, maxBytes = maxBytes), Charsets.UTF_8)

    private suspend fun fetchBytes(
        urlStr: String,
        maxBytes: Int = 25 * 1024 * 1024,
        onPercent: ((Int) -> Unit)? = null,
    ): ByteArray {
        var current = urlStr
        repeat(6) {
            currentCoroutineContext().ensureActive()
            val conn = openConnection(current, accept = "*/*", includeDuCookies = false).apply {
                instanceFollowRedirects = false
            }
            try {
                val code = conn.responseCode
                if (code in 300..399) {
                    val loc = conn.getHeaderField("Location")
                    if (!loc.isNullOrBlank()) {
                        current = URL(URL(current), loc).toString()
                        return@repeat
                    }
                }
                if (code !in 200..299) {
                    throw IOException("Server returned HTTP $code for $current.")
                }
                val totalLen = conn.contentLengthLong
                return conn.inputStream.use { readStreamBounded(it, maxBytes, totalLen, onPercent) }
            } finally {
                conn.disconnect()
            }
        }
        throw IOException("Too many redirects while fetching $urlStr.")
    }

    private suspend fun readStreamBounded(
        input: java.io.InputStream,
        maxBytes: Int,
        expectedBytes: Long = -1L,
        onPercent: ((Int) -> Unit)? = null,
    ): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(32 * 1024)
        var total = 0L
        while (true) {
            currentCoroutineContext().ensureActive()
            val n = input.read(buf)
            if (n < 0) break
            total += n
            if (total > maxBytes) throw IOException("Response exceeded size limit.")
            out.write(buf, 0, n)
            if (onPercent != null && expectedBytes > 0L) {
                onPercent(((total * 100L) / expectedBytes).toInt().coerceIn(0, 100))
            }
        }
        return out.toByteArray()
    }

    companion object {
        private const val DU_COOKIE_KEY_ALIAS = "yedu-duchinese-cookies"
        private const val DU_LESSONS_CACHE_SECS = 7L * 24L * 3600L
        const val USER_AGENT = "Yedu-Android/1.0"
        const val DU_BASE = "https://duchinese.net"
        const val DU_STATIC = "https://static.duchinese.net/"
        const val DU_PUBLISHED_URL =
            "https://raw.githubusercontent.com/caocaochan/hanstat/duchinese-catalogue/catalogue.json"
        const val SLOW_ARCHIVE_URL =
            "https://kitchenknif.github.io/SlowChinese/menu/archive.html"

        private fun resolveDuUrl(url: String): String = try {
            duchineseResolveUrl(url)
        } catch (e: Exception) {
            throw IOException(e.message ?: "DuChinese pointed outside its site ($url).", e)
        }

        private fun cookieHeader(cookies: Map<String, String>): String =
            cookies.entries.joinToString("; ") { "${it.key}=${it.value}" }

        private fun absorbSetCookies(conn: HttpURLConnection, cookies: MutableMap<String, String>) {
            val headers = conn.headerFields.entries
                .filter { it.key.equals("Set-Cookie", ignoreCase = true) }
                .flatMap { it.value.orEmpty() }
            for (raw in headers) {
                val first = raw.substringBefore(';')
                val eq = first.indexOf('=')
                if (eq <= 0) continue
                val key = first.substring(0, eq).trim()
                val value = first.substring(eq + 1).trim()
                val lower = raw.lowercase()
                val expired = lower.contains("max-age=0") || lower.contains("expires=thu, 01 jan 1970")
                if (value.isEmpty() || expired) {
                    cookies.remove(key)
                } else if (key.isNotEmpty()) {
                    cookies[key] = value
                }
            }
        }

        internal fun extractFormToken(html: String): String? = duchineseExtractCsrfToken(html)

        internal fun parsePublishedDuCatalogue(jsonText: String): Pair<Long, List<DuChineseCourse>> {
            val res = try {
                duchineseParsePublishedCatalogue(jsonText)
            } catch (e: Exception) {
                throw IOException(e.message ?: "Could not parse DuChinese catalogue.", e)
            }
            val courses = res.courses.map { c ->
                DuChineseCourse(
                    id = c.id,
                    title = c.title,
                    description = c.description,
                    group = c.group,
                    levels = c.levels,
                    lessonCount = c.lessonCount.toInt(),
                    placeholderCount = c.placeholderCount.toInt(),
                    lessonsUrl = c.lessonsUrl,
                    imageUrl = c.mediumImageUrl ?: c.largeImageUrl,
                    releaseAt = c.releaseAt,
                    articleLessonId = c.articleLessonId,
                    articleFree = c.articleFree,
                    largeImageUrl = c.largeImageUrl,
                )
            }
            return res.fetched.toLong() to courses
        }

        internal fun parseDuLessonObject(obj: JSONObject, fallbackOrder: Int): DuChineseLesson {
            val id = obj.opt("id")?.toString()?.trim().orEmpty()
            val pos = if (obj.isNull("course_position")) Int.MAX_VALUE - 10000 + fallbackOrder else obj.optInt("course_position", fallbackOrder)
            val crd = obj.optString("crd_url").takeIf { it.isNotBlank() && it != "null" }
            val audio = obj.optString("audio_url").takeIf { it.isNotBlank() && it != "null" }
            val releaseAt = obj.optString("release_at").takeIf { it.isNotBlank() && it != "null" }
            return DuChineseLesson(
                id = id,
                title = obj.optString("title").trim(),
                coursePosition = pos,
                free = obj.optBoolean("free", false),
                crdUrl = crd,
                audioUrl = audio,
                releaseAt = releaseAt,
            )
        }

        internal fun parseDuArticleLesson(html: String, expectedId: String): DuChineseLesson? {
            val rec = runCatching { duchineseParseArticleLesson(html, expectedId) }.getOrNull() ?: return null
            return DuChineseLesson(
                id = rec.id,
                title = rec.title,
                coursePosition = rec.coursePosition?.toInt() ?: 0,
                free = rec.free,
                crdUrl = rec.crdUrl,
                audioUrl = rec.audioUrl,
                releaseAt = rec.releaseAt,
            )
        }

        private fun sanitizeFilename(raw: String, fallback: String): String {
            val cleaned = raw.trim().replace(Regex("[\\\\/:*?\"<>|]"), "_").take(80).trim('_', ' ', '.')
            return cleaned.ifEmpty { fallback }
        }
    }
}
