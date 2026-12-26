package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.GlossLine
import io.github.caocaochan.hanstat.readerbridge.ReviewCard
import org.json.JSONArray
import org.json.JSONObject

/** Both sides of a flashcard as `crates/review` (src/card.rs) lays them out, read once, off the UI thread. */
internal class ShownCard(
    val language: BookLanguage?,
    val question: List<CardBlock>,
    val answer: List<CardBlock>,
    val sounds: List<CardSound>,
    val playQuestion: List<Int>,
    val playAnswer: List<Int>,
    val expects: String?,
    val loose: Boolean,
    /** Which field holds what was guessed: Check fields can help. */
    val guessed: Boolean,
    /** Dedicated front-side prompt for standalone Writing cards (`Own::Write`). */
    val writing: WritingPromptData?,
    val glosses: List<List<GlossLine>>,
) {
    /** The words the card is about. The question doesn't give them away. */
    val tested: List<String> = (answer + question).filterIsInstance<CardBlock.Word>().flatMap { it.lines }
        .map { l -> l.spans.joinToString("") { it.text }.trim() }.filter { it.isNotEmpty() }.distinct()

    companion object {
        fun of(card: ReviewCard): ShownCard {
            val o = JSONObject(card.blocks)
            val lang = o.opt("lang") as? String
            return ShownCard(
                language = when {
                    lang == null -> null
                    lang.lowercase() == "zh" -> if (o.yes("traditional")) BookLanguage.Traditional else BookLanguage.Simplified
                    else -> BookLanguage.entries.firstOrNull { it.tag == lang.lowercase() }
                },
                question = blocks(o.optJSONArray("question")),
                answer = blocks(o.optJSONArray("answer")),
                sounds = o.parts("sounds").map { CardSound(it.str("name"), it.path("file"), it.path("say"), it.path("lang"), it.yes("video")) },
                playQuestion = o.ints("play_question"),
                playAnswer = o.ints("play_answer"),
                expects = o.path("expects"),
                loose = o.yes("loose"),
                guessed = o.yes("guessed"),
                writing = o.obj("writing")?.let(::writingPrompt),
                glosses = card.glosses,
            )
        }

        private fun writingPrompt(o: JSONObject) = WritingPromptData(
            word = o.str("word"),
            preferJa = o.yes("prefer_ja"),
            targets = o.texts("targets"),
            sentence = o.parts("sentence").mapNotNull { piece ->
                when (piece.str("t")) {
                    "text" -> PromptPieceData.Text(piece.str("text"))
                    "slot" -> PromptPieceData.Slot(piece.optInt("index"), piece.str("ch"))
                    else -> null
                }
            },
            reading = o.parts("reading").map { CardTone(it.str("text"), it.optInt("tone")) },
            meaning = o.str("meaning"),
            sounds = o.ints("sounds"),
        )

        private fun JSONObject.path(k: String) = opt(k) as? String
        private fun JSONObject.ints(k: String) = values(k).filterIsInstance<Number>().map { it.toInt() }

        private fun blocks(a: JSONArray?): List<CardBlock> = a.values().filterIsInstance<JSONObject>().mapNotNull(::block)

        private fun block(o: JSONObject): CardBlock? = when (o.str("t")) {
            "word" -> CardBlock.Word(
                lines(o), o.parts("reading").map { CardTone(it.str("text"), it.optInt("tone")) },
                o.parts("pitch").map { CardPitch(it.values("high").map { h -> h == true }, it.optInt("falls"), it.str("name")) },
                o.ints("sounds"),
            )
            "text" -> CardBlock.Words(
                when (o.str("style")) {
                    "lead" -> CardStyle.Lead
                    "sentence" -> CardStyle.Sentence
                    "quiet" -> CardStyle.Quiet
                    else -> CardStyle.Body
                }, lines(o),
            )
            "pictures" -> CardBlock.Pictures(o.parts("pictures").map(::picture))
            "split" -> CardBlock.Split(blocks(o.optJSONArray("blocks")), o.parts("pictures").map(::picture))
            "pages" -> CardBlock.Pages(o.parts("pages").map { CardPage(it.num("at")?.toLong(), blocks(it.optJSONArray("blocks"))) })
            "folds" -> CardBlock.Folds(o.parts("folds").map { CardFold(it.str("title"), it.str("note"), blocks(it.optJSONArray("blocks")), it.yes("open")) })
            "gloss" -> CardBlock.Gloss(o.str("title"), o.optInt("at"))
            "table" -> CardBlock.Table(o.values("rows").filterIsInstance<JSONArray>().map { row ->
                row.values().filterIsInstance<JSONObject>().map { CardCell(lines(it), it.yes("head"), it.optInt("wide", 1).coerceAtLeast(1)) }
            })
            "type" -> CardBlock.Type
            "rule" -> CardBlock.Rule
            else -> null
        }

        private fun lines(o: JSONObject) = o.parts("lines").map { l ->
            CardLine(l.parts("spans").map(::span), l.optInt("depth"), l.str("marker"), l.yes("center"))
        }

        private fun span(o: JSONObject) = CardSpan(
            text = o.str("text"), ruby = o.path("ruby"), bold = o.yes("bold"), italic = o.yes("italic"),
            underline = o.yes("underline"), strike = o.yes("strike"), sup = o.yes("sup"), sub = o.yes("sub"),
            small = o.yes("small"), mono = o.yes("mono"), muted = o.yes("muted"), accent = o.yes("accent"),
            link = o.path("link"), tex = o.obj("formula")?.str("tex"), display = o.obj("formula")?.yes("display") == true,
            picture = o.obj("picture")?.let(::picture), sound = o.num("sound")?.toInt(),
        )

        private fun picture(o: JSONObject) = ShownPicture(
            o.str("name"), o.path("file"), o.str("ending") == "svg", o.optInt("width"), o.optInt("height"), o.yes("blurred"),
            o.parts("masks").map { m ->
                val label = m.obj("label")
                CardMask(
                    when (m.str("state")) {
                        "asked" -> CardCover.Asked
                        "covered" -> CardCover.Covered
                        "open" -> CardCover.Open
                        else -> CardCover.Label
                    },
                    m.values("points").filterIsInstance<JSONArray>().map { it.getDouble(0).toFloat() to it.getDouble(1).toFloat() },
                    label?.str("text"), label?.num("size")?.toFloat() ?: 0f, label?.num("turned")?.toFloat() ?: 0f,
                )
            },
            o.path("over"),
        )
    }
}

