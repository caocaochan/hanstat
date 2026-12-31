package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.height

import androidx.compose.ui.semantics.heading
import androidx.compose.ui.unit.sp

import androidx.compose.ui.text.drawText

import androidx.compose.ui.input.pointer.pointerInput

import androidx.compose.foundation.gestures.detectTapGestures

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.BookAudioSummary
import io.github.caocaochan.hanstat.readerbridge.LibraryStatsReport
import io.github.caocaochan.hanstat.readerbridge.ReadingPathResult
import io.github.caocaochan.hanstat.readerbridge.WideWord
import io.github.caocaochan.hanstat.readerbridge.formatWidespreadUnknown
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal enum class ShelfColumnCategory(val label: String) {
    Core("Core"),
    Vocabulary("Vocabulary & Coverage"),
    ReadingProgress("Reading Progress"),
}

internal enum class ShelfSort(val label: String) {
    Recent("Recently opened"),
    Title("Title"),
    Language("Language"),
    Coverage("Coverage"),
    Difficulty("Difficulty"),
    WritingStyle("Writing style"),
    Progress("Reading progress"),
    Characters("Characters"),
    Words("Words"),
    UniqueWords("Unique words"),
    UniqueChars("Unique characters"),
    Words98("Words for 98%"),
    KnownUnique("Known unique words"),
    UnknownWords("Unknown words"),
    UnknownDensity("Unknown / 1k chars"),
    KnownChars("Known unique chars"),
    EstTime("Est. reading time"),
    TimeLeft("Time left"),
    TimeRead("Time read"),
    CharsRead("Characters read"),
    TimeListened("Time listened"),
    Speed("Reading speed"),
    Sessions("Sessions"),
    DaysRead("Days read"),
    FirstRead("First read"),
    LastRead("Last read"),
    Finished("Finished"),
    DateRead("Date read"),
    Analysed("Analysed"),
    Series("Series"),
    Author("Author"),
    Format("Format"),
    Segmenter("Segmenter"),
    Sections("Sections"),
    ReadStatus("Read status"),
}

internal enum class ShelfColumn(val label: String, val category: ShelfColumnCategory) {
    // Core (12 + Title)
    Title("Book", ShelfColumnCategory.Core),
    Language("Language", ShelfColumnCategory.Core),
    Characters("Characters", ShelfColumnCategory.Core),
    Words("Words", ShelfColumnCategory.Core),
    UniqueWords("Unique words", ShelfColumnCategory.Core),
    UniqueChars("Unique characters", ShelfColumnCategory.Core),
    EstTime("Est. reading time", ShelfColumnCategory.Core),
    Series("Series", ShelfColumnCategory.Core),
    Author("Author", ShelfColumnCategory.Core),
    Format("Format", ShelfColumnCategory.Core),
    Sections("Sections", ShelfColumnCategory.Core),
    Segmenter("Segmenter", ShelfColumnCategory.Core),
    Analysed("Analysed", ShelfColumnCategory.Core),
    // Vocabulary & Coverage (8)
    Coverage("Known %", ShelfColumnCategory.Vocabulary),
    Difficulty("Difficulty", ShelfColumnCategory.Vocabulary),
    WritingStyle("Writing style", ShelfColumnCategory.Vocabulary),
    Words98("Words for 98%", ShelfColumnCategory.Vocabulary),
    KnownUnique("Known unique words", ShelfColumnCategory.Vocabulary),
    UnknownWords("Unknown words", ShelfColumnCategory.Vocabulary),
    UnknownDensity("Unknown / 1k chars", ShelfColumnCategory.Vocabulary),
    KnownChars("Known unique chars", ShelfColumnCategory.Vocabulary),
    // Reading Progress (13)
    ReadStatus("Read", ShelfColumnCategory.ReadingProgress),
    Progress("Progress", ShelfColumnCategory.ReadingProgress),
    TimeLeft("Time left", ShelfColumnCategory.ReadingProgress),
    TimeRead("Time read", ShelfColumnCategory.ReadingProgress),
    CharsRead("Characters read", ShelfColumnCategory.ReadingProgress),
    TimeListened("Time listened", ShelfColumnCategory.ReadingProgress),
    Speed("Reading speed", ShelfColumnCategory.ReadingProgress),
    Sessions("Sessions", ShelfColumnCategory.ReadingProgress),
    DaysRead("Days read", ShelfColumnCategory.ReadingProgress),
    FirstRead("First read", ShelfColumnCategory.ReadingProgress),
    LastRead("Last read", ShelfColumnCategory.ReadingProgress),
    Finished("Finished", ShelfColumnCategory.ReadingProgress),
    DateRead("Date read", ShelfColumnCategory.ReadingProgress),
}

internal enum class LibraryTool(val title: String) {
    Tools("Library tools"), Path("Reading path"), Catalogues("Catalogues"), Audio("Book audio"),
}

