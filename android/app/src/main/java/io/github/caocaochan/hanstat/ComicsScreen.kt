package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.LruCache
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.ComicCard
import io.github.caocaochan.hanstat.readerbridge.ComicEntry
import io.github.caocaochan.hanstat.readerbridge.ComicGoing
import io.github.caocaochan.hanstat.readerbridge.ComicList
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private val covers = object : LruCache<String, ImageBitmap>(if (BuildConfig.EREADER_BUILD) 12 shl 20 else 64 shl 20) {
    override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
}

internal fun trimComicCoverCache() {
    covers.evictAll()
}

private fun readCover(path: String): ImageBitmap? {
    if (!File(path).isFile) return null
    // Kept by the graphics chip: nothing is uploaded while the shelf scrolls.
    val options = BitmapFactory.Options().apply { inPreferredConfig = Bitmap.Config.HARDWARE }
    return BitmapFactory.decodeFile(path, options)?.asImageBitmap()
}

private fun languageLabel(tag: String) =
    BookLanguage.languageGroups.firstOrNull { it.dictCode == tag }?.groupLabel ?: tag

/** "Volume 2 · Page 41 of 188" */
private fun ComicEntry.whereabouts() = listOf(volume, place).filter { it.isNotEmpty() }.joinToString(" · ")

/** The series' name for a volume, else the title. */
private fun ComicEntry.shownName() = if (volume.isEmpty() || series.isEmpty()) title else series

@Composable
private fun fontOf(comic: ComicEntry): FontFamily? = if (comic.language == "zh") LocalChineseUiFont.current else null

/** A comic's cover, 2 wide and 3 high: [shown] while it is being chosen. [made] changes when covers were made. */
@Composable
internal fun ComicCover(comic: ComicEntry, made: Int, modifier: Modifier = Modifier, radius: Dp = 8.dp, shown: ShownCover? = null) {
    val p = LocalYedu.current
    val eink = LocalYeduSurface.current.eink
    // Another choice is another file.
    var isLooked by remember(comic.cover) { mutableStateOf(false) }
    val read by produceState(covers.get(comic.cover)?.let { comic.cover to it }, comic.cover, made) {
        if (value?.first != comic.cover || covers.get(comic.cover) == null) {
            value = withContext(Dispatchers.IO) { readCover(comic.cover)?.also { covers.put(comic.cover, it) } }?.let { comic.cover to it }
        }
        isLooked = true
    }
    val picture = if (shown != null) shown.image else read?.takeIf { it.first == comic.cover }?.second
    val shape = RoundedCornerShape(radius)
    Box(modifier.aspectRatio(2f / 3f).clip(shape).tile(p.surface, shape)) {
        if (picture != null) {
            val filter = if (LocalEInkSettings.current.grayscaleImages) EInkComposeGrayscaleFilter else null
            CoverPart(shown ?: ShownCover(picture), picture, filter)
        } else if (shown != null || isLooked) CoverCard(comic.shownName(), comic.language == "zh")
        Box(Modifier.matchParentSize().border(if (eink) 1.5.dp else 1.dp, if (eink) p.border else p.text.soft(0.10f), shape))
    }
}

/** What the shelf asks of the app around it. */
internal class ComicActions(
    val open: (String) -> Unit,
    val series: (String) -> Unit,
    val details: (String) -> Unit,
    val addFiles: () -> Unit,
    val addFolder: () -> Unit,
    val website: (String) -> Unit,
    val bilibili: (BiliOpen) -> Unit,
)

/** The buttons in the top bar. */
@Composable
internal fun ComicsBarActions(tab: ComicsTab, searching: Boolean, onSearch: (Boolean) -> Unit, actions: ComicActions) {
    when (tab.web.section) {
        ComicSection.Bilibili -> return BiliBarActions(tab.bili, searching, onSearch, actions.bilibili)
        // Keeps the bar's height.
        ComicSection.Web -> return Spacer(Modifier.size(48.dp))
        ComicSection.Mine -> Unit
    }
    var adding by remember { mutableStateOf(false) }
    if (tab.list?.comics?.isNotEmpty() == true) {
        GlyphButton(if (searching) Glyph.Close else Glyph.Find, if (searching) "End the search" else "Search comics") {
            if (searching) tab.find("")
            onSearch(!searching)
        }
    }
    Box {
        GlyphButton(Glyph.AddBooks, "Add comics") { adding = true }
        DropdownMenu(adding, { adding = false }, containerColor = LocalYedu.current.mantle) {
            MenuRow("Choose files…", Glyph.Import) { adding = false; actions.addFiles() }
            MenuRow("Choose a folder…", Glyph.Folder) { adding = false; actions.addFolder() }
        }
    }
}

