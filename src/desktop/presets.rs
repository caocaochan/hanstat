//! Desktop Reader Settings Presets persistence, snapshot/apply helpers, and
//! per-book preset binding support.

use crate::app::ReaderLayoutMode;
use crate::reader_state::ReaderPrefs;
use hanstat_reading_core::presets::{
    ActiveReaderSnapshot, BookPresetMark, MAX_READER_PRESETS, PresetDevice, PresetLayout,
    PresetLayoutMode, PresetScriptFonts, PresetTheme, PresetTypography, ReaderPreset,
    desktop_scale_to_margins, make_preset_id, margins_to_desktop_scale, preset_matches_snapshot,
    sanitize_preset, script_key, sort_presets,
};
use hanstat_reading_core::typeset::ScriptLang;
use hanstat_sync::lan::ReaderPresetsSync;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn presets_path() -> PathBuf {
    hanstat::models::app_dir().join("reader_presets.json")
}

/// On-disk store for desktop reader presets (`%LOCALAPPDATA%\hanstat\reader_presets.json`),
/// using the exact same structure as `ReaderPresetsSync` so LAN, Dropbox, and backups
/// require zero lossy conversion.
#[derive(Clone, Debug, Default)]
pub struct ReaderPresetsStore {
    pub data: ReaderPresetsSync,
}

impl ReaderPresetsStore {
    pub fn load() -> Self {
        let p = presets_path();
        let mut data: ReaderPresetsSync = hanstat::saver::read(&p)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for preset in &mut data.presets {
            sanitize_preset(preset);
        }
        data.presets
            .retain(|p| !p.id.is_empty() && !p.name.is_empty());
        sort_presets(&mut data.presets);
        Self { data }
    }

    pub fn save(&self) -> Result<(), String> {
        let p = presets_path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let json = serde_json::to_vec_pretty(&self.data)
            .map_err(|e| format!("Failed serializing reader presets: {e}"))?;
        hanstat::saver::write(&p, json)
            .map_err(|e| format!("Failed saving reader_presets.json: {e}"))
    }

    pub fn presets(&self) -> &[ReaderPreset] {
        &self.data.presets
    }

    pub fn get(&self, id: &str) -> Option<&ReaderPreset> {
        self.data.presets.iter().find(|p| p.id == id)
    }

    pub fn next_order(&self) -> u32 {
        self.data
            .presets
            .iter()
            .map(|p| p.order)
            .max()
            .map_or(0, |m| m.saturating_add(1))
    }

    pub fn make_id(&self, name: &str) -> String {
        let ids: Vec<&str> = self.data.presets.iter().map(|p| p.id.as_str()).collect();
        make_preset_id(&ids, name, now_unix_ms())
    }

