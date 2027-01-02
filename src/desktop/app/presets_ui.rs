//! Desktop `YeduApp` controller methods for Reader Settings Presets:
//! applying globally, per-book binding/unbinding with non-destructive global backup,
//! creating/editing/updating/duplicating/reordering/deleting presets, and sync reload.

use super::*;
use crate::presets::{
    GlobalReaderBackup, PresetEditorDraft, apply_script_fonts, apply_typography_to_prefs,
    capture_layout, capture_script_fonts, capture_theme, capture_typography, missing_preset_fonts,
    preset_matches_desktop, preset_to_layout_mode,
};
use hanstat_reading_core::presets::{PresetDevice, ReaderPreset};
use hanstat_reading_core::typeset::ScriptLang;

impl YeduApp {
    /// Current open book's script slot, if a book is open.
    pub fn open_book_script_lang(&self) -> Option<ScriptLang> {
        self.store.open_book.as_ref().map(|b| b.script_lang())
    }

    /// Names of font families currently known to Desktop (empty if scan hasn't finished yet).
    pub fn installed_font_family_names(&self) -> Vec<String> {
        if !self.reader_fonts_scanned {
            return Vec::new();
        }
        self.reader_fonts.iter().map(|f| f.name.clone()).collect()
    }

    /// Human-readable theme name for a preset that bundles a colour theme.
    pub fn preset_theme_display_name(&self, preset: &ReaderPreset) -> Option<String> {
        let th = preset.theme.as_ref()?;
        if th.follow_app_theme {
            return Some("Follow app".to_owned());
        }
        if let Some(built) = hanstat_reading_core::theme::reader_theme_by_id_opt(&th.id) {
            return Some(built.name.to_owned());
        }
        if let Some(ct) = self.custom_themes.iter().find(|c| c.id == th.id) {
            return Some(ct.name.clone());
        }
        if !th.id.is_empty() {
            return Some(th.id.clone());
        }
        None
    }

    /// Active preset info for the Reader `Aa` header bar:
    /// `Some((preset, is_book_bound, is_modified))`.
    pub fn active_preset_status(&self) -> Option<(ReaderPreset, bool, bool)> {
        let (preset, is_book_bound) = if let Some((_, pid)) = &self.active_book_preset
            && let Some(p) = self.reader_presets.get(pid)
        {
            (p.clone(), true)
        } else if let Some(pid) = self.reader_prefs.active_preset_id.as_deref()
            && let Some(p) = self.reader_presets.get(pid)
        {
            (p.clone(), false)
        } else {
            return None;
        };
        let exact = preset_matches_desktop(
            &preset,
            &self.reader_prefs,
            self.reader_font_size,
            self.reader_line_height,
            self.reader_layout,
            &self.reader_theme_id,
            self.open_book_script_lang(),
            self.installed_font_family_names(),
        );
        Some((preset, is_book_bound, !exact))
    }

    /// Restore global reader settings if a book-bound preset overlay is currently active.
    pub fn restore_global_reader_if_backed_up(&mut self) {
        if let Some(backup) = self.reader_global_backup.take() {
            self.reader_prefs = backup.prefs;
            self.reader_theme_id = backup.theme_id;
            self.reader_font_size = backup.font_size;
            self.reader_line_height = backup.line_height;
            self.reader_layout_main = backup.layout_main;
            self.reader_layout_ja = backup.layout_ja;
            self.reader_pages_cache_key = None;
        }
        self.active_book_preset = None;
    }

    fn snapshot_global_backup(&self) -> GlobalReaderBackup {
        GlobalReaderBackup {
            prefs: self.reader_prefs.clone(),
            theme_id: self.reader_theme_id.clone(),
            font_size: self.reader_font_size,
            line_height: self.reader_line_height,
            layout_main: self.reader_layout_main,
            layout_ja: self.reader_layout_ja,
        }
    }

