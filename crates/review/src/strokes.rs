//! Character stroke-line data (Make Me a Hanzi & KanjiVG) and stroke checking
//! for the Review writing pad (`docs/review-plan.md` §9, `writing.png`).
//!
//! Only stroke centerlines (medians) are stored, normalized to a `0..=1024`
//! top-down coordinate space and zstd-compressed (~1–2 MB per language).
//! Characters without stroke data get a plain freehand pad.

use crate::{Error, Result, said};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

/// Normalized canvas coordinate space (`0.0..=1024.0`, top-left origin).
pub const GRID: f32 = 1024.0;
const MAGIC: &[u8; 4] = b"YSTR";
const FORMAT_VERSION: u8 = 2;
const RESAMPLE_POINTS: usize = 16;

pub const ZH_PACK_FILE: &str = "strokes-zh.zst";
pub const JA_PACK_FILE: &str = "strokes-ja.zst";

/// One stroke centerline as `(x, y)` points in `0..=1024` top-down coordinates.
pub type Stroke = Vec<[f32; 2]>;

/// Compact compiled stroke pack loaded in memory.
#[derive(Clone, Debug, Default)]
pub struct StrokePack {
    chars: HashMap<char, Vec<Stroke>>,
}

impl StrokePack {
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn get(&self, ch: char) -> Option<&[Stroke]> {
        self.chars.get(&ch).map(Vec::as_slice)
    }

    /// Decodes a compiled `.zst` stroke pack from in-memory bytes.
    pub fn from_zst_bytes(zst: &[u8]) -> Result<Self> {
        let mut decoder = zstd::stream::read::Decoder::new(zst)?;
        let mut buf = Vec::new();
        decoder.read_to_end(&mut buf)?;
        Self::decode(&buf)
    }

    /// Reads a compiled `.zst` stroke pack from disk.
    pub fn load(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let mut decoder = zstd::stream::read::Decoder::new(file)?;
        let mut buf = Vec::new();
        decoder.read_to_end(&mut buf)?;
        Self::decode(&buf)
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 9 || &bytes[0..4] != MAGIC {
            return said("Stroke data file is not valid.");
        }
        let ver = bytes[4];
        if ver != 1 && ver != FORMAT_VERSION {
            return said("Stroke data version is not supported.");
        }
        let count = u32::from_le_bytes(bytes[5..9].try_into().unwrap()) as usize;
        if count > (bytes.len() - 9) / 5 {
            return said("Stroke data header count exceeds payload size.");
        }
        let mut pos = 9usize;
        let mut chars = HashMap::with_capacity(count);
        let scale_u8 = GRID / 255.0;
        for _ in 0..count {
            if pos + 5 > bytes.len() {
                return said("Stroke data ended unexpectedly.");
            }
            let cp = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
            pos += 4;
            let n_strokes = bytes[pos] as usize;
            pos += 1;
            let mut strokes = Vec::with_capacity(n_strokes);
            for _ in 0..n_strokes {
                if pos + 1 > bytes.len() {
                    return said("Stroke data ended unexpectedly.");
                }
                let n_pts = bytes[pos] as usize;
                pos += 1;
                let mut pts = Vec::with_capacity(n_pts);
                if ver == 2 {
                    if pos + n_pts * 2 > bytes.len() {
                        return said("Stroke data ended unexpectedly.");
                    }
                    for _ in 0..n_pts {
                        let x = bytes[pos] as f32 * scale_u8;
                        let y = bytes[pos + 1] as f32 * scale_u8;
                        pos += 2;
                        pts.push([x, y]);
                    }
                } else {
                    if pos + n_pts * 4 > bytes.len() {
                        return said("Stroke data ended unexpectedly.");
                    }
                    for _ in 0..n_pts {
                        let x = u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap()) as f32;
                        let y =
                            u16::from_le_bytes(bytes[pos + 2..pos + 4].try_into().unwrap()) as f32;
                        pos += 4;
                        pts.push([x, y]);
                    }
                }
                strokes.push(pts);
            }
            if let Some(ch) = char::from_u32(cp) {
                chars.insert(ch, strokes);
            }
        }
        Ok(Self { chars })
    }

    fn write_zst(entries: &[(char, Vec<Vec<[u16; 2]>>)], dst: &Path) -> Result<()> {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = dst.with_extension("zst.part");
        let file = File::create(&tmp)?;
        let mut enc = zstd::stream::write::Encoder::new(file, 19)?;
        enc.write_all(MAGIC)?;
        enc.write_all(&[FORMAT_VERSION])?;
        enc.write_all(&(entries.len() as u32).to_le_bytes())?;
        let to_u8 = |v: u16| -> u8 { ((v as f32 / GRID) * 255.0).clamp(0.0, 255.0).round() as u8 };
        for (ch, strokes) in entries {
            enc.write_all(&(*ch as u32).to_le_bytes())?;
            let ns = strokes.len().min(u8::MAX as usize);
            enc.write_all(&[ns as u8])?;
            for s in strokes.iter().take(ns) {
                let np = s.len().min(u8::MAX as usize);
                enc.write_all(&[np as u8])?;
                for &[x, y] in s.iter().take(np) {
                    enc.write_all(&[to_u8(x), to_u8(y)])?;
                }
            }
        }
        enc.finish()?;
        if dst.exists() {
            let _ = std::fs::remove_file(dst);
        }
        std::fs::rename(&tmp, dst)?;
        Ok(())
    }
}

