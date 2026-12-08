//! JJWXC's VIP obfuscation: some characters of a chapter are Private Use
//! Area code points that the chapter's own `jjwxcfont_<id>` draws as the real
//! character. Every such font so far carries the same 200 glyphs, permuted
//! onto random PUA code points, with byte-identical `glyf` outlines; so a
//! glyph's outline hash names its character (`glyf_map.json`, shared with
//! the Android app). Glyphs never seen before are matched by drawing them
//! and comparing with a system CJK font's characters. Port of the Android
//! app's `JjwxcFontDecoder.kt`.

use ab_glyph::{Font, FontRef, PxScale};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, OnceLock};

const RENDER: usize = 48;
const GRID: usize = 16;
const GRID_LEN: usize = GRID * GRID;
const CACHE_MAGIC: u32 = 0x4A4A_4650; // "JJFP"
const FONT_LIMIT: u64 = 4 * 1024 * 1024;

type Fingerprint = [f32; GRID_LEN];

static EXACT: LazyLock<HashMap<String, char>> = LazyLock::new(|| {
    let map: HashMap<String, String> = serde_json::from_str(include_str!(
        "../../android/app/src/main/assets/jjwxc/glyf_map.json"
    ))
    .expect("bundled JJWXC glyph map is valid JSON");
    map.into_iter()
        .filter_map(|(k, v)| Some((k, v.chars().next()?)))
        .collect()
});

pub struct Decoder {
    http: ureq::Agent,
    cache_dir: PathBuf,
    fonts: Mutex<HashMap<String, HashMap<char, char>>>,
    tier1: OnceLock<Vec<(char, Fingerprint)>>,
}

impl Decoder {
    pub fn new(http: ureq::Agent, cache_dir: PathBuf) -> Decoder {
        Decoder {
            http,
            cache_dir,
            fonts: Mutex::new(HashMap::new()),
            tier1: OnceLock::new(),
        }
    }

    /// `raw` with its PUA characters replaced and the zero-width marks
    /// JJWXC puts after them dropped.
    pub fn decode_text(raw: &str, map: &HashMap<char, char>) -> String {
        raw.chars()
            .filter(|c| !matches!(c, '\u{200C}' | '\u{200B}' | '\u{FEFF}'))
            .map(|c| *map.get(&c).unwrap_or(&c))
            .collect()
    }

    /// PUA → real character for the font `name`, covering `needed` as far as
    /// it can.
    pub fn decode_font(
        &self,
        name: &str,
        needed: &HashSet<char>,
        user_agent: &str,
    ) -> Result<HashMap<char, char>, String> {
        if let Some(m) = self.fonts.lock().unwrap().get(name)
            && needed.iter().all(|c| m.contains_key(c))
        {
            return Ok(m.clone());
        }
        let ttf = self.download(name, user_agent)?;
        let hashes = glyf_hashes(&ttf)?;
        let mut out = HashMap::new();
        let mut missing = Vec::new();
        for (cp, hash) in &hashes {
            let Some(ch) = char::from_u32(*cp).filter(|c| super::client::is_pua(*c)) else {
                continue;
            };
            match EXACT.get(hash) {
                Some(&real) => {
                    out.insert(ch, real);
                }
                None if needed.contains(&ch) => missing.push(ch),
                None => {}
            }
        }
        if !missing.is_empty() {
            eprintln!(
                "JJWXC: {} glyph(s) of {name} not in the map; matching by shape",
                missing.len()
            );
            out.extend(self.match_by_shape(&ttf, &missing));
        }
        self.fonts
            .lock()
            .unwrap()
            .insert(name.to_owned(), out.clone());
        Ok(out)
    }

