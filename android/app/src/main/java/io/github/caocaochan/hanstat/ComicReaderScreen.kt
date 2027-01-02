package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.RectF
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.splineBasedDecay
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsIgnoringVisibility
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.viewModelScope
import io.github.caocaochan.hanstat.readerbridge.ComicBubble
import io.github.caocaochan.hanstat.readerbridge.ComicOpen
import io.github.caocaochan.hanstat.readerbridge.ComicRect
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal const val READER_BARS_FADE_MS = 150

/** Opens a comic and shows it in the colours of the book reader (docs/comics-plan.md §4.3). */
@Composable
internal fun ComicReaderScreen(
    id: String,
    model: OfflineLibraryModel,
    keyInput: ReaderKeyInput,
    shortcuts: ReaderKeymap,
    onFullscreen: (Boolean) -> Unit,
    onOpen: (String) -> Unit,
    onMissing: (String) -> Unit,
    onBack: () -> Unit,
) {
    val app = LocalYedu.current
    val context = LocalContext.current
    val density = LocalDensity.current.density
    var reading by remember(id) { mutableStateOf<ComicReading?>(null) }
    var failed by remember(id) { mutableStateOf<String?>(null) }
    var waiting by remember(id) { mutableStateOf(false) }
    val display = remember(model.settingsVersion) { ReaderDefaultsStore(context).get() }
    val palette = if (BuildConfig.EREADER_BUILD) app else display.theme.palette(app, display.paper, display.ink, display.customColors)
    val began = remember(id) { SystemClock.elapsedRealtime() }
    LaunchedEffect(id) {
        val slow = launch {
            delay(300)
            waiting = true
        }
        val opened = withContext(Dispatchers.IO) {
            runCatching {
                val store = model.comicStore
                val comic = checkNotNull(store.get(id)) { "This comic is no longer in the list." }
                ComicReading(
                    comic, store.after(comic), store.open(comic), store, model.comicOcrStore, ComicReaderSettingsStore(context),
                    context.applicationContext, model.viewModelScope, density,
                    highlight = ComicHighlighter(model, context),
                )
            }
        }
        slow.cancel()
        waiting = false
        opened.onSuccess {
            if (isActive) reading = it.also(ComicReading::start) else it.close()
        }.onFailure { if (ComicStore.isMissing(it)) onMissing(id) else failed = bookError(it as? Exception ?: Exception(it)) }
    }
    ReaderChrome(palette) {
        val p = LocalYedu.current
        Box(Modifier.fillMaxSize().background(p.crust)) {
            val open = reading
            when {
                open != null -> {
                    DisposableEffect(open) { onDispose { open.close() } }
                    LaunchedEffect(open) {
                        snapshotFlow { open.pictures[open.page]?.tiles?.isNotEmpty() == true }.first { it }
                        withFrameNanos { Log.i("YeduComics", "First page after ${SystemClock.elapsedRealtime() - began} ms") }
                    }
                    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { open.savePlace() }
                    OpenedComic(open, model, app, keyInput, shortcuts, onFullscreen, onOpen, onBack)
                }
                failed != null -> Column(
                    Modifier.align(Alignment.Center).padding(32.dp).widthIn(max = 420.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text("This comic could not be opened", style = MaterialTheme.typography.titleMedium, color = p.text, textAlign = TextAlign.Center)
                    Text(failed.orEmpty(), color = p.muted, textAlign = TextAlign.Center)
                    Button(onBack) { Text("Back") }
                }
                waiting -> if (BuildConfig.EREADER_BUILD) Text("Opening…", Modifier.align(Alignment.Center), color = p.text)
                else CircularProgressIndicator(Modifier.align(Alignment.Center).size(28.dp), color = p.accent, strokeWidth = 2.dp)
            }
        }
    }
}

private enum class ComicSheet { View, Text }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OpenedComic(
    reading: ComicReading,
    model: OfflineLibraryModel,
    app: YeduPalette,
    keyInput: ReaderKeyInput,
    shortcuts: ReaderKeymap,
    onFullscreen: (Boolean) -> Unit,
    onOpen: (String) -> Unit,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    val eink = LocalEInkSettings.current
    val animate = LocalYeduMotion.current.enabled && !BuildConfig.EREADER_BUILD
    val spoken = rememberTouchExploration()
    val wide = LocalWindowSizeClass.current.isExpanded
    val scope = rememberCoroutineScope()
    val view = LocalView.current
    val refresh = remember { EInkRefreshState() }
    val lookup = remember(reading) { ComicLookup(model, scope) }
    var bars by rememberSaveable(reading.comic.id) { mutableStateOf(true) }
    var asked by rememberSaveable(reading.comic.id) { mutableStateOf(false) }
    var sheet by rememberSaveable(reading.comic.id) { mutableStateOf<ComicSheet?>(null) }
    var later by rememberSaveable { mutableStateOf(false) }

    LaunchedEffect(bars) { onFullscreen(!bars) }
    LaunchedEffect(reading, spoken) {
        // Only the bars the comic opened with leave by themselves.
        delay(2000)
        if (!asked && !spoken && sheet == null) bars = false
    }
    LaunchedEffect(reading) { model.refreshComicOcr() }
    ReadsComic(model.comicTime, blocked = { lookup.state.visible || sheet != null }) {
        ComicOpen(
            comic = reading.comic.id, title = reading.comic.title, place = "${reading.place()} ${lookup.place()}",
            texts = reading.shown.flatMap { comicTexts("$it", reading.words[it]) },
            language = reading.language.dictCode, away = false,
        )
    }
    val ocr = model.comicOcrState
    LaunchedEffect(reading, ocr) { if (ocr == LtpModelState.Ready) reading.engineReady() }
    LaunchedEffect(reading, model.vocabVersion, reading.settings.words) { reading.markAll() }
    val snackbar = LocalYeduSnackbar.current
    LaunchedEffect(reading.problem) { reading.problem?.let { snackbar?.showSnackbar("The text could not be read: $it") } }
    LaunchedEffect(reading.unsaved) { reading.unsaved?.let { snackbar?.showSnackbar("Your place could not be saved: $it") } }

    val turned = {
        lookup.close()
        if (!spoken && sheet == null) bars = false
        refresh.recordTurn(eink, chapterChanged = false, leftIllustration = false, view = view)
        Unit
    }
    val showBars = {
        asked = true
        bars = true
    }
    val turn: (Boolean) -> Unit = { right ->
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            if (reading.isStrip) {
                if (reading.page(back = !right)) turned() else showBars()
            } else if (reading.canTurn(right)) {
                turned()
                reading.turn(right, animate)
            } else {
                reading.settle(animate)
                // The bars have the way to the next volume, and back.
                showBars()
            }
        }
    }
    val go: (Boolean) -> Unit = { forward -> turn(forward != reading.rightToLeft) }
    val toggleBars = {
        asked = true
        bars = !bars
    }
    val openText: (Int, Int, Int) -> Unit = open@{ page, number, offset ->
        val words = reading.words[page] ?: return@open
        val bubble = words.bubbles.getOrNull(number) ?: return@open
        val place = reading.places().firstOrNull { it.page == page } ?: return@open
        val at = IntArray(2).also(view::getLocationInWindow)
        lookup.open(page, number, bubble.text, offset, reading.language, onScreen(place, reading.scaleOf(place), bubble.rect).translate(at[0].toFloat(), at[1].toFloat()))
    }
    val leavePanel = {
        turned()
        scope.launch { reading.withdraw(animate) }
        Unit
    }
    BackHandler(reading.nearPanel) { leavePanel() }
    BackHandler(sheet != null) { sheet = null }

    DisposableEffect(keyInput, reading) { onDispose { keyInput.handle = null } }
    SideEffect {
        keyInput.handle = keys@{ event ->
            if (lookup.state.visible || lookup.card != null || sheet == ComicSheet.View) return@keys false
            if (sheet != null && view.findFocus()?.onCheckIsTextEditor() == true) return@keys false
            val plain = KeyEvent.metaStateHasNoModifiers(event.metaState)
            val custom = shortcuts.entries.firstOrNull { (cmd, key) -> key != null && key != cmd.default && key.matches(event) }?.key
            val hardware = if (eink.hardwareKeysEnabled && plain) resolveEInkHardwareKey(event.keyCode, eink.swapHardwareKeys) else null
            val sideways = plain && custom == null && hardware == null &&
                (event.keyCode == KeyEvent.KEYCODE_DPAD_LEFT || event.keyCode == KeyEvent.KEYCODE_DPAD_RIGHT)
            val command = custom ?: hardware ?: shortcuts.entries.firstOrNull { (cmd, key) -> key != null && key == cmd.default && key.matches(event) }?.key
            val step = if (command != null || !plain) null else when (event.keyCode) {
                KeyEvent.KEYCODE_PAGE_DOWN, KeyEvent.KEYCODE_DPAD_DOWN -> true
                KeyEvent.KEYCODE_PAGE_UP, KeyEvent.KEYCODE_DPAD_UP -> false
                else -> null
            }
            if (!sideways && command == null && step == null) return@keys false
            if (event.action != KeyEvent.ACTION_DOWN) return@keys true
            when {
                sideways -> turn(event.keyCode == KeyEvent.KEYCODE_DPAD_RIGHT)
                step != null -> go(step)
                command == ReaderCommand.Next || command == ReaderCommand.TtsPlayPause -> go(true)
                command == ReaderCommand.Previous -> go(false)
                event.repeatCount > 0 -> Unit
                command == ReaderCommand.Contents -> sheet = if (sheet == ComicSheet.Text) null else ComicSheet.Text
                command == ReaderCommand.Controls -> toggleBars()
                command == ReaderCommand.OpenSettings -> sheet = ComicSheet.View
                command == ReaderCommand.Dismiss -> if (sheet != null) sheet = null else if (reading.nearPanel) leavePanel() else onBack()
                command in setOf(ReaderCommand.GoHome, ReaderCommand.GoLibrary, ReaderCommand.GoReadingPath, ReaderCommand.GoStats, ReaderCommand.OpenBook) -> onBack()
            }
            true
        }
    }

    Row(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxHeight()) {
            ComicStage(
                reading, lookup, eink, animate, spoken,
                decoration = remember(model.settingsVersion) { loadVocabHighlightDecoration(view.context.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)) },
                onTurn = turn, onBars = toggleBars, onMoved = turned, onText = openText,
            )
            val broken = reading.shown.firstNotNullOfOrNull { page -> reading.broken[page]?.let { page to it } }
            if (broken != null) {
                Column(Modifier.align(Alignment.Center).padding(32.dp).background(p.mantle, RoundedCornerShape(12.dp)).padding(16.dp)) {
                    Text("Page ${broken.first + 1} could not be opened", color = p.text, style = MaterialTheme.typography.titleSmall)
                    Text(broken.second, color = p.muted, style = MaterialTheme.typography.bodySmall)
                }
            }
            if (!BuildConfig.EREADER_BUILD && reading.reading?.let { it in reading.shown } == true) {
                LinearProgressIndicator(
                    Modifier.align(Alignment.TopCenter).fillMaxWidth()
                        .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Top)),
                    color = p.accent, trackColor = Color.Transparent,
                )
            }
            Bars(bars, animate, Modifier.align(Alignment.TopCenter)) {
                TopBar(reading, sheet, onBack = onBack, onSheet = { sheet = if (sheet == it) null else it })
            }
            Column(Modifier.align(Alignment.BottomCenter), horizontalAlignment = Alignment.CenterHorizontally) {
                if (reading.needsEngine && !later && ocr != null && ocr != LtpModelState.Ready && sheet == null) {
                    EngineCard(ocr, reading.downloadSize, onDownload = model::downloadComicOcr, onLater = { later = true })
                }
                Bars(bars, animate, Modifier) {
                    Column { BottomBar(reading, onOpen = onOpen, onJump = {
                        reading.jump(it)
                        lookup.close()
                        refresh.recordTurn(eink, chapterChanged = false, leftIllustration = false, view = view)
                    }) }
                }
            }
            ComicLookupPopup(lookup, reading.comic.id, reading.comic.title, reading.language, model, app, picture = reading::cardPicture)
            EInkFullRefreshOverlay(refresh.flashNonce)
        }
        if (wide && sheet == ComicSheet.Text) {
            Column(
                Modifier.width(340.dp).fillMaxHeight().background(p.mantle)
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.End)),
            ) { TextPanel(reading) { sheet = null } }
        }
    }
    if (sheet == ComicSheet.View) {
        // Never half open: Back does nothing in a sheet that became lower than half the screen.
        val state = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded))
        YeduSheetWithState(close = { sheet = null }, sheetState = state, color = p.mantle, scrimColor = Color.Transparent) {
            ViewSheet(reading, eink, model.comicTime, model::updateEInkSettings)
        }
    }
    if (sheet == ComicSheet.Text && !wide) {
        val state = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.PartiallyExpanded, SheetValue.Expanded))
        YeduSheetWithState(close = { sheet = null }, sheetState = state, color = p.mantle, scrimColor = Color.Transparent) {
            Column(Modifier.fillMaxHeight()) { TextPanel(reading, onClose = null) }
        }
    }
}

