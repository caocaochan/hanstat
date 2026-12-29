package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.ContentsEntry
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.syncMergeLastingtalesJson
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.KeyStore
import java.time.ZoneOffset
import java.time.ZonedDateTime
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.math.max
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

internal data class PendingLastingTalesOAuth(
    val codeVerifier: String,
    val state: String,
    val createdAtMs: Long,
)

/**
 * Stores the LastingTales refresh token encrypted via Android Keystore AES-256-GCM.
 * Never falls back to plaintext on disk.
 */
internal class AndroidKeystoreLtTokenStore(
    context: Context,
    private val tokenFile: File = File(context.applicationContext.filesDir, "lastingtales/token.enc"),
    private val keyAlias: String = DEFAULT_KEY_ALIAS,
) : LtTokenStore {
    private val appContext = context.applicationContext
    private val pendingPrefs = appContext.getSharedPreferences("lastingtales_oauth_pending", Context.MODE_PRIVATE)
    private val atomicFile = AtomicFile(tokenFile)
    private val lock = Any()

    override fun loadRefreshToken(): String? = synchronized(lock) {
        if (!atomicFile.baseFile.isFile) return null
        val encoded = runCatching { String(atomicFile.readFully(), Charsets.UTF_8).trim() }.getOrNull()
            ?: return null
        if (!encoded.startsWith("enc:")) return null
        return runCatching {
            val blob = Base64.decode(encoded.removePrefix("enc:"), Base64.NO_WRAP)
            if (blob.size < 2) return null
            val ivLen = blob[0].toInt() and 0xFF
            if (ivLen <= 0 || blob.size <= 1 + ivLen) return null
            val iv = blob.copyOfRange(1, 1 + ivLen)
            val ct = blob.copyOfRange(1 + ivLen, blob.size)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, iv))
            String(cipher.doFinal(ct), Charsets.UTF_8).trim().takeIf { it.isNotEmpty() }
        }.getOrNull()
    }

    override fun saveRefreshToken(refreshToken: String) {
        synchronized(lock) {
            val clean = refreshToken.trim()
            if (clean.isEmpty()) {
                clearRefreshToken()
                return
            }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, keystoreKey())
            val iv = cipher.iv
            val ct = cipher.doFinal(clean.toByteArray(Charsets.UTF_8))
            val blob = byteArrayOf(iv.size.toByte()) + iv + ct
            val encoded = ("enc:" + Base64.encodeToString(blob, Base64.NO_WRAP)).toByteArray(Charsets.UTF_8)
            atomicFile.baseFile.parentFile?.mkdirs()
            val out = atomicFile.startWrite()
            try {
                out.write(encoded)
                atomicFile.finishWrite(out)
            } catch (e: Exception) {
                atomicFile.failWrite(out)
                throw e
            }
        }
    }

    override fun clearRefreshToken() = synchronized(lock) {
        clearPendingOAuth()
        atomicFile.delete()
    }

    fun savePendingOAuth(codeVerifier: String, state: String) {
        pendingPrefs.edit {
            putString("code_verifier", codeVerifier)
            putString("state", state)
            putLong("created_at_ms", System.currentTimeMillis())
        }
    }

    fun consumePendingOAuth(): PendingLastingTalesOAuth? {
        val verifier = pendingPrefs.getString("code_verifier", null)?.takeIf { it.isNotEmpty() }
        val state = pendingPrefs.getString("state", null)?.takeIf { it.isNotEmpty() }
        val created = pendingPrefs.getLong("created_at_ms", 0L)
        clearPendingOAuth()
        if (verifier == null || state == null) return null
        if (System.currentTimeMillis() - created > 15 * 60 * 1000L) return null
        return PendingLastingTalesOAuth(verifier, state, created)
    }

    fun clearPendingOAuth() {
        pendingPrefs.edit { clear() }
    }

    private fun keystoreKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getEntry(keyAlias, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(
                keyAlias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    companion object {
        private const val DEFAULT_KEY_ALIAS = "yedu-lastingtales-refresh-token"
    }
}

internal data class LtLocalCache(
    val journeys: List<LtJourney> = emptyList(),
    val rateLimitedUtcYm: Pair<Int, Int>? = null,
)

internal data class LtStoreSnapshot(
    val sync: LanLastingTalesSync = LanLastingTalesSync(),
    val cache: LtLocalCache = LtLocalCache(),
) {
    val postMode: LtPostMode get() = LtPostMode.fromWire(sync.postMode)
    val fetchJourneysOnStart: Boolean get() = sync.fetchJourneysOnStart == true
    val isRateLimitedNow: Boolean get() = cache.rateLimitedUtcYm == currentUtcYearMonth()
}

internal fun currentUtcYearMonth(): Pair<Int, Int> {
    val now = ZonedDateTime.now(ZoneOffset.UTC)
    return now.year to now.monthValue
}

internal fun LanLastingTalesLinkSync.chapterForSpine(spine: Int): Int =
    io.github.caocaochan.hanstat.readerbridge.ltChapterForSpine(
        spine.coerceAtLeast(0).toUInt(),
        chapterOffset,
    ).toInt()

internal fun LanLastingTalesLinkSync.calibrated(spine: Int, chapter: Int): LanLastingTalesLinkSync {
    val nextOffset = io.github.caocaochan.hanstat.readerbridge.ltCalibratedOffset(
        spine.coerceAtLeast(0).toUInt(),
        chapter.coerceAtLeast(0).toUInt(),
    )
    return copy(chapterOffset = nextOffset, updatedAt = System.currentTimeMillis())
}

internal fun ltLinkFromJourney(journey: LtJourney, chapterOffset: Int): LanLastingTalesLinkSync =
    LanLastingTalesLinkSync(
        mediaId = journey.mediaId,
        journeyId = journey.journeyId,
        title = journey.title,
        mediaType = journey.mediaType.apiValue,
        lastPostedProgress = journey.progress,
        cachedTotal = journey.total,
        characterCount = journey.characterCount,
        mainChapterCount = journey.mainChapterCount,
        extraChapterCount = journey.extraChapterCount,
        chapterOffset = chapterOffset,
        pendingSuggestionId = null,
        updatedAt = System.currentTimeMillis(),
    )

internal fun LanLastingTalesLinkSync.applyingJourney(journey: LtJourney): LanLastingTalesLinkSync = copy(
    mediaId = journey.mediaId,
    journeyId = journey.journeyId,
    title = journey.title,
    mediaType = journey.mediaType.apiValue,
    lastPostedProgress = journey.progress ?: lastPostedProgress,
    cachedTotal = journey.total,
    characterCount = journey.characterCount,
    mainChapterCount = journey.mainChapterCount,
    extraChapterCount = journey.extraChapterCount,
    pendingSuggestionId = null,
    updatedAt = System.currentTimeMillis(),
)

/**
 * Persists non-secret LastingTales book links/settings in `lastingtales_sync.json`
 * (shared directly with LAN & Dropbox sync) and local-only open journey cache /
 * rate-limit marker in `lastingtales_cache.json`. Never stores secrets.
 */
internal class LastingTalesDataStore(
    context: Context,
    private val syncFile: File = File(context.applicationContext.filesDir, "lastingtales_sync.json"),
    private val cacheFile: File = File(context.applicationContext.filesDir, "lastingtales_cache.json"),
) {
    private val syncAtomic = AtomicFile(syncFile)
    private val cacheAtomic = AtomicFile(cacheFile)
    private val lock = Any()

    fun loadSync(): LanLastingTalesSync = synchronized(lock) {
        if (!syncFile.isFile) return LanLastingTalesSync()
        runCatching {
            val raw = String(syncAtomic.readFully(), Charsets.UTF_8)
            JSONObject().put("lastingtales", JSONObject(raw)).readPortableSettings().lastingtales
                ?: LanLastingTalesSync()
        }.getOrDefault(LanLastingTalesSync())
    }

    fun saveSync(sync: LanLastingTalesSync) = synchronized(lock) {
        syncFile.parentFile?.mkdirs()
        val payload = sync.json().toString().toByteArray(Charsets.UTF_8)
        val out = syncAtomic.startWrite()
        try {
            out.write(payload)
            syncAtomic.finishWrite(out)
        } catch (e: Exception) {
            syncAtomic.failWrite(out)
            throw e
        }
    }

    fun loadCache(): LtLocalCache = synchronized(lock) {
        if (!cacheFile.isFile) return LtLocalCache()
        runCatching {
            val root = JSONObject(String(cacheAtomic.readFully(), Charsets.UTF_8))
            val journeysArr = root.optJSONArray("journeys")
            val journeys = buildList {
                if (journeysArr != null) {
                    for (i in 0 until journeysArr.length()) {
                        val o = journeysArr.optJSONObject(i) ?: continue
                        runCatching { LtJourney.fromJson(o) }.getOrNull()?.let(::add)
                    }
                }
            }
            val rlObj = root.optJSONObject("rate_limited_utc_ym")
            val rl = if (rlObj != null) {
                val y = rlObj.optInt("year", 0)
                val m = rlObj.optInt("month", 0)
                if (y > 0 && m in 1..12) y to m else null
            } else null
            LtLocalCache(journeys = journeys, rateLimitedUtcYm = rl)
        }.getOrDefault(LtLocalCache())
    }

    fun saveCache(cache: LtLocalCache) = synchronized(lock) {
        cacheFile.parentFile?.mkdirs()
        val root = JSONObject()
            .put("journeys", JSONArray(cache.journeys.map(LtJourney::toJson)))
            .apply {
                cache.rateLimitedUtcYm?.let { (y, m) ->
                    put("rate_limited_utc_ym", JSONObject().put("year", y).put("month", m))
                }
            }
        val payload = root.toString().toByteArray(Charsets.UTF_8)
        val out = cacheAtomic.startWrite()
        try {
            out.write(payload)
            cacheAtomic.finishWrite(out)
        } catch (e: Exception) {
            cacheAtomic.failWrite(out)
            throw e
        }
    }

    fun loadSnapshot(): LtStoreSnapshot = synchronized(lock) {
        var cache = loadCache()
        if (cache.rateLimitedUtcYm != null && cache.rateLimitedUtcYm != currentUtcYearMonth()) {
            cache = cache.copy(rateLimitedUtcYm = null)
            runCatching { saveCache(cache) }
        }
        LtStoreSnapshot(sync = loadSync(), cache = cache)
    }

    fun mergeSync(incoming: LanLastingTalesSync): Boolean = synchronized(lock) {
        val cur = loadSync()
        val res = syncMergeLastingtalesJson(cur.json().toString(), incoming.json().toString())
        if (res.changed || !syncFile.isFile) {
            val merged = JSONObject(res.json).readLastingTalesSync()
            if (merged.any) saveSync(merged)
        }
        res.changed
    }

    fun rekey(oldBookId: String, newBookId: String): Boolean = synchronized(lock) {
        if (oldBookId == newBookId) return false
        val cur = loadSync()
        val link = cur.links[oldBookId] ?: return false
        val links = LinkedHashMap(cur.links)
        links.remove(oldBookId)
        links[newBookId] = link.copy(updatedAt = System.currentTimeMillis())
        val removed = LinkedHashMap(cur.removed)
        removed.remove(newBookId)
        saveSync(cur.copy(links = links, removed = removed))
        true
    }
}

// -----------------------------------------------------------------------------
// Chapter detection & book metadata (parity with desktop src/lastingtales/store.rs)
// -----------------------------------------------------------------------------

internal data class LtDetectedChapters(
    val mainChapters: Int? = null,
    val extraChapters: Int? = null,
    val firstMainSpine: Int? = null,
)

internal data class LtBookMetadata(
    val title: String = "",
    val author: String = "",
    val language: String = "zh-Hans",
    val characterCount: Int? = null,
    val mainChapterCount: Int? = null,
    val extraChapterCount: Int? = null,
    val firstMainSpine: Int? = null,
)

internal fun detectLtChaptersFromToc(contents: List<ContentsEntry>): LtDetectedChapters {
    val det = io.github.caocaochan.hanstat.readerbridge.ltClassifyTocEntries(contents)
    return LtDetectedChapters(
        mainChapters = det.mainChapters?.toInt(),
        extraChapters = det.extraChapters?.toInt(),
        firstMainSpine = det.firstMainSpine?.toInt(),
    )
}

internal fun readLtBookMetadata(book: ImportedBook, totalCharacters: Long?): LtBookMetadata {
    // A name the user gave stays here: the file's is sent.
    val title = book.fileTitle ?: book.title
    val author = book.fileAuthor ?: book.author
    val chars = totalCharacters?.takeIf { it > 0L && it <= Int.MAX_VALUE }?.toUInt()
    val variant = when (book.language) {
        BookLanguage.Traditional -> "Traditional"
        BookLanguage.Simplified -> "Simplified"
        else -> null
    }
    val native = runCatching {
        io.github.caocaochan.hanstat.readerbridge.ltReadBookMetadata(
            path = book.document.absolutePath,
            titleOverride = title.takeIf { it.isNotBlank() },
            scriptVariant = variant,
            analyzedChars = chars,
            analyzedSections = book.chapterCount.takeIf { it > 0 }?.toUInt(),
        )
    }.getOrNull()
    if (native != null) {
        return LtBookMetadata(
            title = native.title.ifBlank { book.filename.substringBeforeLast('.') },
            author = native.author.ifBlank { author },
            language = native.language,
            characterCount = native.characterCount?.toInt(),
            mainChapterCount = native.chapterCount?.toInt(),
            extraChapterCount = native.extraChapterCount?.toInt(),
            firstMainSpine = native.firstMainSpine?.toInt(),
        )
    }
    val fallbackLang = when (book.language) {
        BookLanguage.Korean -> "ko"
        BookLanguage.Traditional -> "zh-Hant"
        else -> "zh-Hans"
    }
    return LtBookMetadata(
        title = title.ifBlank { book.filename.substringBeforeLast('.') },
        author = author,
        language = fallbackLang,
        characterCount = chars?.toInt(),
        mainChapterCount = book.chapterCount.takeIf { it > 0 },
        extraChapterCount = null,
        firstMainSpine = null,
    )
}

// -----------------------------------------------------------------------------
// Cover image preparation & search thumbnail loading
// -----------------------------------------------------------------------------

internal fun extractLtBookCoverBytes(book: ImportedBook): ByteArray? {
    // A cover the user made is theirs. It is not sent.
    if (book.coverAt != 0L) return null
    runCatching {
        book.open().use { reader ->
            val raw = reader.cover()
            if (raw != null && raw.isNotEmpty()) return raw
        }
    }
    if (book.coverFile.isFile) {
        val raw = runCatching { book.coverFile.readBytes() }.getOrNull()
        if (raw != null && raw.isNotEmpty()) return raw
    }
    return null
}

/**
 * Decode image bytes, clamp sides to `1..=4000` px (targeting max 1200 px long edge),
 * and iteratively compress to JPEG guaranteed `<= 256,000` bytes.
 */
internal fun prepareLtCover(raw: ByteArray): Result<LtPreparedCover> {
    if (raw.isEmpty()) return Result.failure(IOException("Cover image is empty."))
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(raw, 0, raw.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
        return Result.failure(IOException("Could not read cover image."))
    }
    val targetCap = 1200.coerceAtMost(LtMaxCoverSidePx)
    val longEdge = max(bounds.outWidth, bounds.outHeight)
    var sampleSize = 1
    while (longEdge / (sampleSize * 2) >= targetCap) sampleSize *= 2

    val decoded = BitmapFactory.decodeByteArray(
        raw,
        0,
        raw.size,
        BitmapFactory.Options().apply {
            inSampleSize = sampleSize
            inPreferredConfig = Bitmap.Config.ARGB_8888
        },
    ) ?: return Result.failure(IOException("Could not decode cover image."))

    var current = decoded
    try {
        if (current.width > targetCap || current.height > targetCap) {
            val scale = targetCap.toFloat() / max(current.width, current.height).toFloat()
            val nw = (current.width * scale).roundToInt().coerceIn(1, LtMaxCoverSidePx)
            val nh = (current.height * scale).roundToInt().coerceIn(1, LtMaxCoverSidePx)
            val scaled = Bitmap.createScaledBitmap(current, nw, nh, true)
            if (scaled !== current) {
                current.recycle()
                current = scaled
            }
        }

        val qualities = intArrayOf(85, 75, 65, 55, 45, 35)
        for (step in 0 until 5) {
            if (step > 0) {
                val nw = (current.width * 0.75f).roundToInt().coerceAtLeast(1)
                val nh = (current.height * 0.75f).roundToInt().coerceAtLeast(1)
                val scaled = Bitmap.createScaledBitmap(current, nw, nh, true)
                if (scaled !== current) {
                    current.recycle()
                    current = scaled
                }
            }
            for (q in qualities) {
                val out = ByteArrayOutputStream()
                if (!current.compress(Bitmap.CompressFormat.JPEG, q, out)) {
                    return Result.failure(IOException("Could not encode cover JPEG."))
                }
                val bytes = out.toByteArray()
                if (bytes.size <= LtMaxCoverBytes) {
                    return Result.success(
                        LtPreparedCover(
                            bytes = bytes,
                            filename = "cover.jpg",
                            contentType = "image/jpeg",
                            width = current.width,
                            height = current.height,
                        ),
                    )
                }
            }
        }
        return Result.failure(IOException("Could not compress cover image under 250 KB."))
    } finally {
        if (!current.isRecycled) current.recycle()
    }
}

/** Public Supabase Storage URL: intentionally no Authorization header. */
internal fun fetchLtCoverThumbnail(url: String): ImageBitmap? {
    if (!url.startsWith("https://")) return null
    return runCatching {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 10_000
            readTimeout = 15_000
            doInput = true
        }
        try {
            if (conn.responseCode !in 200..299) return null
            val bytes = conn.inputStream.use { input ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                var total = 0
                val maxBytes = 2 * 1024 * 1024
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > maxBytes) return null
                    out.write(buf, 0, n)
                }
                out.toByteArray()
            }
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
            var sample = 1
            while (bounds.outWidth / (sample * 2) >= 160 && bounds.outHeight / (sample * 2) >= 220) {
                sample *= 2
            }
            val bmp = BitmapFactory.decodeByteArray(
                bytes,
                0,
                bytes.size,
                BitmapFactory.Options().apply { inSampleSize = sample },
            ) ?: return null
            bmp.asImageBitmap()
        } finally {
            conn.disconnect()
        }
    }.getOrNull()
}
