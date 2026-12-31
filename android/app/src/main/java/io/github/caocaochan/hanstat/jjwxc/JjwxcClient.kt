package io.github.caocaochan.hanstat.jjwxc

import android.annotation.SuppressLint
import android.content.Context
import android.util.Log
import android.webkit.CookieManager
import android.webkit.JsResult
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.Charset
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject

internal const val JjwxcLoginUrl = "https://m.jjwxc.net/my/login?login_mode=jjwxc"
private const val Tag = "Jjwxc"
private const val DesktopUserAgent =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

internal data class JjwxcChapterInfo(
    val number: Int,
    /** JJWXC's chapter name, e.g. "第 1 章" or "初遇". */
    val name: String,
    /** 内容提要: JJWXC's one-line summary of the chapter. */
    val summary: String,
    val words: Int,
    val vip: Boolean,
    /** False for chapters JJWXC has locked (锁) or withdrawn. */
    val available: Boolean,
    /** Its place among the chapters proper, extras (楔子, 番外, …) left out: the 第N章 of a chapter named without a number. */
    val ordinal: Int = number,
)

internal data class JjwxcNovel(
    val id: String,
    val title: String,
    val author: String,
    val coverUrl: String?,
    val tagline: String,
    val intro: List<String>,
    val tags: List<String>,
    val status: String,
    val chapters: List<JjwxcChapterInfo>,
)

internal sealed interface JjwxcFetch {
    /** The chapter text and its author's note (作者有话说); an empty paragraph is a blank line the author left. */
    data class Ok(val paragraphs: List<String>, val note: List<String> = emptyList()) : JjwxcFetch
    /** Not bought, or JJWXC wants a sign-in first. */
    data class Locked(val signInNeeded: Boolean) : JjwxcFetch
    data object RateLimited : JjwxcFetch
    data class Failed(val reason: String) : JjwxcFetch
}

/** Accepts a bare novel ID or any JJWXC link that carries one. */
internal fun parseJjwxcNovelId(input: String): String? =
    io.github.caocaochan.hanstat.readerbridge.jjwxcParseNovelId(input)

internal class JjwxcClient(private val context: Context, val session: JjwxcSession) {
    val userAgent: String by lazy { WebSettings.getDefaultUserAgent(context) }
    private val decoder = JjwxcFontDecoder(context)

    /** The book page on www.jjwxc.net: metadata and the full chapter list with 内容提要. */
    fun fetchNovel(id: String): JjwxcNovel {
        val html = fetchText("https://www.jjwxc.net/onebook.php?novelid=$id", DesktopUserAgent, cookies = false)
        val parsed = try {
            io.github.caocaochan.hanstat.readerbridge.jjwxcParseNovel(id, html)
        } catch (e: Exception) {
            throw IllegalStateException(e.message ?: "JJWXC has no novel $id.", e)
        }
        return JjwxcNovel(
            id = parsed.id,
            title = parsed.title,
            author = parsed.author,
            coverUrl = parsed.coverUrl,
            tagline = parsed.tagline,
            intro = parsed.intro,
            tags = parsed.tags,
            status = parsed.status,
            chapters = parsed.chapters.map { c ->
                JjwxcChapterInfo(
                    number = c.number.toInt(),
                    name = c.name,
                    summary = c.summary,
                    words = c.words.toInt(),
                    vip = c.vip,
                    available = c.available,
                    ordinal = c.ordinal.toInt(),
                )
            },
        )
    }

