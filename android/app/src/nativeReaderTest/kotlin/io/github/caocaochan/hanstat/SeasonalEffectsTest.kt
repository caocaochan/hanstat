package io.github.caocaochan.hanstat

import android.content.Intent
import android.graphics.Bitmap
import android.view.FrameMetrics
import android.view.Window
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.core.view.WindowCompat
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.SeasonStage
import io.github.caocaochan.hanstat.readerbridge.mascotHat
import io.github.caocaochan.hanstat.readerbridge.seasonBehind
import io.github.caocaochan.hanstat.readerbridge.seasonLive
import io.github.caocaochan.hanstat.readerbridge.seasonTop
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.LocalDate
import java.util.concurrent.CopyOnWriteArrayList
import org.junit.Assert.*
import org.junit.Test

class SeasonalEffectsTest {
    private val days = listOf(
        "2027-02-06", "2027-02-20", "2027-04-01", "2027-07-20", "2027-09-12", "2027-09-15",
        "2027-10-20", "2027-10-31", "2027-12-24", "2027-12-31",
    )

    @Test
    fun calendarAndDrawingData() {
        assertNull(seasonOn(LocalDate.parse("2027-01-10")))
        val seasons = days.map { seasonOn(LocalDate.parse(it))!! }
        assertEquals(days.size, seasons.toSet().size)
        for (season in seasons) {
            val hat = mascotHat(season, 10u)
            assertEquals(hat.width * hat.height * 4, hat.rgba.size)
            assertEquals(9 * 12, hat.tops.size)
            fun behind(seconds: Float) =
                seasonBehind(season, SeasonStage(412f, 892f, true, true, 22f, 100f, 143f, emptyList(), seconds))
            assertFalse(behind(0f).contentEquals(behind(1f)))
            assertWhole(behind(3f))
            assertWhole(seasonTop(season, 1u, 368f, true))
            assertWhole(seasonLive(season, 0u, 368f, 3f, true, true))
        }
    }

    /** The painter reads exactly what was packed. */
    private fun assertWhole(packed: ByteArray) {
        val data = ByteBuffer.wrap(packed).order(ByteOrder.LITTLE_ENDIAN)
        val marks = data.int + data.int
        val shapes = data.int
        val points = data.int
        data.position(data.position() + marks * 16)
        var last = 0
        repeat(shapes) {
            data.position(data.position() + 12)
            repeat(data.int) {
                val end = data.int
                assertTrue(end > last)
                last = end
            }
        }
        assertEquals(points, last)
        assertEquals(points * 8, data.remaining())
    }

    /**
     * Opt-in look at each season with sample books, without changing the device's time: writes
     * pictures and frame times to the app's external files. Arguments: seasonPreview=true, and
     * optionally days, theme (Dark or Light), still=true for reduced motion and app=true for the
     * app itself with its own books and theme in place of the samples.
     */
    @Test
    fun previewHome() {
        val arguments = InstrumentationRegistry.getArguments()
        org.junit.Assume.assumeTrue(!BuildConfig.EREADER_BUILD && arguments.getString("seasonPreview") == "true")
        val theme = Appearance.valueOf(arguments.getString("theme") ?: "Dark")
        val still = arguments.getString("still") == "true"
        val app = arguments.getString("app") == "true"
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val folder = File(instrumentation.targetContext.getExternalFilesDir(null), "seasons").apply { mkdirs() }
        val intent = Intent(instrumentation.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = instrumentation.startActivitySync(intent) as MainActivity
        val times = StringBuilder()
        try {
            for (day in arguments.getString("days")?.split(',') ?: (days + "2027-01-10")) {
                val season = seasonOn(LocalDate.parse(day))
                instrumentation.runOnMainSync {
                    seasonDay = LocalDate.parse(day)
                    if (!app) activity.setContent {
                        YeduTheme(theme) {
                            // Replacing MainActivity's content also replaces its system bar setup.
                            val dark = LocalYedu.current.dark
                            SideEffect {
                                WindowCompat.getInsetsController(activity.window, activity.window.decorView).apply {
                                    isAppearanceLightStatusBars = !dark
                                    isAppearanceLightNavigationBars = !dark
                                }
                            }
                            val motion = LocalYeduMotion.current
                            CompositionLocalProvider(
                                LocalSeason provides season,
                                LocalYeduMotion provides if (still) motion.copy(enabled = false) else motion,
                            ) {
                                Box(Modifier.fillMaxSize().background(LocalYedu.current.base).systemBarsPadding()) {
                                    HomeScreen(PreviewLibrary, null, null, 30, TodayReadingSummary(), true, {}, {}, {}, {}, {})
                                    MascotOnHome(Modifier.align(Alignment.BottomEnd))
                                }
                            }
                        }
                    }
                }
                instrumentation.waitForIdleSync()
                Thread.sleep(1_500)
                val frames = CopyOnWriteArrayList<Long>()
                val parts = listOf(
                    "draw" to FrameMetrics.DRAW_DURATION, "sync" to FrameMetrics.SYNC_DURATION,
                    "commands" to FrameMetrics.COMMAND_ISSUE_DURATION, "gpu" to FrameMetrics.GPU_DURATION,
                ).map { (name, metric) -> Triple(name, metric, CopyOnWriteArrayList<Long>()) }
                val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
                    frames += metrics.getMetric(FrameMetrics.TOTAL_DURATION)
                    for ((_, metric, all) in parts) all += metrics.getMetric(metric)
                }
                val handler = android.os.Handler(android.os.Looper.getMainLooper())
                instrumentation.runOnMainSync { activity.window.addOnFrameMetricsAvailableListener(listener, handler) }
                Thread.sleep(3_000)
                instrumentation.runOnMainSync { activity.window.removeOnFrameMetricsAvailableListener(listener) }
                val sorted = frames.sorted()
                if (sorted.isNotEmpty()) {
                    val ms = { at: Double -> "%.1f".format(sorted[((sorted.size - 1) * at).toInt()] / 1e6) }
                    val each = parts.joinToString { (name, _, all) -> "$name %.1f".format(all.sorted()[all.size / 2] / 1e6) }
                    times.appendLine("$day ${sorted.size} frames, median ${ms(0.5)} ms, 95 % ${ms(0.95)} ms ($each)")
                } else times.appendLine("$day no frames")
                File(folder, "$day-$theme${if (still) "-still" else ""}${if (app) "-app" else ""}.png").outputStream().use {
                    instrumentation.uiAutomation.takeScreenshot().compress(Bitmap.CompressFormat.PNG, 100, it)
                }
            }
            File(folder, "times-$theme${if (still) "-still" else ""}${if (app) "-app" else ""}.txt").writeText(times.toString())
        } finally {
            instrumentation.runOnMainSync {
                seasonDay = null
                activity.finish()
            }
        }
    }
}
