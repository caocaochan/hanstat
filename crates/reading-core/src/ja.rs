//! Japanese deinflection: the dictionary forms a written word may come from
//! (食べさせられなかった → 食べる, 書いちゃった → 書く), for the popup's
//! lookup of Japanese text.
//!
//! Written from public grammar sources only: see
//! `docs/japanese-deinflection-spec.md`, which this module implements.
//! The interface to the dictionaries is the rule identifiers on their terms
//! (`v1`, `v5k`, `vk`, `vs`, `adj-i`, ...): a candidate matches a term only if
//! they share a class ([`term_flags`]).
//!
//! Rules replace an ending and move the word between classes (a 連用形 stem,
//! a て form, a dictionary form, ...). The search is breadth first, so
//! candidates needing fewer rules come first.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::OnceLock;

/// Classes of words, as bit flags.
pub mod class {
    /// 一段 verb (`v1`).
    pub const V1: u32 = 1;
    /// 五段 verb (`v5*`).
    pub const V5: u32 = 1 << 1;
    /// なさる, くださる, いらっしゃる, おっしゃる, ござる (`v5aru`): い in the
    /// 連用形 and the imperative.
    pub const V5ARU: u32 = 1 << 2;
    /// 行く (`v5k-s`): 行って, 行った.
    pub const V5KS: u32 = 1 << 3;
    /// 来る (`vk`).
    pub const VK: u32 = 1 << 4;
    /// する and する verbs (`vs-i`, `vs-s`, `vs-c`).
    pub const VS: u32 = 1 << 5;
    /// A noun that takes する (`vs`): 勉強.
    pub const VSN: u32 = 1 << 6;
    /// ずる verb (`vz`).
    pub const VZ: u32 = 1 << 7;
    /// 形容詞 (`adj-i`).
    pub const ADJ: u32 = 1 << 8;
    /// 連用形: 食べ, 書き, し, 来.
    pub const MSTEM: u32 = 1 << 9;
    /// 未然形: 食べ, 書か, し, こ.
    pub const NSTEM: u32 = 1 << 10;
    /// A て/で form.
    pub const TE: u32 = 1 << 11;
    /// A た/だ form.
    pub const TA: u32 = 1 << 12;
    /// The text as written (or put back into a written form by a slang rule).
    pub const ANY: u32 = 1 << 13;
    /// The dictionary forms a lookup can match.
    pub const DICT: u32 = V1 | V5 | V5ARU | V5KS | VK | VS | VSN | VZ | ADJ;
    /// A verb in its dictionary form.
    pub const VERB: u32 = V1 | V5 | V5ARU | V5KS | VK | VS | VZ;
}
use class::*;

/// Rules applied to one word at most.
const MAX_DEPTH: usize = 10;
/// Candidates kept for one word at most.
const MAX_CANDIDATES: usize = 512;

/// One rule: `from` at the end of a word of class `cin` (or as written)
/// becomes `to`, and the word has class `cout`.
struct Rule {
    from: String,
    to: String,
    /// Classes the rule applies to; 0 = only the word as written.
    cin: u32,
    cout: u32,
    label: &'static str,
}

struct Rules {
    /// By the last character of `from`.
    by_last: HashMap<char, Vec<Rule>>,
    /// Rules with an empty `from`.
    empty: Vec<Rule>,
}

/// A form `word` may be inflected from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    /// [`class::ANY`] for the word as written, else its classes.
    pub cls: u32,
    /// What was taken off, outermost first (食べさせられなかった: past,
    /// negative, passive, causative). Stems and sound changes are not listed.
    pub trace: Vec<&'static str>,
}

impl Candidate {
    /// Whether a term with `flags` ([`term_flags`]) is a dictionary form of
    /// this candidate.
    pub fn accepts(&self, flags: u32) -> bool {
        self.cls == ANY || self.cls & flags & DICT != 0
    }
}

/// A term's rule identifiers (`"v5k-s vt"`) as classes.
pub fn term_flags(rules: &str) -> u32 {
    rules
        .split_whitespace()
        .map(|r| match r {
            "v1" | "v1-s" => V1,
            "v5aru" => V5 | V5ARU,
            "v5k-s" => V5 | V5KS,
            "vk" => VK,
            // Yomitan's `vs` is a する verb (する, 愛する); a noun that takes
            // する is known from its part of speech instead, given here as
            // hanstat's own `vsn`.
            "vs" | "vs-i" | "vs-s" | "vs-c" => VS,
            "vsn" => VSN,
            "vz" => VZ,
            "adj-i" | "adj-ix" => ADJ,
            r if r.starts_with("v5") => V5,
            _ => 0,
        })
        .fold(0, |a, b| a | b)
}

