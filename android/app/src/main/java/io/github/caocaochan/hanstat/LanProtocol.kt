package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.AcrossReading

import android.net.Uri
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.SyncPlaceChange
import io.github.caocaochan.hanstat.readerbridge.syncCanonicalColumnKey
import io.github.caocaochan.hanstat.readerbridge.syncComparePlacesJson
import io.github.caocaochan.hanstat.readerbridge.syncHmacSha256Hex
import io.github.caocaochan.hanstat.readerbridge.syncIsValidAudioRelPath
import io.github.caocaochan.hanstat.readerbridge.syncMergeTombstonesJson
import io.github.caocaochan.hanstat.readerbridge.syncParsePairingUri
import io.github.caocaochan.hanstat.readerbridge.syncReplacedIds
import io.github.caocaochan.hanstat.readerbridge.syncPersistentAuthMessage
import java.io.IOException
import org.json.JSONArray
import org.json.JSONObject

internal const val LanVersion = 1
internal const val LanDefaultPersistentPort = 41835
internal const val LanDefaultPairingPort = 41836
internal const val LanMdnsServiceType = "_yedu._tcp."
internal const val LanMdnsPairServiceType = "_yedu-pair._tcp."
/** Limits of computers up to 2026.12.22, and of Dropbox. Newer ones take longer lists. */
internal const val MaxLanFrame = 16 * 1024 * 1024
internal const val MaxLanBooks = 500
internal const val MaxSyncBooks = 20_000
internal const val MaxSyncSessions = 200_000
internal const val MaxLanSavedItemsPerBook = 2_000
internal const val MaxLanSessions = 5_000
internal const val MaxLanDictionaries = 200
internal const val MaxLanVocabWords = 250_000
internal const val MaxLanVocabLists = 200
internal const val MaxLanReadBooks = 5_000
internal const val MaxLanReadWords = 500_000
internal const val MaxLanLookups = 100_000
internal const val MaxLanCustomColumns = 64
internal const val MaxLanCustomColumnBooks = 5_000
internal const val MaxLanPlaceHistory = 128
internal const val MaxLanAudioFilesPerBook = 10_000
internal const val MaxLanAudioFileBytes = 64L * 1024 * 1024
internal const val MaxLanLastingTalesLinks = 5_000
internal const val MaxLanTombstones = 10_000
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
): String = syncPersistentAuthMessage(action, peerId, desktopId, timestamp.coerceAtLeast(0L).toULong(), nonce)

internal fun hmacSha256Hex(secret: String, message: String): String =
    syncHmacSha256Hex(secret, message)

