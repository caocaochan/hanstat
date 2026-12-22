package io.github.caocaochan.hanstat

import android.os.Bundle
import android.util.Base64
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeNotNull
import org.junit.Test
import java.io.File
import java.io.IOException
import java.util.UUID

/** Uses only per-test databases. The desktop test supplies temporary loopback ports and pinned certificates. */
class ProgressIntegrationTest {
    private fun postings(store: ProgressHistory) =
        JSONObject(store.request(JSONObject("""{"op":"status","lang":"en","postings":true}"""))).getInt("postings")

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val flags = Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP

    private fun listing(paths: List<String>, twice: Boolean = false): List<String> {
        var step = 0
        fun file(path: String) = JSONObject().put(".tag", "file").put("path_display", path)
        fun page(cursor: String?, vararg files: JSONObject) = 200 to JSONObject()
            .put("entries", JSONArray(files.toList())).put("has_more", cursor != null)
            .put("cursor", cursor).toString().encodeToByteArray()
        val reset = 409 to """{"error":{".tag":"reset"}}""".encodeToByteArray()
        val rows = DropboxSyncClient.listPages("/progress-v1", false) { url, body ->
            step++
            if (step == 1 || step == 3) {
                assertTrue(url.endsWith("/list_folder"))
                assertEquals("/progress-v1", body.getString("path"))
            } else {
                assertTrue(url.endsWith("/continue"))
                assertEquals(if (step == 2) "expired" else "fresh", body.getString("cursor"))
            }
            when (step) {
                1 -> page("expired", file("/progress-v1/stale.json"))
                2 -> reset
                3 -> page("fresh", file("/progress-v1/legacy.json"))
                4 -> if (twice) reset else page(null, *paths.map(::file).toTypedArray())
                else -> error("Unbounded relist")
            }
        }
        assertEquals(4, step)
        return rows.map { it.first }
    }

    @Test fun progressDropboxCursorReset() {
        val path = "/progress-v1/current.json"
        assertEquals(listOf("/progress-v1/legacy.json", path), listing(listOf(path)))
        assertTrue(runCatching { listing(emptyList(), twice = true) }.exceptionOrNull() is IOException)
        assertTrue(runCatching {
            DropboxSyncClient.listPages("/progress-v1", false) { _, _ ->
                200 to """{"entries":[],"has_more":true}""".encodeToByteArray()
            }
        }.exceptionOrNull() is IOException)
    }

    private fun seed(store: ProgressHistory) {
        store.event("lookup", "zh", "山", extra = JSONObject().put("occurrence", "phone"))
        store.event("save", "zh", "山")
        store.drain()
        assertNull(store.problem)
    }

    private fun verify(store: ProgressHistory, expected: Int) {
        val state = store.status("zh")
        assertEquals(1, state.getInt("sessions"))
        assertEquals(60000L, state.getLong("ms"))
        assertEquals(expected, state.getInt("lookups"))
        assertEquals(expected - 1, state.getInt("changes"))
        val lines = JSONObject(store.request(JSONObject("""{"op":"inspect","lang":"zh"}"""))).getString("lines")
        assertEquals(1, lines.lineSequence().filter { it.isNotBlank() }.count { JSONObject(it).getString("kind") == "save" })
    }