@Composable
internal fun rememberTouchExploration(): Boolean {
    val manager = LocalContext.current.getSystemService(AccessibilityManager::class.java)
    var on by remember { mutableStateOf(manager?.isTouchExplorationEnabled == true) }
    DisposableEffect(manager) {
        val listener = AccessibilityManager.TouchExplorationStateChangeListener { on = it }
        manager?.addTouchExplorationStateChangeListener(listener)
        onDispose { manager?.removeTouchExplorationStateChangeListener(listener) }
    }
    return on
}

private fun onScreen(place: PlacedPage, scale: Float, r: ComicRect) =
    Rect(place.x0 + r.x0 * scale, place.y0 + r.y0 * scale, place.x0 + r.x1 * scale, place.y0 + r.y1 * scale)

// ----- the pages

@Composable
private fun ComicStage(
    reading: ComicReading,
    lookup: ComicLookup,
    eink: EInkSettings,
    animate: Boolean,
    spoken: Boolean,
    decoration: VocabularyDecoration,
    onTurn: (Boolean) -> Unit,
    onBars: () -> Unit,
    onMoved: () -> Unit,
    onText: (Int, Int, Int) -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val config = LocalViewConfiguration.current
    val density = LocalDensity.current
    val turn by rememberUpdatedState(onTurn)
    val toggle by rememberUpdatedState(onBars)
    val moved by rememberUpdatedState(onMoved)
    val text by rememberUpdatedState(onText)
    val zones by rememberUpdatedState(eink)
    val contrast = reading.settings.contrast
    val paint = remember(contrast, eink.grayscaleImages) {
        Paint(Paint.FILTER_BITMAP_FLAG or Paint.DITHER_FLAG).apply {
            if (eink.grayscaleImages) colorFilter = greyLevels(contrast)
        }
    }
    val page = "Page ${pageLabel(reading)}"
    Canvas(
        Modifier.fillMaxSize()
            .onSizeChanged { reading.resize(it.toSize()) }
            .semantics {
                contentDescription = page
                customActions = listOf(
                    CustomAccessibilityAction("Next page") { turn(!reading.rightToLeft); true },
                    CustomAccessibilityAction("Previous page") { turn(reading.rightToLeft); true },
                    CustomAccessibilityAction("Show or hide the controls") { toggle(); true },
                )
            }
            .pointerInput(reading) {
                var fling: Job? = null
                val fast = 700 * density.density
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = true)
                    val stopped = fling?.isActive == true
                    fling?.cancel()
                    val tracker = VelocityTracker().apply { addPosition(down.uptimeMillis, down.position) }
                    var total = Offset.Zero
                    var dragging = false
                    var turning = false
                    var pinched = false
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Main)
                        val pressed = event.changes.count { it.pressed }
                        if (pressed >= 2) {
                            pinched = true
                            if (turning) {
                                turning = false
                                scope.launch(start = CoroutineStart.UNDISPATCHED) { reading.settle(false) }
                            }
                            val zoom = event.calculateZoom()
                            if (zoom != 1f) reading.zoom(zoom, event.calculateCentroid(useCurrent = false))
                            reading.drag(event.calculatePan())
                            event.changes.forEach { it.consume() }
                            continue
                        }
                        val change = event.changes.firstOrNull { it.id == down.id } ?: event.changes.first()
                        if (pressed == 0) break
                        if (pinched) {
                            change.consume()
                            continue
                        }
                        tracker.addPosition(change.uptimeMillis, change.position)
                        val by = change.positionChange()
                        total += by
                        if (!dragging && total.getDistance() > config.touchSlop) {
                            dragging = true
                            // Sideways where the page itself cannot go: the page is turned.
                            turning = !reading.isStrip && abs(total.x) > abs(total.y) && abs(reading.drag(Offset(total.x, 0f)).x) > abs(total.x) / 2
                            if (reading.isStrip) lookup.close()
                        }
                        if (dragging) {
                            change.consume()
                            if (BuildConfig.EREADER_BUILD && !reading.zoomed) continue
                            if (turning) {
                                val away = reading.shift.value + by.x
                                val free = if (away == 0f) true else reading.canTurn(right = away < 0f)
                                val to = if (free) away else reading.shift.value + by.x / 4
                                scope.launch(start = CoroutineStart.UNDISPATCHED) { reading.shift.snapTo(to) }
                            } else reading.drag(by)
                        }
                    }
                    val speed = tracker.calculateVelocity()
                    when {
                        pinched -> reading.keepSettings()
                        BuildConfig.EREADER_BUILD && dragging && !reading.zoomed -> {
                            if (reading.isStrip) {
                                if (abs(total.y) > abs(total.x)) turn(total.y < 0f)
                            } else if (abs(total.x) > abs(total.y)) turn(total.x < 0f)
                        }
                        turning -> {
                            val away = reading.shift.value
                            val right = away < 0f
                            val enough = abs(away) > size.width * 0.25f || abs(speed.x) > fast && (speed.x < 0f) == right
                            if (enough && away != 0f) turn(right)
                            else scope.launch(start = CoroutineStart.UNDISPATCHED) { reading.settle(animate) }
                        }
                        dragging && animate -> fling = scope.launch {
                            val fast2 = Offset(speed.x, speed.y)
                            var last = 0f
                            // Along the way the finger went.
                            val way = fast2.getDistance().takeIf { it > 50f } ?: return@launch
                            AnimationState(0f, way).animateDecay(splineBasedDecay(density)) {
                                val by = value - last
                                last = value
                                val left = reading.drag(fast2 / way * by)
                                if (left.getDistance() > abs(by) * 0.99f && by != 0f) cancelAnimation()
                            }
                        }
                        dragging || stopped -> Unit
                        else -> {
                            val at = down.position
                            val hit = reading.textAt(at)
                            if (lookup.state.visible && hit == null) return@awaitEachGesture lookup.close()
                            if (hit != null) return@awaitEachGesture text(hit.first, hit.second, hit.third)
                            // Zoomed in, a second tap always goes back to whole pages.
                            val zoomed = reading.zoomed || reading.nearPanel
                            val reset = {
                                moved()
                                scope.launch { reading.resetZoom(animate) }
                                Unit
                            }
                            if (reading.nearPanel) {
                                moved()
                                scope.launch { reading.withdraw(animate) }
                                if (tappedAgain(config.doubleTapTimeoutMillis)) reset()
                                return@awaitEachGesture
                            }
                            if (zoomed && tappedAgain(config.doubleTapTimeoutMillis)) return@awaitEachGesture reset()
                            val side = if (reading.zoomed) null else side(at, Size(size.width.toFloat(), size.height.toFloat()), zones, reading)
                            // Taps at the top and the bottom are for the bars.
                            val inside = at.y in size.height * 0.08f..size.height * 0.92f
                            val panel = if (inside && side == null) reading.panelAt(at) else null
                            if (panel != null) {
                                moved()
                                scope.launch { reading.approach(panel, animate) }
                                return@awaitEachGesture
                            }
                            if (side != null) return@awaitEachGesture turn(side)
                            if (!zoomed && tappedAgain(config.doubleTapTimeoutMillis)) reading.toggleZoom(at) else toggle()
                        }
                    }
                }
            },
    ) {
        for (place in reading.places()) drawPage(place, reading, lookup, paint, p, decoration)
    }
    if (spoken) SpokenBubbles(reading, text)
}

