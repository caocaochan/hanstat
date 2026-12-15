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
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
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

/// Discovered Chinese/Korean font family with optional localized name, real
/// OpenType upright weights, and source file paths for on-demand registration
/// into GPUI.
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
    /// Real sorted, deduplicated upright weights (`OS/2` `usWeightClass` or
    /// upright `fvar` named-instance weights) present in this family.
    pub weights: Vec<u16>,
    /// Whether on-demand disk faces have already been registered via `add_fonts`.
    disk_faces_loaded: bool,
    /// Draws Chinese (`我的国` or `我的國` present in `cmap`).
    pub chinese: bool,
    /// Draws Korean Hangul (`가한글` present in `cmap`).
    pub hangul: bool,
    /// A Japanese face: kana present and made for Japan (OS/2 code page 932,
    /// or kana with no code page bits), so a Chinese font with kana (YaHei,
    /// SimSun) is not offered for Japanese books, where it would draw 直, 骨,
    /// 角 in their Chinese forms.
    #[doc(hidden)]
    pub japanese: bool,
}

impl ReaderFontFamily {
    /// Whether this family should be listed for a book in `lang`.
    pub fn fits(&self, lang: Lang) -> bool {
        match lang {
            Lang::Ko => self.hangul,
            Lang::Ja => self.japanese,
            _ => self.chinese,
        }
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

    /// Real upright weights available in this font family (sorted, deduplicated).
    pub fn available_weights(&self) -> &[u16] {
        &self.weights
    }

    /// Default upright weight for this family (closest real weight to 400 Regular).
    pub fn default_weight(&self) -> u16 {
        self.resolve_weight(None)
    }

    /// Snap an optional requested weight to an actual upright weight this family really has.
    pub fn resolve_weight(&self, requested: Option<u16>) -> u16 {
        let target = requested.unwrap_or(400);
        if self.weights.is_empty() {
            return target;
        }
        self.weights
            .iter()
            .copied()
            .min_by_key(|&w| (w.abs_diff(target), w))
            .unwrap_or(target)
    }
}

/// Human-friendly OpenType weight name for tooltips and summaries.
pub fn weight_name(weight: u16) -> &'static str {
    match weight {
        ..=150 => "Thin",
        151..=275 => "ExtraLight",
        276..=350 => "Light",
        351..=450 => "Regular",
        451..=550 => "Medium",
        551..=650 => "SemiBold",
        651..=750 => "Bold",
        751..=850 => "ExtraBold",
        _ => "Heavy",
    }
}

/// Instant startup list containing only the bundled literary font (0 ms).
/// Full system font scanning runs off-thread via [`scan_disk_cjk_fonts_bg`] + [`finalize_scanned_fonts`].
pub fn initial_bundled_fonts() -> Vec<ReaderFontFamily> {
    vec![ReaderFontFamily {
        name: FONT_LITERARY.to_owned(),
        local: Some("霞鹜文楷 (bundled)".to_owned()),
        legacy_name: None,
        gpui_family: Some(FONT_LITERARY.to_owned()),
        paths: Vec::new(),
        weights: vec![500],
        disk_faces_loaded: false,
        chinese: true,
        hangul: false,
        japanese: false,
    }]
}

/// Scan system + user font folders off the UI thread (parallelized via Rayon).
pub fn scan_disk_cjk_fonts_bg() -> Vec<ReaderFontFamily> {
    scan_disk_cjk_fonts()
}

/// Match background-scanned font families against GPUI's `TextSystem` and sort.
pub fn finalize_scanned_fonts(
    mut families: Vec<ReaderFontFamily>,
    cx: &App,
) -> Vec<ReaderFontFamily> {
    let gpui_names = cx.text_system().all_font_names();
    let gpui_lookup: HashMap<String, String> = gpui_names
        .iter()
        .map(|n| (n.to_lowercase(), n.clone()))
        .collect();
    #[cfg(target_os = "macos")]
    let (macos_ts, macos_fallback_id, app_fonts_dir) = {
        let ts = cx.text_system();
        let fallback_id = ts.resolve_font(&gpui::font("__hanstat_nonexistent_probe__"));
        (ts, fallback_id, hanstat::models::app_dir().join("fonts"))
    };
    for fam in &mut families {
        fam.gpui_family = match_gpui_name(fam, &gpui_lookup);
        // On macOS 15+ (Sequoia/Tahoe), system CJK families like `PingFang SC`
        // may be omitted from `all_font_names()` yet still resolve cleanly via
        // CoreText `select_family_by_name`. Probe `resolve_font` (against a
        // guaranteed-missing fallback sentinel) so we never feed system `.ttc`
        // files into `add_fonts` (which hardcodes collection index 0). Skip
        // families residing solely in `app_dir()/fonts` so we don't query
        // CoreText for app-downloaded fonts.
        #[cfg(target_os = "macos")]
        if fam.gpui_family.is_none() && fam.paths.iter().any(|p| !p.starts_with(&app_fonts_dir)) {
            for candidate in [
                Some(fam.name.as_str()),
                fam.legacy_name.as_deref(),
                fam.local.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                if probe_gpui_family(macos_ts, candidate, macos_fallback_id) {
                    fam.gpui_family = Some(candidate.to_owned());
                    break;
                }
            }
        }
    }
    sort_reader_fonts(&mut families);
    families
}

