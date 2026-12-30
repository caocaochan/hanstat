package io.github.caocaochan.hanstat

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.HardwareRenderer
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.RenderNode
import android.hardware.HardwareBuffer
import android.media.ImageReader
import android.net.http.SslError
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.security.NetworkSecurityPolicy
import android.util.Log
import android.view.MotionEvent
import android.view.PixelCopy
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.core.graphics.createBitmap
import androidx.core.net.toUri
import androidx.webkit.ProfileStore
import androidx.webkit.UserAgentMetadata
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebStorageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import io.github.caocaochan.hanstat.jjwxc.JjwxcSession
import io.github.caocaochan.hanstat.readerbridge.ComicFrame
import io.github.caocaochan.hanstat.readerbridge.ComicRect
import io.github.caocaochan.hanstat.readerbridge.ComicShelf
import io.github.caocaochan.hanstat.readerbridge.ComicView
import io.github.caocaochan.hanstat.readerbridge.ComicWebEvent
import io.github.caocaochan.hanstat.readerbridge.ComicWebPlace
import io.github.caocaochan.hanstat.readerbridge.comicFrameAt
import io.github.caocaochan.hanstat.readerbridge.comicLanguage
import io.github.caocaochan.hanstat.readerbridge.comicViewOn
import io.github.caocaochan.hanstat.readerbridge.comicViewTowards
import io.github.caocaochan.hanstat.readerbridge.comicViewZoomed
import io.github.caocaochan.hanstat.readerbridge.comicWebAddress
import io.github.caocaochan.hanstat.readerbridge.comicWebAllowed
import io.github.caocaochan.hanstat.readerbridge.comicWebDesktopPage
import io.github.caocaochan.hanstat.readerbridge.comicWebHost
import io.github.caocaochan.hanstat.readerbridge.comicWebScript
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.coroutines.resume
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** Cookies and the like of comic sites, apart from JJWXC's sign-in. */
internal const val COMICS_PROFILE = "comics"

/** What a page's script talks to, see `web.js`. */
internal const val PAGE_PORT = "yeduPort"

/** Room for the way back in what Android keeps of the app. */
private const val SAVED_BYTES = 200_000

private const val OLD_WEBVIEW = "Update “Android System WebView” in the Play Store or your system’s updater to read on the web."

internal fun has(feature: String) = WebViewFeature.isFeatureSupported(feature)

/** The parts of the Comics tab. */
internal enum class ComicSection(val label: String) { Mine("My comics"), Bilibili("Bilibili"), Web("Web") }

/** What 夜读 does with a page of a site it knows, beside reading its pictures. */
internal class KnownSite(
    /** Runs in the pages of [origins] before their own scripts. */
    val script: String,
    val origins: Set<String>,
    /** The colour before there is a page. */
    val color: Int,
    /** Taps are only for the page: a form. */
    val form: Boolean = false,
) {
    /** What [script] says. */
    var onMessage: (String) -> Unit = {}

    /** A tap that is for no word; `true` when the page is not to have it. */
    var onTap: (x: Float, y: Float) -> Boolean = { _, _ -> false }

    /** A swipe over a page that does not move by itself. */
    var onSwipe: (right: Boolean) -> Unit = {}
}

/** *Web* in the Comics tab: the pages the user kept and visited (docs/comics-plan.md §7). */
@Stable
internal class ComicWebTab(private val context: Context, val shelf: () -> ComicShelf, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("comic_shelf", Context.MODE_PRIVATE)

    /** Chosen in the Comics tab. */
    var section by mutableStateOf(
        prefs.getString("section", null)?.let { name -> ComicSection.entries.firstOrNull { it.name == name } }
            ?: if (prefs.getBoolean("web", false)) ComicSection.Web else ComicSection.Mine,
    )
        private set
    var bookmarks by mutableStateOf(emptyList<ComicWebPlace>())
        private set
    var visited by mutableStateOf(emptyList<ComicWebPlace>())
        private set

    /** What was done, to say once. */
    var notice by mutableStateOf<String?>(null)

    /** The page that was left last, and how far down it was, in its own pixels. */
    var left: Pair<String, Float>? = null

    fun choose(to: ComicSection) {
        section = to
        prefs.edit().putString("section", to.name).apply()
    }

    fun reload() = change {}

    fun change(work: (ComicShelf) -> Unit) {
        scope.launch {
            withContext(Dispatchers.IO) {
                runCatching {
                    val shelf = shelf()
                    work(shelf)
                    shelf.webBookmarks() to shelf.webVisited()
                }
            }.onSuccess { (kept, seen) ->
                bookmarks = kept
                visited = seen
            }.onFailure { notice = bookError(it as? Exception ?: Exception(it)) }
        }
    }

    fun bookmark(url: String, title: String?) = change { it.webBookmark(url, title) }

    /** Signs the user out everywhere but JJWXC. Bookmarks stay. */
    fun clearAll() {
        left = null
        val own = has(WebViewFeature.MULTI_PROFILE)
        val profile = if (own) ProfileStore.getInstance().getOrCreateProfile(COMICS_PROFILE) else null
        val storage = profile?.webStorage ?: WebStorage.getInstance()
        if (own && has(WebViewFeature.DELETE_BROWSING_DATA)) {
            WebStorageCompat.deleteBrowsingData(storage) {}
        } else {
            storage.deleteAllData()
            (profile?.cookieManager ?: CookieManager.getInstance()).removeAllCookies {
                if (!own) JjwxcSession(context).restoreIntoWebView()
            }
        }
        change { it.webForget(null) }
        notice = "Web data cleared"
    }

    companion object {
        /** Why no website can be opened here. */
        fun missing(): String? = when {
            WebView.getCurrentWebViewPackage() == null -> "This device has no WebView, which shows websites in apps."
            !has(WebViewFeature.DOCUMENT_START_SCRIPT) || !has(WebViewFeature.WEB_MESSAGE_LISTENER) -> OLD_WEBVIEW
            else -> null
        }
    }
}

