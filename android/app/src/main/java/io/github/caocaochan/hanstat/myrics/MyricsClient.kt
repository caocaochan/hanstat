package io.github.caocaochan.hanstat.myrics

import android.content.Context
import android.util.AtomicFile
import io.github.caocaochan.hanstat.quietly
import io.github.caocaochan.hanstat.readerbridge.MyricsChapterRecord
import io.github.caocaochan.hanstat.readerbridge.myricsExtractCsrfToken
import io.github.caocaochan.hanstat.readerbridge.myricsFinalizeChapters
import io.github.caocaochan.hanstat.readerbridge.myricsIsLoginPage
import io.github.caocaochan.hanstat.readerbridge.myricsParseChapterHtml
import io.github.caocaochan.hanstat.readerbridge.myricsParseLoginError
import io.github.caocaochan.hanstat.readerbridge.myricsParseMenuPage
import io.github.caocaochan.hanstat.readerbridge.myricsParseMobileChapter
import io.github.caocaochan.hanstat.readerbridge.myricsParseNovelDetail
import io.github.caocaochan.hanstat.readerbridge.myricsParseNovelId
import io.github.caocaochan.hanstat.readerbridge.myricsParsePastedCookies
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import org.json.JSONArray
import org.json.JSONObject

internal const val MyricsBaseUrl = "https://www.myrics.com"
internal const val MyricsLoginUrl = "https://www.myrics.com/login"
internal const val MyricsLoginSubmitUrl = "https://www.myrics.com/complete/email/"
internal const val MyricsDesktopUa =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

private val KnownMyricsHosts = listOf("myrics.com", "myrics.club", "my-rics.club", "scirym.club")

internal data class MyricsChapterInfo(
    val cid: Long,
    val order: Int,
    val ordinal: Int,
    val part: Int,
    val name: String,
    val words: Int,
    val coinType: Int,
    val coin: Int,
    val vip: Boolean,
    val owned: Boolean,
    val adult: Boolean,
    val available: Boolean,
)

internal data class MyricsNovel(
    val id: String,
    val title: String,
    val author: String,
    val coverUrl: String?,
    val tagline: String,
    val intro: List<String>,
    val tags: List<String>,
    val status: String,
    val hasCoinChapter: Boolean,
    val chapters: List<MyricsChapterInfo>,
)

internal sealed interface MyricsFetch {
    data class Ok(val paragraphs: List<String>) : MyricsFetch
    data object Unbought : MyricsFetch
    data object NeedSignIn : MyricsFetch
    data object AdultRestricted : MyricsFetch
    data class Failed(val detail: String) : MyricsFetch
}

internal fun parseMyricsNovelId(input: String): String? = myricsParseNovelId(input)

private fun MyricsChapterRecord.toModel() = MyricsChapterInfo(
    cid = cid.toLong(),
    order = order.toInt(),
    ordinal = ordinal.toInt(),
    part = part.toInt(),
    name = name,
    words = words.toInt(),
    coinType = coinType.toInt(),
    coin = coin.toInt(),
    vip = vip,
    owned = owned,
    adult = adult,
    available = available,
)

internal data class PageResponse(val status: Int, val finalUrl: String, val body: String)

internal object MyricsHttp {
    private const val PageLimit = 8 * 1024 * 1024
    private const val CoverLimit = 8 * 1024 * 1024

    fun absorbCookies(conn: HttpURLConnection, cookies: MutableMap<String, String>) {
        val headers = conn.headerFields ?: return
        for ((key, values) in headers) {
            if (!key.equals("Set-Cookie", ignoreCase = true) || values == null) continue
            for (raw in values) {
                val first = raw.substringBefore(';')
                val eq = first.indexOf('=')
                if (eq <= 0) continue
                val name = first.substring(0, eq).trim()
                val value = first.substring(eq + 1).trim()
                if (name.equals("django_language", ignoreCase = true)) continue
                val lower = raw.lowercase()
                val expired = "max-age=0" in lower || "expires=thu, 01 jan 1970" in lower
                if (value.isEmpty() || expired) {
                    cookies.remove(name)
                } else if (name.isNotEmpty()) {
                    cookies[name] = value
                }
            }
        }
    }

