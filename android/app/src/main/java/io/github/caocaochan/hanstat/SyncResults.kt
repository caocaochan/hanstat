package io.github.caocaochan.hanstat

import android.content.Context
import android.util.AtomicFile
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.io.FileNotFoundException
import org.json.JSONArray
import org.json.JSONObject

/** How the last sync with a computer, or with Dropbox, went. */
internal data class SyncResult(
    val atMs: Long,
    val ok: Boolean,
    /** What was synced, or why it stopped. */
    val text: String,
    /** What was left out or failed, each with its reason. */
    val problems: List<String> = emptyList(),
    /** Trying again doesn't help before the user does something. */
    val needsUser: Boolean = false,
    /** How many syncs have failed since the last good one. */
    val failures: Int = 0,
    val lastGoodMs: Long = 0L,
) {
    /** Worth a mark on the Sync entry. */
    val needsAttention: Boolean get() = needsUser || !ok && failures >= 3
}

/** The last result per computer ([PairedDesktop.desktopId]) and for Dropbox, also of automatic syncs. */
internal object SyncResults {
    private const val MaxProblems = 200
    private var file: AtomicFile? = null

    var all by mutableStateOf<Map<String, SyncResult>>(emptyMap())
        private set

    @Synchronized
    fun load(context: Context) {
        if (file != null) return
        val f = AtomicFile(File(context.applicationContext.filesDir, "sync-results.json"))
        file = f
        all = runCatching {
            val root = JSONObject(f.readFully().decodeToString())
            root.keys().asSequence().associateWith { key ->
                val o = root.getJSONObject(key)
                SyncResult(
                    atMs = o.optLong("at"),
                    ok = o.optBoolean("ok"),
                    text = o.optString("text"),
                    problems = o.optJSONArray("problems")?.let { a -> List(a.length(), a::optString) }.orEmpty(),
                    needsUser = o.optBoolean("needs_user"),
                    failures = o.optInt("failures"),
                    lastGoodMs = o.optLong("last_good"),
                )
            }
        }.getOrElse {
            if (it !is FileNotFoundException) android.util.Log.w("SyncResults", it)
            emptyMap()
        }
    }

    fun good(context: Context, key: String, text: String, problems: List<String>, needsUser: Boolean = false) {
        val now = System.currentTimeMillis()
        put(context, key, SyncResult(now, true, text, problems.distinct().take(MaxProblems), needsUser, lastGoodMs = now))
    }

    /** [quiet]: it was only offline, which counts after a day. */
    fun failed(context: Context, key: String, text: String, needsUser: Boolean, quiet: Boolean = false) {
        load(context)
        val before = all[key]
        val now = System.currentTimeMillis()
        val counts = !quiet || now - (before?.lastGoodMs ?: 0L) > 86_400_000L
        put(
            context, key,
            SyncResult(
                now, false, text, emptyList(), needsUser,
                (before?.failures ?: 0) + if (counts) 1 else 0, before?.lastGoodMs ?: 0L,
            ),
        )
    }

    fun forget(context: Context, key: String) {
        load(context)
        if (key in all) save(all - key)
    }

    private fun put(context: Context, key: String, result: SyncResult) {
        load(context)
        save(all + (key to result))
    }

    @Synchronized
    private fun save(next: Map<String, SyncResult>) {
        all = next
        val root = JSONObject()
        for ((key, r) in next) {
            root.put(
                key,
                JSONObject().put("at", r.atMs).put("ok", r.ok).put("text", r.text)
                    .put("problems", JSONArray(r.problems)).put("needs_user", r.needsUser)
                    .put("failures", r.failures).put("last_good", r.lastGoodMs),
            )
        }
        val f = file ?: return
        runCatching {
            val out = f.startWrite()
            try {
                out.write(root.toString().encodeToByteArray())
                f.finishWrite(out)
            } catch (failure: Exception) {
                f.failWrite(out)
                throw failure
            }
        }
    }
}
