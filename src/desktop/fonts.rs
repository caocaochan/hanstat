//! Chinese & Korean system + user font scanner for the GPUI Reader.
//!
//! Scans system and user font directories across Windows, macOS, and Linux
//! (`/usr/share/fonts`, `/usr/local/share/fonts`, `~/.local/share/fonts`,
//! `~/.fonts`, Flatpak `/run/host/*fonts`, `$XDG_DATA_HOME/fonts`,
//! `$XDG_DATA_DIRS/*/fonts`, and app-downloaded fonts), inspects each
//! TrueType/OpenType face's `cmap` and `name` tables directly, and keeps only
//! fonts that actually draw Chinese (`我的国`/`我的國`) or Korean Hangul
//! (`가한글`).

use crate::icons::FONT_LITERARY;
use crate::reader_state::ReaderPrefs;
use gpui::App;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The three configurable typography slots in the Reader `Aa` panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReaderFontSlot {
    Serif,
    Sans,
    Kai,
}

impl ReaderFontSlot {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Serif => "Serif",
            Self::Sans => "Sans-serif",
            Self::Kai => "Kai",
        }
    }

    pub const fn id_suffix(self) -> &'static str {
        match self {
            Self::Serif => "serif",
            Self::Sans => "sans",
            Self::Kai => "kai",
        }
    }
}

/// Discovered Chinese/Korean font family with optional localized name and
/// source file paths for on-demand registration into GPUI.
#[derive(Clone, Debug)]
pub struct ReaderFontFamily {
    /// Canonical English/primary family name persisted in `reader.json`.
    pub name: String,
    /// Localized Chinese or Korean family name when distinct from `name`.
    pub local: Option<String>,
    /// Legacy `name` table ID 1 family when typographic ID 16 differed.
    pub legacy_name: Option<String>,
    /// Exact family name registered in GPUI's `TextSystem`, if matched.
    pub gpui_family: Option<String>,
    /// Disk paths for faces of this family (used to register user-installed
    /// fonts on demand if GPUI's system DB didn't index that directory).
    pub paths: Vec<PathBuf>,
    /// Draws Chinese (`我的国` or `我的國` present in `cmap`).
    pub chinese: bool,
    /// Draws Korean Hangul (`가한글` present in `cmap`).
    pub hangul: bool,
}

impl ReaderFontFamily {
    /// Whether this family should be listed for a Korean (`true`) or Chinese (`false`) book.
    pub fn fits(&self, korean: bool) -> bool {
        if korean { self.hangul } else { self.chinese }
    }

    /// Display label combining English name + localized CJK name when available.
    pub fn label(&self) -> String {
        match &self.local {
            Some(l) if l != &self.name => format!("{} · {l}", self.name),
            _ => self.name.clone(),
        }
    }

    /// Family name to hand to GPUI `.font_family(...)`.
    pub fn render_family(&self) -> &str {
        self.gpui_family.as_deref().unwrap_or(self.name.as_str())
    }
}

/// Scan system + user font folders for Chinese and Korean fonts only, keeping
/// bundled `LXGW WenKai` and high-quality CJK reading faces at the top.
pub fn scan_reader_fonts(cx: &App) -> Vec<ReaderFontFamily> {
    let gpui_names = cx.text_system().all_font_names();
    let gpui_lookup: HashMap<String, String> = gpui_names
        .iter()
        .map(|n| (n.to_lowercase(), n.clone()))
        .collect();

    let mut families = scan_disk_cjk_fonts();
    for fam in &mut families {
        fam.gpui_family = match_gpui_name(fam, &gpui_lookup);
    }

    sort_reader_fonts(&mut families);
    families
}