/// 五段 rows: dictionary ending, then the i, a, e and o rows, the て form
/// and the た form.
const GODAN: [[&str; 7]; 9] = [
    ["う", "い", "わ", "え", "お", "って", "った"],
    ["く", "き", "か", "け", "こ", "いて", "いた"],
    ["ぐ", "ぎ", "が", "げ", "ご", "いで", "いだ"],
    ["す", "し", "さ", "せ", "そ", "して", "した"],
    ["つ", "ち", "た", "て", "と", "って", "った"],
    ["ぬ", "に", "な", "ね", "の", "んで", "んだ"],
    ["ぶ", "び", "ば", "べ", "ぼ", "んで", "んだ"],
    ["む", "み", "ま", "め", "も", "んで", "んだ"],
    ["る", "り", "ら", "れ", "ろ", "って", "った"],
];

/// Adjective-ending kana rows for slang sound changes (すげぇ → すごい):
/// a, i, u, e, o.
const SLANG_ROWS: [[char; 5]; 9] = [
    ['か', 'き', 'く', 'け', 'こ'],
    ['が', 'ぎ', 'ぐ', 'げ', 'ご'],
    ['さ', 'し', 'す', 'せ', 'そ'],
    ['た', 'ち', 'つ', 'て', 'と'],
    ['な', 'に', 'ぬ', 'ね', 'の'],
    ['ば', 'び', 'ぶ', 'べ', 'ぼ'],
    ['ま', 'み', 'む', 'め', 'も'],
    ['ら', 'り', 'る', 'れ', 'ろ'],
    ['わ', 'い', 'う', 'え', 'お'],
];

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(build)
}

