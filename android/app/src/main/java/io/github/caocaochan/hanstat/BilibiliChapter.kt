package io.github.caocaochan.hanstat

import android.content.Context
import android.content.res.Configuration
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewModelScope
import io.github.caocaochan.hanstat.readerbridge.BiliListed
import io.github.caocaochan.hanstat.readerbridge.BiliNext
import io.github.caocaochan.hanstat.readerbridge.BiliPlace
import io.github.caocaochan.hanstat.readerbridge.BiliReader
import io.github.caocaochan.hanstat.readerbridge.BiliReading
import io.github.caocaochan.hanstat.readerbridge.BiliSetting
import io.github.caocaochan.hanstat.readerbridge.BiliTurn
import io.github.caocaochan.hanstat.readerbridge.ComicOpen
import io.github.caocaochan.hanstat.readerbridge.biliIsChapter
import io.github.caocaochan.hanstat.readerbridge.biliScript
import kotlin.math.max
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private enum class BiliSheet { Chapters, Settings }

/** An open chapter: the site's page, and what 夜读 knows of it. */
@Stable
private class OpenChapter(val web: OpenWeb, private val reader: BiliReader) {
    var now by mutableStateOf(reader.reading())
        private set
    var chapters by mutableStateOf(emptyList<BiliListed>())
        private set
    var open by mutableStateOf<Int?>(null)
        private set
    var settings by mutableStateOf(emptyList<BiliSetting>())
        private set

    private fun look() {
        now = reader.reading()
        chapters = reader.chapters()
        open = reader.open()?.toInt()
        settings = reader.settings()
    }

    private fun act(next: BiliNext) {
        next.run.forEach(web::run)
        if (next.reload) web.reload()
    }

    /** [json] is not to be trusted. */
    fun hear(json: String) {
        act(reader.hear(json) ?: return)
        look()
    }

    fun check() {
        act(reader.check())
        now = reader.reading()
    }

    fun turn(what: BiliTurn) {
        reader.turn(what)?.let(web::run)
        now = reader.reading()
    }

    fun reload() {
        reader.reloading()
        web.reload()
        now = reader.reading()
    }

    fun lookedUp() = reader.lookedUp()

    /** Blocking. */
    fun save(leaving: Boolean) = runCatching { reader.save(leaving) }
}

/** A chapter: the site draws it, everything around it is 夜读's (docs/comics-plan.md §8.4). */
@Composable
internal fun BiliChapterScreen(
    first: BiliPage, comic: String, model: OfflineLibraryModel, keyInput: ReaderKeyInput, shortcuts: ReaderKeymap,
    onFullscreen: (Boolean) -> Unit, onPlace: (BiliPage) -> Unit, onSignIn: () -> Unit, onWebsite: (String) -> Unit, onClose: () -> Unit,
) {
    val app = LocalYedu.current
    val activity = checkNotNull(LocalActivity.current)
    val display = remember(model.settingsVersion) { ReaderDefaultsStore(activity).get() }
    val palette = if (BuildConfig.EREADER_BUILD) app else display.theme.palette(app, display.paper, display.ink, display.customColors)
    val still = BuildConfig.EREADER_BUILD || !LocalYeduMotion.current.enabled
    val bili = model.comics.bili
    // Another browser takes the place of one that stopped.
    var made by remember { mutableIntStateOf(0) }
    ReaderChrome(palette) {
        val p = LocalYedu.current
        key(made) {
            val scope = rememberCoroutineScope()
            val lookup = remember { ComicLookup(model, scope) }
            val chapter = remember {
                val script = (if (still) "window.yeduStill=true;" else "") + biliScript(p.forBilibili())
                val site = KnownSite(script, BilibiliPages, p.crust.toArgb())
                val web = OpenWeb(activity, model.comics.web, model.comicOcrStore, lookup, scope, ComicHighlighter(model, activity), BookLanguage.Simplified, site)
                val portrait = activity.resources.configuration.orientation == Configuration.ORIENTATION_PORTRAIT
                val reader = model.comicStore.shelf.biliReader(comic, first.title, BiliPlace(first.url, first.page.toUInt(), first.part), portrait)
                OpenChapter(web, reader).also {
                    site.onMessage = it::hear
                    web.open(first.url)
                }
            }
            DisposableEffect(chapter) {
                onDispose {
                    chapter.web.close()
                    model.viewModelScope.launch {
                        withContext(Dispatchers.IO) { chapter.save(leaving = true) }
                        bili.reload()
                    }
                }
            }
            LifecycleEventEffect(Lifecycle.Event.ON_STOP) {
                chapter.web.rest(on = true)
                model.viewModelScope.launch(Dispatchers.IO) { chapter.save(leaving = true) }
            }
            LifecycleEventEffect(Lifecycle.Event.ON_START) { chapter.web.rest(on = false) }
            if (chapter.web.crashed) {
                Broken("The page needed more memory than there is, or stopped.", Modifier.fillMaxSize()) { made++ }
                BackHandler(onBack = onClose)
            } else {
                OpenedChapter(chapter, lookup, first.title, model, app, keyInput, shortcuts, onFullscreen, onPlace, onSignIn, onWebsite, onClose)
            }
        }
    }
}

