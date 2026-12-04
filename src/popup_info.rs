//! What the dictionary popup's header says besides the dictionaries, as the
//! window keeps it: the word counts of the Library and of the book open in
//! the reader (worked out on threads of their own), the graded lists in use,
//! and the words looked up in the reader ([`crate::reading_stats::looked_up`]),
//! with the Vocabulary window's page listing them.

use crate::icons::{self, CHECK, X};
use crate::reader::word_info::WordCounts;
use crate::{App, fmt_int, palette, plural, reading_stats, search};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// The Library's counts: made from which profiles.
type LibKey = (bool, u64);
/// The open book's counts: its id and the profiles' version.
type BookKey = (String, u64);

/// The window's state for the popup's header and the Looked up page.
pub(crate) struct PopupInfo {
    lib: Option<(LibKey, Arc<WordCounts>)>,
    lib_job: Option<(LibKey, Receiver<WordCounts>)>,
    book: Option<(BookKey, Arc<WordCounts>)>,
    book_job: Option<(BookKey, Receiver<WordCounts>)>,
    /// The Looked up page: list words looked up at least this often.
    pub(crate) min_count: u32,
    pub(crate) hide_known: bool,
    pub(crate) filter: String,
}

impl Default for PopupInfo {
    fn default() -> Self {
        PopupInfo {
            lib: None,
            lib_job: None,
            book: None,
            book_job: None,
            min_count: 3,
            hide_known: true,
            filter: String::new(),
        }
    }
}

/// Count `paths` on a thread of its own.
fn count(ctx: &egui::Context, paths: Vec<PathBuf>) -> Receiver<WordCounts> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("word-counts".into())
        .spawn(move || {
            let _ = tx.send(WordCounts::of_profiles(&paths));
            ctx.request_repaint();
        });
    rx
}

impl App {
    /// Once a frame: bring the counts up to date (not while books are being
    /// analysed one after another) and hand the popup what its header shows.
    pub(crate) fn popup_word_info(&mut self, ctx: &egui::Context) {
        let korean = self.vocabulary_korean();
        let info = &mut self.popup_info;
        if let Some((k, rx)) = &info.lib_job
            && let Ok(c) = rx.try_recv()
        {
            info.lib = Some((*k, Arc::new(c)));
            info.lib_job = None;
        }
        if let Some((k, rx)) = &info.book_job
            && let Ok(c) = rx.try_recv()
        {
            info.book = Some((k.clone(), Arc::new(c)));
            info.book_job = None;
        }
        // Counted only for the popup: not while it doesn't show them.
        if self.app_dict.settings.show_counts && self.app_dict.has_terms() && self.batch.is_none() {
            let version = self.profiles_version;
            let key = (korean, version);
            let have_now = self.popup_info.lib.as_ref().is_some_and(|(k, _)| *k == key)
                || self
                    .popup_info
                    .lib_job
                    .as_ref()
                    .is_some_and(|(k, _)| *k == key);
            if !have_now {
                let paths = self
                    .history
                    .rows(korean)
                    .iter()
                    .map(|e| self.history.profile(&e.id))
                    .collect();
                self.popup_info.lib_job = Some((key, count(ctx, paths)));
            }
            let book: Option<BookKey> = self
                .reader
                .as_ref()
                .map(|r| r.book_id().to_owned())
                .filter(|id| self.history.find(id).is_some())
                .map(|id| (id, version));
            let info = &mut self.popup_info;
            match book {
                None => info.book = None,
                Some(k) => {
                    let have = info.book.as_ref().is_some_and(|(b, _)| *b == k)
                        || info.book_job.as_ref().is_some_and(|(b, _)| *b == k);
                    if !have {
                        let path = self.history.profile(&k.0);
                        info.book_job = Some((k, count(ctx, vec![path])));
                    }
                }
            }
        }
        let info = &self.popup_info;
        let book = info
            .book
            .as_ref()
            .filter(|(k, _)| self.reader.as_ref().is_some_and(|r| r.book_id() == k.0))
            .map(|(_, c)| c.clone())
            .filter(|c| c.books > 0);
        self.app_dict.set_word_info(
            korean,
            self.known.settings.level_lists(),
            info.lib
                .as_ref()
                .filter(|(k, _)| k.0 == korean)
                .map(|(_, c)| c.clone()),
            book,
        );
    }

    /// Count the words just looked up on the reader's pages, in book `book`.
    pub(crate) fn count_lookups(&mut self, book: &str) {
        let words = self.app_dict.take_looked_up();
        if words.is_empty() {
            return;
        }
        let now = reading_stats::now() as u64;
        let mut counted = false;
        for (w, korean) in words {
            counted |= reading_stats::looked_up(&w, book, now, korean);
        }
        if counted && let Err(e) = reading_stats::save() {
            self.set_error("reading stats", e);
        }
    }

