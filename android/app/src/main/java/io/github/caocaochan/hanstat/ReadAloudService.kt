package io.github.caocaochan.hanstat

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import io.github.caocaochan.hanstat.readerbridge.NativeAudioClip
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import java.io.File
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** A recording can contain the whole chapter even when only one card is queued. */
internal fun NativeChapterAudio.forSlide(slide: VnSlide.Text): NativeChapterAudio {
    val selected = clips.filter { clip ->
        slide.overlapsSpeech(clip.utf16Start, clip.utf16End)
    }
    val last = selected.lastOrNull() ?: return copy(clips = emptyList())
    val next = clips.getOrNull(clips.lastIndexOf(last) + 1)
    val nextStart = next?.takeIf { it.audioPath == last.audioPath && it.beginMs > last.beginMs }?.beginMs
    if (nextStart == null || (last.endMs ?: ULong.MAX_VALUE) <= nextStart) return copy(clips = selected)
    return copy(clips = selected.dropLast(1) + last.copy(endMs = nextStart))
}

internal data class CompletedSpokenSentence(
    val bookId: String,
    val language: BookLanguage,
    val chars: Int,
    val audioSecondsAtSpeed: Double,
    val chapter: Int = 0,
    val start: Int = 0,
    val text: String = "",
)

internal sealed class SleepTimerPreset {
    data object Off : SleepTimerPreset()
    data class Minutes(val minutes: Int) : SleepTimerPreset()
    data object EndOfChapter : SleepTimerPreset()
}

internal data class ReadAloudState(
    val active: Boolean = false,
    val playing: Boolean = false,
    val loading: Boolean = false,
    val bookId: String = "",
    val bookTitle: String = "",
    val chapterTitle: String = "",
    val spine: Int = 0,
    val sentenceIndex: Int = 0,
    val totalSentences: Int = 0,
    val utf16Start: Int = 0,
    val utf16End: Int = 0,
    val sentenceText: String = "",
    val speed: Float = 1.0f,
    val sourceLabel: String = "",
    val sleepTimerPreset: SleepTimerPreset = SleepTimerPreset.Off,
    val sleepTimerBadge: String? = null,
    val error: String? = null,
    /** Goes up each time a sentence is started, the same one again included. */
    val playId: Int = 0,
) {
    val range: IntRange get() = utf16Start until utf16End
}

internal data class SystemTtsEngineInfo(
    val packageName: String,
    val label: String,
)

internal fun queryInstalledTtsEngines(context: Context): List<SystemTtsEngineInfo> {
    val pm = context.packageManager
    val intent = Intent(TextToSpeech.Engine.INTENT_ACTION_TTS_SERVICE)
    val services = runCatching {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.queryIntentServices(intent, PackageManager.ResolveInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            pm.queryIntentServices(intent, 0)
        }
    }.getOrDefault(emptyList())
    val seen = LinkedHashSet<String>()
    return services.mapNotNull { info ->
        val si = info.serviceInfo ?: return@mapNotNull null
        val pkg = si.packageName?.takeIf { it.isNotBlank() } ?: return@mapNotNull null
        if (!seen.add(pkg)) return@mapNotNull null
        val label = si.loadLabel(pm).toString().trim()
            .ifEmpty { si.applicationInfo?.loadLabel(pm)?.toString()?.trim().orEmpty() }
            .ifEmpty { pkg }
        SystemTtsEngineInfo(packageName = pkg, label = label)
    }.sortedBy { it.label.lowercase(Locale.ROOT) }
}

internal fun readSystemDefaultTtsPackage(context: Context): String = runCatching {
    Settings.Secure.getString(context.contentResolver, "tts_default_synth").orEmpty().trim()
}.getOrDefault("")

internal fun buildTtsEngineDropdownItems(
    installed: List<SystemTtsEngineInfo>,
    systemDefaultPkg: String,
    selectedPkg: String,
): List<Pair<String, String>> {
    val cleanDefault = systemDefaultPkg.trim()
    val cleanSelected = selectedPkg.trim()
    val defaultInfo = installed.firstOrNull { it.packageName == cleanDefault }
    val defaultLabel = if (defaultInfo != null) {
        "System default (${defaultInfo.label})"
    } else {
        "System default"
    }
    val labelCounts = installed.groupingBy { it.label }.eachCount()
    val out = ArrayList<Pair<String, String>>(installed.size + 2)
    out += "" to defaultLabel
    for (engine in installed) {
        val display = if ((labelCounts[engine.label] ?: 0) > 1) {
            "${engine.label} (${engine.packageName})"
        } else {
            engine.label
        }
        out += engine.packageName to display
    }
    if (cleanSelected.isNotEmpty() && installed.none { it.packageName == cleanSelected }) {
        out += cleanSelected to "$cleanSelected (not installed)"
    }
    return out
}

internal fun compactTtsEngineSourceLabel(packageName: String, label: String): String {
    val pkg = packageName.trim()
    val clean = label.trim()
    val shortName = when {
        pkg == "com.google.android.tts" -> "Google"
        pkg == "com.samsung.SMT" -> "Samsung"
        clean.isEmpty() -> ""
        clean.length <= 18 -> clean
        else -> clean.take(17).trimEnd() + "…"
    }
    return if (shortName.isEmpty()) "Device TTS" else "TTS · $shortName"
}