/** A website that is open: the browser, what it says, and the words on the screen. */
@Stable
internal class OpenWeb(
    private val activity: Activity,
    private val tab: ComicWebTab,
    private val ocr: ComicOcrStore,
    private val lookup: ComicLookup,
    private val scope: CoroutineScope,
    private val highlight: ComicHighlighter,
    first: BookLanguage,
    val site: KnownSite? = null,
    /** 夜读's colours for the pages of Bilibili Manga. */
    private val colors: String? = null,
) {
    private val shelf = tab.shelf()
    private val page = shelf.webPage()
    private val wake = Channel<Unit>(Channel.CONFLATED)

    var url by mutableStateOf("")
        private set
    var title by mutableStateOf("")
        private set
    var forward by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var progress by mutableFloatStateOf(0f)
        private set

    /** Why the page can't be shown. */
    var failed by mutableStateOf<String?>(null)
        private set
    var language by mutableStateOf(first)
        private set
    private var guessed = true

    /** The words in the pictures on the screen, in the page's pixels. */
    var pictures by mutableStateOf<ComicWords?>(null)
        private set

    /** The page's own text that is looked up. */
    var own by mutableStateOf<ComicWords?>(null)
        private set
    var words by mutableStateOf(true)
        private set
    var moving by mutableStateOf(false)
        private set
    var reading by mutableStateOf(false)
        private set
    var needsEngine by mutableStateOf(false)
        private set

    /** Something of 夜读 lies above the page: nothing is read. */
    var covered by mutableStateOf(false)

    /** Said once. */
    var notice by mutableStateOf<String?>(null)

    /** Screen pixels for one of the page's. */
    var scale by mutableFloatStateOf(activity.resources.displayMetrics.density)
        private set

    /** The browser stopped and has to be made anew. */
    var crashed by mutableStateOf(false)
        private set

    /** Counts up with everything that moves the page. */
    var moves = 0
        private set

    /** The address of a page that never came up; the one before is still there. */
    private var before: String? = null
    private var scrollTo: Float? = null
    private var closed = false

    val view = WebPageView(activity)

    val onSite: String get() = comicWebHost(url).orEmpty()

    /** Lookups and saved words belong to the site. */
    val source: String get() = "web:$onSite"

    init {
        setUp()
    }

    // ----- the browser

    @SuppressLint("SetJavaScriptEnabled")
    private fun setUp() {
        if (has(WebViewFeature.MULTI_PROFILE)) WebViewCompat.setProfile(view, COMICS_PROFILE)
        // Pages without a colour of their own are meant to be white.
        view.setBackgroundColor(site?.color ?: android.graphics.Color.WHITE)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            setGeolocationEnabled(false)
            // New windows open here.
            setSupportMultipleWindows(false)
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = true
            displayZoomControls = false
        }
        WebViewCompat.addWebMessageListener(view, PAGE_PORT, setOf("*")) { _, message, _, main, _ ->
            // Frames speak through the page around them.
            if (main) message.data?.let(::hear)
        }
        WebViewCompat.addDocumentStartJavaScript(view, comicWebScript(), setOf("*"))
        site?.let { WebViewCompat.addDocumentStartJavaScript(view, it.script, it.origins) }
        colors?.let { WebViewCompat.addDocumentStartJavaScript(view, it, BilibiliPages) }
        view.setDownloadListener { _, _, _, _, _ -> notice = "夜读 does not download files from websites" }
        view.webViewClient = client()
        view.webChromeClient = object : WebChromeClient() {
            override fun onReceivedTitle(view: WebView, title: String?) {
                this@OpenWeb.title = title.orEmpty()
            }

            override fun onProgressChanged(view: WebView, newProgress: Int) {
                progress = newProgress / 100f
            }

            override fun onPermissionRequest(request: PermissionRequest) = request.deny()

            override fun onGeolocationPermissionsShowPrompt(origin: String?, callback: GeolocationPermissions.Callback) =
                callback.invoke(origin, false, false)
        }
        view.onTap = ::tapped
        view.onSwipe = { right -> if (failed == null) site?.onSwipe?.invoke(right) }
        view.onLongTap = ::pressed
    }

    private fun client() = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val to = request.url.toString()
            if (!comicWebAllowed(to)) {
                if (request.hasGesture()) notice = "A link to another app was blocked"
                return true
            }
            if (!request.isForMainFrame) return false
            val safe = encrypted(to)
            asked = safe
            val other = visitor(safe)
            if (safe != to || other) view.loadUrl(safe)
            return safe != to || other
        }

        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
            before = null
            failed = null
            loading = true
            arrive(url)
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) {
            forward = view.canGoForward()
            // A site can change its address without another page.
            if (before == null && url != this@OpenWeb.url) arrive(url)
            val better = comicWebDesktopPage(url)
            if (better != null && better != url.substringBefore('?')) {
                visitor(better)
                view.evaluateJavascript("location.replace('$better')", null)
            }
        }

        override fun onPageFinished(view: WebView, url: String) {
            loading = false
            forward = view.canGoForward()
            if (failed != null) return
            scrollTo?.let { view.evaluateJavascript("window.scrollTo(0,$it)", null) }
            scrollTo = null
            view.evaluateJavascript("window.__yedu&&__yedu.again()", null)
            visit()
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (!request.isForMainFrame || failed != null) return
            fail(
                when (error.errorCode) {
                    ERROR_HOST_LOOKUP -> "There is no site at this address. Check the spelling and your connection."
                    ERROR_TIMEOUT -> "The site took too long to answer."
                    else -> if ("CLEARTEXT" in error.description) "This site has no encrypted address, and 夜读 opens no others."
                    else "The site did not answer."
                },
            )
        }

        // Going on is never offered.
        @SuppressLint("WebViewClientOnReceivedSslError")
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            handler.cancel()
            val main = error.url == view.url || error.url == asked || comicWebHost(error.url) == comicWebHost(asked)
            if (!main) return
            before = url.takeIf { view.url != null && it != error.url }
            url = error.url
            title = ""
            fail("This site’s security certificate is not valid, so someone else could be answering in its place. 夜读 did not open it.")
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            Log.w("YeduComics", "The browser stopped; crashed: ${detail.didCrash()}")
            crashed = true
            return true
        }
    }


    /** [pictures] has every word that is known. */
    private var sorted = false

    /** The address that was last asked for. */
    private var asked = ""

    /** Unencrypted addresses are tried encrypted: Android lets no others through. */
    private fun encrypted(to: String): String {
        comicWebDesktopPage(to)?.let { return it }
        if (!to.startsWith("http://")) return to
        val open = NetworkSecurityPolicy.getInstance().isCleartextTrafficPermitted(to.toUri().host.orEmpty())
        return if (open) to else "https://" + to.removePrefix("http://")
    }

    private val phone = WebSettings.getDefaultUserAgent(activity)
    private val phoneDetails =
        if (has(WebViewFeature.USER_AGENT_METADATA)) WebSettingsCompat.getUserAgentMetadata(view.settings) else null

    /** Says to be a computer where the page for phones is of no use. `true` when that changed. */
    private fun visitor(to: String): Boolean {
        val computer = comicWebDesktopPage(to) != null
        val name = if (computer) computerAgent(phone) else phone
        if (view.settings.userAgentString == name) return false
        view.settings.userAgentString = name
        phoneDetails?.let { WebSettingsCompat.setUserAgentMetadata(view.settings, if (computer) computerDetails(it) else it) }
        return true
    }

    fun run(script: String) {
        if (!closed && !crashed) view.evaluateJavascript(script, null)
    }

    /** Goes one page back or on. */
    private fun turn(by: Int) {
        val pages = view.copyBackForwardList()
        val to = pages.currentIndex + by
        if (to in 0 until pages.size) visitor(pages.getItemAtIndex(to).url)
        view.goBackOrForward(by)
    }

    private fun fail(why: String) {
        failed = why
        loading = false
        forget()
    }

    /** Nothing of the last page is there any more. */
    private fun forget() {
        moves++
        page.leave()
        pictures = null
        own = null
        moving = false
        lookup.close()
    }

    private fun arrive(to: String) {
        val site = comicWebHost(to)
        val moved = site != comicWebHost(url)
        url = to
        asked = to
        if (moved) title = ""
        forget()
        guessed = true
        scope.launch {
            val tag = withContext(Dispatchers.IO) { shelf.webLanguage(to) } ?: return@launch
            if (comicWebHost(url) == site) readAs(BookLanguage.fromTag(tag))
        }
    }

    private fun visit() {
        // 夜读 keeps its own history there.
        if (site != null) return
        val (at, name) = url to title
        if (comicWebAllowed(at)) tab.change { it.webVisit(at, name) }
    }

    fun open(to: String, scroll: Float? = null) {
        failed = null
        before = null
        loading = true
        scrollTo = scroll
        asked = encrypted(to)
        if (url.isEmpty()) url = asked
        visitor(asked)
        view.loadUrl(asked)
    }

    /** What was typed; `false` when it is no address and nothing to search for. */
    fun openTyped(typed: String): Boolean {
        open(comicWebAddress(typed) ?: return false)
        return true
    }

    fun reload() {
        val again = before != null || failed != null
        if (again) open(url) else view.reload()
    }

    /** `false` on the first page. */
    fun back(): Boolean {
        before?.let {
            before = null
            failed = null
            url = it
            asked = it
            title = view.title.orEmpty()
            view.evaluateJavascript("window.__yedu&&__yedu.again()", null)
            return true
        }
        if (!view.canGoBack()) return false
        turn(-1)
        return true
    }

    fun forward() = turn(1)

    fun clearSite() {
        val at = url
        clearSiteData(at) {
            page.clear()
            pictures = null
            view.reload()
        }
        tab.change { it.webForget(at) }
        notice = "Data of this site cleared"
    }

    fun save(): Bundle = Bundle().apply {
        putString("url", url)
        if (failed == null && has(WebViewFeature.SAVE_STATE)) WebViewCompat.saveState(view, this, SAVED_BYTES, true)
    }

    /** Goes on where [save] stopped. */
    fun restore(from: Bundle) {
        visitor(from.getString("url").orEmpty())
        val back = runCatching { view.restoreState(from) }.getOrNull()
        if (back == null || back.size == 0) from.getString("url")?.takeIf { it.isNotEmpty() }?.let { open(it) }
        else url = view.url ?: from.getString("url").orEmpty()
    }

    fun rest(on: Boolean) {
        if (closed || crashed) return
        if (on) {
            view.onPause()
            val profile = if (has(WebViewFeature.MULTI_PROFILE)) WebViewCompat.getProfile(view) else null
            (profile?.cookieManager ?: CookieManager.getInstance()).flush()
        } else {
            view.onResume()
        }
    }

    fun close() {
        if (closed) return
        if (site == null && failed == null && !crashed && url.isNotEmpty()) tab.left = url to view.scrollY / scale
        rest(on = true)
        closed = true
        page.leave()
        view.destroy()
        // The next page loads it again in 0.3 s.
        Thread { ocr.unload() }.start()
    }

    // ----- what the page says

    /** [json] is not to be trusted. */
    private fun hear(json: String) {
        if (closed || failed != null) return
        when (val said = page.message(json)) {
            is ComicWebEvent.Moved -> {
                moves++
                moving = true
                if (said.scrolled) {
                    lookup.close()
                    own = null
                }
            }
            is ComicWebEvent.Still -> {
                moving = false
                if (view.width > 0 && said.width > 0f) scale = view.width / said.width
                if (!said.same) {
                    moves++
                    pictures = null
                }
                if (!zoomed) {
                    near = null
                    if (!page.isFixed()) frames = null
                }
                wake.trySend(Unit)
            }
            is ComicWebEvent.Text -> {
                val found = ComicWords(said.text, said.text.bubbles())
                val bubble = found.bubbles.firstOrNull() ?: return
                if (guessed) comicLanguage(listOf(bubble.text))?.let { readAs(BookLanguage.fromTag(it)) }
                own = found
                open(OWN, 0, bubble.text, said.offset.toInt(), bubble.rect)
            }
            null -> site?.onMessage(json)
        }
    }

    // ----- the user's finger

    private fun hit(x: Float, y: Float): Boolean {
        val shown = pictures?.takeIf { !moving } ?: return false
        val spot = shown.text.at(x / scale, y / scale, REACH) ?: return false
        val bubble = shown.bubbles.getOrNull(spot.bubble.toInt()) ?: return false
        own = null
        open(PICTURES, spot.bubble.toInt(), bubble.text, spot.offset.toInt(), bubble.rect)
        return true
    }

    private fun open(from: Int, number: Int, text: String, offset: Int, rect: ComicRect) {
        val at = IntArray(2).also(view::getLocationInWindow)
        val place = onScreen(rect).translate(at[0].toFloat(), at[1].toFloat())
        lookup.open(from, number, text, offset, language, place, onSite)
    }

    fun onScreen(r: ComicRect) =
        androidx.compose.ui.geometry.Rect(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale)

    fun openFirst(number: Int) {
        val bubble = pictures?.bubbles?.getOrNull(number) ?: return
        own = null
        open(PICTURES, number, bubble.text, 0, bubble.rect)
    }

    private fun ask(x: Float, y: Float, tap: Boolean) =
        view.evaluateJavascript("window.__yedu&&__yedu.text(${x / scale},${y / scale},$tap)", null)

    /** `true` when the tap was for a word, and the page is not to have it. */
    private fun tapped(x: Float, y: Float): Boolean {
        if (site?.form == true || failed != null) return false
        // Bars come and go while the page still settles.
        if (moving) return site?.onTap(x, y) == true
        if (page.isComicPage(x / scale, y / scale) && hit(x, y)) return true
        if (lookup.state.visible) {
            lookup.close()
            own = null
            return true
        }
        if (site?.onTap(x, y) == true) return true
        ask(x, y, tap = true)
        return false
    }

    /** A long press also finds words where a tap follows a link. */
    private fun pressed(x: Float, y: Float): Boolean {
        if (moving || failed != null || site?.form == true) return false
        if (hit(x, y)) return true
        // Elsewhere it selects text, as in every browser.
        if (view.hitTestResult.type != WebView.HitTestResult.SRC_ANCHOR_TYPE) return false
        ask(x, y, tap = false)
        return true
    }

    // ----- zooming, in 夜读's own reader

    /** The panels on the screen, in the page's pixels, before anything was zoomed. */
    private var frames: List<ComicRect>? = null

    /** The pictures they are on. */
    private var framed = emptyList<String>()

    /** Zoomed in on a panel, until the next tap: where that goes back to. */
    private var near: ComicView? = null
    private var flight: Job? = null
    val zoomed: Boolean get() = view.zoom > ZOOMED
    val nearPanel: Boolean get() = near != null && zoomed

    private fun frame() = ComicFrame(view.width.toFloat(), view.height.toFloat(), view.width.toFloat(), view.height.toFloat())

    private fun place() = ComicView(view.zoom, -view.scrollX.toFloat(), -view.scrollY.toFloat())

    private suspend fun findFrames() {
        val at = moves
        if (site == null || site.form || frames != null || zoomed || moving || failed != null) return
        if (!closed(at) || zoomed) return
        val picture = takePicture() ?: return
        val found = withContext(Dispatchers.Default) { page.frames(picture.width.toUInt(), picture.height.toUInt(), picture.rgba()) }
        if (at == moves && !zoomed) {
            frames = found
            framed = page.shown()
        }
    }

    /** The panel a bubble is in, for a card. The site's own text has none. */
    fun cardPicture(from: Int, bubble: Int): CardPicture? {
        val text = pictures?.takeIf { from == PICTURES }?.bubbles?.getOrNull(bubble)?.rect ?: return null
        return CardPicture {
            val photo = pageAlone() ?: throw IOException("The page could not be photographed")
            withContext(Dispatchers.Default) { page.cardPicture(photo.width.toUInt(), photo.height.toUInt(), photo.rgba(), text) }
        }
    }

    /**
     * The page without the popup and the marks over it. The graphics chip draws
     * it once more: a page that draws itself is empty on a software canvas.
     */
    private suspend fun pageAlone(): Bitmap? {
        if (view.width == 0 || view.height == 0) return null
        val drawn = RenderNode("page").apply { setPosition(0, 0, view.width, view.height) }
        val canvas = drawn.beginRecording()
        canvas.translate(-view.scrollX.toFloat(), -view.scrollY.toFloat())
        view.draw(canvas)
        drawn.endRecording()
        val use = HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE or HardwareBuffer.USAGE_GPU_COLOR_OUTPUT
        val reader = ImageReader.newInstance(view.width, view.height, PixelFormat.RGBA_8888, 1, use)
        val renderer = HardwareRenderer()
        try {
            renderer.setSurface(reader.surface)
            renderer.setContentRoot(drawn)
            val arrived = CompletableDeferred<Unit>()
            reader.setOnImageAvailableListener({ arrived.complete(Unit) }, Handler(Looper.getMainLooper()))
            renderer.createRenderRequest().setWaitForPresent(true).syncAndDraw()
            withTimeoutOrNull(2000) { arrived.await() } ?: return null
            return reader.acquireLatestImage()?.use { image ->
                image.hardwareBuffer?.use { buffer ->
                    Bitmap.wrapHardwareBuffer(buffer, null)?.let { withContext(Dispatchers.Default) { it.copy(Bitmap.Config.ARGB_8888, false) } }
                }
            }
        } finally {
            renderer.destroy()
            drawn.discardDisplayList()
            reader.close()
            view.invalidate()
        }
    }

    /** Where the panel under a finger fills the screen; `null` when it is no larger there. */
    fun panelAt(x: Float, y: Float): ComicView? {
        if (moving || flight?.isActive == true) return null
        val from = place()
        val r = comicFrameAt(frames ?: return null, (x - from.x) / from.scale / scale, (y - from.y) / from.scale / scale) ?: return null
        val to = comicViewOn(ComicRect(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale), frame(), MOST)
        return to.takeIf { it.scale >= from.scale * GROWN }
    }

    fun approach(to: ComicView, animate: Boolean) {
        near = place()
        fly(to, animate)
    }

    /** Back to where the reader was before the panel. */
    fun withdraw(animate: Boolean) {
        val to = near ?: return
        near = null
        fly(to, animate)
    }

    /** Another page is about to come. */
    fun turned() {
        resetZoom(animate = false)
        frames = null
    }

    fun zoomAt(x: Float, y: Float, animate: Boolean) = fly(comicViewZoomed(place(), frame(), x, y, 2f), animate)

    /** The whole page again. */
    fun resetZoom(animate: Boolean) {
        near = null
        if (zoomed || flight?.isActive == true) fly(ComicView(1f, 0f, 0f), animate)
    }

    private fun fly(to: ComicView, animate: Boolean) {
        flight?.cancel()
        lookup.close()
        val from = place()
        var scale = from.scale
        val put = { at: ComicView ->
            view.zoomBy((at.scale / scale).coerceIn(0.01f, 100f))
            scale = at.scale
            view.scrollTo(-at.x.roundToInt(), -at.y.roundToInt())
        }
        flight = scope.launch {
            if (animate) animate(0f, 1f, animationSpec = tween(FLIGHT_MS, easing = FastOutSlowInEasing)) { way, _ -> put(comicViewTowards(from, to, way)) }
            // The browser follows a frame later, and only as far as it had room then.
            repeat(4) {
                put(to)
                withFrameNanos {}
                scale = view.zoom
            }
        }
    }

    // ----- reading

    /** As long as the page is on the screen. */
    suspend fun readScreens() {
        for (asked in wake) {
            try {
                while (readScreen()) { /* until nothing is left */ }
                reading = false
                findFrames()
            } finally {
                reading = false
            }
        }
    }

    /** `true` when there may be more to read. */
    private suspend fun readScreen(): Boolean {
        val (at, lang, from) = Triple(moves, language, url)
        if (moving || failed != null) return false
        var picture: Bitmap? = null
        if (page.asks()) {
            val new = pictures == null
            if (!(if (new) uncovered(at) else closed(at))) return false
            // A drag goes on after the finger.
            if (page.isFixed()) atRest() ?: return false
            val now = takePicture()
            if (now != null && at == moves) look(now)
            if (at != moves) return false
            // Marks may be on it.
            if (new) picture = now
        }
        val shot = withContext(Dispatchers.IO) { runCatching { page.unread(from, lang.dictCode) } }.getOrNull()
        if (at != moves) return false
        if (shot == null) {
            if (pictures == null || !sorted) show()
            return false
        }
        val engine = withContext(Dispatchers.IO) { runCatching { ocr.engine(lang.dictCode) } }.getOrElse {
            page.giveUp(shot)
            notice = "The text could not be read: ${bookError(it as? Exception ?: Exception(it))}"
            return true
        }
        needsEngine = engine == null
        if (engine == null) return false
        val by = scale
        if (picture == null) {
            if (!uncovered(at)) return false
            picture = takePicture()
            if (picture != null && at == moves && page.isDrawn()) look(picture)
            if (at != moves) return false
        }
        val screen = picture
        show()
        reading = true
        val result = withContext(Dispatchers.Default) {
            runCatching {
                checkNotNull(screen) { "The screen could not be read." }
                shot.parts().forEachIndexed { i, r ->
                    val x0 = (r.x0 * by).toInt().coerceIn(0, screen.width - 1)
                    val y0 = (r.y0 * by).toInt().coerceIn(0, screen.height - 1)
                    val x1 = (r.x1 * by).toInt().coerceIn(x0 + 1, screen.width)
                    val y1 = (r.y1 * by).toInt().coerceIn(y0 + 1, screen.height)
                    val part = Bitmap.createBitmap(screen, x0, y0, x1 - x0, y1 - y0)
                    page.read(shot, i.toUInt(), part.width.toUInt(), part.height.toUInt(), part.rgba(), lang.dictCode, engine)
                }
            }
        }
        sorted = false
        if (lang != language) {
            // Not in the language that was asked for in the meantime.
            page.clear()
            return true
        }
        result.onSuccess { withContext(Dispatchers.IO) { page.keep(shot, from, lang.dictCode) } }.onFailure {
            Log.w("YeduComics", "Text of a website", it)
            page.giveUp(shot)
            notice = "The text could not be read: ${bookError(it as? Exception ?: Exception(it))}"
        }
        return at == moves
    }

    private suspend fun look(picture: Bitmap) {
        val new = withContext(Dispatchers.Default) { page.look(picture.width.toUInt(), picture.height.toUInt(), picture.rgba()) }
        if (new) {
            sorted = false
            // Zoomed and back, a page that fills the screen is still the same.
            if (!page.isFixed() || page.shown() != framed) frames = null
        }
    }

    /** Not while a word is open: the picture would show it. */
    private suspend fun closed(at: Int): Boolean {
        if (lookup.state.visible || lookup.card != null || covered) {
            if (!sorted) show()
            snapshotFlow { !lookup.state.visible && lookup.card == null && !covered }.first { it }
            delay(300)
        }
        return at == moves
    }

    /** Marks would be read, too. */
    private suspend fun uncovered(at: Int): Boolean {
        if (!closed(at)) return false
        pictures = null
        repeat(2) { withFrameNanos {} }
        return at == moves
    }

    /** Waits until a page that draws itself has stopped, for a drag goes on after the finger. */
    private suspend fun atRest(): Bitmap? {
        val at = moves
        var last = takePicture(SMALL) ?: return null
        repeat(25) {
            delay(80)
            if (at != moves) return null
            val next = takePicture(SMALL) ?: return null
            if (last.looksLike(next)) return next
            last = next
        }
        return last
    }

    private suspend fun takePicture(part: Int = 1): Bitmap? {
        if (view.width == 0 || view.height == 0) return null
        val at = IntArray(2).also(view::getLocationInWindow)
        val picture = createBitmap((view.width / part).coerceAtLeast(1), (view.height / part).coerceAtLeast(1))
        val from = Rect(at[0], at[1], at[0] + view.width, at[1] + view.height)
        val done = suspendCancellableCoroutine { waiting ->
            runCatching {
                PixelCopy.request(activity.window, from, picture, { waiting.resume(it) }, Handler(Looper.getMainLooper()))
            }.onFailure { waiting.resume(PixelCopy.ERROR_UNKNOWN) }
        }
        return picture.takeIf { done == PixelCopy.SUCCESS }
    }

    /** The words that are known on the screen, then their marks. */
    private suspend fun show() {
        val at = moves
        val lang = language
        val found = withContext(Dispatchers.Default) {
            runCatching { page.text(lang.dictCode)?.let { ComicWords(it, it.bubbles()) } }.getOrNull()
        }
        if (at != moves || found == null) return
        if (guessed) comicLanguage(found.bubbles.map { it.text })?.let {
            readAs(BookLanguage.fromTag(it))
            if (lang != language) return
        }
        pictures = found
        sorted = true
        mark(found)
    }

    private suspend fun mark(found: ComicWords) {
        val marks = if (words) highlight.marks(found, language) else emptyList()
        if (pictures === found) pictures = ComicWords(found.text, found.bubbles, marks)
    }

    /** Known words changed, or marks were turned on or off. */
    suspend fun markAgain(on: Boolean) {
        words = on
        pictures?.let { mark(it) }
    }

    /** The user's choice, which stays with the site. */
    fun choose(to: BookLanguage) {
        val at = url
        readAs(to)
        tab.change { it.webSetLanguage(at, to.dictCode) }
    }

    private fun readAs(to: BookLanguage) {
        guessed = false
        if (to.dictCode == language.dictCode) return
        language = to
        lookup.close()
        engineReady()
    }

    /** The engine was downloaded, or another language is read. */
    fun engineReady() {
        needsEngine = false
        page.clear()
        pictures = null
        wake.trySend(Unit)
    }

    companion object {
        /** Where a looked-up word is, in place of a comic's page number. */
        const val PICTURES = 0
        const val OWN = 1

        /** A finger may miss a letter by this much, in the page's pixels. */
        private const val REACH = 8f
        private const val ZOOMED = 1.01f

        /** The browser goes no further. */
        private const val MOST = 5f
    }
}

