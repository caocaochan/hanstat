package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.CollectionReport
import io.github.caocaochan.hanstat.readerbridge.ReadingPathResult
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal enum class ShelfSort(val label: String) {
    Recent("Recently opened"),
    Title("Title"),
    Coverage("Coverage"),
    Progress("Reading progress"),
    Characters("Characters"),
    UnknownWords("Unknown words"),
    TimeRead("Time read"),
}

internal enum class ShelfColumn(val label: String) {
    Language("Language"),
    Format("Format"),
    Progress("Progress"),
    Coverage("Coverage"),
    Characters("Characters"),
    UniqueWords("Unique words"),
    UnknownWords("Unknown words"),
    TimeRead("Time read"),
    Series("Series"),
}

internal enum class LibraryTool(val title: String) {
    Tools("Library tools"), Collection("Collection"), Path("Reading path"), Catalogues("Catalogues"), Audio("Book audio"),
}

@Composable
internal fun ShelfToolsPreview(
    sort: ShelfSort,
    columns: Set<ShelfColumn>,
    customColumns: CustomColumnsState,
    onSort: (ShelfSort) -> Unit,
    onColumns: (ShelfColumn, Boolean) -> Unit,
    onAddCustomColumn: (String, CustomColumnType) -> Unit,
    onToggleCustomColumn: (String, Boolean) -> Unit,
    onDeleteCustomColumn: (String) -> Unit,
    showSampleBooks: Boolean,
    hasImportedBooks: Boolean,
    onShowSampleBooks: (Boolean) -> Unit,
    largeShelf: Boolean,
    loadingSamples: Boolean,
    onLargeShelf: (Boolean) -> Unit,
    onOpen: (LibraryTool) -> Unit,
) {
    val p = LocalYedu.current
    var newColumnName by rememberSaveable { mutableStateOf("") }
    var newColumnType by rememberSaveable { mutableStateOf(CustomColumnType.Text) }
    PreviewPanel {
        ActionRow("Reading path", "Plan books and vocabulary study", Glyph.Open) { onOpen(LibraryTool.Path) }
        ActionRow("Collection", "Compare Chinese and Korean shelves", Glyph.Books) { onOpen(LibraryTool.Collection) }
        ActionRow("Catalogues", "Preview · Browse sample readings", Glyph.Search) { onOpen(LibraryTool.Catalogues) }
        ActionRow("Book audio", "Preview · Audio packages and downloads", Glyph.Play) { onOpen(LibraryTool.Audio) }
        if (hasImportedBooks) {
            AnalysisCheckRow(
                "Show sample books",
                "Include the 3 built-in preview books in Library and Home",
                showSampleBooks,
                onShowSampleBooks,
            )
        }
        AnalysisCheckRow(
            "Include large sample shelf",
            if (loadingSamples) "Preparing sample books…" else "$LargeShelfSize books including a large volume",
            largeShelf,
            onLargeShelf,
        )
        HorizontalDivider()
        YeduDropdown(
            label = "Sort books",
            options = ShelfSort.entries.map { it.label },
            selected = sort.label,
            onSelect = { label -> onSort(ShelfSort.entries.first { it.label == label }) },
        )
        SectionHeading("Shelf columns")
        ShelfColumn.entries.forEach { column ->
            AnalysisCheckRow(column.label, null, column in columns) { enabled -> onColumns(column, enabled) }
        }
        HorizontalDivider()
        SectionHeading("Custom columns")
        if (customColumns.columns.isEmpty()) {
            Text("Add your own fields (Text, Number, Yes/No, Rating, or Date) to track notes, authors, or genres per book.", color = p.muted)
        } else {
            customColumns.columns.forEach { col ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.mantle)
                        .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(12.dp))
                        .padding(start = 8.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        AnalysisCheckRow(col.name, col.type.label, col.showOnShelf) { enabled ->
                            onToggleCustomColumn(col.id, enabled)
                        }
                    }
                    GlyphButton(Glyph.Close, "Delete ${col.name}") { onDeleteCustomColumn(col.id) }
                }
            }
        }
        AnalysisSearch("New column name", newColumnName, { newColumnName = it })
        YeduDropdown(
            label = "Column type",
            options = CustomColumnType.entries.map { it.label },
            selected = newColumnType.label,
            onSelect = { label -> newColumnType = CustomColumnType.entries.first { it.label == label } },
        )
        val cleanName = newColumnName.trim()
        Button(
            enabled = cleanName.isNotEmpty() && customColumns.columns.none { it.name.equals(cleanName, ignoreCase = true) },
            onClick = {
                onAddCustomColumn(cleanName, newColumnType)
                newColumnName = ""
            },
        ) { Text("Add custom column") }
    }
}

