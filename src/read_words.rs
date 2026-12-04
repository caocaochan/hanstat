//! The Vocabulary window's learned words page: the words that marking books read
//! counts as known ([`known::ReadBook::words`], [`known::Settings::across`]),
//! to look through, search, and take back (mark not known) or restore
//! ([`known::Settings::taken_back`]).

use crate::icons::{self, ARROW_U_UP_LEFT, CHECK};
use crate::read_books::merged_knowledge;
use crate::shortcuts::Action;
use crate::{App, fmt_int, palette, plural, search};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use hanstat::anki::{self, Knowledge, Status};
use hanstat::{history, known};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Which words the tab lists.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Scope {
    /// The open book's words that reading made known.
    Book,
    /// Every word reading made known.
    All,
}

/// The tab's state (not saved).
#[derive(Default)]
pub(crate) struct State {
    pub(crate) focus_search: bool,
    /// `None`: the open book's words.
    pub(crate) scope: Option<Scope>,
    filter: String,
    /// List the words taken back too.
    show_back: bool,
    cache: Option<Cache>,
    /// Rows the filter lets through: (cache key, filter, show_back) → indices.
    shown: Option<((u64, String, bool), Vec<usize>)>,
}

struct Cache {
    key: u64,
    rows: Vec<Row>,
}

/// A word reading made known.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) word: String,
    /// The books read that took it, as indices into [`known::Settings::read`].
    pub(crate) books: Vec<usize>,
    /// Known from no book alone but from the books read together.
    pub(crate) across: bool,
    /// Its occurrences in the open book.
    pub(crate) here: Option<u32>,
    pub(crate) back: bool,
    /// What else makes it known.
    pub(crate) other: Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Other {
    None,
    /// Marked known with +.
    Marked,
    /// A ticked level or an imported word list.
    Listed,
    Anki(Status),
}

impl Other {
    fn text(self) -> Option<String> {
        Some(match self {
            Other::None => return None,
            Other::Marked => "marked with +".to_owned(),
            Other::Listed => "a level or word list".to_owned(),
            Other::Anki(s) => format!("Anki ({})", s.label()),
        })
    }
}

/// The rows for `scope`: `marks` are the books read, `across` the words they
/// teach together, `book` the open book's word counts (most frequent first).
/// `other` says what else makes a word known. Words are told apart as
/// `fold` matches them. The open book's words come in its order; all words
/// newest book first, then those across books.
pub(crate) fn rows(
    scope: Scope,
    s: &known::Settings,
    book: &[(String, u32)],
    fold: bool,
    korean: bool,
    other: impl Fn(&str) -> Other,
) -> Vec<Row> {
    // Folded word → its row.
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut all: Vec<Row> = Vec::new();
    for (i, m) in s
        .read
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, m)| !m.no_words && m.korean == korean)
    {
        for w in &m.words {
            let k = anki::fold(w, fold);
            match at.get(&k) {
                Some(&r) => {
                    if all[r].books.last() != Some(&i) {
                        all[r].books.push(i);
                    }
                }
                None => {
                    at.insert(k, all.len());
                    all.push(Row {
                        word: w.clone(),
                        books: vec![i],
                        across: false,
                        here: None,
                        back: false,
                        other: Other::None,
                    });
                }
            }
        }
    }
    for w in if korean { &s.korean.across } else { &s.across } {
        let k = anki::fold(w, fold);
        if let Some(&r) = at.get(&k) {
            all[r].across = true;
            continue;
        }
        at.insert(k, all.len());
        all.push(Row {
            word: w.clone(),
            books: Vec::new(),
            across: true,
            here: None,
            back: false,
            other: Other::None,
        });
    }
    let mut out = match scope {
        Scope::All => {
            let here: HashMap<String, u32> = book
                .iter()
                .map(|(w, n)| (anki::fold(w, fold), *n))
                .collect();
            for r in &mut all {
                r.here = here.get(&anki::fold(&r.word, fold)).copied();
            }
            all
        }
        Scope::Book => {
            let mut out = Vec::new();
            let mut taken = vec![false; all.len()];
            for (w, n) in book {
                if let Some(&r) = at.get(&anki::fold(w, fold))
                    && !std::mem::replace(&mut taken[r], true)
                {
                    let mut row = all[r].clone();
                    row.here = Some(*n);
                    out.push(row);
                }
            }
            out
        }
    };
    for r in &mut out {
        r.back = if korean {
            s.korean.taken_back.contains(&r.word)
        } else {
            s.is_taken_back(&r.word, fold)
        };
        r.other = other(&r.word);
    }
    out
}

