package io.github.caocaochan.hanstat

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.roundToInt
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.ReviewDesk
import io.github.caocaochan.hanstat.readerbridge.ReviewEditor
import io.github.caocaochan.hanstat.readerbridge.ReviewNews
import io.github.caocaochan.hanstat.readerbridge.ReviewStudy
import io.github.caocaochan.hanstat.readerbridge.ReviewWhat
import io.github.caocaochan.hanstat.readerbridge.ReviewZone
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal class DeckCounts(val new: Int, val learning: Int, val repeats: Int) {
    val all get() = new + learning + repeats
    companion object {
        fun of(o: JSONObject?) = DeckCounts(o?.optInt("new") ?: 0, o?.optInt("learning") ?: 0, o?.optInt("repeats") ?: 0)
    }
}

internal data class DeckRow(
    val id: Long, val parent: Long?, val name: String, val lang: String?, val depth: Int, val inside: Boolean, val open: Boolean, val paused: Boolean,
    val counts: DeckCounts, val cards: Int,
)

internal class CalendarDay(val day: Int, val count: Int, val level: Int)

internal class CatchUpOffer(o: JSONObject) {
    val waiting = o.optInt("waiting")
    val minutes = o.num("minutes")?.toInt()
    val days = o.optInt("days")
    val aDay = o.optInt("a_day")
    val urgent = o.optInt("urgent")
}

internal class CardLeech(o: JSONObject) {
    val card = o.optLong("card")
    val note = o.optLong("note")
    val word = o.str("word")
    val forgotten = o.optInt("forgotten")
    val moreSentences = o.optInt("more_sentences")
}

internal class ReviewMedal(o: JSONObject) {
    val id = o.str("id")
    val title = o.str("title")
    val detail = o.str("detail")
    val day = o.optInt("day")
}

/** What the start page shows: `today::Summary` of `crates/review`. */
internal class ReviewSummary(o: JSONObject) {
    val day = o.optInt("day")
    val counts = DeckCounts.of(o.obj("counts"))
    val behind = o.yes("behind")
    val cards = o.optInt("cards")
    val minutes = o.num("minutes")?.toInt()
    val decks = o.parts("decks").map {
        DeckRow(
            it.optLong("id"), (it.opt("parent") as? Number)?.toLong(), it.str("name"), it.opt("lang") as? String, it.optInt("depth"), it.yes("inside"), it.yes("open"),
            it.yes("paused"), DeckCounts.of(it.obj("counts")), it.optInt("cards"),
        )
    }
    val done = o.optInt("done")
    val tookMs = o.optLong("took_ms")
    val streak = o.optInt("streak")
    val best = o.optInt("best")
    val remembered = o.num("remembered")
    /** The next card comes back at this moment, or in so many days. */
    val nextAt = (o.obj("next")?.opt("At") as? Number)?.toLong()
    val nextIn = (o.obj("next")?.opt("In") as? Number)?.toInt()
    val catchUp = o.obj("catch_up")?.let(::CatchUpOffer)
    val tomorrow = o.optInt("tomorrow")
    val tomorrowMinutes = o.num("tomorrow_minutes")?.toInt()
    val calendar = o.parts("calendar").map { CalendarDay(it.optInt("day"), it.optInt("count"), it.optInt("level")) }
    val end = o.optLong("end")
    val newLeft = o.optInt("new_left")
    var rules: JSONObject = o.obj("rules") ?: JSONObject()
    val four get() = rules.yes("four")
    val dates get() = rules.optBoolean("dates", true)
    val sound get() = rules.optBoolean("sound", true)
    val freshSentences get() = rules.optBoolean("fresh_sentences", true)
    val snapStrokes get() = rules.optBoolean("snap_strokes", true)
    val writingCountsAsKnown get() = rules.optBoolean("writing_counts_as_known", false)
    val plusKinds: List<String> get() {
        val arr = rules.optJSONArray("plus_kinds")
        if (arr == null || arr.length() == 0) return listOf("word")
        val out = buildList {
            for (i in 0 until arr.length()) {
                val s = arr.optString(i)
                if (s in listOf("word", "write", "sides", "gaps") && s !in this) add(s)
            }
        }
        return out.ifEmpty { listOf("word") }
    }
    fun plusDeck(langCode: String): Long? = (rules.optJSONObject("plus_decks")?.opt(langCode) as? Number)?.toLong()
    val mascot get() = rules.optBoolean("mascot", true)
    val medals get() = rules.optBoolean("medals", true)
    val confetti get() = rules.optBoolean("confetti", true)
    val catchingUp get() = (rules.opt("no_new_before") as? Number)?.toInt()?.let { it > day } == true
    /** Without what is inside closed decks. */
    val shown: List<DeckRow> = o.values("shown").mapNotNull { id -> decks.firstOrNull { it.id == (id as? Number)?.toLong() } }
}

internal class DayCard(val card: Long, val word: String, val reading: String, val meaning: String, val rating: Int)

internal class ReviewDay(o: JSONObject) {
    val day = o.optInt("day")
    val count = o.optInt("count")
    val coming = o.yes("coming")
    val tookMs = o.optLong("took_ms")
    val remembered = o.num("remembered")
    val cards = o.parts("cards").map { DayCard(it.optLong("card"), it.str("word"), it.str("reading"), it.str("meaning"), it.optInt("rating")) }
    val forgotten = o.values("forgotten").filterIsInstance<Number>().map { it.toLong() }
}

