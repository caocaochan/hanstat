package io.github.caocaochan.hanstat

import android.database.sqlite.SQLiteDatabase
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The safety copy that is made before the reading stats are reset. */
class StatsCopyTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun hasWhatWasReadLast() {
        val name = "stats-copy-" + UUID.randomUUID()
        val dir = File(context.cacheDir, name)
        val copy = File(dir, "backups/copy.db")
        try {
            ReadingStatsStore(context, name).use { stats ->
                repeat(3) { stats.upsertSession(ReadingSessionRecord("$it", "book", "Book", false, 20_000L, 1_000L * it, 1_000L * it + 60_000, 60, 300, 2)) }
                assertTrue("Nothing waits in the log", File(context.getDatabasePath(name).path + "-wal").length() > 0)
                stats.copyTo(copy)
                stats.resetAllStats()
                assertEquals(0L, stats.allTimeTotals().seconds.toLong())
            }
            SQLiteDatabase.openDatabase(copy.path, null, SQLiteDatabase.OPEN_READWRITE).use { db ->
                db.rawQuery("SELECT COUNT(*), SUM(seconds) FROM sessions", null).use {
                    assertTrue(it.moveToFirst())
                    assertEquals(3 to 180, it.getInt(0) to it.getInt(1))
                }
            }
        } finally {
            context.deleteDatabase(name)
            dir.deleteRecursively()
        }
    }
}