impl App {
    /// The learned words page can open before the first book is loaded.
    pub(crate) fn read_words_tab(&mut self, ui: &mut egui::Ui) {
        const ROW_H: f32 = 26.0;
        let korean = self.vocabulary_korean();
        let report = self
            .report
            .as_ref()
            .filter(|r| r.segmenter.is_korean() == korean);
        let fold = !korean && self.anki.settings.match_across_scripts;
        let id = report.and(self.report_id.clone());
        let mark = id
            .as_deref()
            .and_then(|id| self.known.settings.read_book(id))
            .cloned();
        let scope = if report.is_some() {
            self.read_words.scope.unwrap_or(Scope::Book)
        } else {
            Scope::All
        };

        // Rows, made again when what they show changed.
        let key = {
            let s = &self.known.settings;
            let mut h = std::hash::DefaultHasher::new();
            (
                scope,
                korean,
                &id,
                self.report_gen,
                fold,
                if korean { &s.korean.across } else { &s.across },
                if korean {
                    &s.korean.taken_back
                } else {
                    &s.taken_back
                },
                if korean { &s.korean.marked } else { &s.marked },
                s.levels.len() + s.hsk2021.len() + s.hsk2.len() + s.tocfl.len() + s.lists.len(),
                (if korean {
                    &self.known.korean_merged
                } else {
                    &self.known.merged
                })
                .as_ref()
                .map(|k| std::sync::Arc::as_ptr(k) as usize),
            )
                .hash(&mut h);
            for m in s.read.iter().filter(|m| m.korean == korean) {
                (&m.id, m.read, m.words.len(), m.no_words).hash(&mut h);
            }
            h.finish()
        };
        if self.read_words.cache.as_ref().is_none_or(|c| c.key != key) {
            let s = &self.known.settings;
            // What is known besides reading: Anki, the levels and lists.
            let rest = known::Settings {
                levels: s.levels.clone(),
                lists: s.lists.clone(),
                hsk2021: s.hsk2021.clone(),
                hsk2: s.hsk2.clone(),
                tocfl: s.tocfl.clone(),
                korean: known::KoreanSettings {
                    levels: s.korean.levels.clone(),
                    lists: s.korean.lists.clone(),
                    ..Default::default()
                },
                ..Default::default()
            };
            let elsewhere: Option<std::sync::Arc<Knowledge>> = if korean {
                let base = self
                    .anki
                    .korean
                    .as_deref()
                    .filter(|_| self.anki.settings.enabled);
                rest.korean_knowledge(base).map(std::sync::Arc::new)
            } else {
                merged_knowledge(&self.anki, &rest)
            };
            let other = |w: &str| {
                if if korean {
                    s.korean.marked.iter().any(|entry| entry == w)
                } else {
                    s.is_marked(w)
                } {
                    return Other::Marked;
                }
                match elsewhere.as_ref().map(|k| k.word(w)) {
                    Some(Status::Listed) => Other::Listed,
                    Some(st) if st.is_known() => Other::Anki(st),
                    _ => Other::None,
                }
            };
            let rows = rows(
                scope,
                s,
                report.map_or(&[], |r| r.word_freq.as_slice()),
                fold,
                korean,
                other,
            );
            self.read_words.cache = Some(Cache { key, rows });
        }

        // Above the table: what is listed, the search, what to do with it.
        let mut act: Option<(Vec<String>, bool)> = None;
        let mut open_mark = false;
        let st = &mut self.read_words;
        let rows = &st.cache.as_ref().unwrap().rows;
        let back_n = rows.iter().filter(|r| r.back).count();
        ui.horizontal_wrapped(|ui| {
            let mut sc = scope;
            if let Some(r) = report {
                ui.selectable_value(&mut sc, Scope::Book, "This book")
                    .on_hover_text(r.title.as_deref().unwrap_or("Words in the current book"));
            }
            ui.selectable_value(&mut sc, Scope::All, "All books read")
                .on_hover_text(
                    "Words counted as known from books marked as read, newest book first.",
                );
            if sc != scope {
                st.scope = Some(sc);
            }
            ui.add_space(12.0);
            ui.label("Search:");
            let f = ui.add(
                egui::TextEdit::singleline(&mut st.filter)
                    .hint_text("Search words")
                    .desired_width(180.0),
            );
            let f = f.on_hover_text(self.shortcuts.hint(
                ui.ctx(),
                Action::Filter,
                "Characters match in order. With wildcards, the whole word must match. \
                 * stands for any number of characters and ? for one. \
                 学* finds words starting with 学. 学? finds two-character words starting with 学.",
            ));
            Self::focus_filter_box(&mut st.focus_search, ui, &f, &st.filter);
            ui.checkbox(
                &mut st.show_back,
                format!("Show excluded words ({})", fmt_int(back_n as u64)),
            )
            .on_hover_text("Restore excluded words with the arrow.");
        });

        let shown_key = (key, st.filter.clone(), st.show_back);
        if st.shown.as_ref().is_none_or(|(k, _)| *k != shown_key) {
            let q = search::Query::new(&st.filter);
            let idx = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| (st.show_back || !r.back) && q.matches([r.word.as_str()]))
                .map(|(i, _)| i)
                .collect();
            st.shown = Some((shown_key, idx));
        }
        let shown = &st.shown.as_ref().unwrap().1;
        let counting = rows.iter().filter(|r| !r.back).count();