@Composable
private fun MenuRow(label: String, glyph: Glyph, onClick: () -> Unit) {
    val p = LocalYedu.current
    DropdownMenuItem({ Text(label, color = p.text) }, onClick, leadingIcon = { Symbol(glyph, p.muted, 20) })
}

/** The comics a menu or a question is about. */
private class Chosen(val title: String, val comics: List<ComicEntry>, val next: ComicEntry)

@Composable
internal fun ComicsScreen(tab: ComicsTab, searching: Boolean, onSearch: (Boolean) -> Unit, actions: ComicActions) = Column(Modifier.fillMaxSize()) {
    val showBilibili = visibleLanguageFlags(LocalVisibleLangCodes.current).hasZh
    val sections = remember(showBilibili) {
        if (showBilibili) ComicSection.entries else ComicSection.entries.filter { it != ComicSection.Bilibili }
    }
    val activeSection = if (tab.web.section in sections) tab.web.section else ComicSection.Mine
    YeduSegmentedControl(
        sections, activeSection, ComicSection::label,
        {
            if (it != tab.web.section) {
                if (searching) tab.find("")
                onSearch(false)
            }
            tab.web.choose(it)
        },
        Modifier.padding(horizontal = 20.dp, vertical = 8.dp).widthIn(max = 420.dp).align(Alignment.CenterHorizontally),
    )
    Box(Modifier.weight(1f).fillMaxWidth()) {
        when (activeSection) {
            ComicSection.Mine -> Shelf(tab, searching, actions)
            ComicSection.Bilibili -> BiliSection(tab.bili, searching, onSearch, actions.bilibili, actions.website)
            ComicSection.Web -> ComicWebStart(tab.web, actions.website)
        }
    }
}

@Composable
private fun Shelf(tab: ComicsTab, searching: Boolean, actions: ComicActions) {
    LaunchedEffect(tab) { tab.reload() }
    val list = tab.list ?: return
    if (list.comics.isEmpty()) {
        EmptyShelf(actions, list.elsewhere)
        return
    }
    var removing by remember { mutableStateOf<Chosen?>(null) }
    val grid = rememberLazyGridState()
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 720.dp
        val finding = searching && tab.find.isNotBlank()
        val going = if (finding) emptyList() else list.going.map { list.comics[it.toInt()] }
        ComicGrid(grid, maxWidth) {
            if (searching) item("search", { GridItemSpan(maxLineSpan) }, "search") { SearchField(tab) }
            going.firstOrNull()?.let { first ->
                item("hero", { GridItemSpan(maxLineSpan) }, "hero") {
                    val card = list.cards.firstOrNull { c -> c.comics.any { list.comics[it.toInt()].id == first.id } }
                    if (wide && going.size > 1) {
                        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            Hero(tab, first, card, actions, Modifier.weight(1.7f))
                            AlsoOpen(tab, going.drop(1), actions, Modifier.weight(1f))
                        }
                    } else Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                        Hero(tab, first, card, actions, Modifier.fillMaxWidth())
                        if (going.size > 1) AlsoOpen(tab, going.drop(1), actions, Modifier.fillMaxWidth())
                    }
                }
            }
            item("heading", { GridItemSpan(maxLineSpan) }, "heading") { ShelfHeading(tab, list, finding) }
            if (list.cards.isEmpty()) item("none", { GridItemSpan(maxLineSpan) }, "none") {
                Text("No comic matches.", Modifier.padding(vertical = 32.dp), color = LocalYedu.current.muted, textAlign = TextAlign.Center)
            }
            items(list.cards, { it.key }, contentType = { "card" }) { card ->
                val comics = card.comics.map { list.comics[it.toInt()] }
                val next = list.comics[card.next.toInt()]
                Tile(
                    tab, Chosen(card.title, comics, next), card.title, card.note, card.progress, actions, { removing = it },
                ) { if (comics.size > 1) actions.series(card.key) else actions.open(next.id) }
            }
            if (list.elsewhere.isNotEmpty() && !finding) item("elsewhere", { GridItemSpan(maxLineSpan) }, "elsewhere") {
                Elsewhere(list.elsewhere)
            }
        }
    }
    removing?.let { chosen -> RemoveComics(chosen, { removing = null }) { tab.remove(chosen.comics) } }
}

