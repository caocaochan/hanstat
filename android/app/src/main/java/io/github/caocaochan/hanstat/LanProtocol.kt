package io.github.caocaochan.hanstat

import android.net.Uri
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.IOException
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import org.json.JSONArray
import org.json.JSONObject

internal const val LanVersion = 1
internal const val LanDefaultPersistentPort = 41835
internal const val LanDefaultPairingPort = 41836
internal const val LanMdnsServiceType = "_yedu._tcp."
internal const val LanMdnsPairServiceType = "_yedu-pair._tcp."
internal const val MaxLanFrame = 16 * 1024 * 1024
internal const val MaxLanBooks = 500
internal const val MaxLanSavedItemsPerBook = 2_000
internal const val MaxLanSessions = 5_000
internal const val MaxLanDictionaries = 200
internal const val MaxLanVocabWords = 25_000
internal const val MaxLanVocabLists = 50
internal const val MaxLanReadBooks = 5_000
internal const val MaxLanReadWords = 500_000
internal const val MaxLanLookups = 100_000
internal const val MaxLanCustomColumns = 64
internal const val MaxLanCustomColumnBooks = 5_000
internal const val MaxLanPlaceHistory = 32
internal const val MaxLanAudioFilesPerBook = 10_000
internal const val MaxLanAudioFileBytes = 64L * 1024 * 1024
internal const val MaxLanLastingTalesLinks = 5_000
internal const val MaxLanTombstones = 5_000
private val Digest = Regex("[0-9a-f]{64}")
private val VoiceDigest = Regex("[0-9a-f]{32}")
private val Hex16 = Regex("[0-9a-f]{16}")
private val HexColor = Regex("#[0-9a-fA-F]{6}")

internal fun lanPersistentAuthMessage(
    action: String,
    peerId: String,
    desktopId: String,
    timestamp: Long,
    nonce: String,
): String = "yedu-lan-v$LanVersion|$action|$peerId|$desktopId|$timestamp|$nonce"

internal fun hmacSha256Hex(secret: String, message: String): String {
    val mac = Mac.getInstance("HmacSHA256")
    mac.init(SecretKeySpec(secret.toByteArray(Charsets.UTF_8), "HmacSHA256"))
    return mac.doFinal(message.toByteArray(Charsets.UTF_8)).toHexString()
}

internal class LanCode(val host: String, val port: Int, val pin: ByteArray, val token: String) {
    companion object {
        fun parse(text: String): LanCode {
            val uri = Uri.parse(text.trim())
            if (uri.scheme != "yedu" || uri.encodedAuthority != "pair" || !uri.path.isNullOrEmpty() || uri.fragment != null) {
                throw IOException("This is not a Yedu pairing code.")
            }
            fun parameter(key: String) = uri.getQueryParameters(key).singleOrNull() ?: throw IOException("The pairing code is incomplete.")
            if (parameter("v").toIntOrNull() != LanVersion) throw IOException("The desktop uses a different sync version.")
            val digits = parameter("host").split('.')
            val ip = digits.mapNotNull { it.toIntOrNull()?.takeIf { n -> n in 0..255 && n.toString() == it } }
            if (ip.size != 4 || !(ip[0] == 10 || ip[0] == 172 && ip[1] in 16..31 ||
                    ip[0] == 192 && ip[1] == 168 || ip[0] == 169 && ip[1] == 254)) {
                throw IOException("Pairing requires a local IPv4 address.")
            }
            val port = parameter("port").toIntOrNull()?.takeIf { it in 1..65535 }
                ?: throw IOException("The pairing port is invalid.")
            val pin = parameter("cert").takeIf(Digest::matches) ?: throw IOException("The desktop certificate fingerprint is invalid.")
            val token = parameter("token").takeIf(Digest::matches) ?: throw IOException("The pairing token is invalid.")
            val expires = parameter("expires").toLongOrNull() ?: throw IOException("The expiry time is missing.")
            if (expires <= System.currentTimeMillis() / 1000) throw IOException("Pairing code expired. Show a new code on desktop.")
            return LanCode(ip.joinToString("."), port, pin.hexToByteArray(), token)
        }
    }
}

internal data class LanPassage(val encoding: String?, val chapter: String, val excerpt: String) {
    fun json() = JSONObject().put("encoding", encoding ?: JSONObject.NULL).put("chapter", chapter).put("excerpt", excerpt)
}

internal data class LanPlace(
    val position: SourcePosition,
    val revision: String,
    val base: String?,
    val passage: LanPassage? = null,
    val history: List<String> = emptyList(),
    val updatedAt: Long = 0L,
) {
    fun hasAncestor(rev: String): Boolean = base == rev || history.contains(rev)

    fun json() = JSONObject()
        .put("locator", JSONObject().put("spine", position.spine.toLong()).put("source", position.source.toLong()))
        .put("revision", revision)
        .put("base", base ?: JSONObject.NULL)
        .put("passage", passage?.json() ?: JSONObject.NULL)
        .apply {
            if (history.isNotEmpty()) put("history", JSONArray(history))
            if (updatedAt > 0L) put("updated_at", updatedAt)
        }
}

internal enum class LanPlaceChange { Apply, Same, Older, Conflict }

internal fun comparePlaces(local: LanPlace?, incoming: LanPlace): LanPlaceChange = when {
    local == null -> LanPlaceChange.Apply
    local.position == incoming.position -> LanPlaceChange.Same
    local.revision == incoming.revision -> LanPlaceChange.Conflict
    incoming.hasAncestor(local.revision) -> LanPlaceChange.Apply
    local.hasAncestor(incoming.revision) -> LanPlaceChange.Older
    else -> LanPlaceChange.Conflict
}

internal data class LanShelfMeta(
    val title: String? = null,
    val series: String? = null,
    val seriesIndexTenths: Int? = null,
    val read: Boolean? = null,
    /** The reader's 简/繁 switch and when it changed; the newest wins. */
    val script: ScriptMark? = null,
) {
    fun json(): JSONObject = JSONObject()
        .put("title", title ?: JSONObject.NULL)
        .put("series", series ?: JSONObject.NULL)
        .put("series_index_tenths", seriesIndexTenths ?: JSONObject.NULL)
        .put("read", read ?: JSONObject.NULL)
        .also { o -> script?.let { o.put("script", JSONObject().put("shown", it.shown).put("at", it.at)) } }
}

internal data class LanDirectionSettings(
    val vertical: Boolean,
    val spread: Boolean,
    val continuousScroll: Boolean = false,
) {
    fun json(): JSONObject = JSONObject()
        .put("vertical", vertical)
        .put("spread", spread)
        .put("continuous_scroll", continuousScroll)
}

internal data class LanTypographySettings(
    val sansDefault: Boolean,
    val fontSize: Int,
    val lineSpacingHundredths: Int,
    val paragraphSpacingHundredths: Int? = null,
    val marginsHundredths: Int,
) {
    fun json(): JSONObject = JSONObject()
        .put("sans_default", sansDefault)
        .put("font_size", fontSize)
        .put("line_spacing_hundredths", lineSpacingHundredths)
        .put("paragraph_spacing_hundredths", paragraphSpacingHundredths ?: JSONObject.NULL)
        .put("margins_hundredths", marginsHundredths)
}

internal data class LanThemeSettings(
    val id: String,
    val dark: Boolean,
    val paper: String,
    val ink: String,
) {
    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("dark", dark)
        .put("paper", paper)
        .put("ink", ink)
}

internal data class LanDictionaryConfig(
    val orderedTitles: List<String> = emptyList(),
    val enabledTitles: List<String> = emptyList(),
) {
    fun json(): JSONObject = JSONObject()
        .put("ordered_titles", JSONArray(orderedTitles))
        .put("enabled_titles", JSONArray(enabledTitles))
}

internal data class LanVocabularyListSync(
    val name: String,
    val korean: Boolean = false,
    val words: List<String> = emptyList(),
) {
    fun json(): JSONObject = JSONObject()
        .put("name", name)
        .put("korean", korean)
        .put("words", JSONArray(words))
}

