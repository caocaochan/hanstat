//! Canonical, platform-independent Reader Settings Presets shared by Desktop,
//! Android Standard, Android E-Reader, and the sync/backup crate.
//!
//! A preset snapshots typography, layout, fine typesetting, the active script's
//! font slot, and an optional colour theme (`theme: None` leaves colours
//! unchanged; E-Reader ignores `theme` on apply and preserves it verbatim on
//! update/sync).

use crate::typeset::{HyphenationMode, KoBreaks, KoIndent, ScriptLang};
use serde::{Deserialize, Serialize};

pub const MAX_READER_PRESETS: usize = 64;
pub const MAX_BOOK_PRESET_LINKS: usize = 5_000;

pub const FONT_SIZE_MIN: u16 = 8;
pub const FONT_SIZE_MAX: u16 = 96;
pub const LINE_SPACING_MIN: u16 = 120;
pub const LINE_SPACING_MAX: u16 = 260;
pub const PARAGRAPH_SPACING_MAX: u16 = 250;
pub const MARGINS_H_MIN: u16 = 20;
pub const MARGINS_H_MAX: u16 = 320;
pub const MARGINS_V_MIN: u16 = 20;
pub const MARGINS_V_MAX: u16 = 270;
pub const MAX_LINE_WIDTH_MIN: u16 = 360;
pub const MAX_LINE_WIDTH_MAX: u16 = 1120;
pub const BODY_WEIGHT_MIN: u16 = 100;
pub const BODY_WEIGHT_MAX: u16 = 900;
pub const BOLD_ENHANCEMENT_MAX: u8 = 30;

pub const VALID_SCRIPTS: &[&str] = &["zh-Hans", "zh-Hant", "ja", "ko", "latin"];

fn default_true() -> bool {
    true
}

fn default_font_size() -> u16 {
    20
}

fn default_line_spacing() -> u16 {
    175
}

fn default_margins() -> u16 {
    100
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn clean_single_line(s: &str, max_bytes: usize) -> String {
    let stripped: String = s.chars().filter(|c| !c.is_control()).collect();
    truncate_utf8_bytes(stripped.trim(), max_bytes).to_owned()
}

/// Optional device tag for labeling and filtering presets across form factors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetDevice {
    Desktop,
    Mobile,
    Ereader,
}

impl PresetDevice {
    pub const ALL: [Self; 3] = [Self::Desktop, Self::Mobile, Self::Ereader];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Mobile => "mobile",
            Self::Ereader => "ereader",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim() {
            "desktop" => Some(Self::Desktop),
            "mobile" => Some(Self::Mobile),
            "ereader" => Some(Self::Ereader),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Mobile => "Phone",
            Self::Ereader => "E-Reader",
        }
    }
}

/// Canonical reader page mode shared across Desktop and Android.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetLayoutMode {
    #[default]
    SinglePage,
    TwoPageSpread,
    ContinuousScroll,
    Vertical,
    VisualNovel,
}

impl PresetLayoutMode {
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::SinglePage => "1 Pg",
            Self::TwoPageSpread => "2 Pg",
            Self::ContinuousScroll => "Scroll",
            Self::Vertical => "Vert",
            Self::VisualNovel => "VN",
        }
    }
}

/// Captured font families and body weight for a single script slot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetScriptFonts {
    /// One of `"zh-Hans"`, `"zh-Hant"`, `"ja"`, `"ko"`, `"latin"`.
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serif: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kai: Option<String>,
    /// Normal body weight (`100..=900`) for the preset's active body family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_weight: Option<u16>,
}

impl PresetScriptFonts {
    /// The primary body font family name for `sans_default`.
    pub fn active_family(&self, sans_default: bool) -> Option<&str> {
        if sans_default {
            self.sans.as_deref()
        } else {
            self.serif.as_deref()
        }
    }
}