internal class CardSource(val book: String, val chapter: Int, val offset: Int, val sentence: String = "")
internal class PastAnswer(val at: Long, val rating: Int, val what: String, val span: String)

/** `about::About` of `crates/review`. */
internal class CardAbout(o: JSONObject) {
    val curve = o.values("curve").filterIsInstance<org.json.JSONArray>().map { it.optDouble(0).toFloat() to it.optDouble(1).toFloat() }
    val from = (o.opt("from") as? Number)?.toLong()
    val wanted = o.optDouble("wanted", 0.9).toFloat()
    val now = o.num("now")
    val lasts = o.opt("lasts") as? String
    val difficulty = o.num("difficulty")
    val reviews = o.optInt("reviews")
    val forgotten = o.optInt("forgotten")
    val history = o.parts("history").map { PastAnswer(it.optLong("at"), it.optInt("rating"), it.str("what"), it.str("span")) }
}

internal enum class ReviewPage(val title: String) { Today("Today"), Cards("Cards"), Statistics("Statistics") }

/** Flashcards. While it is off there is nothing of it: no file, no thread, no tab. The desktop's twin is src/desktop/review_tab.rs. */
internal class ReviewTab(private val context: Context, val model: OfflineLibraryModel, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("review", Context.MODE_PRIVATE)
    /** Changes are written in the order they were made. */
    private var writer: java.util.concurrent.ExecutorService? = null

    var enabled by mutableStateOf(prefs.getBoolean("enabled", false))
        private set
    /** The user was asked whether they want it, or found it. */
    var asked by mutableStateOf(enabled || prefs.getBoolean("asked", false))
        private set
    /** The setup wizard covers the screen. */
    var inSetup = false
    /** Answers by swiping. */
    var swipes by mutableStateOf(prefs.getBoolean("swipes", true))
        private set
    var volumeKeys by mutableStateOf(prefs.getBoolean("volume_keys", false))
        private set
    /** Card text scale during study (0.75..1.50). */
    var studyZoom by mutableFloatStateOf(prefs.getFloat("study_zoom", 1f).coerceIn(0.75f, 1.50f))
        private set
    /** The hint about swiping was seen. */
    var hinted by mutableStateOf(prefs.getBoolean("hinted", false))
        private set

    fun changeStudyZoom(zoom: Float) {
        val next = ((zoom * 20f).roundToInt() / 20f).coerceIn(0.75f, 1.50f)
        studyZoom = next
        prefs.edit { putFloat("study_zoom", next) }
    }

    var desk by mutableStateOf<ReviewDesk?>(null)
        private set
    private var opening = false
    var problem by mutableStateOf<String?>(null)
        private set
    var summary by mutableStateOf<ReviewSummary?>(null)
        private set
    var page by mutableStateOf(ReviewPage.Today)
    var day by mutableStateOf<ReviewDay?>(null)
    var round by mutableStateOf<ReviewRound?>(null)
        private set
    /** Active "Back to the sentence" state while peeking at a card's book source. */
    var sentenceReturn by mutableStateOf<ReviewSentenceReturn?>(null)
    val prepare = PrepareController(this, model, scope)
    /** Something to say once, and how it is undone. */
    var notice by mutableStateOf<Pair<String, (() -> Unit)?>?>(null)
    val maker = CardMaker(this, context, scope)
    val browse = ReviewBrowse(this, scope)
    val stats = ReviewStats(this, scope)
    val choose = ReviewChoose(this, scope)
    var catchUpOffer by mutableStateOf<CatchUpOffer?>(null)
        private set
    private var catchUpShown = false
    /** "Controller and keys" sheet open state. */
    var controlsOpen by mutableStateOf(false)
    /** Full-screen Card Typography editor `(script, optionalDeckId)`. */
    var typographyEditor by mutableStateOf<Pair<CardScriptKey, Long?>?>(null)
    /** Extra languages added via "Add language…" in Settings > Review > + in the popup. */
    val plusDeckLangs = mutableStateListOf<String>()

    private var reading: Job? = null
    private var again = false
    private var clock: Job? = null
    private var zone = ZoneId.systemDefault()

    /** Cards that wait, for the badge. */
    val waiting get() = summary?.counts?.all ?: 0

    fun swipe(on: Boolean) { swipes = on; prefs.edit { putBoolean("swipes", on) } }
    fun useVolumeKeys(on: Boolean) { volumeKeys = on; prefs.edit { putBoolean("volume_keys", on) } }
    fun gotHint() { hinted = true; prefs.edit { putBoolean("hinted", true) } }

    fun deckChain(deckId: Long?): List<Long> {
        if (deckId == null) return emptyList()
        val decks = summary?.decks ?: return listOf(deckId)
        val byId = decks.associateBy { it.id }
        val out = ArrayList<Long>()
        var cur: Long? = deckId
        while (cur != null && cur !in out && out.size < 32) {
            out += cur
            cur = byId[cur]?.parent
        }
        return out
    }

    fun wasAsked() { asked = true; prefs.edit { putBoolean("asked", true) } }

    fun enable(on: Boolean) {
        enabled = on
        wasAsked()
        prefs.edit { putBoolean("enabled", on) }
        offerFiles(on)
        ReviewReminder.set(context, reminderOf(context))
        reminder = reminderOf(context)
        if (on) return open()
        leave()
        maker.close()
        bringer.end()
        decks.close()
        browse.reset()
        stats.reset()
        choose.close()
        catchUpOffer = null
        catchUpShown = false
        sentenceReturn = null
        prepare.close()
        model.setReviewKnownWords(emptyMap())
        onceOpen = null
        memory = null
        clock?.cancel()
        reading?.cancel()
        val (old, ending) = desk to writer
        desk = null
        writer = null
        summary = null
        day = null
        page = ReviewPage.Today
        problem = null
        // Its threads end when everything is saved.
        ending?.execute { quietly { old?.flush() }; quietly { old?.close() } }
        ending?.shutdown()
    }

    /** Offers 夜读 for cards from AnkiDroid and in file apps, or stops offering it. */
    private fun offerFiles(on: Boolean) {
        context.packageManager.setComponentEnabledSetting(
            ComponentName(context.packageName, "${MainActivity::class.java.`package`!!.name}.OpenCards"),
            if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
    }

    private fun zones(): List<ReviewZone> {
        zone = ZoneId.systemDefault()
        return zones(zone)
    }

    /** Opens the cards in the background, if the user wants them. */
    fun open() {
        if (!enabled || desk != null || opening) return
        opening = true
        problem = null
        scope.launch {
            val since = System.nanoTime()
            val opened = withContext(Dispatchers.IO) {
                // "Force stop" takes the alarm away, and only a new Android tells the app about it.
                reminderOf(context)?.let { quietly { ReviewReminder.set(context, it) } }
                // Before anything else is copied to where an import works. Without it only pictures are missing.
                runCatching { ReviewDesk.open(context.filesDir.path, zones()).also { desk -> quietly { desk.goOn() } } }
            }
            if (timed) tookSince("opened", since)
            opening = false
            opened.onSuccess {
                if (!enabled) return@launch withContext(Dispatchers.IO) { it.close() }
                desk = it
                writer = Executors.newSingleThreadExecutor { r -> Thread(r, "review") }
                it.tend()
                refresh()
                watch()
                bringer.watch()
                syncKnownWords()
                updateFreshSentenceBooks()
                syncProgress()
                onceOpen?.let { f -> onceOpen = null; f(it) }
            }.onFailure { problem = said(it) }
        }
    }

    fun said(e: Throwable) = (e as? Exception)?.let(::bookError)?.ifBlank { null } ?: e.toString()

    /** Refreshes Review views, known words, and Progress after LAN/Dropbox sync or backup restore. */
    fun onSynced() {
        if (!enabled) return
        // Close any active in-memory study round so stale pre-sync cards/undo cannot overwrite synced rows.
        if (round != null) {
            leave()
        }
        if (desk == null) {
            open()
            return
        }
        refresh()
        syncKnownWords()
        syncProgress()
        when (page) {
            ReviewPage.Cards -> browse.refresh()
            ReviewPage.Statistics -> stats.refresh()
            ReviewPage.Today -> Unit
        }
    }

    /** Temporarily closes active Study & Desk handles before a full backup Replace swaps files on disk. */
    suspend fun closeForReplace() {
        leave()
        val oldDesk = desk
        val oldWriter = writer
        desk = null
        writer = null
        withContext(Dispatchers.IO) {
            oldWriter?.shutdown()
            oldWriter?.awaitTermination(5, java.util.concurrent.TimeUnit.SECONDS)
            runCatching { oldDesk?.flush(); oldDesk?.close() }
        }
    }

    /** Closes any open database and deletes all Review files on this device. */
    suspend fun deleteAllData() {
        val oldDesk = desk
        val oldWriter = writer
        enable(false)
        withContext(Dispatchers.IO) {
            oldWriter?.awaitTermination(5, java.util.concurrent.TimeUnit.SECONDS)
            if (oldWriter == null) {
                quietly { oldDesk?.flush() }
                quietly { oldDesk?.close() }
            }
            io.github.caocaochan.hanstat.readerbridge.reviewDeleteAll(context.filesDir.path)
        }
    }

    /** Reads the numbers again. */
    fun refresh() {
        val desk = desk ?: return
        if (reading?.isActive == true) { again = true; return }
        reading = scope.launch {
            do {
                again = false
                val since = System.nanoTime()
                val read = withContext(Dispatchers.IO) { runCatching { ReviewSummary(JSONObject(desk.startPage())) } }
                if (timed) tookSince("start page", since)
                if (this@ReviewTab.desk !== desk) return@launch
                read.onSuccess {
                    if (ruleWrites > 0) it.rules = rules ?: it.rules
                    summary = it
                    problem = null
                    if (it.catchUp != null && !catchUpShown && round == null) {
                        catchUpShown = true
                        catchUpOffer = it.catchUp
                    }
                    if (page == ReviewPage.Cards) browse.refresh()
                    if (page == ReviewPage.Statistics) stats.refresh()
                }.onFailure { problem = said(it) }
            } while (again)
        }
    }

    /** Now and then: a card may have come back, or a new day begun. */
    private fun watch() {
        clock?.cancel()
        clock = scope.launch {
            while (isActive) {
                delay(3_000)
                val s = summary ?: continue
                if (System.currentTimeMillis() >= minOf(s.nextAt ?: s.end, s.end)) {
                    refresh()
                    // Not again and again while the clock and the cards disagree.
                    delay(20_000)
                }
            }
        }
    }

    /** The app is in front again: hours may have passed, and countries. */
    fun wake() {
        if (!enabled) return
        val desk = desk ?: return open()
        if (ZoneId.systemDefault() != zone) desk.setZones(zones())
        refresh()
        if (round == null) desk.tend()
    }

    /** The app is out of sight: it may be gone at any time. */
    fun rest() {
        round?.player?.stop()
        val (desk, writer) = desk to writer
        writer?.execute { quietly { desk?.flush() } }
    }

    /** Says that a part of the plan is still to come. */
    fun later(what: String) { notice = "$what is not built yet" to null }

    /** Changes something off the UI thread, then shows it. */
    fun change(done: (() -> Unit)? = null, f: (ReviewDesk) -> Unit) {
        val (desk, writer) = (desk ?: return) to (writer ?: return)
        scope.launch {
            withContext(writer.asCoroutineDispatcher()) { runCatching { f(desk) } }
                .onSuccess { done?.invoke() }.onFailure { notice = said(it) to null }
            refresh()
        }
    }

    fun undoLast() { round?.takeIf { !it.done }?.undo() ?: undo() }

    fun undo() {
        val (desk, writer) = (desk ?: return) to (writer ?: return)
        scope.launch {
            withContext(writer.asCoroutineDispatcher()) { runCatching { desk.undo() } }
                .onSuccess { notice = (it?.let { label -> "Undone: ${label.lowercase()}" } ?: "Nothing to undo") to null }
                .onFailure { notice = said(it) to null }
            refresh()
            syncKnownWords()
            syncProgress()
            if (page == ReviewPage.Cards) browse.refresh()
            else if (page == ReviewPage.Statistics) stats.refresh()
        }
    }

    val rules get() = summary?.rules
    /** Counts up with every change of [rules], which is shown before it is written. */
    var ruleTurn by mutableIntStateOf(0)
        private set
    private var ruleWrites = 0

    fun rule(name: String, value: Any) {
        val rules = rules ?: return
        if (desk == null || writer == null) return
        rules.put(name, value)
        val text = rules.toString()
        ruleTurn++
        ruleWrites++
        change(if (name == "day_starts") ({ stats.reset() }) else null) {
            try { it.setRules(text) } finally { scope.launch { ruleWrites-- } }
        }
    }

    fun setPlusDeck(langCode: String, deckId: Long?, toast: String? = null) {
        val rules = rules ?: return
        if (desk == null || writer == null) return
        val map = rules.optJSONObject("plus_decks") ?: JSONObject().also { rules.put("plus_decks", it) }
        if (deckId == null) map.remove(langCode) else map.put(langCode, deckId)
        val text = rules.toString()
        ruleTurn++
        ruleWrites++
        change({ if (toast != null) notice = toast to null }) {
            try { it.setRules(text) } finally { scope.launch { ruleWrites-- } }
        }
    }

    fun addPlusDeck(langCode: String, name: String, langLabel: String) {
        val clean = name.trim()
        if (clean.isEmpty()) return
        change({ notice = "New $langLabel cards (+) will go to “$clean”" to null }) {
            it.addPlusDeck(clean, langCode)
        }
    }

    fun openDay(n: Int) {
        val desk = desk ?: return
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { ReviewDay(JSONObject(desk.day(n))) } }
                .onSuccess { day = it }.onFailure { notice = said(it) to null }
        }
    }

    // --------------------------------------------- importing, options

    val bringer = CardBringer(this, context, scope)
    val decks = DeckPages(this, scope)
    /** The Review tab should be in front. */
    var wanted by mutableStateOf(false)
    private var onceOpen: ((ReviewDesk) -> Unit)? = null

    /** Now, or as soon as the cards are open. */
    fun whenOpen(f: (ReviewDesk) -> Unit) {
        desk?.let { return f(it) }
        onceOpen = f
        open()
    }

    // --------------------------------------------------------- memory

    var memory by mutableStateOf<MemoryView?>(null)
        private set
    /** Fitting, or moving dates. */
    var fitting by mutableStateOf(false)
        private set
    private var remembering: Job? = null

    /** Adds up what each percentage costs: some tenths of a second with many cards. */
    fun readMemory() {
        val desk = desk ?: return
        remembering?.cancel()
        remembering = scope.launch {
            // After the last change is written.
            writer?.let { withContext(it.asCoroutineDispatcher()) {} }
            withContext(Dispatchers.IO) { runCatching { MemoryView(JSONObject(desk.memory())) } }.onSuccess { memory = it }
        }
    }

    private fun changeMemory(f: (ReviewDesk) -> Pair<String, (() -> Unit)?>) {
        val (desk, writer) = (desk ?: return) to (writer ?: return)
        if (fitting) return
        fitting = true
        scope.launch {
            withContext(writer.asCoroutineDispatcher()) { runCatching { f(desk) } }.onSuccess { notice = it }.onFailure { notice = said(it) to null }
            fitting = false
            refresh()
            readMemory()
        }
    }

    fun fit() = changeMemory { it.fitNow(); "Fitted to your answers" to null }
    fun moveDates() = changeMemory { "${it.reschedule()} moved" to ::undo }

    // ------------------------------------------------------- reminder

    /** Minutes after midnight. */
    var reminder by mutableStateOf(reminderOf(context))
        private set
    val lastReminder get() = prefs.getInt("reminder_last", 19 * 60)

    fun remind(at: Int?) {
        reminder = at
        prefs.edit {
            if (at == null) remove("reminder") else putInt("reminder", at).putInt("reminder_last", at)
        }
        ReviewReminder.set(context, at)
    }

    companion object {
        private var here: java.lang.ref.WeakReference<ReviewTab>? = null

        fun reminderOf(context: Context): Int? = context.getSharedPreferences("review", Context.MODE_PRIVATE)
            .let { if (it.getBoolean("enabled", false) && it.contains("reminder")) it.getInt("reminder", 0) else null }

        /** Cards that wait and the minutes for them, also when only the reminder runs. */
        fun waitingNow(context: Context): Pair<Int, Int?> {
            val open = here?.get()?.desk
            if (open != null) {
                val res = runCatching { ReviewSummary(JSONObject(open.startPage())) }.getOrNull()
                if (res != null) return res.counts.all to res.minutes
            }
            val desk = ReviewDesk.open(context.filesDir.path, zones(ZoneId.systemDefault()))
            return try {
                val s = ReviewSummary(JSONObject(desk.startPage()))
                s.counts.all to s.minutes
            } finally {
                desk.close()
            }
        }

        private fun zones(zone: ZoneId): List<ReviewZone> {
            val rules = zone.rules
            var at = Instant.parse("1990-01-01T00:00:00Z")
            val out = arrayListOf(ReviewZone(Long.MIN_VALUE, rules.getOffset(at).totalSeconds / 60))
            val end = Instant.now().plusSeconds(20L * 366 * 86_400)
            while (true) {
                val next = rules.nextTransition(at) ?: break
                at = next.instant
                if (at > end) break
                out += ReviewZone(at.toEpochMilli(), next.offsetAfter.totalSeconds / 60)
            }
            return out
        }
    }

    init { here = java.lang.ref.WeakReference(this) }

    fun voice(text: String, language: BookLanguage?): suspend () -> File? = { model.wordClip(text, language ?: BookLanguage.English) }

    /** What to play for a sound of a card. `null`: its file is missing, or it is a video. */
    fun clip(card: ShownCard, s: CardSound): (suspend () -> File?)? = when {
        s.video -> null
        // Chinese is read as the card is written.
        s.say != null -> voice(s.say, BookLanguage.entries.firstOrNull { it.tag == s.lang?.take(2)?.lowercase() } ?: card.language)
        s.file != null -> ({ File(s.file) })
        else -> null
    }

    // -------------------------------------------------------- studying

    fun study(what: ReviewWhat) {
        val desk = desk ?: return
        round?.close()
        round = ReviewRound(this, desk, what, scope, context)
    }

    fun leave() {
        val old = round ?: return
        round = null
        old.close()
        CardArt.clearPictures()
        refresh()
        syncKnownWords()
        syncProgress()
        desk?.tend()
    }

    fun finished() {
        refresh()
        syncKnownWords()
        syncProgress()
        desk?.tend()
    }

    /** Waits until [writer] has done what it was asked before. One that has ended refuses, and has nothing left to do. */
    private suspend fun settle(writer: java.util.concurrent.ExecutorService) {
        try {
            withContext(writer.asCoroutineDispatcher()) {}
        } catch (_: CancellationException) {
            currentCoroutineContext().ensureActive()
        }
    }

    /** Merges 夜读 known words into [OfflineLibraryModel]'s VocabMatcher without re-analyzing books. */
    fun syncKnownWords() {
        val d = desk ?: return
        if (!enabled) return
        val cfg = model.anki.config
        val w = writer
        scope.launch {
            // Drain any queued writes (e.g. `writing_counts_as_known`, deck options, edits)
            // before reading known words from SQLite.
            w?.let { settle(it) }
            val map = withContext(Dispatchers.IO) {
                runCatching {
                    d.flush()
                    val raw = d.knownWordsJson(cfg.matureByStability, cfg.matureStabilityDays.toDouble(), cfg.includeSuspended)
                    val root = JSONObject(raw)
                    buildMap {
                        val it = root.keys()
                        while (it.hasNext()) {
                            val lang = it.next()
                            val obj = root.optJSONObject(lang) ?: continue
                            put(
                                lang,
                                AnkiStatusWords(
                                    newWords = obj.texts("new"),
                                    learningWords = obj.texts("learning"),
                                    youngWords = obj.texts("young"),
                                    matureWords = obj.texts("mature"),
                                ),
                            )
                        }
                    }
                }.getOrDefault(emptyMap())
            }
            if (enabled) model.setReviewKnownWords(map)
        }
    }

    /** Pushes 夜读 cards & reviews into Progress with guid deduplication against Anki. */
    fun syncProgress() {
        val d = desk ?: return
        if (!enabled) return
        val cfg = model.anki.config
        val foldZh = model.vocabulary.matchScriptVariants
        val dir = model.history.dir.absolutePath
        val clock = model.history.clock().toString()
        val w = writer
        scope.launch {
            w?.let { settle(it) }
            val anyChanged = withContext(Dispatchers.IO) {
                quietly { d.flush() }
                quietly { model.history.drain() }
                var changed = false
                for (lang in ALL_VOCAB_LANGS) {
                    val ok = runCatching {
                        d.syncProgressBatch(
                            dir,
                            lang,
                            cfg.matureByStability,
                            cfg.matureStabilityDays.toDouble(),
                            cfg.includeSuspended,
                            foldZh,
                            clock,
                        )
                    }.getOrDefault(false)
                    if (ok) changed = true
                }
                changed
            }
            if (anyChanged && enabled) {
                model.history.invalidateGoals()
                model.notifyStatsChanged()
                model.lan.notifyLocalChange()
                model.dropbox.notifyLocalChange()
            }
        }
    }

    /** Updates `Order::Book` priorities from the currently read book & chapter. */
    fun updateBookOrder(book: ImportedBook, chapter: Int) {
        val d = desk ?: return
        if (!enabled) return
        scope.launch {
            withContext(Dispatchers.IO) {
                val matcher = model.currentMatcher() ?: return@withContext
                quietly {
                    book.open().use { reader ->
                        d.setBookOrderFromReader(reader, book.id, book.language.dictCode, chapter.coerceAtLeast(0).toUInt(), matcher)
                    }
                }
            }
        }
    }

    /** Registers already-read books with `Desk` so Study can show ≥95%-known Fresh sentences. */
    fun updateFreshSentenceBooks() {
        val d = desk ?: return
        if (!enabled) return
        val books = model.books
        val places = model.places
        scope.launch {
            withContext(Dispatchers.IO) {
                val matcher = model.currentMatcher() ?: return@withContext
                val arr = org.json.JSONArray()
                for (b in books) {
                    val file = File(b.directory, b.filename)
                    if (!file.isFile) continue
                    val place = places[b.id]
                    val curCh = place?.position?.spine?.toInt() ?: 0
                    val curOff = place?.position?.source?.toInt() ?: 0
                    if (!b.read && curCh == 0 && curOff == 0) continue
                    val readChs = org.json.JSONArray()
                    val count = if (b.read) b.chapterCount else curCh
                    for (i in 0 until count) readChs.put(i)
                    arr.put(
                        JSONObject()
                            .put("id", b.id)
                            .put("title", b.title)
                            .put("path", file.absolutePath)
                            .put("lang", b.language.dictCode)
                            .put("read_chapters", readChs)
                            .put("current_chapter", if (b.read) JSONObject.NULL else curCh)
                            .put("current_offset", curOff),
                    )
                }
                quietly { d.setFreshSentenceBooks(arr.toString(), matcher) }
            }
        }
    }

    /** Ten more, and on with them. */
    fun moreNew() {
        val day = summary?.day ?: return
        change({ study(ReviewWhat.All) }) { it.moreNew(day, 10u) }
    }

    fun deckName(id: Long) = summary?.decks?.firstOrNull { it.id == id }?.name.orEmpty()
    fun bookTitle(id: String) = model.books.firstOrNull { it.id == id }?.title ?: "Book"

    fun confirmCatchUp(way: String) {
        catchUpOffer = null
        change({ study(ReviewWhat.All) }) { it.catchUp(way) }
    }

    fun dismissCatchUp() {
        catchUpOffer = null
        change { it.catchUpNotNow() }
    }

    fun newCardsAgain() {
        change({ notice = "New cards are back for today" to null }) { it.catchUpNewAgain() }
    }

    /** Replaces the full rules JSON (e.g. after a controller rebind/reset). */
    fun replaceRulesJson(json: String) {
        val obj = runCatching { JSONObject(json) }.getOrNull() ?: return
        summary?.rules = obj
        ruleTurn++
        val (desk, writer) = (desk ?: return) to (writer ?: return)
        ruleWrites++
        scope.launch {
            withContext(writer.asCoroutineDispatcher()) { runCatching { desk.setRules(json) } }
            ruleWrites--
        }
    }
}