@Composable
internal fun ShelfToolsPreview(
    sort: ShelfSort,
    sortAscending: Boolean = false,
    columns: Set<ShelfColumn>,
    customColumns: CustomColumnsState,
    onSort: (ShelfSort) -> Unit,
    onToggleSortDirection: (() -> Unit)? = null,
    onColumns: (ShelfColumn, Boolean) -> Unit,
    onAddCustomColumn: (String, CustomColumnType) -> Unit,
    onToggleCustomColumn: (String, Boolean) -> Unit,
    onRenameCustomColumn: ((String, String) -> Unit)? = null,
    onMoveCustomColumn: ((String, Int) -> Unit)? = null,
    onDeleteCustomColumn: (String) -> Unit,
    lastDeletedColumnName: String? = null,
    onUndoDeleteCustomColumn: (() -> Unit)? = null,
    showSampleBooks: Boolean,
    hasImportedBooks: Boolean,
    onShowSampleBooks: (Boolean) -> Unit,
    largeShelf: Boolean,
    loadingSamples: Boolean,
    onLargeShelf: (Boolean) -> Unit,
    onAutoDetectSeries: (suspend () -> Int)? = null,
    onOpen: (LibraryTool) -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    var seriesStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var newColumnName by rememberSaveable { mutableStateOf("") }
    var newColumnType by rememberSaveable { mutableStateOf(CustomColumnType.Text) }
    var renamingColumnId by rememberSaveable { mutableStateOf<String?>(null) }
    var renameDraft by rememberSaveable { mutableStateOf("") }
    var deletingColumnId by rememberSaveable { mutableStateOf<String?>(null) }
    PreviewPanel {
        ActionRow("Book audio", "Import or export .hbook packages and offline audio", Glyph.Audiobook) { onOpen(LibraryTool.Audio) }
        if (onAutoDetectSeries != null && hasImportedBooks) {
            ActionRow(
                "Auto-detect series & volumes",
                "Fill series and volume numbers from book titles",
                Glyph.Autofill,
            ) {
                scope.launch {
                    val count = onAutoDetectSeries()
                    seriesStatus = if (count > 0) {
                        "Detected series for $count book${if (count == 1) "" else "s"}."
                    } else {
                        "No new series titles detected."
                    }
                }
            }
            seriesStatus?.let { OperationStatus(it, failed = false) }
        }
        if (BuildConfig.SAMPLE_BOOKS && hasImportedBooks) {
            AnalysisCheckRow(
                "Show sample books",
                "Include the 3 built-in preview books in Library and Home",
                showSampleBooks,
                onShowSampleBooks,
            )
        }
        if (BuildConfig.SAMPLE_BOOKS) {
            AnalysisCheckRow(
                "Include large sample shelf",
                if (loadingSamples) "Preparing sample books…" else "$LargeShelfSize books including a large volume",
                largeShelf,
                onLargeShelf,
            )
        }
        HorizontalDivider()
        YeduDropdown(
            label = "Sort books",
            options = ShelfSort.entries.map { it.label },
            selected = sort.label,
            onSelect = { label -> onSort(ShelfSort.entries.first { it.label == label }) },
        )
        if (onToggleSortDirection != null) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Direction", color = p.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                FilterChip(
                    selected = sortAscending,
                    onClick = { if (!sortAscending) onToggleSortDirection() },
                    label = { Text("Ascending") },
                    trailingIcon = { Symbol(Glyph.ArrowUp, if (sortAscending) p.accentText else p.muted, 15) },
                )
                FilterChip(
                    selected = !sortAscending,
                    onClick = { if (sortAscending) onToggleSortDirection() },
                    label = { Text("Descending") },
                    trailingIcon = { Symbol(Glyph.ArrowDown, if (!sortAscending) p.accentText else p.muted, 15) },
                )
            }
        }
        SectionHeading("Shelf columns (${columns.size} / ${ShelfColumn.entries.size})")
        ShelfColumnCategory.entries.forEach { cat ->
            Text(
                cat.label,
                color = p.muted,
                style = MaterialTheme.typography.labelMedium,
                modifier = Modifier.padding(top = 6.dp),
            )
            ShelfColumn.entries.filter { it.category == cat }.forEach { column ->
                AnalysisCheckRow(column.label, null, column in columns) { enabled -> onColumns(column, enabled) }
            }
        }
        HorizontalDivider()
        SectionHeading("Custom columns")
        if (lastDeletedColumnName != null && onUndoDeleteCustomColumn != null) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(p.surface)
                    .border(1.dp, p.border, RoundedCornerShape(10.dp))
                    .padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Deleted “$lastDeletedColumnName”",
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.bodySmall,
                    color = p.text,
                )
                TextButton(onClick = onUndoDeleteCustomColumn) { Text("Undo") }
            }
        }
        if (customColumns.columns.isEmpty()) {
            Text("Add your own fields (Text, Number, Yes/No, Rating, or Date) to track notes, authors, or genres per book.", color = p.muted)
        } else {
            customColumns.columns.forEachIndexed { idx, col ->
                Column(
                    Modifier
                        .fillMaxWidth()
                        .pageGroup()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.mantle)
                        .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
                        .padding(start = 8.dp, end = 4.dp, bottom = 4.dp),
                ) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            AnalysisCheckRow(col.name, col.type.label, col.showOnShelf) { enabled ->
                                onToggleCustomColumn(col.id, enabled)
                            }
                        }
                        GlyphButton(Glyph.Delete, "Delete ${col.name}") { deletingColumnId = col.id }
                    }
                    if (onMoveCustomColumn != null || onRenameCustomColumn != null) {
                        Row(
                            Modifier.fillMaxWidth().padding(start = 6.dp, end = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            if (onMoveCustomColumn != null) {
                                TextButton(
                                    enabled = idx > 0,
                                    onClick = { onMoveCustomColumn(col.id, -1) },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                ) {
                                    Symbol(Glyph.ArrowUp, if (idx > 0) p.accentText else p.muted.copy(alpha = 0.45f), 15)
                                    Spacer(Modifier.width(4.dp))
                                    Text("Move up")
                                }
                                TextButton(
                                    enabled = idx < customColumns.columns.lastIndex,
                                    onClick = { onMoveCustomColumn(col.id, 1) },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                ) {
                                    Symbol(Glyph.ArrowDown, if (idx < customColumns.columns.lastIndex) p.accentText else p.muted.copy(alpha = 0.45f), 15)
                                    Spacer(Modifier.width(4.dp))
                                    Text("Move down")
                                }
                            }
                            if (onRenameCustomColumn != null) {
                                TextButton(
                                    onClick = {
                                        renamingColumnId = col.id
                                        renameDraft = col.name
                                    },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                                ) { Text("Rename") }
                            }
                        }
                    }
                }
            }
        }
        val renameTarget = customColumns.columns.firstOrNull { it.id == renamingColumnId }
        if (renameTarget != null && onRenameCustomColumn != null) {
            val trimmed = renameDraft.trim()
            val nameTaken = customColumns.columns.any { it.id != renameTarget.id && it.name.equals(trimmed, ignoreCase = true) }
            AlertDialog(
                onDismissRequest = { renamingColumnId = null },
                title = { Text("Rename custom column") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedTextField(
                            value = renameDraft,
                            onValueChange = { renameDraft = it },
                            label = { Text("Column name") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (nameTaken) {
                            Text("A column with that name already exists.", color = p.red, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                },
                confirmButton = {
                    TextButton(
                        enabled = trimmed.isNotEmpty() && !nameTaken,
                        onClick = {
                            onRenameCustomColumn(renameTarget.id, trimmed)
                            renamingColumnId = null
                        },
                    ) { Text("Save") }
                },
                dismissButton = {
                    TextButton(onClick = { renamingColumnId = null }) { Text("Cancel") }
                },
            )
        }
        val deleteTarget = customColumns.columns.firstOrNull { it.id == deletingColumnId }
        if (deleteTarget != null) {
            AlertDialog(
                onDismissRequest = { deletingColumnId = null },
                title = { Text("Delete “${deleteTarget.name}”?") },
                text = { Text("Removes this custom column and all values saved for it on your books.") },
                confirmButton = {
                    TextButton(onClick = {
                        deletingColumnId = null
                        onDeleteCustomColumn(deleteTarget.id)
                    }) { Text("Delete", color = p.red) }
                },
                dismissButton = {
                    TextButton(onClick = { deletingColumnId = null }) { Text("Cancel") }
                },
            )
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
    onActivity: (() -> Unit)?,
    selectedLang: BookLanguage = BookLanguage.Simplified,
) {
    val p = LocalYedu.current
    val lang = selectedLang
    val langCode = lang.dictCode
    val isKorean = lang == BookLanguage.Korean
    val importedInLang = remember(offlineLibrary.books, langCode) {
        offlineLibrary.books.filter { it.language.dictCode == langCode }
    }
    val selected = remember(books, langCode, importedInLang) {
        if (importedInLang.isNotEmpty()) {
            books.filter { it.imported != null && it.language.dictCode == langCode }
        } else {
            books.filter { it.language.dictCode == langCode }
        }
    }
    val reading = remember(selected) { selected.filter { it.imported?.read != true && it.progress in 1..99 } }
    val vocabVersion = offlineLibrary.vocabVersion
    // Analyses any book not yet analysed, then counts (shared with the desktop's Library › Stats).
    val report by produceState<LibraryStatsReport?>(null, importedInLang, lang, vocabVersion) {
        value = if (importedInLang.isEmpty()) null else offlineLibrary.computeCollection(lang)
    }
    val analyzing = offlineLibrary.analysisProgress
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var showTopUnknown by rememberSaveable(langCode) { mutableStateOf(false) }
    var showAllLengths by rememberSaveable(langCode) { mutableStateOf(false) }
    var widespreadExportStatus by rememberSaveable(langCode) { mutableStateOf<String?>(null) }
    var pendingWidespreadExport by remember { mutableStateOf<List<WideWord>>(emptyList()) }
    var pendingWidespreadCsv by remember { mutableStateOf(false) }
    fun performWidespreadExport(uri: Uri) {
        val words = pendingWidespreadExport
        val asCsv = pendingWidespreadCsv
        if (words.isEmpty()) {
            widespreadExportStatus = "No words to export."
            return
        }
        scope.launch {
            val res = withContext(Dispatchers.IO) {
                runCatching {
                    val body = formatWidespreadUnknown(words, asCsv)
                    context.contentResolver.openOutputStream(uri)?.use { out ->
                        out.write(body.toByteArray(Charsets.UTF_8))
                    } ?: throw IOException("Could not write to the selected file.")
                    words.size
                }
            }
            widespreadExportStatus = res.fold(
                onSuccess = {
                    "Exported ${formatCount(it)} widespread unknown ${if (it == 1) "word" else "words"}."
                },
                onFailure = { it.localizedMessage ?: "Export failed." },
            )
        }
    }
    val widespreadCsvExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri: Uri? ->
        if (uri != null) performWidespreadExport(uri)
    }
    val widespreadTxtExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri: Uri? ->
        if (uri != null) performWidespreadExport(uri)
    }
    fun launchWidespreadExport(words: List<WideWord>, asCsv: Boolean) {
        widespreadExportStatus = null
        pendingWidespreadExport = words
        pendingWidespreadCsv = asCsv
        val stem = if (langCode == "zh") "widespread-unknown-words" else "$langCode-widespread-unknown-words"
        val ext = if (asCsv) "csv" else "txt"
        try {
            if (asCsv) widespreadCsvExporter.launch("$stem.$ext") else widespreadTxtExporter.launch("$stem.$ext")
        } catch (_: ActivityNotFoundException) {
            widespreadExportStatus = "No Android file picker is available."
        }
    }
    val dayStartHour = offlineLibrary.trackerSettings.dayStartHour
    val readBooksInLang = remember(offlineLibrary.vocabulary.readBooks, langCode, dayStartHour) {
        offlineLibrary.vocabulary.readBooks
            .filter { it.lang == langCode }
            .map { b ->
                if (b.finished == null && b.markedAt > 0L) b.copy(finished = localReadingDayEpoch(dayStartHour, b.markedAt)) else b
            }
            .sortedByDescending { it.finished ?: it.started }
    }
    val booksById = remember(books) { books.associateBy { it.id } }
    val collectionStyleRatings = remember(offlineLibrary.statsVersion) { offlineLibrary.loadBookStyleRatingInfos() }

    PagedLazyColumn(
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (analyzing != null) {
                    Text(analyzing, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Metric(selected.size.toString(), "Books", Modifier.weight(1f))
                    Metric(formatCount(selected.sumOf { it.chapters.size }), "Chapters", Modifier.weight(1f))
                    Metric(selected.count { it.isCompleted }.toString(), "Finished", Modifier.weight(1f))
                }
                if (importedInLang.isNotEmpty()) {
                    val s = report
                    if (s == null) {
                        Text("Computing collection statistics…", color = p.muted)
                    } else if (s.books > 0u) {
                        val chars = lang.countUnitPlural.replaceFirstChar { it.uppercase() }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Metric(formatCompactCount(s.charsTotal.toLong()), chars, Modifier.weight(1f))
                            if (!lang.isLatin) Metric(formatCount(s.charsUnique.toInt()), "Unique ${chars.lowercase()}", Modifier.weight(1f))
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Metric(formatCompactCount(s.running.toLong()), "Total words", Modifier.weight(1f))
                            Metric(formatCount(s.vocab.toInt()), "Unique words", Modifier.weight(1f))
                        }
                        val cpm = (offlineLibrary.trackerSettings.manualCpm(lang).takeIf { it > 0 }
                            ?: offlineLibrary.measuredCpmByLang[lang.dictCode]
                            ?: offlineLibrary.trackerSettings.fallbackSpeed(lang)).coerceAtLeast(30)
                        val estTotalSecs = ((s.charsTotal.toDouble() / cpm.toDouble()) * 60.0).roundToInt()
                        val longestBookEntry = importedInLang.mapNotNull { b ->
                            offlineLibrary.shelfSummaries[b.id]?.let { b to it }
                        }.maxByOrNull { it.second.totalCharacters }
                        val readCharsTotal = importedInLang.sumOf { b ->
                            val len = offlineLibrary.shelfSummaries[b.id]?.totalCharacters?.toLong() ?: 0L
                            if (b.read) len else (len * (booksById[b.id]?.progress ?: 0)) / 100L
                        }
                        val colReadPct = if (s.charsTotal > 0uL) (readCharsTotal.toDouble() * 100.0 / s.charsTotal.toDouble()) else 0.0
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Metric(formatReadingDuration(estTotalSecs), "Est. reading time", Modifier.weight(1f))
                            Metric("%.1f%%".format(colReadPct), "Collection read", Modifier.weight(1f), p.tealText)
                        }
                        longestBookEntry?.let { (lb, ls) ->
                            Text(
                                "Longest book: ${lb.title} (${formatCompactCount(ls.totalCharacters.toLong())} ${chars.lowercase()})",
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                                maxLines = 1,
                                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                            )
                        }
                        val styleRatings = remember(offlineLibrary.statsVersion) { offlineLibrary.loadBookStyleRatingInfos() }
                        val diffCounts = remember(importedInLang, offlineLibrary.shelfSummaries, styleRatings) {
                            val counts = IntArray(BookDifficultyBand.entries.size)
                            importedInLang.forEach { b ->
                                val cov = offlineLibrary.shelfSummaries[b.id]?.coveragePercent
                                val band = effectiveDifficultyBand(cov, styleRatings[b.id]?.styleOffset ?: 0.0)
                                if (band != null) counts[band.ordinal]++
                            }
                            counts
                        }
                        val totalDiff = diffCounts.sum()
                        if (totalDiff > 0) {
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text("5-band difficulty (style-adjusted)", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                                Row(Modifier.fillMaxWidth().height(12.dp).clip(RoundedCornerShape(6.dp))) {
                                    BookDifficultyBand.entries.forEach { band ->
                                        val c = diffCounts[band.ordinal]
                                        if (c > 0) {
                                            androidx.compose.foundation.layout.Box(
                                                Modifier
                                                    .weight(c.toFloat() / totalDiff.toFloat())
                                                    .height(12.dp)
                                                    .background(difficultyBandColor(band)),
                                            )
                                        }
                                    }
                                }
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    BookDifficultyBand.entries.forEach { band ->
                                        val c = diffCounts[band.ordinal]
                                        if (c > 0) {
                                            Text("${band.label}: $c", style = MaterialTheme.typography.labelSmall, color = difficultyBandColor(band))
                                        }
                                    }
                                }
                            }
                        }
                        val uniquePct = if (s.vocab > 0uL) s.knownWords.toDouble() * 100.0 / s.vocab.toDouble() else 0.0
                        Text(
                            "${"%.1f".format(s.knownRunning)}% of running words known (${formatCount(s.knownWords.toInt())} of ${formatCount(s.vocab.toInt())} unique words, ${"%.1f".format(uniquePct)}%)",
                            style = MaterialTheme.typography.titleSmall,
                        )
                        ProgressLine((s.knownRunning / 100.0).toFloat().coerceIn(0f, 1f), p.teal, Modifier.fillMaxWidth())
                        if (s.charsUnique > 0uL) {
                            Metric(
                                "%.1f%%".format(s.charsKnown.toDouble() * 100.0 / s.charsUnique.toDouble()),
                                "${chars} known (${formatCount(s.charsKnown.toInt())} of ${formatCount(s.charsUnique.toInt())})",
                            )
                        }
                        if (s.books > 1u) {
                            val oneBook = s.spread.firstOrNull { it.label == "1" }?.words ?: 0uL
                            Text(
                                "${formatCount(oneBook.toInt())} words in only 1 book · ${formatCount(s.inEveryBook.toInt())} in every book",
                                color = p.muted, style = MaterialTheme.typography.bodySmall,
                            )
                        }
                        CoverageNeeds("Words", s.coverAt)
                        if (s.charsUnique > 0uL) CoverageNeeds(chars, s.charsCoverAt)
                        if (s.curve.size > 1) LibraryCoverageCurve(s.curve, s.vocab, s.coverAt)
                        if (s.books > 1u) WordSpreadChart(s.spread)
                        if (s.widespread.isNotEmpty()) {
                            TextButton(onClick = { showTopUnknown = !showTopUnknown }) {
                                Text(
                                    if (showTopUnknown) "Hide unknown words in the most books"
                                    else "Unknown words in the most books (${formatCount(s.unknownWords.toInt())} unknown)",
                                )
                            }
                        }
                    }
                }
                if (onActivity != null) ActionRow("Reading activity", glyph = Glyph.ReadingLog, onClick = onActivity)
                CollectionImageExport(lang.groupLabel, selected, report, offlineLibrary.shelfSummaries)
            }
        }
        val wide = report?.widespread
        if (showTopUnknown && wide != null) {
            if (wide.isNotEmpty()) {
                item(key = "wide/export") {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            OutlinedButton(onClick = { launchWidespreadExport(wide, true) }) {
                                Symbol(Glyph.Export, p.accentText, 16)
                                Spacer(Modifier.width(6.dp))
                                Text("Export .csv")
                            }
                            OutlinedButton(onClick = { launchWidespreadExport(wide, false) }) {
                                Symbol(Glyph.Export, p.accentText, 16)
                                Spacer(Modifier.width(6.dp))
                                Text("Export .txt")
                            }
                        }
                        widespreadExportStatus?.let {
                            Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
            items(wide, key = { "wide/${it.word}" }) { row ->
                val detail = buildList {
                    add("${formatCount(row.books.toInt())} book${if (row.books == 1u) "" else "s"}")
                    add("${formatCount(row.count.toInt())}×")
                    addAll(row.levels.take(2))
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
                    TextButton(onClick = { offlineLibrary.setWordKnown(row.word, lang, true) }) {
                        Text("Mark known")
                    }
                }
            }
        }
        // Desktop "Book lengths": longest first, coloured by how hard each is now.
        val lengths = importedInLang.mapNotNull { b ->
            offlineLibrary.shelfSummaries[b.id]?.takeIf { it.totalCharacters > 0u }?.let { b to it }
        }.sortedByDescending { it.second.totalCharacters }
        if (lengths.isNotEmpty()) {
            item(key = "lengths/head") {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SectionHeading("Book lengths (${if (isKorean) "Hangul syllables" else lang.countUnitPlural})")
                    Text("Longest first, coloured by how hard each is now", color = p.muted, style = MaterialTheme.typography.bodySmall)
                    Text(
                        "Easy 98%+ · Moderate 95% · Challenging 90% · Hard 80% · Very hard",
                        color = p.muted, style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
            val longest = lengths.first().second.totalCharacters.toFloat()
            items(lengths.take(if (showAllLengths) lengths.size else 20), key = { "len/${it.first.id}" }) { (b, s) ->
                val band = effectiveDifficultyBand(s.coveragePercent, collectionStyleRatings[b.id]?.styleOffset ?: 0.0)
                val colour = if (band != null) difficultyBandColor(band) else p.muted
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(b.title, Modifier.width(110.dp), maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                    ProgressLine(s.totalCharacters.toFloat() / longest, colour, Modifier.weight(1f))
                    Text(
                        formatCompactCount(s.totalCharacters.toLong()),
                        Modifier.width(52.dp),
                        style = MaterialTheme.typography.bodySmall,
                        textAlign = androidx.compose.ui.text.style.TextAlign.End,
                    )
                }
            }
            item(key = "lengths/scatter") { LengthDifficultyChart(lengths, lang) { b -> books.firstOrNull { it.id == b }?.let(onOpenBook) } }
            if (lengths.size > 20) {
                item(key = "lengths/more") {
                    TextButton(onClick = { showAllLengths = !showAllLengths }) {
                        Text(if (showAllLengths) "Show fewer" else "Show all ${lengths.size}")
                    }
                }
            }
        }
        if (readBooksInLang.isNotEmpty()) {
            val totalReadChars = readBooksInLang.sumOf { rb ->
                rb.han.takeIf { it > 0L } ?: offlineLibrary.shelfSummaries[rb.bookId]?.totalCharacters?.toLong() ?: 0L
            }
            val learnedUnique = offlineLibrary.vocabulary.learnedWords(langCode).toSet().size
            item(key = "booksread/head") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeading("Books read")
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(formatCount(readBooksInLang.size), "Finished", Modifier.weight(1f), p.tealText)
                        if (totalReadChars > 0L) {
                            Metric(formatCompactCount(totalReadChars), lang.countUnitPlural.replaceFirstChar { it.uppercase() }, Modifier.weight(1f))
                        }
                        if (learnedUnique > 0) {
                            Metric(formatCount(learnedUnique), "Words learned", Modifier.weight(1f))
                        }
                    }
                }
            }
            items(readBooksInLang, key = { "read/${it.bookId}" }) { rb ->
                val shelfBook = booksById[rb.bookId]
                val fmt = remember { java.time.format.DateTimeFormatter.ofPattern("d MMM yyyy") }
                val dateStr = when {
                    rb.started != null && rb.finished != null && rb.started != rb.finished ->
                        "${fmt.format(java.time.LocalDate.ofEpochDay(rb.started))} – ${fmt.format(java.time.LocalDate.ofEpochDay(rb.finished))}"
                    rb.finished != null -> fmt.format(java.time.LocalDate.ofEpochDay(rb.finished))
                    rb.started != null -> fmt.format(java.time.LocalDate.ofEpochDay(rb.started))
                    else -> null
                }
                val chars = rb.han.takeIf { it > 0L } ?: offlineLibrary.shelfSummaries[rb.bookId]?.totalCharacters?.toLong() ?: 0L
                val detail = listOfNotNull(
                    dateStr,
                    chars.takeIf { it > 0L }?.let { "${formatCompactCount(it)} ch" },
                    when {
                        rb.noWords -> "No words added"
                        rb.words.isNotEmpty() -> "${formatCount(rb.words.size)} words"
                        else -> null
                    },
                ).joinToString(" · ").ifBlank { "Marked as read" }
                ActionRow(
                    title = rb.title,
                    detail = detail,
                    glyph = Glyph.Confirm,
                    showChevron = shelfBook != null,
                    onClick = shelfBook?.let { b -> { onOpenBook(b) } },
                )
            }
        }
        item { SectionHeading("In progress") }
        if (reading.isEmpty()) item { Text("No books in progress", color = p.muted) }
        items(reading, key = { it.id }) { book ->
            ActionRow(book.title, "${book.progress}% read", Glyph.Library) { onOpenBook(book) }
        }
    }
}