/// Optional colour theme reference carried inside a preset.
/// Ignored on E-Reader apply and preserved untouched when updating on E-Reader.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetTheme {
    /// Built-in theme ID (e.g. `"catppuccin-mocha"`) or a `CustomThemeSpec.id`.
    pub id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub follow_app_theme: bool,
}

/// Typography, spacing, margins, and fine East Asian / Latin typesetting options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetTypography {
    #[serde(default, skip_serializing_if = "is_false")]
    pub sans_default: bool,
    /// Font size in px/sp (`8..=96`).
    #[serde(default = "default_font_size")]
    pub font_size: u16,
    /// Line spacing multiplier × 100 (`120..=260` → `1.20×..=2.60×`).
    #[serde(default = "default_line_spacing")]
    pub line_spacing_hundredths: u16,
    /// Paragraph spacing in em × 100 (`None` = Auto, `Some(0..=250)` → `0.00..=2.50 em`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paragraph_spacing_hundredths: Option<u16>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_book_paragraph_spacing: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_paragraph_indent: bool,
    /// Horizontal margin scale × 100 (`20..=320`; 100 = Desktop 1.0× / Android 20 dp).
    #[serde(default = "default_margins")]
    pub margins_h_hundredths: u16,
    /// Vertical margin scale × 100 (`20..=270`; 100 = Desktop 1.0× / Android 18 dp).
    #[serde(default = "default_margins")]
    pub margins_v_hundredths: u16,
    /// Max line width (`None` = Auto; `360..=1120` px/dp).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_line_width: Option<u16>,
    #[serde(default = "default_true")]
    pub show_ruby: bool,
    #[serde(default = "default_true")]
    pub squeeze_punct: bool,
    #[serde(default = "default_true")]
    pub latin_gap: bool,
    #[serde(default)]
    pub ko_breaks: KoBreaks,
    #[serde(default)]
    pub ko_indent: KoIndent,
    #[serde(default)]
    pub latin_hyphenation: HyphenationMode,
    #[serde(default = "default_true")]
    pub latin_optical_margins: bool,
    /// E-reader bold text enhancement (`0..=30`; ignored on Desktop and Standard Android,
    /// and preserved verbatim when those platforms update or sync a preset).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub bold_enhancement: u8,
}

impl Default for PresetTypography {
    fn default() -> Self {
        Self {
            sans_default: false,
            font_size: default_font_size(),
            line_spacing_hundredths: default_line_spacing(),
            paragraph_spacing_hundredths: None,
            use_book_paragraph_spacing: false,
            no_paragraph_indent: false,
            margins_h_hundredths: default_margins(),
            margins_v_hundredths: default_margins(),
            max_line_width: None,
            show_ruby: true,
            squeeze_punct: true,
            latin_gap: true,
            ko_breaks: KoBreaks::Auto,
            ko_indent: KoIndent::None,
            latin_hyphenation: HyphenationMode::Auto,
            latin_optical_margins: true,
            bold_enhancement: 0,
        }
    }
}

/// Page layout & direction settings bundled in a preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetLayout {
    pub mode: PresetLayoutMode,
    #[serde(default, skip_serializing_if = "is_false")]
    pub force_spread: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub vn_vertical: bool,
}

/// A named, syncable Reader Settings Preset.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderPreset {
    pub id: String,
    pub name: String,
    /// Optional device tag for labeling/filtering (`None` = All devices).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<PresetDevice>,
    /// Active script's font families & weight (`None` = leave font families untouched).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fonts: Option<PresetScriptFonts>,
    pub typography: PresetTypography,
    pub layout: PresetLayout,
    /// Optional colour theme (`None` = leave theme untouched).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<PresetTheme>,
    /// User display order (lower comes first).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub order: u32,
    /// Unix milliseconds when this preset was created or last modified (LWW sync key).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub updated_at: u64,
}

/// Per-book preset assignment (LWW by `at`; `preset_id: None` explicitly clears back to global).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookPresetMark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub at: u64,
}