@Composable
internal fun CollectionPreview(
    books: List<LibraryBook>,
    offlineLibrary: OfflineLibraryModel,
    onOpenBook: (LibraryBook) -> Unit,
    onActivity: () -> Unit,
) {
    val p = LocalYedu.current
    val hasKoreanImported = remember(offlineLibrary.books) {
        offlineLibrary.books.any { it.language == BookLanguage.Korean }
    }
    val hasChineseImported = remember(offlineLibrary.books) {
        offlineLibrary.books.any { it.language != BookLanguage.Korean }
    }
    var group by rememberSaveable {
        mutableStateOf(if (!hasChineseImported && hasKoreanImported) "Korean" else "Chinese")
    }
    val isKorean = group == "Korean"
    val importedInLang = remember(offlineLibrary.books, isKorean) {
        offlineLibrary.books.filter { (it.language == BookLanguage.Korean) == isKorean }
    }
    val selected = remember(books, isKorean, importedInLang) {
        if (importedInLang.isNotEmpty()) {
            books.filter { it.imported != null && (it.language == BookLanguage.Korean) == isKorean }
        } else {
            books.filter { (it.language == BookLanguage.Korean) == isKorean }
        }
    }
    val reading = remember(selected) { selected.filter { it.progress in 1..99 } }
    val vocabVersion = offlineLibrary.vocabVersion
    val report by produceState<CollectionReport?>(null, importedInLang, isKorean, vocabVersion) {
        value = if (importedInLang.isEmpty()) null else offlineLibrary.computeCollection(isKorean)
    }
    val analyzing = offlineLibrary.analysisProgress
    var showTopUnknown by rememberSaveable(group) { mutableStateOf(false) }

    LazyColumn(
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                AnalysisChoices("Reading language", listOf("Chinese", "Korean"), group) { group = it }
                if (analyzing != null) {
                    Text(analyzing, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Metric(selected.size.toString(), "Books", Modifier.weight(1f))
                    Metric(formatCount(selected.sumOf { it.chapters.size }), "Chapters", Modifier.weight(1f))
                    Metric(selected.count { it.progress >= 100 }.toString(), "Finished", Modifier.weight(1f))
                }
                if (importedInLang.isNotEmpty()) {
                    val current = report
                    if (current == null) {
                        Text("Computing collection statistics…", color = p.muted)
                    } else if (current.analyzedBooks > 0u) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Metric(formatCompactCount(current.totalCharacters.toLong()), "Characters", Modifier.weight(1f))
                            Metric(formatCount(current.uniqueCharacters.toInt()), "Unique chars", Modifier.weight(1f))
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Metric(formatCompactCount(current.totalWords.toLong()), "Total words", Modifier.weight(1f))
                            Metric(formatCount(current.uniqueWords.toInt()), "Unique words", Modifier.weight(1f))
                        }
                        val pct = current.coveragePercent.roundToInt()
                        Text(
                            "$pct% collection coverage (${formatCount(current.knownUniqueWords.toInt())} of ${formatCount(current.uniqueWords.toInt())} unique words known)",
                            style = MaterialTheme.typography.titleSmall,
                        )
                        ProgressLine((current.coveragePercent / 100f).coerceIn(0f, 1f), p.teal, Modifier.fillMaxWidth())
                        if (current.topUnknownWords.isNotEmpty()) {
                            TextButton(onClick = { showTopUnknown = !showTopUnknown }) {
                                Text(
                                    if (showTopUnknown) "Hide top unknown words"
                                    else "Show top unknown words (${formatCount(current.unknownUniqueWords.toInt())} total)",
                                )
                            }
                        }
                    }
                }
                ActionRow("Reading activity", glyph = Glyph.Today, onClick = onActivity)
                CollectionImageExport(group, selected, report)
            }
        }
        if (showTopUnknown && report != null) {
            items(report!!.topUnknownWords.take(40), key = { "unk/${it.word}" }) { row ->
                val detail = buildList {
                    add("${formatCount(row.count.toInt())}×")
                    addAll(row.badges.take(2))
                }.joinToString(" · ")
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.mantle)
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(row.word, style = MaterialTheme.typography.titleMedium)
                        Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    TextButton(onClick = { offlineLibrary.setWordKnown(row.word, isKorean, true) }) {
                        Text("Mark known")
                    }
                }
            }
        }
        item { SectionHeading("In progress") }
        if (reading.isEmpty()) item { Text("No books in progress", color = p.muted) }
        items(reading, key = { it.id }) { book ->
            ActionRow(book.title, "${book.progress}% read", Glyph.Books) { onOpenBook(book) }
        }
    }
}

