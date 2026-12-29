package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.view.KeyEvent
import android.webkit.MimeTypeMap
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.onPreInterceptKeyBeforeSoftKeyboard
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import androidx.core.net.toUri
import io.github.caocaochan.hanstat.readerbridge.ReviewWhat
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import kotlinx.coroutines.delay

// Review: one card after the other. The desktop's twin is src/desktop/views/review/study.rs.

private val FLAGS = listOf("No flag", "Red", "Orange", "Green", "Blue", "Pink", "Turquoise", "Purple")

/** What of the rest of 夜读 a round leads to. */
internal class ReviewWays(
    /** The book to go on with, and how. */
    val book: LibraryBook?, val read: (LibraryBook) -> Unit,
    /** Where a word was found. False: the book isn't here. */
    val source: (CardSource, String) -> Boolean,
)

@Composable
internal fun ReviewStudyScreen(
    tab: ReviewTab, round: ReviewRound, keys: ReaderKeyInput, ways: ReviewWays, modifier: Modifier = Modifier,
    /** What the system draws over: only the card stays clear of it. */
    edges: WindowInsets = WindowInsets(0),
) {
    val p = LocalYedu.current
    BackHandler { tab.leave() }
    Box(modifier.fillMaxSize().background(if (p.isEInk) p.base else p.mantle)) {
        when (round.view.step) {
            RoundStep.Done -> Finished(tab, round, ways, Modifier.windowInsetsPadding(edges))
            RoundStep.Failed -> Column(Modifier.fillMaxSize().windowInsetsPadding(edges).padding(32.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
                Symbol(Glyph.Warning, p.red, 28)
                Text("Studying stopped", style = MaterialTheme.typography.titleMedium)
                Text(round.view.error, color = p.muted, textAlign = TextAlign.Center)
                ReviewButton("Back to decks") { tab.leave() }
            }
            else -> key(round) { Studying(tab, round, keys, ways, edges) }
        }
    }
}

@Composable
private fun BoxScope.Studying(tab: ReviewTab, round: ReviewRound, keys: ReaderKeyInput, ways: ReviewWays, edges: WindowInsets) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val model = tab.model
    val still = BuildConfig.EREADER_BUILD || !LocalYeduMotion.current.enabled
    val scope = rememberCoroutineScope()
    val card = round.card
    val state = round.state
    var menu by remember { mutableStateOf(false) }
    var tagging by remember { mutableStateOf(false) }
    var typoOpen by remember { mutableStateOf(false) }
    var typoPart by remember { mutableStateOf(CardPart.Word) }
    var typoDeckScope by remember { mutableStateOf<Long?>(null) }

    val lookup = remember { ComicLookup(model, scope) }
    var corner by remember { mutableStateOf(Offset.Zero) }
    LaunchedEffect(round.turn, state.answered) { lookup.close(); menu = false; tagging = false }
    val marks = lookup.state.highlightRangesFor(0)
    LaunchedEffect(state, marks) { state.marked = lookup.chapter.paragraphs.firstOrNull()?.takeIf { marks.isNotEmpty() }?.let { it to marks } }

    val refresh = remember { EInkRefreshState() }
    val screen = LocalView.current
    val cardTurn = round.turn shr 16
    LaunchedEffect(cardTurn) {
        if (BuildConfig.EREADER_BUILD && cardTurn > 1uL) {
            val cadence = model.einkSettings.fullRefreshCadence.takeIf { it in 1..10 } ?: 10
            refresh.recordTurn(
                model.einkSettings.copy(fullRefreshCadence = cadence),
                chapterChanged = false,
                leftIllustration = false,
                view = screen,
            )
        }
    }

    val forward = { if (state.answered) round.answer(3) else round.showAnswer() }
    val source = {
        val at = round.view.source
        if (at == null) tab.notice = "This card is not from a book" to null
        else if (!ways.source(at, round.view.word)) tab.notice = "This book is not in your Library" to null
    }
    val video: (File) -> Unit = { if (!openVideo(context, it)) tab.notice = "No app can play this video" to null }
    val act = remember(round) {
        CardActions(
            play = { round.play(it, video) },
            link = { to -> if (to.startsWith("https://") || to.startsWith("http://")) runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, to.toUri())) } },
            enlarge = { round.enlarged = it },
            entered = { round.showAnswer() },
            look = { text, at, place ->
                lookup.open(0, 0, text, at, round.card?.language ?: BookLanguage.Simplified, place.translate(-corner), tab.deckName(round.view.deck))
            },
            beside = { if (lookup.state.visible) lookup.close() else if (!round.state.answered) round.showAnswer() },
        )
    }

    val press by rememberUpdatedState { code: Int, ctrl: Boolean, src: Int ->
        val typing = card?.expects != null && !state.answered
        // The page buttons mean the same as in the reader, also when they are swapped there.
        val page = model.einkSettings.takeIf { it.hardwareKeysEnabled && !ctrl && code != KeyEvent.KEYCODE_SPACE }?.let { resolveEInkHardwareKey(code, it.swapHardwareKeys) }
        if (card == null || typing && code !in listOf(KeyEvent.KEYCODE_PAGE_DOWN, KeyEvent.KEYCODE_PAGE_UP)) false
        else if (page != null) { if (page == ReaderCommand.Next) forward() else round.answer(1); true }
        else {
            val padBtn = gamepadButtonName(code, src)
            if (padBtn != null) {
                val rulesJson = (tab.rules ?: tab.summary?.rules ?: org.json.JSONObject()).toString()
                val action = io.github.caocaochan.hanstat.readerbridge.reviewControllerResolve(
                    rulesJson,
                    padBtn,
                    state.answered,
                    tab.summary?.four == true,
                )
                when (action) {
                    "show_or_good" -> { forward(); true }
                    "again" -> { round.answer(1); true }
                    "hard" -> { round.answer(2); true }
                    "good" -> { round.answer(3); true }
                    "easy" -> { round.answer(4); true }
                    "undo" -> { round.undo(); true }
                    "play_audio" -> { round.play(true); true }
                    "open_in_book" -> { source(); true }
                    "edit_card" -> { round.edit(); true }
                    "pause_card" -> { round.pause(false); true }
                    "lookup_word" -> {
                        if (!state.answered) tab.notice = "Show the answer first to look up words" to null
                        else tab.notice = "Tap a word on the card to look it up" to null
                        true
                    }
                    else -> false
                }
            } else when (code) {
                KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_PAGE_DOWN -> { forward(); true }
                KeyEvent.KEYCODE_1, KeyEvent.KEYCODE_PAGE_UP -> { round.answer(1); true }
                KeyEvent.KEYCODE_2 -> { if (tab.summary?.four == true) round.answer(2); true }
                KeyEvent.KEYCODE_3 -> { round.answer(3); true }
                KeyEvent.KEYCODE_4 -> { if (tab.summary?.four == true) round.answer(4); true }
                KeyEvent.KEYCODE_VOLUME_DOWN -> tab.volumeKeys.also { if (it) forward() }
                KeyEvent.KEYCODE_VOLUME_UP -> tab.volumeKeys.also { if (it) round.answer(1) }
                KeyEvent.KEYCODE_Z -> ctrl.also { if (it) round.undo() }
                KeyEvent.KEYCODE_R -> { round.play(true); true }
                KeyEvent.KEYCODE_O -> { source(); true }
                KeyEvent.KEYCODE_E -> { round.edit(); true }
                KeyEvent.KEYCODE_P -> { round.pause(false); true }
                else -> false
            }
        }
    }
    DisposableEffect(keys) {
        // What went down here comes up here.
        val down = hashSetOf<Int>()
        keys.handle = handle@{ e ->
            // The card is being changed, above this.
            if (tab.maker.editor != null || tab.bringer.page != null) return@handle false
            when (e.action) {
                KeyEvent.ACTION_DOWN -> if (e.repeatCount > 0) e.keyCode in down else press(e.keyCode, e.isCtrlPressed, e.source).also { if (it) down += e.keyCode }
                KeyEvent.ACTION_UP -> down.remove(e.keyCode)
                else -> false
            }
        }
        onDispose { keys.handle = null }
    }

    // The first Space, Enter or page key after a touch is used up by Android, which only leaves
    // its touch mode with it. Something in focus gets the key before that.
    val focus = remember { FocusRequester() }
    val editing = tab.maker.editor != null || tab.bringer.page != null
    val slow = (tab.rules?.opt("slow") as? Number)?.toInt()
    // A card that has been here for as long as the user calls long.
    if (slow != null && !state.answered && card != null && !editing) LaunchedEffect(round.turn, slow) {
        delay(slow * 1_000L)
        tab.notice = "$slow seconds on this card. It is fine to look." to null
    }
    LaunchedEffect(round.turn, state.answered, menu, tagging, editing) { if (!editing && (card?.expects == null || state.answered)) focus.requestFocus() }
    val early = Modifier.onPreInterceptKeyBeforeSoftKeyboard { keys.handle?.invoke(it.nativeKeyEvent) == true }.focusRequester(focus).focusTarget()
    Box(early.fillMaxSize().windowInsetsPadding(edges).onPlaced { corner = it.localToRoot(Offset.Zero) }) {
    Column(Modifier.fillMaxSize()) {
        Bar(tab, round) { lookup.close(); menu = true }
        round.view.problem?.let { Problem(it, round::save) }
        CardArea(tab, round, still, { menu = true }, { act.beside() }, forward, Modifier.weight(1f).fillMaxWidth()) {
            // Drawn when the card, its side or its pictures change.
            if (card != null) Column(horizontalAlignment = Alignment.CenterHorizontally) {
                round.view.fresh?.let {
                    val pillShape = RoundedCornerShape(999.dp)
                    Row(
                        Modifier
                            .padding(bottom = 8.dp)
                            .clip(pillShape)
                            .background(if (p.isEInk) p.base else p.accent.copy(alpha = if (p.dark) 0.16f else 0.11f))
                            .border(1.dp, if (p.isEInk) p.text else p.accent.soft(0.35f), pillShape)
                            .padding(horizontal = 10.dp, vertical = 3.dp),
                        Arrangement.spacedBy(5.dp),
                        Alignment.CenterVertically,
                    ) {
                        Symbol(Glyph.Reader, p.accentText, 13)
                        Text(
                            "Another sentence",
                            style = MaterialTheme.typography.labelSmall,
                            color = p.accentText,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }
                if (state.answered && card.writing != null) {
                    val hints = round.writingHints
                    val note = when (hints) {
                        0 -> "No hints used"
                        1 -> "1 hint used"
                        else -> "$hints hints used"
                    }
                    val noteColor = if (p.isEInk) p.text else if (hints == 0) p.green else p.peach
                    val barShape = RoundedCornerShape(12.dp)
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .widthIn(max = 460.dp)
                            .padding(horizontal = 12.dp, vertical = 4.dp)
                            .clip(barShape)
                            .background(p.base)
                            .border(1.dp, p.border, barShape)
                            .padding(horizontal = 12.dp, vertical = 6.dp),
                        Arrangement.SpaceBetween,
                        Alignment.CenterVertically,
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Symbol(Glyph.Draw, noteColor, 15)
                            Text(note, style = MaterialTheme.typography.bodySmall, color = noteColor, fontWeight = FontWeight.Medium)
                        }
                        TextButton(onClick = round::toggleWriting) {
                            Text(if (round.writingOpen) "Hide pad" else "Practise again")
                        }
                    }
                }
                val cardScript = CardScriptKey.of(card.language)
                val activeDeckId = round.view.deck
                val typoPrefs = CardTypographyStore.prefs(context)
                val activeChain = remember(activeDeckId, tab.summary) { tab.deckChain(activeDeckId) }
                val cardTypo = remember(typoPrefs, cardScript, activeChain) { typoPrefs.resolve(cardScript, activeChain) }
                val cardFont = rememberCardFont(model)
                if (round.writingOpen) {
                    val word = round.writingWordOverride ?: round.view.word
                    val preferJa = round.view.lang == "ja" || card.language == BookLanguage.Japanese
                    ReviewWritingPad(
                        round = round,
                        word = word,
                        card = card,
                        writingPrompt = if (!state.answered && round.writingWordOverride == null) card.writing else null,
                        popup = model.popupSettings,
                        preferJa = preferJa,
                        snapStrokes = tab.summary?.snapStrokes ?: true,
                        onPlaySound = { idx -> round.play(idx, video) },
                        onHintsChanged = { round.writingHints = it },
                        close = round::toggleWriting,
                        typography = cardTypo,
                        readerFont = cardFont,
                    )
                    if (state.answered) {
                        Box(Modifier.drawWithContent { drawContent(); if (state === round.state) round.drawn() }) {
                            ReviewCardView(
                                card, state, act, popup = model.popupSettings, font = cardFont,
                                typography = cardTypo,
                                highlightPart = if (typoOpen) typoPart else null,
                                highlightDeckScope = typoDeckScope == activeDeckId,
                                onSelectPart = if (typoOpen) { { typoPart = it } } else null,
                            )
                        }
                    }
                } else {
                    Box(Modifier.drawWithContent { drawContent(); if (state === round.state) round.drawn() }) {
                        ReviewCardView(
                            card, state, act, popup = model.popupSettings, font = cardFont,
                            typography = cardTypo,
                            highlightPart = if (typoOpen) typoPart else null,
                            highlightDeckScope = typoDeckScope == activeDeckId,
                            onSelectPart = if (typoOpen) { { typoPart = it } } else null,
                        )
                    }
                }
            }
        }
        if (typoOpen && card != null) {
            val activeDeckId = round.view.deck
            CardTypographyStudyPanel(
                tab = tab,
                script = CardScriptKey.of(card.language),
                deckId = activeDeckId,
                deckName = tab.deckName(activeDeckId),
                selectedPart = typoPart,
                deckScope = typoDeckScope?.takeIf { it == activeDeckId },
                onSelectPart = { typoPart = it },
                onSetDeckScope = { typoDeckScope = it },
                onBackToMenu = { typoOpen = false; menu = true },
                onClose = { typoOpen = false },
            )
        } else {
            Answers(tab, round)
        }
    }
    ComicLookupPopup(lookup, "review", tab.deckName(round.view.deck), card?.language ?: BookLanguage.Simplified, model, p)
    }
    round.enlarged?.let { x ->
        BackHandler { round.enlarged = null }
        Enlarged(x) { round.enlarged = null }
    }
    if (menu && card != null) {
        StudyMenu(
            tab = tab,
            round = round,
            close = { menu = false },
            source = source,
            tags = { menu = false; tagging = true },
            openTypography = {
                menu = false
                val did = round.view.deck
                typoDeckScope = if (CardTypographyStore.prefs(context).hasDeckOverride(did)) did else null
                typoOpen = true
            },
        )
    }
    if (tagging && card != null) Tags(round.view.tags, { tagging = false }) { tagging = false; round.tag(it) }
    if (round.aboutOpen && card != null) About(round)
    round.view.leech?.let { LeechSheet(round, it) }
    if (state.answered && !tab.hinted && !BuildConfig.EREADER_BUILD) SwipeHint(tab, edges)
    if (BuildConfig.EREADER_BUILD) EInkFullRefreshOverlay(refresh.flashNonce)
}

