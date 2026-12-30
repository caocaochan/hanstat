//! Bundled general-language word lists, and the book-level clean-up of the
//! segmenter's invented tokens and productive non-word combinations.
//!
//! A statistical segmenter invents a "word" wherever it misplaces a boundary
//! (`他/妈凭/什么`, `木柯跑`, `時此刻`) or merges a productive combination that
//! no dictionary treats as a single vocabulary item (`二十三`, `七点`,
//! `轻轻地`, `住下来`, `脸上`, `这种`).
//!
//! Instead of trusting jieba's uncurated 349k-entry dictionary (two-thirds of
//! which are corpus noise, fragments like `小事化`/`不吭`/`一刹`, and random
//! numbers/combos), [`is_dictionary_word`] checks curated word lists:
//! * `data/normative-words.txt` (现代汉语规范词典, 现代汉语词典第7版,
//!   國語辭典簡編本) and `data/chengyu.txt` — always kept whole;
//! * `data/CEDICT-words.txt` and `data/extra-words.txt` (CC-CEDICT and
//!   新华成语大词典) — kept whole unless matched by a high-precision
//!   morphological combination rule ([`is_morphological_combo`]).
//!
//! For tokens outside the dictionary, [`resplit`] applies both [`glued`] (for
//! frequent names glued to neighbouring words) and a raw-text quality gate
//! (checking boundary freedom and internal dependency across all counts, not
//! only rare tokens) so genuine book-specific names and worldbuilding terms
//! stay whole while fragments (`脊肉`, `跳声`, `卡刷开`) and accidental
//! combinations (`波利道`, `淡淡道`, `笑边`) are split cleanly.

use crate::script;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

/// Minimum count for a token to be kept whole when no raw book text is
/// available for statistical checks (e.g. unit tests or per-block reader
/// clean-up backed by a saved profile), and for a name to seed [`glued`].
pub const KEEP_MIN: u32 = 5;

/// Longest piece tried when splitting a token.
const MAX_PIECE: usize = 8;

/// jieba's dictionary, built once: used only by `SegmenterKind::Jieba` and
/// word discovery (`discover.rs`), not by [`is_dictionary_word`] or [`resplit`].
pub fn jieba() -> &'static jieba_rs::Jieba {
    static JIEBA: OnceLock<jieba_rs::Jieba> = OnceLock::new();
    JIEBA.get_or_init(jieba_rs::Jieba::new)
}

fn list(src: &'static str) -> HashSet<&'static str> {
    src.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Authoritative modern dictionary headwords (现代汉语规范词典, 现代汉语词典
/// 第7版, 國語辭典簡編本), in Simplified, from `data/normative-words.txt`.
pub fn normative_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| list(include_str!("../../../data/normative-words.txt")))
}

/// CC-CEDICT's general-language common-noun headwords (that jieba's dictionary
/// lacks), from `data/CEDICT-words.txt` (built by examples/cedict_words.rs).
pub fn cedict_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| list(include_str!("../../../data/CEDICT-words.txt")))
}

/// Supplementary headwords of CC-CEDICT (including proper places, weekdays and
/// mixed-script words like `4S店`/`T恤`) and 新华成语大词典 that neither
/// `normative-words.txt`, `CEDICT-words.txt` nor `chengyu.txt` has.
/// Not used by word discovery: proper nouns would hide character names.
pub fn extra_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| list(include_str!("../../../data/extra-words.txt")))
}

/// Idioms of 4+ characters in Simplified, from `data/chengyu.txt`
/// (examples/headwords.rs), which is sorted.
pub fn chengyu() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut list: Vec<_> = include_str!("../../../data/chengyu.txt")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        // At once when it is sorted already.
        list.sort_unstable();
        list
    })
}

/// The idioms in `text` (Simplified) as byte ranges, from left to right: the
/// longest that starts at a place, and none that overlaps the one before.
pub fn idioms_in(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(rest) = text.get(at..).filter(|r| !r.is_empty()) {
            let start = at;
            if let Some(idiom) = idiom_at(rest) {
                at += idiom.len();
                return Some((start, at));
            }
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
        None
    })
}

/// The first two characters of an idiom as one number.
fn idiom_key(text: &str) -> Option<u64> {
    let mut chars = text.chars();
    Some((u64::from(chars.next()?) << 32) | u64::from(chars.next()?))
}

/// The longest idiom `text` begins with. Idioms with the same first two
/// characters stand together in the list, three on average. A search
/// automaton over all of them would take a second to build on an e-reader.
fn idiom_at(text: &str) -> Option<&'static str> {
    static GROUPS: OnceLock<HashMap<u64, (u32, u32), BuildHasherDefault<KeyHasher>>> =
        OnceLock::new();
    let groups = GROUPS.get_or_init(|| {
        let mut groups = HashMap::with_capacity_and_hasher(32_768, Default::default());
        for (i, idiom) in (0u32..).zip(chengyu()) {
            if let Some(key) = idiom_key(idiom) {
                groups.entry(key).or_insert((i, i)).1 = i;
            }
        }
        groups
    });
    let &(first, last) = groups.get(&idiom_key(text)?)?;
    // A longer one comes after the one it begins with.
    chengyu()[first as usize..=last as usize]
        .iter()
        .rev()
        .find(|idiom| text.starts_with(**idiom))
        .copied()
}

/// For the keys of [`idiom_at`], looked up at every character of a book.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, key: u64) {
        let mixed = (self.0 ^ key).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = mixed ^ (mixed >> 32);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

fn chengyu_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| list(include_str!("../../../data/chengyu.txt")))
}

/// True if `s` (Simplified) is in the authoritative normative dictionaries or
/// the idiom list (never split by morphological combination rules).
fn is_normative_simplified(s: &str) -> bool {
    normative_words().contains(s) || chengyu_set().contains(s)
}

/// True if `w` (or its Simplified form `s`) is in any of the curated bundled
/// dictionaries (before applying [`is_morphological_combo`]).
fn in_supplementary(w: &str, s: &str) -> bool {
    cedict_words().contains(s)
        || extra_words().contains(s)
        || (s != w && (cedict_words().contains(w) || extra_words().contains(w)))
}

