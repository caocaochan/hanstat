//! Korean deinflection: the dictionary forms a written word may come from
//! (먹었어요 → 먹다, 난 → 나), for the popup's lookup of Korean text.
//!
//! Written from public grammar sources only: see
//! `docs/korean-deinflection-spec.md`, which this module implements. The
//! interface to the dictionaries is the rule identifiers on their terms
//! (`v`, `adj`, `ida`, `n`, `pn`): a deinflected candidate matches a term only
//! if they share one ([`term_flags`]).
//!
//! A word is taken apart into jamo ([`crate::hangul`]) and rules replace a
//! jamo ending, moving the word between surface classes (an 아/어 form, a
//! 으 form, a stem, ...) until a dictionary form comes out. The search is
//! breadth first, so candidates needing fewer rules come first.

use crate::hangul;
use std::collections::{HashMap, HashSet, VecDeque};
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

const PREDICATE: u32 = V | A | I;
/// A present -는 ending on a lexically exceptional adjective.
const NEUN_ADJECTIVE: u32 = 1 << 12;
/// The negative copula is listed as an adjective.
const NEGATIVE_COPULA: u32 = 1 << 13;
/// A stem with a past or prospective prefinal can take different endings.
const TENSED: u32 = 1 << 14;
const STEM: u32 = PREDICATE | NEUN_ADJECTIVE | NEGATIVE_COPULA | TENSED;
const COPULA: u32 = I | NEGATIVE_COPULA;

#[derive(Clone, Copy)]
enum Stems {
    Keep(u32),
    /// Once the outer form has been checked, undo a prefinal or auxiliary
    /// that changes the kinds of stems the rest of the path can accept.
    Unwrap {
        outer: u32,
        inner: u32,
    },
}

impl Stems {
    fn apply(self, allowed: u32) -> u32 {
        match self {
            Self::Keep(stems) => allowed & stems,
            Self::Unwrap { outer, inner } if allowed & outer != 0 => inner,
            Self::Unwrap { .. } => 0,
        }
    }
}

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
    /// Ends in ㅏ, ㅓ, ㅑ or ㅕ.
    AEo,
    /// Ends in a voiceless obstruent ㄱ, ㄷ, ㅂ or ㅅ (for `하` drop: 생각지, 익숙지).
    Voiceless,
}

struct Rule {
    from: Vec<char>,
    to: Vec<char>,
    cin: u32,
    cout: u32,
    guard: Guard,
    /// Syllables the result must keep, at least.
    min_syllables: usize,
    /// If > 0, results with fewer than this many syllables are marked `Ambiguous`.
    min_normal_syllables: usize,
    label: &'static str,
    stems: Stems,
    fallback: bool,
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
    pub kind: CandidateKind,
}

/// One forward step in a word's conjugation from dictionary form to surface
/// form (`춥다` → `춥` → `추워` → `추워요`), produced on demand for the popup's
/// grammar explanation panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConjugationStep {
    pub from: String,
    pub to: String,
    pub label: String,
    /// True for mechanical orthographic steps (stem extraction, regular vowel
    /// contractions, regular ㄹ drop) rather than named grammar endings.
    pub mechanical: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateKind {
    Normal,
    /// Only show this reading when the full source lacks an exact headword.
    Ambiguous,
    /// Only show a bare stem at the end of a word in the source.
    BareStem,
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
    // -고, -지, -게, -기 and their contractions/particles.
    "고", "고서", "고서도", "고서는", "고서야", "고요", "고는", "곤", "고도", "고만", "고말고",
    "고말고요", "고야", "고자", "고저",
    "지", "지요", "죠", "지만", "지만요", "지마는", "지만서도", "진", "질",
    "게", "게요", "게끔", "게나", "게시리",
    "기", "기에", "기에는", "기에도", "기로", "긴", "길", "길래", "기로서니", "기로서", "기로니",
    "기로선들", "기를", "기가", "기는", "기도", "기만", "기보다", "기까지", "기부터", "기조차",
    "기나", "기야",
    "도록", "듯", "듯이", "되",
    // Old humble -옵- before -니다 (가옵니다; -사옵- is a prefinal).
    "옵니다", "옵니까",
    // -거-, -든-.
    "거나", "거든", "거든요", "건", "건대", "건만", "건마는", "거니", "거니와", "거늘",
    "거들랑", "걸랑", "것다", "관데", "거던", "거드면", "거라", "너라",
    "든", "든지", "든가", "든걸", "든고", "든데",
    // -다 and the quoting endings built on it (adjectives, 이다, after
    // -았/었- and -겠-).
    "다", "다가", "다가는", "다간", "다가도", "다가요", "다면", "다고", "다고요", "다는", "단",
    "다니", "다니까", "다니까요", "다며", "다면서", "다면서요", "단다", "답니다", "답니까",
    "다네", "다네요", "다나", "다느니", "다더라", "다더라고요", "다더니", "다는데", "다는데요",
    "다던데", "다던데요", "다잖아", "다잖아요", "다거든", "다거든요", "다지", "다지요", "다죠",
    "다만", "다마는", "담", "답시고", "다오", "다손", "다시피", "다마다", "도다",
    "대", "대요",
    // -더- (what one saw), and its -드- spelling.
    "더라", "더니", "더라도", "더라고", "더래", "더래요", "더라면", "더군", "더군요",
    "더구나", "더구먼", "더구만", "더구려", "더냐", "더니만", "더니마는", "더니라",
    "더이다", "더이까", "더니이다", "던", "던데", "던데요", "던데도", "던가", "던가요",
    "던걸", "던걸요", "던지", "던지요", "던고", "던바", "던들", "데", "데요",
    "드라", "드라도", "드니", "드라고요", "드래요", "드군", "드군요", "드냐", "드라면", "든데요",
    // Exclamations.
    "군", "군요", "구나", "구먼", "구만", "구려", "구료", "구면",
    // -자 and propositive quotations.
    "자", "자고", "자고요", "자마자", "자면", "자니까", "자며", "자면서", "자느니", "자꾸나",
    "자구", "자네요", "자는데", "자는데요", "자던데", "자던데요", "자더라", "자더라고요",
    "재", "재요",
];

/// 이다 and 아니다 only.
#[rustfmt::skip]
const COPULAR: &[&str] = &[
    "야", "라서", "라도", "라야", "라야만", "로구나", "로군", "로다", "로되", "로세", "로라",
    "로고", "로구먼", "올시다", "올습니다", "언정", "언마는", "언만", "러니", "러니라",
    "러라", "러이다", "런가", "런들", "로서니", "랍시고", "로고나", "로구려", "로구료",
    "로구만", "로구면", "러니이까", "러니이다", "러이까", "요", "에요",
];