/** The font of the reader, and again when it was changed. */
@Composable
internal fun rememberCardFont(model: OfflineLibraryModel): ReaderFont {
    val context = LocalContext.current
    return remember(model.settingsVersion) { ReaderDefaultsStore(context).get().layout.font }
}

private fun openVideo(context: Context, file: File): Boolean = runCatching {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", file)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "video/*"
    context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
}.isSuccess

@Composable
private fun Bar(tab: ReviewTab, round: ReviewRound, menu: () -> Unit) {
    val p = LocalYedu.current
    val v = round.view
    val minutes = v.leftMinutes?.let(::lastingShort)
    val said = "${v.left.all} cards left" + v.leftMinutes?.let { ", about ${lasting(it)}" }.orEmpty()
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        GlyphButton(Glyph.Close, "Back to decks") { tab.leave() }
        if (p.isEInk) Text(listOfNotNull("${formatCount(v.left.all)} left", minutes).joinToString(" · "), Modifier.weight(1f), textAlign = TextAlign.Center)
        else {
            Box(
                Modifier.weight(1f).padding(horizontal = 10.dp).height(4.dp).clip(CircleShape).background(p.border).semantics {
                    contentDescription = said
                    progressBarRangeInfo = androidx.compose.ui.semantics.ProgressBarRangeInfo(v.part, 0f..1f)
                },
            ) { Box(Modifier.fillMaxHeight().fillMaxWidth(v.part.coerceIn(0f, 1f)).clip(CircleShape).background(p.accent)) }
            if (minutes != null) Text(minutes, Modifier.padding(horizontal = 6.dp), color = p.text, style = MaterialTheme.typography.bodyMedium)
        }
        val standaloneWritingFront = round.card?.writing != null && !round.state.answered
        if (!standaloneWritingFront) {
            GlyphButton(Glyph.Draw, if (round.writingOpen) "Hide writing pad" else "Write on this card", enabled = round.card != null) { round.toggleWriting() }
        }
        GlyphButton(Glyph.Undo, v.undo?.let { "Undo: ${it.lowercase()}" } ?: "Undo", enabled = v.undo != null) { round.undo() }
        GlyphButton(Glyph.More, "More", enabled = round.card != null, onClick = menu)
    }
}

@Composable
private fun Problem(text: String, again: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).clip(shape).background(p.red.tint(0.12f)).border(1.dp, p.red.soft(0.5f), shape).padding(start = 12.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Symbol(Glyph.Warning, p.red, 18)
        Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
            Text(text, style = MaterialTheme.typography.bodyMedium)
            Text("Your answer is kept here and saved as soon as it works.", color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        TextButton(again) { Text("Try again") }
    }
}

/** The card, which can be scrolled, tapped, and swiped to answer it. */
@Composable
private fun CardArea(
    tab: ReviewTab, round: ReviewRound, still: Boolean, menu: () -> Unit, tapped: () -> Unit, forward: () -> Unit, modifier: Modifier, content: @Composable () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val far = with(density) { 88.dp.toPx() }
    val state = round.state
    // How far the finger has moved the card, and pulled it down.
    var x by remember { mutableFloatStateOf(0f) }
    var pull by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(state) { x = 0f; pull = 0f }
    val tap by rememberUpdatedState(tapped)
    val go by rememberUpdatedState(forward)
    val open by rememberUpdatedState(menu)
    val scroll = remember(state, state.answered) { ScrollState(0) }
    val pulls = remember(state) {
        object : NestedScrollConnection {
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (source != NestedScrollSource.UserInput) return Offset.Zero
                if (available.y > 0 || pull > 0) pull = (pull + available.y + minOf(0f, consumed.y)).coerceAtLeast(0f)
                return if (available.y > 0) Offset(0f, available.y) else Offset.Zero
            }
            override suspend fun onPreFling(available: Velocity): Velocity {
                val menu = pull > far
                pull = 0f
                if (menu) open()
                return if (menu) available else Velocity.Zero
            }
        }
    }
    val padActive = round.writingOpen || (round.card?.writing != null && !state.answered)
    val swipe = if (!tab.swipes || round.card == null || padActive) Modifier else Modifier.pointerInput(state) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val speed = VelocityTracker()
            val start = awaitHorizontalTouchSlopOrCancellation(down.id) { change, over ->
                change.consume()
                x = over
            } ?: return@awaitEachGesture
            speed.addPosition(start.uptimeMillis, start.position)
            val ended = horizontalDrag(start.id) {
                x += it.positionChange().x
                speed.addPosition(it.uptimeMillis, it.position)
                it.consume()
            }
            val fast = speed.calculateVelocity().x
            // Fast ones may be shorter. Moved back is no answer.
            val sure = ended && (abs(x) >= far || abs(x) >= far / 2 && abs(fast) > 900 * density.density && fast * x > 0) && fast * x > -far * 200
            val back = { scope.launch { if (still) x = 0f else animate(x, 0f, animationSpec = tween(160)) { v, _ -> x = v } } }
            when {
                !sure -> back()
                !state.answered -> { back(); if (x > 0) go() }
                x > 0 -> round.answer(3)
                else -> round.answer(1)
            }
        }
    }
    val tapMod = if (padActive) Modifier else Modifier.pointerInput(Unit) { detectTapGestures { tap() } }
    BoxWithConstraints(modifier.then(swipe).then(tapMod).nestedScroll(pulls)) {
        val room = maxHeight
        val fade = remember(state, state.answered) { Animatable(if (still) 1f else 0.25f) }
        LaunchedEffect(fade) { fade.animateTo(1f, tween(120)) }
        // At the last page the page buttons show the answer or grade, as they do on a short card.
        CompositionLocalProvider(LocalPassKeysOn provides true) {
            PagedColumn(
                modifier = Modifier.fillMaxSize(),
                inner = Modifier.graphicsLayer { alpha = fade.value; translationX = if (still) 0f else x }
                    .heightIn(min = room).padding(horizontal = 16.dp).padding(top = 8.dp, bottom = if (state.answered) 16.dp else room * 0.06f),
                state = scroll,
                verticalArrangement = if (state.answered) Arrangement.Top else Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) { content() }
        }
        val part = (abs(x) / far).coerceAtMost(1f)
        val (name, color) = when {
            pull > 0 -> "Menu" to p.accentText
            x < 0 -> if (state.answered) "Again" to p.red else return@BoxWithConstraints
            x > 0 -> if (state.answered) "Good" to p.green else "Show answer" to p.accentText
            else -> return@BoxWithConstraints
        }
        val sure = if (pull > 0) (pull / far).coerceAtMost(1f) else part
        if (sure < 0.15f) return@BoxWithConstraints
        if (!p.isEInk && pull == 0f) Box(Modifier.fillMaxSize().background(color.tint(0.10f * sure)))
        val shape = RoundedCornerShape(14.dp)
        Text(
            name, color = if (sure < 1f || p.isEInk) p.text else p.base, fontSize = 20.sp, fontWeight = FontWeight.SemiBold,
            modifier = Modifier.align(Alignment.TopCenter).padding(top = 28.dp).graphicsLayer { alpha = if (p.isEInk) 1f else 0.3f + 0.7f * sure }
                .background(if (p.isEInk) p.base else if (sure < 1f) p.surface else color, shape).border(if (sure < 1f) 1.dp else 2.dp, if (p.isEInk) p.text else color, shape)
                .padding(horizontal = 22.dp, vertical = 10.dp),
        )
    }
}