    private fun cookieHeader(cookies: Map<String, String>): String {
        val merged = LinkedHashMap(cookies)
        // Always request `zh-hant` so Myrics returns each novel in its original
        // script instead of server-side converting Traditional -> Simplified.
        merged["django_language"] = "zh-hant"
        return merged.entries.joinToString("; ") { "${it.key}=${it.value}" }
    }

    private fun resolveRedirect(base: String, location: String): String {
        val resolved = URL(URL(base), location).toString()
        val host = URL(resolved).host.lowercase()
        val allowed = KnownMyricsHosts.any { h -> host == h || host.endsWith(".$h") }
        if (!allowed) error("Blocked redirect outside Myrics: $host")
        return resolved.replaceFirst("http://", "https://")
    }

    fun getPage(
        startUrl: String,
        referer: String,
        cookies: MutableMap<String, String>,
        userAgent: String,
    ): PageResponse {
        var url = startUrl
        var curRef = referer
        repeat(6) {
            val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false
                connectTimeout = 15_000
                readTimeout = 30_000
                setRequestProperty("User-Agent", userAgent)
                setRequestProperty("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                setRequestProperty("Accept-Language", "zh-Hant,zh-TW;q=0.9,zh;q=0.8")
                setRequestProperty("Referer", curRef)
                val ch = cookieHeader(cookies)
                if (ch.isNotEmpty()) setRequestProperty("Cookie", ch)
            }
            try {
                val status = conn.responseCode
                absorbCookies(conn, cookies)
                if (status in 300..399) {
                    val loc = conn.getHeaderField("Location")
                    if (!loc.isNullOrBlank()) {
                        val next = resolveRedirect(url, loc)
                        curRef = url
                        url = next
                        return@repeat
                    }
                }
                val stream = if (status in 200..399) conn.inputStream else conn.errorStream
                val body = stream?.use { readBounded(it, PageLimit) }?.toString(Charsets.UTF_8).orEmpty()
                return PageResponse(status, url, body)
            } finally {
                conn.disconnect()
            }
        }
        error("Myrics redirected too often ($url)")
    }

    fun postForm(
        url: String,
        pairs: List<Pair<String, String>>,
        referer: String,
        cookies: MutableMap<String, String>,
        userAgent: String,
    ): PageResponse {
        val bodyBytes = pairs.joinToString("&") { (k, v) ->
            "${URLEncoder.encode(k, "UTF-8")}=${URLEncoder.encode(v, "UTF-8")}"
        }.toByteArray(Charsets.UTF_8)
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = false
            requestMethod = "POST"
            doOutput = true
            connectTimeout = 15_000
            readTimeout = 30_000
            setRequestProperty("User-Agent", userAgent)
            setRequestProperty("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
            setRequestProperty("Origin", MyricsBaseUrl)
            setRequestProperty("Referer", referer)
            val ch = cookieHeader(cookies)
            if (ch.isNotEmpty()) setRequestProperty("Cookie", ch)
        }
        try {
            conn.outputStream.use { it.write(bodyBytes) }
            val status = conn.responseCode
            absorbCookies(conn, cookies)
            if (status in 300..399) {
                val loc = conn.getHeaderField("Location")
                if (!loc.isNullOrBlank()) {
                    val next = resolveRedirect(url, loc)
                    return getPage(next, url, cookies, userAgent)
                }
            }
            val stream = if (status in 200..399) conn.inputStream else conn.errorStream
            val body = stream?.use { readBounded(it, PageLimit) }?.toString(Charsets.UTF_8).orEmpty()
            return PageResponse(status, url, body)
        } finally {
            conn.disconnect()
        }
    }

