package io.github.caocaochan.hanstat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import io.github.caocaochan.hanstat.readerbridge.progressDirectory
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** Room beside a page: a phone, a small tablet or a wide window. */
private enum class Room { Phone, Middle, Wide }

/** The directory of every page, once for each language. */
private val directories = mutableMapOf<String, List<JSONObject>>()
internal fun directory(lang: String): List<JSONObject> = directories.getOrPut(lang) { runCatching { JSONObject(progressDirectory(lang)).parts("sections") }.getOrDefault(emptyList()) }

/**
 * Progress: four places at the top, every report behind Explore, and the pages
 * themselves as the shared core describes them. [close] leaves a Progress that was
 * opened over something else.
 */
@Composable
internal fun ProgressScreen(x: ProgressPanel, active: Set<String> = emptySet(), close: (() -> Unit)? = null) {
    val p = LocalYedu.current
    val ctx = LocalContext.current
    val revision = x.host.revision
    val width = windowWidth()
    x.narrow = width < 600
    LaunchedEffect(revision, x) { x.fresh() }
    // A new day may have begun while the app was away.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { x.fresh() }
    LaunchedEffect(x.toast) { if (x.toast.isNotEmpty()) { Toast.makeText(ctx, x.toast, Toast.LENGTH_SHORT).show(); x.toast = "" } }
    val leave = { if (close != null && !x.deep) close() else if (!x.goBack()) close?.invoke() }
    BackHandler(close == null && x.returns) { leave() }
    // Second lines are the quieter of a dark Catppuccin's two subtexts, as in the drawings.
    val quiet = QUIET[p.muted.toArgb()]?.let { p.copy(muted = Color(it)) } ?: p
    CompositionLocalProvider(LocalYedu provides quiet) { BoxWithConstraints(Modifier.fillMaxSize().background(p.base)) {
        val room = if (maxWidth >= 900.dp) Room.Wide else if (maxWidth >= 600.dp) Room.Middle else Room.Phone
        Row(Modifier.fillMaxSize()) {
            if (room == Room.Wide) Rail(x)
            Column(Modifier.weight(1f)) {
                val page = x.page
                // A page keeps the frame it was reached with until the next one is there.
                val local = x.tab in LOCAL_TABS && page?.day != true && x.query.str("word").isEmpty()
                Header(x, page, local, room, active, close, if (!local || close != null) leave else null)
                Page(x, page, local, room, active)
            }
        }
    } }
}
/** The width of the window in dp, which is less than the screen when it is split. */
@Composable
private fun windowWidth(): Int = (LocalWindowInfo.current.containerSize.width / LocalDensity.current.density).toInt()

/** Subtext 1 of Mocha, Macchiato and Frappé, and the Subtext 0 that goes with it. */
private val QUIET = mapOf(0xFFBAC2DE.toInt() to 0xFFA6ADC8, 0xFFB8C0E0.toInt() to 0xFFA5ADCB, 0xFFB5BFE2.toInt() to 0xFFA5ADCE)

@Composable
private fun Header(x: ProgressPanel, page: ProgressPage?, local: Boolean, room: Room, active: Set<String>, close: (() -> Unit)?, leave: (() -> Unit)?) {
    val p = LocalYedu.current
    val side = if (room == Room.Phone) 18.dp else 24.dp
    Column(Modifier.fillMaxWidth().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = if (leave == null) side + 1.dp else 6.dp, end = if (local) side - 6.dp else 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (leave != null) Tap("Back", leave) { Icon("back", p.text, 22) }
            val title = if (local) "Progress" else page?.takeIf { it.tab == x.tab }?.board?.str("title")?.ifEmpty { null } ?: x.query.str("word").ifEmpty { titleOf(x.tab, x.language) }
            BoxWithConstraints(Modifier.weight(1f)) {
                // A title that nearly fits is set a little smaller rather than on two lines.
                val measure = androidx.compose.ui.text.rememberTextMeasurer()
                val full = if (local) 25f else 19.6f
                val style = progressText(full, FontWeight.SemiBold, Inter)
                val room = constraints.maxWidth
                val size = remember(title, room, full) {
                    val need = measure.measure(title, style, maxLines = 1, softWrap = false).size.width
                    if (need <= room) full else (full * room / need * .985f).takeIf { it >= full * .86f } ?: full
                }
                Say(title, size, p.text, Modifier.semantics { heading() }, FontWeight.SemiBold, lines = 2)
            }
            if (local || (page != null || x.message.isNotEmpty()) && page?.board == null && !x.query.str("word").isNotEmpty()) Languages(x, active, bare = true)
            if (!local) More(x, page)
            else if (close == null) LocalOpenSettings.current?.let { GlyphButton(Glyph.Settings, "Settings", onClick = it) }
        }
        if (local && room != Room.Wide && BuildConfig.EREADER_BUILD) {
            PageTabs(LOCAL_TABS, LOCAL_TABS.indexOf(x.tab)) { x.go(LOCAL_TABS[it]) }
        } else if (local && room != Room.Wide) {
            // Large text needs more than the width of a phone, and four words more than that of a small one.
            val large = LocalDensity.current.fontScale >= 1.3f || windowWidth() < 340
            Row((if (large) Modifier.horizontalScroll(rememberScrollState()) else Modifier.fillMaxWidth()).padding(start = if (room == Room.Phone) 14.dp else 16.dp, end = 16.dp), if (large) Arrangement.Start else if (room == Room.Phone) Arrangement.SpaceBetween else Arrangement.spacedBy(20.dp)) {
                LOCAL_TABS.forEach { tab ->
                    val on = x.tab == tab
                    Box(Modifier.width(IntrinsicSize.Max).clickable(role = Role.Tab) { x.go(tab) }.semantics { selected = on }.heightIn(min = 46.dp), Alignment.Center) {
                        Say(tab, 14.5f, if (on) p.accentText else p.muted, Modifier.padding(horizontal = 11.dp), FontWeight.Medium, lines = 1)
                        if (on) Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 5.dp).height(3.dp).background(p.accent, RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp)))
                    }
                }
            }
            Hairline()
        }
        if (x.working) {
            if (BuildConfig.EREADER_BUILD) Say("Loading…", 13f, p.muted, Modifier.padding(horizontal = side, vertical = 2.dp))
            else LinearProgressIndicator(Modifier.fillMaxWidth().height(2.dp).semantics { contentDescription = "Working" })
        }
    }
}
private fun titleOf(tab: String, language: BookLanguage) =
    directory(language.dictCode).flatMap { it.parts("places") }.firstOrNull { it.str("tab") == tab }?.str("title") ?: "Progress"