fn build() -> Rules {
    let mut list: Vec<Rule> = Vec::new();
    let mut r = |from: &str, to: &str, cin: u32, cout: u32, label: &'static str| {
        list.push(Rule {
            from: from.into(),
            to: to.into(),
            cin,
            cout,
            label,
        });
    };

    // Stems (spec §2).
    r("", "る", MSTEM, V1 | VK, "");
    r("し", "する", MSTEM, VS, "");
    r("き", "くる", MSTEM, VK, "");
    r("じ", "ずる", MSTEM, VZ, "");
    // なさる, くださる, ...: い in the 連用形 and imperative. Dictionaries in
    // Yomitan's format tag them plain v5, so the verbs are named.
    for v in [
        "なさ",
        "くださ",
        "下さ",
        "いらっしゃ",
        "おっしゃ",
        "仰",
        "ござ",
        "御座",
    ] {
        r(&format!("{v}い"), &format!("{v}る"), MSTEM, V5 | V5ARU, "");
    }
    r("", "る", NSTEM, V1 | VK, "");
    for f in ["し", "さ", "せ"] {
        r(f, "する", NSTEM, VS, "");
    }
    r("こ", "くる", NSTEM, VK, "");
    r("じ", "ずる", NSTEM, VZ, "");
    r("ぜ", "ずる", NSTEM, VZ, "");
    for [u, i, a, e, o, te, ta] in GODAN {
        // A く verb's forms other than いて/いた may be 行く's (ていく, てく
        // need it: 呼んでいた is ている's past, never ていく's).
        let v5 = if u == "く" { V5 | V5KS } else { V5 };
        r(i, u, MSTEM, v5, "");
        r(a, u, NSTEM, v5, "");
        r(te, u, TE, V5, "-te");
        r(ta, u, TA, V5, "past");
        // Godan potential (書ける), imperative (書け), volitional (書こう),
        // conditional (書けば).
        r(&format!("{e}る"), u, V1, v5, "potential");
        r(e, u, 0, v5, "imperative");
        r(&format!("{o}う"), u, 0, v5, "volitional");
        // 行こ, 帰ろ: volitional without う.
        r(o, u, 0, v5, "volitional");
        r(&format!("{e}ば"), u, 0, v5, "-ba");
        // 書きゃ: a contraction of 書けば.
        if let Some(c) = i.chars().next()
            && let Some(ya) = small_ya(c)
        {
            r(&ya, u, 0, v5, "-ba");
        }
    }
    // て and た forms.
    for (t, cls, label) in [("て", TE, "-te"), ("た", TA, "past")] {
        let d = if t == "て" { "で" } else { "だ" };
        r(t, "る", cls, V1 | VK, label);
        r(&format!("し{t}"), "する", cls, VS, label);
        r(&format!("き{t}"), "くる", cls, VK, label);
        r(&format!("じ{t}"), "ずる", cls, VZ, label);
        for k in ["行", "い", "逝", "往"] {
            r(
                &format!("{k}っ{t}"),
                &format!("{k}く"),
                cls,
                V5 | V5KS,
                label,
            );
        }
        // 問うて, and the Kansai 買うて, 言うた.
        r(&format!("う{t}"), "う", cls, V5, label);
        r(
            if t == "て" { "くて" } else { "かった" },
            "い",
            cls,
            ADJ,
            label,
        );
        let _ = d;
    }
    for (from, to, label) in [
        ("たら", "た", "-tara"),
        ("だら", "だ", "-tara"),
        ("たり", "た", "-tari"),
        ("だり", "だ", "-tari"),
        ("たって", "た", "-tatte"),
        ("だって", "だ", "-tatte"),
    ] {
        r(from, to, 0, TA, label);
    }
    r("ちゃ", "て", 0, TE, "-cha");
    // してって, 持ってった: ていって contracted.
    for (from, to) in [
        ("てって", "て"),
        ("てった", "て"),
        ("でって", "で"),
        ("でった", "で"),
    ] {
        r(from, to, 0, TE, "-te iku");
    }
    r("じゃ", "で", 0, TE, "-cha");

    // After て: the auxiliary's own class in, a て form out.
    for (aux, cin, label) in [
        ("いる", V1, "-te iru"),
        ("る", V1, "-te iru"),
        ("おる", V5, "-te oru"),
        ("しまう", V5, "-te shimau"),
        ("おく", V5, "-te oku"),
        ("ある", V5, "-te aru"),
        // 行く-type only: ていった, never ていいた.
        ("いく", V5KS, "-te iku"),
        ("く", V5KS, "-te iku"),
        ("くる", VK, "-te kuru"),
    ] {
        r(&format!("て{aux}"), "て", cin, TE, label);
        r(&format!("で{aux}"), "で", cin, TE, label);
    }
    for (from, to, label) in [
        ("ちゃう", "て", "-te shimau"),
        ("じゃう", "で", "-te shimau"),
        ("ちまう", "て", "-te shimau"),
        ("じまう", "で", "-te shimau"),
        ("とく", "て", "-te oku"),
        ("どく", "で", "-te oku"),
        ("とる", "て", "-te oru"),
        ("どる", "で", "-te oru"),
    ] {
        r(from, to, V5, TE, label);
    }

    // Polite ます.
    for f in [
        "ます",
        "ました",
        "ません",
        "ませんでした",
        "ましょう",
        "まして",
        "ませ",
        "ますれば",
        "ましたら",
        "ませう",
    ] {
        r(f, "", 0, MSTEM, "polite");
    }
    r("やしない", "", ADJ, MSTEM, "-ya shinai");
    r("やしません", "", 0, MSTEM, "-ya shinai");

    // Negative.
    r("ない", "", ADJ, NSTEM, "negative");
    for (f, label) in [
        ("ず", "-zu"),
        ("ずに", "-zu"),
        ("ぬ", "-nu"),
        ("ん", "-n"),
        ("ざる", "-zaru"),
        ("ねば", "-neba"),
        ("んばかり", "-n bakari"),
        ("む", "-mu"),
        ("まい", "-mai"),
        ("へん", "negative (Kansai)"),
        ("ひん", "negative (Kansai)"),
    ] {
        r(f, "", 0, NSTEM, label);
    }
    r("んとする", "", VS, NSTEM, "-n to suru");
    // しないで, and しないでおく, できないでいる.
    r("ないで", "", TE, NSTEM, "negative");
    r("じ", "", 0, NSTEM, "-ji");
    r("まい", "", 0, VERB, "-mai");
    r("せえへん", "する", 0, VS, "negative (Kansai)");
    r("けえへん", "くる", 0, VK, "negative (Kansai)");
    for (f, label) in [
        ("なきゃ", "-nakya"),
        ("なくちゃ", "-nakucha"),
        ("ねえ", "negative (slang)"),
        ("ねぇ", "negative (slang)"),
        ("ねー", "negative (slang)"),
    ] {
        r(f, "ない", 0, ADJ, label);
    }

    // Passive, potential, causative.
    r("られる", "", V1, NSTEM, "passive/potential");
    r("れる", "", V1, NSTEM, "passive");
    r("させる", "", V1, NSTEM, "causative");
    r("せる", "", V1, NSTEM, "causative");
    r("される", "", V1, NSTEM, "causative passive");
    r("す", "", V5, NSTEM, "short causative");
    r("さす", "", V5, NSTEM, "short causative");
    r("される", "する", V1, VS, "passive");
    r("させる", "する", V1, VS, "causative");
    r("せられる", "する", V1, VS, "passive");
    r("できる", "する", V1, VS, "potential");
    r("できる", "", V1, VSN, "potential");
    r("こられる", "くる", V1, VK, "passive/potential");
    r("こさせる", "くる", V1, VK, "causative");
    r("これる", "くる", V1, VK, "potential");

    // Desire, manner.
    r("たい", "", ADJ, MSTEM, "-tai");
    r("たがる", "", V5, MSTEM, "-tagaru");
    r("やがる", "", V5, MSTEM, "-yagaru");
    r("すぎる", "", V1, MSTEM, "-sugiru");
    r("過ぎる", "", V1, MSTEM, "-sugiru");
    for (f, label) in [
        ("そう", "-sou"),
        ("ながら", "-nagara"),
        ("なさい", "-nasai"),
        ("つつ", "-tsutsu"),
    ] {
        r(f, "", 0, MSTEM, label);
    }

    // Imperative, volitional, conditional (non-godan).
    r("ろ", "る", 0, V1, "imperative");
    r("よ", "る", 0, V1, "imperative");
    r("しろ", "する", 0, VS, "imperative");
    r("せよ", "する", 0, VS, "imperative");
    r("こい", "くる", 0, VK, "imperative");
    r("来い", "来る", 0, VK, "imperative");
    r("な", "", 0, VERB, "negative imperative");
    r("よう", "る", 0, V1 | VK, "volitional");
    r("しよう", "する", 0, VS, "volitional");
    r("こよう", "くる", 0, VK, "volitional");
    r("しよ", "する", 0, VS, "volitional");
    r("じよう", "ずる", 0, VZ, "volitional");
    r("じろ", "ずる", 0, VZ, "imperative");
    r("ぜよ", "ずる", 0, VZ, "imperative");
    // Hearsay そう after a dictionary form (できるそう, 高いそう).
    r("そう", "", 0, VERB | ADJ, "-sou (hearsay)");
    // げ after a 連用形 (ありげ, 言いたげ).
    r("げ", "", 0, MSTEM, "-ge");
    r("れば", "る", 0, V1 | VK, "-ba");
    r("すれば", "する", 0, VS, "-ba");
    r("くれば", "くる", 0, VK, "-ba");
    r("りゃ", "る", 0, V1 | VK, "-ba");
    r("すりゃ", "する", 0, VS, "-ba");

    // Adjectives.
    for (f, label) in [
        ("く", "adverbial"),
        ("ければ", "-ba"),
        ("けりゃ", "-ba"),
        ("かろう", "volitional"),
        ("さ", "-sa"),
        ("み", "-mi"),
        ("げ", "-ge"),
        ("き", "attributive"),
        ("そう", "-sou"),
        ("くあります", "polite"),
        ("くって", "-te"),
        ("くば", "-ba"),
        ("くありません", "polite negative"),
        ("う", "adverbial (Kansai)"),
        ("うて", "-te (Kansai)"),
    ] {
        r(f, "い", 0, ADJ, label);
    }
    r("くない", "い", ADJ, ADJ, "negative");
    r("うない", "い", ADJ, ADJ, "negative (Kansai)");
    r("がる", "い", V5, ADJ, "-garu");
    r("すぎる", "い", V1, ADJ, "-sugiru");
    r("過ぎる", "い", V1, ADJ, "-sugiru");
    r("なさそう", "ない", 0, ADJ, "-sou");
    r("よさそう", "よい", 0, ADJ, "-sou");
    r("良さそう", "良い", 0, ADJ, "-sou");
    r("無さそう", "無い", 0, ADJ, "-sou");
    r("なさげ", "ない", 0, ADJ, "-ge");
    r("なさすぎる", "ない", V1, ADJ, "-sugiru");
    r("なさ過ぎる", "ない", V1, ADJ, "-sugiru");
    r("よい", "いい", ADJ, ADJ, "");
    // すげぇ → すごい, うめぇ → うまい, さみぃ → さむい.
    for [a, i, u, e, o] in SLANG_ROWS {
        for ext in ["ぇ", "え", "ー", "ぇー", "ぇえ"] {
            r(&format!("{e}{ext}"), &format!("{a}い"), 0, ADJ, "slang");
            r(&format!("{e}{ext}"), &format!("{o}い"), 0, ADJ, "slang");
        }
        for ext in ["ぃ", "ー", "ぃー"] {
            r(&format!("{i}{ext}"), &format!("{u}い"), 0, ADJ, "slang");
        }
    }

    // Slang back to the written form, then on as written: やんない,
    // 食べらんない, やんなさい, 食べんな, 行こっか.
    r("んない", "らない", ADJ, ADJ, "slang");
    r("らんない", "られない", ADJ, ADJ, "slang");
    r("んなさい", "りなさい", 0, ANY, "slang");
    r("んなきゃ", "らなきゃ", 0, ANY, "slang");
    r("んな", "るな", 0, ANY, "slang");
    r("っか", "う", 0, ANY, "slang");
    r("よっか", "よう", 0, ANY, "slang");

    // する nouns, historical kana.
    r("する", "", VS, VSN, "suru verb");
    r("ふ", "う", 0, V5, "historical kana");
    // っす: a slangy です after any word (ないっす, するっす).
    r("っす", "", 0, ANY, "-ssu");
    r("っした", "", 0, ANY, "-ssu");
    // An emphatic っ at the end (わかりましたっ, 行こっ).
    r("っ", "", 0, ANY, "");

    let mut by_last: HashMap<char, Vec<Rule>> = HashMap::new();
    let mut empty = Vec::new();
    for rule in list {
        match rule.from.chars().last() {
            Some(c) => by_last.entry(c).or_default().push(rule),
            None => empty.push(rule),
        }
    }
    Rules { by_last, empty }
}

