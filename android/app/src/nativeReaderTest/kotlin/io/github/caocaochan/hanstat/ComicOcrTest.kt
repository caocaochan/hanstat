package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.os.Debug
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * PP-OCRv6 on the device, through the packed ONNX Runtime. Downloads the models (45 MB) the
 * first time and leaves them. Times and memory go to logcat `YeduComicOcr`.
 */
@RunWith(AndroidJUnit4::class)
class ComicOcrTest {
    /** Two panels side by side: the left one's lower balloon comes before the right one. */
    private fun page(texts: List<String>): Bitmap {
        val page = Bitmap.createBitmap(1200, 1660, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(page)
        canvas.drawColor(Color.WHITE)
        val grey = Paint().apply { color = Color.rgb(170, 190, 180) }
        canvas.drawRect(30f, 30f, 585f, 1630f, grey)
        canvas.drawRect(615f, 30f, 1170f, 1630f, grey)
        val balloon = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE }
        val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.BLACK
            textSize = 44f
        }
        val places = listOf(80f to 150f, 80f to 900f, 660f to 200f)
        for ((text, place) in texts.zip(places)) {
            val (x, y) = place
            canvas.drawRoundRect(x - 30, y - 70, x + 440, y + 50, 40f, 40f, balloon)
            canvas.drawText(text, x, y, ink)
        }
        return page
    }

    @Test
    fun readsThreeLanguagesInPanelOrder() = runBlocking {
        val store = ComicOcrStore(InstrumentationRegistry.getInstrumentation().targetContext)
        store.download(korean = true) {}
        assertTrue(store.isDownloaded(korean = true))
        assertEquals(0L, store.downloadBytes(korean = true))
        val pages = listOf(
            "zh" to listOf("今天天气真好啊！", "我们一起去公园吧。", "你在说什么？"),
            "ja" to listOf("今日はいい天気ですね", "一緒に行きましょう", "何を言っているの"),
            "ko" to listOf("오늘은 날씨가 좋다", "우리 같이 가자", "무슨 말이야"),
        )
        for ((language, texts) in pages) {
            val page = page(texts)
            val times = List(4) {
                val start = System.nanoTime()
                val text = store.read(page, language, rightToLeft = false)
                val bubbles = text.bubbles()
                assertEquals(texts, bubbles.map { it.text })
                bubbles.forEachIndexed { i, bubble ->
                    val end = bubble.text.length.toUInt()
                    val last = text.rects(i.toUInt(), end - 1u, end).single()
                    assertTrue(last.x1 <= bubble.rect.x1 + 1f)
                    val spot = text.at((last.x0 + last.x1) / 2, (last.y0 + last.y1) / 2, 0f)
                    assertEquals(i to end - 1u, spot?.let { it.bubble.toInt() to it.offset })
                }
                (System.nanoTime() - start) / 1_000_000
            }
            Log.i("YeduComicOcr", "$language $times ms, native heap ${Debug.getNativeHeapAllocatedSize() / 1_000_000} MB")
        }
        store.unload()
        Log.i("YeduComicOcr", "unloaded, native heap ${Debug.getNativeHeapAllocatedSize() / 1_000_000} MB")
        assertEquals(pages[0].second, store.read(page(pages[0].second), "zh", false).bubbles().map { it.text })
    }
}