    fun postJson(
        path: String,
        jsonBody: String,
        referer: String,
        cookies: MutableMap<String, String>,
        csrfHolder: Array<String>,
        userAgent: String,
    ): String {
        val url = if (path.startsWith("https://")) path else "$MyricsBaseUrl$path"
        val bodyBytes = jsonBody.toByteArray(Charsets.UTF_8)
        repeat(2) { attempt ->
            val csrf = csrfHolder[0].ifEmpty { cookies["csrftoken"].orEmpty() }
            val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false
                requestMethod = "POST"
                doOutput = true
                connectTimeout = 15_000
                readTimeout = 30_000
                setRequestProperty("User-Agent", userAgent)
                setRequestProperty("Accept", "application/json")
                setRequestProperty("Accept-Language", "zh-Hant,zh-TW;q=0.9,zh;q=0.8")
                setRequestProperty("Content-Type", "application/json")
                setRequestProperty("Origin", MyricsBaseUrl)
                setRequestProperty("Referer", referer)
                if (csrf.isNotEmpty()) setRequestProperty("X-CSRFToken", csrf)
                val ch = cookieHeader(cookies)
                if (ch.isNotEmpty()) setRequestProperty("Cookie", ch)
            }
            try {
                conn.outputStream.use { it.write(bodyBytes) }
                val status = conn.responseCode
                absorbCookies(conn, cookies)
                if (status == 403 && attempt == 0) {
                    val seeded = getPage(referer, MyricsBaseUrl, cookies, userAgent)
                    myricsExtractCsrfToken(seeded.body)?.let { csrfHolder[0] = it }
                    return@repeat
                }
                if (status !in 200..299) error("Myrics answered HTTP $status")
                return conn.inputStream.use { readBounded(it, PageLimit) }.toString(Charsets.UTF_8)
            } finally {
                conn.disconnect()
            }
        }
        error("Myrics rejected CSRF token")
    }

    fun fetchCover(url: String): ByteArray? = runCatching {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", MyricsDesktopUa)
            setRequestProperty("Referer", "$MyricsBaseUrl/")
        }
        try {
            if (conn.responseCode !in 200..299) return null
            conn.inputStream.use { readBounded(it, CoverLimit) }.takeIf { it.size > 256 }
        } finally {
            conn.disconnect()
        }
    }.getOrNull()

    private fun readBounded(stream: InputStream, limit: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(8192)
        var total = 0
        while (true) {
            val n = stream.read(buf)
            if (n <= 0) break
            val take = minOf(n, limit - total)
            if (take > 0) {
                out.write(buf, 0, take)
                total += take
            }
            if (total >= limit) break
        }
        return out.toByteArray()
    }
}

internal class MyricsClient(val session: MyricsSession) {
    val userAgent: String = MyricsDesktopUa

    fun signInEmail(email: String, password: String): SavedMyricsSession {
        val trimmed = email.trim()
        require(trimmed.isNotEmpty() && password.isNotEmpty()) {
            "Enter both your Myrics email and password."
        }
        val cookies = LinkedHashMap<String, String>()
        val loginPage = MyricsHttp.getPage(MyricsLoginUrl, MyricsBaseUrl, cookies, userAgent)
        if (loginPage.status !in 200..299) error("Myrics login page answered HTTP ${loginPage.status}")
        val csrf = myricsExtractCsrfToken(loginPage.body) ?: cookies["csrftoken"].orEmpty()

        val resp = MyricsHttp.postForm(
            url = MyricsLoginSubmitUrl,
            pairs = listOf("email" to trimmed, "password" to password, "csrfmiddlewaretoken" to csrf),
            referer = MyricsLoginUrl,
            cookies = cookies,
            userAgent = userAgent,
        )
        if (resp.status !in 200..299) error("Myrics sign-in answered HTTP ${resp.status}")
        if (myricsIsLoginPage(resp.finalUrl, resp.body)) {
            val msg = myricsParseLoginError(resp.body)
                ?: "Sign-in failed — check your email and password."
            error(msg)
        }
        if (cookies["sessionid"].orEmpty().isEmpty()) {
            error("Myrics did not return a login session. Check your credentials.")
        }
        val saved = SavedMyricsSession(cookies = cookies, email = trimmed)
        session.save(saved)
        return saved
    }

    fun signInCookie(rawCookie: String): SavedMyricsSession {
        val parsed = LinkedHashMap(myricsParsePastedCookies(rawCookie))
        if (parsed["sessionid"].orEmpty().isEmpty()) {
            error("Paste a valid Myrics Cookie header or sessionid value.")
        }
        if (!session.verifyCookies(parsed, userAgent)) {
            error("Myrics rejected that session cookie — try signing in again.")
        }
        val saved = SavedMyricsSession(cookies = parsed, email = "")
        session.save(saved)
        return saved
    }