@Composable
internal fun ReadingPathPreview(
    books: List<LibraryBook>,
    offlineLibrary: OfflineLibraryModel,
    current: LibraryBook?,
    known: Set<String>,
    series: Map<String, String>,
    onOpenBook: (LibraryBook) -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val hasKoreanImported = remember(offlineLibrary.books) {
        offlineLibrary.books.any { it.language == BookLanguage.Korean && !it.read }
    }
    val hasChineseImported = remember(offlineLibrary.books) {
        offlineLibrary.books.any { it.language != BookLanguage.Korean && !it.read }
    }
    var group by rememberSaveable {
        mutableStateOf(if (!hasChineseImported && hasKoreanImported) "Korean" else "Chinese")
    }
    var mode by rememberSaveable { mutableStateOf("Learn while reading") }
    var target by rememberSaveable { mutableStateOf("95%") }
    var minMeetings by rememberSaveable { mutableIntStateOf(offlineLibrary.shelfPrefs.readMinCount) }
    var retention by rememberSaveable { mutableIntStateOf(offlineLibrary.shelfPrefs.readPercent) }
    var expandedBook by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingExportBook by rememberSaveable { mutableStateOf<String?>(null) }
    var exportStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }

    val isKorean = group == "Korean"
    val studyFirst = mode == "Study before each book"
    val targetFloat = target.removeSuffix("%").toFloatOrNull() ?: 95f
    val unreadImported = remember(offlineLibrary.books, isKorean) {
        offlineLibrary.books.filter { (it.language == BookLanguage.Korean) == isKorean && !it.read }
    }
    val booksById = remember(books) { books.associateBy { it.id } }
    val vocabVersion = offlineLibrary.vocabVersion
    val analyzing = offlineLibrary.analysisProgress

    val realPath by produceState<ReadingPathResult?>(
        null, unreadImported, isKorean, studyFirst, targetFloat, minMeetings, retention, vocabVersion,
    ) {
        value = if (unreadImported.isEmpty()) {
            null
        } else {
            offlineLibrary.computeReadingPathFor(
                korean = isKorean,
                studyBeforeBook = studyFirst,
                targetPercent = targetFloat,
                minCount = minMeetings,
                readPercent = retention,
            )
        }
    }

    val exportLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("text/tab-separated-values"),
    ) { uri: Uri? ->
        val bookId = pendingExportBook
        pendingExportBook = null
        if (uri == null || bookId == null) return@rememberLauncherForActivityResult
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val tsv = offlineLibrary.exportReadingPathStudyTsv(isKorean, bookId, targetFloat)
                    context.contentResolver.openOutputStream(uri)?.use { out ->
                        out.write(tsv.toByteArray(Charsets.UTF_8))
                    } ?: throw IOException("Could not write to the selected file.")
                    tsv.lineSequence().count() - 1
                }
            }
            result.fold(
                onSuccess = { count ->
                    exportFailed = false
                    exportStatus = "Exported ${count.coerceAtLeast(0)} study words."
                },
                onFailure = { err ->
                    exportFailed = true
                    exportStatus = err.localizedMessage ?: "Export failed."
                },
            )
        }
    }

    val fallbackOrdered = remember(books, isKorean, studyFirst, current?.id, unreadImported) {
        if (unreadImported.isNotEmpty()) emptyList()
        else books.filter { (it.language == BookLanguage.Korean) == isKorean && it.progress < 100 }
            .sortedWith(compareByDescending<LibraryBook> { !studyFirst && it.id == current?.id }.thenByDescending { it.coverageValue() })
    }

    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                AnalysisChoices("Reading language", listOf("Chinese", "Korean"), group) {
                    group = it
                    expandedBook = null
                }
                AnalysisChoices("Plan", listOf("Learn while reading", "Study before each book"), mode) {
                    mode = it
                    expandedBook = null
                }
                if (studyFirst) {
                    AnalysisChoices("Target coverage", listOf("90%", "95%", "98%"), target) { target = it }
                } else if (unreadImported.isNotEmpty()) {
                    AnalysisChoices("Learn words met at least", listOf("5×", "10×", "15×", "20×"), "${minMeetings}×") {
                        minMeetings = it.removeSuffix("×").toIntOrNull() ?: 10
                    }
                    AnalysisChoices("Share retained per book", listOf("80%", "90%", "100%"), "$retention%") {
                        retention = it.removeSuffix("%").toIntOrNull() ?: 90
                    }
                }
                if (analyzing != null) {
                    Text(analyzing, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
                exportStatus?.let { OperationStatus(it, failed = exportFailed) }
            }
        }

        if (unreadImported.isNotEmpty()) {
            val path = realPath
            if (path == null) {
                item { Text("Computing reading path…", color = p.muted) }
            } else {
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(path.steps.size.toString(), "Unread books", Modifier.weight(1f))
                        if (studyFirst) {
                            Metric(formatCount(path.totalWordsToStudy.toInt()), "Words to study", Modifier.weight(1f), p.accentText)
                            Metric(target, "Target", Modifier.weight(1f), p.tealText)
                        } else {
                            Metric("${path.minStepCoverage.roundToInt()}%", "Lowest start", Modifier.weight(1f), p.accentText)
                            Metric("+${formatCount(path.totalWordsTaught.toInt())}", "Words taught", Modifier.weight(1f), p.tealText)
                        }
                    }
                }
                itemsIndexed(path.steps, key = { _, step -> step.bookId }) { index, step ->
                    val book = booksById[step.bookId] ?: return@itemsIndexed
                    val prefix = if (step.startedProgress > 0u) "Reading ${step.startedProgress}%" else "#${index + 1}"
                    val detail = if (studyFirst) {
                        val b = step.beforeCoveragePercent.roundToInt()
                        val a = step.afterCoveragePercent.roundToInt()
                        listOfNotNull(
                            "$prefix · $b% → $a% · Study ${formatCount(step.wordsToStudy.toInt())} words",
                            series[book.id],
                        ).joinToString(" · ")
                    } else {
                        val b = step.beforeCoveragePercent.roundToInt()
                        val a = step.afterCoveragePercent.roundToInt()
                        listOfNotNull(
                            "$prefix · Start $b% · Overall $a% · +${formatCount(step.wordsTaught.toInt())} learned",
                            series[book.id],
                        ).joinToString(" · ")
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        ActionRow(book.title, detail, Glyph.Books) {
                            if (studyFirst) {
                                expandedBook = if (expandedBook == book.id) null else book.id
                            } else {
                                onOpenBook(book)
                            }
                        }
                        if (studyFirst && expandedBook == book.id) {
                            Column(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(14.dp))
                                    .padding(14.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                if (step.wordsToStudy == 0u) {
                                    Text("Already at or above $target coverage!", color = p.tealText)
                                } else {
                                    Text(
                                        "Top words to study before reading (${formatCount(step.wordsToStudy.toInt())} needed for $target)",
                                        style = MaterialTheme.typography.titleSmall,
                                    )
                                    step.studyWords.take(15).forEach { w ->
                                        val meta = buildList {
                                            add("${w.count}×")
                                            addAll(w.badges.take(2))
                                        }.joinToString(" · ")
                                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                            Column(Modifier.weight(1f)) {
                                                Text(w.word, style = MaterialTheme.typography.bodyLarge)
                                                Text(meta, color = p.muted, style = MaterialTheme.typography.bodySmall)
                                            }
                                            TextButton(onClick = { offlineLibrary.setWordKnown(w.word, isKorean, true) }) {
                                                Text("Known")
                                            }
                                        }
                                    }
                                    if (step.wordsToStudy > 15u) {
                                        Text(
                                            "Export the full .tsv list to get all ${formatCount(step.wordsToStudy.toInt())} study words.",
                                            color = p.muted,
                                            style = MaterialTheme.typography.bodySmall,
                                        )
                                    }
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        Button(onClick = {
                                            exportStatus = null
                                            pendingExportBook = book.id
                                            try {
                                                exportLauncher.launch("${book.title.take(32).ifBlank { "book" }}-path-$target.tsv")
                                            } catch (_: ActivityNotFoundException) {
                                                pendingExportBook = null
                                                exportFailed = true
                                                exportStatus = "No Android file picker is available."
                                            }
                                        }) { Text("Export .tsv") }
                                        TextButton(onClick = { onOpenBook(book) }) { Text("Open book") }
                                    }
                                }
                                if (step.wordsToStudy == 0u) {
                                    TextButton(onClick = { onOpenBook(book) }) { Text("Open book") }
                                }
                            }
                        }
                    }
                }
            }
        } else {
            if (fallbackOrdered.isEmpty()) item { Text("No unread books in this language", color = p.muted) }
            items(fallbackOrdered, key = { it.id }) { book ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ActionRow(book.title, listOfNotNull("${book.coverage} sample coverage", series[book.id]).joinToString(" · "), Glyph.Books) {
                        if (studyFirst) expandedBook = book.id else onOpenBook(book)
                    }
                    if (studyFirst && expandedBook == book.id) {
                        val upcoming = remember(book, known, target) {
                            PreviewWords.filter {
                                it.language == book.language && it.id !in known && book.chapters.any { section ->
                                    section.paragraphs.any { paragraph -> paragraph.contains(it.term) }
                                }
                            }.take(if (target == "90%") 2 else if (target == "95%") 4 else 6)
                        }
                        Text("Sample study list", style = MaterialTheme.typography.titleSmall)
                        if (upcoming.isEmpty()) Text("No unmarked sample terms", color = p.muted)
                        upcoming.forEach { Text("${it.term} · ${it.gloss}", color = p.muted) }
                        if (upcoming.isNotEmpty()) StudyListExport(book, upcoming)
                        TextButton(onClick = { onOpenBook(book) }) { Text("Open book") }
                    }
                }
            }
        }
    }
}