internal data class LanVocabularyConfig(
    val hsk2025: List<Int> = emptyList(),
    val hsk2021: List<Int> = emptyList(),
    val hsk2: List<Int> = emptyList(),
    val tocfl: List<Int> = emptyList(),
    val koreanLevels: List<Int> = emptyList(),
    val markedZh: List<String> = emptyList(),
    val unknownZh: List<String> = emptyList(),
    val namesZh: List<String> = emptyList(),
    val markedKo: List<String> = emptyList(),
    val unknownKo: List<String> = emptyList(),
    val namesKo: List<String> = emptyList(),
    val lists: List<LanVocabularyListSync> = emptyList(),
    /** Books marked read (desktop `known::ReadBook`); merged by id, the later mark wins. */
    val readBooks: List<LanReadBook> = emptyList(),
    val takenBackZh: List<String> = emptyList(),
    val takenBackKo: List<String> = emptyList(),
    /** Popup lookup counts; merged per word (larger count, earliest first, latest last). */
    val lookups: List<LanLookup> = emptyList(),
) {
    val any: Boolean
        get() = hsk2025.isNotEmpty() || hsk2021.isNotEmpty() || hsk2.isNotEmpty() ||
            tocfl.isNotEmpty() || koreanLevels.isNotEmpty() || markedZh.isNotEmpty() ||
            unknownZh.isNotEmpty() || namesZh.isNotEmpty() || markedKo.isNotEmpty() ||
            unknownKo.isNotEmpty() || namesKo.isNotEmpty() || lists.isNotEmpty() ||
            readBooks.isNotEmpty() || takenBackZh.isNotEmpty() || takenBackKo.isNotEmpty() ||
            lookups.isNotEmpty()

    fun json(): JSONObject = JSONObject()
        .put("hsk2025", JSONArray(hsk2025))
        .put("hsk2021", JSONArray(hsk2021))
        .put("hsk2", JSONArray(hsk2))
        .put("tocfl", JSONArray(tocfl))
        .put("korean_levels", JSONArray(koreanLevels))
        .put("marked_zh", JSONArray(markedZh))
        .put("unknown_zh", JSONArray(unknownZh))
        .put("names_zh", JSONArray(namesZh))
        .put("marked_ko", JSONArray(markedKo))
        .put("unknown_ko", JSONArray(unknownKo))
        .put("names_ko", JSONArray(namesKo))
        .put("lists", JSONArray(lists.map(LanVocabularyListSync::json)))
        .put("read_books", JSONArray(readBooks.map(LanReadBook::json)))
        .put("taken_back_zh", JSONArray(takenBackZh))
        .put("taken_back_ko", JSONArray(takenBackKo))
        .put("lookups", JSONArray(lookups.map(LanLookup::json)))
}

/** Wire form of [ReadBookRecord] (desktop `lan::ReadBookSync`): `read` in Unix seconds, dates as epoch days. */
internal data class LanReadBook(
    val id: String,
    val korean: Boolean,
    val title: String,
    val read: Long,
    val percent: Int,
    val minCount: Int,
    val words: List<String>,
    val noWords: Boolean = false,
    val started: Long? = null,
    val finished: Long? = null,
    val han: Long = 0,
) {
    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("korean", korean)
        .put("title", title)
        .put("read", read)
        .put("percent", percent)
        .put("min_count", minCount)
        .put("words", JSONArray(words))
        .put("no_words", noWords)
        .put("started", started ?: JSONObject.NULL)
        .put("finished", finished ?: JSONObject.NULL)
        .put("han", han)
}

internal data class LanLookup(
    val word: String,
    val korean: Boolean,
    val count: Int,
    val first: Long,
    val last: Long,
    val book: String = "",
) {
    fun json(): JSONObject = JSONObject()
        .put("word", word)
        .put("korean", korean)
        .put("count", count)
        .put("first", first)
        .put("last", last)
        .put("book", book)
}

internal data class LanSavedItem(
    val id: String,
    val spine: Int,
    val start: Int,
    val end: Int,
    val passage: String? = null,
    val note: String = "",
    val updatedAt: Long = 0L,
) {
    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("spine", spine)
        .put("start", start)
        .put("end", end)
        .put("passage", passage ?: JSONObject.NULL)
        .put("note", note)
        .apply {
            if (updatedAt > 0L) put("updated_at", updatedAt)
        }
}

internal data class LanSyncSession(
    val id: String,
    val bookId: String,
    val bookTitle: String,
    val korean: Boolean,
    val dayEpoch: Long,
    val startedSecs: Long,
    val endedSecs: Long,
    val readSecs: Int,
    val readChars: Long,
    val listenSecs: Int = 0,
    val listenChars: Long = 0,
    val pageTurns: Int = 0,
    val audioSecsMs: Long = 0L,
    val audioChars: Long = 0L,
) {
    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("book_id", bookId)
        .put("book_title", bookTitle)
        .put("korean", korean)
        .put("day_epoch", dayEpoch)
        .put("started_secs", startedSecs)
        .put("ended_secs", endedSecs)
        .put("read_secs", readSecs)
        .put("read_chars", readChars)
        .put("listen_secs", listenSecs)
        .put("listen_chars", listenChars)
        .put("page_turns", pageTurns)
        .put("audio_secs_ms", audioSecsMs)
        .put("audio_chars", audioChars)
}

internal data class LanTrackerSettings(
    val dailyGoalMinutes: Int = 25,
    val dailyGoalChars: Int = 0,
    val idleMinutes: Int = 10,
    val dayStartHour: Int = 4,
    val autoStart: Boolean = true,
    val goalListening: Boolean = false,
    val speedAudio: Boolean = false,
) {
    fun json(): JSONObject = JSONObject()
        .put("daily_goal_minutes", dailyGoalMinutes)
        .put("daily_goal_chars", dailyGoalChars)
        .put("idle_minutes", idleMinutes)
        .put("day_start_hour", dayStartHour)
        .put("auto_start", autoStart)
        .put("goal_listening", goalListening)
        .put("speed_audio", speedAudio)
}

internal data class LanCustomColumnDef(
    val id: String,
    val name: String,
    /** One of: "text", "number", "bool", "rating", "date". */
    val kind: String,
    val createdAt: Long = 0L,
) {
    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("name", name)
        .put("kind", kind)
        .apply {
            if (createdAt > 0L) put("created_at", createdAt)
        }
}

/** Canonical cross-device identifier for a custom column (`"<kind>|<lowercase_name>"`). */
internal fun canonicalColumnKey(kind: String, name: String): String {
    val normKind = when (kind.trim().lowercase()) {
        "yesno", "bool" -> "bool"
        "number" -> "number"
        "rating" -> "rating"
        "date" -> "date"
        else -> "text"
    }
    return "$normKind|${name.trim().lowercase()}"
}

internal data class LanCustomColumnsSync(
    val columns: List<LanCustomColumnDef> = emptyList(),
    val values: Map<String, Map<String, String>> = emptyMap(),
    val updated: Map<String, Map<String, Long>> = emptyMap(),
    val deletedColumns: Map<String, Long> = emptyMap(),
) {
    val any: Boolean
        get() = columns.isNotEmpty() || values.isNotEmpty() || updated.isNotEmpty() || deletedColumns.isNotEmpty()

    fun json(): JSONObject = JSONObject()
        .put("columns", JSONArray(columns.map(LanCustomColumnDef::json)))
        .put("values", JSONObject().apply {
            values.forEach { (bookId, row) ->
                put(bookId, JSONObject().apply {
                    row.forEach { (colId, v) -> put(colId, v) }
                })
            }
        }).apply {
            if (updated.isNotEmpty()) {
                put("updated", JSONObject().apply {
                    updated.forEach { (bookId, row) ->
                        put(bookId, JSONObject().apply {
                            row.forEach { (colId, ts) -> if (ts > 0L) put(colId, ts) }
                        })
                    }
                })
            }
            if (deletedColumns.isNotEmpty()) {
                put("deleted_columns", JSONObject().apply {
                    deletedColumns.forEach { (key, ts) -> if (ts > 0L) put(key, ts) }
                })
            }
        }
}

