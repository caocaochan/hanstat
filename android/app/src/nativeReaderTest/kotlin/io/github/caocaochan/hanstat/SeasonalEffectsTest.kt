package io.github.caocaochan.hanstat

import android.content.Intent
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.mascotHat
import io.github.caocaochan.hanstat.readerbridge.seasonalEffects
import io.github.caocaochan.hanstat.readerbridge.snowFrame
import io.github.caocaochan.hanstat.readerbridge.snowRidge
import org.junit.Assert.*
import org.junit.Test

class SeasonalEffectsTest {
    @Test
    fun calendarAndDrawingData() {
        for (day in 1..31) {
            val effects = seasonalEffects(12u, day.toUByte(), true)
            assertTrue(effects.snow && effects.hat)
        }
        for (effects in listOf(
            seasonalEffects(11u, 30u, true),
            seasonalEffects(1u, 1u, true),
            seasonalEffects(12u, 1u, false),
        )) {
            assertFalse(effects.snow || effects.hat)
        }
        val art = mascotHat(10u)
        assertEquals(art.width * art.height * 4, art.rgba.size)
        assertEquals(12, art.tops.size)
        assertEquals(0f, snowRidge(320f, 0u).first())
        val start = snowFrame(412f, 892f, 0f)
        assertEquals(0, start.size % 16)
        assertFalse(start.contentEquals(snowFrame(412f, 892f, 1f)))
    }

    /** Opt-in visual check using sample books and a supplied date, without changing device time. */
    @Test
    fun previewHome() {
        org.junit.Assume.assumeTrue(!BuildConfig.EREADER_BUILD && InstrumentationRegistry.getArguments().getString("snowPreview") == "true")
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val intent = Intent(instrumentation.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = instrumentation.startActivitySync(intent) as MainActivity
        val december = seasonalEffects(12u, 1u, true)
        try {
            instrumentation.runOnMainSync {
                activity.setContent {
                    YeduTheme(Appearance.Dark) {
                        CompositionLocalProvider(LocalSeason provides december) {
                            Box(Modifier.fillMaxSize().background(LocalYedu.current.base).systemBarsPadding()) {
                                HomeScreen(PreviewLibrary, null, null, 30, TodayReadingSummary(), true, {}, {}, {}, {}, {})
                                MascotOnHome(Modifier.align(Alignment.BottomEnd))
                            }
                        }
                    }
                }
            }
            instrumentation.waitForIdleSync()
            Thread.sleep(28_000)
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
        }
    }
}
