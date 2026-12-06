//! Books marked read in the Library. Marking one counts the most frequent of
//! its words as known ([`known::ReadBook`], [`known::read_selection`]), takes
//! it off the reading path, and lists it in its own section of Library Stats.
//!
//! The marks live in the known-words file, with the words they added, so
//! unmarking a book takes back exactly those.

use crate::icons::{self, CHECK, GEAR, WARNING};
use crate::library_stats::{Tile, fmt_time, reading_minutes, tile_grid};
use crate::{AnkiState, App, fmt_int};
use eframe::egui::{self, RichText};
use hanstat::anki::Knowledge;
use hanstat::history;
use hanstat::known::{self, ReadBook};
use hanstat::profile::Profile;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// New words listed in the dialog, most frequent first.
const SHOW_NEW: usize = 80;

/// Word counts of a book read, as frozen when it was marked.
type Counts = Arc<Vec<(String, u32)>>;

/// The words the books read teach together ([`known::across_books`]), kept
/// in `known.json` as [`known::Settings::across`] and worked out again in the
/// background whenever the marks, the reading rule or the T/S matching change.
#[derive(Default)]
pub(crate) struct Across {
    /// What the last result was worked out from.
    key: Option<u64>,
    job: Option<(u64, Receiver<AcrossDone>)>,
    /// Word counts of the books read, by History id (their frozen copies).
    pub(crate) counts: Arc<HashMap<String, Counts>>,
    /// Books marked read with no word counts: marked before copies were
    /// kept, and no longer in the Library.
    missing: [usize; 2],
}

struct AcrossDone {
    counts: HashMap<String, Counts>,
    missing: [usize; 2],
    words: Vec<String>,
    korean: Vec<String>,
}

/// Of `marks`, those with word counts that count as known, as [`known::across_books`] takes them.
pub(crate) fn across_input<'a>(
    marks: &'a [ReadBook],
    counts: &'a HashMap<String, Counts>,
    korean: bool,
) -> Vec<known::ReadCounts<'a>> {
    marks
        .iter()
        .filter(|m| !m.no_words && m.korean == korean)
        .filter_map(|m| counts.get(&m.id).map(|c| (&c[..], &m.words[..])))
        .collect()
}

/// The Mark read window, for one book.
pub(crate) struct ReadDialog {
    id: String,
    title: String,
    /// A Korean book: marked read with its dates alone (it has no words).
    korean: bool,
    /// The book's word counts, most frequent first (its profile).
    words: Arc<Vec<(String, u32)>>,
    running: u64,
    /// Its words count as known; off: only marked read ([`ReadBook::no_words`]).
    count_words: bool,
    percent: u8,
    min_count: u32,
    /// What is known without this book's mark; `None`: nothing.
    before: Option<Arc<Knowledge>>,
    /// When it was marked read, if it is: the window edits that mark.
    marked: Option<u64>,
    /// Why "not known yet" may count too many.
    note: Option<String>,
    /// The other books read, as [`known::across_books`] takes them.
    others: Arc<Vec<(Counts, Vec<String>)>>,
    /// The words they teach together now, and what this mark would add:
    /// worked out for (percent, min_count).
    across_now: Arc<HashSet<String>>,
    across_new: Option<((u8, u32), usize)>,
    /// Working that out in the background, for (percent, min_count): it
    /// takes a while with many books read, so one at a time, for the rule
    /// as it is when the last one finishes (not every step of a drag).
    across_job: Option<((u8, u32), Receiver<usize>)>,
    /// Traditional and Simplified spellings count as one word.
    fold: bool,
    /// When it was read (day numbers), if given.
    started: Option<i32>,
    finished: Option<i32>,
    /// What 📆 Set picks for each: the first and last day read in the
    /// reader, or today.
    reader_days: (i32, i32),
    /// The book's Chinese characters.
    han: u64,
    /// Cached selection summary for `(percent, min_count)` so we don't re-sort
    /// 10k-40k words on every frame while the dialog is open.
    sel_cache: Option<SelCache>,
}

