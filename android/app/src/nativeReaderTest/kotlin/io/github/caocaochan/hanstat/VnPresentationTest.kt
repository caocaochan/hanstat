package io.github.caocaochan.hanstat

import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.SystemClock
import android.view.MotionEvent
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.unit.dp
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.ui.Modifier
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class VnPresentationTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext

    @Test
    fun speakerAndSceneChoices() {
        assertEquals("沈青", vnSpeaker("沈青问道：「还记得吗？」", null))
        assertEquals("Alice", vnSpeaker("“Hi.”", "Alice:"))
        assertNull(vnSpeaker("她说：「你好。」", null))
        assertNull(vnSpeaker("「嗯。」", null))
        val root = File(context.cacheDir, "vn-test-" + UUID.randomUUID()).apply { mkdirs() }
        val isolated = object : ContextWrapper(context) {
            override fun getFilesDir() = root
            override fun getSharedPreferences(name: String, mode: Int) =
                super.getSharedPreferences(root.name, mode)
        }
        try {
            val store = VnSettingsStore(isolated)
            assertEquals("chapter", store.load().backgroundId)
            val chosen = VnSettings(style = VnStyle.Afterglow, autoSeconds = 12, autoVoice = true,
                transitions = false, nameplates = false, background = "snow")
            store.save(chosen)
            assertEquals(chosen, store.load())
            store.save(store.load().copy(style = VnStyle.MoonGate))
            assertEquals("snow", store.load().backgroundId)
            val src = File(root, "scene.webp")
            for (id in vnScenes.keys) {
                context.assets.open("vn/$id.webp").use { input -> src.outputStream().use { input.copyTo(it) } }
                assertTrue(BitmapFactory.decodeFile(src.path).width >= 1500)
            }
            val key = importVnScene(isolated, Uri.fromFile(src))
            assertTrue(src.delete())
            VnSettingsStore(isolated, "a").save(chosen.copy(background = key))
            VnSettingsStore(isolated, "b").save(chosen.copy(background = "desk", style = VnStyle.MoonGate))
            assertEquals(key, VnSettingsStore(isolated, "a").load().backgroundId)
            assertEquals(VnStyle.MoonGate, VnSettingsStore(isolated, "a").load().style)
            assertEquals("desk", VnSettingsStore(isolated, "b").load().backgroundId)
            assertEquals("snow", VnSettingsStore(isolated, "unopened").load().backgroundId)
            assertNotNull(BitmapFactory.decodeFile(File(root, "vn-backgrounds/$key.jpg").path))
        } finally {
            context.deleteSharedPreferences(root.name)
            root.deleteRecursively()
        }
    }

    @Test
    fun sentenceGroupsSpanParagraphsAndKeepSourceOffsets() {
        val chapter = ReaderChapter("测试", listOf("甲。", " 乙。", "丙。 丁。"),
            rubyByParagraph = mapOf(1 to listOf(ReaderRuby("乙", "yǐ", 1))))
        for ((grouping, expected) in listOf(
            VnGrouping.OneSentence to listOf("甲。", "乙。", "丙。", "丁。"),
            VnGrouping.TwoSentences to listOf("甲。\n乙。", "丙。 丁。"),
            VnGrouping.ThreeSentences to listOf("甲。\n乙。\n丙。", "丁。"),
            VnGrouping.Paragraph to listOf("甲。", "乙。", "丙。 丁。"),
        )) {
            val slides = buildVnSlides(chapter, VnSettings(grouping = grouping))
            assertEquals(expected, slides.map { it.previewText })
            val second = slides[slides.indexForOffset(4)] as VnSlide.Text
            val visible = sliceChapterForVnSlide(chapter, second)
            val index = visible.paragraphs.indexOf("乙。")
            assertEquals(4, visible.source?.starts?.get(index))
            assertEquals(0, visible.rubyByParagraph[index]?.single()?.offset)
            if (grouping == VnGrouping.ThreeSentences) {
                assertEquals(listOf("甲。", "乙"), sliceChapterForVnSlide(chapter, second, 4).paragraphs)
            }
        }
    }

    @Test
    fun automaticAdvanceWaitsForVoiceAndPausesForLookup() {
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = instrumentation.startActivitySync(intent) as MainActivity
        try {
            val chapter = ReaderChapter("测试", listOf("明月几时有？", "把酒问青天。"))
            for (voice in listOf(false, true)) {
                val settings = VnSettings(background = "desk", typewriter = false, autoVoice = voice, autoSeconds = 1)
                val slides = buildVnSlides(chapter, settings)
                val perf = ReaderPerformance()
                val controller = VnViewportController()
                val paused = androidx.compose.runtime.mutableStateOf(true)
                val done = kotlinx.coroutines.CompletableDeferred<Boolean>()
                val next = CountDownLatch(1)
                val started = CountDownLatch(1)
                instrumentation.runOnMainSync {
                    activity.setContent {
                        YeduTheme(Appearance.Dark) {
                            VisualNovelViewport(BookLanguage.Simplified, chapter, slides, 0, settings,
                                ReaderLayout(visualNovel = true), LocalYedu.current, VocabularyOverlay(), emptyList(),
                                null, null, emptySet(), {}, perf, perf, paused.value, false, false,
                                onStepSlide = { if (it == 1) next.countDown() }, onChapterAdvance = {}, onWordTap = { _, _ -> },
                                onSelection = {}, onLinkTap = {}, onBlankTap = null,
                                onOpenBacklog = {}, onOpenVnSettings = {}, controller = controller,
                                speakAndWait = { started.countDown(); done.await() })
                        }
                    }
                }
                instrumentation.waitForIdleSync()
                instrumentation.runOnMainSync {
                    activity.window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    controller.autoRunning = true
                }
                assertFalse(next.await(1200, TimeUnit.MILLISECONDS))
                assertEquals(1L, started.count)
                instrumentation.runOnMainSync { paused.value = false }
                if (voice) {
                    assertTrue(started.await(3, TimeUnit.SECONDS))
                    assertFalse(next.await(500, TimeUnit.MILLISECONDS))
                    done.complete(true)
                }
                val advanced = next.await(4, TimeUnit.SECONDS)
                assertTrue("voice=$voice, state=${activity.lifecycle.currentState}, running=${controller.autoRunning}, slides=${slides.size}", advanced)
                instrumentation.runOnMainSync { controller.autoRunning = false }
            }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
        }
    }

    /** Explicit visual proof run. Use an in-memory chapter, never the reader's saved position. */
    @Test
    fun previewScenes() {
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = instrumentation.startActivitySync(intent) as MainActivity
        val prefsName = "vn-gate-test-" + UUID.randomUUID()
        val isolated = object : ContextWrapper(context) {
            override fun getSharedPreferences(name: String, mode: Int) =
                super.getSharedPreferences(prefsName, mode)
        }
        val gateStore = VnSettingsStore(isolated, "book-a")
        val stepped = CountDownLatch(1)
        try {
            val chapter = ReaderChapter("灯火阑珊", listOf("她回过头，朝我笑了笑。", "沈青说：「你还记得吗？三年前的今天，我们也是在这座桥上放的河灯。」", "天色渐暗。"))
            val controller = VnViewportController()
            for ((i, tag) in (VnStyle.entries.map { it.name } + listOf("Settings", "Solid")).withIndex()) {
                val style = VnStyle.entries.getOrNull(i) ?: VnStyle.Wisteria
                val settings = VnSettings(style = style, background = listOf("lanterns", "spring", "grove", "lanterns", "desk")[i],
                    grouping = if (tag == "Solid") VnGrouping.ThreeSentences else VnGrouping.OneSentence, typewriter = false)
                val slides = buildVnSlides(chapter, settings)
                val perf = ReaderPerformance()
                instrumentation.runOnMainSync {
                    activity.setContent {
                        YeduTheme(Appearance.Dark) {
                            if (tag == "Settings") {
                                androidx.compose.material3.Surface(color = LocalYedu.current.base) {
                                    Column(Modifier.fillMaxSize().systemBarsPadding().verticalScroll(rememberScrollState()).padding(16.dp)) {
                                        VnSettingsPanel(settings, false, {}, {}, {}, {})
                                    }
                                }
                            } else VisualNovelViewport(BookLanguage.Simplified, chapter, slides, 1, settings,
                                ReaderLayout(visualNovel = true), LocalYedu.current, VocabularyOverlay(), emptyList(),
                                null, null, emptySet(), {}, perf, perf, false, false, false,
                                onStepSlide = { stepped.countDown() }, onChapterAdvance = {}, onWordTap = { _, _ -> },
                                onSelection = {}, onLinkTap = {}, onBlankTap = null,
                                onOpenBacklog = {}, onOpenVnSettings = {}, controller = controller,
                                gateStore = gateStore,
                                modifier = Modifier.fillMaxSize().systemBarsPadding())
                        }
                    }
                }
                instrumentation.waitForIdleSync()
                Thread.sleep(1100)
                val decor = activity.window.decorView
                if (style == VnStyle.MoonGate && decor.height > decor.width) {
                    val start = SystemClock.uptimeMillis()
                    fun touch(action: Int, x: Float) {
                        instrumentation.runOnMainSync {
                            val ev = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action,
                                decor.width * x, decor.height * .25f, 0)
                            activity.dispatchTouchEvent(ev)
                            ev.recycle()
                        }
                    }
                    touch(MotionEvent.ACTION_DOWN, .58f)
                    for (step in 1..6) {
                        Thread.sleep(24)
                        touch(MotionEvent.ACTION_MOVE, .58f - step * .04f)
                    }
                    touch(MotionEvent.ACTION_UP, .34f)
                    instrumentation.waitForIdleSync()
                    assertEquals(1L, stepped.count)
                    assertTrue(VnSettingsStore(isolated, "book-a").gatePosition("grove") > .65f)
                    assertEquals(.5f, gateStore.gatePosition("spring"), .001f)
                    assertEquals(.5f, VnSettingsStore(isolated, "book-b").gatePosition("grove"), .001f)
                }
                val shot = Bitmap.createBitmap(decor.width, decor.height, Bitmap.Config.ARGB_8888)
                val done = java.util.concurrent.CountDownLatch(1)
                var result = -1
                android.view.PixelCopy.request(activity.window, shot, {
                    result = it
                    done.countDown()
                }, android.os.Handler(activity.mainLooper))
                assertTrue(done.await(4, java.util.concurrent.TimeUnit.SECONDS))
                assertEquals(android.view.PixelCopy.SUCCESS, result)
                File(context.cacheDir, "vn-$tag.png").outputStream().use { shot.compress(Bitmap.CompressFormat.PNG, 100, it) }
                shot.recycle()
            }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
            context.deleteSharedPreferences(prefsName)
        }
    }
}
