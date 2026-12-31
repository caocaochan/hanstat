//! Read aloud: playing, voices and audiobooks.

use super::*;

impl YeduApp {
    pub fn start_reader_tts_from_para(&mut self, start_para: usize, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let ch = &open.chapters[ch_idx];
        let paras = ch.speakable_paragraphs(open.lang);
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        let book_id = open.id.clone();
        let lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;
        self.tts.start_chapter(
            book_id,
            ch_idx,
            paras,
            PlaybackScope::From(start_para),
            lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    pub fn toggle_reader_tts(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        if self.tts.is_active() {
            self.tts.toggle_pause();
            self.reader_tts_playing = self.tts.is_playing();
            cx.notify();
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let book_id = open.id.clone();
        let lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;

        if self.reader_layout == ReaderLayoutMode::VisualNovel {
            self.ensure_vn_slides();
            let (cur_slide, native) = self
                .store
                .open_book
                .as_ref()
                .map(|b| {
                    let ch = &b.chapters[ch_idx];
                    (
                        b.current_page
                            .min(self.vn_slides_cache.len().saturating_sub(1)),
                        crate::tts_engine::NativeAudioCtx {
                            book_path: b.path.clone(),
                            epub: b.epub.clone(),
                            spine_idx: ch.spine_idx,
                            spine_href: ch.spine_href.clone(),
                        },
                    )
                })
                .unwrap_or((0, crate::tts_engine::NativeAudioCtx::default()));
            if self.reader_prefs.vn.voice_on_step {
                self.vn_speak_slide_idx(cur_slide, cx);
                return;
            }
            let slide_texts: Vec<String> = self
                .vn_slides_cache
                .iter()
                .map(|s| s.text().unwrap_or("").to_owned())
                .collect();
            self.tts.start_chapter(
                book_id,
                ch_idx,
                slide_texts,
                PlaybackScope::From(cur_slide),
                lang,
                traditional,
                Some(native),
            );
            self.reader_tts_playing = self.tts.is_playing();
            cx.notify();
            return;
        }

        let ch = &open.chapters[ch_idx];
        let start_para = match self.reader_layout {
            ReaderLayoutMode::ContinuousScroll => self
                .reader_scroll_list
                .as_ref()
                .map(|(_, ls)| {
                    let top_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                    ch.blocks
                        .iter()
                        .skip(top_ix)
                        .flat_map(|b| ch.leaves_of(b))
                        .find_map(|b| match b {
                            crate::store::ChapterBlock::Paragraph { para_idx, .. } => {
                                Some(*para_idx)
                            }
                            _ => None,
                        })
                        .unwrap_or(0)
                })
                .unwrap_or(0),
            ReaderLayoutMode::Vertical => self
                .last_vertical_para_pages
                .iter()
                .find(|(_, pg)| *pg == open.current_page)
                .map(|(p, _)| *p)
                .unwrap_or(0),
            _ => self
                .reader_pages_cache
                .get(open.current_page)
                .and_then(|p| {
                    p.leaves().find_map(|it| match it {
                        crate::reader_state::PageItem::Paragraph {
                            para_idx, spoiler, ..
                        } if !*spoiler => Some(*para_idx),
                        _ => None,
                    })
                })
                .unwrap_or(0),
        };
        let paras = ch.speakable_paragraphs(lang);
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        self.tts.start_chapter(
            book_id,
            ch_idx,
            paras,
            PlaybackScope::From(start_para),
            lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    pub fn next_non_empty_chapter_idx(&self) -> Option<usize> {
        let open = self.store.open_book.as_ref()?;
        let mut idx = open.current_chapter + 1;
        while idx < open.chapters.len() {
            let ch = &open.chapters[idx];
            let has_text = !ch.loaded
                || !ch.speakable_paragraphs(open.lang).is_empty()
                || !ch.paragraphs.is_empty();
            if has_text {
                return Some(idx);
            }
            idx += 1;
        }
        None
    }

    pub fn start_reader_tts_from_chapter_start(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let book_id = open.id.clone();
        let lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        let ch = &open.chapters[ch_idx];
        let paras = ch.speakable_paragraphs(lang);
        if paras.is_empty() {
            return;
        }
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;
        self.tts.start_chapter(
            book_id,
            ch_idx,
            paras,
            PlaybackScope::From(0),
            lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    pub fn load_system_voices_async(&mut self, cx: &mut Context<Self>) {
        if !self.system_voices_cache.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let voices = cx
                .background_executor()
                .spawn(async move { hanstat::tts_core::system::list_voices() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.system_voices_cache = voices;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reload_cached_azure_voices_for_active_slot(&mut self) {
        let region = self.tts.config.region.clone();
        let lang = self.tts.config.active_slot.lang();
        self.azure_live_voices = crate::tts_engine::load_cached_azure_voices(&region, lang);
    }

    pub fn open_book_audio_dashboard(&mut self, cx: &mut Context<Self>) {
        let (book_id, book_title, book_path) = if let Some(open) = &self.store.open_book {
            (open.id.clone(), open.title.clone(), open.path.clone())
        } else if let Some(bi) = self
            .full_analysis
            .as_ref()
            .and_then(|fa| self.store.books.iter().find(|b| b.id == fa.id))
        {
            (bi.id.clone(), bi.title.clone(), bi.path.clone())
        } else {
            return;
        };
        self.reader_tts_open = false;
        self.active_modal = Some(ActiveModal::BookAudioDashboard);
        self.audio_dashboard = None;
        self.audio_dashboard_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::scan_book_audio_dashboard_blocking(
                        &book_id,
                        &book_title,
                        &book_path,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.audio_dashboard_loading = false;
                match res {
                    Ok(info) => app.audio_dashboard = Some(info),
                    Err(e) => app.push_toast(format!("Audio scan failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn switch_book_audio_profile(
        &mut self,
        book_id: String,
        profile_id: String,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = crate::tts_engine::set_book_preferred_profile(&book_id, &profile_id) {
            self.push_toast(format!("Could not switch voice: {e}"), cx);
            return;
        }
        self.push_toast("Active book voice updated", cx);
        self.open_book_audio_dashboard(cx);
    }

    pub fn clear_book_audio_dashboard(&mut self, book_id: String, cx: &mut Context<Self>) {
        if self.tts.active_book_id == book_id {
            self.tts.stop();
            self.reader_tts_playing = false;
        }
        match crate::tts_engine::clear_book_audio_with_tombstone(&book_id) {
            Ok(()) => {
                self.push_toast("Cleared book audio cache", cx);
                self.refresh_chapter_audio(cx);
                self.open_book_audio_dashboard(cx);
            }
            Err(e) => self.push_toast(format!("Could not clear audio: {e}"), cx),
        }
    }

    pub fn apply_custom_sleep_timer(&mut self, cx: &mut Context<Self>) {
        let raw = self
            .sleep_timer_custom_input
            .read(cx)
            .value
            .trim()
            .to_owned();
        if let Ok(mins) = raw.parse::<u32>()
            && (1..=180).contains(&mins)
        {
            self.tts
                .set_sleep_timer(hanstat_media::audio::SleepTimerPreset::Minutes(mins));
            self.push_toast(format!("Sleep timer set to {mins} min"), cx);
            cx.notify();
        } else {
            self.push_toast("Enter minutes between 1 and 180", cx);
        }
    }

    pub fn export_book_hbook(&mut self, include_book: bool, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let Some(book_path) = self
            .store
            .books
            .iter()
            .find(|b| b.id == open.id)
            .map(|b| b.path.clone())
        else {
            self.push_toast("Cannot locate book file for .hbook export", cx);
            return;
        };
        let default_name = format!(
            "{}.hbook",
            hanstat_media::audio::sanitize_export_stem(&open.title)
        );
        let open_id = open.id.clone();
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("夜读 Audio Package (.hbook)", &["hbook"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let dest = handle.path().to_path_buf();
            let dest_disp = dest.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::export_hbook_package(
                        &book_path,
                        &open_id,
                        include_book,
                        &dest,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(n) => app.push_toast(
                    format!("Exported .hbook with {n} audio clips to {dest_disp}"),
                    cx,
                ),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn export_book_audiobook_mp3(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            self.push_toast("Open a book first to export an audiobook", cx);
            return;
        };
        let book_row = self.store.books.iter().find(|b| b.id == open.id).cloned();
        let book_path = book_row
            .as_ref()
            .map(|b| b.path.clone())
            .filter(|p| p.is_file())
            .unwrap_or_else(|| open.path.clone());
        if open.epub.is_none() && !book_path.is_file() {
            self.push_toast("Cannot locate book file for audiobook export", cx);
            return;
        }
        let traditional = book_row
            .as_ref()
            .is_some_and(|b| b.variant.eq_ignore_ascii_case("traditional"));
        let fallback_profiles = self
            .tts
            .config
            .fallback_speech_profiles(open.lang, traditional);

        let raw_choices = crate::tts_engine::chapters::choices(&open);
        let mut chapters: Vec<AudiobookChapterChoice> = Vec::with_capacity(raw_choices.len());
        for c in raw_choices {
            let mut spines: Vec<usize> = Vec::new();
            for ch_idx in c.range {
                if let Some(ch) = open.chapters.get(ch_idx)
                    && !spines.contains(&ch.spine_idx)
                {
                    spines.push(ch.spine_idx);
                }
            }
            if !spines.is_empty() {
                chapters.push(AudiobookChapterChoice {
                    label: c.label,
                    spines,
                    checked: true,
                });
            }
        }
        if chapters.is_empty() {
            self.push_toast("This book has no readable chapters to export", cx);
            return;
        }

        let scan_groups: Vec<(String, Vec<usize>)> = chapters
            .iter()
            .map(|c| (c.label.clone(), c.spines.clone()))
            .collect();
        let open_id = open.id.clone();
        let open_lang = open.lang;
        let open_epub = open.epub.clone();
        let scan_path = book_path.clone();
        let scan_fallbacks = fallback_profiles.clone();
        let prefer_local = self.tts.config.source == crate::tts_engine::TtsSource::Local;

        self.reader_tts_open = false;
        self.book_export_open = false;
        self.audiobook_export = Some(AudiobookExportDialog {
            book_id: open.id.clone(),
            title: open.title.clone(),
            book_path,
            lang: open.lang,
            traditional,
            epub: open.epub.clone(),
            fallback_profiles,
            chapters,
            scanning: true,
            scan: None,
            selected_voice_idx: 0,
            include_srt: true,
            include_vtt: true,
            exporting: false,
            error: None,
        });
        self.push_modal(ActiveModal::AudiobookExport);
        let epoch = self.modal_epoch;
        cx.notify();

        self.audiobook_scan_task = Some(cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::scan_book_audiobook_sources(
                        open_epub,
                        &scan_path,
                        &open_id,
                        open_lang,
                        &scan_fallbacks,
                        &scan_groups,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.active_modal != Some(ActiveModal::AudiobookExport)
                    || app.modal_epoch != epoch
                {
                    return;
                }
                let Some(dialog) = &mut app.audiobook_export else {
                    return;
                };
                dialog.scanning = false;
                match scanned {
                    Ok(scan) => {
                        let best_idx = if scan.voices.is_empty() {
                            0
                        } else {
                            let want_fmt = if prefer_local {
                                hanstat_media::audio::AudiobookFormat::Opus
                            } else {
                                hanstat_media::audio::AudiobookFormat::Mp3
                            };
                            scan.voices
                                .iter()
                                .enumerate()
                                .max_by_key(|&(i, v)| {
                                    (
                                        v.chapters_with_audio,
                                        usize::from(v.format == want_fmt),
                                        usize::MAX - i,
                                    )
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(0)
                        };
                        dialog.selected_voice_idx = best_idx;
                        dialog.scan = Some(scan);
                        dialog.select_chapters_with_audio();
                    }
                    Err(e) => {
                        dialog.error = Some(e);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_audiobook_export_voice(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.audiobook_export {
            dialog.selected_voice_idx = idx;
            dialog.error = None;
            dialog.select_chapters_with_audio();
            cx.notify();
        }
    }

    pub fn run_audiobook_export(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.audiobook_export.clone() else {
            return;
        };
        if dialog.scanning || dialog.exporting {
            return;
        }
        let Some(voice) = dialog.selected_voice().cloned() else {
            if let Some(d) = &mut self.audiobook_export {
                d.error = Some(
                    "No cached or built-in audio found for this book yet. Pre-generate chapters in the Reader first."
                        .to_owned(),
                );
                cx.notify();
            }
            return;
        };
        let selected_groups: Vec<(String, Vec<usize>)> = dialog
            .chapters
            .iter()
            .enumerate()
            .filter(|&(i, c)| c.checked && dialog.chapter_has_selected_audio(i))
            .map(|(_, c)| (c.label.clone(), c.spines.clone()))
            .collect();
        if selected_groups.is_empty() {
            if let Some(d) = &mut self.audiobook_export {
                d.error = Some(
                    "Select at least one chapter that has cached audio for the chosen voice."
                        .to_owned(),
                );
                cx.notify();
            }
            return;
        }

        let format = voice.format;
        let ext = format.ext();
        let stem = hanstat_media::audio::sanitize_export_stem(&dialog.title);
        let default_name = format!("{stem}.{ext}");
        let filter_label = match format {
            hanstat_media::audio::AudiobookFormat::Mp3 => "MP3 Audiobook (.mp3 + .srt/.vtt)",
            hanstat_media::audio::AudiobookFormat::Opus => "Opus Audiobook (.opus + .srt/.vtt)",
        };
        let native_only = voice.profile_id.is_none();
        let tts_only = voice.profile_id.is_some();
        let preferred_profile = voice.profile_id.clone();
        let write_srt = dialog.include_srt;
        let write_vtt = dialog.include_vtt;
        let epoch = self.modal_epoch;

        if let Some(d) = &mut self.audiobook_export {
            d.error = None;
            d.exporting = true;
            cx.notify();
        }

        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter(filter_label, &[ext])
                .save_file()
                .await;
            let Some(handle) = picked else {
                let _ = this.update(cx, |app, cx| {
                    if let Some(d) = &mut app.audiobook_export {
                        d.exporting = false;
                        cx.notify();
                    }
                });
                return;
            };
            let dest = handle.path().to_path_buf();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::export_book_audiobook(
                        dialog.epub,
                        &dialog.book_path,
                        &dialog.book_id,
                        &dialog.title,
                        dialog.lang,
                        dialog.traditional,
                        preferred_profile.as_deref(),
                        &dialog.fallback_profiles,
                        &selected_groups,
                        format,
                        native_only,
                        tts_only,
                        &dest,
                        write_srt,
                        write_vtt,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok((r, audio_path)) => {
                    let mins = (r.duration_ms / 60_000).max(1);
                    let subs = match (write_srt, write_vtt) {
                        (true, true) => " + .srt/.vtt",
                        (true, false) => " + .srt",
                        (false, true) => " + .vtt",
                        (false, false) => "",
                    };
                    if app.active_modal == Some(ActiveModal::AudiobookExport)
                        && app.modal_epoch == epoch
                    {
                        app.active_modal = None;
                        app.audiobook_export = None;
                    }
                    app.push_toast(
                        format!(
                            "Exported {} audiobook ({} ch, ~{mins}m, {} cues){subs} to {}",
                            r.format.label(),
                            r.chapters,
                            r.cues,
                            audio_path.display()
                        ),
                        cx,
                    );
                }
                Err(e) => {
                    if let Some(d) = &mut app.audiobook_export {
                        d.exporting = false;
                        d.error = Some(e.clone());
                    }
                    app.push_toast(e, cx);
                }
            });
        })
        .detach();
    }

    pub fn fetch_live_azure_voices(&mut self, cx: &mut Context<Self>) {
        let region = self.tts.config.region.clone();
        let lang = self.tts.config.active_slot.lang();
        self.push_toast(format!("Fetching Azure voices for {region}…"), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::fetch_azure_voices_blocking(&region, lang) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(list) => {
                    let n = list.len();
                    app.azure_live_voices = list;
                    app.push_toast(format!("Loaded {n} Azure neural voices"), cx);
                }
                Err(e) => app.push_toast(format!("Azure voices: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn stop_voice_preview(&mut self) {
        self.voice_preview_gen = self.voice_preview_gen.wrapping_add(1);
        if let Some(flag) = self.voice_preview_stop.take() {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.voice_preview_active = None;
        self.voice_preview_generating = false;
    }

    pub fn preview_selected_voice(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        let req = crate::tts_engine::voice_preview_request_for_config(&self.tts.config);
        let cached = crate::tts_engine::voice_preview_is_cached(&req);
        if !cached {
            match &req.target {
                crate::tts_engine::VoicePreviewTarget::Azure { .. } => {
                    if !self.tts.config.has_azure_key {
                        return;
                    }
                }
                crate::tts_engine::VoicePreviewTarget::Local(ls) => {
                    let ready = if ls.designed.is_some() {
                        hanstat::tts_core::local::design_downloaded()
                    } else {
                        hanstat::tts_core::local::downloaded()
                    };
                    if !ready {
                        return;
                    }
                }
                crate::tts_engine::VoicePreviewTarget::System { .. } => {}
            }
        }
        if self.tts.is_playing() {
            self.tts.stop();
            self.reader_tts_playing = false;
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.voice_preview_stop = Some(stop.clone());
        let preview_gen = self.voice_preview_gen;
        self.voice_preview_active = Some(req.id.clone());
        self.voice_preview_generating = !cached;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let prep = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::prepare_voice_preview_blocking(&req) })
                .await;

            let (samples, rate) = match prep {
                Ok(audio) => audio,
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        if app.voice_preview_gen == preview_gen {
                            app.voice_preview_stop = None;
                            app.voice_preview_active = None;
                            app.voice_preview_generating = false;
                            app.push_toast(format!("Voice preview failed: {e}"), cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };

            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let still_current = this
                .update(cx, |app, cx| {
                    if app.voice_preview_gen != preview_gen {
                        return false;
                    }
                    app.voice_preview_generating = false;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }

            let stop_play = stop.clone();
            let play_res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::play_f32_samples_with_start(
                        &samples,
                        rate,
                        &stop_play,
                        || {},
                    )
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.voice_preview_gen == preview_gen {
                    app.voice_preview_stop = None;
                    app.voice_preview_active = None;
                    app.voice_preview_generating = false;
                    if let Err(e) = play_res
                        && !stop.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        app.push_toast(format!("Audio playback failed: {e}"), cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_voice_designer(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        self.vd_sample = None;
        self.vd_busy = false;
        self.vd_lang = self.tts.config.active_slot.lang();
        self.push_modal(ActiveModal::VoiceDesigner);
        cx.notify();
    }

    pub fn apply_voice_design_preset(
        &mut self,
        preset: crate::tts_engine::VoiceDesignPreset,
        cx: &mut Context<Self>,
    ) {
        self.vd_lang = preset.lang;
        self.vd_sample = None;
        self.vd_name_input.update(cx, |inp, cx| {
            inp.set_value(preset.name);
            cx.notify();
        });
        self.vd_desc_input.update(cx, |inp, cx| {
            inp.set_value(preset.description);
            cx.notify();
        });
        self.vd_text_input.update(cx, |inp, cx| {
            inp.set_value(preset.sample_text);
            cx.notify();
        });
        cx.notify();
    }

    pub fn generate_designed_voice_sample(&mut self, cx: &mut Context<Self>) {
        if self.vd_busy {
            return;
        }
        let desc = self.vd_desc_input.read(cx).value.trim().to_owned();
        let text = self.vd_text_input.read(cx).value.trim().to_owned();
        if desc.is_empty() || text.is_empty() {
            self.push_toast("Enter both a voice description and sample text", cx);
            return;
        }
        let lang = self.vd_lang;
        let seed = crate::store::now_unix();
        self.stop_voice_preview();
        self.vd_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::design_voice_preview_for_lang_blocking(
                        lang, &desc, &text, seed,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.vd_busy = false;
                match res {
                    Ok((wav, pcm)) => {
                        let pcm_play = pcm.clone();
                        app.vd_sample = Some((wav, pcm, seed));
                        app.push_toast("Generated voice preview — playing…", cx);
                        std::thread::spawn(move || {
                            let _ = crate::tts_engine::play_pcm_preview_blocking(&pcm_play);
                        });
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn audition_designed_voice_sample(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        let Some((_, ref pcm, _)) = self.vd_sample else {
            return;
        };
        let pcm_c = pcm.clone();
        std::thread::spawn(move || {
            let _ = crate::tts_engine::play_pcm_preview_blocking(&pcm_c);
        });
        self.push_toast("Playing voice preview…", cx);
    }

    pub fn save_designed_voice(&mut self, cx: &mut Context<Self>) {
        let Some((wav, _, seed)) = self.vd_sample.clone() else {
            self.push_toast("Generate a preview first", cx);
            return;
        };
        let name = self.vd_name_input.read(cx).value.trim().to_owned();
        let desc = self.vd_desc_input.read(cx).value.trim().to_owned();
        let text = self.vd_text_input.read(cx).value.trim().to_owned();
        let final_name = if name.is_empty() {
            "Custom Voice".to_owned()
        } else {
            name
        };
        match crate::tts_engine::save_designed_voice_blocking(&final_name, &desc, &text, seed, &wav)
        {
            Ok(id) => {
                let now = hanstat::android_lan_core::tombstones::now_unix_ms();
                let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
                    ts.record_voice_added_manual(&id, now)
                });
                self.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
                self.tts.config.source = crate::tts_engine::TtsSource::Local;
                self.tts.config.local_designed = Some(id);
                self.tts.config.save();
                if self.modal_return.is_some() {
                    self.close_active_modal(None, cx);
                } else {
                    self.active_modal = Some(ActiveModal::Settings);
                    self.modal_epoch += 1;
                }
                self.trigger_dropbox_sync_soon(cx);
                self.push_toast(format!("Saved & selected voice “{final_name}”"), cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
    }

    pub fn delete_saved_local_voice(&mut self, id: String, cx: &mut Context<Self>) {
        match crate::tts_engine::delete_designed_voice_blocking(&id) {
            Ok(()) => {
                if self.tts.config.local_designed.as_deref() == Some(id.as_str()) {
                    self.tts.config.local_designed = None;
                    self.tts.config.save();
                }
                self.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
                self.trigger_dropbox_sync_soon(cx);
                self.push_toast("Deleted custom voice", cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
    }

    pub fn import_local_voices_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Import voices")
                .add_filter("夜读 voice", &["voice"])
                .pick_files()
                .await;
            let Some(handles) = picked else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            if paths.is_empty() {
                return;
            }
            let summary = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::import_designed_voices_blocking(&paths) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
                if !summary.imported.is_empty() {
                    app.trigger_dropbox_sync_soon(cx);
                }
                if let Some(msg) = crate::tts_engine::format_voice_import_toast(&summary) {
                    app.push_toast(msg, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn export_local_voice_dialog(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let default_name = crate::tts_engine::voice_export_filename(&name);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Export voice")
                .set_file_name(&default_name)
                .add_filter("夜读 voice", &["voice"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let (path, replace) =
                crate::tts_engine::normalize_voice_export_path(handle.path().to_path_buf());
            let file_label = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("voice.voice")
                .to_owned();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::export_designed_voice_blocking(&id, &path, replace)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Exported “{file_label}”"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub(super) fn refresh_chapter_audio(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let cfg = self.tts.config.clone();
        let id = open.id.clone();
        self.chapter_audio_scan = Some(cx.spawn(async move |this, cx| {
            let audio = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::chapters::scan(&open, &cfg) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.store.open_book.as_ref().is_some_and(|b| b.id == id) {
                    app.chapter_audio = Arc::new(audio);
                    cx.notify();
                }
            });
        }));
    }

    pub fn pick_tts_chapters(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let choices = crate::tts_engine::chapters::choices(open);
        self.sync_tts_slot_for_book(open.lang, cx);
        if let Some(active) = choices.iter().position(|c| c.checked) {
            self.nested_list_scroll("tts-chapters")
                .scroll_to_item(active, gpui::ScrollStrategy::Center);
        }
        self.tts_picker = Some(choices);
        self.refresh_chapter_audio(cx);
        cx.notify();
    }

    pub fn pregenerate_selected(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let Some(mut selected) = self.tts_picker.take() else {
            return;
        };
        selected.retain(|c| c.checked);
        if selected.is_empty() {
            return;
        }
        self.tts.start_batch_pregenerate(open, selected);
        self.push_toast("Pre-generating selected audio in background…", cx);
    }

    pub fn sync_tts_slot_for_book(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let target = match lang {
            Lang::Ko => crate::tts_engine::VoiceLangSlot::Korean,
            Lang::Ja => crate::tts_engine::VoiceLangSlot::Japanese,
            Lang::En => crate::tts_engine::VoiceLangSlot::English,
            Lang::De => crate::tts_engine::VoiceLangSlot::German,
            Lang::Fr => crate::tts_engine::VoiceLangSlot::French,
            Lang::Es => crate::tts_engine::VoiceLangSlot::Spanish,
            Lang::Id => crate::tts_engine::VoiceLangSlot::Indonesian,
            Lang::Zh => match self.tts.config.active_slot {
                crate::tts_engine::VoiceLangSlot::Simplified
                | crate::tts_engine::VoiceLangSlot::Traditional => self.tts.config.active_slot,
                _ => crate::tts_engine::VoiceLangSlot::Simplified,
            },
        };
        if self.tts.config.active_slot != target {
            self.tts.config.switch_slot(target);
            self.tts_pause_for_popup = self.tts.config.pause_for_popup;
            self.azure_live_voices.clear();
            let next_instruct = self.tts.config.local_instruct.clone();
            self.local_instruct_input.update(cx, |inp, cx| {
                inp.set_value(next_instruct);
                cx.notify();
            });
        }
    }
}
