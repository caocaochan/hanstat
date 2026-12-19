package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.Paint
import android.graphics.Typeface
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.TextEncoding
import io.github.caocaochan.hanstat.readerbridge.TextLanguage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * The shared composer on the device (`NativeTypeset`, JNI): chapter composition time (logcat
 * `YeduTypesetBench`), vertical marks by region, and sample pages rendered to PNG for inspection.
 *
 * Measured 2026-12-15 on a Pixel 8 Pro, 400 paragraphs: Chinese 52 ms horizontal and 48 ms
 * vertical, Korean 39 / 40 ms, against 106 / 84 and 84 / 76 ms for the Kotlin composer it
 * replaced (identical line breaks), and 296 / 393 ms when called through UniFFI.
 */
@RunWith(AndroidJUnit4::class)
class TypesetBenchmarkTest {
    private val zh = listOf(
        "池唐抬眼看了她一眼，没有动弹，连到了她该下车的那一站她也没动，等到那大妈下车了，她才跟着下车。",
        "“你说什么？”他停下来看了很久——然后才说……「算了吧。」用Python写的程序跑了2024次，结果还是一样。",
        "温柔的春风吹过湖面，仔细听见门外的脚步声。莫名其妙地笑了起来，见了一面就走了，留下一本《红楼梦》和三封信。",
        "第二天清早，雾还没有散，村口的老槐树下已经站满了人：有挑着担子的，有抱着孩子的，也有什么都不拿、只是来看热闹的。",
    )
    private val ko = listOf(
        "대한민국의 수도는 서울이고 가장 큰 도시이기도 하다. 그는 아무 말 없이 창밖을 바라보았다.",
        "“정말 그렇게 생각해?” 그녀가 물었다. 우리는 2024년 여름에 처음 만났고, 그 뒤로 자주 연락했다.",
        "아침 일찍 일어나 산책을 나갔다가 오래된 서점에 들러 책 몇 권을 샀다. 집에 돌아오니 비가 내리기 시작했다.",
    )

    private fun chapter(samples: List<String>): List<String> =
        List(400) { i -> buildString { repeat(1 + i % 4) { append(samples[(i + it) % samples.size]) } } }

    private fun time(rounds: Int, block: () -> Unit): Long {
        block() // warm-up
        return List(rounds) { val t = System.nanoTime(); block(); System.nanoTime() - t }.sorted()[rounds / 2] / 1000
    }