        // This book's mark.
        if scope == Scope::Book {
            ui.horizontal_wrapped(|ui| {
                match &mark {
                    Some(m) if m.no_words => {
                        ui.label(
                            RichText::new(format!(
                                "Marked read {} without counting its words. Those listed are known from other books read.",
                                history::age(m.read, history::now())
                            ))
                            .weak(),
                        );
                    }
                    Some(m) => {
                        ui.label(
                            RichText::new(format!(
                                "Marked read {}: it took {} ({}% of those it uses {}+ times). The rest listed are known from other books read.",
                                history::age(m.read, history::now()),
                                plural(m.words.len() as u64, "word"),
                                m.percent,
                                m.min_count
                            ))
                            .weak(),
                        );
                    }
                    None => {
                        ui.label(
                            RichText::new("Not marked read: the words listed are known from other books read.")
                                .weak(),
                        );
                    }
                }
                if id.is_some() {
                    let label = if mark.is_some() { "Edit reading status…".to_owned() } else { format!("{CHECK} Mark as read…") };
                    if ui.small_button(icons::rich(ui, label)).clicked() {
                        open_mark = true;
                    }
                }
            });
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} of {} known from reading",
                fmt_int(shown.iter().filter(|&&i| !rows[i].back).count() as u64),
                plural(counting as u64, "word")
            ));
            let takeable: Vec<String> = shown
                .iter()
                .filter(|&&i| !rows[i].back)
                .map(|&i| rows[i].word.clone())
                .collect();
            if !st.filter.trim().is_empty() && takeable.len() > 1 {
                let n = takeable.len();
                let b = ui.small_button(format!("Exclude {} shown", fmt_int(n as u64)));
                if palette::confirm_action(
                    &b,
                    format!(
                        "Exclude {} words from reading and remove their manual marks? Other sources still apply.",
                        fmt_int(n as u64)
                    ),
                    "Exclude from learned words",
                ) {
                    act = Some((takeable, true));
                }
            }
            let restorable: Vec<String> = shown
                .iter()
                .filter(|&&i| rows[i].back)
                .map(|&i| rows[i].word.clone())
                .collect();
            if restorable.len() > 1
                && ui
                    .small_button(format!(
                        "Restore the {} shown",
                        fmt_int(restorable.len() as u64)
                    ))
                    .clicked()
            {
                act = Some((restorable, false));
            }
        });
        if rows.is_empty() {
            let t = match scope {
                Scope::Book => "None of this book's words are known from reading.".to_owned(),
                Scope::All => format!(
                    "No words are known from reading yet. Mark a book read with {CHECK} in the Library to count its most frequent words as known."
                ),
            };
            ui.label(icons::rich(ui, RichText::new(t).weak()));
        } else if shown.is_empty() {
            ui.weak("No words match.");
        }

        // The table.
        let titles: Vec<&str> = self
            .known
            .settings
            .read
            .iter()
            .map(|m| m.title.as_str())
            .collect();
        let this = id
            .as_deref()
            .and_then(|id| self.known.settings.read.iter().position(|m| m.id == id));
        egui::ScrollArea::horizontal()
            .id_salt("read-words-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                let table = TableBuilder::new(ui)
                    .id_salt(("read-words", report.is_some()))
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .column(Column::exact(fit(34.0)))
                    .column(
                        Column::initial(fit(160.0))
                            .at_least(80.0)
                            .resizable(true)
                            .clip(true),
                    );
                let table = if report.is_some() {
                    table.column(Column::exact(fit(90.0)))
                } else {
                    table
                };
                table
                    .column(
                        Column::initial(fit(300.0))
                            .at_least(100.0)
                            .resizable(true)
                            .clip(true),
                    )
                    .column(Column::remainder().at_least(fit(160.0)))
                    .header(fit(24.0), |mut h| {
                        for (t, hover) in [
                            ("", ""),
                            ("Word", ""),
                            ("In this book", "Its occurrences in the open book"),
                            (
                                "From",
                                "Books that contributed this word, individually or across books",
                            ),
                            ("Status", ""),
                        ] {
                            if t == "In this book" && report.is_none() {
                                continue;
                            }
                            h.col(|ui| {
                                let r = ui.strong(t);
                                if !hover.is_empty() {
                                    r.on_hover_text(hover);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(ROW_H), shown.len(), |mut row| {
                            let r = &rows[shown[row.index()]];
                            row.col(|ui| {
                                if r.back {
                                    if ui
                                        .small_button(icons::rich(ui, ARROW_U_UP_LEFT.to_string()))
                                        .on_hover_text(
                                            "Count this word as known from reading again",
                                        )
                                        .clicked()
                                    {
                                        act = Some((vec![r.word.clone()], false));
                                    }
                                } else if ui
                                    .small_button("−")
                                    .on_hover_text(
                                        "Stop counting this word as known from reading and remove any manual mark. \
                                         A selected level, a word list or Anki may still count it as known.",
                                    )
                                    .clicked()
                                {
                                    act = Some((vec![r.word.clone()], true));
                                }
                            });
                            row.col(|ui| {
                                let t = RichText::new(&r.word).size(18.0);
                                ui.label(if r.back { t.weak().strikethrough() } else { t });
                            });
                            if report.is_some() {
                                row.col(|ui| {
                                    ui.label(r.here.map_or("–".to_owned(), |n| fmt_int(n as u64)));
                                });
                            }
                            row.col(|ui| {
                                let mut parts: Vec<&str> = r
                                    .books
                                    .iter()
                                    .map(|&i| {
                                        if Some(i) == this {
                                            "this book"
                                        } else {
                                            titles[i]
                                        }
                                    })
                                    .collect();
                                if r.across {
                                    parts.push("across books");
                                }
                                let text = parts.join(", ");
                                let l = ui.label(&text);
                                if parts.len() > 1 {
                                    l.on_hover_text(parts.join("\n"));
                                }
                            });
                            row.col(|ui| {
                                let also = r.other.text();
                                match (r.back, also) {
                                    (true, Some(o)) => {
                                        ui.label(
                                            RichText::new(format!("Excluded · still known: {o}"))
                                                .color(palette::warn()),
                                        );
                                    }
                                    (true, None) => {
                                        ui.label(RichText::new("Excluded · unknown").weak());
                                    }
                                    (false, Some(o)) => {
                                        ui.label(format!("Known · also {o}"));
                                    }
                                    (false, None) => {
                                        ui.label("Known");
                                    }
                                }
                            });
                        });
                    });
            });

        if open_mark && let Some(id) = &id {
            self.open_read_dialog(id);
        }
        if let Some((words, back)) = act {
            self.take_back(ui.ctx(), &words, back, korean);
        }
    }

    /// Take `words` back from the books read (`back`: and unmark a + mark),
    /// or restore them, and say what came of it.
    fn take_back(&mut self, ctx: &egui::Context, words: &[String], back: bool, korean: bool) {
        let fold = self.anki.settings.match_across_scripts;
        let mut unmarked = 0;
        self.edit_known(ctx, |k| {
            if korean {
                let mut changed = false;
                for w in words {
                    let had = k.korean.taken_back.contains(w);
                    if back && !had {
                        k.korean.taken_back.push(w.clone());
                    } else if !back && had {
                        k.korean.taken_back.retain(|entry| entry != w);
                    }
                    changed |= back != had;
                    if back {
                        unmarked += k.mark_korean(w, false) as usize;
                    }
                }
                return changed || unmarked > 0;
            }
            let n = k.set_taken_back(words.iter().map(String::as_str), back, fold);
            if back {
                for w in words {
                    unmarked += k.set_marked(w, false) as usize;
                }
            }
            n + unmarked > 0
        });
        let msg = match (words, back) {
            ([w], true) => {
                let still = (if korean {
                    &self.known.korean_merged
                } else {
                    &self.known.merged
                })
                .as_ref()
                .is_some_and(|k| k.word(w).is_known());
                if still {
                    format!("{w} still counts as known through a level, word list or Anki.")
                } else if unmarked > 0 {
                    format!("{w} is now unknown. Its manual mark was also removed.")
                } else {
                    format!("{w} is now unknown")
                }
            }
            ([w], false) => format!("{w} counts as known from reading again"),
            (ws, true) => format!("Excluded {} from reading", plural(ws.len() as u64, "word")),
            (ws, false) => format!("Restored {}", plural(ws.len() as u64, "word")),
        };
        self.toast = Some((msg, ctx.input(|i| i.time) + 4.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat::known::ReadBook;

    fn settings() -> known::Settings {
        let mut s = known::Settings::default();
        s.set_read(ReadBook {
            id: "old".into(),
            title: "Old".into(),
            words: vec!["他们".into(), "學習".into()],
            ..Default::default()
        });
        s.set_read(ReadBook {
            id: "none".into(),
            title: "None".into(),
            no_words: true,
            ..Default::default()
        });
        s.set_read(ReadBook {
            id: "new".into(),
            title: "New".into(),
            words: vec!["学习".into(), "朋友".into()],
            ..Default::default()
        });
        s.across = vec!["老师".into(), "学校".into()];
        s
    }

    fn words(r: &[Row]) -> Vec<&str> {
        r.iter().map(|r| r.word.as_str()).collect()
    }

    #[test]
    fn all_books_newest_first_then_across_folded_once() {
        let s = settings();
        let book = [("朋友".to_owned(), 7)];
        let r = rows(Scope::All, &s, &book, true, false, |_| Other::None);
        assert_eq!(words(&r), ["学习", "朋友", "他们", "老师", "学校"]);
        // 学习 and 學習 are one word, taken by both books (newest first).
        assert_eq!(r[0].books, [2, 0]);
        assert_eq!(r[1].here, Some(7));
        assert_eq!(r[2].here, None);
        assert!(r[3].across && r[3].books.is_empty());
        // Unfolded they are two.
        let r = rows(Scope::All, &s, &book, false, false, |_| Other::None);
        assert_eq!(words(&r), ["学习", "朋友", "他们", "學習", "老师", "学校"]);
    }

    #[test]
    fn this_book_lists_its_words_known_from_reading_in_its_order() {
        let mut s = settings();
        s.set_taken_back(["學習"], true, true);
        let book = [
            ("的".to_owned(), 50),
            ("学校".to_owned(), 20),
            ("學習".to_owned(), 9),
            ("朋友".to_owned(), 3),
        ];
        let r = rows(Scope::Book, &s, &book, true, false, |w| {
            if w == "朋友" {
                Other::Marked
            } else {
                Other::None
            }
        });
        assert_eq!(words(&r), ["学校", "学习", "朋友"]);
        assert_eq!(
            r.iter().map(|r| r.here).collect::<Vec<_>>(),
            [Some(20), Some(9), Some(3)]
        );
        assert!(r[0].across && !r[0].back);
        assert!(r[1].back, "taken back by its Traditional spelling");
        assert_eq!(r[2].other, Other::Marked);
    }
}
