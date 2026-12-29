package io.github.caocaochan.hanstat

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.caocaochan.hanstat.readerbridge.progressLead
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** Text of a page, or nothing. `optString` would say "null". */
internal fun JSONObject.str(k: String): String = opt(k) as? String ?: ""
internal fun JSONObject.obj(k: String): JSONObject? = opt(k) as? JSONObject
internal fun JSONObject.num(k: String): Double? = (opt(k) as? Number)?.toDouble()
internal fun JSONObject.yes(k: String): Boolean = opt(k) == true
internal fun JSONObject.values(k: String): List<Any?> = (opt(k) as? JSONArray).values()
internal fun JSONArray?.values(): List<Any?> = this?.let { a -> List(a.length()) { i -> a.opt(i).takeIf { it != JSONObject.NULL } } }.orEmpty()
internal fun JSONObject.parts(k: String): List<JSONObject> = values(k).filterIsInstance<JSONObject>()
internal fun JSONObject.texts(k: String): List<String> = values(k).filterIsInstance<String>()
internal fun JSONObject.copy(change: JSONObject.() -> Unit = {}) = JSONObject(toString()).apply(change)
internal fun json(vararg pairs: Pair<String, Any?>) = JSONObject().apply { pairs.forEach { (k, v) -> put(k, v ?: JSONObject.NULL) } }
private fun JSONObject.merge(from: JSONObject?) = apply { from?.keys()?.forEach { put(it, from.get(it)) } }

/** Whether a part of a page does something when it is pressed. */
internal fun JSONObject.acts(): Boolean = opt("off") != true && (obj("patch") != null || str("word").isNotEmpty() ||
    opt("open") is String || opt("action") is String || obj("send") != null || opt("menu") is JSONArray)

/** A book as the pages of Progress show it. */
internal class ShownBook(
    val id: String, val title: String, val progress: Int, val read: Boolean,
    val lastRead: Long?, val cover: File?, val lang: String = "",
)

internal class ProgressAnswer(val data: JSONObject, val note: String = "")

/** A pending jump to the figures below a board, or to a named row anchor within them. */
internal data class ProgressReveal(val token: Int, val anchor: String?)

/** What Progress needs from the app around it. Everything here may take its time. */
internal interface ProgressHost {
    val books: List<ShownBook>
    fun book(id: String): ShownBook? = books.firstOrNull { it.id == id }

    /** Changes with what the pages are made from. */
    val revision: Any
    suspend fun ask(query: JSONObject, language: BookLanguage, action: String, uri: Uri?): ProgressAnswer
    suspend fun goals(language: BookLanguage): JSONObject?
    fun goalsChanged()

    /** The reading and the first short sense of a word in the installed dictionaries. */
    suspend fun meaning(word: String, language: BookLanguage): Pair<String, String>
    suspend fun sentences(places: List<JSONObject>): List<String?>
    suspend fun paint(card: JSONObject, language: BookLanguage): android.graphics.Bitmap

    /** Runs an action that changes something here, and says what it did. */
    suspend fun act(action: String, b: JSONObject, language: BookLanguage): String

    /** Export, rebuild or retry of the recorded history. */
    suspend fun history(op: String, language: BookLanguage, uri: Uri?): String
}

/** One answered page. */
internal class ProgressPage(val tab: String, val data: JSONObject, val board: JSONObject?, val rows: List<JSONObject>) {
    /** Where the opened day begins among the rows. */
    val split = data.num("panel")?.toInt()?.coerceIn(0, rows.size) ?: rows.size

    /** An opened day stands in place of its page. */
    val day = board?.yes("day") == true
}

/** The goal pages. They answer from the goals and the Library beside the history. */
internal val GOAL_PAGES = setOf("Goals", "Goal detail", "New goal", "Goal", "Schedules", "Milestones", "Combined goals", "Try schedule")
internal val LOCAL_TABS = listOf("Overview", "Goals", "Calendar", "Explore")

/**
 * The state of Progress: what is asked, what was answered and the way back. It
 * outlives the screen, so a rotation keeps the page, its fields and its place.
 */
