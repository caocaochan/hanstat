package io.github.caocaochan.hanstat

import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridItemSpanScope
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import io.github.caocaochan.hanstat.readerbridge.BiliCard
import io.github.caocaochan.hanstat.readerbridge.BiliChapters
import io.github.caocaochan.hanstat.readerbridge.BiliChoice
import io.github.caocaochan.hanstat.readerbridge.BiliGoing
import io.github.caocaochan.hanstat.readerbridge.BiliMark
import io.github.caocaochan.hanstat.readerbridge.BiliPress
import io.github.caocaochan.hanstat.readerbridge.BiliRead
import io.github.caocaochan.hanstat.readerbridge.BiliRow
import io.github.caocaochan.hanstat.readerbridge.BiliScreen
import io.github.caocaochan.hanstat.readerbridge.BiliShows
import io.github.caocaochan.hanstat.readerbridge.BiliTold
import io.github.caocaochan.hanstat.readerbridge.BiliView
import io.github.caocaochan.hanstat.readerbridge.biliIsSignedInAt
import io.github.caocaochan.hanstat.readerbridge.biliScript
import io.github.caocaochan.hanstat.readerbridge.biliSignInUrl
import androidx.compose.ui.graphics.toArgb

private val Tabs = listOf(
    BiliScreen.Home to "For you", BiliScreen.Ranking("") to "Ranking", BiliScreen.Updates to "Updates",
    BiliScreen.Categories to "Categories", BiliScreen.Shelf to "My shelf",
)

private val wide: LazyGridItemSpanScope.() -> GridItemSpan = { GridItemSpan(maxLineSpan) }

/**
 * The page out of sight, beside the screen but part of it: a browser that is in no window stops working.
 * As large as a computer's, for which the pages it reads are made.
 */
@Composable
internal fun BiliFinder(bili: BiliTab) {
    val page = bili.finder ?: return
    AndroidView(
        factory = {
            (page.parent as? android.view.ViewGroup)?.removeView(page)
            page
        },
        modifier = Modifier.layout { measurable, _ ->
            val size = Constraints.fixed(1280.dp.roundToPx(), 900.dp.roundToPx())
            val placed = measurable.measure(size)
            layout(0, 0) { placed.place(-placed.width - 100, 0) }
        },
    )
}

// ----- small things

/** A picture of the site in its place, as soon as it is there. */
@Composable
internal fun SitePicture(url: String, modifier: Modifier, radius: Int = 8, alone: String = "") = BoxWithConstraints(modifier) {
    val p = LocalYedu.current
    val eink = LocalYeduSurface.current.eink
    val context = LocalContext.current
    val width = with(LocalDensity.current) { maxWidth.roundToPx() }
    val picture by produceState(BiliPictures.shown(url, width), url, width) {
        if (value == null) value = BiliPictures.get(context, url, width)
    }
    val shape = RoundedCornerShape(radius.dp)
    Box(Modifier.matchParentSize().clip(shape).background(p.surface)) {
        val shown = picture
        if (shown != null) {
            val filter = if (LocalEInkSettings.current.grayscaleImages) EInkComposeGrayscaleFilter else null
            Image(shown, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop, colorFilter = filter)
        } else if (alone.isNotEmpty()) {
            Text(
                alone, Modifier.align(Alignment.Center).padding(8.dp), color = p.muted, fontFamily = LocalChineseUiFont.current,
                style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center, maxLines = 4, overflow = TextOverflow.Ellipsis,
            )
        }
        Box(Modifier.matchParentSize().border(if (eink) 1.5.dp else 1.dp, if (eink) p.border else p.text.copy(alpha = 0.10f), shape))
    }
}

private fun BiliMark.glyph() = when (this) {
    BiliMark.PERSON -> Glyph.Account
    BiliMark.LOCK -> Glyph.Locked
    BiliMark.REGION -> Glyph.RegionLock
    BiliMark.WARNING -> Glyph.Error
}

/** A message in place of what was asked for, and what can be done about it. */
@Composable
internal fun BiliMessage(
    told: BiliTold, modifier: Modifier = Modifier, onSignIn: () -> Unit, onAgain: () -> Unit, onOriginal: () -> Unit, onBack: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    Column(
        modifier.fillMaxWidth().padding(horizontal = 28.dp, vertical = 40.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(64.dp).clip(CircleShape).background(p.accent.copy(alpha = 0.14f)), Alignment.Center) {
            Symbol(told.mark.glyph(), p.accentText, 28)
        }
        Text(told.title, color = p.text, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        if (told.why.isNotBlank()) Text(
            told.why, Modifier.widthIn(max = 420.dp), color = p.muted, fontFamily = LocalChineseUiFont.current, textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyMedium,
        )
        FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
            when {
                told.signIn -> Button(onSignIn) { Text("Sign in") }
                told.again -> Button(onAgain) { Text("Try again") }
                onBack != null -> Button(onBack) { Text("Back to chapters") }
            }
            if (onBack != null && (told.signIn || told.again)) OutlinedButton(onBack) { Text("Back to chapters") }
            if (!told.signIn) OutlinedButton(onOriginal) { Text("Open the original page") }
        }
    }
}