/// Active reader state snapshot used for cross-platform Exact vs Modified detection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActiveReaderSnapshot {
    pub typography: PresetTypography,
    pub layout: PresetLayout,
    pub theme: PresetTheme,
    /// Active book's script fonts, if a book/script is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fonts: Option<PresetScriptFonts>,
    /// Installed font family names on the current device (optional; when non-empty,
    /// a preset font that is missing on this device won't spuriously flag "Modified").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installed_families: Vec<String>,
}

pub const fn script_key(lang: ScriptLang) -> &'static str {
    match lang {
        ScriptLang::ZhHans => "zh-Hans",
        ScriptLang::ZhHant => "zh-Hant",
        ScriptLang::Ja => "ja",
        ScriptLang::Ko => "ko",
        ScriptLang::Latin => "latin",
    }
}

pub fn is_valid_script(s: &str) -> bool {
    VALID_SCRIPTS.contains(&s)
}

pub fn script_badge(script: &str) -> &'static str {
    match script {
        "zh-Hans" => "简",
        "zh-Hant" => "繁",
        "ja" => "JA",
        "ko" => "KO",
        "latin" => "Latin",
        _ => "",
    }
}

pub fn script_label(script: &str) -> &'static str {
    match script {
        "zh-Hans" => "Simplified Chinese",
        "zh-Hant" => "Traditional Chinese",
        "ja" => "Japanese",
        "ko" => "Korean",
        "latin" => "Latin",
        _ => "Book",
    }
}

/// Short live specimen text for visual preset cards.
pub fn script_specimen(script: Option<&str>) -> &'static str {
    match script {
        Some("zh-Hant") => "夜讀 Aa",
        Some("ja") => "夜読 あア",
        Some("ko") => "야독 가나",
        Some("latin") => "Reader Aa",
        _ => "夜读 Aa",
    }
}

/// Convert canonical horizontal margin scale (hundredths; 100 = 1.0×) to Android dp (4..=64).
pub fn margins_h_to_android_dp(hundredths: u16) -> u16 {
    ((f32::from(hundredths) / 100.0) * 20.0)
        .round()
        .clamp(4.0, 64.0) as u16
}

/// Convert Android horizontal margin dp (4..=64) to canonical hundredths (20..=320).
pub fn android_dp_to_margins_h(dp: u16) -> u16 {
    ((f32::from(dp.clamp(4, 64)) / 20.0) * 100.0)
        .round()
        .clamp(f32::from(MARGINS_H_MIN), f32::from(MARGINS_H_MAX)) as u16
}

/// Convert canonical vertical margin scale (hundredths; 100 = 1.0×) to Android dp (4..=48).
pub fn margins_v_to_android_dp(hundredths: u16) -> u16 {
    ((f32::from(hundredths) / 100.0) * 18.0)
        .round()
        .clamp(4.0, 48.0) as u16
}

/// Convert Android vertical margin dp (4..=48) to canonical hundredths (20..=270).
pub fn android_dp_to_margins_v(dp: u16) -> u16 {
    ((f32::from(dp.clamp(4, 48)) / 18.0) * 100.0)
        .round()
        .clamp(f32::from(MARGINS_V_MIN), f32::from(MARGINS_V_MAX)) as u16
}

/// Convert canonical margin hundredths to Desktop scale factor (`0.5..=2.0`).
pub fn margins_to_desktop_scale(hundredths: u16) -> f32 {
    (f32::from(hundredths) / 100.0).clamp(0.5, 2.0)
}

/// Convert Desktop margin scale factor (`0.5..=2.0`) to canonical hundredths (`50..=200`).
pub fn desktop_scale_to_margins(scale: f32) -> u16 {
    (scale.clamp(0.5, 2.0) * 100.0).round() as u16
}