/** Waits for the second tap of a double tap, until its finger is up. */
private suspend fun AwaitPointerEventScope.tappedAgain(within: Long): Boolean {
    val second = withTimeoutOrNull(within) { awaitFirstDown() } ?: return false
    second.consume()
    do {
        val event = awaitPointerEvent()
        event.changes.forEach { it.consume() }
    } while (event.changes.any { it.pressed })
    return true
}

/** The side that was tapped to turn, `true` for right: only with tap zones, or a tap for a word could turn the page. */
private fun side(at: Offset, size: Size, eink: EInkSettings, reading: ComicReading): Boolean? {
    if (!eink.tapZonesEnabled) return null
    val forward = !reading.rightToLeft
    return when (resolveEInkTapZone(at.x, at.y, size.width, size.height, reading.rightToLeft, eink.tapZonePreset)) {
        EInkTapAction.Previous -> !forward
        EInkTapAction.Next -> forward
        EInkTapAction.ToggleControls -> null
    }
}

private fun greyLevels(contrast: Int): ColorMatrixColorFilter {
    val grey = ColorMatrix().apply { setSaturation(0f) }
    val by = 1.12f + contrast * 0.14f
    val shift = -14f - contrast * 0.14f * 128f
    grey.postConcat(
        ColorMatrix(floatArrayOf(by, 0f, 0f, 0f, shift, 0f, by, 0f, 0f, shift, 0f, 0f, by, 0f, shift, 0f, 0f, 0f, 1f, 0f)),
    )
    return ColorMatrixColorFilter(grey)
}