    fun fetchNovel(id: String, onPage: (Int, Int) -> Unit = { _, _ -> }): MyricsNovel {
        val saved = session.saved()
        val cookies = LinkedHashMap<String, String>().apply { saved?.cookies?.let(::putAll) }
        val csrfHolder = arrayOf(cookies["csrftoken"].orEmpty())
        val referer = "$MyricsBaseUrl/novels/$id"

        if (cookies["csrftoken"].isNullOrEmpty()) {
            val seeded = MyricsHttp.getPage(referer, MyricsBaseUrl, cookies, userAgent)
            myricsExtractCsrfToken(seeded.body)?.let { csrfHolder[0] = it }
        }

        val detailJson = MyricsHttp.postJson("/authors/api_novel_detailed/$id", "{}", referer, cookies, csrfHolder, userAgent)
        val authorJson = runCatching {
            MyricsHttp.postJson("/novels/api_author_detailed/$id", "{}", referer, cookies, csrfHolder, userAgent)
        }.getOrNull()
        val meta = myricsParseNovelDetail(id, detailJson, authorJson)
        val nidNum = meta.id.toLongOrNull() ?: error("Invalid Myrics novel ID '${meta.id}'")

        val firstJson = MyricsHttp.postJson(
            "/novels/menu",
            """{"id":$nidNum,"sort":"asc","page":1}""",
            referer,
            cookies,
            csrfHolder,
            userAgent,
        )
        val first = myricsParseMenuPage(firstJson)
        val totalPages = first.totalPage.toInt().coerceAtLeast(1)
        onPage(1, totalPages)

        val rawChapters = ArrayList<MyricsChapterRecord>(first.chapters)
        for (page in 2..totalPages) {
            Thread.sleep(120)
            val pageJson = MyricsHttp.postJson(
                "/novels/menu",
                """{"id":$nidNum,"sort":"asc","page":$page}""",
                referer,
                cookies,
                csrfHolder,
                userAgent,
            )
            val parsed = myricsParseMenuPage(pageJson)
            rawChapters.addAll(parsed.chapters)
            onPage(page, totalPages)
        }

        if (saved != null) {
            quietly { session.save(saved.copy(cookies = cookies)) }
        }

        val finalized = myricsFinalizeChapters(rawChapters).map { it.toModel() }
        return MyricsNovel(
            id = meta.id,
            title = meta.title,
            author = meta.author,
            coverUrl = meta.coverUrl,
            tagline = meta.tagline,
            intro = meta.intro,
            tags = meta.tags,
            status = meta.status,
            hasCoinChapter = meta.hasCoinChapter,
            chapters = finalized,
        )
    }

    /**
     * Fetches a chapter's text.
     *
     * Auto-purchase guard: refuses to touch the network when `!chapter.owned`.
     */
    fun fetchChapter(
        chapter: MyricsChapterInfo,
        cookies: MutableMap<String, String>,
        csrfHolder: Array<String>,
    ): MyricsFetch {
        if (!chapter.owned) return MyricsFetch.Unbought
        val referer = "$MyricsBaseUrl/chapters/${chapter.cid}"
        if (cookies["csrftoken"].isNullOrEmpty() && csrfHolder[0].isEmpty()) {
            val seeded = MyricsHttp.getPage("$MyricsBaseUrl/", MyricsBaseUrl, cookies, userAgent)
            myricsExtractCsrfToken(seeded.body)?.let { csrfHolder[0] = it }
        }
        val body = try {
            MyricsHttp.postJson(
                "/chapters/api_mobile_chapter_content",
                """{"id":${chapter.cid}}""",
                referer,
                cookies,
                csrfHolder,
                userAgent,
            )
        } catch (e: Exception) {
            return MyricsFetch.Failed(e.localizedMessage ?: e.javaClass.simpleName)
        }
        val parsed = myricsParseMobileChapter(body, chapter.adult)
        return when (parsed.kind) {
            "ok" -> MyricsFetch.Ok(parsed.lines)
            "unbought" -> MyricsFetch.Unbought
            "need_sign_in" -> MyricsFetch.NeedSignIn
            "adult_restricted" -> MyricsFetch.AdultRestricted
            else -> {
                // Fallback to SSR HTML (safe because `chapter.owned` is guaranteed true).
                val htmlAttempt = runCatching {
                    val page = MyricsHttp.getPage(referer, MyricsBaseUrl, cookies, userAgent)
                    if (page.status !in 200..299) null else myricsParseChapterHtml(page.finalUrl, page.body, chapter.adult)
                }.getOrNull()
                when (htmlAttempt?.kind) {
                    "ok" -> MyricsFetch.Ok(htmlAttempt.lines)
                    "unbought" -> MyricsFetch.Unbought
                    "need_sign_in" -> MyricsFetch.NeedSignIn
                    "adult_restricted" -> MyricsFetch.AdultRestricted
                    else -> MyricsFetch.Failed(parsed.error.ifEmpty { "Failed to parse chapter" })
                }
            }
        }
    }

