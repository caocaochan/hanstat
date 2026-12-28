package io.github.caocaochan.hanstat

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import android.view.View
import android.view.ViewGroup
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.toArgb
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import io.github.caocaochan.hanstat.readerbridge.BiliChapters
import io.github.caocaochan.hanstat.readerbridge.BiliGoing
import io.github.caocaochan.hanstat.readerbridge.BiliOrder
import io.github.caocaochan.hanstat.readerbridge.BiliPress
import io.github.caocaochan.hanstat.readerbridge.BiliRead
import io.github.caocaochan.hanstat.readerbridge.BiliScreen
import io.github.caocaochan.hanstat.readerbridge.BiliTheme
import io.github.caocaochan.hanstat.readerbridge.BiliView
import io.github.caocaochan.hanstat.readerbridge.biliIsChapter
import io.github.caocaochan.hanstat.readerbridge.biliPictureUrl
import io.github.caocaochan.hanstat.readerbridge.biliScript
import java.io.File
import java.io.Serializable
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

internal const val BILIBILI = "https://manga.bilibili.com/"

/** The pages `site.js` runs in. */
internal val BilibiliPages = setOf("https://manga.bilibili.com", "https://passport.bilibili.com")

/** A pressed chapter that has not opened by then never will. */
private const val OPENS_MS = 12_000L

/** The page out of sight is kept this long after it was needed. */
private const val KEPT_MS = 5 * 60_000L

/** A chapter to read and where to begin. */
internal data class BiliPage(val url: String, val title: String, val page: Int = 1, val part: Float = 0f) : Serializable

/** What lies over the Comics tab: a comic, a chapter of it, the sign-in form. */
internal data class BiliOpen(
    val comic: String? = null, val chapter: BiliPage? = null, val signIn: Boolean = false,
) : Serializable {
    val nothing: Boolean get() = comic == null && chapter == null && !signIn
}

private fun hex(color: androidx.compose.ui.graphics.Color) = "#%06x".format(color.toArgb() and 0xFFFFFF)

internal fun YeduPalette.forBilibili(): BiliTheme {
    val yedu = family == ThemeFamily.Yedu
    return BiliTheme(
        dark = dark, desk = hex(crust), page = hex(if (yedu) mantle else base), bar = hex(if (yedu) base else mantle),
        surface = hex(surface), text = hex(text), subtle = hex(lerp(text, muted, 0.4f)), muted = hex(muted),
        border = hex(border), accent = hex(accent), onAccent = hex(onAccent),
    )
}

/**
 * Bilibili Manga in 夜读's own screens (docs/comics-plan.md §8): what is looked at, and the page out of sight that brings it.
 * What the site's pages mean is known only to `hanstat_comics::bilibili`.
 */
