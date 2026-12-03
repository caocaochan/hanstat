//! Korean deinflection: the dictionary forms a written word may come from
//! (먹었어요 → 먹다, 난 → 나), for the popup's lookup of Korean text.
//!
//! Written from public grammar sources only: see
//! `docs/korean-deinflection-spec.md`, which this module implements. The
//! interface to the dictionaries is the rule identifiers on their terms
//! (`v`, `adj`, `ida`, `n`, `pn`): a deinflected candidate matches a term only
//! if they share one ([`term_flags`]).
//!
//! A word is taken apart into jamo ([`super::hangul`]) and rules replace a
//! jamo ending, moving the word between surface classes (an 아/어 form, a
//! 으 form, a stem, ...) until a dictionary form comes out. The search is
//! breadth first, so candidates needing fewer rules come first.

use super::hangul;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Surface classes and dictionary forms, as bit flags.
pub mod class {
    /// Verb (`v`).
    pub const V: u32 = 1;
    /// Adjective (`adj`).
    pub const A: u32 = 1 << 1;
    /// 이다 (`ida`).
    pub const I: u32 = 1 << 2;
    /// Noun (`n`).
    pub const N: u32 = 1 << 3;
    /// Pronoun, numeral, bound noun or particle (`pn`).
    pub const PN: u32 = 1 << 4;
    /// A 아/어 form: stem + 아/어, contracted or not (먹어, 가, 봐).
    pub const AF: u32 = 1 << 5;
    /// A 으 form: stem + 으, or a vowel or ㄹ stem (먹으, 가, 살).
    pub const UF: u32 = 1 << 6;
    /// A stem as it is before a vowel ending (들 for 듣, 지 for 짓).
    pub const PV: u32 = 1 << 7;
    /// A stem that may have lost ㄹ or ㅎ (사 for 살, 파라 for 파랗).
    pub const SL: u32 = 1 << 8;
    /// A predicate stem, without 다 (먹, 먹었, 가시).
    pub const ST: u32 = 1 << 9;
    /// The text as written.
    pub const ANY: u32 = 1 << 10;
    /// A 으 form before an ending that keeps a stem's ㄹ (살면, 살려고,
    /// 삶): as [`UF`], but no ㄹ is put back.
    pub const UK: u32 = 1 << 11;
    /// The dictionary forms a lookup can match.
    pub const DICT: u32 = V | A | I | N | PN;
}
use class::*;

/// A noun loses a contracted 는/를 (얘긴 → 얘기) only if this many
/// syllables remain: shorter nouns collide with too many other words
/// (measured on the dictionaries, see the tests).
pub const MIN_NOUN_SYLLABLES: usize = 2;
/// Rules applied to one word at most.
const MAX_DEPTH: usize = 10;
/// Candidates kept for one word at most.
const MAX_CANDIDATES: usize = 256;

/// What the text before a rule's ending must be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Guard {
    None,
    /// Ends in a vowel (an open syllable).
    Vowel,
    /// Ends in a consonant (a closed syllable).
    Consonant,
    /// Ends in a vowel or ㄹ.
    VowelOrL,
    /// Ends in ㅏ, ㅓ or ㅑ.
    AEo,
}

struct Rule {
    from: Vec<char>,
    to: Vec<char>,
    cin: u32,
    cout: u32,
    guard: Guard,
    /// Syllables the result must keep, at least.
    min_syllables: usize,
    label: &'static str,
}

struct Rules {
    /// By the last jamo of `from`.
    by_last: HashMap<char, Vec<Rule>>,
    /// Rules with an empty `from` (they apply to any text of their class).
    empty: Vec<Rule>,
}

/// A form `word` may be inflected from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    /// [`class::ANY`] for the word as written, else dictionary flags.
    pub cls: u32,
    /// The endings taken off and the irregular or nonstandard changes undone,
    /// outermost first (먹었어요: -아/어요, -았/었-; 추워: -아/어, ㅂ irregular).
    /// Regular contractions and drops (봐, 써, 사는) are not listed.
    pub trace: Vec<&'static str>,
}

impl Candidate {
    /// Whether a term with `flags` ([`term_flags`]) is a dictionary form of
    /// this candidate.
    pub fn accepts(&self, flags: u32) -> bool {
        self.cls == ANY || self.cls & flags & DICT != 0
    }
}

/// A term's rule identifiers (`"v adj"`) as flags.
pub fn term_flags(rules: &str) -> u32 {
    rules
        .split_whitespace()
        .map(|r| match r {
            "v" => V,
            "adj" => A,
            "ida" => I,
            "n" => N,
            "pn" => PN,
            _ => 0,
        })
        .fold(0, |a, b| a | b)
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(build)
}

