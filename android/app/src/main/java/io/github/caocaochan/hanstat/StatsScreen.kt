package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

/** The Stats tab's pages (desktop Library Stats: Reading activity, Collection). */
internal enum class StatsPage(val label: String) { Activity("Reading activity"), Collection("Collection") }

/** Reading activity and the shelf's collection and vocabulary statistics, one tab of the app. */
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
) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxSize()) {
        SecondaryTabRow(
            selectedTabIndex = page.ordinal,
            containerColor = p.base,
            contentColor = p.accentText,
            divider = { HorizontalDivider(color = p.border.copy(alpha = 0.6f)) },
        ) {
            StatsPage.entries.forEach { option ->
                Tab(
                    selected = page == option,
                    onClick = { onPage(option) },
                    text = { FitText(option.label, MaterialTheme.typography.titleSmall) },
                    selectedContentColor = p.accentText,
                    unselectedContentColor = p.muted,
                )
            }
        }
        when (page) {
            StatsPage.Activity -> ActivityPreview(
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
                dayStartHour = offlineLibrary.trackerSettings.dayStartHour,
                readBooks = offlineLibrary.readBooksWithLengths(),
                charGoal = offlineLibrary.trackerSettings.dailyGoalChars,
                goalListening = offlineLibrary.trackerSettings.goalListening,
                speedAudio = offlineLibrary.trackerSettings.speedAudio,
                goalForDay = offlineLibrary.trackerSettings::goalForDay,
                libraryBookIds = books.mapTo(HashSet()) { it.id },
                syncActive = offlineLibrary.isSyncActive,
                onDeleteBookStats = offlineLibrary::deleteBookReadingStats,
            )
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
