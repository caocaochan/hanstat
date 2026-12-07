//! Words written apart: separable verbs and the like (说了梦话 → 说梦话,
//! 帮了我一个忙 → 帮忙, 睡不着觉 → 睡觉), found from their verb, the
//! character looked up.
//!
//! Only the words of `data/separable-words.txt` are tried (Wiktionary's
//! Chinese separable verbs and the HSK 3.0 words written with ∥; see
//! `examples/separable_words.rs`); in all of them the verb is the first
//! character. The verb must be a word of its own as the book's segmenter cut
//! it, and the rest of the word must follow within [`MAX_GAP`] characters,
//! starting and ending where the segmenter cut words: so 上了车站 is not 上车
//! (车站 is one word), nor 见到对面 见面, nor 生日气氛 生气. When the rest is a
//! single verb complement (打开, 看见, 出来) only 得 or 不 may come between
//! (打不开, 看得见), as in the grammar, and the segmenter may have kept the
//! three as one word.

use std::collections::HashSet;
use std::sync::OnceLock;

/// Characters between the verb and the rest: 帮了我一个大忙 has 5.
pub const MAX_GAP: usize = 6;
/// The longest rest of a listed word (the list keeps words up to 6).
const MAX_REST: usize = 5;
/// The text a split lookup reads from the verb.
pub const SCAN: usize = 1 + MAX_GAP + MAX_REST;

/// Single-character results and directions that make a word a verb plus
/// complement, which takes only 得 or 不 between.
const COMPLEMENTS: &str = "来去上下进出回过起开到见完好住懂会成走掉着倒透死坏清惯动";

/// What may come between a verb and its object, character by character
/// (the verb itself too: 点了点头): aspect, complements, negation, numbers
/// and measure words, pronouns and 的, a few question and degree words and
/// short adjectives. Content words in between mean the two are no word: in
/// 打起仗来都要钱, 吃完饭找几个人, 打着算盘的人 or 叫没见着人 (长风渡, cut
/// with LTP, 2026-12-03) the matches were wrong, while 叹了口气, 使了个眼色,
/// 说不出话, 吃什么亏 and 帮了我一个大忙 keep matching.
const GAP_CHARS: &str = concat!(
    "了过着得不没",
    "起出来去上下进回开完好惯住到成",
    "一二两三四五六七八九十百千万几半整满每某",
    "个口次回顿场番遍声趟阵眼步拳脚刀件点些杯碗句封首本张份位种样把只条天日年夜晚",
    "的我你他她它您们咱俺自己",
    "这那么什啥哪多少好大小长短",
);

/// Measure words: after a number or 这/那 one is no object (出这口气 is 出气,
/// not 出口; 上一场 no 上场; 掏出了一张 no 出张; 再过一年 no 过年), unlike 睡了一觉
/// or 行了一礼, and except 面 (见了一面 is 见面). With [`CLASSIFIERS`].
const MEASURES: &str = "个口次回顿场番遍声趟阵眼步件点些杯碗句封首本张份位种样把只条道片年天日夜";
const COUNTERS: &str = "一二两三四五六七八九十百千万几半这那哪每某";

/// The measure words CC-CEDICT names (its "CL:" notes, in the 2026-11-16
/// release as converted to Yomitan by MarvNC/cc-cedict-yomitan): the
/// characters named for at least 3 words, numerals left out. Between a verb
/// and its object only after a number or 这/那, maybe with 大/小/整/满/长
/// between (开了一扇门, 吃了一大碗饭); after one, never the object.
const CLASSIFIERS: &str = "个個條条张張隻只把座根次場场家台位部臺本份件块塊間间道項项片顆颗種种支名筆副笔门門粒棵辆輛枚头顿頓頭双篇雙處处股面盘盤杯盒套匹段所架阵出陣齣朵對节節对枝點点瓶幢届栋屆口棟艘樁通首桩頂顶封尊床冊册包番幅層层方列鐘钟分起班盏株席餐盞秒罐堂期趟縷絲丝路扇群缕壺滴服桿組壶管杆句轮组堆輪柄宗聲声撮身打碗则則瓣";

fn is_measure(c: char) -> bool {
    MEASURES.contains(c) || CLASSIFIERS.contains(c)
}

