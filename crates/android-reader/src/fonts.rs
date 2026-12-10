//! The font files that can show Chinese or Korean, for the reader's font
//! choice on Android: the system's, downloaded ones and the user's own.
//!
//! A port of the desktop's table reading (`src/reader/fonts.rs`, kept apart
//! because editing `src/` changes the desktop analysis fingerprint): `name`
//! for the family, `OS/2` for weight and style, `fvar` for a weight axis and
//! `cmap` for Chinese and Hangul coverage. A few small reads a file.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// One face of a family: a file, and its index in a collection.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontFaceInfo {
    pub path: String,
    pub index: u32,
    pub weight: u16,
    pub italic: bool,
    /// The weight axis' range of a variable face; both 0 without one.
    pub axis_min: u16,
    pub axis_max: u16,
    /// Upright named weight instances from OpenType `fvar` (sorted, distinct).
    pub named_weights: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontFamilyInfo {
    /// The English (or first) family name: what settings store.
    pub name: String,
    /// The Chinese name, if the font has one that differs.
    pub local: Option<String>,
    /// It draws Chinese (a face has 我的国 or 我的國).
    pub chinese: bool,
    /// It draws Hangul (a face has 가한글).
    pub hangul: bool,
    pub faces: Vec<FontFaceInfo>,
}

/// The families of the font `paths` that draw Chinese or Hangul, by name
/// (case folded), sorted by name. Unreadable files are skipped.
#[uniffi::export]
pub fn scan_font_files(paths: Vec<String>) -> Vec<FontFamilyInfo> {
    let mut by_name: BTreeMap<String, FontFamilyInfo> = BTreeMap::new();
    for path in paths {
        for (names, scripts, face) in read_faces(&path).unwrap_or_default() {
            let e = by_name
                .entry(names.0.to_lowercase())
                .or_insert_with(|| FontFamilyInfo {
                    name: names.0.clone(),
                    local: None,
                    chinese: false,
                    hangul: false,
                    faces: Vec::new(),
                });
            if e.local.is_none() {
                e.local = names.1.filter(|l| *l != e.name);
            }
            e.chinese |= scripts.0;
            e.hangul |= scripts.1;
            if !e
                .faces
                .iter()
                .any(|f| f.path == face.path && f.index == face.index)
            {
                e.faces.push(face);
            }
        }
    }
    by_name.into_values().collect()
}

/// One file of a downloadable font, pinned by size and SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontDownloadFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// A font the reader offers to download, from its author's own release.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontDownload {
    /// Stable id: the download folder's name and the preview's
    /// (`font_preview_<id with _ for ->.png`).
    pub id: String,
    /// The family name the files carry (what the scan finds).
    pub family: String,
    /// The name shown, with its Chinese or Korean name.
    pub label: String,
    pub korean: bool,
    pub serif: bool,
    /// One line on what it is.
    pub note: String,
    /// Sample text for the preview, in the font's script.
    pub sample: String,
    pub licence: String,
    pub homepage: String,
    pub files: Vec<FontDownloadFile>,
}

const GF: &str =
    "https://raw.githubusercontent.com/google/fonts/f12cf9db03e887b61a34ead809ec1b632bd013b5/ofl/";
const SAMPLE_SC: &str = "夜深了，还想再读一页。";
const SAMPLE_TC: &str = "夜深了，還想再讀一頁。";
const SAMPLE_KO: &str = "밤이 깊었지만 한 페이지만 더.";

