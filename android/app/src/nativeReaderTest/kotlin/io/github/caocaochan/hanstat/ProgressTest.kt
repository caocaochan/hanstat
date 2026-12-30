package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.progressOverview
import io.github.caocaochan.hanstat.readerbridge.progressRange
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

/** The store groups by book and recorded study day. Only durations need conversion. */
private fun progressInput(
    language: String, today: Int, now: Long, listening: Boolean, known: Long?,
    finished: List<String>, days: Collection<DailyReading>,
): String {
    val rows = JSONArray()
    days.forEach { day ->
        day.books.forEach { b ->
            rows.put(JSONObject().put("day", day.dayEpoch).put("book", b.bookId).put("title", b.bookTitle)
                .put("read_ms", b.seconds * 1000L).put("listen_ms", b.listenSeconds * 1000L))
        }
    }
    return JSONObject().put("today", today).put("language", language).put("as_of_ms", now)
        .put("listening", listening).put("known", known).put("finished", JSONArray(finished))
        .put("readings", rows).toString()
}

class ProgressTest {
    @Test fun oldTrackerResumesAfterAnInterruptedImportWithoutTouchingGoals() {
        val context = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
        val name = "pr-fixture-${java.util.UUID.randomUUID()}"
        val root = java.io.File(context.cacheDir, name).also { check(it.mkdir()) }
        val isolated = object : android.content.ContextWrapper(context) {
            override fun getSharedPreferences(key: String?, mode: Int) = context.getSharedPreferences(name, mode)
        }
        try {
            val prefs = isolated.getSharedPreferences("reader", 0)
            val goals = """[{"fromDay":1,"minutes":10},{"fromDay":2,"minutes":0,"chars":1000}]"""
            check(prefs.edit().putString("tracker_goal_history", goals).commit())
            val before = ReadingTrackerSettingsStore(isolated).load().goalHistory
            assertEquals(2, before.size)
            // v6 predates progress fractions. Include a listen-only session with zero read seconds.
            context.openOrCreateDatabase(name, 0, null).use { db ->
                db.execSQL("""CREATE TABLE sessions(id TEXT PRIMARY KEY, book_id TEXT, book_title TEXT,
                    korean INTEGER, day_epoch INTEGER, started_ms INTEGER, ended_ms INTEGER, seconds INTEGER,
                    chars INTEGER, page_turns INTEGER, listen_secs INTEGER, listen_chars INTEGER,
                    audio_secs REAL, audio_chars INTEGER, lang TEXT)""")
                db.execSQL("INSERT INTO sessions VALUES('s1','a','山',0,1,1000,61000,60,30,1,0,0,0,0,'zh')")
                db.execSQL("INSERT INTO sessions VALUES('s2','b','海',0,2,90000,120000,0,0,0,30,20,24.5,20,'zh')")
                db.execSQL("""CREATE TABLE lookups(key TEXT PRIMARY KEY NOT NULL, word TEXT NOT NULL, book TEXT NOT NULL, korean INTEGER NOT NULL,
                    count INTEGER NOT NULL, first_s INTEGER NOT NULL, last_s INTEGER NOT NULL, lang TEXT NOT NULL DEFAULT '')""")
                db.version = 6
            }
            val records = ReadingStatsStore(context, name).use { native ->
                val rows = native.allSessions()
                ProgressHistory(context, native, root).use { history ->
                    history.snapshot("a", native.bookSessions("a"))
                    assertEquals(1, history.status("zh").getInt("sessions"))
                    val invalid = rows.first().copy(seconds = -1)
                    check(runCatching { history.snapshot("a", listOf(invalid)) }.isFailure)
                }
                rows
            }
            // Drop every object at the book boundary, as after process death. The native store is authoritative.
            repeat(2) {
                ReadingStatsStore(context, name).use { native ->
                    ProgressHistory(context, native, root).use { history ->
                        history.reconcile()
                        history.drain()
                        assertEquals(null, history.problem)
                        val result = history.status("zh")
                        assertEquals(2, result.getInt("sessions"))
                        assertEquals(60000L, result.getLong("ms"))
                        assertEquals(30000L, result.getLong("listening"))
                        assertEquals(records, native.allSessions())
                        assertEquals(goals, prefs.getString("tracker_goal_history", null))
                        assertEquals(before, ReadingTrackerSettingsStore(isolated).load().goalHistory)
                    }
                }
            }
        } finally {
            context.deleteDatabase(name)
            context.deleteSharedPreferences(name)
            root.deleteRecursively()
        }
    }