@Composable
private fun Heading(text: String, modifier: Modifier = Modifier) = Text(
    text, modifier.semantics { heading() }, color = LocalYedu.current.text, style = MaterialTheme.typography.titleMedium,
)

@Composable
private fun Waiting() = Box(Modifier.fillMaxWidth().padding(vertical = 80.dp), Alignment.Center) {
    val p = LocalYedu.current
    if (BuildConfig.EREADER_BUILD) Text("Loading…", color = p.text)
    else CircularProgressIndicator(Modifier.size(28.dp), color = p.accent, strokeWidth = 2.dp)
}

// ----- the section

/** The buttons in the top bar. */
@Composable
internal fun BiliBarActions(bili: BiliTab, searching: Boolean, onSearch: (Boolean) -> Unit, onOpen: (BiliOpen) -> Unit) {
    val p = LocalYedu.current
    if (!bili.noted) return Box(Modifier.size(48.dp))
    GlyphButton(if (searching) Glyph.Close else Glyph.Find, if (searching) "End the search" else "Search Bilibili Manga") {
        if (searching && bili.view?.screen is BiliScreen.Search) bili.back()
        onSearch(!searching)
    }
    var menu by remember { mutableStateOf(false) }
    val signedIn = bili.view?.signedIn == true
    Box {
        GlyphToggle(Glyph.Account, signedIn, if (signedIn) "Your Bilibili account" else "Sign in to Bilibili") {
            if (signedIn) menu = true else onOpen(BiliOpen(signIn = true))
        }
        DropdownMenu(menu, { menu = false }, containerColor = p.mantle) {
            BiliMenuRow("My shelf", Glyph.Rating) { menu = false; bili.go(BiliScreen.Shelf) }
            BiliMenuRow("Sign out", Glyph.SignOut) { menu = false; bili.signOut() }
        }
    }
}

@Composable
private fun BiliMenuRow(label: String, glyph: Glyph, onClick: () -> Unit) {
    val p = LocalYedu.current
    DropdownMenuItem({ Text(label, color = p.text) }, onClick, leadingIcon = { Symbol(glyph, p.muted, 20) })
}

@Composable
internal fun BiliSection(
    bili: BiliTab, searching: Boolean, onSearch: (Boolean) -> Unit, onOpen: (BiliOpen) -> Unit, onWebsite: (String) -> Unit,
) {
    val p = LocalYedu.current
    val missing = remember { ComicWebTab.missing() }
    if (missing != null) return Text(missing, Modifier.padding(20.dp), color = p.red)
    if (!bili.noted) return BiliNote(bili::accept)
    DisposableEffect(bili) {
        bili.enter()
        onDispose { bili.leave() }
    }
    BackHandler(bili.view?.canGoBack == true) {
        if (bili.view?.screen is BiliScreen.Search) onSearch(false)
        bili.back()
    }
    Box(Modifier.fillMaxSize()) {
        BiliFinder(bili)
        val view = bili.view ?: return@Box
        Column(Modifier.fillMaxSize()) {
            if (searching) BiliSearch((view.screen as? BiliScreen.Search)?.words.orEmpty()) { bili.go(BiliScreen.Search(it)) }
            else BiliTabs(view, bili::go)
            Box(Modifier.fillMaxWidth().height(2.dp)) {
                if (view.loading && view.shows != null && !BuildConfig.EREADER_BUILD) {
                    LinearProgressIndicator(Modifier.fillMaxSize(), color = p.accent, trackColor = Color.Transparent)
                }
            }
            BiliLists(bili, view, onOpen, onWebsite)
        }
    }
}

@Composable
private fun BiliNote(onAccept: () -> Unit) {
    val p = LocalYedu.current
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 16.dp), horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        YeduCard(Modifier.widthIn(max = 520.dp)) {
            Text("Bilibili Manga in 夜读", color = p.text, style = MaterialTheme.typography.titleLarge)
            Text(
                "夜读 shows what manga.bilibili.com shows, in its own design. It is not made by or connected with Bilibili, and Bilibili may not like it: you use it at your own risk.",
                color = p.text,
            )
            Text(
                "Only what you open is loaded. Chapters that are locked or not offered in your region stay that way.",
                color = p.muted, style = MaterialTheme.typography.bodyMedium,
            )
            Button(onAccept) { Text("Continue") }
        }
    }
}