    fn download(&self, name: &str, user_agent: &str) -> Result<Vec<u8>, String> {
        let url = format!("https://static.jjwxc.net/tmp/fonts/{name}.ttf?h=m.jjwxc.net");
        let mut r = self
            .http
            .get(&url)
            .header("User-Agent", user_agent)
            .header("Referer", "https://m.jjwxc.net/")
            .header("Accept", "*/*")
            .call()
            .map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("HTTP {} for {name}.ttf", r.status().as_u16()));
        }
        let mut bytes = Vec::new();
        r.body_mut()
            .as_reader()
            .take(FONT_LIMIT)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    /// Draw each glyph and take the system font's character it looks most
    /// like: the 3,755 common characters first, then the rest of the CJK
    /// block for glyphs none of them resembles well.
    fn match_by_shape(&self, ttf: &[u8], targets: &[char]) -> HashMap<char, char> {
        let Ok(font) = FontRef::try_from_slice(ttf) else {
            return HashMap::new();
        };
        let Some((sys_bytes, index)) = reference_font() else {
            return HashMap::new();
        };
        let Ok(sys) = FontRef::try_from_slice_and_index(&sys_bytes, index) else {
            return HashMap::new();
        };
        let refs = self.tier1.get_or_init(|| self.tier1_fingerprints(&sys));
        let custom: Vec<(char, Fingerprint)> = targets
            .iter()
            .filter_map(|&c| fingerprint(&font, c).map(|v| (c, v)))
            .collect();
        let mut best: HashMap<char, (char, f32)> = HashMap::new();
        for (pua, v) in &custom {
            let hit = refs
                .iter()
                .map(|(c, r)| (*c, dot(v, r)))
                .fold(('\0', -1.0), |a, b| if b.1 > a.1 { b } else { a });
            best.insert(*pua, hit);
        }
        let low: Vec<&(char, Fingerprint)> = custom
            .iter()
            .filter(|(c, _)| best.get(c).map_or(0.0, |b| b.1) < 0.89)
            .collect();
        if !low.is_empty() {
            let known: HashSet<char> = refs.iter().map(|r| r.0).collect();
            for cp in 0x4E00..=0x9FFF_u32 {
                let Some(ch) = char::from_u32(cp).filter(|c| !known.contains(c)) else {
                    continue;
                };
                let Some(r) = fingerprint(&sys, ch) else {
                    continue;
                };
                for (pua, v) in &low {
                    let sim = dot(v, &r);
                    let cur = best.entry(*pua).or_insert(('\0', -1.0));
                    if sim > cur.1 {
                        *cur = (ch, sim);
                    }
                }
            }
        }
        best.into_iter()
            .filter(|(_, (c, sim))| *sim >= 0.82 && *c != '\0')
            .map(|(pua, (c, _))| (pua, c))
            .collect()
    }

    fn tier1_fingerprints(&self, sys: &FontRef) -> Vec<(char, Fingerprint)> {
        let cache = self.cache_dir.join("jjwxc-ref-fps-v1.bin");
        if let Some(v) = read_ref_cache(&cache).filter(|v| v.len() > 3000) {
            return v;
        }
        let built: Vec<(char, Fingerprint)> = gb2312_level1()
            .into_iter()
            .filter_map(|c| fingerprint(sys, c).map(|v| (c, v)))
            .collect();
        let _ = write_ref_cache(&cache, &built);
        built
    }
}

/// The system CJK font the shapes are compared with, and its face index.
fn reference_font() -> Option<(Vec<u8>, u32)> {
    #[cfg(windows)]
    let (path, index) = (
        std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join(r"Fonts\msyh.ttc"),
        0,
    );
    #[cfg(not(windows))]
    let (path, index) = (PathBuf::from("/System/Library/Fonts/STHeiti Light.ttc"), 1);
    Some((std::fs::read(path).ok()?, index))
}

/// The 3,755 level-1 characters of GB 2312 (rows 16–55).
fn gb2312_level1() -> Vec<char> {
    let mut bytes = Vec::with_capacity(7510);
    for hi in 0xB0..=0xD7_u8 {
        let max_lo = if hi == 0xD7 { 0xF9 } else { 0xFE };
        for lo in 0xA1..=max_lo {
            bytes.push(hi);
            bytes.push(lo);
        }
    }
    let (text, _, _) = encoding_rs::GB18030.decode(&bytes);
    let mut seen = HashSet::new();
    text.chars()
        .filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c) && seen.insert(*c))
        .collect()
}

