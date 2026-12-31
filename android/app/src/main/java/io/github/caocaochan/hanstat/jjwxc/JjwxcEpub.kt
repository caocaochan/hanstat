package io.github.caocaochan.hanstat.jjwxc

import io.github.caocaochan.hanstat.readerbridge.JjwxcChapterRecord
import io.github.caocaochan.hanstat.readerbridge.JjwxcEpubChapterInput
import io.github.caocaochan.hanstat.readerbridge.JjwxcNovelRecord
import io.github.caocaochan.hanstat.readerbridge.JjwxcTextMove
import io.github.caocaochan.hanstat.readerbridge.jjwxcBanner as nativeJjwxcBanner
import io.github.caocaochan.hanstat.readerbridge.jjwxcBuildEpub
import io.github.caocaochan.hanstat.readerbridge.jjwxcChineseNumeral
import io.github.caocaochan.hanstat.readerbridge.jjwxcHeading
import io.github.caocaochan.hanstat.readerbridge.jjwxcIsExtra
import io.github.caocaochan.hanstat.readerbridge.jjwxcMoved
import io.github.caocaochan.hanstat.readerbridge.jjwxcTextMoves
import java.io.File

/** [note]: the author's note (作者有话说) to print after the text; empty: none. */
internal data class JjwxcEpubChapter(val info: JjwxcChapterInfo, val paragraphs: List<String>, val note: List<String> = emptyList())

/** Marks text the readers show but never count (lengths, reading stats, analysis); the Rust `tree::UNCOUNTED_ATTR`. */
internal const val UncountedAttr = "data-yedu-uncounted"

internal data class JjwxcEpubResult(val file: File, val spine: List<String>)

private fun JjwxcChapterInfo.toNative(): JjwxcChapterRecord = JjwxcChapterRecord(
    number = number.coerceAtLeast(0).toUInt(),
    name = name,
    summary = summary,
    words = words.coerceAtLeast(0).toUInt(),
    vip = vip,
    available = available,
    ordinal = ordinal.coerceAtLeast(0).toUInt(),
)

private fun JjwxcEpubChapter.toNative() = JjwxcEpubChapterInput(info = info.toNative(), paragraphs = paragraphs, note = note)

/**
 * Builds the deterministic EPUB 3 (with EPUB 2 NCX) via shared
 * `hanstat_reading_core::catalogues::jjwxc::write_epub`, producing byte-identical
 * EPUB files and SHA-256 hashes across desktop and Android.
 */
internal object JjwxcEpub {
    fun write(
        out: File,
        novel: JjwxcNovel,
        cover: ByteArray?,
        chapters: List<JjwxcEpubChapter>,
        modified: Long,
    ): JjwxcEpubResult {
        val nativeNovel = JjwxcNovelRecord(
            id = novel.id,
            title = novel.title,
            author = novel.author,
            coverUrl = novel.coverUrl,
            tagline = novel.tagline,
            intro = novel.intro,
            tags = novel.tags,
            status = novel.status,
            chapters = novel.chapters.map { it.toNative() },
        )
        val spine = jjwxcBuildEpub(
            novel = nativeNovel,
            cover = cover,
            chapters = chapters.map { it.toNative() },
            modifiedSecs = modified / 1000L,
            destPath = out.absolutePath,
        )
        return JjwxcEpubResult(out, spine)
    }

    /** How the text of a chapter fetched again moved. */
    fun textMoves(old: JjwxcEpubChapter, new: JjwxcEpubChapter): List<JjwxcTextMove> = jjwxcTextMoves(old.toNative(), new.toNative())

    /** Where the start and the end of a passage are after [moves]. */
    fun moved(moves: List<JjwxcTextMove>, start: Int, end: Int): Pair<Int, Int> =
        jjwxcMoved(moves, start.toUInt(), end.toUInt()).let { (from, to) -> from.toInt() to to.toInt() }

    fun chapterId(number: Int) = "ch%04d".format(number)
}

internal fun jjwxcBanner(line: String): String? = nativeJjwxcBanner(line)

internal data class ChapterHeading(val label: String?, val title: String, val subtitle: String?) {
    val tocLabel: String get() = listOfNotNull(label, title.takeIf { it != label }).joinToString("　")

    companion object {
        fun isExtra(name: String): Boolean = jjwxcIsExtra(name)

        fun of(info: JjwxcChapterInfo): ChapterHeading {
            val h = jjwxcHeading(info.toNative())
            return ChapterHeading(h.label, h.title, h.subtitle)
        }
    }
}

/** 1 → 一, 10 → 十, 15 → 十五, 20 → 二十, 105 → 一百零五, 1010 → 一千零一十. */
internal fun chineseNumeral(n: Int): String = jjwxcChineseNumeral(n.coerceAtLeast(0).toUInt())