@Composable
private fun Answers(tab: ReviewTab, round: ReviewRound) {
    val p = LocalYedu.current
    val card = round.card
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(top = 8.dp, bottom = 14.dp).heightIn(min = 58.dp),
        Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
    ) {
        if (card == null) return@Row
        if (!round.state.answered) return@Row ReviewButton("Show answer", Modifier.widthIn(max = 560.dp).fillMaxWidth().heightIn(min = 58.dp), main = !p.isEInk) { round.showAnswer() }
        val four = tab.summary?.four == true
        val dates = round.view.dates.takeIf { tab.summary?.dates != false }
        for (n in if (four) listOf(1, 2, 3, 4) else listOf(1, 3)) {
            val look = answerLook(n) ?: continue
            val suggestAgain = n == 1 && card.writing != null && round.writingHints > 0
            val shape = RoundedCornerShape(14.dp)
            val dueLabel = dates?.getOrNull(n - 1).orEmpty()
            val answerDesc = buildString {
                append(look.name)
                if (suggestAgain) append(", suggested")
                else if (dueLabel.isNotEmpty()) append(", $dueLabel")
            }
            Column(
                Modifier.weight(1f, false).widthIn(max = 275.dp).fillMaxWidth().heightIn(min = 58.dp).clip(shape)
                    .background(if (p.isEInk) p.base else look.color.copy(alpha = if (suggestAgain) (if (p.dark) 0.25f else 0.20f) else (if (p.dark) 0.16f else 0.13f)))
                    .border(
                        if (suggestAgain) 2.dp else if (p.isEInk) 1.5.dp else 1.dp,
                        if (suggestAgain) (if (p.isEInk) p.text else look.color) else if (p.isEInk) p.border else look.color.copy(alpha = 0.5f),
                        shape,
                    )
                    .clickable(role = Role.Button) { round.answer(n) }
                    .semantics(mergeDescendants = true) { contentDescription = answerDesc }
                    .padding(horizontal = 4.dp, vertical = 8.dp),
                Arrangement.Center, Alignment.CenterHorizontally,
            ) {
                FitText(look.name, MaterialTheme.typography.titleMedium, color = p.text)
                if (suggestAgain) {
                    FitText("Suggested", MaterialTheme.typography.labelSmall, color = if (p.isEInk) p.text else look.color)
                } else {
                    dates?.getOrNull(n - 1)?.let { FitText(it, MaterialTheme.typography.bodySmall, color = p.muted) }
                }
            }
        }
    }
}

