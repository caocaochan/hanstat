package io.github.caocaochan.hanstat

import android.content.Context
import android.media.AudioAttributes
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaPlayer
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

private const val MaxGoalClipBytes = 16L * 1024 * 1024
private val goalClipWrites = Mutex()

internal class GoalClipStore(private val context: Context) {
    val file = File(context.filesDir, "goal-sound")
    val hasCustom get() = file.isFile

    suspend fun install(source: InputStream) {
        goalClipWrites.withLock {
            val pending = File.createTempFile("goal-sound-", ".part", file.parentFile)
            try {
                val buffer = ByteArray(32 * 1024)
                var size = 0L
                FileOutputStream(pending).use { output ->
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val count = source.read(buffer)
                        if (count < 0) break
                        size += count
                        if (size > MaxGoalClipBytes) throw IOException("Choose a sound file under 16 MiB.")
                        output.write(buffer, 0, count)
                    }
                    output.fd.sync()
                }
                val extractor = MediaExtractor()
                val hasAudio = try {
                    FileInputStream(pending).use { input ->
                        extractor.setDataSource(input.fd, 0, size)
                        (0 until extractor.trackCount).any {
                            extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
                        }
                    }
                } catch (_: IOException) {
                    false
                } finally {
                    extractor.release()
                }
                if (!hasAudio) throw IOException("This file contains no readable audio.")
                currentCoroutineContext().ensureActive()
                Files.move(pending.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
                SyncFiles(context).noteAdded("goal_sound", GoalSoundSyncName)
            } finally {
                pending.delete()
            }
        }
    }

    /** [everywhere]: on all synced devices, not only here. */
    suspend fun reset(everywhere: Boolean = false) {
        goalClipWrites.withLock {
            if (Files.deleteIfExists(file.toPath())) SyncFiles(context).noteDeleted("goal_sound", GoalSoundSyncName, everywhere)
        }
    }
}

/** Plays one clip at a time, using the media stream so the ringer mode has no effect. */
internal class GoalSound(private val context: Context) {
    private val clip = GoalClipStore(context)
    private var player: MediaPlayer? = null
    private var activeOnComplete: (() -> Unit)? = null

    fun stop() {
        val old = player
        player = null
        val done = activeOnComplete
        activeOnComplete = null
        old?.release()
        done?.invoke()
    }

    fun play(useCustom: Boolean = clip.hasCustom, onComplete: (() -> Unit)? = null) {
        stop()
        val next = MediaPlayer()
        player = next
        activeOnComplete = onComplete
        fun failed() {
            if (player !== next) return
            val savedComplete = activeOnComplete
            activeOnComplete = null
            stop()
            if (useCustom) play(false, savedComplete)
            else savedComplete?.invoke()
        }
        try {
            next.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build(),
            )
            if (useCustom) {
                FileInputStream(clip.file).use { next.setDataSource(it.fd) }
            } else {
                context.resources.openRawResourceFd(R.raw.goal_met).use {
                    next.setDataSource(it.fileDescriptor, it.startOffset, it.length)
                }
            }
            next.setOnPreparedListener {
                if (player === it) runCatching { it.start() }.onFailure { failed() }
            }
            next.setOnCompletionListener { if (player === it) stop() }
            next.setOnErrorListener { _, _, _ -> failed(); true }
            next.prepareAsync()
        } catch (_: Exception) {
            failed()
        }
    }
}
