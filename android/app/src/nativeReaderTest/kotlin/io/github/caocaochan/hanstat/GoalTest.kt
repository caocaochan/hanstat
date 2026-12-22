package io.github.caocaochan.hanstat

import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.time.LocalDate
import java.io.File
import java.util.UUID

class GoalTest {
    @Test fun studyCalendarUsesWallClockAcrossChanges() {
        for (day in listOf("2028-03-12","2028-11-05")) {
            for (name in listOf("America/New_York","Asia/Tokyo","Europe/London")) {
                val zone = java.time.ZoneId.of(name)
                val date = LocalDate.parse(day)
                val start = date.atTime(4,0).atZone(zone).toInstant().toEpochMilli()
                assertEquals(date.toEpochDay()-1,localReadingDayEpoch(4,start-1,zone))
                assertEquals(date.toEpochDay(),localReadingDayEpoch(4,start,zone))
            }
        }
    }

    @Test fun goalsSurviveReopenAndPromote() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val id = "pr-goals-" + UUID.randomUUID()
        val dir = File(ctx.cacheDir, id).also { check(it.mkdir()) }
        val start = LocalDate.of(2028, 2, 28)
        fun input(offset: Long, known: Int): JSONObject {
            val day = start.plusDays(offset).toEpochDay()
            return JSONObject().put("op", "goals").put("lang", "zh").put("today", day)
                .put("clock", JSONObject().put("at", day * 86400000L)).put("known", known)
        }
        try {
            ReadingStatsStore(ctx, id).use { stats ->
                var reading = ""
                ProgressHistory(ctx, stats, dir).use { store ->
                    for ((i, target) in listOf(5000, 5500, 6000, 100000).withIndex()) {
                        val draft = JSONObject().put("scope", "language").put("books", JSONArray())
                            .put("metric", if (i == 3) "Volume" else "Vocabulary")
                            .put("target", target).put("start", start.toString())
                            .put("deadline", start.plusDays(i + 1L).toString())
                        val state = JSONObject(store.request(input(0, 4900).put("action", "create").put("draft", draft)))
                        if (i == 3) reading = state.objects("rows").last().getString("id")
                    }
                    val state = JSONObject(store.request(input(1, 5000).put("action", "pin").put("id", reading)))
                    assertEquals(reading, state.getString("selected"))
                    assertEquals("on time", state.objects("rows").single { it.getBoolean("banner") }
                        .getJSONObject("evaluation").getString("timing"))
                    store.request(input(2, 5300))
                }
                ProgressHistory(ctx, stats, dir).use { store ->
                    val state = JSONObject(store.request(input(3, 5200).put("action", "unpin").put("id", reading)))
                    val rows = state.objects("rows")
                    assertEquals(6000, rows.first().getJSONObject("definition").getInt("target"))
                    assertEquals(5300, rows.single { it.getString("status") == "Missed" }.getJSONObject("evaluation")
                        .getJSONObject("outcome").getInt("deadline_value"))
                    assertEquals(1, rows.count { it.getString("status") == "Completed" })
                    assertTrue(rows.first().getJSONObject("plot").getJSONArray("lines").length() > 0)
                    assertTrue(stats.allSessions().isEmpty())
                }
            }
        } finally {
            ctx.deleteDatabase(id)
            dir.deleteRecursively()
        }
    }
}