/** Cross-device deletion and reset tombstones (LWW Unix millisecond timestamps). */
internal data class LanSyncTombstones(
    val deletedBooks: Map<String, Long> = emptyMap(),
    val bookResets: Map<String, Long> = emptyMap(),
    val statsResetAt: Long = 0L,
    val deletedSavedItems: Map<String, Map<String, Long>> = emptyMap(),
    val deletedVoices: Map<String, Long> = emptyMap(),
    /**
     * Book SHA-256 ID -> Unix ms when its read mark was taken away (desktop `unmarked_read`). A read
     * mark made at or before it is dropped wherever it is met, even for a book no longer in any
     * library; a later mark wins again.
     */
    val unmarkedRead: Map<String, Long> = emptyMap(),
) {
    val isEmpty: Boolean
        get() = deletedBooks.isEmpty() && bookResets.isEmpty() && statsResetAt == 0L &&
            deletedSavedItems.isEmpty() && deletedVoices.isEmpty() && unmarkedRead.isEmpty()

    fun mergedWith(other: LanSyncTombstones): LanSyncTombstones {
        if (other.isEmpty) return this
        val nextDelBooks = deletedBooks.toMutableMap()
        for ((id, ts) in other.deletedBooks) {
            if (Digest.matches(id) && ts > 0L) {
                nextDelBooks[id] = maxOf(nextDelBooks[id] ?: 0L, ts)
            }
        }
        val nextResets = bookResets.toMutableMap()
        for ((id, ts) in other.bookResets) {
            if (Digest.matches(id) && ts > 0L) {
                nextResets[id] = maxOf(nextResets[id] ?: 0L, ts)
            }
        }
        val nextStatsReset = maxOf(statsResetAt, other.statsResetAt)
        val nextSaved = deletedSavedItems.mapValues { it.value.toMutableMap() }.toMutableMap()
        for ((bookId, items) in other.deletedSavedItems) {
            if (!Digest.matches(bookId)) continue
            val target = nextSaved.getOrPut(bookId) { LinkedHashMap() }
            for ((itemId, ts) in items) {
                if (itemId.isNotBlank() && itemId.length <= 64 && !itemId.any(Char::isISOControl) && ts > 0L) {
                    target[itemId] = maxOf(target[itemId] ?: 0L, ts)
                }
            }
            if (target.isEmpty()) nextSaved.remove(bookId)
        }
        val nextVoices = deletedVoices.toMutableMap()
        for ((id, ts) in other.deletedVoices) {
            if (VoiceDigest.matches(id) && ts > 0L) {
                nextVoices[id] = maxOf(nextVoices[id] ?: 0L, ts)
            }
        }
        val nextUnmarked = unmarkedRead.toMutableMap()
        for ((id, ts) in other.unmarkedRead) {
            if (Digest.matches(id) && ts > 0L) {
                nextUnmarked[id] = maxOf(nextUnmarked[id] ?: 0L, ts)
            }
        }
        return LanSyncTombstones(
            deletedBooks = nextDelBooks,
            bookResets = nextResets,
            statsResetAt = nextStatsReset,
            deletedSavedItems = nextSaved.mapValues { it.value.toMap() },
            deletedVoices = nextVoices,
            unmarkedRead = nextUnmarked,
        )
    }

    /**
     * Whether a read mark of [bookId] made at [markedAtMs] was taken away afterwards. Compared in
     * whole seconds, as the mark travels (desktop `is_read_unmarked`).
     */
    fun isReadUnmarked(bookId: String, markedAtMs: Long): Boolean {
        val ts = unmarkedRead[bookId] ?: return false
        return ts > (markedAtMs / 1000) * 1000
    }

    /** When to date a new read mark of [bookId] made at [nowMs], so that it outlives any earlier unmarking. */
    fun readMarkAtMs(bookId: String, nowMs: Long): Long {
        val ts = unmarkedRead[bookId]?.takeIf { it > 0L } ?: return nowMs
        return maxOf(nowMs, (ts / 1000 + 1) * 1000)
    }

    fun sessionCutoffMs(bookId: String): Long = maxOf(statsResetAt, bookResets[bookId] ?: 0L)

    fun isBookDeleted(bookId: String, addedAt: Long): Boolean {
        val delTs = deletedBooks[bookId] ?: return false
        return delTs > addedAt
    }

    fun isSavedItemDeleted(bookId: String, itemId: String, updatedAt: Long): Boolean {
        val delTs = deletedSavedItems[bookId]?.get(itemId) ?: return false
        return delTs > 0L && delTs >= updatedAt
    }

    fun json(): JSONObject = JSONObject().apply {
        if (deletedBooks.isNotEmpty()) {
            put("deleted_books", JSONObject().apply {
                deletedBooks.forEach { (id, ts) -> if (ts > 0L) put(id, ts) }
            })
        }
        if (bookResets.isNotEmpty()) {
            put("book_resets", JSONObject().apply {
                bookResets.forEach { (id, ts) -> if (ts > 0L) put(id, ts) }
            })
        }
        if (statsResetAt > 0L) {
            put("stats_reset_at", statsResetAt)
        }
        if (deletedSavedItems.isNotEmpty()) {
            put("deleted_saved_items", JSONObject().apply {
                deletedSavedItems.forEach { (bookId, map) ->
                    if (map.isNotEmpty()) {
                        put(bookId, JSONObject().apply {
                            map.forEach { (itemId, ts) -> if (ts > 0L) put(itemId, ts) }
                        })
                    }
                }
            })
        }
        if (deletedVoices.isNotEmpty()) {
            put("deleted_voices", JSONObject().apply {
                deletedVoices.forEach { (id, ts) -> if (ts > 0L) put(id, ts) }
            })
        }
        if (unmarkedRead.isNotEmpty()) {
            put("unmarked_read", JSONObject().apply {
                unmarkedRead.forEach { (id, ts) -> if (ts > 0L) put(id, ts) }
            })
        }
    }
}

internal data class LanLastingTalesLinkSync(
    val mediaId: String,
    val journeyId: String? = null,
    val title: String = "",
    val mediaType: String = "web_novel",
    val lastPostedProgress: Int? = null,
    val cachedTotal: Int? = null,
    val characterCount: Int? = null,
    val mainChapterCount: Int? = null,
    val extraChapterCount: Int? = null,
    val chapterOffset: Int = 1,
    val pendingSuggestionId: String? = null,
    val updatedAt: Long = 0L,
) {
    fun json(): JSONObject = JSONObject()
        .put("media_id", mediaId)
        .put("title", title)
        .put("media_type", mediaType)
        .put("chapter_offset", chapterOffset)
        .put("updated_at", updatedAt)
        .apply {
            if (journeyId != null) put("journey_id", journeyId)
            if (lastPostedProgress != null) put("last_posted_progress", lastPostedProgress)
            if (cachedTotal != null) put("cached_total", cachedTotal)
            if (characterCount != null) put("character_count", characterCount)
            if (mainChapterCount != null) put("main_chapter_count", mainChapterCount)
            if (extraChapterCount != null) put("extra_chapter_count", extraChapterCount)
            if (pendingSuggestionId != null) put("pending_suggestion_id", pendingSuggestionId)
        }
}

internal data class LanLastingTalesSync(
    val links: Map<String, LanLastingTalesLinkSync> = emptyMap(),
    val removed: Map<String, Long> = emptyMap(),
    val postMode: String? = null,
    val fetchJourneysOnStart: Boolean? = null,
    val settingsUpdatedAt: Long = 0L,
) {
    val any: Boolean
        get() = links.isNotEmpty() || removed.isNotEmpty() || postMode != null || fetchJourneysOnStart != null

    fun json(): JSONObject = JSONObject()
        .put("links", JSONObject().apply { links.forEach { (k, v) -> put(k, v.json()) } })
        .put("settings_updated_at", settingsUpdatedAt)
        .apply {
            if (removed.isNotEmpty()) {
                put("removed", JSONObject().apply { removed.forEach { (k, v) -> put(k, v) } })
            }
            if (postMode != null) put("post_mode", postMode)
            if (fetchJourneysOnStart != null) put("fetch_journeys_on_start", fetchJourneysOnStart)
        }
}

internal data class LanAudioFileOffer(
    val path: String,
    val bytes: Long,
) {
    fun json(): JSONObject = JSONObject().put("path", path).put("bytes", bytes)
}

internal fun isValidAudioRelPath(path: String): Boolean {
    if (path == "imported-voice.json") return true
    if (path.startsWith("native/")) {
        val rest = path.removePrefix("native/")
        val dot = rest.indexOf('.')
        if (dot <= 0) return false
        val idxStr = rest.substring(0, dot)
        val ext = rest.substring(dot + 1)
        val idx = idxStr.toLongOrNull() ?: return false
        return idx in 0..UInt.MAX_VALUE.toLong() && idxStr == idx.toString() && (ext == "mp3" || ext == "json")
    }
    if (path.startsWith("profiles/")) {
        val rest = path.removePrefix("profiles/")
        if (!rest.endsWith(".json")) return false
        return Hex16.matches(rest.removeSuffix(".json"))
    }
    val dot = path.lastIndexOf('.')
    if (dot <= 0) return false
    val stem = path.substring(0, dot)
    val ext = path.substring(dot + 1)
    return Hex16.matches(stem) && (ext == "mp3" || ext == "opus")
}

