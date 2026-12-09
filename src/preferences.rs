use crate::icons::{self, ARROW_COUNTER_CLOCKWISE, INFO, X};
use crate::navigation::{self, Preferences};
use crate::shortcuts::{self, Action, ReaderAction, ReaderShortcuts, Shortcuts};
use crate::{
    App, ShortcutTarget, UpdatePhase, fmt_int, mascot, open_with_system, palette, plural, reader,
    reading_stats, startup, whats_new,
};
use eframe::egui::{self, RichText};
use hanstat::segment::SegmenterKind;
use hanstat::{plan, settings, style, update};

impl App {
    /// The Settings window, opened with ⚙ at the right of the toolbar.
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_window;
        let max_inner = palette::popup_max_inner(ctx, palette::popup_bounds(ctx));
        palette::popup_window(ctx, "Settings")
            .id(egui::Id::unique("settings-window"))
            .open(&mut open)
            .scroll(false)
            .default_width(930.0_f32.min(max_inner.x))
            .min_width(palette::text_min_width(ctx, 480.0, max_inner.x))
            .default_height((max_inner.y * 0.85).min(680.0))
            .show(ctx, |ui| {
                navigation::category(ui, &mut self.preferences, Preferences::PAGES);
                if self.preferences != Preferences::Shortcuts {
                    self.shortcut_capture = None;
                }
                egui::ScrollArea::both()
                    .auto_shrink(false)
                    .id_salt(self.preferences)
                    .show(ui, |ui| self.preference_page(ui, ctx));
            });
        self.settings_window &= open;
        if let Some(mut pairing) = self.android_lan.take()
            && self.settings_window
            && pairing.show(self, ctx)
        {
            self.android_lan = Some(pairing);
        }
        crate::android_sync_preview::show(ctx);
    }

    fn preference_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.preferences {
            Preferences::Appearance => self.appearance_preferences(ui, ctx),
            Preferences::Analysis => self.analysis_preferences(ui, ctx),
            Preferences::Reading => self.reading_preferences(ui, ctx),
            Preferences::Path => self.path_preferences(ui),
            Preferences::Dictionary => {
                ui.heading("Popup dictionary");
                ui.label(
                        RichText::new(
                            "Works everywhere in the app and reader: hold the lookup key over any word (or rest the pointer with no key).",
                        )
                        .weak()
                        .small(),
                    );
                self.app_dict.settings_section_ui(ui, self.reader.is_some());
            }
            Preferences::Shortcuts => self.shortcuts_ui(ui),
            Preferences::Storage => self.storage_page(ui),
            Preferences::About => self.about_page(ui, ctx),
            Preferences::Method => {
                ui.heading("How analysis works");
                for line in METHOD {
                    ui.label(format!("• {line}"));
                }
            }
            Preferences::Reader | Preferences::Audio => {
                let audio = self.preferences == Preferences::Audio;
                if let Some(r) = &mut self.reader {
                    r.preferences_ui(ui, audio);
                } else if let Err(err) = self
                    .reader_preferences
                    .get_or_insert_with(|| reader::Preferences::new(ctx))
                    .show(ui, audio)
                {
                    self.set_error("reader", err);
                }
            }
            Preferences::System => self.system_preferences(ui, ctx),
        }
    }

    fn appearance_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong("Appearance");
        ui.horizontal(|ui| {
            ui.label("Theme");
            let mut theme = self.settings.theme;
            for (t, label) in [
                (settings::Theme::System, "System"),
                (settings::Theme::Light, "Light"),
                (settings::Theme::Dark, "Dark"),
            ] {
                ui.selectable_value(&mut theme, t, label);
            }
            if theme != self.settings.theme {
                self.set_theme(ctx, theme);
            }
        });
        ui.horizontal(|ui| {
            ui.label("UI font size");
            let now = self.settings.text_scale();
            let mut percent = (self.ui_text_draft.unwrap_or(now) * 100.0).round();
            let (lo, hi) = (*settings::UI_TEXT.start(), *settings::UI_TEXT.end());
            // Applied on release: the slider would move under the pointer.
            let slider = egui::Slider::new(&mut percent, lo * 100.0..=hi * 100.0)
                .step_by(5.0)
                .fixed_decimals(0)
                .suffix("%")
                .update_while_editing(false);
            let mut changed = ui.add(slider).changed();
            if ui
                .add_enabled(percent != 100.0, egui::Button::new("Reset"))
                .clicked()
            {
                percent = 100.0;
                changed = true;
            }
            if changed {
                self.ui_text_draft = Some(percent / 100.0);
                ui.ctx().request_repaint();
            }
        });
        ui.label(
            RichText::new(
                "Text only: icons, covers and pictures keep their size. \
                     Book text in the reader has its own size, under Aa.",
            )
            .weak()
            .small(),
        );
        ui.separator();
        ui.collapsing("Mascot", |ui| {
            ui.horizontal(|ui| {
                let mut changed = ui
                    .checkbox(&mut self.settings.mascot, "Show the mascot")
                    .on_hover_text("Click for some encouragement; drag where you like")
                    .changed();
                if changed && !self.settings.mascot {
                    self.mascot.hush();
                }
                if ui
                    .add_enabled(
                        self.settings.mascot && self.settings.mascot_pos.is_some(),
                        egui::Button::new("Back to the corner"),
                    )
                    .clicked()
                {
                    self.settings.mascot_pos = None;
                    changed = true;
                }
                if ui
                    .button("Custom lines")
                    .on_hover_text("Lines of your own, said by an Azure or local voice, for the mascots you choose")
                    .clicked()
                {
                    self.mascot_lines.open(self.settings.mascot_design);
                }
                if changed && let Err(e) = self.settings.save() {
                    self.set_error("settings", e);
                }
            });
            ui.add_enabled_ui(self.settings.mascot, |ui| {
                let mut design = self.settings.mascot_design;
                if self.mascot.picker(ui, &mut design) {
                    self.settings.mascot_design = design;
                    self.mascot.hush();
                    if let Err(e) = self.settings.save() {
                        self.set_error("settings", e);
                    }
                    ui.ctx().request_repaint();
                }
            });
            ui.add_enabled_ui(self.settings.mascot, |ui| {
                ui.horizontal(|ui| {
                    let mut save = ui
                        .checkbox(&mut self.settings.mascot_shuffle, "Switch at random")
                        .on_hover_text("Shows another of the mascots now and then, picked at random from all of them")
                        .changed();
                    ui.add_enabled_ui(self.settings.mascot_shuffle, |ui| {
                        let every = self.settings.mascot_shuffle_every;
                        let mut step = settings::shuffle_step(every);
                        ui.spacing_mut().slider_width = 220.0;
                        let r = ui
                            .add(
                                egui::Slider::new(&mut step, 0..=settings::SHUFFLE_STEPS - 1)
                                    .show_value(false),
                            )
                            .on_hover_text("How often: from only when the app starts (left) to every minute (right)");
                        if r.changed() {
                            self.settings.mascot_shuffle_every = settings::shuffle_minutes(step);
                            save = true;
                        }
                        ui.label(match self.settings.mascot_shuffle_every {
                            0 => "Only on app start".to_owned(),
                            1 => "Every minute".to_owned(),
                            m if m % 60 == 0 && m >= 120 => format!("Every {} hours", m / 60),
                            m => format!("Every {m} minutes"),
                        });
                    });
                    if save {
                        self.settings_unsaved = true;
                        ui.ctx().request_repaint();
                    }
                });
            });
            if ui
                .add_enabled(
                    self.settings.mascot,
                    egui::Checkbox::new(&mut self.settings.mascot_in_reader, "Keep in the reader too"),
                )
                .on_hover_text("Otherwise the mascot only comes out there to celebrate when today's reading goal is met")
                .changed()
                && let Err(e) = self.settings.save()
            {
                self.set_error("settings", e);
            }
            ui.add_enabled_ui(self.settings.mascot, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Night starts at");
                    let mut start = self.settings.night_start();
                    let edit = egui::DragValue::new(&mut start)
                        .range(0..=settings::DAY_MINUTES - 1)
                        .speed(1.0)
                        .update_while_editing(false)
                        .custom_formatter(|m, _| mascot::clock_text(m))
                        .custom_parser(mascot::parse_clock);
                    if ui
                        .add(edit)
                        .on_hover_text("Night mode (reading by fireflies) starts at this time. Drag, or click to type.")
                        .changed()
                    {
                        self.settings.mascot_night = start;
                        self.settings_unsaved = true;
                        ui.ctx().request_repaint();
                    }
                    ui.add_space(12.0);
                    ui.label("Night ends at");
                    let mut end = self.settings.night_end();
                    let end_edit = egui::DragValue::new(&mut end)
                        .range(0..=settings::DAY_MINUTES - 1)
                        .speed(1.0)
                        .update_while_editing(false)
                        .custom_formatter(|m, _| mascot::clock_text(m))
                        .custom_parser(mascot::parse_clock);
                    if ui
                        .add(end_edit)
                        .on_hover_text("Night mode ends at this time. Drag, or click to type.")
                        .changed()
                    {
                        self.settings.mascot_night_end = end;
                        self.settings_unsaved = true;
                        ui.ctx().request_repaint();
                    }
                });
            });
            });
    }

    fn analysis_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Default segmenter for new analyses");
            egui::ComboBox::from_id_salt("default-segmenter")
                .selected_text(self.default_segmenter.label())
                .show_ui(ui, |ui| {
                    for k in SegmenterKind::ALL {
                        ui.selectable_value(&mut self.default_segmenter, k, k.label())
                            .on_hover_text(k.description());
                    }
                });
        });
        ui.separator();
        ui.strong("Counting rules");
        if ui
            .checkbox(
                &mut self.settings.skip_hapax,
                "Leave out words that occur only once",
            )
            .changed()
        {
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            // The open book now; the reading path and Library statistics
            // rebuild on their own (their key has the setting), and the
            // other books' rows are updated in the background.
            self.refresh_anki_coverage(ctx);
        }
        ui.label(
                RichText::new(
                    "This applies to known and unknown word counts, difficulty, Reading path and Library vocabulary statistics. \
                     A book's total and unique word counts and its Overview coverage table include every word.",
                )
                .weak()
                .small(),
            );
        ui.add_space(6.0);
        let llm_seg_supported = hanstat::seg_llm::supported();
        let mut llm_seg = self.settings.llm_segmentation;
        ui.add_enabled(
                llm_seg_supported,
                egui::Checkbox::new(&mut llm_seg, "Refine word segmentation with a local AI model"),
            )
            .on_disabled_hover_text(
                "llama.cpp, which runs the model, has no build for this platform (only Windows x64, macOS on Apple silicon and Linux x86-64).",
            );
        if llm_seg != self.settings.llm_segmentation {
            self.settings.llm_segmentation = llm_seg;
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            self.rerun(ctx, false);
        }
        let now_seg = ui.input(|i| i.time);
        let seg_dl_id = egui::Id::unique("settings_seg_llm_dl_size");
        let seg_dl = match ui.ctx().data(|d| d.get_temp::<(f64, u64)>(seg_dl_id)) {
            Some((t, v)) if now_seg - t < 2.0 => v,
            _ => {
                let v = hanstat::seg_llm::download_size();
                ui.ctx()
                    .data_mut(|d| d.insert_temp(seg_dl_id, (now_seg, v)));
                v
            }
        };
        let seg_note = if seg_dl > 0 {
            format!(
                "Confirms book-specific names before segmenting and splits leftover non-dictionary fragments or glued phrases afterwards; results are cached per book. \
                     First use downloads llama.cpp and Qwen3.5-4B ({:.1} GB, shared with Writing style). Runs on your GPU if available (~5–15 seconds per book), otherwise slower on CPU.",
                seg_dl as f64 / 1e9
            )
        } else {
            "Confirms book-specific names before segmenting and splits leftover non-dictionary fragments or glued phrases afterwards; results are cached per book. \
                 Uses the same local Qwen3.5-4B model as Writing style (already downloaded; ~5–15 seconds per book on GPU)."
                    .to_owned()
        };
        ui.label(RichText::new(seg_note).weak().small());
        self.style_preferences(ui);
    }

    fn reading_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.goal_settings(ui, ctx);
        ui.separator();
        ui.strong("Reading speed");
        let measured = reading_stats::measured_now();
        let ko_measured = reading_stats::measured_now_of(true);
        egui::Grid::new("speeds")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                let s = &mut self.settings;
                let mut changed = speed_row(
                    ui,
                    "Chinese",
                    "chars",
                    "Chinese characters",
                    &mut s.cpm,
                    &mut s.cpm_by_hand,
                    measured,
                );
                changed |= speed_row(
                    ui,
                    "Korean",
                    "syllables",
                    "Hangul syllables",
                    &mut s.ko_cpm,
                    &mut s.ko_cpm_by_hand,
                    ko_measured,
                );
                if changed {
                    self.settings_unsaved = true;
                }
            });
        ui.label(
                RichText::new(
                    "For the reading times in the Library and on each book's Overview, where a book's speed can be changed on its own to try another, and for the time left in the reader.",
                )
                .weak()
                .small(),
            );
        let mut speed_audio = reading_stats::with(|s| s.settings.speed_audio);
        if ui
            .checkbox(&mut speed_audio, "Include read aloud in reading speed")
            .changed()
        {
            reading_stats::update_meta(|s| s.settings.speed_audio = speed_audio);
            if let Err(e) = reading_stats::save() {
                self.set_error("reading stats", e);
            }
        }
        ui.label(
                RichText::new(
                    "Each sentence read aloud to its end adds its characters and the length of its audio, \
                     at the playback speed you chose; pauses and stopping part way don't count. \
                     Every speed figure uses it: the measured speed above, the speed in each book, \
                     the reader's stats and Library Stats. Sentences are kept whether or not this is on.",
                )
                .weak()
                .small(),
            );
        ui.separator();
        ui.strong("Reading stats");
        let mut listening = reading_stats::with(|s| s.settings.goal_listening);
        if ui
            .checkbox(
                &mut listening,
                "Count listening (read aloud) as reading time",
            )
            .changed()
        {
            reading_stats::update_meta(|s| s.settings.goal_listening = listening);
            if let Err(e) = reading_stats::save() {
                self.set_error("reading stats", e);
            }
        }
        ui.label(
                RichText::new(
                    "Time and characters while read aloud plays count as reading everywhere: totals, charts, \
                     days read, the daily goal and both streaks, in the reader, on Home and in the Library. \
                     Reading speed has its own switch, under Reading speed.",
                )
                .weak()
                .small(),
            );
        ui.separator();
        ui.strong("Data management");
        let any = reading_stats::with(|s| !s.books.is_empty());
        if ui
            .add_enabled(
                any && self.reader.is_none(),
                egui::Button::new("Reset all reading stats…"),
            )
            .on_hover_text("Every book's reading time, characters, days and sessions")
            .on_disabled_hover_text(if self.reader.is_some() {
                "Close the reader before resetting reading history."
            } else {
                "No reading history yet."
            })
            .clicked()
        {
            self.reset_stats = true;
        }
    }

    fn path_preferences(&mut self, ui: &mut egui::Ui) {
        self.learning_defaults(ui);
        if !self.settings.duchinese.enabled {
            return;
        }
        ui.separator();
        ui.strong("Reading path");
        ui.horizontal_wrapped(|ui| {
            ui.label("Exclude DuChinese content");
            let out = &mut self.plan.settings.duchinese_out;
            let mut changed = false;
            for (v, label, hover) in [
                (
                    plan::DuChineseOut::Nothing,
                    "Nothing",
                    "Every DuChinese import is on the path",
                ),
                (
                    plan::DuChineseOut::Articles,
                    "Articles",
                    "Single articles stay off the path; stories and courses are on it",
                ),
                (
                    plan::DuChineseOut::All,
                    "Everything",
                    "No DuChinese import is on the path",
                ),
            ] {
                changed |= ui.radio_value(out, v, label).on_hover_text(hover).changed();
            }
            if changed && let Err(e) = self.plan.settings.save() {
                self.plan.error = Some(e);
            }
        });
        ui.label(
                RichText::new(
                    "Excluded books stay in the Library and its statistics. You can still read them and mark them as read.",
                )
                .weak()
                .small(),
            );
    }

    fn style_preferences(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Writing style analysis");
        let supported = style::supported();
        let mut on = self.settings.writing_style;
        ui.add_enabled(
                supported,
                egui::Checkbox::new(&mut on, "Rate writing style with a local AI model"),
            )
            .on_disabled_hover_text(
                "llama.cpp, which runs the model, has no build for this platform (only Windows x64, macOS on Apple silicon and Linux x86-64).",
            );
        if on != self.settings.writing_style {
            self.settings.writing_style = on;
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            if !on {
                self.style.stop();
            }
        }
        ui.label(
                RichText::new(
                    "Rates how hard a book's prose is to read when you know its words \
                     (sentence structure, written and classical register, rhetoric and description, what you must infer) \
                     from four samples, shown as a percentage of the rated books in your Library (50% is their median) and a word: plain, typical, literary or very literary. \
                     It counts toward each book's difficulty, with the words you know, and toward the reading path.",
                )
                .weak()
                .small(),
            );
        let now_t = ui.input(|i| i.time);
        let dl_id = egui::Id::unique("settings_style_dl_size");
        let dl = match ui.ctx().data(|d| d.get_temp::<(f64, u64)>(dl_id)) {
            Some((t, v)) if now_t - t < 2.0 => v,
            _ => {
                let v = style::download_size();
                ui.ctx().data_mut(|d| d.insert_temp(dl_id, (now_t, v)));
                v
            }
        };
        if dl > 0 {
            ui.label(
                    RichText::new(format!(
                        "First use downloads llama.cpp and the Qwen3.5-4B model ({:.1} GB). They run on this computer, \
                         on the GPU if it has one (about 5 seconds a book with 4 GB or more of graphics memory; \
                         less memory puts part of the model on the CPU, which is slower), otherwise on the CPU (much longer). \
                         While rating they need about 4.5 GB of free memory; the books never leave the computer.",
                        dl as f64 / 1e9
                    ))
                    .weak()
                    .small(),
                );
        }
        // Only with Writing style on; the System section below shows either way.
        if self.style_on() {
            let hover = format!(
                "Weight sets how much writing style affects difficulty and your reading path. For each point above the typical \
                     style rating ({:.2}), subtract this many percentage points from vocabulary coverage. For easier prose, add them. \
                     Set the weight to 0 to show the rating without adjusting difficulty. The default ({}) is an estimate. \
                     See {INFO} on the Difficulty tile for the rating, from 1 (plain) to 9 (almost classical Chinese).",
                style::TYPICAL,
                style::DEFAULT_WEIGHT
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Weight")
                    .on_hover_text(icons::rich(ui, hover.as_str()));
                let mut weight = self
                    .style_weight_draft
                    .unwrap_or(self.settings.style_weight);
                if ui
                    .add(
                        egui::DragValue::new(&mut weight)
                            .range(0.0..=10.0)
                            .speed(0.05)
                            .max_decimals(1)
                            .suffix(" % known per point of the model's rating"),
                    )
                    .on_hover_text(icons::rich(ui, hover.as_str()))
                    .changed()
                {
                    self.style_weight_draft = Some(weight);
                    ui.ctx().request_repaint();
                }
            });
            ui.separator();
            for (korean, name) in [(false, "Chinese"), (true, "Korean")] {
                let books = self.history.rows(korean);
                let rated = books
                    .iter()
                    .filter(|e| self.style.store.get_for(&e.id, korean).is_some())
                    .count();
                ui.label(format!(
                    "{name} books rated · {} of {}",
                    fmt_int(rated as u64),
                    fmt_int(books.len() as u64)
                ));
            }
            if let Some(place) = self.style.rater.as_ref().and_then(|r| r.placement()) {
                ui.label(RichText::new(format!("The model runs with {place}.")).weak())
                        .on_hover_text(
                            "llama.cpp puts as many of the model's layers on the graphics card as its free memory holds, \
                             keeping 1 GB for 夜读's window and the desktop, and runs the rest on the CPU. \
                             More on the card is faster; the ratings are the same either way.",
                        );
            }
            if let Some(style::Phase::WaitingForMemory(why)) =
                self.style.rater.as_ref().map(|r| r.phase())
            {
                ui.colored_label(
                    palette::warn(),
                    format!("Waiting for free memory: {why}. Closing other programs helps."),
                );
            }
            if let Some(mode) = self
                .style
                .rater
                .as_ref()
                .map(|r| r.mode())
                .filter(|&m| m != style::Mode::Gpu)
            {
                ui.label(
                    RichText::new(format!(
                        "llama.cpp runs {}: it crashed with faster settings on this computer.",
                        mode.describe()
                    ))
                    .weak(),
                )
                .on_hover_text(
                    "Kept until llama.cpp is updated. The log has the crash. \
                         Seen with AMD's Vulkan driver on an RX 7600 XT.",
                );
            }
            let skipped: Vec<String> = self
                .history
                .all()
                .filter_map(|e| {
                    self.style
                        .skipped
                        .get(&e.id)
                        .map(|w| format!("{}: {w}", e.title))
                })
                .collect();
            if !skipped.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{} could not be rated.",
                        plural(skipped.len() as u64, "book")
                    ))
                    .weak(),
                )
                .on_hover_text(skipped.join("\n"));
            }
            let phase = self.style.rater.as_ref().map(|r| r.phase());
            let failed = matches!(
                phase,
                Some(style::Phase::Failed(_) | style::Phase::Paused(_))
            );
            if let Some(style::Phase::Failed(e) | style::Phase::Paused(e)) = &phase {
                ui.colored_label(palette::warn(), e);
            }
            let unrated = self
                .history
                .all()
                .filter(|e| {
                    self.style
                        .store
                        .get_for(&e.id, e.stats.language.is_korean())
                        .is_none()
                })
                .count();
            // Busy: the books without a rating are already waiting their turn.
            // (Downloading or starting counts too: stopping then would wait for it.)
            let busy =
                !failed
                    && self.style.rater.as_ref().is_some_and(|r| {
                        r.pending() > 0 || !matches!(phase, Some(style::Phase::Idle))
                    });
            let mut again = false;
            ui.horizontal(|ui| {
                again = ui
                    .add_enabled(
                        unrated > 0 && !busy,
                        egui::Button::new(if unrated == 0 {
                            "Rate unrated books".to_owned()
                        } else {
                            format!("Rate {} without a rating", plural(unrated as u64, "book"))
                        }),
                    )
                    .on_hover_text(
                        "Start the rater afresh, with a new log, and try every book in the Library \
                             that has no rating yet, those that failed included.",
                    )
                    .on_disabled_hover_text(if self.history.all().next().is_none() {
                        "Add a book to the Library first."
                    } else if busy {
                        "Still rating: the books without a rating are waiting their turn."
                    } else {
                        "Every book in the Library is rated."
                    })
                    .clicked();
                let log = style::Log::path();
                let log_id = egui::Id::unique("settings_style_log_exists");
                let log_exists = match ui.ctx().data(|d| d.get_temp::<(f64, bool)>(log_id)) {
                    Some((t, v)) if now_t - t < 2.0 => v,
                    _ => {
                        let v = log.is_file();
                        ui.ctx().data_mut(|d| d.insert_temp(log_id, (now_t, v)));
                        v
                    }
                };
                if log_exists
                    && ui
                        .button("Open the log")
                        .on_hover_text(format!(
                            "What the rater did in its last run, and why a book failed: {}",
                            log.display()
                        ))
                        .clicked()
                    && let Err(e) = open_with_system(&log)
                {
                    self.style.error = Some(e);
                }
            });
            if again {
                self.style.stop();
                self.style.error = None;
            }
            if let Some(e) = &self.style.error {
                ui.colored_label(palette::warn(), e);
            }
        }
    }

    fn system_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let now_t = ui.input(|i| i.time);
        ui.strong("System");
        let open_pair = if let Some(mut lan_mgr) = self.android_lan_manager.take() {
            let clicked = lan_mgr.settings_ui(ui, self, ctx);
            self.android_lan_manager = Some(lan_mgr);
            clicked
        } else {
            false
        };
        if open_pair {
            if crate::android_sync_preview::enabled() {
                crate::android_sync_preview::open(ctx);
            } else {
                self.android_lan = Some(crate::android_lan::Dialog::new(self));
            }
        }
        if let Some(mut dropbox_mgr) = self.dropbox_manager.take() {
            dropbox_mgr.settings_ui(ui, self, ctx);
            self.dropbox_manager = Some(dropbox_mgr);
        }
        if ui
            .checkbox(&mut self.settings.duchinese.enabled, "Enable DuChinese")
            .on_hover_text("Browse and import DuChinese books and receive chapter updates")
            .changed()
        {
            if !self.settings.duchinese.enabled {
                self.du_stop();
            }
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            ctx.request_repaint();
        }
        if ui
            .checkbox(&mut self.settings.vsync, "Vertical sync (vsync)")
            .on_hover_text(
                "Pace redraws to the screen refresh rate without tearing. Off, animations \
                     draw as fast as the GPU can, which can make it whine. Applies after a \
                     restart.",
            )
            .changed()
            && let Err(e) = self.settings.save()
        {
            self.set_error("settings", e);
        }
        // The running renderer differs (a fallback always waits for vsync).
        if !self.graphics.backend.is_empty()
            && self.graphics.fallback.is_none()
            && self.settings.vsync != self.graphics.vsync
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Applies after a restart.").weak());
                if ui.button("Restart now").clicked() {
                    self.restart(ctx);
                }
            });
        }
        egui::Grid::new("settings_system")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Version").weak());
                ui.label(update::version_string());
                ui.end_row();

                ui.label(RichText::new("System").weak());
                ui.label(startup::system_label());
                ui.end_row();

                if !self.graphics.backend.is_empty() {
                    ui.label(RichText::new("Backend").weak());
                    let text = match &self.graphics.fallback {
                        Some(fb) => format!("{} (fallback: {fb})", self.graphics.backend),
                        None => self.graphics.backend.clone(),
                    };
                    let resp = ui.label(text);
                    if !self.graphics.prior_failures.is_empty() {
                        resp.on_hover_text(format!(
                            "Earlier graphics attempts failed:\n{}",
                            self.graphics.prior_failures.join("\n")
                        ));
                    }
                    ui.end_row();
                }

                if !self.graphics.adapter.is_empty() {
                    ui.label(RichText::new("Graphics").weak());
                    let gpu = if self.graphics.device_type.is_empty() {
                        self.graphics.adapter.clone()
                    } else {
                        format!("{} ({})", self.graphics.adapter, self.graphics.device_type)
                    };
                    ui.label(gpu);
                    ui.end_row();
                }

                if !self.graphics.driver.is_empty() {
                    ui.label(RichText::new("Driver").weak());
                    ui.label(&self.graphics.driver);
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            if ui
                .button("Copy info")
                .on_hover_text("Copy version, system and graphics details for troubleshooting.")
                .clicked()
            {
                ctx.copy_text(self.graphics.summary());
                self.toast = Some(("Copied system info".into(), now_t + 3.0));
            }
            let crash_log = startup::crash_log_path();
            let crash_id = egui::Id::unique("settings_crash_log_exists");
            let crash_exists = match ui.ctx().data(|d| d.get_temp::<(f64, bool)>(crash_id)) {
                Some((t, v)) if now_t - t < 2.0 => v,
                _ => {
                    let v = crash_log.is_file();
                    ui.ctx().data_mut(|d| d.insert_temp(crash_id, (now_t, v)));
                    v
                }
            };
            if crash_exists
                && ui
                    .button("Open crash log")
                    .on_hover_text(crash_log.display().to_string())
                    .clicked()
                && let Err(e) = open_with_system(&crash_log)
            {
                self.set_error("system", e);
            }
        });
    }

    /// The Keyboard shortcuts section of the Settings window.
    fn shortcuts_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.heading("Keyboard shortcuts");
        ui.scope(|ui| {
                ui.label(
                    RichText::new(
                        "Click a shortcut, then press the new keys (Esc keeps the old ones). \
                         Keys without Ctrl or Alt do nothing while you type in a text box.",
                    )
                    .weak()
                    .small(),
                );
                if let Some(n) = &self.shortcut_note {
                    ui.colored_label(palette::warn(), n);
                }
                ui.add_space(4.0);
                ui.strong("Reader");
                egui::Grid::new("reader-shortcut-grid")
                    .num_columns(3)
                    .spacing([12.0, 4.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for a in ReaderAction::ALL {
                            let r = ui.label(a.label());
                            if let Some(h) = a.hover() {
                                r.on_hover_text(h);
                            }
                            let keys: Vec<_> = self.reader_shortcuts.get(a).to_vec();
                            let adding =
                                self.shortcut_capture == Some(ShortcutTarget::Reader(a, None));
                            // One row, not `horizontal_wrapped`: a Grid's middle
                            // column only offers last frame's width, so wrapping
                            // shrinks it to one chip per line and the row heights
                            // never settle (overlapping, clipped chips).
                            ui.horizontal(|ui| {
                                if keys.is_empty() && !adding {
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("none").weak())
                                                .min_size(egui::vec2(72.0, 0.0)),
                                        )
                                        .on_hover_text("Add shortcut")
                                        .clicked()
                                    {
                                        self.shortcut_capture =
                                            Some(ShortcutTarget::Reader(a, None));
                                        self.shortcut_note = None;
                                    }
                                } else {
                                    for (idx, k) in keys.iter().enumerate() {
                                        let capturing = self.shortcut_capture
                                            == Some(ShortcutTarget::Reader(a, Some(idx)));
                                        let text = if capturing {
                                            RichText::new("Press keys…").italics()
                                        } else {
                                            RichText::new(shortcuts::display(&ctx, *k))
                                        };
                                        let btn = ui
                                            .add(egui::Button::new(text).selected(capturing))
                                            .on_hover_text(if capturing {
                                                "Press the new keys; Esc keeps the old ones"
                                            } else {
                                                "Click to change; right-click to remove"
                                            });
                                        if btn.clicked() {
                                            self.shortcut_capture = if capturing {
                                                None
                                            } else {
                                                Some(ShortcutTarget::Reader(a, Some(idx)))
                                            };
                                            self.shortcut_note = None;
                                        } else if btn.secondary_clicked() {
                                            self.reader_shortcuts.remove_at(a, idx);
                                            self.shortcut_capture = None;
                                            self.shortcut_note = None;
                                            self.save_shortcuts();
                                        }
                                    }
                                    if adding {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Press keys…").italics(),
                                                )
                                                .selected(true),
                                            )
                                            .on_hover_text("Press keys to add; Esc cancels")
                                            .clicked()
                                        {
                                            self.shortcut_capture = None;
                                        }
                                    } else if ui
                                        .small_button("+")
                                        .on_hover_text("Add another shortcut for this action")
                                        .clicked()
                                    {
                                        self.shortcut_capture =
                                            Some(ShortcutTarget::Reader(a, None));
                                        self.shortcut_note = None;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !keys.is_empty(),
                                        egui::Button::new(icons::glyph(ui.ctx(), X, false)).small(),
                                    )
                                    .on_hover_text("Clear shortcuts")
                                    .clicked()
                                {
                                    self.reader_shortcuts.clear(a);
                                    self.shortcut_capture = None;
                                    self.shortcut_note = None;
                                    self.save_shortcuts();
                                }
                                if ui
                                    .add_enabled(
                                        !self.reader_shortcuts.is_default(a),
                                        egui::Button::new(icons::glyph(
                                            ui.ctx(),
                                            ARROW_COUNTER_CLOCKWISE,
                                            false,
                                        ))
                                        .small(),
                                    )
                                    .on_hover_text("Back to default")
                                    .clicked()
                                {
                                    let taken = self.reader_shortcuts.reset(a);
                                    self.shortcut_note = if taken.is_empty() {
                                        None
                                    } else {
                                        let names: Vec<_> =
                                            taken.into_iter().map(ReaderAction::label).collect();
                                        Some(format!(
                                            "Default keys were taken from {}.",
                                            names.join(", ")
                                        ))
                                    };
                                    self.shortcut_capture = None;
                                    self.save_shortcuts();
                                }
                            });
                            ui.end_row();
                        }
                    });
                let all_reader_default = ReaderAction::ALL
                    .into_iter()
                    .all(|a| self.reader_shortcuts.is_default(a));
                if ui
                    .add_enabled(
                        !all_reader_default,
                        egui::Button::new("Reset all reader shortcuts"),
                    )
                    .clicked()
                {
                    self.reader_shortcuts = ReaderShortcuts::default();
                    self.shortcut_capture = None;
                    self.shortcut_note = None;
                    self.save_shortcuts();
                }

                ui.add_space(8.0);
                ui.strong("App");
                egui::Grid::new("shortcut-grid")
                    .num_columns(3)
                    .spacing([12.0, 4.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for a in Action::ALL {
                            let r = ui.label(a.label());
                            if let Some(h) = a.hover() {
                                r.on_hover_text(h);
                            }
                            let capturing = self.shortcut_capture == Some(ShortcutTarget::App(a));
                            let text = if capturing {
                                RichText::new("Press keys…").italics()
                            } else {
                                match self.shortcuts.text(&ctx, a) {
                                    Some(k) => RichText::new(k),
                                    None => RichText::new("none").weak(),
                                }
                            };
                            if ui
                                .add(
                                    egui::Button::new(text)
                                        .selected(capturing)
                                        .min_size(egui::vec2(110.0, 0.0)),
                                )
                                .on_hover_text(if capturing {
                                    "Press the new keys; Esc keeps the old ones"
                                } else {
                                    "Change"
                                })
                                .clicked()
                            {
                                self.shortcut_capture = if capturing {
                                    None
                                } else {
                                    Some(ShortcutTarget::App(a))
                                };
                                self.shortcut_note = None;
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        self.shortcuts.get(a).is_some(),
                                        egui::Button::new(icons::glyph(ui.ctx(), X, false)).small(),
                                    )
                                    .on_hover_text("No keys")
                                    .clicked()
                                {
                                    self.shortcuts.set(a, None);
                                    self.shortcut_capture = None;
                                    self.shortcut_note = None;
                                    self.save_shortcuts();
                                }
                                if ui
                                    .add_enabled(
                                        !self.shortcuts.is_default(a),
                                        egui::Button::new(icons::glyph(
                                            ui.ctx(),
                                            ARROW_COUNTER_CLOCKWISE,
                                            false,
                                        ))
                                        .small(),
                                    )
                                    .on_hover_text("Back to the default")
                                    .clicked()
                                {
                                    let d = Shortcuts::default().get(a);
                                    self.shortcut_note = self.shortcuts.set(a, d).map(|b| {
                                        format!(
                                            "Its default keys were taken from “{}”, which now has none.",
                                            b.label()
                                        )
                                    });
                                    self.shortcut_capture = None;
                                    self.save_shortcuts();
                                }
                            });
                            ui.end_row();
                        }
                    });
                let all_default = Action::ALL.into_iter().all(|a| self.shortcuts.is_default(a));
                if ui
                    .add_enabled(!all_default, egui::Button::new("Reset all app shortcuts"))
                    .clicked()
                {
                    self.shortcuts = Shortcuts::default();
                    self.shortcut_capture = None;
                    self.shortcut_note = None;
                    self.save_shortcuts();
                }
                ui.label(
                    RichText::new(
                        "Fixed: in the Words tab, ↑ ↓ Page Up/Down Home End move the selection and Ctrl+C \
                         copies the selected word; Esc in a text box leaves it (in the Library's search, clears it).",
                    )
                    .weak()
                    .small(),
                );
            });
    }

    fn storage_page(&mut self, ui: &mut egui::Ui) {
        let mut clear_cache = false;
        let data_dir = hanstat::models::app_dir();
        if ui
            .button("Open data folder")
            .on_hover_text(data_dir.display().to_string())
            .clicked()
            && let Err(e) = open_with_system(&data_dir)
        {
            self.set_error("system", e);
        }
        ui.heading("Models");
        let now_t = ui.input(|i| i.time);
        let models_uid = egui::Id::unique("storage_downloaded_models");
        let models = match ui
            .ctx()
            .data(|d| d.get_temp::<(f64, Vec<&'static hanstat::models::Model>)>(models_uid))
        {
            Some((t, models)) if now_t - t < 2.0 => models,
            _ => {
                let models = hanstat::models::downloaded();
                ui.ctx()
                    .data_mut(|d| d.insert_temp(models_uid, (now_t, models.clone())));
                models
            }
        };
        if models.is_empty() {
            ui.label(RichText::new("No models downloaded yet.").weak());
        }
        let mut delete = None;
        for m in models {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("• {}", m.title));
                ui.hyperlink_to("source", m.homepage);
                let button = ui.add(egui::Button::new("Delete…").small());
                if palette::confirm_action(
                    &button,
                    format!(
                        "Delete {}?\n\nIt will be downloaded again if you use its feature.",
                        m.title
                    ),
                    "Delete",
                ) {
                    delete = Some(m);
                }
            });
            ui.label(RichText::new(format!("   {}", m.description)).weak());
            ui.label(RichText::new(format!("   Licence: {}", m.licence)).weak());
        }
        if let Some(m) = delete {
            if [
                hanstat::models::LLAMA_CPP.id,
                hanstat::models::STYLE_LLM.id,
                hanstat::models::TRANSLATION_LLM.id,
            ]
            .contains(&m.id)
            {
                hanstat::llm::shutdown();
            }
            if [
                hanstat::models::QWEN_TTS.id,
                hanstat::models::QWEN_TTS_MODEL.id,
                hanstat::models::QWEN_TTS_DESIGN.id,
            ]
            .contains(&m.id)
            {
                reader::unload_tts();
            }
            match m.delete() {
                Ok(()) => {
                    self.clear_error("models");
                    ui.ctx().data_mut(|d| {
                        d.remove_temp::<(f64, Vec<&'static hanstat::models::Model>)>(models_uid)
                    });
                }
                Err(e) => self.set_error("models", e),
            }
        }
        ui.label(
            RichText::new(format!(
                "   Cache: {}",
                hanstat::models::cache_root().display()
            ))
            .weak(),
        );
        ui.add_space(12.0);
        ui.heading("Saved analyses");
        match &self.cache {
            Some(cache) => {
                ui.label("• A saved analysis is used only if the text, the segmenter and its model, your names and known words and 夜读's analysis code are all unchanged. Including or excluding sections, Anki and vocabulary levels never need a new analysis.");
                // Read on view (every 2 s while shown), not kept: analyses are
                // saved after a book loads and by the CLI or other windows too.
                let uid = egui::Id::unique("storage_cache_usage");
                let ((n, bytes), (text_n, text_bytes)) = match ui
                    .ctx()
                    .data(|d| d.get_temp::<(f64, (usize, u64), (usize, u64))>(uid))
                {
                    Some((t, a, b)) if now_t - t < 2.0 => (a, b),
                    _ => {
                        let v = (cache.usage(), hanstat::book_cache::usage(cache));
                        ui.ctx().data_mut(|d| d.insert_temp(uid, (now_t, v.0, v.1)));
                        v
                    }
                };
                ui.horizontal_wrapped(|ui| {
                            ui.label(format!(
                                "• {} saved ({:.1} MB of at most {:.0} MB; the ones unused the longest are deleted first)",
                                fmt_int(n as u64),
                                bytes as f64 / 1e6,
                                hanstat::cache::MAX_BYTES as f64 / 1e6
                            ));
                            let button = ui
                                .add_enabled(
                                    n > 0 || text_n > 0,
                                    egui::Button::new("Clear analysis cache…").small(),
                                )
                                .on_hover_text("Books are analysed again the next time they are opened.");
                            if palette::confirm_action(&button, "Delete all saved analyses?", "Delete all") {
                                clear_cache = true;
                            }
                        });
                ui.label(format!(
                    "• Text taken out of {} EPUB files for quicker opening: {:.1} MB of at most {:.0} MB (cleared with the analyses)",
                    fmt_int(text_n as u64),
                    text_bytes as f64 / 1e6,
                    hanstat::book_cache::MAX_BYTES as f64 / 1e6
                ));
                ui.label(RichText::new(format!("   Folder: {}", cache.dir().display())).weak());
            }
            None => {
                ui.label("• Off (HANSTAT_NO_CACHE is set): every book is analysed afresh.");
            }
        }
        if clear_cache && let Some(cache) = self.cache.clone() {
            if let Err(e) = cache.clear().and(hanstat::book_cache::clear(&cache)) {
                self.set_error("cache", e);
            }
            ui.ctx().data_mut(|d| {
                d.remove_temp::<(f64, (usize, u64), (usize, u64))>(egui::Id::unique(
                    "storage_cache_usage",
                ))
            });
        }
    }

    fn about_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading(format!("夜读 {}", update::version_string()));
        ui.label("Licensed under MIT or Apache 2.0");
        if let Some(reason) = &self.updater.disabled {
            ui.label(RichText::new(reason).weak());
        } else {
            if ui
                        .checkbox(
                            &mut self.updater.settings.auto_update,
                            "Install updates automatically",
                        )
                        .on_hover_text("Check GitHub for a new release at startup and install it in the background. It runs after a restart.")
                        .changed()
                        && let Err(e) = self.updater.settings.save()
                    {
                        self.set_error("settings", e);
                    }
            let busy = self.updater.busy();
            if ui
                .add_enabled(!busy, egui::Button::new("Check for updates now"))
                .clicked()
            {
                self.updater.check(ctx, self.updater.settings.auto_update);
            }
            match self.updater.phase() {
                UpdatePhase::Idle => {}
                UpdatePhase::Checking => {
                    ui.horizontal(|ui| {
                        palette::spinner(ui);
                        ui.label("Checking…");
                    });
                }
                UpdatePhase::UpToDate => {
                    ui.label("夜读 is up to date.");
                }
                UpdatePhase::Available(rel) => {
                    ui.label(format!("{} is available.", rel.tag));
                }
                UpdatePhase::Downloading { tag, .. } => {
                    ui.label(format!("Downloading {tag}…"));
                }
                UpdatePhase::Installed(rel) => {
                    ui.label(format!("{} is installed; restart to use it.", rel.tag));
                }
                UpdatePhase::Failed(e) => {
                    ui.colored_label(palette::warn(), e);
                }
            }
        }
        ui.separator();
        if ui
            .button("Changelog")
            .on_hover_text("What changed in every release, newest first.")
            .clicked()
        {
            self.whats_new = Some(whats_new::WhatsNew::all());
        }
        ui.hyperlink_to("Releases on GitHub", update::RELEASES_PAGE);
    }
}