/// Endings that leave the stem as it is (spec: "Direct").
#[rustfmt::skip]
const DIRECT: &[&str] = &[
    // -고, -지, -게, -기 and their contractions with 는/를.
    "고", "고서", "고요", "고는", "곤", "고도", "고말고", "고야", "고자", "고저",
    "지", "지요", "죠", "지만", "지마는", "지만서도", "진", "질",
    "게", "게끔", "게나", "게시리",
    "기", "기에", "기로", "긴", "길", "길래", "기로서니", "기로서", "기로니", "기로선들",
    "도록", "듯", "듯이", "되",
    // Old humble -옵- before -니다 (가옵니다; -사옵- is a prefinal).
    "옵니다", "옵니까",
    // -거-, -든-.
    "거나", "거든", "거든요", "건", "건대", "건만", "건마는", "거니", "거니와", "거늘",
    "거들랑", "걸랑", "것다", "관데", "거던", "거드면", "거라", "너라",
    "든", "든지", "든가", "든걸", "든고", "든데",
    // -다 and the quoting endings built on it (adjectives, 이다, after
    // -았/었- and -겠-).
    "다", "다가", "다가는", "다간", "다면", "다고", "다는", "단", "다니", "다니까", "다며",
    "다면서", "단다", "답니다", "답니까", "다네", "다나", "다느니", "다더라", "다지", "다만",
    "다마는", "담", "답시고", "다오", "다손", "다시피", "다마다", "도다",
    "대", "대요",
    // -더- (what one saw), and its -드- spelling.
    "더라", "더니", "더라도", "더라고", "더래", "더래요", "더라면", "더군", "더군요",
    "더구나", "더구먼", "더구만", "더구려", "더냐", "더니만", "더니마는", "더니라",
    "더이다", "더이까", "더니이다", "던", "던데", "던데요", "던가", "던걸", "던지", "던고",
    "던바", "던들", "데", "데요",
    "드라", "드라도", "드니", "드군", "드냐", "드라면",
    // Exclamations.
    "군", "군요", "구나", "구먼", "구만", "구려",
    // -자.
    "자", "자고", "자마자", "자면", "자니까", "자며", "자면서", "자느니", "자꾸나", "자구",
    // 이다 and 아니다 only.
    "야", "라서", "라도", "라야", "라야만", "로구나", "로군", "로다", "로되", "로세", "로라",
    "로고", "로구먼", "올시다", "올습니다", "언정", "언마는", "언만", "러니", "러니라",
    "러라", "러이다", "런가", "런들", "로서니",
];

/// Endings after a consonant stem only (먹습니다, 먹소).
#[rustfmt::skip]
const AFTER_CONSONANT: &[&str] = &[
    "습니다", "습니까", "습디다", "습디까", "습죠", "습지요", "습네",
    "소", "소이다", "소다", "쇠다", "소이까",
];

/// Endings whose ㄴ, ㅂ or ㅅ drops a stem's ㄹ (사네, 산다, 사는, 삽니다).
#[rustfmt::skip]
const DROP_L: &[&str] = &[
    "네", "네요", "니", "나", "나요", "냐", "남", "나이다", "나이까",
    // -는-, -느-.
    "는", "는데", "는데요", "는지", "는가", "는군", "는군요", "는구나", "는구먼", "는구만",
    "는구려", "는걸", "는감", "는고", "는바", "는지라", "는지고", "는뎁쇼", "는도다",
    "느냐", "느냐고", "느라", "느라고", "느니", "느니라", "느니만큼", "느니만치",
    // -ㄴ/는다 and the quoting endings built on it (verbs).
    "는다", "는대", "는대요", "ㄴ다", "ㄴ대", "ㄴ대요",
    "ㄴ다고", "는다고", "ㄴ다면", "는다면", "ㄴ다니", "는다니", "ㄴ다는", "는다는",
    "ㄴ단", "는단", "ㄴ다니까", "는다니까", "ㄴ다며", "는다며", "ㄴ다면서", "는다면서",
    "ㄴ단다", "는단다", "ㄴ답니다", "는답니다", "ㄴ답니까", "는답니까", "ㄴ다네", "는다네",
    "ㄴ다나", "는다나", "ㄴ다느니", "는다느니", "ㄴ다더라", "는다더라", "ㄴ다지", "는다지",
    "ㄴ다만", "는다만", "ㄴ담", "는담", "ㄴ답시고", "는답시고", "ㄴ댄다", "는댄다",
    // Literary.
    "노라", "노라면", "노라고", "노라니", "노라니까", "노니", "누나", "누먼", "누만",
    // -(스)ㅂ- after a vowel or ㄹ stem.
    "ㅂ니다", "ㅂ니까", "ㅂ디다", "ㅂ디까", "ㅂ죠", "ㅂ지요", "ㅂ네",
];

