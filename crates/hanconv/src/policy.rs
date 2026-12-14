//! V3/V3.1 decisions: `refine_v3.infer`, `evaluate_v2.consistency`, `v2_data.book_names` and
//! `refine_v3.source_hints`. Patterns are copied from the Python sources; keep them in step.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use fancy_regex::Regex as Fancy;
use regex::Regex;
use serde_json::Value;

use crate::{Direction, Error};

/// One candidate position, as `evaluate_v2.collect` records it (without the gold label).
#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub book: u32,
    pub name: i32,
    pub source: u16,
    pub base: u16,
    pub pred: u16,
    pub score: f32,
    pub gate: f32,
    pub supported: bool,
}

pub struct Policy {
    confidence: f32,
    gate: f32,
    consensus: bool,
    families: HashMap<u16, (f32, f32)>,
}

impl Policy {
    pub fn from_json(v: &Value) -> Result<Policy, Error> {
        let f = |v: &Value| v.as_f64().map(|x| x as f32).ok_or("policy number");
        let mut families = HashMap::new();
        if let Some(map) = v.get("families").and_then(Value::as_object) {
            for (k, pair) in map {
                let c = k.chars().next().ok_or("family key")? as u16;
                families.insert(c, (f(&pair[0])?, f(&pair[1])?));
            }
        }
        Ok(Policy {
            confidence: f(&v["confidence"])?,
            gate: f(&v["gate"])?,
            consensus: v["consensus"].as_bool().ok_or("consensus")?,
            families,
        })
    }
}

const CJK: &str = "\u{3400}-\u{9fff}";
static CUE: LazyLock<Fancy> = LazyLock::new(|| {
    Fancy::new(&format!(
        "(?:^|[。！？「」“”，；：\n])([{CJK}]{{2,3}}?)(?=说道|說道|说|說|问道|問道|问|問|答道|回答|笑了|点头|點頭|摇头|搖頭|皱眉|皺眉|喊道|转身|轉身|叹|嘆|低声|低聲)"
    ))
    .unwrap()
});
static EXCLUDE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "[这這那我你他她它誰谁們们的着著不也都又只就却卻才或很是被和在]|突然|连忙|連忙|怎么|怎麼",
    )
    .unwrap()
});
const SURNAMES: &str = "趙錢孫李周吳鄭王馮陳褚衛蔣沈韓楊朱秦尤許何呂施張孔曹嚴華金魏陶姜\
戚謝鄒喻柏水竇章雲蘇潘葛奚范彭郎魯韋昌馬苗鳳花方俞任袁柳唐羅薛\
雷賀倪湯殷畢郝鄔安常傅齊康伍顧孟黃穆蕭尹姚邵汪祁毛禹狄米貝臧計\
伏成戴宋茅龐熊紀舒屈項祝董梁杜阮藍閔席季賈路江童顏郭梅丁鄧夏林\
鐘鍾徐邱駱高盧田蔡樊胡凌霍虞萬柯管莫房裘解應宗宣段巫程嵇邢裴陸\
榮翁牛左侯封崔吉龔聶晏向易廖尚溫莊柴瞿閻連習艾魚容古簡饒曾白關\
裴葉肖劉蕭黎卓譚石龍賴武喬顧尹遲程溫麥許陳";
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("[{SURNAMES}][乾徵]")).unwrap());
const DRY: &str = "淨乾脆糧爽燥涸枯巴癟瘦柴草咳笑嘔透澀渴裂硬爹娘媽爸活屍杯粉掉洗燒燈";
const DRAFT: &str = "集求收兵調募稅詢服用兆象召婚";
const SPEECH: &str =
    "的說問笑道想也才又在看走將已他是和與便給點把被卻要從還向正就沒對讓那這來低叫聽站轉只回";
