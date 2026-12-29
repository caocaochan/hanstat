package io.github.caocaochan.hanstat

import android.content.ClipboardManager
import android.content.Intent
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import android.util.Log
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossLineKind
import io.github.caocaochan.hanstat.readerbridge.GlossPill
import io.github.caocaochan.hanstat.readerbridge.GlossSpan
import io.github.caocaochan.hanstat.readerbridge.GlossTone
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LookupPopupTest {
    private val inst = InstrumentationRegistry.getInstrumentation()

    /** At most a third of the window by itself; a chosen size stays between the limits. */
    @Test fun panelLimits() {
        assertEquals(997f / 3, lookupPanelHeight(997f, null), 0.01f)
        // Landscape: a third would be too little to read.
        assertEquals(220f, lookupPanelHeight(400f, null), 0.01f)
        assertEquals(168f, lookupPanelHeight(997f, 0.01f), 0.01f)
        assertEquals(997f * 0.8f, lookupPanelHeight(997f, 0.95f), 0.01f)
        assertEquals(500f, lookupPanelHeight(1000f, 0.5f), 0.01f)
        // A window lower than the least height.
        assertEquals(80f, lookupPanelHeight(100f, 0.5f), 0.01f)
        assertEquals(320f, lookupPanelWidth(840f, null), 0.01f)
        assertEquals(420f, lookupPanelWidth(1600f, null), 0.01f)
        assertEquals(504f, lookupPanelWidth(840f, 0.99f), 0.01f)
    }

    /** Syllables never touch, and the word is only spread as far as they need. */
    @Test fun joinedPinyin() {
        fun joined(reading: String, word: String) = tonedReading(reading, word, Mocha, PopupSettings()).text
        assertEquals("zhōngwénxué", joined("zhōng wén xué", "中文学"))
        assertEquals("shuōhuà", joined("shuōhuà", "说话"))
        assertEquals("xī'ān", joined("xī ān", "西安"))
        assertEquals("wánr", joined("wánr", "玩儿"))
    }

    @Test fun copiedText() {
        val raw = "shuō$CopySpace" + "huà$CopyLine" + "说话$CopySpace" + "說話$CopyLine" +
            uncopied("▾  ") + "CC-CEDICT$CopyLine" + "1.$CopySpace" + "to \u2009speak\u2009$CopyLine"
        assertEquals("shuō huà\n说话 說話\nCC-CEDICT\n1. to speak", lookupCopyText(raw))
        // As Compose collects them now, each on its own line.
        assertEquals("shuō huà\n说话", lookupCopyText("shuō$CopySpace\nhuà$CopyLine\n说话$CopyLine"))
    }

    private fun span(text: String, pill: GlossPill = GlossPill.NONE, link: String? = null, muted: Boolean = false) =
        GlossSpan(text, false, false, muted, false, GlossTone.PLAIN, null, pill, null, if (pill == GlossPill.NONE) 0u else 1u, link)

    private fun line(vararg spans: GlossSpan, marker: String = "", folds: List<UInt> = emptyList(), summary: UInt = 0u) =
        GlossLine(spans.toList(), 1u, marker, folds, summary, false, GlossLineKind.PLAIN)

    private fun sense(dict: String, vararg lines: GlossLine) =
        DictionarySense(dict, dict, "", "", lines.map { l -> l.spans.joinToString("") { it.text } }, 0, lines.toList())

    private fun polyphonic() = listOf("cháng", "zhǎng").mapIndexed { i, reading ->
        fun source(title: String, vararg meanings: String) = sense(title, *meanings.mapIndexed { n, text ->
            line(span(text), marker = "${n + 1}.")
        }.toTypedArray()).copy(reading = reading)
        DictionaryLookupGroup("长", matchedLength = 1, readings = listOf(reading), freqs = emptyList(),
            senses = if (i == 0) listOf(
                source("Chinese–English", "long in distance or time", "length"),
                source("现代汉语", "距离远或时间久，跟“短”相对。"),
            ) else listOf(
                source("Chinese–English", "to grow or develop", "the head of a group or organization"),
                source("现代汉语", "生长，发育。如春天草木长得快。"),
                source("Character dictionary", "to grow", "to become older"),
            ))
    }

    @Test fun eInkGroupsKeepReadingsWithTheirDictionary() {
        val raw = polyphonic()
        val group = eInkLookupGroups(raw).single()
        assertEquals(listOf("cháng", "zhǎng"), group.readings)
        val sections = lookupSections(group, true)
        assertEquals(listOf("Chinese–English", "现代汉语", "Character dictionary"),
            sections.map { it.senses.first().value.dictionaryId })
        assertEquals(listOf("cháng", "zhǎng"), sections.first().senses.map { it.value.reading })
        assertEquals(listOf(0, 1, 2, 3, 4), sections.flatMap { it.senses }.map { it.index }.sorted())
        assertEquals(4, sections.first().senseCount())
        assertEquals(5, lookupSections(group, false).size)
        assertEquals(2, eInkLookupGroups(listOf(raw[0], raw[1].copy(vocabWord = "other"))).size)
        assertEquals(2, eInkLookupGroups(listOf(raw[0], raw[1].copy(pitch = listOf(1)))).size)
    }

    @Test fun controlsAreIndependentAndDoNotChangeSavedGlosses() {
        val plain = line(span("meaning"))
        val source = listOf(plain, plain.copy(kind = GlossLineKind.EXAMPLE), plain.copy(kind = GlossLineKind.NOTE))
        val defaults = PopupSettings()
        val reduced = defaults.withControl("examples", false).withControl("save", false)
        assertEquals(false, reduced.shows("save"))
        assertTrue(reduced.shows("card"))
        assertEquals(listOf(source.first(), source.last()), reduced.visibleGloss(source))
        assertEquals(source, defaults.visibleGloss(source))
        val header = line(span("Examples"), summary = 1u)
        val example = source[1].copy(folds = listOf(1u))
        assertEquals(listOf(plain), reduced.visibleGloss(listOf(plain, header, example)))
        assertEquals(listOf(header), reduced.visibleGloss(listOf(header)))
        assertEquals(listOf(header, plain.copy(folds = listOf(1u))),
            reduced.visibleGloss(listOf(header, example, plain.copy(folds = listOf(1u)))))
        assertEquals(defaults, reduced.withControl("examples", true).withControl("save", true))
    }

    private fun groups(case: String): List<DictionaryLookupGroup> {
        val cedict = sense(
            "CC-CEDICT", line(span("verb", GlossPill.PART_OF_SPEECH), span("spoken", GlossPill.PART_OF_SPEECH).copy(pillId = 2u)),
            line(span("to speak; to talk; to say something to somebody"), marker = "1."),
            line(span("to gossip about someone, see also "), span("闲话", link = "闲话"), marker = "2."),
            line(span("Examples"), summary = 1u), line(span("他们在说话。They are talking."), folds = listOf(1u)),
        )
        val modern = sense("现代汉语词典", line(span("用语言表达意思:这人不爱说话儿。"), marker = "1."), line(span("闲谈:找他说话儿去。"), marker = "2."),
            *Array(12) { line(span("例句${it + 1}:感动得说不出话来,只好坐在那里听别人说话。"), marker = "•") })
        val freqs = listOf(DictionaryFreqBadge("BLCU", "412", 412), DictionaryFreqBadge("SUBTLEX", "287", 287))
        val krdictAnida = sense(
            "KRDICT EN",
            line(span("형용사", GlossPill.PART_OF_SPEECH)),
            line(span("be not; no — Used to negate a preceding noun or statement."), marker = "1."),
            line(span("어떤 사실이나 내용을 부정하는 뜻을 나타내는 말.", muted = true)),
        )
        return when (case) {
            "poly" -> polyphonic()
            "idiom" -> listOf(DictionaryLookupGroup("塞翁失马，焉知非福", matchedLength = 9,
                readings = listOf("sài wēng shī mǎ, yān zhī fēi fú"), freqs = emptyList(),
                senses = listOf(
                    sense("Chinese–English", line(span("a blessing in disguise"), marker = "1."),
                        line(span("Who can say that a setback won’t turn out for the best?"), marker = "2.")),
                    sense("现代汉语", line(span("比喻眼前的坏事，日后也可能变成好事。"))),
                    sense("Idiom origins", line(span("An old man lost his horse near the frontier. It later came back with another horse."))),
                )))
            "ko" -> listOf(
                DictionaryLookupGroup(
                    term = "아니다",
                    matchedLength = 4,
                    readings = emptyList(),
                    freqs = listOf(DictionaryFreqBadge("KRDICT", "18", 18)),
                    senses = listOf(krdictAnida),
                    pronunciations = listOf("아니다"),
                    trace = listOf("-고요"),
                    vocabWord = "아니다",
                    written = "아니고요",
                ),
            )
            "ko2" -> listOf(
                DictionaryLookupGroup(
                    term = "아니다",
                    matchedLength = 4,
                    readings = emptyList(),
                    freqs = listOf(DictionaryFreqBadge("KRDICT", "18", 18)),
                    senses = listOf(krdictAnida),
                    pronunciations = listOf("아니다"),
                    trace = listOf("-(으)라고"),
                    vocabWord = "아니다",
                    written = "아니라고",
                ),
            )
            "long" -> listOf(DictionaryLookupGroup("装双窗床", matchedLength = 4, readings = listOf("zhuāngshuāngchuāngchuáng", "zhuàngshuāngchuāngchuáng"), freqs = freqs, senses = listOf(cedict), forms = listOf("裝雙窗牀")),
                DictionaryLookupGroup("不见棺材不落泪不到黄河心不死", matchedLength = 14, readings = listOf("bùjiànguāncaibùluòlèibùdàoHuánghéxīnbùsǐ"), freqs = emptyList(), senses = listOf(cedict)))
            "ja" -> listOf(DictionaryLookupGroup("話す", matchedLength = 2, readings = listOf("はなす"), freqs = freqs, senses = listOf(sense("JMdict", line(span("to talk; to speak"), marker = "1."))), pitch = listOf(2, 0), trace = listOf("polite", "past"),
                kanji = listOf(DictionaryKanjiEntry("話", "KANJIDIC", listOf("ワ"), listOf("はな.す", "はなし"), listOf("jouyou"), listOf("tale", "talk"), listOf("strokes: 13")))))
            "de" -> listOf(DictionaryLookupGroup("Gespräch", matchedLength = 8, readings = emptyList(), freqs = freqs, senses = listOf(sense("Wiktionary", line(span("conversation, talk"), marker = "1."))), pronunciations = listOf("ɡəˈʃpʁɛːç"), gender = "n"))
            "none" -> emptyList()
            "unlisted" -> listOf(DictionaryLookupGroup("沧溟渡", matchedLength = 3, readings = emptyList(), freqs = emptyList(), senses = emptyList(), unlisted = true))
            "short" -> listOf(DictionaryLookupGroup("说话", matchedLength = 2, readings = listOf("shuōhuà"), freqs = freqs, senses = listOf(sense("CC-CEDICT", line(span("to speak")))), forms = listOf("說話")))
            else -> listOf(
                DictionaryLookupGroup("说话", matchedLength = 2, readings = listOf("shuōhuà", "shuōhua"), freqs = freqs, senses = listOf(cedict, modern), forms = listOf("說話")),
                DictionaryLookupGroup("说", matchedLength = 1, readings = listOf("shuō", "shuì"), freqs = freqs, senses = listOf(cedict), forms = listOf("說")),
            )
        }
    }

    @Test fun visibilitySurvivesReopeningSettings() {
        val wrapped = object : android.content.ContextWrapper(inst.targetContext) {
            override fun getSharedPreferences(name: String, mode: Int) =
                super.getSharedPreferences(if (name == "popup") "popup-controls-test" else name, mode)
        }
        val prefs = wrapped.getSharedPreferences("popup", 0)
        try {
            prefs.edit().clear().putBoolean("show_counts", false).commit()
            val old = PopupSettingsStore(wrapped).load()
            assertTrue(old.shows("history"))
            assertEquals(false, old.showCounts)
            val chosen = old.withControl("history", false).withControl("replay", false)
            PopupSettingsStore(wrapped).save(chosen)
            val next = PopupSettingsStore(wrapped).load()
            assertEquals(chosen.hiddenControls, next.hiddenControls)
            assertTrue(next.shows("play"))
            assertEquals(false, next.showCounts)
        } finally {
            prefs.edit().clear().commit()
        }
    }

    private fun root(view: android.view.View): RootForTest? {
        if (view is RootForTest) return view
        val group = view as? android.view.ViewGroup ?: return null
        return (0 until group.childCount).firstNotNullOfOrNull { root(group.getChildAt(it)) }
    }

    private fun button(node: SemanticsNode, label: String): (() -> Boolean)? {
        val text = node.config.getOrNull(SemanticsProperties.Text)
        if (text?.any { it.text == label } == true) {
            node.config.getOrNull(SemanticsActions.OnClick)?.action?.let { return it }
        }
        return node.children.firstNotNullOfOrNull { button(it, label) }
    }

    @Test fun changingControlsAndRestoringDefaults() {
        val activity = inst.startActivitySync(Intent(inst.targetContext, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
        var state by mutableStateOf(PopupSettings())
        var rendered: PopupSettings? = null
        fun press(label: String) {
            repeat(60) {
                inst.waitForIdleSync()
                var clicked = false
                inst.runOnMainSync {
                    // Idle between frames does not imply the previous toggle has recomposed.
                    if (rendered != state) return@runOnMainSync
                    val tree = root(activity.window.decorView)?.semanticsOwner?.rootSemanticsNode
                    if (tree != null) clicked = button(tree, label)?.invoke() == true
                }
                if (clicked) return
                Thread.sleep(50)
            }
            error("Could not activate $label")
        }
        try {
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme(Appearance.Light) {
                        val snapshot = state
                        PopupControlList(snapshot, { transform -> state = transform(state) }) {}
                        androidx.compose.runtime.SideEffect { rendered = snapshot }
                    }
                }
            }
            press("Mark known")
            assertEquals(setOf("known"), state.hiddenControls)
            press("Hide group")
            assertEquals(setOf("known", "name", "save", "history", "card"), state.hiddenControls)
            press("Show group")
            assertTrue(state.hiddenControls.isEmpty())
            press("Save word")
            assertEquals(setOf("save"), state.hiddenControls)
            press("Show all")
            assertTrue(state.hiddenControls.isEmpty())
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    /**
     * Holds the popup on the screen for screenshots and touches from adb. Arguments: `case`,
     * `hold` (seconds), `word` (px from the top), `strip` (false: as in comics), `light`.
     */
    @Test fun preview() {
        val args = InstrumentationRegistry.getArguments()
        val hold = args.getString("hold")?.toLong() ?: return
        val case = args.getString("case").orEmpty()
        val language = when (case) {
            "ja" -> BookLanguage.Japanese
            "de" -> BookLanguage.German
            "ko", "ko2" -> BookLanguage.Korean
            else -> BookLanguage.Simplified
        }
        val groups = groups(case)
        val word = args.getString("word")?.toFloat() ?: 600f
        val koStoreDirName = "ko-gram-preview-store"
        val koStore: YomitanDictionaryStore? = if (language == BookLanguage.Korean) {
            val dir = java.io.File(inst.targetContext.cacheDir, "ko-gram-preview-dict").apply {
                deleteRecursively()
                mkdirs()
            }
            java.io.File(inst.targetContext.filesDir, koStoreDirName).deleteRecursively()
            val zip = java.io.File(dir, "krdict.zip")
            java.util.zip.ZipOutputStream(zip.outputStream()).use { z ->
                z.putNextEntry(java.util.zip.ZipEntry("index.json"))
                z.write("""{"title":"KRDICT EN","revision":"1","format":3,"sourceLanguage":"ko","targetLanguage":"en"}""".toByteArray())
                z.closeEntry()
                z.putNextEntry(java.util.zip.ZipEntry("term_bank_1.json"))
                z.write(
                    """[
                        ["아니다","","adj","adj",0,["be not; no"],1,""],
                        ["-고","","","",0,["A connective ending used to list two or more facts or actions; with -요, softly ends or adds onto a polite utterance."],2,""],
                        ["-라고","","","",0,["An ending used to quote a copular statement or command, or to emphatically repeat what one has already said."],3,""]
                    ]""".toByteArray(),
                )
                z.closeEntry()
            }
            YomitanDictionaryStore(inst.targetContext, koStoreDirName).also { s ->
                s.setBookLanguage("ko")
                s.importZipFile(zip)
            }
        } else null
        val activity = inst.startActivitySync(Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
        val clipboard = activity.getSystemService(ClipboardManager::class.java)
        fun log(what: String) = Log.i("YeduPreview", what.replace("\n", "⏎"))
        val sampleText = if (language == BookLanguage.Korean) {
            "“어제 카페에 갔던 건 제가 아니고요, 민수한테도 몇 번이나 내가 아니라고 말했어요.”\n\n".repeat(12)
        } else {
            "他们一边走一边说话。\n".repeat(40)
        }
        inst.runOnMainSync {
            clipboard.addPrimaryClipChangedListener { log("clip: " + clipboard.primaryClip?.getItemAt(0)?.text) }
            activity.setContent {
                YeduTheme(if (args.getString("light") != null) Appearance.Light else Appearance.Dark) {
                    var open by remember { mutableStateOf(true) }
                    var playing by remember { mutableStateOf(false) }
                    var known by remember { mutableStateOf(false) }
                    val leaf = args.getString("leaf") != null
                    val density = if (leaf) Density(350f / 160f, 1f) else LocalDensity.current
                    val window = if (leaf) YeduWindowSizeClass(YeduWidthClass.Compact, (1264 / density.density).dp, 768.dp)
                        else LocalWindowSizeClass.current
                    CompositionLocalProvider(LocalDensity provides density, LocalWindowSizeClass provides window) {
                        val area = if (leaf) Modifier.requiredSize(window.widthDp, window.heightDp) else Modifier.fillMaxSize()
                        val preview = PopupSettings(hiddenControls = args.getString("hidden").orEmpty().split(",").filter { it.isNotBlank() }.toSet(),
                            collapsedDictIds = setOf("Character dictionary"))
                        Box(area.background(LocalYedu.current.base).clickable { open = true }.safeDrawingPadding()) {
                            if (case == "controls") {
                                var choices by remember { mutableStateOf(preview) }
                                PopupControlList(choices, { transform -> choices = transform(choices) }) { open = false }
                                return@Box
                            }
                            when (case) {
                                "poly" -> Text("　　春雨过后，院子里的竹笋又长高了一截。", color = LocalYedu.current.text, fontSize = 22.sp)
                                "idiom" -> Text("　　他笑着说：“塞翁失马，焉知非福。”", color = LocalYedu.current.text, fontSize = 22.sp)
                                else -> Text(sampleText, color = LocalYedu.current.text)
                            }
                            ReaderLookupSheet(
                                popupSettings = preview,
                                visible = open, groups = groups, selectedText = groups.firstOrNull()?.written?.ifBlank { groups.firstOrNull()?.term } ?: "凵凵", language = language, sample = false,
                                knownWords = emptySet(), hasDictionaries = true, vocabVersion = if (known) 1 else 0,
                                knowledgeStatus = { w, _ -> if (w == "说") WordKnowledgeStatus.ANKI_MATURE else if (known) WordKnowledgeStatus.KNOWN_LISTED else WordKnowledgeStatus.UNKNOWN },
                                onMarkKnown = { _, _, on -> known = on; log("known $on") },
                                isName = { _, _ -> false }, onToggleName = { w, _ -> log("name $w") },
                                onWordHistory = { _, w -> log("history $w") }, onToggleSaveWord = { g, _ -> log("save ${g.term}") },
                                wordInfo = { _, _ -> "×12 in book$HiddenInfo · Looked up 1×" }, wordInfoVersion = 0,
                                onSampleMarkKnown = { _, _ -> }, onAnki = { w, _ -> log("anki $w") },
                                playback = if (args.getString("strip") == "false") null else
                                    LookupPlayback(playing, { playing = !playing; log("play") }, { log("replay") }, { log("next") }),
                                onTools = { log("tools") }, performance = remember { ReaderPerformance() }, performanceId = null,
                                onDismiss = { open = false; log("dismiss") }, wordSpan = word..(word + 60f), wordX = args.getString("x")?.toFloat() ?: 300f,
                                onNestedLookup = { r, l ->
                                    log("nested ${r.text} ${r.utf16Offset}")
                                    koStore?.lookupInPopup(r, l) ?: PopupLookupResult(groups("short"), l)
                                },
                                onExplainKoreanGrammar = koStore?.let { s ->
                                    { surface, headword, trace -> s.explainKoreanGrammar(surface, headword, trace) }
                                },
                            )
                        }
                    }
                }
            }
        }
        inst.waitForIdleSync()
        log("shown")
        Thread.sleep(hold * 1000)
        if (args.getString("capture") != null) {
            // Capture only this test activity. No system UI or other foreground windows.
            val done = java.util.concurrent.CountDownLatch(1)
            val view = activity.window.decorView
            val pixels = android.graphics.Bitmap.createBitmap(view.width, view.height, android.graphics.Bitmap.Config.ARGB_8888)
            var copied = -1
            android.view.PixelCopy.request(activity.window, pixels, {
                copied = it
                done.countDown()
            }, android.os.Handler(android.os.Looper.getMainLooper()))
            assertTrue(done.await(10, java.util.concurrent.TimeUnit.SECONDS))
            assertEquals(android.view.PixelCopy.SUCCESS, copied)
            inst.targetContext.cacheDir.resolve("popup-preview.png").outputStream().use {
                pixels.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
            }
            pixels.recycle()
        }
        koStore?.close()
        if (koStore != null) java.io.File(inst.targetContext.filesDir, koStoreDirName).deleteRecursively()
        activity.finish()
    }

    @Test fun eInkPopupHasExactPageCountWithoutTilde() {
        org.junit.Assume.assumeTrue(BuildConfig.EREADER_BUILD)
        val activity = inst.startActivitySync(
            Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        fun allTexts(node: SemanticsNode, out: MutableList<String>) {
            node.config.getOrNull(SemanticsProperties.Text)?.forEach { out += it.text }
            for (child in node.children) allTexts(child, out)
        }
        fun clickByDescription(node: SemanticsNode, desc: String): Boolean {
            if (node.config.getOrNull(SemanticsProperties.ContentDescription)?.any { it == desc } == true) {
                val disabled = node.config.getOrNull(SemanticsProperties.Disabled) != null
                if (disabled) return false
                return node.config.getOrNull(SemanticsActions.OnClick)?.action?.invoke() == true
            }
            return node.children.any { clickByDescription(it, desc) }
        }
        fun readTexts(): List<String> {
            val out = ArrayList<String>()
            inst.runOnMainSync {
                val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                if (tree != null) allTexts(tree, out)
            }
            return out
        }
        fun waitForLabel(match: (String) -> Boolean): String {
            repeat(60) {
                inst.waitForIdleSync()
                readTexts().firstOrNull(match)?.let { return it }
                Thread.sleep(50)
            }
            error("Timed out waiting for page label; texts=${readTexts()}")
        }
        val entries = groups("default")
        try {
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme(Appearance.Light, einkSettings = EInkSettings(paginatedLists = true)) {
                        val density = Density(350f / 160f, 1f)
                        val window = YeduWindowSizeClass(YeduWidthClass.Compact, (1264 / density.density).dp, 768.dp)
                        CompositionLocalProvider(LocalDensity provides density, LocalWindowSizeClass provides window) {
                            Box(Modifier.requiredSize(window.widthDp, window.heightDp).background(LocalYedu.current.base).safeDrawingPadding()) {
                                ReaderLookupSheet(
                                    popupSettings = PopupSettings(),
                                    visible = true,
                                    groups = entries,
                                    selectedText = "说话",
                                    language = BookLanguage.Simplified,
                                    sample = false,
                                    knownWords = emptySet(),
                                    hasDictionaries = true,
                                    vocabVersion = 0,
                                    knowledgeStatus = { _, _ -> WordKnowledgeStatus.UNKNOWN },
                                    onMarkKnown = { _, _, _ -> },
                                    isName = { _, _ -> false },
                                    onToggleName = { _, _ -> },
                                    wordInfo = { _, _ -> null },
                                    wordInfoVersion = 0,
                                    onSampleMarkKnown = { _, _ -> },
                                    onAnki = { _, _ -> },
                                    playback = LookupPlayback(false, {}, {}, {}),
                                    onTools = {},
                                    performance = remember { ReaderPerformance() },
                                    performanceId = null,
                                    onDismiss = {},
                                )
                            }
                        }
                    }
                }
            }
            waitForLabel { it.contains("说话") }
            val firstLabel = waitForLabel { it.matches(Regex("""1 of [2-9]\d*""")) }
            val total = Regex("""1 of (\d+)""").matchEntire(firstLabel)!!.groupValues[1].toInt()
            assertTrue("Expected multi-page popup, got $firstLabel; texts=${readTexts()}", total >= 2)
            assertTrue("Page label must not contain ~; texts=${readTexts()}", readTexts().none { it.contains(" of ~") })

            if (InstrumentationRegistry.getArguments().getString("capture") != null) {
                val file = java.io.File(inst.targetContext.getExternalFilesDir(null), "pages/lookup-exact.png").apply { parentFile!!.mkdirs() }
                file.outputStream().use { inst.uiAutomation.takeScreenshot().compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            }

            for (expectedPage in 2..total) {
                var clicked = false
                inst.runOnMainSync {
                    val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                    if (tree != null) clicked = clickByDescription(tree, "Next page")
                }
                assertTrue("Expected Next page to be clickable before page $expectedPage of $total", clicked)
                waitForLabel { it == "$expectedPage of $total" }
            }
            // On the exact last page, Next page must now be disabled.
            var extraClick = false
            inst.runOnMainSync {
                val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                if (tree != null) extraClick = clickByDescription(tree, "Next page")
            }
            assertEquals("Expected $total of $total to be the exact last page", false, extraClick)

            // Turn back to page 1.
            for (expectedPage in (total - 1) downTo 1) {
                var clicked = false
                inst.runOnMainSync {
                    val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                    if (tree != null) clicked = clickByDescription(tree, "Previous page")
                }
                assertTrue("Expected Previous page to be clickable before page $expectedPage", clicked)
                waitForLabel { it == "$expectedPage of $total" }
            }
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    @Test fun eInkPopupLoadsDeferredSensesForExactPages() {
        org.junit.Assume.assumeTrue(BuildConfig.EREADER_BUILD)
        val activity = inst.startActivitySync(
            Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        fun allTexts(node: SemanticsNode, out: MutableList<String>) {
            node.config.getOrNull(SemanticsProperties.Text)?.forEach { out += it.text }
            for (child in node.children) allTexts(child, out)
        }
        fun clickByDescription(node: SemanticsNode, desc: String): Boolean {
            if (node.config.getOrNull(SemanticsProperties.ContentDescription)?.any { it == desc } == true) {
                if (node.config.getOrNull(SemanticsProperties.Disabled) != null) return false
                return node.config.getOrNull(SemanticsActions.OnClick)?.action?.invoke() == true
            }
            return node.children.any { clickByDescription(it, desc) }
        }
        fun readTexts(): List<String> {
            val out = ArrayList<String>()
            inst.runOnMainSync {
                val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                if (tree != null) allTexts(tree, out)
            }
            return out
        }
        fun waitForLabel(match: (String) -> Boolean): String {
            repeat(60) {
                inst.waitForIdleSync()
                readTexts().firstOrNull(match)?.let { return it }
                Thread.sleep(50)
            }
            error("Timed out waiting for label; texts=${readTexts()}")
        }
        val deferredLines = List(14) { i ->
            line(span("Deferred definition line ${i + 1}: additional detail that overflows to another page."), marker = "${i + 1}.")
        }
        val entries = listOf(
            DictionaryLookupGroup(
                term = "测试",
                matchedLength = 2,
                readings = listOf("cèshì"),
                freqs = emptyList(),
                senses = listOf(
                    sense("First dict", line(span("test; examination"), marker = "1.")),
                    DictionarySense(
                        dictionaryId = "Second dict",
                        dictionaryTitle = "Second dict",
                        reading = "",
                        tags = "",
                        glosses = emptyList(),
                        score = 0,
                        lines = emptyList(),
                        loadLines = { deferredLines },
                    ),
                ),
            ),
        )
        try {
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme(Appearance.Light, einkSettings = EInkSettings(paginatedLists = true)) {
                        val density = Density(350f / 160f, 1f)
                        val window = YeduWindowSizeClass(YeduWidthClass.Compact, (1264 / density.density).dp, 768.dp)
                        CompositionLocalProvider(LocalDensity provides density, LocalWindowSizeClass provides window) {
                            Box(Modifier.requiredSize(window.widthDp, window.heightDp).background(LocalYedu.current.base).safeDrawingPadding()) {
                                ReaderLookupSheet(
                                    popupSettings = PopupSettings(),
                                    visible = true,
                                    groups = entries,
                                    selectedText = "测试",
                                    language = BookLanguage.Simplified,
                                    sample = false,
                                    knownWords = emptySet(),
                                    hasDictionaries = true,
                                    vocabVersion = 0,
                                    knowledgeStatus = { _, _ -> WordKnowledgeStatus.UNKNOWN },
                                    onMarkKnown = { _, _, _ -> },
                                    isName = { _, _ -> false },
                                    onToggleName = { _, _ -> },
                                    wordInfo = { _, _ -> null },
                                    wordInfoVersion = 0,
                                    onSampleMarkKnown = { _, _ -> },
                                    onAnki = { _, _ -> },
                                    playback = LookupPlayback(false, {}, {}, {}),
                                    onTools = {},
                                    performance = remember { ReaderPerformance() },
                                    performanceId = null,
                                    onDismiss = {},
                                )
                            }
                        }
                    }
                }
            }
            waitForLabel { it.contains("测试") }
            val firstLabel = waitForLabel { it.matches(Regex("""1 of [2-9]\d*""")) }
            val total = Regex("""1 of (\d+)""").matchEntire(firstLabel)!!.groupValues[1].toInt()
            assertTrue("Expected no ~ in page label", readTexts().none { it.contains(" of ~") })

            for (expectedPage in 2..total) {
                var clicked = false
                inst.runOnMainSync {
                    val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                    if (tree != null) clicked = clickByDescription(tree, "Next page")
                }
                assertTrue("Expected Next page to work before page $expectedPage of $total", clicked)
                waitForLabel { it == "$expectedPage of $total" }
            }
            var extraClick = false
            inst.runOnMainSync {
                val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                if (tree != null) extraClick = clickByDescription(tree, "Next page")
            }
            assertEquals("Expected $total of $total to be the exact last page after deferred load", false, extraClick)
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    @Test
    fun lookupSpokenTextPrefersKanaForJapaneseAndHeadwordOtherwise() {
        val jaWithKana = DictionaryLookupGroup(
            term = "今日",
            matchedLength = 2,
            readings = listOf("きょう"),
            freqs = emptyList(),
            senses = emptyList(),
        )
        assertEquals("きょう", lookupSpokenText(jaWithKana, BookLanguage.Japanese))

        val jaNoReading = DictionaryLookupGroup(
            term = "ありがとう",
            matchedLength = 5,
            readings = emptyList(),
            freqs = emptyList(),
            senses = emptyList(),
        )
        assertEquals("ありがとう", lookupSpokenText(jaNoReading, BookLanguage.Japanese))

        val zh = DictionaryLookupGroup(
            term = "学校",
            matchedLength = 2,
            readings = listOf("xué xiào"),
            freqs = emptyList(),
            senses = emptyList(),
        )
        assertEquals("学校", lookupSpokenText(zh, BookLanguage.Simplified))
    }

    @Test
    fun readAloudProviderMigratesAndPreservesAzureCredentials() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val prefsName = "read_aloud_provider_test_${System.nanoTime()}"
        val prefs = ctx.getSharedPreferences(prefsName, android.content.Context.MODE_PRIVATE)
        try {
            // Legacy prefs with Azure creds but no explicit tts_provider migrate to Azure.
            prefs.edit()
                .putString("azure_region", "eastus")
                .putString("azure_key", "dummy-test-key")
                .commit()
            val store = BookAudioStore(ctx, prefsName)
            val migrated = store.loadConfig()
            assertEquals(ReadAloudProvider.Azure, migrated.provider)
            assertTrue(migrated.useAzure)

            // Switching to Device keeps saved Azure region & key intact.
            store.saveConfig(migrated.copy(provider = ReadAloudProvider.Device))
            val deviceCfg = store.loadConfig()
            assertEquals(ReadAloudProvider.Device, deviceCfg.provider)
            assertTrue(deviceCfg.hasAzure)
            assertEquals(false, deviceCfg.useAzure)
            assertEquals("eastus", deviceCfg.azureRegion)
            assertEquals("dummy-test-key", deviceCfg.azureKey)
        } finally {
            prefs.edit().clear().commit()
        }
    }

    @Test
    fun speakerButtonSpeaksJapaneseKanaAndRespectsHideToggle() {
        val inst = InstrumentationRegistry.getInstrumentation()
        val spoken = java.util.concurrent.CopyOnWriteArrayList<Pair<String, BookLanguage>>()
        fun clickByDescription(node: SemanticsNode, desc: String): Boolean {
            if (node.config.getOrNull(SemanticsProperties.ContentDescription)?.any { it == desc } == true) {
                if (node.config.getOrNull(SemanticsProperties.Disabled) != null) return false
                return node.config.getOrNull(SemanticsActions.OnClick)?.action?.invoke() == true
            }
            return node.children.any { clickByDescription(it, desc) }
        }
        val group = DictionaryLookupGroup(
            term = "今日",
            matchedLength = 2,
            readings = listOf("きょう"),
            freqs = emptyList(),
            senses = listOf(sense("JMdict", line(span("today"), marker = "1."))),
        )
        val activity = inst.startActivitySync(
            Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        try {
            var hideSpeak by androidx.compose.runtime.mutableStateOf(false)
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme(Appearance.Light) {
                        Box(Modifier.fillMaxSize().background(LocalYedu.current.base).safeDrawingPadding()) {
                            ReaderLookupSheet(
                                popupSettings = if (hideSpeak) PopupSettings(hiddenControls = setOf("speak")) else PopupSettings(),
                                visible = true,
                                groups = listOf(group),
                                selectedText = "今日",
                                language = BookLanguage.Japanese,
                                sample = false,
                                knownWords = emptySet(),
                                hasDictionaries = true,
                                vocabVersion = 0,
                                knowledgeStatus = { _, _ -> WordKnowledgeStatus.UNKNOWN },
                                onMarkKnown = { _, _, _ -> },
                                isName = { _, _ -> false },
                                onToggleName = { _, _ -> },
                                wordInfo = { _, _ -> null },
                                wordInfoVersion = 0,
                                onSampleMarkKnown = { _, _ -> },
                                onAnki = { _, _ -> },
                                playback = null,
                                onTools = null,
                                performance = remember { ReaderPerformance() },
                                performanceId = null,
                                onSpeakWord = { text, lang ->
                                    spoken += text to lang
                                    null
                                },
                                onDismiss = {},
                            )
                        }
                    }
                }
            }
            val deadline = System.currentTimeMillis() + 5_000L
            var clicked = false
            while (System.currentTimeMillis() < deadline && !clicked) {
                inst.runOnMainSync {
                    val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                    if (tree != null) clicked = clickByDescription(tree, "Pronounce word")
                }
                if (!clicked) Thread.sleep(60L)
            }
            assertTrue("Expected Pronounce word speaker button next to the headword", clicked)
            val waitSpoken = System.currentTimeMillis() + 3_000L
            while (System.currentTimeMillis() < waitSpoken && spoken.isEmpty()) Thread.sleep(50L)
            assertEquals(listOf("きょう" to BookLanguage.Japanese), spoken.toList())

            // Hiding "speak" removes the speaker button.
            inst.runOnMainSync { hideSpeak = true }
            val hideDeadline = System.currentTimeMillis() + 3_000L
            var stillPresent = true
            while (System.currentTimeMillis() < hideDeadline && stillPresent) {
                inst.runOnMainSync {
                    val tree = root(activity.window.decorView)?.semanticsOwner?.unmergedRootSemanticsNode
                    stillPresent = tree != null && clickByDescription(tree, "Pronounce word")
                }
                if (stillPresent) Thread.sleep(60L)
            }
            assertEquals("Expected Pronounce word button to hide when disabled", false, stillPresent)
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }
}
