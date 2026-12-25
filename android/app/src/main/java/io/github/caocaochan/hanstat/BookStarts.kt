package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import org.json.JSONObject

/**
 * The day each book was started, for books not marked read (a read mark has its own dates): given
 * by hand, or set when tracking begins. Synced with the past goals (desktop `started_marks`).
 */
internal class BookStarts(context: Context) {
    private val prefs = context.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    /** Epoch day by book. */
    var days by mutableStateOf(load())
        private set

    /** The day given by hand; none takes it away. */
    @Synchronized
    fun set(bookId: String, day: Long?) {
        if (days[bookId] == day) return
        put(bookId, day, maxOf(System.currentTimeMillis(), prefs.getLong("${bookId}_at", 0L) + 1))
    }

    /**
     * Tracking begins. Dated just after what was there before, so that in sync a day given by hand
     * wins, and of two devices the earlier day.
     */
    @Synchronized
    fun startWithTracking(bookId: String, today: Long) {
        if (bookId !in days) put(bookId, today, prefs.getLong("${bookId}_at", 0L) + 1)
    }

    /** A new edition of the book takes over the day of the old one. */
    @Synchronized
    fun rekey(oldId: String, newId: String) {
        if (oldId == newId || !prefs.contains(oldId)) return
        prefs.edit().apply {
            if (!prefs.contains(newId)) {
                putLong(newId, prefs.getLong(oldId, NONE)).putLong("${newId}_at", prefs.getLong("${oldId}_at", 1L))
            }
            remove(oldId).remove("${oldId}_at")
        }.commit()
        days = load()
    }

    @Synchronized
    fun clear() {
        prefs.edit().clear().commit()
        days = emptyMap()
    }

    /** `book_started` as other devices read it. */
    fun toSync(): JSONObject = JSONObject().also { out ->
        for ((id, raw) in prefs.all) {
            if (id.length != 64) continue
            val day = raw as? Long ?: continue
            out.put(id, JSONObject().put("at", prefs.getLong("${id}_at", 1L)).apply { if (day != NONE) put("day", day) })
        }
    }

    /** Takes over what sync merged from [toSync] and another device. */
    @Synchronized
    fun fromSync(merged: JSONObject) {
        prefs.edit().apply {
            for (id in merged.keys()) {
                val mark = merged.optJSONObject(id) ?: continue
                if (id.length == 64) putLong(id, mark.optLong("day", NONE)).putLong("${id}_at", mark.optLong("at", 1L))
            }
        }.commit()
        days = load()
    }

    private fun put(bookId: String, day: Long?, at: Long) {
        prefs.edit().putLong(bookId, day ?: NONE).putLong("${bookId}_at", at).commit()
        days = if (day == null) days - bookId else days + (bookId to day)
    }

    private fun load(): Map<String, Long> = buildMap {
        for ((id, raw) in prefs.all) if (!id.endsWith("_at") && raw is Long && raw != NONE) put(id, raw)
    }

    private companion object {
        const val NAME = "book_started_dates"

        /** Taken away again. */
        const val NONE = Long.MIN_VALUE
    }
}

/** A book not marked read, with its start day. */
internal data class StartedBook(val bookId: String, val title: String, val day: Long)

/** Keeps only the start date of the dates dialog: the book stays unread. */
@Composable
internal fun SaveStartOnly(start: Long?, today: Long, had: Boolean, onSave: (Long?) -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        Text(
            "Not finished, or dropped? Keep only the start date and leave the book unread.",
            style = MaterialTheme.typography.bodySmall,
            color = LocalYedu.current.muted,
        )
        OutlinedButton(
            enabled = if (start == null) had else start <= today,
            onClick = { onSave(start) },
        ) { Text(if (start == null && had) "Remove start date" else "Save start date") }
    }
}