    fun fetchCover(url: String): ByteArray? = runCatching {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", DesktopUserAgent)
        }
        try {
            if (conn.responseCode !in 200..299) return null
            conn.inputStream.use { it.readBytes() }.takeIf { it.size > 1024 }
        } finally {
            conn.disconnect()
        }
    }.getOrNull()

    /** A free chapter is plain HTML on the mobile site. */
    fun fetchFreeChapter(novelId: String, number: Int): JjwxcFetch {
        val html = fetchText("https://m.jjwxc.net/book2/$novelId/$number", userAgent, cookies = true)
        if ("访问过于频繁" in html || "操作过于频繁" in html) return JjwxcFetch.RateLimited
        val story = Regex(
            "<ul[^>]*class=\"[^\"]*content_ul[^\"]*\"[^>]*>\\s*<li[^>]*>(.*?)</li>",
            RegexOption.DOT_MATCHES_ALL,
        ).find(html)?.groupValues?.get(1)
        if (story == null) {
            if ("需要购买" in html || "请先登" in html || "/my/login" in html) return JjwxcFetch.Locked(signInNeeded = "请先登" in html)
            return JjwxcFetch.Failed("no chapter text")
        }
        return decode(story, jjwxcNoteHtml(html), Regex("jjwxcfont_[a-zA-Z0-9_]+").find(html)?.value)
    }

    /** VIP text is decrypted by JJWXC's own scripts, so it is read from the rendered page. */
    suspend fun fetchVipChapter(web: WebView, novelId: String, number: Int): JjwxcFetch {
        val path = "/vip/$novelId/$number"
        withContext(Dispatchers.Main) {
            // Mark the page being left (often the sign-in page) so the probe never judges it.
            web.evaluateJavascript("window.__yeduStale = 1", null)
            web.loadUrl("https://m.jjwxc.net$path")
        }
        val deadline = System.nanoTime() + 25_000_000_000L
        while (System.nanoTime() < deadline) {
            delay(300)
            val probe = web.evaluate(VipProbeScript.replace("__PATH__", JSONObject.quote(path))) ?: continue
            val obj = runCatching { JSONObject(probe) }.getOrNull() ?: continue
            when (obj.optString("status")) {
                "ok" -> return withContext(Dispatchers.IO) {
                    decode(obj.optString("html"), obj.optString("note"), obj.optString("font").takeIf { it.isNotBlank() })
                }
                "locked" -> return JjwxcFetch.Locked(signInNeeded = obj.optBoolean("signIn"))
                "rate" -> return JjwxcFetch.RateLimited
                "error" -> return JjwxcFetch.Failed(obj.optString("detail"))
            }
        }
        return JjwxcFetch.Failed("timed out")
    }

    private fun decode(storyHtml: String, noteHtml: String, fontName: String?): JjwxcFetch {
        val raw = htmlLines(storyHtml)
        if (raw.isEmpty()) return JjwxcFetch.Failed("empty chapter")
        val rawNote = htmlLines(noteHtml)
        val pua = (raw + rawNote).flatMapTo(HashSet()) { line -> line.filter { it in '\uE000'..'\uF8FF' }.toList() }
        val map = if (fontName != null && pua.isNotEmpty()) decoder.decodeFont(fontName, pua, userAgent).map else emptyMap()
        val fetched = decoder.cleanChapter(storyHtml, noteHtml, map)
        val left = (fetched.paragraphs + fetched.note).sumOf { line -> line.count { it in '\uE000'..'\uF8FF' } }
        if (left > 0) Log.w(Tag, "chapter kept $left undecoded glyphs ($fontName)")
        return fetched
    }

    private fun fetchText(url: String, agent: String, cookies: Boolean): String {
        var target = url
        repeat(5) {
            val conn = (URL(target).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false
                connectTimeout = 15_000
                readTimeout = 25_000
                setRequestProperty("User-Agent", agent)
                setRequestProperty("Referer", "https://m.jjwxc.net/")
                if (cookies) session.cookieHeader(target).takeIf { it.isNotEmpty() }?.let { setRequestProperty("Cookie", it) }
            }
            try {
                val code = conn.responseCode
                if (code in 300..399) {
                    // JJWXC redirects to http://; follow over https instead.
                    val next = conn.getHeaderField("Location") ?: error("JJWXC redirect without a target")
                    target = URL(URL(target), next).toString().replaceFirst("http://", "https://")
                    return@repeat
                }
                if (code !in 200..299) error("JJWXC answered HTTP $code")
                val bytes = conn.inputStream.use { it.readBytes() }
                val type = conn.contentType.orEmpty().lowercase()
                return String(bytes, if ("utf-8" in type) Charsets.UTF_8 else Charset.forName("GB18030"))
            } finally {
                conn.disconnect()
            }
        }
        error("Too many redirects from JJWXC")
    }
}

