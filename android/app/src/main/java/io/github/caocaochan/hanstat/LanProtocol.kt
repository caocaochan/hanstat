package io.github.caocaochan.hanstat

import android.net.Uri
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import java.io.IOException
import org.json.JSONArray
import org.json.JSONObject

internal const val LanVersion = 1
internal const val MaxLanFrame = 2 * 1024 * 1024
internal const val MaxLanBooks = 500
private val Digest = Regex("[0-9a-f]{64}")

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
) {
    fun json() = JSONObject()
        .put("locator", JSONObject().put("spine", position.spine.toLong()).put("source", position.source.toLong()))
        .put("revision", revision)
        .put("base", base ?: JSONObject.NULL)
        .put("passage", passage?.json() ?: JSONObject.NULL)
}

internal enum class LanPlaceChange { Apply, Same, Older, Conflict }

internal fun comparePlaces(local: LanPlace?, incoming: LanPlace): LanPlaceChange = when {
    local == null -> LanPlaceChange.Apply
    local.position == incoming.position -> LanPlaceChange.Same
    local.revision == incoming.revision -> LanPlaceChange.Conflict
    incoming.base == local.revision -> LanPlaceChange.Apply
    local.base == incoming.revision -> LanPlaceChange.Older
    else -> LanPlaceChange.Conflict
}

internal data class LanOffer(
    val id: String,
    val title: String,
    val filename: String,
    val format: ImportFormat,
    val bytes: Long?,
    val place: LanPlace?,
    val options: ImportOptions? = null,
) {
    fun json() = JSONObject().put("id", id).put("title", title).put("filename", filename)
        .put("format", format.extension).put("bytes", bytes ?: JSONObject.NULL).put("place", place?.json() ?: JSONObject.NULL)
        .put("options", options?.lanJson() ?: JSONObject.NULL)
}

internal data class LanChoice(val id: String, val file: Boolean = false, val place: Boolean = false, val options: Boolean = false) {
    val selected get() = file || place || options
    fun json() = JSONObject().put("id", id).put("file", file).put("place", place).put("options", options)
}

internal data class LanProposal(val download: List<LanChoice>, val upload: List<LanOffer>) {
    fun json() = JSONObject().put("download", JSONArray(download.map(LanChoice::json)))
        .put("upload", JSONArray(upload.map(LanOffer::json)))
}

internal data class LanPlan(val download: List<LanChoice>, val upload: List<LanChoice>)

internal data class LanReceipt(val stored: List<String>, val places: List<String>, val errors: List<String>, val options: List<String> = emptyList()) {
    fun json() = JSONObject().put("stored", JSONArray(stored)).put("places", JSONArray(places)).put("errors", JSONArray(errors))
        .put("options", JSONArray(options))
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
        val place = row.optJSONObject("place")?.let { record ->
            val locator = record.getJSONObject("locator")
            LanPlace(
                SourcePosition(locator.uint("spine"), locator.uint("source")),
                record.digest("revision"),
                if (record.isNull("base")) null else record.digest("base"),
                record.optJSONObject("passage")?.let {
                    val encoding = if (it.isNull("encoding")) null else it.getString("encoding")
                    val chapter = it.getString("chapter")
                    val excerpt = it.getString("excerpt")
                    if ((encoding?.length ?: 0) > 64 || chapter.encodeToByteArray().size > 1024 || excerpt.encodeToByteArray().size > 512) {
                        throw IOException("The desktop sent an invalid reading passage.")
                    }
                    LanPassage(encoding, chapter, excerpt)
                },
            )
        }
        if (!seen.add(id) || title.encodeToByteArray().size > 1024 || filename.encodeToByteArray().size > 255 ||
            filename.isBlank() || filename.any { it.isISOControl() || it in "/\\:" } ||
            bytes?.let { it !in 1..format.maxMiB.toLong() * 1024 * 1024 } == true || (bytes == null && place == null && options == null)) {
            throw IOException("The desktop sent an invalid book offer.")
        }
        LanOffer(id, title, filename, format, bytes, place, options)
    }
}

internal fun JSONObject.confirmedPlan(proposal: LanProposal): LanPlan {
    fun choices(key: String, allowed: List<LanChoice>): List<LanChoice> {
        val submitted = allowed.associateBy { it.id }
        val seen = hashSetOf<String>()
        return getJSONArray(key).values { index ->
            val row = getJSONObject(index)
            val selection = LanChoice(row.digest("id"), row.getBoolean("file"), row.getBoolean("place"), row.optBoolean("options"))
            val requested = submitted[selection.id]
            if (requested == null || !selection.selected || !seen.add(selection.id) ||
                selection.file && !requested.file || selection.place && !requested.place || selection.options && !requested.options) {
                throw IOException("Desktop confirmed data outside the requests.")
            }
            selection
        }
    }
    return LanPlan(choices("download", proposal.download), choices("upload", proposal.upload.map {
        LanChoice(it.id, it.bytes != null, it.place != null, it.options != null)
    }))
}

internal fun JSONObject.receipt(picks: List<LanChoice>): LanReceipt {
    val files = picks.filter { it.file }.mapTo(hashSetOf()) { it.id }
    val positions = picks.filter { it.place }.mapTo(hashSetOf()) { it.id }
    val options = picks.filter { it.options }.mapTo(hashSetOf()) { it.id }
    val stored = getJSONArray("stored").values { getString(it) }
    val places = getJSONArray("places").values { getString(it) }
    val changed = optJSONArray("options")?.values { getString(it) }.orEmpty()
    if (stored.size != stored.distinct().size || places.size != places.distinct().size ||
        stored.any { it !in files } || places.any { it !in positions } || changed.any { it !in options } ||
        changed.size != changed.distinct().size) {
        throw IOException("Desktop reported data outside the confirmed transfer.")
    }
    return LanReceipt(stored, places, getJSONArray("errors").values { getString(it).take(1000) }, changed)
}

private fun ImportOptions.lanJson(): JSONObject = JSONObject()
    .put("encoding", encoding.wire)
    .put("language", language.native.name.lowercase())
    .put("traditional", when (language) {
        ImportLanguage.Simplified -> false
        ImportLanguage.Traditional -> true
        else -> JSONObject.NULL
    })

private fun JSONObject.readOptions(): ImportOptions {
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

private fun JSONObject.digest(name: String): String = getString(name).takeIf(Digest::matches)
    ?: throw IOException("An invalid sync record was received.")

private fun JSONObject.uint(name: String): UInt {
    val value = getLong(name)
    if (value < 0 || value > UInt.MAX_VALUE.toLong()) throw IOException("The chapter position is invalid.")
    return value.toUInt()
}

private fun <T> JSONArray.values(read: JSONArray.(Int) -> T): List<T> {
    if (length() > MaxLanBooks) throw IOException("Too many books in this transfer.")
    return List(length()) { read(it) }
}