internal data class LanPeerSyncPrefs(
    val bookFiles: Boolean = true,
    val audio: Boolean = true,
    val places: Boolean = true,
    val shelf: Boolean = true,
    val savedItems: Boolean = true,
    val sessions: Boolean = true,
    val vocabulary: Boolean = true,
    val direction: Boolean = true,
    val typography: Boolean = true,
    val theme: Boolean = !BuildConfig.EREADER_BUILD,
    val dictOrder: Boolean = true,
    val dictEnabled: Boolean = true,
    val tracker: Boolean = true,
    val customColumns: Boolean = true,
    val skipHapax: Boolean = true,
    val lastingtales: Boolean = true,
) {
    fun settingsChoice(): LanSettingsChoice = LanSettingsChoice(
        direction = direction,
        typography = typography,
        theme = theme && !BuildConfig.EREADER_BUILD,
        dictOrder = dictOrder,
        dictEnabled = dictEnabled,
        vocabulary = vocabulary,
        tracker = tracker,
        customColumns = customColumns,
        skipHapax = skipHapax,
        lastingtales = lastingtales,
    )

    fun json(): JSONObject = JSONObject()
        .put("book_files", bookFiles)
        .put("audio", audio)
        .put("places", places)
        .put("shelf", shelf)
        .put("saved_items", savedItems)
        .put("sessions", sessions)
        .put("vocabulary", vocabulary)
        .put("direction", direction)
        .put("typography", typography)
        .put("theme", theme)
        .put("dict_order", dictOrder)
        .put("dict_enabled", dictEnabled)
        .put("tracker", tracker)
        .put("custom_columns", customColumns)
        .put("skip_hapax", skipHapax)
        .put("lastingtales", lastingtales)

    companion object {
        fun fromJson(obj: JSONObject?): LanPeerSyncPrefs {
            if (obj == null) return LanPeerSyncPrefs()
            return LanPeerSyncPrefs(
                bookFiles = obj.optBoolean("book_files", true),
                audio = obj.optBoolean("audio", true),
                places = obj.optBoolean("places", true),
                shelf = obj.optBoolean("shelf", true),
                savedItems = obj.optBoolean("saved_items", true),
                sessions = obj.optBoolean("sessions", true),
                vocabulary = obj.optBoolean("vocabulary", true),
                direction = obj.optBoolean("direction", true),
                typography = obj.optBoolean("typography", true),
                theme = obj.optBoolean("theme", !BuildConfig.EREADER_BUILD),
                dictOrder = obj.optBoolean("dict_order", true),
                dictEnabled = obj.optBoolean("dict_enabled", true),
                tracker = obj.optBoolean("tracker", true),
                customColumns = obj.optBoolean("custom_columns", true),
                skipHapax = obj.optBoolean("skip_hapax", true),
                lastingtales = obj.optBoolean("lastingtales", true),
            )
        }
    }
}

internal data class LanPairingGrant(
    val desktopId: String,
    val desktopName: String,
    val certPin: String,
    val secret: String,
    val persistentPort: Int,
)

internal data class LanPortableSettings(
    val direction: LanDirectionSettings? = null,
    val typography: LanTypographySettings? = null,
    val theme: LanThemeSettings? = null,
    val dictionaries: LanDictionaryConfig? = null,
    val vocabulary: LanVocabularyConfig? = null,
    val tracker: LanTrackerSettings? = null,
    val customColumns: LanCustomColumnsSync? = null,
    val skipHapax: Boolean? = null,
    val lastingtales: LanLastingTalesSync? = null,
    val updatedAt: Map<String, Long> = emptyMap(),
) {
    val any
        get() = direction != null || typography != null || theme != null ||
            dictionaries != null || vocabulary != null || tracker != null ||
            customColumns != null || skipHapax != null || (lastingtales?.any == true)

    fun json(): JSONObject = JSONObject()
        .put("direction", direction?.json() ?: JSONObject.NULL)
        .put("typography", typography?.json() ?: JSONObject.NULL)
        .put("theme", theme?.json() ?: JSONObject.NULL)
        .put("dictionaries", dictionaries?.json() ?: JSONObject.NULL)
        .put("vocabulary", vocabulary?.json() ?: JSONObject.NULL)
        .put("tracker", tracker?.json() ?: JSONObject.NULL)
        .put("custom_columns", customColumns?.json() ?: JSONObject.NULL)
        .put("skip_hapax", skipHapax ?: JSONObject.NULL)
        .apply {
            if (lastingtales != null && lastingtales.any) {
                put("lastingtales", lastingtales.json())
            }
            if (updatedAt.isNotEmpty()) {
                put("updated_at", JSONObject().apply {
                    updatedAt.forEach { (k, v) -> if (v > 0L) put(k, v) }
                })
            }
        }
}

internal data class LanSettingsChoice(
    val direction: Boolean = false,
    val typography: Boolean = false,
    val theme: Boolean = false,
    val dictOrder: Boolean = false,
    val dictEnabled: Boolean = false,
    val vocabulary: Boolean = false,
    val tracker: Boolean = false,
    val customColumns: Boolean = false,
    val skipHapax: Boolean = false,
    val lastingtales: Boolean = false,
) {
    val any
        get() = direction || typography || theme || dictOrder || dictEnabled ||
            vocabulary || tracker || customColumns || skipHapax || lastingtales
    val count
        get() = (if (direction) 1 else 0) + (if (typography) 1 else 0) + (if (theme) 1 else 0) +
            (if (dictOrder || dictEnabled) 1 else 0) + (if (vocabulary) 1 else 0) +
            (if (tracker) 1 else 0) + (if (customColumns) 1 else 0) + (if (skipHapax) 1 else 0) +
            (if (lastingtales) 1 else 0)

    fun within(allowed: LanSettingsChoice) =
        (!direction || allowed.direction) && (!typography || allowed.typography) && (!theme || allowed.theme) &&
            (!dictOrder || allowed.dictOrder) && (!dictEnabled || allowed.dictEnabled) &&
            (!vocabulary || allowed.vocabulary) && (!tracker || allowed.tracker) &&
            (!customColumns || allowed.customColumns) && (!skipHapax || allowed.skipHapax) &&
            (!lastingtales || allowed.lastingtales)

    fun json(): JSONObject = JSONObject()
        .put("direction", direction)
        .put("typography", typography)
        .put("theme", theme)
        .put("dict_order", dictOrder)
        .put("dict_enabled", dictEnabled)
        .put("vocabulary", vocabulary)
        .put("tracker", tracker)
        .put("custom_columns", customColumns)
        .put("skip_hapax", skipHapax)
        .put("lastingtales", lastingtales)
}

internal data class LanManifest(
    val offers: List<LanOffer>,
    val settings: LanPortableSettings = LanPortableSettings(),
    val sessions: List<LanSyncSession> = emptyList(),
    val persistent: LanPairingGrant? = null,
    val revoked: Boolean = false,
    val tombstones: LanSyncTombstones = LanSyncTombstones(),
)

internal data class LanOffer(
    val id: String,
    val title: String,
    val filename: String,
    val format: ImportFormat,
    val bytes: Long?,
    val place: LanPlace?,
    val options: ImportOptions? = null,
    val shelf: LanShelfMeta? = null,
    val savedItems: List<LanSavedItem>? = null,
    val audioFiles: List<LanAudioFileOffer> = emptyList(),
    val addedAt: Long = 0L,
) {
    fun json() = JSONObject().put("id", id).put("title", title).put("filename", filename)
        .put("format", format.extension).put("bytes", bytes ?: JSONObject.NULL).put("place", place?.json() ?: JSONObject.NULL)
        .put("options", options?.lanJson() ?: JSONObject.NULL)
        .put("shelf", shelf?.json() ?: JSONObject.NULL)
        .put("saved_items", savedItems?.let { JSONArray(it.map(LanSavedItem::json)) } ?: JSONObject.NULL)
        .apply {
            if (audioFiles.isNotEmpty()) put("audio_files", JSONArray(audioFiles.map(LanAudioFileOffer::json)))
            if (addedAt > 0L) put("added_at", addedAt)
        }
}

internal data class LanChoice(
    val id: String,
    val file: Boolean = false,
    val place: Boolean = false,
    val options: Boolean = false,
    val shelf: Boolean = false,
    val savedItems: Boolean = false,
    val audioFiles: List<String> = emptyList(),
) {
    val selected get() = file || place || options || shelf || savedItems || audioFiles.isNotEmpty()
    fun json() = JSONObject().put("id", id).put("file", file).put("place", place)
        .put("options", options).put("shelf", shelf).put("saved_items", savedItems)
        .apply {
            if (audioFiles.isNotEmpty()) put("audio_files", JSONArray(audioFiles))
        }
}

internal data class LanProposal(
    val download: List<LanChoice>,
    val upload: List<LanOffer>,
    val downloadSettings: LanSettingsChoice = LanSettingsChoice(),
    val uploadSettings: LanPortableSettings = LanPortableSettings(),
    val downloadSessions: Boolean = false,
    val uploadSessions: List<LanSyncSession> = emptyList(),
    val tombstones: LanSyncTombstones = LanSyncTombstones(),
) {
    fun json() = JSONObject().put("download", JSONArray(download.map(LanChoice::json)))
        .put("upload", JSONArray(upload.map(LanOffer::json)))
        .put("download_settings", downloadSettings.json())
        .put("upload_settings", uploadSettings.json())
        .put("download_sessions", downloadSessions)
        .put("upload_sessions", JSONArray(uploadSessions.map(LanSyncSession::json)))
        .apply {
            if (!tombstones.isEmpty) put("tombstones", tombstones.json())
        }
}

