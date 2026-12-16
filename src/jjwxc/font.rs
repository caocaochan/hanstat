//! JJWXC's VIP obfuscation font decoder on desktop: delegates TTF `glyf`
//! hashing, bundled `glyf_map.json` lookup, GB2312 level-1 set, and `"JJFP"`
//! cache I/O to [`hanstat_reading_core::catalogues::jjwxc`], keeping desktop's
//! `ureq` download and `ab_glyph` system-font rasterizer here.

use ab_glyph::{Font, FontRef, PxScale};
use hanstat_reading_core::catalogues::jjwxc as core;
pub use hanstat_reading_core::catalogues::jjwxc::{
    EXACT_GLYF_MAP as EXACT, Fingerprint, GRID, GRID_LEN, RENDER, decode_text, dot, gb2312_level1,
    glyf_hashes, read_ref_cache, write_ref_cache,
};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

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

    /// `raw` with its PUA characters replaced and the zero-width marks dropped.
    pub fn decode_text(raw: &str, map: &HashMap<char, char>) -> String {
        core::decode_text(raw, map)
    }

    /// PUA → real character for the font `name`, covering `needed` as far as it can.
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
        let (mut out, missing) = core::decode_exact_from_ttf(&ttf, needed)?;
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
            .take(core::FONT_LIMIT)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }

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
    {
        let path = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join(r"Fonts\msyh.ttc");
        Some((std::fs::read(path).ok()?, 0))
    }
    #[cfg(target_os = "macos")]
    {
        return Some((
            std::fs::read("/System/Library/Fonts/STHeiti Light.ttc").ok()?,
            1,
        ));
    }
    #[cfg(target_os = "linux")]
    {
        const CANDIDATES: &[(&str, u32)] = &[
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
            ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 2),
            (
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                2,
            ),
            ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
            ("/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc", 0),
            (
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
                0,
            ),
        ];
        for &(path, index) in CANDIDATES {
            if let Ok(bytes) = std::fs::read(path) {
                return Some((bytes, index));
            }
        }
        None
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