private fun DrawScope.drawPage(
    place: PlacedPage, reading: ComicReading, lookup: ComicLookup, paint: Paint, p: YeduPalette, decoration: VocabularyDecoration,
) {
    if (place.y1 < 0f || place.y0 > size.height || place.x1 < 0f || place.x0 > size.width) return
    val left = place.x0.roundToInt().toFloat()
    val right = place.x1.roundToInt().toFloat()
    val picture = reading.pictures[place.page]
    val height = place.y1 - place.y0
    // Paper until the picture is there, so nothing flashes.
    if (picture == null || picture.tiles.size < picture.count) {
        drawRect(p.surface, Offset(left, place.y0), Size(right - left, height))
        if (BuildConfig.EREADER_BUILD) inkFrame(Offset(left, place.y0), Size(right - left, height), 1.dp.toPx(), p.border)
    }
    if (picture != null) {
        val step = height * picture.rows / picture.height
        for (i in 0 until picture.count) {
            // Whole pixels, so no line shows between two tiles.
            val top = (place.y0 + i * step).roundToInt().toFloat()
            val bottom = minOf(place.y1, place.y0 + (i + 1) * step).roundToInt().toFloat()
            if (bottom < 0f || top > size.height) continue
            val tile: Bitmap = picture.tiles[i] ?: continue
            drawContext.canvas.nativeCanvas.drawBitmap(tile, null, RectF(left, top, right, bottom), paint)
        }
    }
    val words = reading.words[place.page] ?: return
    val scale = reading.scaleOf(place)
    val selected = reading.selected
    if (selected?.first == place.page) {
        words.bubbles.getOrNull(selected.second)?.let {
            val r = onScreen(place, scale, it.rect).inflate(5.dp.toPx())
            val round = CornerRadius(8.dp.toPx())
            drawRoundRect(p.accent.tint(0.16f), r.topLeft, r.size, round)
            drawRoundRect(p.accent, r.topLeft, r.size, round, style = Stroke(2.dp.toPx()))
        }
    }
    val at = { r: ComicRect -> onScreen(place, scale, r) }
    drawLookedUp(lookup.rects(place.page, words), p, at)
    if (reading.settings.words) drawMarks(words.marks, p, decoration, onPaper = !p.dark, at)
}