    @Test fun committedReaderSpans() {
        val name = "progress-reader-" + UUID.randomUUID()
        val root = File(context.cacheDir, name).also { check(it.mkdir()) }
        val text = "éA river flows."
        val entry = ReaderChapter("One", listOf(text))
        val imported = ImportedBook(root, "fixture.txt", ImportFormat.TXT, ImportOptions(), "River", "",
            BookLanguage.English, 1, emptyMap())
        imported.document.writeText(text)
        val book = PreviewLibrary.books.first().copy(id = imported.id, language = imported.language,
            chapters = listOf(entry), imported = imported)
        val turn = ForwardPageTarget()
        assertFalse(turn.measured(0, 1)) // restore
        turn.turn(ReaderPosition(0, 1), false)
        assertFalse(turn.measured(0, 1)) // backward
        turn.turn(ReaderPosition(0, 1), true)
        assertFalse(turn.measured(0, 8)) // seek superseded the turn
        assertFalse(turn.measured(0, 1))
        turn.turn(ReaderPosition(0, 1), true)
        assertTrue(turn.measured(0, 1))
        assertFalse(turn.measured(0, 1))
        val session = ReadingSessionRecord("one", book.id, book.title, false, 1, 1000, 61000, 60, 30, 1, lang = "en")
        try {
            ReadingStatsStore(context, name).use { stats ->
                ProgressHistory(context, stats, root).use { store ->
                    store.request(JSONObject("""{"op":"settings","detail":true}"""))
                    store.status("en")
                    fun submit(layout: ReaderLayout = ReaderLayout(), action: ProgressHistory.Commit = ProgressHistory.Commit.Page,
                               foreground: Boolean = true, peek: Boolean = false, paused: Boolean = false,
                               idle: Boolean = false, end: Int = 8, done: CompletedSpokenSentence? = null) =
                        store.span(book, session.id, 0, entry, 1, end, 2, layout, action, foreground, peek, paused, idle, done)
                    submit(foreground = false)
                    submit(peek = true)
                    submit(paused = true)
                    submit(idle = true)
                    submit(end = 0)
                    val audio = CompletedSpokenSentence(book.id, book.language, 2, 1.25, 0, 1, "A river")
                    submit(action = ProgressHistory.Commit.Audio)
                    submit(action = ProgressHistory.Commit.Audio, done = audio.copy(chapter = 1))
                    submit(action = ProgressHistory.Commit.Audio, done = audio, peek = true)
                    store.drain()
                    assertEquals(0, store.status("en").getInt("events"))
                    submit()
                    submit(ReaderLayout(spread = true))
                    submit(ReaderLayout(vertical = true))
                    submit(ReaderLayout(continuousScroll = true), ProgressHistory.Commit.Scroll)
                    submit(ReaderLayout(visualNovel = true), ProgressHistory.Commit.Slide)
                    submit(action = ProgressHistory.Commit.Audio, done = audio)
                    store.drain()
                    assertNull(store.problem)
                    val pending = store.status("en")
                    assertEquals(6, pending.getInt("unlinked"))
                    assertEquals(0, postings(store))
                }
                stats.upsertSession(session)
                ProgressHistory(context, stats, root).use { store ->
                    store.reconcileNow()
                    val state = store.status("en")
                    assertEquals(0, state.getInt("unlinked"))
                    assertTrue(postings(store) > 0)
                    assertEquals(60000, state.getInt("ms"))
                    val lines = JSONObject(store.request(JSONObject("""{"op":"inspect","lang":"en"}"""))).getString("lines")
                    val spans = lines.lineSequence().filter { it.isNotBlank() }.map { JSONObject(it) }
                        .filter { it.getString("kind") == "span" }.map { it.getJSONObject("extra") }.toList()
                    assertEquals(6, spans.size)
                    assertTrue(spans.all { it.getInt("start") == 2 && it.getInt("end") == 9 })
                    assertEquals(1250, spans.single { it.getString("reason") == "audio" }.getInt("duration"))
                    store.request(JSONObject("""{"op":"erase","session":"one"}"""))
                    assertEquals(0, postings(store))
                    assertEquals(listOf(session), stats.allSessions())
                }
            }
        } finally {
            context.deleteDatabase(name)
            root.deleteRecursively()
        }
    }

