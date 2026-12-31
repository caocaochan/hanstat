package io.github.caocaochan.hanstat

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import io.github.caocaochan.hanstat.readerbridge.AudiobookExportResult
import io.github.caocaochan.hanstat.readerbridge.AudiobookScanInfo
import io.github.caocaochan.hanstat.readerbridge.BookAudioSummary
import io.github.caocaochan.hanstat.readerbridge.HbookImportResult
import io.github.caocaochan.hanstat.readerbridge.HbookInspectInfo
import io.github.caocaochan.hanstat.readerbridge.NativeAudioClip
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import io.github.caocaochan.hanstat.readerbridge.azureClipFilename
import io.github.caocaochan.hanstat.readerbridge.azureSsml
import io.github.caocaochan.hanstat.readerbridge.chapterNativeNarration
import io.github.caocaochan.hanstat.readerbridge.chapterSpokenSentences
import io.github.caocaochan.hanstat.readerbridge.defaultAzureVoicesList
import io.github.caocaochan.hanstat.readerbridge.BookCovers
import io.github.caocaochan.hanstat.readerbridge.exportAudiobookChapters
import io.github.caocaochan.hanstat.readerbridge.exportHbook
import io.github.caocaochan.hanstat.readerbridge.extractMp3Clip
import io.github.caocaochan.hanstat.readerbridge.importHbook
import io.github.caocaochan.hanstat.readerbridge.inspectHbook
import io.github.caocaochan.hanstat.readerbridge.matchNativeSentenceClip
import io.github.caocaochan.hanstat.readerbridge.moveBookAudio
import io.github.caocaochan.hanstat.readerbridge.parseAzureVoicesJson
import io.github.caocaochan.hanstat.readerbridge.recordAzureProfile
import io.github.caocaochan.hanstat.readerbridge.scanAudiobookSourcesForBook
import io.github.caocaochan.hanstat.readerbridge.scanBookAudio
import io.github.caocaochan.hanstat.readerbridge.validAzureRegion as rustValidAzureRegion
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import org.json.JSONArray
import org.json.JSONObject

internal data class AzureVoiceInfo(
    val shortName: String,
    val displayName: String,
    val localName: String,
    val gender: String,
    val locale: String,
) {
    val label: String
        get() = buildString {
            if (localName.isNotBlank() && localName != displayName) {
                append(localName).append(" ").append(displayName)
            } else {
                append(displayName.ifBlank { shortName })
            }
            if (gender.isNotBlank()) append(" · ").append(gender)
            if (locale.isNotBlank()) append(" · ").append(locale)
        }
}

internal val CURATED_AZURE_REGIONS: List<String> = listOf(
    "eastus",
    "westus2",
    "eastasia",
    "southeastasia",
    "japaneast",
    "koreacentral",
    "westeurope",
    "uksouth",
)

internal fun voicePreviewSentenceFor(language: BookLanguage): String = when (language) {
    BookLanguage.Simplified -> "夏夜的风轻轻吹过窗台，远处的灯火如同散落的星辰。"
    BookLanguage.Traditional -> "夏夜的風輕輕吹過窗台，遠處的燈火如同散落的星辰。"
    BookLanguage.Korean -> "여름밤 바람이 창가를 스치고, 멀리 불빛이 별처럼 반짝입니다."
    BookLanguage.Japanese -> "夏の夜の風が窓辺をそっと吹き抜け、遠くの灯りが星のように瞬いている。"
    BookLanguage.English -> "The evening rain softened over the rooftops as she opened the book to the first chapter."
    BookLanguage.German -> "Der Abendregen fiel leise auf die Dächer, als sie das Buch im ersten Kapitel aufschlug."
    BookLanguage.French -> "La pluie du soir tombait doucement sur les toits tandis qu’elle ouvrait le livre au premier chapitre."
    BookLanguage.Spanish -> "La lluvia de la tarde caía suavemente sobre los tejados mientras ella abría el libro por el primer capítulo."
    BookLanguage.Indonesian -> "Hujan sore turun perlahan di atas atap ketika ia membuka buku pada bab pertama."
}

internal enum class ReadAloudProvider(val prefValue: String) {
    Device("device"),
    Azure("azure"),
    ;

    companion object {
        fun fromPref(raw: String?, fallbackHasAzure: Boolean): ReadAloudProvider = when (raw?.trim()?.lowercase()) {
            "azure" -> Azure
            "device" -> Device
            else -> if (fallbackHasAzure) Azure else Device
        }
    }
}