/** The word whose entry is open. */
internal fun DrawScope.drawLookedUp(rects: List<ComicRect>, p: YeduPalette, place: (ComicRect) -> Rect) {
    for (rect in rects) {
        val r = place(rect).inflate(1.5.dp.toPx())
        if (BuildConfig.EREADER_BUILD) drawRoundRect(p.accent, r.topLeft, r.size, CornerRadius(4.dp.toPx()), Stroke(2.5.dp.toPx()))
        else drawRoundRect(p.accent.copy(alpha = 0.36f), r.topLeft, r.size, CornerRadius(4.dp.toPx()))
    }
}

internal fun DrawScope.drawMarks(
    marks: List<ComicMark>, p: YeduPalette, decoration: VocabularyDecoration, onPaper: Boolean, place: (ComicRect) -> Rect,
) {
    for (mark in marks) {
        val color = if (BuildConfig.EREADER_BUILD) Color.Black else p.wordColors[mark.mark.ordinal]
        for (rect in mark.rects) {
            val r = place(rect)
            if (r.bottom < 0f || r.top > size.height) continue
            if (decoration == VocabularyDecoration.Background && !BuildConfig.EREADER_BUILD) {
                drawRect(color.copy(alpha = if (onPaper) 0.28f else 0.34f), r.topLeft, r.size)
                continue
            }
            // Beside a column of text, under a row.
            val thick = ((if (mark.vertical) r.width else r.height) * 0.14f).coerceIn(2.dp.toPx(), 5.dp.toPx())
            val at = if (mark.vertical) Offset(r.right - thick * 0.25f, r.top) else Offset(r.left, r.bottom - thick * 0.25f)
            val area = if (mark.vertical) Size(thick, r.height) else Size(r.width, thick)
            drawRoundRect(color.soft(0.95f), at, area, CornerRadius(thick / 2f))
        }
    }
}

