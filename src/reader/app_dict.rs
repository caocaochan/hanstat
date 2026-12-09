//! App-wide popup dictionary controller: owns the single shared [`Popup`],
//! [`dicts_ui::Manager`], [`PopupSettings`], and universal [`ScreenLookup`].
//!
//! Shared between the main app (Home, Library, Overview, Words, Characters,
//! Suggested words, DuChinese, floating windows) and the EPUB reader so that
//! dictionary lookups, settings, Anki cards, and known-word toggles work
//! everywhere without duplicating worker threads or state.

use super::dicts_ui;
use super::fonts;
use super::layout::Params;
use super::popup::{DictionarySession, LookupKey, Popup, PopupSettings};
use super::screen_lookup::ScreenLookup;
use eframe::egui::{self, Color32, Key, LayerId, Pos2, vec2};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Tracks a fresh lookup-key press started while the popup was already open:
/// if the key is released without opening a new lookup or pressing another key,
/// the popup closes.
#[derive(Clone, Copy, Debug)]
struct KeyCloseWatch {
    popup_rev: u64,
    other_input: bool,
}

pub(crate) struct AppDict {
    pub(crate) settings: PopupSettings,
    session: DictionarySession,
    pub(super) popup: Option<Popup>,
    pub(super) manager: Option<dicts_ui::Manager>,
    screen: ScreenLookup,
    dirty: bool,
    book_title: String,
    prev_key_held: bool,
    key_close: Option<KeyCloseWatch>,
    #[cfg(test)]
    pub(super) persist: bool,
}

impl AppDict {
    pub(crate) fn new() -> Self {
        AppDict {
            settings: PopupSettings::load(),
            session: DictionarySession::default(),
            popup: None,
            manager: None,
            screen: ScreenLookup::default(),
            dirty: false,
            book_title: String::new(),
            prev_key_held: false,
            key_close: None,
            #[cfg(test)]
            persist: true,
        }
    }

    #[cfg(test)]
    pub(super) fn with_test_root(ctx: &egui::Context, root: PathBuf) -> Self {
        let settings = PopupSettings::default();
        let popup = Popup::with_root(ctx, settings.freq_sort.clone(), root);
        AppDict {
            settings,
            session: DictionarySession::default(),
            popup: Some(popup),
            manager: None,
            screen: ScreenLookup::default(),
            dirty: false,
            book_title: String::new(),
            prev_key_held: false,
            key_close: None,
            persist: false,
        }
    }

