package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import androidx.core.content.edit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The first thing a start shows: a page of the last book, or a tab. What the user does not see at
 * once waits for it, so that an e-reader's few slow cores have only that to do.
 */
internal object FirstScreen {
    private val shown = CompletableDeferred<Unit>()

    fun shown() {
        shown.complete(Unit)
    }

    /** Returns at once for the rest of the process's life. A start that never tells is waited for once, and not for long. */
    suspend fun await() {
        withTimeoutOrNull(4_000) { shown.await() } ?: shown()
    }
}

/**
 * A start on Home, on an e-reader: the splash screen stays until Home is complete, because e-ink
 * shows every card that comes in later as one more slow redraw. Not for long, should something
 * need more time. On the main thread, but for [expected].
 */
internal object FirstHome {
    /** This start shows Home first, and nothing of it is on the screen yet. */
    @Volatile var expected = false
        private set
    private var began = false
    private var loads = 0
    private var libraryRead = false
    private var composed = false
    private var stillFrames = 0
    private var until = 0L
    private val shown = CompletableDeferred<Unit>()

    /** [setUp]: no first-run wizard. */
    fun begin(intent: Intent, restored: Bundle?, setUp: Boolean) {
        // Once: Home is ready when the app is opened again.
        if (!BuildConfig.EREADER_BUILD || began) return
        began = true
        expected = setUp && restored == null && intent.action == Intent.ACTION_MAIN && !LastBook.began
        until = SystemClock.uptimeMillis() + 4_000
    }

    /** Asked before each frame: whether the splash screen stays in place of it. */
    fun holds(): Boolean {
        if (!expected) return false
        // What was loaded last still has to be composed, and may bring in a card that loads something.
        stillFrames = if (libraryRead && composed && loads == 0) stillFrames + 1 else 0
        if (stillFrames < 3 && SystemClock.uptimeMillis() < until) return true
        expected = false
        shown.complete(Unit)
        StartSteps.mark("home whole")
        return false
    }

    fun libraryRead() {
        libraryRead = true
    }

    fun composed() {
        if (composed) return
        composed = true
        until = minOf(until, SystemClock.uptimeMillis() + 1_200)
    }

    /** Something Home shows. */
    suspend fun <T> loading(load: suspend () -> T): T {
        loads++
        try {
            return load()
        } finally {
            loads--
        }
    }

    /** Returns at once when this start is of another kind. */
    suspend fun await() {
        if (expected) shown.await()
    }
}

/**
 * *Open last book on start*: opens the book, reads its chapter and lays the page out beside the
 * main thread, which needs as long to make the first window. The reader then finds all of it
 * where it looks first: the session ([OfflineLibraryModel.cachedSession]), the chapter and the
 * layout. Whatever is not as expected here is simply made again there.
 */
@OptIn(ExperimentalCoroutinesApi::class)
internal object LastBook {
    private const val READING = "reading"

    private class Opened(val key: String, val session: NativeBookSession)

    private val opened = CompletableDeferred<Opened?>()
    private val read = CompletableDeferred<Unit>()
    private val taken = AtomicBoolean()
    @Volatile var began = false
        private set

    /** Whether a book is open, for a start that brings back what Android took from memory. */
    var reading = false

    /** [restored]: that start, else one from the launcher counts. Main thread. */
    fun begin(context: Context, intent: Intent, restored: Bundle?) {
        if (began || !BuildConfig.EREADER_BUILD) return
        val wanted = if (restored != null) restored.getBoolean(READING)
            else intent.action == Intent.ACTION_MAIN && EInkSettingsStore(context).load().openLastBookOnStart
        if (!wanted) return
        // Compose state of the whole app. Made on the other thread, it would be newer than what the
        // main thread is composing, which is an error there.
        ReaderTypefaces.version
        ReaderPresetStore.version
        began = true
        thread(name = "last-book") {
            try {
                prepare(context)
            } catch (_: Exception) {
                // The reader opens the book itself and says what is wrong with it.
            } finally {
                opened.complete(null)
                read.complete(Unit)
            }
            runBlocking { FirstScreen.await() }
            // Not the book that was opened.
            if (taken.compareAndSet(false, true)) opened.getCompleted()?.session?.reader?.destroy()
        }
    }

