package io.github.caocaochan.hanstat

import android.content.Intent
import android.graphics.Bitmap
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import androidx.activity.compose.setContent
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.ScriptTarget
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import kotlin.random.Random

/** Where the e-reader edition breaks its pages, and what the page buttons mean in menus. */
@RunWith(AndroidJUnit4::class)
class EInkPagesTest {
    private fun rows(count: Int, height: Int, gap: Int = 0, from: Int = 0) =
        List(count) { PageBlock(from + it * (height + gap), from + it * (height + gap) + height, "row $it", row = true) }

    @Test
    fun rowsAreNeverCut() {
        val pages = breakPages(rows(10, 100), emptyList(), 1000, 350, 6)
        assertEquals(listOf(0 to 300, 300 to 600, 600 to 900, 900 to 1000), pages.map { it.start to it.end })
        assertEquals(listOf("row 0", "row 1", "row 2"), pages.first().labels)
    }

    @Test
    fun everythingIsOnOnePageOnly() {
        val random = Random(7)
        repeat(300) {
            var y = 0
            val blocks = List(random.nextInt(1, 40)) {
                val top = y + random.nextInt(0, 30)
                y = top + random.nextInt(10, 300)
                PageBlock(top, y, heading = random.nextInt(6) == 0, row = true)
            }
            val height = 400
            val pages = breakPages(blocks, emptyList(), y, height, 6)
            assertTrue(pages.all { it.end - it.start in 1..height })
            assertTrue(pages.zipWithNext().all { (a, b) -> b.start >= a.start && b.end > a.end })
            for (block in blocks) assertEquals("$block in $pages", 1, pages.count { block.top >= it.start && block.bottom <= it.end })
        }
    }

    @Test
    fun aHeadingGoesWithItsRows() {
        val blocks = rows(3, 100) + PageBlock(300, 340, "Refresh", heading = true) + rows(2, 100, from = 340)
        val pages = breakPages(blocks, emptyList(), 540, 380, 6)
        assertEquals(listOf(0, 300), pages.map { it.start })
    }

    @Test
    fun aTitleGoesWithTheControlBelowIt() {
        fun title(top: Int) = PageBlock(top, top + 40, "Size", title = true)
        val above = rows(3, 100)
        fun starts(blocks: List<PageBlock>, height: Int = 380) = breakPages(blocks, emptyList(), blocks.last().bottom, height, 0).map { it.start }
        assertEquals(listOf(0, 300), starts(above + title(300) + rows(2, 100, from = 340)))
        // Lines that are all bold, as in a table, are no titles of each other.
        assertEquals(listOf(0, 380), starts(above + title(300) + title(340) + title(380) + title(420)))
        // The heading above a title goes along.
        assertEquals(listOf(0, 260), starts(rows(2, 100) + PageBlock(200, 260) + PageBlock(260, 300, heading = true) + title(300) + rows(2, 100, from = 340)))
        // A name and its value on one line, but not a line that holds a control.
        val value = PageBlock(300, 338, "3 min", title = true)
        assertTrue(joinBlocks(listOf(title(300), value), 5, 100).single().title)
        assertEquals(false, joinBlocks(listOf(title(300), PageBlock(300, 348, row = true)), 5, 100).single().title)
    }

