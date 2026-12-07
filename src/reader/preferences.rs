//! Use the live reader when available, including its per-book voice overrides.
use super::*;

pub(crate) struct Preferences {
    settings: Settings,
    tts: tts::Tts,
    voice_slot: tts::VoiceSlot,
}

impl Preferences {
    pub(crate) fn new(ctx: &egui::Context) -> Self {
        Self {
            settings: Settings::load(),
            tts: tts::Tts::new(
                Arc::default(),
                Vec::new(),
                tts::VoiceSlot::Simplified,
                "",
                "",
                ctx,
            ),
            voice_slot: tts::VoiceSlot::Simplified,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, audio: bool) -> Result<(), String> {
        if audio {
            let before = self.settings.tts.for_language(self.voice_slot);
            let mut current = before.clone();
            self.tts.poll(&current);
            ui.heading("Read aloud");
            let mut selected = self.voice_slot;
            ui.horizontal(|ui| {
                ui.label("Language");
                ui.add_enabled_ui(self.tts.can_switch_language(), |ui| {
                    egui::ComboBox::from_id_salt("read-aloud-language")
                        .selected_text(selected.label())
                        .show_ui(ui, |ui| {
                            for slot in tts::VoiceSlot::ALL {
                                ui.selectable_value(&mut selected, slot, slot.label());
                            }
                        });
                });
            });
            if self.tts.preferences_ui(ui, &mut current, false) {
                let mut saved = Settings::load();
                saved.tts.update(self.voice_slot, &before, &current);
                saved.save()?;
                self.settings.tts = saved.tts;
            }
            if selected != self.voice_slot {
                self.voice_slot = selected;
                self.tts.set_voice_slot(selected);
                self.settings.tts = Settings::load().tts;
                ui.ctx().request_repaint();
            }
        } else if navigation_ui(ui, &mut self.settings, true) {
            // Reading positions can be reset from another window while this one is open.
            let mut saved = Settings::load();
            saved.mouse_wheel = self.settings.mouse_wheel;
            saved.click_margins = self.settings.click_margins;
            saved.bottom_bar = self.settings.bottom_bar;
            saved.save()?;
        }
        Ok(())
    }
}

impl Reader {
    pub(crate) fn preferences_ui(&mut self, ui: &mut egui::Ui, audio: bool) {
        let persist = self.should_persist();
        self.dirty |= if audio {
            ui.heading("Read aloud");
            ui.weak(tts::VoiceSlot::for_book(self.traditional, self.epub.korean).label());
            if self.imported_voice.is_some() {
                ui.weak("This book has an imported voice. Choosing another voice replaces that selection.");
            }
            self.tts.preferences_ui(ui, &mut self.tts_settings, true)
        } else {
            navigation_ui(ui, &mut self.settings, persist)
        };
    }
}

fn navigation_ui(ui: &mut egui::Ui, settings: &mut Settings, persist: bool) -> bool {
    let before = (
        settings.mouse_wheel,
        settings.click_margins,
        settings.bottom_bar,
    );
    ui.heading("Reader");
    ui.weak("Use Aa in the reader for fonts, layout and highlighting.");
    egui::Grid::new("reader-navigation")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label("Page turning");
            ui.vertical(|ui| {
                ui.checkbox(&mut settings.mouse_wheel, "Mouse wheel turns pages")
                    .on_hover_text("Scroll up/down to go back or forward a page (or VN slide)");
                ui.add_enabled(
                    settings.view_mode == vn::ViewMode::Pages,
                    egui::Checkbox::new(&mut settings.click_margins, "Click margins to turn pages"),
                )
                .on_hover_text("Click to the left or right of the pages to go back or forward")
                .on_disabled_hover_text(match settings.view_mode {
                    vn::ViewMode::Scroll => "Continuous scroll does not use margin clicks",
                    vn::ViewMode::VisualNovel => {
                        "Visual novel mode has its own Click to advance option in Aa"
                    }
                    vn::ViewMode::Pages => "",
                });
            });
            ui.end_row();
            ui.label("Bottom bar");
            let bb = &mut settings.bottom_bar;
            let before_bb = *bb;
            egui::Grid::new("reader-bottom-bar-grid")
                .num_columns(2)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    ui.checkbox(&mut bb.page_number, "Page number")
                        .on_hover_text("Show the page number or scroll progress in the header, or the slide number below");
                    ui.checkbox(&mut bb.goal_bar, "Daily goal bar")
                        .on_hover_text("A thin progress bar at the bottom of the page");
                    ui.end_row();
                    ui.checkbox(&mut bb.session_time, "Session time")
                        .on_hover_text("Time read (or listening / paused status) in this session");
                    ui.checkbox(&mut bb.chapter_time_left, "Chapter time left")
                        .on_hover_text("Estimated time left in the current chapter");
                    ui.end_row();
                    ui.checkbox(&mut bb.session_chars, "Session characters")
                        .on_hover_text("Chinese characters read in this session");
                    ui.checkbox(&mut bb.book_time_left, "Book time left")
                        .on_hover_text("Estimated time left in the entire book");
                    ui.end_row();
                    ui.checkbox(&mut bb.session_speed, "Reading speed")
                        .on_hover_text("Characters per minute in this session");
                    ui.checkbox(&mut bb.chapter_chars, "Chapter characters")
                        .on_hover_text(
                            "Chinese characters up to the end of this page, out of the chapter total",
                        );
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut bb.book_chars, "Book characters")
                        .on_hover_text(
                            "Chinese characters up to the end of this page, out of the book total",
                        );
                    ui.end_row();
                    ui.checkbox(&mut bb.chapter_percent, "Chapter read")
                        .on_hover_text("Percentage of the chapter read through the end of this page");
                    ui.checkbox(&mut bb.book_percent, "Book read")
                        .on_hover_text("Percentage of the book read through the end of this page");
                    ui.end_row();
                });
            let mut after_bb = *bb;
            after_bb.page_number = before_bb.page_number;
            // If user turns on a stats item while the legacy stats master switch was off,
            // turn the master switch back on so the item appears immediately.
            if after_bb != before_bb
                && after_bb.any_stats()
                && !crate::reading_stats::with(|s| s.settings.live_line)
            {
                crate::reading_stats::update_meta(|s| s.settings.live_line = true);
                if persist {
                    let _ = crate::reading_stats::save();
                }
            }
            ui.end_row();
        });
    before
        != (
            settings.mouse_wheel,
            settings.click_margins,
            settings.bottom_bar,
        )
}
