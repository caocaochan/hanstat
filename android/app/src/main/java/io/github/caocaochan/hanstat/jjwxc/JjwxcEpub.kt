package io.github.caocaochan.hanstat.jjwxc

import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.UUID
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** [note]: the author's note (作者有话说) to print after the text; empty: none. */
internal data class JjwxcEpubChapter(val info: JjwxcChapterInfo, val paragraphs: List<String>, val note: List<String> = emptyList())

/** Marks text the readers show but never count (lengths, reading stats, analysis); the Rust `tree::UNCOUNTED_ATTR`. */
internal const val UncountedAttr = "data-yedu-uncounted"

internal data class JjwxcEpubResult(val file: File, val spine: List<String>)

/**
 * Builds the EPUB 3 (with an EPUB 2 NCX for older readers). The same inputs always give the same
 * bytes, so the library's content-hash ID only changes when chapters do.
 *
 * Layout: cover, title page (title, author, 一句话简介, tags), 文案, then one file per chapter
 * named by JJWXC's chapter number, so a later edition with more chapters keeps every old file.
 */
internal object JjwxcEpub {
    fun write(
        out: File,
        novel: JjwxcNovel,
        cover: ByteArray?,
        chapters: List<JjwxcEpubChapter>,
        modified: Long,
    ): JjwxcEpubResult {
        val sorted = chapters.sortedBy { it.info.number }
        val coverType = cover?.let(::imageType)
        data class Doc(val id: String, val href: String, val title: String, val body: String, val linear: Boolean = true)
        val docs = buildList {
            if (cover != null && coverType != null) {
                add(Doc("cover", "text/cover.xhtml", "封面", coverPage(novel, "../images/cover.${coverType.first}")))
            }
            add(Doc("titlepage", "text/titlepage.xhtml", novel.title, titlePage(novel)))
            if (novel.intro.isNotEmpty()) add(Doc("intro", "text/intro.xhtml", "文案", introPage(novel)))
            for (ch in sorted) {
                val heading = ChapterHeading.of(ch.info)
                add(Doc(chapterId(ch.info.number), "text/${chapterId(ch.info.number)}.xhtml", heading.tocLabel, chapterPage(heading, ch.paragraphs, ch.note)))
            }
        }

        val uid = "urn:uuid:" + UUID.nameUUIDFromBytes("jjwxc:${novel.id}".toByteArray())
        val modifiedIso = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss'Z'", Locale.ROOT)
            .apply { timeZone = TimeZone.getTimeZone("UTC") }.format(Date(modified / 1000 * 1000))

        val opf = buildString {
            append("""<?xml version="1.0" encoding="UTF-8"?>""").append('\n')
            append("""<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid" xml:lang="zh-CN" prefix="calibre: https://calibre-ebook.com">""").append('\n')
            append("""<metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">""").append('\n')
            append("""<dc:identifier id="uid">$uid</dc:identifier>""").append('\n')
            append("""<dc:title id="title">${x(novel.title)}</dc:title>""").append('\n')
            if (novel.author.isNotBlank()) {
                append("""<dc:creator id="author">${x(novel.author)}</dc:creator>""").append('\n')
                append("""<meta refines="#author" property="role" scheme="marc:relators">aut</meta>""").append('\n')
            }
            append("<dc:language>zh-CN</dc:language>\n")
            append("<dc:publisher>晋江文学城</dc:publisher>\n")
            append("<dc:source>https://www.jjwxc.net/onebook.php?novelid=${novel.id}</dc:source>\n")
            val description = (listOfNotNull(novel.tagline.takeIf { it.hasContent() }) + novel.intro).joinToString("\n")
            if (description.isNotBlank()) append("<dc:description>${x(description)}</dc:description>\n")
            novel.tags.forEach { append("<dc:subject>${x(it)}</dc:subject>\n") }
            append("""<meta property="dcterms:modified">$modifiedIso</meta>""").append('\n')
            if (coverType != null) append("""<meta name="cover" content="cover-image"/>""").append('\n')
            append("</metadata>\n<manifest>\n")
            append("""<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>""").append('\n')
            append("""<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>""").append('\n')
            append("""<item id="css" href="styles/book.css" media-type="text/css"/>""").append('\n')
            if (coverType != null) {
                append("""<item id="cover-image" href="images/cover.${coverType.first}" media-type="${coverType.second}" properties="cover-image"/>""").append('\n')
            }
            docs.forEach { append("""<item id="${it.id}" href="${it.href}" media-type="application/xhtml+xml"/>""").append('\n') }
            append("</manifest>\n<spine toc=\"ncx\">\n")
            docs.forEach { append("""<itemref idref="${it.id}"${if (it.linear) "" else " linear=\"no\""}/>""").append('\n') }
            append("</spine>\n<guide>\n")
            if (coverType != null) append("""<reference type="cover" title="封面" href="text/cover.xhtml"/>""").append('\n')
            append("""<reference type="title-page" title="${x(novel.title)}" href="text/titlepage.xhtml"/>""").append('\n')
            sorted.firstOrNull()?.let { append("""<reference type="text" title="正文" href="text/${chapterId(it.info.number)}.xhtml"/>""").append('\n') }
            append("</guide>\n</package>\n")
        }

        val nav = xhtml(novel.title, "toc", buildString {
            append("""<nav epub:type="toc" id="toc"><h1 class="toc-title">目录</h1><ol>""").append('\n')
            docs.filter { it.id != "cover" }.forEach {
                append("""<li><a href="${it.href}">${x(it.title)}</a></li>""").append('\n')
            }
            append("</ol></nav>\n")
            append("""<nav epub:type="landmarks" hidden="hidden"><ol>""").append('\n')
            if (coverType != null) append("""<li><a epub:type="cover" href="text/cover.xhtml">封面</a></li>""").append('\n')
            append("""<li><a epub:type="titlepage" href="text/titlepage.xhtml">书名页</a></li>""").append('\n')
            sorted.firstOrNull()?.let { append("""<li><a epub:type="bodymatter" href="text/${chapterId(it.info.number)}.xhtml">正文</a></li>""").append('\n') }
            append("</ol></nav>\n")
        }, cssHref = "styles/book.css")

        val ncx = buildString {
            append("""<?xml version="1.0" encoding="UTF-8"?>""").append('\n')
            append("""<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1" xml:lang="zh-CN">""").append('\n')
            append("""<head><meta name="dtb:uid" content="$uid"/><meta name="dtb:depth" content="1"/></head>""").append('\n')
            append("<docTitle><text>${x(novel.title)}</text></docTitle>\n")
            if (novel.author.isNotBlank()) append("<docAuthor><text>${x(novel.author)}</text></docAuthor>\n")
            append("<navMap>\n")
            docs.filter { it.id != "cover" }.forEachIndexed { i, d ->
                append("""<navPoint id="np${i + 1}" playOrder="${i + 1}"><navLabel><text>${x(d.title)}</text></navLabel><content src="${d.href}"/></navPoint>""").append('\n')
            }
            append("</navMap>\n</ncx>\n")
        }

        out.parentFile?.mkdirs()
        ZipOutputStream(out.outputStream().buffered()).use { zip ->
            val mime = "application/epub+zip".toByteArray(Charsets.US_ASCII)
            zip.putNextEntry(ZipEntry("mimetype").apply {
                method = ZipEntry.STORED
                size = mime.size.toLong()
                compressedSize = mime.size.toLong()
                crc = CRC32().apply { update(mime) }.value
                time = FixedZipTime
            })
            zip.write(mime)
            zip.closeEntry()
            fun put(path: String, bytes: ByteArray) {
                zip.putNextEntry(ZipEntry(path).apply { time = FixedZipTime })
                zip.write(bytes)
                zip.closeEntry()
            }
            fun put(path: String, text: String) = put(path, text.toByteArray(Charsets.UTF_8))
            put(
                "META-INF/container.xml",
                """<?xml version="1.0" encoding="UTF-8"?>""" + "\n" +
                    """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""" + "\n",
            )
            put("OEBPS/content.opf", opf)
            put("OEBPS/nav.xhtml", nav)
            put("OEBPS/toc.ncx", ncx)
            put("OEBPS/styles/book.css", Css)
            if (cover != null && coverType != null) put("OEBPS/images/cover.${coverType.first}", cover)
            docs.forEach { put("OEBPS/${it.href}", it.body) }
        }
        return JjwxcEpubResult(out, docs.map { it.id })
    }