/// Generate a unique slug id (`preset-<slug>[-N]`) for a new reader preset.
pub fn make_preset_id(existing_ids: &[&str], name: &str, fallback_ts: u64) -> String {
    let slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .map(|c| c.to_ascii_lowercase())
        .take(24)
        .collect();
    let base = if slug.is_empty() {
        "preset".to_owned()
    } else {
        format!("preset-{slug}")
    };
    if !existing_ids.contains(&base.as_str()) {
        return base;
    }
    for n in 2..1000 {
        let cand = format!("{base}-{n}");
        if !existing_ids.contains(&cand.as_str()) {
            return cand;
        }
    }
    format!("preset-{fallback_ts}")
}

/// Sanitize a preset in place so oversized strings, control chars, or out-of-range
/// numbers are clamped cleanly before saving or syncing.
pub fn sanitize_preset(p: &mut ReaderPreset) {
    p.id = clean_single_line(&p.id, 64);
    p.name = clean_single_line(&p.name, 128);

    p.typography.font_size = p.typography.font_size.clamp(FONT_SIZE_MIN, FONT_SIZE_MAX);
    p.typography.line_spacing_hundredths = p
        .typography
        .line_spacing_hundredths
        .clamp(LINE_SPACING_MIN, LINE_SPACING_MAX);
    p.typography.paragraph_spacing_hundredths = p
        .typography
        .paragraph_spacing_hundredths
        .map(|v| v.min(PARAGRAPH_SPACING_MAX));
    p.typography.margins_h_hundredths = p
        .typography
        .margins_h_hundredths
        .clamp(MARGINS_H_MIN, MARGINS_H_MAX);
    p.typography.margins_v_hundredths = p
        .typography
        .margins_v_hundredths
        .clamp(MARGINS_V_MIN, MARGINS_V_MAX);
    p.typography.max_line_width = p
        .typography
        .max_line_width
        .filter(|&w| w > 0)
        .map(|w| w.clamp(MAX_LINE_WIDTH_MIN, MAX_LINE_WIDTH_MAX));
    p.typography.bold_enhancement = p.typography.bold_enhancement.min(BOLD_ENHANCEMENT_MAX);

    if let Some(fonts) = &mut p.fonts {
        fonts.script = clean_single_line(&fonts.script, 16);
        let clean_opt = |opt: &mut Option<String>| {
            if let Some(s) = opt {
                let c = clean_single_line(s, 128);
                if c.is_empty() {
                    *opt = None;
                } else {
                    *s = c;
                }
            }
        };
        clean_opt(&mut fonts.serif);
        clean_opt(&mut fonts.sans);
        clean_opt(&mut fonts.kai);
        fonts.body_weight = fonts
            .body_weight
            .map(|w| w.clamp(BODY_WEIGHT_MIN, BODY_WEIGHT_MAX));
        if !is_valid_script(&fonts.script) {
            p.fonts = None;
        }
    }

    if let Some(theme) = &mut p.theme {
        theme.id = clean_single_line(&theme.id, 128);
        if theme.id.is_empty() && !theme.follow_app_theme {
            p.theme = None;
        }
    }
}