/// Endings after a consonant stem only (먹습니다, 먹소).
#[rustfmt::skip]
const AFTER_CONSONANT: &[&str] = &[
    "습니다", "습니까", "습디다", "습디까", "습죠", "습지요", "습네", "습딘다", "습늰다",
    "소", "소이다", "소다", "쇠다", "소이까",
    "사옵디다", "사옵디까", "사오리까", "사오리다", "사오리이까", "사오리이다", "사오이다",
    "사와", "사외다",
];

/// Pre-1988 spellings of `-습니다`/`-습니까`/… after consonant stems
/// (했읍니다, 먹읍니다, 들읍니다; unified to `-습-` in the 1988 spelling reform).
#[rustfmt::skip]
const AFTER_CONSONANT_EUP: &[&str] = &[
    "읍니다", "읍니까", "읍디다", "읍디까", "읍죠", "읍지요", "읍네", "읍딘다", "읍늰다",
];

/// Endings whose ㄴ, ㅂ or ㅅ drops a stem's ㄹ (사네, 산다, 사는, 삽니다).
#[rustfmt::skip]
const DROP_L: &[&str] = &[
    "네", "네요", "니", "나", "나요", "나니", "나니라", "냐", "냐고요", "냬", "냬요", "남",
    "나이다", "나이까",
    // -는-, -느-.
    "는", "는데", "는데요", "는데도", "는지", "는지요", "는지도", "는지는", "는지를", "는지가",
    "는가", "는가요", "는군", "는군요", "는구나", "는구먼", "는구만", "는구려", "는걸", "는걸요",
    "는감", "는고", "는바", "는지라", "는지고", "는뎁쇼", "는도다", "는구료", "는구면", "는과니",
    "는궈니",
    "느냐", "느냐고", "느냐고요", "느냬", "느냬요", "느뇨", "느라", "느라고", "느니", "느니라",
    "느니만큼", "느니만치",
    // -ㄴ/는다 and the quoting endings built on it (verbs).
    "는다", "는대", "는대요", "ㄴ다", "ㄴ대", "ㄴ대요",
    "ㄴ다고", "는다고", "ㄴ다고요", "는다고요", "ㄴ다면", "는다면", "ㄴ다니", "는다니",
    "ㄴ다는", "는다는", "ㄴ단", "는단", "ㄴ다니까", "는다니까", "ㄴ다니까요", "는다니까요",
    "ㄴ다며", "는다며", "ㄴ다면서", "는다면서", "ㄴ다면서요", "는다면서요",
    "ㄴ단다", "는단다", "ㄴ답니다", "는답니다", "ㄴ답니까", "는답니까",
    "ㄴ다네", "는다네", "ㄴ다네요", "는다네요", "ㄴ다나", "는다나", "ㄴ다느니", "는다느니",
    "ㄴ다더라", "는다더라", "ㄴ다더라고요", "는다더라고요", "ㄴ다더니", "는다더니",
    "ㄴ다는데", "ㄴ다는데요", "는다는데", "는다는데요", "ㄴ다던데", "ㄴ다던데요", "는다던데",
    "는다던데요", "ㄴ다잖아", "ㄴ다잖아요", "는다잖아", "는다잖아요", "ㄴ다거든", "ㄴ다거든요",
    "는다거든", "는다거든요", "ㄴ다지", "는다지", "ㄴ다지요", "는다지요", "ㄴ다죠", "는다죠",
    "ㄴ다만", "는다만", "ㄴ담", "는담", "ㄴ답시고", "는답시고", "ㄴ댄다", "는댄다",
    // Literary.
    "노라", "노라면", "노라고", "노라니", "노라니까", "노니", "누나", "누먼", "누만",
    // -(스)ㅂ- after a vowel or ㄹ stem.
    "ㅂ니다", "ㅂ니까", "ㅂ디다", "ㅂ디까", "ㅂ죠", "ㅂ지요", "ㅂ네", "ㅂ딘다", "ㅂ늰다",
];

/// Endings of the 으 class: 으 after a consonant stem (먹으면, 가면, 살면).
#[rustfmt::skip]
const WITH_EU: &[&str] = &[
    "면", "면요", "면은", "면서", "면서도", "면서는", "면서요", "며", "므로",
    "니까", "니까요", "니깐", "니까는", "니까느루", "니", "니라", "니만큼", "니만치", "나", "나마",
    "냐", "냐고", "냐고요", "냬", "냬요", "뇨", "락", "러", "랴",
    "려", "려고", "려면", "려나", "려니", "려니와", "렴", "려무나", "려마", "련", "려거든",
    "려든", "련만", "련마는", "렵니다", "렵니까", "렷다",
    "리라", "리까", "리니", "리니라", "리로다", "리만큼", "리만치", "리오",
    // Commands, plain and quoted.
    "라", "라고", "라고요", "라면", "라니", "라니까", "라니까요", "라며", "라면서", "라면서요",
    "란", "란다", "랍니다", "라네", "라네요", "라나", "라느니", "라는데", "라는데요",
    "라던데", "라던데요", "라더니", "라더라고요", "라잖아", "라잖아요", "라거든", "라거든요",
    "라지", "라지요", "라죠", "람", "래", "래요", "라구", "라손", "라오", "랍니까",
    "세", "세나", "세요", "소서", "시오", "십시오", "십사", "십시다", "시압", "사이다",
    "ㅂ시다", "ㅂ시오", "ㅂ쇼",
    // 하오체.
    "오", "오이다", "외다", "오이까", "오니까", "오리이까", "오리이다",
    "옵소서", "옵디다", "옵디까",
    // -(으)ㄴ.
    "ㄴ데", "ㄴ데요", "ㄴ데도", "ㄴ지", "ㄴ지요", "ㄴ지도", "ㄴ지는", "ㄴ지를", "ㄴ지가",
    "ㄴ가", "ㄴ가요", "ㄴ걸", "ㄴ걸요", "ㄴ감", "ㄴ고", "ㄴ바", "ㄴ지라", "ㄴ지고", "ㄴ뎁쇼",
    "ㄴ들", "ㄴ즉", "ㄴ즉슨",
    // -(으)ㄹ.
    "ㄹ까", "ㄹ까요", "ㄹ게", "ㄹ게요", "ㄹ께", "ㄹ께요", "ㄹ래", "ㄹ래요", "ㄹ려고",
    "ㄹ수록", "ㄹ싸록", "ㄹ지", "ㄹ지라도", "ㄹ지도", "ㄹ지도요", "ㄹ지는", "ㄹ지를", "ㄹ지가",
    "ㄹ는지", "ㄹ런지", "ㄹ걸", "ㄹ걸요",
    "ㄹ라", "ㄹ라고", "ㄹ라치면", "ㄹ망정", "ㄹ지언정", "ㄹ뿐더러", "ㄹ밖에", "ㄹ세라",
    "ㄹ진대", "ㄹ진저", "ㄹ지니", "ㄹ지니라", "ㄹ지나", "ㄹ지며", "ㄹ지라", "ㄹ지로다",
    "ㄹ세", "ㄹ새", "ㄹ소냐", "ㄹ쏘냐", "ㄹ손가", "ㄹ쏜가", "ㄹ꼬", "ㄹ거나", "ㄹ깝쇼",
    "ㄹ시", "ㄹ러니", "ㄹ러라", "ㄹ런가", "ㄹ레", "ㄹ레라", "ㄹ지어다", "ㄹ작시면", "ㄹ사",
    "ㄹ데라니", "ㄹ시고", "ㄹ이만큼", "ㄹ런고", "ㄹ세말이지", "ㄹ진대는", "ㄹ진댄",
    "ㄹ 거야", "ㄹ 거예요", "ㄹ 것이다", "ㄹ 것입니다", "ㄹ 거다", "ㄹ 겁니다", "ㄹ락 말락",
    "ㄹ거야", "ㄹ거예요", "ㄹ것이다", "ㄹ것입니다", "ㄹ거다", "ㄹ겁니다",
    "ㄹ 텐데", "ㄹ 텐데요", "ㄹ 테니", "ㄹ 테니까",
    "ㄹ텐데", "ㄹ텐데요", "ㄹ테니", "ㄹ테니까", "ㄹ테면", "ㄹ테다", "ㄹ테야", "ㄹ테죠", "ㄹ테지요",
    // -(으)ㅁ and nominalized -(으)ㅁ + particles.
    "ㅁ세", "ㅁ도", "ㅁ에랴",
    "ㅁ을", "ㅁ이", "ㅁ은", "ㅁ에", "ㅁ에도", "ㅁ에는", "ㅁ으로", "ㅁ으로써", "ㅁ의", "ㅁ과",
    "ㅁ이나", "ㅁ이다", "ㅁ이었다", "ㅁ입니다",
];

