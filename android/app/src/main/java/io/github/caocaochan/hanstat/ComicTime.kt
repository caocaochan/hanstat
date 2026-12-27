package io.github.caocaochan.hanstat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.caocaochan.hanstat.readerbridge.ComicClock
import io.github.caocaochan.hanstat.readerbridge.ComicOpen
import io.github.caocaochan.hanstat.readerbridge.ComicOpenText
import kotlinx.coroutines.delay

/** Reading time in comics. The shared clock measures it, and its sessions go beside the books'. */
internal class ComicTime(private val model: OfflineLibraryModel) {
    private val clock = ComicClock()
    var summary by mutableStateOf(clock.summary())
        private set
    var running by mutableStateOf(false)
        private set
    @Volatile var activeSessionId: String? = null
        private set

    fun tick(open: ComicOpen?) {
        val settings = model.trackerSettings
        val now = System.currentTimeMillis()
        val day = localReadingDayEpoch(settings.dayStartHour, now).toInt()
        val done = clock.tick(open, now, day, settings.idleMinutes.toUInt(), settings.autoStartTimer)
        if (open == null) {
            activeSessionId = null
        } else if (done.isNotEmpty()) {
            activeSessionId = done.last().id
        }
        model.breakReminders.reportComicTick(clock.lastCounted(), clock.lastTakenBackMs().toLong())
        val endedLangs = linkedSetOf<String>()
        for (s in done) {
            val ended = open == null || done.size > 1
            model.recordSession(
                ReadingSessionRecord(
                    id = s.id, bookId = s.book, bookTitle = s.title, korean = s.language == "ko",
                    dayEpoch = localReadingDayEpoch(settings.dayStartHour, s.started), startedMs = s.started, endedMs = s.ended,
                    seconds = (s.ms / 1000).toInt(), chars = s.chars.toInt(), pageTurns = 0, lang = s.language,
                ),
                // A later write replaces one that waits. Only the last of the running session may be replaced.
                sync = ended,
            )
            if (ended && s.ms > 0L) endedLangs.add(s.language)
        }
        for (code in endedLangs) {
            BookLanguage.languageGroups.firstOrNull { it.dictCode == code }?.let(model::checkAchievements)
        }
        show()
    }

    fun toggle() {
        clock.toggle(System.currentTimeMillis())
        show()
    }

    fun reportBlocked(blocked: Boolean) {
        model.breakReminders.reportScreenBlocked(blocked)
    }

    private fun show() {
        summary = clock.summary()
        running = clock.running()
    }
}

/** Measures while the comic is on the screen. [open] says what of it is, or `null` for nothing to count. */
@Composable
internal fun ReadsComic(
    time: ComicTime,
    blocked: () -> Boolean = { false },
    open: () -> ComicOpen?,
) {
    val now by rememberUpdatedState(open)
    val isBlocked by rememberUpdatedState(blocked)
    val lifecycle = LocalLifecycleOwner.current
    LaunchedEffect(time, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            try {
                while (true) {
                    time.reportBlocked(isBlocked())
                    delay(1000)
                    time.reportBlocked(isBlocked())
                    time.tick(now())
                }
            } finally {
                time.reportBlocked(false)
                time.tick(null)
            }
        }
    }
}

/** What of a text is on the screen, for [ComicOpen]. */
internal fun comicTexts(part: String, words: ComicWords?): List<ComicOpenText> =
    words?.bubbles.orEmpty().map { ComicOpenText(part, it.text) }

/** The word that is looked up, as a part of the place: looking up is reading. */
internal fun ComicLookup.place(): String = "$bubble ${state.selectedText} ${state.visible}"

/** The time of this session, with the button that stops it. */
@Composable
internal fun ComicTimeRow(time: ComicTime) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
            .clickable(role = Role.Button, onClickLabel = if (time.running) "Pause" else "Go on", onClick = time::toggle)
            .heightIn(min = 48.dp).padding(horizontal = 4.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Symbol(if (time.running) Glyph.Pause else Glyph.Play, p.muted, 20, filled = true)
        Text("Reading time · ${time.summary}", color = p.text)
    }
}
