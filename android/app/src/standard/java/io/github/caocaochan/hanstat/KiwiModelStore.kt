package io.github.caocaochan.hanstat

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

/**
 * The desktop's Kiwi CoNg model (`kiwi_model_v0.26.0_base.tgz`, 98 MB, pinned
 * by SHA-256), unpacked into app-private storage, and Kiwi's Java binding
 * (bundled in the APK for arm64-v8a and x86_64) lent to Rust for Korean
 * analysis. Until it is ready, Korean books use the eojeol approximation.
 */
internal class KiwiModelStore(context: Context) {
    private val spec by lazy { kiwiModelSpec() }
    private val models = File(context.filesDir, "models")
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

    /** Whether this device's ABI has Kiwi's native library. */
    fun isSupported(): Boolean = runCatching { Kiwi.getVersion() }.isSuccess

    /** Build Kiwi from the model and lend it to Rust (blocking; a few seconds). */
    fun load() {
        val morphology = KiwiMorphology(dir.path)
        morphology.prepare()
        setKoreanMorphology(morphology)
        // Only now that the new one works.
        older().forEach { it.deleteRecursively() }
    }

    fun diskSizeBytes(): Long =
        (older() + dir).sumOf { folder -> folder.walkTopDown().filter { it.isFile }.sumOf { it.length() } }

    fun remove() {
        (older() + dir).forEach { it.deleteRecursively() }
    }

    /** Download, verify and unpack the model (blocking). */
    suspend fun download(onProgress: (Float) -> Unit) {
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
 * Kiwi built as the desktop builds it, plus one more instance with the book's
 * names as proper nouns when there are any.
 */
private class KiwiMorphology(private val modelDir: String) : KoreanMorphology {
    private val settings = kiwiSettings()
    private var plain: Shared? = null
    private var named: Shared? = null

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

    @Synchronized
    private fun acquire(words: List<String>): Shared {
        val current = if (words.isEmpty()) plain else named
        val shared = current?.takeIf { it.words == words } ?: Shared(words, build(words)).also { new ->
            if (words.isEmpty()) plain = new else named = new
            current?.let {
                it.replaced = true
                if (it.users == 0) it.kiwi.close()
            }
        }
        shared.users++
        return shared
    }

    @Synchronized
    private fun release(shared: Shared) {
        if (--shared.users == 0 && shared.replaced) shared.kiwi.close()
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
}