/// Endings of the 으 class: 으 after a consonant stem (먹으면, 가면, 살면).
#[rustfmt::skip]
const WITH_EU: &[&str] = &[
    "면", "면서", "며", "므로",
    "니까", "니깐", "니까는", "니", "니라", "니만큼", "니만치", "나", "나마", "냐", "냐고",
    "락", "러", "랴",
    "려", "려고", "려면", "려나", "려니", "려니와", "렴", "려무나", "려마", "련", "려거든",
    "려든", "련만", "련마는", "렵니다", "렵니까", "렷다",
    "리라", "리까", "리니", "리니라", "리로다", "리만큼", "리만치", "리오",
    // Commands, plain and quoted.
    "라", "라고", "라면", "라니", "라니까", "라며", "라면서", "란", "란다", "랍니다", "라네",
    "라나", "라느니", "라지", "람", "래", "래요",
    "세", "세나", "세요", "소서", "시오", "십시오", "십사", "십시다", "시압",
    "ㅂ시다", "ㅂ시오", "ㅂ쇼",
    // 하오체.
    "오", "오이다", "외다", "오이까",
    // -(으)ㄴ.
    "ㄴ데", "ㄴ데요", "ㄴ지", "ㄴ가", "ㄴ가요", "ㄴ걸", "ㄴ감", "ㄴ고", "ㄴ바", "ㄴ지라",
    "ㄴ지고", "ㄴ뎁쇼", "ㄴ들", "ㄴ즉", "ㄴ즉슨",
    // -(으)ㄹ.
    "ㄹ까", "ㄹ까요", "ㄹ게", "ㄹ게요", "ㄹ께", "ㄹ께요", "ㄹ래", "ㄹ래요", "ㄹ려고",
    "ㄹ수록", "ㄹ싸록", "ㄹ지", "ㄹ지라도", "ㄹ지도", "ㄹ는지", "ㄹ런지", "ㄹ걸",
    "ㄹ라", "ㄹ라고", "ㄹ라치면", "ㄹ망정", "ㄹ지언정", "ㄹ뿐더러", "ㄹ밖에", "ㄹ세라",
    "ㄹ진대", "ㄹ진저", "ㄹ지니", "ㄹ지니라", "ㄹ지나", "ㄹ지며", "ㄹ지라", "ㄹ지로다",
    "ㄹ세", "ㄹ새", "ㄹ소냐", "ㄹ쏘냐", "ㄹ손가", "ㄹ쏜가", "ㄹ꼬", "ㄹ거나", "ㄹ깝쇼",
    "ㄹ시", "ㄹ러니", "ㄹ러라", "ㄹ런가", "ㄹ레", "ㄹ레라", "ㄹ지어다", "ㄹ작시면", "ㄹ사",
    "ㄹ데라니", "ㄹ시고", "ㄹ이만큼",
    // -(으)ㅁ.
    "ㅁ세", "ㅁ도", "ㅁ에랴",
];

/// Endings of the 아/어 class (먹어서, 가요).
#[rustfmt::skip]
const AFTER_AF: &[&str] = &[
    "서", "서요", "선", "요", "도", "도요", "야", "야만", "야지", "야지요", "야죠", "라",
    "다", "다가",
];

