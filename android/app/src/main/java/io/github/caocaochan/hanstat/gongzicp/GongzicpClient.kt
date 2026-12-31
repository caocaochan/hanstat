package io.github.caocaochan.hanstat.gongzicp

import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Context
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.util.Base64
import android.util.Log
import android.webkit.CookieManager
import android.webkit.JsResult
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import io.github.caocaochan.hanstat.jjwxc.evaluate
import io.github.caocaochan.hanstat.readerbridge.gongzicpAuthProbeScript
import io.github.caocaochan.hanstat.readerbridge.gongzicpCaptchaProbeScript
import io.github.caocaochan.hanstat.readerbridge.gongzicpParseChapterInfo
import io.github.caocaochan.hanstat.readerbridge.gongzicpParseChapterList
import io.github.caocaochan.hanstat.readerbridge.gongzicpParseNovelId
import io.github.caocaochan.hanstat.readerbridge.gongzicpParseNovelInfo
import io.github.caocaochan.hanstat.readerbridge.gongzicpPollApiFetchScript
import io.github.caocaochan.hanstat.readerbridge.gongzicpStartApiFetchScript
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

internal const val GongzicpLoginUrl = "https://m.gongzicp.com/login/signIn"
internal const val GongzicpHomeUrl = "https://www.gongzicp.com/"
internal const val GongzicpAuthBasic = "Basic 6ZmI5aSn5a6dOmNwMTIzNDU2"
private const val Tag = "Gongzicp"
private const val DesktopUserAgent =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

private const val GongzicpXhrHookJs = """
(() => {
  try {
    if (location.host && location.host.endsWith('gongzicp.com') && !window.__yeduCpXhrHooked) {
      window.__yeduCpXhrHooked = true;
      const origOpen = XMLHttpRequest.prototype.open;
      const origSend = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.open = function(method, url) {
        this.__yeduUrl = String(url || '');
        return origOpen.apply(this, arguments);
      };
      XMLHttpRequest.prototype.send = function() {
        const u = this.__yeduUrl || '';
        if (u.includes('/novel/readCheck') || u.includes('/novel/chapterGetInfo')) {
          this.addEventListener('load', function() {
            try {
              const txt = this.responseText || '';
              if (u.includes('/novel/readCheck')) {
                const j = JSON.parse(txt);
                if (j && j.code === 200) {
                  sessionStorage.setItem('__yedu_cp_check_ok', String(Date.now()));
                }
              } else if (u.includes('/novel/chapterGetInfo')) {
                const j = JSON.parse(txt);
                const content = j && j.data && j.data.chapterInfo && j.data.chapterInfo.content;
                if (j && j.code === 200 && typeof content === 'string' && content.length > 40) {
                  sessionStorage.setItem('__yedu_cp_last_url', u);
                  sessionStorage.setItem('__yedu_cp_last_ch', txt);
                }
              }
            } catch (e) {}
          });
        }
        return origSend.apply(this, arguments);
      };
    }
  } catch (e) {}
})();
"""

internal data class GongzicpChapterInfo(
    val cid: Long,
    val order: Int,
    val ordinal: Int,
    val name: String,
    val volume: String,
    val words: Int,
    val vip: Boolean,
    val owned: Boolean,
    val available: Boolean,
    val appOnly: Boolean,
    val price: Int,
)

internal data class GongzicpNovel(
    val id: String,
    val title: String,
    val author: String,
    val coverUrl: String?,
    val tagline: String,
    val intro: List<String>,
    val tags: List<String>,
    val status: String,
    val pageViewStatus: Boolean,
    val chapters: List<GongzicpChapterInfo>,
)

internal sealed interface GongzicpFetch {
    data class Ok(val paragraphs: List<String>, val note: List<String> = emptyList()) : GongzicpFetch
    data object Unbought : GongzicpFetch
    data object NeedSignIn : GongzicpFetch
    data class CaptchaRequired(val check: Int) : GongzicpFetch
    data class Failed(val reason: String) : GongzicpFetch
}