    /** Every frame while a page opens is empty or the finished page: nothing is shown before the tabs and the bar. */
    @Test
    fun aPageAppearsAllAtOnce() {
        assumeTrue(BuildConfig.EREADER_BUILD)
        val inst = InstrumentationRegistry.getInstrumentation()
        val activity = inst.startActivitySync(Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
        fun framesOf(content: @Composable () -> Unit): List<Bitmap> {
            inst.runOnMainSync { activity.setContent { YeduTheme(einkSettings = EInkSettings()) { Box(Modifier.fillMaxSize().background(LocalYedu.current.base)) } } }
            inst.waitForIdleSync()
            Thread.sleep(300)
            val frames = ArrayList<Bitmap>()
            val done = java.util.concurrent.CountDownLatch(1)
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme(einkSettings = EInkSettings()) {
                        Box(Modifier.fillMaxSize().background(LocalYedu.current.base).safeDrawingPadding()) { content() }
                    }
                }
                val view = activity.window.decorView
                val main = android.os.Handler(android.os.Looper.getMainLooper())
                fun next(left: Int) {
                    android.view.Choreographer.getInstance().postFrameCallback {
                        // After this frame was laid out and drawn.
                        main.post {
                            frames += Bitmap.createBitmap(view.width / 4, view.height / 4, Bitmap.Config.ARGB_8888).also {
                                view.draw(android.graphics.Canvas(it).apply { scale(0.25f, 0.25f) })
                            }
                            if (left > 1) next(left - 1) else done.countDown()
                        }
                    }
                }
                next(30)
            }
            assertTrue(done.await(20, java.util.concurrent.TimeUnit.SECONDS))
            return frames
        }
        val long = @Composable {
            for (tab in 1..3) PageSection("Tab $tab") { for (i in 1..30) Text("Tab $tab, row $i", Modifier.fillMaxWidth().pageRow()) }
        }
        val pages = mapOf<String, @Composable () -> Unit>(
            "tabs" to { PagedColumn(Modifier.fillMaxSize()) { long() } },
            "a saved place" to { PagedColumn(Modifier.fillMaxSize(), state = rememberScrollState(3000)) { long() } },
            "no tabs" to { PagedColumn(Modifier.fillMaxSize()) { for (i in 1..60) Text("Row $i", Modifier.fillMaxWidth().pageRow()) } },
            "short" to { PagedColumn(Modifier.fillMaxSize()) { Text("Only row") } },
        )
        try {
            for ((name, page) in pages) {
                val frames = framesOf(page)
                val last = frames.last()
                fun empty(picture: Bitmap): Boolean {
                    // Below the system bar, which other windows draw anyway.
                    val pixels = IntArray(picture.width * picture.height).also { picture.getPixels(it, 0, picture.width, 0, 0, picture.width, picture.height) }
                    return pixels.toSet().size == 1
                }
                assertTrue("$name: nothing was shown", !empty(last))
                val odd = frames.indexOfFirst { !empty(it) && !it.sameAs(last) }
                assertEquals("$name: frame $odd shows an unfinished page", -1, odd)
                val shown = frames.indexOfFirst { !empty(it) }
                android.util.Log.i("EInkPagesTest", "$name: shown after ${shown + 1} frames")
            }
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    private fun findPagerTop(node: androidx.compose.ui.semantics.SemanticsNode): Int? =
        if (node.config.contains(PagerKey)) node.positionInRoot.y.toInt() else node.children.firstNotNullOfOrNull(::findPagerTop)

    /** The page that is shown stays when the screen gets another shape, and comes back with the old one. */
    @Test
    fun aPageStaysAcrossRotation() {
        assumeTrue(BuildConfig.EREADER_BUILD)
        val inst = InstrumentationRegistry.getInstrumentation()
        val activity = inst.startActivitySync(Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
        var wide by mutableStateOf(false)
        var shown by mutableStateOf(true)
        lateinit var state: ScrollState
        fun texts(): List<Pair<String, Int>> {
            var found = emptyList<Pair<String, Int>>()
            inst.runOnMainSync {
                fun collect(node: androidx.compose.ui.semantics.SemanticsNode, out: MutableList<Pair<String, Int>>) {
                    node.config.getOrNull(SemanticsProperties.Text)?.forEach { out += it.text to node.positionInRoot.y.toInt() }
                    for (child in node.children) collect(child, out)
                }
                found = ArrayList<Pair<String, Int>>().also { collect(composeRoot(activity.window.decorView)!!.semanticsOwner.unmergedRootSemanticsNode, it) }
            }
            return found
        }
        fun settle() { inst.waitForIdleSync(); Thread.sleep(150) }
        fun page() = texts().map { it.first }.first { Regex("\\d+ of \\d+").matches(it) }
        /** As a rotation does: all is made anew from what was saved, in another shape. Or the shape alone changes. */
        fun turnScreen(to: Boolean, anew: Boolean) {
            if (anew) { inst.runOnMainSync { shown = false }; settle() }
            inst.runOnMainSync { wide = to; shown = true }
            settle()
        }
        try {
            for (anew in listOf(true, false)) for (pages in 0..5) {
                inst.runOnMainSync {
                    wide = false
                    shown = true
                    activity.setContent {
                        YeduTheme(einkSettings = EInkSettings()) {
                            androidx.compose.runtime.key(anew, pages) {
                                val saved = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
                                Box(Modifier.fillMaxSize().background(LocalYedu.current.base).safeDrawingPadding()) { if (shown) saved.SaveableStateProvider("page") {
                                    state = rememberScrollState()
                                    PagedColumn(if (wide) Modifier.size(410.dp, 260.dp) else Modifier.size(200.dp, 520.dp), state = state) {
                                        // Texts of all lengths wrap differently, so that px don't say the same row.
                                        for (i in 1..60) Column(Modifier.fillMaxWidth().pageRow()) {
                                            Text("Row $i")
                                            Text("wraps ".repeat(1 + i * 7 % 23))
                                            Text("The same")
                                        }
                                    }
                                } }
                            }
                        }
                    }
                }
                settle()
                repeat(pages) {
                    inst.runOnMainSync {
                        val root = composeRoot(activity.window.decorView)!!.semanticsOwner.unmergedRootSemanticsNode
                        fun find(node: androidx.compose.ui.semantics.SemanticsNode): androidx.compose.ui.semantics.SemanticsNode? =
                            if (node.config.getOrNull(SemanticsProperties.ContentDescription)?.contains("Next page") == true) node
                            else node.children.firstNotNullOfOrNull(::find)
                        assertTrue(find(root)!!.config[SemanticsActions.OnClick].action!!.invoke())
                    }
                    settle()
                }
                val name = "after $pages pages, ${if (anew) "made anew" else "resized"}"
                val before = page()
                assertTrue("$name: $before", before.startsWith("${pages + 1} of"))
                val at = state.value
                // Where the content begins, below the system bar.
                var top = 0
                inst.runOnMainSync { top = findPagerTop(composeRoot(activity.window.decorView)!!.semanticsOwner.unmergedRootSemanticsNode)!! }
                val first = texts().first { it.first.startsWith("Row ") && it.second >= top }.first
                repeat(2) {
                    turnScreen(true, anew)
                    val row = texts().first { it.first == first }.second
                    val height = 260 * activity.resources.displayMetrics.density
                    assertTrue("$name: $first is at $row of $height", row >= top && row < top + height)
                    turnScreen(false, anew)
                    assertEquals("$name: page", before, page())
                    assertEquals("$name: scrolled to", at, state.value)
                }
            }
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    /** Lays settings out as the e-reader edition does and cuts them for screens of every height. Keeps pictures of the worst one. */
    @Test
    fun settingsStayWithTheirNames() {
        assumeTrue(BuildConfig.EREADER_BUILD)
        val inst = InstrumentationRegistry.getInstrumentation()
        val activity = inst.startActivitySync(Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
        val settings = @Composable {
            EInkAppearanceTabs(
                ReaderLayout(boldEnhancement = 3), {}, BookLanguage.Simplified, {}, null,
                { ReaderScriptSection(ScriptTarget.TRADITIONAL, false, false, false, {}, {}) }, {},
            )
            PageSection("Others") {
                for (i in 1..4) {
                    Row(Modifier.fillMaxWidth()) {
                        Text("Pause $i", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                        Text("$i min", style = MaterialTheme.typography.labelLarge)
                    }
                    YeduSlider(rememberSyncedSliderState(i.toFloat(), 1f..60f), {})
                    Text("Slot $i", style = MaterialTheme.typography.labelLarge)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { FilterChip(true, {}, { Text("Chip $i") }) }
                }
            }
        }
        fun show(scale: Float, content: @Composable () -> Unit) {
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme(einkSettings = EInkSettings(), uiScale = scale) {
                        Box(Modifier.fillMaxSize().background(LocalYedu.current.base).safeDrawingPadding()) { content() }
                    }
                }
            }
            inst.waitForIdleSync()
            Thread.sleep(700)
        }
        fun picture(name: String) {
            val file = java.io.File(inst.targetContext.getExternalFilesDir(null), "pages/$name.png").apply { parentFile!!.mkdirs() }
            file.outputStream().use { inst.uiAutomation.takeScreenshot().compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        try {
            for (scale in listOf(1f, 1.5f)) {
                show(scale) {
                    Column(Modifier.semantics { set(PagerKey, 1) }.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                        androidx.compose.runtime.CompositionLocalProvider(LocalInPages provides true) { settings() }
                    }
                }
                var marks: PageMarks? = null
                val dp = activity.resources.displayMetrics.density * scale
                inst.runOnMainSync {
                    val root = composeRoot(activity.window.decorView)!!.semanticsOwner.unmergedRootSemanticsNode
                    marks = readPageMarks(findPager(root, 1)!!, 5000, 0, (5 * dp).toInt(), (40 * dp).toInt())
                }
                val blocks = marks!!.blocks
                val script = blocks.single { it.label == "Script" }
                assertTrue("$blocks", script.row && blocks.none { it.label == "台 秘 了解" })
                val content = blocks.last().bottom
                for (height in blocks.maxOf { it.bottom - it.top } + (60 * dp).toInt()..(1200 * dp).toInt() step 5) {
                    val pages = breakPages(blocks, marks.tabs, content, height, 0)
                    assertEquals(1, pages.count { script.top >= it.start && script.bottom <= it.end })
                    for (at in blocks.indices.drop(1)) {
                        val (name, control) = blocks[at - 1] to blocks[at]
                        if (name.label?.startsWith("Pause") != true && name.label?.startsWith("Slot") != true) continue
                        assertTrue("$name is no title, or $control no control", name.title && control.row)
                        assertEquals("$name at $height", 1, pages.count { name.top >= it.start && control.bottom <= it.end })
                    }
                }
                // As high as the title of Script and its button, so that the choice below would be cut off.
                show(scale) {
                    Box(Modifier.height(((script.top + script.bottom * 2) / 3 / dp).dp + 62.dp)) { PagedColumn(Modifier.fillMaxSize()) { settings() } }
                }
                picture("script-$scale-1")
                inst.runOnMainSync { PageKeys.dispatch(null, null, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_PAGE_DOWN)) }
                Thread.sleep(700)
                picture("script-$scale-2")
            }
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    private fun composeRoot(view: View): RootForTest? {
        if (view is RootForTest) return view
        return (view as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { composeRoot(group.getChildAt(it)) } }
    }

    @Test
    fun aHeadingWithAButtonBesideItGoesWithItsRowsToo() {
        val line = listOf(PageBlock(210, 238, "Recently read", heading = true), PageBlock(200, 248, "See all", row = true))
        val joined = joinBlocks(line, 5, 100).single()
        assertTrue(joined.heading)
        // A card that holds a heading is no heading.
        assertEquals(false, joinBlocks(listOf(PageBlock(0, 300, row = true), PageBlock(10, 40, "Card", heading = true)), 5, 100).single().heading)
    }

    @Test
    fun fullScreenOnAndOffStaysOnThePage() {
        val controls = listOf(0, 90, 180, 270, 360, 450, 540)
        val fullScreen = listOf(0, 110, 220, 330, 440, 550)
        fun page(starts: List<Int>, place: Int): ReaderPage {
            val i = starts.indexOfLast { it <= place }
            return ReaderPage(i, i, starts.size, starts[i], starts.getOrNull(i - 1), starts.getOrNull(i + 1))
        }
        var place = 450
        repeat(10) {
            place = placeAfterLayout(place, page(fullScreen, place))
            assertEquals(440, page(fullScreen, place).start)
            place = placeAfterLayout(place, page(controls, place))
            assertEquals(450, page(controls, place).start)
        }
        // Turned or jumped away, or the last page of the chapter before.
        assertEquals(180, placeAfterLayout(450, page(controls, 200)))
        assertEquals(540, placeAfterLayout(Int.MAX_VALUE, page(controls, Int.MAX_VALUE)))
    }

    @Test
    fun aTabBeginsAPage() {
        val tabs = listOf(PageTab("Screen", 0), PageTab("Refresh", 200), PageTab("Boox", 700))
        val pages = breakPages(rows(8, 100), tabs, 800, 400, 6)
        assertEquals(listOf(0, 1, 1, 2), pages.map { it.tab })
        assertEquals(listOf(0, 200, 600, 700), pages.map { it.start })
    }

    @Test
    fun whatIsTallerThanAPageGoesOn() {
        val pages = breakPages(listOf(PageBlock(0, 1000, row = true)), emptyList(), 1000, 400, 6)
        assertEquals(listOf(0 to 400, 400 to 800, 800 to 1000), pages.map { it.start to it.end })
    }

    @Test
    fun textsThatTouchStayTogether() {
        val joined = joinBlocks(listOf(PageBlock(0, 20, "Title"), PageBlock(22, 40, "Detail"), PageBlock(60, 80, "Next")), 5, 100)
        assertEquals(listOf(0 to 40, 60 to 80), joined.map { it.top to it.bottom })
        // A gap this big holds a picture that has no name.
        assertEquals(3, joinBlocks(listOf(PageBlock(0, 20), PageBlock(220, 240)), 5, 100).size)
    }

    @Test
    fun aListShowsWholeRowsOnly() {
        assertEquals(300, visibleCut(rows(5, 100), 350))
        assertEquals(350, visibleCut(rows(3, 100), 350))
        // One long text fills the page.
        assertEquals(350, visibleCut(listOf(PageBlock(0, 900, row = true)), 350))
    }

    @Test
    fun pageButtonsInMenus() {
        val on = EInkSettings(hardwareKeysEnabled = true, menuKeysEnabled = true, paginatedLists = true, swapHardwareKeys = false)
        assertEquals(true, menuPageKey(KeyEvent.KEYCODE_PAGE_DOWN, on, typing = false))
        assertEquals(false, menuPageKey(KeyEvent.KEYCODE_PAGE_UP, on, typing = false))
        assertEquals(false, menuPageKey(KeyEvent.KEYCODE_PAGE_DOWN, on.copy(swapHardwareKeys = true), typing = false))
        assertNull(menuPageKey(KeyEvent.KEYCODE_PAGE_DOWN, on.copy(menuKeysEnabled = false), typing = false))
        assertNull(menuPageKey(KeyEvent.KEYCODE_PAGE_DOWN, on.copy(hardwareKeysEnabled = false), typing = false))
        assertNull(menuPageKey(KeyEvent.KEYCODE_PAGE_DOWN, on.copy(paginatedLists = false), typing = false))
        // The cursor keys move in a text field, and Space presses a button.
        assertNull(menuPageKey(KeyEvent.KEYCODE_DPAD_RIGHT, on, typing = true))
        assertNull(menuPageKey(KeyEvent.KEYCODE_SPACE, on, typing = false))
        assertNull(menuPageKey(KeyEvent.KEYCODE_A, on, typing = false))
    }

    @Test
    fun framesOfCutCardsGoWithTheirFirstAndLastRow() {
        val rows = listOf(PageBlock(0, 40), PageBlock(70, 110), PageBlock(120, 160), PageBlock(200, 240))
        val framed = withFrames(rows, listOf(56..176))
        assertEquals(listOf(0 to 40, 56 to 110, 120 to 176, 200 to 240), framed.map { it.top to it.bottom })
        // The page ends between the frame and the card below, not on a line of either.
        val pages = breakPages(withFrames(rows, listOf(56..176, 184..260)), emptyList(), 260, 200, 30)
        assertEquals(180, pages.first().end)
        assertEquals(180, pages[1].start)
    }

    @Test
    fun textSizesReachBothEndsAndTurnBack() {
        val up = generateSequence(8f) { size -> nextTextSize(size, true).takeIf { it > size } }.toList()
        val down = generateSequence(96f) { size -> nextTextSize(size, false).takeIf { it < size } }.toList()
        assertEquals(up, down.reversed())
        assertEquals(96f, up.last(), 0f)
        assertTrue(up.size < 50)
        assertEquals(52f, nextTextSize(49f, true), 0f)
        assertEquals(48f, nextTextSize(49f, false), 0f)
    }

    @Test
    fun textSizesOldVersionsRefuseAreSentBesideOneTheyTake() {
        for ((size, old) in listOf(8 to 12, 22 to 22, 48 to 48, 60 to 48, 96 to 48)) {
            val sent = LanTypographySettings(false, size, 170, null, 100).json()
            assertEquals(old, sent.getInt("font_size"))
            assertEquals(size, sent.textSize())
        }
        assertEquals(30, org.json.JSONObject().put("font_size", 30).textSize())
        assertNull(org.json.JSONObject().put("font_size", 500).textSize())
    }

    @Test
    fun steppersStayOnTheirSteps() {
        assertEquals(1.85f, snapTo(1.82f + 0.05f, 1.2f..2.6f, 0.05f), 0.001f)
        assertEquals(35f, snapTo(36f, 16f..35f, 1f), 0f)
        assertEquals(1f, sliderStep(0f..30f, 0), 0f)
        assertEquals(1f, sliderStep(16f..35f, 18), 0f)
    }

    @Test
    fun lastReadBookToResumePicksMostRecentVisiblePlace() {
        val books = PreviewLibrary.books.take(3)
        require(books.size == 3)
        val first = books[0]
        val second = books[1]
        val third = books[2]
        fun place(openedAt: Long) = ImportedPlace(
            io.github.caocaochan.hanstat.readerbridge.SourcePosition(1u, 42u),
            progress = 25,
            openedAt = openedAt,
            revision = "rev-$openedAt",
            base = null,
        )

        // Never opened any book -> nothing to auto-open.
        assertNull(lastReadBookToResume(books, emptyMap()))
        assertNull(lastReadBookToResume(books, mapOf(first.id to place(0L))))

        // Picks the most recently opened book present in the library, ignoring deleted/missing IDs.
        val places = mapOf(
            "deleted-book" to place(9_000L),
            first.id to place(1_000L),
            second.id to place(3_000L),
            third.id to place(2_000L),
        )
        assertEquals(second.id, lastReadBookToResume(books, places)?.id)

        // Respects hidden recent IDs and falls back to the next most recent book.
        assertEquals(third.id, lastReadBookToResume(books, places, hiddenRecentIds = setOf(second.id))?.id)
        assertNull(lastReadBookToResume(books, places, hiddenRecentIds = setOf(first.id, second.id, third.id)))
    }
}
