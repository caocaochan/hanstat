package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.foldChineseT2s
import io.github.caocaochan.hanstat.readerbridge.lookupVariants
import kotlin.math.floor

internal data class AnkiMarkerInfo(val marker: String, val description: String)

internal val ANKI_STANDARD_MARKERS: List<AnkiMarkerInfo> = listOf(
    AnkiMarkerInfo("{expression}", "The word, as the dictionary writes it"),
    AnkiMarkerInfo("{expression-simplified}", "The word in Simplified characters (dictionary form or OpenCC)"),
    AnkiMarkerInfo("{expression-traditional}", "The word in Traditional characters (dictionary form or OpenCC)"),
    AnkiMarkerInfo("{reading}", "Pinyin for Chinese, reading or IPA for Korean"),
    AnkiMarkerInfo("{ipa}", "IPA pronunciation from pronunciation dictionaries"),
    AnkiMarkerInfo("{main-definition}", "The first dictionary's definitions"),
    AnkiMarkerInfo("{glossary}", "Every dictionary's definitions"),
    AnkiMarkerInfo("{glossary-first}", "The first dictionary's definitions"),
    AnkiMarkerInfo("{glossary-brief}", "Brief first gloss from the first dictionary"),
    AnkiMarkerInfo("{sentence}", "The book's sentence, with the word in bold"),
    AnkiMarkerInfo("{cloze-prefix}", "The sentence before the word"),
    AnkiMarkerInfo("{cloze-body}", "The word as the book writes it"),
    AnkiMarkerInfo("{cloze-suffix}", "The sentence after the word"),
    AnkiMarkerInfo("{document-title}", "The book's title"),
    AnkiMarkerInfo("{frequencies}", "The frequency lists' ranks, as a list"),
    AnkiMarkerInfo("{frequency-harmonic-rank}", "Combined frequency rank for sorting (harmonic mean; 9999999 if none)"),
    AnkiMarkerInfo("{audio}", "Word audio clip (Azure TTS when configured)"),
    AnkiMarkerInfo("{sentence-audio}", "Sentence audio clip (book audio or Azure TTS)"),
)

private val DEFAULT_FIELD_TEMPLATES: Map<String, String> = mapOf(
    "expression" to "{expression}",
    "expressionreading" to "{reading}",
    "expressionaudio" to "{audio}",
    "selectiontext" to "{popup-selection-text}",
    "maindefinition" to "{main-definition}",
    "sentence" to "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
    "picture" to "{screenshot}",
    "glossary" to "{glossary}",
    "frequency" to "{frequencies}",
    "freqsort" to "{frequency-harmonic-rank}",
    "miscinfo" to "{document-title}",
)

/** Guess a Yomitan template for [field] from its name, matching desktop `src/reader/anki.rs::default_template`. */
internal fun defaultAnkiTemplate(field: String, first: Boolean): String {
    val clean = buildString(field.length) {
        for (ch in field) if (ch.isLetterOrDigit()) append(ch.lowercaseChar())
    }
    DEFAULT_FIELD_TEMPLATES[clean]?.let { return it }
    return when (clean) {
        "simplified" -> "{expression-simplified}"
        "traditional" -> "{expression-traditional}"
        "word", "term", "vocab", "vocabulary", "hanzi", "front", "key", "targetword" -> "{expression}"
        "reading", "pinyin", "wordreading" -> "{reading}"
        "ipa", "pronunciation" -> "{ipa}"
        "definition", "meaning", "meanings", "english", "back", "gloss" -> "{main-definition}"
        "definitions", "glossaries" -> "{glossary}"
        "example", "examplesentence", "context" -> "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"
        "sentenceaudio", "exampleaudio" -> "{sentence-audio}"
        "audio", "wordaudio", "vocabaudio" -> "{audio}"
        "frequencysort" -> "{frequency-harmonic-rank}"
        "frequencies" -> "{frequencies}"
        "source", "book" -> "{document-title}"
        else -> if (first) "{expression}" else ""
    }
}