    @Test
    fun chapterCompositionTime() {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = 58f
            typeface = Typeface.SERIF
        }
        val em = paint.textSize
        for ((name, korean, paras) in listOf(Triple("zh", false, chapter(zh)), Triple("ko", true, chapter(ko)))) {
            val widths = paras.map { p -> FloatArray(p.length).also { paint.getTextWidths(p, it) } }
            var lines = 0
            val h = time(7) {
                lines = 0
                for (k in paras.indices) {
                    lines += EastAsianTypography.composeHorizontal(
                        paras[k], widths[k], paint, em, 980f, em * 2, korean, true, true, true, KoreanLineBreaks.Auto,
                    ).size
                }
            }
            val v = time(7) {
                val lang = if (korean) BookLanguage.Korean else BookLanguage.Simplified
                for (p in paras) EastAsianTypography.composeVertical(p, paint, em, 1600f, em * 2, lang, true, true, true)
            }
            Log.i(
                "YeduTypesetBench",
                "$name chapter of ${paras.size} paragraphs, ${paras.sumOf { it.length }} chars, $lines lines: " +
                    "horizontal ${h}us vertical ${v}us",
            )
            assertTrue(lines > 0)
        }
    }

    /**
     * 、。，：； in vertical text follow the font's region: mainland fonts set them in a corner
     * (the vertical presentation form), Taiwan fonts centre them (the glyph as it is).
     */
    @Test
    fun verticalMarksFollowTheFontRegion() {
        fun paint(tag: String) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = 40f
            typeface = Typeface.SERIF
            textLocale = java.util.Locale.forLanguageTag(tag)
        }
        val hans = paint("zh-Hans")
        val hant = paint("zh-Hant")
        for ((mark, form) in listOf('，' to "︐", '、' to "︑", '。' to "︒", '：' to "︓", '；' to "︔")) {
            assertEquals("$mark zh-Hans", form, EastAsianTypography.verticalForm(mark.code, hans, BookLanguage.Simplified))
            assertNull("$mark zh-Hant", EastAsianTypography.verticalForm(mark.code, hant, BookLanguage.Traditional))
        }
        assertEquals("﹁", EastAsianTypography.verticalForm('「'.code, hant, BookLanguage.Traditional))
    }

    /**
     * Sample pages (vertical and horizontal, and vertical with Traditional's centred marks) with
     * sideways Latin, numbers set across, squeezed punctuation and ruby, as PNGs in the test app's external cache for `adb pull`.
     */
    @Test
    fun renderSamplePages() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val outDir = File(target.getExternalFilesDir(null), "typeset-samples").apply { mkdirs() }
        val epub = File(target.cacheDir, "typeset-samples.epub")
        writeEpub(
            epub,
            listOf(
                "他打开MacBook Pro，输入了3行Python代码。时间是12点05分，「真的吗！？」她问。",
                "2024年发布的iOS 18支持A级功能，售价999元（约合US$139）。",
                "第二天清早，<ruby>雾<rt>wù</rt></ruby>还没有散，村口的老槐树下已经站满了人：有挑着担子的，有抱着孩子的，也有什么都不拿、只是来看热闹的。",
                "“你说什么？”他停下来看了很久——然后才说……「算了吧。」",
                "温柔的春风吹过湖面，仔细听见门外的脚步声。莫名其妙地笑了起来，见了一面就走了，留下一本《红楼梦》和三封信。",
            ),
        )
        try {
            ReaderBook.open(epub.path, TextEncoding.AUTO, TextLanguage.AUTO).use { reader ->
                val chapter = NativeBookSession(reader, "typeset-samples").chapter("样章", 0)
                val density = target.resources.displayMetrics.density
                val palette = ReaderTheme.Paper.palette(
                    YeduPalette(
                        dark = false,
                        base = androidx.compose.ui.graphics.Color(0xFFF6EEE3),
                        mantle = androidx.compose.ui.graphics.Color(0xFFE6E9EF),
                        crust = androidx.compose.ui.graphics.Color(0xFFDCE0E8),
                        surface = androidx.compose.ui.graphics.Color(0xFFCCD0DA),
                        border = androidx.compose.ui.graphics.Color(0xFFBCC0CC),
                        text = androidx.compose.ui.graphics.Color(0xFF302723),
                        muted = androidx.compose.ui.graphics.Color(0xFF5C5F77),
                        accent = androidx.compose.ui.graphics.Color(0xFF1E66F5),
                        onAccent = androidx.compose.ui.graphics.Color(0xFFEFF1F5),
                        teal = androidx.compose.ui.graphics.Color(0xFF179299),
                        mauve = androidx.compose.ui.graphics.Color(0xFF8839EF),
                        red = androidx.compose.ui.graphics.Color(0xFFD20F39),
                    ),
                    "#F6EEE3",
                    "#302723",
                )
                for ((language, vertical) in listOf(
                    BookLanguage.Simplified to true,
                    BookLanguage.Simplified to false,
                    BookLanguage.Traditional to true,
                )) {
                    val laid = NativeReaderLayoutEngine.layout(
                        language = language,
                        chapter = chapter,
                        fullPageBitmap = null,
                        widthPx = 1080,
                        heightPx = 1500,
                        density = density,
                        fontScale = 1f,
                        layout = ReaderLayout(fontSize = 22f, vertical = vertical, spread = false, showRuby = true),
                    )
                    InstrumentationRegistry.getInstrumentation().runOnMainSync {
                        val view = NativePageView(target)
                        view.measure(
                            android.view.View.MeasureSpec.makeMeasureSpec(1080, android.view.View.MeasureSpec.EXACTLY),
                            android.view.View.MeasureSpec.makeMeasureSpec(1500, android.view.View.MeasureSpec.EXACTLY),
                        )
                        view.layout(0, 0, 1080, 1500)
                        val bitmap = Bitmap.createBitmap(1080, 1500, Bitmap.Config.ARGB_8888)
                        try {
                            view.show(laid, 0, language, ReaderFont.Serif, palette, match = null, saved = emptyList(), spoken = null, vocabulary = VocabularyOverlay())
                            view.draw(android.graphics.Canvas(bitmap))
                            val name = (if (vertical) "vertical" else "horizontal") + (if (language == BookLanguage.Traditional) "-tc" else "")
                            File(outDir, "$name.png").outputStream().use {
                                bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)
                            }
                        } finally {
                            bitmap.recycle()
                        }
                    }
                    assertTrue(laid.pages.isNotEmpty())
                }
            }
        } finally {
            epub.delete()
        }
    }

    private fun writeEpub(file: File, paragraphs: List<String>) {
        val body = paragraphs.joinToString("") { "<p>$it</p>" }
        val entries = mapOf(
            "META-INF/container.xml" to """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""",
            "package.opf" to """<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>排版样章</dc:title><dc:language>zh-Hans</dc:language></metadata>
              <manifest><item id="a" href="chapter.xhtml" media-type="application/xhtml+xml"/></manifest>
              <spine><itemref idref="a"/></spine></package>""",
            "chapter.xhtml" to """<html xmlns="http://www.w3.org/1999/xhtml"><body>$body</body></html>""",
        )
        ZipOutputStream(file.outputStream()).use { zip ->
            entries.forEach { (name, content) ->
                zip.putNextEntry(ZipEntry(name))
                zip.write(content.toByteArray(Charsets.UTF_8))
                zip.closeEntry()
            }
        }
    }
}