    pub fn upsert(&mut self, mut preset: ReaderPreset) -> Result<ReaderPreset, String> {
        sanitize_preset(&mut preset);
        if preset.name.is_empty() {
            return Err("Preset name cannot be empty.".to_owned());
        }
        if preset.id.is_empty() {
            preset.id = self.make_id(&preset.name);
        }
        preset.updated_at = now_unix_ms().max(1);
        self.data.deleted.remove(&preset.id);
        if let Some(pos) = self.data.presets.iter().position(|p| p.id == preset.id) {
            self.data.presets[pos] = preset.clone();
        } else {
            if self.data.presets.len() >= MAX_READER_PRESETS {
                return Err(format!(
                    "You can save at most {MAX_READER_PRESETS} reader presets."
                ));
            }
            self.data.presets.push(preset.clone());
        }
        sort_presets(&mut self.data.presets);
        self.save()?;
        Ok(preset)
    }

    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        let before = self.data.presets.len();
        self.data.presets.retain(|p| p.id != id);
        if self.data.presets.len() == before {
            return Ok(false);
        }
        self.data
            .deleted
            .insert(id.to_owned(), now_unix_ms().max(1));
        self.save()?;
        Ok(true)
    }

    pub fn duplicate(&mut self, id: &str) -> Result<Option<ReaderPreset>, String> {
        let Some(orig) = self.get(id).cloned() else {
            return Ok(None);
        };
        let mut copy = orig;
        copy.name = format!("{} (copy)", copy.name);
        copy.id = self.make_id(&copy.name);
        copy.order = self.next_order();
        let saved = self.upsert(copy)?;
        Ok(Some(saved))
    }

    pub fn move_preset(&mut self, id: &str, delta: i32) -> Result<bool, String> {
        let Some(idx) = self.data.presets.iter().position(|p| p.id == id) else {
            return Ok(false);
        };
        let target = if delta < 0 {
            idx.saturating_sub((-delta) as usize)
        } else {
            (idx + delta as usize).min(self.data.presets.len().saturating_sub(1))
        };
        if target == idx {
            return Ok(false);
        }
        let item = self.data.presets.remove(idx);
        self.data.presets.insert(target, item);
        let ts = now_unix_ms().max(1);
        for (i, p) in self.data.presets.iter_mut().enumerate() {
            if p.order != i as u32 {
                p.order = i as u32;
                p.updated_at = ts;
            }
        }
        self.save()?;
        Ok(true)
    }

    /// Look up the preset explicitly bound to `book_id`, if any (and if it still exists).
    pub fn book_preset(&self, book_id: &str) -> Option<&ReaderPreset> {
        let pid = self
            .data
            .book_presets
            .get(book_id)
            .and_then(|m| m.preset_id.as_deref())?;
        self.get(pid)
    }

    pub fn book_preset_id(&self, book_id: &str) -> Option<&str> {
        self.book_preset(book_id).map(|p| p.id.as_str())
    }

    pub fn set_book_preset(
        &mut self,
        book_id: &str,
        preset_id: Option<String>,
    ) -> Result<(), String> {
        self.data.book_presets.insert(
            book_id.to_owned(),
            BookPresetMark {
                preset_id,
                at: now_unix_ms().max(1),
            },
        );
        self.save()
    }

    pub fn merge_sync(&mut self, incoming: &ReaderPresetsSync) -> Result<bool, String> {
        if !incoming.any() {
            return Ok(false);
        }
        if !self.data.merge(incoming) {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    pub fn clear_all() -> Result<(), String> {
        Self::default().save()
    }
}

/// Snapshot of global desktop reader settings preserved in memory while a book
/// with an assigned per-book preset is open.
#[derive(Clone, Debug)]
pub struct GlobalReaderBackup {
    pub prefs: ReaderPrefs,
    pub theme_id: String,
    pub font_size: f32,
    pub line_height: f32,
    pub layout_main: ReaderLayoutMode,
    pub layout_ja: ReaderLayoutMode,
}

/// Inline form state inside the `Aa → Presets` tab for creating or editing a preset.
#[derive(Clone, Debug)]
pub struct PresetEditorDraft {
    /// `None` = creating a new preset; `Some(id)` = editing metadata of an existing preset.
    pub editing_id: Option<String>,
    pub include_theme: bool,
    pub include_fonts: bool,
    pub device: Option<PresetDevice>,
    pub assign_to_book: bool,
}

pub fn layout_mode_to_preset(m: ReaderLayoutMode) -> PresetLayoutMode {
    match m {
        ReaderLayoutMode::SinglePage => PresetLayoutMode::SinglePage,
        ReaderLayoutMode::TwoPageSpread => PresetLayoutMode::TwoPageSpread,
        ReaderLayoutMode::ContinuousScroll => PresetLayoutMode::ContinuousScroll,
        ReaderLayoutMode::Vertical => PresetLayoutMode::Vertical,
        ReaderLayoutMode::VisualNovel => PresetLayoutMode::VisualNovel,
    }
}

pub fn preset_to_layout_mode(m: PresetLayoutMode) -> ReaderLayoutMode {
    match m {
        PresetLayoutMode::SinglePage => ReaderLayoutMode::SinglePage,
        PresetLayoutMode::TwoPageSpread => ReaderLayoutMode::TwoPageSpread,
        PresetLayoutMode::ContinuousScroll => ReaderLayoutMode::ContinuousScroll,
        PresetLayoutMode::Vertical => ReaderLayoutMode::Vertical,
        PresetLayoutMode::VisualNovel => ReaderLayoutMode::VisualNovel,
    }
}

pub fn capture_script_fonts(prefs: &ReaderPrefs, script: ScriptLang) -> PresetScriptFonts {
    let (serif, sans, kai) = match script {
        ScriptLang::ZhHans => (prefs.serif.clone(), prefs.sans.clone(), prefs.kai.clone()),
        ScriptLang::ZhHant => (
            prefs.zh_hant_serif.clone().or_else(|| prefs.serif.clone()),
            prefs.zh_hant_sans.clone().or_else(|| prefs.sans.clone()),
            prefs.zh_hant_kai.clone().or_else(|| prefs.kai.clone()),
        ),
        ScriptLang::Ja => (
            prefs.ja_serif.clone(),
            prefs.ja_sans.clone(),
            prefs.ja_kai.clone(),
        ),
        ScriptLang::Ko => (prefs.ko_serif.clone(), prefs.ko_sans.clone(), None),
        ScriptLang::Latin => (prefs.latin_serif.clone(), prefs.latin_sans.clone(), None),
    };
    let active_fam = if prefs.sans_default {
        sans.as_deref()
    } else {
        serif.as_deref()
    };
    let body_weight = active_fam.and_then(|f| prefs.body_weight_for(f));
    PresetScriptFonts {
        script: script_key(script).to_owned(),
        serif,
        sans,
        kai,
        body_weight,
    }
}

pub fn apply_script_fonts(prefs: &mut ReaderPrefs, fonts: &PresetScriptFonts, sans_default: bool) {
    match fonts.script.as_str() {
        "zh-Hans" => {
            prefs.serif.clone_from(&fonts.serif);
            prefs.sans.clone_from(&fonts.sans);
            prefs.kai.clone_from(&fonts.kai);
        }
        "zh-Hant" => {
            prefs.zh_hant_serif.clone_from(&fonts.serif);
            prefs.zh_hant_sans.clone_from(&fonts.sans);
            prefs.zh_hant_kai.clone_from(&fonts.kai);
        }
        "ja" => {
            prefs.ja_serif.clone_from(&fonts.serif);
            prefs.ja_sans.clone_from(&fonts.sans);
            prefs.ja_kai.clone_from(&fonts.kai);
        }
        "ko" => {
            prefs.ko_serif.clone_from(&fonts.serif);
            prefs.ko_sans.clone_from(&fonts.sans);
        }
        "latin" => {
            prefs.latin_serif.clone_from(&fonts.serif);
            prefs.latin_sans.clone_from(&fonts.sans);
        }
        _ => {}
    }
    if let Some(active_fam) = fonts.active_family(sans_default) {
        prefs.set_body_weight(active_fam, fonts.body_weight);
    }
}

pub fn missing_preset_fonts(fonts: &PresetScriptFonts, installed: &[String]) -> Vec<String> {
    if installed.is_empty() {
        return Vec::new();
    }
    let mut missing = Vec::new();
    for fam in [&fonts.serif, &fonts.sans, &fonts.kai]
        .into_iter()
        .flatten()
    {
        if !installed.iter().any(|i| i.eq_ignore_ascii_case(fam)) && !missing.contains(fam) {
            missing.push(fam.clone());
        }
    }
    missing
}

pub fn capture_typography(
    prefs: &ReaderPrefs,
    font_size: f32,
    line_height: f32,
) -> PresetTypography {
    let base_m = prefs.margins.clamp(0.5, 2.0);
    let mh = prefs.margins_h.unwrap_or(base_m).clamp(0.5, 2.0);
    let mv = prefs.margins_v.unwrap_or(base_m).clamp(0.5, 2.0);
    PresetTypography {
        sans_default: prefs.sans_default,
        font_size: hanstat_sync::lan::clamp_text_size(font_size).round() as u16,
        line_spacing_hundredths: (line_height.clamp(1.2, 2.6) * 100.0).round() as u16,
        paragraph_spacing_hundredths: prefs
            .paragraph_spacing
            .map(|p| (p.clamp(0.0, 2.5) * 100.0).round() as u16),
        use_book_paragraph_spacing: prefs.use_book_paragraph_spacing,
        no_paragraph_indent: prefs.no_paragraph_indent,
        margins_h_hundredths: desktop_scale_to_margins(mh),
        margins_v_hundredths: desktop_scale_to_margins(mv),
        max_line_width: prefs
            .page_width
            .map(|w| w.clamp(360.0, 1120.0).round() as u16),
        show_ruby: prefs.show_ruby,
        squeeze_punct: prefs.squeeze_punct,
        latin_gap: prefs.latin_gap,
        ko_breaks: prefs.ko_breaks,
        ko_indent: prefs.ko_indent,
        latin_hyphenation: prefs.latin_hyphenation,
        latin_optical_margins: prefs.latin_optical_margins,
        bold_enhancement: 0,
    }
}

pub fn capture_layout(prefs: &ReaderPrefs, active_layout: ReaderLayoutMode) -> PresetLayout {
    PresetLayout {
        mode: layout_mode_to_preset(active_layout),
        force_spread: false,
        vn_vertical: prefs.vn_vertical,
    }
}

pub fn capture_theme(prefs: &ReaderPrefs, theme_id: &str) -> PresetTheme {
    PresetTheme {
        id: theme_id.to_owned(),
        follow_app_theme: prefs.follow_app_theme,
    }
}

pub fn capture_active_snapshot(
    prefs: &ReaderPrefs,
    font_size: f32,
    line_height: f32,
    active_layout: ReaderLayoutMode,
    theme_id: &str,
    script: Option<ScriptLang>,
    installed_families: Vec<String>,
) -> ActiveReaderSnapshot {
    ActiveReaderSnapshot {
        typography: capture_typography(prefs, font_size, line_height),
        layout: capture_layout(prefs, active_layout),
        theme: capture_theme(prefs, theme_id),
        fonts: script.map(|s| capture_script_fonts(prefs, s)),
        installed_families,
    }
}

pub fn apply_typography_to_prefs(prefs: &mut ReaderPrefs, typo: &PresetTypography) -> (f32, f32) {
    prefs.sans_default = typo.sans_default;
    let size = hanstat_sync::lan::clamp_text_size(f32::from(typo.font_size));
    let lh = (f32::from(typo.line_spacing_hundredths) / 100.0).clamp(1.2, 2.6);
    prefs.size = size;
    prefs.line_spacing = lh;
    prefs.paragraph_spacing = typo
        .paragraph_spacing_hundredths
        .map(|p| (f32::from(p) / 100.0).clamp(0.0, 2.5));
    prefs.use_book_paragraph_spacing = typo.use_book_paragraph_spacing;
    prefs.no_paragraph_indent = typo.no_paragraph_indent;
    let mh = margins_to_desktop_scale(typo.margins_h_hundredths);
    let mv = margins_to_desktop_scale(typo.margins_v_hundredths);
    prefs.margins = mh;
    if (mh - mv).abs() > 0.005 {
        prefs.margins_h = Some(mh);
        prefs.margins_v = Some(mv);
    } else {
        prefs.margins_h = None;
        prefs.margins_v = None;
    }
    prefs.page_width = typo
        .max_line_width
        .map(|w| f32::from(w).clamp(480.0, 1120.0));
    prefs.show_ruby = typo.show_ruby;
    prefs.squeeze_punct = typo.squeeze_punct;
    prefs.latin_gap = typo.latin_gap;
    prefs.ko_breaks = typo.ko_breaks;
    prefs.ko_indent = typo.ko_indent;
    prefs.latin_hyphenation = typo.latin_hyphenation;
    prefs.latin_optical_margins = typo.latin_optical_margins;
    (size, lh)
}

#[allow(clippy::too_many_arguments)]
pub fn preset_matches_desktop(
    preset: &ReaderPreset,
    prefs: &ReaderPrefs,
    font_size: f32,
    line_height: f32,
    active_layout: ReaderLayoutMode,
    theme_id: &str,
    script: Option<ScriptLang>,
    installed_families: Vec<String>,
) -> bool {
    let snap = capture_active_snapshot(
        prefs,
        font_size,
        line_height,
        active_layout,
        theme_id,
        script,
        installed_families,
    );
    preset_matches_snapshot(preset, &snap, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_and_apply_round_trip_matches_exact() {
        let mut prefs = ReaderPrefs {
            ja_serif: Some("Shippori Mincho".into()),
            margins: 1.2,
            margins_h: Some(1.3),
            margins_v: Some(0.9),
            page_width: Some(820.0),
            paragraph_spacing: Some(0.75),
            use_book_paragraph_spacing: true,
            vn_vertical: true,
            follow_app_theme: false,
            ..Default::default()
        };
        prefs.set_body_weight("Shippori Mincho", Some(500));

        let preset = ReaderPreset {
            id: "preset-ja".into(),
            name: "JA Bunko".into(),
            device: Some(PresetDevice::Desktop),
            fonts: Some(capture_script_fonts(&prefs, ScriptLang::Ja)),
            typography: capture_typography(&prefs, 24.0, 1.85),
            layout: capture_layout(&prefs, ReaderLayoutMode::Vertical),
            theme: Some(capture_theme(&prefs, "solarized-light")),
            order: 0,
            updated_at: 1000,
        };

        let mut target = ReaderPrefs {
            serif: Some("Keep My Chinese Font".into()),
            ..Default::default()
        };
        let (fs, lh) = apply_typography_to_prefs(&mut target, &preset.typography);
        apply_script_fonts(
            &mut target,
            preset.fonts.as_ref().unwrap(),
            preset.typography.sans_default,
        );
        target.vn_vertical = preset.layout.vn_vertical;
        target.follow_app_theme = preset.theme.as_ref().unwrap().follow_app_theme;
        let layout = preset_to_layout_mode(preset.layout.mode);
        let theme_id = preset.theme.as_ref().unwrap().id.clone();

        // Applying a JA preset must never clobber zh-Hans fonts.
        assert_eq!(target.serif.as_deref(), Some("Keep My Chinese Font"));
        assert_eq!(target.ja_serif.as_deref(), Some("Shippori Mincho"));
        assert_eq!(target.body_weight_for("Shippori Mincho"), Some(500));
        assert!(preset_matches_desktop(
            &preset,
            &target,
            fs,
            lh,
            layout,
            &theme_id,
            Some(ScriptLang::Ja),
            vec!["Shippori Mincho".into()],
        ));
    }
}