/// A word of the general language, in either script: normative dictionaries
/// and idioms always count; supplementary CC-CEDICT entries count unless they
/// are transparent productive combinations ([`is_morphological_combo`]).
pub fn is_dictionary_word(w: &str) -> bool {
    let s = script::fold_t2s(w);
    if is_normative_simplified(&s) || (s != w && is_normative_simplified(w)) {
        return true;
    }
    in_supplementary(w, &s) && !is_morphological_combo(&s)
}

// ---------------------------------------------------------------------------
// Tier 2: High-precision productive morphological combination detection
// ---------------------------------------------------------------------------

const NUM_STRICT: &str = "零〇一二两三四五六七八九十百千万亿";
const NUM_ALL: &str = "零〇一二两三四五六七八九十百千万亿半几多第初来余";
const NUM_UNIT_1: &str = "年月日时分秒点刻号楼班区级层步米里寸尺斤两克吨元块钱成倍半";
const CLF_1: &str = "个只条张片把块口声眼句步天日年月日时分秒点刻周岁代层楼排座栋间户家位名人群双对副套组批堆群阵股道抹丝缕盏杯碗盘瓶桶盒箱袋包捆卷本册页篇章节回遍次趟番场顿餐刀剑枪箭拳脚掌针线粒颗朵株棵根枝叶瓣滴团号班区级米里寸尺斤克吨元块钱成倍";

const DIR_SUFFIXES: &[&str] = &[
    "起来", "下来", "出来", "进去", "进来", "出去", "过来", "过去", "上去", "下去", "回来", "回去",
];
const POT_SUFFIXES: &[&str] = &[
    "不了", "不得", "不住", "不起", "不到", "不出", "不动", "不下", "不上", "不开", "不清", "不明",
    "不懂", "不完", "不过", "不掉", "不来", "不去",
];

/// Surface/body/furniture/location nouns that productively take `上` as a
/// locative (`脸上`, `桌上`, `手上`, `肩上`), avoiding `V + 上` (`考上`, `闭上`).
const LOC_SHANG_PREFIX: &str = "脸桌床地手嘴肩头颈背腰腿脚膝臂胸腹额眉唇颊车船马路街道桥墙壁门窗楼房屋院殿亭台坛席座椅凳板纸书画衣袍袖襟靴伞刀剑枪枝树山坡崖岸水河海冰雪草泥沙土场会网班课朝堂";
/// Spatial/body/container nouns that take `中` as a locative (`心中`, `眼中`, `袖中`),
/// avoiding place names (`台中`), surnames (`田中`) and `V + 中` (`射中`, `说中`).
const LOC_ZHONG_PREFIX: &str = "心眼胸手怀袖口城林屋院殿房宫馆塔水火雪雨雾烟风尘沙土泥梦暗影";
const LOC_BIAN_PREFIX: &str = "床江海湖河溪水岸山路街桥墙门窗桌椅炉裙衣袖耳鬓颊嘴手身";
const LOC_QIANHOU_PREFIX: &str = "胸门屋窗床桌台阵饭酒婚产战";
const LOC_JIAN_PREFIX: &str = "眉腰胯指颈额鼻喉林山云花";

/// True if `ws` (Simplified, NOT in normative dictionaries or `chengyu`) is a
/// transparent productive combination that a reader would not treat as a single
/// vocabulary item: numerals/dates/times/quantifiers, `AA/ABB/AABB + 的/地`,
/// `V + directional/potential`, `N + locative`, or demonstrative/quantifier/degree
/// prefix combinations.
pub fn is_morphological_combo(ws: &str) -> bool {
    let cs: Vec<char> = ws.chars().collect();
    let n = cs.len();
    if n < 2 || !cs.iter().all(|&c| crate::chars::is_han(c)) {
        return false;
    }
    if is_num_combo(&cs) {
        return true;
    }
    // M2: AA/ABB/AABB + 的/地 (never matches place nouns like 居住地/出生地).
    if (n == 3 && matches!(cs[2], '的' | '地') && cs[0] == cs[1])
        || (n == 4 && matches!(cs[3], '的' | '地') && cs[1] == cs[2])
        || (n == 5 && matches!(cs[4], '的' | '地') && cs[0] == cs[1] && cs[2] == cs[3])
    {
        return true;
    }
    // M3a: 3-char V + dir/pot (住下来, 吃下去, 跟不上, 看不到) or 4-char V(2) + dir/不了
    // (停顿下来, 清醒过来, 控制不了). Avoids 4-char idioms like 模糊不清/倒地不起.
    if n == 3
        && ws != "接下来"
        && (DIR_SUFFIXES.iter().any(|s| ws.ends_with(s))
            || POT_SUFFIXES.iter().any(|s| ws.ends_with(s)))
    {
        return true;
    }
    if n == 4 && (DIR_SUFFIXES.iter().any(|s| ws.ends_with(s)) || ws.ends_with("不了")) {
        return true;
    }
    // M4: 2-char N + locative (guarded per suffix so place names & V+上/中 stay whole).
    if n == 2 {
        let (a, b) = (cs[0], cs[1]);
        let is_loc = match b {
            '上' => LOC_SHANG_PREFIX.contains(a),
            '里' => !matches!(
                a,
                '万' | '千' | '百' | '十' | '一' | '二' | '三' | '五' | '里'
            ),
            '中' => LOC_ZHONG_PREFIX.contains(a),
            '外' => !matches!(
                a,
                '红' | '体' | '紫' | '意' | '另' | '此' | '之' | '格' | '分'
            ),
            '边' | '旁' => LOC_BIAN_PREFIX.contains(a),
            '前' | '后' => LOC_QIANHOU_PREFIX.contains(a),
            '间' => LOC_JIAN_PREFIX.contains(a),
            _ => false,
        };
        if is_loc {
            return true;
        }
    }
    // M5: Unambiguous 2-char demonstrative / quantifier / degree-adverb combos.
    if n == 2 {
        let (a, b) = (cs[0], cs[1]);
        let is_func = match a {
            '这' => "种位天次个笔话块身样家事人里边些".contains(b),
            '那' => "种位天次个笔话块身样家事人里边些场晚日阵".contains(b),
            '哪' => "种位天次个些里边".contains(b),
            '每' => "个人周年日月次天回位种家".contains(b),
            '各' => "人国类种位家方处项".contains(b),
            '某' => "种事地处人位个天年日".contains(b),
            '很' => "多快少大高长好重轻远近早晚久难冷热".contains(b),
            '更' => "是多快少大高长好重轻远近早晚难".contains(b),
            '最' => "先多少新高低贵早大小好坏快慢长短远近重轻强弱".contains(b),
            '太' => "多少晚早过".contains(b),
            '颇' => b == '为',
            '略' => matches!(b, '带' | '作' | '显' | '微'),
            '稍' => matches!(b, '早' | '晚' | '后' | '大' | '小' | '长' | '短'),
            '没' => b == '法',
            _ => false,
        };
        if is_func {
            return true;
        }
    }
    false
}

