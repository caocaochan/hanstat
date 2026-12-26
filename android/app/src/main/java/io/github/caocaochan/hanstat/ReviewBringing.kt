package io.github.caocaochan.hanstat

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.caocaochan.hanstat.readerbridge.ReviewDesk
import io.github.caocaochan.hanstat.readerbridge.ReviewPackage
import io.github.caocaochan.hanstat.readerbridge.ReviewTable
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

internal class PackDeck(val id: Long, val name: String, val depth: Int, val cards: Int)

/** `bring::Fields` of `crates/review`: a note type, and what each of its fields holds. */
internal class NoteFields(o: JSONObject) {
    val kind = o.optLong("kind")
    val name = o.str("name")
    val notes = o.optInt("notes")
    val about = o.str("about")
    val known = o.yes("known")
    /** Cards with a cloze ask as in Anki: there is nothing to choose. */
    val cloze = o.yes("cloze")
    val fields = o.parts("fields").map { it.str("name") to it.str("example") }
    val guess = o.texts("guess")
    val roles = o.texts("roles")
    /** The note that the preview begins with. */
    val first = o.optInt("first")
}

internal class PackView(o: JSONObject) {
    val from = o.str("from")
    val decks = o.parts("decks").map { PackDeck(it.optLong("id"), it.str("name"), it.optInt("depth"), it.optInt("cards")) }
    val kinds = o.parts("kinds").map(::NoteFields)
}

internal class PackTotals(o: JSONObject) {
    val cards = o.optInt("cards")
    val reviews = o.str("reviews")
    val media = o.str("media")
}

internal class TableColumn(val name: String, val example: String, val to: Int?)

internal class TableView(o: JSONObject) {
    val name = o.str("name")
    val about = o.str("about")
    val rows = o.optInt("rows")
    /** `word`, `sides` or `gaps`. */
    val own = o.str("own")
    val deck = (o.opt("deck") as? Number)?.toLong()
    val deckName = o.str("deck_name")
    val decks = o.parts("decks").map { it.optLong("id") to it.str("name") }
    val head = o.yes("head")
    val places = o.texts("places")
    val columns = o.parts("columns").map { TableColumn(it.str("name"), it.str("example"), (it.opt("to") as? Number)?.toInt()) }
    val good = o.optInt("good")
    val leftOut = o.str("left_out")
}

internal class RunStep(val state: String, val text: String)
internal class RunItem(val title: String, val detail: String, val guid: String?)
internal class RunRow(val sign: String, val title: String, val detail: String, val items: List<RunItem>, val more: Int)

/** An import or export that runs or has ended: `ReviewDesk::run_now`. */
internal class RunView(o: JSONObject) {
    val state = o.str("state")
    val running get() = state == "running"
    val export = o.yes("export")
    /** Only pictures that were missing after a restart. */
    val rest = o.yes("rest")
    val canUndo = o.yes("can_undo")
    val error = o.str("error")
    private val p = o.obj("progress")
    private val r = o.obj("report")
    val title = (p ?: r)?.str("title").orEmpty()
    val text = (p?.str("text") ?: r?.str("detail")).orEmpty()
    val part = p?.num("part")?.toFloat() ?: 0f
    val counted = p?.str("counted").orEmpty()
    val left = p?.str("left").orEmpty()
    val stop = p?.str("stop").orEmpty()
    val cardsIn = p?.yes("cards_in") == true
    val steps = p?.values("steps").orEmpty().filterIsInstance<JSONArray>().map { RunStep(it.optString(0), it.optString(1)) }
    val waiting = r?.optInt("waiting") ?: 0
    val undone = r?.yes("undone") == true
    val rows = r?.parts("rows").orEmpty().map { row ->
        RunRow(row.str("sign"), row.str("title"), row.str("detail"), row.parts("items").map { RunItem(it.str("title"), it.str("detail"), it.opt("guid") as? String) }, row.optInt("more"))
    }
}

/** Fields being looked at. [here]: of a card that is here already. */
internal class FieldCheck(val of: NoteFields, val here: Boolean) {
    var roles by mutableStateOf(of.roles)
}