@Composable
private fun BiliSearch(shown: String, onSearch: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    val keyboard = LocalFocusManager.current
    var typed by rememberSaveable { mutableStateOf(shown) }
    LaunchedEffect(Unit) { if (shown.isEmpty()) focus.requestFocus() }
    OutlinedTextField(
        typed, { typed = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp).focusRequester(focus),
        placeholder = { Text("Search Bilibili Manga") }, leadingIcon = { Symbol(Glyph.Find, LocalYedu.current.muted, 20) },
        singleLine = true, shape = RoundedCornerShape(12.dp), keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions {
            if (typed.isNotBlank()) {
                keyboard.clearFocus()
                onSearch(typed.trim())
            }
        },
    )
}

@Composable
private fun BiliTabs(view: BiliView, onGo: (BiliScreen) -> Unit) {
    val p = LocalYedu.current
    Column {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp)) {
            for ((screen, label) in Tabs) {
                val on = screen::class == view.tab::class
                Column(
                    Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Tab) { onGo(screen) }.padding(horizontal = 8.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        label, Modifier.padding(vertical = 11.dp), color = if (on) p.accentText else p.muted, style = MaterialTheme.typography.titleSmall,
                        maxLines = 1,
                    )
                    Box(Modifier.width(36.dp).height(2.dp).background(if (on) p.accent else Color.Transparent, CircleShape))
                }
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(p.border))
    }
}

/** The site did not answer: what is shown is older. */
@Composable
private fun BiliBehind(onAgain: () -> Unit) = Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
    Text(
        "Bilibili did not answer. This is from your last visit.", Modifier.weight(1f), color = LocalYedu.current.muted,
        style = MaterialTheme.typography.bodyMedium,
    )
    TextButton(onAgain) { Text("Try again") }
}

@Composable
private fun BiliLists(bili: BiliTab, view: BiliView, onOpen: (BiliOpen) -> Unit, onWebsite: (String) -> Unit) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val grid = bili.gridOf(view.screen)
    val columns = ((maxWidth - 26.dp) / if (maxWidth < 560.dp) 110.dp else 150.dp).toInt().coerceAtLeast(3)
    val open = { card: BiliCard ->
        bili.go(BiliScreen.Comic(card.id))
        onOpen(BiliOpen(card.id))
    }
    val shows = view.shows
    if (shows is BiliShows.Cards) {
        val end by remember(grid) {
            derivedStateOf { (grid.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) >= grid.layoutInfo.totalItemsCount - 9 }
        }
        LaunchedEffect(end, shows.cards.size) { if (end && shows.cards.isNotEmpty()) bili.more() }
    }
    ComicGrid(grid, maxWidth) {
        val problem = view.problem
        if (view.behind) item("behind", wide, "behind") { BiliBehind(bili::again) }
        when {
            problem != null -> item("problem", wide, "problem") {
                BiliMessage(problem, onSignIn = { onOpen(BiliOpen(signIn = true)) }, onAgain = bili::again, onOriginal = { onWebsite(bili.original()) })
            }
            shows is BiliShows.Home -> home(bili, shows, columns, open, onOpen)
            shows is BiliShows.Cards -> {
                if (shows.choices.isNotEmpty()) item("choices", wide, "choices") { BiliChoices(bili, view.screen, shows.choices) }
                if (shows.cards.isEmpty()) item("none", wide, "none") {
                    if (view.loading) Waiting()
                    else Text(
                        if (view.screen is BiliScreen.Shelf) "You don’t follow any comics on Bilibili yet." else "Nothing was found.",
                        Modifier.padding(vertical = 40.dp), color = LocalYedu.current.muted, textAlign = TextAlign.Center,
                    )
                }
                val ranked = view.screen is BiliScreen.Ranking
                itemsIndexed(shows.cards, { n, card -> "$n ${card.id}" }, contentType = { _, _ -> "card" }) { n, card ->
                    BiliTile(card, if (ranked) n + 1 else null) { open(card) }
                }
            }
            else -> item("waiting", wide, "waiting") { Waiting() }
        }
    }
}

