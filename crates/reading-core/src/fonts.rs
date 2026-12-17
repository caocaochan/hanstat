//! OpenType/TrueType font table inspection shared by desktop and Android:
//! `ttcf` collection headers, `cmap` (formats 4 and 12) script coverage
//! (Chinese, Korean Hangul, Japanese kana), `name` family names (ID 16
//! typographic, ID 1 legacy, localized CJK/Korean/Japanese), `OS/2` weight,
//! italic and code-page flags (JIS 932 for Japanese faces), and `fvar`
//! variable weight axes and upright named instances.
//!
//! Platform-specific directory scanning, caching, and UI font registration stay
//! in the desktop and Android crates.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Family names extracted from a face's OpenType `name` table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedNames {
    /// Preferred English (or fallback) family name: ID 16 over ID 1.
    pub primary: String,
    /// Legacy English family name (ID 1), when present.
    pub legacy: Option<String>,
    /// Localized Chinese, Korean, or Japanese family name (ID 16 over ID 1).
    pub local: Option<String>,
}

/// Variable `wght` axis bounds and upright named instances from OpenType `fvar`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FvarWeight {
    pub min: u16,
    pub default: u16,
    pub max: u16,
    /// Sorted, deduplicated upright named-instance weights (may be empty if the
    /// variable font defines a `wght` axis without upright named instances).
    pub named_weights: Vec<u16>,
}

impl FvarWeight {
    /// Discrete upright weights for UI selectors (prefers upright named
    /// instances; falls back to `[min, default, max]` plus 100-step weights in
    /// `min..=max` when a variable font has no upright named instances).
    pub fn upright_weights(&self) -> Vec<u16> {
        if !self.named_weights.is_empty() {
            return self.named_weights.clone();
        }
        let mut weights = vec![self.min, self.default.clamp(self.min, self.max), self.max];
        for step in (100u16..=900).step_by(100) {
            if step >= self.min && step <= self.max {
                weights.push(step);
            }
        }
        weights.sort_unstable();
        weights.dedup();
        weights
    }
}

/// Metadata parsed from one TrueType/OpenType face (single file or face inside a `.ttc`/`.otc`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedFace {
    /// Index of this face inside a `.ttc`/`.otc` collection (0 for standalone files).
    pub index: u32,
    pub names: ParsedNames,
    /// Draws Chinese (`我的国` or `我的國` present in `cmap`).
    pub chinese: bool,
    /// Draws Korean Hangul (`가한글` present in `cmap`).
    pub hangul: bool,
    /// Japanese face: kana present (`あのア`), not a non-JP regional pan-CJK
    /// cut, not Korean-first unless explicitly JP, and OS/2 JIS code page 932
    /// when CJK code-page bits are set.
    pub japanese: bool,
    /// Draws Western European Latin (English, German, French, Spanish: Basic
    /// Latin + `äöüßéèçñá¿¡«»—`).
    #[serde(default)]
    pub latin: bool,
    /// Normalized `OS/2` `usWeightClass` (1..=9 scaled by 100; default 400).
    pub weight: u16,
    pub italic: bool,
    /// Variable `wght` axis info, if the face has an `fvar` `wght` axis.
    pub fvar: Option<FvarWeight>,
}

/// A pan-CJK face cut for China, Taiwan, Hong Kong, Singapore, or Korea
/// (`Source Han Sans SC`, `Noto Serif KR`, `Noto Sans CJK TC`): it may claim
/// Japan's code page, yet draws that region's glyph shapes.
pub fn other_region_face(family: &str) -> bool {
    family.split([' ', '-', '_']).any(|t| {
        matches!(
            t,
            "SC" | "TC" | "HC" | "KR" | "K" | "CN" | "TW" | "HK" | "SG"
        )
    })
}

/// A pan-CJK face cut for Japan (`Noto Sans CJK JP`, `Source Han Serif`, whose
/// default region is Japan).
pub fn japan_face(family: &str) -> bool {
    family.split([' ', '-', '_']).any(|t| t == "JP" || t == "J")
        || matches!(family, "Source Han Sans" | "Source Han Serif")
}

/// Inspect all CJK/Korean/Japanese scalable faces in a `.ttf`, `.otf`, `.ttc`,
/// or `.otc` file. Returns `None` if the file cannot be opened or has an
/// invalid header.
pub fn read_faces(path: &Path) -> Option<Vec<ParsedFace>> {
    let mut f = File::open(path).ok()?;
    let head = read_at(&mut f, 0, 12)?;
    let offsets: Vec<u32> = if &head[0..4] == b"ttcf" {
        let n = be32(&head, 8)?.min(64) as usize;
        let tbl = read_at(&mut f, 12, n * 4)?;
        (0..n).filter_map(|i| be32(&tbl, i * 4)).collect()
    } else {
        vec![0]
    };
    let mut out = Vec::new();
    for (index, off) in offsets.into_iter().enumerate() {
        if let Some(face) = read_face(&mut f, index as u32, u64::from(off)) {
            out.push(face);
        }
    }
    Some(out)
}