internal fun parseGongzicpNovelId(input: String): String? = gongzicpParseNovelId(input)

internal class GongzicpClient(private val context: Context, val session: GongzicpSession) {
    val userAgent: String by lazy { WebSettings.getDefaultUserAgent(context) }

    fun fetchNovel(id: String): GongzicpNovel {
        val referer = "https://www.gongzicp.com/novel-$id.html"
        val infoJson = fetchJson("https://www.gongzicp.com/webapi/novel/novelInfo?id=$id", referer)
        val meta = try {
            gongzicpParseNovelInfo(id, infoJson)
        } catch (e: Exception) {
            throw IllegalStateException(e.message ?: "Gongzicp has no novel $id.", e)
        }
        val listJson = fetchJson("https://www.gongzicp.com/webapi/novel/chapterGetList?nid=${meta.id}", referer)
        val chapters = try {
            gongzicpParseChapterList(listJson, meta.pageViewStatus)
        } catch (e: Exception) {
            throw IllegalStateException(e.message ?: "Couldn’t load chapters for 《${meta.title}》.", e)
        }
        return GongzicpNovel(
            id = meta.id,
            title = meta.title,
            author = meta.author,
            coverUrl = meta.coverUrl,
            tagline = meta.tagline,
            intro = meta.intro,
            tags = meta.tags,
            status = meta.status,
            pageViewStatus = meta.pageViewStatus,
            chapters = chapters.map { c ->
                GongzicpChapterInfo(
                    cid = c.cid.toLong(),
                    order = c.order.toInt(),
                    ordinal = c.ordinal.toInt(),
                    name = c.name,
                    volume = c.volume,
                    words = c.words.toInt(),
                    vip = c.vip,
                    owned = c.owned,
                    available = c.available,
                    appOnly = c.appOnly,
                    price = c.price.toInt(),
                )
            },
        )
    }