/// きゃ for き, ぎゃ for ぎ, ...: the contracted -ba of a godan row.
fn small_ya(i_row: char) -> Option<String> {
    matches!(i_row, 'き' | 'ぎ' | 'し' | 'ち' | 'に' | 'び' | 'み' | 'り')
        .then(|| format!("{i_row}ゃ"))
}

/// The dictionary forms `word` may be inflected from, nearest first. The
/// word as written comes first, with class [`class::ANY`].
pub fn deinflect(word: &str) -> Vec<Candidate> {
    let rules = rules();
    let mut out = vec![Candidate {
        text: word.to_owned(),
        cls: ANY,
        trace: Vec::new(),
    }];
    let mut seen: HashSet<(String, u32)> = HashSet::new();
    seen.insert((word.to_owned(), ANY));
    let mut queue: VecDeque<(usize, usize)> = VecDeque::from([(0, 0)]);
    while let Some((idx, depth)) = queue.pop_front() {
        if depth >= MAX_DEPTH || out.len() >= MAX_CANDIDATES {
            continue;
        }
        let (text, cls) = (out[idx].text.clone(), out[idx].cls);
        let last = text.chars().last();
        let candidates = last
            .and_then(|c| rules.by_last.get(&c))
            .into_iter()
            .flatten()
            .chain(rules.empty.iter());
        for rule in candidates {
            if !(cls == ANY || cls & rule.cin != 0) || !text.ends_with(rule.from.as_str()) {
                continue;
            }
            let stem = &text[..text.len() - rule.from.len()];
            // With nothing of the word left, only a whole word may come out
            // (した, せ → する); not て → る.
            if stem.is_empty() && rule.to.chars().count() < 2 {
                continue;
            }
            let next = format!("{stem}{}", rule.to);
            if next.is_empty() || !seen.insert((next.clone(), rule.cout)) {
                continue;
            }
            let mut trace = out[idx].trace.clone();
            if !rule.label.is_empty() {
                trace.push(rule.label);
            }
            out.push(Candidate {
                text: next,
                cls: rule.cout,
                trace,
            });
            queue.push_back((out.len() - 1, depth + 1));
            if out.len() >= MAX_CANDIDATES {
                break;
            }
        }
    }
    out
}