fn be16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn fixed16_16(b: &[u8], i: usize) -> Option<f32> {
    Some((be32(b, i)? as i32) as f32 / 65536.0)
}

fn read_at(f: &mut File, off: u64, len: usize) -> Option<Vec<u8>> {
    if len > 16 << 20 {
        return None;
    }
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut v = vec![0; len];
    f.read_exact(&mut v).ok()?;
    Some(v)
}

fn read_face(f: &mut File, index: u32, off: u64) -> Option<ParsedFace> {
    let dir = read_at(f, off, 12)?;
    let n = be16(&dir, 4)? as usize;
    let recs = read_at(f, off + 12, n * 16)?;
    let mut tables = HashMap::new();
    for i in 0..n {
        let r = &recs[i * 16..i * 16 + 16];
        tables.insert(&r[0..4], (u64::from(be32(r, 8)?), be32(r, 12)? as usize));
    }
    // Require scalable outlines (skip bitmap-only fonts).
    if !tables.contains_key(&b"glyf"[..])
        && !tables.contains_key(&b"CFF "[..])
        && !tables.contains_key(&b"CFF2"[..])
    {
        return None;
    }
    let &(co, cl) = tables.get(&b"cmap"[..])?;
    let cmap = read_at(f, co, cl)?;
    let has = |cs: &[char]| cs.iter().all(|c| cmap_has(&cmap, *c as u32));
    let chinese = has(&['我', '的', '国']) || has(&['我', '的', '國']);
    let hangul = has(&['가', '한', '글']);
    let kana = has(&['あ', 'の', 'ア']);
    let latin = has(&[
        'A', 'a', 'e', 'ä', 'ö', 'ü', 'ß', 'é', 'è', 'ç', 'ñ', 'á', '¿', '¡', '«', '»', '—',
    ]);
    if !chinese && !hangul && !kana && !latin {
        return None;
    }
    let &(no, nl) = tables.get(&b"name"[..])?;
    let name_table = read_at(f, no, nl)?;
    let names = family_names(&name_table)?;
    if names.primary.starts_with('@') || names.primary.starts_with('.') {
        return None;
    }
    let (weight, italic, pages) = match tables.get(&b"OS/2"[..]) {
        Some(&(o, l)) => {
            let t = read_at(f, o, l.min(100))?;
            let raw_w = be16(&t, 4).unwrap_or(400);
            let w = match raw_w {
                1..=9 => raw_w * 100,
                10..=1000 => raw_w,
                _ => 400,
            };
            let fs_sel = be16(&t, 62).unwrap_or(0);
            // ulCodePageRange1 (OS/2 version 1+): bit 17 is JIS/Japan (932);
            // bits 18–21 are the Chinese and Korean code pages.
            let pages = be16(&t, 78)
                .zip(be16(&t, 80))
                .filter(|_| be16(&t, 0).is_some_and(|v| v >= 1))
                .map(|(hi, lo)| (u32::from(hi) << 16) | u32::from(lo));
            (w, fs_sel & 1 != 0, pages)
        }
        None => (400, false, None),
    };
    let japanese = kana
        && !other_region_face(&names.primary)
        // A face with Hangul is Korean-first (Malgun Gothic claims code page
        // 932 too), unless it says it is cut for Japan.
        && (!hangul || japan_face(&names.primary))
        && match pages {
            Some(p) if p & 0x003E_0000 != 0 => p & (1 << 17) != 0,
            _ => true,
        };
    let fvar = tables
        .get(&b"fvar"[..])
        .and_then(|&(o, l)| read_at(f, o, l.min(65536)))
        .and_then(|t| fvar_weight_info(&t));
    Some(ParsedFace {
        index,
        names,
        chinese,
        hangul,
        japanese,
        latin,
        weight,
        italic,
        fvar,
    })
}

