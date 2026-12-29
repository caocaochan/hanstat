package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.CoverFrame
import io.github.caocaochan.hanstat.readerbridge.coverSearchPage
import kotlin.math.roundToInt

// *Edit book* and the cover of a comic (docs/book-covers-plan.md). The desktop's twin is
// src/desktop/views/edit_book.rs.

/** Opens *Edit book*. */
internal val LocalEditBook = staticCompositionLocalOf<((ImportedBook) -> Unit)?> { null }

/** Opens it from a menu. */
@Composable
internal fun EditBookItem(book: ImportedBook, onDismiss: () -> Unit) {
    val edit = LocalEditBook.current ?: return
    DropdownMenuItem(
        text = { Text("Edit book…") },
        leadingIcon = { Symbol(Glyph.Edit, LocalYedu.current.text, 18) },
        onClick = { onDismiss(); edit(book) },
    )
}

/** A cover as it would be, in place of the one a book or comic has. Without [image] it is the title card. */
internal class ShownCover(
    val image: ImageBitmap?,
    /** The part to show; asked while it is drawn, as it follows a finger. */
    val frame: (() -> CoverFrame)? = null,
    /** Around the whole picture. */
    val edge: Color? = null,
)

@Composable
internal fun BoxScope.CoverPart(shown: ShownCover, image: ImageBitmap, filter: ColorFilter?) {
    val (frame, edge) = shown.frame to shown.edge
    if (frame == null && edge == null) {
        Image(image, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop, colorFilter = filter)
        return
    }
    Canvas(Modifier.matchParentSize()) {
        if (edge != null) {
            drawRect(edge, colorFilter = filter)
            val scale = minOf(size.width / image.width, size.height / image.height)
            val to = IntSize((image.width * scale).roundToInt(), (image.height * scale).roundToInt())
            val at = IntOffset(((size.width - to.width) / 2).roundToInt(), ((size.height - to.height) / 2).roundToInt())
            drawImage(image, dstOffset = at, dstSize = to, colorFilter = filter, filterQuality = FilterQuality.High)
        } else {
            val f = checkNotNull(frame)()
            fun of(part: UShort, side: Int) = (part.toFloat() / 1e4f * side).roundToInt()
            drawImage(
                image,
                srcOffset = IntOffset(of(f.x, image.width), of(f.y, image.height)),
                srcSize = IntSize(of(f.w, image.width).coerceAtLeast(1), of(f.h, image.height).coerceAtLeast(1)),
                dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
                colorFilter = filter, filterQuality = FilterQuality.High,
            )
        }
    }
}

/** Draws the cover of the book or comic that is edited. */
private typealias DrawCover = @Composable (Modifier, ShownCover) -> Unit

@Composable
internal fun EditBookScreen(e: BookEditor) {
    val paged = einkPaged()
    val card = remember(e.book, e.title) { e.book.copy(title = e.title.trim().ifEmpty { " " }).libraryEntry(0) }
    val draw: DrawCover = { modifier, shown -> Cover(card, modifier, shown) }
    CoverPage("Edit book", !e.saving && !e.cover.reading, e::close, e::save) {
        val pad = Modifier.padding(horizontal = 16.dp)
        item("cover") {
            CoverHead(e.cover, pad, draw) { coverSearchPage(e.title.trim(), e.author.trim(), e.book.language.dictCode) }
        }
        item("choices") { if (paged) CoverPages(e.cover, 1, pad, draw) else CoverStrip(e.cover, draw) }
        // Below the pictures, so that they stay where the finger is.
        item("part") { CoverPartChoice(e.cover, pad, false) }
        item("fields") { BookFields(e, pad) }
    }
}

@Composable
internal fun ComicCoverScreen(e: ComicCoverEditor) {
    val comic = e.comic
    val draw: DrawCover = { modifier, shown -> ComicCover(comic, 0, modifier, shown = shown) }
    val paged = einkPaged()
    val pad = Modifier.padding(horizontal = 16.dp)
    BoxWithConstraints {
        val across = if (BuildConfig.EREADER_BUILD) 5 else (maxWidth / 96.dp).toInt().coerceIn(4, 7)
        CoverPage(if (comic.volume.isEmpty()) "Cover" else "Cover of ${comic.volume.replaceFirstChar { it.lowercase() }}", !e.saving && !e.cover.reading, e::close, e::save) {
            item("cover") {
                val title = listOf(comic.series.ifEmpty { comic.title }, comic.volume).filter { it.isNotEmpty() }.joinToString(" ")
                CoverHead(e.cover, pad, draw) { coverSearchPage(title, comic.author, comic.language) }
            }
            if (paged) item("choices") { CoverPages(e.cover, 2, pad, draw) }
            item("part") { CoverPartChoice(e.cover, pad, !paged) }
            if (!paged) coverGrid(e.cover, across, draw)
        }
    }
}

