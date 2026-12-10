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
    /** The chapter text and its author's note (作者有话说). */
    data class Ok(val paragraphs: List<String>, val note: List<String> = emptyList()) : JjwxcFetch
    /** Not bought, or JJWXC wants a sign-in first. */
    data class Locked(val signInNeeded: Boolean) : JjwxcFetch
    data object RateLimited : JjwxcFetch
    data class Failed(val reason: String) : JjwxcFetch
}

/** Accepts a bare novel ID or any JJWXC link that carries one. */
internal fun parseJjwxcNovelId(input: String): String? {
    val text = input.trim()
    if (text.isEmpty()) return null
    if (text.all { it.isDigit() }) return text.trimStart('0').ifEmpty { null }
    Regex("novelid=(\\d+)").find(text)?.let { return it.groupValues[1] }
    Regex("/(?:book2|vip|novel|book)/(\\d+)").find(text)?.let { return it.groupValues[1] }
    return Regex("(\\d{4,})").find(text)?.groupValues?.get(1)
}

internal class JjwxcClient(private val context: Context, val session: JjwxcSession) {
    val userAgent: String by lazy { WebSettings.getDefaultUserAgent(context) }
    private val decoder = JjwxcFontDecoder(context)

    /** The book page on www.jjwxc.net: metadata and the full chapter list with 内容提要. */
    fun fetchNovel(id: String): JjwxcNovel {
        val html = fetchText("https://www.jjwxc.net/onebook.php?novelid=$id", DesktopUserAgent, cookies = false)
        val title = Regex("itemprop=\"articleSection\">(.*?)</span>", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1)?.let(::plainText)?.takeIf { it.isNotBlank() }
            ?: throw IllegalStateException("JJWXC has no novel $id (or it was removed).")
        val author = Regex("itemprop=\"author\"[^>]*>(.*?)</span>", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1)?.let(::plainText).orEmpty()
        val coverTag = Regex("<img[^>]*class=\"noveldefaultimage\"[^>]*>").find(html)?.value.orEmpty()
        val coverUrl = listOf(
            Regex("\\ssrc=\"([^\"]+)\"").find(coverTag)?.groupValues?.get(1),
            Regex("_src=\"([^\"]+)\"").find(coverTag)?.groupValues?.get(1),
        ).firstOrNull { !it.isNullOrBlank() && "default" !in it.lowercase() }?.let(::absoluteUrl)
        val intro = Regex("<div id=\"novelintro\"[^>]*>(.*?)</div>", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1)?.let(::htmlLines).orEmpty().map(::uncensorJjwxc)
        val tags = Regex("内容标签：</span>(.*?)<div", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1)
            ?.let { block -> Regex(">([^<>]+)</a>").findAll(block).map { plainText(it.groupValues[1]) }.filter { it.isNotBlank() }.toList() }
            .orEmpty()
        val tagline = Regex("一句话简介：(.*?)</span>", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1)?.let(::plainText)?.let(::uncensorJjwxc).orEmpty()
        val status = Regex("itemprop=\"updataStatus\"[^>]*>(.*?)</span>", RegexOption.DOT_MATCHES_ALL)
            .find(html)?.groupValues?.get(1)?.let(::plainText).orEmpty()
        val chapters = html.split("<tr itemprop=\"chapter\"").drop(1).mapNotNull { chunk ->
            val row = chunk.substringBefore("</tr>")
            val cells = Regex("<td[^>]*>(.*?)</td>", RegexOption.DOT_MATCHES_ALL).findAll(row).map { it.groupValues[1] }.toList()
            val number = cells.getOrNull(0)?.let(::plainText)?.trim()?.toIntOrNull() ?: return@mapNotNull null
            val nameCell = cells.getOrNull(1).orEmpty()
            val name = Regex("<a[^>]*itemprop=\"url\"[^>]*>(.*?)</a>", RegexOption.DOT_MATCHES_ALL).find(nameCell)
                ?.groupValues?.get(1)?.let(::plainText)
                ?: plainText(nameCell).replace("[VIP]", "")
            val vip = "onebook_vip" in row || "[VIP]" in row
            val locked = "itemprop=\"url\"" !in nameCell
            JjwxcChapterInfo(
                number = number,
                name = uncensorJjwxc(name.replace(Regex("\\s+"), " ").trim()),
                summary = uncensorJjwxc(cells.getOrNull(2)?.let(::plainText)?.trim().orEmpty()),
                words = Regex("itemprop=\"wordCount\">(\\d+)").find(row)?.groupValues?.get(1)?.toIntOrNull() ?: 0,
                vip = vip,
                available = !locked,
            )
        }.distinctBy { it.number }.sortedBy { it.number }.let(::numberChapters)
        if (chapters.isEmpty()) throw IllegalStateException("《$title》 has no chapters yet.")
        return JjwxcNovel(id, title, author, coverUrl, tagline, intro, tags, status, chapters)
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
        fun clean(lines: List<String>) = lines.map { decoder.decodeText(it, map) }
            .map { tidyJjwxcLine(it.trim(' ', '\t', '\u00A0', '\u3000')) }
            .filter { it.isNotEmpty() && !isWatermark(it) }
        val fetched = splitJjwxcNote(clean(raw), clean(rawNote))
        val left = (fetched.paragraphs + fetched.note).sumOf { line -> line.count { it in '\uE000'..'\uF8FF' } }
        if (left > 0) Log.w(Tag, "chapter kept $left undecoded glyphs ($fontName)")
        return fetched
    }