internal enum class RoundStep { Loading, Card, Done, Failed }

/** Everything around the card on the screen. */
internal class RoundView(o: JSONObject) {
    val step = when (o.str("step")) {
        "card" -> RoundStep.Card
        "done" -> RoundStep.Done
        "failed" -> RoundStep.Failed
        else -> RoundStep.Loading
    }
    val error = o.str("error")
    /** When the next card comes back after the end. */
    val later = (o.opt("later") as? Number)?.toLong()
    val left = DeckCounts.of(o.obj("left"))
    val part = o.num("part")?.toFloat() ?: 0f
    val leftMinutes = (o.opt("left_ms") as? Number)?.toLong()?.let { ((it + 59_999) / 60_000).coerceAtLeast(1).toInt() }
    val undo = o.opt("undo") as? String
    val practice = o.yes("practice")
    val problem = o.opt("problem") as? String
    val leech = o.obj("leech")?.let(::CardLeech)
    val newMedals = o.parts("new_medals").map(::ReviewMedal)
    private val tally = o.obj("tally")
    val cards = tally?.optInt("cards") ?: 0
    val remembered = tally?.optInt("remembered") ?: 0
    val known = tally?.optInt("known") ?: 0
    val tookMs = tally?.optLong("took_ms") ?: 0
    private val card = o.obj("card")
    val id = card?.optLong("id") ?: 0
    val note = card?.optLong("note") ?: 0
    val word = card?.str("word").orEmpty()
    val lang = card?.opt("lang") as? String
    /** Its note type, unless that is one of 夜读's own. */
    val kind = (card?.opt("kind") as? Number)?.toLong()
    val own = card?.opt("own") as? String
    val deck = card?.optLong("deck") ?: 0
    val flag = card?.optInt("flag") ?: 0
    val tags = card?.texts("tags").orEmpty()
    val source = card?.obj("source")?.let { CardSource(it.str("book"), it.optInt("chapter"), it.optInt("offset"), it.str("sentence")) }
    val fresh = card?.obj("fresh")?.let {
        FreshSentenceInfo(it.str("sentence"), it.str("book_id"), it.str("book_title"), it.optInt("chapter"), it.optInt("offset"))
    }
    /** When Again, Hard, Good and Easy bring it back. */
    val dates = card?.texts("dates").orEmpty()
}

