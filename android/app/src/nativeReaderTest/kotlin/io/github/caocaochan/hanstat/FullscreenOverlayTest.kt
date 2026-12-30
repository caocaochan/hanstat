package io.github.caocaochan.hanstat

import android.content.Intent
import android.view.View
import android.view.ViewGroup
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Verifies overlaid fullscreen bars never move or resize the reader viewport across toggles. */
@RunWith(AndroidJUnit4::class)
class FullscreenOverlayTest {
    private val inst = InstrumentationRegistry.getInstrumentation()

    private data class ViewBounds(val x: Int, val y: Int, val width: Int, val height: Int)

    private fun findNativePageView(view: View): NativePageView? {
        if (view is NativePageView) return view
        return (view as? ViewGroup)?.let { group ->
            (0 until group.childCount).firstNotNullOfOrNull { findNativePageView(group.getChildAt(it)) }
        }
    }

    private fun composeRoot(view: View): RootForTest? {
        if (view is RootForTest) return view
        return (view as? ViewGroup)?.let { group ->
            (0 until group.childCount).firstNotNullOfOrNull { composeRoot(group.getChildAt(it)) }
        }
    }

    private fun collectDescriptions(node: SemanticsNode, out: MutableList<String>) {
        node.config.getOrNull(SemanticsProperties.ContentDescription)?.let(out::addAll)
        node.config.getOrNull(SemanticsProperties.Text)?.forEach { out.add(it.text) }
        for (child in node.children) collectDescriptions(child, out)
    }

    private fun readViewportBounds(activity: MainActivity): ViewBounds {
        var result: ViewBounds? = null
        inst.runOnMainSync {
            val view = findNativePageView(activity.window.decorView)
            if (view != null && view.width > 0 && view.height > 0) {
                val loc = IntArray(2)
                view.getLocationOnScreen(loc)
                result = ViewBounds(loc[0], loc[1], view.width, view.height)
            }
        }
        return assertNotNull("NativePageView should be laid out", result).let { result!! }
    }

    private fun readLabels(activity: MainActivity): List<String> {
        val labels = mutableListOf<String>()
        inst.runOnMainSync {
            val root = composeRoot(activity.window.decorView)
            if (root != null) {
                collectDescriptions(root.semanticsOwner.unmergedRootSemanticsNode, labels)
            }
        }
        return labels
    }

    private fun setSystemBars(activity: MainActivity, fullscreen: Boolean) {
        inst.runOnMainSync {
            val insets = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
            if (fullscreen) {
                insets.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                insets.hide(WindowInsetsCompat.Type.systemBars())
            } else {
                insets.show(WindowInsetsCompat.Type.systemBars())
                insets.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
            }
        }
    }