/// Endings of the 아/어 class (먹어서, 가요).
#[rustfmt::skip]
const AFTER_AF: &[&str] = &[
    "서", "서요", "선", "서도", "서는", "서야", "서만", "요", "도", "도요", "야", "야만", "야지",
    "야지요", "야죠", "라", "다", "다가", "다가는", "다간", "다도", "지이다",
];

fn direct_stems(ending: &str) -> u32 {
    match ending {
        "자" => V | I | TENSED,
        "게나" | "고야" | "거라" | "너라" | "자고" | "자고요" | "자마자" | "자면" | "자니까"
        | "자며" | "자면서" | "자느니" | "자꾸나" | "자구" | "자손" | "자네요" | "자는데"
        | "자는데요" | "자던데" | "자던데요" | "자더라" | "자더라고요" | "재" | "재요" => {
            V
        }
        "고자" | "고저" => V | NEUN_ADJECTIVE,
        "다고" | "다고요" | "다는" | "다면" | "단" | "다며" | "다면서" | "다면서요" | "단다"
        | "다네" | "다네요" | "다나" | "다느니" | "다니까" | "다니까요" | "다더라"
        | "다더라고요" | "다더니" | "다는데" | "다는데요" | "다던데" | "다던데요" | "다잖아"
        | "다잖아요" | "다거든" | "다거든요" | "다지" | "다지요" | "다죠" | "답시고" => {
            A | COPULA | TENSED
        }
        _ => STEM,
    }
}

fn drop_l_stems(ending: &str) -> u32 {
    if ending == "는대요" {
        V | NEUN_ADJECTIVE
    } else if ending.starts_with('ㄴ')
        || ["는다", "는대", "는단", "는담", "는답", "는댄"]
            .iter()
            .any(|prefix| ending.starts_with(prefix))
    {
        V
    } else if ending.starts_with('는') {
        V | NEUN_ADJECTIVE | TENSED
    } else {
        STEM
    }
}

fn eu_stems(ending: &str) -> u32 {
    match ending {
        "ㄴ데" | "ㄴ데도" | "ㄴ지" | "ㄴ가" | "ㄴ가요" | "ㄴ감" | "ㄴ고" | "ㄴ뎁쇼" => {
            A | COPULA | TENSED
        }
        "라" | "라고" | "라고요" | "라구" | "라면" | "라니" | "라니까" | "라니까요" | "라며"
        | "라면서" | "라면서요" | "란" | "란다" | "랍니다" | "랍니까" | "라네" | "라네요"
        | "라나" | "라느니" | "라는데" | "라는데요" | "라던데" | "라던데요" | "라더니"
        | "라더라고요" | "라잖아" | "라잖아요" | "라거든" | "라거든요" | "라지" | "라지요"
        | "라죠" | "람" | "래" | "래요" | "라손" | "라오" => V | COPULA,
        "러" | "렴" | "려마" | "려무나" | "세" | "세나" | "시오" | "십시오" | "십사" | "십시다"
        | "시압" | "ㅂ시다" | "ㅂ시오" | "ㅂ쇼" | "ㄹ게" | "ㄹ게요" | "ㄹ래" | "ㄹ래요"
        | "ㄹ락 말락" | "ㄹ지어다" => V,
        _ => STEM,
    }
}

