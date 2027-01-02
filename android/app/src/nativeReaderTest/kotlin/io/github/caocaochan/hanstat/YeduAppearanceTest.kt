package io.github.caocaochan.hanstat

import org.junit.Assert.assertEquals
import org.junit.Test

class YeduAppearanceTest {
    @Test
    fun allChoicesRoundTripAndSystemPairsAreFixed() {
        assertEquals(Appearance.YeduSystem, Appearance.saved(null))
        assertEquals(Appearance.YeduSystem, Appearance.saved("invalid"))
        assertEquals(Appearance.System, Appearance.saved(null, existingInstall = true))
        assertEquals(Appearance.System, Appearance.saved("System"))
        for (option in Appearance.entries) {
            assertEquals(option, Appearance.saved(option.name))
            option.fixed?.let { fixed ->
                assertEquals(option.palette(false), option.palette(true))
                assertEquals(fixed.dark, option.palette(false).dark)
            }
        }
        assertEquals(Mocha, Appearance.System.palette(true))
        assertEquals(Latte, Appearance.System.palette(false))
        assertEquals(HarvestMoon, Appearance.YeduSystem.palette(true))
        assertEquals(Wisteria, Appearance.YeduSystem.palette(false))
    }

    @Test
    fun catppuccinDarkPalettes() {
        for ((option, accent) in listOf(
            Appearance.Frappe to "#ca9ee6",
            Appearance.Macchiato to "#c6a0f6",
            Appearance.Dark to "#cba6f7",
        )) {
            val palette = option.palette(false)
            val colors = option.readerTheme(false).colors!!
            assertEquals(accent, palette.accent.toHex())
            assertEquals(colors.page, palette.base)
            assertEquals(colors.bar, palette.mantle)
            assertEquals(colors.words, palette.wordColors)
        }
    }

    @Test
    fun appAndReaderUseSharedPalettes() {
        assertEquals("#f1eff9", Wisteria.base.toHex())
        assertEquals("#6843ab", Wisteria.accent.toHex())
        assertEquals("#13192e", HarvestMoon.base.toHex())
        assertEquals("#fadc95", HarvestMoon.accent.toHex())
        assertEquals("#5f7054", Appearance.MatchaLinen.palette(true).accent.toHex())
        assertEquals("#885c49", Appearance.ApricotTea.palette(true).accent.toHex())
        for (option in listOf(Appearance.YeduDay, Appearance.YeduNight, Appearance.MatchaLinen, Appearance.ApricotTea)) {
            val app = option.palette(false)
            val theme = option.readerTheme(false)
            val reader = theme.palette(Mocha)
            assertEquals(theme.colors!!.bar, app.base)
            assertEquals(theme.colors!!.desk, app.crust)
            assertEquals(theme.colors!!.page, reader.base)
            assertEquals(theme.colors!!.ink, reader.bodyInk)
            assertEquals(theme.colors!!.words, app.wordColors)
            assertEquals(reader, ReaderTheme.FollowApp.palette(app))
        }
    }
}