internal class SystemTtsSynthesizer(
    context: Context,
    val requestedEngine: String = "",
    val systemDefaultAtInit: String = "",
) {
    private val appContext = context.applicationContext
    private val ready = CompletableDeferred<Boolean>()
    private val pending = ConcurrentHashMap<String, CompletableDeferred<Boolean>>()
    private val cacheDir = File(appContext.cacheDir, "sys_tts").apply { mkdirs() }
    private val failed = AtomicBoolean(false)
    private val released = AtomicBoolean(false)
    private var tts: TextToSpeech? = null
    @Volatile private var boundEnginePackage: String = requestedEngine.trim()
    @Volatile private var boundEngineLabel: String = ""

    val isUsable: Boolean
        get() = !released.get() && !failed.get()

    val sourceLabel: String
        get() = compactTtsEngineSourceLabel(boundEnginePackage, boundEngineLabel)

    init {
        Handler(Looper.getMainLooper()).post {
            if (released.get()) {
                ready.complete(false)
                return@post
            }
            try {
                val installed = queryInstalledTtsEngines(appContext)
                val cleanRequested = requestedEngine.trim()
                val engineToBind = cleanRequested
                    .takeIf { it.isNotEmpty() && installed.any { e -> e.packageName == it } }
                    .orEmpty()
                var instance: TextToSpeech? = null
                val listener = TextToSpeech.OnInitListener { status ->
                    val current = instance
                    if (released.get()) {
                        runCatching { current?.stop(); current?.shutdown() }
                        ready.complete(false)
                        return@OnInitListener
                    }
                    if (status == TextToSpeech.SUCCESS && current != null) {
                        current.setOnUtteranceProgressListener(
                            object : UtteranceProgressListener() {
                                override fun onStart(utteranceId: String?) = Unit
                                override fun onDone(utteranceId: String?) {
                                    utteranceId?.let { pending.remove(it)?.complete(true) }
                                }
                                @Deprecated("Deprecated in Java")
                                override fun onError(utteranceId: String?) {
                                    utteranceId?.let { pending.remove(it)?.complete(false) }
                                }
                                override fun onError(utteranceId: String?, errorCode: Int) {
                                    utteranceId?.let { pending.remove(it)?.complete(false) }
                                }
                            },
                        )
                        val activePkg = engineToBind
                            .ifEmpty { runCatching { current.defaultEngine.orEmpty().trim() }.getOrDefault("") }
                            .ifEmpty { systemDefaultAtInit }
                        boundEnginePackage = activePkg
                        boundEngineLabel = installed.firstOrNull { it.packageName == activePkg }?.label.orEmpty()
                        tts = current
                        ready.complete(true)
                    } else {
                        failed.set(true)
                        runCatching { current?.shutdown() }
                        ready.complete(false)
                    }
                }
                instance = if (engineToBind.isNotEmpty()) {
                    TextToSpeech(appContext, listener, engineToBind)
                } else {
                    TextToSpeech(appContext, listener)
                }
                if (released.get()) {
                    runCatching { instance.stop(); instance.shutdown() }
                }
            } catch (_: Exception) {
                failed.set(true)
                ready.complete(false)
            }
        }
    }

    suspend fun synthesizeToTempWav(
        text: String,
        language: BookLanguage,
        spanishLocaleTag: String = "",
    ): File? {
        val ok = withTimeoutOrNull(10_000L) { ready.await() }
        if (ok != true) {
            if (ok == null) {
                failed.set(true)
                release()
            }
            return null
        }
        val engine = tts ?: return null
        val locale = when (language) {
            BookLanguage.Simplified -> Locale.SIMPLIFIED_CHINESE
            BookLanguage.Traditional -> Locale.TRADITIONAL_CHINESE
            BookLanguage.Korean -> Locale.KOREAN
            BookLanguage.Japanese -> Locale.JAPANESE
            BookLanguage.English -> Locale.US
            BookLanguage.German -> Locale.GERMANY
            BookLanguage.French -> Locale.FRANCE
            BookLanguage.Spanish -> {
                val chosen = spanishLocaleTag.trim()
                if (chosen.isNotEmpty()) {
                    Locale.forLanguageTag(chosen)
                } else {
                    Locale.getDefault().takeIf { it.toLanguageTag().startsWith("es", ignoreCase = true) }
                        ?: Locale.forLanguageTag("es")
                }
            }
            BookLanguage.Indonesian -> Locale.forLanguageTag("id-ID")
        }
        val utteranceId = UUID.randomUUID().toString()
        val outFile = File(cacheDir, "utt_$utteranceId.wav")
        val done = CompletableDeferred<Boolean>()
        pending[utteranceId] = done
        val queued = withContext(Dispatchers.Main) {
            val langResult = engine.setLanguage(locale)
            if (langResult == TextToSpeech.LANG_MISSING_DATA || langResult == TextToSpeech.LANG_NOT_SUPPORTED) {
                if (language == BookLanguage.Traditional) {
                    engine.setLanguage(Locale.SIMPLIFIED_CHINESE)
                } else if (language == BookLanguage.Spanish) {
                    val esRes = engine.setLanguage(Locale.forLanguageTag("es-ES"))
                    if (esRes == TextToSpeech.LANG_MISSING_DATA || esRes == TextToSpeech.LANG_NOT_SUPPORTED) {
                        engine.setLanguage(Locale.forLanguageTag("es-MX"))
                    }
                }
            }
            engine.synthesizeToFile(text, Bundle(), outFile, utteranceId) == TextToSpeech.SUCCESS
        }
        if (!queued) {
            pending.remove(utteranceId)
            outFile.delete()
            return null
        }
        val succeeded = withTimeoutOrNull(20_000L) { done.await() } == true
        pending.remove(utteranceId)
        if (!succeeded || !outFile.isFile || outFile.length() <= 44L) {
            outFile.delete()
            return null
        }
        return outFile
    }

    fun cleanupOldTemps() {
        val files = cacheDir.listFiles().orEmpty()
        if (files.size > 12) {
            files.sortedBy { it.lastModified() }.dropLast(6).forEach { it.delete() }
        }
    }

    fun release() {
        if (!released.compareAndSet(false, true)) return
        ready.complete(false)
        pending.values.forEach { it.complete(false) }
        pending.clear()
        Handler(Looper.getMainLooper()).post {
            runCatching { tts?.stop(); tts?.shutdown() }
            tts = null
        }
    }
}

/**
 * Shared Media3 read-aloud controller coordinating ExoPlayer, lock-screen / Bluetooth
 * MediaSession commands, offline `.hbook` clips, Azure Neural TTS caching, and Android
 * system TTS fallback.
 */