fn build() -> Rules {
    let mut list: Vec<Rule> = Vec::new();
    let mut add = |from: &str, to: &str, cin: u32, cout: u32, guard: Guard, label: &'static str| {
        list.push(Rule {
            from: hangul::decompose(from),
            to: hangul::decompose(to),
            cin,
            cout,
            guard,
            min_syllables: 1,
            label,
        });
    };
    // An ending that starts with a bare final (ㄴ다, ㅂ니다, ㄹ까) sits on an
    // open syllable; ㅁ also on a ㄹ stem's (삶).
    let jamo_guard = |e: &str| match e.chars().next() {
        Some('ㅁ') => Guard::VowelOrL,
        Some(c) if hangul::is_consonant(c) => Guard::Vowel,
        _ => Guard::None,
    };
    // Endings that leave the stem as it is.
    for e in DIRECT {
        add(e, "", ANY, ST, Guard::None, label(e));
    }
    // Endings after consonant stems only (먹소, 먹습디까).
    for e in AFTER_CONSONANT {
        add(e, "", ANY, ST, Guard::Consonant, label(e));
    }
    // Endings whose ㄴ, ㅂ, ㅅ or ㅗ drops a stem's ㄹ (살다 → 사네, 산다, 사는).
    for e in DROP_L {
        add(e, "", ANY, SL, jamo_guard(e), label(e));
    }
    // Endings of the 으 class (먹으면, 가면, 살면).
    for e in WITH_EU {
        let cls = if keeps_l(e) { UK } else { UF };
        add(e, "", ANY, cls, jamo_guard(e), label_uf(e));
    }
    // The adnominal and nominal finals on their own (간, 갈, 감, 삶).
    add("ㄴ", "", ANY, UF, Guard::Vowel, "-(으)ㄴ");
    add("ㄹ", "", ANY, UF, Guard::Vowel, "-(으)ㄹ");
    add("ㅁ", "", ANY, UK, Guard::VowelOrL, "-(으)ㅁ");
    // Endings of the 아/어 class (먹어서, 가요); the bare form is one too.
    for e in AFTER_AF {
        add(e, "", ANY, AF, Guard::None, label_af(e));
    }
    add("", "", ANY, AF, Guard::None, "-아/어");
    // 이다 and 아니다 before 에요 (이에요, 아니에요); 예요 after a vowel.
    add("에요", "", ANY, ST, Guard::None, "-에요");
    add("예요", "이", ANY, ST, Guard::None, "-에요");

    // An 아/어 form back to its stem.
    add("ㅇㅓ", "", AF, PV, Guard::None, "");
    add("ㅇㅏ", "", AF, PV, Guard::None, "");
    add("ㅎㅏㅇㅕ", "ㅎㅏ", AF, ST, Guard::None, "");
    add("ㅜㅓ", "ㅜ", AF, ST, Guard::None, "");
    add("ㅗㅏ", "ㅗ", AF, ST, Guard::None, "");
    add("ㅕ", "ㅣ", AF, ST, Guard::None, "");
    add("ㅗㅐ", "ㅗㅣ", AF, ST, Guard::None, "");
    add("ㅐ", "ㅐ", AF, ST, Guard::None, "");
    add("ㅔ", "ㅔ", AF, ST, Guard::None, "");
    add("ㅕ", "ㅕ", AF, ST, Guard::None, "");
    add("ㅓ", "ㅓ", AF, ST, Guard::None, "");
    add("ㅏ", "ㅏ", AF, ST, Guard::None, "");
    add("ㅎㅐ", "ㅎㅏ", AF, ST, Guard::None, "");
    add("ㄴㅗㅏ", "ㄴㅗㅎ", AF, ST, Guard::None, "");
    add("ㄹㅐ", "ㄹㅓ", AF, ST, Guard::None, "러 + 어 → 래");
    add(
        "ㅗㅣ",
        "ㅗㅣ",
        AF,
        ST,
        Guard::None,
        "되어 → 되 (nonstandard)",
    );
    add("ㅓ", "ㅡ", AF, ST, Guard::None, "");
    add("ㅏ", "ㅡ", AF, ST, Guard::None, "");
    add("ㅇㅜㅓ", "ㅂ", AF, ST, Guard::None, "ㅂ irregular");
    add("ㅇㅗㅏ", "ㅂ", AF, ST, Guard::None, "ㅂ irregular");
    add("ㄹㄹㅏ", "ㄹㅡ", AF, ST, Guard::None, "르 irregular");
    add("ㄹㄹㅓ", "ㄹㅡ", AF, ST, Guard::None, "르 irregular");
    add("ㄹㅡㄹㅓ", "ㄹㅡ", AF, ST, Guard::None, "러 irregular");
    add("ㅍㅓ", "ㅍㅜ", AF, ST, Guard::None, "우 irregular");
    add("ㅐ", "ㅏㅎ", AF, ST, Guard::None, "ㅎ irregular");
    add("ㅐ", "ㅓㅎ", AF, ST, Guard::None, "ㅎ irregular");
    add("ㅒ", "ㅑㅎ", AF, ST, Guard::None, "ㅎ irregular");
    add("ㅔ", "ㅓㅎ", AF, ST, Guard::None, "ㅎ irregular");
    add("ㅖ", "ㅕㅎ", AF, ST, Guard::None, "ㅎ irregular");

    // A 으 form back to its stem: 으 after a consonant, a vowel or ㄹ stem
    // as it is.
    add("ㅇㅡ", "", UF | UK, PV, Guard::Consonant, "-으-");
    add("ㅇㅜ", "ㅂ", UF | UK, ST, Guard::Vowel, "ㅂ irregular");
    add("", "", UF, SL, Guard::VowelOrL, "");
    // Before 면, 려, 라, ㅁ ... a ㄹ stays (살면), only ㅎ drops (파라면).
    add("", "", UK, ST, Guard::VowelOrL, "");
    add("", "ㅎ", UK, ST, Guard::AEo, "ㅎ irregular");

    // A stem before a vowel ending: as it is, or an irregular one.
    add("", "", PV, ST, Guard::None, "");
    add("ㄹ", "ㄷ", PV, ST, Guard::Vowel, "ㄷ irregular");
    add("", "ㅅ", PV, ST, Guard::Vowel, "ㅅ irregular");

    // A stem that may have lost ㄹ or ㅎ.
    add("", "", SL, ST, Guard::None, "");
    add("", "ㄹ", SL, ST, Guard::Vowel, "");
    add("", "ㅎ", SL, ST, Guard::AEo, "ㅎ irregular");

    // Prefinal endings.
    add("ㅆ", "", ST, AF, Guard::Vowel, "-았/었-");
    add("겠", "", ST, ST, Guard::None, "-겠-");
    add("시", "", ST, UF, Guard::None, "-(으)시-");
    add("잖", "", ST, ST, Guard::None, "-잖-");
    add("야", "", ST, AF, Guard::None, "-아/어야");
    add("지", "", ST, AF, Guard::None, "-아/어지-");
    add("옵", "", ST, ST, Guard::Vowel, "-옵-");
    for e in ["사옵", "사오", "자옵", "자오"] {
        add(e, "", ST, ST, Guard::Consonant, label_prefinal(e));
    }

    // A stem's dictionary form.
    add("", "다", ST, V | A | I, Guard::None, "");

    // Nouns and pronouns with 는/를 contracted into them (제33항).
    list.push(Rule {
        from: vec!['ㄴ'],
        to: Vec::new(),
        cin: ANY,
        cout: PN,
        guard: Guard::Vowel,
        min_syllables: 1,
        label: "-는 (contracted)",
    });
    list.push(Rule {
        from: vec!['ㄹ'],
        to: Vec::new(),
        cin: ANY,
        cout: PN,
        guard: Guard::Vowel,
        min_syllables: 1,
        label: "-를 (contracted)",
    });
    list.push(Rule {
        from: vec!['ㄴ'],
        to: Vec::new(),
        cin: ANY,
        cout: N,
        guard: Guard::Vowel,
        min_syllables: MIN_NOUN_SYLLABLES,
        label: "-는 (contracted)",
    });
    list.push(Rule {
        from: vec!['ㄹ'],
        to: Vec::new(),
        cin: ANY,
        cout: N,
        guard: Guard::Vowel,
        min_syllables: MIN_NOUN_SYLLABLES,
        label: "-를 (contracted)",
    });
    list.push(Rule {
        from: hangul::decompose("게"),
        to: hangul::decompose("거"),
        cin: ANY,
        cout: PN,
        guard: Guard::None,
        min_syllables: 1,
        label: "-이 (contracted)",
    });

    let mut by_last: HashMap<char, Vec<Rule>> = HashMap::new();
    let mut empty = Vec::new();
    for r in list {
        match r.from.last() {
            Some(&c) => by_last.entry(c).or_default().push(r),
            None => empty.push(r),
        }
    }
    Rules { by_last, empty }
}