/** The name a browser on a computer goes by. */
internal fun computerAgent(phone: String) =
    phone.replaceFirst(Regex("\\([^)]*\\)"), "(X11; Linux x86_64)").replace(Regex("Version/\\S+ |Mobile "), "")

internal fun computerDetails(phone: UserAgentMetadata): UserAgentMetadata =
    UserAgentMetadata.Builder(phone).setMobile(false).setPlatform("Linux").setModel("").build()

/** Signs the user out of a site and forgets what it stored. */
internal fun clearSiteData(at: String, done: () -> Unit) {
    val profile = if (has(WebViewFeature.MULTI_PROFILE)) ProfileStore.getInstance().getOrCreateProfile(COMICS_PROFILE) else null
    val storage = profile?.webStorage ?: WebStorage.getInstance()
    if (has(WebViewFeature.DELETE_BROWSING_DATA)) {
        WebStorageCompat.deleteBrowsingDataForSite(storage, comicWebHost(at).orEmpty()) { done() }
        return
    }
    at.toUri().let { storage.deleteOrigin("${it.scheme}://${it.authority}") }
    val cookies = profile?.cookieManager ?: CookieManager.getInstance()
    val names = cookies.getCookie(at).orEmpty().split(';').map { it.substringBefore('=').trim() }.filter { it.isNotEmpty() }
    // A cookie can belong to the host or to any domain above it.
    val host = at.toUri().host.orEmpty()
    val domains = generateSequence(host) { it.substringAfter('.', "").takeIf { up -> '.' in up } }
    for (name in names) {
        cookies.setCookie(at, "$name=; Max-Age=0; Path=/")
        for (domain in domains) cookies.setCookie(at, "$name=; Max-Age=0; Path=/; Domain=$domain")
    }
    done()
}

