use crate::icons::{self, BOOK_OPEN, CARET_DOWN, CHECK, EXPORT, GEAR, INFO, LIGHTBULB};
use crate::navigation::{Preferences, Vocabulary};
use crate::shortcuts::{self, Action};
use crate::{
    AnkiFilter, App, Tab, Win, anki_filter_combo, chapter_lengths, difficulty_color, duru,
    file_stem, fmt_int, home, info_button, library_reading, library_stats, palette, plural,
    png_report, reader, reading_progress_badge, reading_stats, save, save_copy, sort_header,
    speed_input, status_text,
};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use hanstat::anki::{Difficulty, Status};
use hanstat::discover::Candidate;
use hanstat::extract::SectionKind;
use hanstat::script::Variant;
use hanstat::{analyze, anki, known, search, style};
use std::collections::HashSet;
use std::sync::Arc;

/// Columns of the Characters table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum CharCol {
    Rank,
    Char,
    Count,
    Percent,
    Cumulative,
    Status,
    CodePoint,
}

/// Columns of the Words table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum WordCol {
    Rank,
    Word,
    Count,
    Percent,
    Cumulative,
    Status,
    Length,
}

/// Columns of the Sections table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum SectionCol {
    Included,
    Index,
    Label,
    Kind,
    Chars,
    UniqueChars,
    NewChars,
    Words,
    UniqueWords,
    NewWords,
}

/// Columns of the Suggested words table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum SuggestCol {
    Selected,
    Word,
    Status,
    Occurrences,
    Wrong,
    Dependency,
    BoundaryFreedom,
    Note,
}

/// A table header: its title, the column it sorts by with whether that
/// starts largest first (`None`: it doesn't sort), and its hover text.
type SortHead<'a, C> = (&'a str, Option<(C, bool)>, &'a str);

/// What the rows of the Characters or Words table were made from.
#[derive(Clone, PartialEq)]
pub(super) struct RowsKey<C> {
    generation: u64,
    filter: String,
    known: AnkiFilter,
    sort: (C, bool),
}