    fun fetchCover(url: String): ByteArray? = runCatching {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", DesktopUserAgent)
            setRequestProperty("Referer", GongzicpHomeUrl)
        }
        try {
            if (conn.responseCode !in 200..299) return null
            conn.inputStream.use { it.readBytes() }.takeIf { it.size > 1024 }
        } finally {
            conn.disconnect()
        }
    }.getOrNull()

    /**
     * Load `https://www.gongzicp.com/` in [web], inject saved `refresh_token` / `token` if missing,
     * and wait briefly for Gongzicp's SPA to mint a fresh `sessionStorage.token` if expired.
     */
    suspend fun hydrateWebViewSession(web: WebView): SavedGongzicpSession {
        val saved = withContext(Dispatchers.IO) {
            session.restoreCookiesIntoWebView()
            session.saved() ?: SavedGongzicpSession()
        }
        withContext(Dispatchers.Main) { web.loadUrl(GongzicpHomeUrl) }
        if (!waitForGongzicpOrigin(web, 15_000L)) return saved

        val state0 = probeAuth(web)
        var injectedRefresh = false
        if (state0?.refreshToken.isNullOrEmpty() && saved.refreshToken.isNotEmpty()) {
            web.evaluate("(() => { localStorage.setItem('refresh_token', ${JSONObject.quote(saved.refreshToken)}); return true; })()")
            injectedRefresh = true
        }
        if (state0?.token.isNullOrEmpty() && saved.token.isNotEmpty()) {
            web.evaluate("(() => { sessionStorage.setItem('token', ${JSONObject.quote(saved.token)}); return true; })()")
        }
        if (injectedRefresh) {
            withContext(Dispatchers.Main) { web.loadUrl(GongzicpHomeUrl) }
            waitForGongzicpOrigin(web, 15_000L)
        }
        val waitUntil = System.nanoTime() + 6_000_000_000L
        while (System.nanoTime() < waitUntil) {
            val st = probeAuth(web)
            if (st != null && (st.token.isNotEmpty() || st.refreshToken.isEmpty())) break
            delay(250)
        }
        val finalState = probeAuth(web)
        val mergedCookies = LinkedHashMap(saved.cookies)
        mergedCookies.putAll(session.webCookies())
        return SavedGongzicpSession(
            token = finalState?.token?.ifEmpty { saved.token } ?: saved.token,
            refreshToken = finalState?.refreshToken?.ifEmpty { saved.refreshToken } ?: saved.refreshToken,
            cookies = mergedCookies,
            nickname = saved.nickname,
        )
    }

    suspend fun fetchChapterViaWebView(web: WebView, reqId: Long, cid: Long): GongzicpFetch {
        val path = "/webapi/novel/chapterGetInfo?cid=$cid&server=0"
        val startJs = gongzicpStartApiFetchScript(reqId.toULong(), path)
        web.evaluate(startJs) ?: return GongzicpFetch.Failed("WebView did not accept chapter request")
        val deadline = System.nanoTime() + 25_000_000_000L
        while (System.nanoTime() < deadline) {
            delay(120)
            val raw = web.evaluate(PollApiFetchScript) ?: continue
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: continue
            if (obj.optLong("id") != reqId || !obj.optBoolean("done")) continue
            val err = obj.optString("error")
            if (err.isNotEmpty()) return GongzicpFetch.Failed(err)
            val status = obj.optInt("status")
            if (status !in 200..299) return GongzicpFetch.Failed("Gongzicp HTTP $status")
            return parseChapterPayload(obj.optString("body"))
        }
        return GongzicpFetch.Failed("timed out")
    }

    fun parseChapterPayload(body: String): GongzicpFetch {
        val parsed = gongzicpParseChapterInfo(body)
        return when (parsed.kind) {
            "ok" -> GongzicpFetch.Ok(parsed.lines, parsed.note)
            "unbought" -> GongzicpFetch.Unbought
            "need_sign_in" -> GongzicpFetch.NeedSignIn
            "captcha" -> GongzicpFetch.CaptchaRequired(parsed.check.toInt())
            else -> GongzicpFetch.Failed(parsed.error.ifEmpty { "Unknown chapter error" })
        }
    }

    private fun fetchJson(url: String, referer: String): String {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 25_000
            setRequestProperty("User-Agent", userAgent)
            setRequestProperty("Accept", "application/json, text/plain, */*")
            setRequestProperty("Client", "pc")
            setRequestProperty("Lang", "cn")
            setRequestProperty("Authorization", GongzicpAuthBasic)
            setRequestProperty("Referer", referer)
            val tok = session.currentToken()
            if (tok.isNotEmpty()) {
                setRequestProperty("Token", tok)
                setRequestProperty("token", tok)
            }
            session.cookieHeader(url).takeIf { it.isNotEmpty() }?.let { setRequestProperty("Cookie", it) }
        }
        try {
            val code = conn.responseCode
            if (code !in 200..299) error("Gongzicp answered HTTP $code")
            return conn.inputStream.use { it.readBytes() }.toString(Charsets.UTF_8)
        } finally {
            conn.disconnect()
        }
    }
}

internal data class AuthProbeState(
    val host: String,
    val path: String,
    val ready: String,
    val token: String,
    val refreshToken: String,
)

internal suspend fun probeAuth(web: WebView): AuthProbeState? {
    val raw = web.evaluate(AuthProbeScript) ?: return null
    val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return null
    return AuthProbeState(
        host = obj.optString("host"),
        path = obj.optString("path"),
        ready = obj.optString("ready"),
        token = obj.optString("token"),
        refreshToken = obj.optString("refreshToken"),
    )
}

internal suspend fun waitForGongzicpOrigin(web: WebView, timeoutMs: Long): Boolean {
    val deadline = System.nanoTime() + timeoutMs * 1_000_000L
    while (System.nanoTime() < deadline) {
        val st = probeAuth(web)
        if (st != null && st.host.endsWith("gongzicp.com") && (st.ready == "interactive" || st.ready == "complete")) {
            return true
        }
        delay(150)
    }
    return false
}

