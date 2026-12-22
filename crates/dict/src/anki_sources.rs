//! Which Anki decks and note types count as known words in which language.
//!
//! Each language has its own choice. Before 2026-12-22 one shared choice was
//! read for every language, so a Chinese deck also gave Japanese words (any
//! kanji field is readable as Japanese). [`sort`] divides such a shared choice,
//! or a whole collection when nothing was chosen, by what the cards hold. It
//! runs once; afterwards the user's choice is all that counts.

use crate::lang_detect::{guess_lang_from_entries, infer_lang_from_title_opt};
use hanstat_reading_core::chars::{NormStats, is_han, is_hangul_syllable, is_kana};
use hanstat_reading_core::knowledge::clean_field;
use hanstat_reading_core::lang::{Lang, PerLang};
use std::collections::{BTreeMap, BTreeSet};

/// Notes worth reading per deck and note type.
pub const SAMPLE: usize = 200;

/// One note of a deck, its fields as Anki stores them.
#[derive(Clone, Debug, Default)]
pub struct Note {
    /// Full name with `::` separators.
    pub deck: String,
    pub note_type: String,
    /// The fields counted as words.
    pub word: String,
    /// All fields, for readings and meanings beside a kanji-only word.
    pub fields: String,
}

/// One language's share, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Share {
    /// Each includes its subdecks.
    pub decks: Vec<String>,
    /// Empty: every note type in those decks.
    pub note_types: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vote {
    Lang(Lang),
    /// Characters Chinese and Japanese share, and no other sign.
    Han,
    /// The same with kana in another field: a reading, or a Japanese gloss.
    HanWithKana,
    Latin,
}

/// Written in Chinese and not in Japanese: missing from Windows-31J. The four
/// Jōyō kanji that code page lacks too are left out.
fn only_chinese(c: char) -> bool {
    is_han(c) && !matches!(c, '𠮟' | '塡' | '剝' | '頰') && {
        let mut b = [0; 4];
        encoding_rs::SHIFT_JIS.encode(c.encode_utf8(&mut b)).2
    }
}

/// Written in Japanese and not in Chinese (気, 駅, 込): in Windows-31J, but in
/// neither GB 2312 nor Big5.
fn only_japanese(c: char) -> bool {
    if !is_han(c) || only_chinese(c) || matches!(c, '𠮟' | '塡' | '剝' | '頰') {
        return false;
    }
    let mut b = [0; 4];
    let s: &str = c.encode_utf8(&mut b);
    let (gb, _, bad) = encoding_rs::GBK.encode(s);
    if !bad && gb.len() == 2 && (0xB0..=0xF7).contains(&gb[0]) && gb[1] >= 0xA1 {
        return false;
    }
    let (big5, _, bad) = encoding_rs::BIG5.encode(s);
    bad || big5.len() != 2 || !matches!(big5[0], 0xA4..=0xC6 | 0xC9..=0xF9)
}

/// Pinyin's third tone (a macron alone is also rōmaji) or bopomofo.
fn is_chinese_reading(c: char) -> bool {
    matches!(
        c,
        'ǎ' | 'ě' | 'ǐ' | 'ǒ' | 'ǔ' | 'ǚ' | 'ǖ' | 'ǘ' | 'ǜ' | '\u{3105}'..='\u{312F}'
    )
}

fn vote(n: &Note, norm: &mut NormStats) -> Option<(Vote, String)> {
    let word = clean_field(&n.word, norm);
    let count = |f: &dyn Fn(char) -> bool| word.chars().filter(|&c| f(c)).count();
    let v = if count(&is_hangul_syllable) > 0 {
        Vote::Lang(Lang::Ko)
    } else if count(&|c| is_han(c) || is_kana(c)) > 0 {
        let (kana, zh) = (count(&is_kana), count(&only_chinese));
        // A single の in a Chinese name doesn't make it Japanese.
        if zh > kana {
            Vote::Lang(Lang::Zh)
        } else if kana > 0 || count(&only_japanese) > 0 {
            Vote::Lang(Lang::Ja)
        } else if n.fields.chars().any(is_chinese_reading) {
            Vote::Lang(Lang::Zh)
        } else if n.fields.chars().any(is_kana) {
            Vote::HanWithKana
        } else {
            Vote::Han
        }
    } else if count(&char::is_alphabetic) > 0 {
        Vote::Latin
    } else {
        return None;
    };
    Some((v, word))
}

