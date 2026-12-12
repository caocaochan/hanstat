//! Tones of a pinyin reading, for colouring the popup's headword reading.
//!
//! A reading is split into one syllable per Han character of the headword,
//! whether written apart (xǐ huān) or joined (xǐhuan, Xī'ān). A syllable must
//! be a valid Mandarin pinyin syllable (or erhua `r` / interjection `m`, `n`,
//! `ng`, `hm`, `hng`); its tone is its tone mark or tone number, or neutral
//! without one. Ambiguous boundaries without a separator prefer consonant-initial
//! following syllables (GB/T 16159 apostrophe rule / maximal onset), so joined
//! words like `yínánzázhèng` split as `yí nán zá zhèng` rather than
//! `yín án zá zhèng`. A reading that can't be split so (zhuyin, letters in the
//! headword) gets no colours.

use crate::chars::is_han;
use std::ops::Range;

/// Exact sorted table of valid Mandarin pinyin syllables (lowercase, tone marks
/// removed, `ü` written as `v`), plus erhua `r` and interjections `hm`, `hng`,
/// `ng`. Single-letter nasal interjections `m` and `n` are handled separately so
/// they cannot steal consonants mid-word.
const SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao", "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi",
    "bian", "biang", "biao", "bie", "bin", "bing", "bo", "bu", "ca", "cai", "can", "cang", "cao",
    "ce", "cei", "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng",
    "chi", "chong", "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo",
    "ci", "cong", "cou", "cu", "cuan", "cui", "cun", "cuo", "da", "dai", "dan", "dang", "dao",
    "de", "dei", "den", "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou",
    "du", "duan", "duang", "dui", "dun", "duo", "e", "ei", "en", "eng", "er", "fa", "fan", "fang",
    "fei", "fen", "feng", "fiao", "fo", "fou", "fu", "ga", "gai", "gan", "gang", "gao", "ge",
    "gei", "gen", "geng", "gong", "gou", "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo",
    "ha", "hai", "han", "hang", "hao", "he", "hei", "hen", "heng", "hm", "hng", "hong", "hou",
    "hu", "hua", "huai", "huan", "huang", "hui", "hun", "huo", "ji", "jia", "jian", "jiang",
    "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju", "juan", "jue", "jun", "ka", "kai", "kan",
    "kang", "kao", "ke", "kei", "ken", "keng", "kong", "kou", "ku", "kua", "kuai", "kuan", "kuang",
    "kui", "kun", "kuo", "la", "lai", "lan", "lang", "lao", "le", "lei", "leng", "li", "lia",
    "lian", "liang", "liao", "lie", "lin", "ling", "liu", "lo", "long", "lou", "lu", "luan", "lue",
    "lun", "luo", "lv", "lve", "ma", "mai", "man", "mang", "mao", "me", "mei", "men", "meng", "mi",
    "mian", "miao", "mie", "min", "ming", "miu", "mo", "mou", "mu", "na", "nai", "nan", "nang",
    "nao", "ne", "nei", "nen", "neng", "ng", "ni", "nian", "niang", "niao", "nie", "nin", "ning",
    "niu", "nong", "nou", "nu", "nuan", "nue", "nun", "nuo", "nv", "nve", "o", "ou", "pa", "pai",
    "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin", "ping", "po",
    "pou", "pu", "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu",
    "quan", "que", "qun", "r", "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou",
    "ru", "rua", "ruan", "rui", "run", "ruo", "sa", "sai", "san", "sang", "sao", "se", "sei",
    "sen", "seng", "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen", "sheng", "shi",
    "shou", "shu", "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo", "si", "song", "sou",
    "su", "suan", "sui", "sun", "suo", "ta", "tai", "tan", "tang", "tao", "te", "tei", "teng",
    "ti", "tian", "tiao", "tie", "ting", "tong", "tou", "tu", "tuan", "tui", "tun", "tuo", "wa",
    "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu", "xi", "xia", "xian", "xiang", "xiao",
    "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan", "xue", "xun", "ya", "yai", "yan", "yang",
    "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan", "yue", "yun", "za", "zai",
    "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan", "zhang", "zhao",
    "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua", "zhuai", "zhuan",
    "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui", "zun", "zuo",
];

