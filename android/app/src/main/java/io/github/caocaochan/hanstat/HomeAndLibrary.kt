package io.github.caocaochan.hanstat

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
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
    allTimeTotals: AllTimeReadingTotals = AllTimeReadingTotals(),
    readBooks: List<ReadBookRecord> = emptyList(),
    places: Map<String, ImportedPlace> = emptyMap(),
    hiddenRecentIds: Set<String> = emptySet(),
    shelfSummaries: Map<String, ShelfBookSummary> = emptyMap(),
    measuredCpmByLang: Map<String, Int?> = emptyMap(),
    statsVersion: Int = 0,
    loadCombinedDailyTotals: (suspend (Long, Long) -> Map<Long, DailyReading>)? = null,
    onToggleRead: ((ImportedBook) -> Unit)? = null,
    onHideRecent: ((String) -> Unit)? = null,
    onResetBookData: ((ImportedBook) -> Unit)? = null,
    onDeleteBook: ((ImportedBook, Boolean) -> Unit)? = null,
    syncActive: Boolean = false,
    lastingTalesSummary: (String) -> String? = { null },
    onOpenLastingTales: ((ImportedBook) -> Unit)? = null,
    loadDailyTotalsForLang: (suspend (String, Long, Long) -> Map<Long, DailyReading>)? = null,
    loadTodaySummaryForLang: (suspend (String?, Long, Boolean) -> TodayReadingSummary)? = null,
    knownWordCount: Int = 0,
    onProgressDay: ((BookLanguage, Int) -> Unit)? = null,
    goalCard: (@Composable (BookLanguage) -> Unit)? = null,
    reviewCard: (@Composable () -> Unit)? = null,
    bookStyleRatings: Map<String, BookStyleRatingInfo> = emptyMap(),
    onEditGoal: (() -> Unit)? = null,
    onOpenAnki: (() -> Unit)? = null,
    onOpenVocab: (() -> Unit)? = null,
    /** Among the books that were read last; [comicCard] shows one. */
    comics: List<io.github.caocaochan.hanstat.readerbridge.ComicGoing> = emptyList(),
    comicCard: @Composable (io.github.caocaochan.hanstat.readerbridge.ComicGoing, Modifier) -> Unit = { _, _ -> },
    defaultLanguage: BookLanguage = BookLanguage.Simplified,
) {
    var confirmResetBook by remember { mutableStateOf<ImportedBook?>(null) }
    var confirmDeleteBook by remember { mutableStateOf<ImportedBook?>(null) }
    val todayDate = LocalDate.ofEpochDay(localReadingDayEpoch(trackerSettings.dayStartHour))
    val visibleBooks = remember(library.books, hiddenRecentIds) { library.books.filterNot { it.id in hiddenRecentIds } }
    val current = visibleBooks.firstOrNull() ?: library.continuingBook?.takeIf { it.id !in hiddenRecentIds }
    LaunchedEffect(Unit) { FirstHome.composed() }
    if (BuildConfig.PERFORMANCE_BENCHMARK) LaunchedEffect(current?.imported != null) {
        if (current?.imported == null) return@LaunchedEffect
        androidx.compose.runtime.withFrameNanos {}
        StartSteps.mark("home")
    }
    val activeHomeLang = current?.language ?: library.books.firstOrNull()?.language ?: defaultLanguage
    val activeHomeLangCode = activeHomeLang.dictCode
    // Rolling 36-week heatmap (252 days ending today, aligned to the configured week start day).
    val heatmapDays = remember(todayDate, trackerSettings.weekStartDay) {
        val rawStart = todayDate.minusWeeks(35)
        val ws = trackerSettings.weekStartDay.coerceIn(0, 6)
        val off = ((rawStart.dayOfWeek.value - 1) - ws + 7) % 7
        val weekStart = rawStart.minusDays(off.toLong())
        val count = (java.time.temporal.ChronoUnit.DAYS.between(weekStart, todayDate).toInt() + 1).coerceAtLeast(1)
        List(count) { weekStart.plusDays(it.toLong()) }
    }
    val combinedTotals by produceState(emptyMap<Long, DailyReading>(), statsVersion, readBooks, trackerSettings, todayDate) {
        val timed = FirstHome.loading { loadCombinedDailyTotals?.invoke(0L, todayDate.toEpochDay()) } ?: emptyMap()
        value = withDatedBooks(timed, readBooks, trackerSettings.dayStartHour, trackerSettings.goalListening, todayDate.toEpochDay())
    }
    val langHeatmapTotals by produceState(emptyMap<Long, DailyReading>(), statsVersion, readBooks, trackerSettings, todayDate, activeHomeLangCode) {
        val startEp = heatmapDays.first().toEpochDay()
        val timed = FirstHome.loading {
            loadDailyTotalsForLang?.invoke(activeHomeLangCode, startEp, todayDate.toEpochDay())
                ?: loadCombinedDailyTotals?.invoke(startEp, todayDate.toEpochDay())
        } ?: emptyMap()
        val langReadBooks = readBooks.filter { normalizeVocabLang(it.lang) == normalizeVocabLang(activeHomeLangCode) }
        value = withDatedBooks(timed, langReadBooks, trackerSettings.dayStartHour, trackerSettings.goalListening, todayDate.toEpochDay())
    }
    val langTodayStats by produceState(todayStats, statsVersion, trackerSettings, todayDate, activeHomeLangCode, todayStats) {
        value = FirstHome.loading { loadTodaySummaryForLang?.invoke(activeHomeLangCode, todayDate.toEpochDay(), trackerSettings.goalListening) }
            ?: todayStats
    }
    fun effectiveCpmFor(book: LibraryBook): Int {
        val manual = trackerSettings.manualCpm(book.language)
        val measured = measuredCpmByLang[book.language.dictCode]
        return (manual.takeIf { it > 0 } ?: measured ?: trackerSettings.fallbackSpeed(book.language)).coerceAtLeast(30)
    }
    fun timeLeftFor(book: LibraryBook): String? {
        if (book.imported?.read == true) return null
        val totalChars = shelfSummaries[book.id]?.totalCharacters?.toInt() ?: return null
        return estimateBookTimeLeftLabel(totalChars, book.progress, effectiveCpmFor(book))
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 740.dp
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
        val homeContext = androidx.compose.ui.platform.LocalContext.current
        val mascotBottomClearance = if (showMascot) {
            val prefs = remember(homeContext) { MascotPrefs.load(homeContext) }
            mascotSize(prefs.design, prefs.scaleStep).height + 22.dp
        } else 22.dp
        val homeListState = rememberLazyListState()
        val scenery = rememberHomeScenery(homeListState)
        scenery?.Background()
        PagedLazyColumn(
            modifier = Modifier.fillMaxSize(),
            // Laid out whole there, for pages that are counted.
            state = homeListState.takeUnless { BuildConfig.EREADER_BUILD },
            contentPadding = PaddingValues(
                start = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                end = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                top = if (BuildConfig.EREADER_BUILD) 8.dp else 13.dp,
                bottom = if (BuildConfig.EREADER_BUILD) 12.dp else mascotBottomClearance,
            ),
            verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 10.dp else 20.dp),
        ) {
            item {
                val p = LocalYedu.current
                val bookCount = library.books.size
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .clickable(onClick = onLibrary)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(
                            text = if (bookCount == 1) "1 book in your Library" else "$bookCount books in your Library",
                            style = MaterialTheme.typography.labelMedium,
                            color = p.accentText,
                        )
                        Symbol(Glyph.Next, p.accentText, 14)
                    }
                }
            }
            if (current != null) {
                item {
                    val lastReadLabel = places[current.id]?.openedAt?.takeIf { it > 0L }?.let(::formatRelativeReadAge)
                    val timeLeft = timeLeftFor(current)
                    val covPct = shelfSummaries[current.id]?.coveragePercent
                    val styleInfo = bookStyleRatings[current.id]
                    val diffBand = effectiveDifficultyBand(covPct, styleInfo?.styleOffset ?: 0.0)
                    if (wide) {
                        Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                            ContinueCard(
                                book = current,
                                chapter = chapter,
                                lastReadLabel = lastReadLabel,
                                timeLeftLabel = timeLeft,
                                coveragePercent = covPct,
                                difficultyBand = diffBand,
                                onContinue = { onContinue(current) },
                                onOverview = { onBook(current) },
                                onToggleRead = current.imported?.let { imp -> onToggleRead?.let { fn -> { fn(imp) } } },
                                onHideRecent = onHideRecent?.let { fn -> { fn(current.id) } },
                                onResetData = current.imported?.let { imp -> onResetBookData?.let { { confirmResetBook = imp } } },
                                onDelete = current.imported?.let { imp -> onDeleteBook?.let { { confirmDeleteBook = imp } } },
                                lastingTalesSummary = lastingTalesSummary(current.id),
                                onLastingTales = current.imported?.let { imp -> onOpenLastingTales?.let { fn -> { fn(imp) } } },
                                modifier = Modifier.weight(1.35f).then(scenery?.card(0) ?: Modifier),
                            )
                            TodayCard(
                                goal = readingGoal,
                                stats = langTodayStats,
                                trackerSettings = trackerSettings,
                                language = activeHomeLang,
                                onActivity = onActivity,
                                onEditGoal = onEditGoal,
                                modifier = Modifier.weight(1f).then(scenery?.card(1) ?: Modifier),
                            )
                        }
                    } else ContinueCard(
                        modifier = scenery?.card(0) ?: Modifier,
                        book = current,
                        chapter = chapter,
                        lastReadLabel = lastReadLabel,
                        timeLeftLabel = timeLeft,
                        coveragePercent = covPct,
                        difficultyBand = diffBand,
                        onContinue = { onContinue(current) },
                        onOverview = { onBook(current) },
                        onToggleRead = current.imported?.let { imp -> onToggleRead?.let { fn -> { fn(imp) } } },
                        onHideRecent = onHideRecent?.let { fn -> { fn(current.id) } },
                        onResetData = current.imported?.let { imp -> onResetBookData?.let { { confirmResetBook = imp } } },
                        onDelete = current.imported?.let { imp -> onDeleteBook?.let { { confirmDeleteBook = imp } } },
                        lastingTalesSummary = lastingTalesSummary(current.id),
                        onLastingTales = current.imported?.let { imp -> onOpenLastingTales?.let { fn -> { fn(imp) } } },
                    )
                }
            } else {
                item {
                    YeduCard(modifier = scenery?.card(0) ?: Modifier) {
                        SectionHeading("Start reading")
                        Text(
                            "Import EPUB or TXT books, connect your Anki vocabulary, or set your curriculum levels to see instant coverage.",
                            color = LocalYedu.current.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                        val p = LocalYedu.current
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Button(onImport) {
                                Symbol(Glyph.AddBooks, p.onAccent, 16)
                                Spacer(Modifier.width(6.dp))
                                Text("Add books")
                            }
                            if (onOpenAnki != null) {
                                FilledTonalButton(onClick = onOpenAnki) {
                                    AnkiIcon(16.dp, p.text)
                                    Spacer(Modifier.width(6.dp))
                                    Text("Connect Anki")
                                }
                            }
                            if (onOpenVocab != null) {
                                OutlinedButton(onClick = onOpenVocab) {
                                    Symbol(Glyph.Vocabulary, p.accentText, 16)
                                    Spacer(Modifier.width(6.dp))
                                    Text("Vocabulary levels")
                                }
                            }
                        }
                    }
                }
            }
            if (!wide || current == null) item {
                TodayCard(
                    goal = readingGoal,
                    stats = langTodayStats,
                    trackerSettings = trackerSettings,
                    language = activeHomeLang,
                    onActivity = onActivity,
                    onEditGoal = onEditGoal,
                    modifier = scenery?.card(1) ?: Modifier,
                )
            }
            if (reviewCard != null) item { reviewCard() }
            if (goalCard != null) item { goalCard(activeHomeLang) }
            // Up to 8 recently read books (excluding the Continue card's book) and comics, arranged in consistent rows.
            val recent = (comics.map { it.read to it } + visibleBooks.filter { it.id != current?.id }.map { (places[it.id]?.openedAt ?: 0L) to it })
                .sortedByDescending { it.first }.take(8).map { it.second }
            if (recent.isNotEmpty()) item {
                val perRow = if (wide) 4 else 3
                val p = LocalYedu.current
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    SectionHeading("Recently read", "See all", showChevron = true, onAction = onLibrary)
                    recent.chunked(perRow).forEach { row ->
                        Row(Modifier.widthIn(max = if (wide) 760.dp else 570.dp), horizontalArrangement = Arrangement.spacedBy(13.dp)) {
                            row.forEach { shown ->
                                if (shown is io.github.caocaochan.hanstat.readerbridge.ComicGoing) {
                                    comicCard(shown, Modifier.weight(1f))
                                    return@forEach
                                }
                                val book = shown as LibraryBook
                                val imp = book.imported
                                val ageLabel = places[book.id]?.openedAt?.takeIf { it > 0L }?.let(::formatRelativeReadAge)
                                val hasMenu = imp != null && (onToggleRead != null || onHideRecent != null || onResetBookData != null || onDeleteBook != null)
                                var menuOpen by remember(book.id) { mutableStateOf(false) }
                                Box(Modifier.weight(1f)) {
                                    Column(
                                        Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(10.dp))
                                            .combinedClickable(
                                                onClick = { onContinue(book) },
                                                onLongClick = if (hasMenu) ({ menuOpen = true }) else null,
                                            )
                                            .semantics(mergeDescendants = true) {
                                                if (hasMenu) {
                                                    customActions = listOf(
                                                        CustomAccessibilityAction("Book options") {
                                                            menuOpen = true
                                                            true
                                                        },
                                                    )
                                                }
                                            },
                                        verticalArrangement = Arrangement.spacedBy(5.dp),
                                    ) {
                                        Cover(book, Modifier.fillMaxWidth())
                                        ProgressLine(
                                            value = if (imp?.read == true) 1f else book.progress / 100f,
                                            color = if (imp?.read == true) p.green else p.accent,
                                            modifier = Modifier.fillMaxWidth(),
                                        )
                                        Text(
                                            book.title,
                                            style = MaterialTheme.typography.titleSmall,
                                            fontFamily = if (book.language != BookLanguage.Korean && hasEastAsian(book.title)) LocalChineseUiFont.current else null,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        val timeLeft = timeLeftFor(book)
                                        val covPct = shelfSummaries[book.id]?.coveragePercent
                                        val sub = buildString {
                                            if (imp?.read == true) append("Read") else append("${book.progress}%")
                                            if (covPct != null) append(" · ${covPct.roundToInt()}% known")
                                            if (timeLeft != null) append(" · $timeLeft")
                                            else if (ageLabel != null) append(" · $ageLabel")
                                        }
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                                        ) {
                                            if (imp?.read == true) Symbol(Glyph.Confirm, p.tealText, 13)
                                            Text(
                                                sub,
                                                color = p.muted,
                                                style = MaterialTheme.typography.bodySmall.tabular(),
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                    if (imp != null && hasMenu) {
                                        HomeBookMenu(
                                            expanded = menuOpen,
                                            book = book,
                                            onDismiss = { menuOpen = false },
                                            onOverview = { menuOpen = false; onBook(book) },
                                            lastingTalesSummary = lastingTalesSummary(book.id),
                                            onLastingTales = onOpenLastingTales?.let { fn -> { menuOpen = false; fn(imp) } },
                                            onToggleRead = onToggleRead?.let { fn -> { menuOpen = false; fn(imp) } },
                                            onHideRecent = onHideRecent?.let { fn -> { menuOpen = false; fn(book.id) } },
                                            onResetData = onResetBookData?.let { { menuOpen = false; confirmResetBook = imp } },
                                            onDelete = onDeleteBook?.let { { menuOpen = false; confirmDeleteBook = imp } },
                                        )
                                    }
                                }
                            }
                            repeat(perRow - row.size) { Spacer(Modifier.weight(1f)) }
                        }
                    }
                }
            }
            val finishedCount = library.books.count { it.imported?.read == true }
            val effSecs = allTimeTotals.effectiveSeconds(trackerSettings.goalListening)
            val effChars = allTimeTotals.effectiveChars(trackerSettings.goalListening) + combinedTotals.values.sumOf { it.manualChars }
            if (effSecs > 0 || effChars > 0 || finishedCount > 0 || knownWordCount > 0) {
                item {
                    AllTimeCard(
                        modifier = scenery?.card(3) ?: Modifier,
                        seconds = effSecs,
                        chars = effChars,
                        counted = library.books.filter { it.imported != null }.let { own ->
                            if (own.isNotEmpty() && own.all { it.language.isLatin }) "Words" else "Characters"
                        },
                        booksFinished = finishedCount,
                        readingDays = if (combinedTotals.isEmpty()) allTimeTotals.readingDays else combinedTotals.values.count { heatLevel(it, trackerSettings.goalListening) > 0 },
                        knownWords = knownWordCount,
                        onActivity = onActivity,
                    )
                }
            }
            if ((loadDailyTotalsForLang != null || loadCombinedDailyTotals != null) && (langHeatmapTotals.isNotEmpty() || combinedTotals.isNotEmpty() || effSecs > 0)) {
                item {
                    HomeYearHeatmapCard(
                        modifier = scenery?.card(2) ?: Modifier,
                        days = heatmapDays,
                        today = todayDate,
                        languageLabel = activeHomeLang.label,
                        goal = readingGoal,
                        charGoal = trackerSettings.dailyGoalChars,
                        goalListening = trackerSettings.goalListening,
                        goalForDay = trackerSettings::goalForDay,
                        weekStartDay = trackerSettings.weekStartDay,
                        totals = langHeatmapTotals,
                        onDay = { date -> onProgressDay?.invoke(activeHomeLang, date.toEpochDay().toInt()) ?: onActivity() },
                        onActivity = onActivity,
                    )
                }
            }
        }
    }

    confirmResetBook?.let { target ->
        val resetBody = buildString {
            append("Clears saved reading position, reading time and amount read for “${target.title}”. The book file stays in your library.")
            if (syncActive) append(" This will also reset it on synced devices.")
        }
        AlertDialog(
            onDismissRequest = { confirmResetBook = null },
            title = { Text("Reset reading data?") },
            text = { Text(resetBody) },
            confirmButton = {
                TextButton(onClick = {
                    val b = target
                    confirmResetBook = null
                    onResetBookData?.invoke(b)
                }) { Text("Reset", color = LocalYedu.current.red) }
            },
            dismissButton = { TextButton(onClick = { confirmResetBook = null }) { Text("Cancel") } },
        )
    }

    confirmDeleteBook?.let { target ->
        AdaptiveDeleteBooksDialog(
            titles = listOf(target.title),
            syncActive = syncActive,
            onDismiss = { confirmDeleteBook = null },
            onConfirm = { deleteAllDevices ->
                val b = target
                confirmDeleteBook = null
                onDeleteBook?.invoke(b, deleteAllDevices)
            },
        )
    }
}

