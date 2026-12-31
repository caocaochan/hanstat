package io.github.caocaochan.hanstat.myrics

import io.github.caocaochan.hanstat.readerbridge.MyricsChapterRecord
import io.github.caocaochan.hanstat.readerbridge.MyricsEpubChapterInput
import io.github.caocaochan.hanstat.readerbridge.MyricsNovelRecord
import io.github.caocaochan.hanstat.readerbridge.myricsBuildEpub
import io.github.caocaochan.hanstat.readerbridge.myricsFileName
import io.github.caocaochan.hanstat.readerbridge.myricsHeading
import java.io.File

internal data class MyricsEpubChapter(
    val info: MyricsChapterInfo,
    val paragraphs: List<String>,
)

internal data class MyricsEpubResult(val file: File, val spine: List<String>)

private fun MyricsChapterInfo.toNative(): MyricsChapterRecord = MyricsChapterRecord(
    cid = cid.coerceAtLeast(0L).toULong(),
    order = order.coerceAtLeast(0).toUInt(),
    ordinal = ordinal.coerceAtLeast(0).toUInt(),
    part = part.coerceAtLeast(1).toUInt(),
    name = name,
    words = words.coerceAtLeast(0).toUInt(),
    coinType = coinType.coerceAtLeast(0).toUInt(),
    coin = coin.coerceAtLeast(0).toUInt(),
    vip = vip,
    owned = owned,
    adult = adult,
    available = available,
)

private fun MyricsEpubChapter.toNative() = MyricsEpubChapterInput(
    info = info.toNative(),
    paragraphs = paragraphs,
)

/**
 * Builds the deterministic Myrics EPUB 3 + NCX via shared
 * `hanstat_media::catalogues::myrics::write_epub`, producing byte-identical
 * EPUB files and SHA-256 hashes across desktop and Android.
 */
internal object MyricsEpub {
    fun write(
        out: File,
        novel: MyricsNovel,
        cover: ByteArray?,
        chapters: List<MyricsEpubChapter>,
        modifiedMillis: Long,
    ): MyricsEpubResult {
        val nativeNovel = MyricsNovelRecord(
            id = novel.id,
            title = novel.title,
            author = novel.author,
            coverUrl = novel.coverUrl,
            tagline = novel.tagline,
            intro = novel.intro,
            tags = novel.tags,
            status = novel.status,
            hasCoinChapter = novel.hasCoinChapter,
            chapters = novel.chapters.map { it.toNative() },
        )
        val spine = myricsBuildEpub(
            novel = nativeNovel,
            cover = cover,
            chapters = chapters.map { it.toNative() },
            modifiedSecs = modifiedMillis / 1000L,
            destPath = out.absolutePath,
        )
        return MyricsEpubResult(out, spine)
    }

    fun fileName(title: String, id: String): String = myricsFileName(title, id)

    fun headingLabel(info: MyricsChapterInfo): String = myricsHeading(info.toNative()).tocLabel
}
