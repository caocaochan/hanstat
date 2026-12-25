package io.github.caocaochan.hanstat

import android.content.Context
import android.util.AtomicFile
import android.util.Log
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.ankiPictureTag
import java.io.File
import java.io.FileNotFoundException
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

/** Audio or a picture of a waiting card. [mark] stands in the card's fields until AnkiDroid has the file. */
internal data class AnkiWaitingMedia(val file: String, val name: String, val picture: Boolean) {
    val mark: String get() = "[yedu-media:$file]"
}

/** A card made while AnkiDroid did not answer. [error]: why AnkiDroid refused it since. */
internal data class AnkiWaitingCard(
    val id: String,
    val language: BookLanguage,
    val word: String,
    val headword: String,
    val fields: List<String>,
    val fieldNames: List<String>,
    val profile: AnkiCardProfile,
    val force: Boolean = false,
    val media: List<AnkiWaitingMedia> = emptyList(),
    val warning: String? = null,
    val bookId: String = "",
    val dictionary: String? = null,
    val error: String? = null,
)

/** The waiting cards and their audio and pictures, in `files/anki-waiting`. */
internal class AnkiWaitingStore(filesDir: File, private val anki: AnkiDroidStore) {
    private val dir = File(filesDir, "anki-waiting")
    private val file = AtomicFile(File(dir, "cards.json"))

    @Synchronized
    fun cards(): List<AnkiWaitingCard> {
        val raw = try {
            file.readFully().decodeToString()
        } catch (_: FileNotFoundException) {
            return emptyList()
        }
        return try {
            val list = JSONArray(raw)
            (0 until list.length()).map { read(list.getJSONObject(it)) }
        } catch (e: Exception) {
            Log.w("AnkiWaiting", "Set aside unreadable waiting cards", e)
            file.baseFile.renameTo(File(dir, "cards-unreadable-${System.currentTimeMillis()}.json"))
            emptyList()
        }
    }

    /** Copies [source] for a waiting card. */
    fun keepMedia(source: File, name: String, picture: Boolean): AnkiWaitingMedia {
        dir.mkdirs()
        val copy = File(dir, "${UUID.randomUUID()}.${source.extension}")
        source.copyTo(copy)
        return AnkiWaitingMedia(copy.name, name, picture)
    }

    @Synchronized
    fun put(card: AnkiWaitingCard) = write(cards().filterNot { it.id == card.id } + card)

    @Synchronized
    fun remove(card: AnkiWaitingCard) {
        write(cards().filterNot { it.id == card.id })
        dropMedia(card.media)
    }

    fun dropMedia(media: List<AnkiWaitingMedia>) = media.forEach { File(dir, it.file).delete() }

    /** Adds [card] to the AnkiDroid collection in [state]. The card stays here; see [remove]. */
    fun deliver(card: AnkiWaitingCard, state: AnkiDroidState): AnkiAddResult {
        val profile = card.profile
        val model = state.models.firstOrNull { it.id == profile.modelId }
            ?: return AnkiAddResult.Failed("The note type “${profile.modelName}” is no longer in AnkiDroid.")
        if (state.decks.none { it.id == profile.deckId }) {
            return AnkiAddResult.Failed("The deck “${profile.deckName}” is no longer in AnkiDroid.")
        }
        val missing = mutableSetOf<String>()
        val tags = card.media.associate { media ->
            val stored = anki.storeMedia(File(dir, media.file), media.name)
            if (stored == null) missing += if (media.picture) "picture unavailable" else "audio unavailable"
            media.mark to stored?.let { if (media.picture) ankiPictureTag(it) else "[sound:$it]" }.orEmpty()
        }
        // By name: the note type may have got other fields since.
        val byName = card.fieldNames.zip(card.fields).toMap()
        val fields = model.fields.map { name ->
            tags.entries.fold(byName[name].orEmpty()) { text, (mark, tag) -> text.replace(mark, tag) }
        }
        val result = anki.addNoteFields(profile, model, fields, forceDuplicate = card.force)
        return if (result is AnkiAddResult.Added) result.copy(warning = (listOfNotNull(card.warning) + missing).joinToString(", ").ifEmpty { null }) else result
    }