    private fun prepare(context: Context) {
        val hidden = context.getSharedPreferences("home_prefs", Context.MODE_PRIVATE).getStringSet("hidden_recent", null).orEmpty()
        val (book, place) = PrivateLibrary(context).lastOpened(hidden) ?: return
        val session = NativeBookSession(book.open(), book.sessionKey)
        StartSteps.mark("book")
        val at = session.resume(place.position)
        opened.complete(Opened(book.sessionKey, session))
        val chapter = FirstPage.read(context, book, session, at) ?: return
        read.complete(Unit)
        val vertical = context.getSharedPreferences("reader", Context.MODE_PRIVATE).getBoolean("default_vertical", false)
        FirstPage.layOut(context, book, chapter, ReaderDisplayStore(context, book.id).get(vertical).layout)
    }

    fun save(state: Bundle) {
        state.putBoolean(READING, reading)
    }

    /** The session opened here, if it is the one for [key]. It belongs to the caller then. */
    fun take(key: String, wait: Boolean): NativeBookSession? {
        if (!began || taken.get()) return null
        val ready = if (wait) runBlocking { opened.await() } else if (opened.isCompleted) opened.getCompleted() else null
        return ready?.takeIf { it.key == key && taken.compareAndSet(false, true) }?.session
    }

    /** Rather a moment more of the empty page than *Opening…* and then the book: e-ink shows each of them slowly. */
    suspend fun awaitChapter() {
        if (began) withTimeoutOrNull(1_500) { read.await() }
    }
}

/**
 * What the reader needs for the page it opens a book at, made while the reader itself is still being
 * composed. It finds both in the caches it asks anyway, and makes what is missing. Off the main thread.
 */
internal object FirstPage {
    /** The chapter; null when the reader converts the whole book to the other script first. */
    fun read(context: Context, book: ImportedBook, session: NativeBookSession, at: ReaderPosition): ReaderChapter? =
        if (ReaderScriptStore(context).shown(book.id) != session.scriptShown()) null
        else session.chapter(book.chapterTitle(at.chapter), at.chapter)

    fun layOut(context: Context, book: ImportedBook, chapter: ReaderChapter, layout: ReaderLayout) {
        // These depend on words only the reader has.
        if (layout.visualNovel || book.language == BookLanguage.Japanese && layout.furiganaMode == JapaneseFuriganaMode.UnknownOnly) return
        ReaderTypefaces.init(context)
        val size = PageSize.load(context) ?: return
        val _ = NativeReaderLayoutEngine.layout(
            book.language, chapter, chapter.source?.illustration, size.width, size.height, size.density, size.fontScale, layout,
        )
    }
}

/** The room the reader's page had when a book was last opened, to lay out the first page of the next start. */
internal data class PageSize(val width: Int, val height: Int, val density: Float, val fontScale: Float) {
    fun save(context: Context) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val now = "${screen(context)}:$width:$height:$density:$fontScale"
        if (prefs.getString(KEY, null) != now) prefs.edit { putString(KEY, now) }
    }

    companion object {
        private const val PREFS = "start"
        private const val KEY = "page_size"

        /** Another orientation, window or text size leaves another room. */
        private fun screen(context: Context): String = context.applicationContext.resources.configuration.run {
            "$screenWidthDp,$screenHeightDp,$densityDpi,$fontScale,${EInkSettingsStore(context).load().openReaderFullscreen}"
        }

        fun load(context: Context): PageSize? {
            val fields = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY, null)?.split(':') ?: return null
            if (fields.size != 5 || fields[0] != screen(context)) return null
            return PageSize(
                fields[1].toIntOrNull() ?: return null, fields[2].toIntOrNull() ?: return null,
                fields[3].toFloatOrNull() ?: return null, fields[4].toFloatOrNull() ?: return null,
            )
        }
    }
}
