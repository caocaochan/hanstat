@file:OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)

package io.github.caocaochan.hanstat

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.reviewShownName

// The screen that writes a new card or changes one. The desktop's twin is src/desktop/views/review/edit.rs.

private val KINDS = listOf("word" to "Word", "write" to "Writing", "sides" to "2 sides", "gaps" to "Cloze", "picture" to "Picture")
private val TEXT_KINDS = listOf("word" to "Word", "write" to "Writing", "sides" to "2 sides", "gaps" to "Cloze")

/** Opens the file picker for the card. */
internal class CardPickers(val picture: (EditTarget) -> Unit, val sound: (EditTarget) -> Unit)

@Composable
private fun rememberPickers(e: CardEditor): CardPickers {
    val got: (List<Uri>) -> Unit = { uris -> e.take(if (e.target.instead != null) uris.take(1) else uris, e.target) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), got)
    return remember(e, picker) {
        fun open(to: EditTarget, vararg types: String) {
            e.target = to
            runCatching { picker.launch(arrayOf(*types)) }
        }
        CardPickers({ open(it, "image/*") }, { open(it, "audio/*", "application/ogg") })
    }
}

@Composable
internal fun CardEditScreen(e: CardEditor) {
    val p = LocalYedu.current
    val pick = rememberPickers(e)
    BackHandler { e.back() }
    val keys = Modifier.onPreviewKeyEvent { ev ->
        val k = ev.nativeKeyEvent
        if (k.action != KeyEvent.ACTION_DOWN || !k.isCtrlPressed) return@onPreviewKeyEvent false
        when (k.keyCode) {
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> { e.submit(); true }
            KeyEvent.KEYCODE_Z -> { if (k.isShiftPressed) e.redo() else e.undo(); true }
            KeyEvent.KEYCODE_Y -> { e.redo(); true }
            KeyEvent.KEYCODE_C -> (k.isShiftPressed && e.state.gaps).also { if (it) e.gap(k.isAltPressed) }
            else -> false
        }
    }
    // The page makes room for the keyboard itself: Android must not push the window up as well.
    val window = LocalActivity.current?.window
    DisposableEffect(window) {
        val before = window?.attributes?.softInputMode ?: 0
        window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        onDispose { window?.setSoftInputMode(before) }
    }
    // Nothing behind it gets a touch or a key.
    val page = remember { FocusRequester() }
    LaunchedEffect(e) { runCatching { page.requestFocus() } }
    Box(
        keys.focusRequester(page).focusTarget().fillMaxSize().background(if (p.isEInk) p.base else p.mantle).pointerInput(Unit) { detectTapGestures {} }
            .windowInsetsPadding(WindowInsets.safeDrawing.union(WindowInsets.ime)),
        contentAlignment = Alignment.TopCenter,
    ) {
        if (e.drawing != null) CoverPage(e, pick) else Page(e, pick)
        LocalYeduSnackbar.current?.let { YeduSnackbarHost(it, Modifier.align(Alignment.BottomCenter).widthIn(max = 520.dp)) }
    }
    if (e.losing != null) {
        AlertDialog(
            { e.losing = null }, title = { Text(if (e.state.isNew) "Discard this card?" else "Discard your changes?") }, text = { Text(if (e.state.isNew) "It isn't added yet." else "They aren't saved yet.") },
            confirmButton = { TextButton({ e.losing = null; e.discard() }) { Text("Discard") } },
            dismissButton = { TextButton({ e.losing = null }) { Text("Go on writing") } },
        )
    }
}

@Composable
internal fun EditBar(e: CardEditor, title: String, go: String, undo: Boolean) {
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = 4.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        GlyphButton(Glyph.Close, "Close") { e.leave() }
        FitText(title, MaterialTheme.typography.titleLarge, Modifier.weight(1f).padding(start = 4.dp).semantics { heading() }, p.text)
        if (undo) GlyphButton(Glyph.Undo, "Undo") { e.undo() }
        Button(
            { e.submit() }, Modifier.heightIn(min = 40.dp).padding(start = 6.dp), enabled = e.busy == 0, shape = RoundedCornerShape(12.dp),
            colors = ButtonDefaults.buttonColors(p.accent, p.onAccent, p.accent.copy(alpha = 0.5f), p.onAccent.copy(alpha = 0.7f)),
            contentPadding = PaddingValues(horizontal = 18.dp),
        ) { Text(go, fontWeight = FontWeight.SemiBold) }
    }
}