internal fun LibraryBook.coverageValue(): Float = coverage.removeSuffix("%").toFloatOrNull() ?: 0f

private enum class CatalogueSource(val label: String) {
    DuChinese("DuChinese"), SlowChinese("Slow Chinese"), Duru("두루책방"),
}

internal data class CatalogueFixture(
    val id: String,
    val book: LibraryBook,
    val premium: Boolean = false,
)

private val catalogues = mapOf(
    CatalogueSource.DuChinese to listOf(
        CatalogueFixture("du-bridge", catalogueBook("du-bridge", "桥边的早晨", "A morning by the bridge", "mist")),
        CatalogueFixture("du-autumn", catalogueBook("du-autumn", "秋天的书店", "The bookshop in autumn", "garden"), premium = true),
    ),
    CatalogueSource.SlowChinese to listOf(
        CatalogueFixture("slow-walk", catalogueBook("slow-walk", "雨后散步", "A walk after the rain", "mist")),
    ),
    CatalogueSource.Duru to listOf(
        CatalogueFixture("duru-lamp", catalogueBook("duru-lamp", "등대의 불빛", "The lighthouse light", "sea")),
    ),
)

private fun catalogueBook(id: String, title: String, subtitle: String, basis: String): LibraryBook {
    val sample = PreviewLibrary.books.first { it.id == basis }
    return sample.copy(
        id = id, title = title, subtitle = subtitle, format = "EPUB", progress = 0,
        duration = "Sample reading", chapters = sample.chapters.take(1),
    )
}

