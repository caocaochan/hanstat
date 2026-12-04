//! The installed fonts that can show Chinese, for the reader's serif and
//! sans-serif choices, and their installation into egui.
//!
//! Fonts are found by reading the tables of every font file in the system's
//! font folders (`name` for the family, `OS/2` for weight and style, `cmap`
//! for Chinese coverage): a few small reads a file, done once in the
//! background. Chosen faces are memory-mapped, not read.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug)]
struct Face {
    /// `None`: the bundled LXGW WenKai.
    path: Option<PathBuf>,
    index: u32,
    weight: u16,
    italic: bool,
    axis: Option<(u16, u16)>,
}

#[derive(Clone, Debug)]
pub(super) struct FamilyInfo {
    /// The English (or first) family name: what settings store.
    pub(super) name: String,
    /// The Chinese name, if the font has one that differs.
    local: Option<String>,
    faces: Vec<Face>,
    /// It draws Chinese (a face has 我的国 or 我的國).
    chinese: bool,
    /// It draws Hangul (a face has 가한글): Korean fonts, whose Hanja
    /// (KS X 1001) has no simplified forms, are kept for Korean books.
    hangul: bool,
}

impl FamilyInfo {
    /// A family to offer for a Korean book (it has Hangul) or a Chinese one.
    pub(super) fn fits(&self, korean: bool) -> bool {
        if korean { self.hangul } else { self.chinese }
    }

    pub(super) fn label(&self) -> String {
        match &self.local {
            Some(l) => format!("{} · {l}", self.name),
            None => self.name.clone(),
        }
    }

    /// The upright face closest to `weight`.
    fn face(&self, weight: u16) -> Option<&Face> {
        self.faces
            .iter()
            .filter(|f| !f.italic)
            .min_by_key(|f| {
                f.axis
                    .map_or(f.weight, |(lo, hi)| weight.clamp(lo, hi))
                    .abs_diff(weight)
            })
            .or(self.faces.first())
    }

    pub(super) fn weights(&self) -> Vec<u16> {
        let mut weights = Vec::new();
        for f in self.faces.iter().filter(|f| !f.italic) {
            weights.push(f.weight);
            if let Some((lo, hi)) = f.axis {
                weights.extend(lo..=hi);
            }
        }
        weights.sort_unstable();
        weights.dedup();
        weights
    }
}

pub(super) const BUNDLED: &str = "LXGW WenKai";

/// The fonts found by the background scan; fonts downloaded since are
/// added ([`add_downloaded`]).
static SCAN: Mutex<Option<Arc<Vec<FamilyInfo>>>> = Mutex::new(None);
/// Fonts downloaded before the scan was done: added to it when it is.
/// Locked after [`SCAN`], never alone before it.
static DOWNLOADED: Mutex<Vec<FamilyInfo>> = Mutex::new(Vec::new());

/// The fonts found, once the background scan is done.
pub(super) fn families() -> Option<Arc<Vec<FamilyInfo>>> {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let mut all = scan();
            let mut slot = SCAN.lock().unwrap();
            // A download that finished first is kept.
            let early = std::mem::take(&mut *DOWNLOADED.lock().unwrap());
            merge(&mut all, early);
            *slot = Some(Arc::new(all));
        });
    });
    SCAN.lock().unwrap().clone()
}

/// Add families to `all`, faces of one already there joining it.
fn merge(all: &mut Vec<FamilyInfo>, found: Vec<FamilyInfo>) {
    for f in found {
        match all
            .iter_mut()
            .find(|a| a.name.eq_ignore_ascii_case(&f.name))
        {
            Some(a) => {
                a.chinese |= f.chinese;
                a.hangul |= f.hangul;
                for face in f.faces {
                    if !a
                        .faces
                        .iter()
                        .any(|x| x.path == face.path && x.index == face.index)
                    {
                        a.faces.push(face);
                    }
                }
            }
            None => all.push(f),
        }
    }
    all.sort_by_key(|f| f.name.to_lowercase());
}

/// The fonts in `dir`, just downloaded: added to [`families`] (a scan
/// still running finds them too).
pub(super) fn add_downloaded(dir: &Path) {
    let mut files = Vec::new();
    collect(dir, &mut files, 0);
    let found = families_of(files);
    let mut slot = SCAN.lock().unwrap();
    let Some(cur) = slot.as_deref() else {
        DOWNLOADED.lock().unwrap().extend(found);
        return;
    };
    let mut all = cur.clone();
    merge(&mut all, found);
    *slot = Some(Arc::new(all));
}

/// Korean books' default font, Nanum Myeongjo, is downloaded (once a
/// Korean book is opened, [`want_korean_font`]).
pub(super) const KOREAN_SERIF: &str = "NanumMyeongjo";

pub(super) struct DownloadableFont {
    pub family: &'static str,
    pub serif: bool,
    pub model: &'static hanstat::models::Model,
}

use hanstat::models::{
    GOWUN_BATANG, HAHMLET, NANUM_MYEONGJO, NOTO_SERIF_KR, PRETENDARD, RIDI_BATANG,
};

pub(super) const KOREAN_DOWNLOADS: &[DownloadableFont] = &[
    DownloadableFont {
        family: KOREAN_SERIF,
        serif: true,
        model: &NANUM_MYEONGJO,
    },
    DownloadableFont {
        family: "Gowun Batang",
        serif: true,
        model: &GOWUN_BATANG,
    },
    DownloadableFont {
        family: "Hahmlet",
        serif: true,
        model: &HAHMLET,
    },
    DownloadableFont {
        family: "Noto Serif KR",
        serif: true,
        model: &NOTO_SERIF_KR,
    },
    DownloadableFont {
        family: "RIDIBatang",
        serif: true,
        model: &RIDI_BATANG,
    },
    DownloadableFont {
        family: "Pretendard Variable",
        serif: false,
        model: &PRETENDARD,
    },
];

