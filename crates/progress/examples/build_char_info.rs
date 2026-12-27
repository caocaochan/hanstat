//! Builds the bundled `crates/progress/data/chars-zh.zst` and `chars-ja.zst`
//! character packs from:
//! - CC-CEDICT (`cedict.txt.gz`, CC BY-SA 4.0)
//! - Make Me a Hanzi (`makemeahanzi_dict.txt`, LGPL-3.0)
//! - KANJIDIC2 (`kanjidic2.xml.gz`, CC BY-SA 4.0)
//!
//! Usage:
//!   cargo run -p hanstat-progress --example build_char_info -- <sources_dir>

use flate2::read::GzDecoder;
use hanstat_progress::char_info::{JaChar, ZhChar, ZhReading, build_ja_pack, build_zh_pack};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

#[derive(Deserialize)]
struct MmhEntry {
    character: String,
    #[serde(default)]
    definition: String,
    #[serde(default)]
    pinyin: Vec<String>,
    #[serde(default)]
    decomposition: String,
    #[serde(default)]
    radical: String,
    #[serde(default)]
    etymology: Option<MmhEtymology>,
    #[serde(default)]
    matches: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct MmhEtymology {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    phonetic: String,
    #[serde(default)]
    semantic: String,
    #[serde(default)]
    hint: String,
}

#[derive(Clone, Debug)]
struct CedictRaw {
    pinyin_raw: String,
    pinyin: String,
    proper: bool,
    senses: Vec<String>,
}

fn main() {
    let src_dir = std::env::args()
        .nth(1)
        .expect("pass directory containing kanjidic2.xml.gz, cedict.txt.gz, makemeahanzi_dict.txt");
    let src = Path::new(&src_dir);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out_dir = root.join("data");
    std::fs::create_dir_all(&out_dir).expect("create crates/progress/data");

    let zh_entries = load_zh(
        &src.join("cedict.txt.gz"),
        &src.join("makemeahanzi_dict.txt"),
    );
    let zh_pack = build_zh_pack(&zh_entries).expect("encode zh pack");
    let zh_dst = out_dir.join("chars-zh.zst");
    std::fs::write(&zh_dst, &zh_pack).expect("write chars-zh.zst");
    println!(
        "chars-zh.zst: {} chars, {} bytes ({:.1} KB)",
        zh_entries.len(),
        zh_pack.len(),
        zh_pack.len() as f64 / 1024.0
    );

    let ja_entries = load_ja(&src.join("kanjidic2.xml.gz"));
    let ja_pack = build_ja_pack(&ja_entries).expect("encode ja pack");
    let ja_dst = out_dir.join("chars-ja.zst");
    std::fs::write(&ja_dst, &ja_pack).expect("write chars-ja.zst");
    println!(
        "chars-ja.zst: {} chars, {} bytes ({:.1} KB)",
        ja_entries.len(),
        ja_pack.len(),
        ja_pack.len() as f64 / 1024.0
    );
}

fn load_zh(cedict_gz: &Path, mmh_path: &Path) -> Vec<(char, ZhChar)> {
    // 1. Load Make Me a Hanzi.
    let mut mmh: BTreeMap<char, MmhEntry> = BTreeMap::new();
    let f = File::open(mmh_path).expect("open makemeahanzi_dict.txt");
    for line in BufReader::new(f).lines() {
        let line = line.expect("read mmh line");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<MmhEntry>(trimmed) {
            let mut it = entry.character.chars();
            if let (Some(ch), None) = (it.next(), it.next()) {
                mmh.insert(ch, entry);
            }
        }
    }

    // 2. Load CC-CEDICT single-character entries.
    let mut cedict: BTreeMap<char, Vec<CedictRaw>> = BTreeMap::new();
    let mut counterparts: BTreeMap<char, BTreeSet<char>> = BTreeMap::new();
    let gz = GzDecoder::new(File::open(cedict_gz).expect("open cedict.txt.gz"));
    for line in BufReader::new(gz).lines() {
        let line = line.expect("read cedict line");
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let (Some(trad_s), Some(simp_s), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let mut ti = trad_s.chars();
        let mut si = simp_s.chars();
        let (Some(trad), None, Some(simp), None) = (ti.next(), ti.next(), si.next(), si.next())
        else {
            continue;
        };
        if !is_cjk(simp) || !is_cjk(trad) {
            continue;
        }
        let Some(rb) = rest.find(']') else { continue };
        let Some(lb) = rest.find('[') else { continue };
        if rb <= lb {
            continue;
        }
        let raw_py = rest[lb + 1..rb].trim();
        let defs_raw = rest[rb + 1..].trim();
        let proper = raw_py
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase());
        let pinyin = numbered_to_marked(raw_py);
        if pinyin.is_empty() {
            continue;
        }
        let senses_simp = clean_cedict_senses(defs_raw, false);
        let senses_trad = clean_cedict_senses(defs_raw, true);

        if !senses_simp.is_empty() {
            cedict.entry(simp).or_default().push(CedictRaw {
                pinyin_raw: raw_py.to_owned(),
                pinyin: pinyin.clone(),
                proper,
                senses: senses_simp,
            });
        }
        if trad != simp {
            counterparts.entry(simp).or_default().insert(trad);
            counterparts.entry(trad).or_default().insert(simp);
            if !senses_trad.is_empty() {
                cedict.entry(trad).or_default().push(CedictRaw {
                    pinyin_raw: raw_py.to_owned(),
                    pinyin,
                    proper,
                    senses: senses_trad,
                });
            }
        }
    }

    // 3. Union all characters and combine the most useful learner information.
    let mut keys: BTreeSet<char> = BTreeSet::new();
    keys.extend(mmh.keys().copied());
    keys.extend(cedict.keys().copied());

    let mut out = Vec::with_capacity(keys.len());
    for ch in keys {
        let m = mmh.get(&ch);
        let c_list = cedict.get(&ch).map(Vec::as_slice).unwrap_or(&[]);

        let strokes = m
            .map(|e| e.matches.len().min(u8::MAX as usize) as u8)
            .unwrap_or(0);
        let radical = m.map(|e| e.radical.trim().to_owned()).unwrap_or_default();
        let components = m
            .map(|e| format_components(ch, &e.decomposition))
            .unwrap_or_default();
        let etymology = m
            .and_then(|e| e.etymology.as_ref())
            .map(format_etymology)
            .unwrap_or_default();
        let cp_str = counterparts
            .get(&ch)
            .map(|s| s.iter().map(char::to_string).collect::<Vec<_>>().join("・"))
            .unwrap_or_default();

        let readings = merge_zh_readings(m, c_list);
        if readings.is_empty() && radical.is_empty() && etymology.is_empty() {
            continue;
        }
        out.push((
            ch,
            ZhChar {
                strokes,
                radical,
                components,
                etymology,
                counterparts: cp_str,
                readings,
            },
        ));
    }
    out
}

fn merge_zh_readings(mmh: Option<&MmhEntry>, cedict: &[CedictRaw]) -> Vec<ZhReading> {
    let mmh_primary = mmh
        .and_then(|m| m.pinyin.first())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let mmh_def = mmh
        .map(|m| normalize_spaces(m.definition.trim()))
        .unwrap_or_default();

    // Group CC-CEDICT entries by lowercase tone-marked pinyin.
    struct Bucket {
        pinyin: String,
        normal_senses: Vec<String>,
        variant_senses: Vec<String>,
        proper_senses: Vec<String>,
        has_non_proper: bool,
    }
    let mut by_py: BTreeMap<String, Bucket> = BTreeMap::new();
    for entry in cedict {
        let key = entry.pinyin.to_lowercase();
        let b = by_py.entry(key).or_insert_with(|| Bucket {
            pinyin: entry.pinyin.to_lowercase(),
            normal_senses: Vec::new(),
            variant_senses: Vec::new(),
            proper_senses: Vec::new(),
            has_non_proper: false,
        });
        if !entry.proper {
            b.has_non_proper = true;
            b.pinyin = entry.pinyin.clone();
        }
        for s in &entry.senses {
            if entry.proper || is_proper_sense(s) {
                push_unique(&mut b.proper_senses, s);
            } else if is_variant_or_crossref(s) {
                push_unique(&mut b.variant_senses, s);
            } else {
                push_unique(&mut b.normal_senses, s);
            }
        }
        let _ = &entry.pinyin_raw;
    }

    // Ensure Make Me a Hanzi's primary reading exists as a bucket.
    if !mmh_primary.is_empty() {
        let key = mmh_primary.to_lowercase();
        let b = by_py.entry(key).or_insert_with(|| Bucket {
            pinyin: mmh_primary.clone(),
            normal_senses: Vec::new(),
            variant_senses: Vec::new(),
            proper_senses: Vec::new(),
            has_non_proper: true,
        });
        b.has_non_proper = true;
    }

    let mmh_key = mmh_primary.to_lowercase();
    let any_normal = by_py.values().any(|b| {
        !b.normal_senses.is_empty() || (!mmh_def.is_empty() && b.pinyin.to_lowercase() == mmh_key)
    });

    let mut ranked: Vec<(u8, usize, String, ZhReading)> = Vec::new();
    for (key, b) in by_py {
        let is_mmh = !mmh_key.is_empty() && key == mmh_key;
        let mut senses: Vec<String> = Vec::new();

        // Start with normal CC-CEDICT senses, then enrich primary reading with Make Me a Hanzi.
        for s in &b.normal_senses {
            push_gloss_part(&mut senses, s);
        }
        if is_mmh && !mmh_def.is_empty() {
            for part in mmh_def.split(';') {
                push_gloss_part(&mut senses, part);
            }
        }
        let tier: u8 = if !senses.is_empty() {
            if is_mmh { 0 } else { 1 }
        } else if !b.variant_senses.is_empty() {
            for s in &b.variant_senses {
                push_gloss_part(&mut senses, s);
            }
            2
        } else if !any_normal && !b.proper_senses.is_empty() {
            for s in &b.proper_senses {
                push_gloss_part(&mut senses, s);
            }
            3
        } else {
            continue;
        };

        let gloss = compact_gloss(&senses, 120);
        if gloss.is_empty() {
            continue;
        }
        let display_py = if tier == 3 && !b.has_non_proper {
            capitalize_first(&b.pinyin)
        } else {
            b.pinyin
        };
        ranked.push((
            tier,
            usize::MAX - b.normal_senses.len(),
            display_py.clone(),
            ZhReading {
                pinyin: display_py,
                gloss,
            },
        ));
    }

    ranked.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));

    // Keep up to 4 readings; drop pure variant/cross-ref readings if we already have >= 2 normal readings.
    let normal_count = ranked.iter().filter(|r| r.0 <= 1).count();
    let mut out = Vec::new();
    for (tier, _, _, r) in ranked {
        if normal_count >= 2 && tier >= 2 {
            continue;
        }
        if normal_count >= 1 && tier >= 3 {
            continue;
        }
        out.push(r);
        if out.len() >= 4 {
            break;
        }
    }
    out
}

