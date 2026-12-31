//! Settings: themes, Anki, word lists.

use super::*;

impl YeduApp {
    pub fn shortcut_combo(&self, id: &str) -> String {
        if let Some(custom) = self.store.settings.shortcuts.get(id) {
            return custom.clone();
        }
        SHORTCUT_SPECS
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.default_combo.to_owned())
            .unwrap_or_default()
    }

    pub fn reload_anki_info(&mut self, cx: &mut Context<Self>) {
        self.load_anki_info_async(cx);
        self.trigger_library_recompute(cx);
    }

    pub fn set_theme_mode(&mut self, mode: SavedTheme, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.store.settings.theme = mode;
        let _ = self.store.settings.save();
        touch_sync_settings(&["app_appearance"]);
        self.apply_appearance();
        cx.notify();
    }

    pub(super) fn apply_appearance(&mut self) {
        let mode = self.store.settings.theme;
        self.dark_mode = mode.is_dark(self.system_dark);
        // Keep the original Latte/Mocha pairing for existing users. The
        // additional app palettes do not overwrite a separate reader choice.
        if matches!(
            mode,
            SavedTheme::System | SavedTheme::Light | SavedTheme::Dark
        ) && matches!(
            self.reader_theme_id.as_str(),
            "catppuccin-mocha" | "catppuccin-latte"
        ) {
            let id = mode.palette_id(self.system_dark);
            if self.reader_theme_id != id {
                self.reader_theme_id = id.to_owned();
                self.save_reader_prefs();
            }
        }
    }

    /// Resolve and apply a user-supplied Anki `collection.anki2` path (or Anki profile/base folder).
    pub fn set_anki_collection_path(&mut self, raw: &str, cx: &mut Context<Self>) {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            self.clear_anki_collection_path(cx);
            return;
        }
        let candidate = std::path::PathBuf::from(trimmed);
        let resolved = if candidate.is_file() {
            Some(candidate)
        } else if candidate.is_dir() {
            let direct = candidate.join("collection.anki2");
            if direct.is_file() {
                Some(direct)
            } else {
                // If the user pointed at a custom Anki base folder (e.g. portable Anki2/),
                // look for a profile subfolder containing `collection.anki2`.
                std::fs::read_dir(&candidate).ok().and_then(|rd| {
                    let mut found: Vec<std::path::PathBuf> = rd
                        .flatten()
                        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                        .map(|e| e.path().join("collection.anki2"))
                        .filter(|p| p.is_file())
                        .collect();
                    found.sort();
                    found.into_iter().next()
                })
            }
        } else {
            None
        };

        let Some(path) = resolved else {
            let msg = format!("No collection.anki2 found at “{trimmed}”");
            self.anki_error = Some(msg.clone());
            self.push_toast(msg, cx);
            return;
        };

        let (mut anki_s, _) = hanstat::anki::Settings::load();
        anki_s.collection = Some(path.clone());
        anki_s.enabled = true;
        let _ = anki_s.save();
        touch_sync_settings(&["anki_config"]);
        crate::views::vocab_modal::invalidate_anki_view_cache();
        self.anki_error = None;
        let disp = path.display().to_string();
        self.anki_path_input.update(cx, |inp, cx| {
            inp.set_value(disp);
            cx.notify();
        });
        self.reload_anki_info(cx);
        self.push_toast("Anki collection path updated", cx);
    }

    pub fn clear_anki_collection_path(&mut self, cx: &mut Context<Self>) {
        let (mut anki_s, _) = hanstat::anki::Settings::load();
        anki_s.collection = None;
        anki_s.enabled = false;
        let _ = anki_s.save();
        touch_sync_settings(&["anki_config"]);
        crate::views::vocab_modal::invalidate_anki_view_cache();
        self.anki_info = None;
        self.anki_error = None;
        self.anki_path_input.update(cx, |inp, cx| {
            inp.set_value("");
            cx.notify();
        });
        self.trigger_library_recompute(cx);
        self.push_toast(
            "Disconnected Anki (using built-in lists & manual tracking)",
            cx,
        );
    }

    pub fn browse_anki_collection(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("Anki Collection (collection.anki2)", &["anki2"])
                .pick_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.set_anki_collection_path(&path.to_string_lossy(), cx);
            });
        })
        .detach();
    }

    pub fn export_user_dict_dialog(&mut self, cx: &mut Context<Self>) {
        let lang = self.vocab_lang;
        let words: Vec<String> = if lang.is_zh() {
            hanstat::load_user_dict().0
        } else {
            self.store.known.lang_words_or_empty(lang).names.clone()
        };
        let default_name = if lang.is_zh() {
            "names-and-terms.txt".to_owned()
        } else {
            format!("{}-names.txt", lang.name().to_lowercase())
        };
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(default_name)
                .add_filter("Text file", &["txt"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let count = words.len();
            let body = words.join("\n");
            let res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&path, body) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Exported {count} names"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn add_vocab_manual_words_batch(
        &mut self,
        terms: &[String],
        lang: Lang,
        unknown: bool,
        cx: &mut Context<Self>,
    ) -> usize {
        let mut added: Vec<String> = Vec::new();
        for raw in terms {
            let text = raw.trim();
            if text.is_empty() {
                continue;
            }
            if !lang.is_zh() {
                let lw = self.store.known.lang_words_or_empty(lang);
                let already = if unknown {
                    lw.unknown.iter().any(|w| w == text)
                } else {
                    lw.marked.iter().any(|w| w == text)
                };
                if already {
                    continue;
                }
                self.store.known.mark_lang(lang, text, !unknown);
                added.push(text.to_owned());
            } else {
                let already = if unknown {
                    self.store.known.unknown.iter().any(|w| w == text)
                } else {
                    self.store.known.marked.iter().any(|w| w == text)
                };
                if already {
                    continue;
                }
                if unknown {
                    self.store.known.unknown.retain(|w| w != text);
                    self.store.known.unknown.push(text.to_owned());
                    self.store.known.marked.retain(|w| w != text);
                } else {
                    self.store.known.marked.retain(|w| w != text);
                    self.store.known.marked.push(text.to_owned());
                    self.store.known.unknown.retain(|w| w != text);
                }
                added.push(text.to_owned());
            }
        }
        if added.is_empty() {
            return 0;
        }
        let _ = self.store.known.save();
        self.trigger_library_recompute(cx);
        let status = if unknown { "unknown" } else { "known" };
        if added.len() == 1 {
            self.push_toast(format!("Marked “{}” {status}", added[0]), cx);
        } else {
            self.push_toast(format!("Marked {} words {status}", added.len()), cx);
        }
        added.len()
    }

    pub fn add_vocab_names_batch(
        &mut self,
        terms: &[String],
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> usize {
        let mut added: Vec<String> = Vec::new();
        if !lang.is_zh() {
            let names = &mut self
                .store
                .known
                .lang_words_mut(lang)
                .expect("not Chinese")
                .names;
            for raw in terms {
                let text = raw.trim();
                if text.is_empty() || names.iter().any(|w| w == text) {
                    continue;
                }
                names.push(text.to_owned());
                added.push(text.to_owned());
            }
            if !added.is_empty() {
                let _ = self.store.known.save();
            }
        } else {
            let (mut cur, _) = hanstat::load_user_dict();
            for raw in terms {
                let text = raw.trim();
                if text.is_empty() || cur.iter().any(|w| w == text) {
                    continue;
                }
                cur.push(text.to_owned());
                self.user_names.insert(text.to_owned());
                added.push(text.to_owned());
            }
            if !added.is_empty() {
                let _ = hanstat::save_user_dict(&cur);
                crate::views::vocab_modal::invalidate_user_dict_cache();
            }
        }
        if added.is_empty() {
            return 0;
        }
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        self.trigger_library_recompute(cx);
        if added.len() == 1 {
            self.push_toast(format!("Added “{}” to Names & terms", added[0]), cx);
        } else {
            self.push_toast(format!("Added {} names to Names & terms", added.len()), cx);
        }
        added.len()
    }

    pub(super) fn export_word_list_dialog(
        &mut self,
        words: Vec<String>,
        stem: String,
        as_csv: bool,
        kind_label: String,
        cx: &mut Context<Self>,
    ) {
        if words.is_empty() {
            return;
        }
        let ext = if as_csv { "csv" } else { "txt" };
        let default_name = format!("{stem}.{ext}");
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().set_file_name(&default_name);
            let dialog = if as_csv {
                dialog
                    .add_filter("CSV", &["csv"])
                    .add_filter("Text file", &["txt"])
            } else {
                dialog
                    .add_filter("Text file", &["txt"])
                    .add_filter("CSV", &["csv"])
            };
            let Some(handle) = dialog.save_file().await else {
                return;
            };
            let path = handle.path().to_path_buf();
            let write_csv = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref()
            {
                Some("csv") => true,
                Some("txt") => false,
                _ => as_csv,
            };
            let count = words.len();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let body = if write_csv {
                        hanstat::known::format_word_list_csv(&words)
                    } else {
                        hanstat::known::format_word_list_txt(&words)
                    };
                    std::fs::write(&path, body)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(
                    format!(
                        "Exported {} {kind_label} {}",
                        crate::store::fmt_int(count as u64),
                        if count == 1 { "word" } else { "words" }
                    ),
                    cx,
                ),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_manually_marked_dialog(
        &mut self,
        lang: Lang,
        unknown: bool,
        as_csv: bool,
        cx: &mut Context<Self>,
    ) {
        let known = &self.store.known;
        let words: Vec<String> = match (known.lang_words(lang), unknown) {
            (Some(lw), false) => lw.marked.clone(),
            (Some(lw), true) => lw.unknown.clone(),
            (None, false) if lang.is_zh() => known.marked.clone(),
            (None, true) if lang.is_zh() => known.unknown.clone(),
            (None, _) => Vec::new(),
        };
        let kind = if unknown { "unknown" } else { "known" };
        let stem = if lang.is_zh() {
            format!("manually-marked-{kind}")
        } else {
            format!("{}-manually-marked-{kind}", lang.name().to_lowercase())
        };
        self.export_word_list_dialog(words, stem, as_csv, format!("manually marked {kind}"), cx);
    }

    pub fn export_learned_reading_dialog(
        &mut self,
        lang: Lang,
        as_csv: bool,
        cx: &mut Context<Self>,
    ) {
        let words = self
            .store
            .known
            .learned_reading_words(lang, self.fold_trad_simp, true);
        let stem = if lang.is_zh() {
            "learned-from-reading".to_owned()
        } else {
            format!("{}-learned-from-reading", lang.name().to_lowercase())
        };
        self.export_word_list_dialog(words, stem, as_csv, "learned-from-reading".to_owned(), cx);
    }

    pub fn export_all_known_words_dialog(
        &mut self,
        lang: Lang,
        as_csv: bool,
        cx: &mut Context<Self>,
    ) {
        let known_snapshot = self.store.known.clone();
        let fold = lang.is_zh() && self.fold_trad_simp;
        let cached_knowledge = self.reader_knowledge[lang].clone();
        let stem = if lang.is_zh() {
            "known-words".to_owned()
        } else {
            format!("{}-known-words", lang.name().to_lowercase())
        };
        let ext = if as_csv { "csv" } else { "txt" };
        let default_name = format!("{stem}.{ext}");

        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().set_file_name(&default_name);
            let dialog = if as_csv {
                dialog
                    .add_filter("CSV", &["csv"])
                    .add_filter("Text file", &["txt"])
            } else {
                dialog
                    .add_filter("Text file", &["txt"])
                    .add_filter("CSV", &["csv"])
            };
            let Some(handle) = dialog.save_file().await else {
                return;
            };
            let path = handle.path().to_path_buf();
            let write_csv = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref()
            {
                Some("csv") => true,
                Some("txt") => false,
                _ => as_csv,
            };
            let res: Result<usize, String> = cx
                .background_executor()
                .spawn(async move {
                    let mut anki_words: Vec<String> = Vec::new();
                    let (anki_settings, _) = hanstat::anki::Settings::load();
                    if anki_settings.enabled {
                        if let Some(col_path) = &anki_settings.collection
                            && col_path.is_file()
                        {
                            if !(lang.is_zh() && fold)
                                && let Some(k) = cached_knowledge.as_ref()
                            {
                                anki_words = k
                                    .words
                                    .iter()
                                    .filter(|(_, st)| **st >= hanstat::anki::Status::Young)
                                    .map(|(w, _)| w.clone())
                                    .collect();
                            } else if let Ok(col) = hanstat::anki::Collection::open(col_path) {
                                let seg_words =
                                    crate::stats_engine::user_words_for(lang, &known_snapshot);
                                let seg_kind = if lang.is_ko() {
                                    hanstat::segment::SegmenterKind::Kiwi
                                } else if lang.is_ja() {
                                    hanstat::segment::SegmenterKind::Sudachi
                                } else if lang.is_latin() {
                                    hanstat::segment::SegmenterKind::European
                                } else if hanstat::segment::model_for(
                                    hanstat::segment::SegmenterKind::Ltp,
                                )
                                .is_some_and(|m| m.is_cached())
                                {
                                    hanstat::segment::SegmenterKind::Ltp
                                } else {
                                    hanstat::segment::SegmenterKind::Jieba
                                };
                                let seg =
                                    hanstat::anki::SegConfig::for_lang(seg_kind, lang, &seg_words);
                                // Keep original Traditional/Simplified spelling from Anki notes
                                // when exporting, then deduplicate against known.json via `fold`.
                                let mut export_anki = anki_settings.clone();
                                export_anki.match_across_scripts = false;
                                col.sort_sources(&mut export_anki);
                                if let Ok(ak) = col.knowledge(&export_anki, &seg) {
                                    anki_words = ak
                                        .words
                                        .iter()
                                        .filter(|(_, st)| **st >= hanstat::anki::Status::Young)
                                        .map(|(w, _)| w.clone())
                                        .collect();
                                }
                            }
                        } else if let Some(synced) =
                            crate::sync_backend::synced_anki_for_lang(lang, None)
                        {
                            anki_words.extend(synced.mature);
                            anki_words.extend(synced.young);
                        }
                        anki_words.sort_unstable();
                    }

                    let words = known_snapshot.known_words_for_export(lang, fold, &anki_words);
                    if words.is_empty() {
                        return Ok(0);
                    }
                    let count = words.len();
                    let body = if write_csv {
                        hanstat::known::format_word_list_csv(&words)
                    } else {
                        hanstat::known::format_word_list_txt(&words)
                    };
                    std::fs::write(&path, body).map_err(|e| e.to_string())?;
                    Ok(count)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(0) => app.push_toast("No known words to export", cx),
                Ok(count) => app.push_toast(
                    format!(
                        "Exported {} known {}",
                        crate::store::fmt_int(count as u64),
                        if count == 1 { "word" } else { "words" }
                    ),
                    cx,
                ),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn open_custom_theme_editor(&mut self, edit_id: Option<String>, cx: &mut Context<Self>) {
        let draft = if let Some(ref id) = edit_id
            && let Some(found) = self.custom_themes.iter().find(|t| &t.id == id)
        {
            found.clone()
        } else {
            let cur =
                crate::theme::resolve_reader_theme(&self.reader_theme_id, &self.custom_themes);
            let name = format!("Custom Theme {}", self.custom_themes.len() + 1);
            let id = crate::theme::make_custom_theme_id(&self.custom_themes, &name);
            crate::theme::CustomThemeSpec::from_reader_theme(&cur, &id, &name)
        };
        let name_val = draft.name.clone();
        let hex0 = draft.page.clone();
        self.custom_theme_draft = draft;
        self.custom_theme_editing_id = edit_id;
        self.custom_theme_active_slot = 0;
        self.custom_theme_name_input.update(cx, |inp, cx| {
            inp.value = name_val;
            cx.notify();
        });
        self.custom_theme_hex_input.update(cx, |inp, cx| {
            inp.value = hex0;
            cx.notify();
        });
        self.reader_aa_open = false;
        self.push_modal(ActiveModal::CustomThemeEditor);
        cx.notify();
    }

    pub fn custom_theme_slot_hex(&self, slot: usize) -> &str {
        let d = &self.custom_theme_draft;
        match slot {
            0 => &d.page,
            1 => &d.desk,
            2 => &d.bar,
            3 => &d.ink,
            4 => &d.text,
            5 => &d.subtle,
            6 => &d.muted,
            7 => &d.accent,
            8 => &d.yellow,
            9 => &d.cyan,
            10 => &d.words[0],
            11 => &d.words[1],
            12 => &d.words[2],
            13 => &d.words[3],
            14 => &d.words[4],
            15 => &d.red,
            16 => &d.orange,
            _ => &d.page,
        }
    }

    pub fn set_custom_theme_slot_hex(&mut self, slot: usize, hex: String) {
        let d = &mut self.custom_theme_draft;
        match slot {
            0 => d.page = hex,
            1 => d.desk = hex,
            2 => d.bar = hex,
            3 => d.ink = hex,
            4 => d.text = hex,
            5 => d.subtle = hex,
            6 => d.muted = hex,
            7 => d.accent = hex,
            8 => d.yellow = hex,
            9 => d.cyan = hex,
            10 => d.words[0] = hex,
            11 => d.words[1] = hex,
            12 => d.words[2] = hex,
            13 => d.words[3] = hex,
            14 => d.words[4] = hex,
            15 => d.red = hex,
            16 => d.orange = hex,
            _ => {}
        }
    }

    pub fn save_custom_theme_draft(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.custom_theme_draft.clone();
        if draft.name.trim().is_empty() {
            draft.name = "Custom Theme".to_owned();
        }
        if let Some(ref edit_id) = self.custom_theme_editing_id
            && let Some(pos) = self.custom_themes.iter().position(|t| &t.id == edit_id)
        {
            draft.id = edit_id.clone();
            self.custom_themes[pos] = draft.clone();
        } else {
            draft.id = crate::theme::make_custom_theme_id(&self.custom_themes, &draft.name);
            self.custom_themes.push(draft.clone());
        }
        match crate::theme::save_custom_themes(&self.custom_themes) {
            Ok(()) => {
                self.reader_theme_id = draft.id.clone();
                self.save_reader_prefs();
                self.active_modal = None;
                self.push_toast(format!("Saved custom theme “{}”", draft.name), cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
    }

    pub fn delete_custom_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        self.custom_themes.retain(|t| t.id != id);
        let _ = crate::theme::save_custom_themes(&self.custom_themes);
        if self.reader_theme_id == id {
            self.reader_theme_id = "catppuccin-mocha".to_owned();
            self.save_reader_prefs();
        }
        self.active_modal = None;
        self.push_toast("Deleted custom theme", cx);
    }

    pub fn select_settings_page(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.settings_page = page;
        if page == SettingsPage::Storage {
            self.measure_storage(false, cx);
        } else if page == SettingsPage::System {
            self.show_crash = false;
            self.crash_report = crate::diagnostics::last_crash();
        }
    }

    pub fn measure_storage(&mut self, clear: bool, cx: &mut Context<Self>) {
        if self.storage_busy {
            return;
        }
        self.storage_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (usage, rev_sum, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = clear.then(|| {
                        hanstat::cache::Cache::at(hanstat::cache::Cache::default_dir()).clear()
                    });
                    let places = hanstat_review::desk::Places::within(&hanstat::models::app_dir());
                    let rev_sum = hanstat_review::storage::summary(&places);
                    (crate::diagnostics::Usage::scan(), rev_sum, result)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.storage_busy = false;
                app.storage_usage = Some(usage);
                app.review_storage.summary = Some(rev_sum);
                if let Some(result) = result {
                    app.push_toast(
                        result
                            .err()
                            .unwrap_or_else(|| "Analysis cache cleared".into()),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.anki_picker = None;
        self.mascot_picker_lang = None;
        self.select_settings_page(page, cx);
        self.settings_scroll
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
        if page == SettingsPage::Audio {
            self.load_system_voices_async(cx);
            self.reload_cached_azure_voices_for_active_slot();
            let reg = self.tts.config.region.clone();
            self.azure_region_input.update(cx, |inp, cx| {
                inp.set_value(reg);
                cx.notify();
            });
        }
        self.sync_anki_card_inputs(cx);
        self.sync_numeric_inputs(cx);
        self.push_modal(ActiveModal::Settings);
        cx.notify();
    }

    pub fn open_vocab(&mut self, page: VocabPage, cx: &mut Context<Self>) {
        self.vocab_page = page;
        if page == VocabPage::Saved {
            self.reload_saved_manager(cx);
        }
        self.notes.reset();
        self.vocab_clear_armed = false;
        self.names_clear_armed = false;
        self.vocab_ui.reset_for_context();
        self.vocab_lang_menu_open = false;
        self.push_modal(ActiveModal::Vocabulary);
        cx.notify();
    }

    pub fn open_goal_modal(&mut self, cx: &mut Context<Self>) {
        self.goal_draft_mins = self.store.summary.goal.map(|g| g.minutes).unwrap_or(30);
        self.goal_draft_chars = self.store.summary.goal.map(|g| g.chars).unwrap_or(0);
        self.push_modal(ActiveModal::GoalEditor);
        cx.notify();
    }
}