internal data class LanPlan(
    val download: List<LanChoice>,
    val upload: List<LanChoice>,
    val downloadSettings: LanSettingsChoice = LanSettingsChoice(),
    val uploadSettings: LanSettingsChoice = LanSettingsChoice(),
    val downloadSessions: Boolean = false,
    val uploadSessions: Boolean = false,
)

internal data class LanReceipt(
    val stored: List<String>,
    val places: List<String>,
    val errors: List<String>,
    val options: List<String> = emptyList(),
    val shelf: List<String> = emptyList(),
    val settings: LanSettingsChoice = LanSettingsChoice(),
    val savedItems: List<String> = emptyList(),
    val sessions: Int = 0,
    val audioFiles: Int = 0,
) {
    fun json() = JSONObject().put("stored", JSONArray(stored)).put("places", JSONArray(places)).put("errors", JSONArray(errors))
        .put("options", JSONArray(options))
        .put("shelf", JSONArray(shelf))
        .put("saved_items", JSONArray(savedItems))
        .put("settings", settings.json())
        .put("sessions", sessions)
        .put("audio_files", audioFiles)
}

internal fun JSONObject.manifest(): LanManifest {
    val revoked = optBoolean("revoked", false)
    val persistent = optJSONObject("persistent")?.let { g ->
        val desktopId = g.optString("desktop_id").trim()
        val desktopName = g.optString("desktop_name").trim().ifEmpty { "Desktop" }
        val certPin = g.optString("cert_pin").trim().lowercase()
        val secret = g.optString("secret").trim().lowercase()
        val port = g.optInt("persistent_port", LanDefaultPersistentPort)
        if (desktopId.isNotEmpty() && Digest.matches(certPin) && Digest.matches(secret) && port in 1..65535) {
            LanPairingGrant(desktopId, desktopName.take(80), certPin, secret, port)
        } else null
    }
    return LanManifest(
        offers = if (revoked && !has("offers")) emptyList() else offers(),
        settings = optJSONObject("settings")?.readPortableSettings() ?: LanPortableSettings(),
        sessions = optJSONArray("sessions")?.readSyncSessions().orEmpty(),
        persistent = persistent,
        revoked = revoked,
        tombstones = optJSONObject("tombstones")?.readSyncTombstones() ?: LanSyncTombstones(),
    )
}

internal fun JSONObject.readSyncTombstones(): LanSyncTombstones {
    val deletedBooks = LinkedHashMap<String, Long>()
    optJSONObject("deleted_books")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (deletedBooks.size >= MaxLanTombstones) throw IOException("Too many book deletion tombstones.")
            val id = keys.next()
            if (!Digest.matches(id)) throw IOException("Invalid book deletion tombstone.")
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) deletedBooks[id] = ts
        }
    }
    val bookResets = LinkedHashMap<String, Long>()
    optJSONObject("book_resets")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (bookResets.size >= MaxLanTombstones) throw IOException("Too many book reset tombstones.")
            val id = keys.next()
            if (!Digest.matches(id)) throw IOException("Invalid book reset tombstone.")
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) bookResets[id] = ts
        }
    }
    val statsResetAt = optLong("stats_reset_at", 0L).coerceAtLeast(0L)
    val deletedSaved = LinkedHashMap<String, Map<String, Long>>()
    optJSONObject("deleted_saved_items")?.let { outer ->
        val bookKeys = outer.keys()
        while (bookKeys.hasNext()) {
            if (deletedSaved.size >= MaxLanTombstones) throw IOException("Too many saved-item tombstones.")
            val bookId = bookKeys.next()
            if (!Digest.matches(bookId)) throw IOException("Invalid saved-item tombstone book ID.")
            val innerObj = outer.optJSONObject(bookId) ?: continue
            val inner = LinkedHashMap<String, Long>()
            val itemKeys = innerObj.keys()
            while (itemKeys.hasNext()) {
                if (inner.size >= MaxLanSavedItemsPerBook) throw IOException("Too many saved-item tombstones for one book.")
                val itemId = itemKeys.next()
                if (itemId.isBlank() || itemId.encodeToByteArray().size > 64 || itemId.any(Char::isISOControl)) {
                    throw IOException("Invalid saved-item tombstone ID.")
                }
                val ts = innerObj.optLong(itemId, 0L)
                if (ts > 0L) inner[itemId] = ts
            }
            if (inner.isNotEmpty()) deletedSaved[bookId] = inner
        }
    }
    val deletedVoices = LinkedHashMap<String, Long>()
    optJSONObject("deleted_voices")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (deletedVoices.size >= MaxLanTombstones) throw IOException("Too many voice deletion tombstones.")
            val id = keys.next()
            if (!VoiceDigest.matches(id)) throw IOException("Invalid voice deletion tombstone.")
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) deletedVoices[id] = ts
        }
    }
    val unmarkedRead = LinkedHashMap<String, Long>()
    optJSONObject("unmarked_read")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (unmarkedRead.size >= MaxLanTombstones) throw IOException("Too many read-mark tombstones.")
            val id = keys.next()
            if (!Digest.matches(id)) throw IOException("Invalid read-mark tombstone.")
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) unmarkedRead[id] = ts
        }
    }
    return LanSyncTombstones(deletedBooks, bookResets, statsResetAt, deletedSaved, deletedVoices, unmarkedRead)
}

internal fun JSONObject.offers(): List<LanOffer> {
    val seen = hashSetOf<String>()
    return getJSONArray("offers").values { index ->
        val row = getJSONObject(index)
        val id = row.digest("id")
        val title = row.getString("title")
        val filename = row.getString("filename")
        val format = ImportFormat.entries.firstOrNull { it.extension == row.getString("format") }
            ?: throw IOException("The desktop offered an unsupported book format.")
        val bytes = if (row.isNull("bytes")) null else row.getLong("bytes")
        val options = row.optJSONObject("options")?.readOptions()
        val shelf = row.optJSONObject("shelf")?.readShelfMeta()
        val savedItems = row.optJSONArray("saved_items")?.readSavedItems()
        val place = row.optJSONObject("place")?.readLanPlace()
        val audioFiles = row.optJSONArray("audio_files")?.let { arr ->
            if (arr.length() > MaxLanAudioFilesPerBook) throw IOException("Too many audio files for one book.")
            val seenAudio = hashSetOf<String>()
            List(arr.length()) { i ->
                val ao = arr.getJSONObject(i)
                val rel = ao.getString("path")
                val sz = ao.getLong("bytes")
                if (!isValidAudioRelPath(rel) || sz !in 1..MaxLanAudioFileBytes || !seenAudio.add(rel)) {
                    throw IOException("The desktop sent an invalid audio offer.")
                }
                LanAudioFileOffer(rel, sz)
            }
        }.orEmpty()
        if (!seen.add(id) || title.encodeToByteArray().size > 1024 || filename.encodeToByteArray().size > 255 ||
            filename.isBlank() || filename.any { it.isISOControl() || it in "/\\:" } ||
            bytes?.let { it !in 1..format.maxMiB.toLong() * 1024 * 1024 } == true ||
            (bytes == null && place == null && options == null && shelf == null && savedItems == null && audioFiles.isEmpty())) {
            throw IOException("The desktop sent an invalid book offer.")
        }
        val addedAt = row.optLong("added_at", 0L).coerceAtLeast(0L)
        LanOffer(id, title, filename, format, bytes, place, options, shelf, savedItems, audioFiles, addedAt)
    }
}