/// The downloadable fonts: Chinese first, then Korean (the desktop's six,
/// `src/models.rs`, same files and hashes).
#[uniffi::export]
pub fn font_downloads() -> Vec<FontDownload> {
    struct F<'a>(&'a str, &'a str, u64, &'a str);
    #[allow(clippy::too_many_arguments)]
    fn font(
        id: &str,
        family: &str,
        label: &str,
        korean: bool,
        serif: bool,
        note: &str,
        sample: &str,
        licence: &str,
        homepage: &str,
        files: &[F<'_>],
    ) -> FontDownload {
        FontDownload {
            id: id.into(),
            family: family.into(),
            label: label.into(),
            korean,
            serif,
            note: note.into(),
            sample: sample.into(),
            licence: licence.into(),
            homepage: homepage.into(),
            files: files
                .iter()
                .map(|f| FontDownloadFile {
                    name: f.0.into(),
                    url: f.1.into(),
                    size: f.2,
                    sha256: f.3.into(),
                })
                .collect(),
        }
    }
    let gf = |path: &str| format!("{GF}{path}");
    let nanum = gf("nanummyeongjo/NanumMyeongjo-Regular.ttf");
    let nanum_bold = gf("nanummyeongjo/NanumMyeongjo-Bold.ttf");
    let gowun = gf("gowunbatang/GowunBatang-Regular.ttf");
    let gowun_bold = gf("gowunbatang/GowunBatang-Bold.ttf");
    let noto_kr = gf("notoserifkr/NotoSerifKR%5Bwght%5D.ttf");
    let hahmlet = gf("hahmlet/Hahmlet%5Bwght%5D.ttf");
    vec![
        font(
            "lxgw-wenkai-screen-1.530",
            "LXGW WenKai Screen",
            "LXGW WenKai Screen · 霞鹜文楷 屏幕阅读版",
            false,
            true,
            "Kai (楷) style, thickened for reading on screens",
            SAMPLE_SC,
            "OFL-1.1",
            "https://github.com/lxgw/LxgwWenKai-Screen",
            &[F(
                "LXGWWenKaiScreen.ttf",
                "https://github.com/lxgw/LxgwWenKai-Screen/releases/download/v1.530/LXGWWenKaiScreen.ttf",
                26_095_590,
                "abd13364163e3cd84372b333f2fdcee9efb848634668f1c0ce5788dcd059ee61",
            )],
        ),
        font(
            "lxgw-wenkai-tc-1.530",
            "LXGW WenKai TC",
            "LXGW WenKai TC · 霞鶩文楷 TC",
            false,
            true,
            "Kai (楷) style with Traditional character forms",
            SAMPLE_TC,
            "OFL-1.1",
            "https://github.com/lxgw/LxgwWenkaiTC",
            &[
                F(
                    "LXGWWenKaiTC-Regular.ttf",
                    "https://github.com/lxgw/LxgwWenkaiTC/releases/download/v1.530/LXGWWenKaiTC-Regular.ttf",
                    15_341_148,
                    "6662480a3f95b4a90c80b189c679617a48adce3a505118a6af63ce5a482b83fa",
                ),
                F(
                    "LXGWWenKaiTC-Medium.ttf",
                    "https://github.com/lxgw/LxgwWenkaiTC/releases/download/v1.530/LXGWWenKaiTC-Medium.ttf",
                    15_122_300,
                    "649efd8516f42d36eacc05480d5dbd2713fb28fbd2bbee8ea76fc40875045c49",
                ),
            ],
        ),
        font(
            "lxgw-neo-zhisong-1.071",
            "LXGW Neo ZhiSong",
            "LXGW Neo ZhiSong · 霞鹜新致宋",
            false,
            true,
            "Song (宋) style serif",
            SAMPLE_SC,
            "IPA Font License 1.0",
            "https://github.com/lxgw/LxgwNeoZhiSong",
            &[F(
                "LXGWNeoZhiSong.ttf",
                "https://github.com/lxgw/LxgwNeoZhiSong/releases/download/v1.071/LXGWNeoZhiSong.ttf",
                10_483_620,
                "fd5856f9e43513ab1ed6e50abd057b37b50f15faae1ff292c028049f168cb44f",
            )],
        ),
        font(
            "lxgw-neo-xihei-1.309",
            "LXGW Neo XiHei",
            "LXGW Neo XiHei · 霞鹜新晰黑",
            false,
            false,
            "Hei (黑) style sans serif",
            SAMPLE_SC,
            "IPA Font License 1.0",
            "https://github.com/lxgw/LxgwNeoXiHei",
            &[F(
                "LXGWNeoXiHei.ttf",
                "https://github.com/lxgw/LxgwNeoXiHei/releases/download/v1.309/LXGWNeoXiHei.ttf",
                7_475_784,
                "2e938517d1bb2d23c452829bac6c2830a4577d9eebbad22445c5c4191eb4308f",
            )],
        ),
        font(
            "jf-openhuninn-2.1",
            "jf-openhuninn-2.1",
            "jf open huninn · jf open 粉圓",
            false,
            false,
            "Rounded sans serif with Traditional character forms",
            SAMPLE_TC,
            "OFL-1.1",
            "https://github.com/justfont/open-huninn-font",
            &[F(
                "jf-openhuninn-2.1.ttf",
                "https://github.com/justfont/open-huninn-font/releases/download/v2.1/jf-openhuninn-2.1.ttf",
                4_911_464,
                "9d5bf4932d31fe94c18cd8cfddc98bc1b14ce10f4e354c682179db290a99c825",
            )],
        ),
        font(
            "nanum-myeongjo-2.032",
            "NanumMyeongjo",
            "Nanum Myeongjo · 나눔명조",
            true,
            true,
            "The desktop's default serif for Korean books",
            SAMPLE_KO,
            "OFL-1.1",
            "https://github.com/google/fonts/tree/main/ofl/nanummyeongjo",
            &[
                F(
                    "NanumMyeongjo-Regular.ttf",
                    &nanum,
                    3_058_408,
                    "7ed9e8653a8ed04285d51dc343ffea6eb3d9c73afc27383ea8929ee4ffd03205",
                ),
                F(
                    "NanumMyeongjo-Bold.ttf",
                    &nanum_bold,
                    3_074_720,
                    "bc9ed8e60d93fe6db054b8fb988481b625f2eef8cb2317ad0e9834681b8fe3f3",
                ),
            ],
        ),
        font(
            "ridi-batang-1.0.1",
            "RIDIBatang",
            "RIDIBatang · 리디바탕",
            true,
            true,
            "RIDI's e-book serif",
            SAMPLE_KO,
            "OFL-1.1",
            "https://ridicorp.com/ridibatang/",
            &[F(
                "RIDIBatang.otf",
                "https://ridicorp.com/wp-content/themes/ridicorp/css/font/RIDIBatang.otf",
                1_453_448,
                "f13a49c0815d254ac15e392953a0b056613dec08ceb378e54eeed14c4fda9a54",
            )],
        ),
        font(
            "gowun-batang-2.000",
            "Gowun Batang",
            "Gowun Batang · 고운바탕",
            true,
            true,
            "Gentle serif",
            SAMPLE_KO,
            "OFL-1.1",
            "https://github.com/google/fonts/tree/main/ofl/gowunbatang",
            &[
                F(
                    "GowunBatang-Regular.ttf",
                    &gowun,
                    8_433_296,
                    "466c593e7147412e748af4856d5ad14709b5a860bdf62b9c2546f2c5874e9849",
                ),
                F(
                    "GowunBatang-Bold.ttf",
                    &gowun_bold,
                    8_178_712,
                    "dbfcaa646e5831e7478524924f02906f550285a5050699b4e38c9950b3ec4b94",
                ),
            ],
        ),
        font(
            "hahmlet-1.002",
            "Hahmlet",
            "Hahmlet · 함렛",
            true,
            true,
            "Modern serif, all weights",
            SAMPLE_KO,
            "OFL-1.1",
            "https://github.com/google/fonts/tree/main/ofl/hahmlet",
            &[F(
                "Hahmlet.ttf",
                &hahmlet,
                3_559_144,
                "892bffe530255770a7435226154a02f519055ff6bedf64254f37f21d15a59279",
            )],
        ),
        font(
            "noto-serif-kr-2.003",
            "Noto Serif KR",
            "Noto Serif KR · 본명조",
            true,
            true,
            "Google's Korean serif, all weights",
            SAMPLE_KO,
            "OFL-1.1",
            "https://github.com/google/fonts/tree/main/ofl/notoserifkr",
            &[F(
                "NotoSerifKR.ttf",
                &noto_kr,
                23_795_420,
                "11f8d5de6f1b79195efba3828aaa2ec95c1178f5ae976fb23c8d53250a9938f3",
            )],
        ),
        font(
            "pretendard-1.3.9",
            "Pretendard Variable",
            "Pretendard · 프리텐다드",
            true,
            false,
            "Clean sans serif, all weights",
            SAMPLE_KO,
            "OFL-1.1",
            "https://github.com/orioncactus/pretendard",
            &[F(
                "PretendardVariable.ttf",
                "https://raw.githubusercontent.com/orioncactus/pretendard/v1.3.9/packages/pretendard/dist/public/variable/PretendardVariable.ttf",
                6_739_336,
                "3090ccde0442bb347aa7685d9ba8b17436a60682df6e8f92a9a670de14056e22",
            )],
        ),
    ]
}