fn is_num_combo(cs: &[char]) -> bool {
    let n = cs.len();
    // Pure numeral / ordinal / approximate expression (二十, 三百六十, 第二, 十几, 两三).
    if cs.iter().all(|&c| NUM_ALL.contains(c)) && cs.iter().any(|&c| NUM_STRICT.contains(c)) {
        return true;
    }
    // Strict numeral prefix + date/time/unit suffix (一九三一年, 二十九年, 七点, 二楼, 五月).
    // Excludes `半` here so names like `半月` are not treated as date expressions.
    let num_end = cs
        .iter()
        .position(|&c| !(NUM_STRICT.contains(c) || matches!(c, '几' | '第' | '初')))
        .unwrap_or(n);
    if num_end > 0 && num_end < n {
        let rest = &cs[num_end..];
        let rest_str: String = rest.iter().collect();
        if rest.iter().all(|&c| NUM_UNIT_1.contains(c)) {
            return true;
        }
        if matches!(
            rest_str.as_str(),
            "年级" | "点半" | "点钟" | "分钟" | "秒钟" | "个人" | "件事" | "句话" | "辈子"
        ) {
            return true;
        }
        if let Some(after) = rest_str.strip_prefix("分之")
            && after.chars().all(|c| NUM_STRICT.contains(c))
        {
            return true;
        }
    }
    // Numeral + XX reduplication (一个个, 一声声, 一幅幅, 一阵阵).
    if n >= 3
        && cs[n - 1] == cs[n - 2]
        && cs[..n - 2]
            .iter()
            .all(|&c| NUM_STRICT.contains(c) || matches!(c, '半' | '几'))
    {
        return true;
    }
    // 2-char numeral + classifier (一个, 一把, 一刀, 一勺, 半杯, 两口).
    if n == 2
        && (NUM_STRICT.contains(cs[0]) || matches!(cs[0], '半' | '几'))
        && CLF_1.contains(cs[1])
        && !(cs[0] == '半' && cs[1] == '月')
    {
        return true;
    }
    // 3+ char strict numeral + single classifier/noun (十三个, 三百人, 十三话).
    if n >= 3
        && cs[..n - 1].iter().all(|&c| NUM_STRICT.contains(c))
        && (CLF_1.contains(cs[n - 1]) || matches!(cs[n - 1], '话' | '人' | '岁'))
    {
        return true;
    }
    false
}

// ---------------------------------------------------------------------------
// OOV quality gate & glued-name splitting
// ---------------------------------------------------------------------------

/// A rare unknown token that occurs at least this often in the text…
const NAME_MIN_TEXT: u32 = 2;
/// …and whose parts occur mostly inside it is taken for a name and kept whole:
/// min over its split points of f(token) / min(f(left), f(right)).
const NAME_MIN_DEPENDENCY: f64 = 0.6;
/// Frequent (`>= KEEP_MIN`) unknown tokens still require at least this internal
/// dependency to be kept as a book term/name instead of an accidental combo.
const FREQ_OOV_MIN_DEPENDENCY: f64 = 0.20;
/// If at least this share of an OOV token's occurrences sit next to the same
/// non-particle content character, it is a fragment of a longer string (`脊肉`
/// after `里`, `跳声` after `心`, `萧驰` before `野`).
const FRAG_MAX_NEIGHBOR_SHARE: f64 = 0.75;

/// Particles/function characters and pronouns that never start or end a real OOV name/term.
const OOV_EDGE_STOP: &str =
    "的了着著地得过吗呢吧啊呀么嘛哦是在和与就都也又还很被把将从向对给让跟这那些个为我你他她它咱您";
/// Common particles/dialogue verbs ignored when testing if one neighbour makes
/// a token look like a fragment (so `慌不迭` always before `地` stays whole).
const FRAG_IGNORE: &str = "的了着著地得过吗呢吧啊呀么嘛哦是在和与就都也又还很被把将从向对给让跟这那些个为道说问笑看听来去一不没有";

/// A name the book glues to at least this many different words is glue-prone
/// (谢怜 to 331, against 5 for 乌庸, whose 乌庸人 and 乌庸语 are terms): see
/// [`glued`]. Measured on 64 novels: from 12 up nearly every token is an
/// error; from 8 to 12 real compounds (巫人语, 慕家人) begin to appear.
const GLUE_MIN_FAMILY: u32 = 12;
/// …and a token of it is an error when the name alone is at least this many
/// times as frequent (玄铁 94 does not split 玄铁营 279).
const GLUE_MIN_RATIO: u32 = 4;

