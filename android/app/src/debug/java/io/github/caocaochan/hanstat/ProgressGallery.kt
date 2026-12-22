package io.github.caocaochan.hanstat

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import java.io.File
import java.util.Locale
import org.json.JSONArray
import org.json.JSONObject

/**
 * Progress with answers saved from the desktop's test records. It reads only its own
 * folder in the cache, never the Library or the history of this app.
 *
 * `am start -n <app>/io.github.caocaochan.hanstat.ProgressGallery --es page overview --ei w 390`
 */
class ProgressGallery : ComponentActivity() {
    private var ask by mutableStateOf<Intent?>(null)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        ask = intent
        setContent {
            val now = ask ?: return@setContent
            val name = now.getStringExtra("page") ?: "overview"
            val look = Appearance.entries.firstOrNull { it.name == now.getStringExtra("look") } ?: Appearance.Macchiato
            YeduTheme(look) {
                val own = LocalDensity.current
                val px = resources.displayMetrics.widthPixels
                val density = Density(px / now.getIntExtra("w", 390).toFloat(), now.getFloatExtra("font", 1f))
                val ink = now.getStringExtra("ink")
                CompositionLocalProvider(LocalDensity provides if (now.hasExtra("w")) density else own,
                    LocalYedu provides (if (ink == "light") EInkLight else if (ink == "dark") EInkDark else LocalYedu.current),
                    LocalYeduSurface provides if (ink != null) EInkSurfaceSpec else LocalYeduSurface.current) {
                    val scope = rememberCoroutineScope()
                    val x = remember(now) {
                        val host = Saved(File(cacheDir, "progress-gallery"), name)
                        val code = now.getStringExtra("lang") ?: "zh"
                        ProgressPanel(host, BookLanguage.languageGroups.first { it.dictCode == code }, host.first.obj("asked") ?: JSONObject(), scope)
                    }
                    x.outside = { action, b -> Log.i("ProgressGallery", "$action $b"); x.toast = action }
                    LaunchedEffect(x.page) { if (x.page != null) { now.getIntExtra("at", 0).takeIf { it > 0 }?.let { x.list.scrollToItem(it) }; Log.i("ProgressGallery", "ready $name") } }
                    Box(Modifier.fillMaxSize()) { ProgressScreen(x, setOf("zh", "ja")) }
                }
            }
        }
    }
    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); ask = intent }

    private class Saved(private val dir: File, private val name: String) : ProgressHost {
        private fun read(name: String) = JSONObject(File(dir, "pages/$name.json").readText())
        val first = read(name)
        private val all = File(dir, "pages").list().orEmpty().map { it.removeSuffix(".json") }
        override val books = JSONArray(File(dir, "books.json").readText()).let { a -> List(a.length()) { a.getJSONObject(it) } }.map {
            ShownBook(it.str("id"), it.str("title"), it.optInt("progress"), it.yes("read"), it.optLong("last").takeIf { t -> t > 0 }, File(dir, "covers/${it.str("id")}.png").takeIf(File::isFile))
        }
        override val revision: Any = 1
        private var begun = false
        override suspend fun ask(query: JSONObject, language: BookLanguage, action: String, uri: Uri?): ProgressAnswer {
            if (!begun) { begun = true; return ProgressAnswer(JSONObject(first.toString())) }
            Log.i("ProgressGallery", "ask $query")
            val want = query.str("tab").lowercase(Locale.ENGLISH).replace(' ', '-')
            return ProgressAnswer(if (want in all) read(want) else JSONObject(first.toString()))
        }
        override suspend fun goals(language: BookLanguage) = runCatching { read(if (File(dir, "pages/goals-of-$name.json").isFile) "goals-of-$name" else "goals").getJSONObject("goals") }.getOrNull()
        override fun goalsChanged() {}
        override suspend fun meaning(word: String, language: BookLanguage) = "wù" to "fog; mist"
        override suspend fun sentences(places: List<JSONObject>) = places.map { "江面起雾时，渡口就只剩下那盏灯了。" }
        override suspend fun paint(card: JSONObject, language: BookLanguage) = paintCard(card, Locale.forLanguageTag(language.tag)) { id -> books.firstOrNull { it.id == id }?.cover }
        override suspend fun act(action: String, b: JSONObject, language: BookLanguage) = action
        override suspend fun history(op: String, language: BookLanguage, uri: Uri?) = op
    }
}