/// Katakana as hiragana (ヽヾ too); everything else kept.
pub fn to_hiragana(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' | '\u{30FD}' | '\u{30FE}' => {
                char::from_u32(c as u32 - 0x60).unwrap_or(c)
            }
            _ => c,
        })
        .collect()
}

/// Hiragana as katakana (ゝゞ too); everything else kept.
pub fn to_katakana(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3041}'..='\u{3096}' | '\u{309D}' | '\u{309E}' => {
                char::from_u32(c as u32 + 0x60).unwrap_or(c)
            }
            _ => c,
        })
        .collect()
}

/// A kana reading cut into morae: a small ゃゅょ (and ぁぃぅぇぉゎ, their
/// katakana) joins the kana before it; っ, ん and ー are morae of their own.
pub fn morae(reading: &str) -> Vec<&str> {
    let small = |c: char| {
        matches!(
            c,
            'ゃ' | 'ゅ'
                | 'ょ'
                | 'ぁ'
                | 'ぃ'
                | 'ぅ'
                | 'ぇ'
                | 'ぉ'
                | 'ゎ'
                | 'ャ'
                | 'ュ'
                | 'ョ'
                | 'ァ'
                | 'ィ'
                | 'ゥ'
                | 'ェ'
                | 'ォ'
                | 'ヮ'
        )
    };
    let mut out: Vec<&str> = Vec::new();
    let mut start = None::<usize>;
    for (i, c) in reading.char_indices() {
        if small(c) && start.is_some() {
            continue;
        }
        if let Some(s) = start {
            out.push(&reading[s..i]);
        }
        start = Some(i);
    }
    if let Some(s) = start {
        out.push(&reading[s..]);
    }
    out
}