/** A page over the whole app, with *Save* always in reach. */
@Composable
private fun CoverPage(title: String, canSave: Boolean, onClose: () -> Unit, onSave: () -> Unit, content: LazyListScope.() -> Unit) {
    val p = LocalYedu.current
    BackHandler(onBack = onClose)
    // The page makes room for the keyboard itself: Android must not push the window up as well.
    val window = LocalActivity.current?.window
    @Suppress("DEPRECATION")
    DisposableEffect(window) {
        val before = window?.attributes?.softInputMode ?: 0
        window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        onDispose { window?.setSoftInputMode(before) }
    }
    val page = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { page.requestFocus() } }
    Box(
        Modifier.focusRequester(page).focusTarget().fillMaxSize().background(if (p.isEInk) p.base else p.mantle)
            // Nothing behind it gets a touch.
            .pointerInput(Unit) { detectTapGestures {} }
            .windowInsetsPadding(WindowInsets.safeDrawing.union(WindowInsets.ime)),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(Modifier.widthIn(max = 640.dp).fillMaxSize()) {
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = 4.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                GlyphButton(Glyph.Close, "Cancel", onClick = onClose)
                FitText(title, MaterialTheme.typography.titleLarge, Modifier.weight(1f).padding(horizontal = 4.dp).semantics { heading() }, p.text)
                Button(
                    onSave, Modifier.heightIn(min = 40.dp), enabled = canSave, shape = RoundedCornerShape(12.dp),
                    colors = ButtonDefaults.buttonColors(p.accent, p.onAccent, p.accent.copy(alpha = 0.5f), p.onAccent.copy(alpha = 0.7f)),
                    contentPadding = PaddingValues(horizontal = 18.dp),
                ) { Text("Save", fontWeight = FontWeight.SemiBold) }
            }
            PagedLazyColumn(
                Modifier.weight(1f), contentPadding = PaddingValues(top = 4.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp), content = content,
            )
        }
    }
}

/** Whether a picture is in the clipboard. Android tells only the app in front, so it is asked each time it comes there. */
@Composable
private fun isPictureCopied(): Boolean {
    val context = LocalContext.current
    val focused = LocalWindowInfo.current.isWindowFocused
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(focused) {
        if (focused) copied = context.getSystemService(ClipboardManager::class.java)?.primaryClipDescription?.hasMimeType("image/*") == true
    }
    return copied
}

private fun copiedPicture(context: Context): Uri? =
    context.getSystemService(ClipboardManager::class.java)?.primaryClip?.let { clip ->
        (0 until clip.itemCount).firstNotNullOfOrNull { clip.getItemAt(it).uri }
    }