internal data class ReadAloudConfig(
    val provider: ReadAloudProvider = ReadAloudProvider.Device,
    val azureRegion: String = "",
    val azureKey: String = "",
    val voiceZhSimp: String = "zh-CN-XiaoxiaoNeural",
    val voiceZhTrad: String = "zh-TW-HsiaoChenNeural",
    val voiceKo: String = "ko-KR-SunHiNeural",
    val voiceJa: String = "ja-JP-NanamiNeural",
    val voiceEn: String = "en-US-AndrewMultilingualNeural",
    val voiceDe: String = "de-DE-KatjaNeural",
    val voiceFr: String = "fr-FR-DeniseNeural",
    val voiceEs: String = "es-ES-ElviraNeural",
    val voiceId: String = "id-ID-GadisNeural",
    /** Optional Android TTS engine package name for offline Device TTS (`""` = System default). */
    val systemTtsEngine: String = "",
    /** Optional BCP 47 regional accent for Android Device TTS in Spanish (`""` = Auto, `"es-ES"`, `"es-MX"`, `"es-AR"`, `"es-CO"`, `"es-US"`). */
    val systemTtsLocaleEs: String = "",
    val azureRate: Int = 0,
    val azureRateKo: Int = 0,
    val azureRates: Map<BookLanguage, Int> = emptyMap(),
    val playbackSpeed: Float = 1.0f,
    val playbackSpeedKo: Float = 1.0f,
    val playbackSpeeds: Map<BookLanguage, Float> = emptyMap(),
    val pauseOnLookup: Boolean = true,
    val preferNativeAudio: Boolean = true,
) {
    val hasAzure: Boolean
        get() = validAzureRegion(azureRegion) && azureKey.trim().isNotEmpty()

    /** True when live Read Aloud and word pronunciation should use Azure Speech. */
    val useAzure: Boolean
        get() = provider == ReadAloudProvider.Azure && hasAzure

    fun voiceFor(language: BookLanguage): String = when (language) {
        BookLanguage.Simplified -> voiceZhSimp.ifBlank { "zh-CN-XiaoxiaoNeural" }
        BookLanguage.Traditional -> voiceZhTrad.ifBlank { "zh-TW-HsiaoChenNeural" }
        BookLanguage.Korean -> voiceKo.ifBlank { "ko-KR-SunHiNeural" }
        BookLanguage.Japanese -> voiceJa.ifBlank { "ja-JP-NanamiNeural" }
        BookLanguage.English -> voiceEn.ifBlank { "en-US-AndrewMultilingualNeural" }
        BookLanguage.German -> voiceDe.ifBlank { "de-DE-KatjaNeural" }
        BookLanguage.French -> voiceFr.ifBlank { "fr-FR-DeniseNeural" }
        BookLanguage.Spanish -> voiceEs.ifBlank { "es-ES-ElviraNeural" }
        BookLanguage.Indonesian -> voiceId.ifBlank { "id-ID-GadisNeural" }
    }

    fun rateFor(language: BookLanguage): Int =
        (azureRates[language] ?: if (language == BookLanguage.Korean) azureRateKo else azureRate).coerceIn(-50, 100)

    fun speedFor(language: BookLanguage): Float =
        (playbackSpeeds[language] ?: if (language == BookLanguage.Korean) playbackSpeedKo else playbackSpeed).coerceIn(0.5f, 2.5f)

    fun withRateFor(language: BookLanguage, rate: Int): ReadAloudConfig {
        val clamped = rate.coerceIn(-50, 100)
        val nextMap = azureRates + (language to clamped)
        return copy(
            azureRate = if (language == BookLanguage.Simplified) clamped else azureRate,
            azureRateKo = if (language == BookLanguage.Korean) clamped else azureRateKo,
            azureRates = nextMap,
        )
    }

    fun withSpeedFor(language: BookLanguage, speed: Float): ReadAloudConfig {
        val clamped = speed.coerceIn(0.5f, 2.5f)
        val nextMap = playbackSpeeds + (language to clamped)
        return copy(
            playbackSpeed = if (language == BookLanguage.Simplified) clamped else playbackSpeed,
            playbackSpeedKo = if (language == BookLanguage.Korean) clamped else playbackSpeedKo,
            playbackSpeeds = nextMap,
        )
    }
}

internal fun validAzureRegion(region: String): Boolean = rustValidAzureRegion(region)

/**
 * The kept clip of a word for `{audio}` on Anki cards: Azure's `.mp3`, or the device voice's `.wav`.
 * AnkiDroid reads it from here, so the folder has to be in `res/xml/update_paths.xml`.
 */
internal fun wordAudioClip(filesDir: File, config: ReadAloudConfig, language: BookLanguage, word: String, azure: Boolean): File {
    val name = if (azure) {
        azureClipFilename(config.voiceFor(language), config.rateFor(language), word)
    } else {
        val voice = "device/${config.systemTtsEngine}/${language.name}/${config.systemTtsLocaleEs}"
        azureClipFilename(voice, 0, word).removeSuffix(".mp3") + ".wav"
    }
    return File(File(filesDir, "word-audio-cache"), name)
}

internal class BookAudioStore(context: Context, prefsName: String = "read_aloud") {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
    val audioRoot = File(appContext.filesDir, "audio")
    private val stagingDir = File(appContext.cacheDir, "hbook_staging")

