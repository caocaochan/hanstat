package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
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
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import java.io.File
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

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
    val error: String? = null,
) {
    val range: IntRange get() = utf16Start until utf16End
}

internal class SystemTtsSynthesizer(context: Context) {
    private val appContext = context.applicationContext
    private val ready = CompletableDeferred<Boolean>()
    private val pending = ConcurrentHashMap<String, CompletableDeferred<Boolean>>()
    private val cacheDir = File(appContext.cacheDir, "sys_tts").apply { mkdirs() }
    private var tts: TextToSpeech? = null

    init {
        Handler(Looper.getMainLooper()).post {
            try {
                lateinit var instance: TextToSpeech
                instance = TextToSpeech(appContext) { status ->
                    if (status == TextToSpeech.SUCCESS) {
                        instance.setOnUtteranceProgressListener(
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
                        tts = instance
                        ready.complete(true)
                    } else {
                        ready.complete(false)
                    }
                }
            } catch (_: Exception) {
                ready.complete(false)
            }
        }
    }

    suspend fun synthesizeToTempWav(text: String, language: BookLanguage): File? {
        val ok = withTimeoutOrNull(4_000L) { ready.await() } ?: false
        val engine = tts ?: return null
        if (!ok) return null
        val locale = when (language) {
            BookLanguage.Simplified -> Locale.SIMPLIFIED_CHINESE
            BookLanguage.Traditional -> Locale.TRADITIONAL_CHINESE
            BookLanguage.Korean -> Locale.KOREAN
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
                }
            }
            engine.synthesizeToFile(text, Bundle(), outFile, utteranceId) == TextToSpeech.SUCCESS
        }
        if (!queued) {
            pending.remove(utteranceId)
            outFile.delete()
            return null
        }
        val succeeded = withTimeoutOrNull(15_000L) { done.await() } == true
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
    private var activeConfig: ReadAloudConfig = ReadAloudConfig()
    private var preferredProfileId: String? = null
    private var loadJob: Job? = null
    private var prefetchJob: Job? = null
    private var onChapterFinished: ((Int) -> Unit)? = null
    private var pausedByLookup = false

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

        activeConfig = audioStore!!.loadConfig().copy(playbackSpeed = speed.coerceIn(0.5f, 2.5f))
        audioStore!!.saveConfig(activeConfig)
        activeBook = book
        activeSpine = spine
        sentences = chapterSentences
        preferredProfileId = preferredProfile
        onChapterFinished = onChapterEnd
        pausedByLookup = false