@Stable
internal class BiliTab(private val context: Context, private val web: ComicWebTab, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("comic_shelf", Context.MODE_PRIVATE)
    private val browse by lazy { web.shelf().biliBrowse() }

    /** The user has read what this is. */
    var noted by mutableStateOf(prefs.getBoolean("bilibili_noted", false))
        private set
    var view by mutableStateOf<BiliView?>(null)
        private set
    var going by mutableStateOf(emptyList<BiliGoing>())
        private set

    /** The chapters of the comic in [view]. */
    var chapters by mutableStateOf<BiliChapters?>(null)
        private set

    /** The chapter that is being opened, by its place. */
    var awaiting by mutableStateOf<Int?>(null)
        private set
    private var awaitedSince = 0L

    /** A chapter is ready to be read; whoever shows it takes it from here. */
    var opened by mutableStateOf<BiliPage?>(null)

    /** The country of *Popular*. */
    var popular by mutableIntStateOf(0)
    var newestFirst by mutableStateOf(false)
    var finder by mutableStateOf<WebView?>(null)
        private set

    /** Open the right chapter as soon as they are known. */
    private var readNow = false
    private var watching: Job? = null
    private var resting: Job? = null
    private val scrolled = mutableMapOf<BiliScreen, LazyGridState>()

    fun accept() {
        noted = true
        prefs.edit().putBoolean("bilibili_noted", true).apply()
        enter()
    }

    /** Where a screen was scrolled to. */
    fun gridOf(screen: BiliScreen) = scrolled.getOrPut(screen) { LazyGridState() }

    // ----- browsing

    private fun look() {
        view = browse.view()
    }

    /** The section, or a comic, comes into view. */
    fun enter() {
        resting?.cancel()
        if (!noted) return
        order(browse.enter())
        look()
        reload()
    }

    /** The page out of sight closes when nobody needs it for a while. */
    fun leave() {
        resting?.cancel()
        resting = scope.launch {
            delay(KEPT_MS)
            closeFinder()
        }
    }

    fun go(screen: BiliScreen) {
        if (screen !is BiliScreen.Comic) scrolled.remove(screen)
        move(screen) { browse.go(screen) }
    }

    fun back() = move(null) { browse.back() }

    private fun move(to: BiliScreen?, how: () -> BiliOrder?) {
        resting?.cancel()
        val same = to != null && to == view?.screen
        awaiting = null
        opened = null
        readNow = false
        val asked = how()
        if (!same) chapters = null
        order(asked)
        look()
        reload()
    }

    fun again() {
        order(browse.again())
        look()
    }

    fun press(what: BiliPress) {
        order(browse.press(what))
        look()
    }

    /** The end of the list is near. */
    fun more() {
        browse.more()?.let(::order)
    }

    /** The site's own page of what is on the screen. */
    fun original(): String = browse.original()

    fun find(typed: String): List<Int> = browse.find(typed).map { it.toInt() }

    fun accountChanged(signedIn: Boolean) {
        web.notice = if (signedIn) "Signed in to Bilibili" else "Signed out of Bilibili"
        order(browse.accountChanged())
        look()
    }

    fun signOut() = clearSiteData(BILIBILI) { accountChanged(signedIn = false) }

    // ----- the page out of sight

    private fun order(what: BiliOrder?) {
        if (what == null) return
        watch()
        val page = finder ?: makeFinder().also { finder = it }
        when (what) {
            is BiliOrder.Load -> page.loadUrl(what.url)
            is BiliOrder.Run -> page.evaluateJavascript(what.script, null)
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun makeFinder(): WebView = WebView(context).apply {
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        isFocusable = false
        // An empty page is painted in its colour over all that is around it, wherever it lies.
        setBackgroundColor(android.graphics.Color.TRANSPARENT)
        alpha = 0f
        if (has(WebViewFeature.MULTI_PROFILE)) WebViewCompat.setProfile(this, COMICS_PROFILE)
        settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            setGeolocationEnabled(false)
            setSupportMultipleWindows(false)
            javaScriptCanOpenWindowsAutomatically = true
            useWideViewPort = true
            // Only the addresses of the pictures are needed.
            blockNetworkImage = true
            mediaPlaybackRequiresUserGesture = true
            userAgentString = computerAgent(WebSettings.getDefaultUserAgent(context))
        }
        if (has(WebViewFeature.USER_AGENT_METADATA)) {
            WebSettingsCompat.setUserAgentMetadata(settings, computerDetails(WebSettingsCompat.getUserAgentMetadata(settings)))
        }
        WebViewCompat.addWebMessageListener(this, PAGE_PORT, BilibiliPages) { _, message, _, main, _ ->
            if (main) message.data?.let(::hear)
        }
        WebViewCompat.addDocumentStartJavaScript(this, biliScript(null), BilibiliPages)
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (!request.isForMainFrame) return false
                val to = request.url.toString()
                if (biliIsChapter(to)) {
                    pressed(to)
                    return true
                }
                return !to.startsWith("https://")
            }

            override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) = browse.arrived(url)

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (request.isForMainFrame) failed("There is no answer from Bilibili. Check your connection.")
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                closeFinder()
                failed("The browser stopped working.")
                return true
            }
        }
    }

    private fun failed(why: String) {
        browse.failed(why)
        look()
    }

    private fun closeFinder() {
        val page = finder ?: return
        finder = null
        (page.parent as? ViewGroup)?.removeView(page)
        page.destroy()
        browse.closed()
    }

    /** [json] is not to be trusted. */
    private fun hear(json: String) {
        val heard = browse.hear(json) ?: return
        heard.open?.let(::pressed)
        if (!heard.page) return
        order(heard.order)
        look()
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { browse.visited() } }
            load()
        }
    }

    /** Looks now and then whether what is awaited came, or never will. */
    private fun watch() {
        if (watching?.isActive == true) return
        watching = scope.launch {
            while (isActive) {
                delay(400)
                val waits = browse.waits()
                if (!waits && view?.loading == true) {
                    look()
                    // The chapter to read may have waited for a new list.
                    if (readNow) load()
                }
                val pressed = awaiting
                // It is pressed when its page is there.
                if (waits) awaitedSince = System.currentTimeMillis()
                if (pressed != null && System.currentTimeMillis() - awaitedSince > OPENS_MS) {
                    awaiting = null
                    web.notice = "Bilibili did not open this chapter. Try again."
                }
                if (!waits && awaiting == null) return@launch
            }
        }
    }

    // ----- what was read

    /** Something was read, or marked. */
    fun reload() {
        scope.launch { load() }
    }

    private suspend fun load() {
        val screen = browse.view().screen
        val (last, all) = withContext(Dispatchers.IO) {
            runCatching { browse.going() }.getOrDefault(emptyList()) to runCatching { browse.chapters() }.getOrNull()
        }
        going = last
        if (view?.screen != screen) return
        chapters = all
        // An older list may lack the chapter after the last one that was read.
        val sure = view?.loading != true || all?.rows?.getOrNull(all.on.toInt())?.read !is BiliRead.Done
        if (readNow && all != null && all.rows.isNotEmpty() && sure) {
            readNow = false
            read(all.on.toInt())
        }
    }

    /** Opens the nth chapter: at once when its address is known, else the site is asked for it. */
    fun read(n: Int) {
        val known = browse.place(n.toUInt())
        if (known != null) {
            opened = BiliPage(known.url, title(), known.page.toInt(), known.part)
            return
        }
        awaiting = n
        awaitedSince = System.currentTimeMillis()
        press(BiliPress.Chapter(n.toUInt()))
    }

    private fun title() = (view?.shows as? io.github.caocaochan.hanstat.readerbridge.BiliShows.Comic)?.card?.title.orEmpty()

    private fun pressed(url: String) {
        if (awaiting == null || !biliIsChapter(url)) return
        awaiting = null
        opened = BiliPage(url, title())
    }

    /** From *Continue*: the chapter after one that is finished is known when the comic is there. */
    fun goOn(to: BiliGoing): BiliOpen {
        go(BiliScreen.Comic(to.comic))
        readNow = to.finished
        if (to.finished) return BiliOpen(to.comic)
        val url = io.github.caocaochan.hanstat.readerbridge.biliChapterUrl(to.comic, to.chapter)
        return BiliOpen(to.comic, BiliPage(url, to.title, to.page.toInt(), to.part))
    }

    fun markRead(chapter: Int, read: Boolean) = change { browse.markRead(chapter.toUInt(), read) }

    fun forget(comic: String) = change { browse.forget(comic) }

    private fun change(what: () -> Unit) {
        scope.launch {
            withContext(Dispatchers.IO) { runCatching(what) }
                .onFailure { web.notice = bookError(it as? Exception ?: Exception(it)) }
            load()
        }
    }
}

