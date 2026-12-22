package io.github.caocaochan.hanstat

import android.content.Context
import android.util.LruCache
import io.github.caocaochan.hanstat.readerbridge.DictInfo
import io.github.caocaochan.hanstat.readerbridge.DictLookupGroup
import io.github.caocaochan.hanstat.readerbridge.DictionaryEngine
import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.GlossRef
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import io.github.caocaochan.hanstat.readerbridge.ankiHarmonicRank
import io.github.caocaochan.hanstat.readerbridge.dictDefaultSpecs
import io.github.caocaochan.hanstat.readerbridge.dictIsRevisionNewer
import io.github.caocaochan.hanstat.readerbridge.dictParseRemoteIndex
import java.io.File
import java.io.InputStream

internal data class InstalledDictionary(
    val id: String,
    val title: String,
    val revision: String,
    val author: String,
    val sourceLanguage: String,
    val enabled: Boolean,
    val position: Int,
    val termCount: Int,
    val freqCount: Int,
    val maxLen: Int,
    val bytes: Long = 0L,
    val indexUrl: String = "",
    val downloadUrl: String = "",
    val ipaCount: Int = 0,
    val pitchCount: Int = 0,
    val kanjiCount: Int = 0,
    val collapsed: Boolean = false,
    val effectiveLanguage: String = "",
    val languageOverride: String = "",
    val kindLabel: String = "",
) {
    val isUpdatable: Boolean
        get() = indexUrl.startsWith("https://")

    val isPronunciationDict: Boolean
        get() = ipaCount > 0 || (termCount == 0 && freqCount > 0 &&
            (title.contains("pronunciation", ignoreCase = true) ||
                title.contains("ipa", ignoreCase = true) ||
                title.contains("발음")))

    val languageLabel: String
        get() = effectiveLanguage.ifBlank {
            when {
                sourceLanguage.equals("ko", ignoreCase = true) -> "Korean"
                sourceLanguage.startsWith("zh", ignoreCase = true) -> "Chinese"
                sourceLanguage.equals("ja", ignoreCase = true) -> "Japanese"
                sourceLanguage.equals("en", ignoreCase = true) -> "English"
                sourceLanguage.equals("de", ignoreCase = true) -> "German"
                sourceLanguage.equals("fr", ignoreCase = true) -> "French"
                sourceLanguage.equals("es", ignoreCase = true) -> "Spanish"
                sourceLanguage.isNotBlank() -> sourceLanguage
                else -> "Chinese"
            }
        }
}

internal data class DictionaryUpdateInfo(
    val dictId: String,
    val remoteRevision: String,
    val downloadUrl: String,
)

/** Compares two Yomitan dictionary revision strings via `hanstat_dict::revision::is_newer`. */
internal fun isDictionaryRevisionNewer(installedRev: String, remoteRev: String): Boolean =
    dictIsRevisionNewer(installedRev, remoteRev)

/** Fetches a dictionary's remote `index.json` over HTTPS and returns update info if a newer revision exists. */
internal fun checkDictionaryUpdate(dict: InstalledDictionary): DictionaryUpdateInfo? {
    if (!dict.isUpdatable) return null
    var url = dict.indexUrl
    var redirects = 0
    while (true) {
        if (!url.startsWith("https://")) return null
        val conn = (java.net.URL(url).openConnection() as java.net.HttpURLConnection).apply {
            connectTimeout = 10_000
            readTimeout = 15_000
            instanceFollowRedirects = false
            setRequestProperty("User-Agent", "Yedu-Android")
        }
        try {
            val code = conn.responseCode
            if (code in 301..308 && redirects < 4) {
                val loc = conn.getHeaderField("Location") ?: return null
                url = java.net.URL(java.net.URL(url), loc).toString()
                redirects++
                continue
            }
            if (code !in 200..299) return null
            val bytes = conn.inputStream.use { input ->
                val out = java.io.ByteArrayOutputStream()
                val buf = ByteArray(8192)
                var total = 0
                while (true) {
                    val r = input.read(buf)
                    if (r < 0) break
                    total += r
                    if (total > 256 * 1024) return null
                    out.write(buf, 0, r)
                }
                out.toByteArray()
            }
            val parsed = runCatching {
                dictParseRemoteIndex(bytes.toString(Charsets.UTF_8), httpsOnly = true)
            }.getOrNull() ?: return null
            val remoteRev = parsed.revision
            val dlUrl = parsed.downloadUrl?.takeIf { it.isNotBlank() } ?: dict.downloadUrl
            if (!dlUrl.startsWith("https://")) return null
            if (!isDictionaryRevisionNewer(dict.revision, remoteRev)) return null
            return DictionaryUpdateInfo(dict.id, remoteRev, dlUrl)
        } finally {
            conn.disconnect()
        }
    }
}