    fn apply_preset_fields_into_live(&mut self, preset: &ReaderPreset) -> Vec<String> {
        let (fs, lh) = apply_typography_to_prefs(&mut self.reader_prefs, &preset.typography);
        self.reader_font_size = fs;
        self.reader_line_height = lh;

        let mut missing = Vec::new();
        if let Some(fonts) = &preset.fonts {
            apply_script_fonts(
                &mut self.reader_prefs,
                fonts,
                preset.typography.sans_default,
            );
            missing = missing_preset_fonts(fonts, &self.installed_font_family_names());
        }

        self.reader_prefs.vn_vertical = preset.layout.vn_vertical;
        let next_layout = preset_to_layout_mode(preset.layout.mode);
        let (before, place) = (self.reader_layout, self.shown_source());
        self.reader_layout = next_layout;
        if next_layout != before {
            self.stay_at(place)
        }

        if let Some(th) = &preset.theme {
            self.reader_prefs.follow_app_theme = th.follow_app_theme;
            if !th.id.is_empty() {
                self.reader_theme_id =
                    resolve_saved_reader_theme_id(&th.id, &self.custom_themes, self.dark_mode);
            }
        }
        self.reader_pages_cache_key = None;
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.vn_backlog_open = false;
        missing
    }

    /// Apply any per-book preset bound to the currently open book (called on book open
    /// and when entering Reader / after preset sync). Returns `true` if a book preset
    /// took effect.
    pub fn apply_book_preset_if_any(&mut self) -> bool {
        self.restore_global_reader_if_backed_up();
        let Some(book_id) = self.store.open_book.as_ref().map(|b| b.id.clone()) else {
            return false;
        };
        let Some(preset) = self.reader_presets.book_preset(&book_id).cloned() else {
            return false;
        };
        self.reader_global_backup = Some(self.snapshot_global_backup());
        let _ = self.apply_preset_fields_into_live(&preset);
        self.active_book_preset = Some((book_id, preset.id));
        true
    }

    /// Reload presets from disk (after LAN/Dropbox sync or backup restore) and refresh
    /// the active book overlay if needed.
    pub fn reload_reader_presets(&mut self, cx: &mut Context<Self>) {
        self.reader_presets = crate::presets::ReaderPresetsStore::load();
        if self.route == Route::Reader && self.store.open_book.is_some() {
            self.apply_layout_for_open_book();
            self.sync_numeric_inputs(cx);
            self.notify_dict_popup(cx);
        }
        cx.notify();
    }

    /// Apply `id` as global reader settings (snapshot-copy).
    pub fn apply_preset_globally(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(preset) = self.reader_presets.get(id).cloned() else {
            return;
        };
        // If a book-bound preset is currently open, restore global state first so we
        // don't accidentally persist the other book's overlay fields into reader.json.
        let had_book_binding = self.active_book_preset.is_some();
        if had_book_binding {
            if let Some(book_id) = self.store.open_book.as_ref().map(|b| b.id.clone()) {
                let _ = self.reader_presets.set_book_preset(&book_id, None);
            }
            self.restore_global_reader_if_backed_up();
        }
        let missing = self.apply_preset_fields_into_live(&preset);
        let next_layout = preset_to_layout_mode(preset.layout.mode);
        if self.open_book_is_ja() {
            self.reader_layout_ja = next_layout;
        } else {
            self.reader_layout_main = next_layout;
        }
        self.reader_prefs.active_preset_id = Some(preset.id.clone());
        self.save_reader_prefs();
        self.close_all_popups();
        self.sync_numeric_inputs(cx);
        self.notify_dict_popup(cx);
        if !missing.is_empty() {
            self.push_toast(
                format!(
                    "Applied “{}” (font {} not installed here)",
                    preset.name,
                    missing.join(", ")
                ),
                cx,
            );
        } else if had_book_binding {
            self.push_toast(
                format!("Applied “{}” globally (cleared book preset)", preset.name),
                cx,
            );
        } else {
            self.push_toast(format!("Applied preset “{}”", preset.name), cx);
        }
        cx.notify();
    }