@Composable
private fun Tap(say: String, act: () -> Unit, content: @Composable () -> Unit) =
    Box(Modifier.size(48.dp).clip(RoundedCornerShape(24.dp)).clickable(role = Role.Button, onClick = act).clearAndSetSemantics { contentDescription = say; role = Role.Button; onClick { act(); true } }, Alignment.Center) { content() }

/** The reports beside this one, and its figures in full. */
@Composable
private fun More(x: ProgressPanel, page: ProgressPage?) {
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    Box {
        Tap("More", { open = true }) { Icon("more", p.text, 22) }
        val section = directory(x.language.dictCode).firstOrNull { s -> s.parts("places").any { it.str("tab") == x.tab } }
        val beside = section?.parts("places").orEmpty().filter { it.yes("listed") || it.str("tab") == x.tab }
        Choices(buildList {
            if (page != null && whole(page, x) != null) add(whole(page, x)!!)
            if (x.query.str("word").isEmpty()) beside.forEach { add(json("label" to it.str("label"), "on" to (it.str("tab") == x.tab), "danger" to it.yes("danger"),
                "nav" to true,
                "patch" to json("tab" to it.str("tab"), "page" to 0, "day" to null, "open" to null, "at" to null, "card" to null))) }
            val scope = page?.board?.obj("scope")
            if (scope != null && scope.opt("menu") !is JSONArray && page.board.obj("period") != null && scope.texts("books").isEmpty()) add(json("label" to "Choose books", "open" to "scope"))
            add(json("label" to "All reports", "nav" to true, "patch" to json("tab" to "Explore", "page" to 0, "day" to null, "open" to null, "at" to null, "find" to null, "find_in" to null, "card" to null)))
        }, open, x) { open = false }
    }
}

/** The button for everything a page can say, when its own layout leaves something out. */
private fun whole(page: ProgressPage, x: ProgressPanel): JSONObject? {
    val board = page.board ?: return null
    if (board.yes("rows") || board.yes("own") || (page.rows.none { !it.yes("nav") } && !page.data.yes("has_rows"))) return null
    val more = x.query.yes("more")
    return json("label" to if (more) "Hide all figures and settings" else "All figures and settings", "patch" to json("more" to !more))
}

@Composable
private fun Languages(x: ProgressPanel, active: Set<String>, bare: Boolean, globe: Boolean = true, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    val (first, rest) = remember(active) { partitionLanguages(BookLanguage.languageGroups, active) }
    val name = x.language.groupLabel
    Box(modifier) {
        val act = { open = true }
        Row(Modifier.then(if (bare) Modifier else Modifier.border(1.dp, p.border, RoundedCornerShape(8.dp))).clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = act)
            .clearAndSetSemantics { contentDescription = "Language: $name"; role = Role.Button; onClick { act(); true } }
            .heightIn(min = if (bare) 44.dp else 38.dp).then(if (bare) Modifier else Modifier.widthIn(min = if (globe) 136.dp else 108.dp)).padding(horizontal = if (bare) 6.dp else 11.dp), if (bare) Arrangement.spacedBy(7.dp) else Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (globe) Icon("globe", p.text, if (bare) 17 else 16)
            Say(name, if (bare) 15f else 14.5f, p.text, weight = FontWeight.Medium, lines = 1)
            }
            if (!bare) Spacer(Modifier.width(7.dp))
            Icon("down", p.muted, 13)
        }
        Choices((first + rest).map { json("label" to it.groupLabel, "on" to (it.dictCode == x.language.dictCode), "lang" to it.dictCode) }, open, x) { open = false }
    }
}