static BUNDLED_ZH: &[u8] = include_bytes!("../data/strokes-zh.zst");
static BUNDLED_JA: &[u8] = include_bytes!("../data/strokes-ja.zst");

/// Holds the Chinese and Japanese stroke packs (bundled and decoded lazily).
#[derive(Clone, Debug, Default)]
pub struct StrokeLibrary {
    pub zh: Option<StrokePack>,
    pub ja: Option<StrokePack>,
}

impl StrokeLibrary {
    /// Returns the bundled Make Me a Hanzi (Chinese) and KanjiVG (Japanese)
    /// stroke packs, decoded lazily on first call.
    pub fn bundled() -> &'static Self {
        static LIB: std::sync::OnceLock<StrokeLibrary> = std::sync::OnceLock::new();
        LIB.get_or_init(|| Self {
            zh: StrokePack::from_zst_bytes(BUNDLED_ZH).ok(),
            ja: StrokePack::from_zst_bytes(BUNDLED_JA).ok(),
        })
    }

    /// Loads whichever compiled packs exist inside `models_dir`.
    pub fn load_from(models_dir: &Path) -> Self {
        let zh_path = pack_path(models_dir, StrokeLang::Zh);
        let ja_path = pack_path(models_dir, StrokeLang::Ja);
        Self {
            zh: zh_path
                .is_file()
                .then(|| StrokePack::load(&zh_path).ok())
                .flatten(),
            ja: ja_path
                .is_file()
                .then(|| StrokePack::load(&ja_path).ok())
                .flatten(),
        }
    }

    pub fn has_any(&self) -> bool {
        self.zh.is_some() || self.ja.is_some()
    }

    /// Looks up stroke medians for `ch`, preferring the pack matching `prefer_ja`.
    pub fn get(&self, ch: char, prefer_ja: bool) -> Option<&[Stroke]> {
        let (first, second) = if prefer_ja {
            (&self.ja, &self.zh)
        } else {
            (&self.zh, &self.ja)
        };
        first
            .as_ref()
            .and_then(|p| p.get(ch))
            .or_else(|| second.as_ref().and_then(|p| p.get(ch)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeLang {
    Zh,
    Ja,
}

/// Canonical path of a compiled stroke pack inside the app's models folder.
pub fn pack_path(models_dir: &Path, lang: StrokeLang) -> PathBuf {
    match lang {
        StrokeLang::Zh => models_dir.join("strokes-zh").join(ZH_PACK_FILE),
        StrokeLang::Ja => models_dir.join("strokes-ja").join(JA_PACK_FILE),
    }
}

/// Compiles Make Me a Hanzi `graphics.txt` (NDJSON) into a compact `.zst`
/// stroke-medians-only pack. Streams line by line so memory stays tiny.
pub fn compile_makemeahanzi(src: &Path, dst: &Path) -> Result<usize> {
    #[derive(Deserialize)]
    struct Line {
        character: String,
        medians: Vec<Vec<[f32; 2]>>,
    }

    let file = File::open(src)?;
    let reader = BufReader::new(file);
    let mut entries: Vec<(char, Vec<Vec<[u16; 2]>>)> = Vec::with_capacity(10_000);
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<Line>(trimmed) else {
            continue;
        };
        let mut chars = parsed.character.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            continue;
        };
        if parsed.medians.is_empty() {
            continue;
        }
        let strokes: Vec<Vec<[u16; 2]>> = parsed
            .medians
            .into_iter()
            .filter(|m| !m.is_empty())
            .map(|median| {
                median
                    .into_iter()
                    .map(|[x, y]| {
                        // Make Me a Hanzi uses SVG transform scale(1,-1) translate(0,-900).
                        let nx = x.clamp(0.0, GRID).round() as u16;
                        let ny = (900.0 - y).clamp(0.0, GRID).round() as u16;
                        [nx, ny]
                    })
                    .collect()
            })
            .collect();
        if !strokes.is_empty() {
            entries.push((ch, strokes));
        }
    }
    entries.sort_by_key(|(c, _)| *c);
    entries.dedup_by_key(|(c, _)| *c);
    let count = entries.len();
    StrokePack::write_zst(&entries, dst)?;
    Ok(count)
}

/// Compiles a KanjiVG zip archive (`kanjivg-*-main.zip`) into a compact `.zst`
/// stroke-medians-only pack normalized to `0..=1024`.
pub fn compile_kanjivg_zip(zip_path: &Path, dst: &Path) -> Result<usize> {
    let file = File::open(zip_path)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| Error::Said(format!("Invalid KanjiVG archive: {e}")))?;
    let mut entries: Vec<(char, Vec<Vec<[u16; 2]>>)> = Vec::with_capacity(7_000);
    let mut svg = String::new();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| Error::Said(format!("KanjiVG entry error: {e}")))?;
        let name = match entry.name() {
            Ok(n) => n.into_owned(),
            Err(_) => continue,
        };
        if !name.ends_with(".svg") {
            continue;
        }
        let stem = name
            .rsplit('/')
            .next()
            .unwrap_or(&name)
            .trim_end_matches(".svg");
        // Skip variant files like `06728-Kaisho.svg`; keep canonical hex codepoints.
        if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(cp) = u32::from_str_radix(stem, 16) else {
            continue;
        };
        let Some(ch) = char::from_u32(cp) else {
            continue;
        };
        svg.clear();
        entry.read_to_string(&mut svg)?;
        let strokes = parse_kanjivg_svg(&svg);
        if !strokes.is_empty() {
            entries.push((ch, strokes));
        }
    }
    entries.sort_by_key(|(c, _)| *c);
    entries.dedup_by_key(|(c, _)| *c);
    let count = entries.len();
    StrokePack::write_zst(&entries, dst)?;
    Ok(count)
}

