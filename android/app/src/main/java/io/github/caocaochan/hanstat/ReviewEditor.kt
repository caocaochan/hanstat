package io.github.caocaochan.hanstat

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import io.github.caocaochan.hanstat.readerbridge.ReviewEditor
import io.github.caocaochan.hanstat.readerbridge.ReviewFile
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** A picture or a sound in a field. */
internal data class EditMedium(val name: String, val sound: Boolean, val file: String?, val width: Int, val height: Int, val svg: Boolean)

internal data class EditField(
    val at: Int, val label: String, val name: String, val role: String, val place: String, val text: String, val media: List<EditMedium>,
    val hint: String, val hidden: Boolean,
) {
    val isAudio get() = role == "word_audio" || role == "sentence_audio"
}

/** `edit::Draft` of `crates/review`, and what the window needs to know about it. */
internal class EditState(o: JSONObject) {
    val isNew = o.yes("new")
    val canChangeKind = o.yes("can_change_kind")
    val own = o.str("own")
    val deck = (o.opt("deck") as? Number)?.toLong()
    val deckLabel = o.str("label")
    val language = BookLanguage.entries.firstOrNull { it.dictCode == o.str("lang") }
    val fields = o.parts("fields").mapIndexed { i, f ->
        EditField(
            i, f.str("label"), f.str("name"), f.str("role"), f.str("place"), f.str("text"),
            f.parts("media").map { EditMedium(it.str("name"), it.yes("sound"), it.opt("file") as? String, it.optInt("width"), it.optInt("height"), it.str("ending") == "svg") },
            f.str("hint"), f.yes("hidden"),
        )
    }
    val tags = o.str("tags")
    /** Null: this note type has no such choice. */
    val reverse = o.opt("reverse") as? Boolean
    val typed = o.opt("typed") as? Boolean
    val gaps = o.yes("gaps")
    val fills = o.yes("fills")
    val undo = o.yes("undo")
    val drawing = o.yes("drawing")
    val picture get() = fields.firstOrNull { it.role == "picture" }
}

internal class EditCover(val number: Int, val outline: List<Pair<Float, Float>>)

/** `edit::covers::View` */
internal class EditDrawing(o: JSONObject) {
    private fun points(a: Any?) = (a as? JSONArray).values().filterIsInstance<JSONArray>().map { it.optDouble(0).toFloat() to it.optDouble(1).toFloat() }
    val tool = listOf("select", "rect", "ellipse", "polygon").indexOf(o.str("tool"))
    val covers = o.parts("covers").zip(o.values("outlines")) { cover, outline -> EditCover(cover.optInt("number"), points(outline)) }
    val selected = (o.opt("selected") as? Number)?.toInt()
    val handles = points(o.opt("handles"))
    val corners = points(o.opt("corners"))
    val undo = o.yes("undo")
    val redo = o.yes("redo")
    val cards = o.optInt("cards")
    val all = o.yes("all")
    val wide = o.num("wide")?.toFloat() ?: 1f
}

internal class EditDeck(val id: Long, val name: String, val depth: Int)

/** Where files go that are being chosen: `edit::window::To`. */
internal class EditTarget(val field: Int? = null, val instead: String? = null)