internal enum class BringPage { Source, Reading, Choose, Fields, Table, Run, Look }

/** What the screen that brings cards here is at. The desktop's twin is src/desktop/review_import.rs. */
internal class CardBringer(private val tab: ReviewTab, private val context: Context, private val scope: CoroutineScope) {
    var page by mutableStateOf<BringPage?>(null)
        private set
    /** The file being read. */
    var reading by mutableStateOf("")
        private set
    var said by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
        private set

    private var pack: ReviewPackage? = null
    var packView by mutableStateOf<PackView?>(null)
        private set
    var chosen by mutableStateOf(emptySet<Long>())
        private set
    var totals by mutableStateOf<PackTotals?>(null)
        private set
    var schedule by mutableStateOf(true)
    var media by mutableStateOf(true)
    /** The fields the user has checked, by note type. */
    var checked by mutableStateOf(emptyMap<Long, List<String>>())
        private set
    var check by mutableStateOf<FieldCheck?>(null)
        private set

    private var table: ReviewTable? = null
    var tableView by mutableStateOf<TableView?>(null)
        private set

    var run by mutableStateOf<RunView?>(null)
        private set
    /** The row whose items are shown. */
    var look by mutableStateOf<RunRow?>(null)
        private set
    private var watching: Job? = null
    private var loading: Job? = null

    /** Where the user wants the export, and the file it is made in. */
    private var target: Pair<Uri, File>? = null

    val importing get() = run?.let { it.running && !it.rest } == true

    // ------------------------------------------------------------ open

    /** Asks where the cards are, or shows what is going on. */
    fun ask() {
        said = null
        page = if (run?.rest == false) BringPage.Run else BringPage.Source
    }

    private fun drop() {
        loading?.cancel()
        val (old, rows) = pack to table
        pack = null
        table = null
        packView = null
        tableView = null
        totals = null
        chosen = emptySet()
        checked = emptyMap()
        check = null
        // Deletes what was copied, unless an import still needs it.
        if (old != null || rows != null) scope.launch(Dispatchers.IO) { runCatching { old?.close() }; runCatching { rows?.close() } }
    }

    /** Leaves the screen. What runs goes on. */
    fun close() {
        page = null
        look = null
        said = null
        drop()
        val run = run
        if (run != null && !run.running) {
            this.run = null
            tab.desk?.closeRun()
        }
    }

    /** Review was turned off. */
    fun end() {
        page = null
        look = null
        drop()
        watching?.cancel()
        tab.desk?.stopRun()
        run = null
    }

    fun back() {
        said = null
        page = when (page) {
            BringPage.Fields -> if (check?.here == true) return close() else BringPage.Choose
            BringPage.Look -> BringPage.Run
            BringPage.Choose, BringPage.Table, BringPage.Reading -> { drop(); BringPage.Source }
            else -> return close()
        }
    }

    /** A file the user picked, or another app gave. [rows]: they called it a table. */
    fun take(uri: Uri, rows: Boolean = false) = tab.whenOpen { desk ->
        if (importing) return@whenOpen ask()
        drop()
        said = null
        val name = context.contentResolver.bookName(uri) ?: "cards"
        reading = name
        page = BringPage.Reading
        loading = scope.launch {
            val read = withContext(Dispatchers.IO) {
                var copy: File? = null
                runCatching {
                    val packed = name.endsWith(".colpkg", true) || name.endsWith(".apkg", true)
                    val file = File(desk.workFolder(), "${System.currentTimeMillis()}.${if (name.endsWith(".colpkg", true)) "colpkg" else if (packed) "apkg" else "txt"}").also { copy = it }
                    checkNotNull(context.contentResolver.openInputStream(uri)) { "The file could not be opened." }.use { from -> file.outputStream().use(from::copyTo) }
                    // What it is, whatever it is called.
                    val zip = file.inputStream().use { it.read() == 'P'.code && it.read() == 'K'.code }
                    if (zip || packed || !rows && !isTableName(name)) desk.openFile(file.path, name).let { Triple(it, null, it.view()) }
                    else desk.openTable(file.path, name).let { file.delete(); Triple(null, it, it.view()) }
                }.onFailure { copy?.delete() }
            }
            read.onSuccess { (pack, table, view) ->
                if (page != BringPage.Reading) return@launch withContext(Dispatchers.IO) { pack?.close(); table?.close() }
                this@CardBringer.pack = pack
                this@CardBringer.table = table
                if (pack != null) {
                    val o = PackView(JSONObject(view))
                    packView = o
                    schedule = true
                    media = true
                    choose(o.decks.map { it.id }.toSet())
                    page = BringPage.Choose
                } else {
                    tableView = TableView(JSONObject(view))
                    page = BringPage.Table
                }
            }.onFailure {
                if (page == BringPage.Reading) { said = tab.said(it); page = BringPage.Source }
            }
        }
    }