fn build() -> Rules {
    let mut list: Vec<Rule> = Vec::new();
    let mut put = |from: &str,
                   to: &str,
                   cin: u32,
                   cout: u32,
                   guard: Guard,
                   label: &'static str,
                   stems: Stems,
                   fallback: bool| {
        list.push(Rule {
            from: hangul::decompose(from),
            to: hangul::decompose(to),
            cin,
            cout,
            guard,
            min_syllables: 1,
            min_normal_syllables: 0,
            label,
            stems,
            fallback,
        });
    };
    // An ending that starts with a bare final (ㄴ다, ㅂ니다, ㄹ까) sits on an
    // open syllable; ㅁ also on a ㄹ stem's (삶).
    let jamo_guard = |e: &str| match e.chars().next() {
        Some('ㅁ') => Guard::VowelOrL,
        Some(c) if hangul::is_consonant(c) => Guard::Vowel,
        _ => Guard::None,
    };
    let mut ending = |e, to, guard, label, stems, fallback| {
        put(e, "", ANY, to, guard, label, Stems::Keep(stems), fallback);
    };
    for e in DIRECT {
        ending(e, ST, Guard::None, label(e), direct_stems(e), false);
    }
    for e in COPULAR {
        ending(e, ST, Guard::None, label(e), COPULA, false);
    }
    // Endings after consonant stems only (먹소, 먹습디까).
    for e in AFTER_CONSONANT {
        ending(e, ST, Guard::Consonant, label(e), STEM, false);
    }
    // Pre-1988 `-읍-` formal endings after consonant stems (했읍니다, 들읍니다).
    for e in AFTER_CONSONANT_EUP {
        ending(e, PV, Guard::Consonant, label(e), STEM, false);
    }
    // Endings whose ㄴ, ㅂ, ㅅ or ㅗ drops a stem's ㄹ (살다 → 사네, 산다, 사는).
    for e in DROP_L {
        ending(e, SL, jamo_guard(e), label(e), drop_l_stems(e), false);
    }
    // Endings of the 으 class (먹으면, 가면, 살면).
    for e in WITH_EU {
        let cls = if keeps_l(e) { UK } else { UF };
        ending(e, cls, jamo_guard(e), label_uf(e), eu_stems(e), false);
    }
    // -되 leaves a plain stem in place and has 으-class variants.
    ending("되", UK, Guard::None, "-(으)되", STEM, false);
    // These short endings often collide with existing words.
    for (e, stems) in [
        ("마", V),
        ("리", STEM),
        ("리다", STEM),
        ("매", STEM),
        ("우", STEM),
        ("이", A),
    ] {
        let cls = if keeps_l(e) { UK } else { UF };
        ending(e, cls, jamo_guard(e), label_uf(e), stems, true);
    }
    for e in ["누", "디"] {
        ending(e, ST, Guard::None, label(e), STEM, true);
    }
    // The adnominal and nominal finals on their own (간, 갈, 감, 삶).
    ending("ㄴ", UF, Guard::Vowel, "-(으)ㄴ", STEM, false);
    ending("ㄹ", UF, Guard::Vowel, "-(으)ㄹ", STEM, false);
    ending("ㅁ", UK, Guard::VowelOrL, "-(으)ㅁ", STEM, false);
    // Endings of the 아/어 class (먹어서, 가요); the bare form is one too.
    for e in AFTER_AF {
        ending(e, AF, Guard::None, label_af(e), STEM, false);
    }
    ending("", AF, Guard::None, "-아/어", STEM, false);
    ending("에라", ST, Guard::None, "-에라", TENSED, false);
    put(
        "예요",
        "이",
        ANY,
        ST,
        Guard::None,
        "-에요",
        Stems::Keep(I),
        false,
    );
    // Pre-1988 ㅂ-irregular + -웁니다/-웁니까 (고마웁니다, 아름다웁니다, 추웁니다).
    for (surface, lbl) in [("웁니다", "-ㅂ니다"), ("웁니까", "-ㅂ니까")] {
        put(
            surface,
            "우",
            ANY,
            UF,
            Guard::VowelOrL,
            lbl,
            Stems::Keep(STEM),
            false,
        );
    }

    let tense = Stems::Unwrap {
        outer: TENSED,
        inner: STEM,
    };
    put(
        "ㅆ",
        "",
        ANY | ST,
        AF,
        Guard::Vowel,
        "-았/었-",
        tense,
        false,
    );
    put(
        "ㅆ었",
        "",
        ANY | ST,
        AF,
        Guard::Vowel,
        "-았/었었-",
        tense,
        false,
    );
    put("겠", "", ANY | ST, ST, Guard::None, "-겠-", tense, false);
    put("더", "", ANY | ST, ST, Guard::None, "-더-", tense, false);
    put(
        "없이",
        "없",
        ANY,
        ST,
        Guard::None,
        "-이",
        Stems::Keep(A),
        false,
    );
    for (suffix, label, pos) in [
        ("고는 하", "-고는 하다", V),
        ("곤 하", "-곤 하다", V),
        ("느니만 못하", "-느니만 못하다", V | A),
    ] {
        put(
            suffix,
            "",
            ST,
            ST,
            Guard::None,
            label,
            Stems::Unwrap {
                outer: V,
                inner: pos,
            },
            false,
        );
    }
    put(
        "지",
        "",
        ST,
        AF,
        Guard::None,
        "-아/어지-",
        Stems::Unwrap {
            outer: V,
            inner: V | A,
        },
        false,
    );

    let mut add = |from, to, cin, cout, guard, label| {
        put(from, to, cin, cout, guard, label, Stems::Keep(STEM), false);
    };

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
    add("어째", "어쩌", AF, ST, Guard::None, "ㅐ contraction");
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
    add(
        "ㅣㅇㅕ",
        "ㅣ",
        AF,
        ST,
        Guard::None,
        "이어 → 이여 (archaic/nonstandard)",
    );
    add(
        "ㅗㅣㅇㅕ",
        "ㅗㅣ",
        AF,
        ST,
        Guard::None,
        "되어 → 되여 (archaic/nonstandard)",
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
    add("ㅇㅡ", "ㅅ", UF | UK, ST, Guard::Vowel, "ㅅ irregular");
    add("ㅇㅜ", "ㅂ", UF | UK, ST, Guard::VowelOrL, "ㅂ irregular");
    add("자오", "잡", UF | UK, ST, Guard::Consonant, "ㅂ irregular");
    add("잡수", "잡숫", UF | UK, ST, Guard::None, "ㅅ irregular");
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
    add("시", "", ANY | ST, UF, Guard::None, "-(으)시-");
    add("잖", "", ST, ST, Guard::None, "-잖-");
    add("야", "", ST, AF, Guard::None, "-아/어야");
    add("옵", "", ST, ST, Guard::Vowel, "-옵-");
    add("으옵", "", ST, PV, Guard::Consonant, "-(으)옵-");
    for e in ["사옵", "사오", "자옵", "자오", "삽", "잡"] {
        add(e, "", ST, ST, Guard::Consonant, label_prefinal(e));
    }

    // A stem's dictionary form.
    add("", "다", ST, V | A | I, Guard::None, "");

    // 하 contractions (한글 맞춤법 제40항): 간편치, 가능케, 분명타, 단언컨대,
    // 성공코자, 생각터라, 생각건대, 생각지. Short/collision-prone forms stay
    // Ambiguous so exact nouns (정치, 위치, 예상치, 연습지, 강타) are never shadowed.
    for (from, guard, min_syl, min_normal, lbl, fallback) in [
        ("컨대", Guard::None, 2, 0, "-건대 (하 contraction)", false),
        ("코자", Guard::None, 2, 0, "-고자 (하 contraction)", false),
        ("터라", Guard::None, 2, 0, "-더라 (하 contraction)", false),
        ("건대", Guard::Voiceless, 3, 0, "-건대 (하 drop)", false),
        ("케", Guard::None, 2, 3, "-게 (하 contraction)", false),
        ("타", Guard::None, 2, 3, "-다 (하 contraction)", false),
        ("치", Guard::None, 2, 0, "-지 (하 contraction)", true),
        ("지", Guard::Voiceless, 3, 0, "-지 (하 drop)", true),
    ] {
        list.push(Rule {
            from: hangul::decompose(from),
            to: hangul::decompose("하"),
            cin: ANY,
            cout: ST,
            guard,
            min_syllables: min_syl,
            min_normal_syllables: min_normal,
            label: lbl,
            stems: Stems::Keep(V | A),
            fallback,
        });
    }

    // Nouns and pronouns with 는/를 contracted into them (제33항).
    list.push(Rule {
        from: vec!['ㄴ'],
        to: Vec::new(),
        cin: ANY,
        cout: PN,
        guard: Guard::Vowel,
        min_syllables: 1,
        min_normal_syllables: 0,
        label: "-는 (contracted)",
        stems: Stems::Keep(STEM),
        fallback: false,
    });
    list.push(Rule {
        from: vec!['ㄹ'],
        to: Vec::new(),
        cin: ANY,
        cout: PN,
        guard: Guard::Vowel,
        min_syllables: 1,
        min_normal_syllables: 0,
        label: "-를 (contracted)",
        stems: Stems::Keep(STEM),
        fallback: false,
    });
    list.push(Rule {
        from: vec!['ㄴ'],
        to: Vec::new(),
        cin: ANY,
        cout: N,
        guard: Guard::Vowel,
        min_syllables: MIN_NOUN_SYLLABLES,
        min_normal_syllables: MIN_NOUN_SYLLABLES + 1,
        label: "-는 (contracted)",
        stems: Stems::Keep(STEM),
        fallback: false,
    });
    list.push(Rule {
        from: vec!['ㄹ'],
        to: Vec::new(),
        cin: ANY,
        cout: N,
        guard: Guard::Vowel,
        min_syllables: MIN_NOUN_SYLLABLES,
        min_normal_syllables: MIN_NOUN_SYLLABLES + 1,
        label: "-를 (contracted)",
        stems: Stems::Keep(STEM),
        fallback: false,
    });
    list.push(Rule {
        from: hangul::decompose("게"),
        to: hangul::decompose("거"),
        cin: ANY,
        cout: PN,
        guard: Guard::None,
        min_syllables: 1,
        min_normal_syllables: 0,
        label: "-이 (contracted)",
        stems: Stems::Keep(STEM),
        fallback: false,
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
        Guard::AEo => matches!(last, Some('ㅏ' | 'ㅓ' | 'ㅑ' | 'ㅕ')),
        Guard::Voiceless => matches!(last, Some('ㄱ' | 'ㄷ' | 'ㅂ' | 'ㅅ')),
    }
}

/// Count up to `limit` syllables (vowels that follow a consonant).
fn syllables(j: &[char], limit: usize) -> usize {
    j.windows(2)
        .filter(|w| hangul::is_consonant(w[0]) && hangul::is_vowel(w[1]))
        .take(limit)
        .count()
}

fn korean_words(text: &str) -> bool {
    text.split(' ')
        .all(|word| !word.is_empty() && word.chars().all(hangul::is_syllable))
}

fn predicate_flags(text: &str, stems: u32) -> u32 {
    let mut pos = stems & PREDICATE;
    if stems & NEGATIVE_COPULA != 0 && text == "아니다" {
        pos |= A;
    }
    if stems & NEUN_ADJECTIVE != 0
        && (text.ends_with("있다")
            || text.ends_with("없다")
            || text.ends_with("밌다")
            || matches!(
                text,
                "고리삭다" | "막돼먹다" | "새퉁맞다" | "엄살궂다" | "하차묵지않다"
            ))
    {
        pos |= A;
    }
    pos
}

struct State {
    jamo: Vec<char>,
    class: u32,
    stems: u32,
    trace: Vec<&'static str>,
    depth: usize,
    fallback: bool,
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
    let mut queue = VecDeque::from([State {
        jamo: jamo.to_vec(),
        class: ANY,
        stems: STEM,
        trace: Vec::new(),
        depth: 0,
        fallback: false,
    }]);
    let mut seen = HashSet::from([(jamo.to_vec(), ANY, STEM, false)]);
    let mut out = vec![Candidate {
        text: word.to_owned(),
        cls: ANY,
        trace: Vec::new(),
        kind: CandidateKind::Normal,
    }];
    while let Some(State {
        jamo: j,
        class,
        stems,
        trace,
        depth,
        fallback,
    }) = queue.pop_front()
    {
        if depth >= MAX_DEPTH {
            continue;
        }
        let tail = j.last().copied();
        let ending = tail
            .and_then(|c| rules.by_last.get(&c))
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        for r in ending.iter().chain(rules.empty.iter()) {
            if r.cin & class == 0 || !j.ends_with(&r.from) {
                continue;
            }
            let next_stems = r.stems.apply(stems);
            if next_stems == 0 {
                continue;
            }
            let rest = &j[..j.len() - r.from.len()];
            if !guard_ok(r.guard, rest) {
                continue;
            }
            let mut next = Vec::with_capacity(rest.len() + r.to.len());
            next.extend_from_slice(rest);
            next.extend_from_slice(&r.to);
            let limit = r.min_syllables.max(r.min_normal_syllables);
            let count = syllables(&next, limit);
            if count < r.min_syllables {
                continue;
            }
            let fallback = fallback
                || r.fallback
                || (r.min_normal_syllables > 0 && count < r.min_normal_syllables);
            let mut t = trace.clone();
            if !r.label.is_empty() {
                t.push(r.label);
            }
            if r.cout & DICT != 0 {
                let text = hangul::compose(&next);
                let cls = if r.cout & PREDICATE == 0 {
                    r.cout
                } else {
                    predicate_flags(&text, next_stems) & r.cout
                };
                if cls != 0 && text != word && korean_words(&text) {
                    let kind = if fallback {
                        CandidateKind::Ambiguous
                    } else {
                        CandidateKind::Normal
                    };
                    match out
                        .iter_mut()
                        .find(|c| c.text == text && c.trace == t && c.kind == kind)
                    {
                        Some(c) => c.cls |= cls,
                        None => out.push(Candidate {
                            text,
                            cls,
                            trace: t,
                            kind,
                        }),
                    }
                }
            } else if seen.len() < MAX_CANDIDATES
                && seen.insert((next.clone(), r.cout, next_stems, fallback))
            {
                queue.push_back(State {
                    jamo: next,
                    class: r.cout,
                    stems: next_stems,
                    trace: t,
                    depth: depth + 1,
                    fallback,
                });
            }
        }
    }
    // A bare stem is useful at an unfinished word. Prefer the normal
    // deinflection when it independently reached the same headword.
    if !word.ends_with('다') && korean_words(word) {
        let text = format!("{word}다");
        if !out
            .iter()
            .any(|c| c.text == text && c.kind == CandidateKind::Normal)
        {
            out.push(Candidate {
                text,
                cls: PREDICATE,
                trace: vec!["stem"],
                kind: CandidateKind::BareStem,
            });
        }
    }
    out
}

/// Human-readable description for an unlabeled orthographic rule (when run forward).
fn mechanical_step_label(r: &Rule) -> Option<&'static str> {
    if !r.label.is_empty() {
        return None;
    }
    if r.cin == ST && r.cout == (V | A | I) {
        return Some("stem");
    }
    if r.cin == SL && r.cout == ST && r.from.is_empty() && r.to == ['ㄹ'] {
        return Some("ㄹ drop");
    }
    if r.cin == AF {
        return match (r.from.as_slice(), r.to.as_slice()) {
            (['ㅇ', 'ㅓ'], []) | (['ㅇ', 'ㅏ'], []) => Some(""),
            (['ㅎ', 'ㅏ', 'ㅇ', 'ㅕ'], ['ㅎ', 'ㅏ']) => Some("하 + 여"),
            (['ㅎ', 'ㅐ'], ['ㅎ', 'ㅏ']) => Some("하 + 여 → 해"),
            (['ㅜ', 'ㅓ'], ['ㅜ']) => Some("ㅜ + ㅓ → ㅝ"),
            (['ㅗ', 'ㅏ'], ['ㅗ']) => Some("ㅗ + ㅏ → ㅘ"),
            (['ㅕ'], ['ㅣ']) => Some("ㅣ + ㅓ → ㅕ"),
            (['ㅗ', 'ㅐ'], ['ㅗ', 'ㅣ']) => Some("ㅚ + ㅓ → ㅙ"),
            (['ㄴ', 'ㅗ', 'ㅏ'], ['ㄴ', 'ㅗ', 'ㅎ']) => Some("놓 + 아 → 놔"),
            (['ㅓ'], ['ㅡ']) | (['ㅏ'], ['ㅡ']) => Some("ㅡ drop"),
            _ => None,
        };
    }
    None
}

/// Reconstruct the forward conjugation chain (dictionary form → surface form)
/// for `surface` reaching `headword`. Runs on demand when the user opens the
/// grammar explanation, so normal lookups pay zero extra cost.
pub fn explain_conjugation(
    surface: &str,
    headword: &str,
    expected_trace: &[&str],
) -> Option<Vec<ConjugationStep>> {
    if surface.is_empty() || headword.is_empty() || surface == headword {
        return None;
    }
    if expected_trace == ["stem"] && format!("{surface}다") == headword {
        return Some(vec![ConjugationStep {
            from: headword.to_owned(),
            to: surface.to_owned(),
            label: "stem".to_owned(),
            mechanical: true,
        }]);
    }

    #[derive(Clone)]
    struct RawStep {
        before: Vec<char>,
        after: Vec<char>,
        label: &'static str,
        mechanical_label: Option<&'static str>,
    }

    struct TraceState {
        jamo: Vec<char>,
        class: u32,
        stems: u32,
        trace: Vec<&'static str>,
        steps: Vec<RawStep>,
        depth: usize,
        fallback: bool,
    }

    let jamo = hangul::decompose(surface);
    let rules = rules();
    let mut queue = VecDeque::from([TraceState {
        jamo: jamo.clone(),
        class: ANY,
        stems: STEM,
        trace: Vec::new(),
        steps: Vec::new(),
        depth: 0,
        fallback: false,
    }]);
    let mut seen = HashSet::from([(jamo, ANY, STEM, false)]);
    let mut best_any: Option<Vec<RawStep>> = None;

    while let Some(TraceState {
        jamo: j,
        class,
        stems,
        trace,
        steps,
        depth,
        fallback,
    }) = queue.pop_front()
    {
        if depth >= MAX_DEPTH {
            continue;
        }
        let tail = j.last().copied();
        let ending = tail
            .and_then(|c| rules.by_last.get(&c))
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        for r in ending.iter().chain(rules.empty.iter()) {
            if r.cin & class == 0 || !j.ends_with(&r.from) {
                continue;
            }
            let next_stems = r.stems.apply(stems);
            if next_stems == 0 {
                continue;
            }
            let rest = &j[..j.len() - r.from.len()];
            if !guard_ok(r.guard, rest) {
                continue;
            }
            let mut next = Vec::with_capacity(rest.len() + r.to.len());
            next.extend_from_slice(rest);
            next.extend_from_slice(&r.to);
            let limit = r.min_syllables.max(r.min_normal_syllables);
            let count = syllables(&next, limit);
            if count < r.min_syllables {
                continue;
            }
            let fallback = fallback
                || r.fallback
                || (r.min_normal_syllables > 0 && count < r.min_normal_syllables);
            let mut t = trace.clone();
            if !r.label.is_empty() {
                t.push(r.label);
            }
            let mut next_steps = steps.clone();
            next_steps.push(RawStep {
                before: j.clone(),
                after: next.clone(),
                label: r.label,
                mechanical_label: mechanical_step_label(r),
            });
            if r.cout & DICT != 0 {
                let text = hangul::compose(&next);
                let cls = if r.cout & PREDICATE == 0 {
                    r.cout
                } else {
                    predicate_flags(&text, next_stems) & r.cout
                };
                if cls != 0 && text == headword && korean_words(&text) {
                    if expected_trace.is_empty() || t == expected_trace {
                        best_any = Some(next_steps);
                        queue.clear();
                        break;
                    }
                    if best_any.is_none() {
                        best_any = Some(next_steps);
                    }
                }
            } else if seen.len() < MAX_CANDIDATES
                && seen.insert((next.clone(), r.cout, next_stems, fallback))
            {
                queue.push_back(TraceState {
                    jamo: next,
                    class: r.cout,
                    stems: next_stems,
                    trace: t,
                    steps: next_steps,
                    depth: depth + 1,
                    fallback,
                });
            }
        }
    }

    let raw = best_any?;
    // Reverse backward BFS steps into forward dictionary → surface steps.
    let mut forward: Vec<ConjugationStep> = Vec::new();
    for s in raw.into_iter().rev() {
        let from = hangul::compose(&s.after);
        let to = hangul::compose(&s.before);
        if s.label.is_empty() {
            match s.mechanical_label {
                Some("") if from != to => {
                    // Plain vowel-harmony bridge (먹 → 먹어) that immediately feeds -았/었- or -아/어요.
                    forward.push(ConjugationStep {
                        from,
                        to,
                        label: String::new(),
                        mechanical: true,
                    });
                }
                Some(m) if !m.is_empty() && from != to => {
                    forward.push(ConjugationStep {
                        from,
                        to,
                        label: m.to_owned(),
                        mechanical: true,
                    });
                }
                _ => {}
            }
        } else if from != to || s.label == "-아/어" {
            forward.push(ConjugationStep {
                from,
                to,
                label: s.label.to_owned(),
                mechanical: false,
            });
        }
    }

    // Collapse empty vowel-harmony bridges into the immediately following labeled step
    // (e.g. `먹 → 먹어` + `먹어 → 먹었 (-았/었-)` becomes `먹 → 먹었 (-았/었-)`),
    // and drop redundant bare `-아/어` when `from == to` already shows the contraction.
    let mut clean: Vec<ConjugationStep> = Vec::with_capacity(forward.len());
    let mut i = 0;
    while i < forward.len() {
        if forward[i].mechanical && forward[i].label.is_empty() {
            if let Some(next) = forward.get(i + 1)
                && !next.mechanical
            {
                clean.push(ConjugationStep {
                    from: forward[i].from.clone(),
                    to: next.to.clone(),
                    label: next.label.clone(),
                    mechanical: false,
                });
                i += 2;
                continue;
            }
            // Standalone bare -아/어 bridge with no following labeled step.
            clean.push(ConjugationStep {
                from: forward[i].from.clone(),
                to: forward[i].to.clone(),
                label: "-아/어".to_owned(),
                mechanical: false,
            });
            i += 1;
            continue;
        }
        if forward[i].label == "-아/어" && forward[i].from == forward[i].to {
            i += 1;
            continue;
        }
        clean.push(forward[i].clone());
        i += 1;
    }

    (!clean.is_empty()).then_some(clean)
}

/// All distinct non-empty trace labels produced by the Korean deinflector rules.
#[cfg(test)]
pub(crate) fn all_rule_labels() -> Vec<&'static str> {
    let rules = rules();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in rules
        .by_last
        .values()
        .flat_map(|v| v.iter())
        .chain(rules.empty.iter())
    {
        if !r.label.is_empty() && seen.insert(r.label) {
            out.push(r.label);
        }
    }
    if seen.insert("stem") {
        out.push("stem");
    }
    out.sort_unstable();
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
    fn irregular_eu_forms_restore_the_dictionary_stem() {
        for (form, lemma, pos) in [
            ("저으니", "젓다", V),
            ("지으세요", "짓다", V),
            ("나으니까", "낫다", A),
            ("부연", "부옇다", A),
            ("뿌여면", "뿌옇다", A),
            ("설운", "섧다", A),
            ("설우니", "섧다", A),
            ("지으되", "짓다", V),
            ("도우되", "돕다", V),
            ("들으되", "듣다", V),
        ] {
            assert!(
                finds(form, lemma, pos),
                "{form} → {lemma}: {:?}",
                deinflect(form)
            );
        }
        assert!(!finds("가으니", "가다", V));
    }

    #[test]
    fn predicate_endings_check_pos_through_tense_and_auxiliaries() {
        for (form, lemma, pos) in [
            ("예쁜다", "예쁘다", A),
            ("예쁘는", "예쁘다", A),
            ("이는", "이다", I),
            ("아니라서", "아니다", V),
            ("먹에요", "먹다", V),
        ] {
            assert!(
                !finds(form, lemma, pos),
                "{form} → {lemma}: {:?}",
                deinflect(form)
            );
        }
        for (form, lemma, pos) in [
            ("맛있는지", "맛있다", A),
            ("재밌는", "재밌다", A),
            ("재밌는대요", "재밌다", A),
            ("막돼먹는", "막돼먹다", A),
            ("아니라서", "아니다", A),
            ("이요", "이다", I),
            ("예쁘다고", "예쁘다", A),
            ("먹었다고", "먹다", V),
            ("좋았자", "좋다", A),
            ("예뻐지는", "예쁘다", A),
        ] {
            assert!(
                finds(form, lemma, pos),
                "{form} → {lemma}: {:?}",
                deinflect(form)
            );
        }
    }

    #[test]
    fn phrases_fragments_and_older_endings() {
        for (form, lemma, pos) in [
            ("읽고는 한다", "읽다", V),
            ("울곤 했다", "울다", V),
            ("하실 거예요", "하다", V),
            ("먹었을 거야", "먹다", V),
            ("먹을락 말락", "먹다", V),
            ("걷느니만 못하니", "걷다", V),
            ("맛이 없으니까", "맛이 없다", A),
            ("쳐 주었다", "쳐 주다", V),
            ("닫", "닫다", V),
            ("이었었", "이다", I),
            ("봤겠", "보다", V),
            ("가시", "가다", V),
            ("날아예", "날아예다", V),
            ("이어야겠", "이다", I),
            ("막힘없이", "막힘없다", A),
            ("주마", "주다", V),
            ("먹으매", "먹다", V),
            ("먹으리다", "먹다", V),
            ("오옵소서", "오다", V),
            ("먹사옵디다", "먹다", V),
            ("먹으라구", "먹다", V),
            ("이랍니까", "이다", I),
        ] {
            assert!(
                finds(form, lemma, pos),
                "{form} → {lemma}: {:?}",
                deinflect(form)
            );
        }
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
    fn pre_1988_eupnida_endings() {
        for (surface, dict, flags) in [
            ("했읍니다", "하다", V | A),
            ("했읍니까", "하다", V | A),
            ("먹읍니다", "먹다", V),
            ("있읍니다", "있다", V | A),
            ("없읍니다", "없다", A),
            ("하겠읍니다", "하다", V | A),
            ("들읍니다", "듣다", V),
            ("먹읍디다", "먹다", V),
            ("먹읍디까", "먹다", V),
            ("먹읍죠", "먹다", V),
            ("먹읍지요", "먹다", V),
            ("먹읍네", "먹다", V),
        ] {
            assert!(
                finds(surface, dict, flags),
                "{surface} should deinflect to {dict}"
            );
        }
        // Vowel stem must not take -읍니다.
        assert!(!finds("가읍니다", "가다", V));

        let c = deinflect("했읍니다");
        let hit = c.iter().find(|c| c.text == "하다").unwrap();
        assert_eq!(hit.kind, CandidateKind::Normal);
        assert_eq!(hit.trace, vec!["-읍니다", "-았/었-"]);
    }

    #[test]
    fn archaic_ha_contractions_and_modern_endings() {
        // 1. Pre-1988 ㅂ-irregular -웁니다/-웁니까, -이였-/-되였-, literary -나니/-으옵-.
        for (surface, dict, flags) in [
            ("고마웁니다", "고맙다", A),
            ("고마웁니까", "고맙다", A),
            ("아름다웁니다", "아름답다", A),
            ("어려웁니다", "어렵다", A),
            ("추웁니다", "춥다", A),
            ("학생이였다", "학생이다", I),
            ("사람이였읍니다", "사람이다", I),
            ("아니였다", "아니다", A),
            ("되였다", "되다", V),
            ("되여서", "되다", V),
            ("가나니", "가다", V),
            ("가나니라", "가다", V),
            ("먹으옵고", "먹다", V),
            ("받으옵나이다", "받다", V),
        ] {
            let cands = deinflect(surface);
            assert!(
                cands
                    .iter()
                    .any(|c| c.text == dict && c.accepts(flags) && c.kind == CandidateKind::Normal),
                "{surface} should normally deinflect to {dict}; got {cands:?}"
            );
        }

        // 2. 하 contractions (제40항): Normal for safe endings/3+ syllables, Ambiguous for short/noun-colliding forms.
        for (surface, dict, expected_kind) in [
            ("단언컨대", "단언하다", CandidateKind::Normal),
            ("확신컨대", "확신하다", CandidateKind::Normal),
            ("성공코자", "성공하다", CandidateKind::Normal),
            ("생각터라", "생각하다", CandidateKind::Normal),
            ("생각건대", "생각하다", CandidateKind::Normal),
            ("가능케", "가능하다", CandidateKind::Normal),
            ("간편케", "간편하다", CandidateKind::Normal),
            ("분명타", "분명하다", CandidateKind::Normal),
            ("무심타", "무심하다", CandidateKind::Normal),
            ("편케", "편하다", CandidateKind::Ambiguous),
            ("강타", "강하다", CandidateKind::Ambiguous),
            ("간편치", "간편하다", CandidateKind::Ambiguous),
            ("편치", "편하다", CandidateKind::Ambiguous),
            ("예상치", "예상하다", CandidateKind::Ambiguous),
            ("정치", "정하다", CandidateKind::Ambiguous),
            ("생각지", "생각하다", CandidateKind::Ambiguous),
            ("익숙지", "익숙하다", CandidateKind::Ambiguous),
            ("연습지", "연습하다", CandidateKind::Ambiguous),
        ] {
            let cands = deinflect(surface);
            let hit = cands
                .iter()
                .find(|c| c.text == dict && c.accepts(V | A))
                .unwrap_or_else(|| panic!("{surface} should deinflect to {dict}; got {cands:?}"));
            assert_eq!(
                hit.kind, expected_kind,
                "{surface} → {dict} expected {expected_kind:?}, got {:?}",
                hit.kind
            );
        }
        // Voiceless 하-drop must not fire after vowels/sonorants (편지 ≠ 편하다).
        assert!(!finds("편지", "편하다", A));
        assert!(!finds("반지", "반하다", V));

        // 3. High-frequency modern endings: -기/-(으)ㅁ + particles, concessive -도,
        //    indirect -지 + particles, polite/contracted quotatives, unspaced -ㄹ텐데/-ㄹ거야.
        for (surface, dict, flags) in [
            ("하기를", "하다", V),
            ("하기가", "하다", V),
            ("하기는", "하다", V),
            ("하기도", "하다", V),
            ("하기만", "하다", V),
            ("하기에는", "하다", V),
            ("보기보다", "보다", V),
            ("했음을", "하다", V),
            ("있음을", "있다", A),
            ("없음에도", "없다", A),
            ("있음은", "있다", A),
            ("있음으로", "있다", A),
            ("삶을", "살다", V),
            ("있는데도", "있다", A),
            ("했는데도", "하다", V),
            ("좋은데도", "좋다", A),
            ("알면서도", "알다", V),
            ("웃으면서도", "웃다", V),
            ("하면서도", "하다", V),
            ("죽어서도", "죽다", V),
            ("해서는", "하다", V),
            ("되어서야", "되다", V),
            ("먹고서도", "먹다", V),
            ("자다가도", "자다", V),
            ("갔는지도", "가다", V),
            ("무엇인지도", "무엇이다", I),
            ("했는지는", "하다", V),
            ("할지는", "하다", V),
            ("가재요", "가다", V),
            ("먹재", "먹다", V),
            ("가냬요", "가다", V),
            ("먹었냬", "먹다", V),
            ("먹느냐고요", "먹다", V),
            ("좋으냐고요", "좋다", A),
            ("몰랐다고요", "모르다", V),
            ("간다고요", "가다", V),
            ("먹는다고요", "먹다", V),
            ("가지말라고요", "가지말다", V),
            ("가자고요", "가다", V),
            ("했다는데", "하다", V),
            ("간다는데요", "가다", V),
            ("먹는다잖아요", "먹다", V),
            ("좋다던데요", "좋다", A),
            ("좋으니까요", "좋다", A),
            ("그렇지만요", "그렇다", A),
            ("갈걸요", "가다", V),
            ("모르는걸요", "모르다", V),
            ("했을텐데", "하다", V),
            ("좋을텐데요", "좋다", A),
            ("할거야", "하다", V),
            ("할거예요", "하다", V),
            ("갈겁니다", "가다", V),
        ] {
            let cands = deinflect(surface);
            assert!(
                cands
                    .iter()
                    .any(|c| c.text == dict && c.accepts(flags) && c.kind == CandidateKind::Normal),
                "{surface} should normally deinflect to {dict}; got {cands:?}"
            );
        }
    }

    #[test]
    fn term_flags_parse() {
        assert_eq!(term_flags("v adj"), V | A);
        assert_eq!(term_flags(""), 0);
        assert_eq!(term_flags("n pn"), N | PN);
    }
}

#[cfg(test)]
mod timing {
    #[test]
    #[ignore = "timing only (run with --release)"]
    fn deinflect_prefixes_timing() {
        let probes = [
            "들어오는 어슴푸레한 빛이",
            "공부하셨겠습니다",
            "내려다볼 일이 뭐가",
            "확인할 수 있었다",
            "친하다고 하더라도",
        ];
        super::deinflect("먹었어요");
        let t = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..100 {
            for p in probes {
                let chars: Vec<char> = p.chars().collect();
                for len in 1..=chars.len() {
                    let w: String = chars[..len].iter().collect();
                    n += super::deinflect(&w).len();
                }
            }
        }
        eprintln!(
            "deinflect all prefixes: {:?} per probe, {} candidates per probe",
            t.elapsed() / 500,
            n / 500
        );
    }
}