/** The window that writes a new card or changes one, over `edit::window::Editing`. The desktop's twin is src/desktop/review_edit.rs. */
internal class CardEditor(
    private val maker: CardMaker, private val tab: ReviewTab, private val of: ReviewEditor, private val scope: CoroutineScope, private val context: Context,
    /** The round whose card this is. */
    private val round: ReviewRound?,
    /** Closes after the first card: it came from a book, where the reading goes on. */
    private val once: Boolean,
) {
    var state by mutableStateOf(EditState(JSONObject(of.state())))
        private set
    var drawing by mutableStateOf(of.drawing()?.let { EditDrawing(JSONObject(it)) })
        private set
    var boxes by mutableStateOf(state.fields.map { TextFieldState(it.text) })
        private set
    val tags = TextFieldState(state.tags)
    /** Goes up with each new card or kind of card: the cursor belongs in the first field. */
    var begun by mutableIntStateOf(1)
        private set
    /** What to say, and whether it is bad. */
    var said by mutableStateOf<Pair<String, Boolean>?>(null)
        private set
    var busy by mutableIntStateOf(0)
        private set
    /** What would be lost by closing. */
    var losing by mutableStateOf<String?>(null)
    /** The field that had the cursor last. */
    var last: Int? = null
    var target: EditTarget = EditTarget()
    val player = CardPlayer(context, scope)
    private var closed = false

    private fun show() {
        state = EditState(JSONObject(of.state()))
        drawing = of.drawing()?.let { EditDrawing(JSONObject(it)) }
        if (boxes.size != state.fields.size) boxes = state.fields.map { TextFieldState(it.text) }
        for ((box, field) in boxes.zip(state.fields)) box.put(field.text)
        tags.put(state.tags)
    }

    private fun TextFieldState.put(new: String) {
        if (text.toString() != new) edit { replace(0, length, new); selection = TextRange(new.length) }
    }

    private fun begin() {
        boxes = emptyList()
        last = null
        show()
        begun++
    }

    private fun fail(why: String) { said = why to true }

    /** [at] null: the tags. */
    fun typed(at: Int?, text: String) {
        if (closed || text == (if (at == null) state.tags else state.fields.getOrNull(at)?.text ?: return)) return
        of.typed(at?.toUInt(), text)
        said = null
        state = EditState(JSONObject(of.state()))
    }

    private fun change(f: (ReviewEditor) -> Unit) {
        f(of)
        said = null
        show()
    }

    fun undo() = change { if (drawing != null) it.undoCover() else it.step(true) }
    fun redo() = change { if (drawing != null) it.redoCover() else it.step(false) }
    fun chooseKind(at: Int) { if (of.chooseKind(at.toUInt())) { said = null; begin() } }
    fun chooseKindName(own: String) { if (of.chooseKindName(own)) { said = null; begin() } }
    fun chooseDeck(id: Long?) = change { it.chooseDeck(id) }
    fun setReverse(on: Boolean) = change { it.setReverse(on) }
    fun setTyped(on: Boolean) = change { it.setTyped(on) }
    fun remove(at: Int, name: String) = change { it.remove(at.toUInt(), name) }
    /** Changes the covers of the picture. */
    fun draw(f: (ReviewEditor) -> Unit) = change(f)

    fun decks(): List<EditDeck> = JSONArray(of.decks()).values().filterIsInstance<JSONObject>().map { EditDeck(it.optLong("id"), it.str("name"), it.optInt("depth")) }

    /** Runs what reads or writes, off the UI thread. */
    private fun work(f: suspend () -> Unit) {
        busy++
        scope.launch {
            try { f() } catch (e: Exception) { if (e is kotlinx.coroutines.CancellationException) throw e; if (!closed) fail(tab.said(e)) } finally { busy-- }
        }
    }

    fun addDeck(name: String) = work {
        withContext(Dispatchers.IO) { of.addDeck(name) }
        if (closed) return@work
        change {}
        maker.changed()
    }

    // ------------------------------------------------ pictures and sounds

    fun take(uris: List<Uri>, to: EditTarget) {
        if (uris.isEmpty()) return
        val focus = last
        work {
            val bad = withContext(Dispatchers.IO) {
                val dir = CardFolder(context).fresh()
                try {
                    var problem: String? = null
                    val files = uris.mapIndexedNotNull { i, uri -> runCatching { copy(uri, File(dir, "$i")) }.onFailure { problem = "The file could not be read: ${tab.said(it)}" }.getOrNull() }
                    of.take(files, focus?.toUInt(), to.field?.toUInt(), to.instead) ?: problem
                } finally {
                    dir.deleteRecursively()
                }
            }
            if (closed) return@work
            show()
            said = bad?.let { it to true }
        }
    }

    private fun copy(uri: Uri, to: File): ReviewFile {
        val name = runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        }.getOrNull()?.ifBlank { null }
        val from = context.contentResolver.openInputStream(uri) ?: throw IOException("nothing is there")
        from.use { input ->
            to.outputStream().use { out ->
                // A byte more than a card takes: what it is told by. A film would fill the phone.
                val buffer = ByteArray(1 shl 16)
                var left = (50L shl 20) + 1
                while (left > 0) {
                    val n = input.read(buffer, 0, minOf(buffer.size.toLong(), left).toInt())
                    if (n < 0) break
                    out.write(buffer, 0, n)
                    left -= n
                }
            }
        }
        return ReviewFile(to.path, name)
    }

    fun play(sound: EditMedium) {
        val file = sound.file ?: return fail("This sound is missing")
        player.play(listOf(suspend { File(file) })) { fail(it) }
    }

    // ---------------------------------------------------------------- text

    /** What the dictionaries say about the word, into the empty fields. */
    fun fill() {
        val word = of.title()
        if (word.isBlank()) return fail("Write a word first")
        val code = of.wordLang()
        val model = tab.model
        val language = BookLanguage.entries.firstOrNull { it.dictCode == code } ?: model.books.firstOrNull()?.language ?: BookLanguage.Simplified
        work {
            val group = model.lookupWord(word, language).firstOrNull { !it.unlisted && it.senses.isNotEmpty() && it.matchedLength >= word.length }
            if (closed || of.title() != word) return@work
            if (group == null) return@work fail("“$word” is not in your dictionaries")
            val input = withContext(Dispatchers.Default) { ankiInput(AnkiCardContext(word = word, language = language, bookTitle = "", group = group)) }
            change { it.fill(input) }
        }
    }

    /** Makes what is selected a gap. [same]: asked together with the last one. */
    fun gap(same: Boolean) {
        val at = of.gapField(last?.toUInt()) ?: return
        val box = boxes.getOrNull(at.toInt()) ?: return
        val made = runCatching { of.gap(at, box.selection.min.toUInt(), box.selection.max.toUInt(), same) }.getOrElse { return fail(tab.said(it)) }
        said = null
        show()
        box.edit { selection = TextRange(made.cursor.toInt().coerceAtMost(length)) }
    }

    // --------------------------------------------------- saving and leaving

    /** The key and the gesture to go back. */
    fun back() { if (drawing != null && of.back()) show() else leave() }

    /** Closes the window, but asks if something would be lost. */
    fun leave() { losing = of.leave() ?: return maker.closeEditor() }
    fun discard() = maker.closeEditor()

    fun submit() {
        if (busy > 0) return
        if (state.isNew) return work {
            val name = of.title()
            val done = withContext(Dispatchers.IO) { of.add() }
            maker.changed()
            if (once || closed) {
                tab.notice = done.said to { maker.takeBack(done.note, name, false) }
                return@work maker.closeEditor()
            }
            begin()
            said = done.said to false
        }
        if (!of.changed()) return maker.closeEditor()
        work {
            withContext(Dispatchers.IO) { of.check() }
            if (round?.save(of) != true) {
                withContext(Dispatchers.IO) { of.save() }
                round?.drawAgain()
                tab.notice = "Card saved" to null
            }
            maker.changed()
            maker.closeEditor()
        }
    }

    fun close() {
        if (closed) return
        closed = true
        player.stop()
        // Not under the feet of what is still working with it.
        scope.launch(Dispatchers.IO) { runCatching { of.close() } }
    }
}