@Composable
internal fun EditSaid(e: CardEditor) {
    val p = LocalYedu.current
    val (text, bad) = e.said ?: return
    val color = if (bad) p.red else p.green
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp).clip(RoundedCornerShape(12.dp)).background(color.copy(alpha = if (p.isEInk) 0f else 0.12f))
            .border(1.dp, if (p.isEInk) p.border else color.copy(alpha = 0.45f), RoundedCornerShape(12.dp)).padding(horizontal = 12.dp, vertical = 10.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Symbol(if (bad) Glyph.Warning else Glyph.Confirm, if (p.isEInk) p.text else color, 18)
        Text(text, color = p.text, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun Page(e: CardEditor, pick: CardPickers) {
    val s = e.state
    val scroll = rememberScrollState()
    LaunchedEffect(e.begun) { scroll.scrollTo(0) }
    // Behind "More fields": fields of decks from elsewhere.
    var more by remember(e) { mutableStateOf(false) }
    Column(Modifier.widthIn(max = 640.dp).fillMaxSize()) {
        EditBar(e, if (s.isNew) "New card" else "Edit card", if (s.isNew) "Add" else "Save", s.undo)
        EditSaid(e)
        PagedColumn(
            modifier = Modifier.weight(1f),
            inner = Modifier.padding(horizontal = 16.dp).padding(bottom = 24.dp),
            state = scroll,
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (s.isNew) {
                DeckButton(e)
            }
            if (s.canChangeKind) {
                val options = if (s.isNew) KINDS else TEXT_KINDS
                val active = options.indexOfFirst { it.first == s.own }
                YeduSegmentedControl(options.indices.toList(), active, { options[it].second }, { idx -> e.chooseKindName(options[idx].first) })
            }
            if (s.own == "picture") return@PagedColumn AddPicture(e, "Add a picture to cover parts of") { pick.picture(EditTarget(s.picture?.at)) }
            val first = remember(e.begun) { FocusRequester() }
            val shown = s.fields.filter { !it.hidden && it.place == "main" }
            // Where writing begins. A card that comes filled in is looked at first.
            val start = remember(e.begun, s.own) { shown.firstOrNull { it.text.isBlank() }?.takeIf { s.own == "sides" || it == shown.first() }?.at }
            if (s.isNew && !BuildConfig.EREADER_BUILD) LaunchedEffect(e.begun) { if (start != null) runCatching { first.requestFocus() } }
            for (f in shown) {
                FieldBox(e, f, focus = first.takeIf { f.at == start })
                if (s.fills && f.role == "word") EditLink(Glyph.Autofill, "Fill in from your dictionaries", e::fill)
                if (s.gaps && f.role == "sentence") FlowRow(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                    EditLink(Glyph.MakeCloze, "Make a cloze") { e.gap(false) }
                    if ("{{c" in f.text) EditLink(Glyph.Add, "Same card as the last cloze") { e.gap(true) }
                }
            }
            Files(e, pick)
            TagsBox(e)
            s.reverse?.let { EditSwitch("Also ask the other way round", it, e::setReverse) }
            s.typed?.let { EditSwitch("Type the answer", it, e::setTyped) }
            val rest = s.fields.filter { !it.hidden && it.place == "more" }
            if (rest.isNotEmpty() && !s.isNew) {
                EditLink(if (more) Glyph.Collapse else Glyph.Expand, if (more) "Fewer fields" else if (rest.size == 1) "1 more field" else "${rest.size} more fields") { more = !more }
                if (more) for (f in rest) FieldBox(e, f)
            }
        }
    }
}

// ---------------------------------------------------------------- fields

@Composable
internal fun EditLink(glyph: Glyph, label: String, onClick: () -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = onClick).heightIn(min = 44.dp).padding(horizontal = 4.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Symbol(glyph, p.accentText, 17)
        Text(label, color = p.accentText, style = MaterialTheme.typography.labelLarge)
    }
}

/** A box with a name above what is in it. [name]: what the note type calls it. */
@Composable
internal fun EditFrame(label: String, name: String? = null, on: Boolean = false, tap: (() -> Unit)? = null, content: @Composable () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(14.dp)
    val plain = if (p.isEInk) 1.5.dp else 1.dp
    Column(
        Modifier.fillMaxWidth().clip(shape).background(p.base).border(if (on) 2.dp else plain, if (on) p.accent else p.border, shape)
            .then(if (tap == null) Modifier else Modifier.pointerInput(Unit) { detectTapGestures { tap() } }).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(2.dp),
    ) {
        val said: @Composable () -> Unit = { Text(label, color = p.muted, style = MaterialTheme.typography.bodySmall) }
        if (name == null || name == label) said()
        else TooltipBox(
            TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Above), { PlainTooltip { Text("“$name” in the note type") } }, rememberTooltipState(),
        ) { said() }
        content()
    }
}

