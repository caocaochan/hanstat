package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.FontFamilyInfo
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Which preset a book uses, and so which one "Update" changes. Each store is made anew, as after a restart. */
@RunWith(AndroidJUnit4::class)
class ReaderPresetUseTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val presets get() = ReaderPresetStore(context)
    private fun book(id: String) = ReaderDisplayStore(context, "preset-test-$id")
    private lateinit var defaults: ReaderDisplay
    private var data = ReaderPresetsData()
    private var active: String? = null

    @Before
    fun setUp() {
        defaults = ReaderDefaultsStore(context).get()
        data = presets.load()
        active = presets.activePresetId()
        presets.clearAll()
        for (id in listOf("1", "2", "3")) book(id).clearPerBookOverrides()
    }

    @After
    fun tearDown() {
        for (id in listOf("1", "2", "3")) book(id).clearPerBookOverrides()
        presets.save(data)
        presets.setActivePresetId(active)
        ReaderDefaultsStore(context).saveLayout(defaults.layout)
        ReaderDefaultsStore(context).saveTheme(defaults)
    }

    private fun preset(name: String, size: Float): ReaderPreset = checkNotNull(
        presets.upsert(capturePresetFromAndroid(context, sized(size), null, name, includeTheme = false, includeFonts = false, device = null)),
    )

    private fun sized(size: Float) = defaults.copy(layout = defaults.layout.copy(fontSize = size))
    private fun size(id: String) = book(id).get(false).layout.fontSize

    /** As a tap on a preset does. */
    private fun apply(id: String, preset: ReaderPreset) {
        presets.setActivePresetId(preset.id)
        if (presets.bookPresetId("preset-test-$id") != null) presets.setBookPreset("preset-test-$id", null)
        val next = applyPresetToAndroidDisplay(context, preset, book(id).get(false), applyFonts = false).first
        book(id).clearPerBookOverrides()
        book(id).save(next)
    }

    private fun pin(id: String, preset: ReaderPreset) {
        presets.setBookPreset("preset-test-$id", preset.id)
        book(id).save(applyPresetToAndroidDisplay(context, preset, book(id).get(false), applyFonts = false).first)
    }

    @Test
    fun aBookKeepsItsPreset() {
        val a = preset("A", 20f)
        val b = preset("B", 30f)
        apply("1", a)
        apply("2", b)
        assertEquals(20f, size("1"))
        assertEquals(a.id, book("1").presetId())
        assertEquals(b.id, book("2").presetId())
        // A book that was never opened follows the defaults, which are those of B.
        assertEquals(30f, size("3"))
        assertEquals(b.id, book("3").presetId())

        book("1").save(sized(22f))
        assertEquals(a.id, book("1").presetId())
        assertEquals(b.id, book("2").presetId())
        // The change in book 1 became the default, so the preset did too.
        assertEquals(22f, size("3"))
        assertEquals(a.id, book("3").presetId())
    }

    @Test
    fun aPinnedPresetIsTheBooksOwn() {
        val a = preset("A", 20f)
        val b = preset("B", 30f)
        apply("2", b)
        pin("1", a)
        book("1").save(sized(22f))
        assertEquals(a.id, book("1").presetId())
        assertEquals(b.id, presets.activePresetId())
        assertEquals(30f, size("3"))
    }

    @Test
    fun aDeletedPresetIsNotReplacedByAnother() {
        val a = preset("A", 20f)
        val b = preset("B", 30f)
        apply("1", a)
        pin("3", a)
        apply("2", b)
        presets.delete(a.id)
        assertNull(book("1").presetId()?.let(presets::get))
        assertNull(book("3").presetId()?.let(presets::get))
        assertEquals(b.id, book("2").presetId())
    }

    @Test
    fun settingsOfNoPresetHaveNone() {
        book("1").save(sized(25f))
        apply("2", preset("B", 30f))
        assertNull(book("1").presetId())
        val c = preset("C", 25f)
        book("1").adoptPreset(c.id, sized(25f))
        assertEquals(c.id, book("1").presetId())
        assertEquals(c.id, presets.activePresetId())
        assertEquals(25f, size("3"))
    }

    @Test
    fun presetBoldEnhancementRoundTripsAndPreservesAcrossPlatforms() {
        val raw = PresetTypography(fontSize = 22, boldEnhancement = 14)
        val decoded = PresetTypography.fromJson(raw.toJson())
        assertEquals(14, decoded.boldEnhancement)

        // Updating a preset on Standard Android preserves an e-reader's boldEnhancement verbatim.
        val existing = ReaderPreset(
            id = "preset-eink-bold",
            name = "E-Ink Bold",
            typography = decoded,
        )
        val updated = capturePresetFromAndroid(
            context = context,
            display = sized(24f),
            language = null,
            name = existing.name,
            includeTheme = false,
            includeFonts = false,
            device = null,
            existing = existing,
        )
        if (!BuildConfig.EREADER_BUILD) {
            assertEquals(14, updated.typography.boldEnhancement)
        }
        assertEquals(24, updated.typography.fontSize)

        // Per-book boldEnhancement stays isolated in ReaderDisplayStore.
        book("1").save(defaults.copy(layout = defaults.layout.copy(boldEnhancement = 6)))
        book("2").save(defaults.copy(layout = defaults.layout.copy(boldEnhancement = 18)))
        assertEquals(6, book("1").get(false).layout.boldEnhancement)
        assertEquals(18, book("2").get(false).layout.boldEnhancement)
    }

    @Test
    fun relayedMissingSyncedFontSurvivesFallbackAndReconcilesWhenInstalled() {
        ReaderTypefaces.init(context)
        val prevChosen = ReaderTypefaces.chosen(ReaderFontSlot.Serif, BookLanguage.Simplified)
        val prevRelay = ReaderTypefaces.relayed(ReaderFontSlot.Serif, BookLanguage.Simplified)
        try {
            val fontB = ChosenFont("Font B", emptyList())
            ReaderTypefaces.choose(context, ReaderFontSlot.Serif, BookLanguage.Simplified, fontB, fromSync = true)
            ReaderTypefaces.setRelayed(context, "serif", "Font A")

            // Local fallback stays Font B, while relayed synced choice stays Font A.
            assertEquals("Font B", ReaderTypefaces.chosen(ReaderFontSlot.Serif, BookLanguage.Simplified)?.family)
            assertEquals("Font A", ReaderTypefaces.relayed(ReaderFontSlot.Serif, BookLanguage.Simplified))

            // Preset capture preserves synced choice Font A instead of leaking local fallback Font B.
            val captured = captureScriptFontsFromAndroid(context, BookLanguage.Simplified)
            assertEquals("Font A", captured?.serif)

            // When Font A is later installed, reconcileRelayed promotes it and clears relay.
            val installedA = InstalledFont(
                info = FontFamilyInfo(
                    name = "Font A",
                    local = null,
                    chinese = true,
                    hangul = false,
                    japanese = false,
                    latin = false,
                    faces = emptyList(),
                ),
                source = FontSource.Own,
            )
            assertEquals(true, ReaderTypefaces.reconcileRelayed(context, listOf(installedA)))
            assertEquals("Font A", ReaderTypefaces.chosen(ReaderFontSlot.Serif, BookLanguage.Simplified)?.family)
            assertNull(ReaderTypefaces.relayed(ReaderFontSlot.Serif, BookLanguage.Simplified))

            // A deliberate local pick clears any pending relay entry.
            ReaderTypefaces.setRelayed(context, "serif", "Font C")
            ReaderTypefaces.choose(context, ReaderFontSlot.Serif, BookLanguage.Simplified, fontB, fromSync = false)
            assertEquals("Font B", ReaderTypefaces.chosen(ReaderFontSlot.Serif, BookLanguage.Simplified)?.family)
            assertNull(ReaderTypefaces.relayed(ReaderFontSlot.Serif, BookLanguage.Simplified))
        } finally {
            ReaderTypefaces.choose(context, ReaderFontSlot.Serif, BookLanguage.Simplified, prevChosen, fromSync = true)
            ReaderTypefaces.setRelayed(context, "serif", prevRelay)
        }
    }
}