internal fun JSONObject.confirmedPlan(proposal: LanProposal): LanPlan {
    fun choices(key: String, allowed: List<LanChoice>): List<LanChoice> {
        val submitted = allowed.associateBy { it.id }
        val seen = hashSetOf<String>()
        return getJSONArray(key).values { index ->
            val row = getJSONObject(index)
            val audioList = row.optJSONArray("audio_files")?.let { arr ->
                List(arr.length()) { i -> arr.getString(i) }
            }.orEmpty()
            val selection = LanChoice(
                row.digest("id"),
                row.getBoolean("file"),
                row.getBoolean("place"),
                row.optBoolean("options"),
                row.optBoolean("shelf"),
                row.optBoolean("saved_items"),
                audioList,
            )
            val requested = submitted[selection.id]
            val reqAudio = requested?.audioFiles?.toHashSet().orEmpty()
            if (requested == null || !selection.selected || !seen.add(selection.id) ||
                selection.file && !requested.file || selection.place && !requested.place ||
                selection.options && !requested.options || selection.shelf && !requested.shelf ||
                selection.savedItems && !requested.savedItems ||
                selection.audioFiles.size != selection.audioFiles.distinct().size ||
                selection.audioFiles.any { it !in reqAudio }) {
                throw IOException("Desktop confirmed data outside the requests.")
            }
            selection
        }
    }
    val downloadSettings = optJSONObject("download_settings")?.readSettingsChoice() ?: LanSettingsChoice()
    val uploadSettings = optJSONObject("upload_settings")?.readSettingsChoice() ?: LanSettingsChoice()
    val allowedUploadSettings = LanSettingsChoice(
        direction = proposal.uploadSettings.direction != null,
        typography = proposal.uploadSettings.typography != null,
        theme = proposal.uploadSettings.theme != null,
        dictOrder = proposal.uploadSettings.dictionaries != null,
        dictEnabled = proposal.uploadSettings.dictionaries != null,
        vocabulary = proposal.uploadSettings.vocabulary != null,
        tracker = proposal.uploadSettings.tracker != null,
        customColumns = proposal.uploadSettings.customColumns != null,
        skipHapax = proposal.uploadSettings.skipHapax != null,
        lastingtales = proposal.uploadSettings.lastingtales != null,
    )
    val downloadSessions = optBoolean("download_sessions")
    val uploadSessions = optBoolean("upload_sessions")
    if (!downloadSettings.within(proposal.downloadSettings) || !uploadSettings.within(allowedUploadSettings) ||
        (downloadSessions && !proposal.downloadSessions) ||
        (uploadSessions && proposal.uploadSessions.isEmpty())) {
        throw IOException("Desktop confirmed settings or sessions outside the requests.")
    }
    return LanPlan(
        choices("download", proposal.download),
        choices("upload", proposal.upload.map {
            LanChoice(
                it.id, it.bytes != null, it.place != null, it.options != null,
                it.shelf != null, it.savedItems != null, it.audioFiles.map(LanAudioFileOffer::path),
            )
        }),
        downloadSettings,
        uploadSettings,
        downloadSessions,
        uploadSessions,
    )
}

internal fun JSONObject.receipt(
    picks: List<LanChoice>,
    agreedSettings: LanSettingsChoice = LanSettingsChoice(),
    agreedSessions: Int = 0,
): LanReceipt {
    val files = picks.filter { it.file }.mapTo(hashSetOf()) { it.id }
    val positions = picks.filter { it.place }.mapTo(hashSetOf()) { it.id }
    val options = picks.filter { it.options }.mapTo(hashSetOf()) { it.id }
    val shelfPicks = picks.filter { it.shelf }.mapTo(hashSetOf()) { it.id }
    val savedPicks = picks.filter { it.savedItems }.mapTo(hashSetOf()) { it.id }
    val agreedAudioCount = picks.sumOf { it.audioFiles.size }
    val stored = getJSONArray("stored").values { getString(it) }
    val places = getJSONArray("places").values { getString(it) }
    val changed = optJSONArray("options")?.values { getString(it) }.orEmpty()
    val shelf = optJSONArray("shelf")?.values { getString(it) }.orEmpty()
    val savedItems = optJSONArray("saved_items")?.values { getString(it) }.orEmpty()
    val settings = optJSONObject("settings")?.readSettingsChoice() ?: LanSettingsChoice()
    val sessions = optInt("sessions", 0)
    val audioFiles = optInt("audio_files", 0)
    if (stored.size != stored.distinct().size || places.size != places.distinct().size ||
        stored.any { it !in files } || places.any { it !in positions } || changed.any { it !in options } ||
        changed.size != changed.distinct().size || shelf.any { it !in shelfPicks } ||
        shelf.size != shelf.distinct().size || savedItems.any { it !in savedPicks } ||
        savedItems.size != savedItems.distinct().size || sessions < 0 || sessions > agreedSessions ||
        audioFiles < 0 || audioFiles > agreedAudioCount ||
        !settings.within(agreedSettings)) {
        throw IOException("Desktop reported data outside the confirmed transfer.")
    }
    return LanReceipt(
        stored, places, getJSONArray("errors").values { getString(it).take(1000) },
        changed, shelf, settings, savedItems, sessions, audioFiles,
    )
}

internal fun JSONObject.readLanPlace(): LanPlace {
    val locator = getJSONObject("locator")
    val history = optJSONArray("history")?.let { arr ->
        if (arr.length() > MaxLanPlaceHistory) throw IOException("Invalid reading revision history.")
        List(arr.length()) { i ->
            val h = arr.getString(i)
            if (!Digest.matches(h)) throw IOException("Invalid reading revision history.")
            h
        }
    }.orEmpty()
    return LanPlace(
        SourcePosition(locator.uint("spine"), locator.uint("source")),
        digest("revision"),
        if (isNull("base")) null else digest("base"),
        optJSONObject("passage")?.let {
            val encoding = if (it.isNull("encoding")) null else it.getString("encoding")
            val chapter = it.getString("chapter")
            val excerpt = it.getString("excerpt")
            if ((encoding?.length ?: 0) > 64 || chapter.encodeToByteArray().size > 1024 || excerpt.encodeToByteArray().size > 512) {
                throw IOException("Invalid reading passage.")
            }
            LanPassage(encoding, chapter, excerpt)
        },
        history,
        optLong("updated_at", 0L).coerceAtLeast(0L),
    )
}

internal fun JSONObject.readShelfMeta(): LanShelfMeta {
    val title = if (isNull("title")) null else optString("title", "").takeIf { it.isNotEmpty() }
    val series = if (isNull("series")) null else optString("series", "")
    val seriesIndex = if (isNull("series_index_tenths")) null else optInt("series_index_tenths", -1).takeIf { it >= 0 }
    val read = if (isNull("read") || !has("read")) null else getBoolean("read")
    if ((title?.encodeToByteArray()?.size ?: 0) > 1024 ||
        (series?.encodeToByteArray()?.size ?: 0) > 512 ||
        (seriesIndex != null && seriesIndex > 100_000)) {
        throw IOException("The desktop sent invalid shelf metadata.")
    }
    val script = optJSONObject("script")?.let { s ->
        ScriptMark(s.optBoolean("shown"), s.optLong("at")).takeIf { it.at >= 0 }
    }
    return LanShelfMeta(title, series, seriesIndex, read, script)
}

private fun JSONObject.readSettingsChoice(): LanSettingsChoice = LanSettingsChoice(
    direction = optBoolean("direction"),
    typography = optBoolean("typography"),
    theme = optBoolean("theme"),
    dictOrder = optBoolean("dict_order"),
    dictEnabled = optBoolean("dict_enabled"),
    vocabulary = optBoolean("vocabulary"),
    tracker = optBoolean("tracker"),
    customColumns = optBoolean("custom_columns"),
    skipHapax = optBoolean("skip_hapax"),
    lastingtales = optBoolean("lastingtales"),
)