/** The cover as it will be, large and as in the Library's rows, and where another can come from. */
@Composable
private fun CoverHead(e: CoverEditor, modifier: Modifier, draw: DrawCover, search: () -> String) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val copied = isPictureCopied()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let(e::take) }
    val picture = e.picture
    val shown = remember(picture, picture?.whole, e.card, e.own) {
        when {
            picture == null -> ShownCover(e.own.takeUnless { e.card })
            picture.whole -> ShownCover(picture.image, edge = picture.edge)
            else -> ShownCover(picture.image, { picture.native.frame(picture.view) })
        }
    }
    val movable = picture != null && !picture.whole
    Row(modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
        val touch = if (!movable || BuildConfig.EREADER_BUILD) Modifier else Modifier
            .pointerInput(picture) { detectTapGestures(onDoubleTap = { e.reset() }) }
            .pointerInput(picture) {
                detectTransformGestures { _, pan, zoom, _ ->
                    e.move(-pan.x / size.width, -pan.y / size.height)
                    if (zoom != 1f) e.zoom(zoom)
                }
            }
        draw(
            Modifier.width(150.dp).then(touch).semantics {
                contentDescription = "Cover"
                if (movable) customActions = steps(e).map { (name, step) -> CustomAccessibilityAction(name) { step(); true } }
            },
            shown,
        )
        Column(Modifier.weight(1f).heightIn(min = 225.dp), Arrangement.SpaceBetween) {
            Column(Modifier.padding(bottom = 6.dp), Arrangement.spacedBy(6.dp)) {
                Way("Choose picture…", Glyph.Picture) { runCatching { picker.launch(arrayOf("image/*")) } }
                Way("Paste copied picture", Glyph.Paste, strong = copied) {
                    val uri = copiedPicture(context)
                    if (uri == null) e.complain("Copy a picture first.") else e.take(uri)
                }
                Way("Find online", Glyph.Website) {
                    try {
                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(search())))
                        e.wentOnline = true
                    } catch (_: ActivityNotFoundException) {
                        e.complain("There is no browser to search with.")
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
                draw(Modifier.width(50.dp).semantics { contentDescription = "Cover in the Library" }, shown)
                Text("As in a list", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** Which part of the picture shows, and what is going on. With [reserve] nothing below ever moves. */
@Composable
private fun CoverPartChoice(e: CoverEditor, modifier: Modifier, reserve: Boolean) = Column(modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
    val p = LocalYedu.current
    val copied = isPictureCopied()
    val picture = e.picture
    val movable = picture != null && !picture.whole
    if (picture != null && !picture.fits) {
        YeduSegmentedControl(listOf(false, true), picture.whole, { if (it) "Whole picture" else "Fill" }, { picture.whole = it })
    } else if (reserve) Spacer(Modifier.height(48.dp))
    if (movable && BuildConfig.EREADER_BUILD) Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        val glyphs = listOf(Glyph.Previous, Glyph.Next, Glyph.ArrowUp, Glyph.ArrowDown, Glyph.Remove, Glyph.Add, Glyph.Restore)
        steps(e).zip(glyphs).forEach { (step, glyph) -> GlyphButton(glyph, step.first, onClick = step.second) }
    } else if (reserve && BuildConfig.EREADER_BUILD) Spacer(Modifier.height(48.dp))
    val note = when {
        e.said != null -> null
        e.unpacked != null -> "Unpacking the comic… ${e.unpacked}%"
        e.opening -> "Looking for pictures…"
        e.reading -> "Reading the picture…"
        e.isBlurry -> "This picture is small and may look blurry."
        e.wentOnline && !copied && picture == null -> "Copy a picture in the browser, come back and paste it."
        e.isOutOfReach && picture == null -> "The comic's file can't be reached, so its pages can't be shown."
        movable && !BuildConfig.EREADER_BUILD -> if (picture.isWide) "Drag to choose the part. Pinch to zoom." else "Drag to move, pinch to zoom."
        else -> null
    }
    // Its line is kept too.
    Text(e.said ?: note.orEmpty(), color = if (e.said != null) p.red else p.muted, style = MaterialTheme.typography.bodySmall, minLines = 1)
}

/** What a drag does, for TalkBack and for e-readers. */
private fun steps(e: CoverEditor): List<Pair<String, () -> Unit>> = listOf(
    "Move left" to { e.move(-0.08f, 0f) },
    "Move right" to { e.move(0.08f, 0f) },
    "Move up" to { e.move(0f, -0.08f) },
    "Move down" to { e.move(0f, 0.08f) },
    "Zoom out" to { e.zoom(1 / 1.15f) },
    "Zoom in" to { e.zoom(1.15f) },
    "Start again" to { e.reset() },
)

@Composable
private fun Way(label: String, glyph: Glyph, strong: Boolean = false, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    val ink = if (strong) p.onAccent else p.text
    Row(
        Modifier.fillMaxWidth().clip(shape).background(if (strong) p.accent else if (p.isEInk) p.base else p.surface)
            .border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.6f), shape)
            .clickable(role = Role.Button, onClick = onClick).heightIn(min = 44.dp).padding(horizontal = 12.dp, vertical = 6.dp),
        Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
    ) {
        Symbol(glyph, ink, 18)
        Text(label, color = ink, style = MaterialTheme.typography.labelLarge)
    }
}

// -------------------------------------------------------------------------- choices

@Composable
private fun CoverStrip(e: CoverEditor, draw: DrawCover) {
    LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        itemsIndexed(e.tiles(), { _, tile -> tile.toString() }) { _, tile -> CoverChoice(e, tile, Modifier.width(76.dp), 76.dp, draw) }
    }
}

