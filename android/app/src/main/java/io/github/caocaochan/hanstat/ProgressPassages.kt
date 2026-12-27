package io.github.caocaochan.hanstat

import io.github.caocaochan.hanstat.readerbridge.ReaderBook
import org.json.JSONObject

/** A recorded place in a book, with its text. [offset] counts UTF-16 units in the chapter. */
internal class Passage(val chapter: Int, val offset: Int, val paragraph: String, val sentence: String)

/** Reads recorded places out of the books' own text, keeping the last book open. IO only. */
internal class Passages : AutoCloseable {
    private var open: Pair<String, ReaderBook>? = null

    fun at(book: ImportedBook, place: JSONObject): Passage {
        val spine = place.getInt("chapter")
        val reader = open?.takeIf { it.first == book.id }?.second ?: run {
            close()
            book.open().also { open = book.id to it }
        }
        val chapter = NativeBookSession(reader).chapter(book.chapterTitle(spine), spine)
        val text = chapter.source?.original ?: chapter.paragraphs.joinToString("\n")
        val para = place.getInt("paragraph")
        val start = (chapter.source?.starts?.getOrNull(para)
            ?: text.lineSequence().take(para).sumOf { it.length + 1 }).coerceIn(0, text.length)
        val line = text.substring(start).substringBefore('\n')
        val bytes = line.toByteArray()
        val at = bytes.decodeToString(0, place.optInt("offset").coerceIn(0, bytes.size)).length
        val sentence = extractSentenceCloze(line, at, 0, "", book.language).full.trim()
        return Passage(spine, start + at, line.trim(), sentence)
    }

    override fun close() {
        open?.second?.destroy()
        open = null
    }
}