/** Pictures of the site: covers, kept on the disk and, those last seen, decoded. */
internal object BiliPictures {
    private const val DISK = 60L shl 20
    private const val LIMIT = 12 shl 20
    private val kept = object : LruCache<String, ImageBitmap>(if (BuildConfig.EREADER_BUILD) 16 shl 20 else 48 shl 20) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }

    fun trimMemory() {
        kept.evictAll()
    }

    /** More at once would only slow each other down. */
    private val six = Semaphore(6)
    private var trimmed = false

    fun shown(url: String, width: Int): ImageBitmap? = biliPictureUrl(url, width.toUInt())?.let(kept::get)

    suspend fun get(context: Context, url: String, width: Int): ImageBitmap? {
        val from = biliPictureUrl(url, width.toUInt()) ?: return null
        kept.get(from)?.let { return it }
        return six.withPermit {
            withContext(Dispatchers.IO) {
                val dir = File(context.cacheDir, "site-covers")
                val name = MessageDigest.getInstance("SHA-256").digest(from.toByteArray()).take(16).joinToString("") { "%02x".format(it) }
                val file = File(dir, name)
                val bytes = if (file.isFile) runCatching { file.readBytes() }.getOrNull() else fetch(from)?.also {
                    dir.mkdirs()
                    runCatching { file.writeBytes(it) }
                    trim(dir)
                }
                val options = BitmapFactory.Options().apply { inPreferredConfig = Bitmap.Config.HARDWARE }
                bytes?.let { BitmapFactory.decodeByteArray(it, 0, it.size, options) }?.asImageBitmap()?.also { kept.put(from, it) }
            }
        }
    }

    private fun fetch(url: String): ByteArray? = runCatching {
        val answer = URL(url).openConnection() as HttpURLConnection
        answer.connectTimeout = 15_000
        answer.readTimeout = 20_000
        try {
            if (answer.responseCode != 200) return null
            val out = java.io.ByteArrayOutputStream()
            answer.inputStream.use { from ->
                val part = ByteArray(32 * 1024)
                while (true) {
                    val n = from.read(part)
                    if (n < 0) break
                    out.write(part, 0, n)
                    if (out.size() > LIMIT) return null
                }
            }
            out.toByteArray()
        } finally {
            answer.disconnect()
        }
    }.getOrNull()

    /** Lets the oldest go, once each time the app runs. */
    private fun trim(dir: File) {
        synchronized(this) {
            if (trimmed) return
            trimmed = true
        }
        val files = dir.listFiles().orEmpty().sortedBy { it.lastModified() }
        var all = files.sumOf { it.length() }
        for (file in files) {
            if (all <= DISK) break
            all -= file.length()
            file.delete()
        }
    }
}
