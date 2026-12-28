package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

@Composable
internal fun PreviewBookPicker(
    title: String,
    books: List<LibraryBook>,
    onClose: () -> Unit,
    row: @Composable (LibraryBook) -> Unit,
) {
    val p = LocalYedu.current
    var query by rememberSaveable { mutableStateOf("") }
    val results = remember(books, query) {
        books.filter { it.title.contains(query, true) || it.subtitle.contains(query, true) }
    }
    AlertDialog(
        title = { Text(title) },
        onDismissRequest = onClose,
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                AnalysisSearch("Search books", query) { query = it }
                if (results.isEmpty()) Text("No matching books", color = p.muted)
                PagedLazyColumn(
                    modifier = Modifier.fillMaxWidth().heightIn(max = 300.dp).weight(1f, fill = false),
                ) {
                    items(results, key = { it.id }) { row(it) }
                }
            }
        },
        confirmButton = { TextButton(onClick = onClose) { Text("Done") } },
    )
}
