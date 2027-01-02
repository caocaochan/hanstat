package io.github.caocaochan.hanstat

import android.app.ActivityManager
import android.content.Context
import io.github.caocaochan.hanstat.readerbridge.KiwiToken
import io.github.caocaochan.hanstat.readerbridge.KoreanMorphology
import io.github.caocaochan.hanstat.readerbridge.ReaderException
import io.github.caocaochan.hanstat.readerbridge.installKiwiModel
import io.github.caocaochan.hanstat.readerbridge.kiwiModelComplete
import io.github.caocaochan.hanstat.readerbridge.kiwiModelSpec
import io.github.caocaochan.hanstat.readerbridge.kiwiSettings
import io.github.caocaochan.hanstat.readerbridge.koreanMorphologyReady
import io.github.caocaochan.hanstat.readerbridge.setKoreanMorphology
import kr.pe.bab2min.Kiwi
import kr.pe.bab2min.KiwiBuilder
import java.io.File
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Minimum reported Android `ActivityManager.MemoryInfo.totalMem` for Kiwi CoNg on E-Ink builds.
 *
 * A single Kiwi CoNg instance holds ~530–640 MB of anonymous C++ heap (peaking ~600 MB during
 * build), which triggers `lmkd` kills on 2–3 GB e-readers. Android subtracts kernel/modem/GPU
 * carve-outs from `totalMem` (4 GB devices report ~3.5–3.8 GiB; 3 GB devices report <= 3.0 GiB),
 * so 3,300 MiB cleanly separates 4 GB+ devices from 2–3 GB hardware.
 */
internal const val EREADER_KIWI_MIN_RAM_BYTES: Long = 3_300L * 1024L * 1024L

private val KIWI_IDLE_UNLOAD_MS: Long =
    if (BuildConfig.EREADER_BUILD) 2L * 60_000L else 5L * 60_000L

internal fun deviceTotalRamBytes(context: Context): Long {
    val am = context.getSystemService(ActivityManager::class.java) ?: return 0L
    val info = ActivityManager.MemoryInfo()
    am.getMemoryInfo(info)
    return info.totalMem.coerceAtLeast(0L)
}

internal fun ereaderAllowsKiwi(totalRamBytes: Long): Boolean =
    totalRamBytes >= EREADER_KIWI_MIN_RAM_BYTES

internal fun formatRamGb(bytes: Long): String {
    if (bytes <= 0L) return "unknown RAM"
    val gb = bytes.toDouble() / (1024.0 * 1024.0 * 1024.0)
    return String.format(Locale.US, "%.1f GB", gb)
}

/**
 * The desktop's Kiwi CoNg model (`kiwi_model_v0.26.0_base.tgz`, 98 MB, pinned
 * by SHA-256), unpacked into app-private storage, and Kiwi's Java binding
 * (bundled in the APK for arm64-v8a and x86_64) lent to Rust for Korean
 * analysis. On E-Ink builds, Kiwi is opt-in on devices with >= 4 GB RAM.
 */
internal class KiwiModelStore(private val context: Context) {
    private val spec by lazy { kiwiModelSpec() }
    private val models = File(context.filesDir, "models")
    private val lock = Any()
    private var activeMorphology: KiwiMorphology? = null
    val totalRamBytes: Long by lazy { deviceTotalRamBytes(context) }
    val version = "0.26.0"
    val dir = File(models, "kiwi-cong-$version")
    val sizeBytes: Long get() = spec.size.toLong()
    val unpackedBytes: Long get() = spec.unpackedSize.toLong()

    fun isDownloaded(): Boolean = kiwiModelComplete(dir.path)

    /** The models of earlier Kiwis, which this one cannot use. */
    private fun older(): List<File> =
        models.listFiles { file -> file.name.startsWith("kiwi-cong-") && file != dir }.orEmpty().toList()

    /** Whether Kiwi was installed and needs its new model. */
    fun isOutdated(): Boolean = older().isNotEmpty() && !isDownloaded()

    fun isLoaded(): Boolean = koreanMorphologyReady()