fn be16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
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

/// (English family, Chinese family).
type Names = (String, Option<String>);
/// (Chinese, Hangul): what a face draws.
type Scripts = (bool, bool);

fn read_faces(path: &str) -> Option<Vec<(Names, Scripts, FontFaceInfo)>> {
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
        if let Some((names, weight, italic, fvar, scripts)) = read_face(&mut f, off as u64) {
            let (axis_min, axis_max, named_weights) = match fvar {
                Some((lo, hi, named)) => (lo, hi, named),
                None => (0, 0, Vec::new()),
            };
            out.push((
                names,
                scripts,
                FontFaceInfo {
                    path: path.to_owned(),
                    index: index as u32,
                    weight,
                    italic,
                    axis_min,
                    axis_max,
                    named_weights,
                },
            ));
        }
    }
    Some(out)
}

// OpenType fvar: axis records and named upright weight instances (signed 16.16 design coordinates).
fn fvar_weight_info(t: &[u8]) -> Option<(u16, u16, Vec<u16>)> {
    let start = be16(t, 4)? as usize;
    let axis_count = be16(t, 8)? as usize;
    let axis_size = be16(t, 10)? as usize;
    let inst_count = be16(t, 12).unwrap_or(0) as usize;
    let inst_size = be16(t, 14).unwrap_or(0) as usize;
    if axis_size < 20 || axis_count == 0 {
        return None;
    }
    let mut wght_idx: Option<usize> = None;
    let mut wght_range: Option<(u16, u16)> = None;
    let mut slant_axes: Vec<usize> = Vec::new();
    for i in 0..axis_count {
        let at = start + i * axis_size;
        let tag = t.get(at..at + 4)?;
        if tag == b"wght" {
            let lo = be16(t, at + 4)?;
            let hi = be16(t, at + 12)?;
            if lo < hi && hi <= 1000 {
                wght_idx = Some(i);
                wght_range = Some((lo.max(1), hi));
            }
        } else if tag == b"ital" || tag == b"slnt" {
            slant_axes.push(i);
        }
    }
    let (w_idx, (lo, hi)) = (wght_idx?, wght_range?);
    let mut named = Vec::new();
    let inst_start = start + axis_count * axis_size;
    let min_inst = 4 + axis_count * 4;
    if inst_count > 0 && inst_size >= min_inst {
        for i in 0..inst_count {
            let at = inst_start + i * inst_size;
            if at + min_inst > t.len() {
                break;
            }
            let is_slanted = slant_axes.iter().any(|&ax| {
                let off = at + 4 + ax * 4;
                be32(t, off).is_some_and(|raw| (raw as i32) != 0)
            });
            if is_slanted {
                continue;
            }
            if let Some(raw) = be32(t, at + 4 + w_idx * 4) {
                let w = ((raw as i32) as f32 / 65536.0).round();
                if (1.0..=1000.0).contains(&w) {
                    let w16 = (w as u16).clamp(lo, hi);
                    if !named.contains(&w16) {
                        named.push(w16);
                    }
                }
            }
        }
    }
    named.sort_unstable();
    Some((lo, hi, named))
}