fn is_sep(c: char) -> bool {
    matches!(c, ' ' | '\'' | '’' | '-' | '·' | ',' | '，' | '、')
}

/// Combining tone diacritic (NFD form, e.g. `ê̄`, `ê̌`, `m̄`, `m̀`).
fn combining_tone(c: char) -> Option<u8> {
    Some(match c {
        '\u{0304}' => 1, // combining macron
        '\u{0301}' => 2, // combining acute
        '\u{030C}' => 3, // combining caron
        '\u{0300}' => 4, // combining grave
        _ => return None,
    })
}

/// A letter with its tone mark taken off, and the tone (0: none).
fn base(c: char) -> Option<(char, u8)> {
    let c = c.to_lowercase().next()?;
    Some(match c {
        'a' | 'e' | 'i' | 'o' | 'u' | 'v' => (c, 0),
        'ü' => ('v', 0),
        'ê' => ('e', 0),
        'ā' => ('a', 1),
        'á' => ('a', 2),
        'ǎ' => ('a', 3),
        'à' => ('a', 4),
        'ē' => ('e', 1),
        'é' | 'ế' => ('e', 2),
        'ě' => ('e', 3),
        'è' | 'ề' => ('e', 4),
        'ī' => ('i', 1),
        'í' => ('i', 2),
        'ǐ' => ('i', 3),
        'ì' => ('i', 4),
        'ō' => ('o', 1),
        'ó' => ('o', 2),
        'ǒ' => ('o', 3),
        'ò' => ('o', 4),
        'ū' => ('u', 1),
        'ú' => ('u', 2),
        'ǔ' => ('u', 3),
        'ù' => ('u', 4),
        'ǖ' => ('v', 1),
        'ǘ' => ('v', 2),
        'ǚ' => ('v', 3),
        'ǜ' => ('v', 4),
        'ń' => ('n', 2),
        'ň' => ('n', 3),
        'ǹ' => ('n', 4),
        'ḿ' => ('m', 2),
        c if c.is_ascii_lowercase() => (c, 0),
        _ => return None,
    })
}

/// Whether `s` (lowercase, no tone marks, `ü` as `v`) is a valid Mandarin
/// pinyin syllable, erhua `r`, or `hm`/`hng`/`ng`.
fn is_syllable(s: &str) -> bool {
    SYLLABLES.binary_search(&s).is_ok()
}

fn is_valid_candidate(letters: &str, marked: u8, separated: bool, next: Option<char>) -> bool {
    if matches!(letters, "m" | "n") {
        let next_delim = next.is_none_or(|c| is_sep(c) || matches!(c, '1'..='5'));
        return (marked > 0 && next_delim) || (separated && next_delim);
    }
    is_syllable(letters)
}

fn step_cost(letters: &str, marked: u8, separated: bool) -> u32 {
    if !separated {
        if matches!(letters.as_bytes()[0], b'a' | b'e' | b'o') {
            // In standard pinyin (GB/T 16159), a vowel-initial syllable after
            // another syllable without whitespace requires an apostrophe when
            // ambiguous (e.g. `yīn'àn` vs `yínán`, `fāng'àn` vs `fǎngǎn`).
            // Prefer consonant-initial splits, falling back to unseparated
            // vowel-initial splits only when no 0-penalty split exists.
            return 10;
        }
        if letters == "ng" && marked == 0 {
            return 2;
        }
    }
    0
}

