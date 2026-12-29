package io.github.caocaochan.hanstat

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import io.github.caocaochan.hanstat.readerbridge.ComicEntry
import io.github.caocaochan.hanstat.readerbridge.ComicGoing
import io.github.caocaochan.hanstat.readerbridge.ComicList
import io.github.caocaochan.hanstat.readerbridge.coverPlain
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the user typed in a comic's details. */
internal data class ComicDetails(
    val title: String,
    val author: String,
    val series: String,
    val number: String,
    val language: String?,
    val rightToLeft: Boolean,
) {
    constructor(comic: ComicEntry) : this(comic.title, comic.author, comic.series, comic.number, comic.language, comic.rightToLeft)
}

/** The Comics tab: the shelf as it is shown, and what is done with its comics (docs/comics-plan.md §4.2). */
internal class ComicsTab(private val context: Context, private val store: ComicStore, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("comic_shelf", Context.MODE_PRIVATE)

    /** *Read on the web*. */
    val web = ComicWebTab(context, { store.shelf }, scope)

    /** Bilibili Manga in 夜读's own screens. */
    val bili by lazy { BiliTab(context, web, scope) }

    /** `null` until it was read once. */
    var list by mutableStateOf<ComicList?>(null)
        private set
    var find by mutableStateOf("")
        private set
    var language by mutableStateOf<String?>(null)
        private set
    var sort by mutableStateOf(prefs.getString("sort", null) ?: "recent")
        private set
    /** The Comics tab, which is experimental and off until the user turns it on. */
    var enabled by mutableStateOf(prefs.getBoolean("enabled", false))
        private set

    /** Also offers 夜读 for comics in other apps, or stops offering it. */
    fun enable(on: Boolean) {
        enabled = on
        prefs.edit { putBoolean("enabled", on) }
        context.packageManager.setComponentEnabledSetting(
            ComponentName(context.packageName, "${MainActivity::class.java.`package`!!.name}.OpenComic"),
            if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
    }

    var keepCopies by mutableStateOf(prefs.getBoolean("keep_copies", false))
        private set

    /** Counts up when covers were made: files that were not there are looked for again. */
    var covers by mutableIntStateOf(0)
        private set

    /** What is being done with the comic in the details. */
    var busy by mutableStateOf<String?>(null)
        private set
    var error by mutableStateOf<String?>(null)

    /** What was done, to say once. */
    var notice by mutableStateOf<String?>(null)

    /** What was changed about a comic, to say once. */
    var edited by mutableStateOf<Edited?>(null)

    /** The comic whose cover is chosen. */
    var coverEditor by mutableStateOf<ComicCoverEditor?>(null)

    fun editCover(comic: ComicEntry) {
        coverEditor = ComicCoverEditor(context, comic, this, store, scope)
    }

    /** A picked file, or folder, that is another comic. */
    var other by mutableStateOf<Uri?>(null)

    /** The comic whose file is gone. */
    var missing by mutableStateOf<String?>(null)

    private var reading: Job? = null
    private var making: Job? = null

    /** Files of covers that could not be made: not tried again until the app starts anew or a sync brought pictures. */
    private val without = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    @Volatile private var toMake: List<ComicEntry>? = null

    fun reload() {
        reading?.cancel()
        reading = scope.launch {
            runCatching { withContext(Dispatchers.IO) { store.view(find, language, sort) } }
                .onSuccess {
                    list = it
                    if (language !in it.languages) language = null
                    makeCovers(it.comics)
                }
                .onFailure { if (it is Exception) error = bookError(it) }
        }
    }

    /** What Home offers to go on with. */
    var home by mutableStateOf(emptyList<ComicGoing>())
        private set

    fun reloadHome() {
        scope.launch {
            // The Comics tab says what is wrong with the list.
            home = if (!enabled) emptyList()
            else withContext(Dispatchers.IO) { runCatching { store.shelf.going(8u) }.getOrDefault(emptyList()) }
        }
    }

    /** A sync brought something. */
    fun synced() {
        without.clear()
        reload()
        reloadHome()
        web.reload()
        if (bili.noted) bili.reload()
    }

    fun find(text: String) {
        find = text
        reload()
    }

    fun filter(tag: String?) {
        language = tag
        reload()
    }

    fun sortBy(tag: String) {
        sort = tag
        prefs.edit { putString("sort", tag) }
        reload()
    }

    fun keepCopies(keep: Boolean) {
        keepCopies = keep
        prefs.edit { putBoolean("keep_copies", keep) }
    }

    fun comic(id: String?): ComicEntry? = list?.comics?.firstOrNull { it.id == id }

    /** Covers the cache lost or a backup came without. */
    private fun makeCovers(comics: List<ComicEntry>) {
        toMake = comics
        if (making?.isActive == true) return
        making = scope.launch(Dispatchers.IO) {
            // The list may change meanwhile, as when another cover is chosen.
            while (true) {
                val now = toMake ?: break
                toMake = null
                for (comic in now) {
                    if (toMake != null) break
                    if (comic.cover in without || File(comic.cover).isFile) continue
                    if (store.makeCover(comic)) withContext(Dispatchers.Main) { covers++ } else without += comic.cover
                }
            }
        }
    }

    private fun change(comics: List<ComicEntry>, work: (ComicEntry) -> Unit) {
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { comics.forEach(work) } }
                .onFailure { notice = bookError(it as? Exception ?: Exception(it)) }
            reload()
        }
    }

    fun finish(comics: List<ComicEntry>, finished: Boolean) = change(comics) {
        if (finished) store.setFinished(it.id) else store.setUnread(it.id)
    }

    fun remove(comics: List<ComicEntry>) {
        change(comics, store::remove)
        notice = if (comics.size == 1) "Removed the comic" else "Removed ${comics.size} comics"
    }

    /** Leaves nothing of the last comic's details. */
    fun openDetails(missing: String? = null) {
        this.missing = missing
        other = null
        error = null
    }

    fun save(comic: ComicEntry, details: ComicDetails, saved: () -> Unit) {
        val before = ComicDetails(comic)
        if (details == before) return saved()
        work("Saving…", {
            edited = Edited("Comic updated") { change(listOf(comic)) { write(it, before) } }
            saved()
        }) { write(comic, details) }
    }

    private fun write(comic: ComicEntry, details: ComicDetails) {
        store.setDetails(comic.id, details)
        store.setLooks(comic.id, details.author)
    }

    /** [mark] is the choice as JSON. The author stays as it is now. */
    fun setCover(comic: ComicEntry, mark: String) {
        fun set(to: String) = change(listOf(comic)) { store.setLooks(it.id, store.get(it.id)?.author ?: it.author, to) }
        set(mark)
        edited = Edited("Cover changed") { set(comic.chosen ?: coverPlain(false)) }
    }

    private fun work(what: String, done: () -> Unit = {}, work: () -> Unit) {
        if (busy != null) return
        busy = what
        error = null
        scope.launch {
            val result = withContext(Dispatchers.IO) { runCatching(work) }
            busy = null
            reload()
            result.onSuccess { done() }.onFailure { error = bookError(it as? Exception ?: Exception(it)) }
        }
    }

    fun keepCopy(comic: ComicEntry) = work("Copying…", { notice = "夜读 keeps its own copy now" }) { store.keepCopy(comic) }

    fun addText(comic: ComicEntry, text: Uri) {
        var pages = 0
        work("Adding the text…", { notice = "Text added for $pages ${if (pages == 1) "page" else "pages"}" }) {
            pages = store.addText(comic, text)
        }
    }

    /** `force` when the user wants the file although it is another comic. */
    fun findAgain(comic: ComicEntry, at: Uri, force: Boolean = false) {
        var same = false
        work("Looking at the file…", {
            other = at.takeUnless { same }
            if (same) {
                missing = null
                covers++
                notice = "Found. Your place is kept."
            }
        }) { same = store.findAgain(comic, at, force) }
    }
}