/** Times in the log: `adb shell setprop log.tag.Review DEBUG`. */
private val timed = android.util.Log.isLoggable("Review", android.util.Log.DEBUG)
private fun tookSince(what: String, since: Long) { android.util.Log.d("Review", "$what: %.1f ms".format(Locale.ENGLISH, (System.nanoTime() - since) / 1e6)) }

/** One card after the other. */
internal class ReviewRound(
    private val tab: ReviewTab, private val desk: ReviewDesk, val what: ReviewWhat, private val scope: CoroutineScope, context: Context,
) {
    private val news = Channel<Unit>(Channel.CONFLATED)
    private var study: ReviewStudy? = null
    val player = CardPlayer(context, scope)

    var view by mutableStateOf(RoundView(JSONObject()))
        private set
    var card by mutableStateOf<ShownCard?>(null)
        private set
    var state by mutableStateOf(CardState())
        private set
    var turn by mutableStateOf(0uL)
        private set
    var about by mutableStateOf<CardAbout?>(null)
        private set
    var aboutOpen by mutableStateOf(false)
        private set
    var enlarged by mutableStateOf<ShownPicture?>(null)
    var writingOpen by mutableStateOf(false)
    var writingWordOverride by mutableStateOf<String?>(null)
    var writingHints by mutableIntStateOf(0)
    var finishSeed by mutableStateOf(0L)
        private set
    /** An answer was given and the next card is not here yet. */
    private var answering = false
    private var acts = 0
    /** `adb shell setprop log.tag.Review DEBUG` writes how long things take. */
    private var since = if (timed) System.nanoTime() else 0L
    private var doing = "first card"

    val done get() = view.step == RoundStep.Done
    val isDeck get() = what is ReviewWhat.Deck

    private val job = scope.launch {
        study = desk.study(what, object : ReviewNews {
            override fun changed() { news.trySend(Unit) }
        })
        news.trySend(Unit)
        for (x in news) read()
    }

    private class Read(val view: RoundView, val card: ShownCard?, val turn: ULong)

    private suspend fun read() {
        val (study, have) = (study ?: return) to turn
        val before = acts
        val now = withContext(Dispatchers.Default) {
            runCatching {
                val v = study.view(have)
                Read(RoundView(JSONObject(v.json)), v.card?.let(ShownCard::of), v.turn)
            }
        }.getOrElse {
            answering = false
            view = RoundView(JSONObject().put("step", "failed").put("error", it.message ?: it.toString()))
            return
        }
        val wasDone = done
        var again = false
        if (now.card != null) {
            if (timed && since != 0L) tookSince("read", since)
            card = now.card
            // A card that only looks another way now, after an edit, stays on its side.
            again = now.turn shr 16 == turn shr 16
            state = CardState().apply { answered = again && state.answered }
            turn = now.turn
            enlarged = null
            about = null
            if (!again) {
                writingOpen = now.card.writing != null
                writingWordOverride = null
                writingHints = 0
            } else if (!state.answered) {
                writingOpen = now.card.writing != null
                writingWordOverride = null
                writingHints = 0
            }
        }
        view = now.view
        // Not if it was answered while this was read.
        if (before == acts) answering = false
        if (now.card != null) {
            player.stop()
            if (aboutOpen) readAbout()
            if (!again) play(false)
        }
        ahead(study)
        if (done && !wasDone) {
            player.stop()
            card = null
            turn = 0uL
            aboutOpen = false
            writingOpen = false
            writingWordOverride = null
            writingHints = 0
            finishSeed = System.currentTimeMillis()
            tab.finished()
        }
    }

    /** Reads the pictures of the next cards. */
    private fun ahead(study: ReviewStudy) {
        scope.launch {
            withContext(Dispatchers.Default) { runCatching { study.ahead().map(ShownCard::of) }.getOrNull() }?.forEach { CardArt.ahead(it) }
        }
    }

    fun close() {
        player.stop()
        news.close()
        job.cancel()
        val old = study
        study = null
        scope.launch(Dispatchers.IO) { quietly { old?.close() } }
    }

    private fun time(what: String) { if (timed) { since = System.nanoTime(); doing = what } }
    /** A frame was drawn. */
    fun drawn() {
        if (!timed || since == 0L || doing == "next card" && answering) return
        tookSince(doing, since)
        since = 0
    }

    fun showAnswer() {
        if (state.answered || card == null || answering) return
        time("answer")
        if (card?.writing != null) {
            writingOpen = false
        }
        state.answered = true
        play(false)
    }

    /** 1 Again to 4 Easy. */
    fun answer(rating: Int) = act { if (state.answered) it.answer(rating.toUByte()) else answering = false }

    private fun act(f: (ReviewStudy) -> Unit) {
        val study = study ?: return
        if (answering || card == null) return
        answering = true
        time("next card")
        acts++
        f(study)
        news.trySend(Unit)
    }

    fun pause(untilTomorrow: Boolean) {
        act { if (untilTomorrow) it.pauseUntilTomorrow() else it.pause() }
        tab.notice = "Card paused${if (untilTomorrow) " until tomorrow" else ""}" to tab::undoLast
    }

    fun delete() {
        act { it.delete() }
        tab.notice = "Card deleted" to tab::undoLast
    }

    fun flag(n: Int) { study?.flag(n.toUByte()); news.trySend(Unit) }
    fun tag(tags: List<String>) { study?.tag(tags); news.trySend(Unit) }
    fun convertKind(own: String, label: String) {
        val s = study ?: return
        runCatching { s.convertKind(own) }
            .onSuccess {
                news.trySend(Unit)
                tab.notice = "Changed card type to $label" to tab::undoLast
            }
            .onFailure { tab.notice = tab.said(it) to null }
    }
    fun save() { study?.save() }
    fun edit() { if (card != null) tab.maker.edit(view.note) }

    /** Saves a changed card, if it is still the one on the screen. */
    fun save(of: ReviewEditor): Boolean {
        val here = study?.let(of::saveStudied) == true
        news.trySend(Unit)
        return here
    }
    fun goOn() { study?.goOnLater(); news.trySend(Unit) }

    fun leechSeen() { study?.leechSeen(); news.trySend(Unit) }
    fun pauseLeech() {
        study?.pauseLeech()
        news.trySend(Unit)
        tab.notice = "Card paused" to tab::undoLast
    }
    fun editLeech(note: Long) {
        leechSeen()
        tab.maker.edit(note)
    }

    fun showAnotherSentence() {
        if (study?.showAnotherSentence() == true) {
            news.trySend(Unit)
            tab.notice = "Will show another sentence when this card comes back" to null
        }
    }

    fun undo() {
        val label = study?.undo()
        news.trySend(Unit)
        if (label != null) tab.notice = "Undone: ${label.lowercase()}" to null
    }

    fun toggleAbout() {
        aboutOpen = !aboutOpen
        if (aboutOpen) readAbout()
    }

    fun toggleWriting() {
        if (card?.writing != null && !state.answered) return
        writingOpen = !writingOpen
        if (!writingOpen) writingWordOverride = null
    }

    fun practiceWritingLeech(word: String) {
        leechSeen()
        writingWordOverride = word.ifEmpty { null }
        writingOpen = true
    }

    private fun readAbout() {
        val (id, of) = view.id to turn
        scope.launch {
            val read = withContext(Dispatchers.IO) { runCatching { desk.about(id)?.let { CardAbout(JSONObject(it)) } }.getOrNull() }
            if (turn == of) about = read
        }
    }

    // ---------------------------------------------------------- sounds

    /** The sounds of this side. [asked]: the user wants to hear them. */
    fun play(asked: Boolean) {
        val card = card ?: return
        if (!asked && tab.summary?.sound == false) return
        val list = (if (state.answered) card.playAnswer else card.playQuestion).mapNotNull { card.sounds.getOrNull(it) }.mapNotNull { clip(card, it) }
        if (list.isNotEmpty()) return player.play(list) { if (asked) tab.notice = it to null }
        if (!asked) return
        // No recording: a voice reads the word, but doesn't give it away (standalone Writing cards are prompted by sound/reading).
        val word = card.writing?.word?.ifBlank { null } ?: card.tested.firstOrNull() ?: view.word.ifBlank { null }
        if ((state.answered || card.writing != null) && word != null) player.play(listOf(voice(word, card.language))) { tab.notice = it to null }
        else tab.notice = "This side has no sound" to null
    }

    fun play(n: Int, video: (File) -> Unit) {
        val card = card ?: return
        val sound = card.sounds.getOrNull(n) ?: return
        if (sound.video) {
            sound.file?.let { video(File(it)) } ?: run { tab.notice = "This video is missing" to null }
            return
        }
        val clip = clip(card, sound) ?: run { tab.notice = "This sound is missing" to null; return }
        player.play(listOf(clip)) { tab.notice = it to null }
    }

    private fun voice(text: String, language: BookLanguage?) = tab.voice(text, language)
    private fun clip(card: ShownCard, s: CardSound) = tab.clip(card, s)

    /** A note type changed: this card may look another way. */
    fun drawAgain() { study?.drawAgain(); news.trySend(Unit) }
}