@Composable
internal fun ComicGrid(
    state: LazyGridState,
    width: Dp,
    content: androidx.compose.foundation.lazy.grid.LazyGridScope.() -> Unit,
) = PagedLazyGrid(
    // Three on a phone.
    GridCells.Adaptive(if (width < 560.dp) 96.dp else 136.dp),
    Modifier.fillMaxSize(),
    state,
    PaddingValues(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 28.dp),
    verticalArrangement = Arrangement.spacedBy(16.dp),
    horizontalArrangement = Arrangement.spacedBy(14.dp),
    content = content,
)

@Composable
private fun SearchField(tab: ComicsTab) {
    val focus = remember { FocusRequester() }
    val keyboard = LocalFocusManager.current
    LaunchedEffect(Unit) { if (tab.find.isEmpty()) focus.requestFocus() }
    OutlinedTextField(
        tab.find, tab::find, Modifier.fillMaxWidth().focusRequester(focus), placeholder = { Text("Search comics") },
        leadingIcon = { Symbol(Glyph.Find, LocalYedu.current.muted, 20) }, singleLine = true, shape = RoundedCornerShape(12.dp),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions { keyboard.clearFocus() },
    )
}

@Composable
private fun ShelfHeading(tab: ComicsTab, list: ComicList, finding: Boolean) {
    val p = LocalYedu.current
    var sorting by remember { mutableStateOf(false) }
    val sorts = listOf("recent" to "Recent", "title" to "Title", "added" to "Added")
    Column {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                if (finding) "Found" else "All comics", Modifier.semantics { heading() }, color = p.text,
                style = MaterialTheme.typography.titleMedium,
            )
            Text("  ${list.cards.size}", Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodyMedium)
            Box {
                Row(
                    Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button) { sorting = true }.padding(horizontal = 8.dp, vertical = 10.dp),
                    Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
                ) {
                    Text(sorts.firstOrNull { it.first == tab.sort }?.second ?: "Recent", color = p.muted, style = MaterialTheme.typography.labelLarge)
                    Symbol(Glyph.Expand, p.muted, 14)
                }
                DropdownMenu(sorting, { sorting = false }, containerColor = p.mantle) {
                    sorts.forEach { (tag, label) ->
                        val on = tag == tab.sort
                        DropdownMenuItem(
                            { Text(label, color = if (on) p.accentText else p.text) }, { sorting = false; tab.sortBy(tag) },
                            trailingIcon = if (on) ({ Symbol(Glyph.Confirm, p.accentText, 18) }) else null,
                        )
                    }
                }
            }
        }
        if (list.languages.size > 1) ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(tab.language == null, { tab.filter(null) }, { Text("All", maxLines = 1) })
            list.languages.forEach { FilterChip(tab.language == it, { tab.filter(it) }, { Text(languageLabel(it), maxLines = 1) }) }
        }
    }
}

@Composable
private fun Hero(tab: ComicsTab, comic: ComicEntry, card: ComicCard?, actions: ComicActions, modifier: Modifier) {
    val p = LocalYedu.current
    val begun = comic.opened != null
    YeduCard(modifier) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            ComicCover(comic, tab.covers, Modifier.width(98.dp).clickable(onClickLabel = "Read", role = Role.Button) { actions.open(comic.id) })
            Column(Modifier.weight(1f), Arrangement.spacedBy(7.dp)) {
                Text(if (begun) "CONTINUE READING" else "NEXT VOLUME", color = p.accentText, style = kickerStyle())
                Text(
                    comic.shownName(), color = p.text, fontFamily = fontOf(comic), style = MaterialTheme.typography.titleLarge,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
                Text(comic.whereabouts(), color = p.muted, style = MaterialTheme.typography.bodyMedium)
                ProgressLine(comic.progress, p.accent, Modifier.fillMaxWidth())
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button({ actions.open(comic.id) }) { Text(if (begun) "Continue" else "Start") }
                    if (card != null && card.comics.size > 1) OutlinedButton({ actions.series(card.key) }) { Text("Volumes") }
                }
            }
        }
    }
}