    /** Authors sometimes fill 一句话简介 with a placeholder such as "x". */
    private fun String.hasContent() = trim().let { t -> t.length >= 2 && t.any { it.code > 0x7F || it.isLetterOrDigit() } && !t.all { it == 'x' || it == 'X' || it == '.' || it == '无' } }

    fun chapterId(number: Int) = "ch" + number.toString().padStart(4, '0')

    private fun coverPage(novel: JjwxcNovel, src: String) = xhtml("封面", "cover", """
<div class="cover"><img src="$src" alt="${x(novel.title)}"/></div>
""".trimStart())

    private fun titlePage(novel: JjwxcNovel) = xhtml(novel.title, "titlepage", buildString {
        append("""<section epub:type="titlepage" class="titlepage">""").append('\n')
        append("""<h1 class="book-title">${x(novel.title)}</h1>""").append('\n')
        if (novel.author.isNotBlank()) append("""<p class="book-author">${x(novel.author)}<span class="by">　著</span></p>""").append('\n')
        append("""<hr class="ornament"/>""").append('\n')
        if (novel.tagline.hasContent()) append("""<p class="book-tagline">${x(novel.tagline)}</p>""").append('\n')
        if (novel.tags.isNotEmpty()) append("""<p class="book-tags">${novel.tags.joinToString("　") { x(it) }}</p>""").append('\n')
        append("""<p class="book-source">晋江文学城${if (novel.status.isNotBlank()) "　·　" + x(novel.status) else ""}</p>""").append('\n')
        append("</section>\n")
    })