    private fun isWatermark(line: String) =
        line.contains("尽在晋江文学城") || line == "晋江文学城" || line.startsWith("@无限好文")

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

private val VipProbeScript = """
(() => {
  if (window.__yeduStale) return { status: 'navigating' };
  if (location.pathname.indexOf(__PATH__) !== 0) {
    if (location.pathname.indexOf('/login') >= 0) return { status: 'locked', signIn: true };
    return { status: 'navigating' };
  }
  const text = document.body ? document.body.innerText || '' : '';
  const li = document.querySelector('ul.content_ul > li');
  if (!li) {
    if (text.includes('请先登') || text.includes('请登入') || text.includes('请登录')) return { status: 'locked', signIn: true };
    if (text.includes('需要购买') || text.includes('购买本章') || text.includes('订阅本章')) return { status: 'locked', signIn: false };
    if (text.includes('访问过于频繁') || text.includes('操作过于频繁')) return { status: 'rate' };
    if (text.includes('Unable to Complete Request')) return { status: 'error', detail: 'unable to complete request' };
    return { status: 'waiting' };
  }
  const t = (li.textContent || '').trim();
  if (!t || t.includes('vip内容加载中') || t.length < 40) return { status: 'waiting' };
  if (t.includes('vip内容加载失败') || t.includes('vip内容解码错误')) return { status: 'error', detail: t.slice(0, 80) };
  const m = (document.documentElement.innerHTML || '').match(/jjwxcfont_[a-zA-Z0-9_]+/);
  const note = document.getElementById('note_str');
  return { status: 'ok', html: li.innerHTML, note: note ? note.innerHTML || '' : '', font: m ? m[0] : '' };
})()
""".trimIndent()

private val AsciiCommaInChinese = Regex("(?<=[^\\x00-\\x7F]) ?, ?(?=[^\\x00-\\x7F])")

/**
 * JJWXC's VIP text swaps some full-width commas for ", " (about 14 a chapter, never in free
 * chapters). Between Chinese characters that is always a ，.
 */
internal fun tidyJjwxcLine(line: String): String = uncensorJjwxc(line).replace(AsciiCommaInChinese, "，")

/** Pairs written with a slash on purpose ("他/她", "男/女"): alternatives, not a split word. */
private val SlashAlternatives = setOf(
    "男女", "女男", "是否", "对错", "真假", "有无", "公母", "雌雄", "阴阳", "正反", "上下", "左右",
    "前后", "好坏", "生死", "胜负", "输赢", "攻受", "受攻", "单双", "和或", "及或", "与或", "早晚",
)
private const val SlashPronouns = "他她它祂牠你妳您我咱"
private val SplitWord = Regex("(?<=\\p{IsHan}) *[/／|｜\\\\] *(?=\\p{IsHan})")

/**
 * Authors split words JJWXC filters with a separator ("做/爱", "血/腥", "共/产/党"): between two
 * Chinese characters a slash or bar, with spaces around it or not, goes. Alternatives
 * ("他/她", "男/女") stay. Same rules as the desktop's `uncensor`.
 */
internal fun uncensorJjwxc(line: String): String = SplitWord.replace(line) { m ->
    val l = line[m.range.first - 1]
    val r = line[m.range.last + 1]
    val alternative = (l in SlashPronouns && r in SlashPronouns) || "$l$r" in SlashAlternatives
    if (alternative) m.value else ""
}

/**
 * The author's note of a chapter page: JJWXC keeps it as HTML after the text, in a hidden
 * `<div id="note_str">` or a `<script id="note_str" type="text/html">` (pages differ).
 */
internal fun jjwxcNoteHtml(page: String): String {
    val m = Regex("<script[^>]*id=\"note_str\"[^>]*>(.*?)</script>|<div[^>]*id=\"note_str\"[^>]*>(.*?)</div>", RegexOption.DOT_MATCHES_ALL)
        .find(page) ?: return ""
    return m.groupValues[1].ifEmpty { m.groupValues[2] }
}

/** Older chapters carry the note in the text, after a "作者有话要说：" line: that part joins the note. */
internal fun splitJjwxcNote(lines: List<String>, note: List<String>): JjwxcFetch.Ok {
    val heads = listOf("作者有话要说", "作者有话说")
    val at = lines.indexOfFirst { l -> heads.any { l.startsWith(it) } }
    if (at <= 0) return JjwxcFetch.Ok(lines, note)
    val head = lines[at]
    val rest = heads.firstOrNull { head.startsWith(it) }?.let { head.removePrefix(it) }.orEmpty()
        .trimStart(':', '：', ' ', '\u3000')
    val inline = listOfNotNull(rest.takeIf { it.isNotEmpty() }) + lines.drop(at + 1)
    return JjwxcFetch.Ok(lines.take(at), inline + note)
}

/** Each chapter's [JjwxcChapterInfo.ordinal]: its place among the chapters that aren't extras. */
internal fun numberChapters(chapters: List<JjwxcChapterInfo>): List<JjwxcChapterInfo> {
    var n = 0
    return chapters.map { c ->
        if (!ChapterHeading.isExtra(c.name)) n++
        c.copy(ordinal = maxOf(n, 1))
    }
}

/** Lines of an HTML fragment split at <br>/<p>/<div>, tags dropped, entities decoded. */
internal fun htmlLines(html: String): List<String> {
    val cleaned = html
        .replace(Regex("<script[^>]*>.*?</script>", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL)), "")
        .replace(Regex("<style[^>]*>.*?</style>", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL)), "")
        .replace(Regex("<br\\s*/?>|</p\\s*>|</div\\s*>", RegexOption.IGNORE_CASE), "\n")
    return decodeEntities(cleaned.replace(Regex("<[^>]+>"), ""))
        .split('\n')
        .map { it.trim(' ', '\t', '\r', '\u00A0', '\u3000') }
        .filter { it.isNotEmpty() }
}