/// The unknown tokens that are a frequent name glued to another word, and that
/// name: 谢怜笑 → 谢怜, 见霍无咎 → 霍无咎. Unlike a term of the book, however
/// frequent, the name is glued to a great many different words.
///
/// A name is an unknown token of 2+ characters; what it is glued to is a
/// dictionary word or a single character, on either side. Left whole are forms
/// of a name (小展昭), and those whose rest rarely stands alone: a surname
/// (孔鸿俊), or the end of a longer name that is itself glued to many words
/// (安菲尔, next to 安菲).
fn glued<'a>(
    counts: &'a HashMap<String, u32>,
    protected: &HashSet<String>,
) -> HashMap<&'a str, &'a str> {
    let unknown = |w: &str| !is_dictionary_word(w);
    // (name, the name comes first) → how many different words it is glued to
    let mut family: HashMap<(&str, bool), u32> = HashMap::new();
    // (token, its name, the name comes first)
    let mut found: Vec<(&str, &str, bool)> = Vec::new();
    for w in counts.keys() {
        let at: Vec<usize> = w.char_indices().map(|(i, _)| i).chain([w.len()]).collect();
        let n = at.len() - 1;
        if n < 3 || !w.chars().all(crate::chars::is_han) {
            continue;
        }
        let first = found.len();
        for (i, &cut) in at.iter().enumerate().take(n).skip(1) {
            let (a, b) = w.split_at(cut);
            for (name, len, rest, rest_len, leads) in
                [(a, i, b, n - i, true), (b, n - i, a, i, false)]
            {
                if len >= 2
                    && counts.get(name).is_some_and(|&c| c >= KEEP_MIN)
                    && (rest_len == 1 || !unknown(rest))
                    && unknown(name)
                {
                    found.push((w, name, leads));
                }
            }
        }
        if found.len() > first && (!unknown(w) || protected.contains(&script::fold_t2s(w))) {
            found.truncate(first);
        }
        for &(_, name, leads) in &found[first..] {
            *family.entry((name, leads)).or_default() += 1;
        }
    }
    let mut out: HashMap<&str, &str> = HashMap::new();
    for (w, name, leads) in found {
        let rest = if leads {
            &w[name.len()..]
        } else {
            &w[..w.len() - name.len()]
        };
        let n = counts[w];
        let longer_name = counts.get(rest).is_none_or(|&c| c < n)
            && (!leads
                || family
                    .get(&(w, true))
                    .is_some_and(|&f| f >= GLUE_MIN_FAMILY));
        if longer_name
            || (!leads && matches!(rest, "小" | "老" | "阿"))
            || family[&(name, leads)] < GLUE_MIN_FAMILY
            || counts[name] < GLUE_MIN_RATIO.saturating_mul(n)
        {
            continue;
        }
        // Of several, the most frequent name (沈逆/不知, not 沈逆不/知).
        let e = out.entry(w).or_insert(name);
        if (counts[name], name) > (counts[*e], *e) {
            *e = name;
        }
    }
    out
}

/// How to split again a book's invented tokens ([`resplit`]).
#[derive(Default)]
pub struct Resplit {
    /// Token → its pieces.
    pub pieces: HashMap<String, Vec<String>>,
    /// Token of [`KEEP_MIN`] occurrences or more → the name it is glued to
    /// ([`glued`]).
    pub frequent_glued: HashMap<String, String>,
}

/// [`resplit`]'s pieces alone.
pub fn resplit_map(
    counts: &HashMap<String, u32>,
    protected: &[String],
    text: &[String],
) -> HashMap<String, Vec<String>> {
    resplit(counts, protected, text).pieces
}

/// How to split again the tokens a book's segmentation invented (see the
/// module docs): non-dictionary fragments and accidental combinations across
/// all counts, plus frequent names glued to another word.
///
/// `counts` are the book's token counts (all sections); `protected` words (the
/// user dictionary, auto-discovered names, known words; any script) are never
/// split and may be pieces; `text` is the book's (normalised) text, in which
/// OOV tokens are checked for boundary freedom and internal dependency. When
/// `text` is empty (unit tests or per-block reader clean-up backed by a saved
/// profile), tokens with `count >= KEEP_MIN` are kept whole unless caught by
/// [`glued`]. Only all-Han tokens of 2+ characters are split.
pub fn resplit(counts: &HashMap<String, u32>, protected: &[String], text: &[String]) -> Resplit {
    let mut protected: HashSet<String> = protected.iter().map(|w| script::fold_t2s(w)).collect();
    let is_oov_han = |w: &str| {
        w.chars().nth(1).is_some()
            && w.chars().all(crate::chars::is_han)
            && !is_dictionary_word(w)
            && !protected.contains(&script::fold_t2s(w))
    };
    let glued = glued(counts, &protected);

    // Determine which non-glued OOV tokens to keep vs split.
    let (to_split, kept_oov): (Vec<&str>, HashSet<&str>) = if text.is_empty() {
        let split_cands: Vec<&str> = counts
            .iter()
            .filter(|(w, n)| !glued.contains_key(w.as_str()) && **n < KEEP_MIN && is_oov_han(w))
            .map(|(w, _)| w.as_str())
            .collect();
        (split_cands, HashSet::new())
    } else {
        let all_oov: Vec<&str> = counts
            .keys()
            .filter(|w| !glued.contains_key(w.as_str()) && is_oov_han(w))
            .map(String::as_str)
            .collect();
        let kept = keep_oov_tokens(&all_oov, counts, text);
        let split_cands = all_oov.into_iter().filter(|w| !kept.contains(*w)).collect();
        (split_cands, kept)
    };

    protected.extend(kept_oov.iter().map(|w| script::fold_t2s(w)));
    let split_set: HashSet<&str> = to_split
        .iter()
        .copied()
        .chain(glued.keys().copied())
        .collect();

    // Score of a piece, or None if it can't be one. Splits with fewer pieces win;
    // among those, book-frequent terms and normative words win over supplementary
    // entries and single characters.
    let score = |p: &str| -> Option<f64> {
        let s = script::fold_t2s(p);
        let book_n = counts.get(p).copied().unwrap_or(0);
        if book_n >= KEEP_MIN && !split_set.contains(p) {
            return Some(3.0 + (book_n as f64 + 1.0).ln());
        }
        if is_normative_simplified(&s) || (s != p && is_normative_simplified(p)) {
            return Some(2.0 + (book_n as f64 + 1.0).ln() * 0.5);
        }
        if is_dictionary_word(p) || protected.contains(&s) {
            return Some(1.0 + (book_n as f64 + 1.0).ln() * 0.5);
        }
        (p.chars().count() == 1).then_some(0.0)
    };

    let pieces = to_split
        .into_iter()
        .map(|w| (w.to_owned(), split(w, &score)))
        .chain(glued.keys().map(|w| (w.to_string(), cut_glued(w, &glued))))
        .collect();
    let frequent_glued = glued
        .iter()
        .filter(|(w, _)| counts[**w] >= KEEP_MIN)
        .map(|(w, name)| {
            let mut name = *name;
            while let Some(inner) = glued.get(name) {
                name = inner;
            }
            (w.to_string(), name.to_string())
        })
        .collect();
    Resplit {
        pieces,
        frequent_glued,
    }
}