// ----------------------------------------------------------------- menu

@Composable
internal fun flagColor(n: Int): Color = LocalYedu.current.let { p -> listOf(p.muted, p.red, p.peach, p.green, p.blue, Color(0xFFE88FC7), p.teal, p.mauve)[n] }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun StudyMenu(
    tab: ReviewTab,
    round: ReviewRound,
    close: () -> Unit,
    source: () -> Unit,
    tags: () -> Unit,
    openTypography: () -> Unit,
) {
    var pickKind by remember { mutableStateOf(false) }
    val context = LocalContext.current
    YeduSheet(close) {
        val p = LocalYedu.current
        val v = round.view
        PagedColumn(
            modifier = Modifier,
            inner = Modifier.padding(bottom = 12.dp),
        ) {
            if (pickKind) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 6.dp),
                    Arrangement.SpaceBetween,
                    Alignment.CenterVertically,
                ) {
                    Text("Change card type", style = MaterialTheme.typography.titleMedium)
                    TextButton({ pickKind = false }) { Text("Back") }
                }
                for ((tag, label) in listOf("word" to "Word", "write" to "Writing", "sides" to "Front and back", "gaps" to "Cloze")) {
                    val active = v.own == tag
                    val glyph = when (tag) {
                        "word" -> Glyph.Words
                        "write" -> Glyph.Draw
                        "gaps", "cloze" -> Glyph.MakeCloze
                        else -> Glyph.CardType
                    }
                    SheetRow(
                        glyph,
                        label,
                        trailing = if (active) ({ Symbol(Glyph.Confirm, p.accentText, 18) }) else null,
                    ) {
                        close()
                        if (!active) round.convertKind(tag, label)
                    }
                }
                return@PagedColumn
            }
            SheetRow(Glyph.Edit, "Edit") { close(); round.edit() }
            SheetRow(Glyph.CardType, "Change card type…") { pickKind = true }
            if (round.card?.writing == null || round.state.answered) {
                SheetRow(Glyph.Draw, if (round.writingOpen) "Hide writing pad" else "Write on this card") { close(); round.toggleWriting() }
            }
            val typoPrefs = CardTypographyStore.prefs(context)
            val dCount = typoPrefs.deckOverrideCount(v.deck)
            val scriptLabel = CardScriptKey.of(round.card?.language).label
            val typoTitle = if (dCount > 0) "Card fonts & sizes ($dCount deck)…" else "Card fonts & sizes ($scriptLabel)…"
            SheetRow(Glyph.Type, typoTitle, onClick = openTypography)
            SheetRow(Glyph.Info, "About this card") { close(); round.toggleAbout() }
            SheetRow(Glyph.GameController, "Controller and keys…") { close(); tab.controlsOpen = true }
            SheetRow(Glyph.Sound, "Play the sound") { close(); round.play(true) }
            if (v.source != null) SheetRow(Glyph.Reader, "Open in the book") { close(); source() }
            SheetRow(Glyph.Tags, if (v.tags.isEmpty()) "Tags…" else "Tags: ${v.tags.joinToString(", ")}", onClick = tags)
            Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Flag", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                for (n in 1..7) {
                    val on = v.flag == n
                    val shape = RoundedCornerShape(10.dp)
                    Box(
                        Modifier.size(38.dp, 48.dp).clip(shape)
                            .background(if (on) flagColor(n).tint(0.2f) else Color.Transparent)
                            .then(if (on) Modifier.border(1.dp, flagColor(n), shape) else Modifier)
                            .clickable { round.flag(if (on) 0 else n) }.semantics { contentDescription = "${FLAGS[n]} flag"; selected = on },
                        contentAlignment = Alignment.Center,
                    ) {
                        Symbol(Glyph.Flag, flagColor(n), 20)
                    }
                }
            }
            HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 4.dp), color = p.border.soft(0.5f))
            v.kind?.let { kind -> SheetRow(Glyph.List, "Check fields…") { close(); tab.bringer.checkHere(kind, v.note) } }
            SheetRow(Glyph.UntilTomorrow, "Pause until tomorrow") { close(); round.pause(true) }
            SheetRow(Glyph.Pause, "Pause") { close(); round.pause(false) }
            SheetRow(Glyph.Delete, "Delete", p.red) { close(); round.delete() }
        }
    }
}