@Composable
private fun AlsoOpen(tab: ComicsTab, comics: List<ComicEntry>, actions: ComicActions, modifier: Modifier) {
    val p = LocalYedu.current
    YeduCard(modifier, verticalSpacing = 4.dp) {
        Text("ALSO OPEN", color = p.accentText, style = kickerStyle())
        comics.forEach { comic ->
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button) { actions.open(comic.id) }.padding(vertical = 5.dp),
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
            ) {
                ComicCover(comic, tab.covers, Modifier.width(34.dp), 4.dp)
                Column(Modifier.weight(1f)) {
                    Text(
                        comic.shownName(), color = p.text, fontFamily = fontOf(comic), style = MaterialTheme.typography.titleSmall,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Text(comic.whereabouts(), color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                comic.opened?.let { Text(formatRelativeReadAge(it), color = p.muted, style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Tile(
    tab: ComicsTab,
    chosen: Chosen,
    title: String,
    note: String,
    progress: Float,
    actions: ComicActions,
    onRemove: (Chosen) -> Unit,
    onClick: () -> Unit,
) {
    val p = LocalYedu.current
    var menu by remember { mutableStateOf(false) }
    val stacked = chosen.comics.size > 1
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp))
            .combinedClickable(role = Role.Button, onLongClickLabel = "More", onLongClick = { menu = true }, onClick = onClick),
    ) {
        Box(Modifier.fillMaxWidth()) {
            // The volumes behind the one on top.
            if (stacked) Box(
                Modifier.align(Alignment.TopCenter).fillMaxWidth(0.86f).height(18.dp).clip(RoundedCornerShape(8.dp))
                    .background(p.border),
            )
            ComicCover(chosen.next, tab.covers, Modifier.padding(top = 6.dp).fillMaxWidth())
        }
        Row(Modifier.padding(top = 7.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    title, color = p.text, fontFamily = fontOf(chosen.next), style = MaterialTheme.typography.titleSmall,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(note, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Box {
                Box(
                    Modifier.size(28.dp).clip(CircleShape).clickable(role = Role.Button) { menu = true }
                        .semantics { contentDescription = "More for $title" },
                    Alignment.Center,
                ) { Symbol(Glyph.More, p.muted, 18) }
                CardMenu(menu, { menu = false }, tab, chosen, actions, onRemove)
            }
        }
        if (progress > 0f) ProgressLine(progress.coerceAtLeast(0.02f), p.accent, Modifier.padding(top = 6.dp).fillMaxWidth())
    }
}

@Composable
private fun CardMenu(
    open: Boolean,
    onClose: () -> Unit,
    tab: ComicsTab,
    chosen: Chosen,
    actions: ComicActions,
    onRemove: (Chosen) -> Unit,
) {
    val done = chosen.comics.all { it.progress >= 1f }
    val begun = chosen.comics.any { it.opened != null || it.finished != null }
    DropdownMenu(open, onClose, containerColor = LocalYedu.current.mantle) {
        val read = if (done) "Read again" else if (chosen.next.opened != null) "Continue" else "Read"
        MenuRow(read, Glyph.Reader) { onClose(); actions.open(chosen.next.id) }
        if (!done) MenuRow("Mark as finished", Glyph.Complete) { onClose(); tab.finish(chosen.comics, true) }
        if (begun) MenuRow("Mark as not started", Glyph.Undo) { onClose(); tab.finish(chosen.comics, false) }
        if (chosen.comics.size == 1) MenuRow("Details", Glyph.Edit) { onClose(); actions.details(chosen.next.id) }
        HorizontalDivider(color = LocalYedu.current.border)
        MenuRow(if (chosen.comics.size == 1) "Remove from Comics" else "Remove the series", Glyph.Delete) { onClose(); onRemove(chosen) }
    }
}

@Composable
private fun RemoveComics(chosen: Chosen, onClose: () -> Unit, onRemove: () -> Unit) {
    val one = chosen.comics.size == 1
    val copied = chosen.comics.count { it.copied }
    val files = when {
        copied == 0 -> if (one) "The file stays where it is." else "The files stay where they are."
        copied == chosen.comics.size -> if (one) "夜读’s own copy is deleted." else "夜读’s own copies are deleted."
        else -> "The files stay where they are, but 夜读’s own copies of $copied of them are deleted."
    }
    val what = if (one) "“${chosen.next.title}”" else "“${chosen.title}”, ${chosen.comics.size} volumes,"
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(if (one) "Remove this comic?" else "Remove this series?") },
        text = { Text("$what will leave your Comics, with your place and corrections. $files") },
        confirmButton = { TextButton({ onClose(); onRemove() }) { Text("Remove", color = LocalYedu.current.red) } },
        dismissButton = { TextButton(onClose) { Text("Cancel") } },
    )
}

@Composable
private fun EmptyShelf(actions: ComicActions, elsewhere: List<ComicEntry>) {
    val p = LocalYedu.current
    PagedColumn(
        Modifier.fillMaxSize(), Modifier.padding(horizontal = 28.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp), horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        val filter = if (LocalEInkSettings.current.grayscaleImages) EInkComposeGrayscaleFilter else null
        Image(painterResource(R.drawable.comics_empty), null, Modifier.widthIn(max = 330.dp).fillMaxWidth(), contentScale = ContentScale.FillWidth, colorFilter = filter)
        Text("Read comics, look up any word", color = p.text, style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
        Text("Tap a word in the picture to see its meaning.", color = p.muted, textAlign = TextAlign.Center)
        Button(actions.addFiles, Modifier.padding(top = 10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Symbol(Glyph.Import, p.onAccent, 18)
                Text("Choose files")
            }
        }
        OutlinedButton(actions.addFolder) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Symbol(Glyph.Folder, p.accentText, 18)
                Text("Choose a folder")
            }
        }
        Text(
            "CBZ, CBR, CB7, CBT, or a folder of pictures. The files stay where they are.", color = p.muted,
            style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center,
        )
        if (elsewhere.isNotEmpty()) Elsewhere(elsewhere)
    }
}

/** Comics on the user's other devices, with the place that waits for the file. */
@Composable
private fun Elsewhere(comics: List<ComicEntry>) {
    val p = LocalYedu.current
    var open by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().padding(top = 8.dp), Arrangement.spacedBy(8.dp)) {
        Row(
            Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button) { open = !open }.padding(vertical = 12.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Text("On your other devices  ${comics.size}", color = p.muted, style = MaterialTheme.typography.labelLarge)
            Symbol(if (open) Glyph.Expand else Glyph.Next, p.muted, 14)
        }
        if (open) {
            Text("Add the same file here, and it opens where you stopped.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            for (comic in comics) Column {
                Text(
                    comic.title, color = p.text, fontFamily = fontOf(comic), style = MaterialTheme.typography.titleSmall,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(comic.whereabouts(), color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** A comic among the books on Home; its note says where it comes from. */
@Composable
internal fun HomeComic(going: ComicGoing, tab: ComicsTab, onOpen: () -> Unit, modifier: Modifier) {
    val p = LocalYedu.current
    Column(modifier.clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onOpen), Arrangement.spacedBy(5.dp)) {
        going.file?.let { ComicCover(it, tab.covers, Modifier.fillMaxWidth()) }
        // Asks the site only once the user has read what this is.
        going.bilibili?.let {
            SitePicture(if (tab.bili.noted) it.cover else "", Modifier.fillMaxWidth().aspectRatio(2f / 3f), alone = it.title)
        }
        ProgressLine(going.progress, p.accent, Modifier.fillMaxWidth())
        Text(
            going.title, fontFamily = going.file?.let { fontOf(it) } ?: LocalChineseUiFont.current.takeIf { going.file == null },
            style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        Text(going.note, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The volumes of a series. */
@Composable
internal fun ComicSeriesScreen(tab: ComicsTab, key: String, actions: ComicActions, onGone: () -> Unit) {
    LaunchedEffect(tab) { tab.reload() }
    val list = tab.list ?: return
    val card = list.cards.firstOrNull { it.key == key && it.comics.size > 1 }
    LaunchedEffect(card == null) { if (card == null) onGone() }
    if (card == null) return
    val p = LocalYedu.current
    var removing by remember { mutableStateOf<Chosen?>(null) }
    val volumes = card.comics.map { list.comics[it.toInt()] }
    val next = list.comics[card.next.toInt()]
    BoxWithConstraints(Modifier.fillMaxSize()) {
        ComicGrid(rememberLazyGridState(), maxWidth) {
            item("top", { GridItemSpan(maxLineSpan) }, "top") {
                val done = volumes.count { it.progress >= 1f }
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(card.title, color = p.text, fontFamily = fontOf(next), style = MaterialTheme.typography.headlineSmall)
                    Text("${volumes.size} volumes · $done finished", color = p.muted, style = MaterialTheme.typography.bodyMedium)
                    ProgressLine(card.progress, p.accent, Modifier.fillMaxWidth())
                    if (done < volumes.size) Button({ actions.open(next.id) }) {
                        val what = next.volume.replaceFirstChar { it.lowercase() }
                        Text("${if (next.opened != null) "Continue" else "Start"} $what".trim())
                    }
                }
            }
            items(volumes, { it.id }, contentType = { "card" }) { comic ->
                Tile(
                    tab, Chosen(comic.title, listOf(comic), comic), comic.volume.ifEmpty { comic.title }, comic.place, comic.progress,
                    actions, { removing = it },
                ) { actions.open(comic.id) }
            }
        }
    }
    removing?.let { chosen -> RemoveComics(chosen, { removing = null }) { tab.remove(chosen.comics) } }
}

/** A comic's names, language and file. */
@Composable
internal fun ComicDetailsScreen(tab: ComicsTab, id: String, authors: () -> List<String>, onDone: () -> Unit) {
    LaunchedEffect(tab) { if (tab.list == null) tab.reload() }
    val list = tab.list ?: return
    val comic = tab.comic(id)
    LaunchedEffect(comic == null) { if (comic == null) onDone() }
    if (comic == null) return
    val p = LocalYedu.current
    var title by rememberSaveable(id) { mutableStateOf(comic.title) }
    var author by rememberSaveable(id) { mutableStateOf(comic.author) }
    var series by rememberSaveable(id) { mutableStateOf(comic.series) }
    var number by rememberSaveable(id) { mutableStateOf(comic.number) }
    var language by rememberSaveable(id) { mutableStateOf(comic.language) }
    var rightToLeft by rememberSaveable(id) { mutableStateOf(comic.rightToLeft) }
    var removing by remember { mutableStateOf(false) }
    val folder = comic.kind == "folder"
    val again = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let { at -> tab.findAgain(comic, at) } }
    val folderAgain = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { it?.let { at -> tab.findAgain(comic, at) } }
    val text = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let { at -> tab.addText(comic, at) } }
    val free = tab.busy == null
    PagedColumn(
        Modifier.fillMaxSize().imePadding(), Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        val other = tab.other
        if (other != null) Notice("This looks like another comic", "It has other pages. Your place and corrections stay if you use it.") {
            OutlinedButton({ tab.findAgain(comic, other, force = true) }, enabled = free) { Text("Use it anyway") }
        } else if (tab.missing == id) Notice(
            "This comic is not where it was", "It was moved, renamed or deleted, or its storage is not connected.",
        ) {
            Button({ if (folder) folderAgain.launch(null) else again.launch(arrayOf("*/*")) }, enabled = free) { Text("Find it again") }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            EditableCover("Change the cover", { tab.editCover(comic) }.takeIf { free }) { ComicCover(comic, tab.covers, Modifier.width(98.dp)) }
            Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
                Text(comic.title, color = p.text, fontFamily = fontOf(comic), style = MaterialTheme.typography.titleMedium, maxLines = 3, overflow = TextOverflow.Ellipsis)
                Text(comic.whereabouts(), color = p.muted, style = MaterialTheme.typography.bodyMedium)
                if (comic.author.isNotEmpty()) Text(comic.author, color = p.muted, fontFamily = fontOf(comic), style = MaterialTheme.typography.bodyMedium)
                Text(aboutFile(comic), color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        OutlinedTextField(title, { title = it }, Modifier.fillMaxWidth(), label = { Text("Title") }, singleLine = true)
        Column {
            NameField("Author", author, { author = it }, BookLanguage.languageGroups.firstOrNull { it.dictCode == comic.language }, authors)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            OutlinedTextField(series, { series = it }, Modifier.weight(1f), label = { Text("Series") }, singleLine = true)
            OutlinedTextField(
                number, { number = it }, Modifier.width(104.dp), label = { Text("Volume") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            )
        }
        val visCodes = LocalVisibleLangCodes.current
        val comicLangChoices = remember(visCodes, language) {
            visibleBookLanguages(visCodes, listOfNotNull(language), BookLanguage.languageGroups)
        }
        Choices("Language", comicLangChoices.map { it.dictCode to it.groupLabel }, language) { language = it }
        Choices("Pages run", listOf(false to "Left to right", true to "Right to left"), rightToLeft) { rightToLeft = it }
        tab.error?.let { Text(it, color = p.red) }
        Button(
            { tab.save(comic, ComicDetails(title, author, series, number, language, rightToLeft), onDone) }, Modifier.fillMaxWidth(), enabled = free,
        ) { Text("Save") }
        HorizontalDivider(color = p.border)
        Column {
            tab.busy?.let { Text(it, color = p.muted) }
            if (!comic.copied && tab.missing != id) ActionRow(
                "Keep a copy", "Copies the comic into 夜读. Then the original may be moved or deleted.", Glyph.Copy,
                onClick = { tab.keepCopy(comic) }.takeIf { free },
            )
            if (tab.missing != id) ActionRow(
                "Add a text file", "A .mokuro file with the text of these pages.", Glyph.TextFile, onClick = { text.launch(arrayOf("*/*")) }.takeIf { free },
            )
            ActionRow("Remove from Comics", null, Glyph.Delete, onClick = { removing = true }.takeIf { free })
        }
    }
    if (removing) RemoveComics(Chosen(comic.title, listOf(comic), comic), { removing = false }) { tab.remove(listOf(comic)); onDone() }
}

@Composable
private fun Notice(title: String, text: String, action: @Composable () -> Unit) {
    val p = LocalYedu.current
    YeduCard(Modifier.fillMaxWidth()) {
        Text(title, color = p.text, style = MaterialTheme.typography.titleSmall)
        Text(text, color = p.muted, style = MaterialTheme.typography.bodyMedium)
        action()
    }
}

@Composable
private fun <T> ColumnScope.Choices(label: String, options: List<Pair<T, String>>, chosen: T?, onChoose: (T) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
    Text(label, color = LocalYedu.current.muted, style = MaterialTheme.typography.labelLarge)
    if (options.size in 2..4 && options.sumOf { it.second.length } <= 44) {
        YeduSegmentedControl<T?>(
            options = options.map { it.first },
            selectedOption = chosen,
            label = { v -> options.firstOrNull { it.first == v }?.second.orEmpty() },
            onSelect = { if (it != null) onChoose(it) },
        )
    } else {
        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            options.forEach { (value, name) -> FilterChip(value == chosen, { onChoose(value) }, { Text(name, maxLines = 1) }) }
        }
    }
}

/** "CBZ · 87 MB · 223 pages" */
@Composable
private fun aboutFile(comic: ComicEntry): String {
    val context = LocalContext.current
    val size by produceState(0L, comic.id, comic.location) {
        value = withContext(Dispatchers.IO) {
            runCatching {
                if (comic.copied) File(comic.location).length()
                else if (comic.kind == "folder") 0L
                else context.contentResolver.openFileDescriptor(Uri.parse(comic.location), "r")?.use { it.statSize } ?: 0L
            }.getOrDefault(0L)
        }
    }
    val kind = when (comic.kind) {
        "folder" -> "Folder"
        "zip" -> "CBZ"
        "rar" -> "CBR"
        "7z" -> "CB7"
        "tar" -> "CBT"
        else -> comic.kind.uppercase()
    }
    return listOfNotNull(
        kind, android.text.format.Formatter.formatShortFileSize(context, size).takeIf { size > 0 },
        if (comic.pages == 1u) "1 page" else "${comic.pages} pages",
        "Mokuro text".takeIf { comic.hasText }, "kept in 夜读".takeIf { comic.copied },
    ).joinToString(" · ")
}
