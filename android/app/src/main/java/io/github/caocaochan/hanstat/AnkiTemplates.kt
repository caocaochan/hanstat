package io.github.caocaochan.hanstat

import android.util.Log
import io.github.caocaochan.hanstat.readerbridge.AnkiFreqDictInput
import io.github.caocaochan.hanstat.readerbridge.AnkiFreqValueInput
import io.github.caocaochan.hanstat.readerbridge.AnkiGlossInput
import io.github.caocaochan.hanstat.readerbridge.AnkiTemplateInput
import io.github.caocaochan.hanstat.readerbridge.AnkiUtf16Range
import io.github.caocaochan.hanstat.readerbridge.GlossLineKind
import io.github.caocaochan.hanstat.readerbridge.ankiDefaultFieldTemplate
import io.github.caocaochan.hanstat.readerbridge.ankiExpandTemplate
import io.github.caocaochan.hanstat.readerbridge.ankiExtractMultiSpanClozeUtf16
import io.github.caocaochan.hanstat.readerbridge.ankiExtractSentenceClozeUtf16
import io.github.caocaochan.hanstat.readerbridge.ankiFreqMarkerName as nativeAnkiFreqMarkerName
import io.github.caocaochan.hanstat.readerbridge.ankiResolveScripts
import io.github.caocaochan.hanstat.readerbridge.ankiStandardMarkers
import io.github.caocaochan.hanstat.readerbridge.foldChineseS2t as nativeFoldChineseS2t
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

internal data class AnkiMarkerInfo(val marker: String, val description: String)

internal val ANKI_STANDARD_MARKERS: List<AnkiMarkerInfo> by lazy {
    ankiStandardMarkers().map { AnkiMarkerInfo(it.marker, it.description) }
}

/** Guess a Yomitan template for [field] from its name via `hanstat_reading_core::anki_template`. */
internal fun defaultAnkiTemplate(field: String, first: Boolean): String =
    ankiDefaultFieldTemplate(field, first)

internal fun ankiDefaultFields(fieldNames: List<String>): List<Pair<String, String>> =
    fieldNames.mapIndexed { index, name -> name to defaultAnkiTemplate(name, index == 0) }

/** Slug for `{single-frequency-NAME}` via `hanstat_reading_core::anki_template`. */
internal fun ankiFreqMarkerName(title: String): String =
    nativeAnkiFreqMarkerName(title)

/** Exact OpenCC Simplified → Traditional conversion via `hanstat_reading_core::script::fold_s2t`. */
internal fun foldChineseS2t(text: String): String = nativeFoldChineseS2t(text)

internal data class AnkiSentenceCloze(
    val prefix: String = "",
    val body: String = "",
    val suffix: String = "",
    val multiSpanHtml: String = "",
) {
    val full: String get() = prefix + body + suffix
}

internal data class AnkiCardContext(
    val word: String,
    val language: BookLanguage,
    val bookTitle: String,
    val cloze: AnkiSentenceCloze = AnkiSentenceCloze(),
    val group: DictionaryLookupGroup? = null,
    val typedReading: String = "",
    val typedDefinition: String = "",
    val plainMeaningFallback: String = "",
    val frequencyDictTitles: List<String> = emptyList(),
    val wordAudioTag: String = "",
    val sentenceAudioTag: String = "",
    val bookId: String? = null,
    val chapterSpine: Int? = null,
    val picture: CardPicture? = null,
    /** UTF-16 units into the chapter; in a comic which bubble of the page. */
    val offset: Int? = null,
    val comic: Boolean = false,
    /** The user wants to see the card before it is added. */
    val preview: Boolean = false,
) {
    /** Stands in a field until the picture is in AnkiDroid. Without it the card gets none. */
    val pictureTag: String get() = if (picture != null) PICTURE_TAG else ""
}

internal const val PICTURE_TAG = "[picture]"

/** The panel of a comic for `{screenshot}`, a JPEG. Made by the first who needs it. */
internal class CardPicture(private val make: suspend () -> ByteArray) {
    private val lock = Mutex()
    private var made: Result<ByteArray>? = null

    suspend fun jpeg(): Result<ByteArray> = lock.withLock {
        made ?: try {
            Result.success(make())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            Log.w("CardPicture", "No picture of the panel", e)
            Result.failure(e)
        }.also { made = it }
    }
}