@Composable
private fun Tags(old: List<String>, close: () -> Unit, save: (List<String>) -> Unit) {
    // Ready to add one more.
    var text by remember { mutableStateOf(old.joinToString("") { "$it " }.let { TextFieldValue(it, TextRange(it.length)) }) }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { first.requestFocus() }
    AlertDialog(
        close, title = { Text("Tags") },
        text = { OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().focusRequester(first), supportingText = { Text("Apart by spaces") }) },
        confirmButton = { TextButton({ save(text.text.split(Regex("\\s+")).filter { it.isNotEmpty() }) }) { Text("Save") } },
        dismissButton = { TextButton(close) { Text("Cancel") } },
    )
}

/** Once, on the first answer. */
@Composable
private fun BoxScope.SwipeHint(tab: ReviewTab, edges: WindowInsets) {
    val p = LocalYedu.current
    BackHandler { tab.gotHint() }
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.6f)).pointerInput(Unit) { detectTapGestures { tab.gotHint() } })
    val shape = RoundedCornerShape(18.dp)
    Column(
        Modifier.align(Alignment.BottomCenter).windowInsetsPadding(edges).padding(start = 16.dp, end = 16.dp, bottom = 92.dp).widthIn(max = 460.dp).clip(shape).background(p.mantle).border(1.dp, p.border, shape)
            .pointerInput(Unit) { detectTapGestures { } }.padding(20.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Text("Answer with a swipe", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            for ((n, label, isLeft) in listOf(Triple(1, "Again", true), Triple(3, "Good", false))) {
                val color = answerLook(n)!!.color
                val round = RoundedCornerShape(14.dp)
                Row(
                    Modifier.weight(1f).heightIn(min = 58.dp).background(color.tint(0.16f), round).border(1.dp, color.soft(0.5f), round).padding(8.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (isLeft) Symbol(Glyph.Previous, p.text, 18)
                    Text(label, style = MaterialTheme.typography.titleMedium)
                    if (!isLeft) Symbol(Glyph.Next, p.text, 18)
                }
            }
        }
        Text("Tap a word to look it up. Swipe down for the menu.")
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            ReviewButton("Buttons only") { tab.swipe(false); tab.gotHint() }
            ReviewButton("Got it", main = true) { tab.gotHint() }
        }
    }
}

