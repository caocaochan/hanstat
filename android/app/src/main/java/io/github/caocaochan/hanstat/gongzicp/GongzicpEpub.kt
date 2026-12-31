package io.github.caocaochan.hanstat.gongzicp

import io.github.caocaochan.hanstat.readerbridge.GongzicpChapterRecord
import io.github.caocaochan.hanstat.readerbridge.GongzicpEpubChapterInput
import io.github.caocaochan.hanstat.readerbridge.GongzicpNovelRecord
import io.github.caocaochan.hanstat.readerbridge.gongzicpBuildEpub
import io.github.caocaochan.hanstat.readerbridge.gongzicpFileName
import io.github.caocaochan.hanstat.readerbridge.gongzicpHeading
import java.io.File

internal data class GongzicpEpubChapter(
    val info: GongzicpChapterInfo,
    val paragraphs: List<String>,
    val note: List<String> = emptyList(),
)

internal data class GongzicpEpubResult(val file: File, val spine: List<String>)

private fun GongzicpChapterInfo.toNative(): GongzicpChapterRecord = GongzicpChapterRecord(
    cid = cid.coerceAtLeast(0L).toULong(),
    order = order.coerceAtLeast(0).toUInt(),
    ordinal = ordinal.coerceAtLeast(0).toUInt(),
    name = name,
    volume = volume,
    words = words.coerceAtLeast(0).toUInt(),
    vip = vip,
    owned = owned,
    available = available,
    appOnly = appOnly,
    price = price.coerceAtLeast(0).toUInt(),
)

private fun GongzicpEpubChapter.toNative() = GongzicpEpubChapterInput(
    info = info.toNative(),
    paragraphs = paragraphs,
    note = note,
)

/**
 * Builds the deterministic Gongzicp EPUB 3 + NCX via shared
 * `hanstat_media::catalogues::gongzicp::write_epub`, producing byte-identical
 * EPUB files and SHA-256 hashes across desktop and Android.
 */
internal object GongzicpEpub {
    fun write(
        out: File,
        novel: GongzicpNovel,
        cover: ByteArray?,
        chapters: List<GongzicpEpubChapter>,
        modifiedMillis: Long,
    ): GongzicpEpubResult {
        val nativeNovel = GongzicpNovelRecord(
            id = novel.id,
            title = novel.title,
            author = novel.author,
            coverUrl = novel.coverUrl,
            tagline = novel.tagline,
            intro = novel.intro,
            tags = novel.tags,
            status = novel.status,
            pageViewStatus = novel.pageViewStatus,
            chapters = novel.chapters.map { it.toNative() },
        )
        val spine = gongzicpBuildEpub(
            novel = nativeNovel,
            cover = cover,
            chapters = chapters.map { it.toNative() },
            modifiedSecs = modifiedMillis / 1000L,
            destPath = out.absolutePath,
        )
        return GongzicpEpubResult(out, spine)
    }

    fun fileName(title: String, id: String): String = gongzicpFileName(title, id)

    fun headingLabel(info: GongzicpChapterInfo): String = gongzicpHeading(info.toNative()).tocLabel
}