    private fun introPage(novel: JjwxcNovel) = xhtml("文案", "intro", buildString {
        append("""<section epub:type="preface" class="intro">""").append('\n')
        append("""<h2 class="intro-title">文案</h2>""").append('\n')
        append("""<hr class="rule"/>""").append('\n')
        novel.intro.forEach { line ->
            if (line.all { it == '—' || it == '-' || it == '─' || it == '*' || it == '＊' || it == ' ' }) {
                append("""<p class="break">※</p>""").append('\n')
            } else {
                append("<p>${x(line)}</p>\n")
            }
        }
        append("</section>\n")
    })

    private fun chapterPage(heading: ChapterHeading, paragraphs: List<String>, note: List<String>) = xhtml(heading.tocLabel, "chapter", buildString {
        append("""<section epub:type="chapter" class="chapter">""").append('\n')
        append("""<header class="chapter-head">""").append('\n')
        heading.label?.let { append("""<p class="chapter-label">${x(it)}</p>""").append('\n') }
        append("""<h2 class="chapter-title">${x(heading.title)}</h2>""").append('\n')
        heading.subtitle?.let { append("""<p class="chapter-summary">${x(it)}</p>""").append('\n') }
        append("""<hr class="rule"/>""").append('\n')
        append("</header>\n")
        paragraphs.forEach { line ->
            when (val banner = jjwxcBanner(line)) {
                null -> append("<p>${x(tidyJjwxcLine(line))}</p>\n")
                "" -> append("""<p class="break">※</p>""").append('\n')
                else -> append("""<p class="banner">${x(banner)}</p>""").append('\n')
            }
        }
        val noteLines = note.map(::tidyJjwxcLine).filter { it.isNotBlank() }
        if (noteLines.isNotEmpty()) {
            // Set apart, and marked so the readers show it but never count it.
            append("""<aside class="author-note" $UncountedAttr="true">""").append('\n')
            append("""<p class="author-note-label">作者有话说</p>""").append('\n')
            noteLines.forEach { line ->
                if (jjwxcBanner(line) == "") append("""<p class="break">※</p>""").append('\n')
                else append("<p>${x(line)}</p>\n")
            }
            append("</aside>\n")
        }
        append("</section>\n")
    })

    private fun xhtml(title: String, bodyClass: String, body: String, cssHref: String = "../styles/book.css") = buildString {
        append("""<?xml version="1.0" encoding="UTF-8"?>""").append('\n')
        append("<!DOCTYPE html>\n")
        append("""<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="zh-CN" lang="zh-CN">""").append('\n')
        append("<head>\n<meta charset=\"UTF-8\"/>\n<title>${x(title)}</title>\n")
        append("""<link rel="stylesheet" type="text/css" href="$cssHref"/>""").append('\n')
        append("</head>\n<body class=\"$bodyClass\">\n")
        append(body)
        append("</body>\n</html>\n")
    }

    private fun imageType(bytes: ByteArray): Pair<String, String>? = when {
        bytes.size > 3 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() -> "jpg" to "image/jpeg"
        bytes.size > 8 && bytes[0] == 0x89.toByte() && bytes[1] == 'P'.code.toByte() -> "png" to "image/png"
        bytes.size > 12 && String(bytes, 0, 4, Charsets.US_ASCII) == "RIFF" && String(bytes, 8, 4, Charsets.US_ASCII) == "WEBP" -> "webp" to "image/webp"
        bytes.size > 6 && String(bytes, 0, 3, Charsets.US_ASCII) == "GIF" -> "gif" to "image/gif"
        else -> null
    }