/** One-click starter dictionaries matching desktop `src/dict/jobs.rs`. */
internal data class DefaultDictionarySpec(
    val id: String,
    val title: String,
    val languageLabel: String,
    val subtitle: String,
    val url: String,
    val matchTokens: List<String>,
)

internal val DefaultDictionaries: List<DefaultDictionarySpec> by lazy {
    dictDefaultSpecs().map { spec ->
        DefaultDictionarySpec(
            id = spec.id,
            title = spec.title,
            languageLabel = spec.languageLabel,
            subtitle = spec.subtitle,
            url = spec.url,
            matchTokens = spec.matchTokens,
        )
    }
}

internal fun isDefaultDictionaryInstalled(
    spec: DefaultDictionarySpec,
    installed: List<InstalledDictionary>,
): Boolean = installed.any { dict ->
    val lower = dict.title.lowercase()
    spec.matchTokens.any { token -> lower.contains(token) }
}

internal data class DictionarySense(
    val dictionaryId: String,
    val dictionaryTitle: String,
    val reading: String,
    val tags: String,
    /** Plain lines, for Anki and text uses. */
    val glosses: List<String>,
    val score: Int,
    /** The glossary with its look, for the popup. */
    val lines: List<GlossLine> = emptyList(),
    /** All of [lines], when the lookup sent only some: past the popup's first senses, or closed folds. */
    val loadLines: (() -> List<GlossLine>)? = null,
    /** Pre-rendered Anki-safe structured-content HTML. */
    val ankiHtml: String = "",
)

internal data class DictionaryFreqBadge(
    val dictionaryTitle: String,
    val display: String,
    val value: Int,
)

/** Give each dictionary one vote via `hanstat_reading_core::anki_template::harmonic_rank`. */
internal fun List<DictionaryFreqBadge>.harmonicRank(): Int? {
    val grouped = groupBy { it.dictionaryTitle }.values.map { list -> list.map { it.value.toLong() } }
    return ankiHarmonicRank(grouped)?.toInt()
}

internal data class DictionaryKanjiEntry(
    val character: String,
    val dictionaryTitle: String,
    val onyomi: List<String>,
    val kunyomi: List<String>,
    val tags: List<String>,
    val meanings: List<String>,
    val stats: List<String>,
)

