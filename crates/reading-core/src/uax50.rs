//! Unicode Standard Annex #50 (Unicode 18.0, Revision 35): Vertical Text Layout.
//!
//! Assigns each Unicode scalar value its `Vertical_Orientation` (`vo`) property
//! value ([`Vo::U`], [`Vo::R`], [`Vo::Tu`], [`Vo::Tr`]) and applies §3.2.1
//! grapheme-cluster rules (first character's `vo`, overridden to [`Vo::U`] when
//! the cluster contains an enclosing combining mark `gc = Me`).

use unicode_general_category::{GeneralCategory as Gc, get_general_category};

/// UAX #50 §3.1 Table 1 `Vertical_Orientation` property values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vo {
    /// Displayed upright, with the same orientation as in the Unicode code charts.
    U,
    /// Displayed sideways, rotated 90° clockwise compared to the code charts.
    R,
    /// Requires a vertical glyph (OpenType `vert`); fallback is upright.
    Tu,
    /// Requires a vertical glyph (OpenType `vert`); fallback is rotated 90° clockwise.
    Tr,
}

impl Vo {
    /// Whether this character requests an OpenType `vert` alternate (`Tu` or `Tr`).
    #[inline]
    pub const fn needs_vert(self) -> bool {
        matches!(self, Vo::Tu | Vo::Tr)
    }

    /// Whether this character rotates 90° clockwise when no `vert` glyph is applied (`R` or `Tr`).
    #[inline]
    pub const fn rotates_without_vert(self) -> bool {
        matches!(self, Vo::R | Vo::Tr)
    }

    /// Compact integer encoding for FFI/JNI (`0 = U`, `1 = R`, `2 = Tu`, `3 = Tr`).
    #[inline]
    pub const fn as_u8(self) -> u8 {
        match self {
            Vo::U => 0,
            Vo::R => 1,
            Vo::Tu => 2,
            Vo::Tr => 3,
        }
    }
}