/** What the page covers: its time, its books and more ways to narrow it. */
@Composable
private fun Chips(x: ProgressPanel, board: JSONObject, local: Boolean, room: Room, active: Set<String>) {
    val p = LocalYedu.current
    val period = board.obj("period") ?: board.obj("turn")
    val scope = board.obj("scope")?.takeIf { !(local && x.tab == "Explore" && x.query.str("find_in").isEmpty()) }
    val filters = board.obj("filters")
    if (local && period == null && scope == null && filters == null) return
    val phone = room == Room.Phone
    // The language, a time and a way to narrow it fill the line of a phone. Books then have a line of their own.
    val books = phone && !local && period != null && scope != null && filters != null
    val month = phone && x.tab == "Calendar" && x.page?.day != true
    val stretch = phone && (!local || month)
    val large = LocalDensity.current.fontScale >= 1.3f
    // A small phone keeps the words and does without what is beside them.
    val small = phone && windowWidth() < 380
    Flow(if (small) 7.dp else 9.dp, 8.dp) {
        val middle = Modifier.align(Alignment.CenterVertically)
        if (!local) Languages(x, active, bare = false, globe = filters == null, modifier = middle)
        period?.let { v ->
            // The arrows of a wide window are the first choices of the list here.
            val turns = listOf("prev" to "Earlier", "next" to "Later").mapNotNull { (k, name) -> v.obj(k)?.takeIf { it.acts() }?.copy { put("label", name + str("label").let { if (it.isEmpty() || it.startsWith("Previous") || it.startsWith("Next")) "" else " · $it" }) } }
            Chip(v.str("label"), if (small && !local && filters != null) "" else if (v.has("prev") || v.has("next")) "calendar" else if (month) "hourglass" else "", if (month) v.parts("menu") else turns + v.parts("menu"), x, stretch, middle.then(if (stretch) Modifier.weight(1f) else Modifier), v.str("label"))
        }
        // The month turns beside what it shows, which leaves its name a line with the zoom.
        if (month) board.parts("main").firstOrNull()?.let { v -> if (v.has("prev") || v.has("next")) Row(middle) { Turn(v.obj("prev"), "left", x); Turn(v.obj("next"), "right", x) } }
        scope?.takeIf { !books }?.let { v -> ScopeChip(v, x, stretch, middle.then(if (stretch) Modifier.weight(1f) else Modifier)) }
        filters?.let { f ->
            // At the far end of a phone's line.
            Box(middle.then(if (local && !month && !large && phone) Modifier.weight(1f) else Modifier), Alignment.CenterEnd) { Press(f, x, Modifier, f.str("label")) {
                if (local && !month && !small) Row(Modifier.heightIn(min = 38.dp).padding(horizontal = 2.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Icon("filters", if (f.yes("on")) p.accentText else p.text, 19); Say(f.str("label"), 14.5f, if (f.yes("on")) p.accentText else p.text, weight = FontWeight.Medium, lines = 1)
                } else Box(Modifier.size(45.dp, 38.dp).border(1.dp, if (f.yes("on")) p.accent else p.border, RoundedCornerShape(8.dp)), Alignment.Center) { Icon("filters", if (f.yes("on")) p.accentText else p.text, 19) }
            } }
        }
        if (books && (scope.texts("books").isNotEmpty() || x.menu == "scope")) ScopeChip(scope, x, true, Modifier.fillMaxWidth())
    }
}

@Composable
private fun ScopeChip(v: JSONObject, x: ProgressPanel, stretch: Boolean, modifier: Modifier) {
    val menu = if (v.opt("menu") is JSONArray) v.parts("menu") else remember(v, x.page) { bookChoices(x, v.str("key"), v.texts("books"), v.yes("many"), json("label" to "All books", "on" to v.texts("books").isEmpty())) }
    val one = v.texts("books").singleOrNull()?.let { id -> x.host.book(id)?.title?.let { if (it.length > 12) it.take(12) + "…" else it } }
    Chip(one ?: v.str("label"), "", menu, x, stretch, modifier, one ?: v.str("label"), x.menu == "scope")
}

@Composable
private fun Chip(label: String, icon: String, menu: List<JSONObject>, x: ProgressPanel, stretch: Boolean, modifier: Modifier, say: String, wanted: Boolean = false) {
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    val act = { open = true }
    Box(modifier) {
        Row((if (stretch) Modifier.fillMaxWidth() else Modifier).border(1.dp, p.border, RoundedCornerShape(8.dp)).clip(RoundedCornerShape(8.dp)).then(if (menu.isEmpty()) Modifier else Modifier.clickable(role = Role.Button, onClick = act))
            .clearAndSetSemantics { contentDescription = "Showing: $say"; if (menu.isNotEmpty()) { role = Role.Button; onClick { act(); true } } }
            .heightIn(min = 38.dp).padding(horizontal = 11.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
            if (icon.isNotEmpty()) Icon(icon, p.text, 16)
            Say(label, 14f, p.text, Modifier.weight(1f, stretch), FontWeight.Medium, lines = 1)
            if (menu.isNotEmpty()) Icon("down", p.muted, 13)
        }
        Choices(menu, open || wanted && menu.isNotEmpty(), x) { open = false; x.menu = "" }
    }
}

/** The figures and settings that stand below a page, if it shows them. */
private fun below(page: ProgressPage, x: ProgressPanel): List<JSONObject> = page.board.let { board ->
    if (board == null || page.day && page.rows.isNotEmpty() && board.parts("main").isEmpty()) page.rows
    else if (board.yes("rows")) page.rows.filterNot { it.yes("nav") || it.yes("headline") }
    else if (x.query.yes("more") && !board.yes("own")) page.rows.filterNot { it.yes("nav") } else emptyList()
}

/** Where the figures of a page will stand while they are worked out. A quick page never shows it. */
@Composable
private fun Waiting(slow: Boolean) {
    val p = LocalYedu.current
    var on by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { delay(120); on = true }
    if (!on) return
    Column(Modifier.widthIn(max = 1040.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Box(Modifier.height(22.dp)) { if (slow) Say("Loading…", 14.5f, p.muted) }
        listOf(230.dp to .13f, 54.dp to .1f, 54.dp to .07f).forEach { (tall, tint) ->
            Box(Modifier.fillMaxWidth().height(tall).tile(mix(p.muted, p.mantle, tint), RoundedCornerShape(12.dp)))
        }
    }
}

@Composable
private fun Page(x: ProgressPanel, page: ProgressPage?, local: Boolean, room: Room, active: Set<String> = emptySet()) {
    val p = LocalYedu.current
    val side = if (room == Room.Phone) 18.dp else 24.dp
    val zoom by rememberUpdatedState { closer: Boolean ->
        page?.data?.obj("zoom")?.obj(if (closer) "in" else "out")?.let { x.activate(json("patch" to it)) }
        Unit
    }
    val prefix = remember { intArrayOf(0) }
    val req = x.reveal
    LaunchedEffect(page, req) {
        if (req == null || page == null) return@LaunchedEffect
        val rows = below(page, x)
        val n = rows.size
        if (n == 0) { x.consumeReveal(req.token); return@LaunchedEffect }
        val anchorIndex = req.anchor?.let { a -> rows.indexOfFirst { it.str("anchor") == a }.takeIf { it >= 0 } }
        val needPrefix = if (page.board != null) 1 else 0
        // Wait until the LazyColumn layout actually includes the expanded rows instead of guessing a frame count.
        var tries = 0
        while (prefix[0] < needPrefix && tries++ < 10) withFrameNanos { }
        snapshotFlow { x.list.layoutInfo.totalItemsCount to prefix[0] }
            .first { (total, p) -> p >= needPrefix && total >= p + n }
        val p = prefix[0]
        val total = x.list.layoutInfo.totalItemsCount
        val target = if (anchorIndex != null) p + anchorIndex else (p - 1).coerceAtLeast(0)
        x.list.scrollToItem(target.coerceIn(0, (total - 1).coerceAtLeast(0)))
        x.consumeReveal(req.token)
    }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        PagedLazyColumn(
            modifier = Modifier.fillMaxSize().then(if (page?.data?.obj("zoom") != null) Modifier.pinch { zoom(it) } else Modifier).imePadding(),
            state = x.list,
            contentPadding = PaddingValues(start = side, end = side, top = if (local) 16.dp else 9.dp, bottom = 32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            var count = 0
            // Above the page, since the button that failed may be far down.
            if (x.message.isNotEmpty()) {
                count++
                item("message") {
                    Row(Modifier.fillMaxWidth().padding(bottom = 14.dp).tile(mix(p.peach, p.mantle, .13f), RoundedCornerShape(9.dp)).padding(13.dp).semantics { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                        Icon("alert", p.peach, 20); Say(x.message, 14.5f, p.text, Modifier.weight(1f))
                        Box(Modifier.clip(RoundedCornerShape(7.dp)).clickable(role = Role.Button) { x.load(interactive = true) }.padding(8.dp)) { Say("Try again", 14.5f, p.accentText, weight = FontWeight.Medium) }
                    }
                }
            }
            if (page == null) {
                prefix[0] = 0
                if (x.message.isEmpty()) item("wait") { Waiting(x.working) }
                return@PagedLazyColumn
            }
            val board = page.board
            if (board != null) count += board(x, page, board, local, room, active)
            prefix[0] = count
            val rows = below(page, x)
            // A group keeps its place on the screen when it opens or closes.
            val used = HashSet<String>()
            itemsIndexed(rows, { i, r -> r.str("key").takeIf { it.isNotEmpty() && used.add(it) }?.let { "key $it" } ?: "row $i" }) { _, r -> Box(Modifier.padding(top = 14.dp).widthIn(max = 920.dp).fillMaxWidth()) { LegacyRow(r, x) } }
        }
    }
}

private fun LazyListScope.board(x: ProgressPanel, page: ProgressPage, board: JSONObject, local: Boolean, room: Room, active: Set<String>): Int {
    var emitted = 0
    val wide = room == Room.Wide
    val key = page.tab
    @Composable
    fun fit(top: Dp = 18.dp, content: @Composable () -> Unit) = Box(Modifier.padding(top = top).widthIn(max = 1040.dp).fillMaxWidth()) { content() }
    val calendar = key == "Calendar" && !page.day
    val month = calendar && room == Room.Phone
    // The name of the month stands above what it shows on a phone.
    if (month) board.parts("main").firstOrNull()?.let { v -> emitted++; item("$key month") { fit(0.dp) { Block(v.copy { remove("prev"); remove("next"); if (v.str("t") == "top") put("t", "head").put("title", v.str("value")).put("sub", "") }, x, true) } } }
    // The first of the filters needs no name; the others are reached through all of them.
    val plain = key == "Goals" && room == Room.Phone && x.query.str("g_filter").let { it.isEmpty() || it == "Active" } && x.menu != "scope"
    if (board.str("plain").isNotEmpty()) { emitted++; item("$key plain") { fit(6.dp) { Column(verticalArrangement = Arrangement.spacedBy(13.dp)) { Say(board.str("plain"), 14f, LocalYedu.current.muted); if (room == Room.Phone) Hairline() } } } }
    else if (!plain) { emitted++; item("$key chips") { fit(if (month) 16.dp else 0.dp) { Chips(x, board, local, room, active) } } }
    val form = board.parts("form")
    val goal = board.str("aside") == "goal"
    val card = board.obj("side")
    val milestone = board.obj("milestone")
    val links = board.obj("links")?.takeIf { it.parts("items").isNotEmpty() }
    val list = board.obj("list")?.takeIf { it.parts("items").isNotEmpty() || it.str("title").isNotEmpty() }
    val main = board.parts("main").let { all ->
        if (room == Room.Wide) return@let all
        // What a chart comes to stands below it, and a day has its own card.
        val foot = all.indexOfFirst { it.str("t") == "foot" }
        val rest = if (foot >= 0 && all.drop(foot + 1).any { it.str("t") == "lines" }) all.filterIndexed { i, _ -> i != foot } + all[foot] else all
        val sidePrimary = card?.obj("primary")?.str("label").orEmpty()
        val some = (if (month) rest.drop(1).filter { it.str("t") != "foot" } else rest).filterNot { v ->
            // Avoid stacking a narrow foot right above a SideCard with the identical primary action.
            v.str("t") == "foot" && v.yes("narrow") && card != null && list == null &&
                sidePrimary.isNotEmpty() && v.obj("button")?.str("label") == sidePrimary
        }
        some.mapIndexed { i, v ->
            if (i == 0 && key == "Filters") v.copy { board.obj("side")?.obj("secondary")?.let { put("button", it.copy { put("label", "Reset") }) } }
            else if (v.str("t") == "foot" && some.getOrNull(i + 1)?.str("t") == "foot") v.copy { put("bare", true) } else v
        }
    }
    val aside: @Composable () -> Unit = {
        if (goal) GoalCard(x)
        card?.let { SideCard(it, x) }
        milestone?.let { MilestoneCard(it, x) }
    }
    if (wide && (goal || card != null || milestone != null || form.isNotEmpty() && main.isNotEmpty())) {
        emitted++
        item("$key wide") { fit {
            Row(horizontalArrangement = Arrangement.spacedBy(28.dp)) {
                Column(Modifier.weight(1f)) { stack(if (main.isEmpty()) form else main, x, true) }
                Column(Modifier.width(320.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) { if (main.isNotEmpty() && form.isNotEmpty()) Column { stack(form, x, false) }; aside() }
            }
        } }
        emitted += list(x, key, list, room)
    } else {
        // The two reports most asked for, at hand below the search.
        val quick = if (key == "Explore" && room == Room.Phone && x.query.str("find").isEmpty() && x.query.str("find_in").isEmpty()) card?.let { c ->
            json("t" to "quick", "buttons" to JSONArray(listOfNotNull(c.obj("primary")?.copy { put("label", c.str("value")) }, c.obj("secondary")))) } else null
        val all = (main + form).flatMap { if (quick != null && it.str("t") == "find") listOf(it, quick) else listOf(it) }
        emitted += all.size
        itemsIndexed(all, { i, v -> "$key $i ${v.str("t")}" }) { i, v -> fit(if (i == 0) (if (plain) 0.dp else 16.dp) else space(all[i - 1].str("t"), v.str("t"))) { if (v.str("t") == "quick") Quick(v.parts("buttons"), x) else Block(v, x, i == 0, wide) } }
        // What the reader set for themselves stands before the books on a phone too.
        if (goal) { emitted++; item("$key goal") { fit(16.dp) { GoalCard(x) } } }
        // The chosen day belongs right below its month; pages that ask for their status first place SideCard before the list.
        val near = calendar
        val sideFirst = board.yes("side_first")
        if (near) card?.let { emitted++; item("$key side") { fit(22.dp) { DayCard(it, x) } } }
        if (!near && sideFirst) card?.let { emitted++; item("$key side") { fit(16.dp) { SideCard(it, x) } } }
        emitted += list(x, key, list, room)
        if (!near && !sideFirst) card?.let { emitted++; item("$key side") { fit(22.dp) { SideCard(it, x) } } }
        milestone?.let { emitted++; item("$key milestone") { fit { MilestoneCard(it, x) } } }
    }
    links?.let { emitted++; item("$key links") { fit(22.dp) { Links(it, x) } } }
    whole(page, x)?.let { b -> emitted++; item("$key whole") { fit { Outline(b, x, Modifier.fillMaxWidth()) } } }
    return emitted
}

/** The parts of a page below each other. */
@Composable
private fun stack(all: List<JSONObject>, x: ProgressPanel, wide: Boolean) = all.forEachIndexed { i, v ->
    Box(Modifier.padding(top = if (i == 0) 0.dp else space(all[i - 1].str("t"), v.str("t")))) { Block(v, x, i == 0, wide) }
}

/** The room between two parts: close within one thing, wider between the lines of a form. */
private fun space(before: String, t: String): Dp = when {
    before == "switch" && t == "switch" -> 0.dp
    t == "quick" || before == "quick" -> 12.dp
    before == "foot" && t == "foot" -> 2.dp
    t == "foot" || t == "legend" || t == "switch" || before == "head" && t == "rows" -> 12.dp
    t == "tiles" || t == "heat" || t == "table" -> 14.dp
    before in FORM || t in FORM -> 20.dp
    else -> 16.dp
}
private val FORM = setOf("fields", "days", "slider", "pair", "pick", "find", "result", "ends", "picture")

@Composable
private fun Quick(all: List<JSONObject>, x: ProgressPanel) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        all.forEach { b -> Press(b, x, Modifier.weight(1f)) {
            Box(Modifier.fillMaxWidth().heightIn(min = 36.dp).tile(mix(p.accent, p.base, TINT), RoundedCornerShape(8.dp)).padding(horizontal = 8.dp, vertical = 6.dp), Alignment.Center) {
                Say(b.str("label"), 14f, p.accentText, weight = FontWeight.Medium, lines = 2, align = TextAlign.Center)
            }
        } }
    }
}

private fun LazyListScope.list(x: ProgressPanel, key: String, list: JSONObject?, room: Room): Int {
    if (list == null) return 0
    val p = @Composable { LocalYedu.current }
    val all = list.parts("items")
    val more = list.obj("all")?.takeIf { it.acts() }
    // Everything else is behind its link, where there is one.
    val short = list.num("short")?.toInt()
    val shown = if (more == null || short == null) all else all.take(maxOf(short, if (room == Room.Phone) 3 else 6))
    item("$key list") { Column(Modifier.padding(top = 14.dp).widthIn(max = 1040.dp).fillMaxWidth(), Arrangement.spacedBy(2.dp)) {
        if (list.str("title").isNotEmpty()) Row(Modifier.fillMaxWidth().heightIn(min = 36.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Say(list.str("title"), 17.5f, p().text, Modifier.weight(1f).semantics { heading() }, FontWeight.SemiBold); Go(more, x)
        }
        if (list.str("sub").isNotEmpty()) Say(list.str("sub"), 13.5f, p().muted, Modifier.padding(bottom = 4.dp), lines = 3)
        Column { shown.forEachIndexed { i, v -> Item(v, i == shown.lastIndex, x) } }
    } }
    return 1
}

/** Every page beside the one that is open. */
@Composable
private fun Rail(x: ProgressPanel) {
    val p = LocalYedu.current
    val sections = remember(x.language) { directory(x.language.dictCode) }
    PagedColumn(
        modifier = Modifier.width(212.dp).fillMaxSize().background(p.mantle).statusBarsPadding(),
        inner = Modifier.padding(horizontal = 10.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        fun open(tab: String) = json("nav" to true, "patch" to json("tab" to tab, "page" to 0, "day" to null, "open" to null, "at" to null, "find" to null, "find_in" to null, "card" to null))
        @Composable
        fun line(label: String, icon: String, tab: String, inner: Boolean, danger: Boolean = false) {
            val on = x.tab == tab
            Press(open(tab), x, Modifier.fillMaxWidth().semantics { selected = on }) {
                Row(Modifier.fillMaxWidth().heightIn(min = if (inner) 38.dp else 44.dp).background(if (on && !p.isEInk) mix(p.accent, p.mantle, .16f) else p.mantle, RoundedCornerShape(8.dp)).inkEdge(RoundedCornerShape(8.dp), on).padding(start = if (inner) 40.dp else 11.dp, end = 8.dp), Arrangement.spacedBy(11.dp), Alignment.CenterVertically) {
                    if (!inner) Icon(icon, if (on) p.accentText else p.text, 19)
                    Say(label, 14.5f, if (danger) p.red else if (on) p.accentText else p.text, weight = if (on || !inner) FontWeight.Medium else null, lines = 1)
                }
            }
        }
        line("Explore", "search", "Explore", false)
        sections.forEach { s ->
            val places = s.parts("places").filter { it.yes("listed") }
            val here = s.parts("places").any { it.str("tab") == x.tab }
            line(s.str("label"), s.str("icon"), if (here) places.first().str("tab") else places.first().str("tab"), false)
            if (here && places.size > 1) places.forEach { line(it.str("label"), "", it.str("tab"), true, it.yes("danger")) }
        }
    }
}

/** The panels of the app, which live as long as it does. */
internal class ProgressPanels(private val model: OfflineLibraryModel, private val ctx: Context, private val scope: CoroutineScope) {
    private var root: ProgressPanel? = null
    private var over: Pair<Pair<BookLanguage, JSONObject>, ProgressPanel>? = null
    fun main(language: BookLanguage, start: String?): ProgressPanel {
        val p = root ?: ProgressPanel(LibraryProgressHost(model, ctx), language, start?.let { runCatching { JSONObject(it) }.getOrNull() } ?: json("tab" to "Overview", "restore" to true), scope).also { root = it }
        return p
    }
    fun over(ask: Pair<BookLanguage, JSONObject>): ProgressPanel =
        over?.takeIf { it.first === ask }?.second ?: ProgressPanel(LibraryProgressHost(model, ctx), ask.first, ask.second, scope).also { over = ask to it }
    fun closeOver() { over?.second?.clearMemory(); over = null }
    fun trimMemory() {
        root?.clearMemory()
        over?.second?.clearMemory()
    }
}

/** Progress as a place of its own among those of the app. */
@Composable
internal fun ProgressHome(model: OfflineLibraryModel, language: BookLanguage, active: Set<String>, spoke: (BookLanguage) -> Unit, go: (String, JSONObject) -> Unit, passage: suspend (JSONObject) -> Unit) {
    var kept by rememberSaveable { mutableStateOf<String?>(null) }
    val x = remember(model) { model.progressPanels.main(language, kept) }
    androidx.compose.runtime.DisposableEffect(model) {
        onDispose { model.trimProgressMemory(releaseShelf = true) }
    }
    LaunchedEffect(x.query) { kept = x.query.toString() }
    LaunchedEffect(language) { if (language.dictCode != x.language.dictCode) x.show(language, json("tab" to x.tab, "restore" to true)) }
    x.spoke = spoke
    ProgressActions(x, model, go, passage)
    ProgressScreen(x, active)
}

/** Progress over whatever led to one of its pages. */
@Composable
internal fun ProgressOver(model: OfflineLibraryModel, ask: Pair<BookLanguage, JSONObject>, active: Set<String>, go: (String, JSONObject) -> Unit, passage: suspend (JSONObject) -> Unit, close: () -> Unit) {
    val x = remember(ask) { model.progressPanels.over(ask) }
    val shut = { model.progressPanels.closeOver(); close() }
    ProgressActions(x, model, go, passage)
    Dialog({ if (!x.deep || !x.goBack()) shut() }, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        NoDim()
        Surface(Modifier.fillMaxSize(), color = LocalYedu.current.base, contentColor = LocalYedu.current.text) {
            Box(Modifier.fillMaxSize().navigationBarsPadding()) { ProgressScreen(x, active, shut) }
        }
    }
}

private fun fileName(name: String) = name.replace(Regex("[\\\\/:*?\"<>|]"), "_")

/** What leaves the page: files, other apps and the rest of 夜读. */
@Composable
internal fun ProgressActions(x: ProgressPanel, model: OfflineLibraryModel, go: (String, JSONObject) -> Unit, passage: suspend (JSONObject) -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var saving by rememberSaveable { mutableStateOf<String?>(null) }
    val read = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let { x.load("read", it) } }
    val ranks = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let { x.load("ranks_file", it) } }
    val write = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { it?.let { x.load("export", it) } }
    val history = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-ndjson")) { it?.let { x.manage(json("op" to "export"), it) } }
    val writeText = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        val text = saving
        saving = null
        if (uri != null && text != null) scope.launch {
            x.toast = try {
                withContext(Dispatchers.IO) { checkNotNull(ctx.contentResolver.openOutputStream(uri, "wt")).bufferedWriter().use { it.write(text) } }
                "Saved"
            } catch (e: CancellationException) { throw e } catch (e: Exception) { e.told ?: "Could not save" }
        }
    }
    val savePicture = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri ->
        val image = x.picture
        if (uri != null && image != null) scope.launch {
            x.toast = try { writePng(ctx.contentResolver, uri, image); "Picture saved" }
            catch (e: CancellationException) { throw e } catch (e: Exception) { "The picture was not saved: ${e.told}. Try again." }
        }
    }
    val said by rememberUpdatedState(go)
    var pendingRemoveSession by remember { mutableStateOf<RemoveSessionConfirmModel?>(null) }
    x.outside = { action, b ->
        fun attempt(failed: String, act: suspend () -> Unit) { scope.launch { try { act() } catch (e: CancellationException) { throw e } catch (e: Exception) { x.toast = e.told ?: failed } } }
        when (action) {
            "read" -> read.launch(arrayOf("application/json", "text/plain", "application/octet-stream"))
            "ranks_file" -> ranks.launch(arrayOf("text/*", "application/octet-stream"))
            "history_export" -> history.launch("hanstat-history-${x.language.dictCode}.jsonl")
            "export" -> if (b.str("text").isNotEmpty()) { saving = b.str("text"); writeText.launch(fileName(b.str("name").ifEmpty { "progress.txt" })) }
                else write.launch("hanstat-progress-${x.language.dictCode}.json")
            "copy" -> {
                (ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("夜读", b.str("text")))
                // Newer systems say so themselves.
                if (android.os.Build.VERSION.SDK_INT < 33) x.toast = "Copied"
            }
            "picture_save" -> savePicture.launch(fileName(b.str("name").ifEmpty { "夜读.png" }))
            "picture_share" -> x.picture?.let { image ->
                val name = b.str("name").ifEmpty { "夜读.png" }
                attempt("The picture was not shared. Try again.") { ctx.startActivity(withContext(Dispatchers.IO) { sharePictureIntent(ctx, image, name) }) }
            }
            "note" -> {
                val id = b.optLong("note")
                val intent = Intent(Intent.ACTION_VIEW, Uri.parse("content://com.ichi2.anki.flashcards/notes/$id")).setPackage("com.ichi2.anki")
                runCatching { ctx.startActivity(intent) }.onFailure { x.toast = "Note viewer unavailable · search AnkiDroid for nid:$id" }
            }
            "overlay" -> attempt("Could not read Progress") {
                val then = withContext(Dispatchers.IO) {
                    model.history.drain()
                    val known = JSONObject(model.history.request(json("op" to "known_at", "lang" to x.language.dictCode, "at" to b.getLong("at"),
                        "today" to localReadingDayEpoch(model.trackerSettings.dayStartHour)))).getJSONArray("words")
                    OfflineLibraryModel.ReaderThen(b.getString("book"), b.str("day"), model.vocabularyOf(x.language, List(known.length(), known::getString)))
                }
                said("book", b)
                model.readerThen = then
            }
            "passage" -> attempt("Passage unavailable") { passage(b) }
            "remove_session" -> {
                val sid = b.str("session")
                if (sid.isNotEmpty()) {
                    val startSecs = b.optLong("start_ms", 0L).coerceAtLeast(0L) / 1000L
                    val endSecs = b.optLong("end_ms", 0L).coerceAtLeast(0L) / 1000L
                    val dayEpoch = b.num("day")?.toLong()
                    pendingRemoveSession = RemoveSessionConfirmModel(
                        sessionIds = listOf(sid),
                        bookTitle = b.str("title").ifEmpty { "Removed book" },
                        language = x.language,
                        dateLabel = formatSessionDateForConfirm(startSecs, endSecs, dayEpoch),
                        durationSeconds = (b.optLong("ms", 0L).coerceAtLeast(0L) / 1000L).toInt(),
                        chars = b.optLong("units", 0L).coerceAtLeast(0L),
                        segmentCount = 1,
                    )
                }
            }
            else -> said(action, b.copy { put("language", x.language.name) })
        }
    }
    pendingRemoveSession?.let { target ->
        RemoveSessionConfirmDialog(
            model = target,
            syncActive = model.isSyncActive,
            onDismiss = { pendingRemoveSession = null },
            onConfirm = {
                pendingRemoveSession = null
                scope.launch {
                    try {
                        model.removePastSessions(target.sessionIds)
                        if (x.query.str("open") in target.sessionIds) {
                            if (!x.goBack()) {
                                x.activate(json("patch" to json("open" to "", "page" to 0)))
                            }
                        } else {
                            x.fresh()
                        }
                        x.toast = "Reading session removed"
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        x.toast = e.told ?: "Could not remove session"
                    }
                }
            },
        )
    }
}