/// Extract `wght` axis bounds and upright named-instance weights from an
/// OpenType `fvar` table (signed 16.16 Fixed design coordinates).
pub fn fvar_weight_info(t: &[u8]) -> Option<FvarWeight> {
    let axes_off = be16(t, 4)? as usize;
    let axis_count = be16(t, 8)? as usize;
    let axis_size = be16(t, 10)? as usize;
    if axis_size < 20 || axis_count == 0 {
        return None;
    }

    let mut wght_axis: Option<(usize, u16, u16, u16)> = None;
    let mut slant_axes: Vec<usize> = Vec::new();
    for i in 0..axis_count {
        let at = axes_off + i * axis_size;
        let tag = t.get(at..at + 4)?;
        if tag == b"wght" {
            let lo = fixed16_16(t, at + 4)?.round().clamp(1.0, 1000.0) as u16;
            let def = fixed16_16(t, at + 8)?.round().clamp(1.0, 1000.0) as u16;
            let hi = fixed16_16(t, at + 12)?.round().clamp(1.0, 1000.0) as u16;
            if lo < hi {
                wght_axis = Some((i, lo, def, hi));
            }
        } else if tag == b"ital" || tag == b"slnt" {
            slant_axes.push(i);
        }
    }

    let (wght_idx, lo, def, hi) = wght_axis?;
    let mut named = Vec::new();
    let inst_count = be16(t, 12).unwrap_or(0) as usize;
    let inst_size = be16(t, 14).unwrap_or(0) as usize;
    let min_inst = 4 + axis_count * 4;
    if inst_count > 0 && inst_size >= min_inst {
        let inst_off = axes_off + axis_count * axis_size;
        for i in 0..inst_count {
            let at = inst_off + i * inst_size;
            if at + min_inst > t.len() {
                break;
            }
            let base = at + 4;
            let is_slanted = slant_axes
                .iter()
                .any(|&ax| fixed16_16(t, base + ax * 4).is_some_and(|v| v.abs() > 0.01));
            if is_slanted {
                continue;
            }
            if let Some(w_f) = fixed16_16(t, base + wght_idx * 4) {
                let w = w_f.round();
                if (1.0..=1000.0).contains(&w) {
                    named.push((w as u16).clamp(lo, hi));
                }
            }
        }
    }
    named.sort_unstable();
    named.dedup();
    Some(FvarWeight {
        min: lo,
        default: def,
        max: hi,
        named_weights: named,
    })
}

/// Check whether an OpenType `cmap` table maps Unicode scalar `c` to a non-zero
/// glyph ID (supports subtable formats 12 and 4).
pub fn cmap_has(cmap: &[u8], c: u32) -> bool {
    let Some(n) = be16(cmap, 2) else {
        return false;
    };
    let mut best: Option<(u8, usize)> = None;
    for i in 0..n as usize {
        let r = 4 + i * 8;
        let (Some(p), Some(e), Some(o)) = (be16(cmap, r), be16(cmap, r + 2), be32(cmap, r + 4))
        else {
            continue;
        };
        let rank = match (p, e) {
            (3, 10) | (0, 4) | (0, 6) => 2,
            (3, 1) | (0, 3) => 1,
            _ => continue,
        };
        if best.is_none_or(|(b, _)| rank > b) {
            best = Some((rank, o as usize));
        }
    }
    let Some((_, o)) = best else {
        return false;
    };
    match be16(cmap, o) {
        Some(12) => {
            let groups = be32(cmap, o + 12).unwrap_or(0) as usize;
            let (mut lo, mut hi) = (0usize, groups);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let g = o + 16 + mid * 12;
                let (Some(s), Some(e)) = (be32(cmap, g), be32(cmap, g + 4)) else {
                    return false;
                };
                if c < s {
                    hi = mid;
                } else if c > e {
                    lo = mid + 1;
                } else {
                    return true;
                }
            }
            false
        }
        Some(4) => {
            if c > 0xFFFF {
                return false;
            }
            let seg2 = be16(cmap, o + 6).unwrap_or(0) as usize;
            let ends = o + 14;
            let starts = ends + seg2 + 2;
            let deltas = starts + seg2;
            let ranges = deltas + seg2;
            for s in 0..seg2 / 2 {
                let (Some(end), Some(start)) =
                    (be16(cmap, ends + s * 2), be16(cmap, starts + s * 2))
                else {
                    return false;
                };
                if (c as u16) > end {
                    continue;
                }
                if (c as u16) < start {
                    return false;
                }
                let delta = be16(cmap, deltas + s * 2).unwrap_or(0);
                let ro = be16(cmap, ranges + s * 2).unwrap_or(0) as usize;
                let gid = if ro == 0 {
                    (c as u16).wrapping_add(delta)
                } else {
                    let at = ranges + s * 2 + ro + (c as usize - start as usize) * 2;
                    match be16(cmap, at) {
                        Some(0) | None => 0,
                        Some(g) => g.wrapping_add(delta),
                    }
                };
                return gid != 0;
            }
            false
        }
        _ => false,
    }
}