@Composable
internal fun AdaptiveDeleteBooksDialog(
    titles: List<String>,
    syncActive: Boolean,
    onDismiss: () -> Unit,
    onConfirm: (deleteAllDevices: Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val n = titles.size
    var deleteAllDevices by remember(titles, syncActive) { mutableStateOf(syncActive) }
    val heading = if (n == 1) "Delete book?" else "Delete $n books?"
    val description = if (n == 1) {
        if (syncActive) {
            "Choose how to remove “${titles.first()}” from your library. Reading history totals stay intact."
        } else {
            "Are you sure you want to delete “${titles.first()}” from your library? Reading history totals stay intact."
        }
    } else {
        if (syncActive) {
            "Choose how to remove $n selected books from your library. Reading history totals stay intact."
        } else {
            "Are you sure you want to delete $n selected books from your library? Reading history totals stay intact."
        }
    }
    val confirmLabel = when {
        !syncActive -> "Delete"
        deleteAllDevices -> "Delete everywhere"
        else -> "Remove locally"
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(heading) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(description)
                if (syncActive) {
                    DeleteScopeOptionCard(
                        title = "Delete on all devices",
                        subtitle = "Removes from this device, Dropbox, and synced devices.",
                        selected = deleteAllDevices,
                        destructive = true,
                        onClick = { deleteAllDevices = true },
                    )
                    DeleteScopeOptionCard(
                        title = "Remove from this device only",
                        subtitle = "Keeps copies on other devices and Dropbox; won’t auto-download here again.",
                        selected = !deleteAllDevices,
                        destructive = false,
                        onClick = { deleteAllDevices = false },
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(syncActive && deleteAllDevices) }) {
                Text(confirmLabel, color = p.red)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

@Composable
internal fun DeleteScopeOptionCard(
    title: String,
    subtitle: String,
    selected: Boolean,
    destructive: Boolean,
    onClick: () -> Unit,
) {
    val p = LocalYedu.current
    val borderColor = when {
        selected && destructive -> p.red
        selected -> p.accent
        else -> p.border
    }
    val bgColor = when {
        selected && destructive -> p.red.tint(0.08f)
        selected -> p.accent.tint(0.08f)
        else -> p.surface
    }
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(bgColor)
            .border(1.dp, borderColor, RoundedCornerShape(10.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        androidx.compose.material3.RadioButton(
            selected = selected,
            onClick = null,
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                title,
                style = MaterialTheme.typography.titleSmall,
                color = if (selected && destructive) p.red else p.text,
            )
            Text(
                subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        }
    }
}

internal fun formatRelativeReadAge(openedAtMillis: Long, nowMillis: Long = System.currentTimeMillis()): String {
    val diffHours = ((nowMillis - openedAtMillis).coerceAtLeast(0L)) / 3_600_000L
    return when {
        diffHours < 24L -> "today"
        diffHours < 48L -> "yesterday"
        diffHours < 24L * 30L -> "${diffHours / 24L}d ago"
        else -> "${diffHours / (24L * 30L)}mo ago"
    }
}

/** Estimates remaining reading time for a book cover ("~2h 15m left", "~35m left"), or null if complete/empty. */
internal fun estimateBookTimeLeftLabel(totalChars: Int, progressPercent: Int, cpm: Int): String? {
    if (totalChars <= 0 || progressPercent >= 100 || cpm <= 0) return null
    val remFrac = (100 - progressPercent.coerceIn(0, 99)) / 100.0
    val remChars = totalChars * remFrac
    val remMinutes = (remChars / cpm.toDouble()).roundToInt().coerceAtLeast(1)
    return when {
        remMinutes < 60 -> "~${remMinutes}m left"
        remMinutes % 60 == 0 -> "~${remMinutes / 60}h left"
        else -> "~${remMinutes / 60}h ${remMinutes % 60}m left"
    }
}

internal enum class BookDifficultyBand(val label: String) {
    Easy("Easy"),
    Moderate("Moderate"),
    Challenging("Challenging"),
    Hard("Hard"),
    VeryHard("Very hard"),
}

/** [styleOffset] already has the style weight in it ([BookStyleRatingInfo]). */
internal fun effectiveDifficultyBand(
    coveragePercent: Float?,
    styleOffset: Double = 0.0,
): BookDifficultyBand? {
    val cov = coveragePercent ?: return null
    val eff = (cov - styleOffset).coerceIn(0.0, 100.0)
    return when {
        eff >= 98.0 -> BookDifficultyBand.Easy
        eff >= 95.0 -> BookDifficultyBand.Moderate
        eff >= 90.0 -> BookDifficultyBand.Challenging
        eff >= 80.0 -> BookDifficultyBand.Hard
        else -> BookDifficultyBand.VeryHard
    }
}

@Composable
internal fun difficultyBandColor(band: BookDifficultyBand): Color {
    val p = LocalYedu.current
    return when (band) {
        BookDifficultyBand.Easy -> p.green
        BookDifficultyBand.Moderate -> p.tealText
        BookDifficultyBand.Challenging -> p.accentText
        BookDifficultyBand.Hard -> p.peach
        BookDifficultyBand.VeryHard -> p.red
    }
}

private val coverAuraColorCache = java.util.concurrent.ConcurrentHashMap<String, Color>()

@Composable
private fun rememberCoverAuraColor(coverFile: java.io.File?, fallback: Color): Color {
    val path = coverFile?.path
    val cached = remember(path) { path?.let { coverAuraColorCache[it] } }
    val extracted by produceState(cached, path) {
        if (path == null) {
            value = null
        } else if (value == null) {
            value = withContext(Dispatchers.IO) {
                runCatching {
                    val opts = android.graphics.BitmapFactory.Options().apply { inSampleSize = 8 }
                    val bmp = android.graphics.BitmapFactory.decodeFile(path, opts) ?: return@runCatching null
                    try {
                        var rSum = 0.0
                        var gSum = 0.0
                        var bSum = 0.0
                        var wSum = 0.0
                        val stepX = (bmp.width / 16).coerceAtLeast(1)
                        val stepY = (bmp.height / 16).coerceAtLeast(1)
                        var y = 0
                        while (y < bmp.height) {
                            var x = 0
                            while (x < bmp.width) {
                                val px = bmp.getPixel(x, y)
                                val r = android.graphics.Color.red(px)
                                val g = android.graphics.Color.green(px)
                                val b = android.graphics.Color.blue(px)
                                val maxC = maxOf(r, g, b)
                                val minC = minOf(r, g, b)
                                val sat = if (maxC == 0) 0.0 else (maxC - minC).toDouble() / maxC.toDouble()
                                val w = 0.15 + sat * sat * 2.5
                                rSum += r * w
                                gSum += g * w
                                bSum += b * w
                                wSum += w
                                x += stepX
                            }
                            y += stepY
                        }
                        if (wSum <= 0.0) null
                        else Color(
                            red = (rSum / wSum / 255.0).toFloat().coerceIn(0f, 1f),
                            green = (gSum / wSum / 255.0).toFloat().coerceIn(0f, 1f),
                            blue = (bSum / wSum / 255.0).toFloat().coerceIn(0f, 1f),
                            alpha = 1f,
                        ).also { coverAuraColorCache[path] = it }
                    } finally {
                        bmp.recycle()
                    }
                }.getOrNull()
            }
        }
    }
    return extracted ?: fallback
}

@Composable
private fun HomeYearHeatmapCard(
    modifier: Modifier,
    days: List<LocalDate>,
    today: LocalDate,
    languageLabel: String,
    goal: Int,
    charGoal: Int,
    goalListening: Boolean,
    goalForDay: (Long) -> Pair<Int, Int> = { goal to charGoal },
    weekStartDay: Int = 0,
    totals: Map<Long, DailyReading>,
    onDay: (LocalDate) -> Unit,
    onActivity: () -> Unit,
) {
    val dateTitle = remember { DateTimeFormatter.ofPattern("d MMM") }
    YeduCard(modifier = modifier, verticalSpacing = 8.dp) {
        SectionHeading("Last 36 weeks · $languageLabel", "Activity", showChevron = true, onAction = onActivity)
        ActivityYearHeatmap(
            days = days,
            today = today,
            goal = goal,
            charGoal = charGoal,
            recordOf = { d -> totals[d.toEpochDay()] },
            dateTitle = dateTitle,
            goalListening = goalListening,
            goalForDay = goalForDay,
            weekStartDay = weekStartDay,
            onDay = onDay,
        )
    }
}

@Composable
private fun HomeBookMenu(
    expanded: Boolean,
    book: LibraryBook,
    onDismiss: () -> Unit,
    onOverview: () -> Unit,
    lastingTalesSummary: String? = null,
    onLastingTales: (() -> Unit)? = null,
    onToggleRead: (() -> Unit)?,
    onHideRecent: (() -> Unit)?,
    onResetData: (() -> Unit)?,
    onDelete: (() -> Unit)?,
) {
    val p = LocalYedu.current
    val isRead = book.imported?.read == true
    DropdownMenu(expanded = expanded, onDismissRequest = onDismiss) {
        DropdownMenuItem(
            text = { Text("Overview") },
            leadingIcon = { Symbol(Glyph.BookAnalysis, p.text, 18) },
            onClick = onOverview,
        )
        book.imported?.let {
            EditBookItem(it, onDismiss)
            ReplaceFileItem(it, onDismiss)
        }
        onLastingTales?.let { fn ->
            DropdownMenuItem(
                text = {
                    Text(
                        if (lastingTalesSummary != null) "LastingTales · $lastingTalesSummary"
                        else "LastingTales",
                    )
                },
                leadingIcon = { LastingTalesIcon(18.dp, p.mauve) },
                onClick = fn,
            )
        }
        onToggleRead?.let { fn ->
            DropdownMenuItem(
                text = { Text(if (isRead) "Unmark as read" else "Mark as read or started…") },
                leadingIcon = { Symbol(Glyph.Complete, p.text, 18) },
                onClick = fn,
            )
        }
        onHideRecent?.let { fn ->
            DropdownMenuItem(
                text = { Text("Remove from recents") },
                leadingIcon = { Symbol(Glyph.Hidden, p.text, 18) },
                onClick = fn,
            )
        }
        onResetData?.let { fn ->
            DropdownMenuItem(
                text = { Text("Reset reading data…") },
                leadingIcon = { Symbol(Glyph.Restore, p.text, 18) },
                onClick = fn,
            )
        }
        onDelete?.let { fn ->
            HorizontalDivider(color = p.border.soft(0.6f))
            DropdownMenuItem(
                text = { Text("Delete from library", color = p.red) },
                leadingIcon = { Symbol(Glyph.Delete, p.red, 18) },
                onClick = fn,
            )
        }
    }
}

@Composable
private fun AllTimeCard(
    modifier: Modifier,
    seconds: Int,
    chars: Int,
    /** What [chars] counts. */
    counted: String,
    booksFinished: Int,
    readingDays: Int,
    knownWords: Int = 0,
    onActivity: () -> Unit,
) {
    val p = LocalYedu.current
    YeduCard(modifier = modifier, verticalSpacing = 8.dp) {
        SectionHeading("All-time reading", "Activity", showChevron = true, onAction = onActivity)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Metric(if (seconds > 0) formatReadingDuration(seconds) else "0m", "Time", Modifier.weight(1f))
            Metric(formatCompactCount(chars.toLong()), counted, Modifier.weight(1f))
            Metric(formatCount(booksFinished), "Finished", Modifier.weight(1f), p.tealText)
            Metric(formatCount(readingDays), "Days", Modifier.weight(1f))
            if (knownWords > 0) {
                Metric(formatCompactCount(knownWords.toLong()), "Known words", Modifier.weight(1f), p.accentText)
            }
        }
    }
}

@Composable
private fun ContinueCard(
    book: LibraryBook,
    chapter: String?,
    onContinue: () -> Unit,
    modifier: Modifier = Modifier,
    lastReadLabel: String? = null,
    timeLeftLabel: String? = null,
    coveragePercent: Float? = null,
    difficultyBand: BookDifficultyBand? = null,
    onOverview: (() -> Unit)? = null,
    onToggleRead: (() -> Unit)? = null,
    onHideRecent: (() -> Unit)? = null,
    onResetData: (() -> Unit)? = null,
    onDelete: (() -> Unit)? = null,
    lastingTalesSummary: String? = null,
    onLastingTales: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    var menuOpen by remember(book.id) { mutableStateOf(false) }
    val hasMenu = book.imported != null && (onOverview != null || onToggleRead != null || onHideRecent != null || onResetData != null || onDelete != null)
    val auraBase = rememberCoverAuraColor(book.imported?.coverFile, p.accent)
    YeduCard(
        modifier = modifier,
        auraColor = auraBase.copy(alpha = if (p.dark) 0.16f else 0.11f),
        verticalSpacing = if (surface.eink) 10.dp else 14.dp,
    ) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(15.dp)) {
            Cover(book, Modifier.width(if (surface.eink) 78.dp else 88.dp).clickable { onContinue() })
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        text = if (book.imported?.read == true) "FINISHED" else "CONTINUE READING",
                        style = kickerStyle(),
                        color = p.accentText,
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (difficultyBand != null) {
                        StatusBadge(difficultyBand.label, accent = difficultyBandColor(difficultyBand))
                    }
                    if (coveragePercent != null) {
                        StatusBadge("${coveragePercent.roundToInt()}% known", accent = p.tealText)
                    }
                }
                Text(
                    book.title,
                    fontFamily = if (book.language != BookLanguage.Korean && hasEastAsian(book.title)) LocalChineseUiFont.current ?: FontFamily.Serif else FontFamily.Serif,
                    fontSize = 22.sp,
                    lineHeight = 29.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.text,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (book.imported?.read == true) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Symbol(Glyph.Confirm, p.tealText, 14)
                        Text("Read · ${book.language.label}", color = p.tealText, style = MaterialTheme.typography.bodySmall)
                    }
                } else if (chapter != null) {
                    Text(chapter, color = p.text.soft(0.88f), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                val metaLine = listOfNotNull(
                    timeLeftLabel,
                    book.duration.takeIf(String::isNotBlank),
                    lastReadLabel?.let { "last read $it" },
                ).joinToString(" · ")
                if (metaLine.isNotBlank()) {
                    Text(metaLine, color = p.muted, style = MaterialTheme.typography.bodySmall.tabular(), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Row(
                    Modifier.padding(top = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ProgressLine(
                        value = if (book.imported?.read == true) 1f else book.progress / 100f,
                        color = if (book.imported?.read == true) p.green else p.accent,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        "${if (book.imported?.read == true) 100 else book.progress}%",
                        color = p.accentText,
                        style = MaterialTheme.typography.labelMedium.tabular(),
                    )
                }
            }
        }
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Button(
                onClick = onContinue,
                modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                shape = RoundedCornerShape(12.dp),
                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = p.accent, contentColor = p.onAccent),
            ) {
                Symbol(Glyph.Play, p.onAccent, 15, filled = true)
                Spacer(Modifier.width(7.dp))
                Text(if (book.imported?.read == true) "Read again" else "Continue reading")
            }
            if (onOverview != null) {
                FilledTonalButton(
                    onClick = onOverview,
                    modifier = Modifier.heightIn(min = 44.dp),
                    shape = RoundedCornerShape(12.dp),
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp),
                    colors = ButtonDefaults.filledTonalButtonColors(
                        containerColor = if (surface.eink) p.base else p.surface,
                        contentColor = p.text,
                    ),
                ) {
                    Text("Overview")
                }
            }
            if (hasMenu) {
                Box {
                    GlyphButton(Glyph.More, "Book options") { menuOpen = true }
                    HomeBookMenu(
                        expanded = menuOpen,
                        book = book,
                        onDismiss = { menuOpen = false },
                        onOverview = { menuOpen = false; onOverview?.invoke() },
                        lastingTalesSummary = lastingTalesSummary,
                        onLastingTales = onLastingTales?.let { fn -> { menuOpen = false; fn() } },
                        onToggleRead = onToggleRead?.let { fn -> { menuOpen = false; fn() } },
                        onHideRecent = onHideRecent?.let { fn -> { menuOpen = false; fn() } },
                        onResetData = onResetData?.let { fn -> { menuOpen = false; fn() } },
                        onDelete = onDelete?.let { fn -> { menuOpen = false; fn() } },
                    )
                }
            }
        }
    }
}

@Composable
private fun TodayCard(
    goal: Int,
    stats: TodayReadingSummary,
    trackerSettings: ReadingTrackerSettings,
    language: BookLanguage = BookLanguage.Simplified,
    onActivity: () -> Unit,
    onEditGoal: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val nf = java.text.NumberFormat.getIntegerInstance()
    val effSecs = stats.effectiveSeconds(trackerSettings.goalListening)
    val effChars = stats.effectiveChars(trackerSettings.goalListening)
    val timeGoal = trackerSettings.dailyGoalMinutes
    val charGoal = trackerSettings.dailyGoalChars
    val unitPlural = when {
        language == BookLanguage.Korean -> "syllables"
        language.isLatin -> "words"
        else -> "chars"
    }
    val ringPrimary = when {
        effSecs in 1..59 -> "${effSecs}s"
        else -> "${effSecs / 60}m"
    }
    val ringSub = if (timeGoal > 0) "of ${timeGoal}m" else "today"
    val charsLabel = nf.format(effChars)
    val charsSub = if (charGoal > 0) "of ${nf.format(charGoal)} $unitPlural" else "$unitPlural read"
    val streakLabel = if (stats.streakDays == 1) "1-day streak" else "${stats.streakDays}-day streak"
    val streakFull = if (stats.longestStreakDays > stats.streakDays) "$streakLabel · best ${stats.longestStreakDays}" else streakLabel
    val progress = dailyGoalProgress(effSecs, effChars, timeGoal, charGoal)
    YeduCard(
        modifier = modifier
            .clickable(role = Role.Button, onClick = onActivity)
            .semantics(mergeDescendants = true) {},
        verticalSpacing = 8.dp,
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            DailyGoalRing(
                progress = progress,
                primaryValue = ringPrimary,
                subtitle = ringSub,
                goalMet = (timeGoal > 0 || charGoal > 0) && progress >= 1f,
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "TODAY · ${language.label.uppercase()}",
                        style = kickerStyle(),
                        color = p.muted,
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (onEditGoal != null) {
                        Text(
                            "Edit goal…",
                            style = MaterialTheme.typography.labelMedium,
                            color = p.accentText,
                            modifier = Modifier
                                .clip(RoundedCornerShape(6.dp))
                                .clickable(onClick = onEditGoal)
                                .padding(horizontal = 4.dp, vertical = 2.dp),
                        )
                    } else {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text("Activity", style = MaterialTheme.typography.labelMedium, color = p.accentText)
                            Symbol(Glyph.Next, p.accentText, 14)
                        }
                    }
                }
                Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    Text(charsLabel, style = MaterialTheme.typography.titleLarge.tabular(), color = p.text)
                    Text(
                        charsSub,
                        style = MaterialTheme.typography.bodySmall.tabular(),
                        color = p.muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(bottom = 2.dp),
                    )
                }
                if (stats.listenSecondsToday > 0) {
                    Text(
                        "${formatReadingDuration(stats.secondsToday)} read · ${formatReadingDuration(stats.listenSecondsToday)} listen",
                        style = MaterialTheme.typography.bodySmall.tabular(),
                        color = p.muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                StatusBadge(
                    text = streakFull,
                    accent = if (stats.streakDays > 0) p.peach else p.muted,
                )
            }
        }
    }
}