internal fun JSONObject.readPortableSettings(): LanPortableSettings {
    val direction = optJSONObject("direction")?.let {
        LanDirectionSettings(
            it.getBoolean("vertical"),
            it.getBoolean("spread"),
            it.optBoolean("continuous_scroll", false),
        )
    }
    val typography = optJSONObject("typography")?.let {
        val fontSize = it.getInt("font_size")
        val lineSpacing = it.getInt("line_spacing_hundredths")
        val paraSpacing = if (it.isNull("paragraph_spacing_hundredths") || !it.has("paragraph_spacing_hundredths")) {
            null
        } else it.getInt("paragraph_spacing_hundredths")
        val margins = it.getInt("margins_hundredths")
        if (fontSize !in 12..48 || lineSpacing !in 100..300 ||
            (paraSpacing != null && paraSpacing !in 0..300) || margins !in 30..300) {
            throw IOException("The desktop sent invalid typography settings.")
        }
        LanTypographySettings(it.getBoolean("sans_default"), fontSize, lineSpacing, paraSpacing, margins)
    }
    val theme = optJSONObject("theme")?.let {
        val id = it.getString("id")
        val paper = it.getString("paper")
        val ink = it.getString("ink")
        if (id.encodeToByteArray().size > 128 || id.any(Char::isISOControl) ||
            !HexColor.matches(paper) || !HexColor.matches(ink)) {
            throw IOException("The desktop sent an invalid reader theme.")
        }
        LanThemeSettings(id, it.getBoolean("dark"), paper, ink)
    }
    val dictionaries = optJSONObject("dictionaries")?.let { d ->
        val ordered = d.optJSONArray("ordered_titles")?.let { arr ->
            if (arr.length() > MaxLanDictionaries) throw IOException("Too many dictionaries in sync config.")
            List(arr.length()) { i -> arr.getString(i) }
        }.orEmpty()
        val enabled = d.optJSONArray("enabled_titles")?.let { arr ->
            if (arr.length() > MaxLanDictionaries) throw IOException("Too many dictionaries in sync config.")
            List(arr.length()) { i -> arr.getString(i) }
        }.orEmpty()
        if ((ordered + enabled).any { it.isBlank() || it.encodeToByteArray().size > 256 || it.any(Char::isISOControl) }) {
            throw IOException("The desktop sent an invalid dictionary configuration.")
        }
        LanDictionaryConfig(ordered, enabled)
    }
    val vocabulary = optJSONObject("vocabulary")?.let { v ->
        fun ints(key: String): List<Int> {
            val arr = v.optJSONArray(key) ?: return emptyList()
            return List(arr.length()) { i -> arr.getInt(i) }
        }
        fun words(key: String): List<String> {
            val arr = v.optJSONArray(key) ?: return emptyList()
            return List(arr.length()) { i -> arr.getString(i) }
        }
        val listsArr = v.optJSONArray("lists")
        if ((listsArr?.length() ?: 0) > MaxLanVocabLists) {
            throw IOException("Too many vocabulary lists in sync payload.")
        }
        val lists = if (listsArr != null) {
            List(listsArr.length()) { i ->
                val obj = listsArr.getJSONObject(i)
                val name = obj.getString("name")
                val wArr = obj.optJSONArray("words")
                val wList = if (wArr != null) List(wArr.length()) { j -> wArr.getString(j) } else emptyList()
                LanVocabularyListSync(name, obj.optBoolean("korean", false), wList)
            }
        } else emptyList()
        val cfg = LanVocabularyConfig(
            hsk2025 = ints("hsk2025"),
            hsk2021 = ints("hsk2021"),
            hsk2 = ints("hsk2"),
            tocfl = ints("tocfl"),
            koreanLevels = ints("korean_levels"),
            markedZh = words("marked_zh"),
            unknownZh = words("unknown_zh"),
            namesZh = words("names_zh"),
            markedKo = words("marked_ko"),
            unknownKo = words("unknown_ko"),
            namesKo = words("names_ko"),
            lists = lists,
            readBooks = v.optJSONArray("read_books")?.let { arr ->
                if (arr.length() > MaxLanReadBooks) throw IOException("Too many read books in sync payload.")
                List(arr.length()) { i ->
                    val o = arr.getJSONObject(i)
                    val id = o.getString("id")
                    if (!id.matches(Regex("[0-9a-f]{64}"))) throw IOException("The desktop sent an invalid read book.")
                    val wArr = o.optJSONArray("words")
                    LanReadBook(
                        id = id,
                        korean = o.optBoolean("korean", false),
                        title = o.optString("title"),
                        read = o.optLong("read", 0L),
                        percent = o.optInt("percent", 0).coerceIn(0, 100),
                        minCount = o.optInt("min_count", 0),
                        words = if (wArr != null) List(wArr.length()) { j -> wArr.getString(j) } else emptyList(),
                        noWords = o.optBoolean("no_words", false),
                        started = if (o.isNull("started")) null else o.optLong("started"),
                        finished = if (o.isNull("finished")) null else o.optLong("finished"),
                        han = o.optLong("han", 0L),
                    )
                }
            }.orEmpty(),
            takenBackZh = words("taken_back_zh"),
            takenBackKo = words("taken_back_ko"),
            lookups = v.optJSONArray("lookups")?.let { arr ->
                if (arr.length() > MaxLanLookups) throw IOException("Too many lookups in sync payload.")
                List(arr.length()) { i ->
                    val o = arr.getJSONObject(i)
                    LanLookup(
                        word = o.getString("word"),
                        korean = o.optBoolean("korean", false),
                        count = o.optInt("count", 0),
                        first = o.optLong("first", 0L),
                        last = o.optLong("last", 0L),
                        book = o.optString("book"),
                    )
                }.filter { it.word.isNotBlank() && it.count > 0 }
            }.orEmpty(),
        )
        if (cfg.readBooks.sumOf { it.words.size } > MaxLanReadWords) {
            throw IOException("Too many read-book words in sync payload.")
        }
        val total = cfg.markedZh.size + cfg.unknownZh.size + cfg.namesZh.size +
            cfg.markedKo.size + cfg.unknownKo.size + cfg.namesKo.size +
            cfg.lists.sumOf { it.words.size } + cfg.takenBackZh.size + cfg.takenBackKo.size
        if (total > MaxLanVocabWords) throw IOException("Too many vocabulary entries in sync payload.")
        cfg
    }
    val tracker = optJSONObject("tracker")?.let { t ->
        LanTrackerSettings(
            dailyGoalMinutes = t.optInt("daily_goal_minutes", 25).coerceIn(0, 600),
            dailyGoalChars = t.optInt("daily_goal_chars", 0).coerceIn(0, 200_000),
            idleMinutes = t.optInt("idle_minutes", 10).coerceIn(1, 60),
            dayStartHour = t.optInt("day_start_hour", 4).coerceIn(0, 23),
            autoStart = t.optBoolean("auto_start", true),
            goalListening = t.optBoolean("goal_listening", false),
            speedAudio = t.optBoolean("speed_audio", false),
        )
    }
    val customColumns = optJSONObject("custom_columns")?.let { cc ->
        val colsArr = cc.optJSONArray("columns")
        if ((colsArr?.length() ?: 0) > MaxLanCustomColumns) {
            throw IOException("Too many custom columns in sync payload.")
        }
        val cols = if (colsArr != null) {
            List(colsArr.length()) { i ->
                val o = colsArr.getJSONObject(i)
                LanCustomColumnDef(
                    id = o.optString("id").trim().take(64),
                    name = o.optString("name").trim().take(128),
                    kind = o.optString("kind", "text").trim().lowercase(),
                    createdAt = o.optLong("created_at", 0L).coerceAtLeast(0L),
                )
            }.filter { it.id.isNotEmpty() && it.name.isNotEmpty() }
        } else emptyList()
        val valuesObj = cc.optJSONObject("values")
        val values = LinkedHashMap<String, Map<String, String>>()
        if (valuesObj != null) {
            val bookKeys = valuesObj.keys()
            while (bookKeys.hasNext()) {
                if (values.size >= MaxLanCustomColumnBooks) break
                val bookId = bookKeys.next()
                if (!Digest.matches(bookId)) continue
                val rowObj = valuesObj.optJSONObject(bookId) ?: continue
                val row = LinkedHashMap<String, String>()
                val colKeys = rowObj.keys()
                while (colKeys.hasNext()) {
                    val colId = colKeys.next()
                    val v = rowObj.optString(colId).trim()
                    if (colId.length <= 64 && v.isNotEmpty() && v.length <= 1024) row[colId] = v
                }
                if (row.isNotEmpty()) values[bookId] = row
            }
        }
        val updatedObj = cc.optJSONObject("updated")
        val updated = LinkedHashMap<String, Map<String, Long>>()
        if (updatedObj != null) {
            val bookKeys = updatedObj.keys()
            while (bookKeys.hasNext()) {
                if (updated.size >= MaxLanCustomColumnBooks) break
                val bookId = bookKeys.next()
                if (!Digest.matches(bookId)) continue
                val rowObj = updatedObj.optJSONObject(bookId) ?: continue
                val row = LinkedHashMap<String, Long>()
                val colKeys = rowObj.keys()
                while (colKeys.hasNext()) {
                    val colId = colKeys.next()
                    val ts = rowObj.optLong(colId, 0L)
                    if (colId.length <= 64 && !colId.any(Char::isISOControl) && ts > 0L) row[colId] = ts
                }
                if (row.isNotEmpty()) updated[bookId] = row
            }
        }
        val deletedObj = cc.optJSONObject("deleted_columns")
        val deletedColumns = LinkedHashMap<String, Long>()
        if (deletedObj != null) {
            val keys = deletedObj.keys()
            while (keys.hasNext()) {
                if (deletedColumns.size >= MaxLanCustomColumns * 4) break
                val key = keys.next()
                val ts = deletedObj.optLong(key, 0L)
                if (key.isNotBlank() && key.length <= 160 && !key.any(Char::isISOControl) && ts > 0L) {
                    deletedColumns[key] = ts
                }
            }
        }
        LanCustomColumnsSync(cols, values, updated, deletedColumns).takeIf { it.any }
    }
    val skipHapax = if (isNull("skip_hapax") || !has("skip_hapax")) null else getBoolean("skip_hapax")
    val lastingtales = optJSONObject("lastingtales")?.let { lt ->
        val linksObj = lt.optJSONObject("links")
        val links = LinkedHashMap<String, LanLastingTalesLinkSync>()
        if (linksObj != null) {
            val keys = linksObj.keys()
            while (keys.hasNext()) {
                if (links.size >= MaxLanLastingTalesLinks) break
                val bookId = keys.next()
                if (!Digest.matches(bookId)) continue
                val o = linksObj.optJSONObject(bookId) ?: continue
                links[bookId] = LanLastingTalesLinkSync(
                    mediaId = o.optString("media_id", "").take(128),
                    journeyId = if (o.isNull("journey_id") || !o.has("journey_id")) null else o.optString("journey_id").take(128),
                    title = o.optString("title", "").take(1024),
                    mediaType = o.optString("media_type", "web_novel").take(32),
                    lastPostedProgress = if (o.isNull("last_posted_progress") || !o.has("last_posted_progress")) null else o.optInt("last_posted_progress"),
                    cachedTotal = if (o.isNull("cached_total") || !o.has("cached_total")) null else o.optInt("cached_total"),
                    characterCount = if (o.isNull("character_count") || !o.has("character_count")) null else o.optInt("character_count"),
                    mainChapterCount = if (o.isNull("main_chapter_count") || !o.has("main_chapter_count")) null else o.optInt("main_chapter_count"),
                    extraChapterCount = if (o.isNull("extra_chapter_count") || !o.has("extra_chapter_count")) null else o.optInt("extra_chapter_count"),
                    chapterOffset = o.optInt("chapter_offset", 1),
                    pendingSuggestionId = if (o.isNull("pending_suggestion_id") || !o.has("pending_suggestion_id")) null else o.optString("pending_suggestion_id").take(128),
                    updatedAt = o.optLong("updated_at", 0L).coerceAtLeast(0L),
                )
            }
        }
        val removedObj = lt.optJSONObject("removed")
        val removed = LinkedHashMap<String, Long>()
        if (removedObj != null) {
            val keys = removedObj.keys()
            while (keys.hasNext()) {
                if (removed.size >= MaxLanLastingTalesLinks) break
                val bookId = keys.next()
                if (!Digest.matches(bookId)) continue
                val ts = removedObj.optLong(bookId, 0L)
                if (ts > 0L) removed[bookId] = ts
            }
        }
        val postMode = if (lt.isNull("post_mode") || !lt.has("post_mode")) null else lt.optString("post_mode").take(32)
        val fetchOnStart = if (lt.isNull("fetch_journeys_on_start") || !lt.has("fetch_journeys_on_start")) null else lt.getBoolean("fetch_journeys_on_start")
        val settingsUpdatedAt = lt.optLong("settings_updated_at", 0L).coerceAtLeast(0L)
        LanLastingTalesSync(links, removed, postMode, fetchOnStart, settingsUpdatedAt).takeIf { it.any }
    }
    val updatedAtObj = optJSONObject("updated_at")
    val updatedAt = LinkedHashMap<String, Long>()
    if (updatedAtObj != null) {
        val keys = updatedAtObj.keys()
        while (keys.hasNext()) {
            if (updatedAt.size >= 32) break
            val k = keys.next()
            val v = updatedAtObj.optLong(k, 0L)
            if (k.isNotEmpty() && k.length <= 64 && v > 0L) updatedAt[k] = v
        }
    }
    return LanPortableSettings(
        direction, typography, theme, dictionaries, vocabulary, tracker, customColumns,
        skipHapax, lastingtales, updatedAt,
    )
}