/// A pitch-accent pattern, by where the pitch falls in a word of `n` morae.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    /// 平板: it never falls (0).
    Heiban,
    /// 頭高: it falls after the first mora (1).
    Atamadaka,
    /// 中高: it falls inside the word (2 to n−1).
    Nakadaka,
    /// 尾高: it falls after the last mora, on a following particle (n).
    Odaka,
}

impl Accent {
    pub fn of(downstep: u8, morae: usize) -> Accent {
        match downstep as usize {
            0 => Accent::Heiban,
            1 => Accent::Atamadaka,
            d if d >= morae => Accent::Odaka,
            _ => Accent::Nakadaka,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Accent::Heiban => "heiban",
            Accent::Atamadaka => "atamadaka",
            Accent::Nakadaka => "nakadaka",
            Accent::Odaka => "odaka",
        }
    }

    pub fn kanji(self) -> &'static str {
        match self {
            Accent::Heiban => "平板",
            Accent::Atamadaka => "頭高",
            Accent::Nakadaka => "中高",
            Accent::Odaka => "尾高",
        }
    }
}

/// Whether each of `n` morae is high, for a downstep after mora `downstep`
/// (0: none). The first mora is low unless the pitch falls right after it.
pub fn pitch_heights(downstep: u8, n: usize) -> Vec<bool> {
    let d = downstep as usize;
    (0..n)
        .map(|i| match d {
            0 => i > 0,
            1 => i == 0,
            _ => i > 0 && i < d,
        })
        .collect()
}

/// Other forms of written text a lookup also tries, after the text itself
/// (spec §5.1 of the plan): katakana as hiragana and hiragana as katakana,
/// and half-width katakana and full-width ASCII made normal (NFKC). Each
/// once, never the text itself.
pub fn text_variants(text: &str) -> Vec<String> {
    use unicode_normalization::UnicodeNormalization;
    let mut out: Vec<String> = Vec::new();
    let mut push = |v: String| {
        if v != text && !out.contains(&v) {
            out.push(v);
        }
    };
    let wide = |c: char| matches!(c, '\u{FF01}'..='\u{FF5E}' | '\u{FF61}'..='\u{FF9F}');
    let base = if text.chars().any(wide) {
        let n: String = text.nfkc().collect();
        push(n.clone());
        n
    } else {
        text.to_owned()
    };
    push(to_hiragana(&base));
    push(to_katakana(&base));
    out
}

/// Text with its emphatic marks folded (すごーい, すっごい → すごい;
/// コーーヒー → コーヒー), or `None` if it has none. A lookup tries it only
/// when the text as written finds nothing: ー after hiragana and っ before a
/// kana that is never doubled are taken out, runs of ー or っ made one.
pub fn fold_emphatic(text: &str) -> Option<String> {
    let c: Vec<char> = text.chars().collect();
    let hira = |c: char| matches!(c, '\u{3041}'..='\u{3096}');
    // っ stands before k, s, t, p sounds; before these it is emphasis.
    let never_doubled = |c: char| {
        "あいうえおぁぃぅぇぉなにぬねのまみむめもやゆよゃゅょらりるれろわをんがぎぐげござじずぜぞだぢづでどばびぶべぼ\
         アイウエオァィゥェォナニヌネノマミムメモヤユヨャュョラリルレロワヲンガギグゲゴザジズゼゾダヂヅデドバビブベボ"
            .contains(c)
    };
    let mut out = String::with_capacity(text.len());
    for (i, &ch) in c.iter().enumerate() {
        let prev = out.chars().last();
        let next = c.get(i + 1).copied();
        match ch {
            'ー' if prev.is_some_and(hira) => continue,
            'ー' if prev == Some('ー') => continue,
            'っ' | 'ッ'
                if i > 0
                    && next.is_none_or(|n| {
                        n == 'っ' || n == 'ッ' || !is_kana_letter(n) || never_doubled(n)
                    }) =>
            {
                continue;
            }
            _ => out.push(ch),
        }
    }
    (out != text && !out.is_empty()).then_some(out)
}