static CUES: LazyLock<[(Fancy, char); 3]> = LazyLock::new(|| {
    [
        (Fancy::new(r"(?:[黑白灰金银赤橙黄绿青蓝紫红粉棕褐栗茶橘靛碧绯墨]色?|[长短卷直碎鬈秀])(发)(?=少[男女]|女[子孩郎生]|男[人生子]|青年|姑娘|美人|少年|少女|披肩|垂在|飘扬|飘动|披散|及腰|碧眼|蓝眼|黑眼|红瞳|金瞳)").unwrap(), '髮'),
        (Fancy::new(r"(?:油漆|漆面|颜料|墨水|墨迹|水泥|衣服|衣裳|头发|汗水|泪水|毛巾|地板|鞋子|雨水|血迹|水渍|湿衣|涂料|胶水|墙面|床单|油墨|漆|眼泪)(?:还没|未|没|没全|已|早就|完全|都|快|变|渐渐|彻底)?(干)(?=了|透|时|后|得|的|掉|之前|以前|[。？！，“”])").unwrap(), '乾'),
        (Fancy::new(r"(?:姓)(钟)(?=的|先生|女士|同学|老师|医生|教授|小姐|[，。！？：、”])").unwrap(), '鍾'),
    ]
});

/// Character index for every byte offset of `text` (all characters are in the BMP here).
fn char_index(text: &str) -> Vec<u32> {
    let mut map = vec![0u32; text.len() + 1];
    let mut n = 0;
    for (b, c) in text.char_indices() {
        map[b..b + c.len_utf8()].fill(n);
        n += 1;
    }
    map[text.len()] = n;
    map
}

fn decode(src: &[u16]) -> String {
    src.iter()
        .map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
        .collect()
}

/// `v2_data.book_names`: a positive id per recurring speaker name and character offset.
pub fn book_names(src: &[u16], glossary: &[String]) -> Vec<i32> {
    let text = decode(src);
    let mut counts: HashMap<String, usize> = HashMap::new();
    for cap in CUE.captures_iter(&text).flatten() {
        *counts
            .entry(cap.get(1).unwrap().as_str().to_string())
            .or_default() += 1;
    }
    let mut names: HashSet<String> = counts
        .into_iter()
        .filter(|(name, count)| *count >= 4 && !EXCLUDE.is_match(name))
        .map(|(name, _)| name)
        .collect();
    names.extend(glossary.iter().cloned());
    let mut ids = vec![0i32; src.len()];
    if names.is_empty() {
        return ids;
    }
    let mut ordered: Vec<String> = names.into_iter().collect();
    ordered.sort_by(|a, b| {
        b.chars()
            .count()
            .cmp(&a.chars().count())
            .then_with(|| a.cmp(b))
    });
    let mut starts = HashMap::new();
    let mut index = 1i32;
    for word in &ordered {
        starts.insert(word.as_str(), index);
        index += word.chars().count() as i32;
    }
    let pattern = ordered
        .iter()
        .map(|w| regex::escape(w))
        .collect::<Vec<_>>()
        .join("|");
    let at = char_index(&text);
    for m in Regex::new(&pattern).unwrap().find_iter(&text) {
        let i = starts[m.as_str()];
        let (a, b) = (at[m.start()] as usize, at[m.end()] as usize);
        for (k, id) in ids[a..b].iter_mut().enumerate() {
            *id = i + k as i32;
        }
    }
    ids
}