internal data class DictionaryLookupGroup(
    val term: String,
    /** Korean: endings taken off and irregular changes undone, outermost first. */
    val trace: List<String> = emptyList(),
    val matchedLength: Int,
    val readings: List<String>,
    val freqs: List<DictionaryFreqBadge>,
    val senses: List<DictionarySense>,
    /** The book's word, which no dictionary has whole (desktop `Group::unlisted`). */
    val unlisted: Boolean = false,
    /** Its other written forms (Traditional / Simplified) the dictionaries name. */
    val forms: List<String> = emptyList(),
    /** IPA / pronunciation transcriptions from enabled pronunciation dictionaries. */
    val pronunciations: List<String> = emptyList(),
    /** Japanese pitch accents: downstep positions (0: 平板). */
    val pitch: List<Int> = emptyList(),
    /** Kanji dictionary entries for characters in [term]. */
    val kanji: List<DictionaryKanjiEntry> = emptyList(),
    /** German/French grammatical gender: `"m"`, `"f"`, `"n"`, or `""`. */
    val gender: String = "",
    /** Additional UTF-16 `(start, end)` highlight spans in the source paragraph (e.g. German split verb). */
    val extraSpansUtf16: List<Int> = emptyList(),
    /**
     * What the word is marked known, saved and counted as (desktop `Group::marked_as`): its
     * dictionary form, or in Chinese the text of the book.
     */
    val vocabWord: String = term,
    /** The form the text has, marked instead where every form counts apart. */
    val form: String = vocabWord,
    /** The word as the text writes it: what is made a name. */
    val written: String = term,
) {
    /** What the known mark is about, by "Count every form of a known word as known". */
    fun knownWord(matchWordForms: Boolean): String = if (matchWordForms) vocabWord else form
}