/// A row of Settings' reading speeds: `language`'s speed, measured in
/// the reader unless set by hand (the value set by hand also stands in
/// until one is measured), and a note on where it comes from. `unit`:
/// "chars"; `letters`: what is counted. True when changed.
fn speed_row(
    ui: &mut egui::Ui,
    language: &str,
    unit: &str,
    letters: &str,
    cpm: &mut f32,
    cpm_by_hand: &mut bool,
    measured: Option<f64>,
) -> bool {
    let mut changed = false;
    let suffix = format!(" {unit}/min");
    ui.label(language);
    ui.horizontal(|ui| {
        if *cpm_by_hand || measured.is_none() {
            changed |= ui
                .add(
                    egui::DragValue::new(cpm)
                        .range(1.0..=2000.0)
                        .speed(5.0)
                        .suffix(&suffix),
                )
                .on_hover_text(format!("{letters} per minute"))
                .changed();
        } else {
            let mut v = measured.unwrap_or_default().round() as f32;
            ui.add_enabled(false, egui::DragValue::new(&mut v).suffix(&suffix))
                .on_disabled_hover_text(format!(
                    "Measured in the reader: {} read ÷ minutes read over the last 30 days",
                    letters.to_lowercase()
                ));
        }
        changed |= ui
            .checkbox(cpm_by_hand, "Use manual reading speed")
            .on_hover_text(match measured {
                Some(v) => format!(
                    "Use a speed set here instead of the {v:.0} {unit}/min measured in the reader"
                ),
                None => "Use the speed set here even once your speed is measured in the reader"
                    .to_owned(),
            })
            .changed();
    });
    ui.end_row();
    ui.label("");
    let note = match (*cpm_by_hand, measured) {
        (false, Some(_)) => "Measured in the reader over the last 30 days".to_owned(),
        (false, None) => format!(
            "Until you've read {language} for 10 minutes in the reader; then measured there"
        ),
        (true, Some(v)) => format!("Set by hand (measured: {v:.0} {unit}/min)"),
        (true, None) => "Set by hand".to_owned(),
    };
    ui.label(RichText::new(note).weak().small());
    ui.end_row();
    changed
}