@OptIn(UnstableApi::class)
internal object ReadAloudEngine {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val _state = MutableStateFlow(ReadAloudState())
    val state: StateFlow<ReadAloudState> = _state.asStateFlow()

    private var appContext: Context? = null
    private var audioStore: BookAudioStore? = null
    private var systemTts: SystemTtsSynthesizer? = null
    private var player: ExoPlayer? = null
    private var activeBook: ImportedBook? = null
    private var activeSpine: Int = 0
    private var sentences: List<SpokenSentence> = emptyList()
    private var nativeClips: List<NativeAudioClip> = emptyList()
    private var nativeSourceLabel: String = ""
    private var nativeCurrentAudioPath: String? = null
    private var sentenceFile: File? = null
    /** Where the voice is in the clip last asked about by [voiceFraction]. */
    private var voiced: Pair<Pair<String, Long>, LongRange?>? = null
    private var nativeStopAtMs: Long? = null
    private var nativeTickerJob: Job? = null
    private var activeConfig: ReadAloudConfig = ReadAloudConfig()
    private var loadJob: Job? = null
    private var prefetchJob: Job? = null
    private var sleepTimerJob: Job? = null
    private var sleepTimerPreset: SleepTimerPreset = SleepTimerPreset.Off
    private var sleepTimerExpiresAtMs: Long? = null
    private var onChapterFinished: ((Int) -> Unit)? = null
    private var pausedByLookup = false
    private var pausedByGoalSound = false
    private var pausedByWordAudio = false
    @Volatile var onSentenceCompleted: ((CompletedSpokenSentence) -> Unit)? = null

    private fun currentBookSpeed(): Float {
        val book = activeBook
        return if (book != null) activeConfig.speedFor(book.language) else activeConfig.playbackSpeed
    }

    private fun reportCompletedSentence(book: ImportedBook, text: String, audioMs: Long, speed: Float) {
        if (audioMs <= 0L) return
        val chars = countReadingChars(text, book.language)
        if (chars <= 0) return
        val effectiveSecs = (audioMs / 1000.0) / speed.coerceIn(0.5f, 2.5f).toDouble()
        if (effectiveSecs > 0.05) {
            val state = _state.value
            onSentenceCompleted?.invoke(CompletedSpokenSentence(book.id, book.language, chars, effectiveSecs,
                state.spine, state.utf16Start, text))
        }
    }

    fun ensureInitialized(context: Context): ExoPlayer {
        val app = context.applicationContext
        if (appContext == null) {
            appContext = app
            audioStore = BookAudioStore(app)
            activeConfig = audioStore!!.loadConfig()
        }
        player?.let { return it }
        val attrs = AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_SPEECH)
            .build()
        val exo = ExoPlayer.Builder(app)
            .setAudioAttributes(attrs, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .build()
        exo.addListener(
            object : Player.Listener {
                override fun onIsPlayingChanged(isPlaying: Boolean) {
                    noteBackgroundPlayback(isPlaying)
                    if (_state.value.active) {
                        _state.value = _state.value.copy(playing = isPlaying)
                    }
                }

                override fun onPlaybackStateChanged(playbackState: Int) {
                    if (playbackState == Player.STATE_ENDED && _state.value.active) {
                        advanceAfterSentenceEnd()
                    }
                }

                override fun onPlayerError(error: PlaybackException) {
                    if (_state.value.active) {
                        _state.value = _state.value.copy(
                            playing = false,
                            loading = false,
                            error = error.localizedMessage ?: "Playback failed for this sentence.",
                        )
                    }
                }
            },
        )
        player = exo
        return exo
    }

    fun startChapter(
        context: Context,
        book: ImportedBook,
        spine: Int,
        chapterSentences: List<SpokenSentence>,
        startIndex: Int,
        speed: Float,
        preferredProfile: String? = null,
        onChapterEnd: ((Int) -> Unit)? = null,
    ) {
        val app = context.applicationContext
        ensureInitialized(app)
        // Start foreground MediaSessionService for lock-screen & Bluetooth controls.
        runCatching { app.startService(Intent(app, ReadAloudService::class.java)) }

        val loaded = audioStore!!.loadConfig()
        val clampedSpeed = speed.coerceIn(0.5f, 2.5f)
        activeConfig = if (book.language == BookLanguage.Korean) {
            loaded.copy(playbackSpeedKo = clampedSpeed)
        } else {
            loaded.copy(playbackSpeed = clampedSpeed)
        }
        audioStore!!.saveConfig(activeConfig)
        activeBook = book
        activeSpine = spine
        sentences = chapterSentences
        nativeClips = emptyList()
        nativeSourceLabel = ""
        nativeCurrentAudioPath = null
        nativeTickerJob?.cancel()
        onChapterFinished = onChapterEnd
        pausedByLookup = false
        pausedByGoalSound = false
        pausedByWordAudio = false

        if (chapterSentences.isEmpty()) {
            _state.value = ReadAloudState(
                active = true,
                playing = false,
                bookId = book.id,
                bookTitle = book.title,
                chapterTitle = book.chapterTitle(spine),
                spine = spine,
                speed = clampedSpeed,
                error = "No spoken sentences found in this chapter.",
            )
            return
        }
        val clamped = startIndex.coerceIn(0, chapterSentences.lastIndex)
        playSentenceAt(clamped, autoPlay = true)
    }