    #[inline]
    fn should_persist(&self) -> bool {
        #[cfg(test)]
        {
            self.persist
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    /// Start the lookup worker and dictionary manager once (typically frame 1,
    /// or immediately when Settings / Reader opens).
    pub(crate) fn ensure_init(&mut self, ctx: &egui::Context) {
        if self.popup.is_some() {
            return;
        }
        fonts::prefetch();
        let mut popup = Popup::new(ctx, self.settings.freq_sort.clone(), &mut self.session);
        // Both run: `|`, not `||`.
        if self.settings.anki.split_korean() | self.settings.anki.add_sentence_audio() {
            self.dirty = true;
        }
        popup.sync_cards(&self.settings.anki);
        let mut manager = dicts_ui::Manager::new(ctx, &popup);
        manager.install_default();
        manager.auto_check(ctx, &self.settings);
        self.popup = Some(popup);
        self.manager = Some(manager);
    }

    /// Refresh the dictionary list and reload the lookup worker after LAN sync updates the manifest.
    pub(crate) fn reload_after_sync(&mut self) {
        if let Some(manager) = &mut self.manager {
            manager.refresh();
        }
        if let Some(popup) = &self.popup {
            popup.reload(self.settings.freq_sort.clone());
        }
    }

    /// Poll dictionary replies, Anki card thread, and manager background jobs.
    /// Call once at the start of every frame.
    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        let Some(popup) = &mut self.popup else {
            return;
        };
        popup.warm(ctx);
        popup.size = self.settings.popup_size.map(|[w, h]| vec2(w, h));
        popup.font_size = self.settings.font_size;
        popup.scan_delay = f64::from(self.settings.scan_delay_ms) / 1000.0;
        popup.auto_hide = self
            .settings
            .auto_hide
            .then(|| f64::from(self.settings.hide_delay_ms) / 1000.0);
        popup.theme.clone_from(&self.settings.popup_theme);
        popup.tone_colors = self.settings.tone_colors;
        popup.tone_colors_word = self.settings.tone_colors_word;
        popup.custom_tone_colors = self.settings.custom_tone_colors;
        popup.show_lookups = self.settings.show_lookups;
        popup.show_counts = self.settings.show_counts;
        popup.poll();
        popup.anchor = None;
        // Pressing the lookup key (e.g. Shift) again while the popup is open
        // closes it on release if no new lookup or other key press happened.
        let lookup_key = self.settings.lookup_key;
        if lookup_key == LookupKey::None {
            self.prev_key_held = false;
            self.key_close = None;
        } else {
            let key_held = ctx.input(|i| lookup_key.held(&i.modifiers));
            let text_focused = ctx.text_edit_focused();
            // egui sends modifier keys as key events too (Key::ShiftLeft…):
            // the lookup key's own press, and its auto-repeat, aren't other keys.
            let other_key = text_focused
                || ctx.input(|i| {
                    i.pointer.any_pressed()
                        || i.events.iter().any(|e| match e {
                            egui::Event::Key {
                                key, pressed: true, ..
                            } => !crate::shortcuts::is_modifier_key(*key),
                            egui::Event::Text(_) => true,
                            _ => false,
                        })
                });
            if key_held && !self.prev_key_held {
                if popup.is_open() && !other_key {
                    self.key_close = Some(KeyCloseWatch {
                        popup_rev: popup.lookup_rev,
                        other_input: false,
                    });
                } else {
                    self.key_close = None;
                }
            } else if key_held {
                if let Some(w) = &mut self.key_close {
                    w.other_input |= other_key;
                }
            } else if let Some(w) = self.key_close.take()
                && popup.is_open()
                && !w.other_input
                && popup.lookup_rev == w.popup_rev
            {
                popup.close();
                self.screen.clear();
            }
            self.prev_key_held = key_held;
        }
        if let Some(manager) = &mut self.manager {
            manager.poll(ctx, popup);
        }
    }

    /// Persist `PopupSettings` once pointer interaction ends.
    pub(crate) fn save_if_dirty(&mut self, ctx: &egui::Context) -> Option<String> {
        if self.dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.dirty = false;
            if self.should_persist() {
                return self.settings.save().err();
            }
        }
        None
    }

    pub(crate) fn set_known(
        &mut self,
        korean: bool,
        known: Option<Arc<hanstat::anki::Knowledge>>,
        marked: Arc<HashSet<String>>,
    ) {
        if let Some(popup) = &mut self.popup {
            popup.set_known(korean, known, marked);
        }
    }

    /// What the popup's header says of a word, each frame: the graded lists
    /// in use, and the word counts of the Library and of the open book.
    pub(crate) fn set_word_info(
        &mut self,
        korean: bool,
        level_lists: Vec<hanstat::known::LevelList>,
        library: Option<Arc<super::word_info::WordCounts>>,
        book: Option<Arc<super::word_info::WordCounts>>,
    ) {
        if let Some(popup) = &mut self.popup {
            if popup.level_lists != level_lists {
                popup.level_lists = level_lists;
            }
            popup.lib_counts = library;
            popup.book_counts = book;
            popup.counts_korean = korean;
        }
    }

    /// Dictionaries with terms are loaded.
    pub(crate) fn has_terms(&self) -> bool {
        self.popup.as_ref().is_some_and(Popup::has_terms)
    }

    /// Words looked up on the reader's pages since last asked.
    pub(crate) fn take_looked_up(&mut self) -> Vec<(String, bool)> {
        self.popup
            .as_mut()
            .map_or_else(Vec::new, Popup::take_looked_up)
    }

    pub(crate) fn take_known_toggles(&mut self) -> Vec<(String, bool, bool)> {
        self.popup
            .as_mut()
            .map_or_else(Vec::new, Popup::take_known_toggles)
    }

