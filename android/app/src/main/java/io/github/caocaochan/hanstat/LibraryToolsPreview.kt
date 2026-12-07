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
import io.github.caocaochan.hanstat.readerbridge.BookAudioSummary
import io.github.caocaochan.hanstat.readerbridge.CollectionReport
import io.github.caocaochan.hanstat.readerbridge.ReadingPathResult
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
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
        ActionRow("Book audio", "Import or export .hbook packages and offline audio", Glyph.Play) { onOpen(LibraryTool.Audio) }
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

@Composable
internal fun BookAudioScreen(
    offlineLibrary: OfflineLibraryModel,
    onOpenVoiceSettings: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val books = offlineLibrary.books
    val audioVersion = offlineLibrary.audioVersion
    var selectedBookId by rememberSaveable { mutableStateOf(books.firstOrNull()?.id) }
    val selectedBook = books.firstOrNull { it.id == selectedBookId } ?: books.firstOrNull()
    var includeBookInExport by rememberSaveable { mutableStateOf(true) }
    var status by rememberSaveable { mutableStateOf<String?>(null) }
    var statusFailed by rememberSaveable { mutableStateOf(false) }
    var busyLabel by rememberSaveable { mutableStateOf<String?>(null) }
    var genDone by rememberSaveable { mutableIntStateOf(0) }
    var genTotal by rememberSaveable { mutableIntStateOf(0) }
    var genJob by remember { mutableStateOf<Job?>(null) }

    val summary by produceState<BookAudioSummary?>(null, selectedBook?.id, audioVersion) {
        value = selectedBook?.let { offlineLibrary.scanBookAudioSummary(it) }
    }

    val importPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        busyLabel = "Importing .hbook package…"
        status = null
        scope.launch {
            val res = offlineLibrary.importHbookUri(uri)
            busyLabel = null
            res.fold(
                onSuccess = { msg ->
                    statusFailed = false
                    status = msg
                },
                onFailure = { err ->
                    statusFailed = true
                    status = err.localizedMessage ?: "Failed to import .hbook package."
                },
            )
        }
    }

    val exportPicker = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { uri: Uri? ->
        val book = selectedBook ?: return@rememberLauncherForActivityResult
        if (uri == null) return@rememberLauncherForActivityResult
        busyLabel = "Exporting .hbook package…"
        status = null
        scope.launch {
            val res = offlineLibrary.exportHbookUri(book, uri, includeBookInExport)
            busyLabel = null
            res.fold(
                onSuccess = { clips ->
                    statusFailed = false
                    status = "Exported ${formatCount(clips)} clips for ${book.title}."
                },
                onFailure = { err ->
                    statusFailed = true
                    status = err.localizedMessage ?: "Failed to export .hbook package."
                },
            )
        }
    }

    PreviewPanel {
        SectionHeading("Audio packages (.hbook)")
        Text(
            "Import a desktop-generated .hbook package (with or without its book file) for instant offline playback, or export audio cached on this phone back to desktop.",
            color = p.muted,
        )
        Button(
            enabled = busyLabel == null && genJob == null,
            onClick = {
                status = null
                try {
                    importPicker.launch(arrayOf("*/*"))
                } catch (_: ActivityNotFoundException) {
                    statusFailed = true
                    status = "No Android file picker is available."
                }
            },
        ) { Text("Import .hbook audio package") }

        busyLabel?.let { label ->
            Text(label, color = p.muted, style = MaterialTheme.typography.bodySmall)
            LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
        }
        status?.let { OperationStatus(it, failed = statusFailed) }

        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        SectionHeading("Offline book audio")
        if (books.isEmpty()) {
            Text("Import an EPUB/TXT book or a full .hbook package to manage book audio.", color = p.muted)
        } else {
            YeduDropdown(
                label = "Book",
                options = books.map { it.title },
                selected = selectedBook?.title.orEmpty(),
                onSelect = { title ->
                    books.firstOrNull { it.title == title }?.let { selectedBookId = it.id }
                },
            )
            if (selectedBook != null) {
                val cur = summary
                if (cur == null) {
                    Text("Scanning offline audio…", color = p.muted)
                } else {
                    val mb = cur.totalBytes.toDouble() / (1024.0 * 1024.0)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(formatCount(cur.cachedFiles.toInt()), "Cached clips", Modifier.weight(1f))
                        Metric(formatCount(cur.totalSentences.toInt()), "Sentences", Modifier.weight(1f))
                        Metric(String.format(java.util.Locale.US, "%.1f MB", mb), "On disk", Modifier.weight(1f))
                    }
                    if (cur.profiles.isNotEmpty()) {
                        SectionHeading("Saved voice profiles")
                        cur.profiles.forEach { prof ->
                            val pct = if (prof.totalSentences > 0u) {
                                ((prof.cachedClips.toFloat() / prof.totalSentences.toFloat()) * 100f).roundToInt()
                            } else 0
                            val detail = "${formatCount(prof.cachedClips.toInt())} / ${formatCount(prof.totalSentences.toInt())} sentences ($pct%) · ${prof.ext.uppercase()}"
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(12.dp))
                                    .padding(12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(prof.label, style = MaterialTheme.typography.titleSmall)
                                    Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
                                }
                                if (prof.preferred) {
                                    Text("Active", color = p.tealText, style = MaterialTheme.typography.labelSmall)
                                }
                            }
                        }
                    }

                    if (genJob != null) {
                        val frac = if (genTotal > 0) genDone.toFloat() / genTotal else 0f
                        Text(
                            "Generating Azure audio: $genDone / $genTotal sentences…",
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                        LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth())
                        TextButton(onClick = {
                            genJob?.cancel()
                            genJob = null
                            statusFailed = false
                            status = "Pre-generation cancelled. Completed clips were saved."
                        }) { Text("Cancel generation") }
                    } else {
                        if (offlineLibrary.readAloudConfig.hasAzure) {
                            ActionRow(
                                "Pre-generate book with Azure",
                                offlineLibrary.readAloudConfig.voiceFor(selectedBook.language),
                                Glyph.Import,
                            ) {
                                status = null
                                genDone = 0
                                genTotal = cur.totalSentences.toInt()
                                genJob = scope.launch {
                                    val res = offlineLibrary.pregenerateAzureAudio(selectedBook, null) { done, total ->
                                        genDone = done
                                        genTotal = total
                                    }
                                    genJob = null
                                    res.fold(
                                        onSuccess = { added ->
                                            statusFailed = false
                                            status = "Audio ready · Synthesized $added new clips for ${selectedBook.title}."
                                        },
                                        onFailure = { err ->
                                            statusFailed = true
                                            status = err.localizedMessage ?: "Azure pre-generation failed."
                                        },
                                    )
                                }
                            }
                        } else {
                            ActionRow(
                                "Set up Azure neural voices",
                                "Optional · Pre-generate chapters or stream online",
                                Glyph.Settings,
                                onClick = onOpenVoiceSettings,
                            )
                        }
                    }

                    if (cur.cachedFiles > 0u) {
                        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
                        AnalysisCheckRow(
                            "Include the book file in .hbook export",
                            "Makes the package self-contained for desktop or another phone",
                            includeBookInExport,
                        ) { includeBookInExport = it }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(
                                enabled = busyLabel == null && genJob == null,
                                onClick = {
                                    status = null
                                    try {
                                        exportPicker.launch("${selectedBook.title.take(36).ifBlank { "book" }}.hbook")
                                    } catch (_: ActivityNotFoundException) {
                                        statusFailed = true
                                        status = "No Android file picker is available."
                                    }
                                },
                            ) { Text("Export .hbook") }
                            TextButton(
                                enabled = busyLabel == null && genJob == null,
                                onClick = {
                                    offlineLibrary.clearBookAudio(selectedBook)
                                    statusFailed = false
                                    status = "Removed cached offline audio for ${selectedBook.title}."
                                },
                            ) { Text("Clear audio", color = p.red) }
                        }
                    }
                }
            }
        }
    }
}