    @Test fun restartAndReplayProgressWithTwoIndependentStores() {
        val ctx = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
        val name = "pr-replay-${java.util.UUID.randomUUID()}"
        val root = java.io.File(ctx.cacheDir, name).also { check(it.mkdir()) }
        val dirs = listOf("desktop", "phone").map { java.io.File(root, it).also { d -> check(d.mkdir()) } }
        try {
            ReadingStatsStore(ctx, name).use { stats ->
                stats.upsertSession(ReadingSessionRecord("one","a","山",false,1,1000,61000,60,30,1))
                ProgressHistory(ctx, stats, dirs.first()).use { owner ->
                    owner.reconcileNow()
                    val scan = JSONObject("""{"op":"scan","lang":"zh","source":"manual","clock":{"at":10000},"groups":[]}""")
                    owner.request(scan)
                    repeat(2) { owner.event("lookup","zh","山","a","one",JSONObject().put("occurrence","o$it")) }
                    owner.event("save","zh","山","a")
                    owner.drain()
                    scan.put("groups", org.json.JSONArray("""[{"status":"Listed","words":["山"]}]"""))
                    owner.request(scan)
                    owner.request(scan)
                }
                repeat(2) {
                    ProgressHistory(ctx, stats, dirs.first()).use { desktop ->
                        ProgressHistory(ctx, stats, dirs.last()).use { phone ->
                            phone.reconcileNow()
                            for ((from,to) in listOf(desktop to phone, phone to desktop)) {
                                val page = from.page(4, 0)
                                repeat(2) { assertEquals(page.getString("checksum"),to.receive(4, page).getString("ack")) }
                                val cloud = JSONObject().put("op","cloud").put("mask",4)
                                    .put("names",org.json.JSONArray().put("4-${from.status("zh").getString("device")}-${page.getLong("cursor")}-${page.getString("checksum")}.json"))
                                assertEquals(0, JSONObject(to.request(cloud)).getJSONArray("download").length())
                            }
                            for (device in listOf(desktop,phone)) {
                                val s = device.status("zh")
                                assertEquals(1,s.getInt("sessions"))
                                assertEquals(2,s.getInt("lookups"))
                                assertEquals(1,s.getInt("changes"))
                                assertEquals(60000,s.getInt("ms"))
                            }
                        }
                    }
                }
            }
        } finally {
            ctx.deleteDatabase(name)
            root.deleteRecursively()
        }
    }

    @Test fun splitSessionsAreIdempotentAndIsolatedByLanguage() {
        val context = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
        val name = "progress-${java.util.UUID.randomUUID()}.db"
        val store = ReadingStatsStore(context, name)
        try {
            val boundary = 20000L * 86400000L
            val overnight = ReadingSessionRecord("overnight", "book", "山", false, 19999,
                boundary - 120000, boundary + 120000, 240, 100, 2)
            repeat(2) { store.upsertSessionSplit(overnight, 0, java.time.ZoneOffset.UTC) }
            store.upsertSession(overnight.copy(id = "reread", dayEpoch = 20000, seconds = 30))
            store.upsertSession(overnight.copy(id = "other", lang = "ko", korean = true))
            val rows = store.dailyTotalsForLang("zh", 19990, 20000)
            val input = progressInput("zh", 20000, boundary + 180000, false, null, emptyList(), rows.values)
            val data = JSONObject(progressOverview(input, "book", 19999, 20000))
            assertEquals(150000L, data.getJSONObject("today").getLong("ms"))
            assertEquals(270000L, data.getJSONObject("period").getLong("ms"))
            assertEquals(2, data.getJSONObject("period").getInt("samples"))
            assertEquals(true, data.isNull("known"))
        } finally {
            store.close()
            context.deleteDatabase(name)
        }
    }

    @Test fun progressMatchesSharedFixture() {
        // Same rows as crates/progress/src/fixture.json, expressed in store seconds.
        val days = listOf(
            DailyReading(19993, books = listOf(BookDayReading("book", "山", 30, 0))),
            DailyReading(19999, books = listOf(BookDayReading("book", "山", 180, 0))),
            DailyReading(20000, books = listOf(BookDayReading("book", "山", 120, 0, 60), BookDayReading("second", "海", 40, 0))),
        )
        val input = progressInput("zh", 20000, 1728057600123L, true, 5002, listOf("book", "book"), days)
        val data = JSONObject(progressOverview(input, null, 19994, 20000))
        assertEquals(220000L, data.getJSONObject("today").getLong("ms"))
        assertEquals(400000L, data.getJSONObject("week").getLong("ms"))
        assertEquals(430000L, data.getJSONObject("lifetime").getLong("ms"))
        assertEquals(1, data.getInt("finished"))
        assertEquals(1728057600123L, data.getLong("as_of_ms"))
        assertEquals(180000L, JSONObject(progressOverview(input, "book", 20000, 20000)).getJSONObject("period").getLong("ms"))
        assertEquals(listOf(19987, 19993), progressRange(20000, 19994, 20000, "previous"))
    }
}
