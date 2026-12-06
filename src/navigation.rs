//! Destinations shared by the toolbar, shortcuts and contextual links.
use super::*;

#[cfg(test)]
mod tests;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Preferences {
    #[default]
    Appearance,
    Reading,
    Reader,
    Dictionary,
    Audio,
    Analysis,
    Path,
    Shortcuts,
    Storage,
    System,
    About,
    Method,
}

impl Preferences {
    pub const PAGES: &'static [(Self, &'static str)] = &[
        (Self::Appearance, "Appearance"),
        (Self::Reading, "Reading"),
        (Self::Reader, "Reader"),
        (Self::Dictionary, "Dictionary"),
        (Self::Audio, "Read aloud"),
        (Self::Analysis, "Analysis"),
        (Self::Path, "Reading path"),
        (Self::Shortcuts, "Shortcuts"),
        (Self::Storage, "Storage & models"),
        (Self::System, "System"),
        (Self::About, "About & updates"),
        (Self::Method, "How analysis works"),
    ];
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Vocabulary {
    #[default]
    Overview,
    Anki,
    Levels,
    Lists,
    Manual,
    Learned,
    LookedUp,
    Names,
    Matching,
}

impl Vocabulary {
    pub const PAGES: &'static [(Self, &'static str)] = &[
        (Self::Overview, "Known words"),
        (Self::Anki, "Anki"),
        (Self::Levels, "Vocabulary levels"),
        (Self::Lists, "Imported lists"),
        (Self::Manual, "Manually marked words"),
        (Self::Learned, "Words learned from reading"),
        (Self::LookedUp, "Looked up"),
        (Self::Names, "Names & terms"),
        (Self::Matching, "Matching rules"),
    ];
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Statistics {
    #[default]
    Collection,
    Reading,
    Vocabulary,
}

/// The page owns its scroll area so that tables can use a bounded viewport.
pub(super) fn category<T: Copy + Eq + std::hash::Hash>(
    ui: &mut egui::Ui,
    current: &mut T,
    pages: &[(T, &'static str)],
) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_w = pages
        .iter()
        .map(|&(_, label)| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), font.clone(), egui::Color32::TRANSPARENT)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    let inner_right = 12_i8;
    let outer_right = 16_i8;
    let panel_w = (text_w
        + ui.spacing().button_padding.x * 2.0
        + ui.spacing().scroll.allocated_width()
        + f32::from(inner_right)
        + f32::from(outer_right)
        + 6.0)
        .ceil()
        .max(194.0);
    if ui.available_width() < panel_w + 476.0 {
        let title = pages.iter().find(|p| p.0 == *current).unwrap().1;
        egui::ComboBox::from_id_salt("category")
            .selected_text(title)
            .show_ui(ui, |ui| {
                for &(page, label) in pages {
                    ui.selectable_value(current, page, label);
                }
            });
        ui.separator();
    } else {
        egui::Panel::left("categories")
            .resizable(false)
            .exact_size(panel_w)
            .frame(
                egui::Frame::NONE
                    .inner_margin(egui::Margin {
                        right: inner_right,
                        ..Default::default()
                    })
                    .outer_margin(egui::Margin {
                        right: outer_right,
                        ..Default::default()
                    }),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("navigation")
                    .show(ui, |ui| {
                        for &(page, label) in pages {
                            ui.selectable_value(current, page, label);
                            ui.add_space(4.0);
                        }
                    });
            });
    }
}

/// Counts are distinct within each source. A word shared by three sources
/// contributes one to the overlap, just as it contributes one to the total.
#[derive(Default)]
pub(super) struct Breakdown {
    sources: [u64; 5],
    shared: u64,
    words: u64,
    characters: u64,
}