@Stable
internal class ProgressPanel(
    val host: ProgressHost, language: BookLanguage, start: JSONObject, private val scope: CoroutineScope,
) {
    private class Left(val query: JSONObject, val index: Int, val offset: Int)

    var language by mutableStateOf(language)
        private set
    var query by mutableStateOf(start)
        private set
    var page by mutableStateOf<ProgressPage?>(null)
        private set
    var goals by mutableStateOf<JSONObject?>(null)
        private set

    /** What went wrong, above the page. */
    var message by mutableStateOf("")
        private set

    /** What was done, for a moment. */
    var toast by mutableStateOf("")
    /** Bring the figures below the page (or a named section anchor) into view once they are there. */
    var reveal by mutableStateOf<ProgressReveal?>(null)
        private set
    private var revealSeq = 0
    private var pendingReveal: String? = null
    private var inFlightQuery: String? = null
    private var userInitiated = false
    fun consumeReveal(token: Int) {
        if (reveal?.token == token) reveal = null
    }
    var working by mutableStateOf(false)
        private set

    /** The open list of choices. */
    var menu by mutableStateOf("")

    /** The text of the fields of a page, and the one being typed in. */
    val fields = mutableStateMapOf<String, String>()
    var typing: String? = null

    /** What was typed and not asked with yet. */
    val pending = mutableMapOf<String, String>()

    /** Values typed in the rows below a page, applied with the next action. */
    val typed = mutableMapOf<String, String>()
    var picture by mutableStateOf<android.graphics.Bitmap?>(null)
        private set
    fun clearMemory() {
        picture = null
    }
    var repairing by mutableStateOf(false)
        private set
    val list = LazyListState()

    /** A phone opens the calendar on the month, where a day is large enough to press. */
    var narrow = false

    /** Leaves the page: opens a book, a file dialog, another part of the app. */
    var outside: (String, JSONObject) -> Unit = { _, _ -> }

    /** Another language was chosen here. */
    var spoke: (BookLanguage) -> Unit = {}

    private val back = ArrayDeque<Left>()
    private var job: Job? = null
    private var after: Job? = null
    private var ticket = 0
    private var busy = false
    private var reading = false
    private var again = false
    private var made: Any? = null
    private var plain: JSONObject? = null
    /** The place [page] belongs to: its tab and word. */
    private var shown: List<String>? = null
    private var note = ""
    private var repair: Job? = null
    private var goalsMade: Any? = null

    /** The key of the page asked for. */
    val tab get() = query.str("tab").ifEmpty { page?.tab ?: "Overview" }

    fun show(language: BookLanguage, start: JSONObject) {
        cancel()
        this.language = language
        query = start
        page = null
        plain = null
        goals = null
        goalsMade = null
        note = ""
        reveal = null
        pendingReveal = null
        back.clear()
        fields.clear()
        pending.clear()
        typed.clear()
        load(top = true)
    }

    fun speak(to: BookLanguage) {
        if (to.dictCode == language.dictCode) return
        show(to, json("tab" to tab, "restore" to true))
        spoke(to)
    }

    /** The page came on screen, or what it rests on changed. */
    fun fresh() {
        if (busy) return
        val now = host.revision
        if (made == null || page == null || now != made) load()
    }

    private fun cancel() {
        ticket++
        job?.cancel()
        busy = false
        again = false
        working = false
        inFlightQuery = null
        userInitiated = false
    }

    fun load(action: String = "", uri: Uri? = null, top: Boolean = false, to: Pair<Int, Int>? = null, interactive: Boolean = false) {
        if (busy) {
            if (action.isNotEmpty() && reading) {
                cancel()
            } else {
                again = again || action.isEmpty()
                return
            }
        }
        busy = true
        reading = action.isEmpty() && !query.has("command")
        userInitiated = interactive || action.isNotEmpty() || query.has("command")
        inFlightQuery = if (reading) query.toString() else null
        val id = ++ticket
        val q = query.copy()
        if (narrow && q.str("tab") == "Calendar" && !q.has("cal_zoom") && !q.has("restore")) q.put("cal_zoom", "Month")
        // A command runs once. Refreshing later must not repeat it.
        if (query.has("command") || query.has("restore") || query.has("told")) query = query.copy { remove("command"); remove("restore"); remove("told") }
        if (q.str("tab") in setOf("Privacy", "Remove history")) q.put("manage", json("note" to if (repairing) "" else note, "repairing" to repairing))
        val lang = language
        val old = page?.data
        if (old != null && q.str("tab") !in GOAL_PAGES) { q.put("token", old.opt("token")); q.put("batch", old.opt("batch")) }
        message = ""
        working = false
        // Another page takes the place of this one before its figures are there.
        val place = listOf(q.str("tab").ifEmpty { "Overview" }, q.str("word"))
        if (place != shown) { shown = place; page = null; plain = null; menu = "" }
        // Any load that takes its time says that it was heard.
        val slow = scope.launch { delay(400); if (id == ticket) working = true }
        val now = host.revision
        job = scope.launch {
            try {
                val got = withContext(Dispatchers.IO) { host.ask(q, lang, action, uri) }
                val answered = withContext(Dispatchers.Default) { prepare(got.data, lang) }
                if (id != ticket) return@launch
                made = now
                took(answered, got.note, action, top, to)
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) {
                if (id == ticket) {
                    pendingReveal = null
                    message = e.told ?: "Could not read Progress"
                    // The answer to a press must be in sight. A failed background refresh leaves the reader where they are.
                    if (userInitiated) list.requestScrollToItem(0)
                }
            }
            catch (e: OutOfMemoryError) {
                android.util.Log.e("Progress", "Out of memory", e)
                if (id == ticket) {
                    pendingReveal = null
                    message = "This phone ran out of memory for this page"
                    if (userInitiated) list.requestScrollToItem(0)
                }
            }
            finally {
                slow.cancel()
                if (id == ticket) {
                    busy = false
                    working = false
                    inFlightQuery = null
                    userInitiated = false
                    if (again) { again = false; load() }
                }
            }
        }
    }

    /** What only this device knows: its clock, its dictionaries and its buttons. */
    private suspend fun prepare(data: JSONObject, lang: BookLanguage): JSONObject {
        localTimes(data)
        val board = data.obj("board") ?: return data
        clocks(board)
        phoneWords(board)
        for (v in board.parts("main")) v.str("gloss").takeIf(String::isNotEmpty)?.let { w ->
            val (said, sense) = host.meaning(w, lang)
            v.put("note", listOf(said, sense).filter(String::isNotEmpty).joinToString(" · "))
        }
        for (v in board.obj("list")?.parts("items").orEmpty()) v.str("gloss").takeIf(String::isNotEmpty)?.let { w ->
            val (said, sense) = host.meaning(w, lang)
            if (lang.isLatin || w.codePointCount(0, w.length) > 4) {
                v.put("mark", JSONObject.NULL)
                v.put("sub", listOf(sense, v.str("sub")).filter(String::isNotEmpty).joinToString(" · "))
            } else sense.ifEmpty { said }.takeIf(String::isNotEmpty)?.let { s -> v.put("title", s.replaceFirstChar { it.titlecase(Locale.ENGLISH) }) }
        }
        // An opened day takes the place of its page. Its figures are the rows below it.
        if (board.yes("day")) data.num("panel")?.toInt()?.let { at ->
            data.put("rows", JSONArray(data.values("rows").drop(at)))
            data.remove("panel")
        }
        return data
    }

    private suspend fun took(data: JSONObject, told: String, action: String, top: Boolean, to: Pair<Int, Int>?) {
        val from = query.str("tab")
        data.obj("patch")?.let { patch -> query = query.copy { merge(patch) } }
        val now = query.str("tab")
        // An action that leads to another page starts it at its top.
        val moved = now != from && from.isNotEmpty()
        if (moved && back.lastOrNull()?.query?.str("tab") == now) back.removeLast()
        val goalData = data.obj("goals")
        if (goalData != null) { goals = goalData; goalsMade = host.revision; if (data.yes("changed")) host.goalsChanged() }
        if (query.str("made") == "yes" || data.has("created") && !data.isNull("created")) host.goalsChanged()
        if (action in setOf("commit", "link", "undo")) host.goalsChanged()
        if (action == "undo") query = query.copy { remove("source"); remove("deck") }
        plain = data.obj("board")
        shown = listOf(now.ifEmpty { "Overview" }, query.str("word"))
        typed.clear()
        plain?.let { b ->
            for (v in b.parts("main") + b.parts("form")) {
                val all = when (v.str("t")) { "find" -> listOf(v); "fields" -> v.parts("fields").filter { it.opt("menu") !is JSONArray }; else -> emptyList() }
                // One being typed in keeps what was typed.
                for (f in all) f.str("key").takeIf { it.isNotEmpty() && it != typing }?.let { fields[it] = f.str("value") }
            }
        }
        if (told.isNotEmpty()) toast = told
        set(data)
        val want = pendingReveal
        pendingReveal = null
        if (want != null) {
            reveal = ProgressReveal(++revealSeq, want.ifEmpty { null })
        } else if (moved || top) {
            list.requestScrollToItem(0)
        } else if (to != null) {
            list.requestScrollToItem(to.first, to.second)
        }
        follow(data)
        if (now.ifEmpty { "Overview" } == "Overview") refreshGoals()
    }

    /** [still] says whether the page is still wanted once it is ready. */
    private suspend fun set(data: JSONObject, still: () -> Boolean = { true }) {
        val tab = query.str("tab").ifEmpty { "Overview" }
        var board = plain
        val g = goals
        // A pinned number of words leads the Overview as soon as it is worked out.
        if (tab == "Overview" && board != null && g != null) board = withContext(Dispatchers.Default) { plain.let { b -> runCatching { JSONObject(progressLead(b.toString(), g.toString())) }.getOrDefault(b) } }
        if (still()) page = ProgressPage(tab, data, board, data.parts("rows"))
    }

    /** The goal beside the Overview comes from the goals' own evaluation. */
    private fun refreshGoals() {
        val now = host.revision
        if (goals != null && goalsMade == now) return
        val lang = language
        scope.launch {
            val g = try { host.goals(lang) } catch (e: CancellationException) { throw e } catch (e: Exception) { android.util.Log.w("Progress", e); null }
            if (g == null || lang != language) return@launch
            goalsMade = now
            goals = g
            page?.takeIf { it.tab == "Overview" }?.let { old -> set(old.data) { page === old } }
        }
    }

    /** Sentences and the picture follow once the page is there. */
    private fun follow(data: JSONObject) {
        after?.cancel()
        val lang = language
        val card = data.parts("rows").firstNotNullOfOrNull { it.obj("image") }
        // Clear any stale recap picture before re-rendering so Save/Share never exports an older image.
        picture = null
        val places = data.parts("rows").mapNotNull { it.obj("excerpt") }
        if (card == null && places.isEmpty()) return
        after = scope.launch {
            try {
                if (card != null) picture = host.paint(card, lang)
                if (places.isEmpty()) return@launch
                val said = ArrayDeque(host.sentences(places))
                val rows = data.parts("rows").map { r ->
                    if (r.obj("excerpt") == null) return@map r
                    val text = said.removeFirst()
                    r.copy { remove("excerpt"); if (!text.isNullOrBlank()) put("label", str("label") + "\n" + text) }
                }
                if (page?.data === data) set(data.copy { put("rows", JSONArray(rows)) }) { page?.data === data }
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { android.util.Log.w("Progress", e) }
        }
    }

    /** A field or a slider answers while it changes. */
    fun adjust(key: String, to: String, with: JSONObject? = null) {
        pending.remove(key)
        if (query.str(key) == to && with == null) return
        query = query.copy { put(key, to); merge(with) }
        if (busy && reading) cancel()
        load(interactive = true)
    }

    /** Whether Back stays in Progress. */
    val returns: Boolean
        get() = back.isNotEmpty() || query.num("day") != null || page?.let { it.split < it.rows.size } == true ||
            tab != "Overview" || !query.isNull("find_in") && query.has("find_in")

    /** Whether there is a way back to a page of this Progress. */
    val deep: Boolean get() = back.isNotEmpty() || tab == "Explore" && query.str("find_in").isNotEmpty()

    fun goBack(): Boolean {
        if (busy) { if (!reading) return true; cancel() }
        menu = ""
        if (tab == "Explore" && query.str("find_in").isNotEmpty()) {
            query = query.copy { remove("find_in"); remove("find") }
            load(top = true)
            return true
        }
        val last = back.lastOrNull()
        if (query.num("day") != null && !(last != null && last.query.num("day") == null && last.query.str("tab") == query.str("tab"))) {
            query = query.copy { put("day", JSONObject.NULL) }
            load(top = page?.day == true)
            return true
        }
        if (last != null) {
            back.removeLast()
            query = last.query
            load(to = last.index to last.offset)
            return true
        }
        if (tab == "Overview") return false
        query = json("tab" to "Overview", "restore" to true)
        load(top = true)
        return true
    }

    /** Opens one of the pages of the rail or the tabs. */
    fun go(tab: String) {
        if (tab == this.tab && query.num("day") == null && query.str("find_in").isEmpty()) return
        if (tab in LOCAL_TABS) back.clear()
        activate(json("nav" to true, "patch" to json("tab" to tab, "page" to 0, "day" to null, "open" to null, "at" to null, "find_in" to null, "find" to null, "card" to null)))
    }

    private fun leave() { back.addLast(Left(query, list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)) }

    private fun applyPendingToDraft(cmd: JSONObject, flushed: Map<String, String>): JSONObject {
        val draft = cmd.optJSONObject("draft") ?: return cmd
        val out = cmd.copy()
        val d = out.getJSONObject("draft")
        val opts = d.optJSONObject("options") ?: JSONObject().also { d.put("options", it) }
        for ((k, raw) in flushed) {
            val trimmed = raw.trim()
            when (k) {
                "g_target" -> trimmed.replace(",", "").replace(" ", "").toLongOrNull()?.let { d.put("target", it) }
                "g_start" -> d.put("start", trimmed)
                "g_end" -> d.put("deadline", trimmed.ifEmpty { JSONObject.NULL })
                "g_min" -> opts.put("minimum", trimmed)
                "g_stretch" -> opts.put("stretch", trimmed)
                "g_carry" -> opts.put("carry", trimmed)
                "g_weights" -> opts.put("weights", trimmed)
                "g_rest" -> opts.put("rest", trimmed)
                "g_speed" -> opts.put("speed", trimmed)
                "g_length" -> opts.put("length", trimmed)
                "g_steps" -> opts.put("steps", trimmed)
                "g_count" -> opts.put("count", trimmed)
                "g_stride" -> opts.put("stride", trimmed)
                "g_name" -> opts.put("name", trimmed)
                "g_from" -> if (trimmed.isNotEmpty() && out.has("effective")) out.put("effective", trimmed)
            }
        }
        return out
    }

    fun activate(b: JSONObject) {
        (b.opt("open") as? String)?.let { menu = it; return }
        b.str("lang").takeIf(String::isNotEmpty)?.let { code ->
            return BookLanguage.languageGroups.firstOrNull { it.dictCode == code }?.let(::speak) ?: Unit
        }
        val patch = b.obj("patch")
        val action = b.str("action")
        val word = b.str("word")
        if (patch != null && action.isEmpty() && b.obj("send") == null && word.isEmpty() && pending.isEmpty() && typed.isEmpty()) {
            val next = query.copy {
                if (patch.has("tab")) { remove("word"); remove("more"); remove("evidence") }
                merge(patch)
            }
            // If an identical read-only load is already running, let it finish instead of cancelling and restarting.
            if (busy && reading && inFlightQuery == next.toString()) {
                if (patch.yes("more")) pendingReveal = b.str("anchor")
                return
            }
            // If only `more` changes and rows are already loaded (or being hidden), toggle locally with no reload.
            fun sameOther(k: String): Boolean {
                if (k == "more") return true
                val v = patch.opt(k)
                val cur = query.opt(k)
                if (k == "page" && (v as? Number)?.toInt() == 0 && (cur == null || cur == JSONObject.NULL || (cur as? Number)?.toInt() == 0)) return true
                return cur == v
            }
            val current = page
            val canLocal = !patch.yes("more") || (current?.board != null && !current.board.yes("own") && current.rows.any { !it.yes("nav") })
            if (!busy && patch.has("more") && patch.keys().asSequence().all(::sameOther) && canLocal) {
                query = next
                if (patch.yes("more")) {
                    reveal = ProgressReveal(++revealSeq, b.str("anchor").ifEmpty { null })
                } else {
                    reveal = null
                    pendingReveal = null
                }
                return
            }
        }
        if (busy) { if (!reading) return; cancel() }
        // A button pressed right after typing goes by what was typed.
        val flushed = if (pending.isNotEmpty()) pending.toMap().also { map ->
            query = query.copy { map.forEach { (k, v) -> put(k, v) } }
            pending.clear()
        } else emptyMap()
        // Everything typed below the page goes with the action, except to another section.
        if ((patch != null || b.obj("send") != null) && patch?.has("tab") != true && typed.isNotEmpty())
            query = query.copy { typed.forEach { (k, v) -> put(k, v) } }
        b.obj("send")?.let { cmd ->
            val ready = if (flushed.isNotEmpty()) applyPendingToDraft(cmd, flushed) else cmd
            query = query.copy { put("command", ready) }
            return load()
        }
        // An action on a collection names the collection.
        if (action.isNotEmpty() && patch != null && patch.has("source")) query = query.copy { merge(patch) }
        val tagged = { obj: JSONObject -> obj.copy { put("language", language.dictCode) } }
        when (action) {
            "" -> {}
            "back" -> { goBack(); return }
            "goals" -> return go("Goals")
            "history" -> return manage(b)
            "open", "book", "overlay" -> {
                if (host.books.none { it.id == b.str("book") }) { toast = "This book is not in the Library"; return }
                return outside(action, tagged(b))
            }
            "mark", "example", "path_order" -> {
                scope.launch {
                    try {
                        val said = host.act(action, b, language)
                        if (said.isNotEmpty()) toast = said
                        if (action == "path_order") return@launch outside("path", tagged(b))
                        if (action == "mark" || action == "example") { if (patch != null) query = query.copy { merge(patch) }; load() }
                    } catch (e: CancellationException) { throw e }
                    catch (e: Exception) { toast = e.told ?: "That did not work" }
                }
                return
            }
            // These answer with the page again.
            "commit", "link", "undo", "discard", "drop_cursor" -> return load(action)
            "saved" -> return outside(action, tagged(b.copy { if (str("word").isEmpty()) put("word", query.str("word")) }))
            else -> return outside(action, tagged(b))
        }
        var top = false
        if (word.isNotEmpty()) {
            leave()
            // The word takes the place of an opened day. Back returns to it.
            reveal = null
            pendingReveal = null
            query = query.copy { put("word", word); put("tab", "Vocabulary"); put("page", 0); put("day", JSONObject.NULL); remove("more") }
            top = true
        } else if (patch != null) {
            val opensDay = patch.num("day") != null && query.num("day") == null
            if (!b.yes("nav") && (patch.has("tab") || opensDay || patch.str("open").isNotEmpty())) leave()
            if (patch.has("tab")) {
                note = ""
                top = true
                if (b.yes("nav") && back.lastOrNull()?.query?.str("tab") == patch.str("tab")) back.removeLast()
                query = query.copy { remove("word"); remove("more"); remove("evidence") }
            }
            if (patch.has("day") && (query.num("day") == null) != (patch.num("day") == null)) top = true
            if (patch.has("page") && query.str("tab") == "Timeline" || patch.has("find_in") || patch.has("rm_keep") || patch.has("rm_from")) top = true
            pendingReveal = if (patch.yes("more")) b.str("anchor") else null
            if (pendingReveal == null) reveal = null
            query = query.copy { merge(patch) }
        }
        load(top = top, interactive = true)
    }

    /** Files and repairs of the recorded history. The page says how far they are. */
    fun manage(b: JSONObject, uri: Uri? = null) {
        val op = b.str("op")
        if (op == "stop") { repair?.cancel(); return }
        if (repair?.isActive == true) return
        if (op == "export" && uri == null) return outside("history_export", b)
        repairing = op == "rebuild"
        note = if (op == "export") "Exporting history…" else ""
        if (repairing || op == "export") load(top = true)
        repair = scope.launch {
            note = try { host.history(op, language, uri) }
            catch (e: CancellationException) { if (op == "rebuild") "Repair paused. Resume it when you like." else "" }
            catch (e: Exception) { e.told ?: "History unavailable" }
            repairing = false
            // The same page asks again for what changed, and shows the message at its top.
            withContext(kotlinx.coroutines.NonCancellable) { if (tab in setOf("Privacy", "Remove history")) load(top = true) }
        }
    }
}

/** Moments inside the page, `{t:1797584400000}`, in the time zone of this device. */
private val moment = Regex("\\{t:(\\d+)\\}")
internal fun clocks(v: Any?) {
    val clock = DateTimeFormatter.ofPattern("HH:mm").withZone(ZoneId.systemDefault())
    fun told(s: String) = if ("{t:" in s) moment.replace(s) { clock.format(Instant.ofEpochMilli(it.groupValues[1].toLong())) } else null
    when (v) {
        is JSONObject -> v.keys().asSequence().toList().forEach { k -> when (val x = v.get(k)) { is String -> told(x)?.let { v.put(k, it) }; else -> clocks(x) } }
        is JSONArray -> for (i in 0 until v.length()) when (val x = v.get(i)) { is String -> told(x)?.let { v.put(i, it) }; else -> clocks(x) }
    }
}

/** A phone reads a Progress file where a computer asks Anki, and shares where that one copies. */
internal fun phoneWords(v: Any?) {
    when (v) {
        is JSONObject -> {
            when (v.opt("action")) {
                "scan" -> v.put("action", "read").put("label", "Open Progress file")
                "picture_copy" -> v.put("action", "picture_share").put("label", "Share picture")
            }
            if (v.str("text").endsWith("Scan again to add them.")) v.put("text", v.str("text").replace("Scan again", "Scan again on your computer"))
            v.keys().asSequence().toList().forEach { phoneWords(v.get(it)) }
            // Reading a file is then the only way in, so one button is enough.
            if (v.obj("primary")?.str("action") == "read" && v.obj("secondary")?.str("action") == "read") v.remove("secondary")
        }
        is JSONArray -> for (i in 0 until v.length()) phoneWords(v.get(i))
    }
}

/** Progress of the app's own Library and records. */
internal class LibraryProgressHost(private val model: OfflineLibraryModel, private val ctx: Context) : ProgressHost {
    private val history get() = model.history
    private var cachedBooksKey: Pair<Any, Any>? = null
    private var cachedBooksList: List<ShownBook> = emptyList()
    private var cachedBooksMap: Map<String, ShownBook> = emptyMap()

    private fun ensureBooksCache() {
        val b = model.books
        val p = model.places
        val key = b to p
        val prev = cachedBooksKey
        if (prev != null && prev.first === b && prev.second === p) return
        val list = b.map { book ->
            val at = p[book.id]
            ShownBook(book.id, book.title, at?.progress ?: 0, book.read, at?.openedAt?.takeIf { it > 0 }, book.coverFile, book.language.dictCode)
        }
        cachedBooksList = list
        cachedBooksMap = list.associateBy { it.id }
        cachedBooksKey = key
    }

    override val books: List<ShownBook>
        get() {
            ensureBooksCache()
            return cachedBooksList
        }

    override fun book(id: String): ShownBook? {
        ensureBooksCache()
        return cachedBooksMap[id]
    }

    fun of(language: BookLanguage) = model.books.filter { it.language.dictCode == language.dictCode }
    private fun today() = localReadingDayEpoch(model.trackerSettings.dayStartHour)
    override val revision: Any
        get() = listOf(model.statsVersion, model.vocabVersion, model.books, model.history.goalVersion, today(), model.trackerSettings.weekStartDay)

    /** What other devices get, for the page of sources. */
    private fun shared(): JSONObject {
        val c = model.dropbox.config
        return json("on" to c.connected, "chosen" to c.prefs.progress, "sent" to c.prefs.progressMask(),
            "last" to c.lastSyncMs.takeIf { it > 0 }?.let { localReadingDayEpoch(model.trackerSettings.dayStartHour, it) })
    }

    /** The books with the figures the Library shows for them. */
    private fun library(language: BookLanguage): JSONArray {
        val cpm = (model.trackerSettings.manualCpm(language).takeIf { it > 0 } ?: model.measuredCpm(language)
            ?: model.trackerSettings.fallbackSpeed(language)).coerceAtLeast(30)
        val styles = model.loadBookStyleRatingInfos()
        return JSONArray(of(language).map { b ->
            val s = model.shelfSummaries[b.id]
            val units = s?.totalCharacters?.toLong() ?: 0L
            json("id" to b.id, "title" to b.title, "units" to units, "ms" to units * 60_000L / cpm,
                "state" to if (b.read) "finished" else if ((model.places[b.id]?.progress ?: 0) > 0) "reading" else "new",
                "band" to effectiveDifficultyBand(s?.coveragePercent, styles[b.id]?.styleOffset ?: 0.0)?.ordinal)
        })
    }

    private suspend fun path(language: BookLanguage): JSONObject {
        val plan = model.readingPathPlan
        val steps = model.computeReadingPathFor(language, plan).steps
        val used = plan.reinforced(language)
        return json("order" to JSONArray(steps.map { it.bookId }), "started" to steps.takeWhile { it.startedProgress > 0u }.size,
            "keep" to plan.keepSeries, "days" to (used?.days ?: 0), "floor" to (used?.floor ?: 0))
    }

    override suspend fun ask(query: JSONObject, language: BookLanguage, action: String, uri: Uri?): ProgressAnswer {
        val lang = language.dictCode
        val tab = query.str("tab").ifEmpty { if (query.str("word").isNotEmpty()) "Vocabulary" else "Overview" }
        val q = query.put("tracker", model.trackerSettings.progressTracker())
        q.obj("command")?.put("clock", history.clock())
        if (tab in GOAL_PAGES) return ProgressAnswer(model.progressGoals(lang, json("page" to q)))
        q.put("op", "lexicon").put("lang", lang).put("today", today())
        if (!q.yes("more")) q.put("compact", true)
        if (tab in setOf("Calendar", "Timeline", "Explore", "Achievements") || q.num("day") != null) {
            q.put("catalog", model.progressCatalog(lang))
        }
        if (tab == "Achievements") q.put("clock", history.clock())
        if (tab in setOf("Privacy", "Remove history", "Overview")) q.put("sync", shared())
        if (tab == "Overview" || q.has("restore")) { q.put("sync", shared()); q.put("shelf_size", of(language).size) }
        if (tab == "Collection") q.put("library", library(language))
        if (tab == "Reinforce") q.put("plan", path(language))
        return withContext(Dispatchers.IO) {
            history.drain()
            if (tab == "Forecast") q.put("saved", JSONArray(model.savedWordsStore.list()
                .filter { (it.fields["language"] ?: lang) == lang }.map { it.word }))
            q.str("word").takeIf(String::isNotEmpty)?.let {
                q.put("aggregate", model.savedWordLookupCount(it, language)).put("is_saved", model.savedWordsStore.isSaved(it, lang))
            }
            if (tab == "Frequency") {
                q.put("rank_dicts", JSONArray(model.dictStore.rankLists(lang).map { json("id" to it.id, "title" to it.title) }))
                q.obj("command")?.takeIf { it.str("do") == "ranks_dict" }?.let { c ->
                    val list = model.dictStore.rankList(c.getString("dict"))
                    c.put("do", "ranks").put("name", list.name).put("numbers", list.numbers).put("text", list.text)
                }
            }
            val picked = if (action != "ranks_file") null else File.createTempFile("ranks", null, ctx.cacheDir).also { file ->
                // The shared code reads the file, so every encoding works as on the desktop.
                checkNotNull(ctx.contentResolver.openInputStream(checkNotNull(uri))).use { from -> file.outputStream().use(from::copyTo) }
                q.put("command", json("do" to "ranks", "name" to ctx.displayName(uri), "path" to file.path, "clock" to history.clock()))
            }
            val cmd = json("op" to "reviews", "lang" to lang, "clock" to history.clock(), "identity" to q.str("source"),
                "action" to action, "token" to q.opt("token"), "batch" to q.opt("batch"))
            var staged = false
            val note = when (action) {
                "read" -> {
                    val raw = checkNotNull(ctx.contentResolver.openInputStream(checkNotNull(uri))).bufferedReader().use { it.readText() }
                    currentCoroutineContext().ensureActive()
                    history.request(cmd.put("action", "stage").put("file", raw))
                    staged = true
                    if (q.str("tab") != "Import") q.put("tab", "Import")
                    ""
                }
                "export" -> {
                    val file = JSONObject(history.request(cmd)).getString("file")
                    checkNotNull(ctx.contentResolver.openOutputStream(checkNotNull(uri), "wt")).bufferedWriter().use { it.write(file) }
                    "Review data saved"
                }
                "commit", "link", "undo", "discard", "drop_cursor" -> {
                    if (action == "link") cmd.put("action", "commit").put("link", q.str("source"))
                    val done = JSONObject(history.request(cmd))
                    if (action in setOf("commit", "link", "undo")) withContext(Dispatchers.Main) {
                        model.lan.notifyLocalChange()
                        model.dropbox.notifyLocalChange()
                    }
                    when {
                        done.optBoolean("duplicate") -> "Already imported"
                        action == "drop_cursor" -> "Paused scan discarded"
                        action == "discard" -> "Preview discarded"
                        else -> "Review history updated"
                    }
                }
                else -> ""
            }
            try {
                val res = model.progressView(q, language)
                if (staged) {
                    val p = res.optJSONObject("patch") ?: JSONObject().also { res.put("patch", it) }
                    p.put("tab", "Import")
                }
                ProgressAnswer(res, note)
            } finally { picked?.delete() }
        }
    }

    override suspend fun goals(language: BookLanguage): JSONObject = model.progressGoals(language.dictCode, JSONObject())
    override fun goalsChanged() = history.invalidateGoals()

    override suspend fun meaning(word: String, language: BookLanguage): Pair<String, String> {
        val all = runCatching { model.lookupWord(word, language) }.getOrDefault(emptyList())
        val g = all.firstOrNull { it.term == word } ?: all.firstOrNull() ?: return "" to ""
        val said = g.readings.firstOrNull().orEmpty()
        return said to io.github.caocaochan.hanstat.readerbridge.dictFirstSense(g.senses.flatMap { it.glosses })
    }

    override suspend fun sentences(places: List<JSONObject>): List<String?> = withContext(Dispatchers.IO) {
        val here = model.books.associateBy { it.id }
        val out = arrayOfNulls<String>(places.size)
        Passages().use { from ->
            // One book after another, so each is opened once.
            places.withIndex().sortedBy { it.value.str("book") }.forEach { (i, place) ->
                ensureActive()
                out[i] = here[place.str("book")]?.let { runCatching { from.at(it, place).sentence }.getOrNull() }
            }
        }
        out.toList()
    }

    override suspend fun paint(card: JSONObject, language: BookLanguage) = withContext(Dispatchers.IO) {
        val covers = model.books.associate { it.id to it.coverFile }
        paintCard(card, Locale.forLanguageTag(language.tag)) { covers[it] }
    }

    override suspend fun act(action: String, b: JSONObject, language: BookLanguage): String = when (action) {
        "mark" -> { model.markWord(b.getString("word"), language, b.str("to")).join(); "" }
        "example" -> {
            val word = b.getString("word")
            val book = model.books.firstOrNull { it.id == b.str("book") } ?: error("This book is not in the Library")
            if (model.useExample(word, language, book, b)) "Saved “$word” with this sentence" else "“$word” now uses this sentence"
        }
        "path_order" -> {
            model.updateReadingPathPlan {
                it.withOrder(language.dictCode, b.strings("order"), ReadingPathOrder(b.optInt("days"), b.optInt("floor"), System.currentTimeMillis()))
            }
            "The Reading Path uses this order now"
        }
        else -> ""
    }

    override suspend fun history(op: String, language: BookLanguage, uri: Uri?): String = withContext(Dispatchers.IO) {
        fun command(op: String) = json("op" to op, "lang" to language.dictCode)
        history.drain()
        if (op != "export") { history.reconcileNow(); history.problem = null }
        when (op) {
            "export" -> {
                val input = command("inspect")
                checkNotNull(ctx.contentResolver.openOutputStream(checkNotNull(uri), "wt")).bufferedWriter().use { out ->
                    while (true) {
                        ensureActive()
                        val batch = JSONObject(history.request(input))
                        if (batch.getBoolean("done")) break
                        out.write(batch.getString("lines"))
                        input.put("cursor", batch.getLong("cursor")).put("through", batch.getLong("through"))
                    }
                }
                "History exported."
            }
            "rebuild" -> {
                do { ensureActive(); val batch = JSONObject(history.request(command("rebuild"))) } while (batch.optBoolean("more"))
                "Summaries rebuilt."
            }
            else -> "Everything recorded so far is counted."
        }.let { history.problem ?: it }
    }
}

internal fun Context.displayName(uri: Uri): String =
    contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "Word list"