    private fun write(cards: List<AnkiWaitingCard>) {
        dir.mkdirs()
        val out = file.startWrite()
        try {
            out.write(JSONArray(cards.map(::json)).toString().encodeToByteArray())
            file.finishWrite(out)
        } catch (e: Exception) {
            file.failWrite(out)
            throw e
        }
    }

    private fun json(card: AnkiWaitingCard) = JSONObject()
        .put("id", card.id)
        .put("language", card.language.name)
        .put("word", card.word)
        .put("headword", card.headword)
        .put("fields", JSONArray(card.fields))
        .put("field_names", JSONArray(card.fieldNames))
        .put("profile", ankiProfileJson(card.profile))
        .put("force", card.force)
        .put("media", JSONArray(card.media.map { JSONObject().put("file", it.file).put("name", it.name).put("picture", it.picture) }))
        .put("book", card.bookId)
        .putOpt("warning", card.warning)
        .putOpt("dictionary", card.dictionary)
        .putOpt("error", card.error)

    private fun read(json: JSONObject): AnkiWaitingCard {
        fun strings(key: String) = json.getJSONArray(key).let { list -> List(list.length()) { list.getString(it) } }
        fun optional(key: String) = if (json.has(key)) json.getString(key) else null
        val media = json.getJSONArray("media")
        return AnkiWaitingCard(
            id = json.getString("id"),
            language = BookLanguage.valueOf(json.getString("language")),
            word = json.getString("word"),
            headword = json.getString("headword"),
            fields = strings("fields"),
            fieldNames = strings("field_names"),
            profile = ankiProfile(json.getJSONObject("profile")),
            force = json.getBoolean("force"),
            media = List(media.length()) { i ->
                media.getJSONObject(i).let { AnkiWaitingMedia(it.getString("file"), it.getString("name"), it.getBoolean("picture")) }
            },
            warning = optional("warning"),
            bookId = json.getString("book"),
            dictionary = optional("dictionary"),
            error = optional("error"),
        )
    }
}

internal const val ANKI_NOT_ANSWERING = "AnkiDroid isn't answering"

internal fun openAnkiDroid(context: Context) {
    val intent = context.packageManager.getLaunchIntentForPackage(ANKIDROID_PACKAGE) ?: return
    runCatching { context.startActivity(intent) }.onFailure { Log.w("AnkiWaiting", "Couldn't open AnkiDroid", it) }
}

@Composable
internal fun AnkiNotAnswering(onRetry: () -> Unit) {
    val context = LocalContext.current
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OperationStatus(ANKI_NOT_ANSWERING, failed = true)
        Text(
            "Open AnkiDroid once, then come back. New cards wait here until then.",
            color = LocalYedu.current.muted,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Button(onClick = { openAnkiDroid(context) }) { Text("Open AnkiDroid") }
            TextButton(onClick = onRetry) { Text("Check again") }
        }
        Text(
            "If this happens often, your phone probably stops AnkiDroid in the background. In the phone's settings, " +
                "let AnkiDroid start by itself or from other apps, and don't restrict its battery use.",
            style = MaterialTheme.typography.bodySmall,
            color = LocalYedu.current.muted,
        )
    }
}

/** Settings → Anki: the cards AnkiDroid doesn't have yet. */
@Composable
internal fun AnkiWaitingCards(cards: List<AnkiWaitingCard>, onAdd: () -> Unit, onDelete: (AnkiWaitingCard) -> Unit) {
    val p = LocalYedu.current
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeading("Waiting for AnkiDroid")
        cards.forEach { card ->
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(card.word)
                    Text(
                        card.error ?: card.profile.deckName,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (card.error != null) p.red else p.muted,
                    )
                }
                TextButton(onClick = { onDelete(card) }) { Text("Delete") }
            }
        }
        Button(onClick = onAdd) { Text("Add now") }
    }
}