/// True if `s` (Simplified) contains a 3+ char dictionary word strictly inside it
/// (e.g. `张血淋淋` contains `血淋淋`).
fn contains_strict_3char_dict(s: &str) -> bool {
    let offs: Vec<usize> = s.char_indices().map(|(i, _)| i).chain([s.len()]).collect();
    let n = offs.len() - 1;
    if n < 4 {
        return false;
    }
    for i in 0..n {
        for j in (i + 3)..=n {
            if i == 0 && j == n {
                continue;
            }
            let sub = &s[offs[i]..offs[j]];
            if is_normative_simplified(sub) || in_supplementary(sub, sub) {
                return true;
            }
        }
    }
    false
}

/// Filter `candidates` (all non-dictionary Han tokens of 2+ chars) down to those
/// that behave like genuine book-specific names or terms in `text`.
fn keep_oov_tokens<'a>(
    candidates: &[&'a str],
    counts: &HashMap<String, u32>,
    text: &[String],
) -> HashSet<&'a str> {
    // Cheap pre-filter before building the Aho-Corasick automaton:
    // drop length > 4, edge-stop start/end, and rare tokens wrapping a 3+ char word.
    let eligible: Vec<&'a str> = candidates
        .iter()
        .copied()
        .filter(|w| {
            let s = script::fold_t2s(w);
            let mut cs = s.chars();
            let first = cs.next().unwrap();
            let last = cs.next_back().unwrap_or(first);
            let len = s.chars().count();
            if len > 4 || OOV_EDGE_STOP.contains(first) || OOV_EDGE_STOP.contains(last) {
                return false;
            }
            let cnt = counts.get(*w).copied().unwrap_or(0);
            cnt >= KEEP_MIN || !contains_strict_3char_dict(&s)
        })
        .collect();
    if eligible.is_empty() {
        return HashSet::new();
    }

    // Index each eligible candidate and all its prefixes and suffixes.
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut is_cand: Vec<bool> = Vec::new();
    let mut add = |p: &'a str, cand: bool| -> usize {
        if let Some(&i) = index.get(p) {
            is_cand[i] |= cand;
            return i;
        }
        let i = index.len();
        index.insert(p, i);
        is_cand.push(cand);
        i
    };
    for &w in &eligible {
        add(w, true);
        let offs: Vec<usize> = w.char_indices().map(|(i, _)| i).chain([w.len()]).collect();
        for &o in &offs[1..offs.len() - 1] {
            add(&w[..o], false);
            add(&w[o..], false);
        }
    }
    let n_pats = index.len();
    let mut pats: Vec<&str> = vec![""; n_pats];
    for (&p, &i) in &index {
        pats[i] = p;
    }
    // Map full pattern index -> compact candidate slot (only candidates track neighbours).
    let mut cand_slot: Vec<usize> = vec![usize::MAX; n_pats];
    let mut n_cands = 0usize;
    for (i, &c) in is_cand.iter().enumerate() {
        if c {
            cand_slot[i] = n_cands;
            n_cands += 1;
        }
    }

    let ac = aho_corasick::AhoCorasick::new(&pats).expect("oov patterns");
    let (f, neigh) = text
        .par_chunks(256)
        .fold(
            || {
                (
                    vec![0u32; n_pats],
                    vec![(NeighborStats::default(), NeighborStats::default()); n_cands],
                )
            },
            |(mut f, mut neigh), chunk| {
                for t in chunk {
                    for m in ac.find_overlapping_iter(t) {
                        let i = m.pattern().as_usize();
                        f[i] += 1;
                        let slot = cand_slot[i];
                        if slot != usize::MAX {
                            neigh[slot].0.see(t[..m.start()].chars().next_back());
                            neigh[slot].1.see(t[m.end()..].chars().next());
                        }
                    }
                }
                (f, neigh)
            },
        )
        .reduce(
            || {
                (
                    vec![0u32; n_pats],
                    vec![(NeighborStats::default(), NeighborStats::default()); n_cands],
                )
            },
            |(mut f1, mut n1), (f2, n2)| {
                for i in 0..n_pats {
                    f1[i] += f2[i];
                }
                for (dst, src) in n1.iter_mut().zip(n2) {
                    dst.0.merge(src.0);
                    dst.1.merge(src.1);
                }
                (f1, n1)
            },
        );

    // Count how often each eligible rare candidate occurs strictly inside a
    // longer token already produced by the book (`鹅毛大` inside `鹅毛大雪`,
    // `幸灾乐` inside `幸灾乐祸`, `不驯` inside `桀骜不驯`), so raw-text hits
    // from the longer word cannot inflate a fragment into a "recurring name".
    let eligible_rare: HashSet<&str> = eligible
        .iter()
        .copied()
        .filter(|w| counts.get(*w).copied().unwrap_or(0) < KEEP_MIN)
        .collect();
    let mut inside_longer: HashMap<&str, u32> = HashMap::new();
    if !eligible_rare.is_empty() {
        for (longer, &cnt) in counts {
            if !longer.chars().all(crate::chars::is_han) {
                continue;
            }
            let offs: Vec<usize> = longer
                .char_indices()
                .map(|(i, _)| i)
                .chain([longer.len()])
                .collect();
            let n = offs.len() - 1;
            if n < 3 {
                continue;
            }
            for len in 2..=4.min(n - 1) {
                for i in 0..=n - len {
                    let sub = &longer[offs[i]..offs[i + len]];
                    if let Some(&key) = eligible_rare.get(sub) {
                        *inside_longer.entry(key).or_default() += cnt;
                    }
                }
            }
        }
    }

    let count = |p: &str| f[index[p]];
    eligible
        .into_iter()
        .filter(|&w| {
            let n = count(w);
            if n == 0 {
                return false;
            }
            let ws = script::fold_t2s(w);
            // Morphological combinations (二十三, 十三话, 两万三千, 停顿下来,
            // 轻轻地, 脸上) are always split regardless of internal dependency.
            if is_morphological_combo(&ws) {
                return false;
            }
            let slot = cand_slot[index[w]];
            let (l, r) = &neigh[slot];
            let l_max = l.max_content_share(n);
            let r_max = r.max_content_share(n);
            let is_frag = l_max >= FRAG_MAX_NEIGHBOR_SHARE || r_max >= FRAG_MAX_NEIGHBOR_SHARE;
            if is_frag {
                return false;
            }
            let mut cs = w.chars();
            let first = cs.next().unwrap();
            let second = cs.next().unwrap();
            let dep = if cs.next().is_none() && first == second {
                // Reduplication AA (e.g. 貓貓, 莉莉): max possible f(AA)/f(A) is 0.5.
                (2.0 * n as f64 / count(&w[..first.len_utf8()]).max(1) as f64).min(1.0)
            } else {
                w.char_indices()
                    .skip(1)
                    .map(|(o, _)| {
                        let parts = count(&w[..o]).min(count(&w[o..])).max(1);
                        n as f64 / parts as f64
                    })
                    .fold(f64::INFINITY, f64::min)
            };
            let tok_cnt = counts.get(w).copied().unwrap_or(0);
            if tok_cnt >= KEEP_MIN {
                dep >= FREQ_OOV_MIN_DEPENDENCY
            } else {
                let standalone_n = n.saturating_sub(inside_longer.get(w).copied().unwrap_or(0));
                standalone_n >= NAME_MIN_TEXT
                    && (tok_cnt >= 2 || standalone_n >= 3)
                    && dep >= NAME_MIN_DEPENDENCY
                    && l.distinct() >= 2
                    && r.distinct() >= 2
            }
        })
        .collect()
}

