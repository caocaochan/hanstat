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
        return when (case) {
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
        val language = when (case) { "ja" -> BookLanguage.Japanese; "de" -> BookLanguage.German; else -> BookLanguage.Simplified }
        val groups = groups(case)
        val word = args.getString("word")?.toFloat() ?: 600f
        val activity = inst.startActivitySync(Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
        val clipboard = activity.getSystemService(ClipboardManager::class.java)
        fun log(what: String) = Log.i("YeduPreview", what.replace("\n", "⏎"))
        inst.runOnMainSync {
            clipboard.addPrimaryClipChangedListener { log("clip: " + clipboard.primaryClip?.getItemAt(0)?.text) }
            activity.setContent {
                YeduTheme(if (args.getString("light") != null) Appearance.Light else Appearance.Dark) {
                    var open by remember { mutableStateOf(true) }
                    var playing by remember { mutableStateOf(false) }
                    var known by remember { mutableStateOf(false) }
                    Box(Modifier.fillMaxSize().background(LocalYedu.current.base).clickable { open = true }.safeDrawingPadding()) {
                        Text("他们一边走一边说话。\n".repeat(40), color = LocalYedu.current.text)
                        ReaderLookupSheet(
                            visible = open, groups = groups, selectedText = groups.firstOrNull()?.term ?: "凵凵", language = language, sample = false,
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
                            onNestedLookup = { r, l -> log("nested ${r.text} ${r.utf16Offset}"); PopupLookupResult(groups("short"), l) },
                        )
                    }
                }
            }
        }
        inst.waitForIdleSync()
        log("shown")
        Thread.sleep(hold * 1000)
        activity.finish()
    }
}