    fun bookAudioDir(bookId: String): File = File(audioRoot, bookId)

    /** Collect all syncable audio assets (`relPath -> File`) for a book (DuChinese native, TTS clips, profiles). */
    fun collectBookAudioFiles(bookId: String): Map<String, File> {
        val dir = bookAudioDir(bookId)
        if (!dir.isDirectory) return emptyMap()
        val out = linkedMapOf<String, File>()
        dir.listFiles()?.sortedBy { it.name }?.forEach { entry ->
            if (entry.isFile && isValidAudioRelPath(entry.name) && entry.length() in 1L..MaxLanAudioFileBytes) {
                out[entry.name] = entry
            }
        }
        for (sub in listOf("native", "profiles")) {
            val subDir = File(dir, sub)
            subDir.listFiles()?.sortedBy { it.name }?.forEach { entry ->
                val rel = "$sub/${entry.name}"
                if (entry.isFile && isValidAudioRelPath(rel) && entry.length() in 1L..MaxLanAudioFileBytes) {
                    out[rel] = entry
                }
            }
        }
        return out
    }

    /** Atomically write a synced audio asset stream into `audioRoot/<bookId>/<relPath>`. */
    fun writeSyncedAudioFile(
        bookId: String,
        relPath: String,
        input: InputStream,
        expectedBytes: Long,
    ): Boolean {
        if (!isValidAudioRelPath(relPath) || expectedBytes !in 1L..MaxLanAudioFileBytes) {
            throw IOException("Invalid synced audio file.")
        }
        val target = File(bookAudioDir(bookId), relPath)
        target.parentFile?.mkdirs()
        val tmp = File(target.parentFile, "${target.name}.sync.tmp")
        var copied = 0L
        try {
            tmp.outputStream().use { out ->
                val buf = ByteArray(64 * 1024)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    copied += n
                }
            }
            if (copied != expectedBytes) {
                tmp.delete()
                throw IOException("Audio transfer ended early ($copied of $expectedBytes bytes).")
            }
            if (!tmp.renameTo(target)) {
                tmp.copyTo(target, overwrite = true)
                tmp.delete()
            }
            return true
        } catch (e: Exception) {
            tmp.delete()
            throw e
        }
    }

    /** Build uncompressed (`STORED`) incremental audio pack ZIPs on disk via shared Rust core. */
    fun buildAudioPackZips(
        files: List<Pair<String, File>>,
        maxPackBytes: Long = 64L * 1024 * 1024,
    ): List<Pair<CloudAudioPack, File>> {
        stagingDir.mkdirs()
        val inputs = files.map { (rel, file) ->
            io.github.caocaochan.hanstat.readerbridge.DropboxAudioPackFileInput(
                relPath = rel,
                filePath = file.absolutePath,
            )
        }
        val built = io.github.caocaochan.hanstat.readerbridge.dropboxBuildAudioPackZips(
            inputs,
            stagingDir.absolutePath,
            maxPackBytes.coerceAtLeast(0L).toULong(),
        )
        return built.map { pack ->
            CloudAudioPack(pack.hash, pack.bytes.toLong(), pack.files) to File(pack.zipPath)
        }
    }

    /** Verify SHA-256 prefix of [zipFile] and extract validated missing audio files for [bookId] via shared Rust core. */
    fun extractAudioPackZip(bookId: String, expectedHash: String, zipFile: File): Int {
        return try {
            io.github.caocaochan.hanstat.readerbridge.dropboxExtractAudioPackZip(
                zipFile.absolutePath,
                expectedHash,
                bookAudioDir(bookId).absolutePath,
            ).toInt()
        } catch (e: Exception) {
            throw IOException(e.message ?: "Downloaded audio pack failed SHA-256 verification.", e)
        }
    }

    fun loadConfig(): ReadAloudConfig {
        val sealedKey = prefs.getString("azure_key_enc", null)
        val decryptedKey = if (!sealedKey.isNullOrBlank()) {
            unsealAzureKey(sealedKey)
        } else {
            val legacy = prefs.getString("azure_key", "").orEmpty().trim()
            if (legacy.isNotEmpty()) {
                // Transparently migrate legacy plaintext Azure key into Android Keystore AES-GCM.
                val sealed = sealAzureKey(legacy)
                prefs.edit {
                    if (sealed != null) {
                        putString("azure_key_enc", sealed)
                        remove("azure_key")
                    }
                }
            }
            legacy
        }
        val baseRate = prefs.getInt("azure_rate", 0).coerceIn(-50, 100)
        val koRate = if (prefs.contains("azure_rate_ko")) prefs.getInt("azure_rate_ko", baseRate).coerceIn(-50, 100) else baseRate
        val baseSpeed = prefs.getFloat("playback_speed", 1.0f).coerceIn(0.5f, 2.5f)
        val koSpeed = if (prefs.contains("playback_speed_ko")) prefs.getFloat("playback_speed_ko", baseSpeed).coerceIn(0.5f, 2.5f) else baseSpeed
        val rateMap = linkedMapOf<BookLanguage, Int>()
        val speedMap = linkedMapOf<BookLanguage, Float>()
        for (lang in BookLanguage.entries) {
            val rKey = "azure_rate_lang_${lang.tag}"
            val sKey = "playback_speed_lang_${lang.tag}"
            val fallbackR = if (lang == BookLanguage.Korean) koRate else baseRate
            val fallbackS = if (lang == BookLanguage.Korean) koSpeed else baseSpeed
            rateMap[lang] = (if (prefs.contains(rKey)) prefs.getInt(rKey, fallbackR) else fallbackR).coerceIn(-50, 100)
            speedMap[lang] = (if (prefs.contains(sKey)) prefs.getFloat(sKey, fallbackS) else fallbackS).coerceIn(0.5f, 2.5f)
        }
        val region = prefs.getString("azure_region", "").orEmpty()
        val hasAzureCreds = validAzureRegion(region) && decryptedKey.isNotEmpty()
        val provider = ReadAloudProvider.fromPref(prefs.getString("tts_provider", null), hasAzureCreds)
        return ReadAloudConfig(
            provider = provider,
            azureRegion = region,
            azureKey = decryptedKey,
            voiceZhSimp = prefs.getString("voice_zh_simp", "zh-CN-XiaoxiaoNeural").orEmpty().ifBlank { "zh-CN-XiaoxiaoNeural" },
            voiceZhTrad = prefs.getString("voice_zh_trad", "zh-TW-HsiaoChenNeural").orEmpty().ifBlank { "zh-TW-HsiaoChenNeural" },
            voiceKo = prefs.getString("voice_ko", "ko-KR-SunHiNeural").orEmpty().ifBlank { "ko-KR-SunHiNeural" },
            voiceJa = prefs.getString("voice_ja", "ja-JP-NanamiNeural").orEmpty().ifBlank { "ja-JP-NanamiNeural" },
            voiceEn = prefs.getString("voice_en", "en-US-AndrewMultilingualNeural").orEmpty().ifBlank { "en-US-AndrewMultilingualNeural" },
            voiceDe = prefs.getString("voice_de", "de-DE-KatjaNeural").orEmpty().ifBlank { "de-DE-KatjaNeural" },
            voiceFr = prefs.getString("voice_fr", "fr-FR-DeniseNeural").orEmpty().ifBlank { "fr-FR-DeniseNeural" },
            voiceEs = prefs.getString("voice_es", "es-ES-ElviraNeural").orEmpty().ifBlank { "es-ES-ElviraNeural" },
            voiceId = prefs.getString("voice_id", "id-ID-GadisNeural").orEmpty().ifBlank { "id-ID-GadisNeural" },
            systemTtsEngine = prefs.getString("system_tts_engine", "").orEmpty().trim(),
            systemTtsLocaleEs = prefs.getString("system_tts_locale_es", "").orEmpty().trim(),
            azureRate = rateMap[BookLanguage.Simplified] ?: baseRate,
            azureRateKo = rateMap[BookLanguage.Korean] ?: koRate,
            azureRates = rateMap,
            playbackSpeed = speedMap[BookLanguage.Simplified] ?: baseSpeed,
            playbackSpeedKo = speedMap[BookLanguage.Korean] ?: koSpeed,
            playbackSpeeds = speedMap,
            pauseOnLookup = prefs.getBoolean("pause_on_lookup", true),
            preferNativeAudio = prefs.getBoolean("prefer_native_audio", true),
        )
    }

    fun saveConfig(config: ReadAloudConfig) {
        val cleanKey = config.azureKey.trim()
        val sealedKey = if (cleanKey.isNotEmpty()) sealAzureKey(cleanKey) else null
        prefs.edit {
            putString("tts_provider", config.provider.prefValue)
            putString("azure_region", config.azureRegion.trim().lowercase())
            remove("azure_key")
            if (sealedKey != null) {
                putString("azure_key_enc", sealedKey)
            } else {
                remove("azure_key_enc")
                if (cleanKey.isNotEmpty()) putString("azure_key", cleanKey)
            }
            putString("voice_zh_simp", config.voiceZhSimp.trim())
            putString("voice_zh_trad", config.voiceZhTrad.trim())
            putString("voice_ko", config.voiceKo.trim())
            putString("voice_ja", config.voiceJa.trim())
            putString("voice_en", config.voiceEn.trim())
            putString("voice_de", config.voiceDe.trim())
            putString("voice_fr", config.voiceFr.trim())
            putString("voice_es", config.voiceEs.trim())
            putString("voice_id", config.voiceId.trim())
            putString("system_tts_engine", config.systemTtsEngine.trim())
            putString("system_tts_locale_es", config.systemTtsLocaleEs.trim())
            putInt("azure_rate", config.rateFor(BookLanguage.Simplified))
            putInt("azure_rate_ko", config.rateFor(BookLanguage.Korean))
            putFloat("playback_speed", config.speedFor(BookLanguage.Simplified))
            putFloat("playback_speed_ko", config.speedFor(BookLanguage.Korean))
            for (lang in BookLanguage.entries) {
                putInt("azure_rate_lang_${lang.tag}", config.rateFor(lang))
                putFloat("playback_speed_lang_${lang.tag}", config.speedFor(lang))
            }
            putBoolean("pause_on_lookup", config.pauseOnLookup)
            putBoolean("prefer_native_audio", config.preferNativeAudio)
        }
    }

    fun preferredVoiceProfile(bookId: String): String? =
        prefs.getString("preferred_profile_$bookId", null)?.takeIf { it.isNotBlank() }

    fun setPreferredVoiceProfile(bookId: String, profileId: String?) {
        prefs.edit {
            if (profileId.isNullOrBlank()) remove("preferred_profile_$bookId")
            else putString("preferred_profile_$bookId", profileId)
        }
    }

    private fun azureKeystoreSecret(): SecretKey? = runCatching {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(AZURE_KEY_ALIAS, null) as? SecretKey)?.let { return@runCatching it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(
                AZURE_KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        gen.generateKey()
    }.getOrNull()

    private fun sealAzureKey(plain: String): String? = runCatching {
        val key = azureKeystoreSecret() ?: return null
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        val iv = Base64.encodeToString(cipher.iv, Base64.NO_WRAP)
        val ct = Base64.encodeToString(cipher.doFinal(plain.toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
        "v1:$iv:$ct"
    }.getOrNull()

    private fun unsealAzureKey(sealed: String): String = runCatching {
        val parts = sealed.split(':')
        if (parts.size != 3 || parts[0] != "v1") return ""
        val key = azureKeystoreSecret() ?: return ""
        val iv = Base64.decode(parts[1], Base64.NO_WRAP)
        val ct = Base64.decode(parts[2], Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))
        String(cipher.doFinal(ct), Charsets.UTF_8)
    }.getOrDefault("")

    fun inspectPackage(bundleFile: File): HbookInspectInfo =
        inspectHbook(bundleFile.absolutePath)

    fun importPackage(bundleFile: File, existingBookFile: File?): HbookImportResult {
        audioRoot.mkdirs()
        val extractDir = File(stagingDir, "extract_${System.nanoTime()}").apply { mkdirs() }
        return importHbook(
            bundlePath = bundleFile.absolutePath,
            audioRoot = audioRoot.absolutePath,
            extractBookDir = extractDir.absolutePath,
            existingBookPath = existingBookFile?.absolutePath,
        )
    }

    fun exportPackage(book: ImportedBook, destFile: File, includeBook: Boolean): Int {
        val dir = bookAudioDir(book.id)
        return exportHbook(
            bookId = book.id,
            bookFilename = book.filename,
            bookFilePath = book.document.absolutePath,
            audioDir = dir.absolutePath,
            destPath = destFile.absolutePath,
            includeBook = includeBook,
        ).toInt()
    }

    fun scan(reader: ReaderBook, bookId: String): BookAudioSummary =
        scanBookAudio(reader, bookAudioDir(bookId).absolutePath)

    fun chapterSentences(
        reader: ReaderBook,
        spine: Int,
        bookId: String,
        preferredProfileId: String? = null,
    ): List<SpokenSentence> {
        val dir = bookAudioDir(bookId)
        val audioDirPath = if (dir.isDirectory) dir.absolutePath else null
        return chapterSpokenSentences(reader, spine.toUInt(), audioDirPath, preferredProfileId)
    }

    fun nativeChapterNarration(
        reader: ReaderBook,
        spine: Int,
        bookId: String,
    ): NativeChapterAudio? {
        val dir = bookAudioDir(bookId)
        val audioDirPath = if (dir.isDirectory) dir.absolutePath else null
        val extractDir = File(appContext.cacheDir, "smil_audio/$bookId").apply { mkdirs() }
        return chapterNativeNarration(reader, spine.toUInt(), audioDirPath, extractDir.absolutePath)
    }

    fun hasNativeChapterAudio(bookId: String): Boolean {
        val nativeDir = File(bookAudioDir(bookId), "native")
        return nativeDir.isDirectory && nativeDir.listFiles().orEmpty().any {
            it.isFile && it.name.endsWith(".mp3", ignoreCase = true) && it.length() > 0L
        }
    }

    /** Per-spine audio badge labels for TOC rows (e.g. `"Native"` or `"Audio"` / `"N/M"`). */
    fun chapterAudioBadges(reader: ReaderBook, bookId: String, spineCount: Int): Map<Int, String> {
        val dir = bookAudioDir(bookId)
        if (!dir.isDirectory) return emptyMap()
        val out = LinkedHashMap<Int, String>()
        val nativeDir = File(dir, "native")
        val hasAnyClips = dir.listFiles().orEmpty().any { f ->
            f.isFile && (f.name.endsWith(".mp3", true) || f.name.endsWith(".opus", true)) && f.length() > 0L
        }
        val preferred = runCatching { scan(reader, bookId).preferredProfileId }.getOrNull()
        for (spine in 0 until spineCount) {
            val nativeFile = File(nativeDir, "$spine.mp3")
            if (nativeFile.isFile && nativeFile.length() > 0L) {
                out[spine] = "Native audio"
                continue
            }
            if (!hasAnyClips) continue
            val sents = runCatching { chapterSentences(reader, spine, bookId, preferred) }.getOrDefault(emptyList())
            if (sents.isEmpty()) continue
            val cached = sents.count { !it.clipPath.isNullOrBlank() }
            if (cached == sents.size) {
                out[spine] = "Audio ready"
            } else if (cached > 0) {
                out[spine] = "$cached/${sents.size} audio"
            }
        }
        return out
    }

    fun saveNativeChapterAudio(
        bookId: String,
        spine: Int,
        mp3File: File,
        crdJson: ByteArray,
    ) {
        val nativeDir = File(bookAudioDir(bookId), "native").apply { mkdirs() }
        val dstMp3 = File(nativeDir, "$spine.mp3")
        val dstJson = File(nativeDir, "$spine.json")
        if (!mp3File.renameTo(dstMp3)) {
            mp3File.copyTo(dstMp3, overwrite = true)
            mp3File.delete()
        }
        dstJson.writeBytes(crdJson)
    }

    fun azureClipFile(bookId: String, voice: String, rate: Int, text: String): File {
        val dir = bookAudioDir(bookId)
        val name = azureClipFilename(voice, rate, text)
        return File(dir, name)
    }

    fun recordAzureVoiceProfile(bookId: String, voice: String, rate: Int, setPreferred: Boolean = true): String {
        val dir = bookAudioDir(bookId).apply { mkdirs() }
        return recordAzureProfile(dir.absolutePath, voice, rate, setPreferred)
    }

    /**
     * Try to satisfy Anki `{sentence-audio}` from offline book audio before Azure fallback:
     * 1) Sliced MP3 clip from native chapter narration (DuChinese / Slow Chinese / 두루책방 SMIL)
     *    when [ReadAloudConfig.preferNativeAudio] is enabled
     * 2) Cached `.hbook` / Azure MP3 clip matching [sentenceText]
     */
    fun findOrExtractSentenceAudio(
        book: ImportedBook,
        spine: Int?,
        sentenceText: String,
        destDir: File,
        baseName: String,
        config: ReadAloudConfig,
    ): File? {
        val clean = sentenceText.trim()
        if (clean.isEmpty()) return null

        // 1. Prefer native chapter narration (DuChinese / SMIL) when enabled and spine is known.
        if (spine != null && spine >= 0) {
            val extracted = runCatching {
                book.open().use { reader ->
                    if (config.preferNativeAudio) {
                        val native = nativeChapterNarration(reader, spine, book.id)
                        val clips = native?.clips.orEmpty()
                        val matched = if (clips.isNotEmpty()) matchNativeSentenceClip(clips, clean) else null
                        if (matched != null && matched.audioPath.lowercase().endsWith(".mp3") && matched.endMs > matched.beginMs) {
                            val destFile = File(destDir, "$baseName.mp3")
                            val ok = extractMp3Clip(
                                srcPath = matched.audioPath,
                                startMs = matched.beginMs,
                                endMs = matched.endMs,
                                destPath = destFile.absolutePath,
                            )
                            if (ok && destFile.isFile && destFile.length() > 64L) return@use destFile
                        }
                    }

                    // 2. Fallback to cached `.hbook` / preferred-profile TTS clip for this sentence,
                    // preserving its true container extension (`.opus` vs `.mp3`).
                    val preferred = preferredVoiceProfile(book.id)
                    val sents = chapterSentences(reader, spine, book.id, preferred)
                    val matchedSent = sents.firstOrNull { s ->
                        val t = s.text.trim()
                        t == clean || (t.isNotEmpty() && (t.contains(clean) || clean.contains(t)))
                    }
                    val cachedPath = matchedSent?.clipPath
                    if (!cachedPath.isNullOrBlank()) {
                        val f = File(cachedPath)
                        if (f.isFile && f.length() > 64L) {
                            val ext = f.extension.lowercase().ifBlank { "mp3" }
                            val destFile = File(destDir, "$baseName.$ext")
                            f.copyTo(destFile, overwrite = true)
                            return@use destFile
                        }
                    }
                    null
                }
            }.getOrNull()
            if (extracted != null) return extracted
        }

        // 3. Direct lookup against active Azure voice/rate cache (e.g. when spine is unavailable).
        val activeClip = azureClipFile(book.id, config.voiceFor(book.language), config.rateFor(book.language), clean)
        if (activeClip.isFile && activeClip.length() > 64L) {
            val ext = activeClip.extension.lowercase().ifBlank { "mp3" }
            val destFile = File(destDir, "$baseName.$ext")
            activeClip.copyTo(destFile, overwrite = true)
            return destFile
        }
        return null
    }

    fun exportAudiobook(
        book: ImportedBook,
        destMp3: File?,
        destSrt: File?,
        destVtt: File?,
        destOpus: File? = null,
        selectedSpines: Set<Int>? = null,
        fallbackAzureVoice: String? = null,
        fallbackAzureRate: Int = 0,
    ): AudiobookExportResult {
        val dir = bookAudioDir(book.id)
        val preferred = preferredVoiceProfile(book.id)
        val spines = selectedSpines
            ?.filter { it in 0 until book.chapterCount }
            ?.sorted()
            ?.map { it.toUInt() }
            ?: emptyList()
        val format = when {
            destOpus != null -> "opus"
            destMp3 != null -> "mp3"
            else -> ""
        }
        val destAudio = destOpus ?: destMp3
        return book.open().use { reader ->
            exportAudiobookChapters(
                book = reader,
                title = book.title,
                audioDir = dir.absolutePath,
                preferredProfileId = preferred,
                fallbackAzureVoice = fallbackAzureVoice,
                fallbackAzureRate = fallbackAzureRate,
                selectedSpines = spines,
                format = format,
                covers = BookCovers(appContext.filesDir.path),
                bookId = book.id,
                destAudioPath = destAudio?.absolutePath,
                destSrtPath = destSrt?.absolutePath,
                destVttPath = destVtt?.absolutePath,
            )
        }
    }

    fun clearBookAudio(bookId: String) {
        bookAudioDir(bookId).deleteRecursively()
        prefs.edit { remove("preferred_profile_$bookId") }
    }

    /** [chapters]: for each old chapter, the new one with its text. */
    fun rekeyBook(oldId: String, newId: String, chapters: List<Int?>) {
        moveBookAudio(bookAudioDir(oldId).path, bookAudioDir(newId).path, chapters.map { it?.toUInt() })
        val profile = prefs.getString("preferred_profile_$oldId", null)
        if (profile != null && !prefs.contains("preferred_profile_$newId")) {
            prefs.edit { putString("preferred_profile_$newId", profile) }
        }
        clearBookAudio(oldId)
        File(appContext.cacheDir, "smil_audio/$oldId").deleteRecursively()
    }

    fun clearAllAudio(): Int {
        var removed = 0
        audioRoot.listFiles()?.forEach { entry ->
            if (entry.isDirectory) {
                if (entry.deleteRecursively()) removed++
            }
        }
        File(appContext.cacheDir, "smil_audio").deleteRecursively()
        return removed
    }

    fun cachedAzureVoices(region: String): List<AzureVoiceInfo> {
        val clean = region.trim().lowercase()
        if (!validAzureRegion(clean)) return defaultAzureVoices()
        val file = File(audioRoot, "azure_voices_$clean.json")
        if (!file.isFile) return defaultAzureVoices()
        return runCatching {
            val arr = JSONArray(file.readText(Charsets.UTF_8))
            buildList(arr.length()) {
                for (i in 0 until arr.length()) {
                    val obj = arr.optJSONObject(i) ?: continue
                    val shortName = obj.optString("ShortName").trim()
                    if (shortName.isEmpty()) continue
                    add(
                        AzureVoiceInfo(
                            shortName = shortName,
                            displayName = obj.optString("DisplayName").trim(),
                            localName = obj.optString("LocalName").trim(),
                            gender = obj.optString("Gender").trim(),
                            locale = obj.optString("Locale").trim(),
                        ),
                    )
                }
            }
        }.getOrDefault(defaultAzureVoices()).ifEmpty { defaultAzureVoices() }
    }

    fun fetchAzureVoices(region: String, apiKey: String): List<AzureVoiceInfo> {
        val cleanRegion = region.trim().lowercase()
        val cleanKey = apiKey.trim()
        if (!validAzureRegion(cleanRegion)) throw IOException("Enter a valid Azure region (e.g. eastus, westeurope).")
        if (cleanKey.isEmpty()) throw IOException("Enter your Azure Speech subscription key.")
        val url = URL("https://$cleanRegion.tts.speech.microsoft.com/cognitiveservices/voices/list")
        val conn = (url.openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 12_000
            readTimeout = 20_000
            setRequestProperty("Ocp-Apim-Subscription-Key", cleanKey)
        }
        try {
            val code = conn.responseCode
            if (code == 401 || code == 403) {
                throw IOException("Azure rejected the key or region (HTTP $code). Check your Speech resource.")
            }
            if (code !in 200..299) {
                throw IOException("Azure voice list request failed (HTTP $code).")
            }
            val body = conn.inputStream.bufferedReader(Charsets.UTF_8).readText()
            val parsed = parseAzureVoicesJson(body).map { v ->
                AzureVoiceInfo(
                    shortName = v.shortName,
                    displayName = v.displayName,
                    localName = v.localName,
                    gender = v.gender,
                    locale = v.locale,
                )
            }
            val filtered = JSONArray()
            for (info in parsed) {
                filtered.put(
                    JSONObject().apply {
                        put("ShortName", info.shortName)
                        put("DisplayName", info.displayName)
                        put("LocalName", info.localName)
                        put("Gender", info.gender)
                        put("Locale", info.locale)
                    },
                )
            }
            audioRoot.mkdirs()
            File(audioRoot, "azure_voices_$cleanRegion.json").writeText(filtered.toString(), Charsets.UTF_8)
            return parsed
        } finally {
            conn.disconnect()
        }
    }

    fun synthesizeAzureSentence(
        region: String,
        apiKey: String,
        voice: String,
        rate: Int,
        text: String,
        destFile: File,
    ): File {
        if (destFile.isFile && destFile.length() > 0L) return destFile
        val cleanRegion = region.trim().lowercase()
        val cleanKey = apiKey.trim()
        if (!validAzureRegion(cleanRegion) || cleanKey.isEmpty()) {
            throw IOException("Configure Azure region and key in Settings → Read-aloud voices.")
        }
        val ssml = azureSsml(text, voice, rate)
        val url = URL("https://$cleanRegion.tts.speech.microsoft.com/cognitiveservices/v1")
        val conn = (url.openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            doOutput = true
            connectTimeout = 12_000
            readTimeout = 25_000
            setRequestProperty("Ocp-Apim-Subscription-Key", cleanKey)
            setRequestProperty("Content-Type", "application/ssml+xml")
            setRequestProperty("X-Microsoft-OutputFormat", "audio-24khz-48kbitrate-mono-mp3")
            setRequestProperty("User-Agent", "YeduAndroid")
        }
        try {
            conn.outputStream.use { it.write(ssml.toByteArray(Charsets.UTF_8)) }
            val code = conn.responseCode
            if (code == 401 || code == 403) {
                throw IOException("Azure Speech rejected the key or region (HTTP $code).")
            }
            if (code == 429) {
                throw IOException("Azure Speech is busy (HTTP 429). Try again shortly.")
            }
            if (code !in 200..299) {
                throw IOException("Azure Speech synthesis failed (HTTP $code).")
            }
            destFile.parentFile?.mkdirs()
            val tmp = File(destFile.parentFile, "${destFile.name}.tmp")
            conn.inputStream.use { input ->
                tmp.outputStream().use { output -> input.copyTo(output) }
            }
            if (tmp.length() == 0L) {
                tmp.delete()
                throw IOException("Azure Speech returned an empty audio clip.")
            }
            if (!tmp.renameTo(destFile)) {
                tmp.copyTo(destFile, overwrite = true)
                tmp.delete()
            }
            return destFile
        } finally {
            conn.disconnect()
        }
    }

    fun voicePreviewCacheDir(): File = File(appContext.cacheDir, "voice-previews").apply { mkdirs() }

    /** Synthesize or load a cached audition clip for [language] under `cacheDir/voice-previews/`. */
    fun prepareAzureVoicePreview(config: ReadAloudConfig, language: BookLanguage): File {
        val voice = config.voiceFor(language)
        val rate = config.rateFor(language)
        val sentence = voicePreviewSentenceFor(language)
        val filename = azureClipFilename(voice, rate, sentence)
        val dest = File(voicePreviewCacheDir(), filename)
        if (dest.isFile && dest.length() > 0L) return dest
        return synthesizeAzureSentence(config.azureRegion, config.azureKey, voice, rate, sentence, dest)
    }

    fun scanAudiobookSources(
        reader: ReaderBook,
        bookId: String,
        fallbackAzureVoice: String?,
        fallbackAzureRate: Int,
    ): AudiobookScanInfo = scanAudiobookSourcesForBook(
        book = reader,
        audioDir = bookAudioDir(bookId).absolutePath,
        fallbackAzureVoice = fallbackAzureVoice,
        fallbackAzureRate = fallbackAzureRate,
    )

    companion object {
        private const val AZURE_KEY_ALIAS = "yedu-azure-tts-key"

        fun defaultAzureVoices(): List<AzureVoiceInfo> =
            defaultAzureVoicesList().map { v ->
                AzureVoiceInfo(
                    shortName = v.shortName,
                    displayName = v.displayName,
                    localName = v.localName,
                    gender = v.gender,
                    locale = v.locale,
                )
            }
    }
}