/** Enough to see whether a page has moved. */
private const val SMALL = 6

private fun Bitmap.rgba(): ByteArray = ByteBuffer.allocate(width * height * 4).also(::copyPixelsToBuffer).array()

/** All but one pixel in 200 are the same. */
private fun Bitmap.looksLike(other: Bitmap): Boolean {
    if (width != other.width || height != other.height) return false
    val (a, b) = listOf(this, other).map { p -> IntArray(width * height).also { p.getPixels(it, 0, width, 0, 0, width, height) } }
    val far = { x: Int, y: Int, shift: Int -> abs((x shr shift and 255) - (y shr shift and 255)) > 16 }
    val changed = a.indices.count { far(a[it], b[it], 0) || far(a[it], b[it], 8) || far(a[it], b[it], 16) }
    return changed * 200 < a.size
}

/** A browser that asks first whether a tap is for a word. */
@SuppressLint("ViewConstructor", "ClickableViewAccessibility")
internal class WebPageView(context: Context) : WebView(context) {
    init {
        // With WRAP_CONTENT, a page's `100vh` would be nothing.
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    }

    var onTap: (Float, Float) -> Boolean = { _, _ -> false }
    var onLongTap: (Float, Float) -> Boolean = { _, _ -> false }
    var onSwipe: (right: Boolean) -> Unit = {}
    private val slop = ViewConfiguration.get(context).scaledTouchSlop