internal enum class LibrarySubTab(val label: String) {
    Books("Books"),
    Path("Reading path"),
    Catalogues("Catalogues"),
}

internal enum class ShelfStatusFilter(val label: String) {
    All("All"),
    Unread("Unread"),
    Reading("In progress"),
    Read("Read"),
}

internal enum class ShelfCoverageFilter(val label: String) {
    All("Any"),
    High("95%+"),
    Mid("90%+"),
    Low("<90%"),
}

@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
internal fun LibraryScreen(
    library: LibraryReader,
    sort: ShelfSort,
    sortAscending: Boolean = false,
    columns: Set<ShelfColumn>,
    series: Map<String, String>,
    summaries: Map<String, ShelfBookSummary>,
    bookSeconds: Map<String, Int>,
    customColumns: CustomColumnsState,
    analysisProgress: String?,
    onSort: (ShelfSort) -> Unit,
    onToggleSortDirection: (() -> Unit)? = null,
    onBook: (LibraryBook) -> Unit,
    onImport: (() -> Unit)? = null,
    onBulkMarkRead: ((List<ImportedBook>, Boolean) -> Unit)? = null,
    onBulkResetStats: ((List<ImportedBook>) -> Unit)? = null,
    onBulkDelete: ((List<ImportedBook>, Boolean) -> Unit)? = null,
    syncActive: Boolean = false,
    subTab: LibrarySubTab = LibrarySubTab.Books,
    onSubTab: ((LibrarySubTab) -> Unit)? = null,
    onOpenJjwxc: (() -> Unit)? = null,
    onImportAudio: (() -> Unit)? = null,
    selectedBookId: String? = null,
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(),
    measuredCpmByLang: Map<String, Int?> = emptyMap(),
    readingPathContent: (@Composable () -> Unit)? = null,
    cataloguesContent: (@Composable () -> Unit)? = null,
    bookStyleRatings: Map<String, BookStyleRatingInfo> = emptyMap(),
    batchReanalysing: Boolean = false,
    onReanalyzeBooks: ((List<ImportedBook>) -> Unit)? = null,
    onPrepare: ((List<ImportedBook>) -> Unit)? = null,
    onReanalyzeAll: (() -> Unit)? = null,
    onStopReanalysis: (() -> Unit)? = null,
    onContinueBook: ((LibraryBook) -> Unit)? = null,
    places: Map<String, ImportedPlace> = emptyMap(),
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    var query by rememberSaveable { mutableStateOf("") }
    var language by rememberSaveable { mutableStateOf<BookLanguage?>(null) }
    var statusFilter by rememberSaveable { mutableStateOf(ShelfStatusFilter.All) }
    var coverageFilter by rememberSaveable { mutableStateOf(ShelfCoverageFilter.All) }
    var difficultyFilter by rememberSaveable { mutableStateOf<BookDifficultyBand?>(null) }
    var tableView by rememberSaveable { mutableStateOf(false) }
    var customSortColId by rememberSaveable { mutableStateOf<String?>(null) }
    var customFilterColId by rememberSaveable { mutableStateOf<String?>(null) }
    var customFilterValue by rememberSaveable { mutableStateOf("") }
    var filtersOpen by rememberSaveable { mutableStateOf(false) }
    var addSheetOpen by rememberSaveable { mutableStateOf(false) }
    var selecting by rememberSaveable { mutableStateOf(false) }
    var selectedIds by rememberSaveable { mutableStateOf<List<String>>(emptyList()) }
    var confirmBulkReset by remember { mutableStateOf(false) }
    var confirmBulkDelete by remember { mutableStateOf(false) }
    var singleResetTarget by remember { mutableStateOf<ImportedBook?>(null) }
    var singleDeleteTarget by remember { mutableStateOf<ImportedBook?>(null) }
    val selectedSet = remember(selectedIds) { selectedIds.toSet() }
    val importedById = remember(library.books) { library.books.mapNotNull { b -> b.imported?.let { b.id to it } }.toMap() }
    val hasImported = importedById.isNotEmpty()
    val bulkCapable = hasImported && (onBulkMarkRead != null || onBulkResetStats != null || onBulkDelete != null || onReanalyzeBooks != null)
    val activeCustomSortCol = remember(customSortColId, customColumns.columns) {
        customColumns.columns.firstOrNull { it.id == customSortColId }
    }
    val activeCustomFilterCol = remember(customFilterColId, customColumns.columns) {
        customColumns.columns.firstOrNull { it.id == customFilterColId }
    }
    val activeFilterCount = (if (language != null) 1 else 0) +
        (if (statusFilter != ShelfStatusFilter.All) 1 else 0) +
        (if (coverageFilter != ShelfCoverageFilter.All) 1 else 0) +
        (if (difficultyFilter != null) 1 else 0) +
        (if (activeCustomFilterCol != null && customFilterValue.isNotBlank()) 1 else 0)

    fun clearAllFilters() {
        query = ""
        language = null
        statusFilter = ShelfStatusFilter.All
        coverageFilter = ShelfCoverageFilter.All
        difficultyFilter = null
        customFilterColId = null
        customFilterValue = ""
    }

    val filter = remember(library, sort, sortAscending, query, language, statusFilter, coverageFilter, difficultyFilter, series, summaries, bookSeconds, customColumns, activeCustomSortCol?.id, activeCustomFilterCol?.id, customFilterValue, bookStyleRatings, places, trackerSettings, measuredCpmByLang) {
        ShelfFilter(
            library.books, sort, sortAscending, query, language, statusFilter, coverageFilter,
            series, summaries, bookSeconds, customColumns,
            customSortColumnId = activeCustomSortCol?.id,
            customFilterColumnId = activeCustomFilterCol?.id,
            customFilterValue = customFilterValue,
            difficultyFilter = difficultyFilter,
            bookStyleRatings = bookStyleRatings,
            places = places,
            trackerSettings = trackerSettings,
            measuredCpmByLang = measuredCpmByLang,
        )
    }
    val initialMatch = remember(filter) {
        lastShelfFilterMatch?.takeIf { it.first == filter }
    }
    val matches by produceState(initialMatch, filter) {
        if (value?.first == filter) return@produceState
        val computed = filter to withContext(Dispatchers.Default) { filter.apply() }
        lastShelfFilterMatch = computed
        value = computed
    }
    val visible = (initialMatch ?: matches)?.takeIf { it.first == filter }?.second
    val selectedBooks = remember(selectedSet, importedById) {
        selectedSet.mapNotNull { importedById[it] }
    }
    val eink = LocalEInkSettings.current
    val libPageSize = 10
    val allVisible = visible.orEmpty()
    val totalLibPages = if (!BuildConfig.EREADER_BUILD && eink.paginatedLists && allVisible.size > libPageSize) {
        (allVisible.size + libPageSize - 1) / libPageSize
    } else {
        1
    }
    var libPage by rememberSaveable(query, language, statusFilter, coverageFilter, sort, sortAscending) {
        mutableIntStateOf(0)
    }
    val safeLibPage = libPage.coerceIn(0, (totalLibPages - 1).coerceAtLeast(0))
    val displayedBooks = if (totalLibPages > 1) {
        allVisible.drop(safeLibPage * libPageSize).take(libPageSize)
    } else {
        allVisible
    }

    val libListState = rememberLazyListState()
    val tableHScroll = rememberScrollState()

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wideTableEligible = maxWidth >= 700.dp
        val controls = @Composable {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OutlinedTextField(
                            value = query,
                            onValueChange = { query = it },
                            modifier = Modifier.weight(1f),
                            placeholder = { Text("Search title, author, series…", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            singleLine = true,
                            leadingIcon = { Symbol(Glyph.Find, p.muted, 18) },
                            trailingIcon = if (query.isNotEmpty()) {
                                { GlyphButton(Glyph.Close, "Clear search") { query = "" } }
                            } else null,
                            shape = RoundedCornerShape(14.dp),
                        )
                        val filterShape = RoundedCornerShape(14.dp)
                        val hasFilters = activeFilterCount > 0
                        val filterBg = when {
                            hasFilters && surface.eink -> p.text
                            hasFilters -> p.accent.copy(alpha = if (p.dark) 0.22f else 0.14f)
                            else -> p.mantle
                        }
                        val filterFg = when {
                            hasFilters && surface.eink -> p.onAccent
                            hasFilters -> p.accentText
                            else -> p.text
                        }
                        Row(
                            modifier = Modifier
                                .heightIn(min = 52.dp)
                                .clip(filterShape)
                                .background(filterBg)
                                .border(
                                    if (surface.eink || hasFilters) 1.5.dp else 1.dp,
                                    if (hasFilters) p.accent else p.border.copy(alpha = if (surface.eink) 1f else 0.7f),
                                    filterShape,
                                )
                                .clickable(role = Role.Button) { filtersOpen = true }
                                .padding(horizontal = 13.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Symbol(Glyph.Filter, filterFg, 17)
                            Text(
                                if (hasFilters) "Filter ($activeFilterCount)" else "Filter",
                                style = MaterialTheme.typography.labelLarge.tabular(),
                                color = filterFg,
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                        if (BuildConfig.EREADER_BUILD && onImport != null && !selecting) {
                            Box(
                                Modifier.heightIn(min = 52.dp).widthIn(min = 52.dp).clip(filterShape).border(1.5.dp, p.border, filterShape)
                                    .clickable(role = Role.Button, onClickLabel = "Add book") { addSheetOpen = true },
                                contentAlignment = Alignment.Center,
                            ) { Symbol(Glyph.AddBooks, p.text, 20) }
                        }
                    }

                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        val shown = visible?.size
                        val activeSortLabel = activeCustomSortCol?.name ?: sort.label
                        Row(
                            modifier = Modifier.weight(1f),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            Text(
                                shown?.let {
                                    "${formatCount(it)} book${if (it == 1) "" else "s"} · $activeSortLabel"
                                }.orEmpty(),
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall.tabular(),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
                            if (shown != null) {
                                Symbol(if (sortAscending) Glyph.ArrowUp else Glyph.ArrowDown, p.muted, 13)
                            }
                        }
                        if (activeFilterCount > 0 || query.isNotBlank()) {
                            TextButton(
                                onClick = ::clearAllFilters,
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                            ) { Text("Clear", color = p.accentText) }
                        }
                        if (wideTableEligible) {
                            TextButton(
                                onClick = { tableView = !tableView },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                            ) {
                                Symbol(if (tableView) Glyph.List else Glyph.Table, p.accentText, 15)
                                Spacer(Modifier.width(4.dp))
                                Text(if (tableView) "Cards" else "Table", color = p.accentText)
                            }
                        }
                        if (hasImported && (onReanalyzeAll != null || onStopReanalysis != null)) {
                            if (batchReanalysing && onStopReanalysis != null) {
                                TextButton(
                                    onClick = onStopReanalysis,
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                ) {
                                    Symbol(Glyph.Stop, p.red, 15)
                                    Spacer(Modifier.width(4.dp))
                                    Text("Stop", color = p.red)
                                }
                            } else if (onReanalyzeAll != null) {
                                TextButton(
                                    onClick = onReanalyzeAll,
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                ) {
                                    Symbol(Glyph.Refresh, p.accentText, 15)
                                    Spacer(Modifier.width(4.dp))
                                    Text("Reanalyse all", color = p.accentText)
                                }
                            }
                        }
                        if (bulkCapable) {
                            TextButton(
                                onClick = {
                                    selecting = !selecting
                                    if (!selecting) selectedIds = emptyList()
                                },
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                            ) {
                                if (!selecting) {
                                    Symbol(Glyph.Selected, p.accentText, 15)
                                    Spacer(Modifier.width(4.dp))
                                }
                                Text(if (selecting) "Done" else "Select", color = p.accentText)
                            }
                        }
                    }

                    if (selecting && bulkCapable) {
                        val visibleImportedIds = visible.orEmpty().mapNotNull { it.imported?.id }
                        val allSelected = visibleImportedIds.isNotEmpty() && visibleImportedIds.all { it in selectedSet }
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .pageGroup()
                                .clip(RoundedCornerShape(12.dp))
                                .background(p.surface)
                                .border(1.dp, p.border, RoundedCornerShape(12.dp))
                                .padding(10.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    "${selectedBooks.size} selected",
                                    Modifier.weight(1f),
                                    style = MaterialTheme.typography.titleSmall.tabular(),
                                )
                                TextButton(onClick = {
                                    selectedIds = if (allSelected) emptyList() else visibleImportedIds
                                }) { Text(if (allSelected) "None" else "All") }
                            }
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                onBulkMarkRead?.let { fn ->
                                    OutlinedButton(
                                        enabled = selectedBooks.any { !it.read },
                                        onClick = {
                                            fn(selectedBooks.filterNot { it.read }, true)
                                            selecting = false
                                            selectedIds = emptyList()
                                        },
                                    ) { Text("Mark read") }
                                    OutlinedButton(
                                        enabled = selectedBooks.any { it.read },
                                        onClick = {
                                            fn(selectedBooks.filter { it.read }, false)
                                            selecting = false
                                            selectedIds = emptyList()
                                        },
                                    ) { Text("Unmark read") }
                                }
                                onPrepare?.let { fn ->
                                    OutlinedButton({ fn(selectedBooks) }, enabled = selectedBooks.isNotEmpty()) {
                                        Text(if (selectedBooks.size == 1) "Prepare to read" else "Compare coverage")
                                    }
                                }
                                onReanalyzeBooks?.let { fn ->
                                    OutlinedButton(
                                        enabled = selectedBooks.isNotEmpty() && !batchReanalysing,
                                        onClick = {
                                            fn(selectedBooks)
                                            selecting = false
                                            selectedIds = emptyList()
                                        },
                                    ) { Text("Reanalyse (${selectedBooks.size})") }
                                }
                                onBulkResetStats?.let {
                                    OutlinedButton(
                                        enabled = selectedBooks.isNotEmpty(),
                                        onClick = { confirmBulkReset = true },
                                    ) { Text("Reset stats") }
                                }
                                onBulkDelete?.let {
                                    OutlinedButton(
                                        enabled = selectedBooks.isNotEmpty(),
                                        onClick = { confirmBulkDelete = true },
                                    ) { Text("Delete", color = if (selectedBooks.isNotEmpty()) p.red else p.muted) }
                                }
                            }
                        }
                    }
                    if (analysisProgress != null) {
                        Text(analysisProgress, color = p.muted, style = MaterialTheme.typography.bodySmall)
                    if (!BuildConfig.EREADER_BUILD) {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                    }
                    }
                }
        }
        Column(Modifier.fillMaxSize()) {
            val availableSubTabs = remember(readingPathContent, cataloguesContent) {
                buildList {
                    add(LibrarySubTab.Books)
                    if (readingPathContent != null) add(LibrarySubTab.Path)
                    if (cataloguesContent != null) add(LibrarySubTab.Catalogues)
                }
            }
            val effectiveSubTab = if (subTab in availableSubTabs) subTab else LibrarySubTab.Books
            val inTabs = onSubTab != null && availableSubTabs.size > 1
            if (inTabs && BuildConfig.EREADER_BUILD) {
                PageTabs(availableSubTabs.map { it.label }, availableSubTabs.indexOf(effectiveSubTab).coerceAtLeast(0)) {
                    onSubTab(availableSubTabs[it])
                }
            } else if (onSubTab != null && inTabs) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .padding(
                            horizontal = if (surface.eink) 14.dp else 20.dp,
                            vertical = if (surface.eink) 6.dp else 8.dp,
                        ),
                ) {
                    YeduSegmentedControl(
                        options = availableSubTabs,
                        selectedOption = effectiveSubTab,
                        label = { it.label },
                        onSelect = onSubTab,
                    )
                }
            }

            when (effectiveSubTab) {
                LibrarySubTab.Path -> Box(Modifier.weight(1f).fillMaxWidth()) {
                    readingPathContent?.invoke()
                }
                LibrarySubTab.Catalogues -> Box(Modifier.weight(1f).fillMaxWidth()) {
                    cataloguesContent?.invoke()
                }
                LibrarySubTab.Books -> {
                    // The search and the counts stay where they are while the books turn.
                    if (BuildConfig.EREADER_BUILD) Box(Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(top = 8.dp, bottom = 2.dp)) { controls() }
                    PagedLazyColumn(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth(),
                    state = libListState,
                    contentPadding = if (surface.eink) {
                        PaddingValues(start = 14.dp, top = 6.dp, end = 14.dp, bottom = 6.dp)
                    } else {
                        PaddingValues(start = 20.dp, top = 6.dp, end = 20.dp, bottom = 84.dp)
                    },
                    verticalArrangement = Arrangement.spacedBy(if (surface.eink) 6.dp else 10.dp),
                ) {
                    if (onImport != null && library.books.none { it.imported != null }) {
                        item {
                            YeduCard {
                                SectionHeading("Your library is empty")
                                Text(
                                    if (library.books.isEmpty()) "Add an EPUB or TXT to start reading."
                                    else "The books below are samples. Add an EPUB or TXT to start reading your own.",
                                    color = p.muted,
                                )
                                Button(onImport) {
                                    Symbol(Glyph.AddBooks, p.onAccent, 16)
                                    Spacer(Modifier.width(6.dp))
                                    Text("Add a book")
                                }
                            }
                        }
                    }
                    if (!BuildConfig.EREADER_BUILD) item { controls() }
                    if (visible == null) {
                        item { Text("Loading books…", color = p.muted) }
                    } else if (visible.isEmpty()) {
                        item {
                            YeduCard {
                                Text("No matching books", style = MaterialTheme.typography.titleSmall)
                                Text(
                                    if (activeFilterCount > 0 || query.isNotBlank()) "Try clearing your search or active filters."
                                    else "Tap Add book below to import an EPUB or TXT.",
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                                if (activeFilterCount > 0 || query.isNotBlank()) {
                                    Button(onClick = ::clearAllFilters) { Text("Clear filters") }
                                }
                            }
                        }
                    }
                    if (totalLibPages > 1) {
                        item(key = "lib-pager-top") {
                            EInkPagerBar(
                                pageIndex = safeLibPage,
                                pageCount = totalLibPages,
                                totalItems = allVisible.size,
                                itemLabel = "books",
                                onPage = { libPage = it },
                            )
                        }
                    }
                    if (wideTableEligible && tableView && displayedBooks.isNotEmpty()) {
                        val activeCols = run {
                            val list = ShelfColumn.entries.filter { it in columns && it != ShelfColumn.Title }
                            if (list.isEmpty()) listOf(ShelfColumn.Language, ShelfColumn.Coverage, ShelfColumn.Difficulty, ShelfColumn.Progress) else list
                        }
                        val shownCustomCols = customColumns.columns.filter { it.showOnShelf }
                        item(key = "lib-table-header", contentType = "lib-table-header") {
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(topStart = 12.dp, topEnd = 12.dp))
                                    .background(p.surface)
                                    .border(1.dp, p.border, RoundedCornerShape(topStart = 12.dp, topEnd = 12.dp))
                                    .horizontalScroll(tableHScroll)
                                    .padding(horizontal = 12.dp, vertical = 9.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text("Book", style = MaterialTheme.typography.labelMedium, color = p.muted, modifier = Modifier.width(220.dp))
                                activeCols.forEach { col ->
                                    Text(col.label, style = MaterialTheme.typography.labelMedium, color = p.muted, modifier = Modifier.width(110.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                shownCustomCols.forEach { cc ->
                                    Text(cc.name, style = MaterialTheme.typography.labelMedium, color = p.muted, modifier = Modifier.width(110.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                            }
                        }
                        items(displayedBooks, key = { "tbl/${it.id}" }, contentType = { "lib-table-row" }) { book ->
                            val summary = summaries[book.id]
                            val secs = bookSeconds[book.id] ?: 0
                            Column(Modifier.fillMaxWidth().background(p.mantle)) {
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .clickable { onBook(book) }
                                        .horizontalScroll(tableHScroll)
                                        .padding(horizontal = 12.dp, vertical = 9.dp),
                                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(
                                        book.title,
                                        style = MaterialTheme.typography.bodyMedium,
                                        fontWeight = FontWeight.Medium,
                                        color = p.text,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.width(220.dp),
                                    )
                                    activeCols.forEach { col ->
                                        val cell = formatShelfColumnValue(
                                            col = col,
                                            book = book,
                                            summary = summary,
                                            secs = secs,
                                            seriesLabel = series[book.id],
                                            styleInfo = bookStyleRatings[book.id],
                                            place = places[book.id],
                                            trackerSettings = trackerSettings,
                                            measuredCpmByLang = measuredCpmByLang,
                                        ) ?: "—"
                                        if (col == ShelfColumn.ReadStatus && book.imported?.read == true) {
                                            Row(
                                                modifier = Modifier.width(110.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(3.dp),
                                            ) {
                                                Symbol(Glyph.Confirm, p.tealText, 13)
                                                Text(
                                                    cell,
                                                    style = MaterialTheme.typography.bodySmall.tabular(),
                                                    color = p.tealText,
                                                    maxLines = 1,
                                                    overflow = TextOverflow.Ellipsis,
                                                )
                                            }
                                        } else {
                                            Text(
                                                cell,
                                                style = MaterialTheme.typography.bodySmall.tabular(),
                                                color = p.text,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                modifier = Modifier.width(110.dp),
                                            )
                                        }
                                    }
                                    shownCustomCols.forEach { cc ->
                                        val raw = customColumns.valueFor(book.id, cc.id)
                                        val formatted = if (raw.isBlank()) "—" else cc.type.formatValue(raw)
                                        Text(
                                            formatted,
                                            style = MaterialTheme.typography.bodySmall,
                                            color = p.text,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.width(110.dp),
                                        )
                                    }
                                }
                                HorizontalDivider(color = p.border.soft(0.45f))
                            }
                        }
                    } else items(displayedBooks, key = { it.id }, contentType = { "lib-book-card" }) { book ->
                        val shape = RoundedCornerShape(if (surface.eink) 8.dp else 14.dp)
                        val summary = summaries[book.id]
                        val secs = bookSeconds[book.id] ?: 0
                        val imp = book.imported
                        val isChecked = book.id in selectedSet
                        val isActivePane = selectedBookId == book.id
                        fun toggleSelect() {
                            if (imp == null) return
                            selectedIds = if (isChecked) selectedIds - book.id else selectedIds + book.id
                        }
                        val rowBg = when {
                            surface.eink && ((selecting && isChecked) || isActivePane) -> p.surface
                            surface.eink -> p.base
                            (selecting && isChecked) || isActivePane -> p.accent.copy(alpha = if (p.dark) 0.16f else 0.11f)
                            else -> p.mantle
                        }
                        val rowBorder = when {
                            (selecting && isChecked) || isActivePane -> p.accent
                            surface.eink -> p.border
                            else -> p.border.soft(if (p.dark) 0.50f else 0.68f)
                        }
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(shape)
                                .background(rowBg)
                                .border(
                                    if (surface.eink && (isActivePane || (selecting && isChecked))) 3.dp else if (surface.eink || isActivePane || (selecting && isChecked)) 1.5.dp else 1.dp,
                                    rowBorder,
                                    shape,
                                )
                                .combinedClickable(
                                    onClick = { if (selecting && imp != null) toggleSelect() else onBook(book) },
                                    onLongClick = {
                                        if (bulkCapable && imp != null) {
                                            selecting = true
                                            if (!isChecked) selectedIds = selectedIds + book.id
                                        }
                                    },
                                )
                                .semantics(mergeDescendants = true) {}
                                .padding(if (surface.eink) 9.dp else 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(if (surface.eink) 10.dp else 12.dp),
                        ) {
                            if (selecting) {
                                Checkbox(
                                    checked = isChecked,
                                    enabled = imp != null,
                                    onCheckedChange = { toggleSelect() },
                                )
                            }
                            Cover(book, Modifier.width(if (surface.eink) 40.dp else 50.dp))
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (surface.eink) 3.dp else 5.dp)) {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Text(
                                        book.title,
                                        style = MaterialTheme.typography.titleMedium,
                                        fontFamily = if (book.language != BookLanguage.Korean && hasEastAsian(book.title)) LocalChineseUiFont.current else null,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f),
                                    )
                                    if (summary != null) {
                                        val sInfo = bookStyleRatings[book.id]
                                        val band = effectiveDifficultyBand(summary.coveragePercent, sInfo?.styleOffset ?: 0.0)
                                        if (band != null && sInfo != null) {
                                            StatusBadge("${band.label} · ${summary.coveragePercent.roundToInt()}%", accent = difficultyBandColor(band))
                                        } else {
                                            DifficultyPill(summary.coveragePercent)
                                        }
                                    } else if (imp == null) {
                                        StatusBadge("Sample", accent = p.muted)
                                    }
                                    if (!selecting && imp != null) {
                                        var rowMenuOpen by remember(book.id) { mutableStateOf(false) }
                                        Box {
                                            GlyphButton(Glyph.More, "Book options") { rowMenuOpen = true }
                                            DropdownMenu(expanded = rowMenuOpen, onDismissRequest = { rowMenuOpen = false }) {
                                                if (onContinueBook != null) {
                                                    DropdownMenuItem(
                                                        text = { Text("Read now") },
                                                        leadingIcon = { Symbol(Glyph.Play, p.text, 18) },
                                                        onClick = { rowMenuOpen = false; onContinueBook(book) },
                                                    )
                                                }
                                                DropdownMenuItem(
                                                    text = { Text("Overview") },
                                                    leadingIcon = { Symbol(Glyph.BookAnalysis, p.text, 18) },
                                                    onClick = { rowMenuOpen = false; onBook(book) },
                                                )
                                                EditBookItem(imp) { rowMenuOpen = false }
                                                ReplaceFileItem(imp) { rowMenuOpen = false }
                                                onPrepare?.let { fn ->
                                                    DropdownMenuItem(
                                                        text = { Text("Prepare to read") },
                                                        leadingIcon = { Symbol(Glyph.ReadingPath, p.text, 18) },
                                                        onClick = { rowMenuOpen = false; fn(listOf(imp)) },
                                                    )
                                                }
                                                onBulkMarkRead?.let { fn ->
                                                    DropdownMenuItem(
                                                        text = { Text(if (imp.read) "Unmark read" else "Mark read") },
                                                        leadingIcon = { Symbol(Glyph.Complete, p.text, 18) },
                                                        onClick = { rowMenuOpen = false; fn(listOf(imp), !imp.read) },
                                                    )
                                                }
                                                onReanalyzeBooks?.let { fn ->
                                                    DropdownMenuItem(
                                                        text = { Text("Reanalyse") },
                                                        leadingIcon = { Symbol(Glyph.Refresh, p.text, 18) },
                                                        onClick = { rowMenuOpen = false; fn(listOf(imp)) },
                                                    )
                                                }
                                                onBulkResetStats?.let {
                                                    DropdownMenuItem(
                                                        text = { Text("Reset stats…") },
                                                        leadingIcon = { Symbol(Glyph.Restore, p.text, 18) },
                                                        onClick = { rowMenuOpen = false; singleResetTarget = imp },
                                                    )
                                                }
                                                onBulkDelete?.let {
                                                    HorizontalDivider(color = p.border.soft(0.6f))
                                                    DropdownMenuItem(
                                                        text = { Text("Delete", color = p.red) },
                                                        leadingIcon = { Symbol(Glyph.Delete, p.red, 18) },
                                                        onClick = { rowMenuOpen = false; singleDeleteTarget = imp },
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                                val subtitleParts = buildList {
                                    series[book.id]?.takeIf(String::isNotBlank)?.let(::add)
                                    if (book.subtitle.isNotBlank()) add(book.subtitle)
                                    else if (ShelfColumn.Language in columns) add(book.language.label)
                                }.joinToString(" · ")
                                if (subtitleParts.isNotBlank()) {
                                    Text(
                                        subtitleParts,
                                        color = p.muted,
                                        style = MaterialTheme.typography.bodySmall,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                                Row(
                                    Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    ProgressLine(
                                        value = if (imp?.read == true) 1f else book.progress / 100f,
                                        color = if (imp?.read == true) p.green else p.accent,
                                        modifier = Modifier.weight(1f),
                                    )
                                    val timeLeft = if (imp?.read == true) {
                                        null
                                    } else {
                                        summary?.totalCharacters?.toInt()?.let { totalChars ->
                                            val manual = trackerSettings.manualCpm(book.language)
                                            val measured = measuredCpmByLang[book.language.dictCode]
                                            val cpm = (manual.takeIf { it > 0 } ?: measured ?: trackerSettings.fallbackSpeed(book.language)).coerceAtLeast(30)
                                            estimateBookTimeLeftLabel(totalChars, book.progress, cpm)
                                        }
                                    }
                                    if (imp?.read == true) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                                        ) {
                                            Symbol(Glyph.Confirm, p.tealText, 13)
                                            Text(
                                                "Read",
                                                style = MaterialTheme.typography.labelSmall.tabular(),
                                                color = p.tealText,
                                                maxLines = 1,
                                                softWrap = false,
                                            )
                                        }
                                    } else {
                                        Text(
                                            if (timeLeft != null) "${book.progress}% · $timeLeft" else "${book.progress}%",
                                            style = MaterialTheme.typography.labelSmall.tabular(),
                                            color = p.muted,
                                            maxLines = 1,
                                            softWrap = false,
                                        )
                                    }
                                }
                                val extraDetails = buildList {
                                    columns.forEach { column ->
                                        if (column in setOf(ShelfColumn.Title, ShelfColumn.Language, ShelfColumn.Progress, ShelfColumn.Coverage, ShelfColumn.Series)) return@forEach
                                        formatShelfColumnValue(
                                            col = column,
                                            book = book,
                                            summary = summary,
                                            secs = secs,
                                            seriesLabel = series[book.id],
                                            styleInfo = bookStyleRatings[book.id],
                                            place = places[book.id],
                                            trackerSettings = trackerSettings,
                                            measuredCpmByLang = measuredCpmByLang,
                                        )?.let(::add)
                                    }
                                    addAll(customColumns.shelfLabelsFor(book.id))
                                }.joinToString(" · ")
                                if (extraDetails.isNotEmpty()) {
                                    Text(
                                        extraDetails,
                                        color = p.muted,
                                        style = MaterialTheme.typography.labelSmall.tabular(),
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        }
                    }
                }
                }
            }
        }

        // It would stand on the page bar of the e-reader edition, which has it beside the search.
        if (!BuildConfig.EREADER_BUILD && subTab == LibrarySubTab.Books && !selecting && onImport != null) {
            ExtendedFloatingActionButton(
                onClick = { addSheetOpen = true },
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(16.dp),
                containerColor = p.accent,
                contentColor = p.onAccent,
                shape = RoundedCornerShape(16.dp),
                icon = { Symbol(Glyph.AddBooks, p.onAccent, 18) },
                text = { Text("Add book", style = MaterialTheme.typography.labelLarge) },
            )
        }
    }

    if (filtersOpen) {
        YeduSheet(
            close = { filtersOpen = false },
            color = p.base,
            whole = true,
            contentColor = p.text,
        ) {
            PagedColumn(
                modifier = Modifier
                    .fillMaxWidth(),
                inner = Modifier
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("Filter & sort", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                    if (activeFilterCount > 0 || query.isNotBlank()) {
                        TextButton(onClick = ::clearAllFilters) { Text("Reset all", color = p.accentText) }
                    }
                }

                val visCodes = LocalVisibleLangCodes.current
                val filterLangs = remember(visCodes, library.books, language) {
                    val extra = buildList {
                        library.books.forEach { add(it.language.dictCode) }
                        language?.let { add(it.dictCode) }
                    }
                    visibleBookLanguages(visCodes, extra, BookLanguage.entries)
                }
                YeduKeyedDropdown(
                    label = "Language",
                    items = listOf(null to "All languages") + filterLangs.map { it to it.label },
                    selectedKey = language,
                    onSelect = { language = it },
                )

                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Reading status", color = p.muted, style = MaterialTheme.typography.labelMedium)
                    YeduSegmentedControl(
                        options = ShelfStatusFilter.entries,
                        selectedOption = statusFilter,
                        label = { it.label },
                        onSelect = { statusFilter = it },
                    )
                }

                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Difficulty (5-band)", color = p.muted, style = MaterialTheme.typography.labelMedium)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FilterChip(
                            selected = difficultyFilter == null,
                            onClick = { difficultyFilter = null },
                            label = { Text("Any") },
                        )
                        BookDifficultyBand.entries.forEach { band ->
                            FilterChip(
                                selected = difficultyFilter == band,
                                onClick = { difficultyFilter = band },
                                label = { Text(band.label) },
                            )
                        }
                    }
                }

                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Coverage", color = p.muted, style = MaterialTheme.typography.labelMedium)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ShelfCoverageFilter.entries.forEach { option ->
                            FilterChip(
                                selected = coverageFilter == option,
                                onClick = { coverageFilter = option },
                                label = { Text(option.label) },
                            )
                        }
                    }
                }

                if (customColumns.columns.isNotEmpty()) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Custom column", color = p.muted, style = MaterialTheme.typography.labelMedium)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            FilterChip(
                                selected = activeCustomFilterCol == null,
                                onClick = { customFilterColId = null; customFilterValue = "" },
                                label = { Text("Any") },
                            )
                            customColumns.columns.forEach { col ->
                                FilterChip(
                                    selected = activeCustomFilterCol?.id == col.id,
                                    onClick = {
                                        if (customFilterColId != col.id) {
                                            customFilterColId = col.id
                                            customFilterValue = ""
                                        }
                                    },
                                    label = { Text(col.name) },
                                )
                            }
                        }
                        activeCustomFilterCol?.let { col ->
                            when (col.type) {
                                CustomColumnType.YesNo -> YeduSegmentedControl(
                                    options = listOf("" to "Any", "yes" to "Yes", "no" to "No", "unset" to "Unset"),
                                    selectedOption = listOf("" to "Any", "yes" to "Yes", "no" to "No", "unset" to "Unset")
                                        .firstOrNull { it.first == customFilterValue } ?: ("" to "Any"),
                                    label = { it.second },
                                    onSelect = { customFilterValue = it.first },
                                )
                                CustomColumnType.Rating -> FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    listOf("" to "", "1" to "+", "2" to "+", "3" to "+", "4" to "+", "5" to "").forEach { (v, suffix) ->
                                        val sel = customFilterValue == v
                                        FilterChip(
                                            selected = sel,
                                            onClick = { customFilterValue = v },
                                            label = {
                                                if (v.isEmpty()) {
                                                    Text("Any")
                                                } else {
                                                    Row(
                                                        verticalAlignment = Alignment.CenterVertically,
                                                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                                                    ) {
                                                        Text(v)
                                                        Symbol(Glyph.Rating, if (sel) p.accentText else p.muted, 13, filled = true)
                                                        if (suffix.isNotEmpty()) Text(suffix)
                                                    }
                                                }
                                            },
                                        )
                                    }
                                }
                                CustomColumnType.Number, CustomColumnType.Date, CustomColumnType.Text -> {
                                    val hint = when (col.type) {
                                        CustomColumnType.Number -> "Value, >=5, <=10, or 1..5"
                                        CustomColumnType.Date -> "YYYY or YYYY-MM"
                                        else -> "Filter ${col.name}…"
                                    }
                                    OutlinedTextField(
                                        value = customFilterValue,
                                        onValueChange = { customFilterValue = it },
                                        placeholder = { Text(hint) },
                                        singleLine = true,
                                        modifier = Modifier.fillMaxWidth(),
                                        shape = RoundedCornerShape(12.dp),
                                    )
                                }
                            }
                        }
                    }
                }

                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("Sort by", color = p.muted, style = MaterialTheme.typography.labelMedium, modifier = Modifier.weight(1f))
                        if (onToggleSortDirection != null) {
                            TextButton(onClick = onToggleSortDirection) {
                                Text(if (sortAscending) "Ascending" else "Descending", color = p.accentText)
                                Spacer(Modifier.width(4.dp))
                                Symbol(if (sortAscending) Glyph.ArrowUp else Glyph.ArrowDown, p.accentText, 15)
                            }
                        }
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ShelfSort.entries.forEach { option ->
                            FilterChip(
                                selected = activeCustomSortCol == null && option == sort,
                                onClick = { customSortColId = null; onSort(option) },
                                label = { Text(option.label) },
                            )
                        }
                        customColumns.columns.forEach { col ->
                            FilterChip(
                                selected = activeCustomSortCol?.id == col.id,
                                onClick = { customSortColId = col.id },
                                label = { Text(col.name) },
                            )
                        }
                    }
                }

                Button(
                    onClick = { filtersOpen = false },
                    modifier = Modifier.fillMaxWidth().heightIn(min = 46.dp),
                    shape = RoundedCornerShape(12.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = p.accent, contentColor = p.onAccent),
                ) {
                    val count = visible?.size ?: 0
                    Text("Show ${formatCount(count)} book${if (count == 1) "" else "s"}")
                }
            }
        }
    }

    if (addSheetOpen) {
        YeduSheet(
            close = { addSheetOpen = false },
            color = p.base,
            whole = true,
            contentColor = p.text,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                SheetTitle("Add to Library", style = MaterialTheme.typography.titleLarge)
                PreferenceGroupCard {
                    PreferenceRow(
                        title = "Import EPUB or TXT files",
                        detail = "Choose local books from device storage",
                        glyph = Glyph.Import,
                        onClick = {
                            addSheetOpen = false
                            onImport?.invoke()
                        },
                    )
                    if (onImportAudio != null) {
                        PreferenceDivider()
                        PreferenceRow(
                            title = "Import audio package (.hbook)",
                            detail = "Offline narration and synced read-aloud audio",
                            glyph = Glyph.Audiobook,
                            onClick = {
                                addSheetOpen = false
                                onImportAudio()
                            },
                        )
                    }
                    if (onSubTab != null && cataloguesContent != null) {
                        val catFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
                        val catDetail = buildList {
                            if (catFlags.hasZh) {
                                add("DuChinese")
                                add("Slow Chinese")
                            }
                            if (catFlags.hasKo) add("두루책방")
                        }.joinToString(", ").ifEmpty { "Online graded reading catalogues" }
                        PreferenceDivider()
                        PreferenceRow(
                            title = "Browse online catalogues",
                            detail = catDetail,
                            glyph = Glyph.Browse,
                            onClick = {
                                addSheetOpen = false
                                onSubTab(LibrarySubTab.Catalogues)
                            },
                        )
                    }
                    if (onOpenJjwxc != null) {
                        PreferenceDivider()
                        PreferenceRow(
                            title = "晋江文学城 (JJWXC)",
                            detail = "Import web novels from your JJWXC bookshelf",
                            glyph = Glyph.Browse,
                            onClick = {
                                addSheetOpen = false
                                onOpenJjwxc()
                            },
                        )
                    }
                }
            }
        }
    }

    if (confirmBulkReset && onBulkResetStats != null && selectedBooks.isNotEmpty()) {
        AlertDialog(
            onDismissRequest = { confirmBulkReset = false },
            title = { Text("Reset reading data for ${selectedBooks.size} book${if (selectedBooks.size == 1) "" else "s"}?") },
            text = {
                Text(
                    buildString {
                        append("Clears saved reading positions, reading time and amount read for the selected books. Book files stay in your library.")
                        if (syncActive) append(" This will also reset them on synced devices.")
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    val targets = selectedBooks
                    confirmBulkReset = false
                    selecting = false
                    selectedIds = emptyList()
                    onBulkResetStats(targets)
                }) { Text("Reset", color = p.red) }
            },
            dismissButton = { TextButton(onClick = { confirmBulkReset = false }) { Text("Cancel") } },
        )
    }

    if (confirmBulkDelete && onBulkDelete != null && selectedBooks.isNotEmpty()) {
        AdaptiveDeleteBooksDialog(
            titles = selectedBooks.map { it.title },
            syncActive = syncActive,
            onDismiss = { confirmBulkDelete = false },
            onConfirm = { deleteAllDevices ->
                val targets = selectedBooks
                confirmBulkDelete = false
                selecting = false
                selectedIds = emptyList()
                onBulkDelete(targets, deleteAllDevices)
            },
        )
    }
    singleResetTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { singleResetTarget = null },
            title = { Text("Reset reading data?") },
            text = { Text("Clears saved reading position, reading time and amount read for “${target.title}”.") },
            confirmButton = {
                TextButton(onClick = {
                    val b = target
                    singleResetTarget = null
                    onBulkResetStats?.invoke(listOf(b))
                }) { Text("Reset", color = p.red) }
            },
            dismissButton = { TextButton(onClick = { singleResetTarget = null }) { Text("Cancel") } },
        )
    }

    singleDeleteTarget?.let { target ->
        AdaptiveDeleteBooksDialog(
            titles = listOf(target.title),
            syncActive = syncActive,
            onDismiss = { singleDeleteTarget = null },
            onConfirm = { deleteAllDevices ->
                val b = target
                singleDeleteTarget = null
                onBulkDelete?.invoke(listOf(b), deleteAllDevices)
            },
        )
    }
}