/// The languages of the notes of one note type in one deck.
fn languages(deck: &str, votes: &[&(Vote, String)]) -> BTreeSet<usize> {
    let mut n: PerLang<usize> = PerLang::default();
    let (mut han, mut kana) = (0, 0);
    let mut latin: Vec<&str> = Vec::new();
    for (v, word) in votes {
        match v {
            Vote::Lang(l) => n[*l] += 1,
            Vote::Han => han += 1,
            Vote::HanWithKana => kana += 1,
            Vote::Latin => latin.push(word),
        }
    }
    // The undecided notes go with the decided ones.
    if n[Lang::Ja] >= n[Lang::Zh] {
        n[Lang::Ja] += kana;
    } else {
        n[Lang::Zh] += kana;
    }
    let ja = match n[Lang::Ja].cmp(&n[Lang::Zh]) {
        std::cmp::Ordering::Equal => infer_lang_from_title_opt(deck) == Some(Lang::Ja),
        o => o.is_gt(),
    };
    n[if ja { Lang::Ja } else { Lang::Zh }] += han;
    if !latin.is_empty() {
        let l = guess_lang_from_entries(deck, latin.iter().map(|w| (*w, "")), false);
        n[if l.is_latin() { l } else { Lang::En }] += latin.len();
    }
    // A few strays (DNA in a Chinese deck) don't make a deck bilingual.
    let total: usize = n.iter().map(|(_, c)| c).sum();
    n.iter()
        .filter(|(_, c)| **c > 0 && **c * 5 >= total)
        .map(|(l, _)| l.index())
        .collect()
}

fn within(deck: &str, root: &str) -> bool {
    deck == root
        || deck
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with("::"))
}

/// Divide `notes`, a sample of every deck and note type of the shared choice,
/// among the languages. `chosen`: the decks of that choice, empty for all.
/// `any_type`: no note types were chosen; a language's then stay open unless a
/// deck mixes languages by note type.
pub fn sort(notes: &[Note], chosen: &[String], any_type: bool) -> PerLang<Share> {
    let mut norm = NormStats::default();
    let votes: Vec<Option<(Vote, String)>> = notes.iter().map(|n| vote(n, &mut norm)).collect();
    let mut cells: BTreeMap<(&str, &str), Vec<&(Vote, String)>> = BTreeMap::new();
    for (n, v) in notes.iter().zip(&votes) {
        if let Some(v) = v {
            cells.entry((&n.deck, &n.note_type)).or_default().push(v);
        }
    }
    let cells: BTreeMap<(&str, &str), BTreeSet<usize>> = cells
        .into_iter()
        .map(|((deck, nt), v)| ((deck, nt), languages(deck, &v)))
        .collect();
    let decks: BTreeSet<&str> = cells.keys().map(|(d, _)| *d).collect();

    PerLang::from_fn(|lang| {
        let has = |langs: &BTreeSet<usize>| langs.contains(&lang.index());
        let own: BTreeSet<&str> = cells
            .iter()
            .filter(|(_, l)| has(l))
            .map(|((d, _), _)| *d)
            .collect();
        let mut share = Share::default();
        for &deck in &own {
            // The highest deck of the choice whose cards are all this language's.
            let top = deck
                .match_indices("::")
                .map(|(i, _)| &deck[..i])
                .chain([deck])
                .find(|a| {
                    (chosen.is_empty() || chosen.iter().any(|c| within(a, c)))
                        && decks
                            .iter()
                            .filter(|d| within(d, a))
                            .all(|d| own.contains(d))
                })
                .unwrap_or(deck);
            if !share.decks.iter().any(|d| d == top) {
                share.decks.push(top.to_owned());
            }
        }
        let mixed = cells
            .iter()
            .any(|((d, _), l)| own.contains(d) && !has(l) && !l.is_empty());
        if !any_type || mixed {
            let types: BTreeSet<&str> = cells
                .iter()
                .filter(|(_, l)| has(l))
                .map(|((_, nt), _)| *nt)
                .collect();
            share.note_types = types.into_iter().map(str::to_owned).collect();
        }
        share
    })
}