/** For e-readers: the pictures in [rows] of five, with pages of their own, so that nothing around them moves. */
@Composable
private fun CoverPages(e: CoverEditor, rows: Int, modifier: Modifier, draw: DrawCover) = Column(modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
    val across = 5
    val tiles = e.tiles()
    val pages = tiles.chunked(across * rows)
    var at by remember { mutableIntStateOf(0) }
    // A picture just brought in is on the first page.
    LaunchedEffect(e.picture, e.card) { at = (tiles.indexOfFirst(e::isPicked).coerceAtLeast(0)) / (across * rows) }
    val page = at.coerceIn(pages.indices)
    val shown = pages[page].chunked(across)
    for (row in 0 until if (pages.size > 1) rows else shown.size) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
        val here = shown.getOrNull(row).orEmpty()
        for (tile in here) key(tile) { CoverChoice(e, tile, Modifier.weight(1f), 110.dp, draw) }
        // As high as a full page.
        if (here.isEmpty()) Column(Modifier.weight(1f)) {
            Spacer(Modifier.fillMaxWidth().aspectRatio(2f / 3f))
            Text("", style = MaterialTheme.typography.labelSmall)
        }
        repeat(across - here.size.coerceAtLeast(1)) { Spacer(Modifier.weight(1f)) }
    }
    if (pages.size > 1) Row(Modifier.fillMaxWidth(), Arrangement.Center, Alignment.CenterVertically) {
        GlyphButton(Glyph.Previous, "Earlier pictures", enabled = page > 0) { at = page - 1 }
        Text("${page + 1} of ${pages.size}", Modifier.widthIn(min = 72.dp), color = LocalYedu.current.text, style = MaterialTheme.typography.labelLarge, textAlign = TextAlign.Center)
        GlyphButton(Glyph.Next, "Later pictures", enabled = page < pages.lastIndex) { at = page + 1 }
    }
}