internal fun importedCatalogueBooks(ids: Collection<String>): List<LibraryBook> =
    catalogues.values.flatten().filter { it.id in ids }.map { it.book }

@Composable
internal fun CataloguePreview(
    imported: Set<String>,
    onImport: (CatalogueFixture) -> Unit,
    onOpenBook: (LibraryBook) -> Unit,
) {
    val p = LocalYedu.current
    var source by rememberSaveable { mutableStateOf(CatalogueSource.DuChinese) }
    var query by rememberSaveable { mutableStateOf("") }
    var account by rememberSaveable { mutableStateOf(false) }
    var sessionExpired by rememberSaveable { mutableStateOf(false) }
    var withAudio by rememberSaveable { mutableStateOf(true) }
    var pending by rememberSaveable { mutableStateOf<String?>(null) }
    var failedImport by rememberSaveable { mutableStateOf<String?>(null) }
    var interruptImport by rememberSaveable { mutableStateOf(false) }
    var result by rememberSaveable { mutableStateOf<String?>(null) }
    var unavailable by rememberSaveable { mutableStateOf(false) }
    val entries = catalogues.getValue(source)
    val importing = entries.firstOrNull { it.id == pending }
    val filtered = entries.filter { it.book.title.contains(query) || it.book.subtitle.contains(query, true) }
    LaunchedEffect(importing) {
        if (importing != null) {
            delay(550)
            if (interruptImport) {
                failedImport = importing.id
                interruptImport = false
            } else {
                onImport(importing)
                val contents = if (withAudio) "with sample audio" else "as transcript only"
                result = "${importing.book.title} added to your preview library $contents"
            }
            pending = null
        }
    }
    PreviewPanel {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            CatalogueSource.entries.forEach { option ->
                FilterChip(source == option, {
                    source = option
                    query = ""
                    result = null
                    unavailable = false
                    failedImport = null
                }, { Text(option.label) }, enabled = importing == null)
            }
        }
        if (unavailable) {
            SectionHeading("Catalogue unavailable")
            Text("Sample connection failure", color = p.muted)
            Button(onClick = { unavailable = false }) { Text("Retry catalogue") }
        } else {
            AnalysisSearch("Search catalogue", query, { query = it })
            if (source == CatalogueSource.DuChinese) {
                if (sessionExpired) OperationStatus("Sample account authorization expired", failed = true)
                TextButton(onClick = {
                    account = !account
                    sessionExpired = false
                }, enabled = importing == null) {
                    Text(when {
                        account -> "Disconnect sample account"
                        sessionExpired -> "Reconnect sample account"
                        else -> "Use sample account"
                    })
                }
                if (account) TextButton(onClick = {
                    account = false
                    sessionExpired = true
                }, enabled = importing == null) {
                    Text("Preview expired account")
                }
            }
            if (importing == null) AnalysisCheckRow("Include sample audio", null, withAudio) { withAudio = it }
            result?.let { OperationStatus(it, failed = false) }
            if (filtered.isEmpty()) Text("No matching readings", color = p.muted)
            filtered.forEach { entry ->
                Column(Modifier.fillMaxWidth().padding(vertical = 5.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(entry.book.title, style = MaterialTheme.typography.titleMedium)
                    Text(entry.book.subtitle, color = p.muted)
                    Text(if (entry.premium && !account) "Sample account required" else "${entry.book.coverage} sample coverage", color = p.muted)
                    if (entry.id in imported) {
                        TextButton(onClick = { onOpenBook(entry.book) }) { Text("Open imported book") }
                    } else {
                        val retry = entry.id == failedImport
                        if (retry) OperationStatus("Sample import interrupted", failed = true)
                        Button(
                            onClick = {
                                pending = entry.id
                                result = null
                                failedImport = null
                            },
                            enabled = importing == null && (!entry.premium || account),
                        ) { Text(when {
                            pending == entry.id -> "Importing…"
                            retry -> "Retry import"
                            else -> "Import sample"
                        }) }
                    }
                }
                HorizontalDivider()
            }
            if (importing != null) TextButton(onClick = { pending = null }) { Text("Cancel import") }
            else {
                AnalysisCheckRow("Interrupt the next sample import", null, interruptImport) { interruptImport = it }
                TextButton(onClick = { unavailable = true }) { Text("Preview unavailable catalogue") }
            }
        }
    }
}