/** The text of the page for TalkBack, each bubble where it is and in reading order. */
@Composable
private fun SpokenBubbles(reading: ComicReading, onText: (Int, Int, Int) -> Unit) {
    val density = LocalDensity.current
    Box(Modifier.fillMaxSize().semantics { isTraversalGroup = true }) {
        var order = 0f
        for (place in reading.places()) {
            val words = reading.words[place.page] ?: continue
            words.bubbles.forEachIndexed { i, bubble ->
                val r = onScreen(place, reading.scaleOf(place), bubble.rect)
                val index = order++
                Box(
                    Modifier.offset { IntOffset(r.left.roundToInt(), r.top.roundToInt()) }
                        .size(with(density) { r.width.toDp() }, with(density) { r.height.toDp() })
                        .semantics {
                            contentDescription = bubble.text
                            traversalIndex = index
                        }
                        .clickable(onClickLabel = "Look up the first word") { onText(place.page, i, 0) },
                )
            }
        }
    }
}

// ----- bars

private fun pageLabel(reading: ComicReading): String {
    val shown = reading.shown
    return if (reading.isStrip || shown.first == shown.last) "${reading.page + 1} / ${reading.count}"
    else "${shown.first + 1}–${shown.last + 1} / ${reading.count}"
}

@Composable
internal fun readerOverlayBarInsets(top: Boolean): WindowInsets =
    WindowInsets.systemBarsIgnoringVisibility
        .union(WindowInsets.displayCutout)
        .only(WindowInsetsSides.Horizontal + if (top) WindowInsetsSides.Top else WindowInsetsSides.Bottom)

@Composable
internal fun Bars(shown: Boolean, animate: Boolean, modifier: Modifier, content: @Composable () -> Unit) {
    if (!animate || BuildConfig.EREADER_BUILD) {
        if (shown) Box(modifier) { content() }
        return
    }
    AnimatedVisibility(
        shown,
        modifier,
        enter = fadeIn(tween(READER_BARS_FADE_MS, easing = FastOutSlowInEasing)),
        exit = fadeOut(tween(READER_BARS_FADE_MS, easing = FastOutSlowInEasing)),
    ) { content() }
}

internal fun barColor(p: YeduPalette) = if (BuildConfig.EREADER_BUILD) p.base else p.mantle.copy(alpha = 0.97f)

@Composable
private fun TopBar(reading: ComicReading, sheet: ComicSheet?, onBack: () -> Unit, onSheet: (ComicSheet) -> Unit) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth().background(barColor(p)).pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }) {
        Row(
            Modifier.windowInsetsPadding(readerOverlayBarInsets(top = true)).padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            GlyphButton(Glyph.Back, "Back", onClick = onBack)
            Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                val named = reading.comic.volume.isNotEmpty() && reading.comic.series.isNotEmpty()
                Text(if (named) reading.comic.series else reading.comic.title, color = p.text, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                reading.comic.volume.takeIf { it.isNotEmpty() }?.let {
                    Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1)
                }
            }
            GlyphToggle(if (reading.settings.words) Glyph.MarkUnknown else Glyph.Hidden, reading.settings.words, "Mark unknown words") {
                reading.set(reading.settings.copy(words = !reading.settings.words))
            }
            GlyphToggle(Glyph.TextFile, sheet == ComicSheet.Text, "Text on this page") { onSheet(ComicSheet.Text) }
            GlyphToggle(Glyph.PageLayout, sheet == ComicSheet.View, "Pages, direction and size") { onSheet(ComicSheet.View) }
        }
        BarEdge(p)
    }
}

@Composable
internal fun BarEdge(p: YeduPalette) = Box(Modifier.fillMaxWidth().height(1.dp).background(p.border))

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BottomBar(reading: ComicReading, onOpen: (String) -> Unit, onJump: (Int) -> Unit) {
    val p = LocalYedu.current
    val last = max(1, reading.count - 1).toFloat()
    var held by remember { mutableStateOf<Float?>(null) }
    val value = held ?: reading.page.toFloat().coerceAtMost(last)
    BarEdge(p)
    Row(
        Modifier.fillMaxWidth().background(barColor(p)).pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }
            .windowInsetsPadding(readerOverlayBarInsets(top = false))
            .padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (reading.count > 1) {
            CompositionLocalProvider(LocalLayoutDirection provides if (reading.rightToLeft) LayoutDirection.Rtl else LayoutDirection.Ltr) {
                YeduSlider(
                    state = rememberSyncedSliderState(value, 0f..last),
                    step = 1f,
                    onValueChange = { held = it },
                    onValueChangeFinished = {
                        held?.let { onJump(it.roundToInt()) }
                        held = null
                    },
                    modifier = Modifier.weight(1f).semantics { contentDescription = "Page" },
                )
            }
        }
        Text(
            held?.let { "${it.roundToInt() + 1} / ${reading.count}" } ?: pageLabel(reading),
            color = p.text, style = MaterialTheme.typography.labelLarge, maxLines = 1,
        )
        val next = reading.next
        if (next != null && reading.atEnd) Button({ onOpen(next.id) }) { Text("Next volume") }
    }
}