struct SelCache {
    rule: (u8, u32),
    sel_len: usize,
    often: usize,
    new_len: usize,
    new_sample: Vec<(String, u32)>,
    share: f64,
}

/// The dates picked in the Mark read window, or what is wrong with them.
fn check_dates(started: Option<i32>, finished: Option<i32>, today: i32) -> Result<(), String> {
    if started.max(finished).is_some_and(|d| d > today) {
        return Err("A date is after today.".to_owned());
    }
    if let (Some(a), Some(b)) = (started, finished)
        && b < a
    {
        return Err("The book is finished before it is started.".to_owned());
    }
    Ok(())
}

/// Anki (if on) plus the levels, word lists, marked words and books read:
/// what books are compared with.
pub(crate) fn merged_knowledge(anki: &AnkiState, k: &known::Settings) -> Option<Arc<Knowledge>> {
    let base = anki.knowledge.as_deref().filter(|_| anki.settings.enabled);
    if k.is_empty() {
        anki.knowledge.clone().filter(|_| anki.settings.enabled)
    } else {
        k.apply(base, anki.settings.match_across_scripts)
            .map(Arc::new)
    }
}

impl App {
    /// Every book marked read, by History id, with when it was marked.
    pub(crate) fn read_dates(&self) -> HashMap<String, u64> {
        self.known
            .settings
            .read
            .iter()
            .map(|b| (b.id.clone(), b.read))
            .collect()
    }

    /// Change the known words with `f` (which says whether it changed
    /// anything), save them, and bring what depends on them up to date.
    pub(crate) fn edit_known(
        &mut self,
        ctx: &egui::Context,
        f: impl FnOnce(&mut known::Settings) -> bool,
    ) {
        if f(&mut self.known.settings) {
            self.known_changed(ctx);
            if let Some(e) = &self.known.error {
                self.history_error = Some(e.clone());
            }
        }
    }

    /// Apply the current reading rule to every selected book with word data.
    pub(crate) fn mark_books_read(&mut self, ids: &BTreeSet<String>, ctx: &egui::Context) {
        let (percent, min_count) = (
            self.plan.settings.read_percent,
            self.plan.settings.read_min_count,
        );
        let marked = self.read_dates();
        let read = history::now();
        let mut marks = Vec::new();
        let mut missing = Vec::new();
        for entry in self.history.all() {
            if !ids.contains(&entry.id) || marked.contains_key(&entry.id) {
                continue;
            }
            let korean = entry.stats.language.is_korean();
            let profile = Profile::load(&self.history.profile(&entry.id));
            if profile.is_none() && !korean {
                missing.push(entry.title.clone());
                continue;
            }
            let counts = profile.as_ref().map_or(&[][..], |p| p.words.as_slice());
            let words: Vec<_> = known::read_selection(counts, percent, min_count)
                .into_iter()
                .map(|(word, _)| word.clone())
                .collect();
            let added = words
                .iter()
                .filter(|word| {
                    if korean {
                        &self.known.korean_merged
                    } else {
                        &self.known.merged
                    }
                    .as_ref()
                    .is_none_or(|k| !k.word(word).is_known())
                })
                .count();
            marks.push(ReadBook {
                id: entry.id.clone(),
                korean,
                title: entry.title.clone(),
                read,
                percent,
                min_count,
                words,
                no_words: profile.is_none(),
                added,
                started: None,
                finished: None,
                han: entry.stats.han_total,
            });
        }
        let count = marks.len();
        if count > 0 {
            self.edit_known(ctx, |k| {
                k.read.extend(marks);
                true
            });
            self.toast = Some((
                format!("Marked {} as read", crate::plural(count as u64, "book")),
                ctx.input(|i| i.time) + 4.0,
            ));
        }
        if let Some(first) = missing.first() {
            let detail = if missing.len() == 1 {
                format!("“{first}” has no word data.")
            } else {
                format!(
                    "{} books have no word data, including “{first}”.",
                    missing.len()
                )
            };
            self.set_error(
                "mark as read",
                format!("{detail} Open or recalculate them first."),
            );
        }
    }