    private fun x(s: String) = buildString(s.length) {
        for (c in s) when (c) {
            '&' -> append("&amp;")
            '<' -> append("&lt;")
            '>' -> append("&gt;")
            '"' -> append("&quot;")
            else -> if (c.code < 0x20 && c != '\n' && c != '\t') Unit else append(c)
        }
    }

    // 2020-01-01: fixed so rebuilds are byte-identical.
    private const val FixedZipTime = 1577836800000L

    /**
     * Book-like defaults that leave the reader's own font, size, line spacing and colours alone:
     * muted text uses opacity, not a colour, so it works on any theme.
     */
    private val Css = """
@charset "UTF-8";
@namespace epub "http://www.idpf.org/2007/ops";

body { margin: 0; padding: 0; text-align: justify; word-break: normal; }
p { margin: 0; text-indent: 2em; }

/* Cover */
body.cover { margin: 0; padding: 0; text-align: center; }
div.cover { margin: 0; padding: 0; text-align: center; height: 100%; }
div.cover img { max-width: 100%; max-height: 100%; height: auto; }

/* Title page */
section.titlepage { text-align: center; margin-top: 28%; }
h1.book-title { margin: 0; font-size: 2em; font-weight: bold; letter-spacing: 0.12em; line-height: 1.35; text-indent: 0; }
p.book-author { margin: 1.1em 0 0; font-size: 1.05em; letter-spacing: 0.15em; text-indent: 0; }
p.book-author span.by { font-size: 0.85em; opacity: 0.6; }
hr.ornament { width: 3em; margin: 2.2em auto 2em; border: 0; border-top: 1px solid currentColor; opacity: 0.35; height: 0; }
p.book-tagline { margin: 0 1.5em; font-size: 0.95em; line-height: 1.7; text-indent: 0; text-align: center; }
p.book-tags { margin: 1.4em 1em 0; font-size: 0.8em; letter-spacing: 0.05em; opacity: 0.65; text-indent: 0; text-align: center; }
p.book-source { margin: 3.5em 0 0; font-size: 0.75em; letter-spacing: 0.2em; opacity: 0.5; text-indent: 0; text-align: center; }

/* 文案 */
section.intro { margin-top: 3em; }
h2.intro-title { margin: 0; font-size: 1.25em; font-weight: bold; letter-spacing: 0.5em; text-indent: 0.5em; text-align: center; }
section.intro p { margin: 0 0 0.6em; }
section.intro p.break { margin: 1em 0; text-indent: 0; text-align: center; font-size: 0.8em; opacity: 0.45; }

/* Chapters */
section.chapter { margin: 0; }
header.chapter-head { margin: 2.6em 0 2.4em; text-align: center; page-break-inside: avoid; break-inside: avoid; }
p.chapter-label { margin: 0 0 0.9em; font-size: 0.8em; letter-spacing: 0.4em; text-indent: 0.4em; opacity: 0.55; text-align: center; }
h2.chapter-title { margin: 0 1em; font-size: 1.4em; font-weight: bold; line-height: 1.45; letter-spacing: 0.04em; text-indent: 0; text-align: center; }
p.chapter-summary { margin: 0.9em 2em 0; font-size: 0.85em; line-height: 1.6; opacity: 0.6; text-indent: 0; text-align: center; }
p.banner { margin: 1.2em 0; font-size: 0.9em; letter-spacing: 0.05em; opacity: 0.7; text-indent: 0; text-align: center; }
section.chapter p.break { margin: 1em 0; text-indent: 0; text-align: center; font-size: 0.8em; opacity: 0.45; }
hr.rule { width: 2.4em; margin: 1.5em auto 0; border: 0; border-top: 1px solid currentColor; opacity: 0.3; height: 0; }

/* 作者有话说: the author's note after the text, never counted */
aside.author-note { margin: 3em 0 0.5em; padding: 0.15em 0 0.15em 1.1em; border-left: 2px solid; font-family: "Kaiti SC", STKaiti, KaiTi, "楷体", serif; font-size: 0.92em; line-height: 1.75; opacity: 0.78; text-align: left; }
aside.author-note p { margin: 0 0 0.55em; text-indent: 0; }
aside.author-note p.author-note-label { margin: 0 0 0.9em; font-size: 0.78em; letter-spacing: 0.35em; opacity: 0.75; }
aside.author-note p.break { margin: 0.6em 0; text-align: center; font-size: 0.8em; opacity: 0.6; }

/* Contents */
h1.toc-title { font-size: 1.3em; letter-spacing: 0.5em; text-align: center; margin: 2em 0 1.5em; }
nav#toc ol { list-style-type: none; margin: 0; padding: 0; }
nav#toc li { margin: 0.45em 0; }
nav#toc a { text-decoration: none; color: inherit; }
""".trimStart()
}