/** Tells one tap from two. */
private class Taps {
    private var waiting: Job? = null
    private var twice: () -> Unit = {}

    fun first(scope: CoroutineScope, within: Long, once: () -> Unit, twice: () -> Unit) {
        this.twice = twice
        waiting = scope.launch {
            delay(within)
            once()
        }
    }

    /** `true` when this was the second. */
    fun again(): Boolean {
        if (waiting?.isActive != true) return false
        waiting?.cancel()
        twice()
        return true
    }
}

/** The side that was tapped to turn, `true` for right: only with tap zones, or a tap for a word could turn the page. */
private fun turningSide(x: Float, y: Float, width: Int, height: Int, now: BiliReading, eink: EInkSettings): Boolean? {
    if (!eink.tapZonesEnabled) return null
    return when (resolveEInkTapZone(x, y, width.toFloat(), height.toFloat(), now.rightToLeft, eink.tapZonePreset)) {
        EInkTapAction.Previous -> now.rightToLeft
        EInkTapAction.Next -> !now.rightToLeft
        EInkTapAction.ToggleControls -> null
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OpenedChapter(
    chapter: OpenChapter, lookup: ComicLookup, comicTitle: String, model: OfflineLibraryModel, app: YeduPalette, keyInput: ReaderKeyInput,
    shortcuts: ReaderKeymap, onFullscreen: (Boolean) -> Unit, onPlace: (BiliPage) -> Unit, onSignIn: () -> Unit, onWebsite: (String) -> Unit,
    onClose: () -> Unit,
) {
    val p = LocalYedu.current
    val web = chapter.web
    val now = chapter.now
    val eink = LocalEInkSettings.current
    val animate = LocalYeduMotion.current.enabled && !BuildConfig.EREADER_BUILD
    val spoken = rememberTouchExploration()
    val view = LocalView.current
    val refresh = remember { EInkRefreshState() }
    val store = remember { ComicReaderSettingsStore(view.context) }
    var words by remember { mutableStateOf(store.load().words) }
    var bars by rememberSaveable { mutableStateOf(true) }
    var asked by rememberSaveable { mutableStateOf(false) }
    var sheet by rememberSaveable { mutableStateOf<BiliSheet?>(null) }
    var later by rememberSaveable { mutableStateOf(false) }

    // The site's own pages: paying, an app to download.
    val elsewhere = web.url.isNotEmpty() && !biliIsChapter(web.url)
    val told = now.told
    val waiting = !now.shown && told == null && !now.siteAsks && !elsewhere && web.failed == null
    val asks = elsewhere || now.siteAsks || told != null || web.failed != null
    val shown = bars || spoken || asks

    LaunchedEffect(shown) { onFullscreen(!shown) }
    LaunchedEffect(now.shown) {
        if (!now.shown) return@LaunchedEffect
        // Only the bars the chapter opened with leave by themselves.
        delay(1200)
        if (!asked && sheet == null) bars = false
    }
    LaunchedEffect(web) { web.readScreens() }
    LaunchedEffect(web, model.vocabVersion, words) { web.markAgain(words) }
    LaunchedEffect(web) { model.refreshComicOcr() }
    ReadsComic(
        model.comicTime,
        blocked = { lookup.state.visible || sheet != null || asks || shown || waiting || now.ended || elsewhere },
    ) {
        ComicOpen(
            comic = "bilibili:${now.comic}", title = comicTitle, place = "${now.url} ${web.moves} ${lookup.place()}",
            texts = comicTexts(now.url, web.pictures), language = web.language.dictCode, away = !now.shown || asks || now.ended,
        )
    }
    val ocr = model.comicOcrState
    LaunchedEffect(web, ocr) { if (ocr == LtpModelState.Ready && web.needsEngine) web.engineReady() }
    val lifecycle = LocalLifecycleOwner.current
    LaunchedEffect(chapter) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                delay(500)
                chapter.check()
                withContext(Dispatchers.IO) { chapter.save(leaving = false) }
            }
        }
    }
    val placed by rememberUpdatedState(onPlace)
    LaunchedEffect(now.url, now.page, now.part) {
        if (now.shown && biliIsChapter(now.url)) placed(BiliPage(now.url, comicTitle, now.page.toInt(), now.part))
    }
    val snackbar = LocalYeduSnackbar.current
    val telling = snackbar?.currentSnackbarData != null
    SideEffect { web.covered = shown || waiting || now.ended || sheet != null || telling || elsewhere }
    LaunchedEffect(web.notice) {
        web.notice?.let {
            snackbar?.showSnackbar(it)
            web.notice = null
        }
    }

    val act: (BiliTurn) -> Unit = {
        lookup.close()
        // A strip is scrolled as it is; another page is seen whole.
        if (it !is BiliTurn.Step || !chapter.now.strip) web.turned()
        chapter.turn(it)
        if (sheet == null) bars = false
        refresh.recordTurn(eink, chapterChanged = false, leftIllustration = false, view = view)
    }
    val toggleBars = {
        lookup.close()
        asked = true
        bars = !bars
    }
    val ask: (BiliSheet) -> Unit = {
        lookup.close()
        chapter.turn(if (it == BiliSheet.Chapters) BiliTurn.AskChapters else BiliTurn.AskSettings)
        sheet = it
    }
    val config = LocalViewConfiguration.current
    val taps = remember { Taps() }
    val tapping = rememberCoroutineScope()
    SideEffect {
        val site = web.site ?: return@SideEffect
        site.onTap = tap@{ x, y ->
            val seen = chapter.now
            if (seen.siteAsks || !biliIsChapter(web.url)) return@tap false
            if (taps.again()) return@tap true
            val wait = { once: () -> Unit, twice: () -> Unit -> taps.first(tapping, config.doubleTapTimeoutMillis, once, twice) }
            val reset = { web.resetZoom(animate) }
            if (web.nearPanel) {
                web.withdraw(animate)
                wait({}, reset)
                return@tap true
            }
            val panel = web.panelAt(x, y)
            if (web.zoomed) {
                wait({ if (panel != null) web.approach(panel, animate) else toggleBars() }, reset)
                return@tap true
            }
            val (width, height) = web.view.width to web.view.height
            val side = turningSide(x, y, width, height, seen, eink)
            // As for comic files: taps at the top and the bottom are for the bars.
            val inside = y in height * 0.08f..height * 0.92f
            when {
                panel != null && inside && side == null -> web.approach(panel, animate)
                side == null -> wait(toggleBars) { web.zoomAt(x, y, animate) }
                seen.strip -> act(BiliTurn.Step(if (side) 1 else -1))
                else -> act(BiliTurn.Side(side))
            }
            true
        }
        site.onSwipe = swipe@{ right ->
            val seen = chapter.now
            if (seen.strip || seen.siteAsks || !biliIsChapter(web.url)) return@swipe
            act(BiliTurn.Side(right))
        }
    }
    val leave = {
        when {
            elsewhere -> if (!web.back()) onClose()
            else -> onClose()
        }
    }
    BackHandler(onBack = leave)

    DisposableEffect(keyInput, chapter) { onDispose { keyInput.handle = null } }
    SideEffect {
        keyInput.handle = keys@{ event ->
            if (lookup.state.visible || lookup.card != null || sheet != null || asks) return@keys false
            val plain = KeyEvent.metaStateHasNoModifiers(event.metaState)
            val command = (if (eink.hardwareKeysEnabled && plain) resolveEInkHardwareKey(event.keyCode, eink.swapHardwareKeys) else null)
                ?: shortcuts.entries.firstOrNull { (_, key) -> key != null && key.matches(event) }?.key
            val sideways = plain && (event.keyCode == KeyEvent.KEYCODE_DPAD_LEFT || event.keyCode == KeyEvent.KEYCODE_DPAD_RIGHT)
            val step = when {
                sideways && !chapter.now.strip && !eink.hardwareKeysEnabled -> null
                command == ReaderCommand.Next || command == ReaderCommand.TtsPlayPause -> 1
                command == ReaderCommand.Previous -> -1
                command != null || !plain -> null
                event.keyCode == KeyEvent.KEYCODE_PAGE_DOWN || event.keyCode == KeyEvent.KEYCODE_DPAD_DOWN || event.keyCode == KeyEvent.KEYCODE_DPAD_RIGHT -> 1
                event.keyCode == KeyEvent.KEYCODE_PAGE_UP || event.keyCode == KeyEvent.KEYCODE_DPAD_UP || event.keyCode == KeyEvent.KEYCODE_DPAD_LEFT -> -1
                else -> null
            }
            if (step == null && command == null && !sideways) return@keys false
            if (event.action != KeyEvent.ACTION_DOWN) return@keys true
            when {
                step != null -> act(BiliTurn.Step(step))
                sideways -> act(BiliTurn.Side(event.keyCode == KeyEvent.KEYCODE_DPAD_RIGHT))
                event.repeatCount > 0 -> Unit
                command == ReaderCommand.Contents -> ask(BiliSheet.Chapters)
                command == ReaderCommand.Controls -> toggleBars()
                command == ReaderCommand.OpenSettings -> ask(BiliSheet.Settings)
                command in setOf(
                    ReaderCommand.Dismiss, ReaderCommand.GoHome, ReaderCommand.GoLibrary, ReaderCommand.GoReadingPath, ReaderCommand.GoStats,
                    ReaderCommand.OpenBook,
                ) -> onClose()
            }
            true
        }
    }

    Box(Modifier.fillMaxSize().background(p.crust)) {
        // Always as large, so that nothing has to be read again when the bars come and go.
        val inside = if (spoken || elsewhere) Modifier.windowInsetsPadding(WindowInsets.safeDrawing).padding(top = 56.dp, bottom = if (elsewhere) 0.dp else 56.dp)
        else Modifier.windowInsetsPadding(WindowInsets.displayCutout)
        Box(Modifier.fillMaxSize().then(inside)) {
            AndroidView(
                factory = {
                    (web.view.parent as? ViewGroup)?.removeView(web.view)
                    web.view
                },
                modifier = Modifier.fillMaxSize(),
                update = {
                    // What lies under our own words is not to be spoken.
                    it.importantForAccessibility =
                        if (told != null || waiting || now.ended || web.failed != null) View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                        else View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
                },
            )
            val decoration = remember(model.settingsVersion) {
                loadVocabHighlightDecoration(view.context.getSharedPreferences("reader", Context.MODE_PRIVATE))
            }
            Canvas(Modifier.fillMaxSize()) {
                if (web.moving || !now.shown) return@Canvas
                val of = lookup.bubble?.first
                val found = if (of == OpenWeb.OWN) web.own else web.pictures
                if (found != null && of != null) drawLookedUp(lookup.rects(of, found), p, web::onScreen)
                if (words) web.pictures?.let { drawMarks(it.marks, p, decoration, onPaper = true, web::onScreen) }
            }
            if (spoken && !web.moving) SpokenPictures(web)
        }
        when {
            web.failed != null -> Broken(web.failed.orEmpty(), Modifier.fillMaxSize(), chapter::reload)
            elsewhere -> Unit
            told != null -> Box(Modifier.fillMaxSize().background(p.base).pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }, Alignment.Center) {
                BiliMessage(told, onSignIn = onSignIn, onAgain = chapter::reload, onOriginal = { onWebsite(web.url) }, onBack = onClose)
            }
            waiting -> Box(Modifier.fillMaxSize().background(p.crust), Alignment.Center) {
                if (BuildConfig.EREADER_BUILD) Text("Opening…", color = p.text)
                else CircularProgressIndicator(Modifier.size(28.dp), color = p.accent, strokeWidth = 2.dp)
            }
            now.ended -> EndCard(now, onNext = { act(BiliTurn.Chapter(next = true)) }, onAll = onClose, onBack = { act(BiliTurn.Step(-1)) })
        }
        if (web.reading && !BuildConfig.EREADER_BUILD) LinearProgressIndicator(
            Modifier.align(Alignment.TopCenter).fillMaxWidth().windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Top)),
            color = p.accent, trackColor = Color.Transparent,
        )
        Bars(shown, animate, Modifier.align(Alignment.TopCenter)) {
            ChapterTop(
                if (elsewhere) web.onSite else now.title.ifEmpty { comicTitle }, if (elsewhere) "" else now.place, words, whole = !asks,
                onBack = leave,
                onWords = {
                    words = !words
                    store.save(store.load().copy(words = words))
                },
                onSheet = ask, onAgain = chapter::reload, onOriginal = { onWebsite(web.url) },
            )
        }
        Column(Modifier.align(Alignment.BottomCenter), horizontalAlignment = Alignment.CenterHorizontally) {
            if (web.needsEngine && !later && ocr != null && ocr != LtpModelState.Ready && sheet == null && now.shown) {
                EngineCard(ocr, engineSize(model.comicOcrStore), onDownload = model::downloadComicOcr, onLater = { later = true })
            }
            Bars(shown && !asks && !waiting, animate, Modifier) { Column { ChapterBottom(now, act) } }
        }
        ComicLookupPopup(lookup, "web:manga.bilibili.com", now.source.ifEmpty { comicTitle }, web.language, model, app, onLookedUp = chapter::lookedUp, picture = web::cardPicture)
        EInkFullRefreshOverlay(refresh.flashNonce)
    }
    val open = sheet ?: return
    val states = if (open == BiliSheet.Chapters) setOf(SheetValue.Hidden, SheetValue.PartiallyExpanded, SheetValue.Expanded)
    else setOf(SheetValue.Hidden, SheetValue.Expanded)
    YeduSheetWithState(
        close = { sheet = null }, sheetState = rememberBottomSheetState(SheetValue.Hidden, states), color = p.mantle,
        scrimColor = if (BuildConfig.EREADER_BUILD || open == BiliSheet.Settings) Color.Transparent else Color.Black.copy(alpha = 0.32f),
    ) {
        if (open == BiliSheet.Chapters) ChapterList(chapter) {
            sheet = null
            act(BiliTurn.OpenChapter(it.toUInt()))
        } else ChapterSettings(chapter.settings, model.comicTime) { name, option -> chapter.turn(BiliTurn.Choose(name, option)) }
    }
}