fn parse_kanjivg_svg(svg: &str) -> Vec<Vec<[u16; 2]>> {
    // Only read paths inside StrokePaths (before StrokeNumbers).
    let section = svg.split("StrokeNumbers").next().unwrap_or(svg);
    let mut strokes = Vec::new();
    let mut rest = section;
    while let Some(idx) = rest.find("<path") {
        rest = &rest[idx + 5..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if let Some(d) = extract_attr(tag, "d") {
            let pts = sample_svg_path(d, GRID / 109.0);
            if pts.len() >= 2 {
                strokes.push(pts);
            }
        }
    }
    strokes
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let mut rest = tag;
    while let Some(idx) = rest.find(&needle) {
        let boundary_ok = idx == 0 || rest.as_bytes()[idx - 1].is_ascii_whitespace();
        let after = &rest[idx + needle.len()..];
        if boundary_ok {
            let end = after.find('"')?;
            return Some(&after[..end]);
        }
        rest = after;
    }
    None
}

/// Samples an SVG stroke path (`M/m/L/l/H/h/V/v/C/c/S/s/Q/q/T/t`) into a
/// polyline of `[u16; 2]` points scaled by `scale` and clamped to `0..=1024`.
fn sample_svg_path(d: &str, scale: f32) -> Vec<[u16; 2]> {
    let tokens = tokenize_svg_path(d);
    let mut pts: Vec<[f32; 2]> = Vec::new();
    let mut cur = [0.0f32, 0.0f32];
    let mut last_ctrl: Option<[f32; 2]> = None;
    let mut last_cmd = ' ';
    let mut i = 0usize;
    let mut cmd = ' ';

    let next_f = |tokens: &[SvgTok], i: &mut usize| -> Option<f32> {
        match tokens.get(*i) {
            Some(SvgTok::Num(v)) => {
                *i += 1;
                Some(*v)
            }
            _ => None,
        }
    };

    while i < tokens.len() {
        if let SvgTok::Cmd(c) = tokens[i] {
            cmd = c;
            i += 1;
        }
        match cmd {
            'M' | 'm' => {
                let (Some(x), Some(y)) = (next_f(&tokens, &mut i), next_f(&tokens, &mut i)) else {
                    break;
                };
                cur = if cmd == 'm' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                pts.push(cur);
                last_ctrl = None;
                last_cmd = cmd;
                // Subsequent coordinate pairs after M/m are implicit L/l.
                cmd = if cmd == 'm' { 'l' } else { 'L' };
            }
            'L' | 'l' => {
                let (Some(x), Some(y)) = (next_f(&tokens, &mut i), next_f(&tokens, &mut i)) else {
                    break;
                };
                cur = if cmd == 'l' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                pts.push(cur);
                last_ctrl = None;
                last_cmd = cmd;
            }
            'H' | 'h' => {
                let Some(x) = next_f(&tokens, &mut i) else {
                    break;
                };
                cur[0] = if cmd == 'h' { cur[0] + x } else { x };
                pts.push(cur);
                last_ctrl = None;
                last_cmd = cmd;
            }
            'V' | 'v' => {
                let Some(y) = next_f(&tokens, &mut i) else {
                    break;
                };
                cur[1] = if cmd == 'v' { cur[1] + y } else { y };
                pts.push(cur);
                last_ctrl = None;
                last_cmd = cmd;
            }
            'C' | 'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                ) else {
                    break;
                };
                let (p1, p2, p3) = if cmd == 'c' {
                    (
                        [cur[0] + x1, cur[1] + y1],
                        [cur[0] + x2, cur[1] + y2],
                        [cur[0] + x, cur[1] + y],
                    )
                } else {
                    ([x1, y1], [x2, y2], [x, y])
                };
                sample_cubic(cur, p1, p2, p3, 5, &mut pts);
                cur = p3;
                last_ctrl = Some(p2);
                last_cmd = cmd;
            }
            'S' | 's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                ) else {
                    break;
                };
                let p1 = if matches!(last_cmd, 'C' | 'c' | 'S' | 's') {
                    if let Some(prev) = last_ctrl {
                        [2.0 * cur[0] - prev[0], 2.0 * cur[1] - prev[1]]
                    } else {
                        cur
                    }
                } else {
                    cur
                };
                let (p2, p3) = if cmd == 's' {
                    ([cur[0] + x2, cur[1] + y2], [cur[0] + x, cur[1] + y])
                } else {
                    ([x2, y2], [x, y])
                };
                sample_cubic(cur, p1, p2, p3, 5, &mut pts);
                cur = p3;
                last_ctrl = Some(p2);
                last_cmd = cmd;
            }
            'Q' | 'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                ) else {
                    break;
                };
                let (p1, p2) = if cmd == 'q' {
                    ([cur[0] + x1, cur[1] + y1], [cur[0] + x, cur[1] + y])
                } else {
                    ([x1, y1], [x, y])
                };
                sample_quad(cur, p1, p2, 4, &mut pts);
                cur = p2;
                last_ctrl = Some(p1);
                last_cmd = cmd;
            }
            'T' | 't' => {
                let (Some(x), Some(y)) = (next_f(&tokens, &mut i), next_f(&tokens, &mut i)) else {
                    break;
                };
                let p1 = if matches!(last_cmd, 'Q' | 'q' | 'T' | 't') {
                    if let Some(prev) = last_ctrl {
                        [2.0 * cur[0] - prev[0], 2.0 * cur[1] - prev[1]]
                    } else {
                        cur
                    }
                } else {
                    cur
                };
                let p2 = if cmd == 't' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                sample_quad(cur, p1, p2, 4, &mut pts);
                cur = p2;
                last_ctrl = Some(p1);
                last_cmd = cmd;
            }
            'Z' | 'z' => {
                last_ctrl = None;
                last_cmd = cmd;
            }
            _ => {
                i += 1;
            }
        }
    }

    // Simplify to at most ~12 points for tiny pack size while preserving shape.
    let scaled: Vec<[f32; 2]> = pts
        .into_iter()
        .map(|[x, y]| [(x * scale).clamp(0.0, GRID), (y * scale).clamp(0.0, GRID)])
        .collect();
    let compact = if scaled.len() > 12 {
        resample(&scaled, 12)
    } else {
        scaled
    };
    compact
        .into_iter()
        .map(|[x, y]| [x.round() as u16, y.round() as u16])
        .collect()
}

