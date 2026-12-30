package io.github.caocaochan.hanstat

import android.content.ContentValues
import android.database.MatrixCursor
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.util.UUID

class VocabularyHistoryTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val ctx = inst.targetContext
    @Test fun providerCapabilities() {
        var unavailable = false
        val adapter = AnkiDroidStore(ctx, object : AnkiContentGateway {
            override fun query(uri: Uri, projection: Array<String>?, selection: String?): MatrixCursor? {
                if (unavailable) return null
                if (uri.lastPathSegment == "decks") return MatrixCursor(checkNotNull(projection))
                check(uri.lastPathSegment == "notes" && selection != null)
                check("Books" in selection && "-is:suspended" in selection)
                // As AnkiDroid does: null when the search finds nothing.
                if ("prop:ivl>=21" !in selection) return null
                return MatrixCursor(checkNotNull(projection)).apply { addRow(arrayOf<Any>(1L,"skip\u001f閱讀","skip")) }
            }
            override fun insert(uri: Uri, values: ContentValues): Uri = error("read only")
            override fun update(uri: Uri, values: ContentValues): Int = error("read only")
        })
        val source = AnkiSource(listOf(AnkiDeckInfo(1,"Books")), listOf(AnkiScanNoteType(1,"Basic",listOf("Word"))))
        val config = AnkiDroidConfig(sources = mapOf("zh" to source, "ja" to AnkiSource()))
        val models = listOf(AnkiModelInfo(1,"Basic",listOf("Skip","Word")))
        val snapshot = adapter.providerSnapshot(config,models)
        assertEquals(AnkiStatusWords(matureWords = listOf("閱讀")),snapshot["zh"])
        assertEquals(setOf("zh"),snapshot.byLang.keys)
        assertTrue(runCatching { adapter.providerSnapshot(config,emptyList()) }.isFailure)
        unavailable = true
        assertTrue(runCatching { adapter.providerSnapshot(config,models) }.isFailure)
    }

    /** The word-forms setting: on by default, kept, read under its old name, and what the reader goes by. */
    @Test fun formsOfKnownWords() {
        val files = File(ctx.cacheDir, "word-forms-" + UUID.randomUUID())
        val isolated = object : android.content.ContextWrapper(ctx) {
            override fun getFilesDir() = files
        }
        try {
            val store = VocabularyStore(isolated)
            assertTrue(store.load().matchWordForms)
            val text = "They went home, then go again."
            fun unknown(state: VocabularyState) = io.github.caocaochan.hanstat.readerbridge.VocabMatcher(state.toSnapshotInput(AnkiCardSnapshot()))
                .highlightChapter(text, "en", 1u).map { text.substring(it.start.toInt(), it.end.toInt()) }
            val on = unknown(store.setWordKnown("go", "en", true))
            assertFalse("went" in on || "go" in on)
            val off = unknown(store.setMatchingRules(true, false))
            assertTrue("went" in off && "go" !in off)
            assertFalse(VocabularyStore(isolated).load().matchWordForms)
            val state = File(files, "vocabulary/state.json")
            val json = JSONObject(state.readText())
            json.remove("matchWordForms")
            state.writeText(json.put("matchKoreanForms", false).toString())
            assertFalse(store.load().matchWordForms)
        } finally { files.deleteRecursively() }
        val group = DictionaryLookupGroup("뽀뽀하다", matchedLength = 4, readings = emptyList(), freqs = emptyList(), senses = emptyList(), form = "뽀뽀했다")
        assertEquals("뽀뽀하다", group.knownWord(true))
        assertEquals("뽀뽀했다", group.knownWord(false))
    }

    /** AnkiDroid can read the clips `{audio}` and `{sentence-audio}` make, and no two words share one. */
    @Test fun ankiAudioClipsReachAnkiDroid() {
        val store = AnkiDroidStore(ctx)
        val config = ReadAloudConfig()
        fun clip(word: String, azure: Boolean) = wordAudioClip(ctx.filesDir, config, BookLanguage.Simplified, word, azure)
        val word = "测试" + UUID.randomUUID()
        val files = listOf(clip(word, true), clip(word, false), File(ctx.cacheDir, "anki-audio/$word.mp3"))
        assertEquals(listOf("mp3", "wav", "mp3"), files.map { it.extension })
        try {
            for (file in files) {
                file.parentFile!!.mkdirs()
                file.writeText(file.name)
                val read = ctx.contentResolver.openInputStream(store.mediaFileUri(file))!!.use { it.readBytes() }
                assertEquals(file.name, read.decodeToString())
            }
        } finally {
            files.forEach { it.delete() }
        }
        // Java's String.hashCode, which named them before, is the same for these.
        assertEquals("部位".hashCode(), "返点".hashCode())
        assertEquals(3, setOf(clip("部位", true), clip("返点", true), clip("退步", true)).size)
    }

    /** One choice for all languages is divided once, kept, and read per language. */
    @Test fun ankiSourcesByLanguage() {
        val root = File(ctx.cacheDir, "anki-sources-" + UUID.randomUUID()).also { check(it.mkdirs()) }
        val prefsName = "anki-sources-" + UUID.randomUUID()
        val isolated = object : android.content.ContextWrapper(ctx) {
            override fun getFilesDir(): File = root
            override fun getSharedPreferences(name: String, mode: Int) = ctx.getSharedPreferences(prefsName, mode)
        }
        val notes = mapOf(
            "中文" to listOf("印度\u001fYìndù", "可惜\u001fkěxī"),
            "日本語" to listOf("食べる\u001fto eat", "学生\u001fがくせい"),
        )
        try {
            val store = AnkiDroidStore(isolated, object : AnkiContentGateway {
                override fun query(uri: Uri, projection: Array<String>?, selection: String?): MatrixCursor? =
                    MatrixCursor(arrayOf("mid", "flds", "sfld")).apply {
                        val status = "is:" in selection.orEmpty()
                        if (!status || "prop:ivl>=21" in selection.orEmpty()) {
                            notes.filterKeys { "deck:\"$it\"" in selection.orEmpty() }.values.flatten()
                                .forEach { addRow(arrayOf<Any>(1L, it, it.substringBefore('\u001f'))) }
                        }
                    }.takeIf { it.count > 0 || uri.lastPathSegment != "notes" } // AnkiDroid: null for no notes
                override fun insert(uri: Uri, values: ContentValues): Uri = error("read only")
                override fun update(uri: Uri, values: ContentValues): Int = error("read only")
            })
            // The last deck has no notes of its own.
            val decks = listOf(AnkiDeckInfo(1, "中文"), AnkiDeckInfo(2, "日本語"), AnkiDeckInfo(3, "Empty"))
            val models = listOf(AnkiModelInfo(1, "Basic", listOf("Word", "Note")))
            val sources = checkNotNull(store.sortSources(AnkiDroidConfig(), decks, models))
            assertEquals(mapOf("zh" to AnkiSource(decks.take(1)), "ja" to AnkiSource(decks.slice(1..1))), sources)
            store.saveConfig(AnkiDroidConfig(sources = sources))
            assertEquals(sources, store.loadConfig().sources)

            val snapshot = store.syncCardStatuses(store.loadConfig(), models)
            assertEquals(listOf("印度", "可惜"), snapshot["zh"].matureWords)
            assertEquals(listOf("食べる", "学生"), snapshot["ja"].matureWords)
            assertEquals(snapshot, store.loadCachedSnapshot())
            // Statuses saved without languages are read again, not counted for all.
            File(root, "vocabulary/anki_snapshot.json").writeText("""{"new":[],"learning":[],"young":[],"mature":["印度"]}""")
            assertEquals(AnkiCardSnapshot(outdated = true), store.loadCachedSnapshot())
        } finally {
            root.deleteRecursively()
            ctx.deleteSharedPreferences(prefsName)
        }
    }

    @Test fun normalizedReviewReplay() {
        val id = "pr-vocab-" + UUID.randomUUID()
        val dir = File(ctx.cacheDir, id).also { check(it.mkdir()) }
        val chart = try {
            ReadingStatsStore(ctx, id).use { stats ->
                ProgressHistory(ctx, stats, dir).use { store ->
                    fun command(action: String) = JSONObject().put("op","reviews").put("action",action)
                        .put("lang","zh").put("clock",JSONObject().put("at",1736640000000L))
                    var file = """{
    "version":1,"lang":"zh","identity":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","fingerprint":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    "scanned":1736640000000,"threshold":35.0,"suspended":false,
    "cards":[
     {"id":1,"note":10,"deck":"Books","words":{"阅读":"閱讀"},"status":"Mature","filtered":false,"suspended":false},
     {"id":2,"note":10,"deck":"Books","words":{"阅读":"閱讀"},"status":"New","filtered":true,"suspended":false},
     {"id":3,"note":11,"deck":"Books","words":{"雪":"雪"},"status":"Mature","filtered":false,"suspended":true}
    ],
    "reviews":[{"id":1728000000001,"card":1,"rating":3,"interval":1,"previous":0,"kind":0,"duration":2000,"day":20000,"anki_day":19999},{"id":1728086400001,"card":1,"rating":4,"interval":30,"previous":1,"kind":1,"duration":2000,"day":20001,"anki_day":null},{"id":1728172800001,"card":1,"rating":1,"interval":-60,"previous":30,"kind":1,"duration":2000,"day":20002,"anki_day":null},{"id":1728259200001,"card":1,"rating":3,"interval":24,"previous":-60,"kind":2,"duration":2000,"day":20003,"anki_day":null},{"id":1728345600001,"card":2,"rating":0,"interval":60,"previous":0,"kind":4,"duration":2000,"day":20004,"anki_day":null},{"id":1728432000001,"card":3,"rating":3,"interval":28,"previous":2,"kind":1,"duration":2000,"day":20005,"anki_day":null}]
}"""
                    repeat(3) { i ->
                        val p = JSONObject(store.request(command("stage").put("file",file)))
                        assertEquals(3,p.getInt("cards"))
                        val result = JSONObject(store.request(command("commit").put("token",p.getString("token"))))
                        assertEquals(i > 0,result.optBoolean("duplicate"))
                        file = JSONObject(store.request(command("export").put("identity",p.getString("identity")))).getString("file")
                    }
                    val q = JSONObject().put("op","lexicon").put("lang","zh").put("today",20006).put("days",7)
                    val chart = JSONObject(store.request(q))
                    assertEquals("[1,0,0,0,0,0]",chart.getJSONArray("stock").toString())
                    assertTrue(chart.toString().contains("+1 first +1 recovered -1 lost"))
                    val timeline = JSONObject(store.request(q.put("word","阅读")))
                    assertTrue(timeline.toString().contains("閱讀"))
                    q.remove("word")
                    val cohorts = JSONObject(store.request(q.put("tab","Cohorts").put("today",20102).put("outcome","Recovered")))
                    assertTrue(cohorts.objects("rows").flatMap { it.objects("buttons") }
                        .any { it.getString("label") == "90d 1/1" })
                    val activity = JSONObject(store.request(q.put("tab","Anki Today").put("end",20001)))
                    assertTrue(activity.toString().contains("1 completed"))
                    listOf(chart, timeline, cohorts, activity)
                }
            }
        } finally {
            ctx.deleteDatabase(id)
            dir.deleteRecursively()
        }
        if (InstrumentationRegistry.getArguments().getString("vocabularyPreview") != "true") return
        show(chart.mapIndexed { i, page -> Page(page, if (i % 3 == 0) Appearance.Dark else Appearance.Light,
            listOf(1f, 1.3f, 1.15f, 1f)[i], i == 3) })
    }

    /** Real books, analysed on the device, through the same calls the app makes. */
    @Test fun librarySections() {
        val id = "pr-books-" + UUID.randomUUID()
        val dir = File(ctx.cacheDir, id).also { check(it.mkdir()) }
        val today = 20100
        val easy = listOf("今天早上我们一起去学校。", "朋友说今天的天气很好。", "我喜欢在家里看书和喝茶。", "妈妈在厨房里准备晚饭。")
        val light = listOf("我们看见远处的灯塔。")
        val hard = listOf("量子纠缠违背了直觉。", "微分方程描述了扰动的传播。", "拓扑相变无需对称破缺。")
        val texts = listOf(
            "海边的灯塔" to easy * 60 + light * 30, "远航" to easy * 60 + light * 45, "山中来信" to easy * 70 + light * 20,
            "平常日子" to easy * 80, "无序之书" to easy * 20 + hard * 60)
        val unknown = setOf("灯塔", "量子", "纠缠", "违背", "直觉", "微分", "方程", "微分方程", "扰动", "传播", "拓扑", "相变", "对称", "破缺", "无需")
        val pages = try {
            ReadingStatsStore(ctx, id).use { stats ->
                ProgressHistory(ctx, stats, dir).use { store ->
                    fun matcher(known: List<String>) = io.github.caocaochan.hanstat.readerbridge.VocabMatcher(
                        VocabularyState(markedKnownByLang = mapOf("zh" to known)).toSnapshotInput(AnkiCardSnapshot()))
                    val none = matcher(emptyList())
                    val books = texts.mapIndexed { i, (title, lines) ->
                        val file = File(dir, "$i.txt").apply { writeText(lines.joinToString("\n")) }
                        val profile = File(dir, "$i.bin")
                        val book = io.github.caocaochan.hanstat.readerbridge.ReaderBook.open(file.path,
                            ImportOptions().encoding.native, ImportOptions().language.native)
                        try {
                            io.github.caocaochan.hanstat.readerbridge.buildAndSaveBookProfile(book, none, profile.path, "zh")
                        } finally { book.destroy() }
                        io.github.caocaochan.hanstat.readerbridge.ShelfBook("$i", title, "林一", if (i < 2) "海边" else "",
                            if (i < 2) (i + 1) * 10 else null, false, false, emptyList(), if (i == 0) today - 1 else null, null, "jieba", null,
                            file.path, profile.path)
                    }
                    val all = books.flatMap { b ->
                        val words = io.github.caocaochan.hanstat.readerbridge.previewMarkRead(b.profile, none, 100u, 1u).selectedWords
                        words.filterNot { it in unknown }
                    }.distinct()
                    fun scan(day: Int, words: List<String>) = store.request(JSONObject().put("op", "scan").put("lang", "zh")
                        .put("source", "manual").put("fold", true).put("clock", JSONObject().put("at", day * 86400000L + 1))
                        .put("groups", org.json.JSONArray().put(JSONObject().put("status", "Listed").put("words", org.json.JSONArray(words)))))
                    scan(today - 30, all)
                    val start = (today - 6) * 86400000L + 36000000L
                    stats.upsertSession(ReadingSessionRecord("s", "0", "海边的灯塔", false, today - 6L, start, start + 600000, 600, 1500, 1))
                    store.reconcileNow()
                    scan(today - 5, all + "灯塔")
                    val shelf = io.github.caocaochan.hanstat.readerbridge.ProgressShelf(dir.path, books, "zh", matcher(all + "灯塔"))
                    fun page(vararg q: Pair<String, Any>): JSONObject {
                        val query = JSONObject().put("op", "lexicon").put("lang", "zh").put("today", today)
                        q.forEach { query.put(it.first, it.second) }
                        assertEquals("shelf", JSONObject(store.request(query)).optString("need"))
                        return JSONObject(shelf.request(dir.path, query.toString()))
                    }
                    val coverage = page("tab" to "Coverage")
                    val text = coverage.toString()
                    assertTrue(text, text.contains("海边的灯塔") && text.contains("5 of 5 books comparable"))
                    val unlocked = page("tab" to "Unlocked", "whole" to 99, "density" to 1000)
                    assertTrue(unlocked.toString(), unlocked.objects("rows").any { it.optString("cover") == "1" })
                    assertFalse(unlocked.objects("rows").any { it.optString("cover") == "4" })
                    val prepare = page("tab" to "Prepare", "book" to "4", "target" to 95, "others" to true)
                    assertTrue(prepare.toString().contains("to reach 95%"))
                    val transfer = page("tab" to "Transfer", "book" to "0")
                    assertTrue(transfer.toString(), transfer.toString().contains("灯塔"))
                    listOf(coverage, unlocked, prepare, transfer)
                }
            }
        } finally {
            ctx.deleteDatabase(id)
            dir.deleteRecursively()
        }
        if (InstrumentationRegistry.getArguments().getString("bookPreview") != "true") return
        show(pages.mapIndexed { i, page -> Page(page, if (i % 2 == 0) Appearance.Dark else Appearance.Light,
            if (i == 2) 1.3f else 1f, false) })
    }
    /** Pace, lookups, difficult words, learning, comfort and rereads, through the reader's own calls. */
    @Test fun readingAnalysis() {
        val id = "pr-reading-" + UUID.randomUUID()
        val dir = File(ctx.cacheDir, id).also { check(it.mkdir()) }
        val today = 20100
        val lines = listOf("海边的老灯塔每天晚上都会亮起来。", "妈妈在厨房里准备晚饭。", "他用罗盘找到了回家的路。",
            "朋友说今天的天气很好。", "渔船慢慢地离开了港口。", "我喜欢在家里看书和喝茶。")
        val pages = try {
            ReadingStatsStore(ctx, id).use { stats ->
                ProgressHistory(ctx, stats, dir).use { store ->
                    fun matcher(known: List<String>) = io.github.caocaochan.hanstat.readerbridge.VocabMatcher(
                        VocabularyState(markedKnownByLang = mapOf("zh" to known)).toSnapshotInput(AnkiCardSnapshot()))
                    val none = matcher(emptyList())
                    val cutter = io.github.caocaochan.hanstat.readerbridge.ChineseCutter(none, null, false)
                    store.cutter = { cutter }
                    val titles = listOf("海边的灯塔", "远航", "山中来信", "平常日子")
                    val imported = titles.mapIndexed { i, title ->
                        val folder = File(dir, "$i").also { check(it.mkdir()) }
                        File(folder, "book.txt").writeText(List(120) { lines[it % lines.size] }.joinToString("\n"))
                        ImportedBook(folder, "$i.txt", ImportFormat.TXT, ImportOptions(), title, "林一", BookLanguage.Simplified, 1, emptyMap())
                    }
                    val shelfBooks = imported.map { b ->
                        val profile = File(b.directory, "p.bin")
                        val book = b.open()
                        try { io.github.caocaochan.hanstat.readerbridge.buildAndSaveBookProfile(book, none, profile.path, "zh") }
                        finally { book.destroy() }
                        io.github.caocaochan.hanstat.readerbridge.ShelfBook(b.id, b.title, b.author, "", null, false, false, emptyList(),
                            null, null, "jieba", null, b.document.path, profile.path)
                    }
                    val hard = setOf("罗盘", "渔船", "灯塔", "老灯塔", "港口")
                    val all = io.github.caocaochan.hanstat.readerbridge.previewMarkRead(shelfBooks[0].profile, none, 100u, 1u)
                        .selectedWords.filterNot { it in hard }
                    fun ask(vararg q: Pair<String, Any>) = store.request(JSONObject().put("lang", "zh").apply { q.forEach { put(it.first, it.second) } })
                        .let { if (it == "null") JSONObject() else JSONObject(it) }
                    fun at(day: Int, minute: Int) = JSONObject().put("at", day * 86400000L + 36000000L + minute * 60000L).put("offset", 0).put("hour", 0)
                    fun scan(day: Int, words: List<String>) = ask("op" to "scan", "source" to "manual", "fold" to true, "clock" to at(day, 0),
                        "groups" to org.json.JSONArray().put(JSONObject().put("status", "Listed").put("words", org.json.JSONArray(words))))
                    store.request(JSONObject().put("op", "settings").put("detail", true))
                    store.status("zh")
                    assertTrue(store.detailed)

                    // A page crosses paragraphs. Each is one row at its own place, and the units add up.
                    val library = imported[0].libraryEntry(0)
                    val reader = imported[0].open()
                    val entry = try { NativeBookSession(reader).chapter("", 0) } finally { reader.destroy() }
                    val text = checkNotNull(entry.source).original
                    val from = text.indexOf("妈妈") + 2
                    val to = text.indexOf("天气")
                    store.span(library, "live", 0, entry, from, to, 41, ReaderLayout(), ProgressHistory.Commit.Page, true, false, false, false)
                    store.event("watch", "zh", "", library.id, "live")
                    store.drain()
                    val spans = File(dir, "progress.sqlite").let { db ->
                        android.database.sqlite.SQLiteDatabase.openDatabase(db.path, null, android.database.sqlite.SQLiteDatabase.OPEN_READONLY).use { d ->
                            d.rawQuery("SELECT payload FROM events WHERE kind='span' ORDER BY rowid", null).use { c ->
                                buildList { while (c.moveToNext()) add(JSONObject(c.getString(0)).getJSONObject("extra")) } }
                        }
                    }
                    assertEquals(spans.toString(), listOf(1, 2, 3), spans.map { it.getInt("paragraph") })
                    assertEquals(listOf(6, 0, 0), spans.map { it.getInt("start") })
                    assertEquals(41, spans.sumOf { it.getInt("units") })
                    assertEquals(2 to 6, store.place(entry, text.indexOf("罗盘")))
                    val passage = Passages().use { it.at(imported[0], JSONObject().put("chapter", 0).put("paragraph", 2).put("offset", 6)) }
                    assertEquals("他用罗盘找到了回家的路。", passage.sentence)

                    // The words of an earlier day mark only what was unknown then.
                    scan(today - 60, all)
                    var n = 0
                    fun sit(day: Int, book: Int, minutes: Int, units: Int, looks: List<Triple<String, Int, Int>>, count: Int = 60, watched: Boolean = true) {
                        val session = "s${n++}"
                        fun event(kind: String, clock: JSONObject, word: String = "", extra: JSONObject = JSONObject()) =
                            ask("op" to "event", "kind" to kind, "book" to imported[book].id, "session" to session, "word" to word, "clock" to clock, "extra" to extra)
                        val shift = (n % 8) * 60
                        val start = at(day, shift).getLong("at")
                        if (watched) event("watch", at(day, shift))
                        looks.forEachIndexed { i, (word, paragraph, offset) ->
                            val mark = JSONObject().put("occurrence", "$session.$i")
                            event("lookup", at(day, shift + 1 + i), word, JSONObject(mark.toString()).put("chapter", 0).put("paragraph", paragraph)
                                .put("start", offset).put("end", offset + 6))
                            event("close", at(day, shift + 1 + i), word, mark.put("duration", 9000))
                        }
                        for (p in 0 until count) io.github.caocaochan.hanstat.readerbridge.progressSpan(dir.path, JSONObject().put("op", "event").put("kind", "span")
                            .put("clock", at(day, shift + minutes)).put("lang", "zh").put("session", session).put("book", imported[book].id)
                            .put("extra", JSONObject().put("chapter", 0).put("paragraph", p).put("start", 0).put("units", units / count)
                                .put("duration", 0).put("reason", "read")).toString(), lines[p % lines.size], cutter)
                        stats.upsertSession(ReadingSessionRecord(session, imported[book].id, titles[book], false, day.toLong(), start,
                            start + minutes * 60000L, minutes * 60, units, 9))
                    }
                    val compass = Triple("罗盘", 2, 6)
                    val boat = Triple("渔船", 4, 0)
                    val tower = Triple("老灯塔", 0, 9)
                    sit(today - 50, 0, 30, 6000, listOf(compass, boat, tower, compass.copy(second = 8)))
                    sit(today - 48, 0, 25, 5000, listOf(compass, boat), watched = false)
                    for (i in 0 until 16) sit(today - 34 + i * 2, i % 4, 20, 3600 + i * 120,
                        if (i % 3 == 0) listOf(compass, boat) else if (i % 3 == 1) listOf(compass) else emptyList())
                    scan(today - 10, all + listOf("老灯塔", "灯塔"))
                    sit(today - 2, 0, 20, 6000, listOf(compass))
                    kotlinx.coroutines.runBlocking { store.reconcileNow() }
                    val shelf = io.github.caocaochan.hanstat.readerbridge.ProgressShelf(dir.path, shelfBooks, "zh", matcher(all + listOf("老灯塔", "灯塔")))
                    fun page(vararg q: Pair<String, Any>): JSONObject {
                        val query = JSONObject().put("op", "lexicon").put("lang", "zh").put("today", today)
                        q.forEach { query.put(it.first, it.second) }
                        val first = JSONObject(store.request(query))
                        if (first.optString("need") != "shelf") return first
                        query.remove("command")
                        return JSONObject(shelf.request(dir.path, query.toString()))
                    }
                    fun JSONObject.has(vararg parts: String) = parts.forEach { assertTrue("$it in ${toString().takeLast(3000)}", toString().contains(it)) }
                    val pace = page("tab" to "Pace").also { it.has("CPM") }
                    val lookups = page("tab" to "Lookups").also { it.has("per 1,000", "recorded sessions had no lookup") }
                    val words = page("tab" to "Difficult words").also { it.has("罗盘 · ", "渔船 · ") }
                    val word = page("tab" to "Difficult words", "open" to "罗盘").also { it.has("Mark known", "Add as example", "looked up") }
                    val learned = page("tab" to "Learned").also { it.has("Marked known by you") }
                    val comfort = page("tab" to "Comfort").also { it.has("known") }
                    val passes = page("tab" to "Rereads", "book" to "0").also { it.has("Pass 1", "Highlight words I didn’t know then") }
                    val overlay = passes.objects("rows").flatMap { it.objects("buttons") }.first { it.optString("action") == "overlay" }
                    val then = ask("op" to "known_at", "at" to overlay.getLong("at"), "today" to today).getJSONArray("words")
                    val known = List(then.length(), then::getString)
                    assertFalse(known.toString(), "老灯塔" in known || "灯塔" in known)
                    fun marks(words: List<String>) = cutter.highlight(matcher(words), text, 1u).map { text.substring(it.start.toInt(), it.end.toInt()) }.toSet()
                    val before = marks(known)
                    val now = marks(all + listOf("老灯塔", "灯塔"))
                    assertTrue("$before $now", before.any { "灯塔" in it } && now.none { "灯塔" in it } && "罗盘" in now)

                    // Lists, mining, books and a path that repeats what was learned.
                    val chars = page("tab" to "Characters").also { it.has("matrix", "Set as a goal") }
                    val char = page("tab" to "Characters", "open" to "char:海").also { it.has("海边") }
                    val levels = page("tab" to "Levels", "cumulative" to "no").also { it.has("HSK", "picks") }
                    val list = File(dir, "list.txt").also { it.writeText(all.withIndex().joinToString("\n") { (i, w) -> "$w\t${i + 1}" } + "\n罗盘\t900", Charsets.UTF_16LE) }
                    page("tab" to "Frequency", "command" to JSONObject().put("do", "ranks").put("name", "list.txt").put("path", list.path).put("clock", at(today, 900)))
                        .has("Use this list")
                    val ranks = page("tab" to "Frequency", "command" to JSONObject().put("do", "ranks_keep").put("clock", at(today, 901))).also { it.has("list.txt") }
                    fun mined(kind: String, minute: Int, word: String, book: String, extra: JSONObject = JSONObject()) =
                        ask("op" to "event", "kind" to kind, "book" to book, "word" to word, "clock" to at(today - 9, minute), "extra" to extra)
                    mined("save", 1, "罗盘", imported[0].id)
                    mined("card", 2, "罗盘", "", JSONObject().put("note", 71).put("dict", "Test dictionary"))
                    mined("card", 3, "渔船", imported[1].id, JSONObject().put("note", 72))
                    mined("attempt", 4, "渔船", imported[1].id, JSONObject().put("reason", "exists"))
                    scan(today - 1, all + listOf("老灯塔", "灯塔", "罗盘"))
                    val mining = page("tab" to "Mining", "follow" to 0).also { it.has("2 cards for 2 words", "1 not made because the note exists", "Looked up") }
                    page("tab" to "Mining", "mined_by" to "Dictionary", "follow" to 0).has("Test dictionary")
                    val books = page("tab" to "Productive books", "book_least" to 30).also { it.has("New words an hour", "海边的灯塔") }
                    page("tab" to "Productive books", "book_least" to 30, "open" to "made:0").has("罗盘")
                    val pair = page("tab" to "Productive books", "compare" to "0", "open" to "pair:1").also { it.has("远航", "an hour") }
                    val order = listOf("0", "1", "2", "3")
                    val again = page("tab" to "Reinforce", "again_floor" to 80, "plan" to JSONObject().put("order", org.json.JSONArray(order)).put("started", 1))
                        .also { it.has("recently learned words appear", "path_order", "started, stays first") }
                    val use = again.objects("rows").flatMap { it.objects("buttons") }.first { it.optString("action") == "path_order" }
                    assertEquals(order.toSet(), use.strings("order").toSet())
                    val zh = BookLanguage.Simplified
                    val plan = ReadingPathPlanPrefs().withOrder("zh", use.strings("order"), ReadingPathOrder(use.getInt("days"), use.getInt("floor"), 5))
                    assertEquals(60, plan.reinforced(zh)?.days)
                    assertNull("An order made by hand is no strategy", plan.withManualOrder(zh, order).reinforced(zh))
                    // The same history as days, records, a recap and achievements.
                    val tracker = ReadingTrackerSettings(dailyGoalMinutes = 20).progressTracker()
                    fun journal(tab: String, vararg q: Pair<String, Any>) = localTimes(page("tab" to tab, "tracker" to tracker, *q))
                    val year = journal("Calendar").also { it.has("daily goal met on", "calendar") }
                    val month = journal("Calendar", "cal_zoom" to "Month", "heat_by" to "Volume")
                    val day = journal("Calendar", "day" to today - 34, "shown" to today).also { it.has("Sessions", "Daily goal met") }
                    val opened = JSONObject(day.toString()).put("rows", org.json.JSONArray(day.objects("rows").drop(day.getInt("panel"))))
                    assertTrue(opened.toString(), Regex("\\d\\d:\\d\\d–\\d\\d:\\d\\d · 海边的灯塔").containsMatchIn(opened.toString()))
                    val line = journal("Timeline", "line_zoom" to "Month")
                    val keys = line.objects("rows").map { it.optString("key") }.filter(String::isNotEmpty)
                    assertEquals("Every group and entry has its own key", keys.size, keys.toSet().size)
                    val best = journal("Records").also { it.has("Longest session") }
                    assertFalse(journal("Recap", "card" to true).toString().substringAfter("\"image\"").substringBefore("\"label\"").contains("海边"))
                    val recap = journal("Recap", "card" to true, "card_titles" to true, "card_name" to "读者")
                    journal("Achievements").has("Achievements are off")
                    journal("Achievements", "command" to JSONObject().put("do", "awards").put("to", "all").put("clock", at(today, 910)))
                    val shelfOfAwards = journal("Achievements", "clock" to at(today, 911)).also { it.has("Lamp oil", "tiers") }
                    if (InstrumentationRegistry.getArguments().getString("journalPages") == "true")
                        listOf(year, month, opened, line, best, recap, JSONObject().put("rows", org.json.JSONArray(recap.objects("rows").takeLast(3))), shelfOfAwards)
                    else if (InstrumentationRegistry.getArguments().getString("newPages") == "true")
                        listOf(chars, char, levels, ranks, mining, books, pair, again)
                    else listOf(pace, lookups, words, word, learned, comfort, passes)
                }
            }
        } finally {
            ctx.deleteDatabase(id)
            dir.deleteRecursively()
        }
        if (listOf("bookPreview", "newPages", "journalPages").none { InstrumentationRegistry.getArguments().getString(it) == "true" }) return
        show(pages.mapIndexed { i, page -> Page(page, if (i % 2 == 0) Appearance.Dark else Appearance.Light,
            if (i == 5) 1.3f else 1f, false) })
    }
    /** The reader with the words unknown on an earlier day, then back to today's with its own button. */
    @Test fun readerShowsOlderWords() {
        val dir = File(ctx.cacheDir, "pr-then-" + UUID.randomUUID()).also { check(it.mkdir()) }
        try {
            File(dir, "book.txt").writeText(List(40) { listOf("海边的灯塔晚上亮起来。", "他用罗盘找到了回家的路。", "渔船离开了港口。")[it % 3] }.joinToString("\n"))
            val imported = ImportedBook(dir, "then.txt", ImportFormat.TXT, ImportOptions(), "远航", "林一", BookLanguage.Simplified, 1, emptyMap())
            fun matcher(vararg known: String) = io.github.caocaochan.hanstat.readerbridge.VocabMatcher(
                VocabularyState(markedKnownByLang = mapOf("zh" to known.toList())).toSnapshotInput(AnkiCardSnapshot()))
            val easy = arrayOf("海边", "的", "晚上", "亮", "起来", "亮起来", "他", "用", "找到", "了", "回家", "路", "离开")
            val old = matcher(*easy)
            val now = matcher(*easy, "灯塔", "渔船", "港口")
            val cutter = io.github.caocaochan.hanstat.readerbridge.ChineseCutter(now, null, false)
            val day = androidx.compose.runtime.mutableStateOf<String?>("2026-12-02")
            val shown = java.util.Collections.synchronizedMap(mutableMapOf<Boolean, Set<String>>())
            val session = NativeBookSession(imported.open())
            val activity = inst.startActivitySync(android.content.Intent(ctx, MainActivity::class.java)
                .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
            fun hold() { inst.waitForIdleSync(); Thread.sleep(1500); android.util.Log.i("YeduPreview", "shown"); Thread.sleep(3500) }
            try {
                inst.runOnMainSync {
                    activity.setContent {
                        YeduTheme(Appearance.Dark) {
                            androidx.compose.foundation.layout.Box(Modifier.fillMaxSize().background(LocalYedu.current.base).systemBarsPadding()) {
                                ReaderScreen(imported.libraryEntry(0), session, ReaderPosition(0), false, false, false, null, onDisplay = {},
                                    keyInput = androidx.compose.runtime.remember { ReaderKeyInput() }, shortcuts = DefaultReaderKeymap,
                                    performance = androidx.compose.runtime.remember { ReaderPerformance() }, knownWords = emptySet(),
                                    onKnownWord = { _, _ -> }, cards = emptyList(), then = day.value, onShowCurrent = { day.value = null },
                                    highlightChapter = { text, _, _ ->
                                        val before = day.value != null
                                        cutter.highlight(if (before) old else now, text, 1u).also { spans ->
                                            shown[before] = spans.map { text.substring(it.start.toInt(), it.end.toInt()) }.toSet()
                                        }
                                    },
                                    onFullscreen = {}, onTapToToggle = {}, onBack = {}, onProgress = {}, onSourceProgress = { _, _, _ -> })
                            }
                        }
                    }
                }
                hold()
                val then = checkNotNull(shown[true])
                assertTrue(then.toString(), then.containsAll(listOf("灯塔", "渔船", "港口", "罗盘")))
                fun walk(n: android.view.accessibility.AccessibilityNodeInfo): Sequence<android.view.accessibility.AccessibilityNodeInfo> =
                    sequenceOf(n) + (0 until n.childCount).asSequence().mapNotNull(n::getChild).flatMap(::walk)
                // The window tree arrives a moment after accessibility is switched on.
                fun find(text: String): List<android.view.accessibility.AccessibilityNodeInfo> {
                    // It can still hold what has gone from the screen.
                    if (android.os.Build.VERSION.SDK_INT >= 34) inst.uiAutomation.clearCache()
                    repeat(50) {
                        inst.uiAutomation.rootInActiveWindow?.let { root -> return walk(root).filter { it.text?.toString() == text }.toList() }
                        Thread.sleep(100)
                    }
                    error("No window")
                }
                var node: android.view.accessibility.AccessibilityNodeInfo? = null
                for (i in 0 until 50) { node = find("Show current").firstOrNull(); if (node != null) break; Thread.sleep(100) }
                while (node != null && !node.isClickable) node = node.parent
                assertTrue(checkNotNull(node).performAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK))
                hold()
                assertNull(day.value)
                assertTrue(find("Show current").isEmpty())
                val current = shown[false]
                // Off in the reader's own settings means nothing is asked for.
                if (current != null) assertTrue(current.toString(), "罗盘" in current && "灯塔" !in current)
            } finally { inst.runOnMainSync { activity.finish() } }
        } finally { dir.deleteRecursively() }
    }
    /** Forecast, What if, a goal's estimate and time spent, from one card a day for 200 days. */
    @Test fun forecastAndTime() {
        val id = "pr-forecast-" + UUID.randomUUID()
        val dir = File(ctx.cacheDir, id).also { check(it.mkdir()) }
        val today = 20100
        fun ms(day: Int, minutes: Int = 0) = day * 86400000L + minutes * 60000L
        val cards = org.json.JSONArray()
        val reviews = mutableListOf<JSONObject>()
        fun card(id: Long, word: String, status: String, suspended: Boolean, due: Int?) = cards.put(JSONObject().put("id", id).put("note", id)
            .put("deck", "Books").put("words", JSONObject().put(word, word)).put("status", status).put("filtered", false)
            .put("suspended", suspended).put("due", due ?: JSONObject.NULL))
        repeat(200) { i ->
            val intro = today - 200 + i
            val age = 200 - i
            val cid = ms(intro, 600) + i
            card(cid, "词$i", if (age >= 30) "Mature" else "Young", false, intro + (listOf(1, 7, 30, 90).firstOrNull { it > age } ?: 270))
            listOf(0 to 1, 1 to 6, 7 to 20, 30 to 60, 90 to 180).filter { it.first <= age }.forEachIndexed { n, (d, ivl) ->
                reviews += JSONObject().put("id", ms(intro + d, 720) + i * 50L).put("card", cid).put("rating", 3).put("interval", ivl)
                    .put("previous", if (n == 0) 0 else 1).put("kind", if (n == 0) 0 else 1).put("duration", 9000).put("day", intro + d)
            }
        }
        repeat(60) { card(it + 1L, "新$it", "New", false, null) }
        repeat(40) { card(it + 101L, "停$it", "New", true, null) }
        val file = JSONObject().put("version", 1).put("lang", "zh").put("identity", "a".repeat(64)).put("fingerprint", "b".repeat(64))
            .put("scanned", ms(today, 5)).put("threshold", JSONObject.NULL).put("suspended", false).put("cards", cards)
            .put("reviews", org.json.JSONArray(reviews.sortedBy { it.getLong("id") }.map { if (it.getInt("day") > today) error("future") else it }
                .filter { it.getLong("id") <= ms(today, 5) }))
            .put("limits", org.json.JSONArray().put(JSONObject().put("deck", "Books").put("new", 5).put("reviews", 200)))
        val clock = JSONObject().put("at", ms(today, 6))
        val by = java.time.LocalDate.ofEpochDay(today + 90L).toString()
        val pages = try {
            ReadingStatsStore(ctx, id).use { stats ->
                ProgressHistory(ctx, stats, dir).use { store ->
                    fun ask(q: JSONObject) = JSONObject(store.request(q.put("lang", "zh").put("today", today)))
                    val staged = ask(JSONObject().put("op", "reviews").put("action", "stage").put("file", file.toString()))
                    ask(JSONObject().put("op", "reviews").put("action", "commit").put("token", staged.getString("token")).put("clock", clock))
                    for (d in 1..9) stats.upsertSession(ReadingSessionRecord("s$d", "book", "海边的灯塔", false, (today - d).toLong(),
                        ms(today - d, 540), ms(today - d, 570 + d), 1500, 4000, 1))
                    store.reconcileNow()
                    for (d in 1..4) store.request(JSONObject().put("op", "mining").put("lang", "zh").put("source", "saved words").put("clock", JSONObject().put("at", ms(today - d, 700)))
                        .put("touches", org.json.JSONArray((0..30).map { ms(today - d, 660) + it * 10000L })))
                    val goal = ask(JSONObject().put("op", "goals").put("action", "create").put("clock", clock).put("draft", JSONObject()
                        .put("metric", "MatureWords").put("scope", "language").put("books", org.json.JSONArray()).put("target", 400)
                        .put("start", java.time.LocalDate.ofEpochDay(today.toLong()).toString()).put("deadline", by).put("options", JSONObject())))
                    val row = goal.objects("rows").first()
                    assertEquals("Forecast", row.getJSONObject("link").getJSONObject("query").getString("tab"))
                    fun page(vararg q: Pair<String, Any>) = ask(JSONObject().put("op", "lexicon").also { o -> q.forEach { o.put(it.first, it.second) } })
                    val forecast = page("tab" to "Forecast", "saved" to org.json.JSONArray(listOf("新1", "没有")))
                    for (text in listOf("60 cards with 60 new words", "Deck limits · 5 new cards", "1 without a card, not counted", "Mature words · "))
                        assertTrue(text + forecast, forecast.toString().contains(text))
                    val scenario = page("tab" to "What if", "if_intro" to "15", "if_minutes" to "30", "if_target" to "400", "if_by" to by, "held" to true)
                    assertTrue(scenario.toString(), scenario.toString().contains("at your current habits"))
                    val time = page("tab" to "Time", "span" to "Week")
                    assertTrue(time.toString(), time.toString().contains("mining 20 min"))
                    val days = page("tab" to "Time", "span" to "Day")
                    assertTrue(days.toString(), days.toString().contains("mining 5 min"))
                    listOf(forecast, scenario, time, days)
                }
            }
        } finally {
            ctx.deleteDatabase(id)
            dir.deleteRecursively()
        }
        if (InstrumentationRegistry.getArguments().getString("bookPreview") != "true") return
        show(pages.mapIndexed { i, page -> Page(page, if (i % 2 == 0) Appearance.Dark else Appearance.Light, 1f, false) })
    }
    /** Real touches on a page, and the page closing, end up as one stretch of mining time. */
    @Test fun miningVisit() {
        val id = "pr-mining-" + UUID.randomUUID()
        val dir = File(ctx.cacheDir, id).also { check(it.mkdir()) }
        val intent = android.content.Intent(ctx, MainActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = inst.startActivitySync(intent) as MainActivity
        try {
            ReadingStatsStore(ctx, id).use { stats ->
                ProgressHistory(ctx, stats, dir).use { store ->
                    val visit = MiningVisit(store, "zh")
                    inst.runOnMainSync { activity.setContent { Box(Modifier.fillMaxSize().minding(visit)) } }
                    inst.waitForIdleSync()
                    val metrics = ctx.resources.displayMetrics
                    repeat(4) {
                        val at = android.os.SystemClock.uptimeMillis()
                        for (action in listOf(android.view.MotionEvent.ACTION_DOWN, android.view.MotionEvent.ACTION_UP)) {
                            val event = android.view.MotionEvent.obtain(at, android.os.SystemClock.uptimeMillis(), action,
                                metrics.widthPixels / 2f, metrics.heightPixels / 2f, 0)
                            inst.sendPointerSync(event)
                            event.recycle()
                        }
                        Thread.sleep(1500)
                    }
                    inst.runOnMainSync { visit.end() }
                    kotlinx.coroutines.runBlocking { store.drain() }
                    val today = localReadingDayEpoch(0)
                    val page = JSONObject(store.request(JSONObject().put("op", "lexicon").put("lang", "zh").put("today", today + 1).put("tab", "Time")))
                    assertTrue(page.toString(), Regex("Mining [4-6]s").containsMatchIn(page.toString()))
                }
            }
        } finally {
            inst.runOnMainSync { activity.finish() }
            ctx.deleteDatabase(id)
            dir.deleteRecursively()
        }
    }
    private operator fun List<String>.times(n: Int) = List(size * n) { this[it % size] }

    private class Page(val data: JSONObject, val theme: Appearance, val scale: Float, val landscape: Boolean)
    /** Holds each page on the screen long enough to be captured. */
    private fun show(pages: List<Page>) {
        val intent = android.content.Intent(ctx, MainActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
        var activity = inst.startActivitySync(intent) as MainActivity
        try {
            for (page in pages) {
                if (page.landscape) {
                    inst.runOnMainSync { activity.requestedOrientation = android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
                    Thread.sleep(2000)
                    inst.runOnMainSync {
                        val registry = androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry.getInstance()
                        activity = registry.getActivitiesInStage(androidx.test.runner.lifecycle.Stage.RESUMED)
                            .filterIsInstance<MainActivity>().single()
                    }
                }
                inst.runOnMainSync {
                    activity.setContent {
                        YeduTheme(page.theme, uiScale = page.scale) {
                            androidx.compose.runtime.CompositionLocalProvider(
                                LocalReducedMotion provides androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(true) }
                            ) {
                                LazyColumn(Modifier.fillMaxSize().background(LocalYedu.current.base).systemBarsPadding().padding(16.dp),
                                    verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                    val picture = page.data.objects("rows").firstNotNullOfOrNull { it.optJSONObject("image") }?.let { paintCard(it, java.util.Locale.CHINA) { null } }
                                    items(page.data.objects("rows")) { VocabularyHistoryRow(it, RowHost(picture = picture) {}) }
                                }
                            }
                        }
                    }
                }
                inst.waitForIdleSync()
                android.util.Log.i("YeduPreview", "shown")
                Thread.sleep(3500)
            }
        } finally { inst.runOnMainSync { activity.finish() } }
    }
}