/// A Korean book is open: download [`KOREAN_SERIF`] unless it is there
/// (once a run; a failed download is tried again at the next run). The
/// reader is redrawn once it is added.
pub(super) fn want_korean_font(ctx: &egui::Context) {
    static ASKED: std::sync::Once = std::sync::Once::new();
    if cfg!(test) || std::env::var_os("HANSTAT_NO_DOWNLOADS").is_some() {
        return;
    }
    let model = &NANUM_MYEONGJO;
    if model.is_cached() {
        return;
    }
    let ctx = ctx.clone();
    ASKED.call_once(move || {
        std::thread::spawn(move || {
            if let Ok(dir) = model.ensure(&|_, _| {}) {
                add_downloaded(&dir);
                ctx.request_repaint();
            }
        });
    });
}

/// Start the scan without waiting for it.
pub(super) fn prefetch() {
    let _ = families();
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        if let Some(w) = std::env::var_os("WINDIR") {
            dirs.push(PathBuf::from(w).join("Fonts"));
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(l)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(h) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(h).join("Library/Fonts"));
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        dirs.extend(unix_font_dirs(
            std::env::var_os("HOME").as_deref().map(Path::new),
            std::env::var_os("XDG_DATA_HOME").as_deref().map(Path::new),
            std::env::var_os("XDG_DATA_DIRS").as_deref(),
        ));
        if let Some(d) = std::env::var_os("HANSTAT_FONT_DIR") {
            dirs.push(PathBuf::from(d));
        } else if let Ok(exe) = std::env::current_exe()
            && let Some(p) = exe.parent().and_then(Path::parent)
        {
            dirs.push(p.join("share/hanstat/fonts"));
        }
    }
    dirs
}

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn unix_font_dirs(
    home: Option<&Path>,
    data_home: Option<&Path>,
    data_dirs: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data_home) = data_home.filter(|d| d.is_absolute()) {
        dirs.push(data_home.join("fonts"));
    }
    if let Some(home) = home.filter(|h| h.is_absolute()) {
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    dirs.extend(
        [
            "/run/host/user-fonts",
            "/run/host/user-fonts-legacy",
            "/run/host/local-fonts",
            "/run/host/fonts",
            "/usr/local/share/fonts",
            "/usr/share/fonts",
        ]
        .map(PathBuf::from),
    );
    if let Some(data_dirs) = data_dirs {
        dirs.extend(
            std::env::split_paths(data_dirs)
                .filter(|d| d.is_absolute())
                .map(|d| d.join("fonts")),
        );
    }
    dirs
}

fn scan() -> Vec<FamilyInfo> {
    let mut files = Vec::new();
    for d in font_dirs() {
        collect(&d, &mut files, 0);
    }
    for font in KOREAN_DOWNLOADS {
        if font.model.is_cached() {
            collect(&font.model.dir(), &mut files, 0);
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        // Flatpak can expose the same files at both their home and host paths.
        let mut seen = std::collections::HashSet::new();
        files.retain(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && seen.insert((m.dev(), m.ino())))
        });
    }
    let mut out = families_of(files);
    let bundled = FamilyInfo {
        name: BUNDLED.into(),
        local: Some("霞鹜文楷 (bundled)".into()),
        chinese: true,
        hangul: false,
        faces: vec![Face {
            path: None,
            index: 0,
            weight: 500,
            italic: false,
            axis: None,
        }],
    };
    merge(&mut out, vec![bundled]);
    out
}

/// The families of font `files`, by name.
fn families_of(files: Vec<PathBuf>) -> Vec<FamilyInfo> {
    let mut by_name: BTreeMap<String, FamilyInfo> = BTreeMap::new();
    for path in files {
        for (names, scripts, face) in read_faces(&path).unwrap_or_default() {
            let e = by_name
                .entry(names.0.to_lowercase())
                .or_insert_with(|| FamilyInfo {
                    name: names.0.clone(),
                    local: None,
                    faces: Vec::new(),
                    chinese: false,
                    hangul: false,
                });
            if e.local.is_none() {
                e.local = names.1.filter(|l| *l != e.name);
            }
            e.chinese |= scripts.0;
            e.hangul |= scripts.1;
            e.faces.push(face);
        }
    }
    by_name.into_values().collect()
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 4 {
                collect(&p, out, depth + 1);
            }
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
            matches!(
                x.to_ascii_lowercase().as_str(),
                "ttf" | "ttc" | "otf" | "otc"
            )
        }) {
            out.push(p);
        }
    }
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

/// ((family, Chinese name), scripts, face) for each face of a font file that
/// draws Chinese or Hangul. (English family, Chinese family).
type Names = (String, Option<String>);
/// (Chinese, Hangul): what a face draws.
type Scripts = (bool, bool);

fn read_faces(path: &Path) -> Option<Vec<(Names, Scripts, Face)>> {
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
        if let Some(x) = read_face(&mut f, off as u64) {
            out.push((
                x.0,
                x.4,
                Face {
                    path: Some(path.to_path_buf()),
                    index: index as u32,
                    weight: x.1,
                    italic: x.2,
                    axis: x.3,
                },
            ));
        }
    }
    Some(out)
}

// OpenType fvar: axis records contain signed 16.16 design coordinates.
fn weight_axis(t: &[u8]) -> Option<(u16, u16)> {
    let start = be16(t, 4)? as usize;
    let stride = be16(t, 10)? as usize;
    if stride < 20 {
        return None;
    }
    for i in 0..be16(t, 8)? as usize {
        let at = start + i * stride;
        if t.get(at..at + 4)? == b"wght" {
            let lo = be16(t, at + 4)?;
            let hi = be16(t, at + 12)?;
            return (lo < hi && hi <= 1000).then_some((lo.max(1), hi));
        }
    }
    None
}