internal class YomitanDictionaryStore(
    context: Context,
    dirName: String = "dictionaries",
) : AutoCloseable {
    private val appContext = context.applicationContext
    private val prefs = appContext.getSharedPreferences("dict_prefs", Context.MODE_PRIVATE)
    private val rootDir = File(appContext.filesDir, dirName)
    private val lock = Any()
    private var engine: DictionaryEngine? = null
    /** The open book's language for the engine ("zh", "ko", "ja"). */
    private var bookLanguage = "zh"
    private var freqSortDictId: String? = null
    private val lookupCache = LruCache<String, List<DictionaryLookupGroup>>(if (BuildConfig.EREADER_BUILD) 64 else 128)
    private val linesCache = LruCache<GlossRef, List<GlossLine>>(if (BuildConfig.EREADER_BUILD) 128 else 256)

    fun loadAutoCheckUpdates(): Boolean = prefs.getBoolean("auto_check_updates", false)

    fun saveAutoCheckUpdates(enabled: Boolean) {
        prefs.edit().putBoolean("auto_check_updates", enabled).apply()
    }

    fun lastAutoCheckMs(): Long = prefs.getLong("last_auto_check_ms", 0L)

    fun markAutoCheckedNow(nowMs: Long = System.currentTimeMillis()) {
        prefs.edit().putLong("last_auto_check_ms", nowMs).apply()
    }

    internal fun openEngine(): DictionaryEngine {
        synchronized(lock) {
            engine?.let { return it }
            // Off the main thread: the first open after an update also moves
            // dictionaries imported by older releases into the shared store.
            return DictionaryEngine.open(rootDir.path).also { opened ->
                opened.setBookLanguage(bookLanguage)
                freqSortDictId?.let { opened.setFreqSort(it) }
                engine = opened
            }
        }
    }

    /** Sort lookup groups by frequency dictionary [dictId] inside Rust before truncating to 6 groups. */
    fun setFreqSort(dictId: String?) {
        val clean = dictId?.trim()?.takeIf { it.isNotEmpty() }
        synchronized(lock) {
            if (clean == freqSortDictId) return
            freqSortDictId = clean
            engine?.setFreqSort(clean)
        }
        clearCache()
    }

    fun setCollapsed(id: String, collapsed: Boolean): List<InstalledDictionary> =
        openEngine().setCollapsed(id, collapsed).map { it.toModel() }

    fun setLanguage(id: String, code: String?): List<InstalledDictionary> {
        clearCache()
        return openEngine().setLanguage(id, code).map { it.toModel() }
    }

    /**
     * The open book's language: kanji are looked up as Japanese in a
     * Japanese book and as Chinese otherwise. Lookups cached for another
     * language are dropped.
     */
    fun setBookLanguage(code: String) {
        synchronized(lock) {
            if (code == bookLanguage) return
            bookLanguage = code
            engine?.setBookLanguage(code)
        }
        clearCache()
    }

    fun bookLanguageIs(code: String): Boolean = synchronized(lock) { bookLanguage == code }

    private fun clearCache() {
        synchronized(lookupCache) { lookupCache.evictAll() }
        synchronized(linesCache) { linesCache.evictAll() }
    }

    /** Enabled frequency dictionaries of one language, and one of them as a list file. */
    fun rankLists(lang: String) = list().filter {
        it.enabled && it.freqCount > 0 && it.ipaCount == 0 && it.pitchCount == 0 && it.effectiveLanguage == lang
    }
    fun rankList(id: String) = openEngine().rankList(id)

    fun list(): List<InstalledDictionary> = openEngine().list().map { it.toModel() }

    fun setEnabled(id: String, enabled: Boolean): List<InstalledDictionary> {
        clearCache()
        return openEngine().setEnabled(id, enabled).map { it.toModel() }
    }

    fun move(id: String, delta: Int): List<InstalledDictionary> {
        clearCache()
        return openEngine().moveDictionary(id, delta).map { it.toModel() }
    }

    fun remove(id: String): List<InstalledDictionary> {
        clearCache()
        return openEngine().remove(id).map { it.toModel() }
    }

    fun applySyncedConfig(orderedTitles: List<String>, enabledTitles: List<String>?): List<InstalledDictionary> {
        clearCache()
        return openEngine().applySyncedConfig(orderedTitles, enabledTitles).map { it.toModel() }
    }

    fun importZip(stream: InputStream): InstalledDictionary {
        val temp = File.createTempFile("yomitan-import-", ".zip", appContext.cacheDir)
        try {
            temp.outputStream().buffered(256 * 1024).use { out ->
                stream.copyTo(out, 256 * 1024)
            }
            return importZipFile(temp)
        } finally {
            temp.delete()
        }
    }

    fun importZipFd(fd: Int): InstalledDictionary {
        clearCache()
        return openEngine().importZipFd(fd).toModel()
    }

    fun importZipFile(zipFile: File): InstalledDictionary {
        clearCache()
        return openEngine().importZip(zipFile.path).toModel()
    }

    /** A new revision of dictionary [id]: keeps its id, place in the order and on/off state. */
    fun updateZipFile(zipFile: File, id: String): InstalledDictionary {
        clearCache()
        return openEngine().updateZip(zipFile.path, id).toModel()
    }

    fun cachedLookup(rawText: String): List<DictionaryLookupGroup>? {
        val key = rawText.trim()
        if (key.isEmpty()) return emptyList()
        return synchronized(lookupCache) { lookupCache.get(key) }
    }

    /**
     * Look up [rawText]. With [matcher] (the reader's word cut), Chinese
     * words written apart (说了梦话) and doubled forms (高高兴兴) are found
     * too, as on the desktop.
     */
    fun lookup(rawText: String, matcher: VocabMatcher? = null): List<DictionaryLookupGroup> {
        val key = rawText.trim()
        if (key.isEmpty()) return emptyList()
        synchronized(lookupCache) {
            lookupCache.get(key)?.let { return it }
        }
        val engine = openEngine()
        val raw = if (matcher == null) engine.lookup(key) else engine.lookupInBook(key, matcher)
        val results = raw.map { it.toModel() }
        synchronized(lookupCache) { lookupCache.put(key, results) }
        return results
    }

    /** Context-aware lookup at [utf16Offset] inside full [paragraph] (Latin, Japanese Sudachi, Korean Kiwi). */
    fun lookupInParagraphContext(
        paragraph: String,
        utf16Offset: Int,
        language: BookLanguage,
        matcher: VocabMatcher? = null,
    ): List<DictionaryLookupGroup> {
        if (paragraph.isEmpty()) return emptyList()
        val cacheKey = "ctx:${language.dictCode}@$utf16Offset:$paragraph"
        synchronized(lookupCache) {
            lookupCache.get(cacheKey)?.let { return it }
        }
        val raw = openEngine().lookupInParagraphContext(
            paragraph,
            utf16Offset.coerceAtLeast(0).toUInt(),
            language.dictCode,
            matcher,
        )
        val results = raw.map { it.toModel() }
        synchronized(lookupCache) { lookupCache.put(cacheKey, results) }
        return results
    }

    /** Context-aware EN/DE/FR lookup at [utf16Offset] inside [paragraph] (separable verbs, compounds, MWEs). */
    fun lookupLatinInContext(
        paragraph: String,
        utf16Offset: Int,
        language: BookLanguage,
    ): List<DictionaryLookupGroup> {
        if (!language.isLatin || paragraph.isEmpty()) return emptyList()
        val cacheKey = "${language.dictCode}@$utf16Offset:$paragraph"
        synchronized(lookupCache) {
            lookupCache.get(cacheKey)?.let { return it }
        }
        val raw = openEngine().lookupLatinInContext(paragraph, utf16Offset.coerceAtLeast(0).toUInt(), language.dictCode)
        val results = raw.map { it.toModel() }
        synchronized(lookupCache) { lookupCache.put(cacheKey, results) }
        return results
    }

    /** Context-aware nested popup lookup supporting European languages and bilingual gloss fallback. */
    fun lookupInPopup(
        request: NestedLookupRequest,
        primaryLanguage: BookLanguage,
    ): PopupLookupResult {
        if (request.text.isEmpty()) return PopupLookupResult(emptyList(), primaryLanguage)
        val raw = openEngine().lookupInPopup(
            text = request.text,
            utf16Offset = request.utf16Offset.coerceAtLeast(0).toUInt(),
            primaryLangCode = primaryLanguage.dictCode,
            sourceDictId = request.sourceDictId,
            isExplicitLink = request.isExplicitLink,
            isExampleLine = request.isExampleLine,
        )
        val resolvedLang = if (raw.resolvedLang == "zh" && primaryLanguage.isChinese) {
            primaryLanguage
        } else {
            BookLanguage.fromTag(raw.resolvedLang)
        }
        return PopupLookupResult(raw.groups.map { it.toModel() }, resolvedLang)
    }

    /** The styled lines of a sense the lookup left for later (about 0.1–0.5 ms). */
    fun glossLines(ref: GlossRef): List<GlossLine> {
        synchronized(linesCache) { linesCache.get(ref)?.let { return it } }
        val lines = runCatching { openEngine().glossLines(ref) }.getOrDefault(emptyList())
        synchronized(linesCache) { linesCache.put(ref, lines) }
        return lines
    }

    fun reload() {
        close()
    }

    override fun close() {
        clearCache()
        synchronized(lock) {
            engine?.destroy()
            engine = null
        }
    }

    private fun DictInfo.toModel() = InstalledDictionary(
        id = id,
        title = title,
        revision = revision,
        author = author,
        sourceLanguage = sourceLanguage,
        indexUrl = indexUrl,
        downloadUrl = downloadUrl,
        enabled = enabled,
        position = position.toInt(),
        termCount = termCount.toInt(),
        freqCount = freqCount.toInt(),
        maxLen = maxLen.toInt(),
        bytes = bytes.toLong(),
        ipaCount = ipaCount.toInt(),
        pitchCount = pitchCount.toInt(),
        kanjiCount = kanjiCount.toInt(),
        collapsed = collapsed,
        effectiveLanguage = effectiveLanguage,
        languageOverride = languageOverride,
        kindLabel = kindLabel,
    )

    private fun DictLookupGroup.toModel() = DictionaryLookupGroup(
        term = term,
        trace = trace,
        matchedLength = matchedLength.toInt(),
        readings = readings,
        freqs = freqs.map { DictionaryFreqBadge(it.dictionaryTitle, it.display, it.value) },
        senses = senses.map {
            DictionarySense(
                it.dictionaryId, it.dictionaryTitle, it.reading, it.tags, it.glosses, it.score, it.lines,
                it.deferred?.let { ref -> { glossLines(ref) } },
                ankiHtml = it.ankiHtml,
            )
        },
        forms = forms,
        pronunciations = pronunciations,
        pitch = pitch.map { it.toInt() },
        kanji = kanji.map { k ->
            DictionaryKanjiEntry(
                character = k.character,
                dictionaryTitle = k.dictionaryTitle,
                onyomi = k.onyomi,
                kunyomi = k.kunyomi,
                tags = k.tags,
                meanings = k.meanings,
                stats = k.stats,
            )
        },
        gender = gender,
        extraSpansUtf16 = extraSpansUtf16.map { it.toInt() },
        unlisted = unlisted,
        vocabWord = vocabWord,
        form = form,
        written = written,
    )
}