/// Probe whether GPUI's `TextSystem` resolves `family` natively (without
/// falling back to `fallback_id`). Uses `FontStyle::Oblique` so a miss never
/// poisons `TextSystem`'s negative cache for regular-style fonts loaded later
/// via `add_fonts`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn probe_gpui_family(ts: &gpui::TextSystem, family: &str, fallback_id: gpui::FontId) -> bool {
    let mut probe = gpui::font(family.to_owned());
    probe.style = gpui::FontStyle::Oblique;
    ts.resolve_font(&probe) != fallback_id
}

/// Scan system + user font folders for Chinese and Korean fonts only, keeping
/// bundled `LXGW WenKai` and high-quality CJK reading faces at the top.
#[allow(dead_code)]
pub fn scan_reader_fonts(cx: &App) -> Vec<ReaderFontFamily> {
    finalize_scanned_fonts(scan_disk_cjk_fonts(), cx)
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
    let needs_bundled_extra = families[idx].name.eq_ignore_ascii_case(FONT_LITERARY)
        && !families[idx].paths.is_empty()
        && !families[idx].disk_faces_loaded;
    if let Some(ref existing) = families[idx].gpui_family
        && !needs_bundled_extra
    {
        return Some(existing.clone());
    }
    let paths = families[idx].paths.clone();
    if paths.is_empty() {
        return Some(families[idx].name.clone());
    }
    let mut blobs: Vec<Cow<'static, [u8]>> = Vec::new();
    for p in paths.iter().take(16) {
        // On macOS, GPUI 0.2.2's `add_fonts` loads `Cow::Owned` buffers with
        // `Handle::from_memory(bytes, 0)`, which corrupts multi-face `.ttc`/`.otc`
        // collections by loading only face 0. Skip `.ttc`/`.otc` on macOS.
        #[cfg(target_os = "macos")]
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttc") || e.eq_ignore_ascii_case("otc"))
        {
            continue;
        }
        if let Ok(meta) = std::fs::metadata(p)
            && meta.len() <= 64 * 1024 * 1024
            && let Ok(bytes) = std::fs::read(p)
        {
            blobs.push(Cow::Owned(bytes));
        }
    }
    families[idx].disk_faces_loaded = true;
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

/// Ensure all currently configured fonts in `ReaderPrefs` are registered in GPUI,
/// batch-registering any missing files and calling `all_font_names()` only once.
pub fn ensure_prefs_fonts_loaded(prefs: &ReaderPrefs, families: &mut [ReaderFontFamily], cx: &App) {
    let mut target_indices: Vec<usize> = Vec::new();
    let mut blobs: Vec<Cow<'static, [u8]>> = Vec::new();
    for name in [
        prefs.serif.as_deref(),
        prefs.sans.as_deref(),
        prefs.kai.as_deref(),
        prefs.ko_serif.as_deref(),
        prefs.ko_sans.as_deref(),
        prefs.ja_serif.as_deref(),
        prefs.ja_sans.as_deref(),
        prefs.ja_kai.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if name.trim().is_empty() {
            continue;
        }
        let Some(idx) = families
            .iter()
            .position(|f| f.name.eq_ignore_ascii_case(name))
        else {
            continue;
        };
        let needs_bundled_extra = families[idx].name.eq_ignore_ascii_case(FONT_LITERARY)
            && !families[idx].paths.is_empty()
            && !families[idx].disk_faces_loaded;
        if (families[idx].gpui_family.is_some() && !needs_bundled_extra)
            || families[idx].paths.is_empty()
            || target_indices.contains(&idx)
        {
            continue;
        }
        target_indices.push(idx);
        families[idx].disk_faces_loaded = true;
        for p in families[idx].paths.iter().take(16) {
            #[cfg(target_os = "macos")]
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ttc") || e.eq_ignore_ascii_case("otc"))
            {
                continue;
            }
            if let Ok(meta) = std::fs::metadata(p)
                && meta.len() <= 64 * 1024 * 1024
                && let Ok(bytes) = std::fs::read(p)
            {
                blobs.push(Cow::Owned(bytes));
            }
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
        for idx in target_indices {
            families[idx].gpui_family = match_gpui_name(&families[idx], &gpui_lookup);
        }
    }
}

/// Pick the best installed default font name for a given style slot & script.
pub fn default_font_for_slot(
    families: &[ReaderFontFamily],
    slot: ReaderFontSlot,
    lang: Lang,
) -> String {
    if lang.is_ja() {
        return default_ja_font(families, slot);
    }
    let korean = lang.is_ko();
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

    let want = if korean && slot != ReaderFontSlot::Kai {
        Lang::Ko
    } else {
        Lang::Zh
    };
    for &pref in preferred {
        if let Some(found) = families
            .iter()
            .find(|f| f.fits(want) && f.name.eq_ignore_ascii_case(pref))
        {
            return found.name.clone();
        }
    }
    if let Some(first) = families.iter().find(|f| f.fits(want)) {
        return first.name.clone();
    }
    FONT_LITERARY.to_owned()
}

/// Japanese defaults: Japanese faces only, never a Chinese one (glyph shapes
/// differ). Mincho for Serif, Gothic for Sans, a textbook (教科書体) face for
/// the Kai slot, falling back to the Mincho.
fn default_ja_font(families: &[ReaderFontFamily], slot: ReaderFontSlot) -> String {
    const SERIF: &[&str] = &[
        "Noto Serif JP",
        "Noto Serif CJK JP",
        "Source Han Serif JP",
        "Yu Mincho",
        "YuMincho",
        "Hiragino Mincho ProN",
        // Fixed-width kana before proportional (P): body text keeps the grid.
        "BIZ UDMincho",
        "BIZ UDPMincho",
        "IPAexMincho",
        "IPAMincho",
        "MS Mincho",
        "MS PMincho",
    ];
    const SANS: &[&str] = &[
        "Noto Sans JP",
        "Noto Sans CJK JP",
        "Source Han Sans JP",
        "BIZ UDGothic",
        "BIZ UDPGothic",
        "Yu Gothic",
        "YuGothic",
        "Hiragino Sans",
        "Hiragino Kaku Gothic ProN",
        "Meiryo",
        "IPAexGothic",
        "MS Gothic",
        "MS PGothic",
    ];
    const TEXTBOOK: &[&str] = &[
        "Klee One",
        "UD Digi Kyokasho N",
        "UD Digi Kyokasho N-R",
        "UD Digi Kyokasho NP",
        "UD Digi Kyokasho NP-R",
        "UD Digi Kyokasho NK",
        "YuKyokasho",
        "YuKyokasho Yoko",
    ];
    let lists: &[&[&str]] = match slot {
        ReaderFontSlot::Serif => &[SERIF, SANS],
        ReaderFontSlot::Sans => &[SANS, SERIF],
        ReaderFontSlot::Kai => &[TEXTBOOK, SERIF, SANS],
    };
    for list in lists {
        for pref in *list {
            if let Some(found) = families
                .iter()
                .find(|f| f.fits(Lang::Ja) && f.name.eq_ignore_ascii_case(pref))
            {
                return found.name.clone();
            }
        }
    }
    families
        .iter()
        .find(|f| f.fits(Lang::Ja))
        .map(|f| f.name.clone())
        .unwrap_or_else(|| FONT_LITERARY.to_owned())
}

/// A pan-CJK face cut for China, Taiwan, Hong Kong or Korea (Source Han Sans
/// SC, Noto Serif KR, Noto Sans CJK TC): it covers Japan's code page but
/// draws that region's forms.
fn other_region_face(family: &str) -> bool {
    family.split([' ', '-', '_']).any(|t| {
        matches!(
            t,
            "SC" | "TC" | "HC" | "KR" | "K" | "CN" | "TW" | "HK" | "SG"
        )
    })
}

/// A pan-CJK face cut for Japan (Noto Sans CJK JP, Source Han Serif, whose
/// default region is Japan).
fn japan_face(family: &str) -> bool {
    family.split([' ', '-', '_']).any(|t| t == "JP" || t == "J")
        || matches!(family, "Source Han Sans" | "Source Han Serif")
}

/// The saved font for `slot` in books in `lang` (`None` = Default).
pub fn slot_pref(prefs: &ReaderPrefs, slot: ReaderFontSlot, lang: Lang) -> Option<&str> {
    match (slot, lang) {
        (ReaderFontSlot::Serif, Lang::Ko) => prefs.ko_serif.as_deref(),
        (ReaderFontSlot::Sans, Lang::Ko) => prefs.ko_sans.as_deref(),
        (ReaderFontSlot::Serif, Lang::Ja) => prefs.ja_serif.as_deref(),
        (ReaderFontSlot::Sans, Lang::Ja) => prefs.ja_sans.as_deref(),
        (ReaderFontSlot::Kai, Lang::Ja) => prefs.ja_kai.as_deref(),
        (ReaderFontSlot::Serif, _) => prefs.serif.as_deref(),
        (ReaderFontSlot::Sans, _) => prefs.sans.as_deref(),
        (ReaderFontSlot::Kai, _) => prefs.kai.as_deref(),
    }
    .map(str::trim)
    .filter(|s| !s.is_empty())
}

/// Where the font for `slot` in books in `lang` is saved.
pub fn slot_pref_mut(
    prefs: &mut ReaderPrefs,
    slot: ReaderFontSlot,
    lang: Lang,
) -> &mut Option<String> {
    match (slot, lang) {
        (ReaderFontSlot::Serif, Lang::Ko) => &mut prefs.ko_serif,
        (ReaderFontSlot::Sans, Lang::Ko) => &mut prefs.ko_sans,
        (ReaderFontSlot::Serif, Lang::Ja) => &mut prefs.ja_serif,
        (ReaderFontSlot::Sans, Lang::Ja) => &mut prefs.ja_sans,
        (ReaderFontSlot::Kai, Lang::Ja) => &mut prefs.ja_kai,
        (ReaderFontSlot::Serif, _) => &mut prefs.serif,
        (ReaderFontSlot::Sans, _) => &mut prefs.sans,
        (ReaderFontSlot::Kai, _) => &mut prefs.kai,
    }
}

/// Resolve the display/canonical font name configured for `slot` (falling back
/// to [`default_font_for_slot`] when the user left it on Default).
pub fn chosen_slot_font_name(
    prefs: &ReaderPrefs,
    families: &[ReaderFontFamily],
    slot: ReaderFontSlot,
    lang: Lang,
) -> String {
    slot_pref(prefs, slot, lang)
        .map(str::to_owned)
        .unwrap_or_else(|| default_font_for_slot(families, slot, lang))
}

/// Resolve the GPUI font family string to render body text for `prefs`.
pub fn active_reader_font(
    prefs: &ReaderPrefs,
    families: &[ReaderFontFamily],
    lang: Lang,
) -> String {
    let slot = active_body_slot(prefs);
    resolve_slot_gpui_font(prefs, families, slot, lang)
}

/// Active body typography slot (`Sans` when `sans_default` is enabled, else `Serif`).
pub const fn active_body_slot(prefs: &ReaderPrefs) -> ReaderFontSlot {
    if prefs.sans_default {
        ReaderFontSlot::Sans
    } else {
        ReaderFontSlot::Serif
    }
}

/// Resolve the active body font's effective upright OpenType weight (snapped to
/// a real weight the selected font actually contains).
pub fn active_reader_weight(prefs: &ReaderPrefs, families: &[ReaderFontFamily], lang: Lang) -> u16 {
    let slot = active_body_slot(prefs);
    let name = chosen_slot_font_name(prefs, families, slot, lang);
    let saved = prefs.body_weight_for(&name);
    families
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(&name))
        .map(|f| f.resolve_weight(saved))
        .unwrap_or_else(|| saved.unwrap_or(400))
}

/// Resolve the optional GPUI font family for Chinese UI elements (book titles,
/// chapter titles, etc.).
///
/// - When the user picked an explicit Chinese UI font in Settings, returns its
///   GPUI render family on every OS.
/// - When left on Default (`None`):
///   - On macOS, returns a verified native CJK family (or bundled `LXGW WenKai`)
///     so Chinese titles render directly instead of hitting CoreText's
///     `Inter` -> `.ttc` fallback glyph mismatch.
///   - On Windows/Linux, returns `None` so elements inherit `FONT_UI` +
///     `cjk_sans_fallbacks` (preserving current look for non-Chinese text).
pub fn resolve_chinese_ui_font(
    chosen: Option<&str>,
    families: &[ReaderFontFamily],
) -> Option<String> {
    if let Some(name) = chosen.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            families
                .iter()
                .find(|f| f.chinese && f.name.eq_ignore_ascii_case(name))
                .map(|f| f.render_family().to_owned())
                .unwrap_or_else(|| name.to_owned()),
        );
    }
    #[cfg(target_os = "macos")]
    {
        for pref in [
            "PingFang SC",
            "Hiragino Sans GB",
            "Songti SC",
            FONT_LITERARY,
        ] {
            if let Some(found) = families
                .iter()
                .find(|f| f.chinese && f.gpui_family.is_some() && f.name.eq_ignore_ascii_case(pref))
            {
                return Some(found.render_family().to_owned());
            }
        }
        Some(FONT_LITERARY.to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Resolve the GPUI font family string for a specific style slot.
pub fn resolve_slot_gpui_font(
    prefs: &ReaderPrefs,
    families: &[ReaderFontFamily],
    slot: ReaderFontSlot,
    lang: Lang,
) -> String {
    let name = chosen_slot_font_name(prefs, families, slot, lang);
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
    // Always ensure bundled LXGW WenKai (Medium 500) is present.
    if let Some(existing) = out
        .iter_mut()
        .find(|f| f.name.eq_ignore_ascii_case(FONT_LITERARY))
    {
        existing.chinese = true;
        if existing.local.is_none() {
            existing.local = Some("霞鹜文楷 (bundled)".to_owned());
        }
        if !existing.weights.contains(&500) {
            existing.weights.push(500);
            existing.weights.sort_unstable();
        }
    } else {
        out.push(ReaderFontFamily {
            name: FONT_LITERARY.to_owned(),
            local: Some("霞鹜文楷 (bundled)".to_owned()),
            legacy_name: None,
            gpui_family: Some(FONT_LITERARY.to_owned()),
            paths: Vec::new(),
            weights: vec![500],
            disk_faces_loaded: false,
            chinese: true,
            hangul: false,
            japanese: false,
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

#[derive(Clone, Serialize, Deserialize)]
struct ParsedFace {
    names: ParsedNames,
    scripts: Scripts,
    #[serde(default)]
    japanese: bool,
    weight: u16,
    italic: bool,
    /// Upright `wght` named-instance weights (or synthesized axis steps) from `fvar`.
    #[serde(default)]
    var_weights: Vec<u16>,
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedFontEntry {
    len: u64,
    mtime_secs: u64,
    faces: Vec<ParsedFace>,
}

fn font_cache_path() -> PathBuf {
    // v5: faces record `japanese`.
    hanstat::models::app_dir().join("font-scan-cache-v5.json")
}

fn file_sig(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

fn families_of(files: Vec<PathBuf>) -> Vec<ReaderFontFamily> {
    use rayon::prelude::*;

    // Load persistent `(path, len, mtime) -> parsed faces` disk cache so subsequent
    // startups skip OpenType parsing of 1,000+ unchanged system font files.
    let cache_path = font_cache_path();
    let old_cache: HashMap<String, CachedFontEntry> = hanstat::saver::read(&cache_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    let mut hits: Vec<(PathBuf, Vec<ParsedFace>)> = Vec::new();
    let mut to_parse: Vec<(PathBuf, String, u64, u64)> = Vec::new();
    let mut next_cache: HashMap<String, CachedFontEntry> = HashMap::with_capacity(files.len());
    let mut cache_dirty = false;

    for path in files {
        let key = path.to_string_lossy().into_owned();
        if let Some((len, mtime_secs)) = file_sig(&path) {
            if let Some(entry) = old_cache.get(&key)
                && entry.len == len
                && entry.mtime_secs == mtime_secs
            {
                if !entry.faces.is_empty() {
                    hits.push((path, entry.faces.clone()));
                }
                next_cache.insert(key, entry.clone());
                continue;
            }
            cache_dirty = true;
            to_parse.push((path, key, len, mtime_secs));
        }
    }
    if next_cache.len() + to_parse.len() != old_cache.len() {
        cache_dirty = true;
    }

    let freshly_parsed: Vec<_> = to_parse
        .into_par_iter()
        .map(|(path, key, len, mtime_secs)| {
            let faces = read_faces(&path).unwrap_or_default();
            (path, key, len, mtime_secs, faces)
        })
        .collect();

    for (path, key, len, mtime_secs, faces) in freshly_parsed {
        next_cache.insert(
            key,
            CachedFontEntry {
                len,
                mtime_secs,
                faces: faces.clone(),
            },
        );
        if !faces.is_empty() {
            hits.push((path, faces));
        }
    }

    if cache_dirty && let Ok(json) = serde_json::to_vec(&next_cache) {
        let _ = hanstat::saver::write(&cache_path, json);
        // Earlier versions' caches are never read again.
        for v in 1..5 {
            let _ = std::fs::remove_file(
                hanstat::models::app_dir().join(format!("font-scan-cache-v{v}.json")),
            );
        }
    }

    let parsed = hits;
    let mut by_name: BTreeMap<String, (ReaderFontFamily, Vec<u16>, Vec<u16>)> = BTreeMap::new();
    for (path, faces) in parsed {
        for face in faces {
            let key = face.names.primary.to_lowercase();
            let (entry, upright_w, fallback_w) = by_name.entry(key).or_insert_with(|| {
                (
                    ReaderFontFamily {
                        name: face.names.primary.clone(),
                        local: None,
                        legacy_name: None,
                        gpui_family: None,
                        paths: Vec::new(),
                        weights: Vec::new(),
                        disk_faces_loaded: false,
                        chinese: false,
                        hangul: false,
                        japanese: false,
                    },
                    Vec::new(),
                    Vec::new(),
                )
            });
            if entry.local.is_none() {
                entry.local = face.names.local.filter(|l| l != &entry.name);
            }
            if entry.legacy_name.is_none() {
                entry.legacy_name = face
                    .names
                    .legacy
                    .filter(|l| !l.eq_ignore_ascii_case(&entry.name));
            }
            entry.chinese |= face.scripts.0;
            entry.hangul |= face.scripts.1;
            entry.japanese |= face.japanese;
            if !entry.paths.contains(&path) {
                entry.paths.push(path.clone());
            }
            let target = if face.italic { fallback_w } else { upright_w };
            if !face.var_weights.is_empty() {
                target.extend(face.var_weights);
            } else {
                target.push(face.weight);
            }
        }
    }
    by_name
        .into_values()
        .map(|(mut fam, mut upright_w, mut fallback_w)| {
            let weights = if upright_w.is_empty() {
                &mut fallback_w
            } else {
                &mut upright_w
            };
            weights.sort_unstable();
            weights.dedup();
            fam.weights = std::mem::take(weights);
            fam
        })
        .collect()
}

#[derive(Clone, Serialize, Deserialize)]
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

fn read_faces(path: &Path) -> Option<Vec<ParsedFace>> {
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

/// Extract upright `wght` weights from an OpenType variable font's `fvar` table.
///
/// Prefers upright named instances (`fvar` instance records whose `ital`/`slnt`
/// axes are 0), because GPUI's native font matchers select discrete named
/// instances rather than synthesizing arbitrary off-instance weights. Falls
/// back to standard 100-step weights within `lo..=hi` if the variable font has
/// a `wght` axis without named instances.
fn fvar_upright_weights(t: &[u8]) -> Vec<u16> {
    let Some(axes_off) = be16(t, 4).map(|v| v as usize) else {
        return Vec::new();
    };
    let Some(axis_count) = be16(t, 8).map(|v| v as usize) else {
        return Vec::new();
    };
    let Some(axis_size) = be16(t, 10).map(|v| v as usize) else {
        return Vec::new();
    };
    if axis_size < 20 || axis_count == 0 {
        return Vec::new();
    }

    let mut wght_axis: Option<(usize, u16, u16, u16)> = None;
    let mut ital_idx: Option<usize> = None;
    let mut slnt_idx: Option<usize> = None;

    for i in 0..axis_count {
        let at = axes_off + i * axis_size;
        let Some(tag) = t.get(at..at + 4) else {
            return Vec::new();
        };
        if tag == b"wght" {
            let (Some(lo_f), Some(def_f), Some(hi_f)) = (
                fixed16_16(t, at + 4),
                fixed16_16(t, at + 8),
                fixed16_16(t, at + 12),
            ) else {
                return Vec::new();
            };
            let lo = lo_f.round().clamp(1.0, 1000.0) as u16;
            let def = def_f.round().clamp(1.0, 1000.0) as u16;
            let hi = hi_f.round().clamp(1.0, 1000.0) as u16;
            if lo < hi {
                wght_axis = Some((i, lo, def, hi));
            }
        } else if tag == b"ital" {
            ital_idx = Some(i);
        } else if tag == b"slnt" {
            slnt_idx = Some(i);
        }
    }

    let Some((wght_idx, lo, def, hi)) = wght_axis else {
        return Vec::new();
    };

    let mut weights = Vec::new();
    if let (Some(inst_count), Some(inst_size)) = (
        be16(t, 12).map(|v| v as usize),
        be16(t, 14).map(|v| v as usize),
    ) && inst_size >= 4 + axis_count * 4
    {
        let inst_off = axes_off + axis_count * axis_size;
        for i in 0..inst_count {
            let base = inst_off + i * inst_size + 4;
            let is_italic = ital_idx
                .and_then(|idx| fixed16_16(t, base + idx * 4))
                .is_some_and(|v| v.abs() > 0.01)
                || slnt_idx
                    .and_then(|idx| fixed16_16(t, base + idx * 4))
                    .is_some_and(|v| v.abs() > 0.01);
            if is_italic {
                continue;
            }
            if let Some(w_f) = fixed16_16(t, base + wght_idx * 4) {
                let w = w_f.round().clamp(lo as f32, hi as f32) as u16;
                weights.push(w);
            }
        }
    }

    if weights.is_empty() {
        weights.push(lo);
        weights.push(def.clamp(lo, hi));
        weights.push(hi);
        for step in (100u16..=900).step_by(100) {
            if step >= lo && step <= hi {
                weights.push(step);
            }
        }
    }

    weights.sort_unstable();
    weights.dedup();
    weights
}

fn read_face(f: &mut File, off: u64) -> Option<ParsedFace> {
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
    let kana = has(['あ', 'の', 'ア']);
    if scripts == (false, false) && !kana {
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
        && (!scripts.1 || japan_face(&names.primary))
        && match pages {
            Some(p) if p & 0x003E_0000 != 0 => p & (1 << 17) != 0,
            _ => true,
        };
    let var_weights = tables
        .get(&b"fvar"[..])
        .and_then(|&(o, l)| read_at(f, o, l.min(65536)))
        .map(|t| fvar_upright_weights(&t))
        .unwrap_or_default();
    Some(ParsedFace {
        names,
        scripts,
        japanese,
        weight,
        italic,
        var_weights,
    })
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
        assert!(fams[0].fits(Lang::Zh));
        assert_eq!(fams[0].available_weights(), &[500]);
        assert_eq!(fams[0].default_weight(), 500);
        assert_eq!(fams[0].resolve_weight(Some(700)), 500);
    }

    #[test]
    fn fvar_extracts_only_upright_named_instances() {
        // Synthetic fvar table with 2 axes (`wght` 200..900, `ital` 0..1) and 4 instances:
        // upright 300, upright 500, italic 700 (must be skipped), upright 700.
        let mut t = Vec::new();
        let push_u16 = |buf: &mut Vec<u8>, v: u16| buf.extend_from_slice(&v.to_be_bytes());
        let push_fixed =
            |buf: &mut Vec<u8>, v: i32| buf.extend_from_slice(&(v << 16).to_be_bytes());
        // Header (16 bytes): major=1, minor=0, axesOff=16, reserved=2, axisCount=2, axisSize=20, instCount=4, instSize=12
        push_u16(&mut t, 1);
        push_u16(&mut t, 0);
        push_u16(&mut t, 16);
        push_u16(&mut t, 2);
        push_u16(&mut t, 2);
        push_u16(&mut t, 20);
        push_u16(&mut t, 4);
        push_u16(&mut t, 12);
        // Axis 0: wght 200..400..900
        t.extend_from_slice(b"wght");
        push_fixed(&mut t, 200);
        push_fixed(&mut t, 400);
        push_fixed(&mut t, 900);
        push_u16(&mut t, 0);
        push_u16(&mut t, 256);
        // Axis 1: ital 0..0..1
        t.extend_from_slice(b"ital");
        push_fixed(&mut t, 0);
        push_fixed(&mut t, 0);
        push_fixed(&mut t, 1);
        push_u16(&mut t, 0);
        push_u16(&mut t, 257);
        // Instances (subfamilyNameID, flags, wght, ital)
        for &(w, ital) in &[(300, 0), (500, 0), (800, 1), (700, 0)] {
            push_u16(&mut t, 258);
            push_u16(&mut t, 0);
            push_fixed(&mut t, w);
            push_fixed(&mut t, ital);
        }

        assert_eq!(fvar_upright_weights(&t), vec![300, 500, 700]);
    }

    /// Japanese books list Japanese faces only: kana alone is not enough
    /// (YaHei and SimSun have kana but draw Chinese forms).
    #[test]
    fn japanese_books_get_japanese_fonts() {
        let fam = |name: &str, chinese: bool, japanese: bool| ReaderFontFamily {
            name: name.to_owned(),
            local: None,
            legacy_name: None,
            gpui_family: None,
            paths: Vec::new(),
            weights: vec![400],
            disk_faces_loaded: false,
            chinese,
            hangul: false,
            japanese,
        };
        let fams = vec![
            fam(FONT_LITERARY, true, false),
            fam("Microsoft YaHei", true, false),
            fam("Yu Gothic", true, true),
            fam("Yu Mincho", true, true),
            fam("UD Digi Kyokasho NP", true, true),
            fam("UD Digi Kyokasho N", true, true),
        ];
        let pick = |slot| default_font_for_slot(&fams, slot, Lang::Ja);
        assert_eq!(pick(ReaderFontSlot::Serif), "Yu Mincho");
        assert_eq!(pick(ReaderFontSlot::Sans), "Yu Gothic");
        assert_eq!(pick(ReaderFontSlot::Kai), "UD Digi Kyokasho N");
        assert_eq!(
            default_font_for_slot(&fams, ReaderFontSlot::Serif, Lang::Zh),
            FONT_LITERARY
        );
        // Choices are kept per language.
        let mut prefs = ReaderPrefs::default();
        *slot_pref_mut(&mut prefs, ReaderFontSlot::Serif, Lang::Ja) = Some("Yu Gothic".into());
        assert_eq!(
            chosen_slot_font_name(&prefs, &fams, ReaderFontSlot::Serif, Lang::Ja),
            "Yu Gothic"
        );
        assert_eq!(
            chosen_slot_font_name(&prefs, &fams, ReaderFontSlot::Serif, Lang::Zh),
            FONT_LITERARY
        );
    }

    /// The scanner marks a face Japanese by its code pages (Windows fonts).
    #[cfg(windows)]
    #[test]
    fn scanner_tells_japanese_faces_from_chinese_ones() {
        let dir = std::path::Path::new(r"C:\Windows\Fonts");
        let files: Vec<_> = ["msgothic.ttc", "msyh.ttc", "simsun.ttc", "malgun.ttf"]
            .iter()
            .map(|f| dir.join(f))
            .filter(|p| p.exists())
            .collect();
        let fams = families_of(files);
        let ja = |name: &str| fams.iter().find(|f| f.name == name).map(|f| f.japanese);
        assert_eq!(ja("MS Gothic"), Some(true));
        if let Some(malgun) = ja("Malgun Gothic") {
            assert!(!malgun);
        }
        if let Some(yahei) = ja("Microsoft YaHei") {
            assert!(!yahei);
        }
        if let Some(simsun) = ja("SimSun") {
            assert!(!simsun);
        }
        assert!(other_region_face("Source Han Serif SC"));
        assert!(other_region_face("Noto Sans CJK KR"));
        assert!(!other_region_face("Noto Serif JP"));
        assert!(!other_region_face("Klee One"));
    }

    #[test]
    fn resolve_weight_snaps_to_real_family_weights() {
        let fam = ReaderFontFamily {
            name: "Microsoft YaHei".to_owned(),
            local: None,
            legacy_name: None,
            gpui_family: None,
            paths: Vec::new(),
            weights: vec![290, 400, 700],
            disk_faces_loaded: false,
            chinese: true,
            hangul: false,
            japanese: false,
        };
        assert_eq!(fam.default_weight(), 400);
        assert_eq!(fam.resolve_weight(Some(290)), 290);
        assert_eq!(fam.resolve_weight(Some(300)), 290);
        assert_eq!(fam.resolve_weight(Some(600)), 700);
        assert_eq!(fam.resolve_weight(Some(900)), 700);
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