/** Text that also takes pictures and sounds from the clipboard and the keyboard. */
@Composable
private fun EditText(e: CardEditor, at: Int?, box: TextFieldState, hint: String, bold: Boolean, language: BookLanguage?, inside: MutableInteractionSource, focus: FocusRequester?) {
    val p = LocalYedu.current
    LaunchedEffect(box) { snapshotFlow { box.text.toString() }.collect { e.typed(at, it) } }
    val locales = remember(language) { language?.let { LocaleList(it.tag) } }
    var style = MaterialTheme.typography.bodyLarge.copy(color = p.text, localeList = locales)
    if (bold) style = style.copy(fontWeight = FontWeight.SemiBold)
    BasicTextField(
        box,
        Modifier.fillMaxWidth().then(focus?.let { Modifier.focusRequester(it) } ?: Modifier)
            .onFocusChanged { if (it.isFocused && at != null) e.last = at }
            .contentReceiver { content ->
                val files = arrayListOf<Uri>()
                val rest = content.consume { item -> item.uri?.let(files::add) == true }
                if (at != null) e.last = at
                e.take(files, EditTarget())
                rest
            },
        textStyle = style, cursorBrush = SolidColor(p.accent), interactionSource = inside,
        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 8),
        keyboardOptions = KeyboardOptions(hintLocales = locales),
        decorator = { inner ->
            Box {
                if (box.text.isEmpty() && hint.isNotEmpty()) Text(hint, color = p.muted.copy(alpha = 0.75f), style = style.copy(color = p.muted, fontWeight = null))
                inner()
            }
        },
    )
}

@Composable
internal fun FieldBox(e: CardEditor, f: EditField, focus: FocusRequester? = null) {
    val box = e.boxes.getOrNull(f.at) ?: return
    val foreign = f.role in listOf("word", "reading", "furigana", "sentence", "sentence_reading")
    // A new box, for the next card, starts without the focus of the last.
    key(box) {
        val inside = remember { MutableInteractionSource() }
        val on by inside.collectIsFocusedAsState()
        val own = remember { FocusRequester() }
        val focus = focus ?: own
        EditFrame(f.label, f.name, on, { focus.requestFocus() }) {
            EditText(e, f.at, box, f.hint, f.role == "word" && e.state.own.let { it.isEmpty() || it == "word" || it == "write" }, e.state.language.takeIf { foreign }, inside, focus)
            Chips(e, f)
        }
    }
}

@Composable
internal fun TagsBox(e: CardEditor) {
    val inside = remember { MutableInteractionSource() }
    val on by inside.collectIsFocusedAsState()
    val focus = remember { FocusRequester() }
    EditFrame("Tags", on = on, tap = { focus.requestFocus() }) { EditText(e, null, e.tags, "Optional", false, null, inside, focus) }
}

@Composable
private fun EditSwitch(label: String, on: Boolean, set: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = set).heightIn(min = 48.dp).padding(horizontal = 4.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(label, Modifier.weight(1f), color = LocalYedu.current.text, style = MaterialTheme.typography.bodyLarge)
    Switch(on, null)
}

// ------------------------------------------------- pictures and sounds