impl Breakdown {
    pub(super) fn count(settings: &known::Settings, merged: Option<&anki::Knowledge>) -> Self {
        use known::WordSource;
        let Some(merged) = merged else {
            return Self::default();
        };
        let mut membership = HashMap::<String, u8>::new();
        for (source, word) in settings.sourced_words(merged.fold) {
            let key = anki::fold(word, merged.fold);
            if key.is_empty() {
                continue;
            }
            *membership.entry(key).or_default() |= match source {
                WordSource::Levels => 2,
                WordSource::Lists => 4,
                WordSource::Manual => 8,
                WordSource::Reading => 16,
            };
        }
        let mut result = Self::default();
        for (word, status) in &merged.words {
            if !status.is_known() {
                continue;
            }
            result.words += 1;
            let mask = membership.get(word).copied().unwrap_or_default()
                | u8::from(matches!(status, Status::Young | Status::Mature));
            result.shared += u64::from(mask.count_ones() > 1);
            for (i, count) in result.sources.iter_mut().enumerate() {
                *count += u64::from(mask & (1 << i) != 0);
            }
        }
        result.characters = merged.chars.values().filter(|s| s.is_known()).count() as u64;
        result
    }
}

impl App {
    pub(super) fn vocabulary_overview(&mut self, ui: &mut egui::Ui) {
        let k = &mut self.known;
        let totals = k
            .breakdown
            .get_or_insert_with(|| Breakdown::count(&k.settings, k.merged.as_deref()));
        ui.heading(format!(
            "{} known words · {} characters",
            fmt_int(totals.words),
            fmt_int(totals.characters)
        ));
        egui::Grid::new("vocabulary-sources")
            .spacing([32.0, 5.0])
            .show(ui, |ui| {
                for (label, count) in [
                    "Anki",
                    "Vocabulary levels",
                    "Imported lists",
                    "Manually marked words",
                    "Reading",
                ]
                .into_iter()
                .zip(totals.sources)
                {
                    ui.label(label);
                    ui.strong(fmt_int(count));
                    ui.end_row();
                }
            });
        ui.weak(format!(
            "{} from multiple sources. Each word counts once in the total.",
            plural(totals.shared, "word")
        ));
        if !k.settings.is_empty() {
            ui.label(k.settings.label());
        }
    }

    pub(super) fn open_vocabulary(&mut self, page: Vocabulary, ctx: &egui::Context) {
        self.known.window = true;
        self.select_vocabulary(page, ctx);
    }

    pub(super) fn select_vocabulary(&mut self, page: Vocabulary, ctx: &egui::Context) {
        self.vocabulary = page;
        if page == Vocabulary::Anki && self.anki.col.is_none() && self.anki.rx.is_none() {
            self.anki_open_default(ctx);
        }
        if page == Vocabulary::Learned {
            self.read_words.scope = Some(read_words::Scope::All);
        }
    }

    pub(super) fn toggle_vocabulary(&mut self, page: Vocabulary, ctx: &egui::Context) {
        if self.known.window && self.vocabulary == page {
            self.known.window = false;
        } else {
            self.open_vocabulary(page, ctx);
        }
    }

    pub(super) fn reading_activity(&mut self) {
        self.show_history = true;
        self.history_tab = HistTab::Stats;
        self.statistics = Statistics::Reading;
    }

    pub(super) fn analysis_options(
        ui: &mut egui::Ui,
        analysis: &mut (SegmenterKind, InputOptions),
        txt: bool,
        tab: &mut Tab,
        preferences: &mut Preferences,
        settings_open: &mut bool,
    ) {
        ui.menu_button(
            icons::rich(ui, format!("Analysis options {CARET_DOWN}")),
            |ui| {
                ui.strong("Book language");
                for language in LanguageChoice::ALL {
                    ui.selectable_value(&mut analysis.1.language, language, language.label());
                }
                ui.separator();
                ui.strong("Chinese segmenter");
                for k in SegmenterKind::ALL {
                    ui.selectable_value(&mut analysis.0, k, k.label())
                        .on_hover_text(k.description());
                }
                if txt {
                    ui.separator();
                    ui.strong("Text encoding");
                    for enc in EncodingChoice::ALL {
                        ui.selectable_value(&mut analysis.1.encoding, enc, enc.label());
                    }
                }
                ui.separator();
                if ui.button("Book information").clicked() {
                    *tab = Tab::Notes;
                    ui.close();
                }
                if ui.button("Analysis settings…").clicked() {
                    *preferences = Preferences::Analysis;
                    *settings_open = true;
                    ui.close();
                }
            },
        );
    }
}