internal fun ankiDefaultFields(fieldNames: List<String>): List<Pair<String, String>> =
    fieldNames.mapIndexed { index, name -> name to defaultAnkiTemplate(name, index == 0) }

/**
 * Slug for `{single-frequency-NAME}` matching desktop `src/reader/anki.rs::freq_marker_name`:
 * lowercase, each run of non-alphanumeric characters collapsed to `-`.
 */
internal fun ankiFreqMarkerName(title: String): String {
    val out = StringBuilder(title.length)
    for (ch in title.lowercase()) {
        if (ch.isLetterOrDigit()) {
            out.append(ch)
        } else if (out.isNotEmpty() && out.last() != '-') {
            out.append('-')
        }
    }
    while (out.isNotEmpty() && out.last() == '-') out.deleteCharAt(out.lastIndex)
    return out.toString()
}

/** Exact OpenCC Simplified → Traditional conversion using the exported `lookupVariants` + `foldChineseT2s`. */
internal fun foldChineseS2t(text: String): String {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return ""
    val simp = foldChineseT2s(trimmed)
    val variants = lookupVariants(trimmed)
    return when {
        variants.size >= 3 -> variants[2]
        variants.size == 2 -> if (simp == trimmed) variants[1] else trimmed
        else -> trimmed
    }
}

internal data class AnkiSentenceCloze(
    val prefix: String = "",
    val body: String = "",
    val suffix: String = "",
) {
    val full: String get() = prefix + body + suffix
}

internal data class AnkiCardContext(
    val word: String,
    val korean: Boolean,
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
)

private fun escapeHtml(text: String): String = buildString(text.length) {
    for (ch in text) {
        when (ch) {
            '&' -> append("&amp;")
            '<' -> append("&lt;")
            '>' -> append("&gt;")
            '"' -> append("&quot;")
            else -> append(ch)
        }
    }
}

private fun plainToHtml(text: String): String =
    escapeHtml(text.trim()).replace("\r\n", "\n").replace("\n", "<br>")

private fun resolveScripts(word: String, forms: List<String>, korean: Boolean): Pair<String, String> {
    if (korean || word.isBlank()) return word to word
    val wordSimp = foldChineseT2s(word)
    val wordTrad = foldChineseS2t(word)
    var namedSimp: String? = null
    var namedTrad: String? = null
    for (form in forms) {
        val f = form.trim()
        if (f.isEmpty()) continue
        val fSimp = foldChineseT2s(f)
        val fTrad = foldChineseS2t(f)
        if (namedSimp == null && f == fSimp && f != fTrad) namedSimp = f
        if (namedTrad == null && f == fTrad && f != fSimp) namedTrad = f
    }
    // If the headword itself is already strictly Simplified or Traditional, keep its spelling when no dict overrides it.
    val simp = namedSimp ?: wordSimp
    val trad = namedTrad ?: wordTrad
    return simp to trad
}

private fun formatGlossaryHtml(group: DictionaryLookupGroup?, firstOnly: Boolean, fallback: String): String {
    if (group == null || group.unlisted || group.senses.isEmpty()) {
        return plainToHtml(fallback)
    }
    val senses = if (firstOnly) {
        val firstDict = group.senses.first().dictionaryId
        group.senses.filter { it.dictionaryId == firstDict }
    } else {
        group.senses
    }
    val items = senses.mapNotNull { sense ->
        val lines = sense.glosses.filter { it.isNotBlank() }.ifEmpty {
            val styled = sense.lines.ifEmpty { sense.loadLines?.invoke().orEmpty() }
            styled.map { line -> line.spans.joinToString("") { it.text }.trim() }.filter { it.isNotBlank() }
        }
        if (lines.isEmpty()) return@mapNotNull null
        val tags = buildList {
            if (sense.tags.isNotBlank()) addAll(sense.tags.split(Regex("\\s+")).filter { it.isNotBlank() })
            if (sense.dictionaryTitle.isNotBlank()) add(sense.dictionaryTitle)
        }
        val body = if (lines.size == 1) {
            escapeHtml(lines.first())
        } else {
            "<ul style=\"text-align: left;\">" + lines.joinToString("") { "<li>${escapeHtml(it)}</li>" } + "</ul>"
        }
        val prefix = if (tags.isNotEmpty()) "<i>(${escapeHtml(tags.joinToString(", "))})</i> " else ""
        sense.dictionaryTitle to "${prefix}<span>$body</span>"
    }
    if (items.isEmpty()) return plainToHtml(fallback)
    return buildString {
        append("<div style=\"text-align: left;\" class=\"yomitan-glossary\">")
        if (items.size == 1) {
            append("<div data-dictionary=\"${escapeHtml(items[0].first)}\">${items[0].second}</div>")
        } else {
            append("<ol>")
            for ((title, html) in items) {
                append("<li data-dictionary=\"${escapeHtml(title)}\">$html</li>")
            }
            append("</ol>")
        }
        append("</div>")
    }
}

