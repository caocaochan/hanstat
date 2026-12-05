package io.github.caocaochan.hanstat

import androidx.compose.ui.graphics.Color

internal enum class BookLanguage(val label: String, val tag: String) {
    Simplified("Simplified Chinese", "zh-Hans"),
    Traditional("Traditional Chinese", "zh-Hant"),
    Korean("Korean", "ko"),
}

internal data class ReaderChapter(val title: String, val paragraphs: List<String>)

internal data class LibraryBook(
    val id: String,
    val title: String,
    val subtitle: String,
    val language: BookLanguage,
    val format: String,
    val coverName: String,
    val coverTint: Color,
    val duration: String,
    val progress: Int,
    val coverage: String,
    val chapters: List<ReaderChapter>,
)

internal interface LibraryReader {
    val books: List<LibraryBook>
    val continuingBook: LibraryBook?
}

internal object PreviewLibrary : LibraryReader {
    private val riverChapters = listOf(
        ReaderChapter("第一章 · 渡口", listOf(
            "江面起雾时，渡口就只剩下那盏灯了。白日里的货船早已靠岸，最后一阵橹声消失以后，连石阶下的水也好像静了下来。",
            "阿棠从镇上回来，手里提着一只空竹篮。她在渡口坐了片刻，看见雾里有一点亮光，一明一暗，慢慢向岸边移动。",
            "等船靠近了，她才发现那不是船上的灯，而是船夫提在手里的一盏纸灯笼。灯面被水汽打湿，里面的火却烧得很稳。",
            "「今晚还过江吗？」她问。船夫用竹篙抵住石阶，把灯挂在船头，才抬头看她。",
            "「过。你上来，坐在灯下面。」",
            "两岸的山都不见了。船离开石阶时，阿棠听见空竹篮在脚边轻轻碰了一下木板。她低头扶住篮子，又望了一眼镇子的方向。",
        )),
        ReaderChapter("第二章 · 雾里的人", listOf(
            "小船驶进雾里，岸上的声音一下子远了。阿棠看不见河堤，只能从竹篙入水的声音里分辨船走得有多快。",
            "船夫没有问她去哪里。她把竹篮挪到膝上，摸到篮底一根松开的篾条。小时候，父亲也用这样的篮子给她带过一河的莲藕。",
            "直到对岸露出一根旧缆桩，船夫才开口：「等上了岸，沿着有灯的那条路走。」",
            "她点了点头。缆桩上挂着一片纸，边角已经被雨磨白。纸上只有两个字：『回来』。",
        )),
        ReaderChapter("第三章 · 河灯", listOf(
            "天还没亮，村里的人已经把灯放进河里。最小的一盏绕着石桥打转，像是舍不得跟上前面的灯。",
            "阿棠沿着岸走了很久，直到看见远处的屋檐。雾渐渐散开，露出路旁的水田，和水田里一整个浅蓝色的清晨。",
        )),
    )

    override val books = listOf(
        LibraryBook(
            "mist", "雾渡", "The Crossing in the Mist", BookLanguage.Simplified, "EPUB",
            "cover_mist", Color(0xFF788CB0), "6 min left in chapter", 37, "94.2%", riverChapters,
        ),
        LibraryBook(
            "garden", "紙上花園", "The Paper Garden", BookLanguage.Traditional, "EPUB",
            "cover_garden", Color(0xFFBC875F), "12 min left in chapter", 18, "89.5%", listOf(
                ReaderChapter("第一章 · 紙窗", listOf(
                    "院子裡的桂花還沒開，風已經帶著一點甜味了。她搬來一張矮凳，在窗紙上描下一枝越過牆頭的葉子。",
                    "祖母以前總說，紙上畫出來的東西能記得人。她想了想，又在葉子底下畫了一扇門，留出一條細細的縫。",
                )),
                ReaderChapter("第二章 · 秋色", listOf("午後的陽光落進院子。她把畫過的紙收好，帶到街尾那家快要打烊的書店。")),
            ),
        ),
        LibraryBook(
            "sea", "겨울 바다", "The Winter Sea", BookLanguage.Korean, "TXT",
            "cover_sea", Color(0xFF6D9A96), "9 min left in chapter", 72, "92.1%", listOf(
                ReaderChapter("제1장 · 등대", listOf(
                    "새벽이 되자 바다는 어제와는 다른 빛을 띠었다. 길 끝의 등대만이 아직 밤을 기억하는 듯했다.",
                    "지우는 모래 위에 남은 발자국을 따라 걸었다. 바람이 불 때마다 멀리서 작은 종소리가 들렸다.",
                )),
                ReaderChapter("제2장 · 편지", listOf("지우는 항구 옆 오래된 우체국에서 편지를 찾았다. 봉투에는 이름 대신 작은 파도가 하나 그려져 있었다.")),
            ),
        ),
    )

    override val continuingBook = books.first()
}