/** "Words for 80% · 90% · 95% · 98%" of the running text (desktop "Words for 98%"). */
/** The cover of a book in a list row. Without one an icon takes its width: a title tile is unreadable this small. */
@Composable
private fun SmallCover(book: LibraryBook) {
    val file = book.imported?.coverFile
    val there by produceState(file != null, file) {
        value = withContext(Dispatchers.IO) { file?.isFile == true }
    }
    if (there) Cover(book, Modifier.width(36.dp))
    else Box(Modifier.width(36.dp), Alignment.Center) { Symbol(Glyph.Library, LocalYedu.current.accent, 21) }
}

@Composable
private fun CoverageNeeds(what: String, coverAt: List<ULong>) {
    if (coverAt.size < 4) return
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("${what} needed for this share of the text", style = MaterialTheme.typography.titleSmall)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            listOf(80, 90, 95, 98).forEachIndexed { i, pct ->
                Metric(formatCount(coverAt[i].toInt()), "$pct%", Modifier.weight(1f))
            }
        }
    }
}

/**
 * Desktop "Library coverage curve": the share of the running words that the n most frequent
 * words make up, n from 1 to every word, with the 95% and 98% points marked.
 */
@Composable
private fun LibraryCoverageCurve(
    curve: List<io.github.caocaochan.hanstat.readerbridge.CoveragePoint>,
    vocab: ULong,
    coverAt: List<ULong>,
) {
    val p = LocalYedu.current
    val measurer = androidx.compose.ui.text.rememberTextMeasurer()
    val axis = androidx.compose.ui.text.TextStyle(fontSize = 10.sp, color = p.muted)
    val total = vocab.toDouble().coerceAtLeast(1.0)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Library coverage curve", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Text("Share of the running words that the most frequent words make up", color = p.muted, style = MaterialTheme.typography.bodySmall)
        androidx.compose.foundation.Canvas(Modifier.fillMaxWidth().height(180.dp)) {
            val left = 30.dp.toPx()
            val bottom = size.height - 16.dp.toPx()
            fun x(words: Double) = (left + words / total * (size.width - left)).toFloat()
            fun y(pct: Double) = (bottom - pct / 100.0 * bottom).toFloat()
            listOf(0.0, 50.0, 80.0, 100.0).forEach { v ->
                gridLine(p, y(v), left, p.muted.copy(alpha = 0.25f), 1f)
                val m = measurer.measure("${v.toInt()}%", axis)
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset(0f, (y(v) - m.size.height / 2f).coerceIn(0f, size.height - m.size.height)))
            }
            listOf(0.0, total / 2, total).forEach { w ->
                val m = measurer.measure(formatCount(w.roundToInt()), axis)
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset((x(w) - m.size.width / 2f).coerceIn(left, size.width - m.size.width), bottom + 2.dp.toPx()))
            }
            val path = androidx.compose.ui.graphics.Path().apply {
                moveTo(x(0.0), y(0.0))
                curve.forEach { lineTo(x(it.words.toDouble()), y(it.percent)) }
            }
            drawPath(path, p.mauve, style = androidx.compose.ui.graphics.drawscope.Stroke(2.dp.toPx()))
            var lastLabelBottom = -1f
            listOf(2 to 95.0, 3 to 98.0).forEach { (i, pct) ->
                val w = coverAt.getOrNull(i)?.toDouble() ?: return@forEach
                drawCircle(p.mauve, 4.dp.toPx(), androidx.compose.ui.geometry.Offset(x(w), y(pct)))
                val m = measurer.measure("${pct.toInt()}%: ${formatCount(w.roundToInt())}", axis)
                var ly = (y(pct) + 4.dp.toPx()).coerceIn(0f, bottom - m.size.height)
                if (lastLabelBottom > 0f && ly < lastLabelBottom + 2.dp.toPx()) {
                    ly = (lastLabelBottom + 2.dp.toPx()).coerceAtMost(bottom - m.size.height)
                }
                lastLabelBottom = ly + m.size.height
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset((x(w) - m.size.width - 6.dp.toPx()).coerceAtLeast(left), ly))
            }
        }
    }
}