/// Each syllable's byte range in `reading` and its tone (1–4, 5 neutral),
/// if `reading` splits into exactly `n` syllables.
pub fn tones(reading: &str, n: usize) -> Option<Vec<(Range<usize>, u8)>> {
    if n == 0 || reading.chars().count() > 80 {
        return None;
    }
    let chars: Vec<(usize, char)> = reading.char_indices().collect();
    let len = chars.len();
    if n > len {
        return None;
    }

    const INF: u32 = u32::MAX;
    let stride = n + 1;
    let mut dp = vec![INF; (len + 1) * stride];
    // (syl_start, syl_end, tone)
    let mut choice = vec![(0usize, 0usize, 0u8); (len + 1) * stride];

    for i in (0..=len).rev() {
        let mut s = i;
        while s < len && is_sep(chars[s].1) {
            s += 1;
        }
        if s == len {
            dp[i * stride] = 0;
        }
    }

    let mut letters = String::with_capacity(6);
    let mut cands: Vec<(usize, u8, u32)> = Vec::with_capacity(6);

    for i in (0..len).rev() {
        let mut start = i;
        while start < len && is_sep(chars[start].1) {
            start += 1;
        }
        if start == len {
            continue;
        }
        let separated = i == 0 || start > i || matches!(chars[i - 1].1, '1'..='5');

        letters.clear();
        cands.clear();
        let mut marked = 0u8;
        let mut j = start;
        while j < len {
            let c = chars[j].1;
            if let Some(t) = combining_tone(c) {
                if letters.is_empty() || marked > 0 {
                    break;
                }
                marked = t;
                j += 1;
                if is_valid_candidate(&letters, marked, separated, chars.get(j).map(|x| x.1)) {
                    let cost = step_cost(&letters, marked, separated);
                    cands.push((j, marked, cost));
                }
                continue;
            }
            if letters.len() == 6 {
                break;
            }
            let Some((b, t)) = base(c) else { break };
            if t > 0 {
                if marked > 0 {
                    break;
                }
                marked = t;
            }
            letters.push(b);
            j += 1;
            if chars
                .get(j)
                .is_some_and(|&(_, nc)| combining_tone(nc).is_some())
            {
                continue;
            }
            if is_valid_candidate(&letters, marked, separated, chars.get(j).map(|x| x.1)) {
                let cost = step_cost(&letters, marked, separated);
                cands.push((j, marked, cost));
            }
        }

        for &(raw_end, cand_marked, cost) in cands.iter().rev() {
            let (end, tone) = match chars.get(raw_end) {
                Some(&(_, d @ '1'..='5')) => (raw_end + 1, d as u8 - b'0'),
                _ => (raw_end, if cand_marked > 0 { cand_marked } else { 5 }),
            };
            for left in 1..=n {
                let rest = dp[end * stride + (left - 1)];
                if rest == INF {
                    continue;
                }
                let total = cost.saturating_add(rest);
                let slot = i * stride + left;
                if total < dp[slot] {
                    dp[slot] = total;
                    choice[slot] = (start, end, tone);
                }
            }
        }
    }

    if dp[n] == INF {
        return None;
    }

    let mut out = Vec::with_capacity(n);
    let mut cur = 0usize;
    for left in (1..=n).rev() {
        let (syl_start, syl_end, tone) = choice[cur * stride + left];
        let from = chars[syl_start].0;
        let to = chars.get(syl_end).map_or(reading.len(), |c| c.0);
        out.push((from..to, tone));
        cur = syl_end;
    }
    Some(out)
}