/// Neighbour character distribution on one side of an OOV candidate.
/// Tracks both Han and ASCII alphanumeric neighbours (so `ID卡刷开` sees `'D'`
/// repeatedly on the left instead of treating it as a free edge), while
/// ignoring grammatical particles when checking for fragment domination.
#[derive(Default, Clone)]
struct NeighborStats {
    chars: HashMap<char, u32>,
    edges: u32,
}

impl NeighborStats {
    fn see(&mut self, c: Option<char>) {
        match c {
            Some(ch) if crate::chars::is_han(ch) || ch.is_ascii_alphanumeric() => {
                *self.chars.entry(ch).or_default() += 1;
            }
            _ => {
                self.edges += 1;
            }
        }
    }

    fn merge(&mut self, other: NeighborStats) {
        self.edges += other.edges;
        for (c, n) in other.chars {
            *self.chars.entry(c).or_default() += n;
        }
    }

    /// Each run edge (punctuation / paragraph boundary) counts as its own
    /// distinct neighbour; non-edge chars count once per distinct character.
    fn distinct(&self) -> u32 {
        self.chars.len() as u32 + self.edges
    }

    /// Share of occurrences adjacent to the single most common non-particle
    /// content character.
    fn max_content_share(&self, total: u32) -> f64 {
        if total == 0 {
            return 0.0;
        }
        let max_c = self
            .chars
            .iter()
            .filter(|&(&ch, _)| {
                let s = script::TABLES.t2s.get(&ch).copied().unwrap_or(ch);
                !FRAG_IGNORE.contains(s)
            })
            .map(|(_, &n)| n)
            .max()
            .unwrap_or(0);
        max_c as f64 / total as f64
    }
}

/// Split `w` into the fewest pieces `score` accepts (never `w` itself), the
/// highest total score breaking ties. Single characters are always accepted by
/// the caller, so a split always exists.
fn split(w: &str, score: &dyn Fn(&str) -> Option<f64>) -> Vec<String> {
    let offs: Vec<usize> = w.char_indices().map(|(i, _)| i).chain([w.len()]).collect();
    let n = offs.len() - 1;
    // best[i] = (pieces, score, start of the last piece) for the prefix of i chars
    let mut best: Vec<(usize, f64, usize)> = vec![(usize::MAX, 0.0, 0); n + 1];
    best[0] = (0, 0.0, 0);
    for i in 1..=n {
        for j in i.saturating_sub(MAX_PIECE)..i {
            if best[j].0 == usize::MAX || (j == 0 && i == n) {
                continue;
            }
            let Some(v) = score(&w[offs[j]..offs[i]]) else {
                continue;
            };
            let cand = (best[j].0 + 1, best[j].1 + v);
            if cand.0 < best[i].0 || (cand.0 == best[i].0 && cand.1 > best[i].1) {
                best[i] = (cand.0, cand.1, j);
            }
        }
    }
    let mut out = Vec::new();
    let mut i = n;
    while i > 0 {
        let j = best[i].2;
        out.push(w[offs[j]..offs[i]].to_owned());
        i = j;
    }
    out.reverse();
    out
}