/** Expand a Yomitan template via shared `hanstat_reading_core::anki_template::expand_template_for_card`. */
internal fun fillAnkiTemplate(template: String, ctx: AnkiCardContext): String {
    if (!template.contains('{')) return template
    return ankiExpandTemplate(template, ankiInput(ctx))
}

/** Everything a card of 夜读 or Anki is made from. */
internal fun ankiInput(ctx: AnkiCardContext): AnkiTemplateInput {
    val group = ctx.group
    val word = group?.term?.ifBlank { ctx.word } ?: ctx.word
    val unlisted = group?.unlisted == true
    val langCode = ctx.language.dictCode
    val glossaries = if (group == null || unlisted) {
        emptyList()
    } else {
        // Group senses by dictionary in order while preserving structured Anki HTML and plain fallbacks.
        val byDict = LinkedHashMap<String, MutableList<DictionarySense>>()
        for (sense in group.senses) {
            byDict.getOrPut(sense.dictionaryId) { mutableListOf() }.add(sense)
        }
        byDict.values.map { senses ->
            val title = senses.first().dictionaryTitle
            val htmlGlossaries = mutableListOf<String>()
            val glossTags = mutableListOf<String>()
            val plainLines = mutableListOf<String>()
            for (sense in senses) {
                val loadedCard = sense.loadCardGloss?.invoke()
                val lines = loadedCard?.second?.filter { it.isNotBlank() }.orEmpty().ifEmpty {
                    sense.glosses.filter { it.isNotBlank() }.ifEmpty {
                        val styled = sense.lines.ifEmpty { sense.loadLines?.invoke().orEmpty() }
                        styled
                            .filter { it.folds.isEmpty() && it.summary == 0u && it.kind != GlossLineKind.FOOTER }
                            .map { line -> line.spans.joinToString("") { it.text }.trim() }
                            .filter { it.isNotBlank() }
                    }
                }
                plainLines.addAll(lines)
                val html = sense.ankiHtml.ifBlank {
                    loadedCard?.first?.ifBlank { null } ?: sense.loadAnkiHtml?.invoke().orEmpty()
                }
                if (html.isNotBlank()) {
                    htmlGlossaries.add(html)
                    glossTags.add(sense.tags)
                }
            }
            if (htmlGlossaries.isEmpty()) {
                senses.firstOrNull()?.tags?.takeIf { it.isNotBlank() }?.let { glossTags.add(it) }
            }
            val brief = plainLines.firstOrNull()?.substringBefore(';')?.trim().orEmpty()
            AnkiGlossInput(
                dictTitle = title,
                htmlGlossaries = htmlGlossaries,
                glossTags = glossTags,
                plainLines = plainLines,
                plainBrief = brief,
            )
        }
    }
    val freqs = group?.freqs.orEmpty()
        .groupBy { it.dictionaryTitle }
        .map { (title, list) ->
            AnkiFreqDictInput(
                dictTitle = title,
                values = list.map { AnkiFreqValueInput(it.display, it.value.toLong()) },
            )
        }
    val reading = group?.readings?.firstOrNull { it != word }.orEmpty()
    val resolvedScripts = if (ctx.language.isChinese) {
        ankiResolveScripts(word, group?.forms.orEmpty(), langCode)
    } else null
    return AnkiTemplateInput(
        headword = word,
        bookWord = ctx.word,
        reading = reading,
        pron = group?.pronunciations.orEmpty(),
        pitch = group?.pitch.orEmpty().map { it.coerceIn(0, 255).toByte() }.toByteArray(),
        gender = group?.gender.orEmpty(),
        inflectionTrace = group?.trace.orEmpty().joinToString(", "),
        unlisted = unlisted,
        langCode = langCode,
        forms = group?.forms.orEmpty(),
        typedReading = ctx.typedReading,
        typedDefinition = if (unlisted) ctx.typedDefinition else ctx.plainMeaningFallback,
        glossaries = glossaries,
        freqs = freqs,
        clozePrefix = ctx.cloze.prefix,
        clozeBody = ctx.cloze.body,
        clozeSuffix = ctx.cloze.suffix,
        multiSpanHtml = ctx.cloze.multiSpanHtml,
        scriptsSimp = resolvedScripts?.simplified.orEmpty(),
        scriptsTrad = resolvedScripts?.traditional.orEmpty(),
        bookTitle = ctx.bookTitle,
        wordAudioTag = ctx.wordAudioTag,
        sentenceAudioTag = ctx.sentenceAudioTag,
        pictureTag = ctx.pictureTag,
    )
}