private const val BannerDecor = "—─━－=＝~～*＊·•-"
private val BannerLine = Regex("^([$BannerDecor]{2,})\\s*(.*?)\\s*([$BannerDecor]{2,})?$")
private val BannerBracketed = Regex("^[【〖［\\[「『《].*[】〗］\\]」』》]$")

/**
 * Authors frame volume and section titles with dash runs, as in "————【第一卷·启】————", or
 * draw a scene break as a line of dashes. Printed as body text the frame wraps mid-run.
 * Returns the title to centre with short dashes either side, "" for a bare scene break, or
 * null for an ordinary paragraph.
 */
internal fun jjwxcBanner(line: String): String? {
    val t = line.trim(' ', '\t', '\u00A0', '\u3000')
    if (t.count { it in BannerDecor } >= 3 && t.all { it in BannerDecor || it == ' ' || it == '\u3000' }) return ""
    val m = BannerLine.matchEntire(t) ?: return null
    val inner = m.groupValues[2]
    if (inner.isEmpty() || inner.length > 24) return null
    // A 破折号 is two dashes, so "——走吧" or "——他死了——" is speech: a frame needs a bracketed
    // title or a longer run on both sides.
    val framed = m.groupValues[3].isNotEmpty() && maxOf(m.groupValues[1].length, m.groupValues[3].length) >= 3
    if (!framed && !BannerBracketed.matches(inner)) return null
    return if (inner.length <= 12) "——　$inner　——" else inner
}

/**
 * How a JJWXC chapter is headed. JJWXC names many chapters only "第 1 章" and puts the real
 * title in 内容提要; then the summary becomes the title. A real name becomes the title with the
 * summary below it. Extras (番外, 楔子, …) carry no 第N章 label.
 */
internal data class ChapterHeading(val label: String?, val title: String, val subtitle: String?) {
    val tocLabel: String get() = listOfNotNull(label, title.takeIf { it != label }).joinToString("　")

    companion object {
        private val Numbered = Regex("^第\\s*([0-9０-９零〇一二两三四五六七八九十百千]+)\\s*([章回节卷])\\s*[:：.、]?\\s*(.*)$")
        private val Extra = Regex("^(番外|楔子|序章|序言|序|引子|前言|尾声|后记|终章|完结感言|完结|特别篇|作者的话)")

        /** A chapter outside the numbered run: 楔子, 番外, 后记, …. */
        fun isExtra(name: String) = Extra.containsMatchIn(name.trim())

        fun of(info: JjwxcChapterInfo): ChapterHeading {
            val name = info.name.trim()
            val summary = info.summary.trim().takeIf { it.isNotEmpty() }
            val numbered = Numbered.find(name)
            return when {
                numbered != null -> {
                    val digits = numbered.groupValues[1]
                    val n = digits.map { if (it in '０'..'９') it - '０' + '0'.code else it }.joinToString("").toIntOrNull()
                    val unit = numbered.groupValues[2]
                    val label = "第" + (n?.let(::chineseNumeral) ?: digits) + unit
                    val rest = numbered.groupValues[3].trim()
                    when {
                        rest.isNotEmpty() -> ChapterHeading(label, rest, summary?.takeIf { it != rest })
                        summary != null -> ChapterHeading(label, summary, null)
                        else -> ChapterHeading(null, label, null)
                    }
                }
                name.isEmpty() -> ChapterHeading(null, summary ?: "第${chineseNumeral(info.ordinal)}章", null)
                Extra.containsMatchIn(name) -> ChapterHeading(null, name, summary?.takeIf { it != name })
                else -> ChapterHeading("第${chineseNumeral(info.ordinal)}章", name, summary?.takeIf { it != name })
            }
        }
    }
}

/** 1 → 一, 10 → 十, 15 → 十五, 20 → 二十, 105 → 一百零五, 1010 → 一千零一十. */
internal fun chineseNumeral(n: Int): String {
    if (n <= 0) return "零"
    if (n >= 100_000) return n.toString()
    val digits = "零一二三四五六七八九"
    val units = listOf("", "十", "百", "千", "万")
    val s = n.toString()
    val out = StringBuilder()
    var zero = false
    for ((i, ch) in s.withIndex()) {
        val d = ch - '0'
        val unit = units[s.length - 1 - i]
        if (d == 0) {
            zero = true
            continue
        }
        if (zero && out.isNotEmpty()) out.append('零')
        zero = false
        if (!(d == 1 && unit == "十" && i == 0)) out.append(digits[d])
        out.append(unit)
    }
    return out.toString()
}