    pub(crate) fn unmark_books_read<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        ctx: &egui::Context,
    ) -> usize {
        let ids: HashSet<_> = ids.into_iter().collect();
        let mut unmarked = Vec::new();
        self.edit_known(ctx, |k| {
            k.read.retain(|book| {
                if ids.contains(book.id.as_str()) {
                    unmarked.push(book.id.clone());
                    false
                } else {
                    true
                }
            });
            !unmarked.is_empty()
        });
        let path = history::History::path();
        for id in &unmarked {
            // Marked again, it is copied again as it is then.
            let _ = std::fs::remove_file(hanstat::profile::read_copy_path_in(&path, id));
        }
        unmarked.len()
    }

    /// Open the Mark read window for Library book `id`.
    pub(crate) fn open_read_dialog(&mut self, id: &str) {
        let Some(e) = self.history.find(id) else {
            return;
        };
        let title = e.title.clone();
        let korean = e.stats.language.is_korean();
        let words = match Profile::load(&self.history.profile(id)) {
            Some(p) => p.words,
            None if korean => Vec::new(),
            None => {
                self.history_error = Some(format!(
                    "{title} has no word data yet: open it (or recalculate the Library) first."
                ));
                return;
            }
        };
        let mut k = self.known.settings.clone();
        let mark = k.read_book(id).cloned();
        k.unset_read(id);
        let before = if korean {
            k.korean_knowledge(
                self.anki
                    .korean
                    .as_deref()
                    .filter(|_| self.anki.settings.enabled),
            )
            .map(Arc::new)
        } else {
            merged_knowledge(&self.anki, &k)
        };
        let note = (self.anki.rx.is_some() || self.anki.dirty).then(|| {
            "Anki is still loading. Some words you know may appear as unknown.".to_owned()
        });
        let running = words.iter().map(|(_, n)| *n as u64).sum();
        let reader_days = {
            use crate::reading_stats as rs;
            let now = rs::now();
            rs::with(|s| {
                let today = rs::local_day(now, s.settings.day_start_hour);
                let days = s.books.get(id).map(|b| {
                    let mut read = b
                        .days
                        .iter()
                        .filter(|(_, d)| s.settings.goal_day(d).read_chars > 0);
                    let first = read.next().map(|(k, _)| *k);
                    (first, read.next_back().map(|(k, _)| *k).or(first))
                });
                match days {
                    Some((Some(a), Some(b))) => (a, b),
                    _ => (today, today),
                }
            })
        };
        let others: Vec<(Counts, Vec<String>)> = k
            .read
            .iter()
            .filter(|m| !m.no_words && m.korean == korean)
            .filter_map(|m| {
                self.across
                    .counts
                    .get(&m.id)
                    .map(|c| (c.clone(), m.words.clone()))
            })
            .collect();
        let across_words = if korean {
            &self.known.settings.korean.across
        } else {
            &self.known.settings.across
        };
        let across_now: HashSet<String> = across_words.iter().cloned().collect();
        let count_words = !words.is_empty() && mark.as_ref().is_none_or(|m| !m.no_words);
        self.read_dialog = Some(ReadDialog {
            id: id.to_owned(),
            title,
            korean,
            words: Arc::new(words),
            running,
            count_words,
            percent: mark
                .as_ref()
                .map_or(self.plan.settings.read_percent, |m| m.percent),
            min_count: mark
                .as_ref()
                .map_or(self.plan.settings.read_min_count, |m| m.min_count),
            before,
            marked: mark.as_ref().map(|m| m.read),
            note,
            others: Arc::new(others),
            across_now: Arc::new(across_now),
            across_new: None,
            across_job: None,
            fold: self.anki.settings.match_across_scripts,
            started: mark.as_ref().and_then(|m| m.started),
            finished: mark.as_ref().and_then(|m| m.finished),
            reader_days,
            han: e.stats.han_total,
            sel_cache: None,
        });
    }

    /// The Mark read window, while open.
    pub(crate) fn read_window(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.read_dialog else {
            return;
        };
        let mut open = true;
        let mut act: Option<ReadAct> = None;
        let max_inner = crate::palette::popup_max_inner(ctx, crate::palette::popup_bounds(ctx));
        crate::palette::popup_window(ctx, format!("Mark as read: {}", d.title))
            .id(egui::Id::unique("read_dialog"))
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0_f32.min(max_inner.x))
            .show(ctx, |ui| {
                if !d.words.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut d.count_words, "Count as known the").on_hover_text(
                        "Untick to mark the book read without counting any of its words as known",
                    );
                    ui.add_enabled(
                        d.count_words,
                        egui::DragValue::new(&mut d.percent)
                            .range(1..=100)
                            .suffix("%"),
                    );
                    ui.label("most frequent of the words it uses at least");
                    ui.add_enabled(
                        d.count_words,
                        egui::DragValue::new(&mut d.min_count)
                            .range(1..=10_000)
                            .speed(0.2),
                    );
                    ui.label(if d.min_count == 1 { "time." } else { "times." });
                });
                if d.count_words {
                    d.selection_preview(ui);
                }
                ui.add_space(4.0);
                }
                ui.label(
                    RichText::new(if d.count_words {
                        "These words count as known (\"Word list\") in every book, and the book leaves the reading path; \
                         it stays in the Library and its statistics. They don't change how books are segmented. \
                         Unmarking the book takes them back, except where something else marks them known."
                    } else {
                        "The book leaves the reading path and stays in the Library and its statistics. \
                         None of its words count as known because of it."
                    })
                    .weak()
                    .small(),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Read from");
                    let (a, b) = d.reader_days;
                    let tip_a = format!("{}; change it with the calendar", crate::reading_stats::long_date(a));
                    let tip_b = format!("{}; change it with the calendar", crate::reading_stats::long_date(b));
                    crate::library_books::day_picker_from(ui, &mut d.started, "read_started", a, &tip_a);
                    ui.label("to");
                    crate::library_books::day_picker_from(ui, &mut d.finished, "read_finished", b, &tip_b);
                    ui.label(RichText::new("(optional)").weak()).on_hover_text(
                        "For reading outside 夜读, the Reading activity chart \
                         \"Characters read over time\" spreads the book's characters evenly over these days, \
                         less what the reader timed. A start alone runs to the day it was marked read; \
                         a finish alone is one day.",
                    );
                });
                let today = {
                    let now = crate::reading_stats::now();
                    crate::reading_stats::with(|s| {
                        crate::reading_stats::local_day(now, s.settings.day_start_hour)
                    })
                };
                let dates = check_dates(d.started, d.finished, today);
                if let Err(e) = &dates {
                    ui.colored_label(crate::palette::warn(), e);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let label = if d.marked.is_some() { "Save".to_owned() } else { format!("{CHECK} Mark as read") };
                    if ui.add_enabled(dates.is_ok(), egui::Button::new(icons::rich(ui, label))).clicked()
                    {
                        let (mut words, mut added) = (Vec::new(), 0);
                        if d.count_words {
                            let sel = known::read_selection(&d.words, d.percent, d.min_count);
                            words = sel.iter().map(|(w, _)| w.clone()).collect();
                            added = d.sel_cache.as_ref().map_or(0, |c| c.new_len);
                        }
                        act = Some(ReadAct::Mark(ReadBook {
                            id: d.id.clone(),
                            korean: d.korean,
                            title: d.title.clone(),
                            read: d.marked.unwrap_or_else(history::now),
                            percent: d.percent,
                            min_count: d.min_count,
                            words,
                            no_words: !d.count_words,
                            added,
                            started: d.started,
                            finished: d.finished,
                            han: d.han,
                        }));
                    }
                    if let Some(t) = d.marked {
                        if ui
                            .button("Unmark read")
                            .on_hover_text("Put it back on the reading path and take back its words")
                            .clicked()
                        {
                            act = Some(ReadAct::Unmark);
                        }
                        ui.label(
                            RichText::new(format!("Marked read {}", history::age(t, history::now())))
                                .weak(),
                        )
                        .on_hover_text(history::date_time(t));
                    }
                    if ui.button("Cancel").clicked() {
                        act = Some(ReadAct::Cancel);
                    }
                });
            });
        let (id, title) = (d.id.clone(), d.title.clone());
        let time = ctx.input(|i| i.time);
        match act {
            None if open => {}
            None | Some(ReadAct::Cancel) => self.read_dialog = None,
            Some(ReadAct::Mark(b)) => {
                self.read_dialog = None;
                if !b.no_words
                    && (b.percent, b.min_count)
                        != (
                            self.plan.settings.read_percent,
                            self.plan.settings.read_min_count,
                        )
                {
                    self.plan.settings.read_percent = b.percent;
                    self.plan.settings.read_min_count = b.min_count;
                    if let Err(e) = self.plan.settings.save() {
                        self.history_error = Some(e);
                    }
                }
                let msg = if b.no_words {
                    format!("Marked {title} read")
                } else {
                    format!(
                        "Marked {title} read: {}, {} new",
                        crate::plural(b.words.len() as u64, "word"),
                        fmt_int(b.added as u64)
                    )
                };
                self.edit_known(ctx, |k| {
                    let changed = k.read_book(&b.id) != Some(&b);
                    k.set_read(b);
                    changed
                });
                self.toast = Some((msg, time + 3.0));
            }
            Some(ReadAct::Unmark) => {
                self.read_dialog = None;
                self.unmark_books_read([id.as_str()], ctx);
                self.toast = Some((format!("Unmarked {title}"), time + 3.0));
            }
        }
    }

    /// Keep [`known::Settings::across`] up to date with the books marked
    /// read, the reading rule ([`crate::plan::Settings::read_min_count`]) and
    /// the T/S matching: worked out in the background, then saved.
    pub(crate) fn poll_across(&mut self, ctx: &egui::Context) {
        use std::hash::{Hash, Hasher};
        let fold = self.anki.settings.match_across_scripts;
        let min_count = self.plan.settings.read_min_count;
        // Every frame: what tells marks apart, not their words.
        let key = {
            let mut h = std::hash::DefaultHasher::new();
            (fold, min_count).hash(&mut h);
            for m in &self.known.settings.read {
                (
                    &m.id,
                    m.read,
                    m.percent,
                    m.min_count,
                    m.no_words,
                    m.korean,
                    m.words.len(),
                )
                    .hash(&mut h);
            }
            h.finish()
        };
        if self.across.key == Some(key) {
            return;
        }
        if let Some((k, rx)) = &self.across.job {
            let current = *k == key;
            let done = match rx.try_recv() {
                Ok(done) if current => done,
                Err(TryRecvError::Disconnected) if current => return,
                // One at a time: dragging the rule starts no thread per step.
                Err(TryRecvError::Empty) => return,
                // Worked out for marks or a rule changed since: again, below.
                Ok(_) | Err(TryRecvError::Disconnected) => {
                    self.across.job = None;
                    return self.poll_across(ctx);
                }
            };
            self.across.job = None;
            self.across.key = Some(key);
            self.across.counts = Arc::new(done.counts);
            self.across.missing = done.missing;
            let words = done.words;
            let korean = done.korean;
            self.edit_known(ctx, |k| {
                let changed = k.across != words || k.korean.across != korean;
                k.across = words;
                k.korean.across = korean;
                changed
            });
            return;
        }
        // Start (again, for what changed meanwhile).
        let marks = self.known.settings.read.clone();
        let had = self.across.counts.clone();
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let hist = history::History::path();
            let mut counts: HashMap<String, Counts> = HashMap::new();
            let mut missing = [0; 2];
            for m in marks.iter().filter(|m| !m.no_words) {
                if let Some(c) = had.get(&m.id) {
                    counts.insert(m.id.clone(), c.clone());
                    continue;
                }
                let copy = hanstat::profile::read_copy_path_in(&hist, &m.id);
                // Marked before copies were kept (or just now): copied from
                // the Library's word data while it is there.
                if !copy.is_file()
                    && let Ok(b) = hanstat::saver::read(&hanstat::profile::path_in(&hist, &m.id))
                {
                    let _ = std::fs::create_dir_all(copy.parent().unwrap());
                    let _ = hanstat::saver::write(&copy, b);
                }
                match Profile::load(&copy) {
                    Some(p) => {
                        counts.insert(m.id.clone(), Arc::new(p.words));
                    }
                    None => missing[usize::from(m.korean)] += 1,
                }
            }
            let words = known::across_books(&across_input(&marks, &counts, false), min_count, fold);
            let korean =
                known::across_books(&across_input(&marks, &counts, true), min_count, false);
            let _ = tx.send(AcrossDone {
                counts,
                missing,
                words,
                korean,
            });
            ctx.request_repaint();
        });
        self.across.job = Some((key, rx));
    }

    /// Library Stats: the books marked read.
    pub(crate) fn read_section(&self, ui: &mut egui::Ui, entries: &[&history::Entry]) {
        let korean = self.settings.library_korean;
        let marks: Vec<_> = self
            .known
            .settings
            .read
            .iter()
            .filter(|m| m.korean == korean)
            .collect();
        ui.add_space(10.0);
        ui.label(RichText::new("Books read").size(16.0).strong());
        if marks.is_empty() {
            ui.label(icons::rich(
                ui,
                RichText::new(format!("None yet. Mark a book read with {CHECK} in the Read column of the Library's Books tab."))
                    .weak(),
            ));
            return;
        }
        let by_id: HashMap<&str, &history::Entry> =
            entries.iter().map(|e| (e.id.as_str(), *e)).collect();
        let in_lib: Vec<&history::Entry> = marks
            .iter()
            .filter_map(|m| by_id.get(m.id.as_str()).copied())
            .collect();
        let speeds = if korean {
            f64::from(self.ko_cpm())
        } else {
            self.speeds()
        };
        let len = |s: &history::Stats| s.han_total;
        let read_len: u64 = in_lib.iter().map(|e| len(&e.stats)).sum();
        let all_len: u64 = entries.iter().map(|e| len(&e.stats)).sum();
        let read_mins: f64 = in_lib
            .iter()
            .map(|e| reading_minutes(&e.stats, speeds))
            .sum();
        let distinct_len: usize = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            marks.len().hash(&mut h);
            for m in &marks {
                m.id.hash(&mut h);
                m.read.hash(&mut h);
                m.words.len().hash(&mut h);
            }
            let key = h.finish();
            let id = egui::Id::unique(("read_books_distinct_words", korean));
            if let Some((k, n)) = ui.ctx().data(|d| d.get_temp::<(u64, usize)>(id))
                && k == key
            {
                n
            } else {
                let distinct: HashSet<&str> = marks
                    .iter()
                    .flat_map(|m| m.words.iter().map(String::as_str))
                    .collect();
                let n = distinct.len();
                ui.ctx().data_mut(|d| d.insert_temp(id, (key, n)));
                n
            }
        };
        let added: usize = marks.iter().map(|m| m.added).sum();
        let pct = |a: u64, b: u64| {
            if b == 0 {
                0.0
            } else {
                a as f64 * 100.0 / b as f64
            }
        };
        ui.add_space(4.0);
        tile_grid(
            ui,
            vec![
                Tile::new(
                    "Books",
                    RichText::new(fmt_int(marks.len() as u64)),
                    format!("of the {}", crate::plural(entries.len() as u64, "book")),
                ),
                Tile::new(
                    if korean { "Hangul syllables read" } else { "Characters read" },
                    RichText::new(fmt_int(read_len)),
                    format!("{:.1}% of the collection's length", pct(read_len, all_len)),
                )
                .hover("Of the books marked read that are still in the Library"),
                Tile::new(
                    "Time read",
                    RichText::new(fmt_time(read_mins)),
                    format!("at the speeds set in {GEAR}"),
                ),
                Tile::new(
                    "Words from them",
                    RichText::new(fmt_int(distinct_len as u64)),
                    format!("{} were new when marked", fmt_int(added as u64)),
                )
                .hover("Unique words counted as known from each book marked as read. A word that is new in two books counts once for each book."),
                Tile::new(
                    "Across books",
                    RichText::new(fmt_int(if korean {
                        self.known.settings.korean.across.len()
                    } else {
                        self.known.settings.across.len()
                    } as u64)),
                    format!("met {}+ times in two or more", self.plan.settings.read_min_count),
                )
                .hover("Words none of the books took on its own that count as known because the books read use them, together, often enough"),
            ],
        );
        let missing = self.across.missing[usize::from(korean)];
        if missing > 0 {
            ui.label(
                RichText::new(format!(
                    "{} {} marked read before word counts were kept with the mark and no longer in the Library: {} words count, but not towards words across books.",
                    fmt_int(missing as u64),
                    if missing == 1 { "book was" } else { "books were" },
                    if missing == 1 { "its" } else { "their" },
                ))
                .weak(),
            );
        }
        ui.add_space(6.0);
        egui::Grid::new("read_books")
            .striped(true)
            .spacing([24.0, 4.0])
            .show(ui, |ui| {
                for h in ["Book", "Marked read", "Words taken", "Words", "New then"] {
                    ui.strong(h);
                }
                ui.end_row();
                let now = history::now();
                // Newest first.
                for m in marks.iter().rev() {
                    match by_id.get(m.id.as_str()) {
                        Some(e) => ui.label(&e.title),
                        None => ui
                            .label(RichText::new(&m.title).weak())
                            .on_hover_text(if m.no_words {
                            "No longer in the Library (unmark it in the Known words window)"
                        } else {
                            "No longer in the Library; its words still count as known (unmark it in the Known words window)"
                        }),
                    };
                    ui.label(history::age(m.read, now))
                        .on_hover_text(history::date_time(m.read));
                    if m.no_words {
                        ui.label(RichText::new("none").weak());
                    } else {
                        ui.label(format!("{}% of {}+ times", m.percent, m.min_count));
                    }
                    ui.label(fmt_int(m.words.len() as u64));
                    ui.label(fmt_int(m.added as u64));
                    ui.end_row();
                }
            });
    }
}