/// Returns the UAX #50 `Vertical_Orientation` (`vo`) property for a single scalar value
/// (Unicode 18.0, Revision 35).
pub fn vo(c: char) -> Vo {
    let cp = c as u32;

    // 1. Tr: Transformed, fallback rotated 90° CW (UAX #50 §4 Table 3).
    // Note: U+2018..=U+2019 and U+201C..=U+201D are R in UCD VerticalOrientation.txt,
    // with fullwidth vertical transforms specified separately in UAX #50 §3.2.4 Table 2;
    // callers handle curly quotes contextually (sideways in Latin, vert/corner in CJK).
    if matches!(
        cp,
        0x2329..=0x232A // 〈〉
        | 0x3008..=0x3011 // 〈〉《》「」『』【】
        | 0x3014..=0x301B // 〔〕〖〗〘〙〚〛
        | 0x301C          // 〜 WAVE DASH
        | 0x301D..=0x301F // 〝〞〟
        | 0x3030          // 〰 WAVY DASH
        | 0x30A0          // ゠ KATAKANA-HIRAGANA DOUBLE HYPHEN
        | 0x30FC          // ー PROLONGED SOUND MARK
        | 0xFE59..=0xFE5E // ﹙﹚﹛﹜﹝﹞
        | 0xFF08..=0xFF09 // （）
        | 0xFF1A..=0xFF1B // ：；
        | 0xFF3B          // ［
        | 0xFF3D          // ］
        | 0xFF3F          // ＿
        | 0xFF5B..=0xFF60 // ｛｜｝～｟｠
        | 0xFFE3          // ￣
    ) {
        return Vo::Tr;
    }

    // 2. Tu: Transformed, fallback upright (UAX #50 §4 Table 3, incl. Rev. 35 U+1B168).
    if matches!(
        cp,
        0x3001..=0x3002 // 、。
        | 0x3041 | 0x3043 | 0x3045 | 0x3047 | 0x3049 // ぁぃぅぇぉ
        | 0x3063 // っ
        | 0x3083 | 0x3085 | 0x3087 | 0x308E // ゃゅょゎ
        | 0x3095..=0x3096 // ゕゖ
        | 0x309B..=0x309C // ゛゜
        | 0x30A1 | 0x30A3 | 0x30A5 | 0x30A7 | 0x30A9 // ァィゥェォ
        | 0x30C3 // ッ
        | 0x30E3 | 0x30E5 | 0x30E7 | 0x30EE // ャュョヮ
        | 0x30F5..=0x30F6 // ヵヶ
        | 0x3127 // ㄧ BOPOMOFO LETTER I
        | 0x31B4..=0x31B7 | 0x31BB // Bopomofo finals
        | 0x31F0..=0x31FF // ㇰ..ㇿ Katakana Phonetic Extensions
        | 0x32FF // ㋿ SQUARE ERA NAME REIWA
        | 0x3300..=0x3357 // Squared Katakana words
        | 0x337B..=0x337F // ㍻..㍿
        | 0xFE50..=0xFE52 // ﹐﹑﹒
        | 0xFF01 | 0xFF0C | 0xFF0E | 0xFF1F // ！，．？
        | 0x1B132 | 0x1B150..=0x1B152 | 0x1B155 | 0x1B164..=0x1B168 // Small Kana Ext
        | 0x1F200..=0x1F201 // 🈀🈁
    ) {
        return Vo::Tu;
    }

    // 3. Fast path for ASCII & Latin-1: almost all R, except specific upright symbols.
    if cp < 0x0100 {
        return if matches!(
            cp,
            0x00A7 | 0x00A9 | 0x00AE | 0x00B1 | 0x00BC..=0x00BE | 0x00D7 | 0x00F7
        ) {
            Vo::U
        } else {
            Vo::R
        };
    }

    // 4. U: Upright scripts, CJK, Hangul, Kana, Bopomofo, Fullwidth upright, Emoji & upright symbols.
    let upright = match cp {
        // Hangul Jamo
        0x1100..=0x11FF => true,
        // General Punctuation / Letterlike / Number Forms upright symbols
        0x2016 // ‖
        | 0x2020..=0x2021 // †‡
        | 0x2030..=0x2031 // ‰‱
        | 0x203B..=0x203C // ※‼
        | 0x2042 // ⁂
        | 0x2047..=0x2049 // ⁇⁈⁉
        | 0x2051 // ⁑
        | 0x2065
        | 0x20DD..=0x20E0 // enclosing marks
        | 0x20E2..=0x20E4
        | 0x2100..=0x2101
        | 0x2103..=0x2109 // ℃..℉
        | 0x210F
        | 0x2113..=0x2114 // ℓ
        | 0x2116..=0x2117 // №℗
        | 0x211E..=0x2123 // ℞..™
        | 0x2125 | 0x2127 | 0x2129 | 0x212E
        | 0x2135..=0x213F
        | 0x2145..=0x214A
        | 0x214C..=0x214D
        | 0x214F
        | 0x2150..=0x2189 // fractions & Roman numerals Ⅰ..Ⅻ
        | 0x218A..=0x218B => true,
        // Misc Technical upright
        0x2300..=0x2307
        | 0x230C..=0x231F
        | 0x2324..=0x2328
        | 0x232B
        | 0x237D..=0x239A
        | 0x23BE..=0x23CD
        | 0x23CF..=0x23FF => true,
        // Control Pictures, OCR, Enclosed Alphanumerics (①..⑳)
        0x2400..=0x24FF => true,
        // Geometric Shapes, Misc Symbols, Dingbats (upright ranges; arrows/box-drawing are R)
        0x25A0..=0x2619
        | 0x2620..=0x2767
        | 0x2776..=0x2793
        | 0x2B12..=0x2B2F
        | 0x2B50..=0x2B59
        | 0x2BB8..=0x2BD1
        | 0x2BD3..=0x2BEB
        | 0x2BF0..=0x2BFF => true,
        // CJK Radicals, Kangxi, IDC, CJK Symbols, Hiragana, Katakana, Bopomofo,
        // Hangul Compat Jamo, Kanbun, CJK Strokes, Enclosed CJK, CJK Compat,
        // CJK Unified Ideographs Ext A, Yijing, CJK Unified Ideographs (all Tu/Tr handled above)
        0x2E80..=0x9FFF => true,
        // Yi Syllables & Radicals
        0xA000..=0xA4CF => true,
        // Hangul Jamo Ext A, Hangul Syllables, Hangul Jamo Ext B
        0xA960..=0xA97F | 0xAC00..=0xD7FF => true,
        // Private Use Area (often CJK gaiji in EPUBs)
        0xE000..=0xF8FF => true,
        // CJK Compatibility Ideographs
        0xF900..=0xFAFF => true,
        // Vertical Forms (U+FE10..=U+FE1F) & CJK Compatibility Forms (U+FE30..=U+FE4F)
        0xFE10..=0xFE1F | 0xFE30..=0xFE4F => true,
        // Small Form Variants upright (FE58 ﹘, FE63..=FE66 ﹣﹢﹤﹥﹦ are R; FE50..=FE52 Tu; FE59..=FE5E Tr)
        0xFE53..=0xFE57 | 0xFE5F..=0xFE62 | 0xFE67..=0xFE6F => true,
        // Fullwidth ASCII upright (FF0D － and FF1C..=FF1E ＜＝＞ are R; Tu/Tr handled above; FF61..=FFDC halfwidth are R)
        0xFF02..=0xFF07
        | 0xFF0A..=0xFF0B
        | 0xFF0F..=0xFF19
        | 0xFF20..=0xFF3A
        | 0xFF3C
        | 0xFF3E
        | 0xFF40..=0xFF5A
        | 0xFFE0..=0xFFE2
        | 0xFFE4..=0xFFE7 => true,
        // Specials (object replacement, replacement char)
        0xFFF0..=0xFFFF => true,
        // Supplementary East Asian & Symbol blocks
        0x16FE0..=0x18DFF // Ideographic Symbols, Tangut, Khitan
        | 0x1AFF0..=0x1B2FF // Kana Extended-B, Kana Supplement, Small Kana Ext, Nushu
        | 0x1D250..=0x1D281 // Unicode 18.0 Rev. 35
        | 0x1D300..=0x1D37F // Tai Xuan Jing & Counting Rod Numerals
        | 0x1F000..=0x1FAFF // Mahjong, Domino, Playing Cards, Enclosed Supp, Emoji & Pictographs
        | 0x20000..=0x3FFFF // CJK Unified Ideographs Ext B–J & Compat Supp
            => true,
        _ => false,
    };

    if upright { Vo::U } else { Vo::R }
}

