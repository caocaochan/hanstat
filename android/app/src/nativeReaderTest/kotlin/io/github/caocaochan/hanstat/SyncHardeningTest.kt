package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.syncMergeCataloguesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeCustomThemesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeGoalHistoryJson
import java.io.File
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SyncHardeningTest {

    @Test
    fun dropboxV1ToV3MigrationPreservesExistingOffAndEnablesNewDefaults() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val tmpFile = File(ctx.cacheDir, "test_dropbox_state_${System.nanoTime()}.json")
        try {
            val legacyJson = JSONObject()
                .put("version", 1)
                .put("connected", true)
                .put("refresh_token", "plain:tok123")
                .put(
                    "prefs",
                    JSONObject()
                        .put("book_files", false)
                        .put("audio", false)
                        .put("vocabulary", false)
                        .put("theme", false),
                )
            tmpFile.writeText(legacyJson.toString(), Charsets.UTF_8)
            val store = DropboxSyncStore(ctx, stateFile = tmpFile)
            val cfg = store.load()
            // Decision D2: existing toggles MUST remain untouched!
            assertFalse("book_files must stay off", cfg.prefs.bookFiles)
            assertFalse("audio must stay off", cfg.prefs.audio)
            assertFalse("vocabulary must stay off", cfg.prefs.vocabulary)
            assertFalse("theme must stay off", cfg.prefs.theme)
            // Brand-new v3 Default-ON categories are auto-enabled!
            assertTrue(cfg.prefs.savedWords)
            assertTrue(cfg.prefs.readingPlan)
            assertTrue(cfg.prefs.analysisOverrides)
            assertTrue(cfg.prefs.hiddenRecent)
            assertTrue(cfg.prefs.goalHistory)
            assertTrue(cfg.prefs.customThemes)
            assertTrue(cfg.prefs.catalogues)
            assertTrue(cfg.prefs.ankiSettings)
            assertTrue(cfg.prefs.popupSettings)
            assertTrue(cfg.prefs.readerPrefs)
            assertTrue(cfg.prefs.readingSpeeds)
            // Decision D4: Opt-IN categories remain false!
            assertFalse(cfg.prefs.syncLayoutAcrossFormFactors)
            assertFalse(cfg.prefs.mascotSound)
            assertFalse(cfg.prefs.columnLayout)
            assertFalse(cfg.prefs.shortcuts)
            assertFalse(cfg.prefs.dictBundles)
        } finally {
            tmpFile.delete()
        }
    }

    @Test
    fun savedWordsStoreSyncMergeDeleteTombstoneAndCsv() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val nameA = "test_saved_a_${System.nanoTime()}.db"
        val nameB = "test_saved_b_${System.nanoTime()}.db"
        val storeA = SavedWordsStore(ctx, nameA)
        val storeB = SavedWordsStore(ctx, nameB)
        try {
            val bookId = "a".repeat(64)
            assertTrue(storeA.saveWord(bookId, "书", mapOf("definition" to "book", "sentence" to "看书。"), nowMs = 1_000L))
            assertTrue(storeA.saveWord(bookId, "茶", mapOf("definition" to "tea"), nowMs = 1_000L))
            val csv = storeA.exportCsv()
            assertNotNull(csv)
            assertTrue(csv!!.startsWith("\uFEFFword,"))
            assertTrue(csv.contains("书"))
            assertTrue(csv.contains("茶"))

            val snap1 = storeA.exportSyncJson()!!
            assertTrue(storeB.mergeSyncJson(snap1))
            assertEquals(2, storeB.count())

            // Delete "茶" on device A at t = 5_000L and sync to device B.
            assertTrue(storeA.deleteWord("茶", nowMs = 5_000L))
            val snap2 = storeA.exportSyncJson()!!
            assertTrue(storeB.mergeSyncJson(snap2))
            assertEquals(1, storeB.count())
            assertTrue(storeB.isSaved("书"))
            assertFalse(storeB.isSaved("茶"))

            // Re-merging stale snap1 must NOT resurrect "茶".
            assertFalse(storeB.mergeSyncJson(snap1))
            assertFalse(storeB.isSaved("茶"))
        } finally {
            storeA.close()
            storeB.close()
            ctx.deleteDatabase(nameA)
            ctx.deleteDatabase(nameB)
        }
    }

    @Test
    fun readingStatsLookupRemovedBlocksResurrection() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val nameA = "test_stats_a_${System.nanoTime()}.db"
        val nameB = "test_stats_b_${System.nanoTime()}.db"
        val statsA = ReadingStatsStore(ctx, nameA)
        val statsB = ReadingStatsStore(ctx, nameB)
        try {
            val lookup = LanLookup(word = "苹果", korean = false, count = 3, first = 1_000L, last = 2_000L, book = "Book", lang = "zh")
            statsA.mergeLookups(listOf(lookup))
            statsB.mergeLookups(listOf(lookup))
            val key = lookupKey("苹果", "zh")
            assertEquals(3, statsB.cachedLookupCount(key))

            // Device A forgets "苹果" -> tombstone propagates to Device B and blocks stale resurrection.
            statsA.forgetLookup(key, nowMs = 5_000_000L)
            val removedMap = statsA.lookupRemovedMap()
            assertTrue((removedMap[key] ?: 0L) >= 5_000_000L)
            statsB.mergeLookups(listOf(lookup), removedMap)
            assertEquals(0, statsB.cachedLookupCount(key))

            // Stale lookup from before tombstone must NOT resurrect.
            statsB.mergeLookups(listOf(lookup))
            assertEquals(0, statsB.cachedLookupCount(key))
        } finally {
            statsA.close()
            statsB.close()
            ctx.deleteDatabase(nameA)
            ctx.deleteDatabase(nameB)
        }
    }

    @Test
    fun cataloguesAutoMergeGoalHistoryThemesAndLanAssets() {
        val loserId = "a".repeat(64)
        val winnerId = "b".repeat(64)
        val localCat = JSONObject().put(
            "entries",
            JSONObject().put(
                "duchinese:42",
                JSONObject().put("book_id", loserId).put("chapter_count", 10).put("has_audio", false).put("updated_at", 1_000L),
            ),
        )
        val remoteCat = JSONObject().put(
            "entries",
            JSONObject().put(
                "duchinese:42",
                JSONObject().put("book_id", winnerId).put("chapter_count", 14).put("has_audio", true).put("updated_at", 2_000L),
            ),
        )
        val catMerged = syncMergeCataloguesJson(localCat.toString(), remoteCat.toString())
        assertTrue(catMerged.changed)
        assertEquals(1, catMerged.rekeys.size)
        assertEquals(loserId, catMerged.rekeys[0].oldBookId)
        assertEquals(winnerId, catMerged.rekeys[0].newBookId)

        val ghMerged = syncMergeGoalHistoryJson(
            JSONObject().toString(),
            JSONObject().put(
                "goals",
                JSONArray().put(JSONObject().put("from_day", 20_500).put("minutes", 30).put("chars", 5000).put("updated_at", 1_000L)),
            ).toString(),
        )
        assertTrue(ghMerged.changed)
        assertEquals(1, JSONObject(ghMerged.json).getJSONArray("goals").length())

        val ctMerged = syncMergeCustomThemesJson(
            JSONObject().toString(),
            JSONObject().put(
                "themes",
                JSONArray().put(
                    JSONObject()
                        .put("id", "custom-ink")
                        .put("name", "Custom Ink")
                        .put("dark", false)
                        .put("page", "#f6eee3")
                        .put("ink", "#302723")
                        .put("updated_at", 1_000L),
                ),
            ).toString(),
        )
        assertTrue(ctMerged.changed)
        assertEquals(1, JSONObject(ctMerged.json).getJSONArray("themes").length())

        // Verify LAN Manifest with and without `assets` parses cleanly.
        val withAssets = JSONObject()
            .put("offers", JSONArray())
            .put(
                "assets",
                JSONArray().put(JSONObject().put("kind", "font").put("name", "Test.ttf").put("bytes", 1234L)),
            )
            .manifest()
        assertEquals(1, withAssets.assets.size)
        assertEquals("font/Test.ttf", withAssets.assets[0].key)

        val legacyManifest = JSONObject().put("offers", JSONArray()).manifest()
        assertTrue(legacyManifest.assets.isEmpty())
    }
}