private fun LazyGridScope.home(bili: BiliTab, shows: BiliShows.Home, columns: Int, open: (BiliCard) -> Unit, onOpen: (BiliOpen) -> Unit) {
    if (shows.featured.isNotEmpty() || bili.going.isNotEmpty()) item("top", wide, "top") {
        BoxWithConstraints {
            if (maxWidth >= 720.dp && bili.going.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Featured(shows.featured, open, Modifier.weight(1.7f))
                GoOn(bili.going.take(3), { onOpen(bili.goOn(it)) }, Modifier.weight(1f))
            } else Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                if (bili.going.isNotEmpty()) GoOn(bili.going.take(2), { onOpen(bili.goOn(it)) }, Modifier.fillMaxWidth())
                if (shows.featured.isNotEmpty()) Featured(shows.featured, open, Modifier.fillMaxWidth())
            }
        }
    }
    val group = shows.popular.getOrNull(bili.popular) ?: shows.popular.firstOrNull()
    if (group != null) {
        item("popular", wide, "heading") {
            val p = LocalYedu.current
            var choosing by remember { mutableStateOf(false) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Heading("Popular")
                if (shows.popular.size > 1) Box(Modifier.padding(start = 6.dp)) {
                    Picked(group.name) { choosing = true }
                    DropdownMenu(choosing, { choosing = false }, containerColor = p.mantle) {
                        shows.popular.forEachIndexed { n, one ->
                            val selected = n == bili.popular
                            DropdownMenuItem(
                                text = { Text(one.name, color = p.text) },
                                trailingIcon = if (selected) ({ Symbol(Glyph.Confirm, p.accentText, 16) }) else null,
                                onClick = { choosing = false; bili.popular = n },
                            )
                        }
                    }
                }
                Box(Modifier.weight(1f))
                group.ranking?.let { list -> TextButton({ bili.go(BiliScreen.Ranking(list)) }) { Text("See all") } }
            }
        }
        itemsIndexed(group.cards.take(2 * columns), { _, card -> "popular ${card.id}" }, contentType = { _, _ -> "card" }) { n, card ->
            BiliTile(card, n + 1) { open(card) }
        }
    }
    shows.more.forEachIndexed { g, more ->
        item("more $g", wide, "heading") { Heading(more.name, Modifier.padding(top = 6.dp)) }
        items(more.cards.take(columns), { "$g ${it.id}" }, contentType = { "card" }) { card -> BiliTile(card, null) { open(card) } }
    }
}

@Composable
private fun Picked(label: String, glyph: Glyph = Glyph.Expand, onClick: () -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 8.dp, vertical = 12.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Text(label, color = p.muted, style = MaterialTheme.typography.labelLarge)
        Symbol(glyph, p.muted, 14)
    }
}