    /// Assign `id` to the currently open book (or clear back to global defaults if already bound).
    pub fn toggle_book_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(book_id) = self.store.open_book.as_ref().map(|b| b.id.clone()) else {
            return;
        };
        let already = self.reader_presets.book_preset_id(&book_id) == Some(id);
        if already {
            self.clear_book_preset(cx);
            return;
        }
        let Some(preset) = self.reader_presets.get(id).cloned() else {
            return;
        };
        // Clear any legacy 4-field book_override so per-book presets are the single source of truth.
        if let Some(backup) = &mut self.reader_global_backup {
            backup.prefs.book_overrides.remove(&book_id);
        } else if self.reader_prefs.book_overrides.remove(&book_id).is_some() {
            self.save_reader_prefs();
        }
        if let Err(e) = self
            .reader_presets
            .set_book_preset(&book_id, Some(preset.id.clone()))
        {
            self.push_toast(e, cx);
            return;
        }
        self.restore_global_reader_if_backed_up();
        self.reader_global_backup = Some(self.snapshot_global_backup());
        let missing = self.apply_preset_fields_into_live(&preset);
        self.active_book_preset = Some((book_id, preset.id.clone()));
        self.close_all_popups();
        self.sync_numeric_inputs(cx);
        self.notify_dict_popup(cx);
        if !missing.is_empty() {
            self.push_toast(
                format!(
                    "Using “{}” for this book (font {} not installed)",
                    preset.name,
                    missing.join(", ")
                ),
                cx,
            );
        } else {
            self.push_toast(format!("Using “{}” for this book", preset.name), cx);
        }
        cx.notify();
    }

    /// Clear any per-book preset binding for the open book and return to global defaults.
    pub fn clear_book_preset(&mut self, cx: &mut Context<Self>) {
        let Some(book_id) = self.store.open_book.as_ref().map(|b| b.id.clone()) else {
            return;
        };
        if let Err(e) = self.reader_presets.set_book_preset(&book_id, None) {
            self.push_toast(e, cx);
            return;
        }
        self.apply_layout_for_open_book();
        self.close_all_popups();
        self.sync_numeric_inputs(cx);
        self.notify_dict_popup(cx);
        self.push_toast("Using global reader defaults for this book", cx);
        cx.notify();
    }

    pub fn open_new_preset_editor(
        &mut self,
        assign_to_book: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_name = format!("Preset {}", self.reader_presets.presets().len() + 1);
        self.preset_name_input.update(cx, |inp, cx| {
            inp.set_value(default_name);
            inp.select_everything();
            inp.focus(window);
            cx.notify();
        });
        self.preset_editor = Some(PresetEditorDraft {
            editing_id: None,
            include_theme: true,
            include_fonts: self.open_book_script_lang().is_some(),
            device: None,
            assign_to_book: assign_to_book && self.store.open_book.is_some(),
        });
        self.reader_aa_tab = AaTab::Presets;
        cx.notify();
    }

    pub fn open_edit_preset_editor(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.reader_presets.get(id).cloned() else {
            return;
        };
        self.preset_name_input.update(cx, |inp, cx| {
            inp.set_value(p.name.clone());
            inp.select_everything();
            inp.focus(window);
            cx.notify();
        });
        let book_bound = self
            .store
            .open_book
            .as_ref()
            .is_some_and(|b| self.reader_presets.book_preset_id(&b.id) == Some(id));
        self.preset_editor = Some(PresetEditorDraft {
            editing_id: Some(p.id),
            include_theme: p.theme.is_some(),
            include_fonts: p.fonts.is_some(),
            device: p.device,
            assign_to_book: book_bound,
        });
        cx.notify();
    }

    pub fn commit_preset_editor(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.preset_editor.clone() else {
            return;
        };
        let raw_name = self.preset_name_input.read(cx).value.trim().to_owned();
        if raw_name.is_empty() {
            self.push_toast("Enter a preset name first", cx);
            return;
        }

        let script = self.open_book_script_lang();
        let saved = if let Some(edit_id) = draft.editing_id {
            let Some(mut existing) = self.reader_presets.get(&edit_id).cloned() else {
                self.preset_editor = None;
                cx.notify();
                return;
            };
            existing.name = raw_name;
            existing.device = draft.device;
            if draft.include_theme {
                if existing.theme.is_none() {
                    existing.theme = Some(capture_theme(&self.reader_prefs, &self.reader_theme_id));
                }
            } else {
                existing.theme = None;
            }
            if !draft.include_fonts {
                existing.fonts = None;
            } else if existing.fonts.is_none()
                && let Some(s) = script
            {
                existing.fonts = Some(capture_script_fonts(&self.reader_prefs, s));
            }
            match self.reader_presets.upsert(existing) {
                Ok(p) => p,
                Err(e) => {
                    self.push_toast(e, cx);
                    return;
                }
            }
        } else {
            let id = self.reader_presets.make_id(&raw_name);
            let preset = ReaderPreset {
                id,
                name: raw_name,
                device: draft.device,
                fonts: if draft.include_fonts {
                    script.map(|s| capture_script_fonts(&self.reader_prefs, s))
                } else {
                    None
                },
                typography: capture_typography(
                    &self.reader_prefs,
                    self.reader_font_size,
                    self.reader_line_height,
                ),
                layout: capture_layout(&self.reader_prefs, self.reader_layout),
                theme: if draft.include_theme {
                    Some(capture_theme(&self.reader_prefs, &self.reader_theme_id))
                } else {
                    None
                },
                order: self.reader_presets.next_order(),
                updated_at: 0,
            };
            let saved = match self.reader_presets.upsert(preset) {
                Ok(p) => p,
                Err(e) => {
                    self.push_toast(e, cx);
                    return;
                }
            };
            if draft.assign_to_book
                && let Some(book_id) = self.store.open_book.as_ref().map(|b| b.id.clone())
            {
                let _ = self
                    .reader_presets
                    .set_book_preset(&book_id, Some(saved.id.clone()));
                if self.reader_global_backup.is_none() {
                    self.reader_global_backup = Some(self.snapshot_global_backup());
                }
                self.active_book_preset = Some((book_id, saved.id.clone()));
            } else {
                self.reader_prefs.active_preset_id = Some(saved.id.clone());
                self.save_reader_prefs();
            }
            saved
        };

        self.preset_editor = None;
        self.push_toast(format!("Saved preset “{}”", saved.name), cx);
        cx.notify();
    }

    /// Overwrite an existing preset's values with the current live reader settings.
    pub fn update_preset_from_current(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mut existing) = self.reader_presets.get(id).cloned() else {
            return;
        };
        let preserved_bold = existing.typography.bold_enhancement;
        existing.typography = capture_typography(
            &self.reader_prefs,
            self.reader_font_size,
            self.reader_line_height,
        );
        existing.typography.bold_enhancement = preserved_bold;
        existing.layout = capture_layout(&self.reader_prefs, self.reader_layout);
        if existing.theme.is_some() {
            existing.theme = Some(capture_theme(&self.reader_prefs, &self.reader_theme_id));
        }
        if let Some(script) = self.open_book_script_lang() {
            let cur_key = hanstat_reading_core::presets::script_key(script);
            match &existing.fonts {
                Some(prev) if prev.script == cur_key => {
                    existing.fonts = Some(capture_script_fonts(&self.reader_prefs, script));
                }
                _ => {}
            }
        }
        match self.reader_presets.upsert(existing) {
            Ok(saved) => {
                if self.active_book_preset.is_none() {
                    self.reader_prefs.active_preset_id = Some(saved.id.clone());
                    self.save_reader_prefs();
                }
                self.push_toast(format!("Updated preset “{}”", saved.name), cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
        cx.notify();
    }

    pub fn duplicate_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.reader_presets.duplicate(id) {
            Ok(Some(copy)) => self.push_toast(format!("Duplicated as “{}”", copy.name), cx),
            Ok(None) => {}
            Err(e) => self.push_toast(e, cx),
        }
        cx.notify();
    }

    pub fn delete_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        let name = self
            .reader_presets
            .get(id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        match self.reader_presets.delete(id) {
            Ok(true) => {
                if self.reader_prefs.active_preset_id.as_deref() == Some(id) {
                    self.reader_prefs.active_preset_id = None;
                    self.save_reader_prefs();
                }
                if self
                    .active_book_preset
                    .as_ref()
                    .is_some_and(|(_, pid)| pid == id)
                {
                    self.apply_layout_for_open_book();
                    self.sync_numeric_inputs(cx);
                    self.notify_dict_popup(cx);
                }
                if self
                    .preset_editor
                    .as_ref()
                    .and_then(|e| e.editing_id.as_deref())
                    == Some(id)
                {
                    self.preset_editor = None;
                }
                self.push_toast(format!("Deleted preset “{name}”"), cx);
            }
            Ok(false) => {}
            Err(e) => self.push_toast(e, cx),
        }
        cx.notify();
    }

    pub fn move_preset(&mut self, id: &str, delta: i32, cx: &mut Context<Self>) {
        if let Err(e) = self.reader_presets.move_preset(id, delta) {
            self.push_toast(e, cx);
        }
        cx.notify();
    }

    pub fn preset_device_matches_filter(&self, device: Option<PresetDevice>) -> bool {
        if !self.preset_filter_desktop {
            return true;
        }
        matches!(device, None | Some(PresetDevice::Desktop))
    }
}