/// Whether a 으-class ending keeps a stem's ㄹ: one that starts with a
/// syllable in ㄹ or ㅁ (살면, 살려고, 살래) or with a bare ㅁ (삶). ㄹ drops
/// before ㄴ, ㅂ, ㅅ and 오 (사니, 삽시다, 사세요, 사오), and merges with a
/// bare ㄹ (살까).
fn keeps_l(e: &str) -> bool {
    match e.chars().next() {
        Some('ㅁ') => true,
        Some(c) if hangul::is_syllable(c) => {
            matches!(hangul::decompose(&c.to_string())[0], 'ㄹ' | 'ㅁ')
        }
        _ => false,
    }
}

// Labels are made once, when the rules are built (a few hundred strings).
fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// An ending's label as a grammar book writes it: "-고".
fn label(e: &str) -> &'static str {
    leak(format!("-{e}"))
}

/// A 으-class ending's label: "-(으)면".
fn label_uf(e: &str) -> &'static str {
    leak(format!("-(으){e}"))
}

/// An 아/어-class ending's label: "-아/어서".
fn label_af(e: &str) -> &'static str {
    leak(format!("-아/어{e}"))
}

/// A prefinal ending's label: "-사옵-".
fn label_prefinal(e: &str) -> &'static str {
    leak(format!("-{e}-"))
}

fn guard_ok(g: Guard, rest: &[char]) -> bool {
    let last = rest.last().copied();
    match g {
        Guard::None => true,
        Guard::Vowel => last.is_some_and(hangul::is_vowel),
        Guard::Consonant => last.is_some_and(hangul::is_consonant),
        Guard::VowelOrL => last.is_some_and(|c| hangul::is_vowel(c) || c == 'ㄹ'),
        Guard::AEo => matches!(last, Some('ㅏ' | 'ㅓ' | 'ㅑ')),
    }
}

/// Syllables in a jamo string: vowels that follow a consonant.
fn syllables(j: &[char]) -> usize {
    j.windows(2)
        .filter(|w| hangul::is_consonant(w[0]) && hangul::is_vowel(w[1]))
        .count()
}

/// The forms `word` may be inflected from: the word itself first (class
/// [`class::ANY`]), then the dictionary forms the rules lead to, fewest
/// rules first. Only candidates a dictionary can match are returned.
pub fn deinflect(word: &str) -> Vec<Candidate> {
    deinflect_jamo(&hangul::decompose(word), word)
}