/// Extract family names from an OpenType `name` table, preferring typographic
/// family (ID 16) over legacy family (ID 1), plus localized Chinese, Korean,
/// or Japanese family names.
pub fn family_names(t: &[u8]) -> Option<ParsedNames> {
    let count = be16(t, 2)? as usize;
    let strings = be16(t, 4)? as usize;
    let mut en_id16: Option<String> = None;
    let mut en_id1: Option<String> = None;
    let mut local: Option<(u16, String)> = None;
    let mut any: Option<String> = None;
    for i in 0..count {
        let r = 6 + i * 12;
        let (Some(p), Some(_e), Some(lang), Some(id), Some(len), Some(off)) = (
            be16(t, r),
            be16(t, r + 2),
            be16(t, r + 4),
            be16(t, r + 6),
            be16(t, r + 8),
            be16(t, r + 10),
        ) else {
            continue;
        };
        if id != 1 && id != 16 {
            continue;
        }
        let Some(raw) = t.get(strings + off as usize..strings + off as usize + len as usize) else {
            continue;
        };
        let s = match p {
            0 | 3 => {
                let u: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                String::from_utf16_lossy(&u)
            }
            1 => raw.iter().map(|&b| b as char).collect(),
            _ => continue,
        };
        let s = s.trim().to_owned();
        if s.is_empty() {
            continue;
        }
        if (p == 3 && lang == 0x0409) || (p == 1 && lang == 0) {
            if id == 16 && en_id16.is_none() {
                en_id16 = Some(s.clone());
            } else if id == 1 && en_id1.is_none() {
                en_id1 = Some(s.clone());
            }
        } else if p == 3
            // Chinese (PRC, Taiwan, Hong Kong, Singapore, Macao), Japanese, Korean.
            && matches!(
                lang,
                0x0804 | 0x0404 | 0x0C04 | 0x1004 | 0x1404 | 0x0411 | 0x0412
            )
            && local.as_ref().is_none_or(|(cid, _)| id > *cid)
        {
            local = Some((id, s.clone()));
        }
        if any.is_none() {
            any = Some(s);
        }
    }
    let primary = en_id16.or_else(|| en_id1.clone()).or(any)?;
    Some(ParsedNames {
        primary,
        legacy: en_id1,
        local: local.map(|x| x.1),
    })
}

/// Human-readable OpenType weight label (`100`..`900`, plus intermediate weights).
pub fn weight_display_name(weight: u16) -> String {
    match weight {
        ..=150 => "Thin".to_owned(),
        151..=250 => "Extra Light".to_owned(),
        251..=325 => "Light".to_owned(),
        326..=375 => format!("Light ({weight})"),
        376..=425 => "Regular".to_owned(),
        426..=475 => format!("Regular ({weight})"),
        476..=550 => "Medium".to_owned(),
        551..=650 => "SemiBold".to_owned(),
        651..=750 => "Bold".to_owned(),
        751..=850 => "Extra Bold".to_owned(),
        _ => "Black".to_owned(),
    }
}

/// Snap a requested weight to the closest available weight (falling back to `400`).
pub fn snap_weight(available: &[u16], target: u16) -> u16 {
    available
        .iter()
        .copied()
        .min_by_key(|&w| w.abs_diff(target))
        .unwrap_or(400)
}

/// Pan-CJK regional suffix filter shared by desktop and Android font pickers:
/// keeps KR/K cuts for Korean, JP/J cuts for Japanese, and excludes JP/KR/K
/// cuts from Chinese pickers.
pub fn fits_language_family(
    name: &str,
    chinese: bool,
    hangul: bool,
    japanese: bool,
    lang: crate::lang::Lang,
) -> bool {
    fits_language_family_full(name, chinese, hangul, japanese, true, lang)
}