internal fun JSONArray.readSavedItems(): List<LanSavedItem> {
    if (length() > MaxLanSavedItemsPerBook) throw IOException("Too many saved items for one book.")
    return List(length()) { i ->
        val row = getJSONObject(i)
        val id = row.getString("id")
        val spine = row.getInt("spine")
        val start = row.getInt("start")
        val end = row.getInt("end")
        val passage = if (row.isNull("passage") || !row.has("passage")) null else row.getString("passage")
        val note = row.optString("note", "")
        if (id.isBlank() || id.encodeToByteArray().size > 64 || id.any(Char::isISOControl) ||
            spine < 0 || start < 0 || end < start ||
            (passage?.encodeToByteArray()?.size ?: 0) > 4096 || note.encodeToByteArray().size > 4096) {
            throw IOException("The desktop sent an invalid saved item.")
        }
        val updatedAt = row.optLong("updated_at", 0L).coerceAtLeast(0L)
        LanSavedItem(id, spine, start, end, passage, note, updatedAt)
    }
}

internal fun truncateUtf8Bytes(text: String, maxBytes: Int): String {
    if (text.encodeToByteArray().size <= maxBytes) return text
    val out = StringBuilder(text.length.coerceAtMost(maxBytes))
    var bytes = 0
    var i = 0
    while (i < text.length) {
        val cp = Character.codePointAt(text, i)
        val cpBytes = when {
            cp <= 0x7F -> 1
            cp <= 0x7FF -> 2
            cp <= 0xFFFF -> 3
            else -> 4
        }
        if (bytes + cpBytes > maxBytes) break
        out.appendCodePoint(cp)
        bytes += cpBytes
        i += Character.charCount(cp)
    }
    return out.toString()
}

internal fun JSONArray.readSyncSessions(): List<LanSyncSession> {
    if (length() > MaxLanSessions) throw IOException("Too many reading sessions in this transfer.")
    val seen = hashSetOf<String>()
    return List(length()) { i ->
        val row = getJSONObject(i)
        val id = row.getString("id")
        val bookId = row.digest("book_id")
        val bookTitle = row.optString("book_title", "")
        val korean = row.optBoolean("korean")
        val dayEpoch = row.getLong("day_epoch")
        val startedSecs = row.getLong("started_secs")
        val endedSecs = row.getLong("ended_secs")
        val readSecs = row.getInt("read_secs")
        val readChars = row.getLong("read_chars")
        val listenSecs = row.optInt("listen_secs", 0)
        val listenChars = row.optLong("listen_chars", 0L)
        val pageTurns = row.optInt("page_turns", 0)
        val audioSecsMs = row.optLong("audio_secs_ms", 0L).coerceAtLeast(0L)
        val audioChars = row.optLong("audio_chars", 0L).coerceAtLeast(0L)
        if (id.isBlank() || id.encodeToByteArray().size > 64 || id.any(Char::isISOControl)) {
            throw IOException("The desktop sent a reading session with an invalid id.")
        }
        if (!seen.add(id)) {
            throw IOException("The desktop sent a duplicate reading session id.")
        }
        if (bookTitle.encodeToByteArray().size > 512) {
            throw IOException("The desktop sent a reading session with an oversized title.")
        }
        if (readSecs < 0 || readSecs > 86_400 * 7 || listenSecs < 0 || listenSecs > 86_400 * 7 ||
            readChars < 0 || readChars > 50_000_000L || listenChars < 0 || listenChars > 50_000_000L ||
            audioSecsMs > 86_400_000L * 7 || audioChars > 50_000_000L) {
            throw IOException("The desktop sent a reading session with out-of-range totals.")
        }
        LanSyncSession(
            id, bookId, bookTitle, korean, dayEpoch, startedSecs, endedSecs,
            readSecs, readChars, listenSecs, listenChars, pageTurns, audioSecsMs, audioChars,
        )
    }
}

internal fun ImportOptions.lanJson(): JSONObject = JSONObject()
    .put("encoding", encoding.wire)
    .put("language", language.native.name.lowercase())
    .put("traditional", when (language) {
        ImportLanguage.Simplified -> false
        ImportLanguage.Traditional -> true
        else -> JSONObject.NULL
    })

internal fun JSONObject.readOptions(): ImportOptions {
    val encoding = ImportEncoding.entries.firstOrNull { it.wire == getString("encoding") }
        ?: throw IOException("The desktop offered an unsupported TXT encoding.")
    val language = when (getString("language")) {
        "auto" -> ImportLanguage.Auto
        "korean" -> ImportLanguage.Korean
        "chinese" -> if (optBoolean("traditional")) ImportLanguage.Traditional else ImportLanguage.Simplified
        else -> throw IOException("The desktop offered an unsupported language.")
    }
    return ImportOptions(language, encoding)
}

internal fun JSONObject.digest(name: String): String = getString(name).takeIf(Digest::matches)
    ?: throw IOException("An invalid sync record was received.")

internal fun JSONObject.uint(name: String): UInt {
    val value = getLong(name)
    if (value < 0 || value > UInt.MAX_VALUE.toLong()) throw IOException("The chapter position is invalid.")
    return value.toUInt()
}

private fun <T> JSONArray.values(read: JSONArray.(Int) -> T): List<T> {
    if (length() > MaxLanBooks) throw IOException("Too many books in this transfer.")
    return List(length()) { read(it) }
}