type FaceInfo = (Names, u16, bool, Option<(u16, u16)>, Scripts);
fn read_face(f: &mut File, off: u64) -> Option<FaceInfo> {
    let dir = read_at(f, off, 12)?;
    let n = be16(&dir, 4)? as usize;
    let recs = read_at(f, off + 12, n * 16)?;
    let mut tables = std::collections::HashMap::new();
    for i in 0..n {
        let r = &recs[i * 16..i * 16 + 16];
        tables.insert(&r[0..4], (be32(r, 8)? as u64, be32(r, 12)? as usize));
    }
    // Outlines egui can draw.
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
    // Some fonts omit the OS/2 coverage flags. Inspect the glyph map itself,
    // including the Traditional form of 國 in fonts without 国.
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
    let axis = tables
        .get(&b"fvar"[..])
        .and_then(|&(o, l)| weight_axis(&read_at(f, o, l.min(65536))?));
    Some((names, weight, italic, axis, scripts))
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

/// (English family, Chinese family) from the `name` table, preferring the
/// typographic family (ID 16) over the legacy one (ID 1).
fn family_names(t: &[u8]) -> Option<Names> {
    let count = be16(t, 2)? as usize;
    let strings = be16(t, 4)? as usize;
    let mut en: Option<(u16, String)> = None;
    let mut zh: Option<(u16, String)> = None;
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
        // Prefer ID 16 to ID 1 (rank by id).
        let better = |cur: &Option<(u16, String)>| cur.as_ref().is_none_or(|(cid, _)| id > *cid);
        if p == 3 && lang == 0x0409 || p == 1 && lang == 0 {
            if better(&en) {
                en = Some((id, s.clone()));
            }
        } else if p == 3
            && matches!(lang, 0x0804 | 0x0404 | 0x0C04 | 0x1004 | 0x1404)
            && better(&zh)
        {
            zh = Some((id, s.clone()));
        }
        if any.is_none() {
            any = Some(s);
        }
    }
    let name = en.map(|x| x.1).or(any)?;
    Some((name, zh.map(|x| x.1)))
}

// ---------------------------------------------------------------------------
// egui families

static BASE: OnceLock<FontDefinitions> = OnceLock::new();

/// The app's font definitions (system CJK fallbacks), which the reader's
/// families are added to.
pub(crate) fn set_base(defs: FontDefinitions) {
    let _ = BASE.set(defs);
}

/// The interface's text size ([`set_text_scale`]), as `f32` bits.
static TEXT_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// The family of text sized with the book (the popups, running heads): the
/// interface's faces at their own size, whatever the interface's text size.
const FIXED: &str = "reader-fixed";

/// Draw the interface's text at `scale` times its size: every face of the
/// app's fonts but the icons, so all sizes keep their proportions. Drops the
/// reader's families, so not while a book is open (opening one installs them).
pub(crate) fn set_text_scale(ctx: &egui::Context, scale: f32) {
    TEXT_SCALE.store(scale.to_bits(), Ordering::Relaxed);
    crate::palette::set_text_scale(ctx, scale);
    if let Some(base) = BASE.get() {
        let mut defs = base.clone();
        scale_faces(&mut defs, scale);
        ctx.set_fonts(defs);
    }
}

/// Every face in `defs` but the icons', `scale` times its size.
fn scale_faces(defs: &mut FontDefinitions, scale: f32) {
    for (name, data) in &mut defs.font_data {
        if !crate::icons::is_font(name) {
            Arc::make_mut(data).tweak.scale *= scale;
        }
    }
}

/// The app's faces in `defs` back at their own size, for the image exports.
pub(crate) fn unscale(defs: &mut FontDefinitions) {
    if let Some(base) = BASE.get() {
        unscale_to(base, defs);
    }
}

fn unscale_to(base: &FontDefinitions, defs: &mut FontDefinitions) {
    for (name, data) in &base.font_data {
        if let Some(d) = defs.font_data.get_mut(name) {
            *d = data.clone();
        }
    }
}

/// The family for text sized with the book ([`FIXED`]).
pub(super) fn fixed(ctx: &egui::Context) -> FontFamily {
    let family = FontFamily::Name(FIXED.into());
    if crate::palette::text_scale(ctx) != 1.0
        && ctx.fonts(|f| f.definitions().families.contains_key(&family))
    {
        family
    } else {
        FontFamily::Proportional
    }
}

/// Text in `ui` (a popup sized with the book) in the [`fixed`] family.
pub(super) fn fix_text(ui: &mut egui::Ui) {
    let family = fixed(ui.ctx());
    if family != FontFamily::Proportional {
        for id in ui.style_mut().text_styles.values_mut() {
            if id.family == FontFamily::Proportional {
                id.family = family.clone();
            }
        }
    }
}

/// Unicode Vertical Presentation Forms checked in each installed font's `cmap`,
/// so vertical layout uses them only when the chosen primary font has the glyph
/// (falling back to 90° rotation or optical positioning otherwise).
const VERT_FORMS: &[char] = &[
    '︐', // U+FE10 vertical comma (，)
    '︑', // U+FE11 vertical ideographic comma (、)
    '︒', // U+FE12 vertical ideographic full stop (。)
    '︓', // U+FE13 vertical colon (：)
    '︔', // U+FE14 vertical semicolon (；)
    '︕', // U+FE15 vertical exclamation mark (！)
    '︖', // U+FE16 vertical question mark (？)
    '︙', // U+FE19 vertical horizontal ellipsis (…)
    '︰', // U+FE30 vertical two dot leader (‥)
    '︱', // U+FE31 vertical em dash (—)
    '︲', // U+FE32 vertical en dash (–)
    '︵', // U+FE35 vertical left parenthesis (（)
    '︶', // U+FE36 vertical right parenthesis (）)
    '︷', // U+FE37 vertical left curly bracket (｛)
    '︸', // U+FE38 vertical right curly bracket (｝)
    '︹', // U+FE39 vertical left tortoise shell bracket (〔)
    '︺', // U+FE3A vertical right tortoise shell bracket (〕)
    '︻', // U+FE3B vertical left black lenticular bracket (【)
    '︼', // U+FE3C vertical right black lenticular bracket (】)
    '︽', // U+FE3D vertical left double angle bracket (《)
    '︾', // U+FE3E vertical right double angle bracket (》)
    '︿', // U+FE3F vertical left angle bracket (〈)
    '﹀', // U+FE40 vertical right angle bracket (〉)
    '﹁', // U+FE41 vertical left corner bracket (「, “)
    '﹂', // U+FE42 vertical right corner bracket (」, ”)
    '﹃', // U+FE43 vertical left white corner bracket (『, ‘)
    '﹄', // U+FE44 vertical right white corner bracket (』, ’)
    '﹇', // U+FE47 vertical left square bracket (［)
    '﹈', // U+FE48 vertical right square bracket (］)
];

