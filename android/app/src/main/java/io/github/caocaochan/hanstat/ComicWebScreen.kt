package io.github.caocaochan.hanstat

import android.content.Context
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import io.github.caocaochan.hanstat.readerbridge.ComicOpen
import io.github.caocaochan.hanstat.readerbridge.ComicWebPlace
import io.github.caocaochan.hanstat.readerbridge.biliColors
import io.github.caocaochan.hanstat.readerbridge.comicWebAddress
import io.github.caocaochan.hanstat.readerbridge.comicWebHost
import kotlin.math.roundToInt

private val AddressKeys = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go)

// ----- the start page

@Composable
internal fun ComicWebStart(tab: ComicWebTab, onOpen: (String) -> Unit) {
    val p = LocalYedu.current
    LaunchedEffect(tab) { tab.reload() }
    var typed by rememberSaveable { mutableStateOf("") }
    var clearing by remember { mutableStateOf(false) }
    val missing = remember { ComicWebTab.missing() }
    PagedColumn(
        modifier = Modifier.fillMaxSize(),
        inner = Modifier.imePadding().padding(horizontal = 20.dp).padding(top = 8.dp, bottom = 28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = 720.dp).fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
            if (missing != null) {
                Text(missing, color = p.red)
                return@Column
            }
            OutlinedTextField(
                typed, { typed = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Address or search") },
                leadingIcon = { Symbol(Glyph.Website, p.muted, 18) },
                keyboardOptions = AddressKeys, keyboardActions = KeyboardActions(onGo = {
                    comicWebAddress(typed)?.let {
                        typed = ""
                        onOpen(it)
                    }
                }),
            )
            Text(
                "Tap a word in a comic’s picture, or in the page’s own text, to look it up. On links and small pictures, press and hold. " +
                    "Pictures are read on this phone.",
                color = p.muted, style = MaterialTheme.typography.bodySmall,
            )
            tab.visited.firstOrNull()?.let { last ->
                Button({ onOpen(last.url) }) { Text("Go on reading at ${comicWebHost(last.url).orEmpty()}") }
            }
            if (visibleLanguageFlags(LocalVisibleLangCodes.current).hasZh) {
                YeduCard(Modifier.fillMaxWidth().clip(RoundedCornerShape(LocalYeduSurface.current.cardRadius)).clickable(role = Role.Button) { tab.choose(ComicSection.Bilibili) }) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        Symbol(Glyph.Comics, p.accent, 26)
                        Column(Modifier.weight(1f)) {
                            Text("Bilibili Manga", color = p.text, style = MaterialTheme.typography.titleSmall)
                            Text("Chinese, in 夜读’s own design", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        Symbol(Glyph.Next, p.muted, 16)
                    }
                }
            }
            Places("Bookmarks", tab.bookmarks, onOpen) { tab.bookmark(it, null) }
            Places("Last visited", tab.visited.take(10), onOpen, onRemove = null)
            OutlinedButton({ clearing = true }, Modifier.padding(top = 10.dp)) { Text("Clear web data") }
        }
    }
    if (clearing) {
        AlertDialog(
            onDismissRequest = { clearing = false },
            containerColor = p.mantle,
            title = { Text("Clear web data?") },
            text = { Text("Cookies, visits and recognised text of all websites here. You will be signed out of them. Bookmarks stay.") },
            confirmButton = { TextButton({ clearing = false; tab.clearAll() }) { Text("Clear", color = p.red) } },
            dismissButton = { TextButton({ clearing = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun Places(title: String, places: List<ComicWebPlace>, onOpen: (String) -> Unit, onRemove: ((String) -> Unit)?) {
    if (places.isEmpty()) return
    val p = LocalYedu.current
    Column {
        Text(title, Modifier.padding(top = 8.dp, bottom = 4.dp).semantics { heading() }, color = p.text, style = MaterialTheme.typography.titleSmall)
        for (place in places) key(place.url) {
            val host = comicWebHost(place.url).orEmpty()
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).clickable { onOpen(place.url) }.heightIn(min = 52.dp).padding(start = 4.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Symbol(if (onRemove != null) Glyph.Bookmark else Glyph.Timeline, if (onRemove != null) p.accent else p.muted, 20, filled = onRemove != null)
                Column(Modifier.weight(1f)) {
                    Text(place.title.ifBlank { host }, color = p.text, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(host, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (onRemove != null) GlyphButton(Glyph.Close, "Remove the bookmark ${place.title.ifBlank { host }}") { onRemove(place.url) }
            }
        }
    }
}

// ----- a page

/** A website over the whole app, with 夜读's bar on top (docs/comics-plan.md §7). */
@Composable
internal fun ComicWebScreen(first: String, model: OfflineLibraryModel, onFullscreen: (Boolean) -> Unit, onClose: () -> Unit) {
    val activity = checkNotNull(LocalActivity.current)
    val scope = rememberCoroutineScope()
    val tab = model.comics.web
    val settings = remember { ComicReaderSettingsStore(activity) }
    // Another browser takes the place of one that stopped.
    var made by remember { mutableIntStateOf(0) }
    var address by rememberSaveable { mutableStateOf(first) }
    val p = LocalYedu.current
    key(made) {
        val lookup = remember { ComicLookup(model, scope) }
        fun make() = OpenWeb(
            activity, tab, model.comicOcrStore, lookup, scope, ComicHighlighter(model, activity),
            BookLanguage.fromTag(settings.load().language ?: "zh"), colors = biliColors(p.forBilibili()),
        )
        val web = rememberSaveable(
            saver = Saver<OpenWeb, Bundle>(save = { it.save() }, restore = { from -> make().apply { restore(from) } }),
        ) {
            make().apply { open(address, tab.left?.takeIf { it.first == address }?.second) }
        }
        DisposableEffect(web) { onDispose { web.close() } }
        LifecycleEventEffect(Lifecycle.Event.ON_STOP) { web.rest(on = true) }
        LifecycleEventEffect(Lifecycle.Event.ON_START) { web.rest(on = false) }
        if (web.crashed) {
            LaunchedEffect(web) { address = web.url }
            Broken("The page needed more memory than there is, or stopped.", Modifier.fillMaxSize()) { made++ }
            BackHandler { onClose() }
        } else {
            OpenedWeb(web, lookup, model, settings, onFullscreen, onClose)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OpenedWeb(
    web: OpenWeb, lookup: ComicLookup, model: OfflineLibraryModel, settings: ComicReaderSettingsStore,
    onFullscreen: (Boolean) -> Unit, onClose: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val tab = model.comics.web
    val spoken = rememberTouchExploration()
    val animate = LocalYeduMotion.current.enabled && !BuildConfig.EREADER_BUILD
    var full by rememberSaveable { mutableStateOf(false) }
    var sheet by rememberSaveable { mutableStateOf(false) }
    var editing by remember { mutableStateOf(false) }
    var later by rememberSaveable { mutableStateOf(false) }
    var words by remember { mutableStateOf(settings.load().words) }

    LaunchedEffect(web) { web.readScreens() }
    LaunchedEffect(web, model.vocabVersion, words) { web.markAgain(words) }
    LaunchedEffect(web) { model.refreshComicOcr() }
    ReadsComic(model.comicTime, blocked = { lookup.state.visible || sheet || editing }) {
        // Most of what a website shows is not a comic. Time counts where there is text in pictures.
        ComicOpen(
            comic = "web:${web.onSite}", title = web.onSite, place = "${web.url} ${web.moves} ${lookup.place()}",
            texts = comicTexts(web.url, web.pictures), language = web.language.dictCode,
            away = web.pictures?.bubbles.isNullOrEmpty() || web.onSite.isEmpty(),
        )
    }
    val ocr = model.comicOcrState
    LaunchedEffect(web, ocr) { if (ocr == LtpModelState.Ready && web.needsEngine) web.engineReady() }
    LaunchedEffect(full) { onFullscreen(full) }
    val snackbar = LocalYeduSnackbar.current
    // It would be in the picture that is read.
    val told = snackbar?.currentSnackbarData != null
    SideEffect { web.covered = sheet || editing || told }
    LaunchedEffect(web.notice) {
        web.notice?.let {
            snackbar?.showSnackbar(it)
            web.notice = null
        }
    }

    BackHandler {
        when {
            full -> full = false
            !web.back() -> onClose()
        }
    }
    BackHandler(editing) { editing = false }

    Box(Modifier.fillMaxSize().background(p.crust)) {
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout).clipToBounds()) {
            AndroidView(
                factory = {
                    (web.view.parent as? ViewGroup)?.removeView(web.view)
                    web.view
                },
                modifier = Modifier.fillMaxSize(),
                update = {
                    // The browser's own error page lies under ours.
                    it.importantForAccessibility =
                        if (web.failed != null) View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                        else View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
                },
            )
            val decoration = remember(model.settingsVersion) {
                loadVocabHighlightDecoration(context.getSharedPreferences("reader", Context.MODE_PRIVATE))
            }
            Canvas(Modifier.fillMaxSize()) {
                if (web.moving) return@Canvas
                val of = lookup.bubble?.first
                val shown = if (of == OpenWeb.OWN) web.own else web.pictures
                // A website is light, whatever the app's colours are.
                if (shown != null && of != null) drawLookedUp(lookup.rects(of, shown), p, web::onScreen)
                if (words) web.pictures?.let { drawMarks(it.marks, p, decoration, onPaper = true, web::onScreen) }
            }
            if (spoken && !web.moving) SpokenPictures(web)
            web.failed?.let { Broken(it, Modifier.fillMaxSize(), web::reload) }
            if (web.needsEngine && !later && ocr != null && ocr != LtpModelState.Ready && !sheet) {
                Box(Modifier.align(Alignment.BottomCenter)) {
                    EngineCard(
                        ocr, engineSize(model.comicOcrStore), onDownload = model::downloadComicOcr, onLater = { later = true },
                        title = "Look up words in pictures",
                    )
                }
            }
        }
        Bars(shown = !full, animate = animate, modifier = Modifier.align(Alignment.TopCenter).fillMaxWidth()) {
            val blocker = if (!full) {
                Modifier.pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }
            } else {
                Modifier
            }
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(barColor(p))
                    .then(blocker)
                    .windowInsetsPadding(readerOverlayBarInsets(top = true)),
            ) {
                WebBar(
                    web, editing, words, kept = tab.bookmarks.any { it.url == web.url },
                    onEdit = { lookup.close(); editing = it }, onClose = onClose,
                    onKeep = { keep -> tab.bookmark(web.url, if (keep) web.title.ifBlank { web.onSite } else null) },
                    onWords = {
                        words = !words
                        settings.save(settings.load().copy(words = words))
                    },
                    onMore = { lookup.close(); sheet = true },
                )
                // Always this high, so the bar height stays steady while loading.
                Box(Modifier.fillMaxWidth().height(2.dp).background(p.border)) {
                    if (web.loading || web.reading) {
                        if (web.loading) LinearProgressIndicator({ web.progress }, Modifier.fillMaxSize(), color = p.accent, trackColor = Color.Transparent, gapSize = 0.dp, drawStopIndicator = {})
                        else if (!BuildConfig.EREADER_BUILD) LinearProgressIndicator(Modifier.fillMaxSize(), color = p.accent, trackColor = Color.Transparent)
                    }
                }
            }
        }
        ComicLookupPopup(lookup, web.source, web.title.ifBlank { web.onSite }, web.language, model, p, picture = web::cardPicture)
    }
    if (sheet) {
        YeduSheet(
            close = { sheet = false },
            color = p.mantle,
            whole = true,
        ) {
            PageSheet(web, model.comicTime, onFull = { sheet = false; full = true }, onStart = { sheet = false; onClose() }, onDone = { sheet = false })
        }
    }
}

@Composable
internal fun engineSize(store: ComicOcrStore): String =
    remember { "${store.downloadBytes().coerceAtLeast(1) / 1_000_000 + 1} MB" }

@Composable
internal fun Broken(why: String, modifier: Modifier, onAgain: () -> Unit) {
    val p = LocalYedu.current
    Column(
        modifier.background(p.mantle).padding(32.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Text("This page can’t be shown", color = p.text, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        Text(why, Modifier.widthIn(max = 420.dp), color = p.muted, textAlign = TextAlign.Center)
        Button(onAgain) { Text("Try again") }
    }
}

@Composable
private fun WebBar(
    web: OpenWeb, editing: Boolean, words: Boolean, kept: Boolean, onEdit: (Boolean) -> Unit, onClose: () -> Unit,
    onKeep: (Boolean) -> Unit, onWords: () -> Unit, onMore: () -> Unit,
) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (editing) {
            AddressField(web, onEdit)
            return@Row
        }
        GlyphButton(Glyph.Close, "Close the website", onClick = onClose)
        val safe = web.url.startsWith("https://")
        val shape = RoundedCornerShape(12.dp)
        Row(
            Modifier.weight(1f).height(48.dp).clip(shape).background(p.base).border(1.dp, p.border, shape)
                .clickable(onClickLabel = "Change the address") { onEdit(true) }.padding(start = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Symbol(if (safe) Glyph.SafeSite else Glyph.Warning, if (safe) p.muted else p.red, 16, modifier = Modifier.padding(end = 8.dp))
            val host = web.onSite
            Text(
                buildAnnotatedString {
                    if (!safe) withStyle(SpanStyle(color = p.red)) { append("Not encrypted · ") }
                    withStyle(SpanStyle(color = p.text, fontWeight = FontWeight.Medium)) { append(host) }
                    val from = web.url.indexOf(host).takeIf { it >= 0 } ?: 0
                    withStyle(SpanStyle(color = p.muted)) { append(web.url.drop(from + host.length).trimEnd('/')) }
                },
                Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Box(
                Modifier.size(48.dp).clickable(role = Role.Button) { onKeep(!kept) }
                    .semantics { contentDescription = if (kept) "Remove the bookmark" else "Bookmark this page" },
                Alignment.Center,
            ) { Symbol(Glyph.Bookmark, if (kept) p.accent else p.muted, 20, filled = kept) }
        }
        GlyphToggle(if (words) Glyph.MarkUnknown else Glyph.Hidden, words, "Mark unknown words", onClick = onWords)
        GlyphButton(Glyph.More, "Page menu", onClick = onMore)
    }
}

@Composable
private fun AddressField(web: OpenWeb, onEdit: (Boolean) -> Unit) {
    val focus = remember { FocusRequester() }
    var typed by remember { mutableStateOf(TextFieldValue(web.url, TextRange(0, web.url.length))) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    OutlinedTextField(
        typed, { typed = it }, Modifier.fillMaxWidth().padding(horizontal = 8.dp).focusRequester(focus).semantics { contentDescription = "Address or search" },
        singleLine = true, shape = RoundedCornerShape(12.dp), keyboardOptions = AddressKeys,
        keyboardActions = KeyboardActions(onGo = { if (web.openTyped(typed.text)) onEdit(false) }),
        trailingIcon = { GlyphButton(Glyph.Close, "Keep the address") { onEdit(false) } },
    )
}

@Composable
private fun PageSheet(web: OpenWeb, time: ComicTime, onFull: () -> Unit, onStart: () -> Unit, onDone: () -> Unit) {
    val p = LocalYedu.current
    PagedColumn(
        modifier = Modifier.fillMaxWidth(),
        inner = Modifier.padding(horizontal = 20.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        val visCodes = LocalVisibleLangCodes.current
        val pageLangChoices = remember(visCodes, web.language) {
            visibleBookLanguages(visCodes, listOf(web.language.dictCode), BookLanguage.languageGroups)
        }
        YeduKeyedDropdown(
            label = "Language of the page",
            items = pageLangChoices.map { it to it.groupLabel },
            selectedKey = BookLanguage.languageGroups.firstOrNull { it.dictCode == web.language.dictCode } ?: web.language,
            onSelect = { web.choose(it); onDone() },
        )
        HorizontalDivider(Modifier.padding(vertical = 6.dp), color = p.border)
        ComicTimeRow(time)
        SheetRow("Load again", Glyph.Refresh) { web.reload(); onDone() }
        if (web.forward) SheetRow("Forward", Glyph.Next) { web.forward(); onDone() }
        SheetRow("Full screen", Glyph.FullScreen, onFull)
        SheetRow("Start page", Glyph.Home, onStart)
        SheetRow("Clear data of ${web.onSite}", Glyph.Delete, note = "Cookies, visits and recognised text. You will be signed out there.") {
            web.clearSite()
            onDone()
        }
    }
}

@Composable
private fun SheetRow(label: String, glyph: Glyph, onClick: () -> Unit) = SheetRow(label, glyph, null, onClick)

@Composable
private fun SheetRow(label: String, glyph: Glyph, note: String?, onClick: () -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 4.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Symbol(glyph, p.muted, 20)
        Column {
            Text(label, color = p.text)
            note?.let { Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

/** The text in pictures for TalkBack, which reads the page's own text by itself. */
@Composable
internal fun SpokenPictures(web: OpenWeb) {
    val density = LocalDensity.current
    web.pictures?.bubbles?.forEachIndexed { i, bubble ->
        val r = web.onScreen(bubble.rect)
        Box(
            Modifier.offset { IntOffset(r.left.roundToInt(), r.top.roundToInt()) }
                .size(with(density) { r.width.toDp() }, with(density) { r.height.toDp() })
                .semantics { contentDescription = bubble.text }
                .clickable(onClickLabel = "Look up the first word") { web.openFirst(i) },
        )
    }
}