/// UAX #50 §3.2.1: orientation of a UAX #29 grapheme cluster.
///
/// Determined by the first scalar value's `vo`, **except** if the cluster contains
/// any enclosing combining mark (`GeneralCategory::EnclosingMark`), in which case
/// the whole cluster has [`Vo::U`].
pub fn cluster_vo(cluster: &str) -> Vo {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return Vo::U;
    };
    if get_general_category(first) == Gc::EnclosingMark
        || chars.any(|c| get_general_category(c) == Gc::EnclosingMark)
    {
        return Vo::U;
    }
    vo(first)
}

/// Whether `c` attaches to a preceding base character in a grapheme cluster
/// (combining marks, variation selectors, ZWJ/ZWNJ, emoji skin-tone modifiers),
/// so neither line breaks nor justification gaps may split before `c`.
#[inline]
pub fn is_cluster_continuation(c: char) -> bool {
    matches!(
        c,
        '\u{200C}'..='\u{200D}'
            | '\u{180B}'..='\u{180F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{E0100}'..='\u{E01EF}'
            | '\u{1F3FB}'..='\u{1F3FF}'
    ) || matches!(
        get_general_category(c),
        Gc::NonspacingMark | Gc::SpacingMark | Gc::EnclosingMark
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_uax50_assignments() {
        // Upright CJK, Kana, Hangul, fullwidth alnum, emoji
        for c in [
            '漢', 'あ', 'ア', '한', 'Ａ', '１', '　', '①', '℃', '‼', '😀', '𠀀',
        ] {
            assert_eq!(vo(c), Vo::U, "{c:?}");
        }
        // Rotated: ASCII, accented Latin, Greek, Cyrillic, dashes, arrows, math, halfwidth kana, fullwidth ＝/－
        for c in [
            'A', '1', '(', ')', '[', ']', '-', '/', 'é', 'ō', 'α', 'Я', '—', '―', '–', '…', '⋯',
            '→', '≤', '«', '»', 'ｰ', '－', '＝', '＜', '＞', '─', '“', '”', '‘', '’',
        ] {
            assert_eq!(vo(c), Vo::R, "{c:?}");
        }
        // Tu: stops/commas, small kana, squared words, Rev. 35 U+1B168
        for c in [
            '、', '。', '，', '．', '！', '？', 'っ', 'ャ', 'ㇰ', '㋿', '㍿', '𛅨',
        ] {
            assert_eq!(vo(c), Vo::Tu, "{c:?}");
        }
        // Tr: brackets, prolonged sound mark, wave dash, double hyphen, fullwidth colon/semicolon
        for c in [
            '「', '」', '（', '）', 'ー', '〜', '～', '〰', '゠', '〝', '〟', '：', '；', '［',
            '］', '｟', '｠',
        ] {
            assert_eq!(vo(c), Vo::Tr, "{c:?}");
        }
    }

    #[test]
    fn cluster_vo_enclosing_mark_rule() {
        assert_eq!(cluster_vo("e\u{0301}"), Vo::R);
        assert_eq!(cluster_vo("a\u{20DD}"), Vo::U); // enclosing circle overrides R -> U
        assert_eq!(cluster_vo("か\u{3099}"), Vo::U);
        assert_eq!(cluster_vo("葛\u{E0100}"), Vo::U);
        assert!(is_cluster_continuation('\u{0301}'));
        assert!(is_cluster_continuation('\u{E0100}'));
        assert!(is_cluster_continuation('\u{3099}'));
        assert!(!is_cluster_continuation('漢'));
    }
}