internal fun plainText(html: String): String =
    decodeEntities(html.replace(Regex("<[^>]+>"), "")).replace('\u00A0', ' ').trim(' ', '\t', '\r', '\n', '\u3000')

private fun absoluteUrl(url: String) = if (url.startsWith("//")) "https:$url" else url.replaceFirst("http://", "https://")

private fun decodeEntities(s: String): String = s
    .replace("&nbsp;", " ")
    .replace("&lt;", "<")
    .replace("&gt;", ">")
    .replace("&quot;", "\"")
    .replace("&#39;", "'")
    .replace(Regex("&#x([0-9a-fA-F]+);")) { m -> m.groupValues[1].toIntOrNull(16)?.let { String(Character.toChars(it)) } ?: m.value }
    .replace(Regex("&#(\\d+);")) { m -> m.groupValues[1].toIntOrNull()?.let { String(Character.toChars(it)) } ?: m.value }
    .replace("&amp;", "&")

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

    fun stateModifiedMillis(id: String): Long =
        runCatching { File(dir(id), "state.json").lastModified() }.getOrDefault(0L)

    fun chapter(id: String, number: Int): List<String>? = runCatching {
        val arr = JSONArray(File(dir(id), "ch_$number.json").readText())
        List(arr.length()) { arr.getString(it) }
    }.getOrNull()

    fun saveChapter(id: String, number: Int, paragraphs: List<String>) {
        writeAtomically(File(dir(id), "ch_$number.json"), JSONArray(paragraphs).toString())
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
)