internal data class CaptchaProbeState(
    val checkOk: Boolean,
    val lastUrl: String,
    val lastCh: String,
)

internal suspend fun probeCaptcha(web: WebView): CaptchaProbeState? {
    val raw = web.evaluate(CaptchaProbeScript) ?: return null
    val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return null
    return CaptchaProbeState(
        checkOk = obj.optBoolean("checkOk"),
        lastUrl = obj.optString("lastUrl"),
        lastCh = obj.optString("lastCh"),
    )
}

internal fun isAllowedGongzicpHost(host: String): Boolean =
    host == "gongzicp.com" ||
        host.endsWith(".gongzicp.com") ||
        host == "weixin.qq.com" ||
        host.endsWith(".weixin.qq.com") ||
        host == "wx.qq.com" ||
        host.endsWith(".wx.qq.com") ||
        host == "graph.qq.com" ||
        host.endsWith(".ptlogin2.qq.com") ||
        host == "api.weibo.com"

@SuppressLint("SetJavaScriptEnabled")
internal fun createGongzicpWebView(context: Context, onAlert: (String) -> Unit): WebView = WebView(context).apply {
    settings.javaScriptEnabled = true
    settings.domStorageEnabled = true
    settings.allowFileAccess = false
    settings.allowContentAccess = false
    settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
    settings.blockNetworkImage = false
    settings.useWideViewPort = true
    settings.loadWithOverviewMode = true
    CookieManager.getInstance().setAcceptCookie(true)
    CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
    webViewClient = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url
            val host = url.host.orEmpty()
            if (!isAllowedGongzicpHost(host)) return true
            if (url.scheme == "http") {
                view.loadUrl(url.buildUpon().scheme("https").build().toString())
                return true
            }
            return false
        }

        override fun onPageStarted(view: WebView, url: String?, favicon: android.graphics.Bitmap?) {
            if (url?.contains("gongzicp.com") == true) {
                view.evaluateJavascript(GongzicpXhrHookJs, null)
            }
        }

        override fun onPageCommitVisible(view: WebView, url: String?) {
            if (url?.contains("gongzicp.com") == true) {
                view.evaluateJavascript(GongzicpXhrHookJs, null)
            }
        }

        override fun onPageFinished(view: WebView, url: String?) {
            if (url?.contains("gongzicp.com") == true) {
                view.evaluateJavascript(GongzicpXhrHookJs, null)
            }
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

/**
 * Extracts the WeChat `qrconnect` QR image currently displayed in [web] and saves it to the
 * device's Pictures folder so a single-device user can scan it from WeChat's album.
 */
internal suspend fun saveWechatQrImage(context: Context, web: WebView): Result<String> = runCatching {
    val js = """
        (() => {
          const img = document.querySelector('img.qrcode, img[src*="qrcode"], .wrp_code img, canvas');
          if (!img) return '';
          if (img.tagName === 'CANVAS') return img.toDataURL('image/png');
          const c = document.createElement('canvas');
          const w = img.naturalWidth || img.width || 300;
          const h = img.naturalHeight || img.height || 300;
          c.width = w; c.height = h;
          const ctx = c.getContext('2d');
          ctx.fillStyle = '#ffffff';
          ctx.fillRect(0, 0, w, h);
          ctx.drawImage(img, 0, 0, w, h);
          return c.toDataURL('image/png');
        })()
    """.trimIndent()
    val raw = web.evaluate(js)?.let { runCatching { JSONObject("{\"v\":$it}").getString("v") }.getOrNull() }.orEmpty()
    val prefix = "data:image/png;base64,"
    if (!raw.startsWith(prefix)) error("No QR code image is visible on this page yet.")
    val png = Base64.decode(raw.removePrefix(prefix), Base64.DEFAULT)
    withContext(Dispatchers.IO) {
        val name = "gongzicp-wechat-qr-${System.currentTimeMillis()}.png"
        val values = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, name)
            put(MediaStore.Images.Media.MIME_TYPE, "image/png")
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                put(MediaStore.Images.Media.RELATIVE_PATH, "${Environment.DIRECTORY_PICTURES}/Yedu")
            }
        }
        val uri = context.contentResolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)
            ?: error("Could not save image to Pictures.")
        context.contentResolver.openOutputStream(uri)?.use { it.write(png) }
            ?: error("Could not write QR image.")
        "Saved QR to Pictures/Yedu — open WeChat → Scan → Album."
    }
}