/// Ensure the chosen font family is registered with GPUI's `TextSystem` so
/// user-installed fonts outside GPUI's default search paths (e.g. Flatpak
/// `/run/host/user-fonts` or `app_dir()/fonts`) actually render when picked.
pub fn ensure_reader_font_loaded(
    families: &mut [ReaderFontFamily],
    chosen_name: &str,
    cx: &App,
) -> Option<String> {
    let idx = families
        .iter()
        .position(|f| f.name.eq_ignore_ascii_case(chosen_name))?;
    if let Some(ref existing) = families[idx].gpui_family {
        return Some(existing.clone());
    }
    let paths = families[idx].paths.clone();
    if paths.is_empty() {
        return Some(families[idx].name.clone());
    }
    let mut blobs: Vec<Cow<'static, [u8]>> = Vec::new();
    for p in paths.iter().take(4) {
        if let Ok(meta) = std::fs::metadata(p)
            && meta.len() <= 64 * 1024 * 1024
            && let Ok(bytes) = std::fs::read(p)
        {
            blobs.push(Cow::Owned(bytes));
        }
    }
    if !blobs.is_empty() {
        let _ = cx.text_system().add_fonts(blobs);
        let gpui_lookup: HashMap<String, String> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .map(|n| (n.to_lowercase(), n))
            .collect();
        families[idx].gpui_family = match_gpui_name(&families[idx], &gpui_lookup);
    }
    Some(families[idx].render_family().to_owned())
}

/// Ensure all currently configured fonts in `ReaderPrefs` are registered in GPUI.
pub fn ensure_prefs_fonts_loaded(prefs: &ReaderPrefs, families: &mut [ReaderFontFamily], cx: &App) {
    for name in [
        prefs.serif.as_deref(),
        prefs.sans.as_deref(),
        prefs.kai.as_deref(),
        prefs.ko_serif.as_deref(),
        prefs.ko_sans.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !name.trim().is_empty() {
            let _ = ensure_reader_font_loaded(families, name, cx);
        }
    }
}

/// Pick the best installed default font name for a given style slot & script.
pub fn default_font_for_slot(
    families: &[ReaderFontFamily],
    slot: ReaderFontSlot,
    korean: bool,
) -> String {
    let preferred: &[&str] = match (korean, slot) {
        (true, ReaderFontSlot::Serif) => &[
            "Nanum Myeongjo",
            "NanumMyeongjo",
            "Noto Serif KR",
            "Noto Serif CJK KR",
            "RIDIBatang",
            "Gowun Batang",
            "Batang",
            "AppleMyungjo",
            "UnBatang",
        ],
        (true, ReaderFontSlot::Sans) => &[
            "Pretendard Variable",
            "Pretendard",
            "Noto Sans KR",
            "Noto Sans CJK KR",
            "Nanum Gothic",
            "NanumGothic",
            "Malgun Gothic",
            "Apple SD Gothic Neo",
            "UnDotum",
        ],
        (false, ReaderFontSlot::Serif) => &[
            FONT_LITERARY,
            "Source Han Serif SC",
            "Noto Serif CJK SC",
            "Songti SC",
            "SimSun",
            "NSimSun",
            "Source Han Serif TC",
            "Noto Serif CJK TC",
            "FandolSong",
            "AR PL UMing CN",
            "PMingLiU",
        ],
        (false, ReaderFontSlot::Sans) => &[
            "Microsoft YaHei",
            "PingFang SC",
            "Source Han Sans SC",
            "Noto Sans CJK SC",
            "Microsoft JhengHei",
            "PingFang TC",
            "Source Han Sans TC",
            "Noto Sans CJK TC",
            "DengXian",
            "SimHei",
            "WenQuanYi Micro Hei",
            "WenQuanYi Zen Hei",
        ],
        (_, ReaderFontSlot::Kai) => &[
            FONT_LITERARY,
            "KaiTi",
            "Kaiti SC",
            "Kaiti TC",
            "BiauKai",
            "DFKai-SB",
            "FandolKai",
            "AR PL UKai CN",
            "AR PL UKai TW",
            "FangSong",
        ],
    };

    let want_ko = korean && slot != ReaderFontSlot::Kai;
    for &pref in preferred {
        if let Some(found) = families
            .iter()
            .find(|f| f.fits(want_ko) && f.name.eq_ignore_ascii_case(pref))
        {
            return found.name.clone();
        }
    }
    if let Some(first) = families.iter().find(|f| f.fits(want_ko)) {
        return first.name.clone();
    }
    FONT_LITERARY.to_owned()
}

