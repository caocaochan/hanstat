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

    override fun saveRefreshToken(refreshToken: String) = synchronized(lock) {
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

internal fun LanLastingTalesLinkSync.chapterForSpine(spine: Int): Int {
    val raw = spine.toLong() + chapterOffset.toLong()
    return raw.coerceIn(0L, LtMaxProgress.toLong()).toInt()
}

internal fun LanLastingTalesLinkSync.calibrated(spine: Int, chapter: Int): LanLastingTalesLinkSync {
    val nextOffset = (chapter.toLong() - spine.toLong())
        .coerceIn(Int.MIN_VALUE.toLong(), Int.MAX_VALUE.toLong())
        .toInt()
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
        val links = LinkedHashMap(cur.links)
        val removed = LinkedHashMap(cur.removed)
        var changed = false
        for ((bid, delTs) in incoming.removed) {
            val prevDel = removed[bid] ?: 0L
            if (delTs > prevDel) {
                removed[bid] = delTs
                changed = true
            }
            val local = links[bid]
            if (local != null && local.updatedAt < delTs) {
                links.remove(bid)
                changed = true
            }
        }
        for ((bid, inc) in incoming.links) {
            val delTs = removed[bid] ?: 0L
            if (delTs > inc.updatedAt) continue
            val local = links[bid]
            if (local == null) {
                removed.remove(bid)
                links[bid] = inc
                changed = true
            } else {
                val sameJourney = local.journeyId != null && local.journeyId == inc.journeyId
                val maxProg = when {
                    sameJourney && local.lastPostedProgress != null && inc.lastPostedProgress != null ->
                        maxOf(local.lastPostedProgress, inc.lastPostedProgress)
                    sameJourney && local.lastPostedProgress != null -> local.lastPostedProgress
                    inc.lastPostedProgress != null -> inc.lastPostedProgress
                    else -> local.lastPostedProgress
                }
                val adopt = inc.updatedAt > local.updatedAt ||
                    (inc.updatedAt == local.updatedAt && local.journeyId == null && inc.journeyId != null)
                if (adopt) {
                    val next = if (sameJourney) inc.copy(lastPostedProgress = maxProg) else inc
                    if (next != local) {
                        links[bid] = next
                        changed = true
                    }
                } else if (sameJourney && local.lastPostedProgress != maxProg) {
                    links[bid] = local.copy(lastPostedProgress = maxProg)
                    changed = true
                }
            }
        }
        var postMode = cur.postMode
        var fetchOnStart = cur.fetchJourneysOnStart
        var setTs = cur.settingsUpdatedAt
        if (incoming.settingsUpdatedAt > cur.settingsUpdatedAt ||
            (cur.postMode == null && incoming.postMode != null) ||
            (cur.fetchJourneysOnStart == null && incoming.fetchJourneysOnStart != null)
        ) {
            if (incoming.postMode != null && incoming.postMode != postMode) {
                postMode = incoming.postMode
                changed = true
            }
            if (incoming.fetchJourneysOnStart != null && incoming.fetchJourneysOnStart != fetchOnStart) {
                fetchOnStart = incoming.fetchJourneysOnStart
                changed = true
            }
            if (incoming.settingsUpdatedAt > setTs) setTs = incoming.settingsUpdatedAt
        }
        if (changed || !syncFile.isFile) {
            val merged = LanLastingTalesSync(links, removed, postMode, fetchOnStart, setTs)
            if (merged.any) saveSync(merged)
        }
        changed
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

private val LtExplicitMainRegex = Regex(
    """(?:(?:^|[\s\u3000·•\-—–|:：/])第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[章回节節篇幕话話课課](?:\s|$|[:：.\-–—、，,（(\[【])|^\s*(?:제\s*)?[0-9０-９]+\s*(?:화|회|장|편)(?:\s|$|[:：.\-–—.])|^\s*(?:chapter|ch\.?|episode|ep\.?)\s*(?:\d+|[ivxlcdm]+)(?:\s|$|[:：.\-–—.]))""",
    RegexOption.IGNORE_CASE,
)

private val LtExtraChapterRegex = Regex(
    """(?:^\s*(?:番外|特别篇|特別篇|外传|外傳|特典|彩蛋|小剧场|小劇場|외전|번외|특별편|(?:extra|bonus|side\s+story|special\s+chapter|omake)(?:\s|$|[:：.\-–—0-9]))|[【\[]\s*(?:番外|特别篇|特別篇|外传|外傳|特典|彩蛋|extra|bonus)\s*[】\]])""",
    RegexOption.IGNORE_CASE,
)

private val LtNonChapterRegex = Regex(
    """^(?:\s*(?:第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[卷部册冊辑輯季]|卷\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+|[上中下][卷部册冊]|(?:volume|vol\.?|part|book|act)\s*(?:\d+|[ivxlcdm]+)|封面|书名页|書名頁|扉页|扉頁|版权(?:页|信息|声明)?|版權(?:頁|信息|聲明)?|内容简介|內容簡介|简介|簡介|作者简介|作者簡介|目录|目錄|前言|序言|序幕|序章|楔子|引子|自序|译序|譯序|导读|導讀|推荐序|推薦序|序|尾声|尾聲|终章|終章|后记|後記|跋|致谢|致謝|完结感言|完結感言|作者的话|作者的話|附录|附錄|注释|注釋|人物表|人物介绍|人物介紹|人物关系|人物關係|书评|書評|宣传|宣傳|广告|廣告|cover|title\s*page|copyright|colophon|table\s+of\s+contents|contents|preface|foreword|introduction|prologue|epilogue|afterword|acknowledg(?:e)?ments|appendix|about\s+the\s+author|front\s+matter|프롤로그|에필로그|작가의\s*말|목차|표지|판권)(?:\s|$|[:：.\-–—、，,（(\[【])|\s*第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[卷部册冊辑輯季]\s*$)""",
    RegexOption.IGNORE_CASE,
)

private val LtNumberedMainRegex = Regex(
    """^\s*(?:[0-9０-９]{1,4}\s*[.、:：\-–—\s]\s*\S|[0-9０-９]{1,4}$|[一二三四五六七八九十百两兩]{1,5}\s*[、.．:：\s]\s*\S|[（(][0-9０-９一二三四五六七八九十百两兩]{1,5}[）)])""",
)

private data class LtHeadingCandidate(
    val label: String,
    val depth: Int,
    val spine: Int,
    val fragment: String?,
)

private fun normalizeHeadingLabel(raw: String): String =
    raw.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")

private fun isExtraLabel(label: String): Boolean = LtExtraChapterRegex.containsMatchIn(label)
private fun isExplicitMainLabel(label: String): Boolean = !isExtraLabel(label) && LtExplicitMainRegex.containsMatchIn(label)
private fun isNonChapterLabel(label: String): Boolean = !isExplicitMainLabel(label) && LtNonChapterRegex.containsMatchIn(label)
private fun isNumberedMainLabel(label: String): Boolean =
    !isExtraLabel(label) && !isNonChapterLabel(label) && LtNumberedMainRegex.containsMatchIn(label)

private fun classifyHeadingCandidates(candidates: List<LtHeadingCandidate>): LtDetectedChapters {
    if (candidates.isEmpty()) return LtDetectedChapters()
    val seen = HashSet<Triple<Int, String?, String>>()
    val items = ArrayList<LtHeadingCandidate>(candidates.size)
    for (c in candidates) {
        if (seen.add(Triple(c.spine, c.fragment, c.label))) items.add(c)
    }
    val hasChildren = BooleanArray(items.size) { i ->
        i + 1 < items.size && items[i + 1].depth > items[i].depth
    }
    val inExtraGroup = BooleanArray(items.size)
    var extraParentDepth: Int? = null
    for (i in items.indices) {
        val item = items[i]
        val d = extraParentDepth
        if (d != null && item.depth <= d) extraParentDepth = null
        if (extraParentDepth != null) {
            inExtraGroup[i] = true
        } else if (isExtraLabel(item.label) && hasChildren[i]) {
            extraParentDepth = item.depth
        }
    }
    var extraCount = 0
    for (i in items.indices) {
        if (hasChildren[i]) continue
        if (inExtraGroup[i] || isExtraLabel(items[i].label)) extraCount++
    }
    val extraChapters = extraCount.takeIf { it > 0 }

    // Tier 1: Explicit chapter markers
    var t1Count = 0
    var t1First: Int? = null
    for (i in items.indices) {
        if (inExtraGroup[i] || isExtraLabel(items[i].label)) continue
        if (isExplicitMainLabel(items[i].label)) {
            t1Count++
            if (t1First == null) t1First = items[i].spine
        }
    }
    if (t1Count > 0) return LtDetectedChapters(t1Count, extraChapters, t1First)

    // Tier 2: Numbered chapter headings (leaf items only)
    var t2Count = 0
    var t2First: Int? = null
    for (i in items.indices) {
        if (hasChildren[i] || inExtraGroup[i]) continue
        if (isNumberedMainLabel(items[i].label)) {
            t2Count++
            if (t2First == null) t2First = items[i].spine
        }
    }
    if (t2Count > 0) return LtDetectedChapters(t2Count, extraChapters, t2First)

    // Tier 3: Leaf TOC entries excluding front/back matter, volume dividers, and extras
    var t3Count = 0
    var t3First: Int? = null
    for (i in items.indices) {
        if (hasChildren[i] || inExtraGroup[i] || isExtraLabel(items[i].label)) continue
        if (items[i].label.isNotEmpty() && !isNonChapterLabel(items[i].label)) {
            t3Count++
            if (t3First == null) t3First = items[i].spine
        }
    }
    return LtDetectedChapters(t3Count.takeIf { it > 0 }, extraChapters, t3First)
}

internal fun detectLtChaptersFromToc(contents: List<ContentsEntry>): LtDetectedChapters {
    val candidates = contents.map {
        LtHeadingCandidate(
            label = normalizeHeadingLabel(it.label),
            depth = it.depth.toInt(),
            spine = it.spine.toInt(),
            fragment = it.fragment,
        )
    }
    return classifyHeadingCandidates(candidates)
}

internal fun readLtBookMetadata(book: ImportedBook, totalCharacters: Long?): LtBookMetadata {
    var title = book.title
    var author = book.author
    var detected = LtDetectedChapters()
    var spineCount = book.chapterCount
    var epubKorean = book.language == BookLanguage.Korean
    var epubTraditional = book.language == BookLanguage.Traditional

    runCatching {
        book.open().use { reader ->
            val info = reader.info()
            if (title.isBlank() && info.title.isNotBlank()) title = info.title.trim()
            if (author.isBlank() && info.author.isNotBlank()) author = info.author.trim()
            spineCount = info.chapterCount.toInt()
            epubKorean = info.korean || book.language == BookLanguage.Korean
            epubTraditional = info.traditional || book.language == BookLanguage.Traditional

            val tocCandidates = info.contents.map {
                LtHeadingCandidate(
                    label = normalizeHeadingLabel(it.label),
                    depth = it.depth.toInt(),
                    spine = it.spine.toInt(),
                    fragment = it.fragment,
                )
            }
            if (tocCandidates.any { isExplicitMainLabel(it.label) }) {
                detected = classifyHeadingCandidates(tocCandidates)
            } else {
                // Scan spine headings when TOC lacks explicit chapter markers (bounded to avoid huge I/O)
                val spineCandidates = ArrayList<LtHeadingCandidate>()
                val limit = spineCount.coerceAtMost(3_000)
                for (spineIdx in 0 until limit) {
                    val ch = runCatching { reader.chapter(spineIdx.toUInt()) }.getOrNull() ?: continue
                    val text = ch.text
                    var foundHeading = false
                    for (idx in ch.paragraphs.indices) {
                        val p = ch.paragraphs[idx]
                        if (p.heading) {
                            val start = p.start.toInt().coerceIn(0, text.length)
                            val end = ch.paragraphs.getOrNull(idx + 1)?.start?.toInt()?.coerceIn(start, text.length)
                                ?: text.length
                            val rawLine = text.substring(start, end).replace('\u0000', ' ')
                            val label = normalizeHeadingLabel(rawLine)
                            if (label.isNotEmpty() && label.length <= 80 && (isExplicitMainLabel(label) || isExtraLabel(label))) {
                                spineCandidates.add(LtHeadingCandidate(label, 0, spineIdx, "h-${spineCandidates.size}"))
                                foundHeading = true
                            }
                        }
                    }
                    if (!foundHeading) {
                        for (line in text.replace('\u0000', '\n').lineSequence().map(::normalizeHeadingLabel).filter(String::isNotEmpty).take(4)) {
                            if (line.length <= 80 && (isExplicitMainLabel(line) || isExtraLabel(line))) {
                                spineCandidates.add(LtHeadingCandidate(line, 0, spineIdx, null))
                                break
                            }
                        }
                    }
                }
                val fromSpine = classifyHeadingCandidates(spineCandidates)
                detected = if (fromSpine.mainChapters != null) {
                    fromSpine
                } else {
                    val fromToc = classifyHeadingCandidates(tocCandidates)
                    if (fromToc.mainChapters != null || fromToc.extraChapters != null) fromToc else fromSpine
                }
            }
        }
    }

    val language = when {
        epubKorean -> "ko"
        epubTraditional -> "zh-Hant"
        else -> "zh-Hans"
    }
    val mainChapters = detected.mainChapters ?: spineCount.takeIf { it > 0 }
    val chars = totalCharacters?.takeIf { it > 0L && it <= Int.MAX_VALUE }?.toInt()
    return LtBookMetadata(
        title = title.ifBlank { book.filename.substringBeforeLast('.') },
        author = author,
        language = language,
        characterCount = chars,
        mainChapterCount = mainChapters,
        extraChapterCount = detected.extraChapters,
        firstMainSpine = detected.firstMainSpine,
    )
}

// -----------------------------------------------------------------------------
// Cover image preparation & search thumbnail loading
// -----------------------------------------------------------------------------

internal fun extractLtBookCoverBytes(book: ImportedBook): ByteArray? {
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