/// Validate a preset for strict sync transfer acceptance.
pub fn validate_preset(p: &ReaderPreset) -> Result<(), &'static str> {
    if p.id.trim().is_empty()
        || p.id.len() > 64
        || p.id.chars().any(char::is_control)
        || p.name.trim().is_empty()
        || p.name.len() > 128
        || p.name.chars().any(char::is_control)
    {
        return Err("Invalid reader preset id or name.");
    }
    let t = &p.typography;
    if !(FONT_SIZE_MIN..=FONT_SIZE_MAX).contains(&t.font_size)
        || !(LINE_SPACING_MIN..=LINE_SPACING_MAX).contains(&t.line_spacing_hundredths)
        || t.paragraph_spacing_hundredths
            .is_some_and(|v| v > PARAGRAPH_SPACING_MAX)
        || !(MARGINS_H_MIN..=MARGINS_H_MAX).contains(&t.margins_h_hundredths)
        || !(MARGINS_V_MIN..=MARGINS_V_MAX).contains(&t.margins_v_hundredths)
        || t.max_line_width
            .is_some_and(|w| !(MAX_LINE_WIDTH_MIN..=MAX_LINE_WIDTH_MAX).contains(&w))
        || t.bold_enhancement > BOLD_ENHANCEMENT_MAX
    {
        return Err("Invalid reader preset typography values.");
    }
    if let Some(fonts) = &p.fonts {
        if !is_valid_script(&fonts.script) {
            return Err("Invalid reader preset script tag.");
        }
        let bad_fam = |opt: &Option<String>| {
            opt.as_ref()
                .is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control))
        };
        if bad_fam(&fonts.serif)
            || bad_fam(&fonts.sans)
            || bad_fam(&fonts.kai)
            || fonts
                .body_weight
                .is_some_and(|w| !(BODY_WEIGHT_MIN..=BODY_WEIGHT_MAX).contains(&w))
        {
            return Err("Invalid reader preset font entry.");
        }
    }
    if let Some(theme) = &p.theme
        && (theme.id.len() > 128 || theme.id.chars().any(char::is_control))
    {
        return Err("Invalid reader preset theme entry.");
    }
    Ok(())
}

