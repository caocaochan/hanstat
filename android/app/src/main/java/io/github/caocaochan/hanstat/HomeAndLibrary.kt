package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun HomeScreen(
    library: LibraryReader,
    position: ReaderPosition?,
    readingGoal: Int,
    todayStats: TodayReadingSummary,
    onContinue: (LibraryBook) -> Unit,
    onBook: (LibraryBook) -> Unit,
    onLibrary: () -> Unit,
    onActivity: () -> Unit,
    onImport: () -> Unit,
) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 740.dp
        val current = library.continuingBook
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 22.dp, end = 22.dp, top = 13.dp, bottom = 22.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            if (current != null) {
                item {
                    if (wide) {
                        Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                            ContinueCard(current, position, { onContinue(current) }, Modifier.weight(1.35f))
                            TodayCard(readingGoal, todayStats, onActivity, Modifier.weight(1f))
                        }
                    } else ContinueCard(current, position, { onContinue(current) })
                }
            } else {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        SectionHeading("Start reading")
                        Text("Add an EPUB or TXT to your library.", color = LocalYedu.current.muted)
                        Button(onImport) { Text("Add a book") }
                    }
                }
            }
            if (!wide && current != null) item { TodayCard(readingGoal, todayStats, onActivity) }
            if (library.books.isNotEmpty()) item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeading("Recent books", "Library", onLibrary)
                    Row(horizontalArrangement = Arrangement.spacedBy(13.dp)) {
                        library.books.take(3).forEach { book ->
                            Column(
                                Modifier.weight(1f).clip(RoundedCornerShape(8.dp)).clickable { onBook(book) },
                                verticalArrangement = Arrangement.spacedBy(5.dp),
                            ) {
                                Cover(book, Modifier.fillMaxWidth())
                                Text(book.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text("${book.progress}% read", color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ContinueCard(book: LibraryBook, position: ReaderPosition?, onContinue: () -> Unit, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(22.dp)
    Column(
        modifier.fillMaxWidth().clip(shape)
            .background(Brush.linearGradient(listOf(p.accent.copy(alpha = 0.14f), p.mantle)))
            .border(1.dp, p.accent.copy(alpha = 0.19f), shape)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Cover(book, Modifier.width(93.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(book.language.label, color = p.accentText, style = MaterialTheme.typography.labelMedium)
                Text(book.title, fontFamily = FontFamily.Serif, fontSize = 34.sp, lineHeight = 42.sp)
                book.chapters.getOrNull(position?.chapter ?: 0)?.let { chapter ->
                    Text(chapter.title, color = p.text, style = MaterialTheme.typography.bodyMedium)
                }
                if (book.duration.isNotBlank()) Text(book.duration, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ProgressLine(book.progress / 100f, p.accent, Modifier.weight(1f))
            Text("${book.progress}%", color = p.accentText, style = MaterialTheme.typography.labelMedium)
        }
        Button(
            onContinue,
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(12.dp),
            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp),
            colors = ButtonDefaults.buttonColors(containerColor = p.accentText, contentColor = p.onAccent),
        ) {
            Symbol(Glyph.Open, p.onAccent, 19)
            Spacer(Modifier.width(8.dp))
            Text("Continue reading")
        }
    }
}

@Composable
private fun TodayCard(goal: Int, stats: TodayReadingSummary, onActivity: () -> Unit, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(18.dp)
    val timeLabel = when {
        stats.secondsToday in 1..59 -> "${stats.secondsToday} s"
        else -> "${stats.minutesToday} min"
    }
    val charsLabel = java.text.NumberFormat.getIntegerInstance().format(stats.charsToday)
    val streakLabel = if (stats.streakDays == 1) "1 day" else "${stats.streakDays} days"
    val progress = if (goal > 0) (stats.secondsToday.toFloat() / (goal * 60f)).coerceIn(0f, 1f) else 0f
    Column(modifier.fillMaxWidth().clip(shape).background(p.mantle).border(1.dp, p.border.copy(alpha = 0.65f), shape).padding(horizontal = 16.dp, vertical = 10.dp)) {
        SectionHeading("Today", "Activity", onActivity)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Metric(timeLabel, "of $goal min goal", Modifier.weight(1f))
            Metric(charsLabel, "characters", Modifier.weight(1f))
            Metric(streakLabel, "streak", Modifier.weight(1f), p.tealText)
        }
        Spacer(Modifier.height(13.dp))
        ProgressLine(progress, p.teal, Modifier.fillMaxWidth())
        Spacer(Modifier.height(7.dp))
    }
}

@Composable
internal fun LibraryScreen(
    library: LibraryReader,
    sort: ShelfSort,
    columns: Set<ShelfColumn>,
    series: Map<String, String>,
    onSort: (ShelfSort) -> Unit,
    onBook: (LibraryBook) -> Unit,
) {
    val p = LocalYedu.current
    var query by rememberSaveable { mutableStateOf("") }
    var language by rememberSaveable { mutableStateOf<BookLanguage?>(null) }
    val filter = remember(library, sort, query, language, series) { ShelfFilter(library.books, sort, query, language, series) }
    val matches by produceState<Pair<ShelfFilter, List<LibraryBook>>?>(null, filter) {
        value = filter to withContext(Dispatchers.Default) { filter.apply() }
    }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp, 12.dp, 22.dp, 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    query, { query = it }, Modifier.fillMaxWidth(),
                    placeholder = { Text("Search books") }, singleLine = true,
                    leadingIcon = { Symbol(Glyph.Search, p.muted, 18) },
                    trailingIcon = if (query.isNotEmpty()) {
                        { GlyphButton(Glyph.Close, "Clear search") { query = "" } }
                    } else null,
                    shape = RoundedCornerShape(14.dp),
                )
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(language == null, { language = null }, { Text("All books") })
                    BookLanguage.entries.forEach { option ->
                        FilterChip(language == option, { language = option }, { Text(option.label) })
                    }
                }
                YeduDropdown(
                    label = "Sort by",
                    options = ShelfSort.entries.map { it.label },
                    selected = sort.label,
                    onSelect = { label -> onSort(ShelfSort.entries.first { it.label == label }) },
                )
            }
        }
        val visible = matches?.takeIf { it.first == filter }?.second
        if (visible == null) item { Text("Loading books…", color = p.muted) }
        else if (visible.isEmpty()) item { Text("No matching books", color = p.muted) }
        items(visible.orEmpty(), key = { it.id }) { book ->
            val shape = RoundedCornerShape(14.dp)
            Row(
                Modifier.fillMaxWidth().clip(shape).background(p.mantle).clickable { onBook(book) }.padding(12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Cover(book, Modifier.width(53.dp))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(book.title, style = MaterialTheme.typography.titleMedium)
                    if (book.subtitle.isNotBlank()) Text(book.subtitle, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    val details = columns.mapNotNull { column ->
                        when (column) {
                            ShelfColumn.Language -> book.language.label
                            ShelfColumn.Format -> book.format
                            ShelfColumn.Progress -> "${book.progress}% read"
                            ShelfColumn.Coverage -> if (book.imported == null) "${book.coverage} coverage" else null
                            ShelfColumn.Series -> series[book.id]
                        }
                    }.joinToString(" · ")
                    if (details.isNotEmpty()) Text(details, color = p.accentText, style = MaterialTheme.typography.labelMedium)
                }
                Symbol(Glyph.Next, p.muted, 19)
            }
        }
    }
}

private data class ShelfFilter(
    val books: List<LibraryBook>,
    val sort: ShelfSort,
    val query: String,
    val language: BookLanguage?,
    val series: Map<String, String>,
) {
    fun apply(): List<LibraryBook> {
        val filtered = books.filter { book ->
            (language == null || book.language == language) &&
                (book.title.contains(query, true) || book.subtitle.contains(query, true) || series[book.id]?.contains(query, true) == true)
        }
        return when (sort) {
            ShelfSort.Recent -> filtered
            ShelfSort.Title -> filtered.sortedBy { it.title }
            ShelfSort.Coverage -> filtered.sortedByDescending { it.coverageValue() }
            ShelfSort.Progress -> filtered.sortedByDescending { it.progress }
        }
    }
}

@Composable
internal fun BookScreen(
    book: LibraryBook,
    series: String,
    onSeries: (String) -> Unit,
    onAnalysis: () -> Unit,
    onRead: () -> Unit,
    onOptions: () -> Unit,
    onDelete: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    var editingSeries by rememberSaveable(book.id) { mutableStateOf(false) }
    var seriesDraft by rememberSaveable(book.id) { mutableStateOf("") }
    var confirmingDelete by rememberSaveable(book.id) { mutableStateOf(false) }
    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
                Cover(book, Modifier.width(100.dp))
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(book.title, style = MaterialTheme.typography.displaySmall, fontFamily = FontFamily.Serif)
                    if (book.subtitle.isNotBlank()) Text(book.subtitle, color = p.muted)
                    Text("${book.language.label} · ${book.format}", color = p.accentText)
                }
            }
        }
        item { Button(onRead, Modifier.fillMaxWidth(), shape = RoundedCornerShape(12.dp)) { Text("Continue reading") } }
        item {
            SectionHeading("Overview", "Analysis", onAnalysis)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                if (book.imported == null) Metric(book.coverage, "Vocabulary coverage", Modifier.weight(1f), p.tealText)
                Metric("${book.progress}%", "Book progress", Modifier.weight(1f))
            }
        }
        item {
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.mantle).padding(14.dp)) {
                val detail = listOf("${book.chapters.size} chapters", book.duration).filter(String::isNotBlank).joinToString(" · ")
                Text(detail, color = p.muted)
            }
        }
        item {
            if (editingSeries) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    AnalysisSearch("Series", seriesDraft, { seriesDraft = it })
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { onSeries(seriesDraft.trim()); editingSeries = false }) { Text("Save series") }
                        TextButton(onClick = { editingSeries = false }) { Text("Cancel") }
                    }
                }
            } else {
                ActionRow("Series", series.takeIf { it.isNotEmpty() } ?: "Add to a series") {
                    seriesDraft = series
                    editingSeries = true
                }
            }
        }
        book.imported?.let { imported ->
            item { ActionRow("Reading options", imported.filename, Glyph.Settings, onClick = onOptions) }
            if (onDelete != null) {
                item {
                    HorizontalDivider(color = p.border.copy(alpha = 0.5f))
                    TextButton(onClick = { confirmingDelete = true }) {
                        Text("Remove from library", color = p.red)
                    }
                }
            }
        }
    }
    if (confirmingDelete && onDelete != null) {
        AlertDialog(
            onDismissRequest = { confirmingDelete = false },
            title = { Text("Remove book?") },
            text = { Text("“${book.title}” and its local copy will be removed from this phone. Reading history totals stay intact.") },
            confirmButton = {
                TextButton(onClick = { confirmingDelete = false; onDelete() }) {
                    Text("Remove", color = p.red)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmingDelete = false }) { Text("Cancel") }
            },
        )
    }
}
