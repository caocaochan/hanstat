package io.github.caocaochan.hanstat

import androidx.annotation.DrawableRes
import androidx.compose.ui.graphics.Color

internal enum class BookLanguage(val label: String, val tag: String) {
    Simplified("Simplified Chinese", "zh-Hans"),
    Traditional("Traditional Chinese", "zh-Hant"),
    Korean("Korean", "ko"),
    Japanese("Japanese", "ja"),
    English("English", "en"),
    German("German", "de"),
    French("French", "fr"),
    Spanish("Spanish", "es"),
    Indonesian("Indonesian", "id");

    /** True for Chinese books (Simplified or Traditional). */
    val isChinese: Boolean
        get() = this == Simplified || this == Traditional

    /** True for Latin-script books (English, German, French, Spanish, Indonesian). */
    val isLatin: Boolean
        get() = this == English || this == German || this == French || this == Spanish || this == Indonesian

    /** Speed unit label (`WPM` for word-counted European languages, `CPM` for CJK). */
    val speedUnit: String
        get() = if (isLatin) "WPM" else "CPM"

    /** Plural unit name for reading counts ("syllables", "words", or "characters"). */
    val countUnitPlural: String
        get() = when {
            this == Korean -> "syllables"
            isLatin -> "words"
            else -> "characters"
        }

    /** Short unit label for compact displays ("syllables", "words", or "chars"). */
    val countUnitShort: String
        get() = when {
            this == Korean -> "syllables"
            isLatin -> "words"
            else -> "chars"
        }

    /** Short speed suffix ("syl/m", "wpm", or "ch/m"). */
    val speedUnitShort: String
        get() = when {
            this == Korean -> "syl/m"
            isLatin -> "wpm"
            else -> "ch/m"
        }

    /** The five groups of word lengths the analysis counts (`Lang::word_length_group`). */
    val wordLengthLabels: List<String>
        get() = if (isLatin) listOf("1–2", "3–4", "5–6", "7–8", "9+").map { "$it letters" }
        else listOf("1 ch", "2 ch", "3 ch", "4 ch", "5+ ch")

    /** Group label shown in Stats / Reading Path / Vocabulary selectors. */
    val groupLabel: String
        get() = when (this) {
            Simplified, Traditional -> "Chinese"
            Korean -> "Korean"
            Japanese -> "Japanese"
            English -> "English"
            German -> "German"
            French -> "French"
            Spanish -> "Spanish"
            Indonesian -> "Indonesian"
        }

    /** The dictionary engine's language code for books in this language. */
    val dictCode: String
        get() = when (this) {
            Korean -> "ko"
            Japanese -> "ja"
            English -> "en"
            German -> "de"
            French -> "fr"
            Spanish -> "es"
            Indonesian -> "id"
            Simplified, Traditional -> "zh"
        }

    companion object {
        /** Canonical 8-language shelf/tool groups (Simplified + Traditional share Chinese). */
        val languageGroups: List<BookLanguage> = listOf(
            Simplified, Korean, Japanese, English, German, French, Spanish, Indonesian,
        )

        /** Single source of truth for supported language tags (`zh`, `ko`, `ja`, `en`, `de`, `fr`, `es`, `id`). */
        val supportedCodes: List<String> = languageGroups.map { it.dictCode }
        val supportedCodeSet: Set<String> = supportedCodes.toSet()
        val latinCodeSet: Set<String> = languageGroups.filter { it.isLatin }.map { it.dictCode }.toSet()

        fun isLatinCode(code: String?): Boolean =
            code?.lowercase()?.substringBefore('-')?.substringBefore('_') in latinCodeSet

        fun languageGroupFor(lang: BookLanguage): BookLanguage =
            if (lang == Traditional) Simplified else lang

        fun fromTag(tag: String?): BookLanguage = when (tag?.lowercase()?.substringBefore('-')?.substringBefore('_')) {
            "ko", "kor" -> Korean
            "ja", "jpn" -> Japanese
            "en", "eng" -> English
            "de", "deu", "ger" -> German
            "fr", "fra", "fre" -> French
            "es", "spa" -> Spanish
            "id", "ind", "in" -> Indonesian
            "zh" -> if (tag.contains("hant", ignoreCase = true) || tag.contains("tw", ignoreCase = true) || tag.contains("hk", ignoreCase = true)) {
                Traditional
            } else {
                Simplified
            }
            else -> Simplified
        }

        fun fromGroupLabel(label: String): BookLanguage = when (label) {
            "Korean" -> Korean
            "Japanese" -> Japanese
            "English" -> English
            "German" -> German
            "French" -> French
            "Spanish" -> Spanish
            "Indonesian" -> Indonesian
            else -> Simplified
        }
    }
}

