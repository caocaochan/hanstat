package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private data class OpenedBook(
    val session: NativeBookSession,
    val start: ReaderPosition,
    val openedAt: Long,
    val display: ReaderDisplay,
)

@Composable
internal fun OfflineReader(
    book: ImportedBook,
    place: ImportedPlace?,
    defaultVertical: Boolean,
    displayVersion: Int = 0,
    cachedSession: (ImportedBook) -> NativeBookSession?,
    openSession: (ImportedBook) -> NativeBookSession,
    onBack: () -> Unit,
    onSave: (SourcePosition, Int, Long, Boolean, LanPassage?) -> Unit,
    onRelocated: (ImportedPlace, NativeBookSession.RelocatedPlace) -> Unit = { _, _ -> },
    read: @Composable (
        NativeBookSession, ReaderPosition, (ReaderPosition) -> Unit, (SourcePosition, Int, Boolean) -> Unit,
        ReaderDisplay, (ReaderDisplay) -> Unit,
    ) -> Unit,
) {
    val context = LocalContext.current.applicationContext
    val display = remember(context, book.id) { ReaderDisplayStore(context, book.id) }
    var attempt by remember(book) { mutableIntStateOf(0) }
    var pendingRelocationNotice by remember(book, attempt) {
        mutableStateOf<Pair<ImportedPlace, NativeBookSession.RelocatedPlace>?>(null)
    }
    var opened by remember(book, attempt) {
        val warm = cachedSession(book)?.let { session ->
            val (start, relocated) = session.resumePlace(book, place)
            if (relocated != null && place != null) {
                pendingRelocationNotice = place to relocated
            }
            OpenedBook(session, start, System.currentTimeMillis(), display.get(defaultVertical))
        }
        mutableStateOf(warm)
    }
    var error by remember(book, attempt) { mutableStateOf<String?>(null) }
    LaunchedEffect(pendingRelocationNotice) {
        val notice = pendingRelocationNotice ?: return@LaunchedEffect
        pendingRelocationNotice = null
        onRelocated(notice.first, notice.second)
    }
    LaunchedEffect(book, attempt) {
        if (opened != null) return@LaunchedEffect
        try {
            var relocatedResult: NativeBookSession.RelocatedPlace? = null
            opened = withContext(Dispatchers.IO) {
                val session = openSession(book)
                val (start, relocated) = session.resumePlace(book, place)
                relocatedResult = relocated
                val open = OpenedBook(session, start, System.currentTimeMillis(), display.get(defaultVertical))
                if (BuildConfig.EREADER_BUILD) {
                    // The reader tells what is wrong with a chapter it cannot read.
                    val chapter = runCatching { FirstPage.read(context, book, session, open.start) }.getOrNull()
                    if (chapter != null) this@LaunchedEffect.launch(Dispatchers.Default) {
                        val _ = runCatching { FirstPage.layOut(context, book, chapter, open.display.layout) }
                    }
                }
                open
            }
            val reloc = relocatedResult
            if (reloc != null && place != null) {
                onRelocated(place, reloc)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            error = bookError(failure)
        }
    }

    val current = opened
    if (current != null) {
        var position by remember(current) { mutableStateOf(current.start) }
        val presetVersion = ReaderPresetStore.version
        val activeDisplay = remember(display, current, defaultVertical, displayVersion, presetVersion) {
            display.get(defaultVertical)
        }
        read(current.session, position, { position = it }, { anchor, progress, immediate ->
            val passage = current.session.capturePassage(book, anchor)
            onSave(anchor, progress, System.currentTimeMillis(), immediate, passage)
        }, activeDisplay, display::save)
    } else {
        // Most books are open before e-ink has shown that they are being opened.
        var slow by remember(book, attempt) { mutableStateOf(!BuildConfig.EREADER_BUILD) }
        LaunchedEffect(book, attempt) {
            delay(600)
            slow = true
        }
        if (slow || error != null) Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
            val failure = error
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (failure == null) {
                    CircularProgressIndicator()
                    Text("Opening ${book.title}…")
                } else {
                    Text(failure)
                    TextButton(onClick = { attempt++ }) { Text("Retry") }
                }
                TextButton(onClick = onBack) { Text("Back to library") }
            }
        }
    }
}