fn sample_cubic(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
    steps: usize,
    out: &mut Vec<[f32; 2]>,
) {
    for s in 1..=steps {
        let t = s as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0[0]
            + 3.0 * u * u * t * p1[0]
            + 3.0 * u * t * t * p2[0]
            + t * t * t * p3[0];
        let y = u * u * u * p0[1]
            + 3.0 * u * u * t * p1[1]
            + 3.0 * u * t * t * p2[1]
            + t * t * t * p3[1];
        out.push([x, y]);
    }
}

fn sample_quad(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], steps: usize, out: &mut Vec<[f32; 2]>) {
    for s in 1..=steps {
        let t = s as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0];
        let y = u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1];
        out.push([x, y]);
    }
}

enum SvgTok {
    Cmd(char),
    Num(f32),
}

fn tokenize_svg_path(d: &str) -> Vec<SvgTok> {
    let bytes = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            out.push(SvgTok::Cmd(b as char));
            i += 1;
            continue;
        }
        let start = i;
        if b == b'-' || b == b'+' {
            i += 1;
        }
        let mut seen_dot = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_digit() {
                i += 1;
            } else if c == b'.' && !seen_dot {
                seen_dot = true;
                i += 1;
            } else if (c == b'e' || c == b'E') && i > start {
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
            } else {
                break;
            }
        }
        if i > start
            && let Ok(v) = d[start..i].parse::<f32>()
        {
            out.push(SvgTok::Num(v));
        } else {
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------- checking

/// Result of checking a drawn stroke against an expected stroke median.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrokeOutcome {
    /// Accepted: order, direction, and position match.
    Matched,
    /// Rejected: wrong direction, wrong stroke, or too far from the target.
    Missed { backwards: bool },
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

fn path_len(pts: &[[f32; 2]]) -> f32 {
    pts.windows(2).map(|w| dist(w[0], w[1])).sum()
}

fn resample(pts: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    if pts.is_empty() || n == 0 {
        return Vec::new();
    }
    if pts.len() == 1 || n == 1 {
        return vec![pts[0]; n];
    }
    let total = path_len(pts);
    if total < 1e-4 {
        return vec![pts[0]; n];
    }
    let mut out = Vec::with_capacity(n);
    out.push(pts[0]);
    let step = total / (n - 1) as f32;
    let mut seg = 0usize;
    let mut seg_acc = 0.0f32;
    let mut seg_len = dist(pts[0], pts[1]);
    for k in 1..n - 1 {
        let target = step * k as f32;
        while seg + 1 < pts.len() - 1 && seg_acc + seg_len < target {
            seg_acc += seg_len;
            seg += 1;
            seg_len = dist(pts[seg], pts[seg + 1]);
        }
        let t = if seg_len > 1e-5 {
            ((target - seg_acc) / seg_len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = pts[seg];
        let b = pts[(seg + 1).min(pts.len() - 1)];
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out.push(*pts.last().unwrap());
    out
}

/// Checks whether a user-drawn stroke (in `0..=1024` coordinates) matches the
/// expected stroke by direction, start/end location, and path shape.
pub fn check_stroke(drawn: &[[f32; 2]], expected: &[[f32; 2]]) -> StrokeOutcome {
    if drawn.len() < 2 || expected.len() < 2 {
        return StrokeOutcome::Missed { backwards: false };
    }
    let d_len = path_len(drawn);
    let e_len = path_len(expected);
    let min_len = if e_len < 130.0 { 16.0 } else { 36.0 };
    if d_len < min_len {
        return StrokeOutcome::Missed { backwards: false };
    }

    let d_pts = resample(drawn, RESAMPLE_POINTS);
    let e_pts = resample(expected, RESAMPLE_POINTS);

    // Overall direction cosine similarity.
    let dv = [
        d_pts[RESAMPLE_POINTS - 1][0] - d_pts[0][0],
        d_pts[RESAMPLE_POINTS - 1][1] - d_pts[0][1],
    ];
    let ev = [
        e_pts[RESAMPLE_POINTS - 1][0] - e_pts[0][0],
        e_pts[RESAMPLE_POINTS - 1][1] - e_pts[0][1],
    ];
    let dv_mag = (dv[0] * dv[0] + dv[1] * dv[1]).sqrt();
    let ev_mag = (ev[0] * ev[0] + ev[1] * ev[1]).sqrt();
    let end_cos = if dv_mag > 12.0 && ev_mag > 12.0 {
        (dv[0] * ev[0] + dv[1] * ev[1]) / (dv_mag * ev_mag)
    } else {
        1.0
    };

    // Average pointwise distance in forward vs reversed direction.
    let fwd_mean: f32 = d_pts
        .iter()
        .zip(&e_pts)
        .map(|(&a, &b)| dist(a, b))
        .sum::<f32>()
        / RESAMPLE_POINTS as f32;
    let rev_mean: f32 = d_pts
        .iter()
        .rev()
        .zip(&e_pts)
        .map(|(&a, &b)| dist(a, b))
        .sum::<f32>()
        / RESAMPLE_POINTS as f32;

    if end_cos < -0.25 && rev_mean + 35.0 < fwd_mean {
        return StrokeOutcome::Missed { backwards: true };
    }

    // Segment tangent agreement (handles bent strokes like 乙 or 乛 where start->end is short).
    let mut seg_cos_sum = 0.0f32;
    let mut seg_count = 0usize;
    for k in 0..RESAMPLE_POINTS - 1 {
        let a = [d_pts[k + 1][0] - d_pts[k][0], d_pts[k + 1][1] - d_pts[k][1]];
        let b = [e_pts[k + 1][0] - e_pts[k][0], e_pts[k + 1][1] - e_pts[k][1]];
        let am = (a[0] * a[0] + a[1] * a[1]).sqrt();
        let bm = (b[0] * b[0] + b[1] * b[1]).sqrt();
        if am > 1e-3 && bm > 1e-3 {
            seg_cos_sum += (a[0] * b[0] + a[1] * b[1]) / (am * bm);
            seg_count += 1;
        }
    }
    let avg_seg_cos = if seg_count > 0 {
        seg_cos_sum / seg_count as f32
    } else {
        1.0
    };
    if avg_seg_cos < 0.15 {
        let backwards = avg_seg_cos < -0.25 && rev_mean < fwd_mean;
        return StrokeOutcome::Missed { backwards };
    }

    let start_d = dist(d_pts[0], e_pts[0]);
    let end_d = dist(d_pts[RESAMPLE_POINTS - 1], e_pts[RESAMPLE_POINTS - 1]);
    let len_ratio = d_len / e_len.max(40.0);

    // Human-friendly tolerance for mouse, finger, and stylus.
    let endpoint_tol = (240.0 + e_len * 0.12).min(320.0);
    let mean_tol = 215.0;
    let ok = start_d <= endpoint_tol
        && end_d <= endpoint_tol
        && fwd_mean <= mean_tol
        && (0.35..=2.4).contains(&len_ratio);

    if ok {
        StrokeOutcome::Matched
    } else {
        StrokeOutcome::Missed { backwards: false }
    }
}

/// Extracts CJK ideographs and Japanese kana characters from a word for guided
/// writing practice (in order, skipping spaces and punctuation).
pub fn drawable_chars(word: &str) -> Vec<char> {
    word.chars().filter(|&c| is_drawable_char(c)).collect()
}

pub fn is_kanji_or_hanzi(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF // CJK Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0x20000..=0x2CEAF // CJK Extensions B–E
    )
}

pub fn is_drawable_char(c: char) -> bool {
    is_kanji_or_hanzi(c)
        || matches!(
            c as u32,
            0x3041..=0x3096 // Hiragana
                | 0x30A1..=0x30FA // Katakana
        )
}

/// Returns `(byte_offset, char)` pairs to practise writing for a Writing card.
///
/// - Japanese (`prefer_ja == true`): kanji only when the word contains any kanji
///   (e.g. `食べる` -> `[(0, '食')]`, leaving okurigana visible in the sentence);
///   kana-only words (e.g. `ありがとう`) fall back to their kana characters.
/// - Chinese (`prefer_ja == false`): all hanzi characters.
/// - Other scripts (e.g. Hangul or Latin words): falls back to alphanumeric
///   characters so the freehand pad still works.
pub fn writing_targets(word: &str, prefer_ja: bool) -> Vec<(usize, char)> {
    let kanji: Vec<(usize, char)> = word
        .char_indices()
        .filter(|&(_, c)| is_kanji_or_hanzi(c))
        .collect();
    if !kanji.is_empty() {
        return kanji;
    }
    let drawable: Vec<(usize, char)> = word
        .char_indices()
        .filter(|&(_, c)| is_drawable_char(c))
        .collect();
    if !drawable.is_empty() {
        return drawable;
    }
    let _ = prefer_ja;
    word.char_indices()
        .filter(|&(_, c)| c.is_alphanumeric())
        .collect()
}

/// Saved per-character drawing progress inside a multi-character [`WritingPad`].
#[derive(Clone, Debug, Default)]
struct CharSlot {
    expected: Option<Vec<Stroke>>,
    done_strokes: usize,
    drawn: Vec<Stroke>,
    misses: u8,
    show_hint: bool,
    feedback: Option<&'static str>,
}

/// Interactive writing-pad state shared by Desktop and Android.
#[derive(Clone, Debug)]
pub struct WritingPad {
    pub chars: Vec<char>,
    pub index: usize,
    /// Guided expected strokes for the active character, or `None` for plain freehand.
    pub expected: Option<Vec<Stroke>>,
    /// How many expected strokes have been matched (guided mode).
    pub done_strokes: usize,
    /// User's accepted/freehand strokes (in `0..=1024` coordinates).
    pub drawn: Vec<Stroke>,
    /// Consecutive misses on the current stroke; shows a hint automatically after 2.
    pub misses: u8,
    /// Whether the guide for the next stroke is currently shown.
    pub show_hint: bool,
    /// Short feedback after the last stroke (e.g. "Draw the other way").
    pub feedback: Option<&'static str>,
    /// Total hints shown across this pad (manual "Show next stroke" + auto-hint after 2 misses).
    pub hints_used: u32,
    slots: Vec<Option<CharSlot>>,
}

impl WritingPad {
    pub fn new(word: &str, lib: &StrokeLibrary, prefer_ja: bool) -> Self {
        Self::new_targets(drawable_chars(word), lib, prefer_ja)
    }

    pub fn new_targets(chars: Vec<char>, lib: &StrokeLibrary, prefer_ja: bool) -> Self {
        let len = chars.len();
        let mut pad = Self {
            chars,
            index: 0,
            expected: None,
            done_strokes: 0,
            drawn: Vec::new(),
            misses: 0,
            show_hint: false,
            feedback: None,
            hints_used: 0,
            slots: vec![None; len],
        };
        pad.load_current(lib, prefer_ja);
        pad
    }

    pub fn current_char(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    /// Whether character slot `idx` has all expected strokes completed (or at
    /// least one freehand stroke when no stroke data exists for that character).
    pub fn is_slot_complete(&self, idx: usize) -> bool {
        if idx == self.index {
            return if self.is_guided() {
                self.is_complete()
            } else {
                !self.drawn.is_empty()
            };
        }
        self.slots
            .get(idx)
            .and_then(|s| s.as_ref())
            .is_some_and(|s| match s.expected.as_ref() {
                Some(e) if !e.is_empty() => s.done_strokes >= e.len(),
                _ => !s.drawn.is_empty(),
            })
    }

    /// Whether every character slot in this pad has been completed.
    pub fn all_complete(&self) -> bool {
        !self.chars.is_empty() && (0..self.chars.len()).all(|i| self.is_slot_complete(i))
    }

    /// Index of the next incomplete character slot (searching after `index`, then wrapping).
    pub fn next_incomplete(&self) -> Option<usize> {
        if self.chars.len() <= 1 {
            return None;
        }
        ((self.index + 1)..self.chars.len())
            .chain(0..self.index)
            .find(|&i| !self.is_slot_complete(i))
    }

    fn save_active_slot(&mut self) {
        if let Some(slot) = self.slots.get_mut(self.index) {
            *slot = Some(CharSlot {
                expected: self.expected.clone(),
                done_strokes: self.done_strokes,
                drawn: self.drawn.clone(),
                misses: self.misses,
                show_hint: self.show_hint,
                feedback: self.feedback,
            });
        }
    }

    pub fn select_char(&mut self, index: usize, lib: &StrokeLibrary, prefer_ja: bool) {
        if index < self.chars.len() && index != self.index {
            self.save_active_slot();
            self.index = index;
            if let Some(Some(saved)) = self.slots.get(index).cloned() {
                self.expected = saved.expected;
                self.done_strokes = saved.done_strokes;
                self.drawn = saved.drawn;
                self.misses = saved.misses;
                self.show_hint = saved.show_hint;
                self.feedback = saved.feedback;
            } else {
                self.load_current(lib, prefer_ja);
            }
        }
    }

    pub fn load_current(&mut self, lib: &StrokeLibrary, prefer_ja: bool) {
        self.expected = self
            .current_char()
            .and_then(|ch| lib.get(ch, prefer_ja))
            .map(|s| s.to_vec());
        self.done_strokes = 0;
        self.drawn.clear();
        self.misses = 0;
        self.show_hint = false;
        self.feedback = None;
    }

    pub fn is_guided(&self) -> bool {
        self.expected.as_ref().is_some_and(|e| !e.is_empty())
    }

    pub fn total_strokes(&self) -> usize {
        self.expected.as_ref().map_or(0, Vec::len)
    }

    pub fn is_complete(&self) -> bool {
        self.is_guided() && self.done_strokes >= self.total_strokes()
    }

    /// Returns the active hint stroke (next expected stroke) if hint is shown.
    pub fn hint_stroke(&self) -> Option<&Stroke> {
        if !self.show_hint {
            return None;
        }
        self.expected.as_ref()?.get(self.done_strokes)
    }

    /// Submits a finished stroke in `0..=1024` coordinates. When `snap` is
    /// `true`, accepted strokes snap cleanly to the expected median; when
    /// `false`, the user's raw drawn stroke is kept so they can inspect their
    /// own handwriting.
    pub fn submit(&mut self, stroke: Stroke, snap: bool) -> StrokeOutcome {
        if stroke.len() < 2 {
            return StrokeOutcome::Missed { backwards: false };
        }
        let Some(expected) = self.expected.as_ref() else {
            // Plain freehand pad: accept every stroke.
            self.drawn.push(stroke);
            self.feedback = None;
            return StrokeOutcome::Matched;
        };
        let Some(target) = expected.get(self.done_strokes) else {
            return StrokeOutcome::Matched;
        };
        let outcome = check_stroke(&stroke, target);
        match outcome {
            StrokeOutcome::Matched => {
                self.drawn.push(if snap { target.clone() } else { stroke });
                self.done_strokes += 1;
                self.misses = 0;
                self.show_hint = false;
                self.feedback = if self.done_strokes == expected.len() {
                    Some("Complete!")
                } else {
                    None
                };
            }
            StrokeOutcome::Missed { backwards } => {
                self.misses = self.misses.saturating_add(1);
                if self.misses >= 2 && !self.show_hint {
                    self.show_hint = true;
                    self.hints_used = self.hints_used.saturating_add(1);
                }
                self.feedback = Some(if backwards {
                    "Try the other direction."
                } else if self.misses >= 2 {
                    "Follow the highlighted stroke."
                } else {
                    "Try that stroke again."
                });
            }
        }
        outcome
    }

    pub fn show_next_stroke(&mut self) {
        if self.is_guided() && !self.is_complete() {
            if !self.show_hint {
                self.hints_used = self.hints_used.saturating_add(1);
            }
            self.show_hint = true;
            self.feedback = None;
        }
    }

    pub fn undo_stroke(&mut self) {
        if self.drawn.pop().is_some() {
            if self.is_guided() {
                self.done_strokes = self.done_strokes.saturating_sub(1);
            }
            self.misses = 0;
            self.show_hint = false;
            self.feedback = None;
        }
    }

    pub fn clear(&mut self) {
        self.drawn.clear();
        self.done_strokes = 0;
        self.misses = 0;
        self.show_hint = false;
        self.feedback = None;
    }

    pub fn status_line(&self) -> String {
        if let Some(expected) = self.expected.as_ref() {
            let total = expected.len();
            if self.done_strokes >= total {
                format!("All {total} strokes done")
            } else {
                format!("Stroke {} of {total}", self.done_strokes + 1)
            }
        } else {
            "Freehand pad".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn stroke_checker_accepts_good_stroke_and_catches_backwards() {
        // Horizontal bar across the middle (like stroke 1 of 木).
        let target = vec![[180.0, 380.0], [512.0, 370.0], [840.0, 360.0]];
        let good = vec![[200.0, 395.0], [500.0, 380.0], [810.0, 375.0]];
        let backwards = vec![[820.0, 365.0], [500.0, 375.0], [195.0, 385.0]];
        let wrong = vec![[512.0, 120.0], [512.0, 500.0], [512.0, 900.0]];

        assert_eq!(check_stroke(&good, &target), StrokeOutcome::Matched);
        assert_eq!(
            check_stroke(&backwards, &target),
            StrokeOutcome::Missed { backwards: true }
        );
        assert_eq!(
            check_stroke(&wrong, &target),
            StrokeOutcome::Missed { backwards: false }
        );
    }

    #[test]
    fn pad_shows_hint_after_two_misses() {
        let mut chars = HashMap::new();
        chars.insert(
            '一',
            vec![vec![[180.0, 512.0], [512.0, 512.0], [840.0, 512.0]]],
        );
        let lib = StrokeLibrary {
            zh: Some(StrokePack { chars }),
            ja: None,
        };
        let mut pad = WritingPad::new("一", &lib, false);
        assert!(pad.is_guided());
        assert!(!pad.show_hint);

        let wrong = vec![[512.0, 120.0], [512.0, 900.0]];
        assert_eq!(
            pad.submit(wrong.clone(), true),
            StrokeOutcome::Missed { backwards: false }
        );
        assert!(!pad.show_hint);
        assert_eq!(
            pad.submit(wrong, true),
            StrokeOutcome::Missed { backwards: false }
        );
        assert!(pad.show_hint);
        assert!(pad.hint_stroke().is_some());

        let right = vec![[200.0, 520.0], [820.0, 505.0]];
        assert_eq!(pad.submit(right.clone(), false), StrokeOutcome::Matched);
        assert!(pad.is_complete());
        assert!(!pad.show_hint);
        assert_eq!(pad.drawn[0], right);

        pad.undo_stroke();
        assert!(!pad.is_complete());
        assert_eq!(pad.done_strokes, 0);
        assert_eq!(pad.submit(right, true), StrokeOutcome::Matched);
        assert_eq!(
            pad.drawn[0],
            vec![[180.0, 512.0], [512.0, 512.0], [840.0, 512.0]]
        );
    }

    #[test]
    fn switching_multi_char_slots_preserves_written_strokes() {
        let mut chars = HashMap::new();
        chars.insert('一', vec![vec![[180.0, 512.0], [840.0, 512.0]]]);
        chars.insert(
            '二',
            vec![
                vec![[220.0, 360.0], [800.0, 360.0]],
                vec![[160.0, 660.0], [860.0, 660.0]],
            ],
        );
        let lib = StrokeLibrary {
            zh: Some(StrokePack { chars }),
            ja: None,
        };
        let mut pad = WritingPad::new("一二", &lib, false);
        assert_eq!(
            pad.submit(vec![[200.0, 515.0], [820.0, 510.0]], false),
            StrokeOutcome::Matched
        );
        assert!(pad.is_complete());
        pad.select_char(1, &lib, false);
        assert!(pad.is_slot_complete(0));
        assert!(!pad.is_complete());
        assert!(pad.drawn.is_empty());
        pad.select_char(0, &lib, false);
        assert!(pad.is_complete());
        assert_eq!(pad.drawn.len(), 1);
    }

    #[test]
    fn bundled_packs_load_and_contain_chinese_and_japanese_chars() {
        let lib = StrokeLibrary::bundled();
        assert!(lib.zh.as_ref().is_some_and(|p| p.len() >= 9_000));
        assert!(lib.ja.as_ref().is_some_and(|p| p.len() >= 6_000));
        assert_eq!(lib.get('木', false).map(|s| s.len()), Some(4));
        assert_eq!(lib.get('木', true).map(|s| s.len()), Some(4));
        assert!(lib.get('あ', true).is_some());
    }

    #[test]
    fn compiles_real_makemeahanzi_and_kanjivg_if_present() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let zh_src = root.join("docs/review-decks/strokes-zh/graphics.txt");
        let ja_src = root.join("docs/review-decks/strokes-ja/kanjivg-main.zip");
        let dir = tempdir().unwrap();

        if zh_src.is_file() {
            let dst = dir.path().join(ZH_PACK_FILE);
            let n = compile_makemeahanzi(&zh_src, &dst).unwrap();
            assert!(n >= 9_000, "expected >=9000 zh chars, got {n}");
            let size = std::fs::metadata(&dst).unwrap().len();
            eprintln!(
                "strokes-zh.zst: {n} chars, {size} bytes ({:.2} MB)",
                size as f64 / 1_048_576.0
            );
            assert!(size < 3_500_000, "zh pack too large: {size} bytes");
            let pack = StrokePack::load(&dst).unwrap();
            assert_eq!(pack.len(), n);
            let mu = pack.get('木').expect("木 in zh pack");
            assert_eq!(mu.len(), 4);
        }

        if ja_src.is_file() {
            let dst = dir.path().join(JA_PACK_FILE);
            let n = compile_kanjivg_zip(&ja_src, &dst).unwrap();
            assert!(n >= 6_000, "expected >=6000 ja chars, got {n}");
            let size = std::fs::metadata(&dst).unwrap().len();
            eprintln!(
                "strokes-ja.zst: {n} chars, {size} bytes ({:.2} MB)",
                size as f64 / 1_048_576.0
            );
            assert!(size < 3_500_000, "ja pack too large: {size} bytes");
            let pack = StrokePack::load(&dst).unwrap();
            assert_eq!(pack.len(), n);
            let mu = pack.get('木').expect("木 in ja pack");
            assert_eq!(mu.len(), 4);
        }
    }
}
