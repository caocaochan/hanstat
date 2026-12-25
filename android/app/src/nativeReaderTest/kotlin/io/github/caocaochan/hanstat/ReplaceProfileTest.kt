package io.github.caocaochan.hanstat

import android.app.Application
import android.content.Context
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Replaces the whole profile, so it runs only in the throwaway build whose id ends in `.scratch`. */
class ReplaceProfileTest {
    private val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as Application

    private fun prefs(name: String) = app.getSharedPreferences(name, Context.MODE_PRIVATE)

    private fun seed(book: String, word: String, minutes: Int) {
        val day = 20_000L
        ReadingStatsStore(app).run {
            mergeSessions((0L..2L).map {
                ReadingSessionRecord(
                    id = "$book-$it", bookId = book, bookTitle = word, korean = false, dayEpoch = day + it,
                    startedMs = (day + it) * 86_400_000 + 43_200_000, endedMs = (day + it) * 86_400_000 + 44_400_000,
                    seconds = 1200, chars = 3000, pageTurns = 3, listenSeconds = 60, listenChars = 90,
                )
            })
            recordLookup(word, word, book, "zh", (day + 1) * 86_400)
            close()
        }
        val tracker = ReadingTrackerSettingsStore(app)
        tracker.save(tracker.load().copy(
            dailyGoalMinutes = minutes, goalListening = minutes == 20,
            goalHistory = listOf(GoalHistoryEntry(day - 10, 10, 0), GoalHistoryEntry(day + 1, minutes, 0)),
        ))
        check(prefs("book_finished_dates").edit().clear().putLong(book, (day + 2) * 86_400).putLong("${book}_at", 5L).commit())
        BookStarts(app).run {
            clear()
            set(book, day)
        }
        SavedWordsStore(app).run {
            mergeSyncJson(JSONObject("""{"items":[{"word":"$word","book_id":"$book","fields_json":"{}","updated_at":1728043200000}]}"""))
            close()
        }
    }

    private fun state() = ReadingStatsStore(app).run {
        val seen = listOf(
            "goals" to ReadingTrackerSettingsStore(app).load().let { it.goalHistory to (it.dailyGoalMinutes to it.goalListening) },
            "lookups" to allLookups().map { it.word to it.count },
            "removed" to lookupRemovedMap(),
            "seconds" to allBookSeconds(),
            "finished" to prefs("book_finished_dates").all.toSortedMap(),
            "started" to BookStarts(app).days,
            "saved" to SavedWordsStore(app).list().map { it.word },
        )
        close()
        seen
    }

    @Test fun replacingLeavesNothingOfTheOldProfile() {
        assumeTrue(app.packageName.endsWith(".scratch"))
        val (a, b) = "a".repeat(64) to "b".repeat(64)
        val made = File(app.cacheDir, "replace-test").apply { deleteRecursively(); check(mkdir()) }
        val run = InstrumentationRegistry.getInstrumentation()
        fun model(): OfflineLibraryModel {
            var out: OfflineLibraryModel? = null
            run.runOnMainSync { out = OfflineLibraryModel(app) }
            return out!!
        }
        fun clear() {
            ReadingStatsStore(app).run { resetForReplace(); close() }
            SavedWordsStore(app).run { clearAll(); close() }
        }
        clear()
        seed(a, "灯塔", 20)
        val before = state()
        runBlocking {
            val first = model()
            withContext(Dispatchers.IO) { first.history.reconcile() }
            File(made, "profile.json").writeText(
                io.github.caocaochan.hanstat.readerbridge.backupProfileJson(first.backupProfileJson()),
            )
            withContext(Dispatchers.IO) { first.history.writeBackup(File(made, ProgressBackup)) }
        }
        clear()
        seed(b, "帆船", 45)
        runBlocking {
            val second = model()
            val manifest = JSONObject().put("files", JSONArray().put(JSONObject().put("path", "profile.json").put("scope", "profile")))
            repeat(2) {
                val rollback = second.replaceBackupProfile(made, manifest)
                assertTrue(File(app.filesDir, rollback).length() > 0)
                before.zip(state()).forEach { (want, got) -> assertEquals(want, got) }
            }
        }
        made.deleteRecursively()
    }
}