/** What is in a field beside its text. */
@Composable
private fun Chips(e: CardEditor, f: EditField) {
    if (f.media.isEmpty()) return
    FlowRow(Modifier.padding(top = 6.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        for (m in f.media) if (m.sound) SoundChip(e, f, m) else Box {
            val shape = if (m.height > 0) (m.width.toFloat() / m.height).coerceIn(0.4f, 3f) else 1f
            EditImage(m, 84.dp * shape, 84.dp)
            val p = LocalYedu.current
            GlyphButton(Glyph.Close, "Remove the picture", Modifier.align(Alignment.TopEnd).drawBehind {
                // To be seen on any picture.
                drawCircle(p.base.copy(alpha = if (p.isEInk) 1f else 0.8f), 14.dp.toPx())
            }) { e.remove(f.at, m.name) }
        }
    }
}

@Composable
private fun SoundChip(e: CardEditor, f: EditField, m: EditMedium) {
    val p = LocalYedu.current
    val name = remember(m.name) { reviewShownName(m.name) }
    Row(
        Modifier.clip(RoundedCornerShape(10.dp)).background(if (p.isEInk) p.base else p.surface).then(if (p.isEInk) Modifier.border(1.dp, p.border, RoundedCornerShape(10.dp)) else Modifier),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GlyphButton(Glyph.Play, if (m.file == null) "This sound is missing" else "Play $name") { e.play(m) }
        Text(name, Modifier.weight(1f, false), color = p.text, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        GlyphButton(Glyph.Close, "Remove the sound") { e.remove(f.at, m.name) }
    }
}

@Composable
private fun EditImage(m: EditMedium, wide: Dp, high: Dp) {
    val p = LocalYedu.current
    Box(Modifier.size(wide, high).clip(RoundedCornerShape(12.dp)).background(p.surface), contentAlignment = Alignment.Center) {
        if (m.file == null) return@Box Text("Missing", color = p.muted, style = MaterialTheme.typography.bodySmall)
        // As wide as it has to be to fill the place.
        val shape = m.width.coerceAtLeast(1).toFloat() / m.height.coerceAtLeast(1)
        val need = with(LocalDensity.current) { maxOf(wide, minOf(high * shape, wide * 4)).roundToPx() }
        val shown by cardImage(m.file, m.svg, if (m.svg || m.width == 0) need else minOf(need, m.width), false)
        val image = shown.image
        if (image != null) Image(image, "Picture", Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else if (shown.broken) Text("Can't be shown", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun SmallButton(label: String, glyph: Glyph?, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(12.dp)
    Row(
        modifier.clip(shape).background(if (p.isEInk) p.base else p.surface).border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.6f), shape)
            .clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (glyph != null) Symbol(glyph, p.text, 18)
        Text(label, color = p.text, style = MaterialTheme.typography.labelLarge, textAlign = TextAlign.Center)
    }
}

@Composable
private fun Files(e: CardEditor, pick: CardPickers) {
    val s = e.state
    val pictures = s.fields.filter { it.place == "side" && it.role == "picture" }
    val sounds = s.fields.filter { it.place == "side" && it.isAudio }
    val heard = sounds.firstOrNull { f -> f.media.any { it.sound } }
    var any = false
    for (f in pictures) for (m in f.media.filter { !it.sound }) {
        any = true
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            EditImage(m, 132.dp, 132.dp)
            Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
                SmallButton("Replace picture", Glyph.Picture, Modifier.fillMaxWidth()) { pick.picture(EditTarget(f.at, m.name)) }
                if (heard != null && !s.isNew) SmallButton("Replace audio", Glyph.Sound, Modifier.fillMaxWidth()) { pick.sound(EditTarget(heard.at, heard.media.first { it.sound }.name)) }
                SmallButton("Remove picture", Glyph.Delete, Modifier.fillMaxWidth()) { e.remove(f.at, m.name) }
            }
        }
    }
    for (f in sounds) if (f.media.isNotEmpty() || f.text.isNotBlank()) {
        // Text in it, such as "[sound:…]" that is spelled wrongly, isn't lost.
        if (f.text.isNotBlank()) FieldBox(e, f) else EditFrame(f.label, f.name) { Chips(e, f) }
    }
    // One button for sounds is enough: the word first, then the sentence.
    val sentence = s.fields.any { it.role == "sentence" && it.text.isNotBlank() }
    val free = sounds.firstOrNull { it.media.isEmpty() && (it.role == "word_audio" || sentence) }
    val full = sounds.isNotEmpty() && free == null
    if (!any || !full) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
        // Without a field for them, pictures and sounds go between the text.
        if (!any) SmallButton("Picture", Glyph.Picture, Modifier.weight(1f)) { pick.picture(EditTarget(pictures.firstOrNull()?.at)) }
        if (!full) SmallButton("Sound", Glyph.Sound, Modifier.weight(1f)) { pick.sound(EditTarget(free?.at)) }
    }
}

/** The picture in the clipboard, if there is one. Looking doesn't read it. */
private fun pictureCopied(context: Context): Boolean =
    context.getSystemService(ClipboardManager::class.java)?.primaryClipDescription?.let { d: ClipDescription -> d.hasMimeType("image/*") } == true

@Composable
private fun AddPicture(e: CardEditor, label: String, choose: () -> Unit) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val shape = RoundedCornerShape(16.dp)
    Column(
        Modifier.fillMaxWidth().heightIn(min = 260.dp).clip(shape).background(p.base).border(if (p.isEInk) 1.5.dp else 1.dp, p.border, shape).clickable(role = Role.Button, onClick = choose).padding(20.dp),
        Arrangement.spacedBy(10.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Symbol(Glyph.Picture, p.muted, 30)
        Text(label, color = p.text, style = MaterialTheme.typography.titleSmall, textAlign = TextAlign.Center)
        Text(if (e.busy > 0) "Reading the picture…" else "Choose a file", color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
    if (pictureCopied(context)) SmallButton("Paste the copied picture", Glyph.Paste, Modifier.fillMaxWidth()) {
        val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip
        e.take(clip?.let { c -> (0 until c.itemCount).mapNotNull { c.getItemAt(it).uri } }.orEmpty(), EditTarget(e.state.picture?.at))
    }
}

// ---------------------------------------------------------------- deck

@Composable
internal fun DeckButton(e: CardEditor) {
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.clip(shape).background(if (p.isEInk) p.base else p.surface).border(if (p.isEInk) 1.5.dp else 1.dp, p.border.copy(alpha = if (p.isEInk) 1f else 0.6f), shape)
            .clickable(role = Role.Button) { open = true }.semantics { contentDescription = "Deck: ${e.state.deckLabel}" }.heightIn(min = 44.dp).padding(horizontal = 14.dp),
        Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
    ) {
        Symbol(Glyph.Decks, p.text, 17)
        Text(e.state.deckLabel, Modifier.weight(1f, false), color = p.text, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Symbol(Glyph.Expand, p.muted, 13)
    }
    if (open) YeduSheet({ open = false }) {
        PagedColumn(
            modifier = Modifier,
            inner = Modifier.padding(bottom = 16.dp),
        ) {
            for (d in remember { e.decks() }) {
                val on = d.id == e.state.deck
                Row(
                    Modifier.fillMaxWidth().clickable { e.chooseDeck(d.id); open = false }.semantics { selected = on }.padding(start = 24.dp + 18.dp * d.depth.coerceAtMost(6), end = 24.dp).heightIn(min = 50.dp),
                    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
                ) {
                    Text(d.name, Modifier.weight(1f), color = p.text, style = MaterialTheme.typography.bodyLarge)
                    if (on) Symbol(Glyph.Confirm, p.accentText, 18)
                }
            }
            SheetRow(Glyph.Add, "New deck…") { open = false; naming = true }
        }
    }
    if (naming) {
        var name by remember { mutableStateOf("") }
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        AlertDialog(
            { naming = false }, title = { Text("New deck") },
            text = { OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth().focusRequester(focus), singleLine = true, label = { Text("Name") }) },
            confirmButton = { TextButton({ naming = false; e.addDeck(name) }, enabled = name.isNotBlank()) { Text("Add") } },
            dismissButton = { TextButton({ naming = false }) { Text("Cancel") } },
        )
    }
}