/// `n` indices spread evenly over `0..len`: a deck's notes are in the order
/// they were added, and its first ones may not be typical.
pub fn spread(len: usize, n: usize) -> impl Iterator<Item = usize> {
    let take = len.min(n);
    (0..take).map(move |i| i * len / take)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(deck: &str, nt: &str, word: &str, rest: &str) -> Note {
        Note {
            deck: deck.into(),
            note_type: nt.into(),
            word: word.into(),
            fields: format!("{word}\u{1f}{rest}"),
        }
    }

    fn decks(s: &PerLang<Share>, l: Lang) -> Vec<&str> {
        s[l].decks.iter().map(String::as_str).collect()
    }

    #[test]
    fn character_sets() {
        assert!("说你吗让说".chars().all(only_chinese));
        assert!("気駅図売込働".chars().all(only_japanese));
        for c in "学生日本印度姑娘可惜這們剝".chars() {
            assert!(!only_chinese(c) && !only_japanese(c), "{c}");
        }
    }

    /// The words of the report: all readable as Japanese, from a Chinese deck.
    #[test]
    fn chinese_deck_is_not_japanese() {
        let n: Vec<Note> = [
            ("印度", "Yìndù"),
            ("姑娘", "gūniang"),
            ("可惜", "kěxī"),
            ("学生", "xuésheng"),
            ("稍", "shāo"),
        ]
        .iter()
        .map(|(w, p)| note("中文", "Lapis", w, p))
        .collect();
        let s = sort(&n, &[], true);
        assert_eq!(decks(&s, Lang::Zh), ["中文"]);
        assert!(s[Lang::Zh].note_types.is_empty());
        for l in Lang::ALL.into_iter().filter(|l| !l.is_zh()) {
            assert_eq!(s[l], Share::default(), "{l:?}");
        }
        // Nothing but shared characters: Chinese, unless the name says Japanese.
        let bare = |deck: &str| sort(&[note(deck, "Basic", "学生", "student")], &[], true);
        assert_eq!(decks(&bare("Words"), Lang::Zh), ["Words"]);
        assert_eq!(decks(&bare("JLPT N5"), Lang::Ja), ["JLPT N5"]);
    }

    #[test]
    fn japanese_deck_keeps_its_kanji_only_words() {
        let n = [
            note("Mining", "Lapis", "学生", "がくせい"),
            note("Mining", "Lapis", "食べる", "たべる"),
            note("Mining", "Lapis", "日本", "日本[にほん]"),
            note("Mining", "Lapis", "駅", "station"),
        ];
        let s = sort(&n, &[], true);
        assert_eq!(decks(&s, Lang::Ja), ["Mining"]);
        assert_eq!(s[Lang::Zh], Share::default());
        // Chinese cards with Japanese meanings are still Chinese.
        let n = [
            note("中国語", "Basic", "你好", "nǐ hǎo\u{1f}こんにちは"),
            note("中国語", "Basic", "学生", "xuésheng\u{1f}がくせい"),
            note("中国語", "Basic", "大家", "dàjiā\u{1f}みなさん"),
        ];
        let s = sort(&n, &[], true);
        assert_eq!(decks(&s, Lang::Zh), ["中国語"]);
        assert_eq!(s[Lang::Ja], Share::default());
    }

    #[test]
    fn decks_split_at_the_highest_pure_level() {
        let n = [
            note("Lang::Chinese::HSK", "Basic", "说话", ""),
            note("Lang::Chinese::Mined", "Basic", "這個", ""),
            note("Lang::Japanese", "Basic", "食べる", ""),
            note("Lang::Korean", "Basic", "학교(學校)", ""),
            note("Trivia", "Basic", "What is the capital of the country?", ""),
        ];
        let s = sort(&n, &[], true);
        assert_eq!(decks(&s, Lang::Zh), ["Lang::Chinese"]);
        assert_eq!(decks(&s, Lang::Ja), ["Lang::Japanese"]);
        assert_eq!(decks(&s, Lang::Ko), ["Lang::Korean"]);
        assert_eq!(decks(&s, Lang::En), ["Trivia"]);
        // Never above the chosen deck.
        let chosen = ["Lang::Chinese::HSK".to_owned()];
        let s = sort(&n[..1], &chosen, false);
        assert_eq!(decks(&s, Lang::Zh), chosen);
        assert_eq!(s[Lang::Zh].note_types, ["Basic"]);
    }

    #[test]
    fn a_mixed_deck_splits_by_note_type() {
        let n = [
            note("Default", "Chinese", "说话", ""),
            note("Default", "Japanese", "食べる", ""),
        ];
        let s = sort(&n, &[], true);
        assert_eq!(decks(&s, Lang::Zh), ["Default"]);
        assert_eq!(s[Lang::Zh].note_types, ["Chinese"]);
        assert_eq!(decks(&s, Lang::Ja), ["Default"]);
        assert_eq!(s[Lang::Ja].note_types, ["Japanese"]);
    }

    #[test]
    fn latin_decks_get_one_language() {
        let de: Vec<Note> = ["der Hund", "die Straße", "schön", "das Mädchen", "gehen"]
            .iter()
            .map(|w| note("A1", "Basic", w, "x"))
            .collect();
        let s = sort(&de, &[], true);
        assert_eq!(decks(&s, Lang::De), ["A1"]);
        for l in [Lang::En, Lang::Fr, Lang::Es] {
            assert_eq!(s[l], Share::default(), "{l:?}");
        }
    }

    #[test]
    fn strays_and_spread() {
        let mut n: Vec<Note> = (0..9).map(|_| note("D", "B", "说话", "")).collect();
        n.push(note("D", "B", "DNA", ""));
        n.push(note("D", "B", "<img src=x.png>", ""));
        let s = sort(&n, &[], true);
        assert_eq!(s[Lang::En], Share::default());
        assert_eq!(spread(1000, 4).collect::<Vec<_>>(), [0, 250, 500, 750]);
        assert_eq!(spread(2, 4).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(spread(0, 4).count(), 0);
    }
}