private val AuthProbeScript: String by lazy { gongzicpAuthProbeScript() }
private val CaptchaProbeScript: String by lazy { gongzicpCaptchaProbeScript() }
private val PollApiFetchScript: String by lazy { gongzicpPollApiFetchScript() }

internal data class GongzicpBookState(
    val novelId: String,
    val title: String,
    val author: String,
    val bookId: String,
    val chapters: List<Long>,
    val spine: List<String>,
    val notes: Boolean = true,
    val blankLines: Boolean = true,
)

internal class GongzicpNovelStore(context: Context) {
    private val root = File(context.filesDir, "gongzicp/novels")
    private val prefs = context.applicationContext.getSharedPreferences("gongzicp_prefs", Context.MODE_PRIVATE)

    fun dir(id: String) = File(root, id)

    fun lastIncludeNotes(): Boolean = prefs.getBoolean("last_include_notes", true)

    fun saveLastIncludeNotes(include: Boolean) {
        prefs.edit().putBoolean("last_include_notes", include).apply()
    }

    fun lastBlankLines(): Boolean = prefs.getBoolean("last_blank_lines", true)

    fun saveLastBlankLines(keep: Boolean) {
        prefs.edit().putBoolean("last_blank_lines", keep).apply()
    }

    fun stateModifiedMillis(id: String): Long =
        runCatching { File(dir(id), "state.json").lastModified() }.getOrDefault(0L)

    fun chapter(id: String, cid: Long): List<String>? = runCatching {
        val text = File(dir(id), "ch_$cid.json").readText()
        val arr = JSONObject(text).getJSONArray("lines")
        List(arr.length()) { arr.getString(it) }
    }.getOrNull()

    fun saveChapter(id: String, cid: Long, paragraphs: List<String>) {
        writeAtomically(File(dir(id), "ch_$cid.json"), JSONObject().put("lines", JSONArray(paragraphs)).toString())
    }

    fun note(id: String, cid: Long): List<String>? = runCatching {
        val arr = JSONArray(File(dir(id), "note_$cid.json").readText())
        List(arr.length()) { arr.getString(it) }
    }.getOrNull()

    fun saveNote(id: String, cid: Long, note: List<String>) {
        writeAtomically(File(dir(id), "note_$cid.json"), JSONArray(note).toString())
    }

    fun cover(id: String): ByteArray? = File(dir(id), "cover.bin").takeIf { it.isFile }?.readBytes()

    fun saveCover(id: String, bytes: ByteArray) =
        File(dir(id), "cover.bin").also { it.parentFile?.mkdirs() }.writeBytes(bytes)

    fun state(id: String): GongzicpBookState? = runCatching {
        val json = JSONObject(File(dir(id), "state.json").readText())
        val chapters = json.getJSONArray("chapters")
        val spine = json.getJSONArray("spine")
        GongzicpBookState(
            novelId = id,
            title = json.getString("title"),
            author = json.optString("author"),
            bookId = json.getString("bookId"),
            chapters = List(chapters.length()) { chapters.getLong(it) },
            spine = List(spine.length()) { spine.getString(it) },
            notes = json.optBoolean("notes", true),
            blankLines = json.optBoolean("blank_lines", true),
        )
    }.getOrNull()

    fun saveState(state: GongzicpBookState) {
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

    fun allStates(): List<GongzicpBookState> =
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
