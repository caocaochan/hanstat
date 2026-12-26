package io.github.caocaochan.hanstat

import android.content.Intent
import android.os.Bundle
import android.util.Log
import android.view.FrameMetrics
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.ReviewStore
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Cards of a store in `cards/<folder>` of the app's external files (`review.db` and `media`), to look at or to measure.
 *
 * `--es store a` puts them into the app itself, turns Review on and ends the app. Only for the scratch app.
 *
 * `--es clip a.png,b.ogg` or `--es clip some text` copies it, for trying Paste.
 *
 * `--es anki Mining` names a deck for new cards in Anki, for the question where cards go.
 *
 * `am start -n <app>/io.github.caocaochan.hanstat.CardGallery --es folder a --es kind Lapis --es places 0,3 [--es side q|a] [--ez times true]`
 */
class CardGallery : ComponentActivity() {
    private var ask by mutableStateOf<Intent?>(null)
    private val frames = java.util.Collections.synchronizedList(ArrayList<Double>())

    /** Puts files of `cards/clip` (or text) on the clipboard, as a file app does with "Copy". */
    private fun clip(what: String) {
        check(packageName.endsWith(".scratch"))
        val files = what.split(',').map { File(getExternalFilesDir(null), "cards/clip/$it") }
        val clip = if (!files.all(File::exists)) android.content.ClipData.newPlainText("text", what) else {
            val uris = files.map { from ->
                val to = File(cacheDir, "shared-pictures/${from.name}")
                from.copyTo(to, true)
                androidx.core.content.FileProvider.getUriForFile(this, "$packageName.updates", to)
            }
            android.content.ClipData.newUri(contentResolver, "files", uris[0]).apply { uris.drop(1).forEach { addItem(contentResolver, android.content.ClipData.Item(it)) } }
        }
        getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(clip)
        finish()
    }

    /** As if this deck were chosen for Chinese in Settings > Anki. AnkiDroid itself is not asked, and this app has no permission for it. */
    private fun anki(deck: String) {
        check(packageName.endsWith(".scratch"))
        getSharedPreferences("ankidroid", MODE_PRIVATE).edit().putString("deck_name", deck).remove("card_profiles").commit()
        finishAndRemoveTask()
        Runtime.getRuntime().exit(0)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        intent.getStringExtra("clip")?.let { return clip(it) }
        intent.getStringExtra("anki")?.let { return anki(it) }
        intent.getStringExtra("store")?.let { return keep(it, intent.getBooleanExtra("comics", false)) }
        enableEdgeToEdge()
        ReaderTypefaces.init(this)
        window.addOnFrameMetricsAvailableListener({ _, m, _ ->
            // The work of the app for one frame, without waiting for the screen.
            val parts = listOf(FrameMetrics.INPUT_HANDLING_DURATION, FrameMetrics.ANIMATION_DURATION, FrameMetrics.LAYOUT_MEASURE_DURATION,
                FrameMetrics.DRAW_DURATION, FrameMetrics.SYNC_DURATION, FrameMetrics.COMMAND_ISSUE_DURATION)
            frames += parts.sumOf(m::getMetric) / 1e6
        }, android.os.Handler(android.os.Looper.getMainLooper()))
        ask = intent
        setContent {
            val now = ask ?: return@setContent
            val look = Appearance.entries.firstOrNull { it.name == now.getStringExtra("look") } ?: Appearance.Macchiato
            YeduTheme(look) {
                val ink = now.getStringExtra("ink")
                CompositionLocalProvider(LocalYedu provides (if (ink == "light") EInkLight else if (ink == "dark") EInkDark else LocalYedu.current)) {
                    key(now) { if (now.getBooleanExtra("times", false)) Times(now) else Look(now) }
                }
            }
        }
    }

