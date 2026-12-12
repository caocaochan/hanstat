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
import io.github.caocaochan.hanstat.readerbridge.BookAudioSummary
import io.github.caocaochan.hanstat.readerbridge.HbookImportResult
import io.github.caocaochan.hanstat.readerbridge.HbookInspectInfo
import io.github.caocaochan.hanstat.readerbridge.NativeAudioClip
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import io.github.caocaochan.hanstat.readerbridge.azureClipFilename
import io.github.caocaochan.hanstat.readerbridge.chapterNativeNarration
import io.github.caocaochan.hanstat.readerbridge.chapterSpokenSentences
import io.github.caocaochan.hanstat.readerbridge.exportAudiobookMp3
import io.github.caocaochan.hanstat.readerbridge.exportHbook
import io.github.caocaochan.hanstat.readerbridge.extractMp3Clip
import io.github.caocaochan.hanstat.readerbridge.importHbook
import io.github.caocaochan.hanstat.readerbridge.inspectHbook
import io.github.caocaochan.hanstat.readerbridge.recordAzureProfile
import io.github.caocaochan.hanstat.readerbridge.scanBookAudio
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

internal data class ReadAloudConfig(
    val azureRegion: String = "",
    val azureKey: String = "",
    val voiceZhSimp: String = "zh-CN-XiaoxiaoNeural",
    val voiceZhTrad: String = "zh-TW-HsiaoChenNeural",
    val voiceKo: String = "ko-KR-SunHiNeural",
    val azureRate: Int = 0,
    val azureRateKo: Int = 0,
    val playbackSpeed: Float = 1.0f,
    val playbackSpeedKo: Float = 1.0f,
    val pauseOnLookup: Boolean = true,
    val preferNativeAudio: Boolean = true,
) {
    val hasAzure: Boolean
        get() = validAzureRegion(azureRegion) && azureKey.trim().isNotEmpty()

    fun voiceFor(language: BookLanguage): String = when (language) {
        BookLanguage.Simplified -> voiceZhSimp.ifBlank { "zh-CN-XiaoxiaoNeural" }
        BookLanguage.Traditional -> voiceZhTrad.ifBlank { "zh-TW-HsiaoChenNeural" }
        BookLanguage.Korean -> voiceKo.ifBlank { "ko-KR-SunHiNeural" }
    }

    fun rateFor(language: BookLanguage): Int =
        if (language == BookLanguage.Korean) azureRateKo.coerceIn(-50, 100) else azureRate.coerceIn(-50, 100)

    fun speedFor(language: BookLanguage): Float =
        if (language == BookLanguage.Korean) playbackSpeedKo.coerceIn(0.5f, 2.5f) else playbackSpeed.coerceIn(0.5f, 2.5f)
}