/// Bitmask of [`VERT_FORMS`] present in a font face's `cmap`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct VertForms(u32);

fn face_cmap(font: &[u8], index: u32) -> Option<&[u8]> {
    let off = if font.get(..4)? == b"ttcf" {
        if index >= be32(font, 8)? {
            return None;
        }
        be32(font, 12 + index as usize * 4)? as usize
    } else {
        0
    };
    for i in 0..be16(font, off + 4)? as usize {
        let r = off + 12 + i * 16;
        if font.get(r..r + 4)? == b"cmap" {
            let start = be32(font, r + 8)? as usize;
            return font.get(start..start.checked_add(be32(font, r + 12)? as usize)?);
        }
    }
    None
}

impl VertForms {
    pub(super) fn from_font(font: &[u8], index: u32) -> VertForms {
        let Some(cmap) = face_cmap(font, index) else {
            return VertForms(0);
        };
        let mut mask = 0u32;
        for (i, &ch) in VERT_FORMS.iter().enumerate() {
            if cmap_has(cmap, ch as u32) {
                mask |= 1 << i;
            }
        }
        VertForms(mask)
    }

    pub(super) fn has(self, ch: char) -> bool {
        VERT_FORMS
            .iter()
            .position(|&c| c == ch)
            .is_some_and(|i| self.0 & (1 << i) != 0)
    }
}

/// Cached vertical-form coverage for the bundled LXGW WenKai font.
pub(super) fn wenkai_vert() -> VertForms {
    static VERT: OnceLock<VertForms> = OnceLock::new();
    *VERT.get_or_init(|| VertForms::from_font(crate::png_report::WENKAI, 0))
}

