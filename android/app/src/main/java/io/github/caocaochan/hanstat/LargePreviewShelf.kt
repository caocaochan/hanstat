package io.github.caocaochan.hanstat

internal const val LargeShelfSize = 600

internal fun buildLargePreviewShelf(): List<LibraryBook> {
    val samples = PreviewLibrary.books
    val river = samples.first()
    val source = river.chapters.first().paragraphs
    val largeBook = river.copy(
        id = "large-volume",
        title = "长河笔记",
        subtitle = "Long River Notes · Large sample book",
        progress = 0,
        chapters = List(180) { chapter ->
            ReaderChapter(
                title = "长河笔记 · 第 ${chapter + 1} 章",
                paragraphs = List(if (chapter == 0) 380 else 70) { paragraph ->
                    source[(chapter + paragraph) % source.size] +
                        "这是沿河的第 ${chapter + 1} 处渡口，夜里的第 ${paragraph + 1} 盏灯仍亮着。"
                } + if (chapter == 179) listOf("最后一班船从 Bluewater 港慢慢驶向河心。") else emptyList(),
            )
        },
    )
    return listOf(largeBook) + List(LargeShelfSize - 1) { index ->
        val sample = samples[index % samples.size]
        val volume = (index + 2).toString().padStart(3, '0')
        val title = if (index % 17 == 0) "${sample.title} · ${sample.subtitle} · Collected stories and notes" else sample.title
        sample.copy(
            id = "large-sample-$volume",
            title = "$title · $volume",
            progress = index % 101,
        )
    }
}