type FaceInfo = (Names, u16, bool, Option<(u16, u16, Vec<u16>)>, Scripts);
fn read_face(f: &mut File, off: u64) -> Option<FaceInfo> {
    let dir = read_at(f, off, 12)?;
    let n = be16(&dir, 4)? as usize;
    let recs = read_at(f, off + 12, n * 16)?;
    let mut tables = std::collections::HashMap::new();
    for i in 0..n {
        let r = &recs[i * 16..i * 16 + 16];
        tables.insert(&r[0..4], (be32(r, 8)? as u64, be32(r, 12)? as usize));
    }
    // Outlines, not a bitmap-only font.
    if !tables.contains_key(&b"glyf"[..])
        && !tables.contains_key(&b"CFF "[..])
        && !tables.contains_key(&b"CFF2"[..])
    {
        return None;
    }
    let (weight, italic) = match tables.get(&b"OS/2"[..]) {
        Some(&(o, l)) => {
            let t = read_at(f, o, l.min(100))?;
            let weight = be16(&t, 4).unwrap_or(400);
            let fs_sel = be16(&t, 62).unwrap_or(0);
            (weight, fs_sel & 1 != 0)
        }
        None => (400, false),
    };
    let &(co, cl) = tables.get(&b"cmap"[..])?;
    let cmap = read_at(f, co, cl)?;
    let has = |cs: [char; 3]| cs.iter().all(|c| cmap_has(&cmap, *c as u32));
    let scripts = (
        has(['我', '的', '国']) || has(['我', '的', '國']),
        has(['가', '한', '글']),
    );
    if scripts == (false, false) {
        return None;
    }
    let &(no, nl) = tables.get(&b"name"[..])?;
    let name = read_at(f, no, nl)?;
    let names = family_names(&name)?;
    if names.0.starts_with('@') || names.0.starts_with('.') {
        return None;
    }
    let fvar = tables
        .get(&b"fvar"[..])
        .and_then(|&(o, l)| fvar_weight_info(&read_at(f, o, l.min(65536))?));
    Some((names, weight, italic, fvar, scripts))
}