private const val SINGLE_FREQ_PREFIX = "single-frequency-"

/** Expand a Yomitan template using [ctx]; unknown markers stay literal, matching desktop `Fill::apply`. */
internal fun fillAnkiTemplate(template: String, ctx: AnkiCardContext): String {
    if (!template.contains('{')) return template
    val group = ctx.group
    val word = group?.term?.ifBlank { ctx.word } ?: ctx.word
    val unlisted = group?.unlisted == true
    val scripts by lazy { resolveScripts(word, group?.forms.orEmpty(), ctx.korean) }

    fun resolveMarker(name: String): String? = when (name) {
        "expression" -> escapeHtml(word)
        "expression-simplified" -> escapeHtml(scripts.first)
        "expression-traditional" -> escapeHtml(scripts.second)
        "reading" -> when {
            unlisted -> plainToHtml(ctx.typedReading)
            group != null && group.readings.isNotEmpty() -> {
                val r = group.readings.firstOrNull { it != word }.orEmpty()
                if (r.isNotEmpty()) escapeHtml(r)
                else escapeHtml(group.pronunciations.joinToString(" · "))
            }
            group != null && group.pronunciations.isNotEmpty() -> escapeHtml(group.pronunciations.joinToString(" · "))
            else -> plainToHtml(ctx.typedReading)
        }
        "ipa", "pronunciation" -> escapeHtml(group?.pronunciations.orEmpty().joinToString(" · "))
        "glossary" -> if (unlisted) plainToHtml(ctx.typedDefinition) else formatGlossaryHtml(group, false, ctx.plainMeaningFallback)
        "glossary-first", "main-definition" -> if (unlisted) plainToHtml(ctx.typedDefinition) else formatGlossaryHtml(group, true, ctx.plainMeaningFallback)
        "glossary-brief" -> {
            val brief = if (unlisted || group == null || group.senses.isEmpty()) {
                (if (unlisted) ctx.typedDefinition else ctx.plainMeaningFallback)
                    .lineSequence().firstOrNull().orEmpty().substringBefore(';').trim()
            } else {
                val firstSense = group.senses.first()
                val firstLine = firstSense.glosses.firstOrNull { it.isNotBlank() }
                    ?: (firstSense.lines.ifEmpty { firstSense.loadLines?.invoke().orEmpty() })
                        .firstNotNullOfOrNull { line -> line.spans.joinToString("") { it.text }.trim().ifBlank { null } }
                    ?: ctx.plainMeaningFallback
                firstLine.substringBefore(';').trim()
            }
            escapeHtml(brief)
        }
        "sentence" -> {
            val c = ctx.cloze
            when {
                c.body.isNotEmpty() -> "${escapeHtml(c.prefix)}<b>${escapeHtml(c.body)}</b>${escapeHtml(c.suffix)}"
                c.full.isNotEmpty() -> escapeHtml(c.full)
                else -> ""
            }
        }
        "cloze-prefix" -> escapeHtml(ctx.cloze.prefix)
        "cloze-body" -> escapeHtml(ctx.cloze.body)
        "cloze-suffix" -> escapeHtml(ctx.cloze.suffix)
        "document-title", "book" -> escapeHtml(ctx.bookTitle)
        "audio" -> ctx.wordAudioTag
        "sentence-audio" -> ctx.sentenceAudioTag
        "screenshot", "popup-selection-text" -> ""
        "frequencies" -> {
            val freqs = group?.freqs.orEmpty()
            if (freqs.isEmpty()) ""
            else {
                val byDict = freqs.groupBy { it.dictionaryTitle }
                val items = byDict.entries.joinToString("") { (title, list) ->
                    "<li>${escapeHtml(title)}: ${escapeHtml(list.joinToString(", ") { it.display })}</li>"
                }
                "<ul style=\"text-align: left;\">$items</ul>"
            }
        }
        "frequency-harmonic-rank" -> {
            val byDict = group?.freqs.orEmpty().groupBy { it.dictionaryTitle }
            val ranks = byDict.values.mapNotNull { list -> list.firstOrNull { it.value > 0 }?.value?.toDouble() }
            if (ranks.isEmpty()) "9999999"
            else {
                val h = ranks.size.toDouble() / ranks.sumOf { 1.0 / it }
                floor(h).toLong().toString()
            }
        }
        else -> {
            if (!name.startsWith(SINGLE_FREQ_PREFIX)) null
            else {
                val slug = name.removePrefix(SINGLE_FREQ_PREFIX).lowercase()
                val knownTitle = ctx.frequencyDictTitles.firstOrNull { ankiFreqMarkerName(it) == slug }
                    ?: group?.freqs?.firstOrNull { ankiFreqMarkerName(it.dictionaryTitle) == slug }?.dictionaryTitle
                if (knownTitle == null) null
                else {
                    val values = group?.freqs.orEmpty()
                        .filter { ankiFreqMarkerName(it.dictionaryTitle) == slug }
                        .map { it.display }
                    escapeHtml(values.joinToString(", "))
                }
            }
        }
    }

    val out = StringBuilder(template.length)
    var i = 0
    while (i < template.length) {
        val open = template.indexOf('{', i)
        if (open < 0) {
            out.append(template, i, template.length)
            break
        }
        out.append(template, i, open)
        val close = template.indexOf('}', open + 1)
        if (close > open && template.indexOf('{', open + 1).let { it < 0 || it > close }) {
            val key = template.substring(open + 1, close)
            val value = resolveMarker(key)
            if (value != null) out.append(value) else out.append(template, open, close + 1)
            i = close + 1
        } else {
            out.append('{')
            i = open + 1
        }
    }
    return out.toString()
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
 * Extract the surrounding sentence and cloze split `(prefix, body, suffix)` around [offset]
 * inside [text].
 */
internal fun extractSentenceCloze(
    text: String,
    offset: Int,
    matchLength: Int,
    fallbackWord: String,
): AnkiSentenceCloze {
    if (text.isEmpty()) return AnkiSentenceCloze(body = fallbackWord)
    val safeOffset = offset.coerceIn(0, text.lastIndex)
    val len = matchLength.coerceAtLeast(fallbackWord.length).coerceAtMost(text.length - safeOffset)
    val terminators = "。！？!?；;\n"
    val closers = "」』”’）)》】〉\"'"
    var start = safeOffset
    while (start > 0 && safeOffset - start < 150) {
        if (text[start - 1] in terminators) break
        start--
    }
    while (start < safeOffset && (text[start].isWhitespace() || text[start] in closers)) start++
    var end = (safeOffset + len).coerceAtMost(text.length)
    while (end < text.length && end - safeOffset < 150) {
        val ch = text[end]
        if (ch == '\n') break
        end++
        if (ch in terminators) {
            while (end < text.length && text[end] in closers) end++
            break
        }
    }
    while (end > safeOffset + len && text[end - 1].isWhitespace()) end--
    val prefix = text.substring(start, safeOffset)
    val body = text.substring(safeOffset, (safeOffset + len).coerceAtMost(end))
    val suffix = text.substring((safeOffset + len).coerceAtMost(end), end)
    return AnkiSentenceCloze(prefix = prefix, body = body.ifEmpty { fallbackWord }, suffix = suffix)
}