@Composable
private fun ChapterTop(
    title: String, place: String, words: Boolean, whole: Boolean, onBack: () -> Unit, onWords: () -> Unit, onSheet: (BiliSheet) -> Unit,
    onAgain: () -> Unit, onOriginal: () -> Unit,
) {
    val p = LocalYedu.current
    var menu by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().background(barColor(p)).pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }) {
        Row(
            Modifier.windowInsetsPadding(readerOverlayBarInsets(top = true))
                .heightIn(min = 56.dp).padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            GlyphButton(Glyph.Back, "Back", onClick = onBack)
            Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                Text(
                    title, color = p.text, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.titleSmall, maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (place.isNotEmpty()) Text(
                    place, color = p.muted, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.bodySmall, maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (whole) {
                GlyphToggle(if (words) Glyph.MarkUnknown else Glyph.Hidden, words, "Mark unknown words", onClick = onWords)
                GlyphButton(Glyph.Contents, "Chapters") { onSheet(BiliSheet.Chapters) }
                GlyphButton(Glyph.PageLayout, "How pages are shown") { onSheet(BiliSheet.Settings) }
            }
            Box {
                GlyphButton(Glyph.More, "More") { menu = true }
                DropdownMenu(menu, { menu = false }, containerColor = p.mantle) {
                    DropdownMenuItem({ Text("Load again", color = p.text) }, { menu = false; onAgain() }, leadingIcon = { Symbol(Glyph.Refresh, p.muted, 20) })
                    DropdownMenuItem({ Text("Open the original page", color = p.text) }, { menu = false; onOriginal() }, leadingIcon = { Symbol(Glyph.GoToSource, p.muted, 20) })
                }
            }
        }
        BarEdge(p)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ChapterBottom(now: BiliReading, act: (BiliTurn) -> Unit) {
    val p = LocalYedu.current
    val pages = now.pages.toInt()
    var held by remember(now.url) { mutableStateOf<Float?>(null) }
    val last = max(2, pages).toFloat()
    val value = held ?: now.page.toFloat().coerceIn(1f, last)
    BarEdge(p)
    Row(
        Modifier.fillMaxWidth().background(barColor(p)).pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }
            .windowInsetsPadding(readerOverlayBarInsets(top = false))
            .heightIn(min = 56.dp).padding(horizontal = 4.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
    ) {
        if (now.prev) GlyphButton(Glyph.PrevChapter, "Previous chapter") { act(BiliTurn.Chapter(next = false)) } else Box(Modifier.size(48.dp))
        if (pages > 1) CompositionLocalProvider(LocalLayoutDirection provides if (now.rightToLeft) LayoutDirection.Rtl else LayoutDirection.Ltr) {
            YeduSlider(
                state = rememberSyncedSliderState(value, 1f..last), step = 1f, onValueChange = { held = it },
                onValueChangeFinished = {
                    held?.let { act(BiliTurn.Go(it.roundToInt().toUInt())) }
                    held = null
                },
                modifier = Modifier.weight(1f).semantics { contentDescription = "Page" },
            )
        } else Box(Modifier.weight(1f))
        if (pages > 0) Text("${value.roundToInt().coerceAtMost(pages)} / $pages", color = p.text, style = MaterialTheme.typography.labelLarge, maxLines = 1)
        if (now.next) GlyphButton(Glyph.NextChapter, "Next chapter") { act(BiliTurn.Chapter(next = true)) } else Box(Modifier.size(48.dp))
    }
}

/** After the last page. A tap beside it goes back to the page. */
@Composable
private fun EndCard(now: BiliReading, onNext: () -> Unit, onAll: () -> Unit, onBack: () -> Unit) {
    val p = LocalYedu.current
    Box(
        Modifier.fillMaxSize().background(p.crust.copy(alpha = if (BuildConfig.EREADER_BUILD) 1f else 0.9f))
            .clickable(interactionSource = null, indication = null, onClickLabel = "Back to the page", onClick = onBack),
        Alignment.Center,
    ) {
        YeduCard(Modifier.padding(24.dp).widthIn(max = 420.dp).clickable(interactionSource = null, indication = null) {}) {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Symbol(Glyph.Complete, p.green, 24)
                Text(now.endName, color = p.text, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.titleMedium)
            }
            if (now.summary.isNotEmpty()) Text(now.summary, color = p.muted, style = MaterialTheme.typography.bodyMedium)
            if (now.next) Button(onNext, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Next chapter") }
            else Text("This is the newest chapter.", color = p.text, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
            OutlinedButton(onAll, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("All chapters") }
        }
    }
}

@Composable
private fun ChapterList(chapter: OpenChapter, onOpen: (Int) -> Unit) {
    val p = LocalYedu.current
    val list = rememberLazyListState()
    val here = chapter.open
    LaunchedEffect(here, chapter.chapters.size) { if (here != null) list.scrollToItem(max(0, here - 3)) }
    Text("Chapters", Modifier.padding(horizontal = 20.dp).padding(bottom = 8.dp), color = p.text, style = MaterialTheme.typography.titleMedium)
    if (chapter.chapters.isEmpty()) return Text("Loading…", Modifier.fillMaxWidth().padding(20.dp).padding(bottom = 60.dp), color = p.muted)
    PagedLazyColumn(
        modifier = Modifier.fillMaxWidth(),
        state = list,
    ) {
        itemsIndexed(chapter.chapters) { n, row ->
            val on = n == here
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 12.dp).clip(RoundedCornerShape(8.dp))
                    .background(if (on) p.accent.tint(0.14f) else Color.Transparent).inkEdge(RoundedCornerShape(8.dp), on)
                    .clickable(role = Role.Button) { onOpen(n) }.heightIn(min = 48.dp).padding(horizontal = 10.dp),
                Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
            ) {
                Text(
                    row.label, Modifier.weight(1f), color = if (on) p.accentText else if (row.locked) p.muted else p.text,
                    fontFamily = LocalChineseUiFont.current, fontWeight = if (on) FontWeight.SemiBold else null, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (row.locked) Symbol(Glyph.Locked, p.muted, 16)
            }
        }
    }
}

@Composable
private fun ChapterSettings(settings: List<BiliSetting>, time: ComicTime, onChoose: (String, String) -> Unit) = PagedColumn(
    modifier = Modifier.fillMaxWidth(),
    inner = Modifier.padding(horizontal = 20.dp).padding(bottom = 24.dp),
    verticalArrangement = Arrangement.spacedBy(12.dp),
) {
    val p = LocalYedu.current
    if (settings.isEmpty()) Text("Loading…", Modifier.padding(vertical = 20.dp), color = p.muted)
    for (setting in settings) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(setting.label, color = p.muted, style = MaterialTheme.typography.labelLarge)
        val chosenIdx = setting.chosen?.toInt() ?: -1
        if (setting.options.size in 2..4 && setting.options.sumOf { it.label.length } <= 44) {
            YeduSegmentedControl(
                options = setting.options.indices.toList(),
                selectedOption = chosenIdx,
                label = { setting.options[it].label },
                onSelect = { onChoose(setting.name, setting.options[it].value) },
                itemEnabled = { it == chosenIdx || !setting.fixed },
            )
        } else {
            ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                setting.options.forEachIndexed { n, option ->
                    val on = chosenIdx == n
                    FilterChip(on, { onChoose(setting.name, option.value) }, { Text(option.label, maxLines = 1) }, enabled = on || !setting.fixed)
                }
            }
        }
        if (setting.fixed) Text("This comic allows no other.", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
    ComicTimeRow(time)
}
