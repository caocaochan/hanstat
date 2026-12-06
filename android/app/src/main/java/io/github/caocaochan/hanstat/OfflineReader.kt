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
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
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
    onBack: () -> Unit,
    onSave: (SourcePosition, Int, Long) -> Unit,
    read: @Composable (
        NativeBookSession, ReaderPosition, (ReaderPosition) -> Unit, (SourcePosition, Int) -> Unit,
        ReaderDisplay, (ReaderDisplay) -> Unit,
    ) -> Unit,
) {
    val context = LocalContext.current.applicationContext
    val display = remember(context, book.id) { ReaderDisplayStore(context, book.id) }
    var attempt by remember(book) { mutableIntStateOf(0) }
    var opened by remember(book, attempt) { mutableStateOf<OpenedBook?>(null) }
    var error by remember(book, attempt) { mutableStateOf<String?>(null) }
    LaunchedEffect(book, attempt) {
        var native: ReaderBook? = null
        try {
            opened = withContext(Dispatchers.IO) {
                val reader = book.open()
                native = reader
                val session = NativeBookSession(reader)
                OpenedBook(session, session.resume(place?.position), System.currentTimeMillis(), display.get(defaultVertical))
            }
            awaitCancellation()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            error = bookError(failure)
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { native?.destroy() }
        }
    }

    val current = opened
    if (current != null) {
        var position by remember(current) { mutableStateOf(current.start) }
        read(current.session, position, { position = it }, { anchor, progress ->
            onSave(anchor, progress, current.openedAt)
        }, current.display, display::save)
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
