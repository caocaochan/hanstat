package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.NativeReminderClock
import io.github.caocaochan.hanstat.readerbridge.RawBookSessionRecord
import io.github.caocaochan.hanstat.readerbridge.SharedReminderSettings
import io.github.caocaochan.hanstat.readerbridge.reminderClipName
import io.github.caocaochan.hanstat.readerbridge.reminderLineText
import io.github.caocaochan.hanstat.readerbridge.reminderPlainText
import io.github.caocaochan.hanstat.readerbridge.statsMergeBookSessions
import io.github.caocaochan.hanstat.readerbridge.statsShouldShowSessionSummary
import io.github.caocaochan.hanstat.readerbridge.syncMergeCataloguesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeCustomThemesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeGoalHistoryJson
import java.io.File
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
    fun settingsRequestIsCutDownToTheOffer() {
        val offer = LanPortableSettings(skipHapax = true, goalHistoryJson = JSONObject())
        val wanted = LanPeerSyncPrefs().settingsChoice()
        assertFalse(wanted.within(offer.offered()))
        assertEquals(LanSettingsChoice(skipHapax = true, goalHistory = true), wanted.and(offer.offered()))
        assertEquals(LanSettingsChoice(), wanted.and(LanPortableSettings().offered()))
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

    @Test
    fun sessionSummarySyncProgressMergeAndThresholds() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val dbName = "test_session_summary_${System.nanoTime()}.db"
        val store = ReadingStatsStore(ctx, name = dbName)
        val bookId = "c".repeat(64)
        try {
            // 1. Threshold (> 5 minutes strictly) and goalListening setting.
            assertFalse(statsShouldShowSessionSummary(300.0, 0.0, false))
            assertTrue(statsShouldShowSessionSummary(301.0, 0.0, false))
            assertFalse(statsShouldShowSessionSummary(180.0, 180.0, false))
            assertTrue(statsShouldShowSessionSummary(180.0, 180.0, true))

            // 2. Wire sync JSON round-trip for LanTrackerSettings (including legacy defaults & off values).
            val legacyTracker = JSONObject()
                .put("tracker", JSONObject().put("daily_goal_minutes", 30).put("auto_start", true))
                .readPortableSettings()
            assertTrue(legacyTracker.tracker!!.sessionSummaryPopup)
            assertEquals(10, legacyTracker.tracker.idleMinutes)
            assertNull(legacyTracker.tracker.sessionMergeGapMinutes)

            val offTracker = JSONObject()
                .put(
                    "tracker",
                    LanTrackerSettings(
                        idleMinutes = 0,
                        sessionSummaryPopup = false,
                        sessionMergeGapMinutes = 0,
                    ).json(),
                )
                .readPortableSettings()
            assertFalse(offTracker.tracker!!.sessionSummaryPopup)
            assertEquals(0, offTracker.tracker.idleMinutes)
            assertEquals(0, offTracker.tracker.sessionMergeGapMinutes)

            val customGapTracker = JSONObject()
                .put(
                    "tracker",
                    LanTrackerSettings(
                        idleMinutes = 25,
                        sessionMergeGapMinutes = 45,
                    ).json(),
                )
                .readPortableSettings()
            assertEquals(25, customGapTracker.tracker!!.idleMinutes)
            assertEquals(45, customGapTracker.tracker.sessionMergeGapMinutes)

            // 3. Wire sync JSON round-trip + SQLite merge preserving start/end progress bps.
            val wireA = LanSyncSession(
                id = "sync-sess-a",
                bookId = bookId,
                bookTitle = "雾渡",
                korean = false,
                dayEpoch = 20_500L,
                startedSecs = 1_770_000_000L,
                endedSecs = 1_770_000_600L,
                readSecs = 500,
                readChars = 2_000L,
                lang = "zh",
                startProgressBps = 1_000,
                endProgressBps = 1_450,
            )
            val wireB = LanSyncSession(
                id = "sync-sess-b",
                bookId = bookId,
                bookTitle = "雾渡",
                korean = false,
                dayEpoch = 20_500L,
                startedSecs = 1_770_001_200L, // 600s (< 900s) after wireA -> merges!
                endedSecs = 1_770_001_800L,
                readSecs = 450,
                readChars = 1_800L,
                lang = "zh",
                startProgressBps = 1_450,
                endProgressBps = 1_900,
            )
            val parsed = JSONArray().put(wireA.json()).put(wireB.json()).readSyncSessions()
            assertEquals(2, parsed.size)
            assertEquals(1_000, parsed[0].startProgressBps)
            assertEquals(1_900, parsed[1].endProgressBps)

            val records = parsed.map {
                ReadingSessionRecord(
                    id = it.id,
                    bookId = it.bookId,
                    bookTitle = it.bookTitle,
                    korean = it.korean,
                    dayEpoch = it.dayEpoch,
                    startedMs = it.startedSecs * 1000L,
                    endedMs = it.endedSecs * 1000L,
                    seconds = it.readSecs,
                    chars = it.readChars.toInt(),
                    pageTurns = it.pageTurns,
                    lang = it.lang ?: "zh",
                    startProgress = it.startProgressBps?.div(10_000f),
                    endProgress = it.endProgressBps?.div(10_000f),
                )
            }
            assertEquals(2, store.mergeSessions(records))
            val saved = store.bookSessions(bookId)
            assertEquals(2, saved.size)
            assertEquals(0.10f, saved[0].startProgress!!, 0.001f)
            assertEquals(0.19f, saved[1].endProgress!!, 0.001f)

            // 4. Proximity merge (< 15 minutes) combines synced sessions into one sitting; 0 disables merging.
            val rawForMerge = saved.map {
                RawBookSessionRecord(
                    id = it.id,
                    startSecs = (it.startedMs / 1000L).toULong(),
                    endSecs = (it.endedMs / 1000L).toULong(),
                    readSecs = it.seconds.toDouble(),
                    readChars = it.chars.toULong(),
                    listenSecs = it.listenSeconds.toDouble(),
                    listenChars = it.listenChars.toULong(),
                    audioSecs = it.audioSeconds,
                    audioChars = it.audioChars.toULong(),
                    pageTurns = it.pageTurns.toUInt(),
                    startProgress = it.startProgress,
                    endProgress = it.endProgress,
                )
            }
            val unmerged = statsMergeBookSessions(rawForMerge, 0uL)
            assertEquals(2, unmerged.size)
            assertEquals(1u, unmerged[0].segmentCount)
            assertEquals(1u, unmerged[1].segmentCount)

            val merged = statsMergeBookSessions(rawForMerge, 900uL)
            assertEquals(1, merged.size)
            assertEquals(2, merged[0].sessionIds.size)
            assertEquals(2u, merged[0].segmentCount)
            assertEquals(950.0, merged[0].readSecs, 0.01)
            assertEquals(3_800uL, merged[0].readChars)
            assertEquals(0.10f, merged[0].startProgress!!, 0.001f)
            assertEquals(0.19f, merged[0].endProgress!!, 0.001f)

            // 4b. deleteSessionsExact deletes only the requested session ID(s), leaving split/sibling rows intact.
            val firstId = merged[0].sessionIds.first()
            val secondId = merged[0].sessionIds.last()
            assertTrue(store.deleteSessionsExact(listOf(firstId)))
            assertEquals(listOf(secondId), store.bookSessions(bookId).map { it.id })
            assertTrue(store.deleteSessionsExact(listOf(secondId)))
            assertTrue(store.bookSessions(bookId).isEmpty())

            // 5. SQLite v6 -> v7 schema migration preserves existing rows and adds progress columns.
            val v6DbName = "test_session_v6_upgrade_${System.nanoTime()}.db"
            try {
                val rawDb = ctx.openOrCreateDatabase(v6DbName, android.content.Context.MODE_PRIVATE, null)
                rawDb.execSQL(
                    """
                    CREATE TABLE sessions (
                        id TEXT PRIMARY KEY NOT NULL,
                        book_id TEXT NOT NULL,
                        book_title TEXT NOT NULL,
                        korean INTEGER NOT NULL,
                        day_epoch INTEGER NOT NULL,
                        started_ms INTEGER NOT NULL,
                        ended_ms INTEGER NOT NULL,
                        seconds INTEGER NOT NULL,
                        chars INTEGER NOT NULL,
                        page_turns INTEGER NOT NULL,
                        listen_secs INTEGER NOT NULL DEFAULT 0,
                        listen_chars INTEGER NOT NULL DEFAULT 0,
                        audio_secs REAL NOT NULL DEFAULT 0.0,
                        audio_chars INTEGER NOT NULL DEFAULT 0,
                        lang TEXT NOT NULL DEFAULT ''
                    )
                    """.trimIndent(),
                )
                rawDb.execSQL(
                    "INSERT INTO sessions VALUES ('legacy-1', '$bookId', '雾渡', 0, 20500, 1770000000000, 1770000400000, 360, 1200, 4, 0, 0, 0.0, 0, 'zh')",
                )
                rawDb.execSQL(
                    """
                    CREATE TABLE lookups (
                        key TEXT PRIMARY KEY NOT NULL,
                        word TEXT NOT NULL,
                        book TEXT NOT NULL,
                        korean INTEGER NOT NULL,
                        count INTEGER NOT NULL,
                        first_s INTEGER NOT NULL,
                        last_s INTEGER NOT NULL,
                        lang TEXT NOT NULL DEFAULT ''
                    )
                    """.trimIndent(),
                )
                rawDb.version = 6
                rawDb.close()

                val upgraded = ReadingStatsStore(ctx, name = v6DbName)
                try {
                    val migrated = upgraded.bookSessions(bookId)
                    assertEquals(1, migrated.size)
                    assertEquals("legacy-1", migrated[0].id)
                    assertEquals(null, migrated[0].startProgress)
                    assertEquals(null, migrated[0].endProgress)
                } finally {
                    upgraded.close()
                }
            } finally {
                ctx.deleteDatabase(v6DbName)
            }
        } finally {
            store.close()
            ctx.deleteDatabase(dbName)
        }
    }

    /** What a computer of any version may send: the rest of the list is still used. */
    @Test
    fun damagedEntriesOfTheComputerAreLeftOut() {
        fun id(c: Char) = c.toString().repeat(64)
        fun book(id: Any, format: String = "txt") = JSONObject().put("id", id).put("title", "Book $format")
            .put("filename", "book.txt").put("format", format).put("bytes", 10)
        fun session(id: String, book: String) = JSONObject().put("id", id).put("book_id", book)
            .put("book_title", "Book").put("korean", false).put("day_epoch", 20000)
            .put("started_secs", 1_750_000_000L).put("ended_secs", 1_750_000_600L)
            .put("read_secs", 600.0).put("read_chars", 100).put("page_turns", 3)
        val sent = JSONObject()
            .put("offers", JSONArray(listOf(book(id('a')), book(id('b'), "later"), book(5), "nonsense")))
            .put("settings", JSONObject("""{"skip_hapax": true, "typography": {"font_size": 1.757595773650582e19},
                "theme": {"id": "x", "dark": true, "paper": "red", "ink": "#000000"}, "later": {"x": 1}}"""))
            .put("sessions", JSONArray(listOf(session("s", id('a')), session("t", "nonsense"), 7)))
            .put("tombstones", JSONObject().put("deleted_books", JSONObject().put("nonsense", 5L).put(id('c'), 5L)))
        // As it comes from the connection.
        val got = JSONObject(sent.toString()).manifest()
        assertEquals(listOf(id('a')), got.offers.map { it.id })
        assertEquals(true, got.settings.skipHapax)
        assertNull(got.settings.theme)
        assertNull(got.settings.typography)
        assertEquals(listOf("s"), got.sessions.map { it.id })
        assertEquals(mapOf(id('c') to 5L), got.tombstones.deletedBooks)
        assertTrue(got.notes.toString(), got.notes.size >= 6)

        val receipt = JSONObject("""{"stored": ["${id('a')}", "${id('d')}"], "places": [], "errors": ["one"],
            "sessions": 9, "settings": {"theme": true}}""").receipt(listOf(LanChoice(id('a'), file = true)))
        assertEquals(listOf(id('a')), receipt.stored)
        assertEquals(0, receipt.sessions)
        assertFalse(receipt.settings.theme)
        assertEquals(listOf("one"), receipt.errors)
    }

    @Test
    fun v4SyncPathsAssetTombstonesAndPortableFieldsRoundTrip() {
        // Canonical Dropbox dictionaries folder matches Desktop (`dropbox::ASSETS_DICTS_FOLDER`).
        assertEquals("/assets/dicts", DropboxAssetsDictsFolder)

        // Asset deletion tombstones round-trip in Desktop's nested wire format (`deleted_assets[kind][name] = ts`).
        val tomb = LanSyncTombstones(
            deletedAssets = mapOf("font/custom.ttf" to 5_000L),
            deletedAudio = mapOf("a".repeat(64) to mapOf("*" to 7_000L)),
        )
        val wire = tomb.json()
        assertEquals(
            5_000L,
            wire.getJSONObject("deleted_assets").getJSONObject("font").getLong("custom.ttf"),
        )
        val parsed = wire.readSyncTombstones()
        assertEquals(5_000L, parsed.deletedAssets["font/custom.ttf"])
        assertEquals(7_000L, parsed.deletedAudio["a".repeat(64)]?.get("*"))
        // The shared rule: only a file added before the deletion is gone.
        fun deleted(addedAt: Long) = SyncFiles(InstrumentationRegistry.getInstrumentation().targetContext).wanted(
            emptyList(),
            listOf(LanAssetOffer("font", "Custom.ttf", 10L, addedAt = addedAt)),
            LocalSyncTombstones(synced = parsed),
            LanSyncTombstones(),
        ).isEmpty()
        assertTrue(deleted(4_999L))
        assertFalse(deleted(5_001L))
        assertTrue("an older app sends no time", deleted(0L))

        // V4 portable settings (`tts_prefs`, `app_appearance`, `book_style_ratings`) survive JSON round-trip.
        val payload = JSONObject()
            .put(
                "tts_prefs",
                JSONObject()
                    .put(
                        "langs",
                        JSONObject()
                            .put(
                                "zh-Hans",
                                JSONObject()
                                    .put("azure_voice", "zh-CN-YunxiNeural")
                                    .put("playback_speed_hundredths", 125)
                                    .put("azure_rate", 10)
                                    .put("pause_for_popup", false)
                                    .put("prefer_duchinese_audio", true),
                            ),
                    )
                    .put("updated_at", 1234L),
            )
            .put("app_appearance", JSONObject().put("app_theme", "yedu_night").put("updated_at", 2345L))
            .put("book_style_ratings", JSONObject().put("ratings", JSONObject().put("b".repeat(64), JSONObject().put("style_offset", 1.5))))
            .readPortableSettings()
        val zhTts = payload.ttsPrefsJson?.optJSONObject("langs")?.optJSONObject("zh-Hans")
        assertEquals("zh-CN-YunxiNeural", zhTts?.optString("azure_voice"))
        assertEquals(125, zhTts?.optInt("playback_speed_hundredths"))
        assertEquals(false, zhTts?.optBoolean("pause_for_popup"))
        assertEquals("yedu_night", payload.appAppearanceJson?.optString("app_theme"))
        assertEquals(
            1.5,
            payload.bookStyleRatingsJson?.optJSONObject("ratings")?.optJSONObject("b".repeat(64))?.optDouble("style_offset") ?: 0.0,
            1e-6,
        )
    }

    @Test
    fun breakRemindersBridgeAndSyncRoundTrip() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext

        // 1. Legacy tracker JSON without `reminders` parses to null (leaving local settings untouched).
        val legacy = JSONObject()
            .put("tracker", JSONObject().put("daily_goal_minutes", 30))
            .readPortableSettings()
        assertEquals(null, legacy.tracker?.reminders)

        // 2. Reminder sync JSON round-trips all fields including cat ID.
        val wire = LanTrackerSettings(
            reminders = LanReminderSettings(
                on = true,
                aloud = false,
                cat = "calico",
                eyesOn = true,
                eyesMins = 15,
                postureOn = false,
                postureMins = 35,
                waterOn = true,
                waterMins = 50,
            ),
        )
        val parsed = JSONObject().put("tracker", wire.json()).readPortableSettings()
        val rem = parsed.tracker?.reminders
        assertNotNull(rem)
        assertEquals(true, rem!!.on)
        assertEquals(false, rem.aloud)
        assertEquals("calico", rem.cat)
        assertEquals(15, rem.eyesMins)
        assertEquals(false, rem.postureOn)
        assertEquals(35, rem.postureMins)
        assertEquals(50, rem.waterMins)

        // 3. Cat ID canonicalization & unknown ID handling.
        assertEquals("ginger", canonicalReminderCatId(null))
        assertEquals("ginger", canonicalReminderCatId("unknown"))
        assertEquals(null, validReminderCatIdOrNull("siamese"))
        for (cat in ReminderCat.entries) {
            assertEquals(cat.id, canonicalReminderCatId(cat.id))
            assertEquals(cat.id, validReminderCatIdOrNull(cat.id))
            for (kind in ReminderKind.entries) {
                val bmp = loadReminderIconCached(ctx, cat, kind, 56, 2f, dark = true)
                assertNotNull("Expected dark-rimmed bitmap for ${cat.id}/${kind.id}", bmp)
                val bmpLight = loadReminderIconCached(ctx, cat, kind, 56, 2f, dark = false)
                assertNotNull("Expected light bitmap for ${cat.id}/${kind.id}", bmpLight)
            }
        }

        // 4. NativeReminderClock UniFFI bridge: preserves elapsed time across cat change and fires on schedule.
        val clock = NativeReminderClock(42uL)
        var settings = SharedReminderSettings(
            on = true,
            aloud = true,
            catId = "ginger",
            eyesOn = true,
            eyesMins = 5u,
            postureOn = false,
            postureMins = 30u,
            waterOn = false,
            waterMins = 60u,
        )
        var t = 0uL
        assertEquals(null, clock.tick(t, true, 0uL, 0uL, true, settings))
        repeat(180) {
            t += 1_000uL
            assertEquals(null, clock.tick(t, true, 0uL, 0uL, true, settings))
        }
        assertEquals(180_000uL, clock.elapsedMs(0u))
        // Switch cat mid-session: elapsed time must remain intact.
        settings = settings.copy(catId = "tuxedo")
        repeat(119) {
            t += 1_000uL
            assertEquals(null, clock.tick(t, true, 0uL, 0uL, true, settings))
        }
        t += 1_000uL
        val fired = clock.tick(t, true, 0uL, 0uL, true, settings)
        assertNotNull(fired)
        assertEquals("eyes", fired!!.kindId)
        assertTrue(reminderLineText(1u, fired.kindIndex, fired.line).isNotEmpty())
        assertEquals("zh-male-eyes-${fired.line + 1u}", reminderClipName(8u, fired.kindIndex, fired.line))
        assertTrue(reminderPlainText(0u).contains("20 seconds"))

        // Preview cycles through all 3 kinds.
        val p1 = clock.preview()
        val p2 = clock.preview()
        val p3 = clock.preview()
        assertEquals(listOf("eyes", "posture", "water"), listOf(p1.kindId, p2.kindId, p3.kindId))

        // 5. All 144 reminder voice clips exist in res/raw and contain non-empty Opus audio.
        val seenClips = mutableSetOf<String>()
        for (design in 1..54) {
            for (kind in ReminderKind.entries) {
                for (line in 0..2) {
                    val stem = reminderClipName(design.toUByte(), kind.index.toUByte(), line.toUInt())
                    if (!seenClips.add(stem)) continue
                    val resName = "mascot_rest_" + stem.replace('-', '_')
                    val resId = ctx.resources.getIdentifier(resName, "raw", ctx.packageName)
                    assertTrue("Missing raw clip $resName", resId != 0)
                    val size = ctx.resources.openRawResource(resId).use { it.readBytes().size }
                    assertTrue("Empty raw clip $resName", size > 500)
                }
            }
        }
        assertEquals(144, seenClips.size)
    }

    @Test
    fun ttsPrefsLangsAndRelayRoundTrip() {
        val base = ReadAloudConfig(
            voiceZhSimp = "zh-CN-XiaoxiaoNeural",
            voiceKo = "ko-KR-SunHiNeural",
            voiceJa = "ja-JP-NanamiNeural",
            playbackSpeed = 1.0f,
            playbackSpeedKo = 1.0f,
            azureRate = 0,
            azureRateKo = 0,
            pauseOnLookup = true,
            preferNativeAudio = true,
        )
        val desktopJson = JSONObject()
            .put(
                "langs",
                JSONObject()
                    .put(
                        "zh-Hans",
                        JSONObject()
                            .put("azure_voice", "zh-CN-YunxiNeural")
                            .put("playback_speed_hundredths", 125)
                            .put("azure_rate", 15)
                            .put("pause_for_popup", false)
                            .put("prefer_duchinese_audio", false),
                    )
                    .put(
                        "ko",
                        JSONObject()
                            .put("azure_voice", "ko-KR-InJoonNeural")
                            .put("playback_speed_hundredths", 110)
                            .put("azure_rate", 5),
                    )
                    .put(
                        "ja",
                        JSONObject()
                            .put("azure_voice", "ja-JP-KeitaNeural")
                            .put("playback_speed_hundredths", 140)
                            .put("azure_rate", 20),
                    )
                    .put(
                        "de",
                        JSONObject()
                            .put("azure_voice", "de-DE-ConradNeural")
                            .put("playback_speed_hundredths", 85)
                            .put("azure_rate", -10),
                    ),
            )
            .put("updated_at", 5000L)

        val (applied, relay) = parseTtsPrefsSyncJson(desktopJson, base)
        assertEquals("zh-CN-YunxiNeural", applied.voiceZhSimp)
        assertEquals("ko-KR-InJoonNeural", applied.voiceKo)
        assertEquals("ja-JP-KeitaNeural", applied.voiceJa)
        assertEquals(1.25f, applied.playbackSpeed, 1e-4f)
        assertEquals(1.10f, applied.playbackSpeedKo, 1e-4f)
        assertEquals(15, applied.azureRate)
        assertEquals(5, applied.azureRateKo)
        assertEquals(false, applied.pauseOnLookup)
        assertEquals(false, applied.preferNativeAudio)

        // Exporting without changing shared speed preserves ja=140 and de=85 for desktop.
        val exportedUnchanged = buildTtsPrefsSyncJson(applied, 6000L, relay)
        val langsUnchanged = exportedUnchanged.getJSONObject("langs")
        assertEquals(125, langsUnchanged.getJSONObject("zh-Hans").getInt("playback_speed_hundredths"))
        assertEquals(110, langsUnchanged.getJSONObject("ko").getInt("playback_speed_hundredths"))
        assertEquals(140, langsUnchanged.getJSONObject("ja").getInt("playback_speed_hundredths"))
        assertEquals(85, langsUnchanged.getJSONObject("de").getInt("playback_speed_hundredths"))

        // Changing Android's shared speed sends the new speed across non-Korean slots.
        val edited = applied.copy(playbackSpeed = 1.50f)
        val exportedEdited = buildTtsPrefsSyncJson(edited, 7000L, relay)
        val langsEdited = exportedEdited.getJSONObject("langs")
        assertEquals(150, langsEdited.getJSONObject("zh-Hans").getInt("playback_speed_hundredths"))
        assertEquals(150, langsEdited.getJSONObject("ja").getInt("playback_speed_hundredths"))
        assertEquals(110, langsEdited.getJSONObject("ko").getInt("playback_speed_hundredths"))

        // Legacy `slots` (`zh-hans`) format is still readable.
        val legacyJson = JSONObject()
            .put(
                "slots",
                JSONObject().put(
                    "zh-hans",
                    JSONObject().put("azure_voice", "zh-CN-XiaoyiNeural").put("playback_speed_hundredths", 130),
                ),
            )
            .put("pause_for_popup", true)
        val (fromLegacy, _) = parseTtsPrefsSyncJson(legacyJson, base)
        assertEquals("zh-CN-XiaoyiNeural", fromLegacy.voiceZhSimp)
        assertEquals(1.30f, fromLegacy.playbackSpeed, 1e-4f)
        assertEquals(true, fromLegacy.pauseOnLookup)
    }

    @Test
    fun longNotesPassagesAndColumnsSplitRoundTrip() {
        val longNote = "注".repeat(2_500) // 7,500 UTF-8 bytes (> 4096)
        val longPassage = "文".repeat(2_000) // 6,000 UTF-8 bytes (> 4096)
        val item = LanSavedItem(
            id = "n-long-1",
            spine = 2,
            start = 10,
            end = 40,
            passage = longPassage,
            note = longNote,
            updatedAt = 9_999L,
        )
        val wire = item.json()
        assertTrue(wire.getString("note").encodeToByteArray().size <= 4096)
        assertTrue(wire.getString("passage").encodeToByteArray().size <= 4096)
        assertTrue(wire.getString("note_rest").isNotEmpty())
        assertTrue(wire.getString("passage_rest").isNotEmpty())
        val parsedItems = JSONArray().put(wire).readSavedItems()
        assertEquals(1, parsedItems.size)
        assertEquals(longNote, parsedItems[0].note)
        assertEquals(longPassage, parsedItems[0].passage)

        val bookId = "a".repeat(64)
        val cols = LanCustomColumnsSync(
            columns = listOf(LanCustomColumnDef("c1", "Notes", "text", createdAt = 100L)),
            values = mapOf(bookId to mapOf("c1" to longNote)),
        )
        val colsWire = cols.json()
        assertTrue(colsWire.getJSONObject("values").getJSONObject(bookId).getString("c1").encodeToByteArray().size <= 4096)
        assertTrue(colsWire.getJSONObject("value_rests").getJSONObject(bookId).getString("c1").isNotEmpty())
        val parsedCols = colsWire.readCustomColumnsSync()
        assertEquals(longNote, parsedCols.values[bookId]?.get("c1"))
    }

    @Test
    fun vnSettingsFullRoundTrip() {
        val original = VnSettings(
            grouping = VnGrouping.TwoSentences,
            keepDialogue = false,
            placement = VnPlacement.Center,
            style = VnStyle.MoonGate,
            nameplates = false,
            transitions = false,
            autoSeconds = 9,
            autoVoice = true,
            background = "lanterns",
            contextLines = 2,
            typewriter = false,
            revealCps = 75f,
            clickToAdvance = false,
            sceneIllustrations = false,
            voiceOnStep = true,
        )
        val bookBgs = mapOf("b".repeat(64) to "spring")
        val gates = mapOf("b:spring" to 0.25f)
        val wire = buildVnSettingsSyncJson(original, bookBgs, gates)
        assertEquals("MoonGate", wire.getString("style"))
        assertEquals("TwoSentences", wire.getString("grouping"))
        assertEquals("Center", wire.getString("placement"))
        assertEquals(9, wire.getInt("auto_seconds"))
        assertEquals(true, wire.getBoolean("voice_on_step"))
        val parsed = parseVnSettingsSyncJson(wire, VnSettings())
        assertEquals(original, parsed.settings)
        assertEquals(bookBgs, parsed.bookBackgrounds)
        assertEquals(0.25f, parsed.gatePositions["b:spring"] ?: 0f, 1e-4f)
    }

    @Test
    fun vnPicturesAreKeptByThePlainId() {
        val context = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
        val prefs = context.getSharedPreferences("vn_keys_test", android.content.Context.MODE_PRIVATE)
        val (a, b) = "a".repeat(64) to "b".repeat(64)
        try {
            prefs.edit().clear()
                .putString("vn_background.book.$a/Auto", "moon")
                .putString("vn_background.book.$b/Gb18030", "")
                .putString("vn_background.book.$b", "spring")
                .putFloat("vn_background.book.$a/Auto.gate.chapter:OPS/img/1.jpg", .25f)
                .putFloat("vn_background.book.$a/Auto.gate.chapter:3:0", .75f)
                .commit()
            migrateVnBookKeys(prefs)
            assertEquals(
                mapOf(
                    "vn_background.book.$a" to "moon", "vn_background.book.$b" to "spring",
                    "vn_background.book.$a.gate.chapter:OPS/img/1.jpg" to .25f,
                    "vn_background.book.$a.gate.chapter:3:0" to .75f,
                ),
                prefs.all,
            )
            val sent = exportVnSettingsFromPrefs(prefs)
            assertEquals(setOf("$a:chapter:OPS/img/1.jpg"), sent.getJSONObject("gate_positions").keys().asSequence().toSet())
            val c = "c".repeat(64)
            rekeyVnSettings(prefs, a, c)
            assertTrue(prefs.all.keys.none { a in it })
            assertEquals("moon", prefs.getString("vn_background.book.$c", null))
            // From a phone that still adds the encoding.
            val old = JSONObject().put("book_backgrounds", JSONObject().put("$a/Auto", "desk"))
                .put("gate_positions", JSONObject().put("$a/Auto:moon", .5))
            val parsed = parseVnSettingsSyncJson(old, VnSettings())
            assertEquals(mapOf(a to "desk"), parsed.bookBackgrounds)
            assertEquals(mapOf("$a:moon" to .5f), parsed.gatePositions)
        } finally {
            context.deleteSharedPreferences("vn_keys_test")
        }
    }

    @Test
    fun mascotStandsInTheSamePartOfTheScreen() {
        val room = 300f to 500f
        for (tenths in listOf(10 to 10, 0 to 0, 3 to 7)) {
            val (x, y) = MascotPrefs.offsetOf(tenths, room)
            val there = MascotPrefs(1, false, 0, 0, 0, offsetXDp = x, offsetYDp = y)
            assertEquals(tenths, there.positionTenths(room))
            assertEquals(tenths != 10 to 10, there.hasCustomPosition)
        }
    }

    @Test
    fun lazyPlaceRelocationAndBatchPassageStorageRoundTrip() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val storage = PrivateLibrary(context)
        val text = "第一章 渡口\n\n江面起雾时，渡口就只剩下那盏灯了。少年背着行囊走过青石板路，听见远处传来更夫敲梆子的声音。\n"
        val scratch = storage.quickRead(text, "LazyRelocTest", ImportLanguage.Simplified)
        try {
            val session = NativeBookSession(scratch.open())
            val truePos = io.github.caocaochan.hanstat.readerbridge.SourcePosition(0u, 20u)
            val truePassage = requireNotNull(session.capturePassage(scratch, truePos))
            val rev = "ab".repeat(32)

            // 1. Batch persistence round-trips passage, pendingRelocate, and progressBps.
            val shifted = ImportedPlace(
                position = io.github.caocaochan.hanstat.readerbridge.SourcePosition(0u, 12u),
                progress = 42,
                openedAt = 1_760_000_000_000L,
                revision = rev,
                base = rev,
                history = listOf(rev),
                passage = truePassage,
                pendingRelocate = true,
            )
            storage.savePlacesBatch(listOf(scratch to shifted), commit = true)
            val reloaded = requireNotNull(storage.place(scratch))
            assertEquals(truePassage, reloaded.passage)
            assertTrue(reloaded.pendingRelocate)
            assertEquals(4200, reloaded.portable.progressBps)
            assertEquals(4200, reloaded.portable.json().readLanPlace().progressBps)

            // 2. Opening with NativeBookSession.resumePlace relocates shifted offset back to exact 20.
            val (_, relocated) = session.resumePlace(scratch, reloaded)
            assertNotNull(relocated)
            assertEquals(20u, relocated!!.position.source)
            assertFalse(relocated.encodingMismatch)
            assertEquals(truePassage.excerpt, relocated.passage?.excerpt)

            // 3. Encoding mismatch resets safely to chapter start and flags encodingMismatch.
            val mismatch = reloaded.copy(
                passage = truePassage.copy(encoding = "GB18030"),
                pendingRelocate = true,
            )
            val (mismatchPos, mismatchReloc) = session.resumePlace(scratch, mismatch)
            assertNotNull(mismatchReloc)
            assertTrue(mismatchReloc!!.encodingMismatch)
            assertEquals(0, mismatchPos.offset)
            assertEquals(0u, mismatchReloc.position.source)
        } finally {
            storage.clearPlace(scratch, commit = true)
            scratch.directory.deleteRecursively()
        }
    }
}