/** Desktop "How widely words are shared": unique words by the number of books they appear in. */
@Composable
private fun WordSpreadChart(buckets: List<io.github.caocaochan.hanstat.readerbridge.SpreadBucket>) {
    val p = LocalYedu.current
    val most = buckets.maxOfOrNull { it.words }?.coerceAtLeast(1uL) ?: return
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("How widely words are shared", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Text("Unique words by the number of books they appear in", color = p.muted, style = MaterialTheme.typography.bodySmall)
        buckets.forEach { b ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "${b.label} book${if (b.label == "1") "" else "s"}",
                    Modifier.width(84.dp),
                    style = MaterialTheme.typography.bodySmall,
                )
                ProgressLine((b.words.toFloat() / most.toFloat()).coerceIn(0f, 1f), p.accent, Modifier.weight(1f))
                Text(
                    formatCount(b.words.toInt()),
                    Modifier.width(64.dp),
                    style = MaterialTheme.typography.bodySmall,
                    textAlign = androidx.compose.ui.text.style.TextAlign.End,
                )
            }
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
    onOpenReader: ((LibraryBook) -> Unit)? = null,
    onMarkRead: ((ImportedBook) -> Unit)? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val defaultLang = remember(offlineLibrary.books) {
        BookLanguage.languageGroups.firstOrNull { g ->
            offlineLibrary.books.any { it.language.dictCode == g.dictCode && !it.read }
        } ?: BookLanguage.Simplified
    }
    var group by rememberSaveable { mutableStateOf(defaultLang.groupLabel) }
    var duChineseFilter by rememberSaveable { mutableStateOf(0) } // 0 = All, 1 = Hide DuChinese, 2 = Only DuChinese
    var showAdvanced by rememberSaveable { mutableStateOf(false) }
    var expandedBook by rememberSaveable { mutableStateOf<String?>(null) }
    var moreBook by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingExportBook by rememberSaveable { mutableStateOf<String?>(null) }
    var exportStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }

    val plan = offlineLibrary.readingPathPlan
    val lang = BookLanguage.languageGroups.firstOrNull { it.groupLabel == group } ?: BookLanguage.Simplified
    val langCode = lang.dictCode
    val studyFirst = plan.studyBeforeBook
    val excludedIds = plan.excluded(lang)
    val manualOrder = plan.manualOrder(lang)
    val targetLabel = if (plan.useFixedWords) "${plan.fixedWordsCount} words" else "${plan.targetPercent.roundToInt()}%"
    val allUnreadInLang = remember(offlineLibrary.books, langCode) {
        offlineLibrary.books.filter { it.language.dictCode == langCode && !it.read }
    }
    val unreadImported = remember(allUnreadInLang, excludedIds) {
        allUnreadInLang.filter { it.id !in excludedIds }
    }
    val excludedBooks = remember(allUnreadInLang, excludedIds) {
        allUnreadInLang.filter { it.id in excludedIds }
    }
    val booksById = remember(books) { books.associateBy { it.id } }
    val vocabVersion = offlineLibrary.vocabVersion
    val analyzing = offlineLibrary.analysisProgress

    val hasDuChineseInLang = remember(allUnreadInLang, offlineLibrary.catalogueEditions) {
        val dcIds = offlineLibrary.catalogueEditions.entries
            .filter { it.key.startsWith("duchinese:") }
            .mapTo(HashSet()) { it.value.bookId }
        allUnreadInLang.any { it.id in dcIds || it.title.contains("DuChinese", ignoreCase = true) }
    }
    val dcFilteredExcluded = remember(allUnreadInLang, duChineseFilter, offlineLibrary.catalogueEditions) {
        if (duChineseFilter == 0) emptySet()
        else {
            val dcIds = offlineLibrary.catalogueEditions.entries
                .filter { it.key.startsWith("duchinese:") }
                .mapTo(HashSet()) { it.value.bookId }
            allUnreadInLang.filter { b ->
                val isDc = b.id in dcIds || b.title.contains("DuChinese", ignoreCase = true)
                if (duChineseFilter == 1) isDc else !isDc
            }.mapTo(HashSet()) { it.id }
        }
    }
    val effectivePlan = remember(plan, lang, dcFilteredExcluded) {
        if (dcFilteredExcluded.isEmpty()) plan
        else plan.withExcluded(lang, plan.excluded(lang) + dcFilteredExcluded)
    }
    val realPath by produceState<ReadingPathResult?>(
        null, unreadImported, lang, effectivePlan, vocabVersion,
    ) {
        value = if (unreadImported.isEmpty()) {
            null
        } else {
            offlineLibrary.computeReadingPathFor(
                language = lang,
                plan = effectivePlan,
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
                    val tsv = offlineLibrary.exportReadingPathStudyTsv(lang, bookId, plan)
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

    val fallbackOrdered = remember(books, langCode, studyFirst, current?.id, allUnreadInLang) {
        if (allUnreadInLang.isNotEmpty()) emptyList()
        else books.filter { it.language.dictCode == langCode && it.progress < 100 }
            .sortedWith(compareByDescending<LibraryBook> { !studyFirst && it.id == current?.id }.thenByDescending { it.coverageValue() })
    }

    fun moveStepInManualOrder(currentIds: List<String>, index: Int, delta: Int) {
        val target = index + delta
        if (target !in currentIds.indices) return
        val next = currentIds.toMutableList()
        val item = next.removeAt(index)
        next.add(target, item)
        offlineLibrary.updateReadingPathPlan { it.withManualOrder(lang, next) }
    }

    PagedLazyColumn(
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            val activeLangCodes = remember(offlineLibrary.books, offlineLibrary.vocabulary, offlineLibrary.vocabVersion) {
                activeLanguageCodes(offlineLibrary.books, offlineLibrary.vocabulary, offlineLibrary.studiedLanguages)
            }
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                YeduLanguageDropdown(
                    label = "Reading language",
                    selected = lang,
                    onSelect = {
                        group = it.groupLabel
                        expandedBook = null
                    },
                    activeLangCodes = activeLangCodes,
                )
                if (hasDuChineseInLang) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(0 to "All books", 1 to "Hide DuChinese", 2 to "Only DuChinese").forEach { (code, lbl) ->
                            FilterChip(
                                selected = duChineseFilter == code,
                                onClick = { duChineseFilter = code },
                                label = { Text(lbl) },
                            )
                        }
                    }
                }
                AnalysisChoices(
                    "Plan",
                    listOf("Learn while reading", "Study before each book"),
                    if (studyFirst) "Study before each book" else "Learn while reading",
                ) { chosen ->
                    offlineLibrary.updateReadingPathPlan { it.copy(studyBeforeBook = chosen == "Study before each book") }
                    expandedBook = null
                }
                if (studyFirst) {
                    AnalysisChoices(
                        "Study goal",
                        listOf("Target coverage %", "Fixed words / book"),
                        if (plan.useFixedWords) "Fixed words / book" else "Target coverage %",
                    ) { chosen ->
                        offlineLibrary.updateReadingPathPlan { it.copy(useFixedWords = chosen == "Fixed words / book") }
                    }
                    if (plan.useFixedWords) {
                        var fixedDraft by remember(plan.fixedWordsCount) { mutableFloatStateOf(plan.fixedWordsCount.toFloat()) }
                        NumericSliderHeader(
                            label = "Words to study per book",
                            displayValue = "${fixedDraft.roundToInt()} words",
                            initialInput = "${fixedDraft.roundToInt()}",
                            rangeHint = "10–5000 words",
                            min = 10f,
                            max = 5000f,
                            step = 10f,
                            allowDecimal = false,
                            onCommit = { v ->
                                fixedDraft = v
                                offlineLibrary.updateReadingPathPlan { it.copy(fixedWordsCount = v.roundToInt().coerceIn(10, 5000)) }
                            },
                        )
                        YeduSlider(
                            state = rememberSyncedSliderState(fixedDraft.coerceIn(50f, 1000f), 50f..1000f),
                            step = 25f,
                            onValueChange = { fixedDraft = (kotlin.math.round(it / 25f) * 25f).coerceIn(50f, 1000f) },
                            onValueChangeFinished = {
                                offlineLibrary.updateReadingPathPlan { it.copy(fixedWordsCount = fixedDraft.roundToInt().coerceIn(10, 5000)) }
                            },
                        )
                    } else {
                        var targetDraft by remember(plan.targetPercent) { mutableFloatStateOf(plan.targetPercent) }
                        NumericSliderHeader(
                            label = "Target coverage",
                            displayValue = "${targetDraft.roundToInt()}%",
                            initialInput = "${targetDraft.roundToInt()}",
                            rangeHint = "50–100%",
                            min = 50f,
                            max = 100f,
                            step = 1f,
                            allowDecimal = false,
                            onCommit = { v ->
                                targetDraft = v
                                offlineLibrary.updateReadingPathPlan { it.copy(targetPercent = v.coerceIn(50f, 100f)) }
                            },
                        )
                        YeduSlider(
                            state = rememberSyncedSliderState(targetDraft.coerceIn(50f, 100f), 50f..100f),
                            onValueChange = { targetDraft = kotlin.math.round(it).coerceIn(50f, 100f) },
                            onValueChangeFinished = {
                                offlineLibrary.updateReadingPathPlan { it.copy(targetPercent = targetDraft.coerceIn(50f, 100f)) }
                            },
                        )
                    }
                } else if (allUnreadInLang.isNotEmpty()) {
                    AnalysisChoices("Learn words met at least", listOf("5×", "10×", "15×", "20×"), "${plan.minMeetings}×") { chosen ->
                        val v = chosen.removeSuffix("×").toIntOrNull() ?: 10
                        offlineLibrary.updateReadingPathPlan { it.copy(minMeetings = v) }
                    }
                    var retDraft by remember(plan.retentionPercent) { mutableFloatStateOf(plan.retentionPercent.toFloat()) }
                    NumericSliderHeader(
                        label = "Share retained per book",
                        displayValue = "${retDraft.roundToInt()}%",
                        initialInput = "${retDraft.roundToInt()}",
                        rangeHint = "10–100%",
                        min = 10f,
                        max = 100f,
                        step = 5f,
                        allowDecimal = false,
                        onCommit = { v ->
                            retDraft = v
                            offlineLibrary.updateReadingPathPlan { it.copy(retentionPercent = v.roundToInt().coerceIn(10, 100)) }
                        },
                    )
                    YeduSlider(
                        state = rememberSyncedSliderState(retDraft.coerceIn(10f, 100f), 10f..100f),
                        step = 5f,
                        onValueChange = { retDraft = (kotlin.math.round(it / 5f) * 5f).coerceIn(10f, 100f) },
                        onValueChangeFinished = {
                            offlineLibrary.updateReadingPathPlan { it.copy(retentionPercent = retDraft.roundToInt().coerceIn(10, 100)) }
                        },
                    )
                }

                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextButton(onClick = { showAdvanced = !showAdvanced }) {
                        Text(if (showAdvanced) "Hide path options" else "Optimisation & series options")
                    }
                    if (manualOrder.isNotEmpty()) {
                        TextButton(onClick = {
                            offlineLibrary.updateReadingPathPlan { it.withManualOrder(lang, emptyList()) }
                        }) { Text("Auto order") }
                    }
                }

                val used = plan.reinforced(lang)
                FilterChip(used != null, {
                    offlineLibrary.vocabularyHistory = lang to progressStart(null, "tab" to "Reinforce")
                }, label = { Text(if (used != null) "Repeats words from the last ${used.days} days" else "Repeat recently learned words…") })

                if (showAdvanced) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .pageGroup()
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.mantle)
                            .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(14.dp))
                            .padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        AnalysisChoices(
                            "Optimise",
                            listOf("Peak (smoothest step)", "Total (fewest words/lookups)"),
                            if (plan.optimizeTotal) "Total (fewest words/lookups)" else "Peak (smoothest step)",
                        ) { chosen ->
                            offlineLibrary.updateReadingPathPlan { it.copy(optimizeTotal = chosen.startsWith("Total")) }
                        }
                        AnalysisCheckRow(
                            "Keep series together",
                            "Read each series' volumes consecutively (series always stay in volume order)",
                            plan.keepSeries,
                        ) { keep -> offlineLibrary.updateReadingPathPlan { it.copy(keepSeries = keep) } }
                        if (studyFirst) {
                            AnalysisCheckRow(
                                "Count incidental learning while reading",
                                "Words met ${plan.minMeetings}×+ in a book carry into later books",
                                plan.incidentalLearning,
                            ) { inc -> offlineLibrary.updateReadingPathPlan { it.copy(incidentalLearning = inc) } }
                            var laDraft by remember(plan.lookahead) { mutableFloatStateOf(plan.lookahead) }
                            NumericSliderHeader(
                                label = "Future-book lookahead",
                                displayValue = String.format(java.util.Locale.US, "%.1f×", laDraft),
                                initialInput = String.format(java.util.Locale.US, "%.1f", laDraft),
                                rangeHint = "0.0–5.0× (default 2.0×)",
                                min = 0f,
                                max = 5f,
                                step = 0.5f,
                                allowDecimal = true,
                                small = true,
                                onCommit = { v ->
                                    laDraft = v.coerceIn(0f, 5f)
                                    offlineLibrary.updateReadingPathPlan { it.copy(lookahead = laDraft) }
                                },
                            )
                            YeduSlider(
                                state = rememberSyncedSliderState(laDraft.coerceIn(0f, 5f), 0f..5f),
                                onValueChange = { laDraft = (kotlin.math.round(it * 4f) / 4f).coerceIn(0f, 5f) },
                                onValueChangeFinished = {
                                    offlineLibrary.updateReadingPathPlan { it.copy(lookahead = laDraft.coerceIn(0f, 5f)) }
                                },
                            )
                        }
                    }
                }

                if (analyzing != null) {
                    Text(analyzing, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
                exportStatus?.let { OperationStatus(it, failed = exportFailed) }
            }
        }

        if (allUnreadInLang.isNotEmpty()) {
            val path = realPath
            if (unreadImported.isEmpty()) {
                item { Text("All unread books in this language are excluded below.", color = p.muted) }
            } else if (path == null) {
                item { Text("Computing reading path…", color = p.muted) }
            } else {
                val orderedIds = path.steps.map { it.bookId }
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        if (path.pathVocabTotal > 0u) {
                            val bookWord = if (path.steps.size == 1) "book" else "books"
                            Text(
                                "${path.steps.size} $bookWord · you know ${formatCount(path.pathVocabKnown.toInt())} of ${formatCount(path.pathVocabTotal.toInt())} distinct words on this path",
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            if (studyFirst) {
                                Metric(formatCount(path.totalWordsToStudy.toInt()), "Words to study", Modifier.weight(1f), p.accentText)
                                Metric(formatCount(path.peakWordsToStudy.toInt()), "Largest step", Modifier.weight(1f))
                                Metric(targetLabel, "Goal", Modifier.weight(1f), p.tealText)
                            } else {
                                Metric(String.format(java.util.Locale.US, "%.1f%%", path.minStepCoverage), "Hardest start", Modifier.weight(1f), p.accentText)
                                Metric("+${formatCount(path.totalWordsTaught.toInt())}", "Words learned", Modifier.weight(1f), p.tealText)
                                Metric(formatCompactCount(path.totalLookups.toLong()), "Lookups", Modifier.weight(1f))
                            }
                        }
                    }
                }
                itemsIndexed(path.steps, key = { _, step -> step.bookId }) { index, step ->
                    val book = booksById[step.bookId] ?: return@itemsIndexed
                    val pct = { v: Float -> "${v.roundToInt()}%" }
                    val more = listOfNotNull(
                        if (step.startedProgress > 0u) "Read so far" to "${step.startedProgress}%" else "Place on the path" to "#${index + 1}",
                        if (studyFirst) "Words to study" to formatCount(step.wordsToStudy.toInt()) else null,
                        if (studyFirst && step.gainedWords > 0u) "Known now" to pct(step.nowCoveragePercent) else null,
                        (if (studyFirst) "Known when you reach it" else "Known at the start") to pct(step.beforeCoveragePercent),
                        (if (studyFirst) "Known after studying" else "Known of the whole book") to pct(step.afterCoveragePercent),
                        if (studyFirst && step.gainedWords > 0u) "Words from earlier books" to "+${formatCount(step.gainedWords.toInt())}" else null,
                        if (!studyFirst || step.wordsTaught > 0u) "Words learned" to "+${formatCount(step.wordsTaught.toInt())}" else null,
                        if (!studyFirst && step.lookups > 0u) "Lookups" to formatCompactCount(step.lookups.toLong()) else null,
                        series[book.id]?.let { "Series" to it },
                    )
                    val moreOpen = moreBook == book.id
                    val styleRatings = remember(offlineLibrary.statsVersion) { offlineLibrary.loadBookStyleRatingInfos() }
                    val stepBand = effectiveDifficultyBand(
                        step.afterCoveragePercent,
                        styleRatings[book.id]?.styleOffset ?: 0.0,
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                ActionRow(book.title, showChevron = false, picture = { SmallCover(book) }) {
                                    if (studyFirst) {
                                        expandedBook = if (expandedBook == book.id) null else book.id
                                    } else {
                                        onOpenBook(book)
                                    }
                                }
                            }
                            GlyphButton(
                                Glyph.Info,
                                "Details of ${book.title}",
                                Modifier.semantics { stateDescription = if (moreOpen) "Open" else "Closed" },
                            ) { moreBook = if (moreOpen) null else book.id }
                        }
                        // Wraps when the buttons do not fit, so nothing takes width from the title.
                        FlowRow(
                            Modifier.fillMaxWidth().padding(start = 6.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            itemVerticalAlignment = Alignment.CenterVertically,
                        ) {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                if (stepBand != null) {
                                    StatusBadge(stepBand.label, accent = difficultyBandColor(stepBand))
                                }
                                if (onOpenReader != null) {
                                    androidx.compose.material3.OutlinedButton(
                                        onClick = { onOpenReader(book) },
                                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                                    ) { Text("Read") }
                                }
                                book.imported?.let { imp ->
                                    if (onMarkRead != null) {
                                        TextButton(
                                            onClick = { onMarkRead(imp) },
                                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                        ) { Text("Mark read") }
                                    }
                                }
                            }
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                if (path.steps.size > 1) {
                                    GlyphButton(
                                        Glyph.ArrowUp,
                                        "Move ${book.title} up",
                                        enabled = index > 0,
                                    ) { moveStepInManualOrder(orderedIds, index, -1) }
                                    GlyphButton(
                                        Glyph.ArrowDown,
                                        "Move ${book.title} down",
                                        enabled = index < path.steps.lastIndex,
                                    ) { moveStepInManualOrder(orderedIds, index, 1) }
                                }
                                GlyphButton(Glyph.Close, "Exclude ${book.title} from path") {
                                    offlineLibrary.updateReadingPathPlan {
                                        it.withExcluded(lang, it.excluded(lang) + book.id)
                                    }
                                }
                            }
                        }
                        if (moreOpen) {
                            Column(
                                Modifier
                                    .fillMaxWidth()
                                    .pageGroup()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(14.dp))
                                    .padding(horizontal = 14.dp, vertical = 10.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                more.forEach { (label, value) ->
                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                        Text(label, Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodyMedium)
                                        Text(
                                            value,
                                            Modifier.weight(1f),
                                            textAlign = androidx.compose.ui.text.style.TextAlign.End,
                                            style = MaterialTheme.typography.bodyMedium.tabular(),
                                        )
                                    }
                                }
                            }
                        }
                        if (studyFirst && expandedBook == book.id) {
                            Column(
                                Modifier
                                    .fillMaxWidth()
                                    .pageGroup()
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(14.dp))
                                    .padding(14.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                if (step.wordsToStudy == 0u) {
                                    Text("Already at or above $targetLabel coverage!", color = p.tealText)
                                } else {
                                    Text(
                                        "Top words to study before reading (${formatCount(step.wordsToStudy.toInt())} for $targetLabel)",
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
                                            TextButton(onClick = { offlineLibrary.setWordKnown(w.word, lang, true) }) {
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
                                                val safeGoal = targetLabel.replace(" ", "")
                                                exportLauncher.launch("${book.title.take(32).ifBlank { "book" }}-path-$safeGoal.tsv")
                                            } catch (_: ActivityNotFoundException) {
                                                pendingExportBook = null
                                                exportFailed = true
                                                exportStatus = "No Android file picker is available."
                                            }
                                        }) { Text("Export .tsv") }
                                        TextButton(onClick = { onOpenBook(book) }) { Text("Open book") }
                                        TextButton(onClick = {
                                            offlineLibrary.vocabularyHistory = book.language to progressStart(null, "tab" to "Prepare", "book" to book.id)
                                        }) { Text("Prepare") }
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
            if (excludedBooks.isNotEmpty()) {
                item(key = "excluded-header") {
                    Row(
                        Modifier.fillMaxWidth().padding(top = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Excluded from path (${excludedBooks.size})", style = MaterialTheme.typography.titleSmall, color = p.muted)
                        TextButton(onClick = {
                            offlineLibrary.updateReadingPathPlan { it.withExcluded(lang, emptySet()) }
                        }) { Text("Restore all") }
                    }
                }
                items(excludedBooks, key = { "excl-${it.id}" }) { exBook ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .pageGroup()
                            .clip(RoundedCornerShape(12.dp))
                            .background(p.mantle)
                            .border(1.dp, p.border.soft(0.5f), RoundedCornerShape(12.dp))
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(exBook.title, Modifier.weight(1f), color = p.muted)
                        TextButton(onClick = {
                            offlineLibrary.updateReadingPathPlan {
                                it.withExcluded(lang, it.excluded(lang) - exBook.id)
                            }
                        }) { Text("Include") }
                    }
                }
            }
        } else {
            if (fallbackOrdered.isEmpty()) item { Text("No unread books in this language", color = p.muted) }
            items(fallbackOrdered, key = { it.id }) { book ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ActionRow(book.title, listOfNotNull("${book.coverage} sample coverage", series[book.id]).joinToString(" · "), Glyph.Library) {
                        if (studyFirst) expandedBook = book.id else onOpenBook(book)
                    }
                    if (studyFirst && expandedBook == book.id) {
                        val upcoming = remember(book, known, plan.targetPercent) {
                            PreviewWords.filter {
                                it.language == book.language && it.id !in known && book.chapters.any { section ->
                                    section.paragraphs.any { paragraph -> paragraph.contains(it.term) }
                                }
                            }.take(if (plan.targetPercent <= 90f) 2 else if (plan.targetPercent <= 95f) 4 else 6)
                        }
                        Text("Sample study list", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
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
    var profileRefreshTick by remember { mutableIntStateOf(0) }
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

    var pendingAudiobookExt by rememberSaveable { mutableStateOf("mp3") }
    var pendingAudiobookSpines by remember { mutableStateOf<Set<Int>?>(null) }
    var pendingBundleIncludeSrt by rememberSaveable { mutableStateOf(true) }
    var pendingBundleIncludeVtt by rememberSaveable { mutableStateOf(false) }
    var pendingBundleAudioFmt by rememberSaveable { mutableStateOf("mp3") }
    val audiobookBundlePicker = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/zip"),
    ) { uri: Uri? ->
        val book = selectedBook ?: return@rememberLauncherForActivityResult
        if (uri == null) return@rememberLauncherForActivityResult
        val fmt = pendingBundleAudioFmt
        val incSrt = pendingBundleIncludeSrt
        val incVtt = pendingBundleIncludeVtt
        val spines = pendingAudiobookSpines
        busyLabel = "Exporting audiobook bundle (.zip)…"
        status = null
        scope.launch {
            val res = offlineLibrary.exportAudiobookBundleUri(book, uri, fmt, incSrt, incVtt, spines)
            busyLabel = null
            res.fold(
                onSuccess = { info ->
                    statusFailed = false
                    val dur = formatReadingDuration((info.durationMs / 1000uL).toInt())
                    status = "Exported audiobook + subtitles bundle (${info.chapters} ch, ${formatCount(info.cues.toInt())} cues, $dur)."
                },
                onFailure = { err ->
                    statusFailed = true
                    status = err.localizedMessage ?: "Failed to export audiobook bundle."
                },
            )
        }
    }
    val audiobookPicker = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("*/*"),
    ) { uri: Uri? ->
        val book = selectedBook ?: return@rememberLauncherForActivityResult
        if (uri == null) return@rememberLauncherForActivityResult
        val ext = pendingAudiobookExt
        val spines = pendingAudiobookSpines
        busyLabel = "Exporting .$ext…"
        status = null
        scope.launch {
            val res = offlineLibrary.exportAudiobookUri(book, uri, ext, spines)
            busyLabel = null
            res.fold(
                onSuccess = { info ->
                    statusFailed = false
                    val dur = formatReadingDuration((info.durationMs / 1000uL).toInt())
                    status = "Exported .$ext (${info.chapters} ch, ${formatCount(info.cues.toInt())} cues, $dur)."
                },
                onFailure = { err ->
                    statusFailed = true
                    status = err.localizedMessage ?: "Failed to export .$ext."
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

        HorizontalDivider(color = p.border.soft(0.6f))
        SectionHeading("Offline book audio")
        if (books.isEmpty()) {
            Text("Import an EPUB/TXT book or a full .hbook package to manage book audio.", color = p.muted)
        } else {
            val titleCounts = remember(books) { books.groupingBy { it.title }.eachCount() }
            val bookItems = remember(books, titleCounts) {
                books.map { b ->
                    val label = if ((titleCounts[b.title] ?: 0) > 1) {
                        "${b.title} (${b.format.extension.uppercase()} · ${b.id.take(6)})"
                    } else {
                        b.title
                    }
                    b.id to label
                }
            }
            YeduKeyedDropdown(
                label = "Book",
                items = bookItems,
                selectedKey = selectedBook?.id,
                onSelect = { id -> selectedBookId = id },
            )
            if (selectedBook != null) {
                val cur = summary
                val preferredProfileId = remember(selectedBook.id, profileRefreshTick, audioVersion) {
                    offlineLibrary.preferredBookVoiceProfile(selectedBook.id)
                }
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
                            val isActive = if (preferredProfileId != null) prof.profileId == preferredProfileId else prof.preferred
                            val pct = if (prof.totalSentences > 0u) {
                                ((prof.cachedClips.toFloat() / prof.totalSentences.toFloat()) * 100f).roundToInt()
                            } else 0
                            val detail = "${formatCount(prof.cachedClips.toInt())} / ${formatCount(prof.totalSentences.toInt())} sentences ($pct%) · ${prof.ext.uppercase()}"
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .pageGroup()
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(p.mantle)
                                    .border(
                                        if (isActive && p.isEInk) 3.dp else 1.dp,
                                        if (isActive) p.teal.soft(0.7f) else p.border.soft(0.6f),
                                        RoundedCornerShape(12.dp),
                                    )
                                    .clickable {
                                        offlineLibrary.setBookPreferredVoiceProfile(selectedBook.id, prof.profileId)
                                        profileRefreshTick++
                                    }
                                    .padding(12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(prof.label, style = MaterialTheme.typography.titleSmall)
                                    Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
                                }
                                if (isActive) {
                                    Text("Active", color = p.tealText, style = MaterialTheme.typography.labelSmall)
                                } else {
                                    Text("Use", color = p.accentText, style = MaterialTheme.typography.labelSmall)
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
                            var showChapterPicker by rememberSaveable(selectedBook.id) { mutableStateOf(false) }
                            var selectedSpines by remember(selectedBook.id) {
                                mutableStateOf((0 until selectedBook.chapterCount).toSet())
                            }
                            fun startPregen(spines: Set<Int>?) {
                                status = null
                                genDone = 0
                                genTotal = cur.totalSentences.toInt()
                                genJob = scope.launch {
                                    val res = offlineLibrary.pregenerateAzureAudio(
                                        book = selectedBook,
                                        spineOnly = null,
                                        spinesOnly = spines,
                                    ) { done, total ->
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
                            ActionRow(
                                "Pre-generate full book with Azure",
                                offlineLibrary.readAloudConfig.voiceFor(selectedBook.language),
                                Glyph.ReadAloud,
                            ) { startPregen(null) }
                            TextButton(onClick = { showChapterPicker = !showChapterPicker }) {
                                Text(
                                    if (showChapterPicker) "Hide chapter selection"
                                    else "Select specific chapters (${selectedSpines.size} of ${selectedBook.chapterCount})",
                                )
                            }
                            if (showChapterPicker) {
                                Column(
                                    Modifier
                                        .fillMaxWidth()
                                        .pageGroup()
                                        .clip(RoundedCornerShape(12.dp))
                                        .background(p.mantle)
                                        .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
                                        .padding(12.dp),
                                    verticalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        TextButton(onClick = { selectedSpines = (0 until selectedBook.chapterCount).toSet() }) { Text("All") }
                                        TextButton(onClick = { selectedSpines = emptySet() }) { Text("None") }
                                        androidx.compose.foundation.layout.Spacer(Modifier.weight(1f))
                                        Button(
                                            enabled = selectedSpines.isNotEmpty(),
                                            onClick = { startPregen(selectedSpines) },
                                        ) { Text("Generate (${selectedSpines.size})") }
                                    }
                                    (0 until selectedBook.chapterCount).forEach { spine ->
                                        val title = selectedBook.chapterTitle(spine)
                                        AnalysisCheckRow(title, null, spine in selectedSpines) { checked ->
                                            selectedSpines = if (checked) selectedSpines + spine else selectedSpines - spine
                                        }
                                    }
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
                        HorizontalDivider(color = p.border.soft(0.6f))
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

                    HorizontalDivider(color = p.border.soft(0.6f))
                    SectionHeading("Audiobook & subtitles export")
                    Text(
                        "Combine offline MP3, local Qwen3-TTS Opus, or native chapter narration into a chaptered audiobook (chapters + cover) or synchronized subtitles.",
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    val abScan by produceState<io.github.caocaochan.hanstat.readerbridge.AudiobookScanInfo?>(
                        null,
                        selectedBook.id,
                        audioVersion,
                    ) {
                        value = offlineLibrary.scanAudiobookSources(selectedBook)
                    }
                    abScan?.voices?.takeIf { it.isNotEmpty() }?.let { detected ->
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            detected.forEach { v ->
                                FilterChip(
                                    selected = true,
                                    onClick = { pendingBundleAudioFmt = v.format },
                                    label = { Text("${v.label} · ${v.chaptersWithAudio} ch (${v.format.uppercase()})") },
                                )
                            }
                        }
                    }
                    var showExportChapterPicker by rememberSaveable(selectedBook.id) { mutableStateOf(false) }
                    var exportSpines by remember(selectedBook.id) {
                        mutableStateOf((0 until selectedBook.chapterCount).toSet())
                    }
                    val chaptersWithAudio = remember(abScan) {
                        abScan?.chapters?.filter { it.ready || it.partial }?.map { it.spine.toInt() }?.toSet().orEmpty()
                    }
                    TextButton(onClick = { showExportChapterPicker = !showExportChapterPicker }) {
                        Text(
                            if (showExportChapterPicker) "Hide audiobook chapters"
                            else "Choose chapters to include (${exportSpines.size} of ${selectedBook.chapterCount})",
                        )
                    }
                    if (showExportChapterPicker) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .pageGroup()
                                .clip(RoundedCornerShape(12.dp))
                                .background(p.mantle)
                                .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
                                .padding(12.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                TextButton(onClick = { exportSpines = (0 until selectedBook.chapterCount).toSet() }) { Text("All") }
                                TextButton(onClick = { exportSpines = emptySet() }) { Text("None") }
                                if (chaptersWithAudio.isNotEmpty()) {
                                    TextButton(onClick = { exportSpines = chaptersWithAudio }) {
                                        Text("With audio (${chaptersWithAudio.size})")
                                    }
                                }
                            }
                            (0 until selectedBook.chapterCount).forEach { spine ->
                                val title = selectedBook.chapterTitle(spine)
                                val chStatus = abScan?.chapters?.getOrNull(spine)
                                val badge = when {
                                    chStatus == null -> null
                                    chStatus.ready -> "Ready (${chStatus.bestCachedSentences}/${chStatus.totalSentences})"
                                    chStatus.partial -> "Partial (${chStatus.bestCachedSentences}/${chStatus.totalSentences})"
                                    else -> "No audio"
                                }
                                AnalysisCheckRow(title, badge, spine in exportSpines) { checked ->
                                    exportSpines = if (checked) exportSpines + spine else exportSpines - spine
                                }
                            }
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        FilterChip(
                            selected = pendingBundleAudioFmt == "mp3",
                            onClick = { pendingBundleAudioFmt = "mp3" },
                            label = { Text("MP3") },
                        )
                        FilterChip(
                            selected = pendingBundleAudioFmt == "opus",
                            onClick = { pendingBundleAudioFmt = "opus" },
                            label = { Text("Opus") },
                        )
                        FilterChip(
                            selected = pendingBundleIncludeSrt,
                            onClick = { pendingBundleIncludeSrt = !pendingBundleIncludeSrt },
                            label = { Text("+ .srt") },
                        )
                        FilterChip(
                            selected = pendingBundleIncludeVtt,
                            onClick = { pendingBundleIncludeVtt = !pendingBundleIncludeVtt },
                            label = { Text("+ .vtt") },
                        )
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        val safeStem = selectedBook.title.replace(Regex("""[\\/:*?"<>|]"""), "_").trim().trimEnd('.').take(36).ifBlank { "audiobook" }
                        val canExportChapters = busyLabel == null && genJob == null && exportSpines.isNotEmpty()
                        Button(
                            enabled = canExportChapters,
                            onClick = {
                                status = null
                                pendingAudiobookSpines = exportSpines
                                try {
                                    audiobookBundlePicker.launch("$safeStem-audiobook.zip")
                                } catch (_: ActivityNotFoundException) {
                                    statusFailed = true
                                    status = "No Android file picker is available."
                                }
                            },
                        ) { Text("Export audio + subtitles (.zip)") }
                        fun launchAudiobook(ext: String) {
                            status = null
                            pendingAudiobookExt = ext
                            pendingAudiobookSpines = exportSpines
                            try {
                                audiobookPicker.launch("$safeStem.$ext")
                            } catch (_: ActivityNotFoundException) {
                                statusFailed = true
                                status = "No Android file picker is available."
                            }
                        }
                        androidx.compose.material3.OutlinedButton(
                            enabled = canExportChapters,
                            onClick = { launchAudiobook("mp3") },
                        ) { Text("Export .mp3") }
                        androidx.compose.material3.OutlinedButton(
                            enabled = canExportChapters,
                            onClick = { launchAudiobook("opus") },
                        ) { Text("Export .opus") }
                        androidx.compose.material3.OutlinedButton(
                            enabled = canExportChapters,
                            onClick = { launchAudiobook("srt") },
                        ) { Text("Subtitles .srt") }
                        androidx.compose.material3.OutlinedButton(
                            enabled = canExportChapters,
                            onClick = { launchAudiobook("vtt") },
                        ) { Text("Subtitles .vtt") }
                    }
                }
            }
        }
    }
}

/**
 * Desktop "Length and difficulty": each book as a point, its length on a log axis and the
 * share of its words known now upwards, over the difficulty bands; a point opens its book.
 */
@Composable
private fun LengthDifficultyChart(
    lengths: List<Pair<ImportedBook, io.github.caocaochan.hanstat.readerbridge.ShelfBookSummary>>,
    language: BookLanguage,
    onOpen: (String) -> Unit,
) {
    val p = LocalYedu.current
    val measurer = androidx.compose.ui.text.rememberTextMeasurer()
    val axis = androidx.compose.ui.text.TextStyle(fontSize = 10.sp, color = p.muted)
    val lowest = lengths.minOf { it.second.coveragePercent.toDouble() }
    val yLo = (kotlin.math.floor(minOf(lowest - 2.0, 78.0) / 5.0) * 5.0).coerceAtLeast(0.0)
    val lens = lengths.map { kotlin.math.log10(it.second.totalCharacters.toDouble().coerceAtLeast(1.0)) }
    val xLo = kotlin.math.floor(lens.min() - 0.05)
    val xHi = kotlin.math.ceil(lens.max() + 0.05).coerceAtLeast(xLo + 1)
    val bands = listOf(98.0 to p.green, 95.0 to p.teal, 90.0 to p.yellow, 80.0 to p.peach, 0.0 to p.red)
    val hits = remember { ArrayList<Pair<androidx.compose.ui.geometry.Offset, String>>() }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        SectionHeading("Length and difficulty")
        Text(
            "Share of words you know now by book length in ${if (language == BookLanguage.Korean) "Hangul syllables" else language.countUnitPlural} (log scale)",
            color = p.muted, style = MaterialTheme.typography.bodySmall,
        )
        androidx.compose.foundation.Canvas(
            Modifier.fillMaxWidth().height(200.dp).pointerInput(lengths) {
                detectTapGestures { at ->
                    hits.minByOrNull { (it.first - at).getDistance() }
                        ?.takeIf { (it.first - at).getDistance() < 24.dp.toPx() }
                        ?.let { onOpen(it.second) }
                }
            },
        ) {
            val left = 30.dp.toPx()
            val bottom = size.height - 16.dp.toPx()
            fun y(v: Double) = (bottom - (v - yLo) / (100.0 - yLo) * bottom).toFloat()
            fun x(l: Double) = (left + (l - xLo) / (xHi - xLo) * (size.width - left)).toFloat()
            var hi = 100.0
            bands.forEach { (lo, colour) ->
                val top = y(hi)
                val bot = y(maxOf(lo, yLo))
                if (bot > top) drawRect(colour.tint(0.12f), androidx.compose.ui.geometry.Offset(left, top), androidx.compose.ui.geometry.Size(size.width - left, bot - top))
                hi = lo
                if (lo <= yLo) return@forEach
            }
            listOf(100.0, 95.0, 90.0, 80.0).filter { it >= yLo }.forEach { v ->
                val m = measurer.measure("${v.toInt()}%", axis)
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset(0f, (y(v) - m.size.height / 2f).coerceIn(0f, bottom - m.size.height)))
                // The bands' limits, where their colours are not shown.
                if (p.isEInk && v < 100.0) gridLine(p, y(v), left)
            }
            var d = xLo
            while (d <= xHi) {
                val label = when {
                    d >= 6 -> "${(Math.pow(10.0, d) / 1e6).toInt()}M"
                    d >= 3 -> "${(Math.pow(10.0, d) / 1e3).toInt()}k"
                    else -> Math.pow(10.0, d).toInt().toString()
                }
                val m = measurer.measure(label, axis)
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset((x(d) - m.size.width / 2f).coerceIn(left, size.width - m.size.width), bottom + 2.dp.toPx()))
                d += 1.0
            }
            hits.clear()
            lengths.zip(lens).forEach { (pair, l) ->
                val cov = pair.second.coveragePercent.toDouble().coerceIn(yLo, 100.0)
                val colour = bands.first { cov >= it.first }.second
                val at = androidx.compose.ui.geometry.Offset(x(l), y(cov))
                drawCircle(colour, 5.dp.toPx(), at)
                hits += at to pair.first.id
            }
        }
    }
}