    /// The app's forced words (its user dictionary), each frame.
    pub(crate) fn set_forced(&mut self, korean: bool, forced: Arc<HashSet<String>>) {
        if let Some(popup) = &mut self.popup {
            popup.set_forced(korean, forced);
        }
    }

    pub(crate) fn take_forced_toggles(&mut self) -> Vec<(String, bool, bool)> {
        self.popup
            .as_mut()
            .map_or_else(Vec::new, Popup::take_forced_toggles)
    }

    pub(crate) fn set_book(&mut self, title: &str) {
        if let Some(popup) = &mut self.popup
            && self.book_title != title
        {
            self.book_title.clear();
            self.book_title.push_str(title);
            popup.cards.book = Arc::from(title);
        }
    }

    pub(crate) fn clear_voice(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.cards.voice = None;
            popup.cards.du_audio = None;
        }
    }

    pub(crate) fn clear_du_audio(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.cards.du_audio = None;
        }
    }

    pub(crate) fn import(&mut self, ctx: &egui::Context, zips: Vec<PathBuf>) {
        self.ensure_init(ctx);
        if let Some(manager) = &mut self.manager {
            manager.import(zips);
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.popup.as_ref().is_some_and(Popup::is_open)
    }

    pub(crate) fn contains(&self, p: Pos2) -> bool {
        self.popup.as_ref().is_some_and(|pop| pop.contains(p))
    }

    pub(crate) fn close(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.close();
        }
        self.screen.clear();
    }

    pub(crate) fn close_top(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.close_top();
            if !popup.is_open() {
                self.screen.clear();
            }
        }
    }

    pub(crate) fn cards_setup_open(&self) -> bool {
        self.popup.as_ref().is_some_and(|p| p.cards.setup_open)
    }

    pub(crate) fn close_cards_setup(&mut self) {
        if let Some(popup) = &mut self.popup {
            popup.cards.setup_open = false;
        }
    }

    pub(crate) fn updates_count(&self) -> usize {
        self.manager.as_ref().map_or(0, dicts_ui::Manager::updates)
    }

    pub(crate) fn working(&self) -> bool {
        self.manager
            .as_ref()
            .is_some_and(dicts_ui::Manager::working)
    }

    pub(crate) fn lookup_hint(&self) -> String {
        match self.settings.lookup_key {
            LookupKey::None => "Rest the pointer on a word to look it up".to_owned(),
            key => format!(
                "Look up a word: hold {} with the pointer on it",
                key.label()
            ),
        }
    }

    /// A Korean book is open: download KRDICT KO-EN and the pronunciations
    /// unless a Korean dictionary is installed (once ever,
    /// [`dicts_ui::Manager::install_korean_default`]). `false` until the
    /// dictionaries are known: ask again next frame.
    pub(super) fn korean_book_open(&mut self) -> bool {
        let (Some(popup), Some(manager)) = (&self.popup, &mut self.manager) else {
            return false;
        };
        if !popup.dicts_known() {
            return false;
        }
        manager.install_korean_default(popup.dicts.iter().any(|d| d.korean));
        true
    }

    pub(super) fn popup_mut(&mut self) -> Option<&mut Popup> {
        self.popup.as_mut()
    }

    pub(crate) fn open_card_setup(&mut self, ctx: &egui::Context) {
        self.ensure_init(ctx);
        if let Some(popup) = &mut self.popup {
            popup.cards.open_setup();
        }
    }

    /// Render the Popup dictionary section inside the Settings window (⚙).
    pub(crate) fn settings_section_ui(&mut self, ui: &mut egui::Ui, in_reader: bool) {
        self.ensure_init(ui.ctx());
        if let (Some(manager), Some(popup)) = (&mut self.manager, &mut self.popup)
            && manager.section_ui(ui, popup, &mut self.settings, in_reader)
        {
            self.dirty = true;
        }
    }

    /// Render the "Anki cards" setup floating window when open.
    pub(crate) fn cards_window(&mut self, ctx: &egui::Context) {
        if let Some(popup) = &mut self.popup
            && popup.cards.window(ctx, &mut self.settings.anki)
        {
            popup.sync_cards(&self.settings.anki);
            self.dirty = true;
        }
    }

    /// Handle popup keyboard/mouse dismissal and scrolling outside the reader,
    /// before the main app's shortcuts run.
    pub(crate) fn handle_input_outside_reader(
        &mut self,
        ctx: &egui::Context,
        typing: bool,
        child_popup: bool,
    ) {
        let Some(popup) = &mut self.popup else {
            return;
        };
        if !popup.is_open() {
            return;
        }
        // A click outside the popup closes it.
        if ctx.input(|i| i.pointer.primary_clicked())
            && let Some(p) = ctx.input(|i| i.pointer.interact_pos())
            && !popup.contains(p)
        {
            popup.close();
            self.screen.clear();
            return;
        }
        // Scrolling outside the popup closes it so the highlight doesn't detach.
        let wheel_outside = ctx.input(|i| {
            let over = i.pointer.hover_pos().is_some_and(|p| popup.contains(p));
            !over
                && i.raw.events.iter().any(|e| {
                    matches!(e, egui::Event::MouseWheel { delta, .. } if delta.x != 0.0 || delta.y != 0.0)
                })
        });
        if wheel_outside {
            popup.close();
            self.screen.clear();
            return;
        }
        if typing || child_popup {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            popup.close_top();
            if !popup.is_open() {
                self.screen.clear();
            }
            return;
        }
        let (up, down, mark, force) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::A),
                i.consume_key(egui::Modifiers::NONE, Key::N),
            )
        });
        popup.scroll_lines += down as i32 - up as i32;
        if mark {
            popup.toggle_first_known();
        }
        if force {
            popup.toggle_first_forced();
        }
    }

    /// Run universal screen lookup over painted app UI layers and draw the popup
    /// (when outside the reader).
    pub(crate) fn finish_app_frame(&mut self, ctx: &egui::Context, allow_screen_new: bool) {
        self.finish_frame(ctx, None, allow_screen_new, None, None);
    }

    /// Run universal screen lookup over painted UI layers and draw the popup.
    /// Call at the end of a frame after all UI content has painted.
    pub(super) fn finish_frame(
        &mut self,
        ctx: &egui::Context,
        reader_keys: Option<&crate::shortcuts::ReaderShortcuts>,
        allow_screen_new: bool,
        skip_layer: Option<LayerId>,
        params_override: Option<&Params>,
    ) {
        let Some(popup) = &mut self.popup else {
            return;
        };
        let lookup_key = self.settings.lookup_key;
        let key_held = ctx.input(|i| lookup_key.held(&i.modifiers));
        let now = ctx.input(|i| i.time);
        // Never trigger a new screen lookup while dragging or actively typing
        // in a text box (e.g. pressing Shift to type a capital letter).
        let text_focused = ctx.text_edit_focused();
        let busy_input = ctx.input(|i| {
            i.pointer.any_down()
                || (text_focused
                    && i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }
                        )
                    }))
        });
        self.screen.update_and_paint(
            ctx,
            popup,
            lookup_key,
            key_held,
            now,
            allow_screen_new && !busy_input,
            skip_layer,
            reader_keys.is_some(),
        );
        if popup.is_open() {
            if popup.anchor.is_some() {
                let is_screen = popup.screen_origin().is_some();
                let owned_params;
                let params = match params_override {
                    Some(p) if !is_screen => p,
                    Some(p) => {
                        let mut horizontal = p.clone();
                        horizontal.vertical = false;
                        owned_params = horizontal;
                        &owned_params
                    }
                    None => {
                        owned_params = app_params(ctx);
                        &owned_params
                    }
                };
                popup.ui(
                    ctx,
                    params,
                    self.settings.show_freq,
                    key_held,
                    lookup_key,
                    now,
                    reader_keys,
                );
                if popup.size_changed {
                    self.settings.popup_size = popup.size.map(|v| [v.x, v.y]);
                    self.dirty = true;
                }
            } else {
                popup.close();
                self.screen.clear();
            }
        }
    }
}