    @Test
    fun readerViewportBoundsStayFixedAcrossFullscreenToggle() {
        val activity = inst.startActivitySync(
            Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        val book = PreviewLibrary.books.first()
        val configs = listOf(
            "no-status-bars" to EInkSettings(fullscreenTopBar = false, fullscreenBottomBar = false),
            "bottom-status-bar" to EInkSettings(fullscreenTopBar = false, fullscreenBottomBar = true),
            "top-and-bottom-status-bars" to EInkSettings(
                fullscreenTopBar = true,
                fullscreenBottomBar = true,
                fullscreenItemSlots = FullscreenStatusPreset.Split.slots,
            ),
        )
        val settleMs = if (BuildConfig.EREADER_BUILD) 120L else (READER_BARS_FADE_MS + 250L)
        try {
            for ((name, eink) in configs) {
                var fullscreen by mutableStateOf(false)
                var position by mutableStateOf(ReaderPosition(0, 0))
                setSystemBars(activity, fullscreen = false)
                inst.runOnMainSync {
                    activity.setContent {
                        YeduTheme(einkSettings = eink) {
                            Box(Modifier.fillMaxSize().background(LocalYedu.current.base)) {
                                ReaderScreen(
                                    book = book,
                                    native = null,
                                    position = position,
                                    fullscreen = fullscreen,
                                    tapToToggle = false,
                                    defaultVertical = false,
                                    initialDisplay = null,
                                    onDisplay = {},
                                    keyInput = ReaderKeyInput(),
                                    shortcuts = emptyMap(),
                                    performance = ReaderPerformance(),
                                    knownWords = emptySet(),
                                    onKnownWord = { _, _ -> },
                                    cards = emptyList(),
                                    onFullscreen = { fullscreen = it },
                                    onTapToToggle = {},
                                    onBack = {},
                                    onProgress = { position = it },
                                    onSourceProgress = { _, _, _ -> },
                                )
                            }
                        }
                    }
                }
                inst.waitForIdleSync()
                Thread.sleep(400)

                val initialBounds = readViewportBounds(activity)
                val shownLabels = readLabels(activity)
                assertTrue("$name: expected Find in book when bars shown: $shownLabels", "Find in book" in shownLabels)
                if (eink.hasContentOn(StatusBarPosition.Top) || eink.hasContentOn(StatusBarPosition.Bottom)) {
                    assertFalse(
                        "$name: fullscreen status bar should be hidden from semantics while full controls are shown",
                        "Reading status bar. Tap to show controls." in shownLabels,
                    )
                }

                inst.runOnMainSync { fullscreen = true }
                setSystemBars(activity, fullscreen = true)
                inst.waitForIdleSync()
                Thread.sleep(settleMs)

                val fullscreenBounds = readViewportBounds(activity)
                assertEquals("$name: viewport must not move or resize when entering fullscreen", initialBounds, fullscreenBounds)
                val hiddenLabels = readLabels(activity)
                assertFalse("$name: Find in book should disappear in fullscreen", "Find in book" in hiddenLabels)
                assertFalse("$name: Reading tools should disappear in fullscreen", "Reading tools" in hiddenLabels)
                if (eink.hasContentOn(StatusBarPosition.Top) || eink.hasContentOn(StatusBarPosition.Bottom)) {
                    assertTrue(
                        "$name: fullscreen status bar should be active in fullscreen",
                        "Reading status bar. Tap to show controls." in hiddenLabels,
                    )
                }

                inst.runOnMainSync { fullscreen = false }
                setSystemBars(activity, fullscreen = false)
                inst.waitForIdleSync()
                Thread.sleep(settleMs)

                val restoredBounds = readViewportBounds(activity)
                assertEquals("$name: viewport must not move or resize when exiting fullscreen", initialBounds, restoredBounds)
                val restoredLabels = readLabels(activity)
                assertTrue("$name: Find in book should return after exiting fullscreen", "Find in book" in restoredLabels)
            }
        } finally {
            setSystemBars(activity, fullscreen = false)
            inst.runOnMainSync { activity.finish() }
        }
    }

    private fun findLabelled(node: SemanticsNode, label: String): SemanticsNode? {
        if (node.config.getOrNull(SemanticsProperties.ContentDescription)?.contains(label) == true) return node
        return node.children.firstNotNullOfOrNull { findLabelled(it, label) }
    }

    private fun tap(activity: MainActivity, label: String) {
        inst.runOnMainSync {
            val root = composeRoot(activity.window.decorView)!!.semanticsOwner.unmergedRootSemanticsNode
            val node = checkNotNull(findLabelled(root, label)) { "Nothing says $label" }
            assertTrue(checkNotNull(node.config.getOrNull(SemanticsActions.OnClick)?.action).invoke())
        }
        inst.waitForIdleSync()
        Thread.sleep(200)
    }

    /** Page taps don't leave full screen on an e-reader, so something on screen must, whichever bars are on. */
    @Test
    fun fullScreenCanAlwaysBeLeftOnAnEReader() {
        assumeTrue(BuildConfig.EREADER_BUILD)
        val bar = "Reading status bar. Tap to show controls."
        val button = "Exit full screen"
        val configs = mapOf(
            "no bars" to (EInkSettings(fullscreenBottomBar = false) to button),
            "no bars, no timer" to (EInkSettings(fullscreenBottomBar = false, fullscreenHideTrackingButton = true) to button),
            "an empty bar" to (EInkSettings(fullscreenItemSlots = LinkedHashMap()) to button),
            "only a progress line" to (EInkSettings(
                fullscreenItemSlots = LinkedHashMap(), fullscreenProgressBar = StatusBarProgressPosition.Bottom,
            ) to button),
            "the usual bar" to (EInkSettings() to bar),
            "two bars" to (EInkSettings().withPreset(FullscreenStatusPreset.Split) to bar),
        )
        val activity = inst.startActivitySync(
            Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        try {
            for ((name, config) in configs) {
                val (eink, way) = config
                // As when books open in full screen by themselves.
                var fullscreen by mutableStateOf(true)
                var position by mutableStateOf(ReaderPosition(0, 0))
                inst.runOnMainSync {
                    activity.setContent {
                        YeduTheme(einkSettings = eink) {
                            Box(Modifier.fillMaxSize().background(LocalYedu.current.base)) {
                                ReaderScreen(
                                    book = PreviewLibrary.books.first(), native = null, position = position,
                                    fullscreen = fullscreen, tapToToggle = false, defaultVertical = false,
                                    initialDisplay = null, onDisplay = {}, keyInput = ReaderKeyInput(),
                                    shortcuts = emptyMap(), performance = ReaderPerformance(), knownWords = emptySet(),
                                    onKnownWord = { _, _ -> }, cards = emptyList(), onFullscreen = { fullscreen = it },
                                    onTapToToggle = {}, onBack = {}, onProgress = { position = it },
                                    onSourceProgress = { _, _, _ -> },
                                )
                            }
                        }
                    }
                }
                inst.waitForIdleSync()
                Thread.sleep(400)
                val before = position
                picture("fullscreen-$name")
                assertEquals("$name: one way out", button == way, button in readLabels(activity))
                tap(activity, way)
                assertFalse("$name: still in full screen", fullscreen)
                picture("controls-$name")
                tap(activity, "Full screen")
                assertTrue("$name: the button enters full screen", fullscreen)
                assertEquals("$name: the place moved", before, position)
            }
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }

    private fun picture(name: String) {
        val file = java.io.File(inst.targetContext.getExternalFilesDir(null), "pages/$name.png").apply { parentFile!!.mkdirs() }
        file.outputStream().use { inst.uiAutomation.takeScreenshot().compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun waitFrames(count: Int = 2) {
        repeat(count) {
            val latch = java.util.concurrent.CountDownLatch(1)
            inst.runOnMainSync {
                android.view.Choreographer.getInstance().postFrameCallback { latch.countDown() }
            }
            latch.await(1, java.util.concurrent.TimeUnit.SECONDS)
        }
        inst.waitForIdleSync()
    }

    @Test
    fun barsSnapImmediatelyWhenAnimationDisabled() {
        val activity = inst.startActivitySync(
            Intent(inst.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity
        var shown by mutableStateOf(true)
        try {
            inst.runOnMainSync {
                activity.setContent {
                    YeduTheme {
                        Box(Modifier.fillMaxSize().background(LocalYedu.current.base)) {
                            Bars(shown = shown, animate = false, modifier = Modifier.fillMaxWidth()) {
                                Text("OverlayBarMarker")
                            }
                        }
                    }
                }
            }
            waitFrames(3)
            assertTrue("OverlayBarMarker" in readLabels(activity))

            // Without animation (e.g., E-Reader build), hiding must remove the bar within 2 frames (well under READER_BARS_FADE_MS).
            inst.runOnMainSync { shown = false }
            waitFrames(2)
            assertFalse("OverlayBarMarker" in readLabels(activity))

            inst.runOnMainSync { shown = true }
            waitFrames(2)
            assertTrue("OverlayBarMarker" in readLabels(activity))
        } finally {
            inst.runOnMainSync { activity.finish() }
        }
    }
}