/// [`deinflect`] of a word already taken apart (`word` its text).
pub fn deinflect_jamo(jamo: &[char], word: &str) -> Vec<Candidate> {
    let rules = rules();
    // (jamo, class, trace, depth)
    let mut queue: Vec<(Vec<char>, u32, Vec<&'static str>)> =
        vec![(jamo.to_vec(), ANY, Vec::new())];
    let mut seen: std::collections::HashSet<(Vec<char>, u32)> = std::collections::HashSet::new();
    seen.insert((jamo.to_vec(), ANY));
    let mut out = vec![Candidate {
        text: word.to_owned(),
        cls: ANY,
        trace: Vec::new(),
    }];
    let mut head = 0;
    while head < queue.len() && queue.len() < MAX_CANDIDATES {
        let (j, cls, trace) = queue[head].clone();
        head += 1;
        if trace.len() >= MAX_DEPTH {
            continue;
        }
        let tail = j.last().copied();
        let ending = tail
            .and_then(|c| rules.by_last.get(&c))
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        for r in ending.iter().chain(rules.empty.iter()) {
            if r.cin & cls == 0 || !j.ends_with(&r.from) {
                continue;
            }
            let rest = &j[..j.len() - r.from.len()];
            if !guard_ok(r.guard, rest) {
                continue;
            }
            let mut next = Vec::with_capacity(rest.len() + r.to.len());
            next.extend_from_slice(rest);
            next.extend_from_slice(&r.to);
            if next.is_empty() || syllables(&next) < r.min_syllables.max(1) {
                continue;
            }
            if !seen.insert((next.clone(), r.cout)) {
                continue;
            }
            let mut t = trace.clone();
            if !r.label.is_empty() {
                t.push(r.label);
            }
            if r.cout & DICT != 0 {
                let text = hangul::compose(&next);
                // A dictionary form is whole syllables, and the word itself
                // (먹다 → -다 → 먹다) is already the first candidate.
                if text != word && text.chars().all(hangul::is_syllable) {
                    // The same form by the same rules (a noun and a pronoun
                    // reading) is one candidate.
                    match out.iter_mut().find(|c| c.text == text && c.trace == t) {
                        Some(c) => c.cls |= r.cout,
                        None => out.push(Candidate {
                            text,
                            cls: r.cout,
                            trace: t.clone(),
                        }),
                    }
                }
            }
            // Dictionary forms that can still be deinflected (none now) stop here.
            if r.cout & !DICT != 0 {
                queue.push((next, r.cout, t));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dictionary forms found for `w` with class flags `f`.
    fn finds(w: &str, dict: &str, f: u32) -> bool {
        deinflect(w).iter().any(|c| c.text == dict && c.accepts(f))
    }

    #[test]
    fn verbs_and_adjectives() {
        let cases = [
            ("먹었어요", "먹다"),
            ("먹었다", "먹다"),
            ("먹고", "먹다"),
            ("먹으면", "먹다"),
            ("먹는", "먹다"),
            ("먹겠습니다", "먹다"),
            ("갔다", "가다"),
            ("가요", "가다"),
            ("가세요", "가다"),
            ("가셨어요", "가다"),
            ("갈까요", "가다"),
            ("간다", "가다"),
            ("봐요", "보다"),
            ("와서", "오다"),
            ("줘", "주다"),
            ("마셔요", "마시다"),
            ("돼요", "되다"),
            ("했어요", "하다"),
            ("공부했다", "공부하다"),
            ("하여", "하다"),
            ("써요", "쓰다"),
            ("바빠서", "바쁘다"),
            ("보내요", "보내다"),
            ("들어요", "듣다"),
            ("들으면", "듣다"),
            ("걸어서", "걷다"),
            ("추워요", "춥다"),
            ("추우면", "춥다"),
            ("도와요", "돕다"),
            ("지어요", "짓다"),
            ("나아서", "낫다"),
            ("몰라요", "모르다"),
            ("불러", "부르다"),
            ("이르러", "이르다"),
            ("퍼요", "푸다"),
            ("파래요", "파랗다"),
            ("파란", "파랗다"),
            ("그래요", "그렇다"),
            ("하얘", "하얗다"),
            ("사네", "살다"),
            ("삽니다", "살다"),
            ("산다", "살다"),
            ("사는", "살다"),
            ("살면", "살다"),
            ("삶", "살다"),
            ("먹잖아요", "먹다"),
            ("읽으셨다", "읽다"),
            ("먹었었다", "먹다"),
            ("좋네요", "좋다"),
            ("좋았던", "좋다"),
            ("예뻐요", "예쁘다"),
            ("배워요", "배우다"),
            ("쉬어요", "쉬다"),
            ("기다려요", "기다리다"),
            ("이에요", "이다"),
        ];
        for (w, d) in cases {
            assert!(finds(w, d, V | A | I), "{w} → {d}: {:?}", deinflect(w));
        }
    }

    /// Forms the spec's first version lacked (quoting, retrospective,
    /// literary and old endings; irregulars; contractions).
    #[test]
    fn more_endings() {
        let cases = [
            // Quoting with ㄴ/는 on verbs.
            ("간다고", "가다"),
            ("먹는다고", "먹다"),
            ("간다면", "가다"),
            ("먹는다니", "먹다"),
            ("산다는", "살다"),
            ("간다면서", "가다"),
            ("예쁘다며", "예쁘다"),
            ("먹는답니다", "먹다"),
            ("예쁘답니다", "예쁘다"),
            ("먹는다지", "먹다"),
            ("그런담", "그렇다"),
            ("잘한답시고", "잘하다"),
            // Quoted commands and 이다.
            ("먹으라고", "먹다"),
            ("가라고", "가다"),
            ("이라고", "이다"),
            ("아니라고", "아니다"),
            ("먹으라니", "먹다"),
            ("아니란", "아니다"),
            ("먹으라", "먹다"),
            ("보라", "보다"),
            ("먹으래", "먹다"),
            ("이래", "이다"),
            ("이라서", "이다"),
            ("아니라서", "아니다"),
            ("이야", "이다"),
            ("아니야", "아니다"),
            ("이로구나", "이다"),
            ("아니올시다", "아니다"),
            ("아니에요", "아니다"),
            // -더-.
            ("맛있더라고", "맛있다"),
            ("먹더래", "먹다"),
            ("알았더라면", "알다"),
            ("먹더군", "먹다"),
            ("예쁘더구나", "예쁘다"),
            ("크더냐", "크다"),
            ("예쁘던걸", "예쁘다"),
            ("했던지", "하다"),
            ("알았던들", "알다"),
            ("맛있데요", "맛있다"),
            ("갔드라면", "가다"),
            // Exclamations.
            ("예쁘구나", "예쁘다"),
            ("먹는구나", "먹다"),
            ("좋구먼", "좋다"),
            ("먹는구먼", "먹다"),
            // -(으)ㄴ/는.
            ("예쁜걸", "예쁘다"),
            ("작은걸", "작다"),
            ("먹는걸", "먹다"),
            ("갔는걸", "가다"),
            ("하는바", "하다"),
            ("먹는지라", "먹다"),
            ("그런뎁쇼", "그렇다"),
            ("간들", "가다"),
            ("먹은들", "먹다"),
            // -(으)ㄹ.
            ("갈걸", "가다"),
            ("먹을걸", "먹다"),
            ("먹었을걸", "먹다"),
            ("갈께", "가다"),
            ("갈려고", "가다"),
            ("올는지", "오다"),
            ("될런지", "되다"),
            ("넘어질라", "넘어지다"),
            ("굶을망정", "굶다"),
            ("클뿐더러", "크다"),
            ("어찌할꼬", "어찌하다"),
            ("질소냐", "지다"),
            ("따를지어다", "따르다"),
            ("좋을시고", "좋다"),
            // The 으 class.
            ("좋으나", "좋다"),
            ("가나", "가다"),
            ("부족하나마", "부족하다"),
            ("먹으니깐", "먹다"),
            ("먹으니", "먹다"),
            ("추우니", "춥다"),
            ("그러하니라", "그러하다"),
            ("먹느니라", "먹다"),
            ("바쁘니만큼", "바쁘다"),
            ("좋으냐고", "좋다"),
            ("먹느냐고", "먹다"),
            ("이냐고", "이다"),
            ("좋으냐", "좋다"),
            ("좋냐", "좋다"),
            ("머냐", "멀다"),
            ("먹느라고", "먹다"),
            ("굶느니", "굶다"),
            ("보노라면", "보다"),
            ("오누나", "오다"),
            ("가남", "가다"),
            ("먹되", "먹다"),
            ("오락", "오다"),
            ("먹으랴", "먹다"),
            ("오려나", "오다"),
            ("먹으려니", "먹다"),
            ("가렴", "가다"),
            ("먹으렴", "먹다"),
            ("좋으련만", "좋다"),
            ("가렵니다", "가다"),
            ("알렷다", "알다"),
            ("가리라", "가다"),
            ("알리오", "알다"),
            ("감세", "가다"),
            ("옵쇼", "오다"),
            ("먹읍시다", "먹다"),
            ("삽시다", "살다"),
            ("들읍시다", "듣다"),
            ("도웁시다", "돕다"),
            ("먹으세", "먹다"),
            ("가세나", "가다"),
            ("주소서", "주다"),
            ("주십사", "주다"),
            ("먹소", "먹다"),
            ("가오", "가다"),
            ("사오", "살다"),
            ("좋소이다", "좋다"),
            // -(스)ㅂ-.
            ("갑디다", "가다"),
            ("예쁩디다", "예쁘다"),
            ("갑디까", "가다"),
            ("먹습디까", "먹다"),
            ("갑죠", "가다"),
            ("먹습죠", "먹다"),
            ("갑네", "가다"),
            // ㄹ drops before 는/느.
            ("노는데", "놀다"),
            ("아느냐", "알다"),
            ("아는군", "알다"),
            ("아는지", "알다"),
            // -고, -게, -기, -지, -거-, -든, -다, -자.
            ("먹곤", "먹다"),
            ("먹고는", "먹다"),
            ("보고도", "보다"),
            ("좋고말고", "좋다"),
            ("먹고야", "먹다"),
            ("가고자", "가다"),
            ("알게끔", "알다"),
            ("가게나", "가다"),
            ("먹었길래", "먹다"),
            ("예쁘길래", "예쁘다"),
            ("바쁘기로서니", "바쁘다"),
            ("먹긴", "먹다"),
            ("먹길", "먹다"),
            ("먹진", "먹다"),
            ("먹질", "먹다"),
            ("먹지마는", "먹다"),
            ("먹건", "먹다"),
            ("생각하건대", "생각하다"),
            ("애썼건만", "애쓰다"),
            ("들었거니와", "듣다"),
            ("가거라", "가다"),
            ("오너라", "오다"),
            ("먹든", "먹다"),
            ("먹듯이", "먹다"),
            ("쓰듯", "쓰다"),
            ("아시다시피", "알다"),
            ("보다시피", "보다"),
            ("좋다마다", "좋다"),
            ("그러다간", "그러다"),
            ("하다가는", "하다"),
            ("예쁘단", "예쁘다"),
            ("크도다", "크다"),
            ("가자고", "가다"),
            ("먹자마자", "먹다"),
            ("가자니까", "가다"),
            ("가자꾸나", "가다"),
            // The 아/어 class.
            ("가야겠다", "가다"),
            ("먹어야만", "먹다"),
            ("가져다가", "가지다"),
            ("사다가", "사다"),
            ("예뻐졌어요", "예쁘다"),
            ("만들어지다", "만들다"),
            ("먹어선", "먹다"),
            // Irregulars and contractions.
            ("꺼메", "꺼멓다"),
            ("누레", "누렇다"),
            ("허예", "허옇다"),
            ("그래서", "그러다"),
            ("그랬다", "그러다"),
            ("놔서", "놓다"),
            ("놨다", "놓다"),
            ("세서", "세다"),
            ("베었다", "베다"),
            ("켜서", "켜다"),
            ("펴서", "펴다"),
            ("되서", "되다"),
            // Old humble prefinals.
            ("먹사옵니다", "먹다"),
            ("가옵니다", "가다"),
            ("듣자오니", "듣다"),
            ("받자와", "받다"),
        ];
        let missed: Vec<_> = cases
            .iter()
            .filter(|(w, d)| !finds(w, d, V | A | I))
            .map(|(w, d)| format!("{w} → {d}"))
            .collect();
        assert!(missed.is_empty(), "{} missed: {missed:?}", missed.len());
    }

    #[test]
    fn l_drops_only_before_n_b_s_o() {
        assert!(finds("사니", "살다", V));
        assert!(finds("사세요", "살다", V));
        assert!(finds("살려고", "살다", V));
        assert!(finds("살래요", "살다", V));
        assert!(!finds("사려고", "살다", V));
        assert!(!finds("파래요", "팔다", V));
        assert!(!finds("삼", "살다", V));
        assert!(finds("파라면", "파랗다", A));
    }

    #[test]
    fn consonant_stems_need_eu() {
        // 먹면 is not Korean: a consonant stem takes 으.
        assert!(!finds("먹면", "먹다", V));
        // But a ㄹ stem does not (살면).
        assert!(finds("살면", "살다", V));
    }

    #[test]
    fn contracted_particles() {
        assert!(finds("난", "나", PN));
        assert!(finds("널", "너", PN));
        assert!(finds("그걸", "그거", PN));
        assert!(finds("뭘", "뭐", PN));
        assert!(finds("그게", "그거", PN));
        assert!(finds("얘긴", "얘기", N));
        // Too short for a noun.
        assert!(!finds("산", "사", N));
    }

    #[test]
    fn the_word_itself_comes_first_and_matches_anything() {
        let c = deinflect("먹다");
        assert_eq!(c[0].text, "먹다");
        assert!(c[0].accepts(0));
        // A deinflected form needs the term's identifiers.
        assert!(!finds("먹었다", "먹다", N));
        assert!(!finds("먹었다", "먹다", 0));
    }

    #[test]
    fn traces_read_outermost_first() {
        let c = deinflect("먹었어요");
        let hit = c.iter().find(|c| c.text == "먹다").unwrap();
        assert_eq!(hit.trace.first(), Some(&"-아/어요"));
        assert!(hit.trace.contains(&"-았/었-"));
    }

    #[test]
    fn term_flags_parse() {
        assert_eq!(term_flags("v adj"), V | A);
        assert_eq!(term_flags(""), 0);
        assert_eq!(term_flags("n pn"), N | PN);
    }
}