    fun fetchCover(url: String): ByteArray? = MyricsHttp.fetchCover(url)
}

internal data class MyricsBookState(
    val novelId: String,
    val title: String,
    val author: String,
    val bookId: String,
    val chapters: List<Long>,
    val spine: List<String>,
    val blankLines: Boolean = true,
)

/**
 * Per-novel cache under `filesDir/myrics/novels/<id>/`.
 */
internal class MyricsNovelStore(context: Context) {
    private val root = File(context.filesDir, "myrics/novels")
    private val prefs = context.getSharedPreferences("myrics_prefs", Context.MODE_PRIVATE)

    fun dir(id: String) = File(root, id)

    fun chapter(id: String, cid: Long): List<String>? = runCatching {
        val f = File(dir(id), "ch_$cid.json")
        if (!f.exists()) return null
        val arr = JSONObject(f.readText()).getJSONArray("lines")
        List(arr.length()) { arr.getString(it) }
    }.getOrNull()

    fun saveChapter(id: String, cid: Long, paragraphs: List<String>) {
        val json = JSONObject().put("lines", JSONArray(paragraphs)).toString()
        writeAtomically(File(dir(id), "ch_$cid.json"), json.toByteArray(Charsets.UTF_8))
    }

    fun cover(id: String): ByteArray? = runCatching {
        File(dir(id), "cover.bin").takeIf { it.exists() }?.readBytes()
    }.getOrNull()

    fun saveCover(id: String, bytes: ByteArray) {
        writeAtomically(File(dir(id), "cover.bin"), bytes)
    }

    fun state(id: String): MyricsBookState? = runCatching {
        val f = File(dir(id), "state.json")
        if (!f.exists()) return null
        val j = JSONObject(f.readText())
        val chs = j.getJSONArray("chapters")
        val sp = j.getJSONArray("spine")
        MyricsBookState(
            novelId = j.getString("novel_id"),
            title = j.getString("title"),
            author = j.optString("author"),
            bookId = j.getString("book_id"),
            chapters = List(chs.length()) { chs.getLong(it) },
            spine = List(sp.length()) { sp.getString(it) },
            blankLines = j.optBoolean("blank_lines", true),
        )
    }.getOrNull()

    fun saveState(s: MyricsBookState) {
        val json = JSONObject()
            .put("novel_id", s.novelId)
            .put("title", s.title)
            .put("author", s.author)
            .put("book_id", s.bookId)
            .put("chapters", JSONArray(s.chapters))
            .put("spine", JSONArray(s.spine))
            .put("blank_lines", s.blankLines)
            .toString(2)
        writeAtomically(File(dir(s.novelId), "state.json"), json.toByteArray(Charsets.UTF_8))
    }

    fun allStates(): List<MyricsBookState> {
        val dirs = root.listFiles()?.filter { it.isDirectory }.orEmpty()
        return dirs.mapNotNull { d ->
            val st = state(d.name) ?: return@mapNotNull null
            val mtime = File(d, "state.json").lastModified()
            mtime to st
        }.sortedByDescending { it.first }.map { it.second }
    }

    fun lastBlankLines(): Boolean = prefs.getBoolean("blank_lines", true)
    fun saveLastBlankLines(v: Boolean) { prefs.edit().putBoolean("blank_lines", v).apply() }

    private fun writeAtomically(file: File, bytes: ByteArray) {
        file.parentFile?.mkdirs()
        val af = AtomicFile(file)
        val out = af.startWrite()
        try {
            out.write(bytes)
            af.finishWrite(out)
        } catch (e: Exception) {
            af.failWrite(out)
            throw e
        }
    }
}