    fun startNativeChapter(
        context: Context,
        book: ImportedBook,
        spine: Int,
        nativeAudio: NativeChapterAudio,
        startClipIndex: Int,
        speed: Float,
        singleSlide: Boolean = false,
        onChapterEnd: ((Int) -> Unit)? = null,
    ) {
        val app = context.applicationContext
        ensureInitialized(app)
        runCatching { app.startService(Intent(app, ReadAloudService::class.java)) }

        val loaded = audioStore!!.loadConfig()
        val clampedSpeed = speed.coerceIn(0.5f, 2.5f)
        activeConfig = if (book.language == BookLanguage.Korean) {
            loaded.copy(playbackSpeedKo = clampedSpeed)
        } else {
            loaded.copy(playbackSpeed = clampedSpeed)
        }
        audioStore!!.saveConfig(activeConfig)
        activeBook = book
        activeSpine = spine
        sentences = emptyList()
        nativeClips = nativeAudio.clips
        nativeStopAtMs = if (singleSlide) nativeClips.lastOrNull()?.endMs?.toLong() else null
        nativeSourceLabel = nativeAudio.label
        nativeCurrentAudioPath = null
        loadJob?.cancel()
        prefetchJob?.cancel()
        nativeTickerJob?.cancel()
        onChapterFinished = onChapterEnd
        pausedByLookup = false
        pausedByGoalSound = false
        pausedByWordAudio = false

        if (nativeClips.isEmpty()) {
            _state.value = ReadAloudState(
                active = true,
                playing = false,
                bookId = book.id,
                bookTitle = book.title,
                chapterTitle = book.chapterTitle(spine),
                spine = spine,
                speed = clampedSpeed,
                error = "No synchronized clips found in this chapter.",
            )
            return
        }
        val clamped = startClipIndex.coerceIn(0, nativeClips.lastIndex)
        playNativeClipAt(clamped, autoPlay = true)
    }

    private fun playNativeClipAt(index: Int, autoPlay: Boolean) {
        val book = activeBook ?: return
        val clip = nativeClips.getOrNull(index) ?: return
        val exo = player ?: return

        loadJob?.cancel()
        prefetchJob?.cancel()
        nativeTickerJob?.cancel()

        val speedNow = currentBookSpeed()
        val spine = activeSpine
        val file = File(clip.audioPath)
        if (!file.isFile || file.length() == 0L) {
            _state.value = ReadAloudState(
                active = true,
                playing = false,
                bookId = book.id,
                bookTitle = book.title,
                chapterTitle = book.chapterTitle(spine),
                spine = spine,
                sentenceIndex = index,
                totalSentences = nativeClips.size,
                utf16Start = clip.utf16Start.toInt(),
                utf16End = clip.utf16End.toInt(),
                sentenceText = clip.text,
                speed = speedNow,
                sourceLabel = nativeSourceLabel,
                error = "Audio file is missing for this chapter.",
            )
            return
        }

        _state.value = ReadAloudState(
            active = true,
            playing = autoPlay,
            loading = false,
            bookId = book.id,
            bookTitle = book.title,
            chapterTitle = book.chapterTitle(spine),
            spine = spine,
            sentenceIndex = index,
            totalSentences = nativeClips.size,
            utf16Start = clip.utf16Start.toInt(),
            utf16End = clip.utf16End.toInt(),
            sentenceText = clip.text,
            playId = _state.value.playId + 1,
            speed = speedNow,
            sourceLabel = nativeSourceLabel,
            sleepTimerPreset = sleepTimerPreset,
            sleepTimerBadge = _state.value.sleepTimerBadge,
            error = null,
        )

        val sameFile = nativeCurrentAudioPath == clip.audioPath &&
            exo.playbackState != Player.STATE_IDLE &&
            exo.mediaItemCount > 0
        if (sameFile) {
            exo.seekTo(clip.beginMs.toLong())
            exo.playbackParameters = PlaybackParameters(speedNow)
            exo.playWhenReady = autoPlay
        } else {
            val metadata = MediaMetadata.Builder()
                .setTitle(book.title)
                .setSubtitle(book.chapterTitle(spine))
                .setArtist(nativeSourceLabel)
                .build()
            val item = MediaItem.Builder()
                .setUri(Uri.fromFile(file))
                .setMediaMetadata(metadata)
                .apply {
                    if (clip.audioPath == nativeClips.last().audioPath) {
                        nativeStopAtMs?.let { end ->
                            setClippingConfiguration(MediaItem.ClippingConfiguration.Builder().setEndPositionMs(end).build())
                        }
                    }
                }
                .build()
            exo.stop()
            exo.setMediaItem(item, clip.beginMs.toLong())
            exo.playbackParameters = PlaybackParameters(speedNow)
            exo.prepare()
            exo.playWhenReady = autoPlay
            nativeCurrentAudioPath = clip.audioPath
        }
        startNativeTicker()
    }

    private fun startNativeTicker() {
        nativeTickerJob?.cancel()
        nativeTickerJob = scope.launch {
            while (nativeClips.isNotEmpty() && _state.value.active) {
                val exo = player ?: break
                val path = nativeCurrentAudioPath
                if (path != null && exo.isPlaying) {
                    val posMs = exo.currentPosition
                    val curIdx = _state.value.sentenceIndex.coerceIn(0, nativeClips.lastIndex)
                    val curClip = nativeClips[curIdx]
                    val curEnd = curClip.endMs?.toLong()

                    // If this clip has an explicit end and the next clip is in a different audio file, switch now.
                    val nextClip = nativeClips.getOrNull(curIdx + 1)
                    if (curEnd != null && posMs >= curEnd && nextClip != null && nextClip.audioPath != path) {
                        activeBook?.let { b ->
                            reportCompletedSentence(b, curClip.text, (curEnd - curClip.beginMs.toLong()).coerceAtLeast(0L), _state.value.speed)
                        }
                        playNativeClipAt(curIdx + 1, autoPlay = true)
                        return@launch
                    }

                    // If we've passed the explicit end of the final clip in the chapter, finish cleanly
                    // (avoids playing a long podcast outro after the last transcript line).
                    if (curEnd != null && nextClip == null && posMs >= curEnd + 350L) {
                        activeBook?.let { b ->
                            reportCompletedSentence(b, curClip.text, (curEnd - curClip.beginMs.toLong()).coerceAtLeast(0L), _state.value.speed)
                        }
                        finishChapter()
                        return@launch
                    }

                    // Find the active clip in this audio file for the current playback position.
                    var matchedIdx = curIdx
                    for (i in nativeClips.indices) {
                        val c = nativeClips[i]
                        if (c.audioPath != path) continue
                        val start = c.beginMs.toLong()
                        val end = c.endMs?.toLong()
                        if (posMs + 50L >= start && (end == null || posMs < end)) {
                            matchedIdx = i
                        }
                    }
                    if (matchedIdx != curIdx) {
                        // Advancing forward sequentially means the previous clip played to its end.
                        if (matchedIdx == curIdx + 1) {
                            val clipEnd = curEnd ?: nativeClips[matchedIdx].beginMs.toLong()
                            activeBook?.let { b ->
                                reportCompletedSentence(b, curClip.text, (clipEnd - curClip.beginMs.toLong()).coerceAtLeast(0L), _state.value.speed)
                            }
                        }
                        val matched = nativeClips[matchedIdx]
                        _state.value = _state.value.copy(
                            sentenceIndex = matchedIdx,
                            utf16Start = matched.utf16Start.toInt(),
                            utf16End = matched.utf16End.toInt(),
                            sentenceText = matched.text,
                        )
                    }
                }
                delay(60L)
            }
        }
    }

