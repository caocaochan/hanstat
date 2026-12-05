package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException

@Composable
internal fun StudyListExport(book: LibraryBook, words: List<PreviewWord>) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pending by rememberSaveable { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var result by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        val text = pending
        pending = null
        if (uri != null && text != null) {
            saving = true
            scope.launch {
                try {
                    withContext(Dispatchers.IO) {
                        val output = context.contentResolver.openOutputStream(uri) ?: throw IOException("File unavailable")
                        output.bufferedWriter(Charsets.UTF_8).use { it.write(text) }
                    }
                    result = true
                } catch (_: IOException) {
                    result = false
                } catch (_: SecurityException) {
                    result = false
                } finally {
                    saving = false
                }
            }
        }
    }

    TextButton(enabled = pending == null && !saving && words.isNotEmpty(), onClick = {
        result = null
        pending = buildString {
            appendLine("# Sample words to study before ${book.title}, with their counts in the book")
            words.forEach { word ->
                val count = book.chapters.sumOf { chapter -> chapter.paragraphs.sumOf { it.countOccurrences(word.term) } }
                appendLine("${word.term}\t$count")
            }
        }
        try {
            save.launch("Yedu study list.txt")
        } catch (_: ActivityNotFoundException) {
            pending = null
            result = false
        }
    }) { Text("Save study list") }
    when (result) {
        true -> Text("Study list saved", color = p.tealText)
        false -> Text("Couldn’t save the study list. Try again.", color = p.red)
        null -> Unit
    }
}