        if (chapterSentences.isEmpty()) {
            _state.value = ReadAloudState(
                active = true,
                playing = false,
                bookId = book.id,
                bookTitle = book.title,
                chapterTitle = book.chapterTitle(spine),
                spine = spine,
                speed = activeConfig.playbackSpeed,
                error = "No spoken sentences found in this chapter.",
            )
            return
        }
        val clamped = startIndex.coerceIn(0, chapterSentences.lastIndex)
        playSentenceAt(clamped, autoPlay = true)
    }

    fun playSentenceAt(index: Int, autoPlay: Boolean = true) {
        val book = activeBook ?: return
        val sentence = sentences.getOrNull(index) ?: return
        val exo = player ?: return
        val store = audioStore ?: return

        loadJob?.cancel()
        prefetchJob?.cancel()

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
            speed = activeConfig.playbackSpeed,
            sourceLabel = _state.value.sourceLabel.ifBlank { "Preparing…" },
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
                exo.playbackParameters = PlaybackParameters(activeConfig.playbackSpeed)
                exo.prepare()
                exo.playWhenReady = autoPlay
                _state.value = _state.value.copy(
                    loading = false,
                    playing = autoPlay,
                    sourceLabel = sourceLabel,
                    error = null,
                )
                // Prefetch next 2 sentences if using Azure TTS so transitions are instant.
                if (activeConfig.hasAzure && sentence.clipPath == null) {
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
        // 2. Azure Neural TTS (check cache first, then synthesize & cache in desktop-compatible .hbook layout).
        val cfg = activeConfig
        if (cfg.hasAzure) {
            val voice = cfg.voiceFor(book.language)
            val clipFile = store.azureClipFile(book.id, voice, cfg.azureRate, sentence.text)
            if (!clipFile.isFile || clipFile.length() == 0L) {
                store.synthesizeAzureSentence(cfg.azureRegion, cfg.azureKey, voice, cfg.azureRate, sentence.text, clipFile)
                store.recordAzureVoiceProfile(book.id, voice, cfg.azureRate, setPreferred = false)
            }
            val shortVoice = voice.substringAfterLast('-').removeSuffix("Neural")
            return clipFile to "Azure · $shortVoice"
        }
        // 3. Built-in Android System TTS fallback (synthesized to temp WAV so Media3/lockscreen/speed all work!).
        val app = appContext ?: return null
        val tts = systemTts ?: SystemTtsSynthesizer(app).also { systemTts = it }
        tts.cleanupOldTemps()
        val wav = tts.synthesizeToTempWav(sentence.text, book.language) ?: return null
        return wav to "Device TTS"
    }

    private fun prefetchNextSentences(store: BookAudioStore, book: ImportedBook, startIdx: Int) {
        val cfg = activeConfig
        if (!cfg.hasAzure) return
        val voice = cfg.voiceFor(book.language)
        val targets = (startIdx until (startIdx + 2).coerceAtMost(sentences.size)).map { sentences[it] }
        prefetchJob = scope.launch(Dispatchers.IO) {
            for (s in targets) {
                if (s.clipPath != null && File(s.clipPath).isFile) continue
                val dest = store.azureClipFile(book.id, voice, cfg.azureRate, s.text)
                if (dest.isFile && dest.length() > 0L) continue
                runCatching {
                    store.synthesizeAzureSentence(cfg.azureRegion, cfg.azureKey, voice, cfg.azureRate, s.text, dest)
                    store.recordAzureVoiceProfile(book.id, voice, cfg.azureRate, setPreferred = false)
                }
            }
        }
    }

    private fun advanceAfterSentenceEnd() {
        val current = _state.value
        if (!current.active) return
        val next = current.sentenceIndex + 1
        if (next < sentences.size) {
            playSentenceAt(next, autoPlay = true)
        } else {
            val finishedSpine = current.spine
            val callback = onChapterFinished
            if (callback != null) {
                callback(finishedSpine)
            } else {
                _state.value = current.copy(playing = false)
            }
        }
    }

    fun togglePlayPause() {
        val exo = player ?: return
        val cur = _state.value
        if (!cur.active) return
        pausedByLookup = false
        if (cur.error != null) {
            playSentenceAt(cur.sentenceIndex, autoPlay = true)
            return
        }
        if (exo.isPlaying) {
            exo.pause()
        } else {
            if (exo.playbackState == Player.STATE_IDLE || exo.playbackState == Player.STATE_ENDED) {
                playSentenceAt(cur.sentenceIndex, autoPlay = true)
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
            exo.play()
        }
    }

    fun nextSentence() {
        val cur = _state.value
        if (!cur.active) return
        val next = cur.sentenceIndex + 1
        if (next < sentences.size) {
            playSentenceAt(next, autoPlay = cur.playing || cur.loading)
        }
    }

    fun previousSentence() {
        val cur = _state.value
        if (!cur.active) return
        val prev = (cur.sentenceIndex - 1).coerceAtLeast(0)
        playSentenceAt(prev, autoPlay = cur.playing || cur.loading)
    }

    fun setSpeed(speed: Float) {
        val clamped = speed.coerceIn(0.5f, 2.5f)
        activeConfig = activeConfig.copy(playbackSpeed = clamped)
        audioStore?.saveConfig(activeConfig)
        player?.playbackParameters = PlaybackParameters(clamped)
        if (_state.value.active) {
            _state.value = _state.value.copy(speed = clamped)
        }
    }

    fun stop() {
        loadJob?.cancel()
        prefetchJob?.cancel()
        pausedByLookup = false
        onChapterFinished = null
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
        mediaSession = MediaSession.Builder(this, forwarding).build()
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