/** The comic the site shows first. Others follow on a swipe. */
@Composable
private fun Featured(cards: List<BiliCard>, open: (BiliCard) -> Unit, modifier: Modifier) {
    val pages = androidx.compose.foundation.pager.rememberPagerState { cards.size }
    androidx.compose.foundation.pager.HorizontalPager(pages, modifier.aspectRatio(16f / 9f), pageSpacing = 10.dp) { n ->
        val card = cards[n]
        val shape = RoundedCornerShape(LocalYeduSurface.current.cardRadius)
        Box(Modifier.fillMaxSize().clip(shape).clickable(role = Role.Button) { open(card) }) {
            SitePicture(card.wide ?: card.cover, Modifier.fillMaxSize(), radius = 0)
            // Words on a picture are light on dark, whatever the app's colours are.
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.25f to Color.Transparent, 1f to Color(0xF010101A))))
            Column(Modifier.align(Alignment.BottomStart).padding(16.dp), Arrangement.spacedBy(3.dp)) {
                Text(
                    card.title, color = Color.White, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.titleLarge,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (card.summary.isNotEmpty()) Text(
                    card.summary, color = Color(0xFFE2E2EA), fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.bodySmall,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun GoOn(going: List<BiliGoing>, onGo: (BiliGoing) -> Unit, modifier: Modifier) {
    val p = LocalYedu.current
    YeduCard(modifier, verticalSpacing = 4.dp) {
        Text("CONTINUE", color = p.accentText, style = kickerStyle())
        for (comic in going) Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button) { onGo(comic) }.padding(vertical = 5.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            SitePicture(comic.cover, Modifier.width(38.dp).aspectRatio(3f / 4f), radius = 5)
            Column(Modifier.weight(1f)) {
                Text(
                    comic.title, color = p.text, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.titleSmall,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(comic.note, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
            Symbol(Glyph.Next, p.muted, 16)
        }
    }
}

@Composable
private fun BiliTile(card: BiliCard, rank: Int?, onClick: () -> Unit) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = onClick)) {
        Box {
            SitePicture(card.cover, Modifier.fillMaxWidth().aspectRatio(3f / 4f), alone = card.title)
            if (rank != null) Box(
                Modifier.padding(6.dp).heightIn(min = 22.dp).widthIn(min = 22.dp).background(Color(0xD0101018), RoundedCornerShape(6.dp)).padding(horizontal = 5.dp),
                Alignment.Center,
            ) { Text("$rank", color = Color.White, style = MaterialTheme.typography.labelMedium) }
        }
        Text(
            card.title, Modifier.padding(top = 6.dp), color = p.text, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.titleSmall,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        Text(
            card.note, color = p.muted, fontFamily = LocalChineseUiFont.current, style = MaterialTheme.typography.bodySmall,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun BiliChoices(bili: BiliTab, screen: BiliScreen, choices: List<BiliChoice>) = Column {
    choices.forEachIndexed { g, choice ->
        val row = androidx.compose.foundation.lazy.rememberLazyListState(maxOf(0, choice.chosen.toInt() - 1))
        LazyRow(state = row, horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(end = 12.dp)) {
            itemsIndexed(choice.options) { n, option ->
                FilterChip(
                    n == choice.chosen.toInt(),
                    {
                        when (screen) {
                            is BiliScreen.Ranking -> bili.go(BiliScreen.Ranking(option.value))
                            BiliScreen.Updates -> bili.press(BiliPress.Day(n.toUInt()))
                            else -> bili.press(BiliPress.Filter(g.toUInt(), n.toUInt()))
                        }
                    },
                    { Text(option.label, fontFamily = LocalChineseUiFont.current) },
                )
            }
        }
    }
}

// ----- what lies over the tab

/** A comic, its chapter or the sign-in form, over the whole app. */
@Composable
internal fun BiliScreens(
    open: BiliOpen, model: OfflineLibraryModel, keyInput: ReaderKeyInput, shortcuts: ReaderKeymap, onFullscreen: (Boolean) -> Unit,
    onOpen: (BiliOpen) -> Unit, onWebsite: (String) -> Unit,
) {
    val bili = model.comics.bili
    val comic = open.comic
    val reading = open.chapter != null
    LaunchedEffect(comic, reading) {
        when {
            // Its page can rest meanwhile.
            reading -> bili.leave()
            // After the app was away.
            comic != null && bili.view?.screen != BiliScreen.Comic(comic) -> bili.go(BiliScreen.Comic(comic))
            else -> bili.enter()
        }
    }
    DisposableEffect(bili) { onDispose { bili.leave() } }
    val now by rememberUpdatedState(open)
    val opened = bili.opened
    LaunchedEffect(opened) {
        if (opened == null) return@LaunchedEffect
        bili.opened = null
        if (now.comic != null) onOpen(now.copy(chapter = opened))
    }
    Box(Modifier.fillMaxSize().background(LocalYedu.current.base)) {
        BiliFinder(bili)
        val chapter = open.chapter
        when {
            open.signIn -> BiliSignIn(model) { done ->
                onOpen(open.copy(signIn = false))
                if (done) bili.accountChanged(signedIn = true)
            }
            chapter != null && comic != null -> BiliChapterScreen(
                chapter, comic, model, keyInput, shortcuts, onFullscreen, onPlace = { onOpen(now.copy(chapter = it)) },
                onSignIn = { onOpen(now.copy(signIn = true)) }, onWebsite = onWebsite,
                onClose = {
                    onFullscreen(false)
                    onOpen(now.copy(chapter = null))
                },
            )
            comic != null -> {
                val close = {
                    bili.back()
                    onOpen(BiliOpen())
                }
                BackHandler(onBack = close)
                BiliComic(bili, model, onSignIn = { onOpen(open.copy(signIn = true)) }, onWebsite, close)
            }
        }
    }
}

@Composable
private fun BiliComic(bili: BiliTab, model: OfflineLibraryModel, onSignIn: () -> Unit, onWebsite: (String) -> Unit, onBack: () -> Unit) {
    val p = LocalYedu.current
    val view = bili.view ?: return
    val shows = view.shows as? BiliShows.Comic
    val scope = rememberCoroutineScope()
    val lookup = remember { ComicLookup(model, scope) }
    var finding by rememberSaveable { mutableStateOf<String?>(null) }
    val all = bili.chapters
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Back, "Back", onClick = onBack)
            Box(Modifier.weight(1f))
            if (shows != null) {
                GlyphToggle(Glyph.Rating, shows.followed, "On your shelf on Bilibili") {
                    if (view.signedIn == false) onSignIn() else bili.press(BiliPress.Follow(!shows.followed))
                }
            }
            var menu by remember { mutableStateOf(false) }
            Box {
                GlyphButton(Glyph.More, "More") { menu = true }
                DropdownMenu(menu, { menu = false }, containerColor = p.mantle) {
                    BiliMenuRow("Load again", Glyph.Refresh) { menu = false; bili.again() }
                    BiliMenuRow("Open the original page", Glyph.GoToSource) { menu = false; onWebsite(bili.original()) }
                    if (all?.begun == true && shows != null) BiliMenuRow("Remove from reading history", Glyph.Delete) { menu = false; bili.forget(shows.card.id) }
                }
            }
        }
        val problem = view.problem
        if (view.behind) Box(Modifier.padding(horizontal = 20.dp)) { BiliBehind(bili::again) }
        when {
            problem != null -> Box(Modifier.weight(1f)) { BiliMessage(problem, onSignIn = onSignIn, onAgain = bili::again, onOriginal = { onWebsite(bili.original()) }) }
            shows == null -> Box(Modifier.weight(1f)) { Waiting() }
            else -> {
                BiliChapterGrid(bili, shows, all, lookup, finding, { finding = it }, Modifier.weight(1f))
                if (all != null && all.rows.isNotEmpty()) {
                    Box(Modifier.fillMaxWidth().height(1.dp).background(p.border))
                    Box(Modifier.fillMaxWidth().background(p.mantle).padding(horizontal = 20.dp, vertical = 12.dp), Alignment.Center) {
                        Button({ bili.read(all.on.toInt()) }, Modifier.widthIn(max = 480.dp).fillMaxWidth().heightIn(min = 52.dp), enabled = bili.awaiting == null) {
                            Text(if (bili.awaiting != null) "Opening…" else all.button)
                        }
                    }
                }
            }
        }
    }
    ComicLookupPopup(lookup, "web:manga.bilibili.com", shows?.card?.title.orEmpty(), BookLanguage.Simplified, model, p)
}

@Composable
private fun BiliChapterGrid(
    bili: BiliTab, shows: BiliShows.Comic, all: BiliChapters?, lookup: ComicLookup, finding: String?, onFind: (String?) -> Unit, modifier: Modifier,
) = Box(modifier.fillMaxWidth()) {
    val p = LocalYedu.current
    val rows = all?.rows.orEmpty()
    // Many comics number their chapters and name none, or only a few.
    val named = remember(rows) { rows.count { it.name.isNotEmpty() } * 5 > rows.size }
    val focus = remember { FocusRequester() }
    // Not again when the field scrolls back into view.
    var asked by remember { mutableStateOf(false) }
    val shown = remember(rows, finding, bili.newestFirst) {
        val found = if (finding.isNullOrBlank()) rows.indices.toList() else bili.find(finding)
        if (bili.newestFirst) found.asReversed() else found
    }
    val grid = remember(bili.view?.screen) { bili.gridOf(bili.view?.screen ?: BiliScreen.Home) }
    LaunchedEffect(grid) { androidx.compose.runtime.snapshotFlow { grid.isScrollInProgress }.collect { if (it) lookup.close() } }
    LazyVerticalGrid(
        GridCells.Adaptive(if (named) 280.dp else 92.dp), Modifier.fillMaxSize(), grid,
        PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item("about", wide, "about") { BiliAbout(shows, lookup) }
        item("bar", wide, "bar") {
            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Heading("Chapters")
                    Text("  ${rows.size}", Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodyMedium)
                    if (rows.size > 12) GlyphButton(if (finding != null) Glyph.Close else Glyph.Find, if (finding != null) "End the search" else "Find a chapter") {
                        asked = finding == null
                        onFind(if (finding != null) null else "")
                    }
                    Picked(if (bili.newestFirst) "Newest first" else "Oldest first", Glyph.Sort) { bili.newestFirst = !bili.newestFirst }
                }
                if (finding != null) {
                    LaunchedEffect(Unit) {
                        if (asked) focus.requestFocus()
                        asked = false
                    }
                    OutlinedTextField(
                        finding, onFind, Modifier.fillMaxWidth().focusRequester(focus), placeholder = { Text("Number or name") },
                        leadingIcon = { Symbol(Glyph.Find, p.muted, 18) }, singleLine = true, shape = RoundedCornerShape(12.dp),
                    )
                }
            }
        }
        if (all != null && shown.isEmpty()) item("none", wide, "none") {
            Text(if (rows.isEmpty()) "Bilibili lists no chapters." else "No chapter matches.", Modifier.padding(vertical = 24.dp), color = p.muted)
        }
        items(shown, { it }, contentType = { "chapter" }) { n ->
            BiliChapterCell(bili, n, rows[n], here = all?.on?.toInt() == n && all.begun, opening = bili.awaiting == n) { bili.read(n) }
        }
        val locked = rows.any { it.locked }
        val missing = rows.any { it.read == BiliRead.Unavailable }
        if (locked || missing) item("legend", wide, "legend") {
            FlowRow(Modifier.padding(top = 6.dp), Arrangement.spacedBy(18.dp)) {
                if (locked) Legend(Glyph.Locked, "Locked on Bilibili")
                if (missing) Legend(Glyph.RegionLock, "Not available in your region")
            }
        }
    }
}

@Composable
private fun Legend(glyph: Glyph, label: String) = Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
    val p = LocalYedu.current
    Symbol(glyph, p.muted, 14)
    Text(label, color = p.muted, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun BiliAbout(shows: BiliShows.Comic, lookup: ComicLookup) = Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    val p = LocalYedu.current
    val card = shows.card
    val zh = LocalChineseUiFont.current
    Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
        SitePicture(card.cover, Modifier.width(118.dp).aspectRatio(3f / 4f), radius = 10, alone = card.title)
        Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
            LookupText(card.title, 0, lookup, MaterialTheme.typography.headlineSmall.copy(color = p.text, fontFamily = zh))
            if (card.author.isNotEmpty()) Text(card.author, color = p.muted, fontFamily = zh, style = MaterialTheme.typography.bodyMedium)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                (card.tags + listOf(shows.state, shows.schedule)).filter { it.isNotEmpty() }.forEach {
                    Text(
                        it, Modifier.background(p.surface, RoundedCornerShape(6.dp)).padding(horizontal = 8.dp, vertical = 3.dp), color = p.text,
                        fontFamily = zh, style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        }
    }
    if (card.summary.isNotEmpty()) {
        var whole by rememberSaveable(card.id) { mutableStateOf(false) }
        var cut by remember(card.id) { mutableStateOf(false) }
        LookupText(
            card.summary, 1, lookup, MaterialTheme.typography.bodyLarge.copy(color = p.text, fontFamily = zh, lineHeight = 26.sp),
            most = if (whole) Int.MAX_VALUE else 3, onCut = { if (it) cut = true },
        )
        if (cut) Text(
            if (whole) "Less" else "More",
            Modifier.clip(RoundedCornerShape(6.dp)).clickable(role = Role.Button) { whole = !whole }.padding(vertical = 6.dp),
            color = p.accentText, style = MaterialTheme.typography.labelLarge,
        )
    }
}

/** Text whose words are looked up with a tap. [number] tells the texts of a screen apart. */
@Composable
private fun LookupText(text: String, number: Int, lookup: ComicLookup, style: TextStyle, most: Int = Int.MAX_VALUE, onCut: (Boolean) -> Unit = {}) {
    val p = LocalYedu.current
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    var at by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val marked = if (lookup.bubble == 0 to number) lookup.state.highlightRangesFor(0) else emptyList()
    Text(
        buildAnnotatedString {
            append(text)
            for (range in marked) addStyle(
                SpanStyle(background = p.accent.copy(alpha = 0.35f)), range.first.coerceIn(0, text.length), (range.last + 1).coerceIn(0, text.length),
            )
        },
        Modifier.onGloballyPositioned { at = it }.pointerInput(text) {
            detectTapGestures { spot ->
                val lines = laid ?: return@detectTapGestures
                val here = at?.takeIf { it.isAttached } ?: return@detectTapGestures
                val line = lines.getLineForVerticalPosition(spot.y)
                if (spot.x > lines.getLineRight(line)) return@detectTapGestures lookup.close()
                val offset = lines.getOffsetForPosition(spot)
                // The nearest gap, not the letter: the one before it may be under the finger.
                val letter = if (offset > 0 && (offset == text.length || lines.getBoundingBox(offset).left > spot.x && lines.getLineForOffset(offset) == line)) offset - 1 else offset
                lookup.open(0, number, text, letter, BookLanguage.Simplified, lines.getBoundingBox(letter).translate(here.positionInWindow()), "manga.bilibili.com")
            }
        },
        style = style, maxLines = most, overflow = TextOverflow.Ellipsis,
        onTextLayout = {
            laid = it
            onCut(it.hasVisualOverflow)
        },
    )
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun BiliChapterCell(bili: BiliTab, n: Int, row: BiliRow, here: Boolean, opening: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    val eink = LocalYeduSurface.current.eink
    val shape = RoundedCornerShape(10.dp)
    val done = row.read == BiliRead.Done
    val quiet = done || row.locked || row.read == BiliRead.Unavailable
    var menu by remember { mutableStateOf(false) }
    val name = listOf(row.number, row.name).filter { it.isNotEmpty() }
    val says = name.joinToString(" ") + when {
        done -> ", read"
        row.locked -> ", locked on Bilibili"
        row.read == BiliRead.Unavailable -> ", not available in your region"
        row.new -> ", new"
        else -> ""
    }
    Box {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(shape).background(if (done || eink) Color.Transparent else p.mantle)
                .border(1.dp, if (here) p.accent else p.border, shape)
                .combinedClickable(
                    role = Role.Button, onClickLabel = "Read", onLongClickLabel = "Mark as read or unread",
                    onLongClick = { menu = true }, onClick = onClick,
                )
                .semantics(mergeDescendants = true) { contentDescription = "Chapter $says" }.padding(horizontal = 12.dp),
            Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
        ) {
            Text(
                row.number, color = if (row.name.isEmpty() && !quiet) p.text else p.muted, fontFamily = LocalChineseUiFont.current,
                style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = if (row.name.isEmpty()) Modifier.weight(1f) else Modifier.widthIn(min = 26.dp, max = 90.dp),
            )
            if (row.name.isNotEmpty()) Text(
                row.name, Modifier.weight(1f), color = if (quiet) p.muted else p.text, fontFamily = LocalChineseUiFont.current,
                style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            val read = row.read
            when {
                opening && !BuildConfig.EREADER_BUILD -> CircularProgressIndicator(Modifier.size(16.dp), color = p.accent, strokeWidth = 2.dp)
                read is BiliRead.Unavailable -> Symbol(Glyph.RegionLock, p.muted, 16)
                read is BiliRead.Partly -> ProgressLine(read.part, p.accent, Modifier.width(26.dp))
                read is BiliRead.Done -> Symbol(Glyph.Confirm, p.green, 16)
                row.locked -> Symbol(Glyph.Locked, p.muted, 16)
                row.new -> Text(
                    "New", Modifier.background(p.accent, RoundedCornerShape(5.dp)).padding(horizontal = 6.dp, vertical = 1.dp), color = p.onAccent,
                    style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold,
                )
            }
        }
        DropdownMenu(menu, { menu = false }, containerColor = p.mantle) {
            BiliMenuRow(if (done) "Mark as unread" else "Mark as read", if (done) Glyph.Undo else Glyph.Complete) { menu = false; bili.markRead(n, !done) }
        }
    }
}

// ----- signing in

/** Bilibili's own form in 夜读's frame. [onDone] says whether the user is signed in now. */
@Composable
private fun BiliSignIn(model: OfflineLibraryModel, onDone: (Boolean) -> Unit) {
    val p = LocalYedu.current
    val activity = checkNotNull(LocalActivity.current)
    val scope = rememberCoroutineScope()
    val web = remember {
        val site = KnownSite(biliScript(p.forBilibili()), BilibiliPages, p.base.toArgb(), form = true)
        val lookup = ComicLookup(model, scope)
        OpenWeb(activity, model.comics.web, model.comicOcrStore, lookup, scope, ComicHighlighter(model, activity), BookLanguage.Simplified, site)
            .apply { open(biliSignInUrl()) }
    }
    DisposableEffect(web) { onDispose { web.close() } }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { web.rest(on = true) }
    LifecycleEventEffect(Lifecycle.Event.ON_START) { web.rest(on = false) }
    LaunchedEffect(web.url) { if (biliIsSignedInAt(web.url)) onDone(true) }
    // From WeChat, Weibo or QQ back to the form.
    val elsewhere = web.onSite.isNotEmpty() && web.onSite != "passport.bilibili.com"
    BackHandler { if (!elsewhere || !web.back()) onDone(false) }
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).imePadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(if (elsewhere) Glyph.Back else Glyph.Close, if (elsewhere) "Back to Bilibili’s form" else "Close") {
                if (!elsewhere || !web.back()) onDone(false)
            }
            Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                Text("Sign in to Bilibili", color = p.text, style = MaterialTheme.typography.titleMedium)
                val safe = web.url.startsWith("https://")
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    Symbol(if (safe) Glyph.SafeSite else Glyph.Warning, if (safe) p.muted else p.red, 16)
                    Text(
                        if (safe) web.onSite else "Not encrypted · ${web.onSite}", color = if (safe) p.muted else p.red, style = MaterialTheme.typography.bodySmall,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        Box(Modifier.fillMaxWidth().height(2.dp)) {
            if (web.loading) LinearProgressIndicator({ web.progress }, Modifier.fillMaxSize(), color = p.accent, trackColor = Color.Transparent, gapSize = 0.dp, drawStopIndicator = {})
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (web.crashed) BiliMessage(
                BiliTold(BiliMark.WARNING, "The browser stopped working", "", signIn = false, again = false), onSignIn = {}, onAgain = {}, onOriginal = {}, onBack = { onDone(false) },
            ) else AndroidView({ web.view }, Modifier.fillMaxSize())
            web.failed?.let { Broken(it, Modifier.fillMaxSize(), web::reload) }
        }
        Text(
            "This form belongs to Bilibili. 夜读 never sees your password, and the sign-in stays on this device.",
            Modifier.padding(horizontal = 20.dp, vertical = 10.dp).navigationBarsPadding(), color = p.muted, style = MaterialTheme.typography.bodySmall,
        )
    }
}