/**
 * Streams pre-compiled `hanstat_dict` v1 dictionary directories (`meta.json`,
 * `gloss.bin`, …) to and from `.zip` archives for opt-in LAN and Dropbox sync,
 * without ever loading raw Yomitan JSONs into memory.
 */
internal object DictBundleSyncHelper {
    private const val FORMAT_VERSION = 1

    fun isSafeFileName(name: String): Boolean =
        name.isNotEmpty() && name.length <= 180 && !name.startsWith('.') &&
            '/' !in name && '\\' !in name && ".." !in name &&
            name.none(Char::isISOControl)

    fun dictBundleSlug(title: String): String {
        val digest = java.security.MessageDigest.getInstance("SHA-256")
            .digest(title.trim().toByteArray(Charsets.UTF_8))
        val sb = StringBuilder(20)
        for (i in 0 until 8) {
            sb.append(String.format(java.util.Locale.US, "%02x", digest[i].toInt() and 0xFF))
        }
        sb.append(".zip")
        return sb.toString()
    }

    fun collectLocalBundles(dictRoot: File): Map<String, File> {
        val out = linkedMapOf<String, File>()
        val manifestFile = File(dictRoot, "dictionaries.json")
        val ids = mutableListOf<String>()
        if (manifestFile.isFile) {
            runCatching {
                val arr = org.json.JSONObject(manifestFile.readText(Charsets.UTF_8)).optJSONArray("dicts")
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val id = arr.optJSONObject(i)?.optString("id")?.trim().orEmpty()
                        if (id.isNotEmpty() && isSafeFileName(id)) ids.add(id)
                    }
                }
            }
        }
        for (id in ids) {
            val dir = File(dictRoot, id)
            val metaFile = File(dir, "meta.json")
            if (!metaFile.isFile) continue
            val title = runCatching {
                val obj = org.json.JSONObject(metaFile.readText(Charsets.UTF_8))
                if (obj.optInt("version", 0) == FORMAT_VERSION) obj.optString("title", "").trim() else ""
            }.getOrDefault("")
            if (title.isNotEmpty()) {
                out.putIfAbsent(dictBundleSlug(title), dir)
            }
        }
        return out
    }

    fun packBundleZip(dir: File, destZip: File, maxBytes: Long): Long? {
        destZip.parentFile?.mkdirs()
        val tmp = File(destZip.parentFile, ".tmp-${destZip.name}")
        return try {
            var total = 0L
            java.util.zip.ZipOutputStream(tmp.outputStream().buffered(64 * 1024)).use { zos ->
                zos.setLevel(java.util.zip.Deflater.NO_COMPRESSION)
                val files = dir.listFiles()?.filter { it.isFile && isSafeFileName(it.name) }
                    ?.sortedBy { it.name }.orEmpty()
                val buf = ByteArray(64 * 1024)
                for (f in files) {
                    total += f.length()
                    if (total > maxBytes) {
                        tmp.delete()
                        return null
                    }
                    zos.putNextEntry(java.util.zip.ZipEntry(f.name))
                    f.inputStream().use { input ->
                        while (true) {
                            val r = input.read(buf)
                            if (r < 0) break
                            zos.write(buf, 0, r)
                        }
                    }
                    zos.closeEntry()
                }
            }
            val zipLen = tmp.length()
            if (zipLen !in 1L..maxBytes) {
                tmp.delete()
                return null
            }
            if (!tmp.renameTo(destZip)) {
                tmp.copyTo(destZip, overwrite = true)
                tmp.delete()
            }
            destZip.length()
        } catch (_: Exception) {
            tmp.delete()
            null
        }
    }

    fun installBundleZip(dictRoot: File, zipFile: File, maxBytes: Long): Boolean {
        val localTitles = collectLocalBundles(dictRoot).values.mapNotNull { dir ->
            runCatching {
                org.json.JSONObject(File(dir, "meta.json").readText(Charsets.UTF_8))
                    .optString("title", "").trim().lowercase()
            }.getOrNull()?.takeIf { it.isNotEmpty() }
        }.toHashSet()

        return java.util.zip.ZipFile(zipFile).use { zf ->
            val metaEntry = zf.getEntry("meta.json") ?: return false
            if (metaEntry.size > 4L * 1024 * 1024) return false
            val metaText = zf.getInputStream(metaEntry).use { it.readBytes().toString(Charsets.UTF_8) }
            val metaObj = runCatching { org.json.JSONObject(metaText) }.getOrNull() ?: return false
            val version = metaObj.optInt("version", 0)
            val title = metaObj.optString("title", "").trim()
            if (version != FORMAT_VERSION || title.isEmpty() || title.lowercase() in localTitles) {
                return false
            }
            dictRoot.mkdirs()
            val id = java.util.UUID.randomUUID().toString().replace("-", "").take(16)
            val tmpDir = File(dictRoot, ".tmp-$id")
            tmpDir.deleteRecursively()
            tmpDir.mkdirs()
            val finalDir = File(dictRoot, id)
            try {
                var unpacked = 0L
                val buf = ByteArray(64 * 1024)
                val entries = zf.entries()
                while (entries.hasMoreElements()) {
                    val entry = entries.nextElement()
                    if (entry.isDirectory || !isSafeFileName(entry.name)) continue
                    val outFile = File(tmpDir, entry.name)
                    zf.getInputStream(entry).use { input ->
                        outFile.outputStream().buffered(64 * 1024).use { out ->
                            while (true) {
                                val r = input.read(buf)
                                if (r < 0) break
                                unpacked += r
                                if (unpacked > maxBytes) {
                                    throw java.io.IOException("Dictionary bundle exceeds transfer size limit")
                                }
                                out.write(buf, 0, r)
                            }
                        }
                    }
                }
                if (!File(tmpDir, "meta.json").isFile || !tmpDir.renameTo(finalDir)) {
                    tmpDir.deleteRecursively()
                    return false
                }
                appendToManifest(dictRoot, id)
                true
            } catch (_: Exception) {
                tmpDir.deleteRecursively()
                false
            }
        }
    }

    private fun appendToManifest(dictRoot: File, id: String) {
        val manifestFile = File(dictRoot, "dictionaries.json")
        val rootObj = if (manifestFile.isFile) {
            runCatching { org.json.JSONObject(manifestFile.readText(Charsets.UTF_8)) }
                .getOrElse { org.json.JSONObject() }
        } else {
            org.json.JSONObject()
        }
        val dicts = rootObj.optJSONArray("dicts") ?: org.json.JSONArray().also { rootObj.put("dicts", it) }
        var exists = false
        for (i in 0 until dicts.length()) {
            if (dicts.optJSONObject(i)?.optString("id") == id) {
                exists = true
                break
            }
        }
        if (!exists) {
            dicts.put(
                org.json.JSONObject()
                    .put("id", id)
                    .put("enabled", true)
                    .put("collapsed", false),
            )
        }
        val tmp = File(dictRoot, "dictionaries.tmp")
        tmp.writeText(rootObj.toString(2), Charsets.UTF_8)
        if (!tmp.renameTo(manifestFile)) {
            tmp.copyTo(manifestFile, overwrite = true)
            tmp.delete()
        }
    }
}