/// `refine_v3.source_hints` over one book's windows (`width` characters each, flattened).
pub fn source_hints(src: &[u16], width: usize, d: Direction) -> Vec<u32> {
    let mut hints = vec![0u32; src.len()];
    let text = decode(src);
    if d == Direction::S2tw {
        let chars: Vec<char> = text.chars().collect();
        let joined = chars
            .chunks(width)
            .map(|w| w.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let at = char_index(&joined);
        for (pattern, form) in CUES.iter() {
            for cap in pattern.captures_iter(&joined).flatten() {
                let pos = at[cap.get(1).unwrap().start()] as usize;
                hints[pos - pos / (width + 1)] = *form as u32;
            }
        }
        return hints;
    }
    let chars: Vec<char> = text.chars().collect();
    let at = char_index(&text);
    let mut spans: BTreeMap<String, Vec<(usize, char, char)>> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for m in NAME.find_iter(&text) {
        let end = at[m.end()] as usize;
        if end % width == 1 {
            continue;
        }
        let left = if !(end - 2).is_multiple_of(width) {
            chars[end - 3]
        } else {
            '\0'
        };
        let right = if !end.is_multiple_of(width) {
            chars[end]
        } else {
            '\0'
        };
        let word = m.as_str().to_string();
        if !spans.contains_key(&word) {
            order.push(word.clone());
        }
        spans.entry(word).or_default().push((end - 1, left, right));
    }
    for word in order {
        let hits = &spans[&word];
        if hits.len() < 16 {
            continue;
        }
        let blocked = if word.ends_with('乾') { DRY } else { DRAFT };
        let good: Vec<_> = hits
            .iter()
            .filter(|(_, l, r)| {
                !blocked.contains(*r) && !(word == "何乾" && "有何相關".contains(*l))
            })
            .collect();
        if (good.len() as f64) < f64::max(12.0, 0.7 * hits.len() as f64) {
            continue;
        }
        let lefts: HashSet<char> = good.iter().map(|h| h.1).collect();
        let rights: HashSet<char> = good.iter().map(|h| h.2).collect();
        if lefts.len() < 3 || rights.len() < 4 {
            continue;
        }
        if good.iter().filter(|h| SPEECH.contains(h.2)).count() < 2 {
            continue;
        }
        let mut w = word.chars();
        let pair = ((w.next().unwrap() as u32) << 16) | w.next().unwrap() as u32;
        for h in good {
            hints[h.0] = pair;
        }
    }
    hints
}

fn consistency(records: &[Record], output: &mut [u16]) {
    let mut groups: BTreeMap<(u32, i32), Vec<usize>> = BTreeMap::new();
    for (i, r) in records.iter().enumerate() {
        if r.name != 0 {
            groups.entry((r.book, r.name)).or_default().push(i);
        }
    }
    for idx in groups.values() {
        let trusted: Vec<&Record> = idx
            .iter()
            .map(|&i| &records[i])
            .filter(|a| a.score >= 0.95 && (a.pred == a.base || (a.gate >= 0.8 && a.supported)))
            .collect();
        if (trusted.len() as f64) < f64::max(4.0, 0.6 * idx.len() as f64) {
            continue;
        }
        let mut counts: Vec<(u16, usize)> = Vec::new();
        for a in &trusted {
            match counts.iter_mut().find(|(c, _)| *c == a.pred) {
                Some(entry) => entry.1 += 1,
                None => counts.push((a.pred, 1)),
            }
        }
        let (form, count) =
            counts.iter().fold(
                (0u16, 0usize),
                |best, &(c, n)| if n > best.1 { (c, n) } else { best },
            );
        if count as f64 >= 0.95 * trusted.len() as f64 {
            for &i in idx {
                let a = &records[i];
                if a.supported && (a.score < 0.95 || a.pred == form) {
                    output[i] = form;
                }
            }
        }
    }
}

fn verified_hints(records: &[Record], hints: &[u32]) -> Vec<u16> {
    let mut forms: Vec<u16> = hints.iter().map(|&h| (h & 0xFFFF) as u16).collect();
    let mut groups: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (i, &h) in hints.iter().enumerate() {
        if h > 0xFFFF {
            groups.entry((records[i].book, h)).or_default().push(i);
        }
    }
    for idx in groups.values() {
        let votes: Vec<bool> = idx
            .iter()
            .map(|&i| records[i].pred == forms[i] && records[i].supported)
            .collect();
        let count = votes.iter().filter(|&&v| v).count();
        let strong = idx
            .iter()
            .zip(&votes)
            .any(|(&i, &v)| v && records[i].score >= 0.8);
        if (count as f64) < f64::max(3.0, idx.len() as f64 * 0.15) || !strong {
            for &i in idx {
                forms[i] = 0;
            }
        }
    }
    forms
}

/// `refine_v3.infer`. `hints` and `locked` align with `records`; zero means none.
pub fn infer(
    records: &[Record],
    policy: &Policy,
    hints: Option<&[u32]>,
    locked: Option<&[u16]>,
) -> Vec<u16> {
    let mut output: Vec<u16> = records
        .iter()
        .map(|a| {
            let (t, g) = policy
                .families
                .get(&a.source)
                .copied()
                .unwrap_or((policy.confidence, policy.gate));
            if a.supported && a.score >= t && a.gate >= g {
                a.pred
            } else {
                a.base
            }
        })
        .collect();
    if policy.consensus {
        consistency(records, &mut output);
    }
    if let Some(hints) = hints {
        let forms = verified_hints(records, hints);
        for (i, f) in forms.into_iter().enumerate() {
            if f != 0 && records[i].supported {
                output[i] = f;
            }
        }
    }
    if let Some(locked) = locked {
        for (o, &l) in output.iter_mut().zip(locked) {
            if l != 0 {
                *o = l;
            }
        }
    }
    output
}