/// A character drawn at 36 px, cropped to its ink and resampled into a
/// 16×16 grid, normalised for cosine similarity (as the Android canvas
/// matcher does).
fn fingerprint(font: &FontRef, ch: char) -> Option<Fingerprint> {
    let id = font.glyph_id(ch);
    if id.0 == 0 {
        return None;
    }
    let glyph = id.with_scale(PxScale::from(36.0));
    let outlined = font.outline_glyph(glyph)?;
    let b = outlined.px_bounds();
    let (w, h) = (b.width() as usize, b.height() as usize);
    let mut px = vec![0u8; RENDER * RENDER];
    let ox = RENDER.saturating_sub(w) / 2;
    let oy = RENDER.saturating_sub(h) / 2;
    outlined.draw(|x, y, c| {
        let (x, y) = (x as usize + ox, y as usize + oy);
        if x < RENDER && y < RENDER {
            px[y * RENDER + x] = (c.clamp(0.0, 1.0) * 255.0) as u8;
        }
    });
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (RENDER, RENDER, 0usize, 0usize);
    let mut any = false;
    for y in 0..RENDER {
        for x in 0..RENDER {
            if px[y * RENDER + x] > 20 {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return None;
    }
    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    let span = bw.max(bh).max(20.0);
    let cx = (min_x + max_x) as f32 / 2.0;
    let cy = (min_y + max_y) as f32 / 2.0;
    let half = span / 2.0;
    let at = |c: f32, g: usize| -> isize {
        (c - half + (g as f32 / GRID as f32) * span).floor() as isize
    };
    let clamp = |v: isize| v.clamp(0, RENDER as isize - 1) as usize;
    let mut v = [0f32; GRID_LEN];
    let mut norm = 0f32;
    for gy in 0..GRID {
        let (y0, y1) = (clamp(at(cy, gy)), clamp(at(cy, gy + 1)));
        for gx in 0..GRID {
            let (x0, x1) = (clamp(at(cx, gx)), clamp(at(cx, gx + 1)));
            let (mut sum, mut cnt) = (0u32, 0u32);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    sum += px[y * RENDER + x] as u32;
                    cnt += 1;
                }
            }
            let val = if cnt > 0 {
                sum as f32 / (cnt as f32 * 255.0)
            } else {
                0.0
            };
            v[gy * GRID + gx] = val;
            norm += val * val;
        }
    }
    if norm < 1e-6 {
        return None;
    }
    let inv = 1.0 / norm.sqrt();
    v.iter_mut().for_each(|x| *x *= inv);
    Some(v)
}