    /// Vocabulary › Looked up: the words looked up in the reader, most often
    /// first, to mark known or forget.
    pub(crate) fn looked_up_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        const ROW_H: f32 = 26.0;
        ui.label(
            RichText::new(
                "Words you looked up in the reader's dictionary popup: each popup shown for a second \
                 counts. Words you keep looking up are worth learning.",
            )
            .weak(),
        );
        let korean = self.vocabulary_korean();
        let all = reading_stats::lookups(korean);
        let known = if korean {
            &self.known.korean_merged
        } else {
            &self.known.merged
        };
        let marked = if korean {
            &self.known.korean_marked
        } else {
            &self.known.marked_set
        };
        let is_known =
            |w: &str| marked.contains(w) || known.as_ref().is_some_and(|k| k.word(w).is_known());
        let st = &mut self.popup_info;
        ui.horizontal_wrapped(|ui| {
            ui.label("Looked up at least");
            ui.add(
                egui::DragValue::new(&mut st.min_count)
                    .range(1..=99)
                    .suffix("×"),
            );
            ui.checkbox(&mut st.hide_known, "Hide known words");
            ui.add_space(12.0);
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut st.filter)
                    .hint_text("Search words")
                    .desired_width(160.0),
            );
        });
        let q = search::Query::new(&st.filter);
        let mut rows: Vec<&reading_stats::LookedUp> = all
            .iter()
            .filter(|l| {
                l.count >= st.min_count
                    && !(st.hide_known && is_known(&l.word))
                    && q.matches([l.word.as_str()])
            })
            .collect();
        rows.sort_by(|a, b| b.count.cmp(&a.count).then(b.last.cmp(&a.last)));
        ui.label(
            RichText::new(format!(
                "{} of {} looked up",
                fmt_int(rows.len() as u64),
                plural(all.len() as u64, "word")
            ))
            .weak(),
        );
        if rows.is_empty() {
            ui.weak(if all.is_empty() {
                "Nothing looked up yet. Words you look up in the reader's popup are listed here."
            } else {
                "No words match."
            });
            return;
        }
        let titles: std::collections::HashMap<&str, &str> = self
            .history
            .rows(korean)
            .iter()
            .map(|e| (e.id.as_str(), e.title.as_str()))
            .collect();
        let mut mark: Option<String> = None;
        let mut forget: Option<String> = None;
        let fit = palette::fitter(ui);
        TableBuilder::new(ui)
            .id_salt("looked-up")
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .striped(true)
            .column(
                Column::initial(fit(140.0))
                    .at_least(80.0)
                    .resizable(true)
                    .clip(true),
            )
            .column(Column::exact(fit(90.0)))
            .column(Column::exact(fit(100.0)))
            .column(
                Column::initial(fit(240.0))
                    .at_least(80.0)
                    .resizable(true)
                    .clip(true),
            )
            .column(Column::remainder().at_least(fit(150.0)))
            .header(fit(24.0), |mut h| {
                for t in ["Word", "Looked up", "Last", "Book", ""] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|body| {
                body.rows(fit(ROW_H), rows.len(), |mut row| {
                    let l = rows[row.index()];
                    row.col(|ui| {
                        ui.label(RichText::new(&l.word).size(fit(16.0)));
                    });
                    row.col(|ui| {
                        ui.label(format!("{}×", l.count))
                            .on_hover_text(format!("First on {}", reading_stats::date_of(l.first)));
                    });
                    row.col(|ui| {
                        ui.label(reading_stats::date_of(l.last));
                    });
                    row.col(|ui| {
                        ui.label(titles.get(l.book.as_str()).copied().unwrap_or(""));
                    });
                    row.col(|ui| {
                        if is_known(&l.word) {
                            ui.weak("Known");
                        } else if ui
                            .small_button(icons::rich(ui, format!("{CHECK} Mark known")))
                            .clicked()
                        {
                            mark = Some(l.word.clone());
                        }
                        if ui
                            .small_button(icons::rich(ui, format!("{X} Forget")))
                            .on_hover_text("Remove it from this list and its count")
                            .clicked()
                        {
                            forget = Some(l.word.clone());
                        }
                    });
                });
            });
        if let Some(w) = mark {
            let fold = self.anki.settings.match_across_scripts;
            self.edit_known(ctx, |k| {
                if korean {
                    k.mark_korean(&w, true)
                } else {
                    k.set_known_by_hand(&w, true, fold)
                }
            });
        }
        if let Some(w) = forget {
            reading_stats::forget_lookup(&w, korean);
            if let Err(e) = reading_stats::save() {
                self.set_error("reading stats", e);
            }
        }
    }
}
