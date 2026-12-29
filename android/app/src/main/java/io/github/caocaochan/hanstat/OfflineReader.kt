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
    onSave: (SourcePosition, Int, Long, Boolean) -> Unit,
    read: @Composable (
        NativeBookSession, ReaderPosition, (ReaderPosition) -> Unit, (SourcePosition, Int, Boolean) -> Unit,
        ReaderDisplay, (ReaderDisplay) -> Unit,
    ) -> Unit,
) {
    val context = LocalContext.current.applicationContext
    val display = remember(context, book.id) { ReaderDisplayStore(context, book.id) }
    var attempt by remember(book) { mutableIntStateOf(0) }
    var opened by remember(book, attempt) {
        val warm = cachedSession(book)?.let { session ->
            OpenedBook(session, session.resume(place?.position), System.currentTimeMillis(), display.get(defaultVertical))
        }
        mutableStateOf(warm)
    }
    var error by remember(book, attempt) { mutableStateOf<String?>(null) }
    LaunchedEffect(book, attempt) {
        if (opened != null) return@LaunchedEffect
        try {
            opened = withContext(Dispatchers.IO) {
                val session = openSession(book)
                OpenedBook(session, session.resume(place?.position), System.currentTimeMillis(), display.get(defaultVertical))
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
            onSave(anchor, progress, current.openedAt, immediate)
        }, activeDisplay, display::save)
    } else {
        Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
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