fn dot(a: &Fingerprint, b: &Fingerprint) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn read_ref_cache(path: &std::path::Path) -> Option<Vec<(char, Fingerprint)>> {
    let bytes = std::fs::read(path).ok()?;
    let u32_at = |i: usize| Some(u32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    if u32_at(0)? != CACHE_MAGIC {
        return None;
    }
    let count = u32_at(4)? as usize;
    let mut out = Vec::with_capacity(count);
    let mut at = 8;
    for _ in 0..count {
        let ch =
            char::from_u32(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)?;
        let q = bytes.get(at + 2..at + 2 + GRID_LEN)?;
        at += 2 + GRID_LEN;
        let mut v = [0f32; GRID_LEN];
        let mut norm = 0f32;
        for (o, b) in v.iter_mut().zip(q) {
            *o = *b as f32 / 255.0;
            norm += *o * *o;
        }
        if norm > 1e-6 {
            let inv = 1.0 / norm.sqrt();
            v.iter_mut().for_each(|x| *x *= inv);
            out.push((ch, v));
        }
    }
    Some(out)
}

fn write_ref_cache(path: &std::path::Path, items: &[(char, Fingerprint)]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut out = Vec::with_capacity(8 + items.len() * (2 + GRID_LEN));
    out.extend_from_slice(&CACHE_MAGIC.to_be_bytes());
    out.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for (ch, v) in items {
        out.extend_from_slice(&(*ch as u32 as u16).to_be_bytes());
        let peak = v.iter().copied().fold(1e-6f32, f32::max);
        out.extend(
            v.iter()
                .map(|x| ((x / peak) * 255.0).clamp(0.0, 255.0) as u8),
        );
    }
    let tmp = path.with_extension("bin.tmp");
    std::fs::File::create(&tmp)?.write_all(&out)?;
    std::fs::rename(tmp, path)
}

/// Code point → first 16 hex digits of the SHA-256 of its raw `glyf` slice,
/// for every code point the (format 4) Unicode cmap maps.
pub fn glyf_hashes(data: &[u8]) -> Result<HashMap<u32, String>, String> {
    let u16_at = |i: usize| -> Result<u16, String> {
        data.get(i..i + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .ok_or_else(|| "truncated font".to_owned())
    };
    let u32_at = |i: usize| -> Result<u32, String> {
        data.get(i..i + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| "truncated font".to_owned())
    };
    let num_tables = u16_at(4)? as usize;
    let mut tables: HashMap<&[u8], usize> = HashMap::new();
    for i in 0..num_tables {
        let entry = 12 + i * 16;
        let tag = data.get(entry..entry + 4).ok_or("truncated font")?;
        tables.insert(tag, u32_at(entry + 8)? as usize);
    }
    let table = |t: &str| {
        tables
            .get(t.as_bytes())
            .copied()
            .ok_or_else(|| format!("missing {t} table"))
    };
    let (head, maxp, loca, glyf, cmap) = (
        table("head")?,
        table("maxp")?,
        table("loca")?,
        table("glyf")?,
        table("cmap")?,
    );
    let long_loca = u16_at(head + 50)? != 0;
    let num_glyphs = u16_at(maxp + 4)? as usize;
    let mut offsets = Vec::with_capacity(num_glyphs + 1);
    for g in 0..=num_glyphs {
        offsets.push(if long_loca {
            u32_at(loca + g * 4)? as usize
        } else {
            u16_at(loca + g * 2)? as usize * 2
        });
    }
    let subtables = u16_at(cmap + 2)? as usize;
    let mut sub = None;
    for i in 0..subtables {
        let rec = cmap + 4 + i * 8;
        let (platform, encoding) = (u16_at(rec)?, u16_at(rec + 2)?);
        if platform == 3 && (encoding == 1 || encoding == 10) {
            sub = Some(cmap + u32_at(rec + 4)? as usize);
            if encoding == 1 {
                break;
            }
        }
    }
    let sub = sub.ok_or("no Unicode cmap subtable")?;
    let format = u16_at(sub)?;
    if format != 4 {
        return Err(format!("unsupported cmap format {format}"));
    }
    let seg_count = u16_at(sub + 6)? as usize / 2;
    let end_base = sub + 14;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    let mut out = HashMap::new();
    for s in 0..seg_count {
        let start = u16_at(start_base + s * 2)? as u32;
        let end = u16_at(end_base + s * 2)? as u32;
        if start == 0xFFFF {
            break;
        }
        let delta = u16_at(delta_base + s * 2)? as i16 as i32;
        let range_offset = u16_at(range_base + s * 2)? as usize;
        for cp in start..=end {
            let gid = if range_offset == 0 {
                ((cp as i32 + delta) & 0xFFFF) as usize
            } else {
                let addr = range_base + s * 2 + range_offset + (cp - start) as usize * 2;
                match u16_at(addr)? {
                    0 => 0,
                    raw => ((raw as i32 + delta) & 0xFFFF) as usize,
                }
            };
            if gid == 0 || gid >= num_glyphs {
                continue;
            }
            let (a, b) = (offsets[gid], offsets[gid + 1]);
            if b > a && glyf + b <= data.len() {
                let digest = Sha256::digest(&data[glyf + a..glyf + b]);
                let hex: String = digest[..8].iter().map(|x| format!("{x:02x}")).collect();
                out.insert(cp, hex);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_map_has_the_glyph_pool() {
        assert_eq!(EXACT.len(), 200);
        assert_eq!(EXACT.get("02449098fe90197c"), Some(&'心'));
    }

    #[test]
    fn zero_width_marks_go() {
        let map = HashMap::from([('\u{EF64}', '面')]);
        assert_eq!(
            Decoder::decode_text("里\u{EF64}\u{200C}的人", &map),
            "里面的人"
        );
    }

    #[test]
    fn level1_characters() {
        let c = gb2312_level1();
        assert_eq!(c.len(), 3755);
        assert_eq!(c[0], '啊');
    }

    /// The shape matcher finds the reference font's own characters.
    #[test]
    fn shapes_match_themselves() {
        let Some((bytes, index)) = reference_font() else {
            return;
        };
        let font = FontRef::try_from_slice_and_index(&bytes, index).unwrap();
        let refs: Vec<(char, Fingerprint)> = ['已', '己', '面', '到', '他']
            .into_iter()
            .filter_map(|c| fingerprint(&font, c).map(|v| (c, v)))
            .collect();
        assert_eq!(refs.len(), 5);
        for (c, v) in &refs {
            let best = refs
                .iter()
                .max_by(|a, b| dot(v, &a.1).total_cmp(&dot(v, &b.1)))
                .unwrap();
            assert_eq!(best.0, *c);
            assert!(dot(v, &best.1) > 0.999);
        }
    }

    /// A real JJWXC font: every glyph is in the map.
    #[test]
    #[ignore = "downloads a JJWXC font"]
    fn live_font_is_fully_mapped() {
        let http = ureq::Agent::new_with_defaults();
        let d = Decoder::new(http, std::env::temp_dir());
        let ttf = d.download("jjwxcfont_9f9zd", "Mozilla/5.0").unwrap();
        let hashes = glyf_hashes(&ttf).unwrap();
        let pua: Vec<_> = hashes
            .keys()
            .filter(|cp| (0xE000..=0xF8FF).contains(*cp))
            .collect();
        assert_eq!(pua.len(), 200);
        assert!(hashes.values().filter(|h| EXACT.contains_key(*h)).count() >= 200);
    }
}
