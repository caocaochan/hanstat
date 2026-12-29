package io.github.caocaochan.hanstat

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ReedTest {
    @Test
    fun renderEveryIcon() {
        val scope = CanvasDrawScope()
        for (glyph in Glyph.entries) {
            for (active in listOf(false, true)) {
                val image = ImageBitmap(16, 16)
                scope.draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(16f, 16f)) {
                    drawReed(glyph, Color.Black, active)
                }
                val pixels = image.toPixelMap()
                val ink = (0 until 256).count { pixels[it % 16, it / 16].alpha > .2f }
                assertTrue("$glyph active=$active ($ink pixels)", ink in 4..220)
            }
        }
        assertEquals(Glyph.Progress, Glyph.named("chart"))
        assertEquals(Glyph.ReducedMotion, Glyph.named("reduced-motion"))
        assertEquals(Glyph.Pending, Glyph.named(""))
    }

    @Test
    fun saveWordActiveFillsRibbonWithWordCutouts() {
        val scope = CanvasDrawScope()
        fun render(active: Boolean): androidx.compose.ui.graphics.PixelMap {
            val image = ImageBitmap(24, 24)
            scope.draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(24f, 24f)) {
                drawReed(Glyph.SaveWord, Color.Black, active)
            }
            return image.toPixelMap()
        }
        val inactive = render(false)
        val active = render(true)
        val inactiveInk = (0 until 576).count { inactive[it % 24, it / 24].alpha > .2f }
        val activeInk = (0 until 576).count { active[it % 24, it / 24].alpha > .2f }
        assertTrue("active save-word ($activeInk) should fill more ink than inactive ($inactiveInk)", activeInk > inactiveInk + 40)
        // Ribbon interior is filled...
        assertTrue(active[12, 5].alpha > .9f)
        assertTrue(active[12, 10].alpha > .9f)
        assertTrue(active[15, 12].alpha > .9f)
        // ...while the two knocked-out word bars stay open.
        assertTrue(active[12, 8].alpha < .1f)
        assertTrue(active[10, 12].alpha < .1f)
    }
}