/// Resolve the display/canonical font name configured for `slot` (falling back
/// to [`default_font_for_slot`] when the user left it on Default).
pub fn chosen_slot_font_name(
    prefs: &ReaderPrefs,
    families: &[ReaderFontFamily],
    slot: ReaderFontSlot,
    korean: bool,
) -> String {
    let explicit = match (slot, korean) {
        (ReaderFontSlot::Serif, false) => prefs.serif.as_deref(),
        (ReaderFontSlot::Sans, false) => prefs.sans.as_deref(),
        (ReaderFontSlot::Serif, true) => prefs.ko_serif.as_deref(),
        (ReaderFontSlot::Sans, true) => prefs.ko_sans.as_deref(),
        (ReaderFontSlot::Kai, _) => prefs.kai.as_deref(),
    };
    explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default_font_for_slot(families, slot, korean))
}

/// Resolve the GPUI font family string to render body text for `prefs`.
pub fn active_reader_font(
    prefs: &ReaderPrefs,
    families: &[ReaderFontFamily],
    korean: bool,
) -> String {
    let slot = if prefs.sans_default {
        ReaderFontSlot::Sans
    } else {
        ReaderFontSlot::Serif
    };
    resolve_slot_gpui_font(prefs, families, slot, korean)
}

/// Resolve the GPUI font family string for a specific style slot.
pub fn resolve_slot_gpui_font(
    prefs: &ReaderPrefs,
    families: &[ReaderFontFamily],
    slot: ReaderFontSlot,
    korean: bool,
) -> String {
    let name = chosen_slot_font_name(prefs, families, slot, korean);
    families
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(&name))
        .map(|f| f.render_family().to_owned())
        .unwrap_or(name)
}

fn match_gpui_name(
    fam: &ReaderFontFamily,
    gpui_lookup: &HashMap<String, String>,
) -> Option<String> {
    if let Some(hit) = gpui_lookup.get(&fam.name.to_lowercase()) {
        return Some(hit.clone());
    }
    if let Some(ref legacy) = fam.legacy_name
        && let Some(hit) = gpui_lookup.get(&legacy.to_lowercase())
    {
        return Some(hit.clone());
    }
    if let Some(ref local) = fam.local
        && let Some(hit) = gpui_lookup.get(&local.to_lowercase())
    {
        return Some(hit.clone());
    }
    None
}

