package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.unit.dp

@Composable
private fun PreviewPanel(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(22.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
        content = { content() },
    )
}

@Composable
internal fun SettingsPreview(
    appearance: Appearance, onAppearance: (Appearance) -> Unit, onSync: () -> Unit, onUpdates: () -> Unit,
) {
    PreviewPanel {
        SectionHeading("Appearance")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Appearance.entries.forEach { mode -> FilterChip(appearance == mode, { onAppearance(mode) }, { Text(mode.title) }) }
        }
        HorizontalDivider()
        ActionRow("Sync with desktop", "Books, settings and reading positions", Glyph.Sync, onSync)
        ActionRow("About & updates", "Check for a new version of 夜读", Glyph.Info, onUpdates)
    }
}

@Composable
internal fun ActivityPreview() {
    val p = LocalYedu.current
    PreviewPanel {
        SectionHeading("This week")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Metric("2 h 8 min", "Time reading", Modifier.weight(1f))
            Metric("15,808", "Characters", Modifier.weight(1f))
        }
        val minutes = listOf(14, 21, 28, 17, 30, 18, 0)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            minutes.forEachIndexed { index, value ->
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.fillMaxWidth().height(116.dp), contentAlignment = Alignment.BottomCenter) {
                        Box(Modifier.height((value * 3 + 4).dp).fillMaxWidth().background(if (index == 5) p.teal else p.accent.copy(alpha = 0.45f), RoundedCornerShape(6.dp)))
                    }
                    Text(listOf("M", "T", "W", "T", "F", "S", "S")[index], color = p.muted, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
        Text("Reading goal · 25 minutes a day", color = p.muted)
    }
}

@Composable
internal fun VocabularyPreview() {
    val p = LocalYedu.current
    var query by rememberSaveable { mutableStateOf("") }
    val words = listOf("渡口" to "ferry crossing", "灯笼" to "paper lantern", "石阶" to "stone steps", "竹篙" to "bamboo pole")
    val filtered = words.filter { (word, gloss) -> word.contains(query) || gloss.contains(query, true) }
    PreviewPanel {
        SectionHeading("Known words")
        OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true, placeholder = { Text("Search vocabulary") }, leadingIcon = { Symbol(Glyph.Search, p.muted) })
        filtered.forEach { (word, gloss) ->
            Column(Modifier.fillMaxWidth().background(p.mantle, RoundedCornerShape(12.dp)).padding(14.dp)) {
                Text(word, style = MaterialTheme.typography.titleMedium)
                Text(gloss, color = p.muted)
            }
        }
        if (filtered.isEmpty()) Text("No matching words", color = p.muted)
    }
}

private enum class SyncStep { Scan, Review, Done }

@Composable
internal fun SyncPreview(books: List<LibraryBook>) {
    val p = LocalYedu.current
    var step by rememberSaveable { mutableStateOf(SyncStep.Scan) }
    var settings by rememberSaveable { mutableStateOf(true) }
    val selectedIds = listSaver<List<String>, String>(save = { it }, restore = { it })
    var selected by rememberSaveable(stateSaver = selectedIds) { mutableStateOf(books.map { it.id }) }
    PreviewPanel {
        when (step) {
            SyncStep.Scan -> {
                Text("Open Sync with Android on your desktop and point this phone at its QR code.", color = p.muted)
                Box(
                    Modifier.widthIn(max = 400.dp).fillMaxWidth().aspectRatio(1.13f).background(p.crust, RoundedCornerShape(22.dp)),
                    contentAlignment = Alignment.Center,
                ) {
                    Canvas(Modifier.fillMaxSize(0.62f)) {
                        val inset = 6.dp.toPx()
                        val extent = 26.dp.toPx()
                        val corners = listOf(Triple(inset, inset, true), Triple(size.width - inset, inset, false),
                            Triple(inset, size.height - inset, true), Triple(size.width - inset, size.height - inset, false))
                        corners.forEach { (x, y, left) ->
                            val top = y == inset
                            val start = Offset(x, y)
                            drawLine(p.accent, start, Offset(x + if (left) extent else -extent, y), 3.dp.toPx(), StrokeCap.Round)
                            drawLine(p.accent, start, Offset(x, y + if (top) extent else -extent), 3.dp.toPx(), StrokeCap.Round)
                        }
                    }
                    Text("Camera preview", color = p.muted, style = MaterialTheme.typography.bodySmall)
                }
                Button(onClick = { step = SyncStep.Review }) { Text("Use sample desktop") }
            }
            SyncStep.Review -> {
                SectionHeading("Review changes")
                Text("From Yedu Desktop", color = p.muted)
                books.forEach { book ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(book.id in selected, { include ->
                            selected = if (include) selected + book.id else selected - book.id
                        })
                        Text(book.title)
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(settings, { settings = it })
                    Text("Reader settings")
                }
                Button(onClick = { step = SyncStep.Done }, enabled = selected.isNotEmpty() || settings) { Text("Sync selected") }
                TextButton(onClick = { step = SyncStep.Scan }) { Text("Cancel") }
            }
            SyncStep.Done -> {
                Symbol(Glyph.Check, p.teal, 35)
                SectionHeading("Sync complete")
                Text("${selected.size} ${if (selected.size == 1) "book" else "books"}${if (settings) " and reader settings" else ""} in this preview.", color = p.muted)
                Button(onClick = { step = SyncStep.Scan }) { Text("Sync another device") }
            }
        }
    }
}