/** A WebView for JJWXC pages: sign-in and VIP chapters. Cookies persist in the app's jar. */
@SuppressLint("SetJavaScriptEnabled")
internal fun createJjwxcWebView(context: Context, onAlert: (String) -> Unit): WebView = WebView(context).apply {
    settings.javaScriptEnabled = true
    settings.domStorageEnabled = true
    settings.allowFileAccess = false
    settings.allowContentAccess = false
    settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
    settings.blockNetworkImage = false
    CookieManager.getInstance().setAcceptCookie(true)
    CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
    webViewClient = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url
            val host = url.host.orEmpty()
            if (!host.endsWith("jjwxc.net") && !host.endsWith("jjwxc.org")) return true
            if (url.scheme == "http") {
                view.loadUrl(url.buildUpon().scheme("https").build().toString())
                return true
            }
            return false
        }

        override fun onPageFinished(view: WebView, url: String?) {
            CookieManager.getInstance().flush()
        }
    }
    webChromeClient = object : WebChromeClient() {
        override fun onJsAlert(view: WebView, url: String?, message: String?, result: JsResult): Boolean {
            message?.takeIf { it.isNotBlank() }?.let(onAlert)
            result.confirm()
            return true
        }
    }
}

internal suspend fun WebView.evaluate(script: String): String? = withTimeoutOrNull(3000L) {
    withContext(Dispatchers.Main) {
        suspendCancellableCoroutine { cont ->
            evaluateJavascript(script) { value -> if (cont.isActive) cont.resume(value) }
        }
    }
}

private val VipProbeScript: String by lazy {
    io.github.caocaochan.hanstat.readerbridge.jjwxcVipProbeScript()
}

internal fun uncensorJjwxc(line: String): String =
    io.github.caocaochan.hanstat.readerbridge.jjwxcUncensor(line)

internal fun jjwxcNoteHtml(page: String): String =
    io.github.caocaochan.hanstat.readerbridge.jjwxcNoteHtml(page)

/** Each chapter's [JjwxcChapterInfo.ordinal]: its place among the chapters that aren't extras. */
internal fun numberChapters(chapters: List<JjwxcChapterInfo>): List<JjwxcChapterInfo> {
    var n = 0
    return chapters.map { c ->
        if (!ChapterHeading.isExtra(c.name)) n++
        c.copy(ordinal = maxOf(n, 1))
    }
}

internal fun htmlLines(html: String): List<String> =
    io.github.caocaochan.hanstat.readerbridge.jjwxcHtmlLines(html)

internal fun plainText(html: String): String =
    io.github.caocaochan.hanstat.readerbridge.jjwxcPlainText(html)

/**
 * What has been downloaded for one novel: text of every fetched chapter (so later downloads can
 * rebuild the EPUB without fetching again), the book page as last seen, and which library book
 * holds which chapters.
 */
internal class JjwxcNovelStore(context: Context) {
    private val root = File(context.filesDir, "jjwxc/novels")
    private val prefs = context.applicationContext.getSharedPreferences("jjwxc_prefs", Context.MODE_PRIVATE)

    fun dir(id: String) = File(root, id)

    fun lastIncludeNotes(): Boolean = prefs.getBoolean("last_include_notes", false)

    fun saveLastIncludeNotes(include: Boolean) {
        prefs.edit().putBoolean("last_include_notes", include).apply()
    }

    /** The author's blank lines, for books not yet in the library. */
    fun lastBlankLines(): Boolean = prefs.getBoolean("last_blank_lines", true)

    fun saveLastBlankLines(keep: Boolean) {
        prefs.edit().putBoolean("last_blank_lines", keep).apply()
    }

    fun stateModifiedMillis(id: String): Long =
        runCatching { File(dir(id), "state.json").lastModified() }.getOrDefault(0L)

    private fun chapterText(id: String, number: Int): String? =
        runCatching { File(dir(id), "ch_$number.json").readText() }.getOrNull()

    /**
     * A saved chapter; an empty paragraph is a blank line the author left. Files of earlier versions
     * hold the bare list of paragraphs, without blank ones and, in VIP chapters, without the text
     * JJWXC keeps in the page's styles.
     */
    fun chapter(id: String, number: Int): List<String>? = runCatching {
        val text = chapterText(id, number) ?: return null
        val arr = if (text.startsWith("{")) JSONObject(text).getJSONArray("lines") else JSONArray(text)
        List(arr.length()) { arr.getString(it) }
    }.getOrNull()