private fun formatShelfColumnValue(
    col: ShelfColumn,
    book: LibraryBook,
    summary: ShelfBookSummary?,
    secs: Int,
    seriesLabel: String?,
    styleInfo: BookStyleRatingInfo?,
    place: ImportedPlace?,
    trackerSettings: ReadingTrackerSettings,
    measuredCpmByLang: Map<String, Int?>,
): String? {
    val imp = book.imported
    val cpm = (trackerSettings.manualCpm(book.language).takeIf { it > 0 }
        ?: measuredCpmByLang[book.language.dictCode]
        ?: trackerSettings.fallbackSpeed(book.language)).coerceAtLeast(30)
    return when (col) {
        ShelfColumn.Title -> book.title
        ShelfColumn.Language -> book.language.label
        ShelfColumn.Format -> book.format
        ShelfColumn.Series -> seriesLabel?.takeIf(String::isNotBlank)
        ShelfColumn.Author -> imp?.author?.takeIf(String::isNotBlank)
        ShelfColumn.ReadStatus -> when {
            imp?.read == true -> "Read"
            book.isCompleted -> "Finished"
            book.progress > 0 -> "In progress"
            else -> "Unread"
        }
        ShelfColumn.Progress -> if (imp?.read == true) "100%" else "${book.progress}%"
        ShelfColumn.Coverage -> summary?.let { "${it.coveragePercent.roundToInt()}% known" }
        ShelfColumn.Difficulty -> effectiveDifficultyBand(summary?.coveragePercent, styleInfo?.styleOffset ?: 0.0)?.label
        ShelfColumn.WritingStyle -> styleInfo?.let { "%.1f/9".format(it.score) }
        ShelfColumn.Characters -> summary?.let { "${formatCompactCount(it.totalCharacters.toLong())} ${book.language.countUnitShort}" }
        ShelfColumn.Words -> summary?.let { "${formatCompactCount(it.totalWords.toLong())} words" }
        ShelfColumn.UniqueWords -> summary?.let { "${formatCount(it.uniqueWords.toInt())} unique" }
        ShelfColumn.UniqueChars -> summary?.takeIf { it.uniqueCharacters > 0u }?.let { "${formatCount(it.uniqueCharacters.toInt())} uniq chars" }
        ShelfColumn.Words98 -> summary?.takeIf { it.wordsFor98 > 0u }?.let { "${formatCount(it.wordsFor98.toInt())} w@98%" }
        ShelfColumn.KnownUnique -> summary?.takeIf { it.uniqueWords > 0u }?.let { "${(it.knownUniqueWords.toFloat() * 100f / it.uniqueWords.toFloat()).roundToInt()}% uniq" }
        ShelfColumn.UnknownWords -> summary?.let { "${formatCount(it.unknownUniqueWords.toInt())} unknown" }
        ShelfColumn.UnknownDensity -> summary?.takeIf { it.totalCharacters > 0u }?.let { "%.1f /1k".format(it.unknownUniqueWords.toDouble() * 1000.0 / it.totalCharacters.toDouble()) }
        ShelfColumn.KnownChars -> summary?.takeIf { it.uniqueCharacters > 0u }?.let { "${formatCount(it.uniqueCharacters.toInt())} chars" }
        ShelfColumn.EstTime -> summary?.takeIf { it.totalCharacters > 0u }?.let { estimateBookTimeLeftLabel(it.totalCharacters.toInt(), 0, cpm)?.removeSuffix(" left") }
        ShelfColumn.TimeLeft -> if (imp?.read == true) null else summary?.let { estimateBookTimeLeftLabel(it.totalCharacters.toInt(), book.progress, cpm) }
        ShelfColumn.TimeRead -> if (secs > 0) formatReadingDuration(secs) else null
        ShelfColumn.CharsRead -> if (book.progress > 0 && summary != null) "${formatCompactCount((summary.totalCharacters.toLong() * book.progress) / 100L)} read" else null
        ShelfColumn.TimeListened -> null
        ShelfColumn.Speed -> if (secs >= 60 && summary != null && book.progress > 0) "${((summary.totalCharacters.toDouble() * book.progress / 100.0) / (secs / 60.0)).roundToInt()} ${book.language.speedUnitShort}" else null
        ShelfColumn.Sessions -> if (secs > 0) "1+" else null
        ShelfColumn.DaysRead -> if (secs > 0) "1+" else null
        ShelfColumn.FirstRead, ShelfColumn.LastRead -> place?.openedAt?.takeIf { it > 0L }?.let(::formatRelativeReadAge)
        ShelfColumn.Finished, ShelfColumn.DateRead -> if (imp?.read == true) "Read" else null
        ShelfColumn.Analysed -> if (summary != null) "Analysed" else null
        ShelfColumn.Segmenter -> when (book.language) {
            BookLanguage.Korean -> "Kiwi"
            BookLanguage.Japanese -> "Sudachi"
            else -> if (book.language.isLatin) "Simple" else "LTP / Jieba"
        }
        ShelfColumn.Sections -> book.chapters.size.takeIf { it > 0 }?.let { "$it ch" }
    }
}

