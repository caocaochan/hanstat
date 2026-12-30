package io.github.caocaochan.hanstat

import android.content.Intent
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.unit.round
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

class MascotPixelTest {
    @Test
    fun snapToFirstWholeMultiple() {
        for (density in listOf(1f, 1.25f, 1.5f, 2f, 2.625f, 3f, 3.5f)) {
            for (step in MASCOT_SCALE_MIN..MASCOT_SCALE_MAX) {
                val requested = density * mascotDpPerPixel(step)
                for (source in 1..2) {
                    val scale = mascotPixelScale(requested, source)
                    assertEquals(0, scale % source)
                    assertTrue(scale >= requested && scale - source < requested)
                }
            }
        }
    }

    @Test
    fun resourcesRetainSourceResolution() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        for (design in listOf(1, 48) + (49..MASCOT_DESIGNS)) {
            for (night in listOf(false, true)) {
                val sheet = requireNotNull(loadMascotSheet(context, design, night)) { "Missing sheet $design night=$night" }
                val source = if (design == 1 || design >= 49) 2 else 1
                assertEquals(70 * 12 * source, sheet.width)
                assertEquals(78 * 9 * source, sheet.height)
                sheet.recycle()
            }
        }
    }

    @Test
    fun chineseVariantsShareOnlyTheirOwnExclusiveClips() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val chinese = mascotLangTabs().single { it.tag == mascotDesignLangTag(1) }
        assertEquals(listOf(1, 59) + (2..11) + (55..58) + (60..61), chinese.designs)
        val variants = listOf(
            1 to "wuxian", 59 to "wangji", 60 to "wuxian", 61 to "wangji",
            55 to "zhaoye", 56 to "yunjian", 57 to "zhaoye", 58 to "yunjian",
        )
        for ((design, name) in variants) {
            for (i in 0 until 26) {
                val common = lineResource(context, 3, i)
                assertNotEquals(0, common)
                assertEquals(common, lineResource(context, design, i))
            }
            for (i in 26..30) {
                val clip = lineResource(context, design, i)
                assertNotEquals(0, clip)
                assertEquals("mascot_${name}_0${i - 25}", context.resources.getResourceEntryName(clip))
            }
            assertEquals(0, lineResource(context, design, 31))
        }
        assertEquals(0, lineResource(context, 3, 26))
        assertEquals("mascot_wanglin_01", context.resources.getResourceEntryName(lineResource(context, 8, 26)))
    }

    @Test
    fun exclusiveClipsDecodeForLipSync() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        for (design in listOf(1, 59, 55, 56)) {
            for (i in 26..30) {
                val clip = lineResource(context, design, i)
                val rms = requireNotNull(decodeMascotRmsBuckets(context, clip)) {
                    "Cannot decode design $design line $i"
                }
                assertTrue("No mouth movement for $design line $i", rms.any { it > 0.032f })
            }
        }
    }

    /** Optional live comparison on the scratch app. Copy only its window. */
    @Test
    fun preview() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val preview = InstrumentationRegistry.getArguments().getString("mascotPreview")
        assumeTrue(context.packageName.endsWith(".scratch") && (preview == "true" || preview == "chinese"))
        val activity = instrumentation.startActivitySync(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        val designs = if (preview == "chinese") {
            listOf(1, 59, 60, 61, 55, 56, 57, 58)
        } else {
            listOf(1, 48, 49, 50, 51, 52, 53, 54)
        }
        val positions = mutableMapOf<Int, androidx.compose.ui.unit.IntOffset>()
        try {
            instrumentation.runOnMainSync {
                activity.setContent {
                    Column(Modifier.fillMaxSize().background(Color(0xFFFFF8E8)), verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
                        horizontalAlignment = androidx.compose.ui.Alignment.CenterHorizontally) {
                        for (pair in designs.chunked(2)) {
                            Row {
                                for (design in pair) {
                                    MascotLivePreview(design, false, 3, Modifier.onGloballyPositioned {
                                        positions[design] = it.positionInWindow().round()
                                    })
                                }
                            }
                        }
                    }
                }
            }
            instrumentation.waitForIdleSync()
            Thread.sleep(1500)
            val view = activity.window.decorView
            val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
            val ready = CountDownLatch(1)
            var status = -1
            PixelCopy.request(activity.window, bitmap, { status = it; ready.countDown() }, Handler(Looper.getMainLooper()))
            assertTrue(ready.await(5, TimeUnit.SECONDS))
            assertEquals(PixelCopy.SUCCESS, status)
            File(context.getExternalFilesDir(null), "mascot.png").outputStream().use {
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)
            }
            for (design in designs) {
                val origin = positions.getValue(design)
                val sheet = requireNotNull(loadMascotSheet(context, design, false))
                val source = sheet.width / (70 * FRAMES)
                val scale = mascotPixelScale(context.resources.displayMetrics.density * mascotDpPerPixel(3), source)
                val multiple = scale / source
                for (y in 0 until 78 * scale) for (x in 0 until 70 * scale) {
                    val pixel = sheet.getPixel(x / multiple, y / multiple)
                    if (pixel ushr 24 == 255 && pixel != bitmap.getPixel(origin.x + x, origin.y + y)) {
                        fail("Design $design changed an opaque pixel at $x,$y")
                    }
                }
                sheet.recycle()
            }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
        }
    }
}
