package io.github.caocaochan.hanstat

import android.content.ClipboardManager
import android.content.Intent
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

    private fun groups(case: String): List<DictionaryLookupGroup> {
        val cedict = sense(
            "CC-CEDICT", line(span("verb", GlossPill.PART_OF_SPEECH), span("spoken", GlossPill.PART_OF_SPEECH)),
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
                    Box(Modifier.fillMaxSize().background(LocalYedu.current.base).clickable { open = true }.safeDrawingPadding()) {
                        Text(sampleText, color = LocalYedu.current.text)
                        ReaderLookupSheet(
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
        inst.waitForIdleSync()
        log("shown")
        Thread.sleep(hold * 1000)
        koStore?.close()
        if (koStore != null) java.io.File(inst.targetContext.filesDir, koStoreDirName).deleteRecursively()
        activity.finish()
    }
}