    /**
     * How far through the current sentence (0 to 1) the voice is, leaving out the silence around
     * it. Null while there is nothing to hear yet. Call on the main thread.
     */
    suspend fun voiceFraction(): Float? {
        val cur = _state.value
        val exo = player ?: return null
        if (!cur.active || cur.loading) return null
        val clip = nativeClips.getOrNull(cur.sentenceIndex)
        val file = if (clip != null) File(clip.audioPath) else sentenceFile ?: return null
        val begin = clip?.beginMs?.toLong() ?: 0L
        val end = clip?.endMs?.toLong()
            ?: nativeClips.getOrNull(cur.sentenceIndex + 1)
                ?.takeIf { it.audioPath == clip?.audioPath }?.beginMs?.toLong()
            ?: exo.duration.takeIf { it > 0L && it != C.TIME_UNSET }
            ?: return null
        val key = file.path to begin
        val known = voiced?.takeIf { it.first == key }
            ?: (key to withContext(Dispatchers.IO) { voicedRangeMs(file, begin, end) }).also { voiced = it }
        // Another sentence may have started while this one was measured.
        if (_state.value.playId != cur.playId || _state.value.sentenceIndex != cur.sentenceIndex) return null
        val voice = known.second ?: begin..end
        return ((exo.currentPosition - voice.first).toFloat() / (voice.last - voice.first).coerceAtLeast(1L)).coerceIn(0f, 1f)
    }

    private fun finishChapter() {
        val current = _state.value
        if (sleepTimerPreset == SleepTimerPreset.EndOfChapter) {
            setSleepTimer(SleepTimerPreset.Off)
            player?.pause()
            _state.value = _state.value.copy(playing = false)
            return
        }
        val finishedSpine = current.spine
        val callback = onChapterFinished
        if (callback != null) {
            callback(finishedSpine)
        } else {
            player?.pause()
            _state.value = current.copy(playing = false)
        }
    }

    fun setSleepTimer(preset: SleepTimerPreset) {
        sleepTimerJob?.cancel()
        sleepTimerJob = null
        player?.volume = 1.0f
        val normalized = when (preset) {
            SleepTimerPreset.Off -> SleepTimerPreset.Off
            SleepTimerPreset.EndOfChapter -> SleepTimerPreset.EndOfChapter
            is SleepTimerPreset.Minutes -> SleepTimerPreset.Minutes(preset.minutes.coerceIn(1, 180))
        }
        sleepTimerPreset = normalized
        when (normalized) {
            SleepTimerPreset.Off -> {
                sleepTimerExpiresAtMs = null
                _state.value = _state.value.copy(sleepTimerPreset = normalized, sleepTimerBadge = null)
            }
            SleepTimerPreset.EndOfChapter -> {
                sleepTimerExpiresAtMs = null
                _state.value = _state.value.copy(sleepTimerPreset = normalized, sleepTimerBadge = "End of ch.")
            }
            is SleepTimerPreset.Minutes -> {
                val expiresAt = System.currentTimeMillis() + normalized.minutes.toLong() * 60_000L
                sleepTimerExpiresAtMs = expiresAt
                val badge = "${normalized.minutes}:00"
                _state.value = _state.value.copy(sleepTimerPreset = normalized, sleepTimerBadge = badge)
                sleepTimerJob = scope.launch {
                    while (true) {
                        val remMs = (expiresAt - System.currentTimeMillis()).coerceAtLeast(0L)
                        if (remMs <= 0L) {
                            player?.volume = 0f
                            player?.pause()
                            player?.volume = 1f
                            sleepTimerPreset = SleepTimerPreset.Off
                            sleepTimerExpiresAtMs = null
                            _state.value = _state.value.copy(
                                playing = false,
                                sleepTimerPreset = SleepTimerPreset.Off,
                                sleepTimerBadge = null,
                            )
                            break
                        }
                        if (remMs < 10_000L) {
                            player?.volume = (remMs.toFloat() / 10_000f).coerceIn(0f, 1f)
                        } else {
                            player?.volume = 1f
                        }
                        val remSecs = ((remMs + 999L) / 1000L).toInt()
                        val formatted = "${remSecs / 60}:${(remSecs % 60).toString().padStart(2, '0')}"
                        if (_state.value.sleepTimerBadge != formatted) {
                            _state.value = _state.value.copy(sleepTimerBadge = formatted)
                        }
                        delay(250L)
                    }
                }
            }
        }
    }