/// Sort presets deterministically by `(order, lowercase name, id)`.
pub fn sort_presets(presets: &mut [ReaderPreset]) {
    presets.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn family_installed(installed: &[String], name: &str) -> bool {
    installed.is_empty() || installed.iter().any(|f| f.eq_ignore_ascii_case(name))
}

fn font_slot_matches(
    preset_slot: &Option<String>,
    active_slot: &Option<String>,
    installed: &[String],
) -> bool {
    match (preset_slot, active_slot) {
        (None, None) => true,
        (Some(p), Some(a)) if p.eq_ignore_ascii_case(a) => true,
        (Some(p), _) if !family_installed(installed, p) => true,
        _ => false,
    }
}

/// Returns `true` when `active` matches `preset` on every field `preset` controls.
///
/// - When `ignore_theme` is `true` (Android E-Reader), `preset.theme` is skipped and
///   `bold_enhancement` is compared. On Desktop and Standard Android (`ignore_theme == false`),
///   `bold_enhancement` is skipped instead.
/// - `preset.fonts` is only checked when `active.fonts` targets the same script.
/// - A preset font family not installed on the current device does not mark the preset modified.
/// - Margin comparison allows a small rounding tolerance (±3 hundredths) for Android dp round-trips.
pub fn preset_matches_snapshot(
    preset: &ReaderPreset,
    active: &ActiveReaderSnapshot,
    ignore_theme: bool,
) -> bool {
    let pt = &preset.typography;
    let at = &active.typography;
    let margins_close = pt.margins_h_hundredths.abs_diff(at.margins_h_hundredths) <= 3
        && pt.margins_v_hundredths.abs_diff(at.margins_v_hundredths) <= 3;

    let typo_ok = pt.sans_default == at.sans_default
        && pt.font_size == at.font_size
        && pt.line_spacing_hundredths == at.line_spacing_hundredths
        && pt.paragraph_spacing_hundredths == at.paragraph_spacing_hundredths
        && pt.use_book_paragraph_spacing == at.use_book_paragraph_spacing
        && pt.no_paragraph_indent == at.no_paragraph_indent
        && margins_close
        && pt.max_line_width == at.max_line_width
        && pt.show_ruby == at.show_ruby
        && pt.squeeze_punct == at.squeeze_punct
        && pt.latin_gap == at.latin_gap
        && pt.ko_breaks == at.ko_breaks
        && pt.ko_indent == at.ko_indent
        && pt.latin_hyphenation == at.latin_hyphenation
        && pt.latin_optical_margins == at.latin_optical_margins
        && (!ignore_theme || pt.bold_enhancement == at.bold_enhancement);

    if !typo_ok || preset.layout != active.layout {
        return false;
    }

    if !ignore_theme && let Some(pth) = &preset.theme {
        if pth.follow_app_theme != active.theme.follow_app_theme {
            return false;
        }
        if !pth.follow_app_theme && pth.id != active.theme.id {
            return false;
        }
    }

    if let (Some(pf), Some(af)) = (&preset.fonts, &active.fonts)
        && pf.script == af.script
    {
        let inst = &active.installed_families;
        if !font_slot_matches(&pf.serif, &af.serif, inst)
            || !font_slot_matches(&pf.sans, &af.sans, inst)
            || !font_slot_matches(&pf.kai, &af.kai, inst)
        {
            return false;
        }
        let body_missing = pf
            .active_family(pt.sans_default)
            .is_some_and(|f| !family_installed(inst, f));
        if !body_missing && pf.body_weight != af.body_weight {
            return false;
        }
    }

    true
}

/// Terse 1-line summary shown on preset cards across Desktop, Phone, and E-Reader.
pub fn preset_summary_line(preset: &ReaderPreset, theme_name: Option<&str>) -> String {
    let font_label = preset
        .fonts
        .as_ref()
        .and_then(|f| f.active_family(preset.typography.sans_default))
        .unwrap_or(if preset.typography.sans_default {
            "Sans"
        } else {
            "Serif"
        });
    let lh = format!(
        "{:.2}",
        f32::from(preset.typography.line_spacing_hundredths) / 100.0
    );
    let lh_clean = lh.trim_end_matches('0').trim_end_matches('.');
    let mut parts = vec![
        font_label.to_owned(),
        preset.typography.font_size.to_string(),
        format!("{lh_clean}×"),
        preset.layout.mode.short_label().to_owned(),
    ];
    if let Some(th) = theme_name.filter(|s| !s.trim().is_empty()) {
        parts.push(th.trim().to_owned());
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_preset() -> ReaderPreset {
        ReaderPreset {
            id: "preset-novel".to_owned(),
            name: "Night Novel".to_owned(),
            device: Some(PresetDevice::Desktop),
            fonts: Some(PresetScriptFonts {
                script: "zh-Hans".to_owned(),
                serif: Some("LXGW WenKai".to_owned()),
                sans: None,
                kai: None,
                body_weight: Some(400),
            }),
            typography: PresetTypography {
                sans_default: false,
                font_size: 22,
                line_spacing_hundredths: 180,
                paragraph_spacing_hundredths: Some(60),
                use_book_paragraph_spacing: false,
                no_paragraph_indent: false,
                margins_h_hundredths: 110,
                margins_v_hundredths: 100,
                max_line_width: Some(780),
                ..Default::default()
            },
            layout: PresetLayout {
                mode: PresetLayoutMode::TwoPageSpread,
                force_spread: false,
                vn_vertical: false,
            },
            theme: Some(PresetTheme {
                id: "catppuccin-mocha".to_owned(),
                follow_app_theme: false,
            }),
            order: 0,
            updated_at: 1_700_000_000_000,
        }
    }

    #[test]
    fn slug_id_generation_avoids_collisions() {
        assert_eq!(make_preset_id(&[], "Night Novel", 1), "preset-nightnovel");
        assert_eq!(
            make_preset_id(&["preset-nightnovel"], "Night Novel", 1),
            "preset-nightnovel-2"
        );
        assert_eq!(make_preset_id(&[], "夜读竖排", 99), "preset");
        assert_eq!(make_preset_id(&["preset"], "夜读竖排", 99), "preset-2");
    }

    #[test]
    fn sanitize_clamps_bounds_and_strips_invalid_script() {
        let mut p = sample_preset();
        p.name = "  My\nPreset\t ".to_owned();
        p.typography.font_size = 200;
        p.typography.line_spacing_hundredths = 999;
        p.typography.paragraph_spacing_hundredths = Some(500);
        p.typography.margins_h_hundredths = 5;
        p.typography.max_line_width = Some(100);
        p.typography.bold_enhancement = 99;
        p.fonts.as_mut().unwrap().script = "invalid".to_owned();
        sanitize_preset(&mut p);

        assert_eq!(p.name, "MyPreset");
        assert_eq!(p.typography.font_size, FONT_SIZE_MAX);
        assert_eq!(p.typography.line_spacing_hundredths, LINE_SPACING_MAX);
        assert_eq!(
            p.typography.paragraph_spacing_hundredths,
            Some(PARAGRAPH_SPACING_MAX)
        );
        assert_eq!(p.typography.margins_h_hundredths, MARGINS_H_MIN);
        assert_eq!(p.typography.max_line_width, Some(MAX_LINE_WIDTH_MIN));
        assert_eq!(p.typography.bold_enhancement, BOLD_ENHANCEMENT_MAX);
        assert!(p.fonts.is_none());
        assert!(validate_preset(&p).is_ok());
    }

    #[test]
    fn android_margin_round_trip_stays_within_match_tolerance() {
        for dp in [4u16, 12, 20, 32, 48, 64] {
            let h = android_dp_to_margins_h(dp);
            assert_eq!(margins_h_to_android_dp(h), dp);
        }
        for dp in [4u16, 12, 18, 28, 48] {
            let v = android_dp_to_margins_v(dp);
            assert_eq!(margins_v_to_android_dp(v), dp);
        }
    }

    #[test]
    fn match_detection_handles_missing_fonts_and_ereader_ignore_theme() {
        let p = sample_preset();
        let mut active = ActiveReaderSnapshot {
            typography: p.typography.clone(),
            layout: p.layout,
            theme: PresetTheme {
                id: "paper".to_owned(),
                follow_app_theme: false,
            },
            fonts: Some(PresetScriptFonts {
                script: "zh-Hans".to_owned(),
                serif: Some("Noto Serif CJK SC".to_owned()),
                sans: None,
                kai: None,
                body_weight: Some(500),
            }),
            installed_families: vec!["Noto Serif CJK SC".to_owned()],
        };
        // Different theme fails on desktop/standard...
        assert!(!preset_matches_snapshot(&p, &active, false));
        // ...but passes on E-Reader (ignore_theme = true) AND tolerates missing LXGW WenKai!
        assert!(preset_matches_snapshot(&p, &active, true));

        // Once theme matches, desktop/standard also matches despite uninstalled font.
        active.theme.id = "catppuccin-mocha".to_owned();
        assert!(preset_matches_snapshot(&p, &active, false));

        // Changing font size marks it modified everywhere.
        active.typography.font_size = 24;
        assert!(!preset_matches_snapshot(&p, &active, false));
        assert!(!preset_matches_snapshot(&p, &active, true));

        // Toggling no_paragraph_indent marks it modified everywhere.
        active.typography.font_size = p.typography.font_size;
        active.typography.no_paragraph_indent = true;
        assert!(!preset_matches_snapshot(&p, &active, false));
        assert!(!preset_matches_snapshot(&p, &active, true));

        // Changing bold_enhancement marks it modified on E-Reader only (ignored on Desktop/Standard).
        active.typography.no_paragraph_indent = false;
        active.typography.bold_enhancement = 12;
        assert!(preset_matches_snapshot(&p, &active, false));
        assert!(!preset_matches_snapshot(&p, &active, true));
    }

    #[test]
    fn summary_line_is_concise() {
        let p = sample_preset();
        assert_eq!(
            preset_summary_line(&p, Some("Catppuccin Mocha")),
            "LXGW WenKai · 22 · 1.8× · 2 Pg · Catppuccin Mocha"
        );
        assert_eq!(
            preset_summary_line(&p, None),
            "LXGW WenKai · 22 · 1.8× · 2 Pg"
        );
    }
}