    /** Whether a native C++ `Kiwi` instance is currently resident in memory. */
    fun hasActiveNativeInstance(): Boolean = synchronized(lock) { activeMorphology?.hasActiveInstance() == true }

    /** Whether this device's ABI has Kiwi's native library (`arm64-v8a` or `x86_64`). */
    fun isAbiSupported(): Boolean = runCatching { Kiwi.getVersion() }.isSuccess

    /** Whether this device has enough RAM to run Kiwi safely on E-Ink builds. */
    fun hasEnoughRam(): Boolean = !BuildConfig.EREADER_BUILD || ereaderAllowsKiwi(totalRamBytes)

    /** Whether Kiwi can be downloaded and run on this device. */
    fun isSupported(): Boolean = isAbiSupported() && hasEnoughRam()

    /** Human-readable reason when [isSupported] is `false`, or `null` when supported. */
    fun unsupportedReason(): String? = when {
        !isAbiSupported() -> "Kiwi is not available for this device's processor."
        !hasEnoughRam() ->
            "Kiwi needs at least 4 GB of RAM on E-Ink devices (this device reports ${formatRamGb(totalRamBytes)}). " +
                "Sync Korean books from desktop 夜读 over LAN or Dropbox instead."
        else -> null
    }

    /**
     * Register Kiwi with Rust so Korean analysis and highlighting use it.
     *
     * When [verify] is `true` (e.g. immediately after downloading), builds a plain Kiwi instance
     * synchronously so any broken model surfaces right away; when `false` (lazy startup load),
     * defers the ~530 MB native build until the first Korean call so books with user names do not
     * build twice.
     */
    fun load(verify: Boolean = false) {
        unsupportedReason()?.let { error(it) }
        val cleanupOnce = AtomicBoolean(false)
        val cleanupOlder = {
            if (cleanupOnce.compareAndSet(false, true)) {
                older().forEach { it.deleteRecursively() }
            }
        }
        val morphology = synchronized(lock) {
            val existing = activeMorphology
            if (existing != null && koreanMorphologyReady()) {
                existing
            } else {
                existing?.unload()
                KiwiMorphology(
                    modelDir = dir.path,
                    idleMs = KIWI_IDLE_UNLOAD_MS,
                    onFirstBuild = cleanupOlder,
                ).also { activeMorphology = it }
            }
        }
        if (verify) {
            try {
                morphology.prepare()
            } catch (err: Throwable) {
                synchronized(lock) {
                    if (activeMorphology === morphology) activeMorphology = null
                }
                morphology.unload()
                throw err
            }
        }
        setKoreanMorphology(morphology)
    }

    /**
     * Release the resident native C++ `Kiwi` instance (~530–640 MB) while keeping the lazy bridge
     * registered; the next Korean analysis call transparently rebuilds a single instance on demand.
     */
    fun unload() {
        synchronized(lock) { activeMorphology }?.unload()
    }

    fun diskSizeBytes(): Long =
        (older() + dir).sumOf { folder -> folder.walkTopDown().filter { it.isFile }.sumOf { it.length() } }

    fun remove() {
        val prev = synchronized(lock) {
            activeMorphology.also { activeMorphology = null }
        }
        setKoreanMorphology(null)
        prev?.unload()
        (older() + dir).forEach { it.deleteRecursively() }
    }

    /** Download, verify and unpack the model (blocking). */
    suspend fun download(onProgress: (Float) -> Unit) {
        unsupportedReason()?.let { throw UnsupportedOperationException(it) }
        models.mkdirs()
        val archive = File(models, spec.archiveName)
        downloadVerified(spec.url, sizeBytes, spec.sha256, archive, onProgress)
        try {
            installKiwiModel(archive.path, dir.path)
        } finally {
            archive.delete()
        }
    }
}

/**
 * Single-instance Kiwi bridge lent to Rust.
 *
 * Keeps at most one `Kiwi` instance resident in native memory (rebuilding when the active book's
 * user-word list changes, and closing an idle previous instance *before* constructing the new one
 * so peak RAM never doubles). When idle past [idleMs] — or when [unload] is called under memory
 * pressure — releases the native `Kiwi` heap and transparently rebuilds on the next [analyze] call.
 */
