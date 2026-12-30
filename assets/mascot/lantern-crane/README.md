# Lantern and crane

The Chinese picker lists Hua Cheng (花城) and Xie Lian (谢怜) from 天官赐福 in regular and chibi styles. Saved selections and sync use the same design numbers as before.

| Character | Regular | Chibi | Asset filename stem |
| --- | --- | --- | --- |
| Hua Cheng | 55 | 57 | `zhaoye` |
| Xie Lian | 56 | 58 | `yunjian` |

Both day and night sheets use 12 columns and 9 rows of 140 × 156 pixels. Each frame occupies the same 70 × 78 layout units as other mascots. The renderer rounds each requested scale up to a whole multiple of the source pixel size, as it does for the Indonesian designs.

The two styles share each character’s five clips. The app’s Chinese male voice (Citrus) reads the lines, with punctuation adjusted for speech. The captions and selection logic live in [reading-core](../../../crates/reading-core/src/mascot.rs). Each tap has a one-in-three chance of drawing from the character’s five lines. Other taps use the regular Chinese male pool of 21 day and 5 night lines, with night lines available after dark.

## Dialogue references

Hua Cheng’s lines draw on [reader quotations on Jinjiang](https://www.jjwxc.net/comment.php?commentid=1722010&novelid=3200611), a [dialogue collection](https://aipiaxi.com/article-detail/50137) and [a collection of Hua Cheng quotations](https://jingyan.baidu.com/article/3065b3b6af4197ffcef8a46f.html).

For Xie Lian, clips 01 and 05 draw on the [book excerpt](https://www.beijingbookstore.com/~beijingb/DispOne.php?itemid=9787557029807), 02 on [the published introduction](https://www.megbook.com.tw/mall/detail.jsp?proID=3863271), 03 on [Kuaikan dialogue](https://www.kuaikanmanhua.com/webs/world/123241106484610007328) and 04 on [a quoted passage on Bilibili](https://www.bilibili.com/opus/335258343901331371). Wording varies across editions and adaptations.
