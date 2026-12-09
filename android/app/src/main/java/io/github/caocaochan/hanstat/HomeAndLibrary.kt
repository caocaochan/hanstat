package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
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
import io.github.caocaochan.hanstat.readerbridge.MarkReadPreview
import io.github.caocaochan.hanstat.readerbridge.ShelfBookSummary
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun HomeScreen(
    library: LibraryReader,
    position: ReaderPosition?,
    sourcePosition: SourcePosition?,
    readingGoal: Int,
    todayStats: TodayReadingSummary,
    showMascot: Boolean,
    onContinue: (LibraryBook) -> Unit,
    onBook: (LibraryBook) -> Unit,
    onLibrary: () -> Unit,
    onActivity: () -> Unit,
    onImport: () -> Unit,
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(dailyGoalMinutes = readingGoal),
) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 740.dp
        val current = library.continuingBook
        val koreanText = current?.imported?.takeIf { it.isKoreanTxt }
        val heading by produceState<String?>(null, koreanText, sourcePosition) {
            value = if (koreanText == null) null else withContext(Dispatchers.IO) {
                runCatching {
                    koreanText.open().use { reader ->
                        val session = NativeBookSession(reader)
                        session.contents.getOrNull(session.contentsIndex(session.resume(sourcePosition)))?.label
                    }
                }.getOrNull()
            }
        }
        val chapter = if (koreanText != null) heading else current?.chapters?.getOrNull(position?.chapter ?: 0)?.title
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = 22.dp, end = 22.dp, top = 13.dp,
                bottom = if (showMascot) HomeMascotHeight + 22.dp else 22.dp,
            ),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            if (current != null) {
                item {
                    if (wide) {
                        Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                            ContinueCard(current, chapter, { onContinue(current) }, Modifier.weight(1.35f))
                            TodayCard(readingGoal, todayStats, trackerSettings, onActivity, Modifier.weight(1f))
                        }
                    } else ContinueCard(current, chapter, { onContinue(current) })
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
            if (!wide || current == null) item { TodayCard(readingGoal, todayStats, trackerSettings, onActivity) }
            // The book in the Continue card isn't repeated here; with no other book, no section.
            val recent = library.books.filter { it.id != current?.id }.take(3)
            if (recent.isNotEmpty()) item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeading("Recent books", "Library", onLibrary)
                    Row(Modifier.widthIn(max = 570.dp), horizontalArrangement = Arrangement.spacedBy(13.dp)) {
                        recent.forEach { book ->
                            Column(
                                Modifier.weight(1f).clip(RoundedCornerShape(8.dp)).clickable { onBook(book) },
                                verticalArrangement = Arrangement.spacedBy(5.dp),
                            ) {
                                Cover(book, Modifier.fillMaxWidth())
                                Text(book.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text("${book.progress}% read", color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        // Keep three slots so one or two books stay the same small size.
                        repeat(3 - recent.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun ContinueCard(book: LibraryBook, chapter: String?, onContinue: () -> Unit, modifier: Modifier = Modifier) {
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
                Text(
                    book.title, fontFamily = FontFamily.Serif, fontSize = 34.sp, lineHeight = 42.sp,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
                if (book.imported?.read == true) {
                    // Marked as read: the place is wherever reading stopped, so say what matters.
                    Text("✓ Read", color = p.tealText, style = MaterialTheme.typography.bodyMedium)
                } else {
                    if (chapter != null) {
                        Text(chapter, color = p.text, style = MaterialTheme.typography.bodyMedium)
                    }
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
private fun TodayCard(
    goal: Int,
    stats: TodayReadingSummary,
    trackerSettings: ReadingTrackerSettings,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(18.dp)
    val nf = java.text.NumberFormat.getIntegerInstance()
    val effSecs = stats.effectiveSeconds(trackerSettings.goalListening)
    val effChars = stats.effectiveChars(trackerSettings.goalListening)
    val timeGoal = trackerSettings.dailyGoalMinutes.takeIf { it > 0 } ?: goal
    val charGoal = trackerSettings.dailyGoalChars
    val timeLabel = when {
        effSecs in 1..59 -> "${effSecs} s"
        else -> "${effSecs / 60} min"
    }
    val timeSub = if (timeGoal > 0) "of $timeGoal min goal" else "reading today"
    val charsLabel = nf.format(effChars)
    val charsSub = if (charGoal > 0) "of ${nf.format(charGoal)}" else "characters"
    val streakLabel = if (stats.streakDays == 1) "1 day" else "${stats.streakDays} days"
    val streakSub = if (stats.longestStreakDays > stats.streakDays) "best ${stats.longestStreakDays} d" else "streak"
    val timeProg = if (timeGoal > 0) (effSecs.toFloat() / (timeGoal * 60f)).coerceIn(0f, 1f) else 0f
    val charProg = if (charGoal > 0) (effChars.toFloat() / charGoal.toFloat()).coerceIn(0f, 1f) else 0f
    val progress = maxOf(timeProg, charProg)
    Column(modifier.fillMaxWidth().clip(shape).background(p.mantle).border(1.dp, p.border.copy(alpha = 0.65f), shape).padding(horizontal = 16.dp, vertical = 10.dp)) {
        SectionHeading("Today", "Activity", onActivity)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Metric(timeLabel, timeSub, Modifier.weight(1f))
            Metric(charsLabel, charsSub, Modifier.weight(1f))
            Metric(streakLabel, streakSub, Modifier.weight(1f), p.tealText)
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
    summaries: Map<String, ShelfBookSummary>,
    bookSeconds: Map<String, Int>,
    customColumns: CustomColumnsState,
    analysisProgress: String?,
    onSort: (ShelfSort) -> Unit,
    onBook: (LibraryBook) -> Unit,
    onImport: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    var query by rememberSaveable { mutableStateOf("") }
    var language by rememberSaveable { mutableStateOf<BookLanguage?>(null) }
    val filter = remember(library, sort, query, language, series, summaries, bookSeconds, customColumns) {
        ShelfFilter(library.books, sort, query, language, series, summaries, bookSeconds, customColumns)
    }
    val matches by produceState<Pair<ShelfFilter, List<LibraryBook>>?>(null, filter) {
        value = filter to withContext(Dispatchers.Default) { filter.apply() }
    }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp, 12.dp, 22.dp, 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (onImport != null && library.books.none { it.imported != null }) {
            // Only the built-in samples so far: lead with importing a real book.
            item {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    SectionHeading("Your library is empty")
                    Text(
                        if (library.books.isEmpty()) "Add an EPUB or TXT to start reading."
                        else "The books below are samples. Add an EPUB or TXT to start reading your own.",
                        color = p.muted,
                    )
                    Button(onImport) { Text("Add a book") }
                }
            }
        }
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
                // Short labels keep the language filter on one row.
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(language == null, { language = null }, { Text("All") })
                    BookLanguage.entries.forEach { option ->
                        FilterChip(language == option, { language = option }, { Text(option.label.removeSuffix(" Chinese")) })
                    }
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    val shown = matches?.takeIf { it.first == filter }?.second?.size
                    Text(
                        shown?.let { "${formatCount(it)} book${if (it == 1) "" else "s"}" }.orEmpty(),
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        softWrap = false,
                    )
                    // The count keeps one line; the sort label takes the rest of the row and
                    // shrinks only if it doesn't fit (large text sizes).
                    Spacer(Modifier.weight(1f))
                    var sortOpen by remember { mutableStateOf(false) }
                    Box {
                        TextButton(onClick = { sortOpen = true }) {
                            FitText("Sort: ${sort.label} ▾", MaterialTheme.typography.labelLarge)
                        }
                        DropdownMenu(sortOpen, { sortOpen = false }) {
                            ShelfSort.entries.forEach { option ->
                                DropdownMenuItem(
                                    text = { Text(if (option == sort) "✓ ${option.label}" else option.label) },
                                    onClick = { sortOpen = false; onSort(option) },
                                )
                            }
                        }
                    }
                }
                if (analysisProgress != null) {
                    Text(analysisProgress, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
            }
        }
        val visible = matches?.takeIf { it.first == filter }?.second
        if (visible == null) item { Text("Loading books…", color = p.muted) }
        else if (visible.isEmpty()) item { Text("No matching books", color = p.muted) }
        items(visible.orEmpty(), key = { it.id }) { book ->
            val shape = RoundedCornerShape(14.dp)
            val summary = summaries[book.id]
            val secs = bookSeconds[book.id] ?: 0
            Row(
                Modifier.fillMaxWidth().clip(shape).background(p.mantle).clickable { onBook(book) }.padding(12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Cover(book, Modifier.width(53.dp))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(book.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f, fill = false))
                        if (book.imported?.read == true) {
                            Text("✓ Read", color = p.tealText, style = MaterialTheme.typography.labelSmall)
                        }
                    }
                    if (book.subtitle.isNotBlank()) Text(book.subtitle, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    val details = buildList {
                        // Built-in examples shown until you import books: say so.
                        if (book.imported == null) add("Sample book")
                        columns.forEach { column ->
                            when (column) {
                                ShelfColumn.Language -> add(book.language.label)
                                ShelfColumn.Format -> add(book.format)
                                ShelfColumn.Progress -> add(if (book.imported?.read == true) "100% read" else "${book.progress}% read")
                                ShelfColumn.Coverage -> {
                                    if (summary != null) add("${summary.coveragePercent.roundToInt()}% known")
                                    else if (book.imported == null) add("${book.coverage} coverage")
                                }
                                ShelfColumn.Characters -> summary?.let { add("${formatCompactCount(it.totalCharacters.toLong())} chars") }
                                ShelfColumn.UniqueWords -> summary?.let { add("${formatCount(it.uniqueWords.toInt())} unique") }
                                ShelfColumn.UnknownWords -> summary?.let { add("${formatCount(it.unknownUniqueWords.toInt())} unknown") }
                                ShelfColumn.TimeRead -> if (secs > 0) add(formatReadingDuration(secs))
                                ShelfColumn.Series -> series[book.id]?.let(::add)
                            }
                        }
                        addAll(customColumns.shelfLabelsFor(book.id))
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
    val summaries: Map<String, ShelfBookSummary>,
    val bookSeconds: Map<String, Int>,
    val customColumns: CustomColumnsState,
) {
    fun apply(): List<LibraryBook> {
        val filtered = books.filter { book ->
            (language == null || book.language == language) &&
                (query.isBlank() ||
                    book.title.contains(query, true) ||
                    book.subtitle.contains(query, true) ||
                    series[book.id]?.contains(query, true) == true ||
                    customColumns.matchesTextQuery(book.id, query))
        }
        return when (sort) {
            ShelfSort.Recent -> filtered
            ShelfSort.Title -> filtered.sortedBy { it.title }
            ShelfSort.Coverage -> filtered.sortedByDescending { summaries[it.id]?.coveragePercent ?: it.coverageValue() }
            ShelfSort.Progress -> filtered.sortedByDescending { it.progress }
            ShelfSort.Characters -> filtered.sortedByDescending { summaries[it.id]?.totalCharacters?.toLong() ?: -1L }
            ShelfSort.UnknownWords -> filtered.sortedBy { summaries[it.id]?.unknownUniqueWords?.toLong() ?: Long.MAX_VALUE }
            ShelfSort.TimeRead -> filtered.sortedByDescending { bookSeconds[it.id] ?: 0 }
        }
    }
}

@Composable
internal fun BookScreen(
    book: LibraryBook,
    series: String,
    summary: ShelfBookSummary?,
    readSeconds: Int,
    customColumns: CustomColumnsState,
    defaultReadMinCount: Int,
    defaultReadPercent: Int,
    onSeries: (String) -> Unit,
    onAnalysis: () -> Unit,
    onRead: () -> Unit,
    onOptions: () -> Unit,
    onPreviewMarkRead: (suspend (Int, Int) -> MarkReadPreview?)? = null,
    onMarkRead: ((Int, Int, Long?, Long?) -> Unit)? = null,
    onUnmarkRead: (() -> Unit)? = null,
    onSetCustomValue: (String, String) -> Unit = { _, _ -> },
    onDelete: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    var editingSeries by rememberSaveable(book.id) { mutableStateOf(false) }
    var seriesDraft by rememberSaveable(book.id) { mutableStateOf("") }
    var editingColumnId by rememberSaveable(book.id) { mutableStateOf<String?>(null) }
    var columnDraft by rememberSaveable(book.id) { mutableStateOf("") }
    var confirmingDelete by rememberSaveable(book.id) { mutableStateOf(false) }
    var markReadOpen by rememberSaveable(book.id) { mutableStateOf(false) }
    var readMinCount by rememberSaveable(book.id) { mutableIntStateOf(defaultReadMinCount) }
    var readPercent by rememberSaveable(book.id) { mutableIntStateOf(defaultReadPercent) }
    var readStarted by rememberSaveable(book.id) { mutableStateOf<Long?>(null) }
    var readFinished by rememberSaveable(book.id) { mutableStateOf<Long?>(null) }
    val isMarkedRead = book.imported?.read == true
    val koreanText = book.imported?.takeIf { it.isKoreanTxt }
    val headingCount by produceState<Int?>(null, koreanText) {
        value = if (koreanText == null) null else withContext(Dispatchers.IO) {
            runCatching {
                koreanText.open().use { reader ->
                    reader.info().contents.count { it.label != "Front matter" }.takeIf { it > 0 }
                }
            }.getOrNull()
        }
    }
    val chapterCount = if (koreanText != null) headingCount else book.chapters.size

    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
                Cover(book, Modifier.width(100.dp))
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(book.title, style = MaterialTheme.typography.displaySmall, fontFamily = FontFamily.Serif)
                    if (book.subtitle.isNotBlank()) Text(book.subtitle, color = p.muted)
                    val meta = buildList {
                        add(book.language.label)
                        add(book.format)
                        if (isMarkedRead) add("✓ Read")
                    }.joinToString(" · ")
                    Text(meta, color = p.accentText)
                }
            }
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onRead, Modifier.fillMaxWidth(), shape = RoundedCornerShape(12.dp)) { Text("Continue reading") }
                if (book.imported != null && onMarkRead != null && onUnmarkRead != null) {
                    if (isMarkedRead) {
                        OutlinedButton(
                            onClick = onUnmarkRead,
                            modifier = Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(12.dp),
                        ) { Text("Marked as read ✓ · Undo") }
                    } else {
                        OutlinedButton(
                            onClick = { markReadOpen = true },
                            modifier = Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(12.dp),
                        ) { Text("Mark as read (learn words)") }
                    }
                }
            }
        }
        item {
            SectionHeading("Overview")
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                if (summary != null) {
                    Metric("${summary.coveragePercent.roundToInt()}%", "Vocabulary coverage", Modifier.weight(1f), p.tealText)
                } else if (book.imported == null) {
                    Metric(book.coverage, "Vocabulary coverage", Modifier.weight(1f), p.tealText)
                }
                Metric("${book.progress}%", "Book progress", Modifier.weight(1f))
            }
            if (summary != null) {
                Spacer(Modifier.height(10.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Metric(formatCompactCount(summary.totalCharacters.toLong()), "Characters", Modifier.weight(1f))
                    Metric(formatCount(summary.unknownUniqueWords.toInt()), "Unknown words", Modifier.weight(1f))
                    if (readSeconds > 0) {
                        Metric(formatReadingDuration(readSeconds), "Time read", Modifier.weight(1f))
                    }
                }
            }
        }
        item {
            // The way into words, names, chapters and notes: a full row, not a small link.
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.mantle)) {
                val detail = listOfNotNull(
                    chapterCount?.let { if (it == 1) "1 chapter" else "$it chapters" },
                    summary?.let { "${formatCount(it.uniqueCharacters.toInt())} unique chars · ${formatCount(it.uniqueWords.toInt())} unique words" },
                    book.duration.takeIf(String::isNotBlank),
                ).joinToString(" · ")
                ActionRow("Book analysis", detail, onClick = onAnalysis)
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
        if (customColumns.columns.isNotEmpty()) {
            item { SectionHeading("Custom fields") }
            items(customColumns.columns, key = { "col/${it.id}" }) { col ->
                val current = customColumns.valueFor(book.id, col.id)
                when (col.type) {
                    CustomColumnType.YesNo -> {
                        val selected = if (current.equals("yes", true)) "Yes" else if (current.equals("no", true)) "No" else "Unset"
                        AnalysisChoices(col.name, listOf("Unset", "Yes", "No"), selected) { choice ->
                            onSetCustomValue(col.id, if (choice == "Unset") "" else choice.lowercase())
                        }
                    }
                    CustomColumnType.Rating -> {
                        val options = listOf("None", "1★", "2★", "3★", "4★", "5★")
                        val selected = current.toIntOrNull()?.coerceIn(1, 5)?.let { "${it}★" } ?: "None"
                        AnalysisChoices(col.name, options, selected) { choice ->
                            onSetCustomValue(col.id, choice.removeSuffix("★").takeIf { it != "None" }.orEmpty())
                        }
                    }
                    CustomColumnType.Text, CustomColumnType.Number, CustomColumnType.Date -> {
                        if (editingColumnId == col.id) {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                AnalysisSearch(
                                    if (col.type == CustomColumnType.Date) "${col.name} (YYYY-MM-DD)" else col.name,
                                    columnDraft,
                                    { columnDraft = it },
                                )
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Button(onClick = {
                                        onSetCustomValue(col.id, columnDraft.trim())
                                        editingColumnId = null
                                    }) { Text("Save") }
                                    TextButton(onClick = { editingColumnId = null }) { Text("Cancel") }
                                }
                            }
                        } else {
                            ActionRow(col.name, current.ifBlank { "Set ${col.type.label.lowercase()}" }) {
                                columnDraft = current
                                editingColumnId = col.id
                            }
                        }
                    }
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

    if (markReadOpen && onPreviewMarkRead != null && onMarkRead != null) {
        val preview by produceState<MarkReadPreview?>(null, book.id, readMinCount, readPercent) {
            value = onPreviewMarkRead(readPercent, readMinCount)
        }
        AlertDialog(
            onDismissRequest = { markReadOpen = false },
            title = { Text("Mark “${book.title}” as read") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Words met frequently in this book will be added to your learned-from-reading vocabulary.", color = p.muted)
                    AnalysisChoices("Met at least", listOf("5×", "10×", "15×", "20×"), "${readMinCount}×") {
                        readMinCount = it.removeSuffix("×").toIntOrNull() ?: 10
                    }
                    AnalysisChoices("Share retained", listOf("80%", "90%", "100%"), "$readPercent%") {
                        readPercent = it.removeSuffix("%").toIntOrNull() ?: 90
                    }
                    val currentPreview = preview
                    if (currentPreview == null) {
                        Text("Calculating words learned…", color = p.muted)
                    } else {
                        Text(
                            "${formatCount(currentPreview.newlyLearnedCount.toInt())} new words will be learned (${formatCount(currentPreview.selectedWords.size)} of ${formatCount(currentPreview.totalEligible.toInt())} frequent words selected).",
                            color = p.tealText,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    Text("Reading dates (optional, for Stats › Characters read over time)", style = MaterialTheme.typography.labelMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        DayButton("Started", readStarted, Modifier.weight(1f)) { readStarted = it }
                        DayButton("Finished", readFinished, Modifier.weight(1f)) { readFinished = it }
                    }
                }
            },
            confirmButton = {
                Button(
                    enabled = preview != null,
                    onClick = {
                        markReadOpen = false
                        val (s, f) = readStarted to readFinished
                        onMarkRead(readPercent, readMinCount, if (s != null && f != null) minOf(s, f) else s, if (s != null && f != null) maxOf(s, f) else f)
                    },
                ) { Text("Mark read") }
            },
            dismissButton = {
                TextButton(onClick = { markReadOpen = false }) { Text("Cancel") }
            },
        )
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

/** A day chooser button: "Started: 3 Dec 2026" or "Started: set", with clear in the picker. */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun DayButton(label: String, day: Long?, modifier: Modifier = Modifier, onDay: (Long?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val fmt = remember { java.time.format.DateTimeFormatter.ofPattern("d MMM yyyy") }
    androidx.compose.material3.OutlinedButton(onClick = { open = true }, modifier = modifier) {
        Text("$label: ${day?.let { fmt.format(java.time.LocalDate.ofEpochDay(it)) } ?: "—"}", maxLines = 1)
    }
    if (open) {
        val today = java.time.LocalDate.now().toEpochDay()
        val state = androidx.compose.material3.rememberDatePickerState(
            initialSelectedDateMillis = (day ?: today) * 86_400_000L,
            selectableDates = object : androidx.compose.material3.SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis / 86_400_000L <= today
            },
        )
        androidx.compose.material3.DatePickerDialog(
            onDismissRequest = { open = false },
            confirmButton = {
                TextButton(onClick = { open = false; onDay(state.selectedDateMillis?.let { it / 86_400_000L }) }) { Text("OK") }
            },
            dismissButton = {
                TextButton(onClick = { open = false; onDay(null) }) { Text("Clear") }
            },
        ) { androidx.compose.material3.DatePicker(state) }
    }
}