private class KiwiMorphology(
    private val modelDir: String,
    private val idleMs: Long,
    private val onFirstBuild: () -> Unit,
) : KoreanMorphology {
    private val settings = kiwiSettings()
    private val lock = Any()
    private var current: Shared? = null
    private var idleFuture: ScheduledFuture<*>? = null

    /** Closing a Kiwi that another thread still analyses with crashes the app, so the last user closes a replaced one. */
    private class Shared(val words: List<String>, val kiwi: Kiwi) {
        var users = 0
        var replaced = false
    }

    private fun build(words: List<String>): Kiwi {
        KiwiBuilder(modelDir, 1, settings.buildOptions, settings.modelType).use { builder ->
            for (word in words) builder.addWord(word, settings.userWordTag, settings.userWordScore)
            return builder.build()
        }
    }

    /** Builds the plain Kiwi, so that a broken model shows here and not in the first analysis. */
    fun prepare() = release(acquire(emptyList()))

    fun hasActiveInstance(): Boolean = synchronized(lock) { current != null }

    /** Closes the cached native `Kiwi` immediately if idle, or when its last active user finishes. */
    fun unload() {
        synchronized(lock) {
            cancelIdleLocked()
            val old = current ?: return
            current = null
            old.replaced = true
            if (old.users == 0) old.kiwi.close()
        }
    }

    private fun cancelIdleLocked() {
        idleFuture?.cancel(false)
        idleFuture = null
    }

    private fun scheduleIdleLocked() {
        cancelIdleLocked()
        if (idleMs <= 0L || current == null) return
        idleFuture = idleExecutor.schedule({ unloadIfIdle() }, idleMs, TimeUnit.MILLISECONDS)
    }

    private fun unloadIfIdle() {
        synchronized(lock) {
            val old = current ?: return
            if (old.users > 0) return
            current = null
            idleFuture = null
            old.replaced = true
            old.kiwi.close()
        }
    }

    private fun acquire(words: List<String>): Shared {
        var builtNew = false
        val shared = synchronized(lock) {
            cancelIdleLocked()
            val existing = current
            if (existing != null && existing.words == words) {
                existing.users++
                return@synchronized existing
            }
            // Detach and close an idle previous instance *before* building the replacement
            // so two ~530 MB Kiwi heaps do not coexist during rebuild.
            if (existing != null) {
                current = null
                existing.replaced = true
                if (existing.users == 0) existing.kiwi.close()
            }
            val created = Shared(words, build(words))
            created.users = 1
            current = created
            builtNew = true
            created
        }
        if (builtNew) onFirstBuild()
        return shared
    }

    private fun release(shared: Shared) {
        synchronized(lock) {
            if (--shared.users == 0) {
                if (shared.replaced) {
                    shared.kiwi.close()
                } else if (current === shared) {
                    scheduleIdleLocked()
                }
            }
        }
    }

    override fun analyze(userWords: List<String>, paragraphs: List<String>): List<List<KiwiToken>> {
        val shared = try {
            acquire(userWords)
        } catch (err: Exception) {
            throw ReaderException.Open(err.localizedMessage ?: "Kiwi could not be built.")
        }
        return try {
            analyze(shared.kiwi, paragraphs)
        } finally {
            release(shared)
        }
    }

    private fun analyze(kiwi: Kiwi, paragraphs: List<String>): List<List<KiwiToken>> {
        return paragraphs.map { text ->
            if (text.isBlank()) return@map emptyList()
            val result = kiwi.analyze(
                text, 1, settings.matchOptions, null, 0.toShort(),
                settings.dialectCost, null, settings.typoCostThreshold, null,
            )
            result.firstOrNull()?.tokens.orEmpty().map { t ->
                KiwiToken(
                    form = t.form,
                    tag = t.tag,
                    position = t.position.toUInt(),
                    length = t.length.toUInt(),
                    sentence = t.sentPosition,
                )
            }
        }
    }

    companion object {
        private val idleExecutor = Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "kiwi-idle-unload").apply { isDaemon = true }
        }
    }
}