const METHOD: &[&str] = &[
    "Chinese character = a code point with Unicode Script=Han that is a letter (all CJK Unified Ideograph blocks incl. Extensions A–J and supplementary planes, compatibility ideographs, 〇, 々). Punctuation, radicals, Latin, digits, whitespace are never counted as Chinese characters.",
    "Text is NFC-normalised first: compatibility ideographs become their unified form, Kangxi radicals used as characters are folded, variation selectors are dropped (葛󠄀 and 葛 are one character), invisible characters (zero-width space, soft hyphen, BOM) are removed.",
    "EPUB: only documents in the spine are read, in reading order, each once. <head>, scripts, styles, ruby annotations (<rt>/<rp>), hidden elements and image alt text are excluded. Block elements and <br> end paragraphs; inline tags never split words. Line breaks in the HTML source between Chinese characters are removed, as browsers do.",
    "TXT: encoding from BOM, strict UTF-8 validation, UTF-16 statistics, then chardetng (GBK is read as GB18030). Each line is a paragraph unless the file is detected as hard-wrapped.",
    "Words: there is no single correct segmentation of Chinese; different standards (PKU, CTB, MSR, AS) disagree on 5–15% of boundaries, and unique-word counts can differ by 20–40% between segmenters. Only tokens containing Chinese characters are counted as Chinese words. Character counts, by contrast, are exact.",
    "Segmenters (SIGHAN 2005 F1): LTP perceptron (MSR 87.7, PKU 95.2) takes seconds per novel and is used for both scripts; jieba is fastest and least accurate (81–84). Auto is LTP.",
    "Proper names are the main source of segmentation errors. Add them from the Name suggestions tab (or the popup's person button) to count each as one word; your names apply to every segmenter and every book.",
    "Script folding for the segmenter only: Traditional text is folded to Simplified for LTP/jieba (character-level), matching the models' training script. The conversion is length-preserving and all counts and lists keep the original characters.",
    "Sentences end at 。！？!?… (runs count once) or the end of a paragraph; a sentence must contain a letter or digit.",
    "The Coverage table shows how many unique characters or words account for each percentage of the text. It starts with the most frequent and counts every repetition.",
    "Anki analysis reads a temporary copy of the collection, even when Anki is open. Analysis leaves the original unchanged. Adding notes from the popup uses AnkiConnect. A review card is mature at an interval of 21+ days and young below that, or, with \"Mature by FSRS stability\" on, at the chosen stability (cards without FSRS data keep the interval rule); learning and relearning cards are 'learning'. A note takes its best card's status in the selected decks, a word its best note's, and a character the best status of any known word containing it. A ticked field value with sentence punctuation is split into words with the book's segmenter and forced words, so its boundaries agree with the book's. Otherwise each run of Chinese characters is a word; runs longer than 4 characters (idioms, sayings) also count their segmented parts. Book words must match exactly (after optional Traditional→Simplified folding), so the segmenter's word boundaries matter.",
];