internal data class ReaderRuby(
    val base: String,
    val reading: String,
    val offset: Int? = null,
    val generated: Boolean = false,
)

internal data class ReaderIllustration(@DrawableRes val drawable: Int, val description: String)

internal data class ReaderChapter(
    val title: String,
    val paragraphs: List<String> = emptyList(),
    val rubyByParagraph: Map<Int, List<ReaderRuby>> = emptyMap(),
    val fullPageIllustration: ReaderIllustration? = null,
    val source: ImportedChapter? = null,
) {
    fun forEachParagraph(action: (index: Int, start: Int, paragraph: String) -> Unit) {
        var start = 0
        paragraphs.forEachIndexed { index, paragraph ->
            action(index, source?.starts?.get(index) ?: start, paragraph)
            start += paragraph.length + 1
        }
    }
}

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
    val imported: ImportedBook? = null,
) {
    /** Marked read, or read to the end here or on another device. The desktop's `BookRow::is_completed`. */
    val isCompleted get() = imported?.read == true || progress >= 100
}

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
            "她踏上石阶，把空竹篮放在脚边，蹲下来系松开的鞋带。身后响起一声水响。她回头时，小船已经掉过头去，灯笼隔着薄雾照亮了船夫的半张脸。",
            "上岸以后，她才发觉这里比镇上冷。沿石阶走了二十多步，那片低低的屋顶就露了出来。门前晾着一双小鞋，鞋尖上积着细细的水珠。",
            "她本来打算敲门，走近了才看见门上没有锁。她推开一条缝，屋里一盏灯摆在窗下，旁边搁着两只碗。一只碗已经空了，另一只盛着半碗温水。",
            "窗上缺了一小块纸。有人用一片干叶遮住了那块空缺，叶柄朝下。风一吹，那片叶子就颤动一下，灯光也跟着落到桌脚。",
            "竹篮里传来一阵轻响。阿棠把篮子提起来，却发现声音是从桌下传来的。那儿横着一根旧竹篙，尖头挂了一串用细线拴住的铜钱。",
            "后窗外是一条窄窄的石板路。雨水沿着路中间的凹槽往下流，拐角处立着一棵榆树。树下有间没关窗的屋子，透出来的光正好落在阿棠脚边。",
            "她提着竹篮往那间屋子走。走到门口，她听见里面有人用小刀刮着竹片，停一停，又刮两下。那是她从小时候就熟悉的声音。",
        ), rubyByParagraph = mapOf(
            0 to listOf(ReaderRuby("河堤", "hédī"), ReaderRuby("竹篙", "zhúgāo")),
            1 to listOf(ReaderRuby("篾条", "miètiáo")),
            2 to listOf(ReaderRuby("缆桩", "lǎnzhuāng")),
        )),
        ReaderChapter("第三章 · 河灯", listOf(
            "天还没亮，村里的人已经把灯放进河里。最小的一盏绕着石桥打转，像是舍不得跟上前面的灯。",
            "阿棠沿着岸走了很久，直到看见远处的屋檐。雾渐渐散开，露出路旁的水田，和水田里一整个浅蓝色的清晨。",
        )),
        ReaderChapter(
            "插图 · 雾渡",
            fullPageIllustration = ReaderIllustration(
                R.drawable.cover_mist, "一艘小船载着灯笼，在月光下的群山之间渡江。",
            ),
        ),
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
                ), rubyByParagraph = mapOf(0 to listOf(ReaderRuby("桂花", "ㄍㄨㄟˋ ㄏㄨㄚ")))),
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