fn is_kana_letter(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finds(word: &str, dict: &str, rules: &str) -> Option<Vec<&'static str>> {
        let flags = term_flags(rules);
        deinflect(word)
            .into_iter()
            .find(|c| c.text == dict && c.cls != ANY && c.accepts(flags))
            .map(|c| c.trace)
    }

    /// ていた is ている's past: ていく's is ていった (行く-type), so no
    /// candidate goes through ていく (呼んでいた once read past ← -te iku).
    #[test]
    fn te_iku_takes_only_iku_forms() {
        let all = |w: &str| -> Vec<Vec<&'static str>> {
            deinflect(w)
                .into_iter()
                .filter(|c| c.text == "呼ぶ")
                .map(|c| c.trace)
                .collect()
        };
        let te_ita = all("呼んでいた");
        assert!(
            te_ita.contains(&vec!["past", "-te iru", "-te"]),
            "{te_ita:?}"
        );
        assert!(!te_ita.iter().any(|t| t.contains(&"-te iku")), "{te_ita:?}");
        for w in [
            "呼んでいった",
            "呼んでった",
            "呼んでいかない",
            "呼んでいきます",
            "呼んでいく",
        ] {
            assert!(
                all(w).iter().any(|t| t.contains(&"-te iku")),
                "{w}: {:?}",
                all(w)
            );
        }
    }

    #[test]
    fn covers_the_grammar() {
        let cases: &[(&str, &str, &str)] = &[
            ("食べさせられなかった", "食べる", "v1"),
            ("書かされた", "書く", "v5k"),
            ("書いちゃった", "書く", "v5k"),
            ("読んどいて", "読む", "v5m"),
            ("食べてた", "食べる", "v1"),
            ("行った", "行く", "v5k-s"),
            ("行ってしまった", "行く", "v5k-s"),
            ("問うた", "問う", "v5u-s"),
            ("買うて", "買う", "v5u"),
            ("いらっしゃいます", "いらっしゃる", "v5aru"),
            ("ください", "くださる", "v5"),
            ("ございます", "ござる", "v5"),
            ("来られない", "来る", "vk"),
            ("こられなかった", "くる", "vk"),
            ("させられた", "する", "vs-i"),
            ("勉強させられた", "勉強", "vsn"),
            ("勉強できない", "勉強", "vsn"),
            ("信じて", "信ずる", "vz"),
            ("高くなかった", "高い", "adj-i"),
            ("よかった", "いい", "adj-i"),
            ("おいしそう", "おいしい", "adj-i"),
            ("寂しがって", "寂しい", "adj-i"),
            ("すげぇ", "すごい", "adj-i"),
            ("さみぃ", "さむい", "adj-i"),
            ("食べたくない", "食べる", "v1"),
            ("書けば", "書く", "v5k"),
            ("書きゃ", "書く", "v5k"),
            ("食べりゃ", "食べる", "v1"),
            ("書けなかった", "書く", "v5k"),
            ("見れる", "見る", "v1"),
            ("食べよう", "食べる", "v1"),
            ("行こっか", "行く", "v5k-s"),
            ("食べろ", "食べる", "v1"),
            ("書け", "書く", "v5k"),
            ("食べるな", "食べる", "v1"),
            ("食べんな", "食べる", "v1"),
            ("やんない", "やる", "v5r"),
            ("食べらんない", "食べる", "v1"),
            ("分かんねえ", "分かる", "v5r"),
            ("知らなきゃ", "知る", "v5r"),
            ("せずに", "する", "vs-i"),
            ("書かへん", "書く", "v5k"),
            ("寒うて", "寒い", "adj-i"),
            ("思ふ", "思う", "v5u"),
            ("食べんばかり", "食べる", "v1"),
            ("食べすぎた", "食べる", "v1"),
            ("書きやがった", "書く", "v5k"),
            ("書きやしない", "書く", "v5k"),
            ("待たされていた", "待つ", "v5t"),
            ("死んじゃう", "死ぬ", "v5n"),
            ("泳いでいる", "泳ぐ", "v5g"),
            ("話さなければ", "話す", "v5s"),
            ("遊ばせて", "遊ぶ", "v5b"),
            ("美しき", "美しい", "adj-i"),
            ("高さ", "高い", "adj-i"),
            ("食べつつ", "食べる", "v1"),
            ("書かず", "書く", "v5k"),
            ("書いたら", "書く", "v5k"),
            ("持ってきた", "持つ", "v5t"),
            ("持っていった", "持つ", "v5t"),
        ];
        let mut missed = Vec::new();
        for &(word, dict, rules) in cases {
            if finds(word, dict, rules).is_none() {
                missed.push(format!("{word} → {dict}"));
            }
        }
        assert!(missed.is_empty(), "missed: {missed:?}");
        assert_eq!(
            finds("食べさせられなかった", "食べる", "v1").unwrap(),
            ["past", "negative", "passive/potential", "causative"]
        );
    }

    #[test]
    fn morae_and_pitch_patterns() {
        assert_eq!(morae("きょう"), ["きょ", "う"]);
        assert_eq!(morae("がっこう"), ["が", "っ", "こ", "う"]);
        assert_eq!(morae("コーヒー"), ["コ", "ー", "ヒ", "ー"]);
        assert_eq!(morae("ファン"), ["ファ", "ン"]);
        assert_eq!(morae("ぁ"), ["ぁ"]);
        // はし: 箸 1, 橋 2, 端 0.
        assert_eq!(Accent::of(0, 2), Accent::Heiban);
        assert_eq!(Accent::of(1, 2), Accent::Atamadaka);
        assert_eq!(Accent::of(2, 2), Accent::Odaka);
        assert_eq!(Accent::of(2, 3), Accent::Nakadaka);
        assert_eq!(pitch_heights(0, 3), [false, true, true]);
        assert_eq!(pitch_heights(1, 3), [true, false, false]);
        assert_eq!(pitch_heights(2, 3), [false, true, false]);
        assert_eq!(pitch_heights(3, 3), [false, true, true]);
        assert_eq!(pitch_heights(1, 1), [true]);
    }

    #[test]
    fn text_variants_and_emphasis() {
        assert_eq!(text_variants("たべる"), ["タベル"]);
        assert_eq!(text_variants("フラれた"), ["ふられた", "フラレタ"]);
        assert_eq!(text_variants("ｶﾞｯｺｳ"), ["ガッコウ", "がっこう"]);
        assert_eq!(text_variants("ＡＢＣ"), ["ABC"]);
        assert_eq!(fold_emphatic("すごーい").as_deref(), Some("すごい"));
        assert_eq!(fold_emphatic("すっごい").as_deref(), Some("すごい"));
        assert_eq!(fold_emphatic("コーーヒー").as_deref(), Some("コーヒー"));
        assert_eq!(fold_emphatic("待って"), None);
        assert_eq!(fold_emphatic("コーヒー"), None);
        assert_eq!(fold_emphatic("やったっ").as_deref(), Some("やった"));
    }

    #[test]
    fn wrong_classes_do_not_match() {
        // 書いた may be 書く, never a 五段 書う.
        assert!(finds("書いた", "書く", "v5k").is_some());
        assert!(finds("書いた", "書う", "v5u").is_none());
        // 見た is not a 五段 見る (there is none, but the class must hold).
        assert!(finds("食べた", "食べる", "v5r").is_none());
        // 行った as 行う needs v5u.
        assert!(finds("行った", "行う", "v5u").is_some());
        assert!(finds("行った", "行う", "v1").is_none());
    }

    /// Sudachi's analysis of the test books as an oracle (plan §5.2):
    /// `HANSTAT_JA_ORACLE` names the TSV `ja_deinflect_oracle` writes.
    #[test]
    #[ignore]
    fn oracle_from_the_test_books() {
        let path = std::env::var("HANSTAT_JA_ORACLE").expect("HANSTAT_JA_ORACLE");
        let text = std::fs::read_to_string(path).unwrap();
        let (mut rows, mut hit, mut tokens, mut tok_hit) = (0u64, 0u64, 0u64, 0u64);
        let mut misses: Vec<(u64, String)> = Vec::new();
        let mut max_cands = 0;
        let start = std::time::Instant::now();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let [surface, dict, ctype, form, n, ..] = f[..] else {
                continue;
            };
            // A bare 音便 or adjective stem (読ん, 荒) is not looked up alone.
            if form.contains("音便") || form.starts_with("語幹") {
                continue;
            }
            let n: u64 = n.parse().unwrap_or(1);
            // Yomitan-format dictionaries tag every godan verb v5.
            let flags = if ctype.starts_with("五段") {
                V5
            } else if ctype.starts_with("上一段") || ctype.starts_with("下一段") {
                V1
            } else if ctype.starts_with("カ行変格") {
                VK
            } else if ctype.starts_with("サ行変格") && dict.ends_with("ずる") {
                VZ
            } else if ctype.starts_with("サ行変格") {
                VS
            } else if ctype.starts_with("形容詞") {
                ADJ
            } else {
                continue;
            };
            rows += 1;
            tokens += n;
            let cands = deinflect(surface);
            max_cands = max_cands.max(cands.len());
            // A slang rule may put the word back into a written form, which
            // then matches any term (ないっす → ない).
            if cands
                .iter()
                .skip(1)
                .any(|c| c.text == dict && (c.cls & flags != 0 || c.cls == ANY))
            {
                hit += 1;
                tok_hit += n;
            } else {
                misses.push((n, format!("{surface} → {dict} ({ctype})")));
            }
        }
        misses.sort_by_key(|m| std::cmp::Reverse(m.0));
        for (n, m) in misses.iter().take(60) {
            eprintln!("{n}\t{m}");
        }
        eprintln!(
            "{hit}/{rows} forms ({:.2}%), {tok_hit}/{tokens} occurrences ({:.3}%), most candidates {max_cands}, {:.1} µs a word",
            100.0 * hit as f64 / rows as f64,
            100.0 * tok_hit as f64 / tokens as f64,
            start.elapsed().as_secs_f64() * 1e6 / rows as f64
        );
    }
}