fn sort_reader_fonts(families: &mut [ReaderFontFamily]) {
    const PREFERRED: &[&str] = &[
        FONT_LITERARY,
        "Source Han Serif SC",
        "Source Han Serif TC",
        "Source Han Sans SC",
        "Source Han Sans TC",
        "Noto Serif CJK SC",
        "Noto Serif CJK TC",
        "Noto Sans CJK SC",
        "Noto Sans CJK TC",
        "Microsoft YaHei",
        "Microsoft JhengHei",
        "SimSun",
        "NSimSun",
        "KaiTi",
        "FangSong",
        "SimHei",
        "DengXian",
        "PingFang SC",
        "PingFang TC",
        "Songti SC",
        "Kaiti SC",
        "WenQuanYi Micro Hei",
        "WenQuanYi Zen Hei",
        "AR PL UMing CN",
        "AR PL UKai CN",
        "Nanum Myeongjo",
        "NanumMyeongjo",
        "Noto Serif KR",
        "Noto Serif CJK KR",
        "RIDIBatang",
        "Gowun Batang",
        "Pretendard Variable",
        "Pretendard",
        "Noto Sans KR",
        "Noto Sans CJK KR",
        "Nanum Gothic",
        "NanumGothic",
        "Malgun Gothic",
        "Batang",
        "Gungsuh",
        "Apple SD Gothic Neo",
    ];
    families.sort_by(|a, b| {
        let ra = PREFERRED
            .iter()
            .position(|p| p.eq_ignore_ascii_case(&a.name))
            .unwrap_or(usize::MAX);
        let rb = PREFERRED
            .iter()
            .position(|p| p.eq_ignore_ascii_case(&b.name))
            .unwrap_or(usize::MAX);
        ra.cmp(&rb)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn scan_disk_cjk_fonts() -> Vec<ReaderFontFamily> {
    let mut files = Vec::new();
    for d in font_dirs() {
        collect_font_files(&d, &mut files, 0);
    }

    #[cfg(target_os = "linux")]
    {
        use std::collections::HashSet;
        use std::os::unix::fs::MetadataExt;
        // Flatpak / symlinks can expose the same font file through multiple paths.
        let mut seen = HashSet::new();
        files.retain(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && seen.insert((m.dev(), m.ino())))
        });
    }

    let mut out = families_of(files);
    // Always ensure bundled LXGW WenKai is present.
    if let Some(existing) = out
        .iter_mut()
        .find(|f| f.name.eq_ignore_ascii_case(FONT_LITERARY))
    {
        existing.chinese = true;
        if existing.local.is_none() {
            existing.local = Some("霞鹜文楷 (bundled)".to_owned());
        }
    } else {
        out.push(ReaderFontFamily {
            name: FONT_LITERARY.to_owned(),
            local: Some("霞鹜文楷 (bundled)".to_owned()),
            legacy_name: None,
            gpui_family: Some(FONT_LITERARY.to_owned()),
            paths: Vec::new(),
            chinese: true,
            hangul: false,
        });
    }
    out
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
    let app = hanstat::models::app_dir();
    dirs.push(app.join("fonts"));
    dirs.push(app.join("models"));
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

fn collect_font_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 6 {
                collect_font_files(&p, out, depth + 1);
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

fn families_of(files: Vec<PathBuf>) -> Vec<ReaderFontFamily> {
    let mut by_name: BTreeMap<String, ReaderFontFamily> = BTreeMap::new();
    for path in files {
        for (names, scripts) in read_faces(&path).unwrap_or_default() {
            let key = names.primary.to_lowercase();
            let entry = by_name.entry(key).or_insert_with(|| ReaderFontFamily {
                name: names.primary.clone(),
                local: None,
                legacy_name: None,
                gpui_family: None,
                paths: Vec::new(),
                chinese: false,
                hangul: false,
            });
            if entry.local.is_none() {
                entry.local = names.local.filter(|l| l != &entry.name);
            }
            if entry.legacy_name.is_none() {
                entry.legacy_name = names
                    .legacy
                    .filter(|l| !l.eq_ignore_ascii_case(&entry.name));
            }
            entry.chinese |= scripts.0;
            entry.hangul |= scripts.1;
            if !entry.paths.contains(&path) {
                entry.paths.push(path.clone());
            }
        }
    }
    by_name.into_values().collect()
}

struct ParsedNames {
    primary: String,
    legacy: Option<String>,
    local: Option<String>,
}

type Scripts = (bool, bool);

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

fn read_faces(path: &Path) -> Option<Vec<(ParsedNames, Scripts)>> {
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
    for off in offsets {
        if let Some(face) = read_face(&mut f, off as u64) {
            out.push(face);
        }
    }
    Some(out)
}

fn read_face(f: &mut File, off: u64) -> Option<(ParsedNames, Scripts)> {
    let dir = read_at(f, off, 12)?;
    let n = be16(&dir, 4)? as usize;
    let recs = read_at(f, off + 12, n * 16)?;
    let mut tables = HashMap::new();
    for i in 0..n {
        let r = &recs[i * 16..i * 16 + 16];
        tables.insert(&r[0..4], (be32(r, 8)? as u64, be32(r, 12)? as usize));
    }
    // Require scalable outlines.
    if !tables.contains_key(&b"glyf"[..])
        && !tables.contains_key(&b"CFF "[..])
        && !tables.contains_key(&b"CFF2"[..])
    {
        return None;
    }
    let &(co, cl) = tables.get(&b"cmap"[..])?;
    let cmap = read_at(f, co, cl)?;
    let has = |cs: [char; 3]| cs.iter().all(|c| cmap_has(&cmap, *c as u32));
    // Inspect the actual glyph map so fonts without OS/2 coverage flags are still found,
    // and non-CJK Latin/symbol/emoji fonts are strictly excluded.
    let scripts = (
        has(['我', '的', '国']) || has(['我', '的', '國']),
        has(['가', '한', '글']),
    );
    if scripts == (false, false) {
        return None;
    }
    let &(no, nl) = tables.get(&b"name"[..])?;
    let name_table = read_at(f, no, nl)?;
    let names = family_names(&name_table)?;
    if names.primary.starts_with('@') || names.primary.starts_with('.') {
        return None;
    }
    Some((names, scripts))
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

/// Extract (English primary family, legacy ID 1 family, localized CJK/Korean family)
/// from the OpenType `name` table, preferring typographic family (ID 16) over ID 1.
fn family_names(t: &[u8]) -> Option<ParsedNames> {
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
            && matches!(lang, 0x0804 | 0x0404 | 0x0C04 | 0x1004 | 0x1404 | 0x0412)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_font_dirs_includes_system_and_user_locations() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let data = home.join("custom-data");
        let dirs = unix_font_dirs(Some(home), Some(&data), None);
        assert!(dirs.contains(&PathBuf::from("/usr/share/fonts")));
        assert!(dirs.contains(&PathBuf::from("/usr/local/share/fonts")));
        assert!(dirs.contains(&home.join(".local/share/fonts")));
        assert!(dirs.contains(&home.join(".fonts")));
        assert!(dirs.contains(&data.join("fonts")));
        assert!(dirs.contains(&PathBuf::from("/run/host/user-fonts")));
    }

    #[test]
    fn scanner_keeps_only_cjk_or_korean_fonts() {
        let dir = tempfile::tempdir().unwrap();
        let wenkai = include_bytes!("../../assets/fonts/LXGWWenKai-Medium.ttf");
        let inter = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
        std::fs::write(dir.path().join("wenkai.ttf"), wenkai).unwrap();
        std::fs::write(dir.path().join("inter.ttf"), inter).unwrap();

        let mut files = Vec::new();
        collect_font_files(dir.path(), &mut files, 0);
        let fams = families_of(files);
        assert_eq!(fams.len(), 1);
        assert_eq!(fams[0].name, FONT_LITERARY);
        assert!(fams[0].fits(false));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn linux_scan_discovers_system_cjk_and_excludes_latin_only() {
        let fams = scan_disk_cjk_fonts();
        assert!(fams.iter().any(|f| f.name == FONT_LITERARY));
        assert!(fams.iter().all(|f| f.chinese || f.hangul));
        assert!(
            fams.iter()
                .all(|f| !f.name.eq_ignore_ascii_case("DejaVu Sans"))
        );
        assert!(fams.iter().all(|f| !f.name.eq_ignore_ascii_case("Ubuntu")));
        if Path::new("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf").exists() {
            assert!(
                fams.iter().any(|f| f.name.to_lowercase().contains("droid")),
                "expected Droid Sans Fallback from /usr/share/fonts, got: {:?}",
                fams.iter().map(|f| &f.name).collect::<Vec<_>>()
            );
        }
    }
}