internal enum class CardStyle { Lead, Body, Sentence, Quiet }

internal sealed interface CardBlock {
    data class Word(val lines: List<CardLine>, val reading: List<CardTone>, val pitch: List<CardPitch>, val sounds: List<Int>) : CardBlock
    data class Words(val style: CardStyle, val lines: List<CardLine>) : CardBlock
    data class Pictures(val pictures: List<ShownPicture>) : CardBlock
    data class Split(val blocks: List<CardBlock>, val pictures: List<ShownPicture>) : CardBlock
    data class Pages(val pages: List<CardPage>) : CardBlock
    data class Folds(val folds: List<CardFold>) : CardBlock
    data class Gloss(val title: String, val at: Int) : CardBlock
    data class Table(val rows: List<List<CardCell>>) : CardBlock
    data object Type : CardBlock
    data object Rule : CardBlock
}

internal data class CardLine(val spans: List<CardSpan>, val depth: Int, val marker: String, val center: Boolean)
internal data class CardSpan(
    val text: String, val ruby: String?, val bold: Boolean, val italic: Boolean, val underline: Boolean, val strike: Boolean,
    val sup: Boolean, val sub: Boolean, val small: Boolean, val mono: Boolean, val muted: Boolean, val accent: Boolean,
    val link: String?, val tex: String?, val display: Boolean, val picture: ShownPicture?, val sound: Int?,
)
internal data class CardTone(val text: String, val tone: Int)
internal data class CardPitch(val high: List<Boolean>, val falls: Int, val name: String)
internal enum class CardCover { Asked, Covered, Open, Label }
internal data class CardMask(val state: CardCover, val points: List<Pair<Float, Float>>, val label: String?, val size: Float, val turned: Float)
internal data class ShownPicture(
    val name: String, val file: String?, val svg: Boolean, val width: Int, val height: Int, val blurred: Boolean,
    val masks: List<CardMask>, val over: String?,
)
internal data class CardSound(val name: String, val file: String?, val say: String?, val lang: String?, val video: Boolean)
internal data class CardPage(val at: Long?, val blocks: List<CardBlock>)
internal data class CardFold(val title: String, val note: String, val blocks: List<CardBlock>, val open: Boolean)
internal data class CardCell(val lines: List<CardLine>, val head: Boolean, val wide: Int)

internal data class WritingPromptData(
    val word: String,
    val preferJa: Boolean,
    val targets: List<String>,
    val sentence: List<PromptPieceData>,
    val reading: List<CardTone>,
    val meaning: String,
    val sounds: List<Int>,
)

internal sealed interface PromptPieceData {
    data class Text(val text: String) : PromptPieceData
    data class Slot(val index: Int, val ch: String) : PromptPieceData
}
