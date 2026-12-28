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
 * The desktop's Kiwi CoNg model (`kiwi_model_v0.24.1_base.tgz`, 88 MB, pinned
 * by SHA-256), unpacked into app-private storage, and Kiwi's Java binding
 * (bundled in the APK for arm64-v8a and x86_64) lent to Rust for Korean
 * analysis. Until it is ready, Korean books use the eojeol approximation.
 */
internal class KiwiModelStore(context: Context) {
    private val spec by lazy { kiwiModelSpec() }
    private val models = File(context.filesDir, "models")
    val dir = File(models, "kiwi-cong-0.24.1")
    val sizeBytes: Long get() = spec.size.toLong()
    val unpackedBytes: Long get() = spec.unpackedSize.toLong()

    fun isDownloaded(): Boolean = kiwiModelComplete(dir.path)

    fun isLoaded(): Boolean = koreanMorphologyReady()

    /** Whether this device's ABI has Kiwi's native library. */
    fun isSupported(): Boolean = runCatching { Kiwi.getVersion() }.isSuccess

    /** Build Kiwi from the model and lend it to Rust (blocking; a few seconds). */
    fun load() {
        val morphology = KiwiMorphology(dir.path)
        morphology.prepare(emptyList())
        setKoreanMorphology(morphology)
    }

    fun diskSizeBytes(): Long = if (dir.isDirectory) {
        dir.walkTopDown().filter { it.isFile }.sumOf { it.length() }
    } else 0L

    fun remove() {
        dir.deleteRecursively()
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
    private var plain: Kiwi? = null
    private var named: Pair<List<String>, Kiwi>? = null

    private fun build(words: List<String>): Kiwi {
        KiwiBuilder(modelDir, 1, settings.buildOptions, settings.modelType).use { builder ->
            for (word in words) builder.addWord(word, settings.userWordTag, settings.userWordScore)
            return builder.build()
        }
    }

    @Synchronized
    fun prepare(words: List<String>): Kiwi {
        if (words.isEmpty()) return plain ?: build(words).also { plain = it }
        named?.let { (key, kiwi) -> if (key == words) return kiwi }
        named?.second?.close()
        return build(words).also { named = words to it }
    }

    override fun analyze(userWords: List<String>, paragraphs: List<String>): List<List<KiwiToken>> {
        val kiwi = try {
            prepare(userWords)
        } catch (err: Exception) {
            throw ReaderException.Open(err.localizedMessage ?: "Kiwi could not be built.")
        }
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