internal fun validAzureRegion(region: String): Boolean {
    val r = region.trim()
    return r.isNotEmpty() && r.length <= 40 && r.all { it in 'a'..'z' || it in '0'..'9' }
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

    /** Build uncompressed (`STORED`) incremental audio pack ZIPs on disk (max [maxPackBytes] each). */
    fun buildAudioPackZips(
        files: List<Pair<String, File>>,
        maxPackBytes: Long = 64L * 1024 * 1024,
    ): List<Pair<CloudAudioPack, File>> {
        stagingDir.mkdirs()
        val outPacks = mutableListOf<Pair<CloudAudioPack, File>>()
        val batch = mutableListOf<Pair<String, File>>()
        var batchBytes = 0L

        fun flushBatch() {
            if (batch.isEmpty()) return
            val tmpZip = File(stagingDir, "pack_${System.nanoTime()}.zip")
            val included = mutableListOf<String>()
            try {
                ZipOutputStream(tmpZip.outputStream().buffered()).use { zos ->
                    zos.setMethod(ZipOutputStream.STORED)
                    val buf = ByteArray(64 * 1024)
                    for ((rel, file) in batch) {
                        if (!file.isFile || file.length() <= 0L) continue
                        val crc = CRC32()
                        file.inputStream().use { ins ->
                            while (true) {
                                val n = ins.read(buf)
                                if (n < 0) break
                                crc.update(buf, 0, n)
                            }
                        }
                        val entry = ZipEntry(rel).apply {
                            method = ZipEntry.STORED
                            size = file.length()
                            compressedSize = file.length()
                            this.crc = crc.value
                        }
                        zos.putNextEntry(entry)
                        file.inputStream().use { ins -> ins.copyTo(zos, 64 * 1024) }
                        zos.closeEntry()
                        included.add(rel)
                    }
                }
                if (included.isEmpty()) {
                    tmpZip.delete()
                    return
                }
                val digest = MessageDigest.getInstance("SHA-256")
                tmpZip.inputStream().use { ins ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = ins.read(buf)
                        if (n < 0) break
                        digest.update(buf, 0, n)
                    }
                }
                val hash16 = digest.digest().toHexString().take(16)
                outPacks.add(CloudAudioPack(hash16, tmpZip.length(), included) to tmpZip)
            } catch (e: Exception) {
                tmpZip.delete()
                throw e
            } finally {
                batch.clear()
                batchBytes = 0L
            }
        }

        for ((rel, file) in files) {
            val len = file.length()
            if (len !in 1L..MaxLanAudioFileBytes) continue
            if (batch.isNotEmpty() && batchBytes + len > maxPackBytes) flushBatch()
            batch.add(rel to file)
            batchBytes += len
        }
        flushBatch()
        return outPacks
    }

    /** Verify SHA-256 prefix of [zipFile] and extract validated missing audio files for [bookId]. */
    fun extractAudioPackZip(bookId: String, expectedHash: String, zipFile: File): Int {
        val digest = MessageDigest.getInstance("SHA-256")
        zipFile.inputStream().use { ins ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = ins.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        val actualHash = digest.digest().toHexString().take(16)
        if (!actualHash.equals(expectedHash, ignoreCase = true)) {
            throw IOException("Downloaded audio pack failed SHA-256 verification.")
        }
        var written = 0
        ZipFile(zipFile).use { zip ->
            val entries = zip.entries()
            while (entries.hasMoreElements()) {
                val entry = entries.nextElement()
                if (entry.isDirectory) continue
                val name = entry.name
                val size = entry.size
                if (!isValidAudioRelPath(name) || size !in 1L..MaxLanAudioFileBytes) continue
                val target = File(bookAudioDir(bookId), name)
                if (target.isFile && target.length() == size) continue
                zip.getInputStream(entry).use { ins ->
                    if (writeSyncedAudioFile(bookId, name, ins, size)) written++
                }
            }
        }
        return written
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
        return ReadAloudConfig(
            azureRegion = prefs.getString("azure_region", "").orEmpty(),
            azureKey = decryptedKey,
            voiceZhSimp = prefs.getString("voice_zh_simp", "zh-CN-XiaoxiaoNeural").orEmpty().ifBlank { "zh-CN-XiaoxiaoNeural" },
            voiceZhTrad = prefs.getString("voice_zh_trad", "zh-TW-HsiaoChenNeural").orEmpty().ifBlank { "zh-TW-HsiaoChenNeural" },
            voiceKo = prefs.getString("voice_ko", "ko-KR-SunHiNeural").orEmpty().ifBlank { "ko-KR-SunHiNeural" },
            azureRate = baseRate,
            azureRateKo = koRate,
            playbackSpeed = baseSpeed,
            playbackSpeedKo = koSpeed,
            pauseOnLookup = prefs.getBoolean("pause_on_lookup", true),
            preferNativeAudio = prefs.getBoolean("prefer_native_audio", true),
        )
    }

    fun saveConfig(config: ReadAloudConfig) {
        val cleanKey = config.azureKey.trim()
        val sealedKey = if (cleanKey.isNotEmpty()) sealAzureKey(cleanKey) else null
        prefs.edit {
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
            putInt("azure_rate", config.azureRate.coerceIn(-50, 100))
            putInt("azure_rate_ko", config.azureRateKo.coerceIn(-50, 100))
            putFloat("playback_speed", config.playbackSpeed.coerceIn(0.5f, 2.5f))
            putFloat("playback_speed_ko", config.playbackSpeedKo.coerceIn(0.5f, 2.5f))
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
        destFile: File,
        config: ReadAloudConfig,
    ): Boolean {
        val clean = sentenceText.trim()
        if (clean.isEmpty()) return false
        val cleanCompact = clean.filterNot { it.isWhitespace() }

        // 1. Prefer native chapter narration (DuChinese / SMIL) when enabled and spine is known.
        if (spine != null && spine >= 0) {
            val extracted = runCatching {
                book.open().use { reader ->
                    if (config.preferNativeAudio) {
                        val native = nativeChapterNarration(reader, spine, book.id)
                        val clips = native?.clips.orEmpty()
                        if (clips.isNotEmpty()) {
                            val exact = clips.firstOrNull { c ->
                                val t = c.text.trim()
                                val tc = t.filterNot { it.isWhitespace() }
                                t == clean || (tc.isNotEmpty() && tc == cleanCompact)
                            }
                            val matchedSpan: Pair<NativeAudioClip, NativeAudioClip>? = if (exact != null) {
                                exact to exact
                            } else {
                                val containing = clips.firstOrNull { c ->
                                    val tc = c.text.filterNot { it.isWhitespace() }
                                    tc.isNotEmpty() && tc.contains(cleanCompact)
                                }
                                if (containing != null) {
                                    containing to containing
                                } else {
                                    val parts = clips.filter { c ->
                                        val tc = c.text.filterNot { it.isWhitespace() }
                                        tc.isNotEmpty() && cleanCompact.contains(tc)
                                    }
                                    if (parts.isNotEmpty() && parts.all { it.audioPath == parts.first().audioPath }) {
                                        parts.first() to parts.last()
                                    } else {
                                        null
                                    }
                                }
                            }
                            if (matchedSpan != null) {
                                val (firstClip, lastClip) = matchedSpan
                                if (firstClip.audioPath.lowercase().endsWith(".mp3")) {
                                    val endMs = lastClip.endMs ?: (lastClip.beginMs + 8_000uL)
                                    if (endMs > firstClip.beginMs) {
                                        val ok = extractMp3Clip(
                                            srcPath = firstClip.audioPath,
                                            startMs = firstClip.beginMs,
                                            endMs = endMs,
                                            destPath = destFile.absolutePath,
                                        )
                                        if (ok) return@use true
                                    }
                                }
                            }
                        }
                    }

                    // 2. Fallback to cached `.hbook` / preferred-profile TTS clip for this sentence.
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
                            f.copyTo(destFile, overwrite = true)
                            return@use true
                        }
                    }
                    false
                }
            }.getOrDefault(false)
            if (extracted) return true
        }

        // 3. Direct lookup against active Azure voice/rate cache (e.g. when spine is unavailable).
        val activeClip = azureClipFile(book.id, config.voiceFor(book.language), config.rateFor(book.language), clean)
        if (activeClip.isFile && activeClip.length() > 64L) {
            activeClip.copyTo(destFile, overwrite = true)
            return true
        }
        return false
    }

    fun exportAudiobook(
        book: ImportedBook,
        destMp3: File?,
        destSrt: File?,
        destVtt: File?,
    ): AudiobookExportResult {
        val dir = bookAudioDir(book.id)
        val preferred = preferredVoiceProfile(book.id)
        return book.open().use { reader ->
            exportAudiobookMp3(
                book = reader,
                title = book.title,
                audioDir = dir.absolutePath,
                preferredProfileId = preferred,
                destMp3Path = destMp3?.absolutePath,
                destSrtPath = destSrt?.absolutePath,
                destVttPath = destVtt?.absolutePath,
            )
        }
    }

    fun clearBookAudio(bookId: String) {
        bookAudioDir(bookId).deleteRecursively()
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
            val arr = JSONArray(body)
            val filtered = JSONArray()
            val parsed = buildList {
                for (i in 0 until arr.length()) {
                    val obj = arr.optJSONObject(i) ?: continue
                    val locale = obj.optString("Locale")
                    val localeName = obj.optString("LocaleName")
                    val voiceType = obj.optString("VoiceType")
                    val status = obj.optString("Status")
                    if ((localeName.startsWith("Chinese") || locale == "ko-KR") &&
                        voiceType.contains("Neural") &&
                        status.equals("GA", ignoreCase = true)
                    ) {
                        val info = AzureVoiceInfo(
                            shortName = obj.optString("ShortName"),
                            displayName = obj.optString("DisplayName"),
                            localName = obj.optString("LocalName"),
                            gender = obj.optString("Gender"),
                            locale = locale,
                        )
                        add(info)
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
                }
            }.sortedWith(compareBy({ localeRank(it.locale) }, { it.shortName }))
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
        val locale = voice.split('-').take(2).joinToString("-").ifBlank { "zh-CN" }
        val escaped = escapeXml(text)
        val inner = if (rate != 0) {
            val sign = if (rate > 0) "+" else ""
            "<prosody rate='$sign$rate%'>$escaped</prosody>"
        } else {
            escaped
        }
        val ssml = "<speak version='1.0' xml:lang='$locale'><voice name='$voice'>$inner</voice></speak>"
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

    companion object {
        private const val AZURE_KEY_ALIAS = "yedu-azure-tts-key"

        private fun localeRank(locale: String): Int = when (locale) {
            "zh-CN" -> 0
            "zh-TW" -> 1
            "zh-HK" -> 2
            "ko-KR" -> 3
            else -> 4
        }

        private fun escapeXml(s: String): String = buildString(s.length + 16) {
            s.forEach { c ->
                when (c) {
                    '&' -> append("&amp;")
                    '<' -> append("&lt;")
                    '>' -> append("&gt;")
                    '"' -> append("&quot;")
                    '\'' -> append("&apos;")
                    else -> append(c)
                }
            }
        }

        fun defaultAzureVoices(): List<AzureVoiceInfo> = listOf(
            AzureVoiceInfo("zh-CN-XiaoxiaoNeural", "Xiaoxiao", "晓晓", "Female", "zh-CN"),
            AzureVoiceInfo("zh-CN-YunxiNeural", "Yunxi", "云希", "Male", "zh-CN"),
            AzureVoiceInfo("zh-CN-YunjianNeural", "Yunjian", "云健", "Male", "zh-CN"),
            AzureVoiceInfo("zh-CN-XiaoyiNeural", "Xiaoyi", "晓伊", "Female", "zh-CN"),
            AzureVoiceInfo("zh-TW-HsiaoChenNeural", "HsiaoChen", "曉臻", "Female", "zh-TW"),
            AzureVoiceInfo("zh-TW-YunJheNeural", "YunJhe", "雲哲", "Male", "zh-TW"),
            AzureVoiceInfo("zh-HK-HiuMaanNeural", "HiuMaan", "曉曼", "Female", "zh-HK"),
            AzureVoiceInfo("ko-KR-SunHiNeural", "SunHi", "선희", "Female", "ko-KR"),
            AzureVoiceInfo("ko-KR-InJoonNeural", "InJoon", "인준", "Male", "ko-KR"),
        )
    }
}