impl ReadDialog {
    /// What the rule selects: how many words, what they cover, which are new.
    fn selection_preview(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        let rule_key = (self.percent, self.min_count);
        if self.sel_cache.as_ref().is_none_or(|c| c.rule != rule_key) {
            let sel = known::read_selection(&self.words, self.percent, self.min_count);
            let often = self
                .words
                .iter()
                .filter(|(_, n)| *n >= self.min_count)
                .count();
            let known_fn = |w: &str| self.before.as_ref().is_some_and(|k| k.word(w).is_known());
            let mut new_len = 0usize;
            let mut new_sample = Vec::with_capacity(SHOW_NEW);
            for &(w, n) in &sel {
                if !known_fn(w) {
                    if new_sample.len() < SHOW_NEW {
                        new_sample.push((w.clone(), *n));
                    }
                    new_len += 1;
                }
            }
            let share = if self.running == 0 {
                0.0
            } else {
                sel.iter().map(|(_, n)| *n as u64).sum::<u64>() as f64 * 100.0 / self.running as f64
            };
            self.sel_cache = Some(SelCache {
                rule: rule_key,
                sel_len: sel.len(),
                often,
                new_len,
                new_sample,
                share,
            });
        }
        let sc = self.sel_cache.as_ref().unwrap();
        ui.label(format!(
            "{} of the {} it uses {}+ times. {} still unknown. The selected words cover {:.1}% of the text.",
            fmt_int(sc.sel_len as u64),
            crate::plural(sc.often as u64, "word"),
            self.min_count,
            fmt_int(sc.new_len as u64),
            sc.share,
        ));
        // What marking it adds across the books read (other books
        // with these words): worked out again when the rule changes.
        if !self.others.is_empty() {
            let rule = (self.percent, self.min_count);
            if let Some((r, rx)) = &self.across_job {
                match rx.try_recv() {
                    Ok(n) => {
                        self.across_new = Some((*r, n));
                        self.across_job = None;
                    }
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => self.across_job = None,
                }
            }
            if self.across_job.is_none() && self.across_new.is_none_or(|(r, _)| r != rule) {
                self.across_job = Some((rule, self.across_count(rule, ui.ctx())));
            }
            let working = self.across_new.is_none_or(|(r, _)| r != rule);
            let hover = "A word none of the books took counts as known once it occurs in two or more books read, \
                         this many times in all. The reading path's Learn while reading mode counts the same way.";
            ui.horizontal_wrapped(|ui| {
                if working {
                    crate::palette::spinner(ui);
                }
                match self.across_new {
                    // The last figure, for the rule it was worked out for.
                    Some((r, n)) => ui.label(format!(
                        "Across this book and {} read: {} met {}+ times.",
                        crate::plural(self.others.len() as u64, "other book"),
                        crate::plural(n as u64, "additional word"),
                        r.1,
                    )),
                    None => ui.label(format!(
                        "Across this book and {} read: counting words met {}+ times…",
                        crate::plural(self.others.len() as u64, "other book"),
                        self.min_count,
                    )),
                }
                .on_hover_text(hover);
            });
        }
        if let Some(n) = &self.note {
            ui.label(icons::rich(
                ui,
                RichText::new(format!("{WARNING} {n}")).color(crate::palette::warn()),
            ));
        }
        let sc = self.sel_cache.as_ref().unwrap();
        if sc.new_len > 0 {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if sc.new_len > SHOW_NEW {
                    format!("Unknown words, most frequent first (the first {SHOW_NEW}):")
                } else {
                    "Unknown words, most frequent first:".to_owned()
                })
                .weak(),
            );
            egui::ScrollArea::vertical()
                .id_salt("read_new")
                .max_height(120.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (w, n) in &sc.new_sample {
                            ui.label(w.as_str())
                                .on_hover_text(crate::plural(*n as u64, "time"));
                        }
                    });
                });
        }
    }

    /// Start working out, in the background, how many more words marking
    /// the book under `rule` (percent, min_count) adds across the books
    /// read: words none of them takes, met `min_count`+ times in two or more,
    /// not counted across books now and not known.
    fn across_count(&self, rule: (u8, u32), ctx: &egui::Context) -> Receiver<usize> {
        let (percent, min_count) = rule;
        let (words, others, now) = (
            self.words.clone(),
            self.others.clone(),
            self.across_now.clone(),
        );
        let (before, fold) = (self.before.clone(), self.fold);
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let taken: Vec<String> = known::read_selection(&words, percent, min_count)
                .iter()
                .map(|(w, _)| w.clone())
                .collect();
            let mut books: Vec<known::ReadCounts> =
                others.iter().map(|(c, t)| (&c[..], &t[..])).collect();
            books.push((&words[..], &taken[..]));
            let known = |w: &str| before.as_ref().is_some_and(|k| k.word(w).is_known());
            let n = known::across_books(&books, min_count, fold)
                .into_iter()
                .filter(|w| !now.contains(w) && !known(w))
                .count();
            let _ = tx.send(n);
            ctx.request_repaint();
        });
        rx
    }
}

enum ReadAct {
    Mark(ReadBook),
    Unmark,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_read_without_its_words_is_not_counted_across_books() {
        let mark = |id: &str, no_words| ReadBook {
            id: id.to_owned(),
            no_words,
            ..Default::default()
        };
        let marks = [mark("a", false), mark("b", true)];
        let counts: HashMap<String, Counts> = ["a", "b"]
            .map(|id| (id.to_owned(), Arc::new(vec![("书".to_owned(), 9)])))
            .into();
        let input = across_input(&marks, &counts, false);
        assert_eq!(input.len(), 1);
        assert!(known::across_books(&input, 10, false).is_empty());
    }

    #[test]
    fn dates_are_checked() {
        assert!(check_dates(None, None, 100).is_ok());
        assert!(check_dates(Some(90), Some(100), 100).is_ok());
        assert!(check_dates(Some(90), None, 100).is_ok());
        assert!(check_dates(Some(101), None, 100).is_err());
        assert!(check_dates(None, Some(101), 100).is_err());
        assert!(check_dates(Some(95), Some(90), 100).is_err());
    }
}