internal class LanCode(val host: String, val port: Int, val pin: ByteArray, val token: String) {
    companion object {
        fun parse(text: String): LanCode {
            val parsed = try {
                syncParsePairingUri(text, (System.currentTimeMillis() / 1000L).coerceAtLeast(0L).toULong())
            } catch (e: Exception) {
                throw IOException(e.message ?: "This is not a Yedu pairing code.", e)
            }
            return LanCode(parsed.host, parsed.port.toInt(), parsed.certHex.hexToByteArray(), parsed.token)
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
    /** The last page was on screen; the place is only where that page begins. */
    val finished: Boolean = false,
    /** Optional book-level progress in basis points (`0..=10_000`). */
    val progressBps: Int? = null,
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
            if (finished) put("finished", true)
            if (progressBps != null && progressBps in 0..10_000) put("progress_bps", progressBps)
        }
}

internal enum class LanPlaceChange { Apply, Same, Older, Conflict }

internal fun comparePlaces(local: LanPlace?, incoming: LanPlace): LanPlaceChange =
    when (syncComparePlacesJson(local?.json()?.toString(), incoming.json().toString())) {
        SyncPlaceChange.APPLY -> LanPlaceChange.Apply
        SyncPlaceChange.SAME -> LanPlaceChange.Same
        SyncPlaceChange.OLDER -> LanPlaceChange.Older
        SyncPlaceChange.CONFLICT -> LanPlaceChange.Conflict
    }

internal data class LanShelfMeta(
    val title: String? = null,
    val series: String? = null,
    val seriesIndexTenths: Int? = null,
    val read: Boolean? = null,
    /** The reader's 简/繁 switch and when it changed; the newest wins. */
    val script: ScriptMark? = null,
    val titleAt: Long = 0L,
    val seriesAt: Long = 0L,
    val seriesCleared: Boolean = false,
    /** The author the user typed, who may be nobody. `null` when the file's stands. */
    val author: String? = null,
    val authorAt: Long = 0L,
    /** The cover the user chose, a `CoverMark` as JSON. */
    val cover: String? = null,
) {
    /** Whether [other], what the peer has, would change by this. Older peers know neither authors nor covers. */
    fun isNewerThan(other: LanShelfMeta?, takesCovers: Boolean, isUnmarked: Boolean): Boolean {
        fun coverAt(mark: String?) = mark?.let { JSONObject(it).optLong("at") } ?: 0L
        return titleAt > (other?.titleAt ?: 0L) || seriesAt > (other?.seriesAt ?: 0L) ||
            (script?.at ?: 0L) > (other?.script?.at ?: 0L) ||
            read == true && other?.read != true && !isUnmarked ||
            takesCovers && (authorAt > (other?.authorAt ?: 0L) || coverAt(cover) > coverAt(other?.cover))
    }

    fun json(): JSONObject = JSONObject()
        .put("title", title ?: JSONObject.NULL)
        .put("series", series ?: JSONObject.NULL)
        .put("series_index_tenths", seriesIndexTenths ?: JSONObject.NULL)
        .put("read", read ?: JSONObject.NULL)
        .also { o ->
            script?.let { o.put("script", JSONObject().put("shown", it.shown).put("at", it.at)) }
            if (titleAt > 0L) o.put("title_at", titleAt)
            if (seriesAt > 0L) o.put("series_at", seriesAt)
            if (seriesCleared) o.put("series_cleared", true)
            if (author != null && authorAt > 0L) o.put("author", author).put("author_at", authorAt)
            cover?.let { o.put("cover", JSONObject(it)) }
        }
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

/** What versions up to 2026.12.28.00 take as `font_size`; they refuse the whole sync for any other. */
private val OldTextSizes = 12..48

/** A text size is sent as one that older versions take, and if that isn't the real one, that as `text_size` too. */
internal fun JSONObject.putTextSize(size: Int): JSONObject {
    val old = size.coerceIn(OldTextSizes)
    put("font_size", old)
    if (old != size) put("text_size", size)
    return this
}

/** Null when there is none, or none that is possible. */
internal fun JSONObject.textSize(): Int? =
    optInt(if (has("text_size") && !isNull("text_size")) "text_size" else "font_size", 0)
        .takeIf { it.toFloat() in ReaderTextSizes }

internal data class LanTypographySettings(
    val sansDefault: Boolean,
    val fontSize: Int,
    val lineSpacingHundredths: Int,
    val paragraphSpacingHundredths: Int? = null,
    val marginsHundredths: Int,
) {
    fun json(): JSONObject = JSONObject()
        .put("sans_default", sansDefault)
        .putTextSize(fontSize)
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

internal data class LanVocabWordMark(
    /** One of: "known", "unknown", "removed". */
    val status: String,
    val at: Long,
) {
    fun json(): JSONObject = JSONObject().put("status", status).put("at", at)
}

internal data class LanVocabularyListSync(
    val name: String,
    val korean: Boolean = false,
    val words: List<String> = emptyList(),
    val lang: String? = null,
    val id: String = "",
    val updatedAt: Long = 0L,
    val wordAdded: Map<String, Long> = emptyMap(),
    val wordRemoved: Map<String, Long> = emptyMap(),
    val enabled: Boolean? = null,
) {
    fun json(): JSONObject = JSONObject()
        .put("name", name)
        .put("korean", korean)
        .put("words", JSONArray(words))
        .apply {
            enabled?.let { put("enabled", it) }
            if (lang != null) put("lang", lang)
            if (id.isNotBlank()) put("id", id)
            if (updatedAt > 0L) put("updated_at", updatedAt)
            if (wordAdded.isNotEmpty()) {
                put("word_added", JSONObject().apply { wordAdded.forEach { (w, t) -> if (t > 0L) put(w, t) } })
            }
            if (wordRemoved.isNotEmpty()) {
                put("word_removed", JSONObject().apply { wordRemoved.forEach { (w, t) -> if (t > 0L) put(w, t) } })
            }
        }
}

internal data class LanVocabLangSync(
    val levels: List<Int> = emptyList(),
    val marked: List<String> = emptyList(),
    val unknown: List<String> = emptyList(),
    val names: List<String> = emptyList(),
    val takenBack: List<String> = emptyList(),
) {
    val isEmpty: Boolean
        get() = levels.isEmpty() && marked.isEmpty() && unknown.isEmpty() && names.isEmpty() && takenBack.isEmpty()

    fun json(): JSONObject = JSONObject().apply {
        if (levels.isNotEmpty()) put("levels", JSONArray(levels))
        if (marked.isNotEmpty()) put("marked", JSONArray(marked))
        if (unknown.isNotEmpty()) put("unknown", JSONArray(unknown))
        if (names.isNotEmpty()) put("names", JSONArray(names))
        if (takenBack.isNotEmpty()) put("taken_back", JSONArray(takenBack))
    }
}

internal fun AcrossReading.json(): JSONObject = JSONObject()
    .put("words", JSONArray(words)).put("profiles", profiles.toLong())
    .put("min_count", minCount.toLong()).put("fold", fold)

internal fun JSONObject.acrossReading(): AcrossReading {
    val array = getJSONArray("words")
    val profiles = optInt("profiles")
    if (array.length() > MaxLanReadWords || profiles !in 0..MaxLanReadBooks) {
        throw IOException("Invalid across-books vocabulary size.")
    }
    return AcrossReading(
        List(array.length()) { i ->
            array.getString(i).also { word ->
                if (word.isBlank() || word.encodeToByteArray().size > 128 || word.any(Char::isISOControl)) {
                    throw IOException("Invalid across-books word.")
                }
            }
        },
        profiles.toUInt(), optInt("min_count").coerceAtLeast(0).toUInt(), optBoolean("fold"),
    )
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
    val langs: Map<String, LanVocabLangSync> = emptyMap(),
    val lists: List<LanVocabularyListSync> = emptyList(),
    /** Books marked read (desktop `known::ReadBook`); merged by id, the later mark wins. */
    val readBooks: List<LanReadBook> = emptyList(),
    val across: Map<String, AcrossReading> = emptyMap(),
    val takenBackZh: List<String> = emptyList(),
    val takenBackKo: List<String> = emptyList(),
    /** Popup lookup counts; merged per word (larger count, earliest first, latest last). */
    val lookups: List<LanLookup> = emptyList(),
    /** LWW per-level toggle timestamps (signed: >0 enabled, <0 disabled). */
    val levelStates: Map<String, Long> = emptyMap(),
    /** LWW per-word status timestamps (langTag -> word -> mark). */
    val wordStates: Map<String, Map<String, LanVocabWordMark>> = emptyMap(),
    /** LWW per-name signed timestamps (langTag -> name -> signedMs). */
    val nameStates: Map<String, Map<String, Long>> = emptyMap(),
    /** LWW per-taken-back signed timestamps (langTag -> word -> signedMs). */
    val takenBackStates: Map<String, Map<String, Long>> = emptyMap(),
    /** Deleted word lists (listKey -> deletedAtMs). */
    val deletedLists: Map<String, Long> = emptyMap(),
    /** Forgotten lookup tombstones (lookupKey -> deletedAtMs). */
    val lookupRemoved: Map<String, Long> = emptyMap(),
) {
    val any: Boolean
        get() = hsk2025.isNotEmpty() || hsk2021.isNotEmpty() || hsk2.isNotEmpty() ||
            tocfl.isNotEmpty() || koreanLevels.isNotEmpty() || markedZh.isNotEmpty() ||
            unknownZh.isNotEmpty() || namesZh.isNotEmpty() || markedKo.isNotEmpty() ||
            unknownKo.isNotEmpty() || namesKo.isNotEmpty() || langs.values.any { !it.isEmpty } ||
            lists.isNotEmpty() || readBooks.isNotEmpty() || takenBackZh.isNotEmpty() ||
            takenBackKo.isNotEmpty() || lookups.isNotEmpty() || levelStates.isNotEmpty() ||
            wordStates.isNotEmpty() || nameStates.isNotEmpty() || takenBackStates.isNotEmpty() ||
            deletedLists.isNotEmpty() || lookupRemoved.isNotEmpty()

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
        .apply {
            val nonEmpty = langs.filterValues { !it.isEmpty }
            if (nonEmpty.isNotEmpty()) {
                put("langs", JSONObject().apply { nonEmpty.forEach { (k, v) -> put(k, v.json()) } })
            }
        }
        .put("lists", JSONArray(lists.map(LanVocabularyListSync::json)))
        .put("read_books", JSONArray(readBooks.map(LanReadBook::json)))
        .apply {
            if (across.isNotEmpty()) put("across", JSONObject().apply {
                across.forEach { (tag, snapshot) -> put(tag, snapshot.json()) }
            })
        }
        .put("taken_back_zh", JSONArray(takenBackZh))
        .put("taken_back_ko", JSONArray(takenBackKo))
        .put("lookups", JSONArray(lookups.map(LanLookup::json)))
        .apply {
            if (levelStates.isNotEmpty()) {
                put("level_states", JSONObject().apply { levelStates.forEach { (k, v) -> if (v != 0L) put(k, v) } })
            }
            if (wordStates.isNotEmpty()) {
                put("word_states", JSONObject().apply {
                    wordStates.forEach { (langTag, map) ->
                        if (map.isNotEmpty()) {
                            put(langTag, JSONObject().apply { map.forEach { (w, m) -> put(w, m.json()) } })
                        }
                    }
                })
            }
            if (nameStates.isNotEmpty()) {
                put("name_states", JSONObject().apply {
                    nameStates.forEach { (langTag, map) ->
                        if (map.isNotEmpty()) {
                            put(langTag, JSONObject().apply { map.forEach { (w, t) -> if (t != 0L) put(w, t) } })
                        }
                    }
                })
            }
            if (takenBackStates.isNotEmpty()) {
                put("taken_back_states", JSONObject().apply {
                    takenBackStates.forEach { (langTag, map) ->
                        if (map.isNotEmpty()) {
                            put(langTag, JSONObject().apply { map.forEach { (w, t) -> if (t != 0L) put(w, t) } })
                        }
                    }
                })
            }
            if (deletedLists.isNotEmpty()) {
                put("deleted_lists", JSONObject().apply { deletedLists.forEach { (k, t) -> if (t > 0L) put(k, t) } })
            }
            if (lookupRemoved.isNotEmpty()) {
                put("lookup_removed", JSONObject().apply { lookupRemoved.forEach { (k, t) -> if (t > 0L) put(k, t) } })
            }
        }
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
    val lang: String? = null,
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
        .apply { if (lang != null) put("lang", lang) }
}

internal data class LanLookup(
    val word: String,
    val korean: Boolean,
    val count: Int,
    val first: Long,
    val last: Long,
    val book: String = "",
    val lang: String? = null,
) {
    fun json(): JSONObject = JSONObject()
        .put("word", word)
        .put("korean", korean)
        .put("count", count)
        .put("first", first)
        .put("last", last)
        .put("book", book)
        .apply { if (lang != null) put("lang", lang) }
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
    fun json(): JSONObject {
        val (noteHead, noteRest) = splitTextUtf8(note)
        val passagePair = passage?.let { splitTextUtf8(it) }
        return JSONObject()
            .put("id", id)
            .put("spine", spine)
            .put("start", start)
            .put("end", end)
            .put("passage", passagePair?.first ?: JSONObject.NULL)
            .put("note", noteHead)
            .apply {
                if (passagePair != null && passagePair.second.isNotEmpty()) put("passage_rest", passagePair.second)
                if (noteRest.isNotEmpty()) put("note_rest", noteRest)
                if (updatedAt > 0L) put("updated_at", updatedAt)
            }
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
    val lang: String? = null,
    val startProgressBps: Int? = null,
    val endProgressBps: Int? = null,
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
        .apply {
            if (lang != null) put("lang", lang)
            if (startProgressBps != null) put("start_progress_bps", startProgressBps.coerceIn(0, 10_000))
            if (endProgressBps != null) put("end_progress_bps", endProgressBps.coerceIn(0, 10_000))
        }
}

internal data class LanReminderSettings(
    val on: Boolean = false,
    val aloud: Boolean = true,
    val cat: String? = null,
    val eyesOn: Boolean = true,
    val eyesMins: Int = 20,
    val postureOn: Boolean = true,
    val postureMins: Int = 30,
    val waterOn: Boolean = true,
    val waterMins: Int = 60,
) {
    fun json(): JSONObject = JSONObject()
        .put("on", on)
        .put("aloud", aloud)
        .apply { if (!cat.isNullOrBlank()) put("cat", cat) }
        .put("eyes_on", eyesOn)
        .put("eyes_mins", eyesMins.coerceIn(5, 120))
        .put("posture_on", postureOn)
        .put("posture_mins", postureMins.coerceIn(5, 120))
        .put("water_on", waterOn)
        .put("water_mins", waterMins.coerceIn(5, 120))
}

internal data class LanTrackerSettings(
    val dailyGoalMinutes: Int = 25,
    val dailyGoalChars: Int = 0,
    val idleMinutes: Int = 10,
    val dayStartHour: Int = 4,
    /** First day of the week (`0 = Monday .. 6 = Sunday`); `null` when omitted by older peers. */
    val weekStartDay: Int? = null,
    val autoStart: Boolean = true,
    val goalListening: Boolean = false,
    val speedAudio: Boolean = false,
    val sessionSummaryPopup: Boolean = true,
    /** Max gap in minutes to merge consecutive sessions (`0` = off, `1..120`); `null` when omitted by older peers. */
    val sessionMergeGapMinutes: Int? = null,
    val reminders: LanReminderSettings? = null,
) {
    fun json(): JSONObject = JSONObject()
        .put("daily_goal_minutes", dailyGoalMinutes)
        .put("daily_goal_chars", dailyGoalChars)
        .put("idle_minutes", idleMinutes)
        .put("day_start_hour", dayStartHour)
        .apply { if (weekStartDay != null) put("week_start_day", weekStartDay.coerceIn(0, 6)) }
        .put("auto_start", autoStart)
        .put("goal_listening", goalListening)
        .put("speed_audio", speedAudio)
        .put("session_summary_popup", sessionSummaryPopup)
        .apply { if (sessionMergeGapMinutes != null) put("session_merge_gap_minutes", sessionMergeGapMinutes.coerceIn(0, 120)) }
        .apply { if (reminders != null) put("reminders", reminders.json()) }
}

internal data class LanCustomColumnDef(
    val id: String,
    val name: String,
    /** One of: "text", "number", "bool", "rating", "date". */
    val kind: String,
    val createdAt: Long = 0L,
    val uid: String = "",
    val renamedAt: Long = 0L,
) {
    fun json(): JSONObject = JSONObject()
        .put("id", id)
        .put("name", name)
        .put("kind", kind)
        .apply {
            if (createdAt > 0L) put("created_at", createdAt)
            if (uid.isNotBlank()) put("uid", uid)
            if (renamedAt > 0L) put("renamed_at", renamedAt)
        }
}

/** Canonical cross-device identifier for a custom column (`"<kind>|<lowercase_name>"`). */
internal fun canonicalColumnKey(kind: String, name: String): String =
    syncCanonicalColumnKey(kind, name)

internal data class LanCustomColumnsSync(
    val columns: List<LanCustomColumnDef> = emptyList(),
    val values: Map<String, Map<String, String>> = emptyMap(),
    val updated: Map<String, Map<String, Long>> = emptyMap(),
    val deletedColumns: Map<String, Long> = emptyMap(),
) {
    val any: Boolean
        get() = columns.isNotEmpty() || values.isNotEmpty() || updated.isNotEmpty() || deletedColumns.isNotEmpty()

    fun json(): JSONObject {
        val valueRests = JSONObject()
        val valuesJson = JSONObject().apply {
            values.forEach { (bookId, row) ->
                val bookRests = JSONObject()
                put(bookId, JSONObject().apply {
                    row.forEach { (colId, v) ->
                        val (head, rest) = splitTextUtf8(v)
                        put(colId, head)
                        if (rest.isNotEmpty()) bookRests.put(colId, rest)
                    }
                })
                if (bookRests.length() > 0) valueRests.put(bookId, bookRests)
            }
        }
        return JSONObject()
            .put("columns", JSONArray(columns.map(LanCustomColumnDef::json)))
            .put("values", valuesJson)
            .apply {
                if (valueRests.length() > 0) put("value_rests", valueRests)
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
}

internal data class LanRekeyTombstone(
    val newId: String,
    val at: Long,
) {
    fun json(): JSONObject = JSONObject().put("new_id", newId).put("at", at)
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
    /** Individual discarded reading session ID -> Unix ms. */
    val deletedSessions: Map<String, Long> = emptyMap(),
    /** Cleared/deleted book audio files: bookId -> (relPath or "*" -> Unix ms). */
    val deletedAudio: Map<String, Map<String, Long>> = emptyMap(),
    /** Book replacement/rekey map: oldBookId -> (newId, at). */
    val rekeyedBooks: Map<String, LanRekeyTombstone> = emptyMap(),
    /** Deleted synced assets: "<kind>/<lowercase_name>" -> Unix ms. */
    val deletedAssets: Map<String, Long> = emptyMap(),
) {
    val isEmpty: Boolean
        get() = deletedBooks.isEmpty() && bookResets.isEmpty() && statsResetAt == 0L &&
            deletedSavedItems.isEmpty() && deletedVoices.isEmpty() && unmarkedRead.isEmpty() &&
            deletedSessions.isEmpty() && deletedAudio.isEmpty() && rekeyedBooks.isEmpty() &&
            deletedAssets.isEmpty()

    fun mergedWith(other: LanSyncTombstones): LanSyncTombstones {
        if (other.isEmpty) return this
        val res = syncMergeTombstonesJson(json().toString(), other.json().toString())
        return if (!res.changed) this else JSONObject(res.json).readSyncTombstones()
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

    fun isSessionDeleted(sessionId: String): Boolean = (deletedSessions[sessionId] ?: 0L) > 0L

    fun isAudioDeleted(bookId: String, relPath: String, mtimeMs: Long): Boolean {
        val files = deletedAudio[bookId] ?: return false
        val delTs = maxOf(files["*"] ?: 0L, files[relPath] ?: 0L)
        return delTs > 0L && delTs > mtimeMs
    }

    /** What each replaced book is now. The rules are shared with the desktop. */
    private val replacedIds by lazy {
        if (rekeyedBooks.isEmpty()) emptyMap() else syncReplacedIds(json().toString())
    }

    fun resolveRekeyTarget(bookId: String): String? = if (bookId in rekeyedBooks) replacedIds[bookId] else null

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
        if (deletedSessions.isNotEmpty()) {
            put("deleted_sessions", JSONObject().apply {
                deletedSessions.forEach { (id, ts) -> if (ts > 0L) put(id, ts) }
            })
        }
        if (deletedAudio.isNotEmpty()) {
            put("deleted_audio", JSONObject().apply {
                deletedAudio.forEach { (bookId, map) ->
                    if (map.isNotEmpty()) {
                        put(bookId, JSONObject().apply {
                            map.forEach { (rel, ts) -> if (ts > 0L) put(rel, ts) }
                        })
                    }
                }
            })
        }
        if (rekeyedBooks.isNotEmpty()) {
            put("rekeyed_books", JSONObject().apply {
                rekeyedBooks.forEach { (oldId, rk) -> if (rk.at > 0L) put(oldId, rk.json()) }
            })
        }
        if (deletedAssets.isNotEmpty()) {
            val grouped = LinkedHashMap<String, LinkedHashMap<String, Long>>()
            deletedAssets.forEach { (k, ts) ->
                val slash = k.indexOf('/')
                if (ts > 0L && slash > 0 && slash < k.lastIndex) {
                    val kind = k.substring(0, slash)
                    val name = k.substring(slash + 1)
                    grouped.getOrPut(kind) { LinkedHashMap() }[name] = ts
                }
            }
            if (grouped.isNotEmpty()) {
                put("deleted_assets", JSONObject().apply {
                    grouped.forEach { (kind, names) ->
                        put(kind, JSONObject().apply {
                            names.forEach { (name, ts) -> put(name, ts) }
                        })
                    }
                })
            }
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

internal fun isValidAudioRelPath(path: String): Boolean = syncIsValidAudioRelPath(path)

internal data class LanFormFactorLayoutSettings(
    val fontSize: Int,
    val marginsHundredths: Int,
    val spread: Boolean,
    val lineSpacingHundredths: Int = 155,
    val paragraphSpacingHundredths: Int? = null,
    val continuousScroll: Boolean = false,
    val vertical: Boolean = false,
    val sansDefault: Boolean = false,
) {
    fun json(): JSONObject = JSONObject()
        .putTextSize(fontSize)
        .put("margins_hundredths", marginsHundredths)
        .put("spread", spread)
        .put("line_spacing_hundredths", lineSpacingHundredths)
        .put("paragraph_spacing_hundredths", paragraphSpacingHundredths ?: JSONObject.NULL)
        .put("continuous_scroll", continuousScroll)
        .put("vertical", vertical)
        .put("sans_default", sansDefault)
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
    val studiedLanguages: Boolean = true,
    // --- New v3 Default-ON categories ---
    val readingPlan: Boolean = true,
    val analysisOverrides: Boolean = true,
    val hiddenRecent: Boolean = true,
    val goalHistory: Boolean = true,
    val progress: Int = 0,
    val customThemes: Boolean = true,
    val readerPresets: Boolean = true,
    val catalogues: Boolean = true,
    val ankiSettings: Boolean = true,
    val ankiKnown: Boolean = true,
    val bookAnalysis: Boolean = true,
    val popupSettings: Boolean = true,
    val readerPrefs: Boolean = true,
    val readingSpeeds: Boolean = true,
    val savedWords: Boolean = true,
    val comics: Boolean = true,
    // --- New v4 Default-ON categories ---
    val ttsPrefs: Boolean = true,
    val bookStyleRatings: Boolean = true,
    val userDictOverrides: Boolean = true,
    // --- New v3/v4 Opt-IN categories (default false) ---
    val syncLayoutAcrossFormFactors: Boolean = false,
    val mascotSound: Boolean = false,
    val columnLayout: Boolean = false,
    val shortcuts: Boolean = false,
    val customFonts: Boolean = false,
    val vnBackgrounds: Boolean = false,
    val dictBundles: Boolean = false,
    val appAppearance: Boolean = false,
    val reviewCards: Boolean = true,
    val reviewMedia: Boolean = false,
) {
    /**
     * Decision D2 migration from config version < 4:
     * strictly preserves ALL existing toggles untouched and auto-enables ONLY
     * brand-new Default-ON categories (keeping Opt-IN categories false).
     */
    fun migrateToV3(fromVersion: Int): LanPeerSyncPrefs {
        var next = this
        if (fromVersion < 3) {
            next = next.copy(
                readingPlan = true,
                analysisOverrides = true,
                hiddenRecent = true,
                goalHistory = true,
                customThemes = true,
                catalogues = true,
                ankiSettings = true,
                popupSettings = true,
                readerPrefs = true,
                readingSpeeds = true,
                savedWords = true,
                comics = true,
            )
        }
        if (fromVersion < 4) {
            next = next.copy(
                ttsPrefs = true,
                bookStyleRatings = true,
                userDictOverrides = true,
            )
        }
        if (fromVersion < 5) {
            next = next.copy(readerPresets = true)
        }
        if (fromVersion < 6) {
            next = next.copy(ankiKnown = true, bookAnalysis = true)
        }
        return next
    }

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
        studiedLanguages = studiedLanguages,
        readingPlan = readingPlan,
        analysisOverrides = analysisOverrides,
        hiddenRecent = hiddenRecent,
        goalHistory = goalHistory,
        customThemes = customThemes,
        readerPresets = readerPresets,
        catalogues = catalogues,
        ankiSettings = ankiSettings,
        ankiKnown = ankiKnown,
        popupSettings = popupSettings,
        readerPrefs = readerPrefs,
        readingSpeeds = readingSpeeds,
        savedWords = savedWords,
        comics = comics,
        mascotSound = mascotSound,
        columnLayout = columnLayout,
        shortcuts = shortcuts,
        dictManifest = dictBundles,
        ttsPrefs = ttsPrefs,
        bookStyleRatings = bookStyleRatings,
        userDictOverrides = userDictOverrides,
        appAppearance = appAppearance && !BuildConfig.EREADER_BUILD,
    )

    fun json(): JSONObject = JSONObject()
        .put("book_files", bookFiles)
        .put("progress", progress)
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
        .put("studied_languages", studiedLanguages)
        .put("reading_plan", readingPlan)
        .put("analysis_overrides", analysisOverrides)
        .put("hidden_recent", hiddenRecent)
        .put("goal_history", goalHistory)
        .put("custom_themes", customThemes)
        .put("reader_presets", readerPresets)
        .put("catalogues", catalogues)
        .put("anki_settings", ankiSettings)
        .put("anki_known", ankiKnown)
        .put("book_analysis", bookAnalysis)
        .put("popup_settings", popupSettings)
        .put("reader_prefs", readerPrefs)
        .put("reading_speeds", readingSpeeds)
        .put("saved_words", savedWords)
        .put("comics", comics)
        .put("tts_prefs", ttsPrefs)
        .put("book_style_ratings", bookStyleRatings)
        .put("user_dict_overrides", userDictOverrides)
        .put("sync_layout_across_form_factors", syncLayoutAcrossFormFactors)
        .put("mascot_sound", mascotSound)
        .put("column_layout", columnLayout)
        .put("shortcuts", shortcuts)
        .put("custom_fonts", customFonts)
        .put("vn_backgrounds", vnBackgrounds)
        .put("dict_bundles", dictBundles)
        .put("app_appearance", appAppearance)
        .put("review_cards", reviewCards)
        .put("review_media", reviewMedia)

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
                studiedLanguages = obj.optBoolean("studied_languages", true),
                readingPlan = obj.optBoolean("reading_plan", true),
                analysisOverrides = obj.optBoolean("analysis_overrides", true),
                hiddenRecent = obj.optBoolean("hidden_recent", true),
                goalHistory = obj.optBoolean("goal_history", true),
                progress = obj.optInt("progress", 0) and 15,
                customThemes = obj.optBoolean("custom_themes", true),
                readerPresets = obj.optBoolean("reader_presets", true),
                catalogues = obj.optBoolean("catalogues", true),
                ankiSettings = obj.optBoolean("anki_settings", true),
                ankiKnown = obj.optBoolean("anki_known", true),
                bookAnalysis = obj.optBoolean("book_analysis", true),
                popupSettings = obj.optBoolean("popup_settings", true),
                readerPrefs = obj.optBoolean("reader_prefs", true),
                readingSpeeds = obj.optBoolean("reading_speeds", true),
                savedWords = obj.optBoolean("saved_words", true),
                comics = obj.optBoolean("comics", true),
                ttsPrefs = obj.optBoolean("tts_prefs", true),
                bookStyleRatings = obj.optBoolean("book_style_ratings", true),
                userDictOverrides = obj.optBoolean("user_dict_overrides", true),
                syncLayoutAcrossFormFactors = obj.optBoolean("sync_layout_across_form_factors", false),
                mascotSound = obj.optBoolean("mascot_sound", false),
                columnLayout = obj.optBoolean("column_layout", false),
                shortcuts = obj.optBoolean("shortcuts", false),
                customFonts = obj.optBoolean("custom_fonts", false),
                vnBackgrounds = obj.optBoolean("vn_backgrounds", false),
                dictBundles = obj.optBoolean("dict_bundles", false),
                appAppearance = obj.optBoolean("app_appearance", false),
                reviewCards = obj.optBoolean("review_cards", true),
                reviewMedia = obj.optBoolean("review_media", false),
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
    val studiedLanguages: List<String>? = null,
    val updatedAt: Map<String, Long> = emptyMap(),
    /** Device form factor ("mobile" / "ereader" / "desktop") for Decision D1 scoping. */
    val formFactor: String? = null,
    /** Form-factor-scoped layout settings ("mobile", "ereader", "desktop"). */
    val layoutByForm: Map<String, LanFormFactorLayoutSettings> = emptyMap(),
    // --- New v3 categories (JSON wire objects handled via shared Rust UniFFI mergers) ---
    val readingPlanJson: JSONObject? = null,
    val analysisOverridesJson: JSONObject? = null,
    val hiddenRecentJson: JSONObject? = null,
    val goalHistoryJson: JSONObject? = null,
    val customThemesJson: JSONObject? = null,
    val readerPresetsJson: JSONObject? = null,
    val cataloguesJson: JSONObject? = null,
    val ankiConfigJson: JSONObject? = null,
    val ankiKnownJson: JSONObject? = null,
    val popupSettingsJson: JSONObject? = null,
    val readerPrefsJson: JSONObject? = null,
    val readingSpeedsJson: JSONObject? = null,
    val savedWordsJson: JSONObject? = null,
    /** Places, bookmarks and corrections in Comics, as [ComicShelf] writes and reads them. */
    val comicsJson: JSONObject? = null,
    val mascotSoundJson: JSONObject? = null,
    val columnLayoutJson: JSONObject? = null,
    val shortcutsJson: JSONObject? = null,
    val dictManifestJson: JSONObject? = null,
    // --- New v4 categories ---
    val ttsPrefsJson: JSONObject? = null,
    val bookStyleRatingsJson: JSONObject? = null,
    val userDictOverridesJson: JSONObject? = null,
    val appAppearanceJson: JSONObject? = null,
) {
    val any
        get() = direction != null || typography != null || theme != null ||
            dictionaries != null || vocabulary != null || tracker != null ||
            customColumns != null || skipHapax != null || (lastingtales?.any == true) ||
            studiedLanguages != null || layoutByForm.isNotEmpty() ||
            readingPlanJson != null || analysisOverridesJson != null || hiddenRecentJson != null ||
            goalHistoryJson != null || customThemesJson != null || readerPresetsJson != null || cataloguesJson != null ||
            ankiConfigJson != null || ankiKnownJson != null || popupSettingsJson != null || readerPrefsJson != null ||
            readingSpeedsJson != null || savedWordsJson != null || comicsJson != null || mascotSoundJson != null ||
            columnLayoutJson != null || shortcutsJson != null || dictManifestJson != null ||
            ttsPrefsJson != null || bookStyleRatingsJson != null || userDictOverridesJson != null ||
            appAppearanceJson != null

    /** The categories this offer holds data for: all a peer may ask of it. */
    fun offered() = LanSettingsChoice(
            direction = direction != null,
            typography = typography != null,
            theme = theme != null,
            dictOrder = dictionaries != null,
            dictEnabled = dictionaries != null,
            vocabulary = vocabulary != null,
            tracker = tracker != null,
            customColumns = customColumns != null,
            skipHapax = skipHapax != null,
            lastingtales = lastingtales != null,
            studiedLanguages = studiedLanguages != null,
            readingPlan = readingPlanJson != null,
            analysisOverrides = analysisOverridesJson != null,
            hiddenRecent = hiddenRecentJson != null,
            goalHistory = goalHistoryJson != null,
            customThemes = customThemesJson != null,
            readerPresets = readerPresetsJson != null,
            catalogues = cataloguesJson != null,
            ankiSettings = ankiConfigJson != null,
            ankiKnown = ankiKnownJson != null,
            popupSettings = popupSettingsJson != null,
            readerPrefs = readerPrefsJson != null,
            readingSpeeds = readingSpeedsJson != null,
            savedWords = savedWordsJson != null,
            comics = comicsJson != null,
            mascotSound = mascotSoundJson != null,
            columnLayout = columnLayoutJson != null,
            shortcuts = shortcutsJson != null,
            dictManifest = dictManifestJson != null,
            ttsPrefs = ttsPrefsJson != null,
            bookStyleRatings = bookStyleRatingsJson != null,
            userDictOverrides = userDictOverridesJson != null,
            appAppearance = appAppearanceJson != null,
    )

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
            if (lastingtales != null && lastingtales.any) put("lastingtales", lastingtales.json())
            if (studiedLanguages != null) put("studied_languages", JSONArray(studiedLanguages))
            if (updatedAt.isNotEmpty()) {
                put("updated_at", JSONObject().apply {
                    updatedAt.forEach { (k, v) -> if (v > 0L) put(k, v) }
                })
            }
            if (!formFactor.isNullOrBlank()) put("form_factor", formFactor)
            if (layoutByForm.isNotEmpty()) {
                put("layout_by_form", JSONObject().apply {
                    layoutByForm.forEach { (k, v) -> put(k, v.json()) }
                })
            }
            readingPlanJson?.let { put("reading_plan", it) }
            analysisOverridesJson?.let { put("analysis_overrides", it) }
            hiddenRecentJson?.let { put("hidden_recent", it) }
            goalHistoryJson?.let { put("goal_history", it) }
            customThemesJson?.let { put("custom_themes", it) }
            readerPresetsJson?.let { put("reader_presets", it) }
            cataloguesJson?.let { put("catalogues", it) }
            ankiConfigJson?.let { put("anki_config", it) }
            ankiKnownJson?.let { put("anki_known", it) }
            popupSettingsJson?.let { put("popup_settings", it) }
            readerPrefsJson?.let { put("reader_prefs", it) }
            readingSpeedsJson?.let { put("reading_speeds", it) }
            savedWordsJson?.let { put("saved_words", it) }
            comicsJson?.let { put("comics", it) }
            mascotSoundJson?.let { put("mascot_sound", it) }
            columnLayoutJson?.let { put("column_layout", it) }
            shortcutsJson?.let { put("shortcuts", it) }
            dictManifestJson?.let { put("dict_manifest", it) }
            ttsPrefsJson?.let { put("tts_prefs", it) }
            bookStyleRatingsJson?.let { put("book_style_ratings", it) }
            userDictOverridesJson?.let { put("user_dict_overrides", it) }
            appAppearanceJson?.let { put("app_appearance", it) }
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
    val studiedLanguages: Boolean = false,
    val readingPlan: Boolean = false,
    val analysisOverrides: Boolean = false,
    val hiddenRecent: Boolean = false,
    val goalHistory: Boolean = false,
    val customThemes: Boolean = false,
    val readerPresets: Boolean = false,
    val catalogues: Boolean = false,
    val ankiSettings: Boolean = false,
    val ankiKnown: Boolean = false,
    val popupSettings: Boolean = false,
    val readerPrefs: Boolean = false,
    val readingSpeeds: Boolean = false,
    val savedWords: Boolean = false,
    val comics: Boolean = false,
    val mascotSound: Boolean = false,
    val columnLayout: Boolean = false,
    val shortcuts: Boolean = false,
    val dictManifest: Boolean = false,
    val ttsPrefs: Boolean = false,
    val bookStyleRatings: Boolean = false,
    val userDictOverrides: Boolean = false,
    val appAppearance: Boolean = false,
) {
    val any
        get() = direction || typography || theme || dictOrder || dictEnabled ||
            vocabulary || tracker || customColumns || skipHapax || lastingtales || studiedLanguages ||
            readingPlan || analysisOverrides || hiddenRecent || goalHistory || customThemes || readerPresets ||
            catalogues || ankiSettings || ankiKnown || popupSettings || readerPrefs || readingSpeeds ||
            savedWords || comics || mascotSound || columnLayout || shortcuts || dictManifest ||
            ttsPrefs || bookStyleRatings || userDictOverrides || appAppearance
    val count
        get() = (if (direction) 1 else 0) + (if (typography) 1 else 0) + (if (theme) 1 else 0) +
            (if (dictOrder || dictEnabled) 1 else 0) + (if (vocabulary) 1 else 0) +
            (if (tracker) 1 else 0) + (if (customColumns) 1 else 0) + (if (skipHapax) 1 else 0) +
            (if (lastingtales) 1 else 0) + (if (studiedLanguages) 1 else 0) +
            (if (readingPlan) 1 else 0) + (if (analysisOverrides) 1 else 0) +
            (if (hiddenRecent) 1 else 0) + (if (goalHistory) 1 else 0) + (if (customThemes) 1 else 0) + (if (readerPresets) 1 else 0) +
            (if (catalogues) 1 else 0) + (if (ankiSettings) 1 else 0) + (if (ankiKnown) 1 else 0) + (if (popupSettings) 1 else 0) +
            (if (readerPrefs) 1 else 0) + (if (readingSpeeds) 1 else 0) + (if (savedWords) 1 else 0) +
            (if (comics) 1 else 0) +
            (if (mascotSound) 1 else 0) + (if (columnLayout) 1 else 0) + (if (shortcuts) 1 else 0) +
            (if (dictManifest) 1 else 0) + (if (ttsPrefs) 1 else 0) + (if (bookStyleRatings) 1 else 0) +
            (if (userDictOverrides) 1 else 0) + (if (appAppearance) 1 else 0)

    /** The categories chosen on both sides. */
    /** Whether a newer setting took the place of an older one. Lists are put together every time. */
    val replaces: Boolean get() = copy(
        vocabulary = false, ankiKnown = false, customColumns = false, lastingtales = false, readingPlan = false, analysisOverrides = false,
        hiddenRecent = false, goalHistory = false, customThemes = false, readerPresets = false, catalogues = false, savedWords = false, comics = false,
        dictManifest = false, bookStyleRatings = false, userDictOverrides = false,
    ).any

    fun and(other: LanSettingsChoice) = LanSettingsChoice(
        direction = direction && other.direction,
        typography = typography && other.typography,
        theme = theme && other.theme,
        dictOrder = dictOrder && other.dictOrder,
        dictEnabled = dictEnabled && other.dictEnabled,
        vocabulary = vocabulary && other.vocabulary,
        tracker = tracker && other.tracker,
        customColumns = customColumns && other.customColumns,
        skipHapax = skipHapax && other.skipHapax,
        lastingtales = lastingtales && other.lastingtales,
        studiedLanguages = studiedLanguages && other.studiedLanguages,
        readingPlan = readingPlan && other.readingPlan,
        analysisOverrides = analysisOverrides && other.analysisOverrides,
        hiddenRecent = hiddenRecent && other.hiddenRecent,
        goalHistory = goalHistory && other.goalHistory,
        customThemes = customThemes && other.customThemes,
        readerPresets = readerPresets && other.readerPresets,
        catalogues = catalogues && other.catalogues,
        ankiSettings = ankiSettings && other.ankiSettings,
        ankiKnown = ankiKnown && other.ankiKnown,
        popupSettings = popupSettings && other.popupSettings,
        readerPrefs = readerPrefs && other.readerPrefs,
        readingSpeeds = readingSpeeds && other.readingSpeeds,
        savedWords = savedWords && other.savedWords,
        comics = comics && other.comics,
        mascotSound = mascotSound && other.mascotSound,
        columnLayout = columnLayout && other.columnLayout,
        shortcuts = shortcuts && other.shortcuts,
        dictManifest = dictManifest && other.dictManifest,
        ttsPrefs = ttsPrefs && other.ttsPrefs,
        bookStyleRatings = bookStyleRatings && other.bookStyleRatings,
        userDictOverrides = userDictOverrides && other.userDictOverrides,
        appAppearance = appAppearance && other.appAppearance,
    )

    /** The categories chosen on either side. */
    fun or(other: LanSettingsChoice) = LanSettingsChoice(
        direction = direction || other.direction,
        typography = typography || other.typography,
        theme = theme || other.theme,
        dictOrder = dictOrder || other.dictOrder,
        dictEnabled = dictEnabled || other.dictEnabled,
        vocabulary = vocabulary || other.vocabulary,
        tracker = tracker || other.tracker,
        customColumns = customColumns || other.customColumns,
        skipHapax = skipHapax || other.skipHapax,
        lastingtales = lastingtales || other.lastingtales,
        studiedLanguages = studiedLanguages || other.studiedLanguages,
        readingPlan = readingPlan || other.readingPlan,
        analysisOverrides = analysisOverrides || other.analysisOverrides,
        hiddenRecent = hiddenRecent || other.hiddenRecent,
        goalHistory = goalHistory || other.goalHistory,
        customThemes = customThemes || other.customThemes,
        readerPresets = readerPresets || other.readerPresets,
        catalogues = catalogues || other.catalogues,
        ankiSettings = ankiSettings || other.ankiSettings,
        ankiKnown = ankiKnown || other.ankiKnown,
        popupSettings = popupSettings || other.popupSettings,
        readerPrefs = readerPrefs || other.readerPrefs,
        readingSpeeds = readingSpeeds || other.readingSpeeds,
        savedWords = savedWords || other.savedWords,
        comics = comics || other.comics,
        mascotSound = mascotSound || other.mascotSound,
        columnLayout = columnLayout || other.columnLayout,
        shortcuts = shortcuts || other.shortcuts,
        dictManifest = dictManifest || other.dictManifest,
        ttsPrefs = ttsPrefs || other.ttsPrefs,
        bookStyleRatings = bookStyleRatings || other.bookStyleRatings,
        userDictOverrides = userDictOverrides || other.userDictOverrides,
        appAppearance = appAppearance || other.appAppearance,
    )

    fun within(allowed: LanSettingsChoice) =
        (!direction || allowed.direction) && (!typography || allowed.typography) && (!theme || allowed.theme) &&
            (!dictOrder || allowed.dictOrder) && (!dictEnabled || allowed.dictEnabled) &&
            (!vocabulary || allowed.vocabulary) && (!tracker || allowed.tracker) &&
            (!customColumns || allowed.customColumns) && (!skipHapax || allowed.skipHapax) &&
            (!lastingtales || allowed.lastingtales) && (!studiedLanguages || allowed.studiedLanguages) &&
            (!readingPlan || allowed.readingPlan) && (!analysisOverrides || allowed.analysisOverrides) &&
            (!hiddenRecent || allowed.hiddenRecent) && (!goalHistory || allowed.goalHistory) &&
            (!customThemes || allowed.customThemes) && (!readerPresets || allowed.readerPresets) && (!catalogues || allowed.catalogues) &&
            (!ankiSettings || allowed.ankiSettings) && (!ankiKnown || allowed.ankiKnown) && (!popupSettings || allowed.popupSettings) &&
            (!readerPrefs || allowed.readerPrefs) && (!readingSpeeds || allowed.readingSpeeds) &&
            (!savedWords || allowed.savedWords) && (!comics || allowed.comics) && (!mascotSound || allowed.mascotSound) &&
            (!columnLayout || allowed.columnLayout) && (!shortcuts || allowed.shortcuts) &&
            (!dictManifest || allowed.dictManifest) && (!ttsPrefs || allowed.ttsPrefs) &&
            (!bookStyleRatings || allowed.bookStyleRatings) &&
            (!userDictOverrides || allowed.userDictOverrides) &&
            (!appAppearance || allowed.appAppearance)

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
        .put("studied_languages", studiedLanguages)
        .put("reading_plan", readingPlan)
        .put("analysis_overrides", analysisOverrides)
        .put("hidden_recent", hiddenRecent)
        .put("goal_history", goalHistory)
        .put("custom_themes", customThemes)
        .put("reader_presets", readerPresets)
        .put("catalogues", catalogues)
        .put("anki_settings", ankiSettings)
        .put("anki_known", ankiKnown)
        .put("popup_settings", popupSettings)
        .put("reader_prefs", readerPrefs)
        .put("reading_speeds", readingSpeeds)
        .put("saved_words", savedWords)
        .put("comics", comics)
        .put("mascot_sound", mascotSound)
        .put("column_layout", columnLayout)
        .put("shortcuts", shortcuts)
        .put("dict_manifest", dictManifest)
        .put("tts_prefs", ttsPrefs)
        .put("book_style_ratings", bookStyleRatings)
        .put("user_dict_overrides", userDictOverrides)
        .put("app_appearance", appAppearance)
}

internal const val MaxSyncAssets = 2_000

internal data class LanAssetOffer(
    val kind: String,
    val name: String,
    val bytes: Long,
    /** Unix ms when it was added on the offering device (0 from an older app). */
    val addedAt: Long = 0L,
    /** The file's own time, Unix ms (0 from an older app). */
    val modifiedAt: Long = 0L,
    val hash: String = "",
    /** A dictionary's title, revision and update address. */
    val title: String = "",
    val revision: String = "",
    val updateUrl: String = "",
) {
    val key: String get() = "$kind/$name"

    /** What to call it on screen. */
    val label: String get() = when {
        title.isNotEmpty() -> title
        kind == "goal_sound" -> "Goal sound"
        kind == "vn_bg" -> "Reader background"
        kind == "cover" -> "Cover"
        kind == "dict_bundle" -> "Dictionary"
        else -> name
    }

    fun json(): JSONObject = JSONObject().put("kind", kind).put("name", name).put("bytes", bytes).apply {
        if (addedAt > 0L) put("added_at", addedAt)
        if (modifiedAt > 0L) put("modified_at", modifiedAt)
        if (hash.isNotEmpty()) put("hash", hash)
        if (title.isNotEmpty()) put("title", title)
        if (revision.isNotEmpty()) put("revision", revision)
        if (updateUrl.isNotEmpty()) put("update_url", updateUrl)
    }

    companion object {
        fun read(o: JSONObject) = LanAssetOffer(
            kind = o.optString("kind").trim(),
            name = o.optString("name").trim(),
            bytes = o.optLong("bytes", 0L),
            addedAt = o.optLong("added_at", 0L).coerceAtLeast(0L),
            modifiedAt = o.optLong("modified_at", 0L).coerceAtLeast(0L),
            hash = o.optString("hash"),
            title = o.optString("title"),
            revision = o.optString("revision"),
            updateUrl = o.optString("update_url"),
        )
    }
}

internal fun isValidLanAssetOffer(a: LanAssetOffer): Boolean =
    a.kind in setOf("font", "vn_bg", "goal_sound", "voice", "cover", "dict_bundle") &&
        a.name.isNotEmpty() && a.name.length <= 180 && !a.name.startsWith('.') &&
        '/' !in a.name && '\\' !in a.name && ".." !in a.name &&
        a.name.none(Char::isISOControl) && a.bytes >= 1L

internal fun JSONArray.readAssetOffers(): List<LanAssetOffer> = buildList {
    val seen = hashSetOf<String>()
    for (i in 0 until minOf(length(), MaxSyncAssets)) {
        val o = optJSONObject(i) ?: continue
        val offer = LanAssetOffer.read(o)
        if (isValidLanAssetOffer(offer) && seen.add(offer.key)) add(offer)
    }
}

internal data class LanManifest(
    val offers: List<LanOffer>,
    val settings: LanPortableSettings = LanPortableSettings(),
    val sessions: List<LanSyncSession> = emptyList(),
    val persistent: LanPairingGrant? = null,
    val revoked: Boolean = false,
    val tombstones: LanSyncTombstones = LanSyncTombstones(),
    val assets: List<LanAssetOffer> = emptyList(),
    /** The messages the computer knows. 0 for an older app, which sends none of the rest. */
    val wire: Int = 0,
    /** It takes pictures of covers. */
    val covers: Boolean = false,
    val app: String = "",
    val rejected: String? = null,
    val sentAt: Long = 0L,
    /** The choices both devices use from now on. */
    val prefs: LanPeerSyncPrefs? = null,
    val prefsAt: Long = 0L,
    /** What was on at only one end before. */
    val differed: LanPeerSyncPrefs? = null,
    /** What was left out of the lists. */
    val notes: List<String> = emptyList(),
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
    val optionsUpdatedAt: Long = 0L,
    val analysisMetaJson: JSONObject? = null,
) {
    fun json() = JSONObject().put("id", id).put("title", title).put("filename", filename)
        .put("format", format.extension).put("bytes", bytes ?: JSONObject.NULL).put("place", place?.json() ?: JSONObject.NULL)
        .put("options", options?.lanJson(optionsUpdatedAt) ?: JSONObject.NULL)
        .put("shelf", shelf?.json() ?: JSONObject.NULL)
        .put("saved_items", savedItems?.let { JSONArray(it.map(LanSavedItem::json)) } ?: JSONObject.NULL)
        .apply {
            if (audioFiles.isNotEmpty()) put("audio_files", JSONArray(audioFiles.map(LanAudioFileOffer::json)))
            if (analysisMetaJson != null) put("analysis", analysisMetaJson)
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
    val analysis: Boolean = false,
) {
    val selected get() = file || place || options || shelf || savedItems || audioFiles.isNotEmpty() || analysis
    fun json() = JSONObject().put("id", id).put("file", file).put("place", place)
        .put("options", options).put("shelf", shelf).put("saved_items", savedItems)
        .apply {
            if (audioFiles.isNotEmpty()) put("audio_files", JSONArray(audioFiles))
            if (analysis) put("analysis", true)
        }
}

internal fun LanPeerSyncPrefs.progressMask(): Int = progress and (1 +
    (if (sessions) 2 else 0) + (if (vocabulary && savedWords && sessions) 4 else 0) + (if (vocabulary) 8 else 0))

internal fun LanPeerSyncPrefs.reviewMask(reviewOn: Boolean): Int = when {
    !reviewOn || !reviewCards -> 0
    reviewMedia -> 3
    else -> 1
}

internal data class LanProposal(
    val download: List<LanChoice>,
    val upload: List<LanOffer>,
    val downloadSettings: LanSettingsChoice = LanSettingsChoice(),
    val uploadSettings: LanPortableSettings = LanPortableSettings(),
    val downloadSessions: Boolean = false,
    val uploadSessions: List<LanSyncSession> = emptyList(),
    val tombstones: LanSyncTombstones = LanSyncTombstones(),
    val downloadAssets: List<String> = emptyList(),
    val uploadAssets: List<LanAssetOffer> = emptyList(),
    val progress: Int = 0,
    /** How much of the files is here from a sync that broke off. */
    val have: Map<String, Long> = emptyMap(),
    /** While pairing: what to sync from now on. Null if the computer is not to be remembered. */
    val prefs: LanPeerSyncPrefs? = null,
    val prefsAt: Long = 0L,
    val review: Int = 0,
    /** How far this phone has the reading history of the others. */
    val progressHeld: JSONObject? = null,
) {
    fun json() = JSONObject().put("download", JSONArray(download.map(LanChoice::json)))
        .put("upload", JSONArray(upload.map(LanOffer::json)))
        .put("download_settings", downloadSettings.json())
        .apply {
            if (progress != 0) put("progress", progress)
            if (review != 0) put("review", review)
        }
        .put("upload_settings", uploadSettings.json())
        .put("download_sessions", downloadSessions)
        .put("upload_sessions", JSONArray(uploadSessions.map(LanSyncSession::json)))
        .apply {
            if (!tombstones.isEmpty) put("tombstones", tombstones.json())
            if (downloadAssets.isNotEmpty()) put("download_assets", JSONArray(downloadAssets))
            if (uploadAssets.isNotEmpty()) put("upload_assets", JSONArray(uploadAssets.map(LanAssetOffer::json)))
            if (have.isNotEmpty()) put("have", JSONObject(have))
            if (progressHeld != null) put("progress_held", progressHeld)
            if (prefs != null) put("prefs", prefs.json()).put("prefs_at", prefsAt)
        }
}

internal data class LanPlan(
    val download: List<LanChoice>,
    val upload: List<LanChoice>,
    val downloadSettings: LanSettingsChoice = LanSettingsChoice(),
    val uploadSettings: LanSettingsChoice = LanSettingsChoice(),
    val downloadSessions: Boolean = false,
    val uploadSessions: Boolean = false,
    val downloadAssets: List<String> = emptyList(),
    val uploadAssets: List<String> = emptyList(),
    val progress: Int = 0,
    /** How much of the files the computer has from a sync that broke off. */
    val have: Map<String, Long> = emptyMap(),
    val review: Int = 0,
    /** How far the computer has the reading history of the others. Null for an older one, which gets all of it. */
    val progressHeld: JSONObject? = null,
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
    val assets: Int = 0,
    val reviewItems: Int = 0,
    val reviewMedia: Int = 0,
    val analyses: Int = 0,
) {
    fun json() = JSONObject().put("stored", JSONArray(stored)).put("places", JSONArray(places)).put("errors", JSONArray(errors))
        .put("options", JSONArray(options))
        .put("shelf", JSONArray(shelf))
        .put("saved_items", JSONArray(savedItems))
        .put("settings", settings.json())
        .put("sessions", sessions)
        .put("audio_files", audioFiles)
        .put("assets", assets)
        .put("review_items", reviewItems)
        .put("review_media", reviewMedia)
        .put("analyses", analyses)
}

/** What [read] gives. If it fails, it is told in [leftOut] and the rest goes on; without a list, that is an error. */
private inline fun <T> keep(leftOut: MutableList<String>?, what: String, read: () -> T): T? = try {
    read()
} catch (failure: Exception) {
    if (leftOut == null) throw failure
    leftOut += "$what was left out: ${failure.message}"
    null
}

/** One kind of setting. */
private inline fun <T> JSONObject.part(key: String, leftOut: MutableList<String>?, read: (JSONObject) -> T): T? =
    optJSONObject(key)?.let { o -> keep(leftOut, "The setting ${key.replace('_', ' ')}") { read(o) } }

internal fun JSONObject.manifest(): LanManifest {
    val notes = optJSONArray("notes")?.let { a -> MutableList(a.length()) { a.optString(it).take(1000) } } ?: mutableListOf()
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
        offers = if (!has("offers")) emptyList() else offers(notes),
        settings = optJSONObject("settings")?.readPortableSettings(notes) ?: LanPortableSettings(),
        sessions = optJSONArray("sessions")?.readSyncSessions(notes).orEmpty(),
        persistent = persistent,
        revoked = revoked,
        tombstones = optJSONObject("tombstones")?.readSyncTombstones() ?: LanSyncTombstones(),
        assets = optJSONArray("assets")?.readAssetOffers().orEmpty(),
        wire = optInt("wire", 0),
        covers = optBoolean("covers"),
        app = optString("app").take(40),
        rejected = optString("rejected").takeIf { it.isNotEmpty() },
        sentAt = optLong("sent_at", 0L),
        prefs = optJSONObject("prefs")?.let(LanPeerSyncPrefs::fromJson),
        prefsAt = optLong("prefs_at", 0L).coerceAtLeast(0L),
        differed = optJSONObject("differed")?.let(LanPeerSyncPrefs::fromJson),
        notes = notes,
    )
}

/** Entries that are not valid are left out: a deletion that can't be read deletes nothing. */
internal fun JSONObject.readSyncTombstones(): LanSyncTombstones {
    val deletedBooks = LinkedHashMap<String, Long>()
    optJSONObject("deleted_books")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (deletedBooks.size >= MaxLanTombstones) break
            val id = keys.next()
            if (!Digest.matches(id)) continue
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) deletedBooks[id] = ts
        }
    }
    val bookResets = LinkedHashMap<String, Long>()
    optJSONObject("book_resets")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (bookResets.size >= MaxLanTombstones) break
            val id = keys.next()
            if (!Digest.matches(id)) continue
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) bookResets[id] = ts
        }
    }
    val statsResetAt = optLong("stats_reset_at", 0L).coerceAtLeast(0L)
    val deletedSaved = LinkedHashMap<String, Map<String, Long>>()
    optJSONObject("deleted_saved_items")?.let { outer ->
        val bookKeys = outer.keys()
        while (bookKeys.hasNext()) {
            if (deletedSaved.size >= MaxLanTombstones) break
            val bookId = bookKeys.next()
            if (!Digest.matches(bookId)) continue
            val innerObj = outer.optJSONObject(bookId) ?: continue
            val inner = LinkedHashMap<String, Long>()
            val itemKeys = innerObj.keys()
            while (itemKeys.hasNext()) {
                if (inner.size >= MaxLanSavedItemsPerBook) break
                val itemId = itemKeys.next()
                if (itemId.isBlank() || itemId.encodeToByteArray().size > 64 || itemId.any(Char::isISOControl)) continue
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
            if (deletedVoices.size >= MaxLanTombstones) break
            val id = keys.next()
            if (!VoiceDigest.matches(id)) continue
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) deletedVoices[id] = ts
        }
    }
    val unmarkedRead = LinkedHashMap<String, Long>()
    optJSONObject("unmarked_read")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (unmarkedRead.size >= MaxLanTombstones) break
            val id = keys.next()
            if (!Digest.matches(id)) continue
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) unmarkedRead[id] = ts
        }
    }
    val deletedSessions = LinkedHashMap<String, Long>()
    optJSONObject("deleted_sessions")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (deletedSessions.size >= MaxLanTombstones) break
            val id = keys.next()
            if (id.isBlank() || id.encodeToByteArray().size > 64 || id.any(Char::isISOControl)) continue
            val ts = obj.optLong(id, 0L)
            if (ts > 0L) deletedSessions[id] = ts
        }
    }
    val deletedAudio = LinkedHashMap<String, Map<String, Long>>()
    optJSONObject("deleted_audio")?.let { outer ->
        val bookKeys = outer.keys()
        while (bookKeys.hasNext()) {
            if (deletedAudio.size >= MaxLanTombstones) break
            val bookId = bookKeys.next()
            if (!Digest.matches(bookId)) continue
            val innerObj = outer.optJSONObject(bookId) ?: continue
            val inner = LinkedHashMap<String, Long>()
            val relKeys = innerObj.keys()
            while (relKeys.hasNext()) {
                if (inner.size >= MaxLanAudioFilesPerBook) break
                val rel = relKeys.next()
                if (rel != "*" && !isValidAudioRelPath(rel)) continue
                val ts = innerObj.optLong(rel, 0L)
                if (ts > 0L) inner[rel] = ts
            }
            if (inner.isNotEmpty()) deletedAudio[bookId] = inner
        }
    }
    val rekeyedBooks = LinkedHashMap<String, LanRekeyTombstone>()
    optJSONObject("rekeyed_books")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (rekeyedBooks.size >= MaxLanTombstones) break
            val oldId = keys.next()
            val rkObj = obj.optJSONObject(oldId) ?: continue
            val newId = rkObj.optString("new_id").trim()
            val at = rkObj.optLong("at", 0L)
            if (!Digest.matches(oldId) || !Digest.matches(newId) || oldId == newId) continue
            if (at > 0L) rekeyedBooks[oldId] = LanRekeyTombstone(newId, at)
        }
    }
    val deletedAssets = LinkedHashMap<String, Long>()
    optJSONObject("deleted_assets")?.let { obj ->
        val keys = obj.keys()
        while (keys.hasNext()) {
            if (deletedAssets.size >= MaxLanTombstones) break
            val rawKey = keys.next()
            val nested = obj.optJSONObject(rawKey)
            if (nested != null) {
                val kind = rawKey.trim().lowercase()
                val nameKeys = nested.keys()
                while (nameKeys.hasNext()) {
                    if (deletedAssets.size >= MaxLanTombstones) break
                    val rawName = nameKeys.next()
                    val ts = nested.optLong(rawName, 0L)
                    val k = "$kind/${rawName.trim().lowercase()}"
                    if (kind.isNotEmpty() && rawName.trim().isNotEmpty() && k.length <= 220 && k.none(Char::isISOControl) && ts > 0L) {
                        deletedAssets[k] = maxOf(deletedAssets[k] ?: 0L, ts)
                    }
                }
            } else {
                val k = rawKey.trim().lowercase()
                val ts = obj.optLong(rawKey, 0L)
                if (k.isNotEmpty() && k.length <= 220 && '/' in k && k.none(Char::isISOControl) && ts > 0L) {
                    deletedAssets[k] = maxOf(deletedAssets[k] ?: 0L, ts)
                }
            }
        }
    }
    return LanSyncTombstones(
        deletedBooks, bookResets, statsResetAt, deletedSaved, deletedVoices, unmarkedRead,
        deletedSessions, deletedAudio, rekeyedBooks, deletedAssets,
    )
}