/// The pieces of a glued token: cut beside its name, and the name cut again if
/// it is glued itself (见霍无咎/神色 → 见/霍无咎/神色).
fn cut_glued(w: &str, glued: &HashMap<&str, &str>) -> Vec<String> {
    let Some(&name) = glued.get(w) else {
        return vec![w.to_owned()];
    };
    let mut out = cut_glued(name, glued);
    if let Some(rest) = w.strip_prefix(name) {
        out.push(rest.to_owned());
    } else if let Some(rest) = w.strip_suffix(name) {
        out.insert(0, rest.to_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(v: &[(&str, u32)]) -> HashMap<String, u32> {
        v.iter().map(|(w, n)| (w.to_string(), *n)).collect()
    }

    /// Same matches as the search automaton this replaced.
    #[test]
    fn idioms_are_found_leftmost_longest() {
        let automaton = aho_corasick::AhoCorasick::builder()
            .match_kind(aho_corasick::MatchKind::LeftmostLongest)
            .build(chengyu())
            .unwrap();
        let check = |text: &str| {
            let want: Vec<_> = automaton
                .find_iter(text)
                .map(|m| (m.start(), m.end()))
                .collect();
            assert_eq!(idioms_in(text).collect::<Vec<_>>(), want, "{text}");
            want.len()
        };
        assert_eq!(check(""), 0);
        assert_eq!(check("若"), 0);
        assert_eq!(check("他若有所思，A若有所思b若有所"), 2);
        // Pieces of idioms run into each other: false starts, overlaps, longer ones over shorter ones.
        let list = chengyu();
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let mut found = 0;
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..4 {
                let idiom = list[next(list.len())];
                let n = idiom.chars().count();
                let from = next(3).saturating_sub(1);
                text.extend(idiom.chars().skip(from).take(n - next(2)));
            }
            found += check(&text);
        }
        assert!(found > 20_000);
        for pair in list.windows(2).step_by(7) {
            check(&pair.concat());
        }
    }

    #[test]
    #[ignore = "timing"]
    fn idiom_index_speed() {
        let text = chengyu()
            .iter()
            .rev()
            .step_by(3)
            .fold(String::new(), |t, w| t + "他说" + w);
        let t = std::time::Instant::now();
        let first = idioms_in("若有所思").count();
        let built = t.elapsed();
        let t = std::time::Instant::now();
        let ours = idioms_in(&text).count();
        let scanned = t.elapsed();
        let t = std::time::Instant::now();
        let ac = aho_corasick::AhoCorasick::builder()
            .match_kind(aho_corasick::MatchKind::LeftmostLongest)
            .build(chengyu())
            .unwrap();
        let ac_built = t.elapsed();
        let t = std::time::Instant::now();
        let theirs = ac.find_iter(&text).count();
        println!(
            "{first} index {built:?}, scan {} chars {scanned:?} ({ours}); automaton {ac_built:?}, scan {:?} ({theirs}), {} KB",
            text.chars().count(),
            t.elapsed(),
            ac.memory_usage() / 1024
        );
    }

    #[test]
    fn lists_load() {
        assert!(chengyu().len() > 50_000);
        assert!(chengyu().is_sorted());
        assert!(chengyu_set().contains("若有所思"));
        assert!(normative_words().len() > 75_000);
        assert!(extra_words().len() > 25_000);
        assert!(is_dictionary_word("若有所思"));
        assert!(is_dictionary_word("聲嘶力竭")); // Traditional
        assert!(is_dictionary_word("美国")); // proper place in CC-CEDICT
        assert!(is_dictionary_word("星期五")); // weekday in CC-CEDICT
        assert!(is_dictionary_word("AA制")); // mixed-script
        assert!(is_dictionary_word("4S店")); // mixed-script
        assert!(!is_dictionary_word("木柯跑"));
        // jieba-only fragments are no longer whitelisted.
        for frag in ["小事化", "不吭", "一刹", "一展", "中物", "支箭", "顾虑到"] {
            assert!(!is_dictionary_word(frag), "{frag}");
        }
    }

    #[test]
    fn morphological_combos_split_while_normative_words_stay() {
        // Productive non-normative combinations are rejected by is_dictionary_word.
        for combo in [
            "二十三",
            "一百四十",
            "一九三一年",
            "第二",
            "七点",
            "二楼",
            "三年级",
            "一个",
            "一个个",
            "轻轻地",
            "缓缓地",
            "沉甸甸地",
            "住下来",
            "吃下去",
            "停顿下来",
            "跟不上",
            "脸上",
            "桌上",
            "嘴里",
            "胸前",
            "袖中",
            "这种",
            "那种",
            "很多",
            "很快",
            "每个",
            "每年",
        ] {
            assert!(!is_dictionary_word(combo), "should split: {combo}");
        }
        // Authoritative normative words and protected exceptions stay whole.
        for keep in [
            "第一",
            "一点",
            "十分",
            "一起",
            "一般",
            "一下",
            "心里",
            "身上",
            "时间",
            "房间",
            "之前",
            "之后",
            "忍不住",
            "对不起",
            "受不了",
            "没有",
            "这个",
            "那个",
            "已经",
            "居住地",
            "出生地",
            "台中",
            "考上",
            "射中",
            "红外",
            "蜂后",
            "某某",
            "没准",
            "还书",
            "别克",
            "模糊不清",
            "接下来",
        ] {
            assert!(is_dictionary_word(keep), "should keep: {keep}");
        }
    }

    #[test]
    fn rare_unknown_tokens_split_around_the_books_names() {
        let c = counts(&[
            ("木柯", 2692),
            ("木柯跑", 1),
            ("妈凭", 1),
            ("苏恙", 692),
            ("苏恙手", 2),
            ("時此刻", 1),
            ("白柳", 18502),
        ]);
        let m = resplit_map(&c, &[], &[]);
        assert_eq!(m["木柯跑"], ["木柯", "跑"]);
        assert_eq!(m["苏恙手"], ["苏恙", "手"]);
        assert_eq!(m["妈凭"], ["妈", "凭"]);
        assert_eq!(m["時此刻"], ["時", "此刻"]); // pieces stay in the book's script
        // Frequent tokens and single characters are left alone.
        assert!(!m.contains_key("木柯") && !m.contains_key("白柳"));
    }

    #[test]
    fn dictionary_frequent_and_protected_tokens_stay_whole() {
        let c = counts(&[
            ("若有所思", 1), // idiom
            ("修眉", 1),     // normative/extra
            ("生命值", 440), // the book's own term
            ("救救我", 1),   // forced by the user
            ("刘佳仪", 3),   // known word, in the other script
        ]);
        let m = resplit_map(&c, &["救救我".into(), "劉佳儀".into()], &[]);
        assert!(m.is_empty(), "{m:?}");
    }

    /// `name` followed by each of 14 common words, once.
    fn family(name: &str) -> Vec<(String, u32)> {
        "道 问 看 走 站 坐 听 想 叹 冲 摇 点点头 无奈 连忙"
            .split(' ')
            .map(|r| (format!("{name}{r}"), 1))
            .collect()
    }

    #[test]
    fn frequent_tokens_split_around_a_name_glued_to_many_words() {
        let mut c: HashMap<String, u32> = family("谢怜").into_iter().collect();
        c.extend(counts(&[
            ("谢怜", 7498),
            ("谢怜笑", 52),
            ("谢怜道", 1122),
            ("谢怜不", 20),
            ("谢怜不知", 10),
            ("谢怜殿", 2000), // not rare enough next to the name
            ("笑", 875),
            ("道", 9000),
            // Glued to few words: terms of the book.
            ("乌庸", 400),
            ("乌庸人", 70),
            ("乌庸语", 60),
        ]));
        let r = resplit(&c, &["谢怜问".into()], &[]);
        let m = &r.pieces;
        assert_eq!(m["谢怜笑"], ["谢怜", "笑"]);
        assert_eq!(m["谢怜道"], ["谢怜", "道"]);
        assert_eq!(m["谢怜不知"], ["谢怜", "不知"]);
        assert_eq!(m["谢怜无奈"], ["谢怜", "无奈"]);
        assert_eq!(m["谢怜点点头"], ["谢怜", "点", "点头"]);
        for w in ["谢怜", "谢怜殿", "谢怜问", "乌庸人", "乌庸语"] {
            assert!(!m.contains_key(w), "{w}: {:?}", m.get(w));
        }
        assert_eq!(r.frequent_glued["谢怜笑"], "谢怜");
        assert!(!r.frequent_glued.contains_key("谢怜无奈"), "rare");
    }

    #[test]
    fn words_glued_before_a_name_split_but_forms_of_it_stay() {
        let mut c: HashMap<String, u32> = HashMap::new();
        for l in "看 问 听 替 往 朝 冲 同 给 替 被 让 陪 喊".split(' ') {
            c.insert(format!("{l}霍无咎"), 1);
        }
        c.extend(family("见霍无咎"));
        c.extend(counts(&[
            ("霍无咎", 2710),
            ("见霍无咎", 196),
            ("见霍无咎神色", 6),
            ("小霍无咎", 40),
            ("孔霍无咎", 30), // 孔 rarely stands alone: a surname
            ("孔", 5),
            ("见", 705),
            ("小", 900),
        ]));
        let m = resplit_map(&c, &[], &[]);
        assert_eq!(m["见霍无咎"], ["见", "霍无咎"]);
        assert_eq!(m["见霍无咎神色"], ["见", "霍无咎", "神色"]);
        assert!(!m.contains_key("小霍无咎") && !m.contains_key("孔霍无咎"));
    }

    #[test]
    fn a_longer_name_that_is_glue_prone_itself_stays_whole() {
        let mut c: HashMap<String, u32> = family("安菲").into_iter().collect();
        c.extend(family("安菲尔"));
        c.extend(counts(&[
            ("安菲", 3284),
            ("安菲尔", 306),
            ("安菲尔道", 11),
            ("道", 900),
        ]));
        let m = resplit_map(&c, &[], &[]);
        assert!(!m.contains_key("安菲尔"), "{:?}", m.get("安菲尔"));
        assert_eq!(m["安菲尔道"], ["安菲尔", "道"]);
    }

    #[test]
    fn rare_names_stay_whole_and_free_their_glued_forms() {
        // 白衢 recurs and 衢 occurs nowhere else; 妈凭's 凭 occurs elsewhere.
        let mut text: Vec<String> = [
            "他看白衢说",
            "白衢说话",
            "白天凭什么",
            "他妈凭什么",
            "凭你说",
        ]
        .map(String::from)
        .into();
        text.extend(
            ["白衢来了", "我说", "你说", "她说"]
                .iter()
                .cycle()
                .take(24)
                .map(|s| s.to_string()),
        );
        let c = counts(&[("白衢", 4), ("白衢说", 2), ("妈凭", 1), ("白天", 9)]);
        let m = resplit_map(&c, &[], &text);
        assert!(!m.contains_key("白衢"), "{m:?}");
        // Twice in the text, but mostly 白衢 and 说 occur apart: glued.
        assert_eq!(m["白衢说"], ["白衢", "说"]);
        assert_eq!(m["妈凭"], ["妈", "凭"]);
        // Always after 杜: a fragment of 杜三鹦, not a name.
        let text: Vec<String> = ["杜三鹦来了", "看杜三鹦说"].map(String::from).into();
        let m = resplit_map(&counts(&[("三鹦", 2)]), &[], &text);
        assert_eq!(m["三鹦"], ["三", "鹦"]);
    }

    #[test]
    fn frequent_oov_fragments_and_glued_combos_split_while_names_stay() {
        let mut text: Vec<String> = Vec::new();
        // 貓貓 is a reduplicated nickname occurring freely; 脊肉 is always after 里;
        // 卡刷开 is always after ID; 波利道 is a secondary name glued to 道.
        for ctx in [
            "看貓貓走",
            "問貓貓吧",
            "聽貓貓說",
            "找貓貓去",
            "叫貓貓來",
            "陪貓貓坐",
        ] {
            text.push(ctx.into());
        }
        for _ in 0..6 {
            text.push("吃里脊肉好吃".into());
            text.push("用ID卡刷开房门".into());
        }
        for _ in 0..4 {
            for ctx in [
                "波利走",
                "波利看",
                "波利笑",
                "波利问",
                "波利站",
                "波利坐",
                "波利听",
                "波利想",
            ] {
                text.push(ctx.into());
            }
        }
        for _ in 0..5 {
            text.push("波利道".into());
        }
        for _ in 0..40 {
            text.push("他道如此这般".into());
        }
        let c = counts(&[
            ("貓貓", 6),
            ("脊肉", 6),
            ("卡刷开", 6),
            ("波利", 37),
            ("波利道", 5),
        ]);
        let m = resplit_map(&c, &[], &text);
        assert!(!m.contains_key("貓貓"), "reduplicated name kept: {m:?}");
        assert!(!m.contains_key("波利"), "name kept: {m:?}");
        assert_eq!(m["脊肉"], ["脊", "肉"]);
        assert_eq!(m["卡刷开"], ["卡", "刷", "开"]);
        assert_eq!(m["波利道"], ["波利", "道"]);
    }

    #[test]
    fn fragments_of_longer_words_and_high_dep_combos_are_split() {
        // 鹅毛大 appears once standalone and once inside 鹅毛大雪; 十三话 appears
        // twice (TOC + body) with dep=1.0; 她爸 starts with a pronoun.
        let text: Vec<String> = [
            "真是鹅毛大的雪花连成一片",
            "就变成了鹅毛大雪落满头",
            "目录第十三话开始",
            "正文第十三话完",
            "问她爸去哪",
            "看她爸回家",
        ]
        .map(String::from)
        .into();
        let c = counts(&[("鹅毛大", 1), ("鹅毛大雪", 1), ("十三话", 2), ("她爸", 2)]);
        let m = resplit_map(&c, &[], &text);
        assert_eq!(m["鹅毛大"], ["鹅毛", "大"]);
        assert_eq!(m["十三话"], ["十", "三", "话"]);
        assert_eq!(m["她爸"], ["她", "爸"]);
        assert!(!m.contains_key("鹅毛大雪"));
    }
}