private fun LazyListScope.coverGrid(e: CoverEditor, across: Int, draw: DrawCover) {
    val rows = e.tiles().chunked(across)
    items(rows.size, { "row/$it" }, { "row" }) { at ->
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.spacedBy(10.dp)) {
            for (tile in rows[at]) CoverChoice(e, tile, Modifier.weight(1f), 110.dp, draw)
            repeat(across - rows[at].size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

@Composable
private fun CoverChoice(e: CoverEditor, tile: CoverTile, modifier: Modifier, width: Dp, draw: DrawCover) {
    val p = LocalYedu.current
    val picked = e.isPicked(tile)
    val label = when (tile) {
        CoverTile.Original -> if (e.isComic) "First page" else "Original"
        CoverTile.Card -> "Title card"
        // Bold on e-readers, where the longer one is cut off.
        CoverTile.Mine -> if (BuildConfig.EREADER_BUILD) "Yours" else "Your picture"
        is CoverTile.Inside -> if (e.isComic) "Page ${tile.index + 1}" else ""
        CoverTile.Later -> ""
    }
    val spoken = label.ifEmpty { if (tile is CoverTile.Inside) "Picture ${tile.index + 1}" else "" }
    val shape = RoundedCornerShape(9.dp)
    Column(
        modifier.clip(shape).clickable(role = Role.RadioButton) { e.choose(tile) }.semantics(mergeDescendants = true) {
            selected = picked
            if (spoken.isNotEmpty()) contentDescription = spoken
        },
        Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally,
    ) {
        Box(Modifier.fillMaxWidth().aspectRatio(2f / 3f)) {
            when (tile) {
                CoverTile.Original -> draw(Modifier.fillMaxSize(), ShownCover(e.own))
                CoverTile.Card -> draw(Modifier.fillMaxSize(), ShownCover(null))
                CoverTile.Mine -> Whole(e.mineImage)
                is CoverTile.Inside -> {
                    val pixels = with(LocalDensity.current) { width.roundToPx() }
                    val image by produceState(e.thumbHere(tile.index), tile.index) { value = e.thumb(tile.index, pixels) }
                    Whole(image)
                }
                CoverTile.Later -> Column(
                    Modifier.fillMaxSize().clip(shape).background(if (p.isEInk) p.base else p.surface).border(1.dp, p.border, shape).padding(6.dp),
                    Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
                ) {
                    Symbol(Glyph.Reveal, p.muted, 18)
                    val n = e.later
                    Text(
                        if (!e.isComic) "$n from later chapters" else if (n == 1) "1 page you haven't read" else "$n pages you haven't read",
                        color = p.muted, style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center,
                    )
                }
            }
            if (picked) {
                Box(Modifier.matchParentSize().border(3.dp, p.accent, shape))
                Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(20.dp).background(p.accent, CircleShape), Alignment.Center) { Symbol(Glyph.Confirm, p.onAccent, 12) }
            }
        }
        Text(label, color = if (picked) p.accentText else p.muted, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun Whole(image: ImageBitmap?) {
    val p = LocalYedu.current
    val filter = if (LocalEInkSettings.current.grayscaleImages) EInkComposeGrayscaleFilter else null
    Box(Modifier.fillMaxSize().clip(RoundedCornerShape(9.dp)).background(if (p.isEInk) p.base else p.crust)) {
        image?.let { Image(it, null, Modifier.matchParentSize(), contentScale = ContentScale.Fit, colorFilter = filter) }
    }
}

// --------------------------------------------------------------------------- fields

@Composable
private fun BookFields(e: BookEditor, modifier: Modifier) = Column(modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
    val p = LocalYedu.current
    e.error?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodyMedium) }
    Column {
        NameField("Title", e.title, e::nameIt, e.book.language)
        FromFile(e.fileTitle.takeIf { !it.isNullOrEmpty() }, e.title) { e.nameIt(it) }
    }
    Column {
        NameField("Author", e.author, { e.author = it }, e.book.language, e::knownAuthors)
        FromFile(e.fileAuthor, e.author) { e.author = it }
    }
    Column {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
            Column(Modifier.weight(1f)) { NameField("Series", e.series, { e.typeSeries(name = it) }, e.book.language, e::knownSeries) }
            OutlinedTextField(
                e.volume, { e.typeSeries(number = it) }, Modifier.width(104.dp), label = { Text("Volume") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { e.save() }),
            )
        }
        Row(Modifier.heightIn(min = 40.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            if (!e.seriesByHand && e.series.isNotBlank()) Text("From the title", color = p.muted, style = MaterialTheme.typography.bodySmall)
            else Link("Take from the title", e::seriesFromTitle)
            if (e.series.isNotBlank()) Link("Clear") { e.typeSeries("", "") }
        }
    }
}

@Composable
private fun Link(label: String, onClick: () -> Unit) =
    TextButton(onClick, contentPadding = PaddingValues(horizontal = 8.dp)) { Text(label, style = MaterialTheme.typography.labelLarge) }

/** "In the file: …" with a way back to it. */
@Composable
private fun FromFile(theirs: String?, typed: String, use: (String) -> Unit) {
    if (theirs == null || typed.trim() == theirs.trim()) return
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            "In the file: ${theirs.ifBlank { "none" }}", Modifier.weight(1f, false).padding(start = 4.dp), color = LocalYedu.current.muted,
            style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
        Link("Use this") { use(theirs) }
    }
}

/** A field for a name, with those in the Library that go on with it. */
@Composable
internal fun ColumnScope.NameField(label: String, value: String, onValue: (String) -> Unit, language: BookLanguage?, known: () -> List<String> = { emptyList() }) {
    val p = LocalYedu.current
    val touched = remember { MutableInteractionSource() }
    val focused by touched.collectIsFocusedAsState()
    // Taken from the list just now: nothing goes on with it any more.
    var taken by remember { mutableStateOf<String?>(null) }
    val font = if (language?.isChinese == true) LocalChineseUiFont.current else null
    val style = MaterialTheme.typography.bodyLarge.let { if (font != null) it.copy(fontFamily = font) else it }
    OutlinedTextField(
        value, onValue, Modifier.fillMaxWidth(), label = { Text(label) }, textStyle = style, singleLine = true, interactionSource = touched,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words, autoCorrectEnabled = false, imeAction = ImeAction.Next),
    )
    val names = remember(focused, value) {
        val typed = value.trim()
        if (!focused || typed.isEmpty() || typed == taken) emptyList()
        else known().map(String::trim).filter { it.contains(typed, ignoreCase = true) && !it.equals(typed, ignoreCase = true) }
            .distinct().sortedWith(compareBy({ !it.startsWith(typed, ignoreCase = true) }, { it })).take(5)
    }
    if (names.isNotEmpty()) {
        val shape = RoundedCornerShape(12.dp)
        val view = remember { BringIntoViewRequester() }
        val keyboard = WindowInsets.ime.getBottom(LocalDensity.current)
        // Out from behind the keyboard, which takes its time to open.
        LaunchedEffect(names, keyboard) { view.bringIntoView() }
        Column(Modifier.padding(top = 4.dp).bringIntoViewRequester(view).fillMaxWidth().clip(shape).background(if (p.isEInk) p.base else p.surface).border(1.dp, p.border, shape)) {
            for (name in names) Text(
                name,
                Modifier.fillMaxWidth().clickable { taken = name; onValue(name) }.padding(horizontal = 14.dp, vertical = 12.dp),
                color = p.text, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