/** Books that are not valid are told in [leftOut]. Without a list, they are an error. */
internal fun JSONObject.offers(leftOut: MutableList<String>? = null): List<LanOffer> {
    val seen = hashSetOf<String>()
    return getJSONArray("offers").values { index ->
        val row = optJSONObject(index)
        keep(leftOut, "“${row?.optString("title").orEmpty().take(80)}”") { getJSONObject(index).offer(seen) }
    }.filterNotNull()
}

private fun JSONObject.offer(seen: MutableSet<String>): LanOffer {
    val row = this
    val id = row.digest("id")
    val title = row.getString("title")
    val filename = row.getString("filename")
    val format = ImportFormat.entries.firstOrNull { it.extension == row.getString("format") }
        ?: throw IOException("The desktop offered an unsupported book format.")
    val bytes = if (row.isNull("bytes")) null else row.getLong("bytes")
    val optionsObj = row.optJSONObject("options")
    val options = optionsObj?.readOptions()
    val optionsUpdatedAt = optionsObj?.optLong("updated_at", 0L)?.coerceAtLeast(0L) ?: 0L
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
    val analysisMeta = row.optJSONObject("analysis")
    if (!seen.add(id) || title.encodeToByteArray().size > 1024 || filename.encodeToByteArray().size > 255 ||
        filename.isBlank() || filename.any { it.isISOControl() || it in "/\\:" } ||
        bytes?.let { it !in 1..format.maxMiB.toLong() * 1024 * 1024 } == true ||
        (bytes == null && place == null && options == null && shelf == null && savedItems == null && audioFiles.isEmpty() && analysisMeta == null)) {
        throw IOException("The desktop sent an invalid book offer.")
    }
    val addedAt = row.optLong("added_at", 0L).coerceAtLeast(0L)
    return LanOffer(id, title, filename, format, bytes, place, options, shelf, savedItems, audioFiles, addedAt, optionsUpdatedAt, analysisMeta)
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
                row.optBoolean("analysis"),
            )
            val requested = submitted[selection.id]
            val reqAudio = requested?.audioFiles?.toHashSet().orEmpty()
            if (requested == null || !selection.selected || !seen.add(selection.id) ||
                selection.file && !requested.file || selection.place && !requested.place ||
                selection.options && !requested.options || selection.shelf && !requested.shelf ||
                selection.savedItems && !requested.savedItems ||
                selection.analysis && !requested.analysis ||
                selection.audioFiles.size != selection.audioFiles.distinct().size ||
                selection.audioFiles.any { it !in reqAudio }) {
                throw IOException("Desktop confirmed data outside the requests.")
            }
            selection
        }
    }
    val downloadSettings = optJSONObject("download_settings")?.readSettingsChoice() ?: LanSettingsChoice()
    val uploadSettings = optJSONObject("upload_settings")?.readSettingsChoice() ?: LanSettingsChoice()
    val downloadSessions = optBoolean("download_sessions")
    val uploadSessions = optBoolean("upload_sessions")
    if (!downloadSettings.within(proposal.downloadSettings) || !uploadSettings.within(proposal.uploadSettings.offered()) ||
        (downloadSessions && !proposal.downloadSessions) ||
        (uploadSessions && proposal.uploadSessions.isEmpty())) {
        throw IOException("Desktop confirmed settings or sessions outside the requests.")
    }
    val downloadAssets = optJSONArray("download_assets")?.values { getString(it) }.orEmpty()
    val uploadAssets = optJSONArray("upload_assets")?.values { getString(it) }.orEmpty()
    val allowedDlAssets = proposal.downloadAssets.toHashSet()
    val allowedUlAssets = proposal.uploadAssets.mapTo(hashSetOf()) { it.key }
    if (downloadAssets.size != downloadAssets.distinct().size || downloadAssets.any { it !in allowedDlAssets } ||
        uploadAssets.size != uploadAssets.distinct().size || uploadAssets.any { it !in allowedUlAssets }) {
        throw IOException("Desktop confirmed assets outside the requests.")
    }
    return LanPlan(
        choices("download", proposal.download),
        choices("upload", proposal.upload.map {
            LanChoice(
                it.id, it.bytes != null, it.place != null, it.options != null,
                it.shelf != null, it.savedItems != null, it.audioFiles.map(LanAudioFileOffer::path),
                it.analysisMetaJson != null,
            )
        }),
        downloadSettings,
        uploadSettings,
        downloadSessions,
        uploadSessions,
        downloadAssets,
        uploadAssets,
        optInt("progress", 0).also { require((it and proposal.progress) == it) },
        optJSONObject("have")?.let { o -> o.keys().asSequence().associateWith { o.optLong(it, 0L).coerceAtLeast(0L) } }.orEmpty(),
        optInt("review", 0).also { require((it and proposal.review) == it) },
        optJSONObject("progress_held")?.takeIf { it.optString("device").isNotEmpty() },
    )
}