/// Default [`Params`] for drawing the dictionary popup outside the reader.
fn app_params(ctx: &egui::Context) -> Params {
    let family = fonts::fixed(ctx);
    let scale = crate::palette::text_scale(ctx);
    Params {
        base: 20.0 * scale,
        content_w: 400.0,
        page_h: 1.0e6,
        line_spacing: 1.2,
        paragraph_spacing: None,
        squeeze_punct: true,
        latin_gap: true,
        fonts: fonts::Installed {
            kai: family.clone(),
            serif: family.clone(),
            sans: family.clone(),
            serif_vert: fonts::VertForms::default(),
            sans_vert: fonts::VertForms::default(),
            kai_vert: fonts::VertForms::default(),
            variants: Default::default(),
            body_weight: None,
            key: Default::default(),
        },
        serif_default: false,
        text: Color32::WHITE,
        link: Color32::WHITE,
        rule: Color32::WHITE,
        page: Color32::BLACK,
        dark: false,
        vertical: false,
        popup: None,
        ko_breaks: super::layout::KoBreaks::Auto,
        ko_indent: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::popup;
    use super::*;
    use eframe::egui::{Pos2, Rect, pos2};
    use hanstat::dict::{import, manage};
    use std::io::Write;
    use std::sync::atomic::AtomicBool;

    fn import_mini_dict(temp: &std::path::Path, root: &std::path::Path) {
        let zip_path = temp.join("mini.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("index.json", opts).unwrap();
        z.write_all(br#"{"title":"Mini","revision":"1","format":3}"#)
            .unwrap();
        z.start_file("term_bank_1.json", opts).unwrap();
        z.write_all(
            r#"[["山川","shānchuān","n","",9,["mountains and rivers"],1,""],["日月","rìyuè","n","",5,["sun and moon"],2,""]]"#
                .as_bytes(),
        )
        .unwrap();
        z.finish().unwrap();
        let id = "0000000000000001";
        import::import(
            &zip_path,
            &manage::tmp_dir(root, id),
            &import::Progress::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        manage::swap(root, id).unwrap();
        manage::add_to_manifest(root, id).unwrap();
    }

    #[test]
    fn popup_settings_migrates_from_legacy_reader_json() {
        let dir = tempfile::tempdir().unwrap();
        let new_path = dir.path().join("popup_dictionary.json");
        let legacy_path = dir.path().join("reader.json");

        // Fresh install: defaults (SAME_AS_PAGES).
        let fresh = PopupSettings::load_from(&new_path, &legacy_path);
        assert_eq!(fresh.popup_theme, popup::SAME_AS_PAGES);
        assert_eq!(fresh.lookup_key, LookupKey::Shift);

        // Legacy reader.json with custom lookup key and no popup_theme:
        // migrates lookup_key and keeps pre-theme default ("catppuccin-mocha").
        std::fs::write(
            &legacy_path,
            r#"{"lookup_key":"Ctrl","show_freq":false,"popup_size":[420.0,300.0]}"#,
        )
        .unwrap();
        let migrated = PopupSettings::load_from(&new_path, &legacy_path);
        assert_eq!(migrated.lookup_key, LookupKey::Ctrl);
        assert!(!migrated.show_freq);
        assert_eq!(migrated.popup_size, Some([420.0, 300.0]));
        assert_eq!(migrated.popup_theme, "catppuccin-mocha");

        // Once popup_dictionary.json exists, it takes precedence over reader.json.
        std::fs::write(
            &new_path,
            r#"{"lookup_key":"Alt","popup_theme":"nord","show_freq":true}"#,
        )
        .unwrap();
        let current = PopupSettings::load_from(&new_path, &legacy_path);
        assert_eq!(current.lookup_key, LookupKey::Alt);
        assert_eq!(current.popup_theme, "nord");
        assert!(current.show_freq);
    }

    #[test]
    fn popup_theme_matches_app_dark_and_light_outside_reader() {
        let ctx = egui::Context::default();
        crate::palette::set_dark(true);
        assert_eq!(
            popup::popup_theme_for(&ctx, popup::SAME_AS_PAGES, false).id,
            "catppuccin-mocha"
        );
        crate::palette::set_dark(false);
        assert_eq!(
            popup::popup_theme_for(&ctx, popup::SAME_AS_PAGES, false).id,
            "catppuccin-latte"
        );
        // Explicit theme overrides both app and reader defaults.
        assert_eq!(popup::popup_theme_for(&ctx, "nord", false).id, "nord");
        assert_eq!(popup::popup_theme_for(&ctx, "nord", true).id, "nord");
    }

    #[test]
    fn popup_dictionary_works_outside_reader_on_any_egui_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dictionaries");
        import_mini_dict(dir.path(), &root);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut dict = AppDict::with_test_root(&ctx, root);
        let size = vec2(800.0, 600.0);
        let mut time = 1.0;
        let mut label_rect = Rect::NOTHING;

        let run_step = |dict: &mut AppDict,
                        time: &mut f64,
                        events: Vec<egui::Event>,
                        modifiers: egui::Modifiers,
                        label_rect: &mut Rect| {
            let mut all = vec![egui::Event::ModifiersChanged(modifiers)];
            all.extend(events);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events: all,
                time: Some(*time),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            *time += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                dict.poll(ui.ctx());
                dict.handle_input_outside_reader(ui.ctx(), false, false);
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.label(egui::RichText::new("山川秀丽").size(20.0));
                    *label_rect = resp.rect;
                });
                dict.finish_app_frame(ui.ctx(), true);
            });
            out.textures_delta.clear();
        };

        // Wait for the dictionary worker thread to load our mini dictionary.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dict.popup.as_ref().unwrap().has_terms() {
            run_step(
                &mut dict,
                &mut time,
                vec![],
                egui::Modifiers::NONE,
                &mut label_rect,
            );
            assert!(std::time::Instant::now() < deadline, "dict never loaded");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Let egui settle layer rects.
        run_step(
            &mut dict,
            &mut time,
            vec![],
            egui::Modifiers::NONE,
            &mut label_rect,
        );

        // Hover over '山' while holding Shift -> popup opens with "山川".
        let probe = pos2(label_rect.left() + 8.0, label_rect.center().y);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dict.is_open() {
            run_step(
                &mut dict,
                &mut time,
                vec![egui::Event::PointerMoved(probe)],
                egui::Modifiers::SHIFT,
                &mut label_rect,
            );
            if dict.is_open() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "popup should open on any app text (label_rect={label_rect:?}, probe={probe:?}, scan_len={}, errors={:?})",
                dict.popup.as_ref().unwrap().scan_len,
                dict.popup.as_ref().unwrap().errors,
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let lvl = &dict.popup.as_ref().unwrap().levels[0];
        assert_eq!(lvl.result.groups[0].headword, "山川");
        assert!(
            lvl.rect.is_some(),
            "popup should be drawn in the same frame"
        );

        // Pressing A marks the first entry known.
        run_step(
            &mut dict,
            &mut time,
            vec![egui::Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
            &mut label_rect,
        );
        assert_eq!(
            dict.take_known_toggles(),
            vec![("山川".to_owned(), true, false)]
        );

        // N forces it as a name; again stops forcing it.
        for _ in 0..2 {
            run_step(
                &mut dict,
                &mut time,
                vec![egui::Event::Key {
                    key: Key::N,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                egui::Modifiers::NONE,
                &mut label_rect,
            );
        }
        assert_eq!(
            dict.take_forced_toggles(),
            vec![
                ("山川".to_owned(), true, false),
                ("山川".to_owned(), false, false)
            ]
        );

        // Pressing Esc closes the popup.
        run_step(
            &mut dict,
            &mut time,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
            &mut label_rect,
        );
        assert!(!dict.is_open(), "Esc closes popup outside reader");

        // Re-open, then scroll outside closes it.
        run_step(
            &mut dict,
            &mut time,
            vec![egui::Event::PointerMoved(probe)],
            egui::Modifiers::SHIFT,
            &mut label_rect,
        );
        assert!(dict.is_open());
        run_step(
            &mut dict,
            &mut time,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, -2.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
            &mut label_rect,
        );
        assert!(!dict.is_open(), "scrolling outside popup closes it");

        dict.popup
            .as_ref()
            .unwrap()
            .unloader()
            .unload(vec!["0000000000000001".into()])
            .unwrap();
    }

    #[test]
    fn popup_lookup_prefers_topmost_window_over_background_panel() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dictionaries");
        import_mini_dict(dir.path(), &root);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut dict = AppDict::with_test_root(&ctx, root);
        let size = vec2(800.0, 600.0);
        let mut time = 1.0;
        let mut win_label_rect = Rect::NOTHING;

        let run_step = |dict: &mut AppDict,
                        time: &mut f64,
                        events: Vec<egui::Event>,
                        modifiers: egui::Modifiers,
                        win_label_rect: &mut Rect| {
            let mut all = vec![egui::Event::ModifiersChanged(modifiers)];
            all.extend(events);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events: all,
                time: Some(*time),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            *time += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                dict.poll(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.label(egui::RichText::new("山川山川山川山川").size(22.0));
                });
                egui::Window::new("Overlay")
                    .fixed_pos(pos2(0.0, 0.0))
                    .show(ui.ctx(), |ui| {
                        let resp = ui.label(egui::RichText::new("日月同辉").size(22.0));
                        *win_label_rect = resp.rect;
                    });
                dict.finish_app_frame(ui.ctx(), true);
            });
            out.textures_delta.clear();
        };

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dict.popup.as_ref().unwrap().has_terms() {
            run_step(
                &mut dict,
                &mut time,
                vec![],
                egui::Modifiers::NONE,
                &mut win_label_rect,
            );
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        run_step(
            &mut dict,
            &mut time,
            vec![],
            egui::Modifiers::NONE,
            &mut win_label_rect,
        );

        let probe = pos2(win_label_rect.left() + 8.0, win_label_rect.center().y);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dict.is_open() {
            run_step(
                &mut dict,
                &mut time,
                vec![egui::Event::PointerMoved(probe)],
                egui::Modifiers::SHIFT,
                &mut win_label_rect,
            );
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            dict.popup.as_ref().unwrap().levels[0].result.groups[0].headword,
            "日月",
            "topmost window text must win over background panel text"
        );
        dict.popup
            .as_ref()
            .unwrap()
            .unloader()
            .unload(vec!["0000000000000001".into()])
            .unwrap();
    }

    #[test]
    fn settings_section_ui_renders_in_dark_and_light_modes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dictionaries");
        import_mini_dict(dir.path(), &root);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut dict = AppDict::with_test_root(&ctx, root);
        let popup = dict.popup.as_ref().unwrap();
        dict.manager = Some(dicts_ui::Manager::new(&ctx, popup));

        for dark in [true, false] {
            crate::palette::set_dark(dark);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                dict.poll(ui.ctx());
                crate::palette::popup_window(ui.ctx(), "Settings").show(ui.ctx(), |ui| {
                    dict.settings_section_ui(ui, false);
                });
            });
            out.textures_delta.clear();
        }
        dict.popup
            .as_ref()
            .unwrap()
            .unloader()
            .unload(vec!["0000000000000001".into()])
            .unwrap();
    }

    #[test]
    fn pressing_shift_again_closes_popup_and_font_size_roundtrips() {
        let legacy: PopupSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.font_size, None);
        let with_font = PopupSettings {
            font_size: Some(22.0),
            ..PopupSettings::default()
        };
        let json = serde_json::to_string(&with_font).unwrap();
        let back: PopupSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.font_size, Some(22.0));

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dictionaries");
        import_mini_dict(dir.path(), &root);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut dict = AppDict::with_test_root(&ctx, root);
        dict.settings.font_size = Some(24.0);
        let size = vec2(800.0, 600.0);
        let mut time = 1.0;
        let mut label1_rect = Rect::NOTHING;
        let mut label2_rect = Rect::NOTHING;

        let run_step = |dict: &mut AppDict,
                        time: &mut f64,
                        events: Vec<egui::Event>,
                        modifiers: egui::Modifiers,
                        l1: &mut Rect,
                        l2: &mut Rect| {
            let mut all = vec![egui::Event::ModifiersChanged(modifiers)];
            all.extend(events);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events: all,
                time: Some(*time),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            *time += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                dict.poll(ui.ctx());
                dict.handle_input_outside_reader(ui.ctx(), false, false);
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        *l1 = ui.label(egui::RichText::new("山川秀丽").size(20.0)).rect;
                        ui.add_space(500.0);
                        *l2 = ui.label(egui::RichText::new("日月同辉").size(20.0)).rect;
                    });
                });
                dict.finish_app_frame(ui.ctx(), true);
            });
            out.textures_delta.clear();
        };

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dict.popup.as_ref().unwrap().has_terms() {
            run_step(
                &mut dict,
                &mut time,
                vec![],
                egui::Modifiers::NONE,
                &mut label1_rect,
                &mut label2_rect,
            );
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(dict.popup.as_ref().unwrap().font_size, Some(24.0));
        run_step(
            &mut dict,
            &mut time,
            vec![],
            egui::Modifiers::NONE,
            &mut label1_rect,
            &mut label2_rect,
        );

        let p1 = pos2(label1_rect.left() + 8.0, label1_rect.center().y);
        let p2 = pos2(label2_rect.left() + 8.0, label2_rect.center().y);

        // Press Shift over "山川" -> opens popup; releasing Shift keeps it open.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dict.is_open() {
            run_step(
                &mut dict,
                &mut time,
                vec![egui::Event::PointerMoved(p1)],
                egui::Modifiers::SHIFT,
                &mut label1_rect,
                &mut label2_rect,
            );
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        run_step(
            &mut dict,
            &mut time,
            vec![],
            egui::Modifiers::NONE,
            &mut label1_rect,
            &mut label2_rect,
        );
        assert!(
            dict.is_open(),
            "releasing Shift after opening keeps popup open"
        );

        // Pressing Shift again on the same spot closes the popup on release.
        // As from winit: Shift is also a key event (ShiftLeft), repeated while held.
        let shift_key = |pressed: bool, repeat: bool| egui::Event::Key {
            key: Key::ShiftLeft,
            physical_key: Some(Key::ShiftLeft),
            pressed,
            repeat,
            modifiers: if pressed {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            },
        };
        for (n, ev) in [shift_key(true, false), shift_key(true, true)]
            .into_iter()
            .enumerate()
        {
            run_step(
                &mut dict,
                &mut time,
                vec![ev],
                egui::Modifiers::SHIFT,
                &mut label1_rect,
                &mut label2_rect,
            );
            assert!(
                dict.is_open(),
                "held Shift (frame {n}) keeps the popup open"
            );
        }
        run_step(
            &mut dict,
            &mut time,
            vec![shift_key(false, false)],
            egui::Modifiers::NONE,
            &mut label1_rect,
            &mut label2_rect,
        );
        assert!(!dict.is_open(), "pressing Shift again closes the popup");

        // Re-open on "山川", release Shift, then press Shift over "日月" -> switches word & stays open!
        run_step(
            &mut dict,
            &mut time,
            vec![egui::Event::PointerMoved(p1)],
            egui::Modifiers::SHIFT,
            &mut label1_rect,
            &mut label2_rect,
        );
        run_step(
            &mut dict,
            &mut time,
            vec![],
            egui::Modifiers::NONE,
            &mut label1_rect,
            &mut label2_rect,
        );
        assert!(dict.is_open());
        run_step(
            &mut dict,
            &mut time,
            vec![egui::Event::PointerMoved(p2)],
            egui::Modifiers::SHIFT,
            &mut label1_rect,
            &mut label2_rect,
        );
        run_step(
            &mut dict,
            &mut time,
            vec![],
            egui::Modifiers::NONE,
            &mut label1_rect,
            &mut label2_rect,
        );
        assert!(
            dict.is_open(),
            "pressing Shift on a new word keeps popup open"
        );
        assert_eq!(
            dict.popup.as_ref().unwrap().levels[0].result.groups[0].headword,
            "日月"
        );

        dict.popup
            .as_ref()
            .unwrap()
            .unloader()
            .unload(vec!["0000000000000001".into()])
            .unwrap();
    }
}