    private fun isTableName(name: String) = listOf(".csv", ".tsv", ".txt").any { name.endsWith(it, true) }

    // ---------------------------------------------------------- choose

    private fun choose(decks: Set<Long>) {
        chosen = decks
        totals = runCatching { pack?.totals(decks.toList())?.let { PackTotals(JSONObject(it)) } }.getOrNull()
    }

    fun toggle(deck: Long) { pack?.let { choose(it.toggle(chosen.toList(), deck).toSet()) } }

    fun checkKind(kind: NoteFields) {
        check = FieldCheck(kind, false).also { c -> checked[kind.kind]?.let { c.roles = it } }
        page = BringPage.Fields
    }

    /** The fields of the card on the screen. */
    fun checkHere(kind: Long, note: Long) {
        val desk = tab.desk ?: return
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { NoteFields(JSONObject(desk.fields(kind, note))) } }.onSuccess {
                check = FieldCheck(it, true)
                said = null
                page = BringPage.Fields
            }.onFailure { tab.notice = tab.said(it) to null }
        }
    }

    fun useFields() {
        val c = check ?: return
        if (!c.here) {
            checked = checked + (c.of.kind to c.roles)
            return back()
        }
        val roles = JSONArray(c.roles).toString()
        tab.change({ tab.round?.drawAgain(); close() }) { it.useFields(c.of.kind, roles) }
    }

    suspend fun previewFields(n: Int, roles: List<String>): ShownCard? {
        val c = check ?: return null
        val text = JSONArray(roles).toString()
        return withContext(Dispatchers.IO) {
            (if (c.here) tab.desk?.previewFields(c.of.kind, n.toUInt(), text) else pack?.preview(c.of.kind, n.toUInt(), text))?.let(ShownCard::of)
        }
    }

    // ----------------------------------------------------------- table

    /** Changes how the table becomes cards. Reading all rows again takes a moment. */
    fun shape(f: (ReviewTable) -> Unit) {
        val table = table ?: return
        val before = loading
        loading = scope.launch {
            before?.join()
            withContext(Dispatchers.IO) { runCatching { f(table); TableView(JSONObject(table.view())) } }
                .onSuccess { if (this@CardBringer.table === table) tableView = it }.onFailure { said = tab.said(it) }
        }
    }

    suspend fun previewRow(n: Int): ShownCard? = table?.let { t -> withContext(Dispatchers.IO) { ShownCard.of(t.preview(n.toUInt())) } }

    // ------------------------------------------------------------- run

    fun begin() {
        if (busy) return
        val (pack, table) = pack to table
        val decks = chosen.toList()
        val roles = JSONObject().apply { checked.forEach { (kind, r) -> put("$kind", JSONArray(r)) } }.toString()
        start(BringPage.Run) { if (pack != null) pack.bring(decks, schedule, media, roles) else table?.bring() }
    }

    /** Writes a file for Anki, and puts it where the user wants it. */
    fun export(to: Uri, name: String, decks: List<Long>?, schedule: Boolean, media: Boolean, older: Boolean) {
        val desk = tab.desk ?: return
        val folder = File(context.cacheDir, "review-export")
        val file = File(folder, name)
        target = to to file
        start(BringPage.Run, { target = null; remove(to) }) {
            folder.deleteRecursively()
            folder.mkdirs()
            desk.send(file.path, decks, schedule, media, older)
        }
    }

    /** Writes only these selected cards to a file for Anki. */
    fun exportCards(to: Uri, name: String, cards: List<Long>, schedule: Boolean, media: Boolean, older: Boolean) {
        val desk = tab.desk ?: return
        val folder = File(context.cacheDir, "review-export")
        val file = File(folder, name)
        target = to to file
        start(BringPage.Run, { target = null; remove(to) }) {
            folder.deleteRecursively()
            folder.mkdirs()
            desk.sendCards(file.path, cards, schedule, media, older)
        }
    }

    private fun start(next: BringPage, failed: () -> Unit = {}, f: () -> Unit) {
        busy = true
        said = null
        scope.launch {
            val begun = withContext(Dispatchers.IO) { runCatching { f() } }
            busy = false
            begun.onSuccess { page = next; watch() }.onFailure { failed(); said = tab.said(it); tab.notice = tab.said(it) to null }
        }
    }

    private fun now(desk: ReviewDesk) = desk.runNow()?.let { RunView(JSONObject(it)) }

    /** Follows what runs until it has ended. */
    fun watch() {
        if (watching?.isActive == true) return
        watching = scope.launch {
            var cardsIn = false
            while (true) {
                val desk = tab.desk ?: break
                var now = withContext(Dispatchers.IO) { runCatching { now(desk) }.getOrNull() } ?: break
                if (!now.running && now.export) now = deliver(now)
                if (now.cardsIn && !cardsIn || !now.running) {
                    tab.refresh()
                    if (!now.export) {
                        tab.syncKnownWords()
                        tab.syncProgress()
                    }
                }
                cardsIn = now.cardsIn
                run = now
                if (now.running) { delay(250); continue }
                if (now.rest || now.state == "stopped") {
                    run = null
                    desk.closeRun()
                    if (page == BringPage.Run) page = if (packView != null) BringPage.Choose else if (tableView != null) BringPage.Table else null
                } else if (page == null) {
                    // The report waits behind the button for importing.
                    tab.notice = (if (now.state == "failed") "Not ${if (now.export) "exported" else "imported"}: ${now.error}" else now.title) to null
                    if (now.state == "failed" || now.export) { run = null; desk.closeRun() }
                }
                break
            }
        }
    }

    private fun remove(uri: Uri) = scope.launch(Dispatchers.IO) { runCatching { DocumentsContract.deleteDocument(context.contentResolver, uri) } }

    /** Copies the finished file to the user's place, or takes the empty one away. */
    private suspend fun deliver(now: RunView): RunView {
        val (to, file) = target ?: return now
        target = null
        if (now.state != "finished") {
            remove(to)
            withContext(Dispatchers.IO) { file.delete() }
            return now
        }
        val copied = withContext(Dispatchers.IO) {
            runCatching {
                checkNotNull(context.contentResolver.openOutputStream(to, "wt")) { "The file could not be written." }.use { out -> file.inputStream().use { it.copyTo(out) } }
            }.also { file.delete() }
        }
        return copied.fold({ now }, {
            remove(to)
            RunView(JSONObject().put("state", "failed").put("export", true).put("error", tab.said(it)))
        })
    }

    fun stop() { tab.desk?.stopRun() }

    /** Changes what was imported, and shows the report again. */
    private fun rework(f: (ReviewDesk) -> Unit) {
        val desk = tab.desk ?: return
        if (busy) return
        busy = true
        said = null
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { f(desk); now(desk) } }.onSuccess {
                run = it
                page = BringPage.Run
                look = null
            }.onFailure { said = tab.said(it) }
            busy = false
            tab.refresh()
            tab.syncKnownWords()
            tab.syncProgress()
        }
    }

    fun undo() = rework { it.undoRun() }
    fun useTheirs(guids: List<String>) = rework { it.useTheirs(guids) }

    fun look(row: RunRow) {
        look = row
        page = BringPage.Look
    }

    fun study() {
        close()
        if (tab.inSetup) {
            tab.notice = "Your cards wait in Review. First finish the setup." to null
            return
        }
        tab.study(io.github.caocaochan.hanstat.readerbridge.ReviewWhat.All)
        tab.wanted = true
    }
}