/**
 * What the computer says it has done. This only counts and marks: what doesn't fit to what was
 * agreed is left out, and must not undo a sync that is done.
 */
internal fun JSONObject.receipt(
    picks: List<LanChoice>,
    agreedSettings: LanSettingsChoice = LanSettingsChoice(),
    agreedSessions: Int = 0,
): LanReceipt {
    fun strings(key: String): List<String> = optJSONArray(key)?.values { optString(it) }.orEmpty()
    fun ids(key: String, agreed: (LanChoice) -> Boolean): List<String> {
        val open = picks.filter(agreed).mapTo(hashSetOf()) { it.id }
        return strings(key).filter(open::remove)
    }
    return LanReceipt(
        ids("stored") { it.file },
        ids("places") { it.place },
        strings("errors").map { it.take(1000) },
        ids("options") { it.options },
        ids("shelf") { it.shelf },
        (optJSONObject("settings")?.readSettingsChoice() ?: LanSettingsChoice()).and(agreedSettings),
        ids("saved_items") { it.savedItems },
        optInt("sessions", 0).coerceIn(0, agreedSessions),
        optInt("audio_files", 0).coerceIn(0, picks.sumOf { it.audioFiles.size }),
        optInt("assets", 0).coerceIn(0, MaxSyncAssets),
        optInt("review_items", 0),
        optInt("review_media", 0),
        optInt("analyses", 0).coerceIn(0, picks.count { it.analysis }),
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
        optBoolean("finished"),
        if (has("progress_bps") && !isNull("progress_bps")) {
            optInt("progress_bps", -1).takeIf { it in 0..10_000 }
        } else {
            null
        },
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
    val titleAt = optLong("title_at", 0L).coerceAtLeast(0L)
    val seriesAt = optLong("series_at", 0L).coerceAtLeast(0L)
    val seriesCleared = optBoolean("series_cleared", false)
    val author = if (isNull("author")) null else optString("author", "").takeIf { it.encodeToByteArray().size <= 1024 }
    val authorAt = optLong("author_at", 0L).coerceAtLeast(0L)
    val cover = optJSONObject("cover")?.toString()
    return LanShelfMeta(title, series, seriesIndex, read, script, titleAt, seriesAt, seriesCleared, author, authorAt, cover)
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
    studiedLanguages = optBoolean("studied_languages"),
    readingPlan = optBoolean("reading_plan"),
    analysisOverrides = optBoolean("analysis_overrides"),
    hiddenRecent = optBoolean("hidden_recent"),
    goalHistory = optBoolean("goal_history"),
    customThemes = optBoolean("custom_themes"),
    readerPresets = optBoolean("reader_presets"),
    catalogues = optBoolean("catalogues"),
    ankiSettings = optBoolean("anki_settings"),
    ankiKnown = optBoolean("anki_known"),
    popupSettings = optBoolean("popup_settings"),
    readerPrefs = optBoolean("reader_prefs"),
    readingSpeeds = optBoolean("reading_speeds"),
    savedWords = optBoolean("saved_words"),
    comics = optBoolean("comics"),
    mascotSound = optBoolean("mascot_sound"),
    columnLayout = optBoolean("column_layout"),
    shortcuts = optBoolean("shortcuts"),
    dictManifest = optBoolean("dict_manifest"),
    ttsPrefs = optBoolean("tts_prefs"),
    bookStyleRatings = optBoolean("book_style_ratings"),
    userDictOverrides = optBoolean("user_dict_overrides"),
    appAppearance = optBoolean("app_appearance"),
)

/** Settings that are not valid are told in [leftOut]. Without a list, they are an error. */
internal fun JSONObject.readPortableSettings(leftOut: MutableList<String>? = null): LanPortableSettings {
    val direction = part("direction", leftOut) {
        LanDirectionSettings(
            it.getBoolean("vertical"),
            it.getBoolean("spread"),
            it.optBoolean("continuous_scroll", false),
        )
    }
    val typography = part("typography", leftOut) {
        val fontSize = it.textSize()
        val lineSpacing = it.getInt("line_spacing_hundredths")
        val paraSpacing = if (it.isNull("paragraph_spacing_hundredths") || !it.has("paragraph_spacing_hundredths")) {
            null
        } else it.getInt("paragraph_spacing_hundredths")
        val margins = it.getInt("margins_hundredths")
        if (fontSize == null || lineSpacing !in 100..300 ||
            (paraSpacing != null && paraSpacing !in 0..300) || margins !in 30..300) {
            throw IOException("The desktop sent invalid typography settings.")
        }
        LanTypographySettings(it.getBoolean("sans_default"), fontSize, lineSpacing, paraSpacing, margins)
    }
    val theme = part("theme", leftOut) {
        val id = it.getString("id")
        val paper = it.getString("paper")
        val ink = it.getString("ink")
        if (id.encodeToByteArray().size > 128 || id.any(Char::isISOControl) ||
            !HexColor.matches(paper) || !HexColor.matches(ink)) {
            throw IOException("The desktop sent an invalid reader theme.")
        }
        LanThemeSettings(id, it.getBoolean("dark"), paper, ink)
    }
    val dictionaries = part("dictionaries", leftOut) { d ->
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
    val vocabulary = part("vocabulary", leftOut) { v ->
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
                val lang = if (obj.isNull("lang") || !obj.has("lang")) null else obj.optString("lang").takeIf { it.isNotBlank() }
                val listId = obj.optString("id", "").trim()
                val updatedAt = obj.optLong("updated_at", 0L).coerceAtLeast(0L)
                val wordAdded = LinkedHashMap<String, Long>()
                obj.optJSONObject("word_added")?.let { m ->
                    m.keys().forEach { k ->
                        val t = m.optLong(k, 0L)
                        if (t > 0L) wordAdded[k] = t
                    }
                }
                val wordRemoved = LinkedHashMap<String, Long>()
                obj.optJSONObject("word_removed")?.let { m ->
                    m.keys().forEach { k ->
                        val t = m.optLong(k, 0L)
                        if (t > 0L) wordRemoved[k] = t
                    }
                }
                LanVocabularyListSync(name, obj.optBoolean("korean", false), wList, lang, listId, updatedAt,
                    wordAdded, wordRemoved, if (obj.isNull("enabled")) null else obj.getBoolean("enabled"))
            }
        } else emptyList()
        val langsMap = buildMap<String, LanVocabLangSync> {
            v.optJSONObject("langs")?.let { langsObj ->
                langsObj.keys().forEach { code ->
                    val o = langsObj.optJSONObject(code) ?: return@forEach
                    fun subInts(key: String): List<Int> {
                        val arr = o.optJSONArray(key) ?: return emptyList()
                        return List(arr.length()) { i -> arr.getInt(i) }
                    }
                    fun subWords(key: String): List<String> {
                        val arr = o.optJSONArray(key) ?: return emptyList()
                        return List(arr.length()) { i -> arr.getString(i) }
                    }
                    val bucket = LanVocabLangSync(
                        levels = subInts("levels"),
                        marked = subWords("marked"),
                        unknown = subWords("unknown"),
                        names = subWords("names"),
                        takenBack = subWords("taken_back"),
                    )
                    if (!bucket.isEmpty) put(code, bucket)
                }
            }
        }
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
            langs = langsMap,
            lists = lists,
            readBooks = v.optJSONArray("read_books")?.let { arr ->
                if (arr.length() > MaxLanReadBooks) throw IOException("Too many read books in sync payload.")
                List(arr.length()) { i ->
                    val o = arr.getJSONObject(i)
                    val id = o.getString("id")
                    if (!id.matches(Regex("[0-9a-f]{64}"))) throw IOException("The desktop sent an invalid read book.")
                    val wArr = o.optJSONArray("words")
                    val lang = if (o.isNull("lang") || !o.has("lang")) null else o.optString("lang").takeIf { it.isNotBlank() }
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
                        lang = lang,
                    )
                }
            }.orEmpty(),
            across = buildMap {
                v.optJSONObject("across")?.let { map ->
                    map.keys().forEach { code ->
                        if (code in ALL_VOCAB_LANGS) put(code, map.getJSONObject(code).acrossReading())
                    }
                }
            },
            takenBackZh = words("taken_back_zh"),
            takenBackKo = words("taken_back_ko"),
            lookups = v.optJSONArray("lookups")?.let { arr ->
                if (arr.length() > MaxLanLookups) throw IOException("Too many lookups in sync payload.")
                List(arr.length()) { i ->
                    val o = arr.getJSONObject(i)
                    val lang = if (o.isNull("lang") || !o.has("lang")) null else o.optString("lang").takeIf { it.isNotBlank() }
                    LanLookup(
                        word = o.getString("word"),
                        korean = o.optBoolean("korean", false),
                        count = o.optInt("count", 0),
                        first = o.optLong("first", 0L),
                        last = o.optLong("last", 0L),
                        book = o.optString("book"),
                        lang = lang,
                    )
                }.filter { it.word.isNotBlank() && it.count > 0 }
            }.orEmpty(),
            levelStates = buildMap {
                v.optJSONObject("level_states")?.let { m ->
                    m.keys().forEach { k ->
                        val t = m.optLong(k, 0L)
                        if (t != 0L) put(k, t)
                    }
                }
            },
            wordStates = buildMap {
                v.optJSONObject("word_states")?.let { outer ->
                    outer.keys().forEach { langTag ->
                        val innerObj = outer.optJSONObject(langTag) ?: return@forEach
                        val inner = LinkedHashMap<String, LanVocabWordMark>()
                        innerObj.keys().forEach { w ->
                            val mo = innerObj.optJSONObject(w) ?: return@forEach
                            val st = mo.optString("status", "")
                            val at = mo.optLong("at", 0L)
                            if (st.isNotEmpty() && at > 0L) inner[w] = LanVocabWordMark(st, at)
                        }
                        if (inner.isNotEmpty()) put(langTag, inner)
                    }
                }
            },
            nameStates = buildMap {
                v.optJSONObject("name_states")?.let { outer ->
                    outer.keys().forEach { langTag ->
                        val innerObj = outer.optJSONObject(langTag) ?: return@forEach
                        val inner = LinkedHashMap<String, Long>()
                        innerObj.keys().forEach { w ->
                            val t = innerObj.optLong(w, 0L)
                            if (t != 0L) inner[w] = t
                        }
                        if (inner.isNotEmpty()) put(langTag, inner)
                    }
                }
            },
            takenBackStates = buildMap {
                v.optJSONObject("taken_back_states")?.let { outer ->
                    outer.keys().forEach { langTag ->
                        val innerObj = outer.optJSONObject(langTag) ?: return@forEach
                        val inner = LinkedHashMap<String, Long>()
                        innerObj.keys().forEach { w ->
                            val t = innerObj.optLong(w, 0L)
                            if (t != 0L) inner[w] = t
                        }
                        if (inner.isNotEmpty()) put(langTag, inner)
                    }
                }
            },
            deletedLists = buildMap {
                v.optJSONObject("deleted_lists")?.let { m ->
                    m.keys().forEach { k ->
                        val t = m.optLong(k, 0L)
                        if (t > 0L) put(k, t)
                    }
                }
            },
            lookupRemoved = buildMap {
                v.optJSONObject("lookup_removed")?.let { m ->
                    m.keys().forEach { k ->
                        val t = m.optLong(k, 0L)
                        if (t > 0L) put(k, t)
                    }
                }
            },
        )
        if (cfg.readBooks.sumOf { it.words.size } > MaxLanReadWords ||
            cfg.across.values.sumOf { it.words.size } > MaxLanReadWords ||
            cfg.across.any { (tag, snap) ->
                snap.profiles.toInt() > cfg.readBooks.count {
                    !it.noWords && normalizeVocabLang(it.lang ?: if (it.korean) "ko" else "zh") == tag
                }
            }
        ) {
            throw IOException("Too many read-book words in sync payload.")
        }
        val langWords = cfg.langs.values.sumOf { it.marked.size + it.unknown.size + it.names.size }
        val langTaken = cfg.langs.values.sumOf { it.takenBack.size }
        val total = cfg.markedZh.size + cfg.unknownZh.size + cfg.namesZh.size +
            cfg.markedKo.size + cfg.unknownKo.size + cfg.namesKo.size +
            langWords + cfg.lists.sumOf { it.words.size }
        if (total > MaxLanVocabWords || cfg.takenBackZh.size + cfg.takenBackKo.size + langTaken > MaxLanVocabWords) {
            throw IOException("Too many vocabulary entries in sync payload.")
        }
        cfg
    }
    val tracker = part("tracker", leftOut) { t ->
        LanTrackerSettings(
            dailyGoalMinutes = t.optInt("daily_goal_minutes", 25).coerceIn(0, 600),
            dailyGoalChars = t.optInt("daily_goal_chars", 0).coerceIn(0, 200_000),
            idleMinutes = t.optInt("idle_minutes", 10).coerceIn(0, 60),
            dayStartHour = t.optInt("day_start_hour", 4).coerceIn(0, 23),
            weekStartDay = if (t.has("week_start_day") && !t.isNull("week_start_day")) {
                t.optInt("week_start_day", 0).coerceIn(0, 6)
            } else {
                null
            },
            autoStart = t.optBoolean("auto_start", true),
            goalListening = t.optBoolean("goal_listening", false),
            speedAudio = t.optBoolean("speed_audio", false),
            sessionSummaryPopup = t.optBoolean("session_summary_popup", true),
            sessionMergeGapMinutes = if (t.has("session_merge_gap_minutes") && !t.isNull("session_merge_gap_minutes")) {
                t.optInt("session_merge_gap_minutes", 15).coerceIn(0, 120)
            } else {
                null
            },
            reminders = t.optJSONObject("reminders")?.let { r ->
                val rawCat = if (r.isNull("cat") || !r.has("cat")) {
                    null
                } else {
                    r.optString("cat").trim().takeIf { it.isNotEmpty() && it.length <= 32 }
                }
                LanReminderSettings(
                    on = r.optBoolean("on", false),
                    aloud = r.optBoolean("aloud", true),
                    cat = rawCat,
                    eyesOn = r.optBoolean("eyes_on", true),
                    eyesMins = r.optInt("eyes_mins", 20).coerceIn(5, 120),
                    postureOn = r.optBoolean("posture_on", true),
                    postureMins = r.optInt("posture_mins", 30).coerceIn(5, 120),
                    waterOn = r.optBoolean("water_on", true),
                    waterMins = r.optInt("water_mins", 60).coerceIn(5, 120),
                )
            },
        )
    }
    val customColumns = part("custom_columns", leftOut) { it.readCustomColumnsSync(filterBookIds = true) }?.takeIf { it.any }
    val skipHapax = if (isNull("skip_hapax") || !has("skip_hapax")) null else keep(leftOut, "The setting skip hapax") { getBoolean("skip_hapax") }
    val lastingtales = part("lastingtales", leftOut) { it.readLastingTalesSync() }?.takeIf { it.any }
    val studiedLanguages = optJSONArray("studied_languages")?.let { arr ->
        val allowed = BookLanguage.supportedCodeSet
        List(arr.length().coerceAtMost(16)) { i -> arr.optString(i).trim().lowercase() }
            .filter { it in allowed }
            .distinct()
    }
    val updatedAtObj = optJSONObject("updated_at")
    val updatedAt = LinkedHashMap<String, Long>()
    if (updatedAtObj != null) {
        val keys = updatedAtObj.keys()
        while (keys.hasNext()) {
            if (updatedAt.size >= 128) break
            val k = keys.next()
            val v = updatedAtObj.optLong(k, 0L)
            if (k.isNotEmpty() && k.length <= 64 && v > 0L) updatedAt[k] = v
        }
    }
    // Keep negotiation consistent with the embedded clocks used at apply time.
    listOf("anki_config", "popup_settings", "reader_prefs", "reading_speeds", "mascot_sound", "column_layout", "tts_prefs", "app_appearance", "dict_manifest", "shortcuts").forEach { key ->
        val data = optJSONObject(key) ?: return@forEach
        val at = maxOf(data.optLong("updated_at"), if (key == "shortcuts") data.optLong("android_updated_at") else 0L)
        if (at > (updatedAt[key] ?: 0L)) updatedAt[key] = at
    }
    val formFactor = if (isNull("form_factor") || !has("form_factor")) null else optString("form_factor").trim().takeIf { it.isNotEmpty() }
    val layoutByForm = LinkedHashMap<String, LanFormFactorLayoutSettings>()
    optJSONObject("layout_by_form")?.let { lObj ->
        lObj.keys().forEach { form ->
            val lo = lObj.optJSONObject(form) ?: return@forEach
            val fs = lo.textSize()
            val m = lo.optInt("margins_hundredths", 0)
            if (fs != null && m in 30..300) {
                val ps = if (lo.isNull("paragraph_spacing_hundredths") || !lo.has("paragraph_spacing_hundredths")) null else lo.optInt("paragraph_spacing_hundredths")
                layoutByForm[form] = LanFormFactorLayoutSettings(
                    fontSize = fs,
                    marginsHundredths = m,
                    spread = lo.optBoolean("spread", false),
                    lineSpacingHundredths = lo.optInt("line_spacing_hundredths", 155).coerceIn(100, 300),
                    paragraphSpacingHundredths = ps?.coerceIn(0, 300),
                    continuousScroll = lo.optBoolean("continuous_scroll", false),
                    vertical = lo.optBoolean("vertical", false),
                    sansDefault = lo.optBoolean("sans_default", false),
                )
            }
        }
    }
    return LanPortableSettings(
        direction = direction,
        typography = typography,
        theme = theme,
        dictionaries = dictionaries,
        vocabulary = vocabulary,
        tracker = tracker,
        customColumns = customColumns,
        skipHapax = skipHapax,
        lastingtales = lastingtales,
        studiedLanguages = studiedLanguages,
        updatedAt = updatedAt,
        formFactor = formFactor,
        layoutByForm = layoutByForm,
        readingPlanJson = optJSONObject("reading_plan"),
        analysisOverridesJson = optJSONObject("analysis_overrides"),
        hiddenRecentJson = optJSONObject("hidden_recent"),
        goalHistoryJson = optJSONObject("goal_history"),
        customThemesJson = optJSONObject("custom_themes"),
        readerPresetsJson = optJSONObject("reader_presets"),
        cataloguesJson = optJSONObject("catalogues"),
        ankiConfigJson = optJSONObject("anki_config"),
        ankiKnownJson = optJSONObject("anki_known"),
        popupSettingsJson = optJSONObject("popup_settings"),
        readerPrefsJson = optJSONObject("reader_prefs"),
        readingSpeedsJson = optJSONObject("reading_speeds"),
        savedWordsJson = optJSONObject("saved_words"),
        comicsJson = optJSONObject("comics"),
        mascotSoundJson = optJSONObject("mascot_sound"),
        columnLayoutJson = optJSONObject("column_layout"),
        shortcutsJson = optJSONObject("shortcuts"),
        dictManifestJson = optJSONObject("dict_manifest"),
        ttsPrefsJson = optJSONObject("tts_prefs"),
        bookStyleRatingsJson = optJSONObject("book_style_ratings"),
        userDictOverridesJson = optJSONObject("user_dict_overrides"),
        appAppearanceJson = optJSONObject("app_appearance"),
    )
}