/// Language suitability check including explicit Latin-script coverage.
pub fn fits_language_family_full(
    name: &str,
    chinese: bool,
    hangul: bool,
    japanese: bool,
    latin: bool,
    lang: crate::lang::Lang,
) -> bool {
    let region_suffix = name
        .rsplit(|c: char| !c.is_ascii_alphanumeric())
        .find(|tok| !tok.is_empty())
        .and_then(|tok| {
            let up = tok.to_ascii_uppercase();
            matches!(
                up.as_str(),
                "SC" | "TC" | "HK" | "HC" | "JP" | "KR" | "J" | "K"
            )
            .then_some(up)
        });
    match lang {
        crate::lang::Lang::Ko => {
            if !hangul {
                return false;
            }
            region_suffix
                .as_deref()
                .is_none_or(|s| matches!(s, "KR" | "K"))
        }
        crate::lang::Lang::Ja => {
            if !japanese {
                return false;
            }
            region_suffix
                .as_deref()
                .is_none_or(|s| matches!(s, "JP" | "J"))
        }
        crate::lang::Lang::Zh => {
            if !chinese {
                return false;
            }
            region_suffix
                .as_deref()
                .is_none_or(|s| !matches!(s, "JP" | "KR" | "J" | "K"))
        }
        crate::lang::Lang::En
        | crate::lang::Lang::De
        | crate::lang::Lang::Fr
        | crate::lang::Lang::Es => {
            // Prefer dedicated Latin / multilingual faces; skip CJK-only cuts whose
            // proportional Latin metrics are cramped or lack true italics.
            latin && !chinese && !hangul && !japanese && region_suffix.is_none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fvar_extracts_only_upright_named_instances() {
        let mut t = Vec::new();
        let push_u16 = |buf: &mut Vec<u8>, v: u16| buf.extend_from_slice(&v.to_be_bytes());
        let push_fixed =
            |buf: &mut Vec<u8>, v: i32| buf.extend_from_slice(&(v << 16).to_be_bytes());
        push_u16(&mut t, 1);
        push_u16(&mut t, 0);
        push_u16(&mut t, 16);
        push_u16(&mut t, 2);
        push_u16(&mut t, 2);
        push_u16(&mut t, 20);
        push_u16(&mut t, 4);
        push_u16(&mut t, 12);
        t.extend_from_slice(b"wght");
        push_fixed(&mut t, 200);
        push_fixed(&mut t, 400);
        push_fixed(&mut t, 900);
        push_u16(&mut t, 0);
        push_u16(&mut t, 256);
        t.extend_from_slice(b"ital");
        push_fixed(&mut t, 0);
        push_fixed(&mut t, 0);
        push_fixed(&mut t, 1);
        push_u16(&mut t, 0);
        push_u16(&mut t, 257);
        for &(w, ital) in &[(300, 0), (500, 0), (800, 1), (700, 0)] {
            push_u16(&mut t, 258);
            push_u16(&mut t, 0);
            push_fixed(&mut t, w);
            push_fixed(&mut t, ital);
        }

        let fw = fvar_weight_info(&t).expect("fvar parsed");
        assert_eq!((fw.min, fw.default, fw.max), (200, 400, 900));
        assert_eq!(fw.named_weights, vec![300, 500, 700]);
        assert_eq!(fw.upright_weights(), vec![300, 500, 700]);
    }

    #[test]
    fn region_helpers_classify_pan_cjk_names() {
        assert!(other_region_face("Source Han Serif SC"));
        assert!(other_region_face("Noto Sans CJK KR"));
        assert!(!other_region_face("Noto Serif JP"));
        assert!(!other_region_face("Klee One"));
        assert!(japan_face("Noto Sans CJK JP"));
        assert!(japan_face("Source Han Serif"));
        assert!(!japan_face("Source Han Serif SC"));
    }

    #[cfg(windows)]
    #[test]
    fn scans_windows_cjk_and_japanese_fonts() {
        let Some(windir) = std::env::var_os("WINDIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(windir).join("Fonts");
        let yahei = dir.join("msyh.ttc");
        if yahei.is_file() {
            let faces = read_faces(&yahei).expect("msyh");
            let f = faces
                .iter()
                .find(|f| f.names.primary == "Microsoft YaHei")
                .expect("YaHei");
            assert!(f.chinese);
            assert!(!f.japanese);
            assert_eq!(f.names.local.as_deref(), Some("微软雅黑"));
        }
        let msgothic = dir.join("msgothic.ttc");
        if msgothic.is_file() {
            let faces = read_faces(&msgothic).expect("msgothic");
            let f = faces
                .iter()
                .find(|f| f.names.primary == "MS Gothic")
                .expect("MS Gothic");
            assert!(f.japanese);
            assert_eq!(f.names.local.as_deref(), Some("ＭＳ ゴシック"));
        }
        let malgun = dir.join("malgun.ttf");
        if malgun.is_file() {
            let faces = read_faces(&malgun).expect("malgun");
            let f = faces
                .iter()
                .find(|f| f.names.primary == "Malgun Gothic")
                .expect("Malgun");
            assert!(f.hangul);
            assert!(!f.japanese);
        }
        let arial = dir.join("arial.ttf");
        if arial.is_file() {
            let faces = read_faces(&arial).expect("arial");
            assert!(!faces.is_empty());
            assert!(
                faces
                    .iter()
                    .all(|f| f.latin && !f.chinese && !f.hangul && !f.japanese)
            );
        }
    }
}