fn push_unique(dst: &mut Vec<String>, s: &str) {
    let norm = s.to_lowercase();
    if !dst.iter().any(|e| e.to_lowercase() == norm) {
        dst.push(s.to_owned());
    }
}

fn push_gloss_part(dst: &mut Vec<String>, raw: &str) {
    let s = raw.trim();
    if s.is_empty() {
        return;
    }
    // Avoid near-duplicates like "sea" vs "sea, ocean" or "to study" vs "study".
    let norm = norm_sense(s);
    if norm.is_empty() {
        return;
    }
    for existing in dst.iter() {
        let ex = norm_sense(existing);
        if ex == norm
            || ex.contains(&norm)
            || (norm.len() > 3 && norm.contains(&ex) && ex.len() > 3)
        {
            return;
        }
    }
    dst.push(s.to_owned());
}

fn norm_sense(s: &str) -> String {
    let mut t = s.trim().to_lowercase();
    if let Some(rest) = t.strip_prefix("to ") {
        t = rest.to_owned();
    }
    t.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn compact_gloss(senses: &[String], max_chars: usize) -> String {
    let mut out = String::new();
    for (i, s) in senses.iter().enumerate() {
        if i >= 5 {
            break;
        }
        let sep = if out.is_empty() { "" } else { "; " };
        if !out.is_empty() && out.chars().count() + sep.len() + s.chars().count() > max_chars {
            break;
        }
        out.push_str(sep);
        out.push_str(s);
    }
    if out.is_empty() && !senses.is_empty() {
        let first = &senses[0];
        let mut s: String = first.chars().take(max_chars).collect();
        if first.chars().count() > max_chars {
            s.push('…');
        }
        out = s;
    }
    out
}

fn is_proper_sense(s: &str) -> bool {
    let low = s.to_lowercase();
    low.starts_with("surname ")
        || low.starts_with("abbr. for ") && s.chars().any(|c| c.is_uppercase())
}

fn is_variant_or_crossref(s: &str) -> bool {
    let low = s.to_lowercase();
    [
        "variant of",
        "old variant of",
        "archaic variant of",
        "unofficial variant of",
        "ancient variant of",
        "japanese variant of",
        "see ",
        "used in ",
        "abbr. for",
        "abbr. of",
        "erhua variant of",
    ]
    .iter()
    .any(|p| low.starts_with(p))
}

fn clean_cedict_senses(defs_raw: &str, trad: bool) -> Vec<String> {
    let mut out = Vec::new();
    for piece in defs_raw.split('/') {
        let mut s = piece.trim().to_owned();
        if s.is_empty()
            || s.starts_with("CL:")
            || s.starts_with("Taiwan pr.")
            || s.starts_with("also pr.")
        {
            continue;
        }
        // Strip leading "(bound form) " which clutters single-char learner summaries.
        if let Some(rest) = s.strip_prefix("(bound form) ") {
            s = rest.trim().to_owned();
        }
        // Remove trailing "(Taiwan pr. [...])" or "(also pr. [...])" notes.
        s = strip_pr_parens(&s);
        // Clean "Trad|Simp" pairs and "[pin1 yin1]" brackets.
        s = clean_cedict_inline(&s, trad);
        let s = normalize_spaces(&s);
        if !s.is_empty() {
            out.push(s);
        }
    }
    out
}

fn strip_pr_parens(s: &str) -> String {
    let mut cur = s.to_owned();
    for marker in [" (Taiwan pr.", " (also pr.", " (pr. [", " (PRC pr."] {
        if let Some(idx) = cur.find(marker)
            && let Some(close) = cur[idx..].find(')')
        {
            cur.replace_range(idx..idx + close + 1, "");
        }
    }
    cur.trim().to_owned()
}

fn clean_cedict_inline(s: &str, prefer_trad: bool) -> String {
    // 1. Strip [pinyin] brackets.
    let mut no_br = String::with_capacity(s.len());
    let mut in_br = false;
    for ch in s.chars() {
        match ch {
            '[' => in_br = true,
            ']' => in_br = false,
            _ if !in_br => no_br.push(ch),
            _ => {}
        }
    }
    // 2. Collapse "Trad|Simp" Hanzi pairs to one form.
    let mut out = String::with_capacity(no_br.len());
    let chars: Vec<char> = no_br.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '|' && !out.is_empty() {
            // Find Han run before '|' in out, and Han run after '|' in chars.
            let mut after = i + 1;
            while after < chars.len() && is_cjk(chars[after]) {
                after += 1;
            }
            let after_len = after - (i + 1);
            if after_len > 0 {
                if prefer_trad {
                    // Keep what's already in `out`, skip `|Simp`.
                    i = after;
                    continue;
                } else {
                    // Replace trailing Han run in `out` with Simp.
                    let trim_to = out
                        .char_indices()
                        .rev()
                        .take_while(|&(_, c)| is_cjk(c))
                        .last()
                        .map(|(idx, _)| idx)
                        .unwrap_or(out.len());
                    out.truncate(trim_to);
                    for &c in &chars[i + 1..after] {
                        out.push(c);
                    }
                    i = after;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

fn normalize_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = true;
    for ch in s.chars() {
        if ch.is_whitespace() || ch == '\u{00A0}' {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim().to_owned()
}

fn capitalize_first(s: &str) -> String {
    let mut it = s.chars();
    match it.next() {
        Some(c) => c.to_uppercase().collect::<String>() + it.as_str(),
        None => String::new(),
    }
}

fn format_components(ch: char, decomp: &str) -> String {
    let comps: Vec<char> = decomp
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '⿰' | '⿱'
                    | '⿲'
                    | '⿳'
                    | '⿴'
                    | '⿵'
                    | '⿶'
                    | '⿷'
                    | '⿸'
                    | '⿹'
                    | '⿺'
                    | '⿻'
                    | '？'
                    | '?'
            ) && !c.is_whitespace()
        })
        .collect();
    if comps.len() <= 1 && comps.first() == Some(&ch) {
        return String::new();
    }
    if comps.len() <= 1 {
        return String::new();
    }
    comps
        .into_iter()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(" + ")
}

fn format_etymology(et: &MmhEtymology) -> String {
    let hint = normalize_spaces(&et.hint);
    let sem = et.semantic.trim();
    let pho = et.phonetic.trim();
    match et.kind.as_str() {
        "pictophonetic" => {
            let mut parts = Vec::new();
            if !sem.is_empty() {
                if !hint.is_empty() {
                    parts.push(format!("{sem} ({hint})"));
                } else {
                    parts.push(format!("{sem} (meaning)"));
                }
            }
            if !pho.is_empty() {
                parts.push(format!("{pho} (sound)"));
            }
            if !parts.is_empty() {
                parts.join(" + ")
            } else {
                hint
            }
        }
        _ => hint,
    }
}

/// Converts numbered Mandarin pinyin (e.g. `cheng2`, `lu:4`, `le5`) to tone-marked pinyin.
fn numbered_to_marked(raw: &str) -> String {
    let s = raw.trim().replace("u:", "ü").replace("U:", "Ü");
    if s.is_empty() {
        return String::new();
    }
    let last = s.chars().last().unwrap();
    let (base, tone) = if matches!(last, '1'..='5') {
        (&s[..s.len() - 1], (last as u8 - b'0') as usize)
    } else {
        (s.as_str(), 5)
    };
    let base = base.replace('v', "ü").replace('V', "Ü");
    if !(1..=4).contains(&tone) {
        return base;
    }
    let chars: Vec<char> = base.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    let target = lower
        .iter()
        .position(|&c| c == 'a' || c == 'e')
        .or_else(|| lower.windows(2).position(|w| w == ['o', 'u']))
        .or_else(|| {
            lower
                .iter()
                .rposition(|&c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'ü'))
        });

    let Some(idx) = target else {
        return base;
    };
    let mut out = String::with_capacity(base.len() + 2);
    for (i, &c) in chars.iter().enumerate() {
        if i == idx {
            out.push(apply_tone(c, tone));
        } else {
            out.push(c);
        }
    }
    out
}

fn apply_tone(c: char, tone: usize) -> char {
    let table: &[(char, [char; 4])] = &[
        ('a', ['ā', 'á', 'ǎ', 'à']),
        ('e', ['ē', 'é', 'ě', 'è']),
        ('i', ['ī', 'í', 'ǐ', 'ì']),
        ('o', ['ō', 'ó', 'ǒ', 'ò']),
        ('u', ['ū', 'ú', 'ǔ', 'ù']),
        ('ü', ['ǖ', 'ǘ', 'ǚ', 'ǜ']),
        ('A', ['Ā', 'Á', 'Ǎ', 'À']),
        ('E', ['Ē', 'É', 'Ě', 'È']),
        ('I', ['Ī', 'Í', 'Ǐ', 'Ì']),
        ('O', ['Ō', 'Ó', 'Ǒ', 'Ò']),
        ('U', ['Ū', 'Ú', 'Ǔ', 'Ù']),
        ('Ü', ['Ǖ', 'Ǘ', 'Ǚ', 'Ǜ']),
    ];
    table
        .iter()
        .find(|(base, _)| *base == c)
        .map(|(_, marks)| marks[tone - 1])
        .unwrap_or(c)
}

fn load_ja(kanjidic_gz: &Path) -> Vec<(char, JaChar)> {
    let mut xml = String::new();
    let mut gz = GzDecoder::new(File::open(kanjidic_gz).expect("open kanjidic2.xml.gz"));
    gz.read_to_string(&mut xml).expect("read kanjidic2.xml");

    let mut out: BTreeMap<char, JaChar> = BTreeMap::new();
    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<character>") {
        rest = &rest[start + "<character>".len()..];
        let Some(end) = rest.find("</character>") else {
            break;
        };
        let block = &rest[..end];
        rest = &rest[end + "</character>".len()..];

        let Some(lit) = tag_text(block, "literal") else {
            continue;
        };
        let mut it = lit.chars();
        let (Some(ch), None) = (it.next(), it.next()) else {
            continue;
        };
        let strokes = tag_text(block, "stroke_count")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let grade = tag_text(block, "grade")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let jlpt = tag_text(block, "jlpt")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let freq = tag_text(block, "freq")
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let radical = tagged_values(block, "rad_value", "rad_type=\"classical\"")
            .into_iter()
            .next()
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);

        let mut onyomi = Vec::new();
        let mut kunyomi = Vec::new();
        let mut meanings = Vec::new();
        if let Some(rmg) = tag_text(block, "rmgroup") {
            for r in tagged_values(rmg, "reading", "r_type=\"ja_on\"") {
                let s = unescape_xml(r);
                if !s.is_empty() && !onyomi.contains(&s) {
                    onyomi.push(s);
                }
            }
            for r in tagged_values(rmg, "reading", "r_type=\"ja_kun\"") {
                let s = unescape_xml(r);
                if !s.is_empty() && !kunyomi.contains(&s) {
                    kunyomi.push(s);
                }
            }
            // English meanings have no m_lang attribute: `<meaning>...</meaning>`.
            let mut mrest = rmg;
            while let Some(ms) = mrest.find("<meaning>") {
                mrest = &mrest[ms + "<meaning>".len()..];
                let Some(me) = mrest.find("</meaning>") else {
                    break;
                };
                let s = unescape_xml(&mrest[..me]);
                if !s.is_empty() && !meanings.contains(&s) {
                    meanings.push(s);
                }
                mrest = &mrest[me + "</meaning>".len()..];
            }
        }

        out.insert(
            ch,
            JaChar {
                strokes,
                grade,
                jlpt,
                radical,
                freq,
                onyomi,
                kunyomi,
                meanings,
            },
        );
    }
    out.into_iter().collect()
}

fn tag_text<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = s.find(&open)? + open.len();
    let end = s[start..].find(&close)?;
    Some(&s[start..start + end])
}

fn tagged_values<'a>(s: &'a str, tag: &str, attr: &str) -> Vec<&'a str> {
    let open = format!("<{tag} ");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find(&open) {
        rest = &rest[pos + open.len()..];
        let Some(gt) = rest.find('>') else { break };
        let attrs = &rest[..gt];
        rest = &rest[gt + 1..];
        let Some(end) = rest.find(&close) else { break };
        if attrs.contains(attr) {
            out.push(&rest[..end]);
        }
        rest = &rest[end + close.len()..];
    }
    out
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}