@Composable
internal fun EngineCard(
    state: LtpModelState, size: String, onDownload: () -> Unit, onLater: () -> Unit, title: String = "Look up words in this comic",
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(16.dp)
    Column(
        Modifier.navigationBarsPadding().padding(12.dp).widthIn(max = 460.dp).clip(shape).background(p.mantle)
            .border(1.dp, p.border, shape).pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }.padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(title, color = p.text, style = MaterialTheme.typography.titleMedium)
        Text(
            (state as? LtpModelState.Failed)?.message
                ?: "Download the text reader ($size). It works offline and nothing leaves your phone.",
            color = if (state is LtpModelState.Failed) p.red else p.muted, style = MaterialTheme.typography.bodyMedium,
        )
        if (state is LtpModelState.Downloading) {
            LinearProgressIndicator(progress = { state.fraction }, Modifier.fillMaxWidth(), color = p.accent, trackColor = if (BuildConfig.EREADER_BUILD) p.base else p.border)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onDownload, enabled = state !is LtpModelState.Downloading) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (state !is LtpModelState.Downloading) Symbol(Glyph.Download, p.onAccent, 18)
                    Text(if (state is LtpModelState.Downloading) "Downloading…" else "Download")
                }
            }
            TextButton(onLater) { Text(if (state is LtpModelState.Downloading) "Hide" else "Not now") }
        }
    }
}

// ----- sheets

@Composable
private fun <T> Choice(label: String, options: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, color = LocalYedu.current.muted, style = MaterialTheme.typography.labelLarge)
        if (options.size in 2..4 && options.sumOf { it.second.length } <= 44) {
            YeduSegmentedControl(
                options = options.map { it.first },
                selectedOption = chosen,
                label = { v -> options.firstOrNull { it.first == v }?.second.orEmpty() },
                onSelect = onChoose,
            )
        } else {
            ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                options.forEach { (value, name) -> FilterChip(value == chosen, { onChoose(value) }, { Text(name, maxLines = 1) }) }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ViewSheet(reading: ComicReading, eink: EInkSettings, time: ComicTime, onEInk: ((EInkSettings) -> EInkSettings) -> Unit) {
    val p = LocalYedu.current
    val comic = reading.comic
    PagedColumn(
        modifier = Modifier.fillMaxWidth(),
        inner = Modifier.padding(horizontal = 20.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Choice("Pages", ComicMode.entries.map { it to it.label }, reading.mode) { reading.change(comic.copy(mode = it.tag)) }
        if (!reading.isStrip) {
            Choice("Direction", listOf(false to "Left to right", true to "Right to left"), comic.rightToLeft) {
                reading.turnPages(it)
            }
        }
        if (reading.mode == ComicMode.Spread) {
            Row(
                Modifier.fillMaxWidth().toggleable(comic.shift, role = Role.Switch) { reading.change(comic.copy(shift = it)) }.padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("First page alone", Modifier.weight(1f), color = p.text)
                YeduSwitch(comic.shift, onCheckedChange = null)
            }
        }
        if (!reading.isStrip) {
            Choice("Fit", listOf("page" to "Page", "width" to "Width", "height" to "Height", "original" to "Original"), reading.settings.fit) {
                reading.set(reading.settings.copy(fit = it))
            }
        } else if (LocalWindowSizeClass.current.widthClass != YeduWidthClass.Compact) {
            Text("Size · ${(reading.settings.stripZoom * 100).roundToInt()}%", color = p.muted, style = MaterialTheme.typography.labelLarge)
            var size by remember { mutableFloatStateOf(reading.settings.stripZoom.coerceIn(0.5f, 2f)) }
            YeduSlider(
                state = rememberSyncedSliderState(size, 0.5f..2f),
                onValueChange = { size = it },
                onValueChangeFinished = { reading.set(reading.settings.copy(stripZoom = size)) },
            )
        }
        val visCodes = LocalVisibleLangCodes.current
        val readerComicLangs = remember(visCodes, reading.language) {
            visibleBookLanguages(visCodes, listOf(reading.language.dictCode), BookLanguage.entries)
        }
        Choice("Language", readerComicLangs.map { it to it.label }, reading.language, reading::readIn)
        if (eink.grayscaleImages) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                val contrast = reading.settings.contrast
                Text("Contrast", Modifier.weight(1f), color = p.text)
                OutlinedButton({ reading.set(reading.settings.copy(contrast = contrast - 1)) }, enabled = contrast > -5) {
                    Symbol(Glyph.Remove, if (contrast > -5) p.text else p.muted.copy(alpha = 0.45f), 18)
                }
                Text(if (contrast > 0) "+$contrast" else "$contrast", color = p.text)
                OutlinedButton({ reading.set(reading.settings.copy(contrast = contrast + 1)) }, enabled = contrast < 5) {
                    Symbol(Glyph.Add, if (contrast < 5) p.text else p.muted.copy(alpha = 0.45f), 18)
                }
            }
        }
        if (BuildConfig.EREADER_BUILD) {
            Choice("Full refresh", listOf(0 to "Off", 5 to "Every 5 pages", 10 to "Every 10", 20 to "Every 20"), eink.fullRefreshCadence) { n ->
                onEInk { it.copy(fullRefreshCadence = n) }
            }
        }
        ComicTimeRow(time)
    }
}