    /** How much larger than the whole page. */
    val zoom: Float get() = if (width == 0) 1f else (computeHorizontalScrollRange() / width.toFloat()).coerceAtLeast(1f)
    private var x0 = 0f
    private var y0 = 0f

    /** One finger that has not moved. */
    private var still = false

    /** One finger only. */
    private var single = false

    /** The rest of this touch is not for the page. */
    private var taken = false
    private val held = Runnable {
        if (still && onLongTap(x0, y0)) take()
    }

    private fun take() {
        taken = true
        still = false
        val now = android.os.SystemClock.uptimeMillis()
        val end = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, x0, y0, 0)
        super.onTouchEvent(end)
        end.recycle()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                x0 = event.x
                y0 = event.y
                still = true
                single = true
                taken = false
                // Before the browser's own, which would select text.
                postDelayed(held, ViewConfiguration.getLongPressTimeout() - 60L)
            }
            MotionEvent.ACTION_MOVE -> if (hypot(event.x - x0, event.y - y0) > slop) still = false
            MotionEvent.ACTION_UP -> {
                removeCallbacks(held)
                if (still && !taken && onTap(x0, y0)) take()
                val (dx, dy) = event.x - x0 to event.y - y0
                val free = !canScrollHorizontally(1) && !canScrollHorizontally(-1)
                if (single && !still && !taken && free && abs(dx) > width * 0.12f && abs(dx) > 2 * abs(dy)) onSwipe(dx < 0f)
            }
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> {
                still = false
                single = false
            }
        }
        if (!still) removeCallbacks(held)
        return taken || super.onTouchEvent(event)
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(held)
        super.onDetachedFromWindow()
    }
}