/// Installed reader families and their available faces.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Installed {
    pub(super) serif: FontFamily,
    pub(super) sans: FontFamily,
    pub(super) kai: FontFamily,
    pub(super) variants: Arc<HashMap<FontFamily, Vec<Variant>>>,
    pub(super) body_weight: Option<u16>,
    /// Vertical presentation forms present in each primary face.
    pub(super) serif_vert: VertForms,
    pub(super) sans_vert: VertForms,
    pub(super) kai_vert: VertForms,
    /// The choices this was made for: serif, sans-serif, kai.
    pub(super) key: (String, String, String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Variant {
    family: FontFamily,
    italic_cmap: Option<Arc<[u8]>>,
    ital_axis: bool,
    weight: u16,
    axis: Option<(u16, u16)>,
    italic: bool,
}

pub(super) struct Selection {
    pub family: FontFamily,
    pub coords: egui::epaint::text::VariationCoords,
    pub slant: bool,
    italic_cmap: Option<Arc<[u8]>>,
    pub faux: bool,
}

impl Selection {
    pub(super) fn real_italic(&self, c: char) -> bool {
        self.italic_cmap
            .as_ref()
            .is_some_and(|map| cmap_has(map, c as u32))
    }
}

impl Installed {
    pub(super) fn select(&self, family: &FontFamily, weight: u16, italic: bool) -> Selection {
        let best = self.variants.get(family).and_then(|faces| {
            faces.iter().min_by_key(|f| {
                let w = f.axis.map_or(f.weight, |(lo, hi)| weight.clamp(lo, hi));
                (
                    !f.ital_axis && f.italic != italic,
                    w < 600 && weight >= 600,
                    w.abs_diff(weight),
                    f.axis.is_none(),
                )
            })
        });
        let mut coords = egui::epaint::text::VariationCoords::default();
        let mut actual = 400;
        if let Some(f) = best {
            actual = f.weight;
            if f.ital_axis {
                coords.push("ital", if italic { 1.0 } else { 0.0 });
            }
            if let Some((lo, hi)) = f.axis {
                actual = weight.clamp(lo, hi);
                coords.push("wght", actual as f32);
            }
        }
        Selection {
            family: best.map_or_else(|| family.clone(), |f| f.family.clone()),
            coords,
            italic_cmap: best.and_then(|f| f.italic_cmap.clone()),
            slant: italic && !best.is_some_and(|f| f.italic || f.ital_axis),
            faux: weight >= 600 && actual < 600,
        }
    }
}

/// The default kai face: WenKai TC or Kaiti TC for Traditional books when
/// installed (the bundled WenKai has Simplified forms), else the bundled
/// LXGW WenKai. Avoid DFKai-SB as an automatic fallback because its
/// stroke placement is sensitive to the rasterizer's hinting behavior.
pub(super) fn default_kai(fams: &[FamilyInfo], traditional: bool) -> String {
    let wanted: &[&str] = if traditional {
        &["LXGW WenKai TC", "Kaiti TC"]
    } else {
        &[]
    };
    wanted
        .iter()
        .find(|w| fams.iter().any(|f| f.name.eq_ignore_ascii_case(w)))
        .map_or_else(|| BUNDLED.to_owned(), |w| w.to_string())
}

/// Korean books' default choices: Nanum Myeongjo for serif once
/// downloaded, else a Korean face the system has; `""` (the app's font)
/// with none.
pub(super) fn default_korean(fams: &[FamilyInfo], serif: bool) -> String {
    let wanted: &[&str] = if serif {
        &[
            KOREAN_SERIF,
            "Nanum Myeongjo",
            "Source Han Serif K",
            "Noto Serif CJK KR",
            "Noto Serif KR",
            "AppleMyungjo",
            "Batang",
        ]
    } else {
        &[
            "Source Han Sans K",
            "Noto Sans CJK KR",
            "Noto Sans KR",
            "Apple SD Gothic Neo",
            "Malgun Gothic",
        ]
    };
    wanted
        .iter()
        .find(|w| fams.iter().any(|f| f.name.eq_ignore_ascii_case(w)))
        .map(|w| w.to_string())
        .unwrap_or_default()
}

/// Default choices, by what the system has.
pub(super) fn default_choice(fams: &[FamilyInfo], serif: bool, traditional: bool) -> String {
    let wanted: &[&str] = match (serif, traditional) {
        (true, false) => &[
            "Source Han Serif SC",
            "Noto Serif CJK SC",
            "Noto Serif SC",
            "Songti SC",
            "STSong",
            "SimSun",
        ],
        (true, true) => &[
            "Source Han Serif TC",
            "Noto Serif CJK TC",
            "Noto Serif TC",
            "Songti TC",
            "PMingLiU",
            "MingLiU",
        ],
        (false, false) => &[
            "Source Han Sans SC",
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Microsoft YaHei",
            "PingFang SC",
            "Heiti SC",
        ],
        (false, true) => &[
            "Source Han Sans TC",
            "Noto Sans CJK TC",
            "Noto Sans TC",
            "Microsoft JhengHei",
            "PingFang TC",
            "Heiti TC",
            "Microsoft YaHei",
        ],
    };
    wanted
        .iter()
        .find(|w| fams.iter().any(|f| f.name.eq_ignore_ascii_case(w)))
        .map(|w| w.to_string())
        .unwrap_or_else(|| {
            if serif {
                BUNDLED.to_owned()
            } else {
                String::new()
            }
        })
}

/// Load the regular upright face of family `name` from `fams` as a font
/// blob + collection face index, memory-mapped (with bitmap tables hidden).
pub(super) fn load_family_face(
    fams: &[FamilyInfo],
    name: &str,
) -> Option<(egui::epaint::text::Blob, u32)> {
    let fam = fams.iter().find(|f| f.name.eq_ignore_ascii_case(name))?;
    let face = fam.face(400)?;
    let b = blob(face)?;
    Some((b, face.index))
}

fn blob(face: &Face) -> Option<egui::epaint::text::Blob> {
    match &face.path {
        None => Some(Arc::new(crate::png_report::WENKAI) as egui::epaint::text::Blob),
        Some(p) => {
            let f = File::open(p).ok()?;
            // SAFETY: font files are not changed while the app runs; a
            // replaced file keeps the mapped inode on every platform.
            let m = unsafe { memmap2::Mmap::map(&f) }.ok()?;
            if !bitmap_tables(&m) {
                return Some(Arc::new(m) as egui::epaint::text::Blob);
            }
            // A private copy-on-write mapping: only the table directory's
            // page is copied, and the file is never written.
            // SAFETY: as above.
            let mut c = unsafe { memmap2::MmapOptions::new().map_copy(&f) }.ok()?;
            hide_bitmap_tables(&mut c);
            match c.make_read_only() {
                Ok(m) => Some(Arc::new(m) as egui::epaint::text::Blob),
                Err(_) => None,
            }
        }
    }
}

/// Embedded bitmap tables (`EBDT`, `EBLC`, `EBSC`): black-and-white glyph
/// bitmaps for small sizes, as in SimSun, MingLiU, MS Gothic and Gulim.
const BITMAP_TABLES: [&[u8; 4]; 3] = [b"EBDT", b"EBLC", b"EBSC"];

/// The table records (offset of each record) of every face in a font file.
fn table_records(font: &[u8]) -> Vec<usize> {
    let faces: Vec<usize> = if font.get(0..4) == Some(b"ttcf") {
        let n = be32(font, 8).unwrap_or(0).min(64) as usize;
        (0..n)
            .filter_map(|i| be32(font, 12 + i * 4).map(|o| o as usize))
            .collect()
    } else {
        vec![0]
    };
    let mut out = Vec::new();
    for off in faces {
        let n = be16(font, off + 4).unwrap_or(0) as usize;
        for i in 0..n {
            let r = off + 12 + i * 16;
            if r + 16 <= font.len() {
                out.push(r);
            }
        }
    }
    out
}

/// Whether any face of `font` has an embedded bitmap table.
fn bitmap_tables(font: &[u8]) -> bool {
    table_records(font)
        .into_iter()
        .any(|r| BITMAP_TABLES.iter().any(|t| font[r..r + 4] == t[..]))
}

/// Hide the embedded bitmap tables from egui, which takes any font with an
/// `EBDT` table for a colour font: it draws each glyph that has a bitmap as
/// an image in fixed white, never in the text's colour, so SimSun's Chinese
/// is white on every theme. Renamed (`EBDT` → `EBDt`), the tables are
/// unknown to egui and it draws the outlines. Lowercasing the last letter
/// keeps the directory sorted, which table lookups rely on. Fonts without
/// such tables are left as they are. Returns whether anything changed.
pub(crate) fn hide_bitmap_tables(font: &mut [u8]) -> bool {
    let mut changed = false;
    for r in table_records(font) {
        if BITMAP_TABLES.iter().any(|t| font[r..r + 4] == t[..]) {
            font[r + 3] = font[r + 3].to_ascii_lowercase();
            changed = true;
        }
    }
    changed
}

fn installed_key() -> egui::Id {
    egui::Id::unique("reader-fonts-installed")
}

/// Install `serif` and `sans` (family names; empty: the app's own font) as
/// new egui families named with a fresh generation, so text laid out before the
/// change never mixes with the new fonts. Reuses the already-installed families
/// when reopening a book with unchanged choices, skipping a font-atlas rebuild.
pub(super) fn install(
    ctx: &egui::Context,
    fams: &[FamilyInfo],
    serif: &str,
    sans: &str,
    kai: &str,
) -> Installed {
    if let Some(prev) = ctx.data(|d| d.get_temp::<Installed>(installed_key()))
        && prev.key.0 == serif
        && prev.key.1 == sans
        && prev.key.2 == kai
        && ctx.fonts(|v| v.definitions().families.contains_key(&prev.serif))
    {
        return prev;
    }
    static GEN: AtomicU64 = AtomicU64::new(0);
    let generation = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let (defs, installed) = definitions(fams, serif, sans, kai, generation);
    ctx.set_fonts(defs);
    ctx.data_mut(|d| d.insert_temp(installed_key(), installed.clone()));
    installed
}

/// The app's fonts plus the reader's families (see [`install`]).
pub(super) fn definitions(
    fams: &[FamilyInfo],
    serif: &str,
    sans: &str,
    kai: &str,
    generation: u64,
) -> (FontDefinitions, Installed) {
    let base = BASE.get().cloned().unwrap_or_default();
    let scale = f32::from_bits(TEXT_SCALE.load(Ordering::Relaxed));
    definitions_at(base, scale, fams, serif, sans, kai, generation)
}

/// [`definitions`], from the app's fonts with the interface's text at `scale`.
fn definitions_at(
    mut defs: FontDefinitions,
    scale: f32,
    fams: &[FamilyInfo],
    serif: &str,
    sans: &str,
    kai: &str,
    generation: u64,
) -> (FontDefinitions, Installed) {
    let fallback: Vec<String> = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    // At another text size, the book keeps the faces at their own.
    let fallback = if scale == 1.0 {
        fallback
    } else {
        let own: Vec<_> = fallback
            .iter()
            .filter_map(|n| Some((format!("{FIXED}-{n}"), defs.font_data.get(n)?.clone())))
            .collect();
        scale_faces(&mut defs, scale);
        let names: Vec<String> = own.iter().map(|(n, _)| n.clone()).collect();
        defs.font_data.extend(own);
        defs.families
            .insert(FontFamily::Name(FIXED.into()), names.clone());
        names
    };
    let fallback_vert = wenkai_vert();
    // Share a single mmap when regular/bold or serif/sans come from the same file.
    let mut mapped: HashMap<PathBuf, egui::epaint::text::Blob> = HashMap::new();
    let mut load_blob = |face: &Face| -> Option<egui::epaint::text::Blob> {
        match &face.path {
            None => Some(Arc::new(crate::png_report::WENKAI) as egui::epaint::text::Blob),
            Some(p) => {
                if let Some(b) = mapped.get(p) {
                    return Some(b.clone());
                }
                let b = blob(face)?;
                mapped.insert(p.clone(), b.clone());
                Some(b)
            }
        }
    };
    let mut variants = HashMap::new();
    let mut add = |slot: &str, choice: &str| {
        let name = format!("rd{generation}-{slot}");
        let base = FontFamily::Name(name.clone().into());
        let mut vert = fallback_vert;
        let mut faces = Vec::new();
        if let Some(fam) = fams.iter().find(|f| f.name.eq_ignore_ascii_case(choice)) {
            let regular = fam.face(400);
            for (i, face) in fam.faces.iter().enumerate() {
                let Some(blob) = load_blob(face) else {
                    continue;
                };
                let key = format!("{name}-{i}");
                let family = if regular.is_some_and(|r| std::ptr::eq(r, face)) {
                    vert = VertForms::from_font(blob.as_ref().as_ref(), face.index);
                    base.clone()
                } else {
                    FontFamily::Name(key.clone().into())
                };
                let data = FontData::from_blob(blob, face.index);
                let ital_axis = data
                    .variation_axes()
                    .iter()
                    .any(|a| a.tag.to_be_bytes() == *b"ital" && a.range.max >= 1.0);
                let italic_cmap = if face.italic || ital_axis {
                    face_cmap(data.as_ref(), face.index).map(Arc::from)
                } else {
                    None
                };
                defs.font_data.insert(key.clone(), Arc::new(data));
                let mut list = vec![key];
                list.extend(fallback.iter().cloned());
                defs.families.insert(family.clone(), list);
                faces.push(Variant {
                    family,
                    italic_cmap,
                    ital_axis,
                    weight: face.weight,
                    axis: face.axis,
                    italic: face.italic,
                });
            }
        }
        defs.families
            .entry(base.clone())
            .or_insert_with(|| fallback.clone());
        variants.insert(base.clone(), faces);
        (base, vert)
    };
    let (serif_f, serif_vert) = add("serif", serif);
    let (sans_f, sans_vert) = add("sans", sans);
    let (kai_f, kai_vert) = add("kai", if kai.is_empty() { BUNDLED } else { kai });
    let installed = Installed {
        serif: serif_f,
        sans: sans_f,
        kai: kai_f,
        variants: Arc::new(variants),
        body_weight: None,
        serif_vert,
        sans_vert,
        kai_vert,
        key: (serif.to_owned(), sans.to_owned(), kai.to_owned()),
    };
    (defs, installed)
}

// ---------------------------------------------------------------------------
// Font-atlas reset tracking

fn atlas_epoch_key() -> egui::Id {
    egui::Id::unique("hanstat-font-atlas-epoch")
}

/// Zero-glyph sentinel job kept warm in `epaint`'s per-viewport `GalleyCache`.
///
/// `epaint` clears `galley_caches` on every atlas reset (`TextOptions` change,
/// over 80 % fill auto-clear) and replaces `Fonts` (with an empty `GalleyCache`) on
/// `ctx.set_fonts` / `ctx.add_font`. Comparing `Arc::ptr_eq` against the
/// previous sentinel detects every reset without allocating any atlas pixels.
fn sentinel_job() -> egui::text::LayoutJob {
    egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_rows: 0,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[derive(Clone)]
struct AtlasEpochState {
    epoch: u64,
    sentinels: HashMap<egui::ViewportId, Arc<egui::Galley>>,
    options: egui::epaint::TextOptions,
    ppp_bits: u32,
    size: [usize; 2],
    fill_ratio: f32,
}

impl AtlasEpochState {
    fn stamp_reset(
        &self,
        options: egui::epaint::TextOptions,
        ppp_bits: u32,
        size: [usize; 2],
        fill_ratio: f32,
    ) -> bool {
        options != self.options
            || ppp_bits != self.ppp_bits
            || size[0] != self.size[0]
            || size[1] < self.size[1]
            || fill_ratio < self.fill_ratio
            || fill_ratio >= 1.0
    }
}

struct AtlasEpochPlugin;

impl egui::Plugin for AtlasEpochPlugin {
    fn debug_name(&self) -> &'static str {
        "hanstat-font-atlas-epoch"
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let _ = atlas_epoch_read(ui.ctx());
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let _ = atlas_epoch(ui.ctx());
    }
}

/// Register the per-pass font-atlas reset tracker on `ctx` (idempotent).
pub(crate) fn install_atlas_tracker(ctx: &egui::Context) {
    ctx.add_plugin(AtlasEpochPlugin);
}

/// Current font-atlas epoch without laying out any text (so early-pass
/// `ctx.set_fonts` can still apply immediately in the same pass).
///
/// Increments whenever `epaint`'s font atlas resets, rebuilds, overflows, or
/// changes `pixels_per_point` or `TextOptions`.
pub(super) fn atlas_epoch_read(ctx: &egui::Context) -> u64 {
    if ctx.data(|d| {
        d.get_temp::<Option<AtlasEpochState>>(atlas_epoch_key())
            .is_none()
    }) {
        install_atlas_tracker(ctx);
    }
    let (cached, options, size, fill_ratio) = ctx.fonts(|f| {
        (
            f.num_galleys_in_cache(),
            *f.options(),
            f.font_image_size(),
            f.font_atlas_fill_ratio(),
        )
    });
    let ppp_bits = ctx.pixels_per_point().to_bits();
    let vp = ctx.viewport_id();
    ctx.data_mut(|d| {
        let key = atlas_epoch_key();
        if let Some(state) = d.get_temp_mut_or_default::<Option<AtlasEpochState>>(key) {
            let had_sentinel = state.sentinels.contains_key(&vp);
            let reset = (had_sentinel && cached == 0)
                || state.stamp_reset(options, ppp_bits, size, fill_ratio);
            if reset {
                state.epoch += 1;
                state.sentinels.clear();
            }
            state.options = options;
            state.ppp_bits = ppp_bits;
            state.size = size;
            state.fill_ratio = fill_ratio;
            state.epoch
        } else {
            let state = AtlasEpochState {
                epoch: 1,
                sentinels: HashMap::new(),
                options,
                ppp_bits,
                size,
                fill_ratio,
            };
            d.insert_temp(key, Some(state));
            1
        }
    })
}

/// Current font-atlas epoch, probing and refreshing the sentinel in `epaint`'s
/// `GalleyCache` to catch mid-pass font replacements as well as pass-boundary
/// resets and atlas overflows.
pub(super) fn atlas_epoch(ctx: &egui::Context) -> u64 {
    if ctx.data(|d| {
        d.get_temp::<Option<AtlasEpochState>>(atlas_epoch_key())
            .is_none()
    }) {
        install_atlas_tracker(ctx);
    }
    let fresh = ctx.fonts_mut(|f| f.layout_job(sentinel_job()));
    let (options, size, fill_ratio) =
        ctx.fonts(|f| (*f.options(), f.font_image_size(), f.font_atlas_fill_ratio()));
    let ppp_bits = ctx.pixels_per_point().to_bits();
    let vp = ctx.viewport_id();
    ctx.data_mut(|d| {
        let key = atlas_epoch_key();
        if let Some(state) = d.get_temp_mut_or_default::<Option<AtlasEpochState>>(key) {
            let sentinel_evicted = state
                .sentinels
                .get(&vp)
                .is_some_and(|prev| !Arc::ptr_eq(prev, &fresh));
            let reset = sentinel_evicted || state.stamp_reset(options, ppp_bits, size, fill_ratio);
            if reset {
                state.epoch += 1;
                state.sentinels.clear();
            }
            state.sentinels.insert(vp, fresh);
            state.options = options;
            state.ppp_bits = ppp_bits;
            state.size = size;
            state.fill_ratio = fill_ratio;
            state.epoch
        } else {
            let mut sentinels = HashMap::new();
            sentinels.insert(vp, fresh);
            let state = AtlasEpochState {
                epoch: 1,
                sentinels,
                options,
                ppp_bits,
                size,
                fill_ratio,
            };
            d.insert_temp(key, Some(state));
            1
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{FIXED, FontFamily, definitions_at, scale_faces};
    use eframe::egui::{self, FontDefinitions, FontId};

    #[test]
    fn real_faces_and_variable_coordinates() {
        let (_, mut fonts) = definitions_at(FontDefinitions::default(), 1.0, &[], "", "", "", 0);
        let family = fonts.serif.clone();
        let italic = FontFamily::Name("italic".into());
        let cmap = super::face_cmap(crate::png_report::WENKAI, 0).unwrap();
        let upright = super::Variant {
            family: family.clone(),
            weight: 400,
            axis: Some((200, 900)),
            italic: false,
            ital_axis: false,
            italic_cmap: None,
        };
        let face = super::Variant {
            family: italic.clone(),
            italic: true,
            italic_cmap: Some(cmap.into()),
            ..upright.clone()
        };
        std::sync::Arc::make_mut(&mut fonts.variants).insert(family.clone(), vec![upright, face]);
        let f = fonts.select(&family, 450, true);
        assert_eq!(f.family, italic);
        assert!(f.real_italic('中') && !f.real_italic('\u{10ffff}') && !f.slant);
        assert_eq!(f.coords.as_ref()[0].1, 450.0);
        let bold = fonts.select(&family, 950, false);
        assert_eq!(bold.family, family);
        assert_eq!(bold.coords.as_ref()[0].1, 900.0);
        assert!(!bold.faux);
    }

    /// Every size grows alike, and the icons stay as they are.
    #[test]
    fn text_scale_keeps_proportions_and_icons() {
        let sizes = |scale: f32| {
            let mut defs = FontDefinitions::default();
            crate::icons::install(&mut defs);
            scale_faces(&mut defs, scale);
            let ctx = egui::Context::default();
            ctx.set_fonts(defs);
            ctx.run_ui(Default::default(), |_| {})
                .textures_delta
                .clear();
            let width = |t: &str, id: FontId| {
                ctx.fonts_mut(|f| {
                    f.layout_no_wrap(t.to_owned(), id, egui::Color32::WHITE)
                        .size()
                        .x
                })
            };
            let text = [10.5, 13.0, 19.0, 24.0]
                .map(|s| width("Running words known", FontId::proportional(s)));
            let icon = crate::icons::font(&ctx, 16.0, false).unwrap();
            (text, width(&crate::icons::GEAR.to_string(), icon))
        };
        let (text, icon) = sizes(1.0);
        for scale in [0.75, 1.25, 1.5] {
            let (t, i) = sizes(scale);
            for (a, b) in t.iter().zip(text) {
                assert!((a / b / scale - 1.0).abs() < 0.03, "{scale}: {a} {b}");
            }
            assert_eq!(i, icon);
        }
    }

    /// At another text size, the book's text and the popups' stay as they are.
    #[test]
    fn reader_families_are_not_scaled() {
        let base = FontDefinitions::default();
        let (defs, installed) = definitions_at(base.clone(), 1.5, &[], "", "", "", 0);
        let ui = &defs.families[&FontFamily::Proportional];
        let fixed = &defs.families[&FontFamily::Name(FIXED.into())];
        assert_eq!(ui.len(), fixed.len());
        assert!(defs.families[&installed.serif].ends_with(fixed));
        for (u, x) in ui.iter().zip(fixed) {
            let own = base.font_data[u].tweak.scale;
            assert_eq!(defs.font_data[u].tweak.scale, own * 1.5);
            assert_eq!(defs.font_data[x].tweak.scale, own);
        }
        let mut export = defs.clone();
        super::unscale_to(&base, &mut export);
        for u in ui {
            assert_eq!(export.font_data[u], base.font_data[u]);
        }
    }

    #[test]
    fn finds_user_fonts_without_os2_coverage_bits() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let data = home.join("custom-data");
        let font_dir = home.join(".local/share/fonts");
        let dirs = super::unix_font_dirs(Some(home), Some(&data), None);
        assert_eq!(dirs[0], data.join("fonts"));
        assert!(dirs.contains(&font_dir));
        assert!(dirs.contains(&std::path::PathBuf::from("/run/host/user-fonts")));

        let mut font = crate::png_report::WENKAI.to_vec();
        let os2 = super::table_records(&font)
            .into_iter()
            .find(|&r| &font[r..r + 4] == b"OS/2")
            .map(|r| super::be32(&font, r + 8).unwrap() as usize)
            .unwrap();
        font[os2 + 42..os2 + 58].fill(0);
        font[os2 + 78..os2 + 86].fill(0);
        std::fs::create_dir_all(&font_dir).unwrap();
        std::fs::write(font_dir.join("WenKai.ttf"), font).unwrap();

        let mut files = Vec::new();
        super::collect(&font_dir, &mut files, 0);
        let fonts = super::families_of(files);
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].name, super::BUNDLED);
        assert!(fonts[0].fits(false));
    }

    #[test]
    #[cfg(windows)]
    fn finds_system_cjk_fonts() {
        let fams = super::scan();
        let yahei = fams.iter().find(|f| f.name == "Microsoft YaHei");
        assert!(
            yahei.is_some(),
            "{:?}",
            fams.iter().map(|f| &f.name).collect::<Vec<_>>()
        );
        assert!(yahei.unwrap().weights().iter().any(|&w| w >= 600));
        assert!(fams.iter().all(|f| f.name != "Arial"));
    }

    /// A font file's table directory with `tags`, one face or a collection.
    fn directory(faces: &[&[&[u8; 4]]]) -> Vec<u8> {
        let mut out = Vec::new();
        let ttc = faces.len() > 1;
        let head = if ttc { 12 + 4 * faces.len() } else { 0 };
        if ttc {
            out.extend(b"ttcf");
            out.extend(0x0001_0000u32.to_be_bytes());
            out.extend((faces.len() as u32).to_be_bytes());
        }
        let mut dirs = Vec::new();
        for tags in faces {
            let at = head + dirs.len();
            if ttc {
                out.extend((at as u32).to_be_bytes());
            }
            dirs.extend(0x0001_0000u32.to_be_bytes());
            dirs.extend((tags.len() as u16).to_be_bytes());
            dirs.extend([0; 6]);
            for t in *tags {
                dirs.extend(*t);
                dirs.extend([0; 12]);
            }
        }
        out.extend(dirs);
        out
    }

    fn tags(font: &[u8]) -> Vec<String> {
        super::table_records(font)
            .into_iter()
            .map(|r| String::from_utf8_lossy(&font[r..r + 4]).into_owned())
            .collect()
    }

    #[test]
    fn hides_bitmap_tables_keeping_the_directory_sorted() {
        let face: &[&[u8; 4]] = &[
            b"DSIG", b"EBDT", b"EBLC", b"EBSC", b"GDEF", b"OS/2", b"glyf",
        ];
        let plain: &[&[u8; 4]] = &[b"OS/2", b"cmap", b"glyf"];
        let mut f = directory(&[face, plain]);
        assert!(super::bitmap_tables(&f));
        assert!(super::hide_bitmap_tables(&mut f));
        let t = tags(&f);
        assert_eq!(
            t,
            [
                "DSIG", "EBDt", "EBLc", "EBSc", "GDEF", "OS/2", "glyf", "OS/2", "cmap", "glyf"
            ]
        );
        assert!(t[..7].is_sorted() && t[7..].is_sorted());
        assert!(!super::bitmap_tables(&f));
        assert!(!super::hide_bitmap_tables(&mut f));

        let mut p = directory(&[plain]);
        let before = p.clone();
        assert!(!super::hide_bitmap_tables(&mut p));
        assert_eq!(p, before);
    }

    /// SimSun's bitmaps are hidden; YaHei, which has none, is not touched.
    #[test]
    #[cfg(windows)]
    fn system_fonts_with_and_without_bitmaps() {
        let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts");
        let mut simsun = std::fs::read(dir.join("simsun.ttc")).unwrap();
        assert!(super::bitmap_tables(&simsun));
        assert!(super::hide_bitmap_tables(&mut simsun));
        assert!(!super::bitmap_tables(&simsun));
        let mut yahei = std::fs::read(dir.join("msyh.ttc")).unwrap();
        let before = yahei.clone();
        assert!(!super::hide_bitmap_tables(&mut yahei));
        assert!(yahei == before);
    }
}