internal fun JSONObject.readCustomColumnsSync(filterBookIds: Boolean = true): LanCustomColumnsSync {
    val colsArr = optJSONArray("columns")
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
                uid = o.optString("uid", "").trim().take(64),
                renamedAt = o.optLong("renamed_at", 0L).coerceAtLeast(0L),
            )
        }.filter { it.id.isNotEmpty() && it.name.isNotEmpty() }
    } else emptyList()
    val valuesObj = optJSONObject("values")
    val valueRestsObj = optJSONObject("value_rests")
    val values = LinkedHashMap<String, Map<String, String>>()
    if (valuesObj != null) {
        val bookKeys = valuesObj.keys()
        while (bookKeys.hasNext()) {
            if (values.size >= MaxLanCustomColumnBooks) break
            val bookId = bookKeys.next()
            if (filterBookIds && !Digest.matches(bookId)) continue
            val rowObj = valuesObj.optJSONObject(bookId) ?: continue
            val restRowObj = valueRestsObj?.optJSONObject(bookId)
            val row = LinkedHashMap<String, String>()
            val colKeys = rowObj.keys()
            while (colKeys.hasNext()) {
                val colId = colKeys.next()
                val rawVal = rowObj.optString(colId) + restRowObj?.optString(colId, "").orEmpty()
                val v = rawVal.trim()
                if (colId.length <= 64 && v.isNotEmpty() && v.encodeToByteArray().size <= MaxSyncTextBytes) row[colId] = v
            }
            if (row.isNotEmpty()) values[bookId] = row
        }
    }
    val updatedObj = optJSONObject("updated")
    val updated = LinkedHashMap<String, Map<String, Long>>()
    if (updatedObj != null) {
        val bookKeys = updatedObj.keys()
        while (bookKeys.hasNext()) {
            if (updated.size >= MaxLanCustomColumnBooks) break
            val bookId = bookKeys.next()
            if (filterBookIds && !Digest.matches(bookId)) continue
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
    val deletedObj = optJSONObject("deleted_columns")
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
    return LanCustomColumnsSync(cols, values, updated, deletedColumns)
}

internal fun JSONObject.readLastingTalesSync(): LanLastingTalesSync {
    val linksObj = optJSONObject("links")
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
    val removedObj = optJSONObject("removed")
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
    val postMode = if (isNull("post_mode") || !has("post_mode")) null else optString("post_mode").take(32)
    val fetchOnStart = if (isNull("fetch_journeys_on_start") || !has("fetch_journeys_on_start")) null else getBoolean("fetch_journeys_on_start")
    val settingsUpdatedAt = optLong("settings_updated_at", 0L).coerceAtLeast(0L)
    return LanLastingTalesSync(links, removed, postMode, fetchOnStart, settingsUpdatedAt)
}

internal fun JSONArray.readSavedItems(): List<LanSavedItem> {
    if (length() > MaxLanSavedItemsPerBook) throw IOException("Too many saved items for one book.")
    return List(length()) { i ->
        val row = getJSONObject(i)
        val id = row.getString("id")
        val spine = row.getInt("spine")
        val start = row.getInt("start")
        val end = row.getInt("end")
        val passageBase = if (row.isNull("passage") || !row.has("passage")) null else row.getString("passage")
        val passage = passageBase?.let { it + row.optString("passage_rest", "") }
        val note = row.optString("note", "") + row.optString("note_rest", "")
        if (id.isBlank() || id.encodeToByteArray().size > 64 || id.any(Char::isISOControl) ||
            spine < 0 || start < 0 || end < start ||
            (passage?.encodeToByteArray()?.size ?: 0) > MaxSyncTextBytes || note.encodeToByteArray().size > MaxSyncTextBytes) {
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

/** Sessions that are not valid are told in [leftOut]. Without a list, they are an error. */
internal fun JSONArray.readSyncSessions(leftOut: MutableList<String>? = null): List<LanSyncSession> {
    if (leftOut == null && length() > MaxSyncSessions) throw IOException("Too many reading sessions in this transfer.")
    val seen = hashSetOf<String>()
    return List(minOf(length(), MaxSyncSessions)) { i ->
        keep(leftOut, "A reading session") { getJSONObject(i).session(seen) }
    }.filterNotNull()
}

private fun JSONObject.session(seen: MutableSet<String>): LanSyncSession {
    val row = this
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
    val lang = if (row.isNull("lang") || !row.has("lang")) null else row.optString("lang").takeIf { it.isNotBlank() }
    val startProgressBps = if (row.isNull("start_progress_bps") || !row.has("start_progress_bps")) null else row.optInt("start_progress_bps", -1)
    val endProgressBps = if (row.isNull("end_progress_bps") || !row.has("end_progress_bps")) null else row.optInt("end_progress_bps", -1)
    if ((startProgressBps != null && startProgressBps !in 0..10_000) ||
        (endProgressBps != null && endProgressBps !in 0..10_000)) {
        throw IOException("The desktop sent a reading session with out-of-range totals.")
    }
    return LanSyncSession(
        id, bookId, bookTitle, korean, dayEpoch, startedSecs, endedSecs,
        readSecs, readChars, listenSecs, listenChars, pageTurns, audioSecsMs, audioChars, lang,
        startProgressBps, endProgressBps,
    )
}

internal fun ImportOptions.lanJson(updatedAt: Long = 0L): JSONObject = JSONObject()
    .put("encoding", encoding.wire)
    .put("language", language.native.name.lowercase())
    .put("traditional", when (language) {
        ImportLanguage.Simplified -> false
        ImportLanguage.Traditional -> true
        else -> JSONObject.NULL
    })
    .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }

internal fun JSONObject.readOptions(): ImportOptions {
    val encoding = ImportEncoding.entries.firstOrNull { it.wire == getString("encoding") }
        ?: throw IOException("The desktop offered an unsupported TXT encoding.")
    val language = when (getString("language")) {
        "auto" -> ImportLanguage.Auto
        "korean" -> ImportLanguage.Korean
        "japanese" -> ImportLanguage.Japanese
        "english" -> ImportLanguage.English
        "german" -> ImportLanguage.German
        "french" -> ImportLanguage.French
        "spanish" -> ImportLanguage.Spanish
        "indonesian" -> ImportLanguage.Indonesian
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
    if (length() > MaxSyncSessions) throw IOException("Too many entries in this transfer.")
    return List(length()) { read(it) }
}
