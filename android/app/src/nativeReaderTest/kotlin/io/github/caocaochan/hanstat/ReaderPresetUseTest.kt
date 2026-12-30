package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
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
}