impl App {
    pub(super) fn overview(&mut self, ui: &mut egui::Ui) {
        let rec = self
            .suggestions
            .as_ref()
            .map(|v| v.iter().filter(|c| c.recommended).count())
            .unwrap_or(0);
        if rec > 0 {
            let msg = format!(
                "{LIGHTBULB} {} cut wrongly in this book. Review them in Name suggestions.",
                if rec == 1 {
                    "1 likely name is".to_owned()
                } else {
                    format!("{} likely names are", fmt_int(rec as u64))
                }
            );
            if ui
                .link(icons::rich(ui, RichText::new(msg).color(palette::warn())))
                .clicked()
            {
                self.tab = Tab::Suggestions;
            }
            ui.add_space(4.0);
        }
        let r = self.report.as_ref().unwrap();
        let korean = r.segmenter.is_korean();
        let default_cpm = if korean { self.ko_cpm() } else { self.cpm() };
        // Writing style, while ratings are on: (rating, hover). Shown in the
        // difficulty tile, which it counts toward; a tile of its own when
        // nothing is marked known.
        let style_info: Option<(String, String)> = self.style_on().then(|| {
            let id = self.report_id.as_deref().unwrap_or("");
            let scale = self.style_scale_for(korean);
            match self.style.store.get_for(id, korean) {
                Some(s) if korean => (
                    format!("{} · Korean prose", scale.pct(s.score)),
                    format!("Prose rating {:.2}/9, compared with {} rated Korean books. Korean prose ratings are shown for comparison while calibration is pending.", s.score, scale.books),
                ),
                Some(s) => (
                    format!("{} · {}", scale.pct(s.score), s.label()),
                    format!(
                        "Writing style {} against {} in your Library (50% is the median). \
                         The model's own rating: {:.2} on its scale of 1–9 (typical {:.2}); \
                         samples at 30, 45, 60 and 75% of the text: {}",
                        scale.pct(s.score),
                        plural(scale.books as u64, "rated book"),
                        s.score,
                        style::TYPICAL,
                        s.samples
                            .iter()
                            .map(|x| format!("{x:.2}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ),
                None => match self.style.skipped.get(id) {
                    Some(why) => ("not rated".into(), why.clone()),
                    None => (
                        "being rated…".into(),
                        "The local model rates this book in the background.".into(),
                    ),
                },
            }
        });
        let style_off = self
            .report_id
            .as_deref()
            .map_or(0.0, |id| self.style_offset(id));
        let skip_hapax = self.settings.skip_hapax;
        let image_busy = self.image_busy();
        let traditional_variant = r.variant == Variant::Traditional;
        let progress = self
            .report_id
            .as_deref()
            .zip(self.path.as_deref())
            .and_then(|(id, path)| {
                if self.known.settings.read_book(id).is_some()
                    || reading_stats::with(|s| {
                        s.books.get(id).is_some_and(|b| b.finished.is_some())
                    })
                {
                    Some(1.0)
                } else {
                    chapter_lengths::saved_progress(id, path, ui.ctx())
                }
            });
        let ctx = ui.ctx().clone();
        let mut analysis = (self.segmenter, self.book_input);
        let title = r
            .title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .or_else(|| self.path.as_deref()?.file_stem()?.to_str())
            .unwrap_or("Current book");
        let mut save_image = false;
        let mut read_book = false;
        let mut export_audiobook = false;
        let mut export_hbook = false;
        egui::ScrollArea::both()
            .id_salt("overview-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                        ui.heading(title);
                        if let Some(p) = progress {
                            reading_progress_badge(ui, p).on_hover_text("Reading progress");
                        }
                        if reader::opens(r.format) && self.path.is_some() {
                            read_book = home::primary_compact(ui, &format!("{BOOK_OPEN} Read"))
                                .on_hover_text("Read the book in the reader")
                                .clicked();
                        }
                        ui.menu_button(icons::rich(ui, format!("{EXPORT} Export {CARET_DOWN}")), |ui| {
                            // A save dialog blocks this frame: a toast's time starts when it closes.
                            let frame = std::time::Instant::now();
                            let shown_until = |ui: &egui::Ui, secs: f64| ui.input(|i| i.time) + frame.elapsed().as_secs_f64() + secs;
                            if ui.add_enabled(!image_busy, egui::Button::new("Overview image (PNG)…")).clicked() {
                                save_image = true;
                                ui.close();
                            }
                            if r.format == "EPUB"
                                && let Some(path) = self.path.clone()
                                && ui.button("EPUB file…")
                                    .on_hover_text("Save a copy of the book’s EPUB, without its saved audio")
                                    .clicked()
                            {
                                if let Some(m) = save_copy(&path, title, "epub") {
                                    self.toast = Some((m, shown_until(ui, 4.0)));
                                }
                                ui.close();
                            }
                            if reader::opens(r.format) && self.path.is_some() {
                                if ui.button("Audiobook…").clicked() {
                                    export_audiobook = true;
                                    ui.close();
                                }

                                ui.add_enabled_ui(!self.transfer.busy(), |ui| {
                                    if ui.button("Book audio package (.hbook)…")
                                        .on_hover_text("Transfer this book’s saved audio to another 夜读 library")
                                        .clicked()
                                    {
                                        self.package_dialog = true;
                                        ui.close();
                                    }
                                });
                            }
                            ui.separator();
                        let stem = self.path.as_deref().map(file_stem).unwrap_or_else(|| "夜读".into());
                        let mut msg = None;
                        if ui.button("Character frequencies (CSV)…").clicked() {
                            msg = save(&format!("{stem}-characters.csv"), "csv", analyze::freq_csv(&r.char_freq, "character"));
                        }
                        if ui.button("Word frequencies (CSV)…").clicked() {
                            msg = save(&format!("{stem}-words.csv"), "csv", analyze::freq_csv(&r.word_freq, "word"));
                        }
                        if ui.button("Full report (JSON)…").clicked() {
                            msg = save(&format!("{stem}-report.json"), "json", serde_json::to_string_pretty(r).unwrap());
                        }
                        if let Some(c) = &r.anki
                            && ui.button("Unknown words (TXT)…").clicked()
                        {
                            let list: Vec<&str> = r
                                .word_freq
                                .iter()
                                .zip(&c.word_status)
                                .filter(|(_, s)| !s.is_known())
                                .map(|((w, _), _)| w.as_str())
                                .collect();
                            msg = save(&format!("{stem}-unknown-words.txt"), "txt", list.join("\n") + "\n");
                        }
                        ui.separator();
                        if ui.button("Copy unique characters").clicked() {
                            ctx.copy_text(r.char_freq.iter().map(|x| x.0).collect());
                            msg = Some(format!("Copied {}", plural(r.char_freq.len() as u64, "character")));
                        }
                        if ui.button("Copy unique words").clicked() {
                            ctx.copy_text(r.word_freq.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join("\n"));
                            msg = Some(format!("Copied {}", plural(r.word_freq.len() as u64, "word")));
                        }
                        if let Some(m) = msg {
                            self.toast = Some((m, shown_until(ui, 3.0)));
                            ui.close();
                        }
                    });
                        Self::analysis_options(ui, &mut analysis, r.format == "TXT", &mut self.tab, &mut self.preferences, &mut self.settings_window);
            });
            let (included, sections) = (self.included.iter().filter(|x| **x).count(), self.included.len());
            if korean {
                ui.label(format!("{} · Korean · {} of {} included", r.format, fmt_int(included as u64), plural(sections as u64, "section")));
            } else { ui.label(format!(
                "{} · {:?} Chinese (traditional-only chars: {}, simplified-only: {}) · {} of {} included",
                r.format,
                r.variant,
                fmt_int(r.trad_marks),
                fmt_int(r.simp_marks),
                fmt_int(included as u64),
                plural(sections as u64, "section")
            )); }
            if let Some(edition) = self.report_id.as_deref().and_then(duru::by_hash) {
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(format!("두루책방 · Level {}", edition.tier), edition.source());
                    ui.weak(edition.credits);
                });
            }
            ui.add_space(8.0);
            use library_stats::{Tile, tile_grid};
            let once = |n| format!("{} occur{} only once", fmt_int(n), if n == 1 { "s" } else { "" });
            let word_counts = if korean {
                "Inflected forms count under their dictionary headwords. Particles and endings are tracked as grammar."
            } else {
                "In 我喜欢你，你喜欢我, there are 6 words in total but only 3 unique words (我, 喜欢, 你). Repeated words count each time towards the total."
            };
            let mut overview_tiles = vec![
                Tile::new(if korean { "Hangul syllables" } else { "Chinese characters (total)" }, RichText::new(fmt_int(r.han_total)), once(r.han_hapax as u64)),
                Tile::new("Unique characters", RichText::new(fmt_int(r.han_unique as u64)), format!("{} needed for 99% coverage", fmt_int(r.char_coverage.iter().find(|c| c.percent == 99.0).map_or(0, |c| c.items as u64)))),
                Tile::new("Total words", RichText::new(fmt_int(r.words_total)), format!("Segmenter: {}", r.segmenter.label())).hover(word_counts),
                Tile::new("Unique words", RichText::new(fmt_int(r.words_unique as u64)), once(r.words_hapax as u64)).hover(word_counts),
            ];
            if korean {
                overview_tiles.push(Tile::new("Spacing units", RichText::new(fmt_int(r.eojeol.unwrap_or(0))), format!("{} Hanja", fmt_int(r.hanja.unwrap_or(0)))));
            }
            let style_explain = |ui: &mut egui::Ui| {
                if let Some((_, hover)) = &style_info {
                    ui.label(hover);
                    ui.add_space(4.0);
                    ui.label(icons::rich(ui, RichText::new(STYLE_HOVER).weak()));
                }
            };
            if let Some((value, _)) = &style_info && r.anki.is_none() {
                overview_tiles.push(Tile::new("Writing style", RichText::new(value), "Against your Library: 50% is its median".to_owned()).info(&style_explain));
            }
            tile_grid(ui, overview_tiles);
            if korean && !r.grammar.is_empty() {
                ui.collapsing("Korean particles and endings", |ui| {
                    for (key, count) in &r.grammar {
                        let split = key.split_once(" / ");
                        let level = split.and_then(|(form, tag)| hanstat::korean::grammar_level(form, tag));
                        // Textbook forms (-었-, -ㄴ) instead of Kiwi's raw jamo, tag kept.
                        let form = split.map_or_else(
                            || key.clone(),
                            |(form, tag)| format!("{} / {tag}", hanstat::korean::grammar_form(form, tag)),
                        );
                        ui.label(format!("{form}  ·  {}{}", fmt_int(*count as u64), level.map(|l| format!("  ·  Curriculum {l}")).unwrap_or_default()));
                    }
                });
            }
            ui.add_space(10.0);

            if let Some(c) = &r.anki {
                let lists = &c.listed.source;
                ui.heading(match (c.from_anki, lists.is_empty()) {
                    (true, true) => "Known from Anki".to_owned(),
                    (true, false) => format!("Known from Anki + {lists}"),
                    (false, _) => format!("Known from {lists}"),
                });
                    let counts = [
                        ("Unique characters you know", &c.unique_chars),
                        ("Unique words you know", &c.unique_words),
                    ];
                    let mut tiles = Vec::new();
                    for (index, (title, k)) in counts.into_iter().enumerate() {
                        let mut tile = Tile::new(title, RichText::new(fmt_int(k.known)),
                            format!(
                                "{:.1}% of {} · {} unknown",
                                k.percent(),
                                fmt_int(k.total),
                                fmt_int(k.not_known())
                            ),
                        );
                        if index == 1 && skip_hapax {
                            tile = tile.hover("Single-occurrence words are left out.");
                        }
                        tiles.push(tile);
                    }
                    let rw = &c.running_words;
                    let unknown = rw.not_known();
                    let hapax_note = if c.hapax_left_out > 0 {
                        format!(
                            "Single-occurrence words left out (Settings, {GEAR}): {}.\n\n",
                            fmt_int(c.hapax_left_out),
                        )
                    } else {
                        String::new()
                    };
                    let running_text = hapax_note + &format!(
                        "{word_counts}\n\nYou know {} of {}. The calculation excludes {} occurrences of names (your saved names and the most likely suggestions). \
                         You know {:.1}% of the characters, counting repeats.",
                        fmt_int(rw.known),
                        plural(rw.total, "word occurrence"),
                        fmt_int(c.name_tokens),
                        c.running_chars.percent()
                    );
                    let explain_running = |ui: &mut egui::Ui| {
                        ui.label(icons::rich(ui, &running_text));
                    };
                    tiles.push(Tile::new(
                        "Words known (with repeats)",
                        RichText::new(format!("{:.1}%", rw.percent())),
                        if unknown > 0 {
                            format!("1 unknown word in every {:.1}", rw.total as f64 / unknown as f64)
                        } else {
                            "no unknown words".to_owned()
                        },
                    ).info(&explain_running));
                    // Writing style counts as a share of words known (Settings).
                    let counted = rw.percent() - style_off;
                    let d = Difficulty::from_percent(counted);
                    let styled = style_off.abs() >= 0.05;
                    let mut sub = d.description().to_owned();
                    if let Some((value, _)) = &style_info {
                        sub.push_str(&format!("\nWriting style {value}"));
                        if styled {
                            sub.push_str(&format!(" · counts as {counted:.1}% known"));
                        }
                    }
                    let explain = |ui: &mut egui::Ui| {
                        if let Some((_, hover)) = &style_info {
                            ui.label(hover);
                            if styled {
                                ui.label(icons::rich(ui, format!(
                                    "You know {:.1}% of the words. Writing style adjusts this by {}{:.1} percentage points for a difficulty estimate of {counted:.1}% (weight in Settings, {GEAR}).",
                                    rw.percent(),
                                    if style_off > 0.0 { "−" } else { "+" },
                                    style_off.abs()
                                )));
                            }
                            ui.label(icons::rich(ui, RichText::new(STYLE_HOVER).weak().small()));
                            ui.separator();
                        }
                        ui.label("Estimated from the share of words you know, counting repeats and adjusting for writing style when enabled.");
                        egui::Grid::new("difficulty-bands").spacing([16.0, 2.0]).show(ui, |ui| {
                            let mut upper = None;
                            for (min, band) in Difficulty::BANDS
                                .iter()
                                .copied()
                                .chain([(0.0, Difficulty::VeryHard)])
                            {
                                let text = RichText::new(band.label()).color(difficulty_color(band));
                                ui.label(if band == d { text.strong() } else { text });
                                ui.label(match upper {
                                    None => format!("{min:.0}% or more"),
                                    Some(u) if min == 0.0 => format!("under {u:.0}%"),
                                    Some(u) => format!("{min:.0} – {u:.0}%"),
                                });
                                ui.end_row();
                                upper = Some(min);
                            }
                        });
                        ui.label(
                            RichText::new(
                                "These are estimates. Words you know but haven't recorded in the app can make a book look harder than it is. \
                                 The app uses 95% as a guide for basic comprehension and 98% for comfortable reading (Laufer 1989, Hu & Nation 2000).",
                            )
                            .weak()
                            .small(),
                        );
                    };
                    tiles.push(Tile::new(
                        if korean { "Difficulty for you (provisional)" } else { "Difficulty for you" },
                        RichText::new(d.label()).color(difficulty_color(d)),
                        sub.replace('\n', " · "),
                    ).info(&explain));
                    tile_grid(ui, tiles);
                let anki_part = format!(
                    "on a young or mature card in your selected decks ({}, {})",
                    plural(c.anki.words.known(), "word"),
                    plural(c.anki.chars.known(), "character"),
                );
                let list_part = format!(
                    "in {} ({}{})",
                    lists,
                    plural(c.listed.words, "word"),
                    if c.from_anki {
                        format!(", {} not already known from Anki", fmt_int(c.listed.new_words))
                    } else {
                        String::new()
                    }
                );
                let known_def = match (c.from_anki, lists.is_empty()) {
                    (true, true) => anki_part,
                    (true, false) => format!("{anki_part}, or {list_part}"),
                    (false, _) => list_part,
                };
                ui.label(icons::rich(
                    ui,
                    RichText::new(format!(
                        "Known = {known_def}. A character is known if it appears in a known word. Click {INFO} on the last two tiles for details."
                    ))
                    .weak(),
                ));
                ui.add_space(10.0);
            }

            let cols_w = ui.available_width();
            ui.allocate_ui(egui::vec2(cols_w, 0.0), |ui| {
            ui.columns(2, |cols| {
                let ui = &mut cols[0];
                section_card(ui, "Composition", |ui| {
                egui::Grid::new("comp").striped(true).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    let rows: [(&str, u64); 10] = [
                        ("All non-whitespace characters", r.nonspace_total),
                        ("  Chinese characters", r.han_total),
                        ("  Punctuation", r.punctuation),
                        ("  Other letters (Latin, kana…)", r.letters),
                        ("  Digits", r.digits),
                        ("  Symbols / emoji", r.symbols),
                        ("  Private-use (unreadable)", r.private_use),
                        ("  Decode errors (U+FFFD)", r.replacement),
                        ("Non-Chinese words (total)", r.foreign_words_total),
                        ("Numbers", r.numbers),
                    ];
                    for (k, v) in rows {
                        ui.label(k);
                        ui.label(fmt_int(v));
                        ui.end_row();
                    }
                    ui.label("Non-Chinese words (unique)");
                    ui.label(fmt_int(r.foreign_words_unique as u64));
                    ui.end_row();
                });
                });
                section_card(ui, "Structure", |ui| {
                egui::Grid::new("struct").striped(true).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    ui.label("Paragraphs");
                    ui.label(fmt_int(r.paragraphs));
                    ui.end_row();
                    ui.label("Sentences");
                    ui.label(fmt_int(r.sentences));
                    ui.end_row();
                    ui.label("Avg. sentence length");
                    ui.label(format!("{:.1} characters", r.avg_sentence_han));
                    ui.end_row();
                    ui.label("Avg. paragraph length");
                    ui.label(format!("{:.1} characters", r.avg_paragraph_han));
                    ui.end_row();
                    ui.label("Avg. word length");
                    ui.label(format!("{:.2} characters", r.avg_word_len));
                    ui.end_row();
                    ui.label("Reading time");
                    ui.horizontal(|ui| {
                        let default = default_cpm;
                        let mins = r.han_total as f64 / self.cpm.unwrap_or(default) as f64;
                        ui.label(format!("{}h {:02}m at", (mins / 60.0) as u64, (mins % 60.0) as u64));
                        speed_input(ui, &mut self.cpm, default, 1.0..=2000.0, 5.0, " chars/min");
                    });
                    ui.end_row();
                    if let Some(id) = self.report_id.as_deref() {
                        let cpm = self.cpm.unwrap_or(default_cpm);
                        let by_hand = self.settings.cpm_by_hand || self.cpm.is_some();
                        library_reading::book_rows(ui, id, r.han_total, cpm, by_hand);
                    }
                });
                });

                let ui = &mut cols[1];
                section_card(ui, "Coverage", |ui| {
                ui.label(RichText::new("How many unique characters or words account for each percentage of the text, starting with the most frequent.").weak());
                egui::Grid::new("cov").striped(true).num_columns(3).spacing([32.0, 4.0]).show(ui, |ui| {
                    ui.strong("Coverage");
                    ui.strong("Characters");
                    ui.strong("Words");
                    ui.end_row();
                    for (c, w) in r.char_coverage.iter().zip(&r.word_coverage) {
                        ui.label(format!("{}%", c.percent));
                        ui.label(fmt_int(c.items as u64));
                        ui.label(fmt_int(w.items as u64));
                        ui.end_row();
                    }
                });
                });
                section_card(ui, "Word length (including repeats)", |ui| {
                let total = r.words_total.max(1) as f32;
                for (i, n) in r.word_length_tokens.iter().enumerate() {
                    let label = if i == 4 { "5+ chars".to_owned() } else { format!("{} char{}", i + 1, if i == 0 { "" } else { "s" }) };
                    share_bar(ui, &label, *n as f32 / total);
                }
                });
            });
            });
        });
        if self.package_dialog {
            let mut open = true;
            palette::popup_window(&ctx, "Book audio package")
                .id(egui::Id::unique("package-dialog"))
                .collapsible(false)
                .default_size([420.0, 236.0])
                .min_height(220.0_f32.min(palette::popup_max_inner(&ctx, palette::popup_bounds(&ctx)).y))
                .pivot(egui::Align2::CENTER_CENTER)
                .default_pos(palette::popup_bounds(&ctx).center())
                .open(&mut open).show(&ctx, |ui| {
                    ui.add(egui::Label::new(RichText::new(title).strong()).truncate()).on_hover_text(title);
                    ui.checkbox(&mut self.transfer.include_book, format!("Include the {} in the package", r.format));
                    ui.weak("An audio-only package needs a matching copy of the book on the destination device.");
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!self.transfer.busy(), egui::Button::new("Save package…")).clicked() {
                            export_hbook = true;
                            self.package_dialog = false;
                        }
                        if ui.button("Cancel").clicked() { self.package_dialog = false; }
                    });
                });
            self.package_dialog &= open;
        }
        if analysis != (self.segmenter, self.book_input) {
            let extract = analysis.1 != self.book_input;
            (self.segmenter, self.book_input) = analysis;
            if extract && let Some(id) = &self.book_id {
                self.settings.set_inputs_for(id, self.book_input);
                if let Err(e) = self.settings.save() {
                    self.set_error("settings", e);
                }
            }
            self.rerun(&ctx, extract);
        }
        if export_hbook && let Some(path) = self.path.clone() {
            self.choose_book_export(path, traditional_variant, &ctx);
        }
        if save_image {
            self.export_image(&ctx, png_report::ImageExport::Book);
        }
        if export_audiobook && let Some(path) = self.path.clone() {
            let cover = self.book.as_ref().and_then(|book| book.cover.clone());
            self.audiobook = Some(reader::Audiobook::new(
                path,
                self.report_id.as_deref(),
                traditional_variant,
                cover,
                &ctx,
            ));
        }
        if read_book && let Some(path) = self.path.clone() {
            let traditional = self
                .report
                .as_ref()
                .is_some_and(|r| r.variant == Variant::Traditional);
            match reader::Reader::open(&path, self.report_id.as_deref(), traditional, &ctx) {
                Ok(r) => self.reader = Some(r),
                Err(e) => self.set_error("reader", e),
            }
        }
    }

    /// The Characters table's rows (indexes into `char_freq`), filtered and
    /// sorted; made again only when the report, the filters or the sort change.
    fn char_rows(&mut self) -> Arc<Vec<usize>> {
        let key = RowsKey {
            generation: self.report_gen,
            filter: self.char_filter.clone(),
            known: self.anki_filter,
            sort: self.char_sort,
        };
        if let Some((k, rows)) = &self.char_rows
            && *k == key
        {
            return rows.clone();
        }
        let r = self.report.as_ref().unwrap();
        let status = r.anki.as_ref().map(|c| &c.char_status);
        // Folded counts list a character once, as the book writes it: 说
        // finds 說 there.
        let fold = |c: char| anki::fold_char(c, r.chars_folded);
        let f: Vec<char> = key
            .filter
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(fold)
            .collect();
        let mut rows: Vec<usize> = (0..r.char_freq.len())
            .filter(|&i| f.is_empty() || f.contains(&fold(r.char_freq[i].0)))
            .filter(|&i| status.is_none_or(|s| key.known.matches(s[i])))
            .collect();
        sort_char_rows(
            &mut rows,
            &r.char_freq,
            &self.char_cum,
            status.map(Vec::as_slice),
            key.sort,
        );
        let rows = Arc::new(rows);
        self.char_rows = Some((key, rows.clone()));
        rows
    }

    pub(super) fn char_table(&mut self, ui: &mut egui::Ui) {
        {
            let r = self.report.as_ref().unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.label("Filter:");
                let f = ui.add(
                    egui::TextEdit::singleline(&mut self.char_filter)
                        .hint_text("characters to find")
                        .desired_width(200.0),
                );
                let f = match self.shortcuts.text(ui.ctx(), Action::Filter) {
                    Some(k) => f.on_hover_text(k),
                    None => f,
                };
                Self::focus_filter_box(&mut self.focus_filter, ui, &f, &self.char_filter);
                anki_filter_combo(
                    ui,
                    &mut self.anki_filter,
                    r.anki.as_ref().map(|c| c.from_anki),
                );
            });
        }
        let rows = self.char_rows();
        let r = self.report.as_ref().unwrap();
        ui.label(format!(
            "{} of {}",
            fmt_int(rows.len() as u64),
            plural(r.char_freq.len() as u64, "unique character")
        ));
        if rows.is_empty() {
            ui.weak("No characters match the filters.");
        }
        let status = r.anki.as_ref().map(|c| &c.char_status);
        let total = r.han_total.max(1) as f64;
        let sort_now = self.char_sort;
        let mut sort = None;
        egui::ScrollArea::horizontal()
            .id_salt("char-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                TableBuilder::new(ui)
                    // Cells otherwise inherit the top-down layout: text sits at the row top.
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .column(Column::exact(fit(70.0)))
                    .column(Column::exact(fit(70.0)))
                    .column(Column::exact(fit(100.0)))
                    .column(Column::exact(fit(90.0)))
                    .column(Column::exact(fit(130.0)))
                    .column(Column::exact(if status.is_some() {
                        fit(100.0)
                    } else {
                        0.0
                    }))
                    .column(Column::remainder().at_least(100.0))
                    .header(fit(24.0), |mut h| {
                        let heads: [SortHead<'_, CharCol>; 7] = [
                            (
                                "Rank",
                                Some((CharCol::Rank, false)),
                                "By frequency, most frequent first",
                            ),
                            ("Char", Some((CharCol::Char, false)), "By code point"),
                            (
                                "Count",
                                Some((CharCol::Count, true)),
                                "By occurrences, most frequent first",
                            ),
                            (
                                "%",
                                Some((CharCol::Percent, true)),
                                "Share of all Chinese characters",
                            ),
                            (
                                "Cumulative %",
                                Some((CharCol::Cumulative, true)),
                                "Cumulative share of Chinese characters",
                            ),
                            (
                                if status.is_some() { "Status" } else { "" },
                                status.map(|_| (CharCol::Status, false)),
                                "Least known first, then by frequency",
                            ),
                            (
                                "Code point",
                                Some((CharCol::CodePoint, false)),
                                "By Unicode code point",
                            ),
                        ];
                        for (t, c, hover) in heads {
                            h.col(|ui| match c {
                                Some((c, first_desc)) => {
                                    if let Some(s) =
                                        sort_header(ui, t, hover, c, sort_now, first_desc)
                                    {
                                        sort = Some(s);
                                    }
                                }
                                None => {
                                    ui.strong(t);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(26.0), rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let (c, n) = r.char_freq[i];
                            row.col(|ui| {
                                ui.label((i + 1).to_string());
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(c.to_string()).size(20.0));
                            });
                            row.col(|ui| {
                                ui.label(fmt_int(n as u64));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.3}", n as f64 * 100.0 / total));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.2}", self.char_cum[i]));
                            });
                            row.col(|ui| {
                                if let Some(s) = status {
                                    ui.label(status_text(
                                        s[i],
                                        r.anki.as_ref().is_some_and(|c| c.from_anki),
                                    ));
                                }
                            });
                            row.col(|ui| {
                                ui.monospace(format!("U+{:04X}", c as u32));
                            });
                        });
                    });
            });
        if let Some(s) = sort {
            self.char_sort = s;
        }
    }

    /// The Words table's rows (indexes into `word_freq`), as [`Self::char_rows`].
    fn word_rows(&mut self) -> Arc<Vec<usize>> {
        let key = RowsKey {
            generation: self.report_gen,
            filter: self.word_filter.trim().to_owned(),
            known: self.anki_filter,
            sort: self.word_sort,
        };
        let learned_only = self.tab == Tab::ReadWords;
        if let Some((k, learned, rows)) = &self.word_rows
            && *k == key
            && *learned == learned_only
        {
            return rows.clone();
        }
        let r = self.report.as_ref().unwrap();
        let status = r.anki.as_ref().map(|c| &c.word_status);
        let f = key.filter.as_str();
        let fold = self.anki.settings.match_across_scripts;
        let learned = learned_only.then(|| {
            self.known
                .settings
                .sourced_words(fold)
                .filter(|(source, _)| *source == known::WordSource::Reading)
                .map(|(_, w)| anki::fold(w, fold))
                .collect::<HashSet<_>>()
        });
        let folded = self
            .anki
            .settings
            .match_across_scripts
            .then(|| anki::fold(f, true));
        let mut rows: Vec<usize> = (0..r.word_freq.len())
            .filter(|&i| {
                let w = &r.word_freq[i].0;
                f.is_empty()
                    || w.contains(f)
                    || folded
                        .as_ref()
                        .is_some_and(|f| anki::fold(w, true).contains(f))
            })
            .filter(|&i| status.is_none_or(|s| key.known.matches(s[i])))
            .collect();
        if let Some(learned) = learned {
            rows.retain(|&i| learned.contains(&anki::fold(&r.word_freq[i].0, fold)));
        }
        sort_word_rows(
            &mut rows,
            &r.word_freq,
            &self.word_cum,
            status.map(Vec::as_slice),
            key.sort,
        );
        let rows = Arc::new(rows);
        self.word_rows = Some((key, learned_only, rows.clone()));
        rows
    }

    pub(super) fn word_table(&mut self, ui: &mut egui::Ui) {
        /// Row height of the Words table.
        const ROW_H: f32 = 26.0;
        {
            let r = self.report.as_ref().unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.label("Filter:");
                let f = ui.add(
                    egui::TextEdit::singleline(&mut self.word_filter)
                        .hint_text("substring")
                        .desired_width(200.0),
                );
                let f = match self.shortcuts.text(ui.ctx(), Action::Filter) {
                    Some(k) => f.on_hover_text(k),
                    None => f,
                };
                Self::focus_filter_box(&mut self.focus_filter, ui, &f, &self.word_filter);
                anki_filter_combo(ui, &mut self.anki_filter, r.anki.as_ref().map(|c| c.from_anki));
                let mut learned = self.tab == Tab::ReadWords;
                if ui.checkbox(&mut learned, "Learned from reading")
                    .on_hover_text("Only show words counted as known through reading. Manage them under Vocabulary.")
                    .changed() {
                    self.tab = if learned { Tab::ReadWords } else { Tab::Words };
                }
                let mark = self.shortcuts.text(ui.ctx(), Action::MarkKnown);
                let copy = shortcuts::display(
                    ui.ctx(),
                    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::C),
                );
                ui.label(
                    RichText::new(match mark {
                        Some(m) => format!("↑ ↓ select a word · {m} marks it known or unmarks it · {copy} copies it"),
                        None => format!("↑ ↓ select a word · {copy} copies it"),
                    })
                    .weak(),
                );
            });
        }
        let rows = self.word_rows();
        let r = self.report.as_ref().unwrap();
        ui.label(format!(
            "{} of {}",
            fmt_int(rows.len() as u64),
            plural(r.word_freq.len() as u64, "unique word")
        ));
        if rows.is_empty() {
            ui.weak("No words match the filters.");
        }
        let status = r.anki.as_ref().map(|c| &c.word_status);
        let total = r.words_total.max(1) as f64;
        let korean = r.segmenter.is_korean();
        let marked = if korean {
            &self.known.korean_marked
        } else {
            &self.known.marked_set
        };
        let sort_now = self.word_sort;
        let mut sort = None;
        // (word, mark) from a +/− click or A, applied after the table.
        let mut toggle: Option<(String, bool)> = None;
        // A on a word known from Anki or a list: why nothing happened.
        let mut note: Option<String> = None;

        // The selection's row in the filtered list (O(1) fast path via last position).
        let word_of = |p: usize| &r.word_freq[rows[p]].0;
        let mut pos = self.word_sel.as_ref().and_then(|sel| {
            if self.word_sel_pos < rows.len() && word_of(self.word_sel_pos) == sel {
                Some(self.word_sel_pos)
            } else {
                (0..rows.len()).find(|&p| word_of(p) == sel)
            }
        });
        let refill = std::mem::take(&mut self.word_sel_refill);
        if pos.is_none() && refill && !rows.is_empty() {
            pos = Some(self.word_sel_pos.min(rows.len() - 1));
        }
        // Keys, unless the filter box is being typed in.
        let mut moved = false;
        if !ui.ctx().egui_wants_keyboard_input()
            && !Win::ALL.into_iter().any(|w| self.win_open(w))
            && !rows.is_empty()
        {
            let last = rows.len() - 1;
            let page = ((ui.available_height() / palette::fit(ui, ROW_H)) as isize - 2).max(1);
            let (home, end, steps, copy) = ui.input_mut(|i| {
                use egui::{Key, Modifiers};
                let mut n = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
                let steps = n(Key::ArrowDown) - n(Key::ArrowUp)
                    + page * (n(Key::PageDown) - n(Key::PageUp));
                let (home, end) = (n(Key::Home) > 0, n(Key::End) > 0);
                // Ctrl+C arrives as a copy event, not a key.
                let before = i.events.len();
                i.events.retain(|e| !matches!(e, egui::Event::Copy));
                (home, end, steps, i.events.len() < before)
            });
            let mark = self.shortcuts.consume(ui.ctx(), Action::MarkKnown);
            let mut target = pos;
            if home {
                target = Some(0);
            }
            if end {
                target = Some(last);
            }
            // With nothing selected, the first step selects the top row.
            if steps != 0 {
                target = Some(match target {
                    None => 0,
                    Some(p) => (p as isize + steps).clamp(0, last as isize) as usize,
                });
            }
            if home || end || steps != 0 {
                pos = target;
                moved = true;
                // The scroll to the row happens next frame; egui only draws on input.
                ui.ctx().request_repaint();
                // egui also moves keyboard focus between widgets with the
                // arrows (after a click on a tab or +/−); the list has them.
                ui.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            if mark && let Some(p) = pos {
                let (i, w) = (rows[p], word_of(p));
                if marked.contains(w.as_str()) {
                    toggle = Some((w.clone(), false));
                } else if let Some(st) = status.map(|s| s[i]).filter(|s| s.is_known()) {
                    let from = if st == Status::Listed {
                        "a ticked level, a word list or a book read"
                    } else {
                        "Anki"
                    };
                    note = Some(format!(
                        "{} is known from {from}; {} only unmarks words you marked",
                        w,
                        self.shortcuts
                            .text(ui.ctx(), Action::MarkKnown)
                            .unwrap_or_default()
                    ));
                } else {
                    toggle = Some((w.clone(), true));
                }
            }
            if copy && let Some(p) = pos {
                let w = word_of(p);
                ui.ctx().copy_text(w.to_owned());
                note = Some(format!("Copied {w}"));
            }
        }
        // Clicking a row also selects it (below).
        let mut clicked: Option<usize> = None;

        egui::ScrollArea::horizontal()
            .id_salt("word-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                let mut table = TableBuilder::new(ui)
                    // Cells otherwise inherit the top-down layout: text sits at the row top.
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .sense(egui::Sense::click())
                    .column(Column::exact(fit(70.0)))
                    .column(Column::exact(fit(30.0)))
                    // Long words are cut off at its edge; drag it wider to see them.
                    .column(
                        Column::initial(fit(200.0))
                            .at_least(100.0)
                            .resizable(true)
                            .clip(true),
                    )
                    .column(Column::exact(fit(100.0)))
                    .column(Column::exact(fit(90.0)))
                    .column(Column::exact(fit(130.0)))
                    .column(Column::exact(if status.is_some() {
                        fit(100.0)
                    } else {
                        0.0
                    }))
                    .column(Column::remainder().at_least(80.0));
                if korean {
                    table = table.column(Column::exact(fit(100.0)));
                }
                if moved && let Some(p) = pos {
                    table = table.scroll_to_row(p, None);
                }
                table
                    .header(fit(24.0), |mut h| {
                        let heads: [SortHead<'_, WordCol>; 8] = [
                            (
                                "Rank",
                                Some((WordCol::Rank, false)),
                                "By frequency, most frequent first",
                            ),
                            ("", None, ""),
                            (
                                "Word",
                                Some((WordCol::Word, false)),
                                "Alphabetically, by code point",
                            ),
                            (
                                "Count",
                                Some((WordCol::Count, true)),
                                "By occurrences, most frequent first",
                            ),
                            (
                                "%",
                                Some((WordCol::Percent, true)),
                                "Share of all words, counting repeats",
                            ),
                            (
                                "Cumulative %",
                                Some((WordCol::Cumulative, true)),
                                "Share of all words up to and including this row, counting repeats",
                            ),
                            (
                                if status.is_some() { "Status" } else { "" },
                                status.map(|_| (WordCol::Status, false)),
                                "Least known first, then by frequency",
                            ),
                            (
                                "Length",
                                Some((WordCol::Length, true)),
                                "Longest first, then by frequency",
                            ),
                        ];
                        for (t, c, hover) in heads {
                            h.col(|ui| match c {
                                Some((c, first_desc)) => {
                                    if let Some(s) =
                                        sort_header(ui, t, hover, c, sort_now, first_desc)
                                    {
                                        sort = Some(s);
                                    }
                                }
                                None => {
                                    ui.strong(t);
                                }
                            });
                        }
                        if korean {
                            h.col(|ui| {
                                ui.strong("Curriculum").on_hover_text(
                                    "National Institute of Korean Language vocabulary levels",
                                );
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(ROW_H), rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let (w, n) = &r.word_freq[i];
                            row.set_selected(pos == Some(row.index()));
                            row.col(|ui| {
                                ui.label((i + 1).to_string());
                            });
                            row.col(|ui| {
                                let is_known = status.is_some_and(|s| s[i].is_known());
                                if marked.contains(w.as_str()) {
                            if ui
                                .small_button("−")
                                .on_hover_text("You marked this word known. Click to unmark it.")
                                .clicked()
                            {
                                toggle = Some((w.clone(), false));
                            }
                        } else if !is_known
                            && ui
                                .small_button("+")
                                .on_hover_text(
                                    "Mark as known (added to your known words, kept between runs)",
                                )
                                .clicked()
                        {
                            toggle = Some((w.clone(), true));
                        }
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(w).size(18.0));
                            });
                            row.col(|ui| {
                                ui.label(fmt_int(*n as u64));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.3}", *n as f64 * 100.0 / total));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.2}", self.word_cum[i]));
                            });
                            row.col(|ui| {
                                if let Some(s) = status {
                                    ui.label(status_text(
                                        s[i],
                                        r.anki.as_ref().is_some_and(|c| c.from_anki),
                                    ));
                                }
                            });
                            row.col(|ui| {
                                ui.label(w.chars().count().to_string());
                            });
                            if korean {
                                row.col(|ui| {
                                    if let Some(level) = hanstat::korean::curriculum_level(w) {
                                        ui.label(format!("Level {level}"));
                                    } else {
                                        ui.weak("Ungraded");
                                    }
                                });
                            }
                            if row.response().clicked() {
                                clicked = Some(row.index());
                            }
                        });
                    });
            });
        if clicked.is_some() {
            pos = clicked;
        }
        if let Some(p) = pos {
            self.word_sel = Some(word_of(p).clone());
            self.word_sel_pos = p;
        }
        if let Some(s) = sort {
            self.word_sort = s;
        }
        if toggle.is_some() {
            // If the word leaves the list ("Unknown"), the next one takes its place.
            self.word_sel_refill = true;
        }
        if let Some(m) = note {
            self.toast = Some((m, ui.input(|i| i.time) + 4.0));
        }
        if let Some((w, on)) = toggle {
            self.mark_known(&w, on, ui);
        }
    }

    /// Mark `w` known (or unmark it) from the Words or Suggested words tab.
    fn mark_known(&mut self, w: &str, on: bool, ui: &egui::Ui) {
        if self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean())
        {
            if self.known.settings.mark_korean(w, on) {
                self.known_changed(ui.ctx());
            }
            return;
        }
        if !self.known.settings.set_marked(w, on) {
            return;
        }
        // Fast path when marking a word known: add the single word in place to
        // `known.merged` instead of cloning and re-applying all Anki/HSK/read
        // books from scratch on every `A` press.
        if on
            && let Some(m) = &mut self.known.merged
            && self.known.merged_from.as_ref().is_some_and(|f| {
                f.match_across_scripts == self.anki.settings.match_across_scripts
                    && f.anki.as_ref().map(Arc::as_ptr)
                        == self
                            .anki
                            .knowledge
                            .as_ref()
                            .filter(|_| self.anki.settings.enabled)
                            .map(Arc::as_ptr)
            })
        {
            let k = Arc::make_mut(m);
            k.add_listed(std::iter::once(w), self.known.settings.label());
            if let Some(f) = &mut self.known.merged_from {
                f.known = self.known.settings.clone();
            }
            Arc::make_mut(&mut self.known.marked_set).insert(w.to_owned());
        }
        let shown = w;
        let msg = if on {
            format!("Marked {shown} as known")
        } else {
            format!("Unmarked {shown}")
        };
        self.toast = Some((msg, ui.input(|i| i.time) + 3.0));
        self.known_changed(ui.ctx());
    }

    pub(super) fn sections(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Untick sections to exclude them (cover, copyright, TOC, ads…).");
            if ui.button("Include all").clicked() {
                self.included.iter_mut().for_each(|x| *x = true);
                changed = true;
            }
            if ui.button("Defaults").clicked()
                && let Some(b) = &self.book
            {
                self.included = b.sections.iter().map(|s| s.default_included()).collect();
                changed = true;
            }
        });
        let r = self.report.as_ref().unwrap();
        let n = r.sections.len();
        let sort_now = self.section_sort;
        let rows: Arc<Vec<usize>> = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.report_gen.hash(&mut h);
            self.report_revision.hash(&mut h);
            self.included.hash(&mut h);
            (sort_now.0 as u8, sort_now.1).hash(&mut h);
            let key = h.finish();
            let id = egui::Id::unique("section_sorted_rows");
            if let Some((k, cached)) = ui.ctx().data(|d| d.get_temp::<(u64, Arc<Vec<usize>>)>(id))
                && k == key
            {
                cached
            } else {
                let mut rows: Vec<usize> = (0..n).collect();
                sort_section_rows(&mut rows, &r.sections, &self.included, sort_now);
                let arc = Arc::new(rows);
                ui.ctx().data_mut(|d| d.insert_temp(id, (key, arc.clone())));
                arc
            }
        };
        let mut sort = None;
        let mut toggles: Vec<usize> = Vec::new();
        let check = CHECK.to_string();
        egui::ScrollArea::horizontal()
            .id_salt("sections-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                TableBuilder::new(ui)
                    // Cells otherwise inherit the top-down layout: text sits at the row top.
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .column(Column::exact(fit(42.0)))
                    .column(Column::exact(fit(48.0)))
                    .column(
                        Column::initial(fit(300.0))
                            .at_least(120.0)
                            .resizable(true)
                            .clip(true),
                    )
                    .column(Column::exact(fit(84.0)))
                    .column(Column::exact(fit(84.0)))
                    .column(Column::exact(fit(88.0)))
                    .column(Column::exact(fit(80.0)))
                    .column(Column::exact(fit(84.0)))
                    .column(Column::exact(fit(104.0)))
                    .column(Column::exact(fit(92.0)))
                    .header(fit(24.0), |mut h| {
                        let heads: [SortHead<'_, SectionCol>; 10] = [
                            (
                                &check,
                                Some((SectionCol::Included, true)),
                                "Whether the section is included",
                            ),
                            (
                                "#",
                                Some((SectionCol::Index, false)),
                                "Reading order in the book",
                            ),
                            (
                                "Section",
                                Some((SectionCol::Label, false)),
                                "Alphabetically by section title",
                            ),
                            ("Kind", Some((SectionCol::Kind, false)), "By section kind"),
                            (
                                "Chars",
                                Some((SectionCol::Chars, true)),
                                "Chinese characters in the section",
                            ),
                            (
                                "Unique",
                                Some((SectionCol::UniqueChars, true)),
                                "Unique Chinese characters in the section",
                            ),
                            (
                                "New",
                                Some((SectionCol::NewChars, true)),
                                "Chinese characters first met in this section",
                            ),
                            (
                                "Words",
                                Some((SectionCol::Words, true)),
                                "Chinese words in the section",
                            ),
                            (
                                "Unique w.",
                                Some((SectionCol::UniqueWords, true)),
                                "Unique Chinese words in the section",
                            ),
                            (
                                "New w.",
                                Some((SectionCol::NewWords, true)),
                                "Chinese words first met in this section",
                            ),
                        ];
                        for (t, c, hover) in heads {
                            h.col(|ui| match c {
                                Some((c, first_desc)) => {
                                    if let Some(s) =
                                        sort_header(ui, t, hover, c, sort_now, first_desc)
                                    {
                                        sort = Some(s);
                                    }
                                }
                                None => {
                                    ui.strong(t);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(24.0), rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let s = &r.sections[i];
                            row.col(|ui| {
                                let mut v = self.included[i];
                                if ui.checkbox(&mut v, "").changed() {
                                    toggles.push(i);
                                }
                            });
                            row.col(|ui| {
                                ui.label(fmt_int((i + 1) as u64));
                            });
                            row.col(|ui| {
                                let t = RichText::new(&s.label);
                                ui.label(if self.included[i] {
                                    t
                                } else {
                                    t.weak().strikethrough()
                                });
                            });
                            row.col(|ui| {
                                ui.label(match s.kind {
                                    SectionKind::Body => "",
                                    SectionKind::Nav => "TOC",
                                    SectionKind::NonLinear => "non-linear",
                                    SectionKind::FrontMatter => "front",
                                });
                            });
                            let dash = |o: Option<usize>| {
                                o.map(|v| fmt_int(v as u64)).unwrap_or_else(|| "–".into())
                            };
                            let values = [
                                fmt_int(s.han),
                                fmt_int(s.unique_han as u64),
                                dash(s.new_han),
                                fmt_int(s.words),
                                fmt_int(s.unique_words as u64),
                                dash(s.new_words),
                            ];
                            for v in values {
                                row.col(|ui| {
                                    ui.label(v);
                                });
                            }
                        });
                    });
            });
        if let Some(s) = sort {
            self.section_sort = s;
        }
        for i in toggles {
            self.included[i] = !self.included[i];
            changed = true;
        }
        if changed {
            self.rebuild_report(ui.ctx());
        }
    }

    pub(super) fn suggestions_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let korean = self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean());
        let saved_names = self.names_for(korean).len() as u64;
        ui.horizontal_wrapped(|ui| {
            ui.label("Review suggested names. Saved terms count as one word and are excluded from difficulty in every book.")
                .on_hover_text("Preselected suggestions are already excluded from this book’s difficulty. Saving them also tells the analyser to count each name as one word.");
            if ui.button("Manage names & terms…").clicked() {
                self.open_vocabulary(Vocabulary::Names, ctx);
            }
        });
        let Some(cands) = &self.suggestions else {
            ui.horizontal(|ui| {
                palette::spinner(ui);
                ui.label("Looking for names in this book…");
            });
            return;
        };
        let n_sel = self.selected.len();
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    n_sel > 0 && self.job.is_none(),
                    egui::Button::new(icons::rich(
                        ui,
                        format!("{CHECK} Add to names & terms ({n_sel})"),
                    )),
                )
                .on_hover_text("Add the ticked words to your names and analyse the book again")
                .on_disabled_hover_text(
                    "Tick some words, and wait for any running analysis to finish",
                )
                .clicked()
            {
                apply = true;
            }
            if ui.button("Tick best guesses").clicked() {
                self.selected = cands
                    .iter()
                    .filter(|c| c.recommended)
                    .map(|c| c.word.clone())
                    .collect();
            }
            if ui.button("Untick all").clicked() {
                self.selected.clear();
            }
            let guesses = cands.iter().filter(|c| c.recommended).count() as u64;
            ui.label(format!(
                "{} best {}{}",
                fmt_int(guesses),
                if guesses == 1 { "guess" } else { "guesses" },
                if saved_names == 0 {
                    String::new()
                } else {
                    format!(" · {} added", plural(saved_names, "name"))
                }
            ));
            ui.checkbox(&mut self.suggest_details, "Show details")
                .on_hover_text(
                    "Show how closely the parts of each suggested name go together and how varied its surroundings are.",
                );
            info_button(ui, |ui| {
                egui::Grid::new("suggest-columns")
                    .num_columns(2)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for (t, d) in SUGGEST_COLUMNS {
                            ui.strong(t);
                            ui.label(d);
                            ui.end_row();
                        }
                    });
                ui.collapsing("How the scores are calculated", |ui| {
                    ui.label("Dependency divides the number of times the full name appears by the number of times its rarer part appears. The lowest score across all possible splits is shown.");
                    ui.label("Boundary freedom measures the variety of neighbouring characters on each side using entropy (in nats). The lower of the two values is shown.");
                });
            });
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.suggest_filter)
                .hint_text("Filter")
                .desired_width(180.0),
        );
        let query = search::Query::new(&self.suggest_filter);
        let mut toggles: Vec<String> = Vec::new();
        // (word, mark) from a +/− click, applied after the table.
        let mut mark: Option<(String, bool)> = None;
        let marked = if korean {
            &self.known.korean_marked
        } else {
            &self.known.marked_set
        };
        let merged = if korean {
            self.known.korean_merged.as_deref()
        } else {
            self.known.merged.as_deref()
        };
        let sort_now = self.suggest_sort;
        let rows: Arc<Vec<usize>> = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            cands.as_ptr().hash(&mut h);
            cands.len().hash(&mut h);
            self.selected.len().hash(&mut h);
            // Only matters when sorting by Selected.
            if sort_now.0 == SuggestCol::Selected {
                for w in &self.selected {
                    w.hash(&mut h);
                }
            }
            merged
                .map_or(0usize, |m| m as *const _ as usize)
                .hash(&mut h);
            (sort_now.0 as u8, sort_now.1).hash(&mut h);
            self.suggest_filter.hash(&mut h);
            let key = h.finish();
            let id = egui::Id::unique("suggest_sorted_rows");
            if let Some((k, cached)) = ui.ctx().data(|d| d.get_temp::<(u64, Arc<Vec<usize>>)>(id))
                && k == key
            {
                cached
            } else {
                let mut rows: Vec<usize> = (0..cands.len())
                    .filter(|&i| query.matches([cands[i].word.as_str()]))
                    .collect();
                sort_suggest_rows(&mut rows, cands, &self.selected, merged, sort_now);
                let arc = Arc::new(rows);
                ui.ctx().data_mut(|d| d.insert_temp(id, (key, arc.clone())));
                arc
            }
        };
        ui.label(format!(
            "{} of {}",
            fmt_int(rows.len() as u64),
            plural(cands.len() as u64, "suggestion")
        ));
        if rows.is_empty() {
            ui.weak(if cands.is_empty() {
                "No names found in these sections."
            } else {
                "Nothing matches the filter."
            });
        }
        let mut sort = None;
        let check = CHECK.to_string();
        let details = self.suggest_details;
        egui::ScrollArea::horizontal()
            .id_salt("suggest-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
        let fit = palette::fitter(ui);
        TableBuilder::new(ui)
            // Cells otherwise inherit the top-down layout: text sits at the row top.
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .striped(true)
            .column(Column::exact(42.0))
            .column(Column::exact(30.0))
            .column(Column::exact(fit(150.0)))
            .column(Column::exact(if merged.is_some() { fit(100.0) } else { 0.0 }))
            .column(Column::exact(fit(115.0)))
            .column(Column::exact(fit(110.0)))
            .column(Column::exact(if details { fit(115.0) } else { 0.0 }))
            .column(Column::exact(if details { fit(155.0) } else { 0.0 }))
            .column(Column::remainder().at_least(120.0))
            .header(fit(24.0), |mut h| {
                let heads: [SortHead<'_, SuggestCol>; 9] = [
                    (
                        &check,
                        Some((SuggestCol::Selected, true)),
                        "Ticked: added by Add to names & terms",
                    ),
                    ("", None, ""),
                    (
                        "Word",
                        Some((SuggestCol::Word, false)),
                        "Alphabetically, by code point",
                    ),
                    (
                        if merged.is_some() { "Status" } else { "" },
                        merged.map(|_| (SuggestCol::Status, false)),
                        "Whether you know the word (Anki, the levels and word lists ticked, or marked with +). Least known first.",
                    ),
                    (
                        SUGGEST_COLUMNS[0].0,
                        Some((SuggestCol::Occurrences, true)),
                        SUGGEST_COLUMNS[0].1,
                    ),
                    (
                        SUGGEST_COLUMNS[1].0,
                        Some((SuggestCol::Wrong, true)),
                        SUGGEST_COLUMNS[1].1,
                    ),
                    (
                        if details { SUGGEST_COLUMNS[2].0 } else { "" },
                        details.then_some((SuggestCol::Dependency, true)),
                        SUGGEST_COLUMNS[2].1,
                    ),
                    (
                        if details { SUGGEST_COLUMNS[3].0 } else { "" },
                        details.then_some((SuggestCol::BoundaryFreedom, true)),
                        SUGGEST_COLUMNS[3].1,
                    ),
                    (
                        "Note",
                        Some((SuggestCol::Note, false)),
                        "Best guesses first, then other suggestions, always cut apart, and common words",
                    ),
                ];
                for (t, c, tip) in heads {
                    h.col(|ui| match c {
                        Some((c, first_desc)) => {
                            if let Some(s) = sort_header(ui, t, tip, c, sort_now, first_desc) {
                                sort = Some(s);
                            }
                        }
                        None => {
                            let r = ui.strong(t);
                            if !tip.is_empty() {
                                r.on_hover_text(tip);
                            }
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(fit(26.0), rows.len(), |mut row| {
                    let c = &cands[rows[row.index()]];
                    row.col(|ui| {
                        let mut v = self.selected.contains(&c.word);
                        if ui.checkbox(&mut v, "").changed() {
                            toggles.push(c.word.clone());
                        }
                    });
                    let st = merged.map(|k| k.word(&c.word));
                    row.col(|ui| {
                        if marked.contains(c.word.as_str()) {
                            if ui
                                .small_button("−")
                                .on_hover_text("You marked this word known. Click to unmark it.")
                                .clicked()
                            {
                                mark = Some((c.word.clone(), false));
                            }
                        } else if !st.is_some_and(Status::is_known)
                            && ui
                                .small_button("+")
                                .on_hover_text(
                                    "Mark as known (added to your known words, kept between runs). For a name, tick it and click Add to names & terms instead.",
                                )
                                .clicked()
                        {
                            mark = Some((c.word.clone(), true));
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(&c.word).size(18.0));
                    });
                    row.col(|ui| {
                        if let Some(s) = st {
                            ui.label(status_text(s, merged.is_some_and(|m| m.from_anki)));
                        }
                    });
                    row.col(|ui| {
                        ui.label(fmt_int(c.occurrences as u64));
                    });
                    row.col(|ui| {
                        ui.label(format!(
                            "{} ({:.0}%)",
                            fmt_int(c.split_occurrences() as u64),
                            c.split_occurrences() as f64 * 100.0 / c.occurrences as f64
                        ));
                    });
                    row.col(|ui| {
                        if details {
                            ui.label(format!("{:.2}", c.dependency));
                        }
                    });
                    row.col(|ui| {
                        if details {
                            ui.label(format!("{:.1}", c.left_entropy.min(c.right_entropy)));
                        }
                    });
                    row.col(|ui| {
                        if c.recommended {
                            ui.label(RichText::new("best guess").color(palette::good()));
                        } else if c.in_dictionary {
                            ui.label(RichText::new("common word").weak())
                                .on_hover_text("This appears in a dictionary (jieba or CC-CEDICT). It may make sense to count it as one word or several.");
                        } else if c.split_occurrences() == c.occurrences {
                            ui.label(RichText::new("always cut apart").weak())
                                .on_hover_text("The analyser always splits this expression. It may be a set phrase or a compound word.");
                        }
                    });
                });
            });
            });
        if let Some(s) = sort {
            self.suggest_sort = s;
        }
        for w in toggles {
            if !self.selected.remove(&w) {
                self.selected.insert(w);
            }
        }
        if let Some((w, on)) = mark {
            self.mark_known(&w, on, ui);
        }
        if apply {
            self.apply_selected(ctx);
        }
    }

    pub(super) fn notes(&mut self, ui: &mut egui::Ui) {
        let r = self.report.as_ref().unwrap();
        let from_cache = self.prep.as_ref().is_some_and(|p| p.cached);
        egui::ScrollArea::both()
            .id_salt("notes-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                if ui.button("‹ Overview").clicked() { self.tab = Tab::Overview; }
                ui.heading("Book information");
                if let Some(path) = &self.path { ui.label(path.display().to_string()); }
                ui.label(format!("{} · {}", r.format, r.segmenter.label()));
                for n in &r.notes {
                    ui.label(format!("• {n}"));
                }
                if r.user_words > 0 {
                    ui.label(format!(
                        "• Your names: {} applied.",
                        plural(r.user_words as u64, "name")
                    ));
                }
                if r.known_words > 0 {
                    ui.label(format!(
                        "• Imported word lists: {} used to join words the segmenter split. Changes apply on returning to the Overview.",
                        plural(r.known_words as u64, "word")
                    ));
                }
                        ui.label(if from_cache {
                            "• This book's counts were read from an earlier analysis of the same text with the same segmenter, model and words."
                        } else {
                            "• This book was analysed just now; its counts are saved for the next time it is opened."
                        });
                if ui.button("How analysis works").clicked() {
                    self.preferences = Preferences::Method;
                    self.settings_window = true;
                }
            });
    }

    /// Add the selected suggestions to the forced words and re-segment.
    fn apply_selected(&mut self, ctx: &egui::Context) {
        let korean = self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean());
        let mut words = self.names_for(korean).to_vec();
        let have: HashSet<String> = words.iter().cloned().collect();
        let mut new: Vec<String> = self
            .selected
            .iter()
            .filter(|w| !have.contains(*w))
            .cloned()
            .collect();
        new.sort();
        words.extend(new);
        self.set_names_for(words, korean, ctx);
    }
}