    /** Whether a chapter was fetched with all its text and blank lines. */
    fun isComplete(id: String, number: Int): Boolean =
        chapterText(id, number)?.startsWith("{") == true && chapter(id, number) != null

    /** The chapters of [book] that an earlier version saved incomplete and that JJWXC still offers. */
    fun incomplete(book: JjwxcBookState, novel: JjwxcNovel): List<Int> {
        val offered = novel.chapters.filter { it.available }.map { it.number }.toSet()
        return book.chapters.filter { it in offered && !isComplete(book.novelId, it) }
    }

    fun saveChapter(id: String, number: Int, paragraphs: List<String>) {
        writeAtomically(File(dir(id), "ch_$number.json"), JSONObject().put("lines", JSONArray(paragraphs)).toString())
    }

    /** A chapter's author's note: null when never fetched (saved before notes were kept), empty when it has none. */
    fun note(id: String, number: Int): List<String>? = runCatching {
        val arr = JSONArray(File(dir(id), "note_$number.json").readText())
        List(arr.length()) { arr.getString(it) }
    }.getOrNull()

    fun saveNote(id: String, number: Int, note: List<String>) {
        writeAtomically(File(dir(id), "note_$number.json"), JSONArray(note).toString())
    }

    fun cover(id: String): ByteArray? = File(dir(id), "cover.bin").takeIf { it.isFile }?.readBytes()

    fun saveCover(id: String, bytes: ByteArray) = File(dir(id), "cover.bin").also { it.parentFile?.mkdirs() }.writeBytes(bytes)

    fun state(id: String): JjwxcBookState? = runCatching {
        val json = JSONObject(File(dir(id), "state.json").readText())
        val chapters = json.getJSONArray("chapters")
        val spine = json.getJSONArray("spine")
        JjwxcBookState(
            novelId = id,
            title = json.getString("title"),
            author = json.optString("author"),
            bookId = json.getString("bookId"),
            chapters = List(chapters.length()) { chapters.getInt(it) },
            spine = List(spine.length()) { spine.getString(it) },
            notes = json.optBoolean("notes", false),
            blankLines = json.optBoolean("blank_lines", false),
        )
    }.getOrNull()

    fun saveState(state: JjwxcBookState) {
        writeAtomically(
            File(dir(state.novelId), "state.json"),
            JSONObject()
                .put("title", state.title)
                .put("author", state.author)
                .put("bookId", state.bookId)
                .put("chapters", JSONArray(state.chapters))
                .put("spine", JSONArray(state.spine))
                .put("notes", state.notes)
                .put("blank_lines", state.blankLines)
                .toString(),
        )
    }

    fun allStates(): List<JjwxcBookState> =
        root.listFiles()?.filter { it.isDirectory }?.mapNotNull { state(it.name) }.orEmpty()

    private fun writeAtomically(file: File, text: String) {
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeText(text, Charsets.UTF_8)
        if (!tmp.renameTo(file)) {
            file.delete()
            if (!tmp.renameTo(file)) error("Could not save ${file.name}")
        }
    }
}

internal data class JjwxcBookState(
    val novelId: String,
    val title: String,
    val author: String,
    /** The library book (content hash) the EPUB was last added as. */
    val bookId: String,
    val chapters: List<Int>,
    /** Spine item ids of that EPUB, in order: lets a rebuilt edition map old positions to new ones. */
    val spine: List<String>,
    /** The book carries the author's notes (作者有话说). */
    val notes: Boolean = false,
    /** The book shows the author's blank lines; books of earlier versions don't have them. */
    val blankLines: Boolean = false,
) {
    /**
     * The [incomplete] chapters of the book ([JjwxcNovelStore.incomplete]) to fetch again: all for the
     * author's blank lines, otherwise those of VIP chapters, which miss text. Not when only adding
     * chapters or changing what the book shows; that needn't wait for them.
     */
    fun fetchAgain(incomplete: List<Int>, novel: JjwxcNovel, adding: Boolean, notes: Boolean, blankLines: Boolean): List<Int> {
        val changed = notes != this.notes || blankLines != this.blankLines
        val forBlankLines = blankLines && !this.blankLines
        if (!forBlankLines && (adding || changed)) return emptyList()
        val vip = novel.chapters.filter { it.vip }.map { it.number }.toSet()
        return incomplete.filter { blankLines || it in vip }
    }
}