    @Test fun pairedClients() {
        val arg = InstrumentationRegistry.getArguments().getString("fixture")
        assumeNotNull(arg)
        val fixture = JSONObject(Base64.decode(requireNotNull(arg), flags).decodeToString())
        val peers = fixture.getJSONArray("peers")
        val name = "progress-pair-" + UUID.randomUUID()
        val root = File(context.cacheDir, name).also { check(it.mkdir()) }
        val lan = File(root, "lan").also { check(it.mkdir()) }
        val cloud = File(root, "cloud").also { check(it.mkdir()) }
        try {
            ReadingStatsStore(context, name).use { stats ->
                ProgressHistory(context, stats, lan).use(::seed)
                repeat(8) { round ->
                    val peer = peers.getJSONObject(round)
                    val pin = peer.getString("pin").chunked(2).map { it.toInt(16).toByte() }.toByteArray()
                    ProgressHistory(context, stats, lan).use { store ->
                        LanClient("127.0.0.1", peer.getInt("port"), pin, peer.getString("token")).use { client ->
                            val manifest = client.connect()
                            assertNull(manifest.persistent)
                            val session = manifest.sessions.single()
                            val mask = LanPeerSyncPrefs(progress = listOf(0, 12, 12, 1, 1, 1, 1, 8)[round]).progressMask()
                            val proposal = LanProposal(emptyList(), emptyList(), downloadSessions = true, progress = mask)
                            if (round == 0) assertFalse(proposal.json().has("progress"))
                            val plan = client.confirm(proposal)
                            assertTrue(plan.downloadSessions)
                            assertEquals(listOf(0, 4, 4, 1, 1, 1, 1, 8)[round], plan.progress)
                            if (plan.progress != 0) client.exchangeProgress(plan.progress, store)
                            val merged = stats.mergeSessions(listOf(ReadingSessionRecord(
                                session.id, session.bookId, session.bookTitle, session.korean, session.dayEpoch,
                                session.startedSecs * 1000, session.endedSecs * 1000, session.readSecs,
                                session.readChars.toInt(), session.pageTurns,
                            )))
                            store.reconcileNow()
                            client.downloaded(LanReceipt(emptyList(), emptyList(), emptyList(), sessions = merged))
                            assertTrue(client.finish(plan).errors.isEmpty())
                        }
                        verify(store, if (round == 0) 1 else 2)
                        fun goals(offset: Int, known: Int) = JSONObject(store.request(JSONObject()
                            .put("op", "goals").put("lang", "zh").put("today", 20000 + offset)
                            .put("clock", JSONObject().put("at", (20000L + offset) * 86400000 + 1))
                            .put("known", known)))
                        val vocabulary = JSONObject(store.request(JSONObject().put("op","lexicon")
                            .put("lang","zh").put("today",20006).put("days",7)))
                        assertEquals(round == 7, vocabulary.toString().contains("閱讀"))
                        if (round == 7) {
                            assertEquals("[1,0,1,0,0,0]",vocabulary.getJSONArray("stock").toString())
                            assertTrue(vocabulary.toString().contains("+1 first +1 recovered -1 lost"))
                        }
                        if (round < 3) assertTrue(goals(0, 4900).objects("rows").isEmpty())
                        if (round == 3) {
                            goals(0, 5010)
                            goals(2, 5350)
                        }
                        if (round >= 5) {
                            // The achievement earned on the desktop is here once, and is not announced again.
                            val book = io.github.caocaochan.hanstat.readerbridge.ShelfBook("a".repeat(64), "山", "", "", null, false, emptyList(),
                                20000, null, "", null, File(lan, "none").path, File(lan, "none.bin").path)
                            val shelf = io.github.caocaochan.hanstat.readerbridge.ProgressShelf(lan.path, listOf(book), "zh",
                                io.github.caocaochan.hanstat.readerbridge.VocabMatcher(VocabularyState().toSnapshotInput(AnkiCardSnapshot())))
                            fun ask(op: String) = JSONObject(shelf.request(lan.path, JSONObject().put("op", op).put("lang", "zh").put("tab", "Achievements")
                                .put("today", 20011).put("announce", true).put("clock", JSONObject().put("at", 20011L * 86400000)).toString()))
                            val checked = ask("awards")
                            assertTrue(checked.toString(), checked.getBoolean("on") && checked.getInt("kept") == 0 && !checked.has("say"))
                            assertTrue(ask("lexicon").toString().contains("1 of 29 tiers · 10 points"))
                            shelf.destroy()
                            val rows = goals(11, 5500).objects("rows")
                            val weekly = rows.single { it.getJSONObject("definition").getInt("target") == 420 }
                            assertEquals("480 minutes", weekly.getJSONObject("labels").getString("target"))
                            assertEquals(3, rows.single { it.getString("title") == "Annual language plan" }.objects("children").size)
                            assertTrue(rows.any { it.getJSONObject("definition").getInt("target") == 5 })
                            if (round == 5) {
                                assertEquals("Paused",weekly.getString("status"))
                                val cmd = JSONObject().put("op","goals").put("lang","zh").put("known",5500)
                                    .put("today",20011).put("clock",JSONObject().put("at",20011L*86400000))
                                store.request(cmd.put("action","resume").put("id",weekly.getString("id")))
                                val chain = rows.single { it.getJSONObject("definition").getInt("target") == 6500 }
                                val draft = JSONObject().put("metric","Vocabulary").put("scope","language")
                                    .put("books",org.json.JSONArray()).put("start","2024-10-07").put("target",6500)
                                    .put("deadline","2024-11-07").put("options",JSONObject().put("steps","5900@2024-10-25"))
                                store.request(cmd.put("action","edit").put("id",chain.getString("id"))
                                    .put("effective","2024-10-15").put("draft",draft))
                            } else assertEquals("Active",weekly.getString("status"))
                        }
                        if (round == 4) {
                            val state = goals(3, 5300)
                            val rows = state.objects("rows")
                            assertEquals(4, rows.size)
                            assertEquals(state.getString("selected"), rows.single { it.getBoolean("pinned") }.getString("id"))
                            assertEquals("early", rows.single { it.getString("status") == "Completed" }
                                .getJSONObject("evaluation").getString("timing"))
                            assertEquals(1, rows.count { it.getString("status") == "Missed" })
                        }
                    }
                }
                val files = fixture.getJSONObject("files")
                val reply = JSONObject()
                repeat(2) { round ->
                    ProgressHistory(context, stats, cloud).use { store ->
                        store.reconcileNow()
                        if (round == 0) seed(store)
                        store.syncPages(4, listing(files.keys().asSequence().toList()),
                            { path -> files.getString(path).encodeToByteArray() },
                            { path, bytes ->
                                assertFalse(files.has(path))
                                files.put(path, bytes.decodeToString())
                                reply.put(path, bytes.decodeToString())
                            })
                        verify(store, 2)
                    }
                }
                assertEquals(1, stats.allSessions().size)
                instrumentation.sendStatus(2, Bundle().apply {
                    putString("progressPages", Base64.encodeToString(reply.toString().encodeToByteArray(), flags))
                })
            }
        } finally {
            context.deleteDatabase(name)
            root.deleteRecursively()
        }
    }
}