fn section_card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    palette::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(palette::bold_text(title, 16.0).color(palette::strong()));
        ui.add_space(4.0);
        body(ui);
    });
    ui.add_space(12.0);
}

/// A label, a rounded bar filled to `f` (0–1) and the percentage after it.
fn share_bar(ui: &mut egui::Ui, label: &str, f: f32) {
    ui.horizontal(|ui| {
        let h = ui.spacing().interact_size.y;
        let (r, _) =
            ui.allocate_exact_size(egui::vec2(palette::fit(ui, 64.0), h), egui::Sense::hover());
        let font = egui::TextStyle::Body.resolve(ui.style());
        let color = ui.visuals().text_color();
        ui.painter().text(
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
        let w = (ui.available_width() - palette::fit(ui, 64.0)).clamp(80.0, 320.0);
        let (bar, _) = ui.allocate_exact_size(egui::vec2(w, 10.0), egui::Sense::hover());
        let c = palette::cat();
        ui.painter().rect_filled(bar, 5, c.surface0);
        if f > 0.0 {
            let mut fill = bar;
            fill.set_width((bar.width() * f.clamp(0.0, 1.0)).max(bar.height()));
            ui.painter().rect_filled(fill, 5, c.mauve);
        }
        ui.label(RichText::new(format!("{:.1}%", f * 100.0)).color(palette::weak()));
    });
}

/// The Overview's explanation of the writing-style rating.
const STYLE_HOVER: &str = "How hard the prose is to read when you know its words: sentence structure, written and classical register, rhetoric and description, what you must infer. Rated by a local AI model (Qwen3.5-4B) from four samples of 3,000 characters. The percentage compares it with the rated books in your Library: 50% is their median, and 9 in 10 of them fall between 5% and 95%. The word after it (plain, typical, literary, very literary) is the model's own judgment, the same for everyone. It counts toward the difficulty with the weight set in Settings (\u{e270}), where it can be turned off.";

/// The Suggested words table's numeric columns and what they mean.
const SUGGEST_COLUMNS: [(&str, &str); 4] = [
    (
        "Occurrences",
        "How often this possible name appears in the selected sections.",
    ),
    (
        "Split or joined",
        "How often the analyser split this possible name or joined it to nearby text, such as 蒋舸 in 蒋舸没. Some errors may already be corrected in the word counts.",
    ),
    (
        "Dependency",
        "How closely the parts of a possible name go together. A high score means the less common part rarely appears on its own.",
    ),
    (
        "Boundary freedom",
        "How varied the characters before and after a possible name are. A high score suggests the name can stand on its own.",
    ),
];

fn cmp_opt<T: Ord>(a: Option<T>, b: Option<T>, desc: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => {
            if desc {
                b.cmp(&a)
            } else {
                a.cmp(&b)
            }
        }
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn section_kind_rank(k: SectionKind) -> u8 {
    match k {
        SectionKind::FrontMatter => 0,
        SectionKind::NonLinear => 1,
        SectionKind::Nav => 2,
        SectionKind::Body => 3,
    }
}

fn suggest_note_rank(c: &Candidate) -> u8 {
    if c.recommended {
        0
    } else if c.in_dictionary {
        3
    } else if c.split_occurrences() == c.occurrences {
        2
    } else {
        1
    }
}

fn sort_char_rows(
    rows: &mut [usize],
    freq: &[(char, u32)],
    cum: &[f64],
    status: Option<&[Status]>,
    (col, desc): (CharCol, bool),
) {
    // Ties stay in frequency order.
    rows.sort_by(|&a, &b| {
        let o = match col {
            CharCol::Rank => a.cmp(&b),
            CharCol::Char | CharCol::CodePoint => freq[a].0.cmp(&freq[b].0),
            CharCol::Count | CharCol::Percent => freq[a].1.cmp(&freq[b].1),
            CharCol::Cumulative => cum[a].total_cmp(&cum[b]),
            CharCol::Status => status.map_or(std::cmp::Ordering::Equal, |s| s[a].cmp(&s[b])),
        };
        (if desc { o.reverse() } else { o }).then(a.cmp(&b))
    });
}

fn sort_word_rows(
    rows: &mut [usize],
    freq: &[(String, u32)],
    cum: &[f64],
    status: Option<&[Status]>,
    (col, desc): (WordCol, bool),
) {
    match col {
        // Each length counted once, not at every comparison.
        WordCol::Length => {
            rows.sort_by_cached_key(|&i| {
                let n = freq[i].0.chars().count();
                (if desc { usize::MAX - n } else { n }, i)
            });
        }
        _ => rows.sort_by(|&a, &b| {
            let o = match col {
                WordCol::Rank => a.cmp(&b),
                WordCol::Word => freq[a].0.cmp(&freq[b].0),
                WordCol::Count | WordCol::Percent => freq[a].1.cmp(&freq[b].1),
                WordCol::Cumulative => cum[a].total_cmp(&cum[b]),
                WordCol::Status => status.map_or(std::cmp::Ordering::Equal, |s| s[a].cmp(&s[b])),
                WordCol::Length => unreachable!(),
            };
            // Ties stay in frequency order.
            (if desc { o.reverse() } else { o }).then(a.cmp(&b))
        }),
    }
}

fn sort_section_rows(
    rows: &mut [usize],
    sections: &[analyze::SectionRow],
    included: &[bool],
    (col, desc): (SectionCol, bool),
) {
    match col {
        SectionCol::Label => {
            let keys: Vec<String> = sections.iter().map(|s| s.label.to_lowercase()).collect();
            rows.sort_by(|&a, &b| {
                let o = keys[a]
                    .cmp(&keys[b])
                    .then_with(|| sections[a].label.cmp(&sections[b].label));
                (if desc { o.reverse() } else { o }).then(a.cmp(&b))
            });
        }
        _ => rows.sort_by(|&a, &b| {
            let (sa, sb) = (&sections[a], &sections[b]);
            let o = match col {
                SectionCol::Included => included[a].cmp(&included[b]),
                SectionCol::Index => a.cmp(&b),
                SectionCol::Label => unreachable!(),
                SectionCol::Kind => section_kind_rank(sa.kind).cmp(&section_kind_rank(sb.kind)),
                SectionCol::Chars => sa.han.cmp(&sb.han),
                SectionCol::UniqueChars => sa.unique_han.cmp(&sb.unique_han),
                SectionCol::NewChars => {
                    return cmp_opt(sa.new_han, sb.new_han, desc).then(a.cmp(&b));
                }
                SectionCol::Words => sa.words.cmp(&sb.words),
                SectionCol::UniqueWords => sa.unique_words.cmp(&sb.unique_words),
                SectionCol::NewWords => {
                    return cmp_opt(sa.new_words, sb.new_words, desc).then(a.cmp(&b));
                }
            };
            (if desc { o.reverse() } else { o }).then(a.cmp(&b))
        }),
    }
}

fn sort_suggest_rows(
    rows: &mut [usize],
    cands: &[Candidate],
    selected: &HashSet<String>,
    merged: Option<&anki::Knowledge>,
    (col, desc): (SuggestCol, bool),
) {
    rows.sort_by(|&a, &b| {
        let (ca, cb) = (&cands[a], &cands[b]);
        let o = match col {
            SuggestCol::Selected => selected
                .contains(&ca.word)
                .cmp(&selected.contains(&cb.word)),
            SuggestCol::Word => ca.word.cmp(&cb.word),
            SuggestCol::Status => merged.map_or(std::cmp::Ordering::Equal, |k| {
                k.word(&ca.word).cmp(&k.word(&cb.word))
            }),
            SuggestCol::Occurrences => ca.occurrences.cmp(&cb.occurrences),
            SuggestCol::Wrong => {
                let ratio =
                    |c: &Candidate| c.split_occurrences() as f64 / c.occurrences.max(1) as f64;
                ca.split_occurrences()
                    .cmp(&cb.split_occurrences())
                    .then_with(|| ratio(ca).total_cmp(&ratio(cb)))
            }
            SuggestCol::Dependency => ca.dependency.total_cmp(&cb.dependency),
            SuggestCol::BoundaryFreedom => ca
                .left_entropy
                .min(ca.right_entropy)
                .total_cmp(&cb.left_entropy.min(cb.right_entropy)),
            SuggestCol::Note => suggest_note_rank(ca).cmp(&suggest_note_rank(cb)),
        };
        (if desc { o.reverse() } else { o }).then(a.cmp(&b))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_table_sorts_all_columns() {
        let freq = [('的', 100), ('一', 50), ('了', 50), ('不', 10)];
        let cum = [47.62, 71.43, 95.24, 100.0];
        let status = [
            Status::Mature,
            Status::NotInAnki,
            Status::Learning,
            Status::Young,
        ];
        let run = |col, desc| {
            let mut rows = vec![0, 1, 2, 3];
            sort_char_rows(&mut rows, &freq, &cum, Some(&status), (col, desc));
            rows
        };

        assert_eq!(run(CharCol::Rank, false), vec![0, 1, 2, 3]);
        assert_eq!(run(CharCol::Rank, true), vec![3, 2, 1, 0]);
        // Code point order: 一 (4E00) < 不 (4E0D) < 了 (4E86) < 的 (7684)
        assert_eq!(run(CharCol::Char, false), vec![1, 3, 2, 0]);
        assert_eq!(run(CharCol::CodePoint, false), vec![1, 3, 2, 0]);
        assert_eq!(run(CharCol::CodePoint, true), vec![0, 2, 3, 1]);
        // Count & Percent preserve frequency tie-order (1 before 2)
        assert_eq!(run(CharCol::Count, true), vec![0, 1, 2, 3]);
        assert_eq!(run(CharCol::Count, false), vec![3, 1, 2, 0]);
        assert_eq!(run(CharCol::Percent, true), vec![0, 1, 2, 3]);
        assert_eq!(run(CharCol::Percent, false), vec![3, 1, 2, 0]);
        // Cumulative %
        assert_eq!(run(CharCol::Cumulative, true), vec![3, 2, 1, 0]);
        assert_eq!(run(CharCol::Cumulative, false), vec![0, 1, 2, 3]);
        // Status: NotInAnki < Learning < Young < Mature
        assert_eq!(run(CharCol::Status, false), vec![1, 2, 3, 0]);
        assert_eq!(run(CharCol::Status, true), vec![0, 3, 2, 1]);
    }

    #[test]
    fn word_table_sorts_all_columns() {
        let freq = [
            ("我们".to_owned(), 80),
            ("一".to_owned(), 40),
            ("不知道".to_owned(), 40),
            ("可以".to_owned(), 10),
        ];
        let cum = [47.06, 70.59, 94.12, 100.0];
        let status = [
            Status::Young,
            Status::Mature,
            Status::NotInAnki,
            Status::Listed,
        ];
        let run = |col, desc| {
            let mut rows = vec![0, 1, 2, 3];
            sort_word_rows(&mut rows, &freq, &cum, Some(&status), (col, desc));
            rows
        };

        assert_eq!(run(WordCol::Rank, false), vec![0, 1, 2, 3]);
        assert_eq!(run(WordCol::Word, false), vec![1, 2, 3, 0]);
        assert_eq!(run(WordCol::Count, true), vec![0, 1, 2, 3]);
        assert_eq!(run(WordCol::Count, false), vec![3, 1, 2, 0]);
        assert_eq!(run(WordCol::Percent, false), vec![3, 1, 2, 0]);
        assert_eq!(run(WordCol::Cumulative, true), vec![3, 2, 1, 0]);
        assert_eq!(run(WordCol::Status, false), vec![2, 3, 0, 1]);
        assert_eq!(run(WordCol::Length, true), vec![2, 0, 3, 1]);
        assert_eq!(run(WordCol::Length, false), vec![1, 0, 3, 2]);
    }

    #[test]
    fn section_table_sorts_all_columns_and_keeps_none_last() {
        let sections = [
            analyze::SectionRow {
                label: "Chapter 2".into(),
                kind: SectionKind::Body,
                included: true,
                han: 500,
                unique_han: 200,
                new_han: Some(50),
                words: 300,
                unique_words: 150,
                new_words: Some(40),
            },
            analyze::SectionRow {
                label: "Contents".into(),
                kind: SectionKind::Nav,
                included: false,
                han: 40,
                unique_han: 30,
                new_han: None,
                words: 20,
                unique_words: 15,
                new_words: None,
            },
            analyze::SectionRow {
                label: "chapter 1".into(),
                kind: SectionKind::FrontMatter,
                included: true,
                han: 800,
                unique_han: 350,
                new_han: Some(350),
                words: 450,
                unique_words: 220,
                new_words: Some(220),
            },
        ];
        let included = [true, false, true];
        let run = |col, desc| {
            let mut rows = vec![0, 1, 2];
            sort_section_rows(&mut rows, &sections, &included, (col, desc));
            rows
        };

        assert_eq!(run(SectionCol::Included, true), vec![0, 2, 1]);
        assert_eq!(run(SectionCol::Included, false), vec![1, 0, 2]);
        assert_eq!(run(SectionCol::Index, false), vec![0, 1, 2]);
        assert_eq!(run(SectionCol::Index, true), vec![2, 1, 0]);
        // Case-insensitive: chapter 1 < Chapter 2 < Contents
        assert_eq!(run(SectionCol::Label, false), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::Label, true), vec![1, 0, 2]);
        // Kind: FrontMatter (0) < Nav (2) < Body (3)
        assert_eq!(run(SectionCol::Kind, false), vec![2, 1, 0]);
        assert_eq!(run(SectionCol::Chars, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::UniqueChars, false), vec![1, 0, 2]);
        // Excluded section (None) stays last in both asc and desc
        assert_eq!(run(SectionCol::NewChars, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::NewChars, false), vec![0, 2, 1]);
        assert_eq!(run(SectionCol::Words, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::UniqueWords, false), vec![1, 0, 2]);
        assert_eq!(run(SectionCol::NewWords, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::NewWords, false), vec![0, 2, 1]);
    }

    #[test]
    fn suggest_table_sorts_all_columns() {
        let cand = |word: &str,
                    occ: u32,
                    kept: u32,
                    dep: f64,
                    hl: f64,
                    hr: f64,
                    in_dict: bool,
                    rec: bool| Candidate {
            word: word.to_owned(),
            occurrences: occ,
            kept_whole: kept,
            cohesion: 10.0,
            dependency: dep,
            left_entropy: hl,
            right_entropy: hr,
            in_dictionary: in_dict,
            recommended: rec,
        };
        let cands = [
            cand("林婉儿", 30, 5, 0.95, 2.5, 1.8, false, true), // recommended, wrong 25, bf 1.8
            cand("张小凡", 40, 40 - 10, 0.70, 3.0, 2.2, false, false), // plain, wrong 10 (25%), bf 2.2
            cand("青云门", 10, 0, 0.85, 1.1, 2.9, false, false), // always split, wrong 10 (100%), bf 1.1
            cand("不知道", 50, 20, 0.60, 4.0, 3.5, true, false), // general word, wrong 30, bf 3.5
        ];
        let selected: HashSet<String> = ["林婉儿".to_owned(), "青云门".to_owned()].into();
        let mut knowledge = anki::Knowledge::empty(false);
        knowledge.words.insert("不知道".to_owned(), Status::Mature);
        knowledge
            .words
            .insert("张小凡".to_owned(), Status::Learning);

        let run = |col, desc| {
            let mut rows = vec![0, 1, 2, 3];
            sort_suggest_rows(&mut rows, &cands, &selected, Some(&knowledge), (col, desc));
            rows
        };

        assert_eq!(run(SuggestCol::Selected, true), vec![0, 2, 1, 3]);
        assert_eq!(run(SuggestCol::Selected, false), vec![1, 3, 0, 2]);
        // Code point order: 不 (4E0D) < 张 (5F20) < 林 (6797) < 青 (9752)
        assert_eq!(run(SuggestCol::Word, false), vec![3, 1, 0, 2]);
        // Status: NotInAnki (0, 2) < Learning (1) < Mature (3)
        assert_eq!(run(SuggestCol::Status, false), vec![0, 2, 1, 3]);
        assert_eq!(run(SuggestCol::Status, true), vec![3, 1, 0, 2]);
        assert_eq!(run(SuggestCol::Occurrences, true), vec![3, 1, 0, 2]);
        // Wrong: 30 (3) > 25 (0) > 10 @100% (2) > 10 @25% (1)
        assert_eq!(run(SuggestCol::Wrong, true), vec![3, 0, 2, 1]);
        assert_eq!(run(SuggestCol::Dependency, true), vec![0, 2, 1, 3]);
        // Boundary freedom: 3.5 (3) > 2.2 (1) > 1.8 (0) > 1.1 (2)
        assert_eq!(run(SuggestCol::BoundaryFreedom, true), vec![3, 1, 0, 2]);
        // Note: recommended (0) < plain (1) < always split (2) < general word (3)
        assert_eq!(run(SuggestCol::Note, false), vec![0, 1, 2, 3]);
        assert_eq!(run(SuggestCol::Note, true), vec![3, 2, 1, 0]);
    }
}