    fun playSentenceAt(index: Int, autoPlay: Boolean = true) {
        val book = activeBook ?: return
        val sentence = sentences.getOrNull(index) ?: return
        val exo = player ?: return
        val store = audioStore ?: return

        loadJob?.cancel()
        prefetchJob?.cancel()

        val speedNow = currentBookSpeed()
        val spine = activeSpine
        _state.value = ReadAloudState(
            active = true,
            playing = autoPlay,
            loading = true,
            bookId = book.id,
            bookTitle = book.title,
            chapterTitle = book.chapterTitle(spine),
            spine = spine,
            sentenceIndex = index,
            totalSentences = sentences.size,
            utf16Start = sentence.utf16Start.toInt(),
            utf16End = sentence.utf16End.toInt(),
            sentenceText = sentence.text,
            playId = _state.value.playId + 1,
            speed = speedNow,
            sourceLabel = _state.value.sourceLabel.ifBlank { "Preparing…" },
            sleepTimerPreset = sleepTimerPreset,
            sleepTimerBadge = _state.value.sleepTimerBadge,
            error = null,
        )

        loadJob = scope.launch {
            try {
                val resolved = withContext(Dispatchers.IO) {
                    resolveAudioFile(store, book, sentence)
                }
                if (resolved == null) {
                    _state.value = _state.value.copy(
                        playing = false,
                        loading = false,
                        sourceLabel = "Unavailable",
                        error = "No offline audio, Azure Speech key, or Android TTS voice is available for ${book.language.label}.",
                    )
                    return@launch
                }
                val (file, sourceLabel) = resolved
                sentenceFile = file
                val metadata = MediaMetadata.Builder()
                    .setTitle(book.title)
                    .setSubtitle(book.chapterTitle(spine))
                    .setArtist(sourceLabel)
                    .build()
                val item = MediaItem.Builder()
                    .setUri(Uri.fromFile(file))
                    .setMediaMetadata(metadata)
                    .build()
                exo.stop()
                exo.setMediaItem(item)
                exo.playbackParameters = PlaybackParameters(currentBookSpeed())
                exo.prepare()
                exo.playWhenReady = autoPlay
                _state.value = _state.value.copy(
                    loading = false,
                    playing = autoPlay,
                    sourceLabel = sourceLabel,
                    error = null,
                )
                // Prefetch next 2 sentences if using Azure TTS so transitions are instant.
                if (activeConfig.useAzure && sentence.clipPath == null) {
                    prefetchNextSentences(store, book, index + 1)
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (err: Exception) {
                _state.value = _state.value.copy(
                    playing = false,
                    loading = false,
                    error = err.localizedMessage ?: "Could not prepare audio for this sentence.",
                )
            }
        }
    }

    private suspend fun resolveAudioFile(
        store: BookAudioStore,
        book: ImportedBook,
        sentence: SpokenSentence,
    ): Pair<File, String>? {
        // 1. Offline clip from .hbook or previously cached voice profile.
        sentence.clipPath?.let { path ->
            val f = File(path)
            if (f.isFile && f.length() > 0L) {
                val label = if (path.endsWith(".opus")) "Offline · Local voice" else "Offline audio"
                return f to label
            }
        }
        // 2. Azure Neural TTS when selected & configured (check cache first, then synthesize & cache).
        val cfg = activeConfig
        if (cfg.useAzure) {
            val voice = cfg.voiceFor(book.language)
            val rate = cfg.rateFor(book.language)
            val clipFile = store.azureClipFile(book.id, voice, rate, sentence.text)
            if (!clipFile.isFile || clipFile.length() == 0L) {
                store.synthesizeAzureSentence(cfg.azureRegion, cfg.azureKey, voice, rate, sentence.text, clipFile)
                store.recordAzureVoiceProfile(book.id, voice, rate, setPreferred = false)
            }
            val shortVoice = voice.substringAfterLast('-').removeSuffix("Neural")
            return clipFile to "Azure · $shortVoice"
        }
        // 3. Built-in Android System TTS (synthesized to temp WAV so Media3/lockscreen/speed all work!).
        val app = appContext ?: return null
        val tts = acquireSystemTts(app, cfg.systemTtsEngine)
        tts.cleanupOldTemps()
        val wav = tts.synthesizeToTempWav(
            sentence.text,
            book.language,
            cfg.systemTtsLocaleEs,
        ) ?: return null
        return wav to tts.sourceLabel
    }

    /**
     * Synthesize [text] into [dest] using the warm Android [SystemTtsSynthesizer]
     * configured with [requestedEngine] and [spanishLocaleTag].
     */
    suspend fun synthesizeDeviceTtsToFile(
        context: Context,
        text: String,
        language: BookLanguage,
        requestedEngine: String,
        spanishLocaleTag: String,
        dest: File,
    ): Boolean {
        val clean = text.trim()
        if (clean.isEmpty()) return false
        val app = context.applicationContext
        val tts = acquireSystemTts(app, requestedEngine)
        tts.cleanupOldTemps()
        val wav = tts.synthesizeToTempWav(clean, language, spanishLocaleTag) ?: return false
        return try {
            dest.parentFile?.mkdirs()
            val tmp = File(dest.parentFile, "${dest.name}.tmp")
            wav.copyTo(tmp, overwrite = true)
            if (!tmp.renameTo(dest)) {
                tmp.copyTo(dest, overwrite = true)
                tmp.delete()
            }
            dest.isFile && dest.length() > 44L
        } catch (_: Exception) {
            false
        } finally {
            wav.delete()
        }
    }

    private suspend fun acquireSystemTts(
        app: Context,
        requestedEngine: String,
    ): SystemTtsSynthesizer = withContext(Dispatchers.Main) {
        val cleanRequested = requestedEngine.trim()
        val sysDefault = if (cleanRequested.isEmpty()) readSystemDefaultTtsPackage(app) else ""
        val current = systemTts
        if (current != null &&
            current.isUsable &&
            current.requestedEngine == cleanRequested &&
            (cleanRequested.isNotEmpty() || current.systemDefaultAtInit == sysDefault)
        ) {
            return@withContext current
        }
        current?.release()
        SystemTtsSynthesizer(app, cleanRequested, sysDefault).also { systemTts = it }
    }

    private fun prefetchNextSentences(store: BookAudioStore, book: ImportedBook, startIdx: Int) {
        val cfg = activeConfig
        if (!cfg.useAzure) return
        val voice = cfg.voiceFor(book.language)
        val rate = cfg.rateFor(book.language)
        val targets = (startIdx until (startIdx + 2).coerceAtMost(sentences.size)).map { sentences[it] }
        prefetchJob = scope.launch(Dispatchers.IO) {
            for (s in targets) {
                val clipPath = s.clipPath
                if (clipPath != null && File(clipPath).isFile) continue
                val dest = store.azureClipFile(book.id, voice, rate, s.text)
                if (dest.isFile && dest.length() > 0L) continue
                runCatching {
                    store.synthesizeAzureSentence(cfg.azureRegion, cfg.azureKey, voice, rate, s.text, dest)
                    store.recordAzureVoiceProfile(book.id, voice, rate, setPreferred = false)
                }
            }
        }
    }

    private fun advanceAfterSentenceEnd() {
        val current = _state.value
        if (!current.active) return
        val book = activeBook
        val exoDurationMs = player?.duration?.takeIf { it > 0L && it != C.TIME_UNSET } ?: 0L
        if (nativeClips.isNotEmpty()) {
            val curClip = nativeClips.getOrNull(current.sentenceIndex)
            if (book != null && curClip != null) {
                val clipEnd = curClip.endMs?.toLong() ?: exoDurationMs
                val dur = (clipEnd - curClip.beginMs.toLong()).coerceAtLeast(0L)
                reportCompletedSentence(book, curClip.text, dur, current.speed)
            }
            val nextOtherFile = ((current.sentenceIndex + 1) until nativeClips.size)
                .firstOrNull { nativeClips[it].audioPath != nativeCurrentAudioPath }
            if (nextOtherFile != null) {
                playNativeClipAt(nextOtherFile, autoPlay = true)
            } else {
                finishChapter()
            }
            return
        }
        val finishedSentence = sentences.getOrNull(current.sentenceIndex)
        if (book != null && finishedSentence != null && exoDurationMs > 0L) {
            reportCompletedSentence(book, finishedSentence.text, exoDurationMs, current.speed)
        }
        val next = current.sentenceIndex + 1
        if (next < sentences.size) {
            playSentenceAt(next, autoPlay = true)
        } else {
            finishChapter()
        }
    }

    fun togglePlayPause() {
        val exo = player ?: return
        val cur = _state.value
        if (!cur.active) return
        pausedByLookup = false
        pausedByWordAudio = false
        if (cur.error != null) {
            if (nativeClips.isNotEmpty()) playNativeClipAt(cur.sentenceIndex, autoPlay = true)
            else playSentenceAt(cur.sentenceIndex, autoPlay = true)
            return
        }
        if (exo.isPlaying) {
            exo.pause()
        } else {
            if (exo.playbackState == Player.STATE_IDLE || exo.playbackState == Player.STATE_ENDED) {
                if (nativeClips.isNotEmpty()) playNativeClipAt(cur.sentenceIndex, autoPlay = true)
                else playSentenceAt(cur.sentenceIndex, autoPlay = true)
            } else {
                exo.play()
            }
        }
    }

    fun pauseForLookup() {
        val exo = player ?: return
        if (_state.value.active && exo.isPlaying && activeConfig.pauseOnLookup) {
            pausedByLookup = true
            exo.pause()
        }
    }

    fun resumeAfterLookup() {
        val exo = player ?: return
        if (pausedByLookup && _state.value.active) {
            pausedByLookup = false
            if (!pausedByGoalSound && !pausedByWordAudio) exo.play()
        }
    }

    private val bgListenLock = Any()
    private var appInFront = true
    private var bgListenStartElapsedMs: Long? = null
    private var bgListenedAccumMs: Long = 0L

    private fun noteBackgroundPlayback(isPlaying: Boolean) {
        val now = android.os.SystemClock.elapsedRealtime()
        synchronized(bgListenLock) {
            if (appInFront) {
                bgListenStartElapsedMs = null
                return
            }
            if (isPlaying) {
                if (bgListenStartElapsedMs == null) bgListenStartElapsedMs = now
            } else {
                bgListenStartElapsedMs?.let { start ->
                    bgListenedAccumMs += (now - start).coerceAtLeast(0L)
                }
                bgListenStartElapsedMs = null
            }
        }
    }

    fun setAppInFront(inFront: Boolean) {
        val now = android.os.SystemClock.elapsedRealtime()
        val currentlyPlaying = player?.isPlaying == true
        synchronized(bgListenLock) {
            if (inFront) {
                bgListenStartElapsedMs?.let { start ->
                    bgListenedAccumMs += (now - start).coerceAtLeast(0L)
                }
                bgListenStartElapsedMs = null
            } else if (appInFront && currentlyPlaying) {
                bgListenStartElapsedMs = now
            }
            appInFront = inFront
        }
    }

    fun drainBackgroundListenedMs(): Long {
        val now = android.os.SystemClock.elapsedRealtime()
        val currentlyPlaying = player?.isPlaying == true
        synchronized(bgListenLock) {
            bgListenStartElapsedMs?.let { start ->
                bgListenedAccumMs += (now - start).coerceAtLeast(0L)
                bgListenStartElapsedMs = if (!appInFront && currentlyPlaying) now else null
            }
            val total = bgListenedAccumMs
            bgListenedAccumMs = 0L
            return total
        }
    }

    fun pauseForGoalSound() {
        val exo = player ?: return
        if (_state.value.active && exo.isPlaying) {
            pausedByGoalSound = true
            exo.pause()
        }
    }

    fun resumeAfterGoalSound() {
        val exo = player ?: return
        if (pausedByGoalSound && _state.value.active) {
            pausedByGoalSound = false
            if (!pausedByLookup && !pausedByWordAudio) exo.play()
        }
    }

    fun pauseForWordAudio() {
        val exo = player ?: return
        if (_state.value.active && exo.isPlaying) {
            pausedByWordAudio = true
            exo.pause()
        }
    }

    fun resumeAfterWordAudio() {
        val exo = player ?: return
        if (pausedByWordAudio && _state.value.active) {
            pausedByWordAudio = false
            if (!pausedByLookup && !pausedByGoalSound) exo.play()
        }
    }

    /** Jump active playback within the current chapter to the sentence/clip at [utf16Offset]. */
    fun jumpToOffset(utf16Offset: Int): Boolean {
        val cur = _state.value
        if (!cur.active) return false
        if (nativeClips.isNotEmpty()) {
            val idx = nativeClips.indexOfFirst { utf16Offset < it.utf16End.toInt() }.let {
                if (it >= 0) it else nativeClips.lastIndex
            }
            playNativeClipAt(idx, autoPlay = true)
            return true
        }
        if (sentences.isNotEmpty()) {
            val idx = sentences.indexOfFirst { utf16Offset < it.utf16End.toInt() }.let {
                if (it >= 0) it else sentences.lastIndex
            }
            playSentenceAt(idx, autoPlay = true)
            return true
        }
        return false
    }

    /** A popup transport tap explicitly plays, even if opening the lookup paused us. */
    fun playFromLookup(index: Int) {
        val cur = _state.value
        if (!cur.active || index !in 0 until cur.totalSentences) return
        pausedByLookup = false
        if (nativeClips.isNotEmpty()) playNativeClipAt(index, autoPlay = true)
        else playSentenceAt(index, autoPlay = true)
    }

    fun nextSentence() {
        val cur = _state.value
        if (!cur.active) return
        val next = cur.sentenceIndex + 1
        if (nativeClips.isNotEmpty()) {
            if (next < nativeClips.size) {
                playNativeClipAt(next, autoPlay = cur.playing || cur.loading)
            }
            return
        }
        if (next < sentences.size) {
            playSentenceAt(next, autoPlay = cur.playing || cur.loading)
        }
    }

    /** The current sentence again from its start, playing or paused as it was. */
    fun restartSentence() {
        val cur = _state.value
        if (!cur.active) return
        if (nativeClips.isNotEmpty()) {
            playNativeClipAt(cur.sentenceIndex.coerceIn(0, nativeClips.lastIndex), autoPlay = cur.playing || cur.loading)
            return
        }
        if (sentences.isNotEmpty()) playSentenceAt(cur.sentenceIndex.coerceIn(0, sentences.lastIndex), autoPlay = cur.playing || cur.loading)
    }

    fun previousSentence() {
        val cur = _state.value
        if (!cur.active) return
        val prev = (cur.sentenceIndex - 1).coerceAtLeast(0)
        if (nativeClips.isNotEmpty()) {
            playNativeClipAt(prev, autoPlay = cur.playing || cur.loading)
            return
        }
        playSentenceAt(prev, autoPlay = cur.playing || cur.loading)
    }

    fun updateConfig(config: ReadAloudConfig) {
        val previousEngine = activeConfig.systemTtsEngine.trim()
        activeConfig = config
        if (config.systemTtsEngine.trim() != previousEngine) {
            systemTts?.release()
            systemTts = null
        }
        if (_state.value.active) {
            val nextSpeed = currentBookSpeed()
            player?.playbackParameters = PlaybackParameters(nextSpeed)
            if (_state.value.speed != nextSpeed) {
                _state.value = _state.value.copy(speed = nextSpeed)
            }
            if (!config.pauseOnLookup && pausedByLookup) {
                pausedByLookup = false
            }
        }
    }

    fun setSpeed(speed: Float) {
        val clamped = speed.coerceIn(0.5f, 2.5f)
        val lang = activeBook?.language ?: BookLanguage.Simplified
        activeConfig = activeConfig.withSpeedFor(lang, clamped)
        audioStore?.saveConfig(activeConfig)
        player?.playbackParameters = PlaybackParameters(clamped)
        if (_state.value.active) {
            _state.value = _state.value.copy(speed = clamped)
        }
    }

    fun stop() {
        loadJob?.cancel()
        prefetchJob?.cancel()
        nativeTickerJob?.cancel()
        sleepTimerJob?.cancel()
        sleepTimerJob = null
        sleepTimerPreset = SleepTimerPreset.Off
        sleepTimerExpiresAtMs = null
        nativeClips = emptyList()
        nativeSourceLabel = ""
        nativeCurrentAudioPath = null
        pausedByLookup = false
        pausedByGoalSound = false
        pausedByWordAudio = false
        onChapterFinished = null
        player?.volume = 1.0f
        player?.stop()
        player?.clearMediaItems()
        _state.value = ReadAloudState()
    }

    internal fun createForwardingPlayer(base: ExoPlayer): Player = object : ForwardingPlayer(base) {
        override fun getAvailableCommands(): Player.Commands =
            super.getAvailableCommands().buildUpon()
                .addAll(
                    COMMAND_PLAY_PAUSE,
                    COMMAND_SEEK_TO_NEXT,
                    COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                    COMMAND_SEEK_TO_PREVIOUS,
                    COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                    COMMAND_STOP,
                )
                .build()

        override fun isCommandAvailable(command: Int): Boolean = when (command) {
            COMMAND_SEEK_TO_NEXT,
            COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
            COMMAND_SEEK_TO_PREVIOUS,
            COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
            -> _state.value.active
            else -> super.isCommandAvailable(command)
        }

        override fun seekToNext() {
            nextSentence()
        }

        override fun seekToNextMediaItem() {
            nextSentence()
        }

        override fun seekToPrevious() {
            previousSentence()
        }

        override fun seekToPreviousMediaItem() {
            previousSentence()
        }

        override fun stop() {
            ReadAloudEngine.stop()
        }
    }
}

@OptIn(UnstableApi::class)
internal class ReadAloudService : MediaSessionService() {
    private var mediaSession: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val exo = ReadAloudEngine.ensureInitialized(applicationContext)
        val forwarding = ReadAloudEngine.createForwardingPlayer(exo)
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        val session = MediaSession.Builder(this, forwarding).apply { open?.let(::setSessionActivity) }.build()
        mediaSession = session
        // Media3 registers sessions itself only for controllers and media buttons. The engine starts this
        // service directly, and without the foreground service Android freezes the app after some seconds
        // in the background.
        addSession(session)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = mediaSession

    override fun onTaskRemoved(rootIntent: Intent?) {
        if (!ReadAloudEngine.state.value.playing) {
            stopSelf()
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        mediaSession?.release()
        mediaSession = null
        super.onDestroy()
    }
}