/// Size words between a number and its measure word (一大片, 一整天).
const SIZES: &str = "大小整满长";

/// `before` ends with a number or 这/那, maybe followed by a size word.
fn after_counter(before: &[char]) -> bool {
    before
        .iter()
        .rev()
        .find(|c| !SIZES.contains(**c))
        .is_some_and(|c| COUNTERS.contains(*c))
}

/// What comes between `verb` and its object is grammar only (see
/// [`GAP_CHARS`]); any measure word may follow a number, the verb itself or
/// 了/过/着 (开了扇门, as spoken).
fn gap_ok(verb: char, between: &[char]) -> bool {
    between.iter().enumerate().all(|(i, &c)| {
        c == verb
            || GAP_CHARS.contains(c)
            || (CLASSIFIERS.contains(c)
                && (after_counter(&between[..i])
                    || between[..i].last().is_none_or(|p| "了过着".contains(*p))))
    })
}

/// Particles no object starts with (打了一个…的 is no 打的).
const PARTICLES: &str = "的了着过得地";

fn list() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| {
        include_str!("../../../data/separable-words.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect()
    })
}

/// The first characters (verbs) of the listed words, Simplified.
fn verbs() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| list().iter().filter_map(|w| w.chars().next()).collect())
}

/// Whether a listed word written apart or a doubled form could start at
/// `text`'s first character: only then is the text worth cutting into
/// words for [`find`] and [`doubled`]. Never false when either would find
/// something.
pub fn may_start(text: &[char]) -> bool {
    let Some(&c) = text.first() else {
        return false;
    };
    if !crate::chars::is_han(c) {
        return false;
    }
    let shape = text.len() >= DOUBLED
        && ((text[0] == text[1] && text[2] == text[3])
            || (matches!(text[1], '不' | '没' | '沒') && text[2] == text[0]));
    shape
        || crate::script::fold_t2s(&c.to_string())
            .chars()
            .next()
            .is_some_and(|v| verbs().contains(&v))
}

/// A listed word found written apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The word as the book wrote it, without what came between (说梦话).
    pub word: String,
    /// The characters between the verb and the rest (了: 1).
    pub gap: usize,
    /// The characters from the verb to the word's end, the gap included
    /// (说了梦话: 4).
    pub span: usize,
}

/// A two-character word in a reduplicated or A-not-A form, starting at the
/// text's first character: 高高兴兴 (高兴), 喜不喜欢 (喜欢), 知没知道 (知道).
/// Always 4 characters long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doubled {
    /// The word as the book wrote it (高兴).
    pub word: String,
    /// Where its two characters are in the form (高高兴兴: 0 and 2).
    pub picked: [u8; 2],
}

/// The form's length.
pub const DOUBLED: usize = 4;

/// The two-character word in the form `text` starts with (AABB, A不AB or
/// A没AB), if any, and if the form ends where a word of the book does
/// (`ends`, as for [`find`]). Whether it is a word is the dictionaries' to
/// say.
pub fn doubled(text: &[char], ends: &[usize]) -> Option<Doubled> {
    let t = text.get(..DOUBLED)?;
    if !t.iter().all(|&c| crate::chars::is_han(c)) || !ends.contains(&DOUBLED) {
        return None;
    }
    let picked = if t[0] == t[1] && t[2] == t[3] && t[0] != t[2] {
        [0, 2]
    } else if matches!(t[1], '不' | '没' | '沒') && t[2] == t[0] && t[3] != t[0] {
        [2, 3]
    } else {
        return None;
    };
    Some(Doubled {
        word: picked.iter().map(|&i| t[i as usize]).collect(),
        picked,
    })
}