@Composable
private fun Enlarged(x: ShownPicture, close: () -> Unit) {
    val file = x.file ?: return
    val window = LocalConfiguration.current
    val width = with(LocalDensity.current) { window.screenWidthDp.dp.toPx().roundToInt() }
    val made by cardImage(file, x.svg, width, false)
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.88f)).clickable(onClickLabel = "Close", onClick = close).padding(12.dp), contentAlignment = Alignment.Center) {
        made.image?.let { Image(it, x.name, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
    }
}

// ---------------------------------------------------------------- about

private fun shortDay(ms: Long) = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH))

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun About(round: ReviewRound) = YeduSheet({ round.toggleAbout() }) {
    val p = LocalYedu.current
    val a = round.about
    PagedColumn(
        modifier = Modifier.fillMaxWidth(),
        inner = Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        SheetTitle("About this card", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
        if (a == null) return@PagedColumn Spacer(Modifier.height(240.dp))
        if (a.curve.size > 1) {
            Text("CHANCE YOU REMEMBER IT", style = kickerStyle(), color = p.accentText)
            Curve(a)
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Text(a.from?.let(::shortDay).orEmpty(), color = p.muted, style = MaterialTheme.typography.bodySmall)
                Text("today", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        val percent = { v: Double -> "${(v * 100).roundToInt()}%" }
        for ((what, value) in listOf(
            "Now" to a.now?.let(percent), "Lasts" to a.lasts?.let { "about $it" }, "Difficulty" to a.difficulty?.let { "%.1f of 10".format(Locale.ENGLISH, it) },
            "Reviews · forgotten" to "${a.reviews} · ${a.forgotten}",
        )) if (value != null) Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.SpaceBetween) {
            Text(what, color = p.muted)
            Text(value, fontWeight = FontWeight.SemiBold)
        }
        if (a.history.isNotEmpty()) Text("HISTORY", Modifier.padding(top = 4.dp), style = kickerStyle(), color = p.accentText)
        for (e in a.history.take(200)) Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Text(shortDay(e.at), Modifier.weight(1f))
            if (e.rating in 1..4) RatingPill(e.rating) else Text(e.what, color = p.muted)
            Text(e.span, Modifier.widthIn(min = 72.dp), color = p.muted, textAlign = TextAlign.End)
        }
    }
}

@Composable
private fun Curve(a: CardAbout) {
    val p = LocalYedu.current
    // The lowest there is, with some air below.
    val low = (minOf(a.wanted, a.curve.minOf { it.second }) - 0.08f).coerceIn(0f, 0.8f)
    val measurer = rememberTextMeasurer()
    val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted, fontSize = 10.sp)
    val targetStyle = axisStyle.copy(color = p.green, fontWeight = FontWeight.Medium)
    Canvas(Modifier.fillMaxWidth().height(116.dp).semantics { contentDescription = "Chance you remember it, over time" }) {
        val leftPad = 34.dp.toPx()
        val edge = 6.dp.toPx()
        val plotW = (size.width - leftPad).coerceAtLeast(1f)
        val plotH = (size.height - 2 * edge).coerceAtLeast(1f)
        fun at(x: Float, y: Float) = Offset(leftPad + plotW * x, edge + plotH * ((1 - y) / (1 - low)).coerceIn(0f, 1f))
        // Top & bottom subtle gridlines
        drawLine(p.border.copy(alpha = 0.45f), at(0f, 1f), at(1f, 1f), 1.dp.toPx())
        drawLine(p.border.copy(alpha = 0.45f), at(0f, low), at(1f, low), 1.dp.toPx())
        drawLine(p.green.soft(0.8f), at(0f, a.wanted), at(1f, a.wanted), 1.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx())))
        // Y-axis percentage labels (100%, target %, floor %)
        val topM = measurer.measure("100%", axisStyle, maxLines = 1)
        val lowM = measurer.measure("${(low * 100).roundToInt()}%", axisStyle, maxLines = 1)
        val tgtM = measurer.measure("${(a.wanted * 100).roundToInt()}%", targetStyle, maxLines = 1)
        drawText(topM, topLeft = Offset((leftPad - 5.dp.toPx() - topM.size.width).coerceAtLeast(0f), 0f))
        drawText(lowM, topLeft = Offset((leftPad - 5.dp.toPx() - lowM.size.width).coerceAtLeast(0f), (size.height - lowM.size.height).coerceAtLeast(0f)))
        val tgtY = (at(0f, a.wanted).y - tgtM.size.height / 2f).coerceIn(topM.size.height + 1f, (size.height - lowM.size.height - tgtM.size.height - 1f).coerceAtLeast(topM.size.height + 1f))
        drawText(tgtM, topLeft = Offset((leftPad - 5.dp.toPx() - tgtM.size.width).coerceAtLeast(0f), tgtY))

        val line = Path()
        a.curve.forEachIndexed { i, (x, y) -> at(x, y).let { if (i == 0) line.moveTo(it.x, it.y) else line.lineTo(it.x, it.y) } }
        drawPath(line, p.accent, style = Stroke(2.dp.toPx()))
    }
}

