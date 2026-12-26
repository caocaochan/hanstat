package io.github.caocaochan.hanstat

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import java.io.File
import kotlin.coroutines.resume
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/** Plays the sounds of a flashcard one after the other. */
internal class CardPlayer(context: Context, private val scope: CoroutineScope) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val kind = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    // Music gets quieter meanwhile.
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK).setAudioAttributes(kind).build()
    private var job: Job? = null
    /** Starting and letting go of a player takes up to 70 ms, which the next card must not wait for. */
    private val aside = Dispatchers.IO.limitedParallelism(1)

    fun stop() { job?.cancel() }

    fun play(clips: List<suspend () -> File?>, failed: (String) -> Unit) {
        stop()
        val before = job
        job = scope.launch(aside) {
            before?.join()
            try {
                for (clip in clips) {
                    val file = runCatching { clip() }.getOrNull()?.takeIf { it.length() > 0 }
                    ensureActive()
                    if (file == null || !one(file)) withContext(Dispatchers.Main) { failed("This sound can't be played") }
                }
            } finally {
                audio.abandonAudioFocusRequest(focus)
            }
        }
    }

    private suspend fun one(file: File): Boolean {
        val player = MediaPlayer()
        try {
            if (runCatching { player.setAudioAttributes(kind); player.setDataSource(file.path); player.prepare() }.isFailure) return false
            audio.requestAudioFocus(focus)
            return suspendCancellableCoroutine { on ->
                player.setOnCompletionListener { if (on.isActive) on.resume(true) }
                player.setOnErrorListener { _, _, _ -> if (on.isActive) on.resume(false); true }
                player.start()
            }
        } finally {
            player.release()
        }
    }
}