private enum class AudioPreviewStep { Library, Download, DownloadInterrupted, Export, Import, MissingBook, InvalidPackage, Done }
private enum class AudioPackageSample(val label: String) {
    Full("Book and audio"), Matching("Audio with a matching book"), Missing("Audio without a matching book"), Damaged("Damaged package"),
}

@Composable
internal fun BookAudioPreview(books: List<LibraryBook>) {
    val p = LocalYedu.current
    var step by rememberSaveable { mutableStateOf(AudioPreviewStep.Library) }
    var bookId by rememberSaveable { mutableStateOf(books.firstOrNull()?.id) }
    var progress by rememberSaveable { mutableFloatStateOf(0f) }
    var interrupt by rememberSaveable { mutableStateOf(false) }
    var includeBook by rememberSaveable { mutableStateOf(false) }
    var message by rememberSaveable { mutableStateOf("") }
    var downloaded by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var pickingBook by rememberSaveable { mutableStateOf(false) }
    var packageSample by rememberSaveable { mutableStateOf(AudioPackageSample.Full) }
    val book = books.firstOrNull { it.id == bookId }
    val startDownload: (Boolean) -> Unit = {
        interrupt = it
        progress = 0f
        step = AudioPreviewStep.Download
    }
    BackHandler(enabled = step != AudioPreviewStep.Library) {
        step = when (step) {
            AudioPreviewStep.MissingBook, AudioPreviewStep.InvalidPackage -> AudioPreviewStep.Import
            else -> AudioPreviewStep.Library
        }
    }
    LaunchedEffect(step) {
        if (step == AudioPreviewStep.Download) {
            while (progress < 1f) {
                delay(110)
                progress = (progress + 0.1f).coerceAtMost(1f)
                if (interrupt && progress >= .5f) {
                    step = AudioPreviewStep.DownloadInterrupted
                    return@LaunchedEffect
                }
            }
            if (book != null && book.id !in downloaded) downloaded = ArrayList(downloaded + book.id)
            message = "Sample chapter audio is available offline"
            step = AudioPreviewStep.Done
        }
    }
    PreviewPanel {
        when (step) {
            AudioPreviewStep.Library -> {
                SectionHeading("Downloads and packages")
                if (books.size > 12) {
                    ActionRow("Choose a book", book?.title, Glyph.Books) { pickingBook = true }
                } else if (books.isNotEmpty()) {
                    YeduDropdown(
                        label = "Book",
                        options = books.map { it.title },
                        selected = book?.title.orEmpty(),
                        onSelect = { title -> books.firstOrNull { it.title == title }?.let { bookId = it.id } },
                    )
                }
                if (book != null) {
                    if (book.id in downloaded) {
                        OperationStatus("Sample audio available offline", failed = false)
                        TextButton(onClick = { downloaded = ArrayList(downloaded - book.id) }) { Text("Remove download") }
                    } else {
                        ActionRow("Download sample audio", book.title, Glyph.Import) { startDownload(false) }
                        TextButton(onClick = { startDownload(true) }) { Text("Preview interrupted download") }
                    }
                    ActionRow("Export audio package", book.title, Glyph.Export) { step = AudioPreviewStep.Export }
                }
                ActionRow("Import sample audio package", ".hbook", Glyph.Import) { step = AudioPreviewStep.Import }
            }
            AudioPreviewStep.Download -> {
                SectionHeading("Downloading sample audio")
                LinearProgressIndicator(progress = { progress }, modifier = Modifier.fillMaxWidth())
                TextButton(onClick = { step = AudioPreviewStep.Library }) { Text("Cancel download") }
            }
            AudioPreviewStep.DownloadInterrupted -> {
                SectionHeading("Audio download interrupted")
                OperationStatus("The sample audio is unavailable offline until the download finishes.", failed = true)
                Button(onClick = { startDownload(false) }) { Text("Retry download") }
                TextButton(onClick = { step = AudioPreviewStep.Library }) { Text("Cancel") }
            }
            AudioPreviewStep.Export -> {
                SectionHeading("Export audio package")
                Text(book?.title.orEmpty(), color = p.muted)
                AnalysisCheckRow("Include the book file", null, includeBook) { includeBook = it }
                Button(onClick = {
                    message = if (includeBook) "Sample package prepared with the book" else "Audio-only sample package prepared"
                    step = AudioPreviewStep.Done
                }) { Text("Prepare sample package") }
                TextButton(onClick = { step = AudioPreviewStep.Library }) { Text("Cancel") }
            }
            AudioPreviewStep.Import -> {
                SectionHeading("Import sample audio package")
                AnalysisChoices("Sample package", AudioPackageSample.entries.map { it.label }, packageSample.label) { label ->
                    packageSample = AudioPackageSample.entries.first { it.label == label }
                }
                Button(onClick = {
                    step = when (packageSample) {
                        AudioPackageSample.Missing -> AudioPreviewStep.MissingBook
                        AudioPackageSample.Damaged -> AudioPreviewStep.InvalidPackage
                        AudioPackageSample.Matching -> {
                            if (book == null) AudioPreviewStep.MissingBook else {
                                if (book.id !in downloaded) downloaded = ArrayList(downloaded + book.id)
                                message = "Sample package matched ${book.title}"
                                AudioPreviewStep.Done
                            }
                        }
                        AudioPackageSample.Full -> {
                            message = "Sample package with book and audio imported"
                            AudioPreviewStep.Done
                        }
                    }
                }) { Text("Review sample package") }
                TextButton(onClick = { step = AudioPreviewStep.Library }) { Text("Cancel") }
            }
            AudioPreviewStep.MissingBook -> {
                SectionHeading("Matching book required")
                Text("Choose the matching EPUB or TXT to attach the audio.", color = p.muted)
                Button(onClick = {
                    message = "Matching sample book found and audio attached"
                    if (book != null && book.id !in downloaded) downloaded = ArrayList(downloaded + book.id)
                    step = AudioPreviewStep.Done
                }) { Text("Use matching sample book") }
                TextButton(onClick = { step = AudioPreviewStep.Import }) { Text("Choose another package") }
            }
            AudioPreviewStep.InvalidPackage -> {
                SectionHeading("Audio package could not be opened")
                OperationStatus("Sample package verification failed.", failed = true)
                Button(onClick = { step = AudioPreviewStep.Import }) { Text("Choose another package") }
            }
            AudioPreviewStep.Done -> {
                Text(message, style = MaterialTheme.typography.titleMedium)
                Button(onClick = { step = AudioPreviewStep.Library }) { Text("Done") }
            }
        }
    }
    if (pickingBook) PreviewBookPicker("Choose a book", books, { pickingBook = false }) { item ->
        ActionRow(item.title, item.language.label) {
            bookId = item.id
            pickingBook = false
        }
    }
}