/// UTF-16 code-unit spans `(start, end, tone)` for `reading` matching the Han
/// characters of `headword`. Returns an empty vector when `reading` cannot be
/// split cleanly into one pinyin syllable per Han character.
pub fn tones_utf16(reading: &str, headword: &str) -> Vec<(u32, u32, u8)> {
    if reading.is_empty() || reading == headword {
        return Vec::new();
    }
    let n = headword.chars().filter(|&c| is_han(c)).count();
    let Some(byte_spans) = tones(reading, n) else {
        return Vec::new();
    };
    let mut utf16_at = vec![0u32; reading.len() + 1];
    let mut u16_pos = 0u32;
    for (byte_idx, ch) in reading.char_indices() {
        utf16_at[byte_idx] = u16_pos;
        u16_pos += ch.len_utf16() as u32;
    }
    utf16_at[reading.len()] = u16_pos;
    byte_spans
        .into_iter()
        .map(|(range, tone)| (utf16_at[range.start], utf16_at[range.end], tone))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syl(reading: &str, n: usize) -> Option<Vec<(&str, u8)>> {
        tones(reading, n).map(|v| v.into_iter().map(|(r, t)| (&reading[r], t)).collect())
    }

    #[test]
    fn syllable_table_is_strictly_sorted() {
        for pair in SYLLABLES.windows(2) {
            assert!(
                pair[0] < pair[1],
                "SYLLABLES out of order or duplicate: {:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn joined_and_spaced_readings_split_by_syllable() {
        assert_eq!(syl("xǐhuan", 2), Some(vec![("xǐ", 3), ("huan", 5)]));
        assert_eq!(syl("xǐ huān", 2), Some(vec![("xǐ", 3), ("huān", 1)]));
        assert_eq!(
            syl("shuōmènghuà", 3),
            Some(vec![("shuō", 1), ("mèng", 4), ("huà", 4)])
        );
        assert_eq!(syl("Xī'ān", 2), Some(vec![("Xī", 1), ("ān", 1)]));
        assert_eq!(syl("xiān", 1), Some(vec![("xiān", 1)]));
        assert_eq!(syl("nǚ'ér", 2), Some(vec![("nǚ", 3), ("ér", 2)]));
        assert_eq!(
            syl("yīdiǎnr", 3),
            Some(vec![("yī", 1), ("diǎn", 3), ("r", 5)])
        );
        assert_eq!(syl("gāoxìng", 2), Some(vec![("gāo", 1), ("xìng", 4)]));
        assert_eq!(syl("zhuàng", 1), Some(vec![("zhuàng", 4)]));
        assert_eq!(syl("shuo1 hua4", 2), Some(vec![("shuo1", 1), ("hua4", 4)]));
    }

    #[test]
    fn maximal_onset_and_apostrophe_boundaries() {
        // Intervocalic `n` belongs to the following syllable when no apostrophe is present.
        assert_eq!(
            syl("yínánzázhèng", 4),
            Some(vec![("yí", 2), ("nán", 2), ("zá", 2), ("zhèng", 4)])
        );
        assert_eq!(
            syl("yínán zázhèng", 4),
            Some(vec![("yí", 2), ("nán", 2), ("zá", 2), ("zhèng", 4)])
        );
        assert_eq!(syl("kěnéng", 2), Some(vec![("kě", 3), ("néng", 2)]));
        assert_eq!(syl("hénán", 2), Some(vec![("hé", 2), ("nán", 2)]));
        assert_eq!(syl("xīnán", 2), Some(vec![("xī", 1), ("nán", 2)]));
        assert_eq!(syl("dànǎo", 2), Some(vec![("dà", 4), ("nǎo", 3)]));

        // Intervocalic `g` after `n` belongs to the following syllable when no apostrophe is present.
        assert_eq!(syl("fǎngǎn", 2), Some(vec![("fǎn", 3), ("gǎn", 3)]));
        assert_eq!(syl("dàngāo", 2), Some(vec![("dàn", 4), ("gāo", 1)]));
        assert_eq!(syl("shēngāo", 2), Some(vec![("shēn", 1), ("gāo", 1)]));
        assert_eq!(syl("réngé", 2), Some(vec![("rén", 2), ("gé", 2)]));
        assert_eq!(syl("bàngè", 2), Some(vec![("bàn", 4), ("gè", 4)]));
        assert_eq!(syl("míngē", 2), Some(vec![("mín", 2), ("gē", 1)]));

        // Intervocalic `r` belongs to the following syllable when no apostrophe is present.
        assert_eq!(syl("èrén", 2), Some(vec![("è", 4), ("rén", 2)]));
        assert_eq!(syl("èrán", 2), Some(vec![("è", 4), ("rán", 2)]));

        // Explicit apostrophe keeps the coda with the preceding syllable.
        assert_eq!(syl("yīn'àn", 2), Some(vec![("yīn", 1), ("àn", 4)]));
        assert_eq!(syl("fāng'àn", 2), Some(vec![("fāng", 1), ("àn", 4)]));
        assert_eq!(syl("cháng'ān", 2), Some(vec![("cháng", 2), ("ān", 1)]));
        assert_eq!(syl("tiān'é", 2), Some(vec![("tiān", 1), ("é", 2)]));
        assert_eq!(syl("pí'ǎo", 2), Some(vec![("pí", 2), ("ǎo", 3)]));

        // Sloppy apostrophe-less readings still fall back cleanly when unambiguous.
        assert_eq!(syl("xīān", 2), Some(vec![("xī", 1), ("ān", 1)]));
        assert_eq!(syl("tiāné", 2), Some(vec![("tiān", 1), ("é", 2)]));
        assert_eq!(syl("píǎo", 2), Some(vec![("pí", 2), ("ǎo", 3)]));
        assert_eq!(syl("kùài", 2), Some(vec![("kù", 4), ("ài", 4)]));
    }

    #[test]
    fn rejects_invalid_initial_final_combinations() {
        // Formerly mis-split via bogus syllables `bun`, `wun`, `shin`, `zhin`, `yen`, `tiang`.
        assert_eq!(syl("bùnéng", 2), Some(vec![("bù", 4), ("néng", 2)]));
        assert_eq!(syl("wúnéng", 2), Some(vec![("wú", 2), ("néng", 2)]));
        assert_eq!(syl("wúnài", 2), Some(vec![("wú", 2), ("nài", 4)]));
        assert_eq!(syl("shìnèi", 2), Some(vec![("shì", 4), ("nèi", 4)]));
        assert_eq!(syl("zhǐnéng", 2), Some(vec![("zhǐ", 3), ("néng", 2)]));
        assert_eq!(syl("yènèi", 2), Some(vec![("yè", 4), ("nèi", 4)]));
        assert_eq!(syl("tiāngāo", 2), Some(vec![("tiān", 1), ("gāo", 1)]));
        assert_eq!(syl("bùn", 1), None);
        assert_eq!(syl("shìn", 1), None);
    }

    #[test]
    fn punctuation_interjections_and_combining_marks() {
        assert_eq!(
            syl("yīyánjìchū，sìmǎnánzhuī", 8),
            Some(vec![
                ("yī", 1),
                ("yán", 2),
                ("jì", 4),
                ("chū", 1),
                ("sì", 4),
                ("mǎ", 3),
                ("nán", 2),
                ("zhuī", 1),
            ])
        );
        assert_eq!(syl("ǹg", 1), Some(vec![("ǹg", 4)]));
        assert_eq!(syl("ḿ", 1), Some(vec![("ḿ", 2)]));
        assert_eq!(syl("ń", 1), Some(vec![("ń", 2)]));
        assert_eq!(syl("hm", 1), Some(vec![("hm", 5)]));
        assert_eq!(syl("hng", 1), Some(vec![("hng", 5)]));
        assert_eq!(syl("ế", 1), Some(vec![("ế", 2)]));
        assert_eq!(syl("ê\u{0304}", 1), Some(vec![("ê\u{0304}", 1)]));
        assert_eq!(syl("yi2nan2", 2), Some(vec![("yi2", 2), ("nan2", 2)]));
        assert_eq!(syl("yin2an2", 2), Some(vec![("yin2", 2), ("an2", 2)]));
    }

    #[test]
    fn readings_that_dont_fit_get_no_tones() {
        assert_eq!(syl("ㄕㄨㄛ", 1), None);
        assert_eq!(syl("xǐhuan", 5), None);
        assert_eq!(syl("说", 1), None);
        assert_eq!(syl("", 0), None);
    }

    #[test]
    fn utf16_tone_spans_match_diacritics() {
        let spans = tones_utf16("xǐ huan", "喜欢");
        assert_eq!(spans, vec![(0, 2, 3), (3, 7, 5)]);
        let spans_comma = tones_utf16("yī yán, sì mǎ", "一言，驷马");
        assert_eq!(
            spans_comma,
            vec![(0, 2, 1), (3, 6, 2), (8, 10, 4), (11, 13, 3)]
        );
    }
}