fn cmap_has(cmap: &[u8], c: u32) -> bool {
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

/// (English family, Chinese or Korean family) from the `name` table,
/// preferring the typographic family (ID 16) over the legacy one (ID 1).
fn family_names(t: &[u8]) -> Option<Names> {
    let count = be16(t, 2)? as usize;
    let strings = be16(t, 4)? as usize;
    let mut en: Option<(u16, String)> = None;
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
        let better = |cur: &Option<(u16, String)>| cur.as_ref().is_none_or(|(cid, _)| id > *cid);
        if p == 3 && lang == 0x0409 || p == 1 && lang == 0 {
            if better(&en) {
                en = Some((id, s.clone()));
            }
        } else if p == 3
            // Chinese (PRC, Taiwan, Hong Kong, Singapore, Macao), Korean.
            && matches!(lang, 0x0804 | 0x0404 | 0x0C04 | 0x1004 | 0x1404 | 0x0412)
            && better(&local)
        {
            local = Some((id, s.clone()));
        }
        if any.is_none() {
            any = Some(s);
        }
    }
    let name = en.map(|x| x.1).or(any)?;
    Some((name, local.map(|x| x.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows' own CJK fonts, when the test runs there: Microsoft YaHei
    /// draws Chinese, Malgun Gothic Hangul; Arial neither.
    #[test]
    fn scans_system_cjk_fonts_on_windows() {
        let Some(windir) = std::env::var_os("WINDIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(windir).join("Fonts");
        let paths: Vec<String> = ["msyh.ttc", "malgun.ttf", "arial.ttf"]
            .iter()
            .map(|f| dir.join(f))
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if paths.len() < 3 {
            return;
        }
        let fams = scan_font_files(paths);
        let yahei = fams
            .iter()
            .find(|f| f.name == "Microsoft YaHei")
            .expect("YaHei");
        assert!(yahei.chinese);
        assert_eq!(yahei.local.as_deref(), Some("微软雅黑"));
        let malgun = fams
            .iter()
            .find(|f| f.name == "Malgun Gothic")
            .expect("Malgun");
        assert!(malgun.hangul);
        assert!(!fams.iter().any(|f| f.name == "Arial"));
    }

    #[test]
    fn unreadable_files_are_skipped() {
        assert!(scan_font_files(vec!["/no/such/font.ttf".into()]).is_empty());
    }

    #[test]
    fn fvar_extracts_only_upright_named_weights() {
        // Minimal synthetic OpenType fvar table with 2 axes (wght 100..900, ital 0..1)
        // and 3 named instances: Light 300 upright, Regular 400 italic (skipped), Bold 700 upright.
        let mut t = Vec::new();
        // header (16 bytes): major=1, minor=0, offsetToAxes=16, reserved=2,
        // axisCount=2, axisSize=20, instanceCount=3, instanceSize=12 (4 + 2*4)
        t.extend_from_slice(&1u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&16u16.to_be_bytes());
        t.extend_from_slice(&2u16.to_be_bytes());
        t.extend_from_slice(&2u16.to_be_bytes());
        t.extend_from_slice(&20u16.to_be_bytes());
        t.extend_from_slice(&3u16.to_be_bytes());
        t.extend_from_slice(&12u16.to_be_bytes());
        // axis 0: wght [100, 400, 900]
        t.extend_from_slice(b"wght");
        t.extend_from_slice(&(100i32 << 16).to_be_bytes());
        t.extend_from_slice(&(400i32 << 16).to_be_bytes());
        t.extend_from_slice(&(900i32 << 16).to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&256u16.to_be_bytes());
        // axis 1: ital [0, 0, 1]
        t.extend_from_slice(b"ital");
        t.extend_from_slice(&0i32.to_be_bytes());
        t.extend_from_slice(&0i32.to_be_bytes());
        t.extend_from_slice(&(1i32 << 16).to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&257u16.to_be_bytes());
        // instance 0: wght=300, ital=0
        t.extend_from_slice(&258u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(300i32 << 16).to_be_bytes());
        t.extend_from_slice(&0i32.to_be_bytes());
        // instance 1: wght=400, ital=1 (italic -> excluded)
        t.extend_from_slice(&259u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(400i32 << 16).to_be_bytes());
        t.extend_from_slice(&(1i32 << 16).to_be_bytes());
        // instance 2: wght=700, ital=0
        t.extend_from_slice(&260u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(700i32 << 16).to_be_bytes());
        t.extend_from_slice(&0i32.to_be_bytes());

        let (lo, hi, named) = fvar_weight_info(&t).expect("fvar parsed");
        assert_eq!((lo, hi), (100, 900));
        assert_eq!(named, vec![300, 700]);
    }
}

/// The download list's previews: each font's label and sample drawn in the
/// font itself, as white-on-clear PNGs the app tints with the page's ink
/// (`android/app/src/main/assets/font-previews/<id>.png`, 4 px per dp).
///
/// `HANSTAT_FONT_DIR` holds `<id>/<file>` for every download (the
/// `list_font_downloads` test prints the curl lines); `HANSTAT_FONT_PREVIEW_OUT`
/// is where the PNGs go.
#[cfg(test)]
mod preview {
    use super::*;
    use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
    use std::path::PathBuf;

    /// Pixels per dp, and the sizes of the app's live rows (`ReaderFonts.kt`).
    const SCALE: f32 = 4.0;
    const LABEL_SP: f32 = 15.0;
    const SAMPLE_SP: f32 = 21.0;
    const MAX_WIDTH_DP: f32 = 330.0;
    /// Room for side bearings that reach past the advance (j, the last stop).
    const PAD: f32 = 6.0;

    #[test]
    #[ignore]
    fn list_font_downloads() {
        for d in font_downloads() {
            for f in &d.files {
                println!(
                    "mkdir -p {id} && curl -sSL -o {id}/{name} '{url}' && echo '{sha}  {id}/{name}' | sha256sum -c",
                    id = d.id,
                    name = f.name,
                    url = f.url,
                    sha = f.sha256
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn render_download_previews() {
        let dir = PathBuf::from(std::env::var_os("HANSTAT_FONT_DIR").expect("HANSTAT_FONT_DIR"));
        let out = PathBuf::from(
            std::env::var_os("HANSTAT_FONT_PREVIEW_OUT").expect("HANSTAT_FONT_PREVIEW_OUT"),
        );
        std::fs::create_dir_all(&out).unwrap();
        for d in font_downloads() {
            let path = dir.join(&d.id).join(&d.files[0].name);
            // The family the app looks for after the download is the one the file carries.
            let found = scan_font_files(vec![path.to_string_lossy().into_owned()]);
            assert!(
                found
                    .iter()
                    .any(|f| f.name == d.family && (if d.korean { f.hangul } else { f.chinese })),
                "{}: scan found {:?}",
                d.id,
                found
                    .iter()
                    .map(|f| (&f.name, &f.local))
                    .collect::<Vec<_>>()
            );
            let data = std::fs::read(&path).unwrap();
            let font = FontVec::try_from_vec(data).unwrap();
            let png = render(
                &font,
                &[(&d.label, LABEL_SP * SCALE), (&d.sample, SAMPLE_SP * SCALE)],
            );
            std::fs::write(out.join(format!("{}.png", d.id)), png).unwrap();
        }
    }

    /// The scale for an em of `px` pixels, as Android's text size means
    /// (ab_glyph's `PxScale` is the ascent-to-descent height).
    fn em_scale(font: &FontVec, px: f32) -> PxScale {
        let upem = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(px * font.height_unscaled() / upem)
    }

    /// Lines of text, one under the other, as a grey+alpha PNG.
    fn render(font: &FontVec, lines: &[(&str, f32)]) -> Vec<u8> {
        let max_w = (MAX_WIDTH_DP * SCALE) as usize;
        let mut rows: Vec<(f32, f32, f32)> = Vec::new(); // (size, top, ascent)
        let mut top = 0f32;
        let mut width = 0f32;
        for &(text, size) in lines {
            let sf = font.as_scaled(em_scale(font, size));
            let mut x = 0f32;
            let mut prev = None;
            for c in text.chars() {
                let id = sf.glyph_id(c);
                if let Some(p) = prev {
                    x += sf.kern(p, id);
                }
                x += sf.h_advance(id);
                prev = Some(id);
            }
            width = width.max(x);
            // Em-based lines, as Android sets text (a font's own ascent and
            // descent vary widely: Gowun Batang's are tall).
            rows.push((size, top, size * 0.95));
            top += size * 1.3;
        }
        let w = ((width + 2.0 * PAD).ceil() as usize).min(max_w);
        let h = top.ceil() as usize + 2;
        let mut alpha = vec![0u8; w * h];
        for (&(text, _), &(size, top, ascent)) in lines.iter().zip(&rows) {
            let scale = em_scale(font, size);
            let sf = font.as_scaled(scale);
            let mut x = PAD;
            let mut prev = None;
            for c in text.chars() {
                let id = sf.glyph_id(c);
                if let Some(p) = prev {
                    x += sf.kern(p, id);
                }
                let g = id.with_scale_and_position(scale, point(x, top + ascent));
                x += sf.h_advance(id);
                prev = Some(id);
                let Some(o) = font.outline_glyph(g) else {
                    continue;
                };
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let px = b.min.x as i64 + gx as i64;
                    let py = b.min.y as i64 + gy as i64;
                    if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                        let a = &mut alpha[py as usize * w + px as usize];
                        *a = (*a).max((cov.clamp(0.0, 1.0) * 255.0).round() as u8);
                    }
                });
            }
        }
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, w as u32, h as u32);
            enc.set_color(png::ColorType::GrayscaleAlpha);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::High);
            let mut wr = enc.write_header().unwrap();
            // HANSTAT_FONT_PREVIEW_GREY=0 draws black, to look at the PNGs.
            let grey = std::env::var("HANSTAT_FONT_PREVIEW_GREY")
                .ok()
                .and_then(|g| g.parse().ok())
                .unwrap_or(255u8);
            let data: Vec<u8> = alpha.iter().flat_map(|&a| [grey, a]).collect();
            wr.write_image_data(&data).unwrap();
        }
        buf
    }
}