/** The page's text to read, select and correct. [onClose] is `null` in a sheet. */
@Composable
private fun ColumnScope.TextPanel(reading: ComicReading, onClose: (() -> Unit)?) {
    val p = LocalYedu.current
    val clipboard = LocalContext.current.getSystemService(android.content.ClipboardManager::class.java)
    val copy = { text: String -> clipboard?.setPrimaryClip(android.content.ClipData.newPlainText("Comic text", text)) ?: Unit }
    var editing by remember(reading.language) { mutableStateOf<Pair<Int, String>?>(null) }
    val shown = reading.shown.toList()
    val pages = shown.mapNotNull { page -> reading.words[page]?.let { page to it } }
    Row(Modifier.padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Text on this page", Modifier.weight(1f), color = p.text, style = MaterialTheme.typography.titleMedium)
        GlyphButton(Glyph.Copy, "Copy it all", enabled = pages.any { it.second.bubbles.isNotEmpty() }) {
            copy(pages.flatMap { it.second.bubbles }.joinToString("\n") { it.text })
        }
        if (onClose != null) GlyphButton(Glyph.Close, "Close", onClick = onClose)
    }
    Text(
        when {
            pages.any { it.second.bubbles.isNotEmpty() } ->
                (if (reading.hasGivenText) "From this comic’s Mokuro file." else if (reading.language == BookLanguage.Japanese) "Read with PP-OCRv6 Manga." else "Read with PP-OCRv6.") +
                    " Tap a line to find it in the picture. Edits are kept for this page."
            pages.size == shown.size -> "There is no text on this page."
            reading.needsEngine -> "The text reader is not downloaded."
            reading.problem != null -> "The text could not be read: ${reading.problem}"
            else -> "Reading the text…"
        },
        Modifier.padding(horizontal = 20.dp).padding(bottom = 8.dp), color = p.muted, style = MaterialTheme.typography.bodySmall,
    )
    PagedLazyColumn(
        modifier = Modifier.weight(1f, fill = onClose != null),
    ) {
        for ((page, words) in pages) {
            if (shown.size > 1) item("page $page") {
                Text("Page ${page + 1}", Modifier.padding(horizontal = 20.dp, vertical = 6.dp), color = p.muted, style = MaterialTheme.typography.labelLarge)
            }
            items(words.bubbles.size, key = { "$page ${words.bubbles[it].key}" }) { i ->
                val bubble = words.bubbles[i]
                BubbleRow(
                    i + 1, bubble,
                    selected = reading.selected == page to i,
                    editing = editing == page to bubble.key,
                    onSelect = { reading.selected = if (reading.selected == page to i) null else page to i },
                    onEdit = {
                        editing = if (it) page to bubble.key else null
                        if (it) reading.selected = page to i
                    },
                    onSave = { text ->
                        editing = null
                        if (text != bubble.text) reading.correct(page, bubble, text)
                    },
                    onUndo = {
                        editing = null
                        reading.correct(page, bubble, null)
                    },
                )
            }
        }
    }
}

@Composable
private fun BubbleRow(
    number: Int, bubble: ComicBubble, selected: Boolean, editing: Boolean,
    onSelect: () -> Unit, onEdit: (Boolean) -> Unit, onSave: (String) -> Unit, onUndo: () -> Unit,
) {
    val p = LocalYedu.current
    Column(
        Modifier.fillMaxWidth().background(if (selected) p.accent.tint(0.14f) else Color.Transparent).inkEdge(RectangleShape, selected)
            .clickable(onClickLabel = "Find it in the picture", onClick = onSelect).padding(start = 20.dp, end = 8.dp, top = 4.dp, bottom = 4.dp),
    ) {
        if (editing) {
            var text by remember(bubble.key) { mutableStateOf(bubble.text) }
            OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().padding(end = 12.dp), label = { Text("Corrected text") })
            Row {
                TextButton({ onSave(text.trim()) }, enabled = text.isNotBlank()) { Text("Save") }
                TextButton({ onEdit(false) }) { Text("Cancel") }
            }
            return@Column
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("$number", Modifier.width(28.dp), color = p.muted, style = MaterialTheme.typography.labelMedium)
            Column(Modifier.weight(1f)) {
                SelectionContainer { Text(bubble.text, color = p.text, style = MaterialTheme.typography.bodyLarge) }
                if (bubble.corrected) Text("Edited", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            if (bubble.corrected) GlyphButton(Glyph.Undo, "Use the text that was read", onClick = onUndo)
            GlyphButton(Glyph.Edit, "Correct this text") { onEdit(true) }
        }
    }
}