/// The listed words written apart that start at `text`'s first character,
/// nearest first (then longer first). `ends`: where the book's words end,
/// in characters from `text`'s start.
pub fn find(text: &[char], ends: &[usize]) -> Vec<Found> {
    let mut out = Vec::new();
    let Some(&verb) = text.first() else {
        return out;
    };
    if !crate::chars::is_han(verb) {
        return out;
    }
    let set = list();
    // The rules read Simplified characters (the fold keeps the length).
    let simp: Vec<char> = crate::script::fold_t2s(&text.iter().collect::<String>())
        .chars()
        .collect();
    let mut word = String::new();
    for gap in 1..=MAX_GAP {
        for rest in (1..=MAX_REST).rev() {
            let span = 1 + gap + rest;
            if span > text.len() || !ends.contains(&span) {
                continue;
            }
            let tail = &text[1 + gap..span];
            let first = simp[1 + gap];
            if !tail.iter().all(|&c| crate::chars::is_han(c)) || PARTICLES.contains(first) {
                continue;
            }
            let between = &simp[1..1 + gap];
            // After a number, a measure or size word starts the counted
            // thing, not the object (出这口气; 开一大片血迹 is not 开大).
            if rest == 1
                && (is_measure(first) && first != '面' || SIZES.contains(first))
                && after_counter(between)
            {
                continue;
            }
            let ok = if rest == 1 && COMPLEMENTS.contains(first) {
                gap == 1 && matches!(simp[1], '得' | '不')
            } else {
                ends.contains(&1) && ends.contains(&(1 + gap)) && gap_ok(simp[0], between)
            };
            if !ok {
                continue;
            }
            word.clear();
            word.push(verb);
            word.extend(tail);
            if set.contains(&crate::script::fold_t2s(&word)) {
                out.push(Found {
                    word: word.clone(),
                    gap,
                    span,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn may_start_gates_find_and_doubled() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert!(may_start(&c("说了梦话")));
        assert!(may_start(&c("說了夢話")));
        assert!(may_start(&c("高高兴兴")));
        assert!(may_start(&c("喜不喜欢")));
        assert!(!may_start(&c("的确如此")));
        assert!(!may_start(&c("。说了")));
    }

    /// `text` cut into words by spaces: the text and its word ends.
    fn cut(text: &str) -> (Vec<char>, Vec<usize>) {
        let mut chars = Vec::new();
        let mut ends = Vec::new();
        for w in text.split(' ') {
            chars.extend(w.chars());
            ends.push(chars.len());
        }
        (chars, ends)
    }

    fn words(text: &str) -> Vec<(String, usize, usize)> {
        let (c, e) = cut(text);
        find(&c, &e)
            .into_iter()
            .map(|f| (f.word, f.gap, f.span))
            .collect()
    }

    #[test]
    fn the_list_is_bundled() {
        for w in ["说梦话", "睡觉", "帮忙", "见面", "洗澡", "打开"] {
            assert!(list().contains(w), "{w}");
        }
    }

    #[test]
    fn finds_words_written_apart() {
        assert_eq!(words("说 了 梦话"), [("说梦话".into(), 1, 4)]);
        assert_eq!(words("帮 了 我 一个 大 忙"), [("帮忙".into(), 5, 7)]);
        assert_eq!(words("洗 了 个 澡"), [("洗澡".into(), 2, 4)]);
        assert_eq!(words("生 他 的 气 了"), [("生气".into(), 2, 4)]);
        assert_eq!(words("睡 不 着 觉"), [("睡觉".into(), 2, 4)]);
        assert_eq!(words("见 过 一 次 面"), [("见面".into(), 3, 5)]);
        // Traditional text: compared folded, kept as written.
        assert_eq!(words("說 了 夢話"), [("說夢話".into(), 1, 4)]);
    }

    #[test]
    fn verb_and_rest_are_words_of_their_own() {
        assert!(words("上 了 车站").is_empty(), "车站 is one word");
        assert!(words("生日 气氛").is_empty());
        assert!(words("生日 的 气").is_empty(), "生 is inside 生日");
        assert!(words("见 到 对面").is_empty(), "面 is inside 对面");
        assert!(words("说 了 胡话").is_empty(), "话 is inside 胡话");
        assert!(words("睡 个 好觉").is_empty(), "觉 is inside 好觉");
    }

    #[test]
    fn only_grammar_between() {
        assert_eq!(words("叹 了 口 气"), [("叹气".into(), 2, 4)]);
        assert_eq!(words("点 了 点 头"), [("点头".into(), 2, 4)]);
        assert_eq!(words("吃 什么 亏"), [("吃亏".into(), 2, 4)]);
        assert_eq!(words("说 不 出 话"), [("说话".into(), 2, 4)]);
        assert_eq!(words("睡 了 一 觉"), [("睡觉".into(), 2, 4)]);
        // Content words between: no word (from 长风渡).
        assert_eq!(
            words("打 起 仗 来 都 要 钱"),
            [("打仗".into(), 1, 3)],
            "not 打钱"
        );
        assert_eq!(
            words("吃 完 饭 找 几 个 人"),
            [("吃饭".into(), 1, 3)],
            "not 吃人"
        );
        assert_eq!(
            words("打 着 算盘 的 人"),
            [("打算盘".into(), 1, 4)],
            "not 打人"
        );
        assert!(words("叫 没 见 着 人").is_empty());
    }

    #[test]
    fn no_measure_word_or_particle_as_the_object() {
        assert_eq!(words("出 这 口 气"), [("出气".into(), 2, 4)], "not 出口");
        assert!(words("上 一 场").is_empty(), "not 上场");
        assert!(words("出 了 一 张 纸条").is_empty(), "not 出张");
        assert!(words("打 了 一个 他 的").is_empty(), "not 打的");
        assert!(words("过 了 七 年").is_empty(), "not 过年");
        assert_eq!(words("过 完 年"), [("过年".into(), 1, 3)]);
        // Nor CC-CEDICT's, after a size word too (洇开一大片血迹).
        assert!(words("开 一 大 片 血迹").is_empty(), "not 开片 or 开大");
        // 见了一面 is 见面, though 面 is a measure word.
        assert_eq!(words("见 了 一 面"), [("见面".into(), 2, 4)]);
    }

    #[test]
    fn any_measure_word_between() {
        // 扇 is no measure word of the short list: CC-CEDICT's.
        assert_eq!(words("开 了 一 扇 门"), [("开门".into(), 3, 5)]);
        assert_eq!(words("喝 了 一 大 壶 酒"), [("喝酒".into(), 4, 6)]);
        // With no number: after the verb or 了.
        assert_eq!(words("关 了 扇 门"), [("关门".into(), 2, 4)]);
        assert_eq!(words("喝 口 水"), [("喝水".into(), 1, 3)]);
        // Not after a content word.
        assert!(words("开 我 扇 门").is_empty());
        // Traditional text: the rules read it folded.
        assert_eq!(words("開 了 一 扇 門"), [("開門".into(), 3, 5)]);
        assert_eq!(words("洗 個 澡"), [("洗澡".into(), 1, 3)]);
    }

    #[test]
    fn complements_take_only_de_or_bu() {
        assert_eq!(words("打 不 开"), [("打开".into(), 1, 3)]);
        assert_eq!(words("看 得 见"), [("看见".into(), 1, 3)]);
        assert_eq!(words("看不见"), [("看见".into(), 1, 3)], "cut as one word");
        assert!(words("打 了 开").is_empty());
        assert!(words("看 了 一 眼 见").is_empty());
    }

    #[test]
    fn nothing_too_far_or_unlisted() {
        assert!(words("帮 了 我 一 个 很 大 的 忙").is_empty(), "gap of 7");
        assert!(words("吃 了 早饭").is_empty(), "吃早饭 is not listed");
        assert!(words("了 说 梦话").is_empty());
        assert!(words("说").is_empty());
    }

    fn doubled_of(text: &str) -> Option<(String, [u8; 2])> {
        let (c, e) = cut(text);
        doubled(&c, &e).map(|d| (d.word, d.picked))
    }

    #[test]
    fn doubled_and_a_not_a_forms() {
        assert_eq!(doubled_of("高高兴兴 地"), Some(("高兴".into(), [0, 2])));
        assert_eq!(doubled_of("干干净净"), Some(("干净".into(), [0, 2])));
        assert_eq!(doubled_of("喜 不 喜欢 吗"), Some(("喜欢".into(), [2, 3])));
        assert_eq!(doubled_of("知 沒 知道"), Some(("知道".into(), [2, 3])));
        // Not ending on a word's end: 是不是 + 真的.
        assert_eq!(doubled_of("是不是 真的"), None);
        assert_eq!(doubled_of("妈妈 妈妈"), None, "AAAA");
        assert_eq!(doubled_of("去 不 去"), None, "too short");
        assert_eq!(doubled_of("好好 学习"), None);
        assert_eq!(doubled_of("好 不 好 ，"), None);
    }
}