private var lastShelfFilterMatch: Pair<ShelfFilter, List<LibraryBook>>? = null

internal data class ShelfFilter(
    val books: List<LibraryBook>,
    val sort: ShelfSort,
    val sortAscending: Boolean = false,
    val query: String,
    val language: BookLanguage?,
    val statusFilter: ShelfStatusFilter = ShelfStatusFilter.All,
    val coverageFilter: ShelfCoverageFilter = ShelfCoverageFilter.All,
    val series: Map<String, String>,
    val summaries: Map<String, ShelfBookSummary>,
    val bookSeconds: Map<String, Int>,
    val customColumns: CustomColumnsState,
    val customSortColumnId: String? = null,
    val customFilterColumnId: String? = null,
    val customFilterValue: String = "",
    val difficultyFilter: BookDifficultyBand? = null,
    val bookStyleRatings: Map<String, BookStyleRatingInfo> = emptyMap(),
    val places: Map<String, ImportedPlace> = emptyMap(),
    val trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(),
    val measuredCpmByLang: Map<String, Int?> = emptyMap(),
) {
    fun apply(): List<LibraryBook> {
        val matchingIndices: Set<Int>? = if (query.isBlank()) {
            null
        } else {
            val entries = books.map { book ->
                buildList(4) {
                    add(book.title)
                    if (book.subtitle.isNotBlank()) add(book.subtitle)
                    series[book.id]?.takeIf(String::isNotBlank)?.let(::add)
                    addAll(customColumns.textValuesFor(book.id))
                }
            }
            io.github.caocaochan.hanstat.readerbridge.searchFilterIndices(query, entries)
                .mapTo(HashSet()) { it.toInt() }
        }
        val filtered = books.filterIndexed { idx, book ->
            val langOk = language == null || book.language == language
            val queryOk = matchingIndices == null || idx in matchingIndices
            // The same as the desktop's `ReadFilter`.
            val statusOk = when (statusFilter) {
                ShelfStatusFilter.All -> true
                ShelfStatusFilter.Unread -> !book.isCompleted && book.progress <= 0
                ShelfStatusFilter.Reading -> !book.isCompleted && book.progress > 0
                ShelfStatusFilter.Read -> book.isCompleted
            }
            val cov: Float? = summaries[book.id]?.coveragePercent
                ?: book.coverage.removeSuffix("%").toFloatOrNull()
            val covOk = when (coverageFilter) {
                ShelfCoverageFilter.All -> true
                ShelfCoverageFilter.High -> cov != null && cov >= 95f
                ShelfCoverageFilter.Mid -> cov != null && cov >= 90f
                ShelfCoverageFilter.Low -> cov != null && cov < 90f
            }
            val diffOk = difficultyFilter == null || effectiveDifficultyBand(
                cov,
                bookStyleRatings[book.id]?.styleOffset ?: 0.0,
            ) == difficultyFilter
            val filterCol = customFilterColumnId?.let { id -> customColumns.columns.firstOrNull { it.id == id } }
            val customOk = filterCol == null || customColumns.matchesTypedFilter(book.id, filterCol, customFilterValue)
            langOk && queryOk && statusOk && covOk && diffOk && customOk
        }
        val sortCol = customSortColumnId?.let { id -> customColumns.columns.firstOrNull { it.id == id } }
        if (sortCol != null) {
            return filtered.sortedWith { a, b ->
                val va = customColumns.valueFor(a.id, sortCol.id)
                val vb = customColumns.valueFor(b.id, sortCol.id)
                if (va.isBlank() && vb.isBlank()) {
                    a.title.lowercase().compareTo(b.title.lowercase())
                } else if (va.isBlank()) {
                    1
                } else if (vb.isBlank()) {
                    -1
                } else {
                    val cmp = customColumns.compareValues(sortCol, va, vb)
                    if (sortAscending) cmp else -cmp
                }
            }
        }
        fun <T : Comparable<T>> sortByKey(selector: (LibraryBook) -> T): List<LibraryBook> =
            if (sortAscending) filtered.sortedBy(selector) else filtered.sortedByDescending(selector)
        return when (sort) {
            ShelfSort.Recent -> if (sortAscending) filtered.reversed() else filtered
            ShelfSort.Title -> sortByKey { it.title.lowercase() }
            ShelfSort.Language -> sortByKey { it.language.label }
            ShelfSort.Coverage -> sortByKey { summaries[it.id]?.coveragePercent ?: it.coverageValue() }
            ShelfSort.Difficulty -> sortByKey {
                val cov = summaries[it.id]?.coveragePercent?.toDouble() ?: it.coverageValue().toDouble()
                val off = bookStyleRatings[it.id]?.styleOffset ?: 0.0
                (cov - off)
            }
            ShelfSort.WritingStyle -> sortByKey { bookStyleRatings[it.id]?.score ?: -1.0 }
            ShelfSort.Progress -> sortByKey { if (it.imported?.read == true) 100 else it.progress }
            ShelfSort.Characters -> sortByKey { summaries[it.id]?.totalCharacters?.toLong() ?: -1L }
            ShelfSort.Words -> sortByKey { summaries[it.id]?.totalWords?.toLong() ?: -1L }
            ShelfSort.UniqueWords -> sortByKey { summaries[it.id]?.uniqueWords?.toLong() ?: -1L }
            ShelfSort.UniqueChars -> sortByKey { summaries[it.id]?.uniqueCharacters?.toLong() ?: -1L }
            ShelfSort.Words98 -> sortByKey { summaries[it.id]?.wordsFor98?.toLong() ?: -1L }
            ShelfSort.KnownUnique -> sortByKey {
                val s = summaries[it.id]
                if (s != null && s.uniqueWords > 0u) s.knownUniqueWords.toFloat() / s.uniqueWords.toFloat() else -1f
            }
            ShelfSort.UnknownWords -> sortByKey { summaries[it.id]?.unknownUniqueWords?.toLong() ?: -1L }
            ShelfSort.UnknownDensity -> sortByKey {
                val s = summaries[it.id]
                if (s != null && s.totalCharacters > 0u) s.unknownUniqueWords.toDouble() * 1000.0 / s.totalCharacters.toDouble() else -1.0
            }
            ShelfSort.KnownChars -> sortByKey { summaries[it.id]?.uniqueCharacters?.toLong() ?: -1L }
            ShelfSort.EstTime -> sortByKey {
                val s = summaries[it.id] ?: return@sortByKey -1.0
                val cpm = (trackerSettings.manualCpm(it.language).takeIf { m -> m > 0 } ?: measuredCpmByLang[it.language.dictCode] ?: trackerSettings.fallbackSpeed(it.language)).coerceAtLeast(30)
                s.totalCharacters.toDouble() / cpm.toDouble()
            }
            ShelfSort.TimeLeft -> sortByKey {
                if (it.imported?.read == true) return@sortByKey 0.0
                val s = summaries[it.id] ?: return@sortByKey -1.0
                val cpm = (trackerSettings.manualCpm(it.language).takeIf { m -> m > 0 } ?: measuredCpmByLang[it.language.dictCode] ?: trackerSettings.fallbackSpeed(it.language)).coerceAtLeast(30)
                s.totalCharacters.toDouble() * (100 - it.progress.coerceIn(0, 100)) / 100.0 / cpm.toDouble()
            }
            ShelfSort.TimeRead -> sortByKey { bookSeconds[it.id] ?: 0 }
            ShelfSort.CharsRead -> sortByKey {
                val s = summaries[it.id]?.totalCharacters?.toLong() ?: 0L
                (s * it.progress.coerceIn(0, 100)) / 100L
            }
            ShelfSort.TimeListened -> sortByKey { 0 }
            ShelfSort.Speed -> sortByKey {
                val secs = bookSeconds[it.id] ?: 0
                val s = summaries[it.id]?.totalCharacters?.toDouble() ?: 0.0
                if (secs >= 60 && it.progress > 0) (s * it.progress / 100.0) / (secs / 60.0) else -1.0
            }
            ShelfSort.Sessions, ShelfSort.DaysRead -> sortByKey { bookSeconds[it.id] ?: 0 }
            ShelfSort.FirstRead, ShelfSort.LastRead -> sortByKey { places[it.id]?.openedAt ?: 0L }
            ShelfSort.Finished, ShelfSort.DateRead -> sortByKey { if (it.imported?.read == true) 1 else 0 }
            ShelfSort.ReadStatus -> sortByKey {
                when {
                    it.imported?.read == true -> 3
                    it.isCompleted -> 2
                    it.progress > 0 -> 1
                    else -> 0
                }
            }
            ShelfSort.Analysed -> sortByKey { if (summaries[it.id] != null) 1 else 0 }
            ShelfSort.Series -> sortByKey { series[it.id].orEmpty().lowercase() }
            ShelfSort.Author -> sortByKey { it.imported?.author.orEmpty().lowercase() }
            ShelfSort.Format -> sortByKey { it.format.lowercase() }
            ShelfSort.Segmenter -> sortByKey { it.language.label }
            ShelfSort.Sections -> sortByKey { it.chapters.size }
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
    onAnalysis: () -> Unit,
    onRead: () -> Unit,
    onOptions: () -> Unit,
    onPrepareChapter: (() -> Unit)? = null,
    onGoal: (() -> Unit)? = null,
    onVocabularyHistory: (() -> Unit)? = null,
    onBookWords: ((String) -> Unit)? = null,
    existingReadRecord: ReadBookRecord? = null,
    startedDay: Long? = null,
    onSetStarted: ((Long?) -> Unit)? = null,
    dayStartHour: Int = 4,
    loadBookReadingTotals: (suspend () -> BookReadingTotals)? = null,
    onPreviewMarkRead: (suspend (Int, Int) -> MarkReadPreview?)? = null,
    onPreviewMarkReadFull: (suspend (Int, Int) -> MarkReadFullPreview?)? = null,
    onMarkRead: ((Int, Int, Long?, Long?, Boolean) -> Unit)? = null,
    onUnmarkRead: (() -> Unit)? = null,
    onSetCustomValue: (String, String) -> Unit = { _, _ -> },
    onResetReadingData: (() -> Unit)? = null,
    onDelete: ((Boolean) -> Unit)? = null,
    syncActive: Boolean = false,
    sourceBadge: String? = null,
    lastingTalesSummary: String? = null,
    lastingTalesActive: Boolean = false,
    onLastingTales: (() -> Unit)? = null,
    trackerSettings: ReadingTrackerSettings = ReadingTrackerSettings(),
    mergedSessions: List<io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord> = emptyList(),
    onSelectSession: ((io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord) -> Unit)? = null,
    onRemoveSession: ((io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord) -> Unit)? = null,
) {
    val p = LocalYedu.current
    val editor = LocalEditBook.current
    val replaceFile = LocalReplaceFile.current
    val edit: (() -> Unit)? = if (editor == null || book.imported == null) null else ({ editor(book.imported) })
    var editingColumnId by rememberSaveable(book.id) { mutableStateOf<String?>(null) }
    var columnDraft by rememberSaveable(book.id) { mutableStateOf("") }
    var confirmingReset by rememberSaveable(book.id) { mutableStateOf(false) }
    var confirmingDelete by rememberSaveable(book.id) { mutableStateOf(false) }
    var markReadOpen by rememberSaveable(book.id) { mutableStateOf(false) }
    var readMinCount by rememberSaveable(book.id) { mutableIntStateOf(existingReadRecord?.minCount ?: defaultReadMinCount) }
    var readPercent by rememberSaveable(book.id) { mutableIntStateOf(existingReadRecord?.percent ?: defaultReadPercent) }
    var readNoWords by rememberSaveable(book.id) { mutableStateOf(existingReadRecord?.noWords ?: false) }
    var readStarted by rememberSaveable(book.id) { mutableStateOf<Long?>(existingReadRecord?.started) }
    var readFinished by rememberSaveable(book.id) { mutableStateOf<Long?>(existingReadRecord?.finished) }
    var startedTouched by rememberSaveable(book.id) { mutableStateOf(false) }
    val today = localReadingDayEpoch(dayStartHour)
    val readerBookTotals by produceState<BookReadingTotals?>(null, book.id, markReadOpen) {
        value = if (markReadOpen && loadBookReadingTotals != null) loadBookReadingTotals() else null
    }
    LaunchedEffect(markReadOpen, readerBookTotals) {
        if (markReadOpen && existingReadRecord == null && readerBookTotals != null) {
            if (!startedTouched && readStarted == null) {
                readStarted = readerBookTotals?.firstDayEpoch
                startedTouched = true
            }
        }
    }
    fun openMarkReadDialog() {
        readMinCount = existingReadRecord?.minCount ?: defaultReadMinCount
        readPercent = existingReadRecord?.percent ?: defaultReadPercent
        readNoWords = existingReadRecord?.noWords ?: false
        readStarted = if (existingReadRecord != null) existingReadRecord.started else startedDay
        readFinished = existingReadRecord?.finished ?: existingReadRecord?.markedAt?.takeIf { it > 0 }
            ?.let { localReadingDayEpoch(dayStartHour, it) } ?: today
        startedTouched = false
        markReadOpen = true
    }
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

    PagedLazyColumn(
        modifier = Modifier,
        contentPadding = PaddingValues(if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp),
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 8.dp else 16.dp),
    ) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
                EditableCover("Edit book", edit) { Cover(book, Modifier.width(100.dp)) }
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        book.title,
                        if (edit == null) Modifier else Modifier.clickable(onClickLabel = "Edit book", role = Role.Button, onClick = edit),
                        style = MaterialTheme.typography.displaySmall,
                        fontFamily = if (book.language != BookLanguage.Korean && hasEastAsian(book.title)) LocalChineseUiFont.current ?: FontFamily.Serif else FontFamily.Serif,
                    )
                    if (book.subtitle.isNotBlank()) Text(book.subtitle, color = p.muted)
                    val meta = buildList {
                        add(book.language.label)
                        add(book.format)
                        if (!sourceBadge.isNullOrBlank()) add(sourceBadge)
                        if (!isMarkedRead) {
                            startedDay?.let {
                                add("Started ${DateTimeFormatter.ofPattern("d MMM yyyy").format(LocalDate.ofEpochDay(it))}")
                            }
                        }
                    }.joinToString(" · ")
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                        itemVerticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(meta, color = p.accentText)
                        if (isMarkedRead) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(3.dp),
                            ) {
                                Text("·", color = p.accentText)
                                Symbol(Glyph.Confirm, p.tealText, 14)
                                Text("Read", color = p.tealText)
                            }
                        }
                    }
                }
            }
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onRead, Modifier.fillMaxWidth(), shape = RoundedCornerShape(12.dp)) {
                    Symbol(Glyph.Play, p.onAccent, 15, filled = true)
                    Spacer(Modifier.width(7.dp))
                    Text("Continue reading")
                }
                if (book.imported != null && onMarkRead != null && onUnmarkRead != null) {
                    if (isMarkedRead) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(
                                onClick = ::openMarkReadDialog,
                                modifier = Modifier.weight(1f),
                                shape = RoundedCornerShape(12.dp),
                            ) { Text("Edit dates and words") }
                            OutlinedButton(
                                onClick = onUnmarkRead,
                                modifier = Modifier.weight(1f),
                                shape = RoundedCornerShape(12.dp),
                            ) { Text("Unmark read") }
                        }
                    } else {
                        OutlinedButton(
                            onClick = ::openMarkReadDialog,
                            modifier = Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(12.dp),
                        ) { Text("Mark as read or started…") }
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
                    Metric(formatCompactCount(summary.totalCharacters.toLong()), book.language.countUnitPlural.replaceFirstChar { it.uppercase() }, Modifier.weight(1f))
                    Metric(formatCount(summary.unknownUniqueWords.toInt()), "Unknown words", Modifier.weight(1f))
                    if (readSeconds > 0) {
                        Metric(formatReadingDuration(readSeconds), "Time read", Modifier.weight(1f))
                    }
                }
            }
        }
        if (onPrepareChapter != null) {
            item {
                ActionRow("Prepare chapter", "Make flashcards for unknown words in a chapter", Glyph.AddCard, onClick = onPrepareChapter)
            }
        }
        item {
            // The way into words, names, chapters and notes: a full row, not a small link.
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.mantle)) {
                val detail = listOfNotNull(
                    chapterCount?.let { if (it == 1) "1 chapter" else "$it chapters" },
                    summary?.let {
                        val words = "${formatCount(it.uniqueWords.toInt())} unique words"
                        if (book.language.isLatin) words
                        else "${formatCount(it.uniqueCharacters.toInt())} unique ${book.language.countUnitShort} · $words"
                    },
                    book.duration.takeIf(String::isNotBlank),
                ).joinToString(" · ")
                ActionRow("Book analysis", detail, Glyph.BookAnalysis, onClick = onAnalysis)
            }
        }
        if (onVocabularyHistory != null) item { ActionRow("Vocabulary history", "View language progress", Glyph.WordHistory, onClick = onVocabularyHistory) }
        if (onBookWords != null) {
            item { ActionRow("Prepare to read", "Plan the words this book needs", Glyph.ReadingPath, onClick = { onBookWords("Prepare") }) }
            item { ActionRow("Words from this book", "What reading it taught", Glyph.Learned, onClick = { onBookWords("Transfer") }) }
            item { ActionRow("Compare rereads", "Pace, lookups and words known each time", Glyph.Reread, onClick = { onBookWords("Rereads") }) }
        }
        if (onGoal != null) item { ActionRow("Set a reading goal", "Track this book in Progress", Glyph.Goal, onClick = onGoal) }
        if (mergedSessions.isNotEmpty() && onSelectSession != null) {
            item {
                BookReadingSessionsCard(
                    sessions = mergedSessions,
                    language = book.language,
                    bookTotalChars = summary?.totalCharacters?.toInt() ?: 0,
                    trackerSettings = trackerSettings,
                    onSelectSession = onSelectSession,
                    onRemoveSession = onRemoveSession,
                )
            }
        }
        if (book.imported != null && onLastingTales != null) {
            item {
                val ltTint = if (lastingTalesActive) p.mauve else p.muted
                val ltDetail = lastingTalesSummary ?: "Link book, edit chapter counts, or post progress"
                Row(
                    Modifier
                        .fillMaxWidth()
                        .pageGroup()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.mantle)
                        .border(
                            1.dp,
                            if (lastingTalesActive) p.mauve.copy(alpha = 0.40f) else p.border.soft(0.5f),
                            RoundedCornerShape(12.dp),
                        )
                        .clickable(onClick = onLastingTales)
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    LastingTalesIcon(20.dp, ltTint)
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("LastingTales", style = MaterialTheme.typography.titleSmall, color = p.text)
                        Text(ltDetail, style = MaterialTheme.typography.bodySmall, color = if (lastingTalesActive) p.mauve else p.muted)
                    }
                    Symbol(Glyph.Next, p.muted, 18)
                }
            }
        }
        if (edit != null) item {
            val volume = book.imported?.seriesIndexTenths
            val seriesLabel = when {
                series.isEmpty() -> "Add to a series"
                volume != null -> "$series · Vol. ${formatSeriesIndexTenths(volume)}"
                else -> series
            }
            ActionRow("Series", seriesLabel, Glyph.Series, onClick = edit)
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
                        val selectedNum = current.toIntOrNull()?.coerceIn(1, 5)
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Symbol(Glyph.Rating, p.accent, 16)
                            Text(col.name, style = MaterialTheme.typography.titleSmall)
                        }
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                            FilterChip(
                                selected = selectedNum == null,
                                onClick = { onSetCustomValue(col.id, "") },
                                label = { Text("None") },
                            )
                            (1..5).forEach { stars ->
                                val sel = selectedNum == stars
                                FilterChip(
                                    selected = sel,
                                    onClick = { onSetCustomValue(col.id, stars.toString()) },
                                    label = {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(2.dp),
                                        ) {
                                            Text(stars.toString())
                                            Symbol(Glyph.Rating, if (sel) p.accentText else p.muted, 13, filled = true)
                                        }
                                    },
                                )
                            }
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
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    Button(onClick = {
                                        onSetCustomValue(col.id, columnDraft.trim())
                                        editingColumnId = null
                                    }) { Text("Save") }
                                    if (col.type == CustomColumnType.Date) {
                                        OutlinedButton(onClick = {
                                            columnDraft = LocalDate.now().toString()
                                        }) { Text("Today") }
                                    }
                                    if (current.isNotBlank()) {
                                        TextButton(onClick = {
                                            onSetCustomValue(col.id, "")
                                            editingColumnId = null
                                        }) { Text("Clear", color = p.red) }
                                    }
                                    TextButton(onClick = { editingColumnId = null }) { Text("Cancel") }
                                }
                            }
                        } else {
                            val fieldGlyph = when (col.type) {
                                CustomColumnType.Date -> Glyph.Calendar
                                CustomColumnType.Number -> Glyph.Columns
                                else -> Glyph.Edit
                            }
                            ActionRow(col.name, current.ifBlank { "Set ${col.type.label.lowercase()}" }, fieldGlyph) {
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
            replaceFile?.let { replace ->
                item { ActionRow("Replace file…", "Another file of this book. Your history stays.", Glyph.Refresh) { replace(imported) } }
            }
            if (onResetReadingData != null || onDelete != null) {
                item {
                    HorizontalDivider(color = p.border.soft(0.5f))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (onResetReadingData != null) {
                            TextButton(onClick = { confirmingReset = true }) {
                                Text("Reset reading data", color = p.muted)
                            }
                        }
                        if (onDelete != null) {
                            TextButton(onClick = { confirmingDelete = true }) {
                                Text("Remove from library", color = p.red)
                            }
                        }
                    }
                }
            }
        }
    }

    if (confirmingReset && onResetReadingData != null) {
        AlertDialog(
            onDismissRequest = { confirmingReset = false },
            title = { Text("Reset reading data?") },
            text = {
                Text(
                    buildString {
                        append("Clears saved reading position, reading time and amount read for “${book.title}”. The book file stays in your library.")
                        if (syncActive) append(" This will also reset it on synced devices.")
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = { confirmingReset = false; onResetReadingData() }) {
                    Text("Reset", color = p.red)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmingReset = false }) { Text("Cancel") }
            },
        )
    }

    if (markReadOpen && (onPreviewMarkReadFull != null || onPreviewMarkRead != null) && onMarkRead != null) {
        val fullPreview by produceState<MarkReadFullPreview?>(null, book.id, readMinCount, readPercent, readNoWords) {
            if (readNoWords) {
                value = null
            } else {
                value = onPreviewMarkReadFull?.invoke(readPercent, readMinCount)
                    ?: onPreviewMarkRead?.invoke(readPercent, readMinCount)?.let { MarkReadFullPreview(it) }
            }
        }
        val datesValid = validReadingDates(readStarted, readFinished, today)
        val datesOnly = existingReadRecord != null && existingReadRecord.percent == readPercent &&
            existingReadRecord.minCount == readMinCount && existingReadRecord.noWords == readNoWords
        AlertDialog(
            onDismissRequest = { markReadOpen = false },
            title = { Text(if (isMarkedRead) "Edit dates and words" else "Mark “${book.title}” as read") },
            text = {
                PagedColumn(
                    modifier = Modifier,
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    ReadingDateFields(readStarted, readFinished, today,
                        onStart = { startedTouched = true; readStarted = it },
                        onEnd = { readFinished = it })
                    if (!isMarkedRead && onSetStarted != null) {
                        SaveStartOnly(readStarted, today, startedDay != null) {
                            markReadOpen = false
                            onSetStarted(it)
                        }
                    }
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .toggleable(readNoWords, role = Role.Checkbox) { readNoWords = it }
                            .padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Checkbox(checked = readNoWords, onCheckedChange = null)
                        Column(Modifier.weight(1f)) {
                            Text("Don't add words to my vocabulary", style = MaterialTheme.typography.titleSmall)
                            Text("Just mark this book finished without learning words", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    if (!readNoWords) {
                        NumericSliderHeader(
                            label = "Met at least",
                            displayValue = "${readMinCount}×",
                            initialInput = readMinCount.toString(),
                            rangeHint = "1–50×",
                            min = 1f,
                            max = 50f,
                            step = 1f,
                            allowDecimal = false,
                            small = true,
                            onCommit = { v -> readMinCount = v.roundToInt().coerceIn(1, 50) },
                        )
                        YeduSlider(
                            state = rememberSyncedSliderState(readMinCount.toFloat(), 1f..50f),
                            onValueChange = { readMinCount = it.roundToInt().coerceIn(1, 50) },
                        )
                        NumericSliderHeader(
                            label = "Share retained",
                            displayValue = "$readPercent%",
                            initialInput = readPercent.toString(),
                            rangeHint = "10–100%",
                            min = 10f,
                            max = 100f,
                            step = 1f,
                            allowDecimal = false,
                            small = true,
                            onCommit = { v -> readPercent = v.roundToInt().coerceIn(10, 100) },
                        )
                        YeduSlider(
                            state = rememberSyncedSliderState(readPercent.toFloat(), 10f..100f),
                            onValueChange = { readPercent = it.roundToInt().coerceIn(10, 100) },
                        )
                        val fp = fullPreview
                        if (fp == null) {
                            Text("Calculating words learned…", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        } else {
                            val base = fp.base
                            Text(
                                "${formatCount(base.newlyLearnedCount.toInt())} new word${if (base.newlyLearnedCount == 1u) "" else "s"} will be learned (${formatCount(base.selectedWords.size)} of ${formatCount(base.totalEligible.toInt())} frequent words selected).",
                                color = p.tealText,
                                style = MaterialTheme.typography.bodyMedium,
                            )
                            if (fp.acrossNewWords.isNotEmpty()) {
                                Text(
                                    "+${formatCount(fp.acrossNewWords.size)} across-books word${if (fp.acrossNewWords.size == 1) "" else "s"}: ${fp.acrossNewWords.take(8).joinToString(" · ")}",
                                    color = p.accentText,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                            if (fp.newlyLearnedWords.isNotEmpty()) {
                                val sample = fp.newlyLearnedWords.take(12).joinToString(" · ")
                                val more = if (fp.newlyLearnedWords.size > 12) " …" else ""
                                Text(
                                    "New words: $sample$more",
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    }
                }
            },
            confirmButton = {
                Button(
                    enabled = datesValid && (datesOnly || readNoWords || fullPreview != null),
                    onClick = {
                        markReadOpen = false
                        onMarkRead(readPercent, readMinCount, readStarted, readFinished, readNoWords)
                    },
                ) { Text(if (isMarkedRead) "Save" else "Mark read") }
            },
            dismissButton = {
                TextButton(onClick = { markReadOpen = false }) { Text("Cancel") }
            },
        )
    }

    if (confirmingDelete && onDelete != null) {
        AdaptiveDeleteBooksDialog(
            titles = listOf(book.title),
            syncActive = syncActive,
            onDismiss = { confirmingDelete = false },
            onConfirm = { deleteAllDevices ->
                confirmingDelete = false
                onDelete(deleteAllDevices)
            },
        )
    }
}

internal fun validReadingDates(start: Long?, end: Long?, today: Long): Boolean =
    end != null && end <= today && (start == null || start <= end)

@Composable
private fun ReadingDateFields(start: Long?, end: Long?, today: Long, onStart: (Long?) -> Unit, onEnd: (Long?) -> Unit) {
    Text("Reading dates", style = MaterialTheme.typography.labelMedium)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        DayButton("Started", start, today, Modifier.weight(1f), onStart)
        DayButton("Finished", end, today, Modifier.weight(1f), onEnd)
    }
    if (validReadingDates(start, end, today)) {
        Text("Untracked reading is spread across these dates. Leave Started blank to count it on the finish date.",
            style = MaterialTheme.typography.bodySmall, color = LocalYedu.current.muted)
    } else {
        Text("Choose a finish date on or after the start and no later than the current reading day.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
}

@Composable
internal fun QuickReadDialog(
    title: String,
    today: Long,
    loadStart: suspend () -> Long?,
    hadStart: Boolean,
    onStartOnly: (Long?) -> Unit,
    onMark: (Long?, Long?) -> Unit,
    dismiss: () -> Unit,
) {
    var start by rememberSaveable { mutableStateOf<Long?>(null) }
    var touched by rememberSaveable { mutableStateOf(false) }
    var end by rememberSaveable { mutableStateOf<Long?>(today) }
    LaunchedEffect(Unit) {
        val first = loadStart()
        if (!touched) start = first
    }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text("Mark as read") },
        text = {
            PagedColumn(
                modifier = Modifier,
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(title)
                ReadingDateFields(start, end, today, { touched = true; start = it }, { end = it })
                SaveStartOnly(start, today, hadStart) {
                    onStartOnly(it)
                    dismiss()
                }
            }
        },
        confirmButton = {
            Button(enabled = validReadingDates(start, end, today), onClick = {
                onMark(start, end)
                dismiss()
            }) { Text("Mark read") }
        },
        dismissButton = { TextButton(onClick = dismiss) { Text("Cancel") } },
    )
}

/** A day chooser button: "Started: 3 Dec 2026" or "Started: set", with clear in the picker. */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun DayButton(label: String, day: Long?, today: Long, modifier: Modifier, onDay: (Long?) -> Unit) {
    val p = LocalYedu.current
    var open by remember { mutableStateOf(false) }
    val fmt = remember { java.time.format.DateTimeFormatter.ofPattern("d MMM yyyy") }
    androidx.compose.material3.OutlinedButton(
        onClick = { open = true },
        modifier = modifier,
        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(label, style = MaterialTheme.typography.labelSmall, color = p.muted, maxLines = 1)
            Text(
                day?.let { fmt.format(java.time.LocalDate.ofEpochDay(it)) } ?: "—",
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
    if (open) {
        val state = androidx.compose.material3.rememberDatePickerState(
            initialSelectedDateMillis = (day ?: today) * 86_400_000L,
            selectableDates = object : androidx.compose.material3.SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis / 86_400_000L <= today
            },
        )
        androidx.compose.material3.DatePickerDialog(
            onDismissRequest = { open = false },
            modifier = Modifier.inkEdge(androidx.compose.material3.DatePickerDefaults.shape),
            confirmButton = {
                NoDim()
                TextButton(onClick = { open = false; onDay(state.selectedDateMillis?.let { it / 86_400_000L }) }) { Text("OK") }
            },
            dismissButton = {
                TextButton(onClick = { open = false; onDay(null) }) { Text("Clear") }
            },
        ) { androidx.compose.material3.DatePicker(state) }
    }
}