    private fun keep(folder: String, comics: Boolean) {
        check(packageName.endsWith(".scratch"))
        val from = File(getExternalFilesDir(null), "cards/$folder")
        filesDir.listFiles { f -> f.name.startsWith("review") }?.forEach { it.deleteRecursively() }
        File(from, "review.db").takeIf { it.exists() }?.copyTo(File(filesDir, "review.db"))
        File(from, "media").takeIf { it.exists() }?.copyRecursively(File(filesDir, "review-media"))
        getSharedPreferences("review", MODE_PRIVATE).edit().clear().putBoolean("enabled", true).commit()
        getSharedPreferences("comic_shelf", MODE_PRIVATE).edit().putBoolean("enabled", comics).commit()
        Log.i("CardGallery", "stored")
        finishAndRemoveTask()
        Runtime.getRuntime().exit(0)
    }

    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); ask = intent }

    private suspend fun load(ask: Intent): List<ShownCard> = withContext(Dispatchers.IO) {
        // SQLite can't work on the shared storage.
        val folder = File(cacheDir, "cards")
        // The link first: deleting goes through it, to the pictures themselves.
        java.nio.file.Files.deleteIfExists(File(folder, "media").toPath())
        folder.deleteRecursively()
        folder.mkdirs()
        val from = File(getExternalFilesDir(null), "cards/${ask.getStringExtra("folder") ?: "public"}")
        File(from, "review.db").copyTo(File(folder, "review.db"))
        android.system.Os.symlink(File(from, "media").path, File(folder, "media").path)
        ReviewStore.open(folder.path).use { store ->
            val ids = store.cards(ask.getStringExtra("kind"))
            val places = ask.getStringExtra("places")?.split(',')?.map { it.toInt() } ?: ids.indices.toList()
            var native = 0.0
            val made = places.mapNotNull(ids::getOrNull).map { id ->
                val from = System.nanoTime()
                ShownCard.of(store.card(id)).also { native += (System.nanoTime() - from) / 1e6 }
            }
            Log.i("CardGallery", "read ${made.size} cards, ${"%.2f".format(native / made.size.coerceAtLeast(1))} ms each")
            made
        }
    }

    @androidx.compose.runtime.Composable
    private fun Look(ask: Intent) {
        val shown = remember { mutableStateListOf<ShownCard>() }
        val scroll = rememberScrollState()
        LaunchedEffect(Unit) {
            shown += load(ask)
            repeat(20) { withFrameNanos {} }
            scroll.scrollTo(ask.getIntExtra("at", 0))
            Log.i("CardGallery", "ready")
        }
        val side = ask.getStringExtra("side")
        Column(
            Modifier.fillMaxSize().background(LocalYedu.current.mantle).safeDrawingPadding().verticalScroll(scroll).padding(12.dp),
            Arrangement.spacedBy(16.dp),
        ) {
            val act = CardActions({ Log.i("CardGallery", "play $it") }, { Log.i("CardGallery", "link $it") }, { Log.i("CardGallery", "enlarge ${it.name}") })
            for (c in shown) {
                if (side != "a") ReviewCardView(c, remember { CardState() }, act)
                if (side != "q") ReviewCardView(c, remember { CardState(true).apply { typed = c.expects?.drop(1)?.plus("x").orEmpty() } }, act)
            }
        }
    }

    /** Every card, question then answer, as in a session. */
    @androidx.compose.runtime.Composable
    private fun Times(ask: Intent) {
        var now by remember { mutableStateOf<Pair<ShownCard, CardState>?>(null) }
        LaunchedEffect(Unit) {
            val cards = load(ask)
            val took = List(2) { ArrayList<Double>() }
            val ready = ArrayList<Double>()
            suspend fun settle(into: MutableList<Double>?) {
                repeat(8) { withFrameNanos {} }
                into?.add(frames.toList().maxOrNull() ?: 0.0)
                frames.clear()
            }
            for (c in cards) {
                settle(null)
                val state = CardState()
                now = c to state
                settle(took[0])
                // Nobody answers sooner; the answer is made ready in this time.
                kotlinx.coroutines.delay(500)
                settle(ready)
                state.answered = true
                settle(took[1])
            }
            for ((name, t) in listOf("question", "answer", "part ready").zip(took + listOf(ready))) {
                t.sort()
                fun at(p: Int) = "%.1f".format(t[(t.size - 1) * p / 100])
                Log.i("CardGallery", "$name: ${t.size} cards, median ${at(50)} ms, p95 ${at(95)}, most ${at(100)}")
            }
            Log.i("CardGallery", "done")
        }
        Column(Modifier.fillMaxSize().background(LocalYedu.current.mantle).safeDrawingPadding().verticalScroll(rememberScrollState()).padding(12.dp)) {
            now?.let { (c, s) -> ReviewCardView(c, s, CardActions()) }
        }
    }
}
