package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.core.content.edit
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.PaddingValues
import io.github.caocaochan.hanstat.readerbridge.ScriptTarget
import java.io.File
import org.json.JSONObject

/** One book's 简/繁 switch; `at` (unix ms) lets sync keep the newest change. */
internal data class ScriptMark(val shown: Boolean, val at: Long)

/**
 * Per-book 简/繁 state ("reader-script" preferences, book id -> {"shown","at"}) and
 * the official-forms choice. The converted text is cached under cacheDir/script.
 */
internal class ReaderScriptStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences("reader-script", Context.MODE_PRIVATE)
    val cacheDir: File = File(context.applicationContext.cacheDir, "script")

    fun mark(bookId: String): ScriptMark? = prefs.getString(bookId, null)?.let { raw ->
        runCatching { JSONObject(raw).let { ScriptMark(it.getBoolean("shown"), it.optLong("at")) } }.getOrNull()
    }

    fun shown(bookId: String): Boolean = mark(bookId)?.shown == true

    fun set(bookId: String, shown: Boolean, at: Long = System.currentTimeMillis()) {
        prefs.edit { putString(bookId, JSONObject().put("shown", shown).put("at", at).toString()) }
    }

    /** A synced mark: taken only when newer than this device's. Returns true when it changed. */
    fun merge(bookId: String, incoming: ScriptMark): Boolean {
        val local = mark(bookId)
        if (local != null && local.at >= incoming.at) return false
        set(bookId, incoming.shown, incoming.at)
        return local?.shown != incoming.shown
    }

    var officialForms: Boolean
        get() = prefs.getBoolean("__official_forms", false)
        set(value) { prefs.edit { putBoolean("__official_forms", value) } }
}

internal fun ScriptTarget.glyph(): String = if (this == ScriptTarget.TRADITIONAL) "繁" else "简"

internal fun ScriptTarget.scriptName(): String =
    if (this == ScriptTarget.TRADITIONAL) "Traditional characters (繁體字)" else "Simplified characters (简体字)"

/** The Aa sheet's Script row: one button for the other script, tapped again for the original. */
@Composable
internal fun ReaderScriptSection(
    target: ScriptTarget,
    shown: Boolean,
    busy: Boolean,
    official: Boolean,
    onToggle: () -> Unit,
    onOfficial: (Boolean) -> Unit,
) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth().pageRow(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Script", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 8.dp))
        Row(
            Modifier.fillMaxWidth().padding(vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(
                onClick = onToggle,
                enabled = !busy,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(0.dp),
                border = BorderStroke(if (shown) 2.dp else 1.dp, if (shown) p.accent else p.muted.copy(alpha = 0.5f)),
                colors = ButtonDefaults.outlinedButtonColors(
                    containerColor = if (shown) p.accent.copy(alpha = 0.18f) else androidx.compose.ui.graphics.Color.Transparent,
                    contentColor = if (shown) p.accent else MaterialTheme.colorScheme.onSurface,
                ),
                modifier = Modifier.size(width = 52.dp, height = 44.dp),
            ) {
                Text(target.glyph(), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            }
            Text(
                when {
                    busy -> "Converting the whole book…"
                    shown -> "Showing ${target.scriptName()}. Tap again for the original."
                    else -> "Show this book in ${target.scriptName()}."
                },
                color = p.muted,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.weight(1f),
            )
        }
        if (target == ScriptTarget.TRADITIONAL) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = !official, onClick = { onOfficial(false) }, label = { Text("台 秘 了解") })
                FilterChip(selected = official, onClick = { onOfficial(true) }, label = { Text("臺 祕 瞭解") })
            }
        }
    }
}