// ----------------------------------------------------------------- done

@Composable
private fun Finished(tab: ReviewTab, round: ReviewRound, ways: ReviewWays, modifier: Modifier) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val still = BuildConfig.EREADER_BUILD || p.isEInk || !LocalYeduMotion.current.enabled
    val v = round.view
    val s = tab.summary
    val left = s?.counts?.all ?: 0
    val showMascot = !BuildConfig.EREADER_BUILD && (s?.mascot ?: true)
    val showMedals = s?.medals ?: true
    val showConfetti = (s?.confetti ?: true) && !still && v.cards > 0
    val newMedals = if (showMedals) v.newMedals else emptyList()
    val design = remember(context) { MascotPrefs.load(context).design }
    val speech = remember(design, v.cards, v.remembered, v.practice, round.isDeck, newMedals.size, s?.streak, round.finishSeed) {
        if (v.cards > 0) {
            io.github.caocaochan.hanstat.readerbridge.mascotReviewFinishText(
                design.toUByte(),
                v.cards.toUInt(),
                v.remembered.toUInt(),
                v.practice || round.isDeck,
                newMedals.isNotEmpty(),
                (s?.streak ?: 0).toUInt(),
                round.finishSeed.toULong(),
            )
        } else {
            null
        }
    }
    val about = (if (v.cards == 0) "There was nothing to study."
    else "${many(v.cards, "card")} in ${lasting(((v.tookMs + 30_000) / 60_000).coerceAtLeast(1).toInt())}. ${v.remembered} remembered.") +
        v.later?.let { " The next card comes back at ${reviewClock(it)}." }.orEmpty()

    Box(modifier.fillMaxSize()) {
        PagedColumn(
            modifier = Modifier.fillMaxSize(),
            inner = Modifier.padding(horizontal = 20.dp, vertical = 48.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            if (showMascot) {
                MascotPicture(136.dp, cheer = v.cards > 0, forceShow = true)
                if (!speech.isNullOrEmpty()) {
                    val pillShape = RoundedCornerShape(999.dp)
                    Text(
                        speech,
                        Modifier
                            .clip(pillShape)
                            .background(p.base)
                            .border(1.dp, p.border, pillShape)
                            .padding(horizontal = 14.dp, vertical = 6.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                        textAlign = TextAlign.Center,
                    )
                }
            }
            Text(
                if (v.practice) "Practice finished" else if (left > 0 || round.isDeck) "This round is done" else if (v.later != null) "Done for now" else "Done for today",
                Modifier.padding(top = 6.dp).semantics { heading() }, fontSize = 26.sp, lineHeight = 32.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center,
            )
            Text(about, textAlign = TextAlign.Center)
            Row(Modifier.padding(vertical = 8.dp).widthIn(max = 440.dp).fillMaxWidth(), Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally)) {
                val tiles = listOfNotNull(
                    s?.streak?.takeIf { it > 0 }?.let { Triple(Glyph.Streak, formatCount(it), "day streak") },
                    v.cards.takeIf { it > 0 }?.let { Triple(Glyph.Accuracy, "${(v.remembered * 100f / it).roundToInt()}%", "remembered") },
                    v.known.takeIf { it > 0 }?.let { Triple(Glyph.Learned, "+$it", "words known") },
                )
                for ((glyph, value, what) in tiles) {
                    val shape = RoundedCornerShape(14.dp)
                    Column(
                        Modifier.weight(1f, false).widthIn(min = 100.dp).clip(shape).background(p.base).border(1.dp, p.border, shape).semantics(mergeDescendants = true) {}.padding(horizontal = 8.dp, vertical = 12.dp),
                        Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally,
                    ) {
                        Symbol(glyph, p.accentText, 20)
                        Text(value, fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
                        FitText(what, MaterialTheme.typography.bodySmall, color = p.muted)
                    }
                }
            }
            newMedals.firstOrNull()?.let { medal ->
                val shape = RoundedCornerShape(14.dp)
                Row(
                    Modifier
                        .widthIn(max = 440.dp)
                        .fillMaxWidth()
                        .clip(shape)
                        .background(p.base)
                        .border(1.dp, p.border, shape)
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    Symbol(Glyph.Medal, if (p.isEInk) p.text else p.yellow, 24)
                    Column {
                        Text(medal.title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = p.text)
                        Text(
                            if (newMedals.size > 1) "New medal (+${newMedals.size - 1} more)" else "New medal",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                    }
                }
            }
            Column(Modifier.widthIn(max = 440.dp), Arrangement.spacedBy(10.dp)) {
                val wide = Modifier.fillMaxWidth()
                if (left > 0) ReviewButton("Go on with ${many(left, "card")}", wide, Glyph.Play, main = true) {
                    // The same round, if what is left has come back.
                    if (v.later != null && v.later <= System.currentTimeMillis()) round.goOn() else tab.study(ReviewWhat.All)
                } else if (ways.book != null) ReviewButton("Continue ${ways.book.title}", wide, Glyph.Reader, main = true) { tab.leave(); ways.read(ways.book) }
                if ((s?.newLeft ?: 0) > 0) ReviewButton("10 more new cards", wide, Glyph.Add) { tab.moreNew() }
                ReviewButton("Back to decks", wide, Glyph.Decks) { tab.leave() }
            }
            if (left == 0 && s != null && v.later == null) nextTime(s)?.let { Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center) }
        }
        if (showConfetti) {
            ConfettiBurst(round.finishSeed)
        }
    }
}

/** 1.5-second celebratory confetti burst (`done.png`). Never drawn on E-Ink or reduced motion. */
@Composable
private fun ConfettiBurst(seed: Long) {
    val p = LocalYedu.current
    val progress = remember(seed) { Animatable(0f) }
    LaunchedEffect(seed) {
        progress.snapTo(0f)
        progress.animateTo(1f, tween(durationMillis = 1500))
    }
    val t = progress.value
    if (t >= 1f) return
    val elapsed = t * 1.5f
    val fade = if (t > 0.72f) ((1f - (t - 0.72f) / 0.28f).coerceIn(0f, 1f)) else 1f
    val palette = remember(p) { listOf(p.accent, p.yellow, p.green, p.blue, p.peach, p.teal) }
    Canvas(Modifier.fillMaxSize()) {
        val w = size.width.coerceAtLeast(1f)
        val h = size.height.coerceAtLeast(1f)
        var rng = seed xor 0x9e3779b97f4a7c15uL.toLong()
        fun next(): Float {
            rng = rng xor (rng shl 13)
            rng = rng xor (rng ushr 7)
            rng = rng xor (rng shl 17)
            return ((rng ushr 11).toDouble() / (1L shl 53).toDouble()).toFloat()
        }
        for (i in 0 until 64) {
            val x0 = next() * w
            val y0 = -20f + next() * (h * 0.45f)
            val vx = (next() - 0.5f) * 140f
            val vy = 110f + next() * 240f
            val sw = (5f + next() * 6f).dp.toPx()
            val sh = (3f + next() * 5f).dp.toPx()
            val x = x0 + vx * elapsed + kotlin.math.sin((elapsed * 5f + i).toDouble()).toFloat() * 14.dp.toPx()
            val y = y0 + vy * elapsed + 160f * elapsed * elapsed
            if (y < -20f || y > h + 20f) continue
            drawRoundRect(
                color = palette[i % palette.size].copy(alpha = 0.85f * fade),
                topLeft = Offset(x, y),
                size = androidx.compose.ui.geometry.Size(sw, sh),
                cornerRadius = androidx.compose.ui.geometry.CornerRadius(1.5.dp.toPx()),
            )
        }
    }
}