/** Returns `(needsWordAudio, needsSentenceAudio)` for [profile]'s active templates. */
internal fun profileNeedsAnkiAudio(profile: AnkiCardProfile, model: AnkiModelInfo): Pair<Boolean, Boolean> {
    val templateByName = profile.fields.toMap()
    var word = false
    var sentence = false
    model.fields.forEachIndexed { idx, fieldName ->
        val tmpl = templateByName[fieldName] ?: if (profile.fields.isEmpty()) defaultAnkiTemplate(fieldName, idx == 0) else ""
        if ("{audio}" in tmpl) word = true
        if ("{sentence-audio}" in tmpl) sentence = true
    }
    return word to sentence
}

/** Expand all fields of [model] according to [profile]'s per-field templates. */
internal fun buildAnkiFields(
    profile: AnkiCardProfile,
    model: AnkiModelInfo,
    ctx: AnkiCardContext,
): List<String> {
    val templateByName = profile.fields.toMap()
    return model.fields.mapIndexed { idx, fieldName ->
        val template = templateByName[fieldName] ?: if (profile.fields.isEmpty()) defaultAnkiTemplate(fieldName, idx == 0) else ""
        fillAnkiTemplate(template, ctx)
    }
}

/**
 * Inject resolved `[sound:...]` tags into fields whose template uses `{audio}` or
 * `{sentence-audio}`, supporting both dedicated audio fields and mixed templates
 * (e.g. `{sentence} {sentence-audio}`) while preserving manual edits.
 */
internal fun applyAnkiAudioTags(
    profile: AnkiCardProfile,
    model: AnkiModelInfo,
    fields: List<String>,
    ctx: AnkiCardContext,
    wordTag: String,
    sentenceTag: String,
): List<String> {
    if (wordTag.isEmpty() && sentenceTag.isEmpty()) return fields
    val templateByName = profile.fields.toMap()
    val ctxWithAudio = ctx.copy(wordAudioTag = wordTag, sentenceAudioTag = sentenceTag)
    return model.fields.mapIndexed { idx, fieldName ->
        val current = fields.getOrElse(idx) { "" }
        val tmpl = templateByName[fieldName] ?: if (profile.fields.isEmpty()) defaultAnkiTemplate(fieldName, idx == 0) else ""
        val wantsWord = "{audio}" in tmpl && wordTag.isNotEmpty()
        val wantsSentence = "{sentence-audio}" in tmpl && sentenceTag.isNotEmpty()
        if (!wantsWord && !wantsSentence) {
            current
        } else if (current.isBlank() || current == fillAnkiTemplate(tmpl, ctx)) {
            fillAnkiTemplate(tmpl, ctxWithAudio)
        } else {
            current
        }
    }
}

/**
 * Extract the surrounding sentence and cloze split `(prefix, body, suffix)` around UTF-16 [offset]
 * and Unicode-char [matchLength] inside [text] via `hanstat_reading_core::anki_template`.
 */
internal fun extractSentenceCloze(
    text: String,
    offset: Int,
    matchLength: Int,
    fallbackWord: String,
    language: BookLanguage = BookLanguage.Simplified,
    extraRanges: List<IntRange> = emptyList(),
): AnkiSentenceCloze {
    if (text.isEmpty()) return AnkiSentenceCloze(body = fallbackWord)
    val split = if (extraRanges.size >= 2) {
        ankiExtractMultiSpanClozeUtf16(
            text = text,
            utf16Offset = offset.coerceAtLeast(0).toUInt(),
            matchChars = matchLength.coerceAtLeast(0).toUInt(),
            fallbackWord = fallbackWord,
            lang = language.dictCode,
            extraUtf16Ranges = extraRanges.map {
                AnkiUtf16Range(it.first.coerceAtLeast(0).toUInt(), (it.last + 1).coerceAtLeast(0).toUInt())
            },
        )
    } else {
        ankiExtractSentenceClozeUtf16(
            text = text,
            utf16Offset = offset.coerceAtLeast(0).toUInt(),
            matchChars = matchLength.coerceAtLeast(0).toUInt(),
            fallbackWord = fallbackWord,
            lang = language.dictCode,
        )
    }
    return AnkiSentenceCloze(
        prefix = split.prefix,
        body = split.body.ifEmpty { fallbackWord },
        suffix = split.suffix,
        multiSpanHtml = split.multiSpanHtml,
    )
}
