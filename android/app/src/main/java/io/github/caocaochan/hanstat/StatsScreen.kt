package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

/** Keep existing page names stable for saveable state and links from Home. */
internal enum class StatsPage(val label: String) { Overview("Overview"), Activity("Reading activity"), Collection("My Library") }

/** Progress, and the two older pages with charts of their own behind it. */
@Composable
internal fun StatsScreen(
    page: StatsPage,
    onPage: (StatsPage) -> Unit,
    selectedLang: BookLanguage,
    books: List<LibraryBook>,
    offlineLibrary: OfflineLibraryModel,
    readingGoal: Int,
    onOpenBook: (LibraryBook) -> Unit,
    onOpenReader: (LibraryBook) -> Unit = onOpenBook,
    active: Set<String> = emptySet(),
    spoke: (BookLanguage) -> Unit = {},
    go: (String, org.json.JSONObject) -> Unit = { _, _ -> },
    passage: suspend (org.json.JSONObject) -> Unit = {},
    handleBack: Boolean = true,
) {
    androidx.activity.compose.BackHandler(handleBack && page != StatsPage.Overview) { onPage(StatsPage.Overview) }
    Column(Modifier.fillMaxSize()) {
        when (page) {
            StatsPage.Overview -> ProgressHome(offlineLibrary, selectedLang, active, spoke, go, passage)
            StatsPage.Activity -> {
                val memoReadBooks = androidx.compose.runtime.remember(offlineLibrary.vocabVersion, offlineLibrary.shelfSummaries) {
                    offlineLibrary.readBooksWithLengths()
                }
                val memoStartedBooks = androidx.compose.runtime.remember(books, selectedLang, offlineLibrary.bookStarts) {
                    books.filter { it.language.dictCode == selectedLang.dictCode }
                        .mapNotNull { b -> offlineLibrary.bookStarts.days[b.id]?.let { StartedBook(b.id, b.title, it) } }
                }
                val memoLibraryIds = androidx.compose.runtime.remember(books) {
                    books.mapTo(HashSet()) { it.id }
                }
                ActivityPreview(
                readingGoal,
                offlineLibrary.statsVersion,
                offlineLibrary::loadDailyTotalsForLang,
                language = selectedLang,
                onOpenBookById = { id ->
                    books.firstOrNull { it.id == id }?.let { onOpenBook(it); true } ?: false
                },
                onOpenBookInReaderById = { id ->
                    books.firstOrNull { it.id == id }?.let { onOpenReader(it); true } ?: false
                },
                onWholeDay = { offlineLibrary.vocabularyHistory = selectedLang to progressDay(it) },
                dayStartHour = offlineLibrary.trackerSettings.dayStartHour,
                weekStartDay = offlineLibrary.trackerSettings.weekStartDay,
                readBooks = memoReadBooks,
                startedBooks = memoStartedBooks,
                charGoal = offlineLibrary.trackerSettings.dailyGoalChars,
                goalListening = offlineLibrary.trackerSettings.goalListening,
                speedAudio = offlineLibrary.trackerSettings.speedAudio,
                goalForDay = offlineLibrary.trackerSettings::goalForDay,
                libraryBookIds = memoLibraryIds,
                syncActive = offlineLibrary.isSyncActive,
                onDeleteBookStats = offlineLibrary::deleteBookReadingStats,
                )
            }
            StatsPage.Collection -> CollectionPreview(
                books = books,
                offlineLibrary = offlineLibrary,
                onOpenBook = onOpenBook,
                onActivity = null,
                selectedLang = selectedLang,
            )
        }
    }
}
