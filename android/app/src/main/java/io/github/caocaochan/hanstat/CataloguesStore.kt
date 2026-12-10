package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.DuChineseChapterInput
import io.github.caocaochan.hanstat.readerbridge.DuruEditionEntry
import io.github.caocaochan.hanstat.readerbridge.SlowChineseEpisodeEntry
import io.github.caocaochan.hanstat.readerbridge.buildDuchineseEpub
import io.github.caocaochan.hanstat.readerbridge.buildSlowChineseEpub
import io.github.caocaochan.hanstat.readerbridge.duruCatalogueEntries
import io.github.caocaochan.hanstat.readerbridge.parseSlowChineseArchive
import io.github.caocaochan.hanstat.readerbridge.parseSlowChineseTranscript
import io.github.caocaochan.hanstat.readerbridge.slowChineseSyncedPaths
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.time.LocalDate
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
    val slowIncludeAudio: Boolean = true,
    val duruTier: Int = 0,
    val duruHideImported: Boolean = false,
)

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
    private val coverMemCache = LruCache<String, Bitmap>(48)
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
                    runCatching { cached.writeBytes(data) }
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

    private fun verifyDuruFile(file: File, entry: DuruEditionEntry): Boolean {
        if (!file.isFile || file.length() != entry.bytes.toLong()) return false
        val digest = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(32 * 1024)
        file.inputStream().use { input ->
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        val sha = digest.digest().joinToString("") { "%02x".format(it) }
        return sha.equals(entry.sha256, ignoreCase = true)
    }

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

    private fun loadCookies(): MutableMap<String, String> {
        val raw = accountPrefs.getString("cookies_json", null) ?: return linkedMapOf()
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
            putString("cookies_json", obj.toString())
            if (email != null) putString("email", email)
            if (verified != null) putBoolean("verified", verified)
        }
    }

    fun signOutDuChinese() {
        accountPrefs.edit {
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
        val trimmed = rawInput.trim().removePrefix("Cookie:").removePrefix("cookie:").trim()
        if (trimmed.isEmpty()) {
            throw IOException("Paste your DuChinese session cookie or Cookie header.")
        }
        val cookies = linkedMapOf<String, String>()
        if (trimmed.contains('=')) {
            trimmed.split(';').forEach { part ->
                val idx = part.indexOf('=')
                if (idx > 0) {
                    val k = part.substring(0, idx).trim()
                    val v = part.substring(idx + 1).trim()
                    if (k.isNotEmpty() && v.isNotEmpty()) cookies[k] = v
                }
            }
        } else {
            cookies["_reader-server_session"] = trimmed
        }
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

        val coverBytes = course.imageUrl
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
            val crdBytes = fetchBytes(crdUrl, maxBytes = 8 * 1024 * 1024)
            chapterInputs.add(
                DuChineseChapterInput(
                    lessonId = lesson.id,
                    label = lesson.title.ifBlank { "Chapter ${idx + 1}" },
                    crdJson = crdBytes,
                ),
            )
            if (includeAudio && !lesson.audioUrl.isNullOrBlank() && lesson.audioUrl.startsWith(DU_STATIC)) {
                onProgress("Downloading audio ${idx + 1} of ${readable.size}…")
                runCatching {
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
        val today = LocalDate.now().toString()
        val builtCount = buildDuchineseEpub(
            courseId = course.id,
            title = course.title,
            description = course.description,
            sourceUrl = course.pageUrl,
            traditional = traditional,
            translations = includeTranslations,
            modified = today,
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

    private suspend fun fetchDuLessons(course: DuChineseCourse, cookies: MutableMap<String, String>): List<DuChineseLesson> {
        if (course.articleLessonId != null) {
            val (code, body) = duGet(course.lessonsUrl, "text/html", cookies)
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
        val (code, body) = duGet(course.lessonsUrl, "application/json", cookies)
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

    private suspend fun duGet(
        pathOrUrl: String,
        accept: String,
        cookies: MutableMap<String, String>,
    ): Pair<Int, ByteArray> {
        var current = resolveDuUrl(pathOrUrl)
        repeat(5) {
            currentCoroutineContext().ensureActive()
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
        const val USER_AGENT = "hanstat-android/1.0"
        const val DU_BASE = "https://duchinese.net"
        const val DU_STATIC = "https://static.duchinese.net/"
        const val DU_PUBLISHED_URL =
            "https://raw.githubusercontent.com/caocaochan/hanstat/duchinese-catalogue/catalogue.json"
        const val SLOW_ARCHIVE_URL =
            "https://kitchenknif.github.io/SlowChinese/menu/archive.html"

        private fun resolveDuUrl(url: String): String = when {
            url.startsWith("/") && !url.startsWith("//") -> "$DU_BASE$url"
            url.startsWith("$DU_BASE/") || url.startsWith(DU_STATIC) -> url
            else -> throw IOException("DuChinese pointed outside its site ($url).")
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

        internal fun extractFormToken(html: String): String? {
            val startIdx = html.indexOf("action=\"/accounts/sign_in\"").let { if (it >= 0) it else 0 }
            val form = html.substring(startIdx)
            val nameIdx = form.indexOf("name=\"authenticity_token\"")
            if (nameIdx < 0) return null
            val tagStart = form.lastIndexOf('<', nameIdx)
            val tagEnd = form.indexOf('>', nameIdx)
            if (tagStart < 0 || tagEnd < 0) return null
            val tag = form.substring(tagStart, tagEnd)
            val valMarker = "value=\""
            val vStart = tag.indexOf(valMarker)
            if (vStart < 0) return null
            val vEnd = tag.indexOf('"', vStart + valMarker.length)
            if (vEnd < 0) return null
            val value = tag.substring(vStart + valMarker.length, vEnd)
            return value.takeIf { it.isNotEmpty() }?.replace("&amp;", "&")?.replace("&#x2F;", "/")
        }

        internal fun parsePublishedDuCatalogue(jsonText: String): Pair<Long, List<DuChineseCourse>> {
            val root = JSONObject(jsonText)
            val format = root.optInt("format", 0)
            if (format != 1) {
                throw IOException("The DuChinese catalogue format ($format) requires a newer version of 夜读.")
            }
            val fetched = root.optLong("fetched", 0L)
            val out = ArrayList<DuChineseCourse>()
            val coursesArr = root.optJSONArray("courses") ?: JSONArray()
            for (i in 0 until coursesArr.length()) {
                val obj = coursesArr.optJSONObject(i) ?: continue
                val idLong = obj.optLong("id", 0L)
                val title = obj.optString("title").trim()
                if (idLong == 0L || title.isEmpty()) continue
                val levelsArr = obj.optJSONArray("levels")
                val levels = buildList {
                    if (levelsArr != null) {
                        for (j in 0 until levelsArr.length()) {
                            val lv = levelsArr.optString(j).trim()
                            if (lv.isNotEmpty()) add(lv)
                        }
                    }
                }
                val image = obj.optString("medium_image_url").takeIf { it.isNotBlank() && it != "null" }
                    ?: obj.optString("large_image_url").takeIf { it.isNotBlank() && it != "null" }
                out.add(
                    DuChineseCourse(
                        id = idLong.toULong(),
                        title = title,
                        description = obj.optString("description").trim(),
                        group = obj.optString("group").trim(),
                        levels = levels,
                        lessonCount = obj.optInt("lesson_count", 0),
                        placeholderCount = obj.optInt("placeholder_count", 0),
                        lessonsUrl = obj.optString("lessons_url").trim(),
                        imageUrl = image,
                        releaseAt = obj.optString("release_at").takeIf { it.isNotBlank() && it != "null" },
                    ),
                )
            }
            val articlesArr = root.optJSONArray("articles") ?: JSONArray()
            for (i in 0 until articlesArr.length()) {
                val obj = articlesArr.optJSONObject(i) ?: continue
                if (obj.optBoolean("has_course", false)) continue
                if (!obj.isNull("course") || !obj.isNull("course_position")) continue
                val lessonId = obj.opt("id")?.toString()?.trim().orEmpty()
                val canonical = obj.optString("canonical_url").trim()
                val path = canonical.removePrefix(DU_BASE)
                if (lessonId.isEmpty() || !path.startsWith("/lessons/")) continue
                val digest = MessageDigest.getInstance("SHA-256").digest(lessonId.toByteArray(Charsets.UTF_8))
                val high = ByteBuffer.wrap(digest, 0, 8).long.toULong() or (1uL shl 63)
                val image = obj.optString("medium_image_url").takeIf { it.isNotBlank() && it != "null" }
                    ?: obj.optString("large_image_url").takeIf { it.isNotBlank() && it != "null" }
                val level = obj.optString("level").trim()
                out.add(
                    DuChineseCourse(
                        id = high,
                        title = obj.optString("title").trim(),
                        description = obj.optString("synopsis").takeIf { it != "null" }.orEmpty().trim(),
                        group = "articles",
                        levels = if (level.isNotEmpty()) listOf(level) else emptyList(),
                        lessonCount = 1,
                        placeholderCount = 0,
                        lessonsUrl = path,
                        imageUrl = image,
                        releaseAt = obj.optString("release_at").takeIf { it.isNotBlank() && it != "null" },
                        articleLessonId = lessonId,
                        articleFree = obj.optBoolean("free", false),
                    ),
                )
            }
            return fetched to out
        }

        internal fun parseDuLessonObject(obj: JSONObject, fallbackOrder: Int): DuChineseLesson {
            val id = obj.opt("id")?.toString()?.trim().orEmpty()
            val pos = if (obj.isNull("course_position")) Int.MAX_VALUE - 10000 + fallbackOrder else obj.optInt("course_position", fallbackOrder)
            val crd = obj.optString("crd_url").takeIf { it.isNotBlank() && it != "null" }
            val audio = obj.optString("audio_url").takeIf { it.isNotBlank() && it != "null" }
            return DuChineseLesson(
                id = id,
                title = obj.optString("title").trim(),
                coursePosition = pos,
                free = obj.optBoolean("free", false),
                crdUrl = crd,
                audioUrl = audio,
            )
        }

        internal fun parseDuArticleLesson(html: String, expectedId: String): DuChineseLesson? {
            val marker = "window.lesson = "
            val start = html.indexOf(marker)
            if (start < 0) return null
            val jsonStart = html.indexOf('{', start + marker.length)
            if (jsonStart < 0) return null
            // Balance braces to extract the single JSON object cleanly.
            var depth = 0
            var inString = false
            var escaped = false
            var end = -1
            for (i in jsonStart until html.length) {
                val ch = html[i]
                if (inString) {
                    if (escaped) {
                        escaped = false
                    } else if (ch == '\\') {
                        escaped = true
                    } else if (ch == '"') {
                        inString = false
                    }
                } else {
                    when (ch) {
                        '"' -> inString = true
                        '{' -> depth++
                        '}' -> {
                            depth--
                            if (depth == 0) {
                                end = i + 1
                                break
                            }
                        }
                    }
                }
            }
            if (end <= jsonStart) return null
            val obj = runCatching { JSONObject(html.substring(jsonStart, end)) }.getOrNull() ?: return null
            val lesson = parseDuLessonObject(obj, 0)
            return lesson.takeIf { it.id == expectedId }
        }

        private fun sanitizeFilename(raw: String, fallback: String): String {
            val cleaned = raw.trim().replace(Regex("[\\\\/:*?\"<>|]"), "_").take(80).trim('_', ' ', '.')
            return cleaned.ifEmpty { fallback }
        }
    }
}
