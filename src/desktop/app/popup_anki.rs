//! Anki cards from the popup.

use super::*;
use crate::dict_popup::{CardPicture, CardPlace, profile_wants_picture};

impl YeduApp {
    pub fn save_popup_word(&mut self, level: usize, gi: usize, cx: &mut Context<Self>) {
        let Some(source) = self.popup_source() else {
            return;
        };
        let Some(lookup) = (if level == 0 {
            self.active_lookup.as_ref()
        } else {
            self.popup_children.get(level - 1)
        }) else {
            return;
        };
        let Some(group) = lookup.groups.get(gi) else {
            return;
        };
        let word = &group.book_word;
        if self.saving_words.contains(word) {
            return;
        }
        if self.saved_words.contains(word) {
            let w = word.clone();
            let w_bg = w.clone();
            self.saving_words.insert(w.clone());
            self.notify_dict_popup(cx);
            cx.spawn(async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move { crate::saved_words::delete_word(&w_bg) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.saving_words.remove(&w);
                    match res {
                        Ok(_) => {
                            app.saved_words.remove(&w);
                            app.notify_dict_popup(cx);
                            app.push_toast(format!("Removed “{w}” from saved words"), cx);
                        }
                        Err(e) => {
                            app.notify_dict_popup(cx);
                            app.push_toast(format!("Could not remove “{w}”: {e}"), cx);
                        }
                    }
                });
            })
            .detach();
            return;
        }
        let Some(fields) = crate::saved_words::capture(self, group) else {
            self.push_toast("Could not locate the sentence in this book", cx);
            return;
        };
        let word = word.clone();
        let group = group.clone();
        let book_id = source.id;
        self.saving_words.insert(word.clone());
        self.notify_dict_popup(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::saved_words::save(&book_id, group, fields) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.saving_words.remove(&word);
                let message = match result {
                    Ok(inserted) => {
                        app.saved_words.insert(word.clone());
                        if inserted {
                            format!("Saved “{word}” to this book")
                        } else {
                            format!("“{word}” is already in the master word list")
                        }
                    }
                    Err(e) => format!("Could not save “{word}”: {e}"),
                };
                app.notify_dict_popup(cx);
                app.push_toast(message, cx);
            });
        })
        .detach();
    }

    pub fn invalidate_popup_anki_cache(&mut self) {
        self.popup_anki_dups.clear();
        self.popup_anki_checked.clear();
        self.popup_anki_dup_seq = self.popup_anki_dup_seq.wrapping_add(1);
    }

    /// Resolve the popup Add-to-Anki button state for `word` (`g.book_word` / `g.headword`).
    pub fn popup_anki_state(&self, word: &str, headword: &str, lang: Lang) -> PopupAnkiState {
        let key_word = if !headword.is_empty() { headword } else { word };
        let key = (lang, key_word.to_owned());
        if self.popup_anki_adding.contains(&key) {
            return PopupAnkiState::Adding;
        }
        if self.popup_anki_added.contains(&key) {
            return PopupAnkiState::Added;
        }
        if self.popup_anki_dups.contains(&key) {
            return PopupAnkiState::Duplicate;
        }
        let profile = self.dict_engine.config.anki.profile(lang);
        if profile.duplicate_scope == hanstat::anki_connect::DuplicateScope::Collection
            && !self.popup_anki_checked.contains(&key)
        {
            let knowledge = self.knowledge_of(lang);
            let in_local_anki = knowledge.is_some_and(|k| {
                let is_card = |s: hanstat::anki::Status| {
                    matches!(
                        s,
                        hanstat::anki::Status::New
                            | hanstat::anki::Status::Learning
                            | hanstat::anki::Status::Young
                            | hanstat::anki::Status::Mature
                    )
                };
                is_card(k.word(word)) || (headword != word && is_card(k.word(headword)))
            });
            if in_local_anki {
                return PopupAnkiState::Duplicate;
            }
        }
        PopupAnkiState::CanAdd
    }

    /// Open the interactive Anki Card Preview modal with editable expanded fields
    /// and a live AnkiConnect duplicate check.
    pub fn open_anki_card_preview(
        &mut self,
        data: AnkiCardData,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        picture: Option<CardPicture>,
        cx: &mut Context<Self>,
    ) {
        let lang = data.lang;
        let profile = self.dict_engine.config.anki.profile(lang).clone();
        let expanded = crate::dict_popup::preview_anki_fields(&profile, &data, picture.is_some());
        let first_val = expanded.first().map(|(_, v)| v.clone()).unwrap_or_default();
        let fields: Vec<(String, Entity<TextInput>)> = expanded
            .into_iter()
            .enumerate()
            .map(|(fi, (fname, fval))| {
                let parent = cx.entity().downgrade();
                let inp = cx.new(|cx| {
                    let mut t =
                        TextInput::new("Empty field…", None, cx).on_change(move |_, _, cx| {
                            let _ = parent.update(cx, |app, cx| {
                                if fi == 0 {
                                    app.check_preview_duplicate(cx);
                                }
                                cx.notify();
                            });
                        });
                    t.set_value(fval);
                    t
                });
                (fname, inp)
            })
            .collect();
        let init_tags = if profile.tags.trim().is_empty() {
            "yedu".to_owned()
        } else {
            profile.tags.clone()
        };
        let tags_input = cx.new(|cx| {
            let mut t = TextInput::new("yedu", None, cx);
            t.set_value(init_tags);
            t
        });
        let headword = data.headword.clone();
        let book_word = data.book_word.clone();
        self.anki_card_preview = Some(AnkiCardPreviewState {
            lang,
            deck: profile.deck.clone(),
            model: profile.model.clone(),
            headword,
            book_word,
            data,
            chapter_idx,
            para_idx,
            picture: picture.clone(),
            picture_shown: None,
            fields,
            tags_input,
            show_empty: false,
            duplicate_status: None,
            force_add: profile.allow_duplicates,
            submitting: false,
            error: None,
        });
        self.active_modal = Some(ActiveModal::AnkiCardPreview);
        cx.notify();
        if !first_val.trim().is_empty() {
            self.check_preview_duplicate(cx);
        }
        let Some(picture) = picture else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let task = async move { picture.jpeg().map(<[u8]>::to_vec) };
            let made = cx.background_executor().spawn(task).await;
            let _ = this.update(cx, |app, cx| {
                let Some(prev) = app.anki_card_preview.as_mut() else {
                    return;
                };
                match made {
                    Ok(jpeg) => {
                        let jpeg = gpui::Image::from_bytes(gpui::ImageFormat::Jpeg, jpeg);
                        prev.picture_shown = Some(Arc::new(jpeg));
                    }
                    Err(e) => prev.error = Some(format!("No picture: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The panel a word of a comic was found in, if cards want one. A
    /// website's is taken now: it may be hidden or gone when it is needed.
    pub fn card_picture(
        &self,
        lang: Lang,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
    ) -> Option<CardPicture> {
        if !profile_wants_picture(self.dict_engine.config.anki.profile(lang)) {
            return None;
        }
        self.found_picture(chapter_idx, para_idx)
    }

    pub fn found_picture(
        &self,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
    ) -> Option<CardPicture> {
        let (page, bubble) = (chapter_idx?, para_idx?);
        if let Some(comic) = self.comic_shown() {
            return comic.card_picture(page, bubble);
        }
        self.web_shown()?.card_picture(page, bubble)
    }

    /// Where a card's audio and picture come from.
    pub(super) fn card_place(
        &self,
        data: &AnkiCardData,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        picture: Option<CardPicture>,
    ) -> CardPlace {
        let lang = data.lang;
        // A note has no recording either.
        let comic = self.no_book_shown() || chapter_idx == Some(NOTE_CHAPTER);
        let traditional = |lang: Lang| {
            lang.is_zh()
                && self.tts.config.active_slot == crate::tts_engine::VoiceLangSlot::Traditional
        };
        let mut audio = crate::tts_engine::CardAudioContext {
            book_id: String::new(),
            chapter_idx: 0,
            para_idx: para_idx.unwrap_or(0),
            sentence_byte_range: data.cloze.sentence_byte_range.clone(),
            chapter_paragraphs: Vec::new(),
            traditional: traditional(lang),
            lang,
            native: None,
            tts_config: self.tts.config.clone(),
        };
        let mut book = String::new();
        if comic {
            // The voice reads it, there is no recording.
            if para_idx.is_some() {
                book = self.popup_source().map(|s| s.id).unwrap_or_default();
            }
        } else if let Some(open) = &self.store.open_book {
            book = open.id.clone();
            audio.book_id = open.id.clone();
            audio.traditional = traditional(open.lang);
            audio.chapter_idx = chapter_idx
                .unwrap_or(open.current_chapter)
                .min(open.chapters.len().saturating_sub(1));
            if let Some(ch) = open.chapters.get(audio.chapter_idx) {
                audio.chapter_paragraphs = ch.speakable_paragraphs(open.lang);
                audio.native = Some(crate::tts_engine::NativeAudioCtx {
                    book_path: open.path.clone(),
                    epub: open.epub.clone(),
                    spine_idx: ch.spine_idx,
                    spine_href: ch.spine_href.clone(),
                });
            }
        }
        CardPlace {
            book,
            audio,
            picture,
        }
    }

    pub fn check_preview_duplicate(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.anki_card_preview.as_mut() else {
            return;
        };
        prev.duplicate_status = None;
        let lang = prev.lang;
        let first_val = prev
            .fields
            .first()
            .map(|(_, ent)| ent.read(cx).value.clone())
            .unwrap_or_default();
        let cfg = self.dict_engine.config.anki.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::check_single_duplicate_blocking(&cfg, lang, &first_val)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(p) = app.anki_card_preview.as_mut() {
                    if let Ok(is_dup) = res {
                        p.duplicate_status = Some(is_dup);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn submit_anki_card_preview(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.anki_card_preview.as_mut() else {
            return;
        };
        if prev.submitting {
            return;
        }
        prev.submitting = true;
        prev.error = None;
        let data = prev.data.clone();
        let lang = prev.lang;
        let chapter_idx = prev.chapter_idx;
        let para_idx = prev.para_idx;
        let picture = prev.picture.clone();
        let force_dup = prev.force_add;
        let edited_fields: Vec<(String, String)> = prev
            .fields
            .iter()
            .map(|(n, ent)| (n.clone(), ent.read(cx).value.clone()))
            .collect();
        let tags = prev.tags_input.read(cx).value.clone();
        let cfg = self.dict_engine.config.anki.clone();
        let key_word = if !data.headword.is_empty() {
            data.headword.clone()
        } else {
            data.book_word.clone()
        };
        let key = (lang, key_word.clone());
        let place = self.card_place(&data, chapter_idx, para_idx, picture);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::add_edited_fields_to_anki_blocking(
                        &cfg,
                        &data,
                        edited_fields,
                        &tags,
                        &place,
                        force_dup,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(msg) => {
                    app.popup_anki_added.insert(key.clone());
                    app.popup_anki_dups.insert(key.clone());
                    app.popup_anki_checked.insert(key);
                    app.anki_card_preview = None;
                    if app.active_modal == Some(ActiveModal::AnkiCardPreview) {
                        app.active_modal = None;
                    }
                    app.notify_dict_popup(cx);
                    app.push_toast(msg, cx);
                }
                Err(e) => {
                    if let Some(p) = app.anki_card_preview.as_mut() {
                        p.submitting = false;
                        p.error = Some(e.clone());
                        if e.to_ascii_lowercase().contains("duplicate") {
                            p.duplicate_status = Some(true);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn clear_anki_cache(&mut self, cx: &mut Context<Self>) {
        self.anki_info = None;
        self.anki_error = None;
        self.reader_knowledge = PerLang::default();
        self.popup_anki_dups.clear();
        self.popup_anki_checked.clear();
        crate::views::vocab_modal::invalidate_anki_view_cache();
        crate::reader_state::invalidate_word_mark_cache();
        self.trigger_library_recompute(cx);
        self.push_toast("Cleared Anki cache and refreshed vocabulary", cx);
    }

    pub fn reset_anki_profile_templates(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let prof = self.dict_engine.config.anki.profile_mut(lang);
        for (i, (fname, tpl)) in prof.fields.iter_mut().enumerate() {
            *tpl = hanstat_reading_core::anki_template::default_field_template(fname, i == 0)
                .to_owned();
        }
        let updated: Vec<String> = prof.fields.iter().map(|(_, t)| t.clone()).collect();
        self.dict_engine.save_config();
        for (ent, val) in self.anki_field_inputs.iter().zip(updated) {
            ent.1.update(cx, |inp, cx| {
                inp.set_value(val);
                cx.notify();
            });
        }
        self.push_toast("Reset field templates to defaults", cx);
    }

    pub fn anki_connect_add_lookup(
        &mut self,
        data: AnkiCardData,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        picture: Option<CardPicture>,
        force_duplicate: bool,
        cx: &mut Context<Self>,
    ) {
        let key_word = if !data.headword.is_empty() {
            data.headword.clone()
        } else {
            data.book_word.clone()
        };
        let lang = data.lang;
        let key = (lang, key_word.clone());
        if self.popup_anki_adding.contains(&key) {
            return;
        }
        let place = self.card_place(&data, chapter_idx, para_idx, picture);
        self.popup_anki_adding.insert(key.clone());
        self.notify_dict_popup(cx);
        self.push_toast(format!("Sending “{key_word}” to Anki…"), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { add_to_anki_blocking(&data, &place, force_duplicate) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.popup_anki_adding.remove(&key);
                match res {
                    Ok(msg) => {
                        app.popup_anki_added.insert(key.clone());
                        app.popup_anki_dups.insert(key.clone());
                        app.popup_anki_checked.insert(key);
                        app.notify_dict_popup(cx);
                        app.push_toast(msg, cx);
                    }
                    Err(e) => {
                        if e.to_ascii_lowercase().contains("duplicate") {
                            app.popup_anki_dups.insert(key.clone());
                            app.popup_anki_checked.insert(key);
                        }
                        app.notify_dict_popup(cx);
                        app.push_toast(format!("AnkiConnect: {e}"), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn check_lookup_duplicates(
        &mut self,
        items: Vec<AnkiCardData>,
        lang: Lang,
        cx: &mut Context<Self>,
    ) {
        self.check_card_words(&items, lang, cx);
        let anki = &self.dict_engine.config.anki;
        if !anki.enabled || !anki.profile(lang).configured() || items.is_empty() {
            return;
        }
        let unchecked: Vec<AnkiCardData> = items
            .into_iter()
            .filter(|item| {
                let w = if !item.headword.is_empty() {
                    &item.headword
                } else {
                    &item.book_word
                };
                !self.popup_anki_checked.contains(&(lang, w.clone()))
            })
            .collect();
        if unchecked.is_empty() {
            return;
        }
        self.popup_anki_dup_seq = self.popup_anki_dup_seq.wrapping_add(1);
        let seq = self.popup_anki_dup_seq;
        let anki_cfg = self.dict_engine.config.anki.clone();

        cx.spawn(async move |this, cx| {
            // Debounce 120ms so sweeping rapidly across words doesn't flood AnkiConnect with HTTP calls.
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let still_current = this
                .read_with(cx, |app, _| app.popup_anki_dup_seq == seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let items_for_check = unchecked.clone();
            let res =
                cx.background_executor()
                    .spawn(async move {
                        check_anki_duplicates_blocking(&anki_cfg, &items_for_check, lang)
                    })
                    .await;
            let _ = this.update(cx, |app, cx| {
                // Only cache checked words when AnkiConnect actually answered; if Anki
                // isn't running yet, leave unchecked so we retry once Anki opens.
                if let Ok(dups) = res {
                    for item in unchecked {
                        let w = if !item.headword.is_empty() {
                            item.headword
                        } else {
                            item.book_word
                        };
                        app.popup_anki_checked.insert((lang, w));
                    }
                    for d in dups {
                        app.popup_anki_dups.insert((lang, d));
                    }
                    app.notify_dict_popup(cx);
                }
            });
        })
        .detach();
    }

    pub fn open_anki_gui_browse(&mut self, word: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { gui_browse_word_blocking(&word) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast("Opened in Anki browser", cx),
                Err(e) => app.push_toast(format!("AnkiConnect: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn reset_anki_connection(&mut self) {
        self.anki_schema = AnkiSchema::Empty;
        self.anki_pending_model = PerLang::default();
    }

    pub fn fetch_anki_connect_lists(&mut self, cx: &mut Context<Self>) {
        if matches!(self.anki_schema, AnkiSchema::Loading) {
            return;
        }
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        self.anki_schema = AnkiSchema::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (res, url, key) = cx
                .background_executor()
                .spawn(async move { (fetch_anki_connect_schema(&url, &key), url, key) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let cfg = &app.dict_engine.config.anki;
                if cfg.url != url || cfg.key != key {
                    return;
                }
                app.anki_schema = match res {
                    Ok((decks, models)) => AnkiSchema::Ready { decks, models },
                    Err(e) => AnkiSchema::Failed(e),
                };
                if let Some(picker) = &mut app.anki_picker {
                    picker.refresh(&app.anki_schema, cfg.profile(app.anki_card_lang), cx);
                } else {
                    match &app.anki_schema {
                        AnkiSchema::Ready { decks, models } => app.push_toast(
                            format!(
                                "Loaded {} decks and {} note types",
                                decks.len(),
                                models.len()
                            ),
                            cx,
                        ),
                        AnkiSchema::Failed(e) => app.push_toast(format!("AnkiConnect: {e}"), cx),
                        _ => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sync_anki_card_inputs(&mut self, cx: &mut Context<Self>) {
        let lang = self.anki_card_lang;
        let prof = self.dict_engine.config.anki.profile(lang).clone();
        self.anki_tags_input
            .update(cx, |i, _| i.value = prof.tags.clone());
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        self.anki_url_input.update(cx, |i, _| i.value = url);
        self.anki_key_input.update(cx, |i, _| i.value = key);
        self.anki_marker_picker_idx = None;

        let mut inputs = Vec::with_capacity(prof.fields.len());
        for (idx, (fname, tpl)) in prof.fields.into_iter().enumerate() {
            let parent = cx.entity().downgrade();
            let ent = cx.new(|cx| {
                let mut t = TextInput::new("Type handlebars template or click +…", None, cx)
                    .on_change(move |v, _, cx| {
                        let s = v.to_owned();
                        let _ = parent.update(cx, |app, cx| {
                            let lang = app.anki_card_lang;
                            if let Some((_, val)) = app
                                .dict_engine
                                .config
                                .anki
                                .profile_mut(lang)
                                .fields
                                .get_mut(idx)
                            {
                                *val = s;
                                app.dict_engine.save_config();
                                app.invalidate_popup_anki_cache();
                                cx.notify();
                            }
                        });
                    });
                t.value = tpl;
                t
            });
            inputs.push((fname, ent));
        }
        self.anki_field_inputs = inputs;
    }

    pub fn insert_anki_marker_into_field(
        &mut self,
        field_idx: usize,
        marker: &str,
        cx: &mut Context<Self>,
    ) {
        let lang = self.anki_card_lang;
        if let Some((_, val)) = self
            .dict_engine
            .config
            .anki
            .profile_mut(lang)
            .fields
            .get_mut(field_idx)
        {
            val.push_str(marker);
            let updated = val.clone();
            if let Some((_, ent)) = self.anki_field_inputs.get(field_idx) {
                ent.update(cx, |i, cx| {
                    i.set_value(updated);
                    cx.notify();
                });
            }
            self.dict_engine.save_config();
        }
        self.anki_marker_picker_idx = None;
        cx.notify();
    }

    pub fn select_anki_card_model(&mut self, model: String, cx: &mut Context<Self>) {
        let lang = self.anki_card_lang;
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        // Keep the previous note type and its mappings together until the new fields arrive.
        self.anki_pending_model[lang] = Some(model.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (res, model) = cx
                .background_executor()
                .spawn(async move { (fetch_anki_model_fields(&url, &key, &model), model) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let pending = &mut app.anki_pending_model[lang];
                if pending.as_ref() != Some(&model) {
                    return;
                }
                *pending = None;
                let fields = match res {
                    Ok(fields) => fields,
                    Err(e) => return app.push_toast(format!("AnkiConnect: {e}"), cx),
                };
                let prof = app.dict_engine.config.anki.profile_mut(lang);
                prof.model = model;
                let existing: std::collections::HashMap<String, String> =
                    prof.fields.iter().cloned().collect();
                prof.fields = fields
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let tpl = existing.get(&f).cloned().unwrap_or_else(|| {
                            crate::dict_popup::default_anki_field_template(&f, i == 0).to_owned()
                        });
                        (f, tpl)
                    })
                    .collect();
                app.dict_engine.save_config();
                app.invalidate_popup_anki_cache();
                if lang == app.anki_card_lang {
                    app.sync_anki_card_inputs(cx);
                    app.anki_fields_open = true;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
