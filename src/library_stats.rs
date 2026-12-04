//! The Library's Stats tab: totals of every book's last analysis, then the
//! vocabulary of the books measured against what is known now, with charts.

use crate::charts::{self, Band, Bar, Point};
use crate::icons::{self, WARNING};
use crate::{App, LibKey, difficulty_color, difficulty_fill, fmt_int};
use eframe::egui::{self, Color32, RichText};
use hanstat::anki::{Difficulty, Knowledge};
use hanstat::history;
use hanstat::plan;
use hanstat::profile::Profile;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

const CHART_HEIGHT: f32 = 230.0;

pub(crate) fn reading_minutes(s: &history::Stats, cpm: f64) -> f64 {
    s.han_total as f64 / cpm
}

pub(crate) fn fmt_time(mins: f64) -> String {
    let h = (mins / 60.0) as u64;
    if h >= 100 {
        format!("{} h", fmt_int(h))
    } else {
        format!("{h}h {:02}m", (mins % 60.0) as u64)
    }
}

/// A book's length, in Chinese characters.
pub(crate) fn length(s: &history::Stats) -> u64 {
    s.han_total
}

pub(crate) fn pct(a: usize, b: usize) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 * 100.0 / b as f64
    }
}

/// A figure in a box: a title, a large value and a line under it.
pub(crate) struct Tile<'a> {
    title: &'static str,
    value: RichText,
    sub: String,
    hover: Option<String>,
    info: Option<&'a dyn Fn(&mut egui::Ui)>,
}

impl<'a> Tile<'a> {
    pub(crate) fn new(title: &'static str, value: RichText, sub: String) -> Self {
        Tile {
            title,
            value,
            sub,
            hover: None,
            info: None,
        }
    }

    pub(crate) fn hover(mut self, text: &str) -> Self {
        self.hover = Some(text.to_owned());
        self
    }

    pub(crate) fn info(mut self, draw: &'a dyn Fn(&mut egui::Ui)) -> Self {
        self.info = Some(draw);
        self
    }
}

/// Tiles in rows of as many equal columns as fit at least [`TILE_MIN`]
/// wide. A frame's size is only known once it is drawn, so a wrapping
/// layout can't move one to the next row: it runs off the right instead.
/// Text that doesn't fit is cut with "…" and shown whole on hover.
pub(crate) fn tile_grid(ui: &mut egui::Ui, tiles: Vec<Tile<'_>>) {
    const TILE_MIN: f32 = 210.0;
    const GAP: f32 = 8.0;
    const MARGIN: f32 = 12.0;
    if tiles.is_empty() {
        return;
    }
    let avail = ui.available_width();
    let cols = (((avail + GAP) / (TILE_MIN + GAP)).floor() as usize).clamp(1, tiles.len());
    let width = ((avail - GAP * (cols - 1) as f32) / cols as f32).floor();
    let stroke = ui.style().visuals.widgets.noninteractive.bg_stroke.width;
    let inner = (width - 2.0 * (MARGIN + stroke)).max(40.0);
    let mut tiles = tiles.into_iter().peekable();
    while tiles.peek().is_some() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for t in tiles.by_ref().take(cols) {
                let r = crate::palette::card()
                    .inner_margin(MARGIN)
                    .show(ui, |ui| {
                        ui.set_width(inner);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let weak = crate::palette::weak();
                            let bold = egui::FontFamily::Name(crate::palette::BOLD.into());
                            ui.horizontal(|ui| {
                                if let Some(draw) = t.info {
                                    crate::info_button(ui, draw);
                                }
                                ui.add(
                                    egui::Label::new(RichText::new(t.title).size(12.5).color(weak))
                                        .truncate(),
                                );
                            });
                            ui.add_space(2.0);
                            ui.add(
                                egui::Label::new(t.value.size(30.0).family(bold).strong())
                                    .truncate(),
                            );
                            ui.add_space(2.0);
                            ui.add(
                                egui::Label::new(icons::rich(ui, RichText::new(t.sub).color(weak)))
                                    .truncate(),
                            );
                        });
                    })
                    .response;
                if let Some(h) = t.hover {
                    r.on_hover_text(icons::rich(ui, h));
                }
            }
        });
        ui.add_space(GAP);
    }
}

/// A titled frame around a chart.
pub(crate) fn card(ui: &mut egui::Ui, title: &str, sub: &str, add: impl FnOnce(&mut egui::Ui)) {
    crate::palette::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(crate::palette::bold_text(title, 16.0).color(crate::palette::strong()));
        if !sub.is_empty() {
            ui.label(RichText::new(sub).weak().small());
        }
        ui.add_space(6.0);
        add(ui);
    });
    ui.add_space(10.0);
}

/// Word-spread buckets: "1", "2", "3–4", "5–9"… up to `books`.
fn spread_buckets(spread: &[usize]) -> Vec<(String, usize, usize, usize)> {
    let edges = [1, 2, 3, 5, 10, 20, 50, 100, 200, 500, 1000];
    let n = spread.len();
    let mut out = Vec::new();
    for (i, &lo) in edges.iter().enumerate() {
        if lo > n {
            break;
        }
        let hi = edges.get(i + 1).map_or(n, |&e| (e - 1).min(n));
        let count = spread[lo - 1..hi].iter().sum();
        let label = if lo == hi {
            lo.to_string()
        } else {
            format!("{lo}–{hi}")
        };
        out.push((label, lo, hi, count));
    }
    out
}

/// Unknown words listed as found in the most books.
const WIDESPREAD: usize = 100;

/// A word to mark known (true) or unmark: (word as counted, as shown, on).
type Toggle = (String, String, bool);

/// Layout of the saved stats; others are ignored and counted again.
const FORMAT: u32 = 4;
const KOREAN_FORMAT: u32 = 5;

/// The Library's vocabulary stats as last counted. Saved in
/// `library-stats.json` so the tab is filled at start, before they are
/// counted again.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Counted {
    format: u32,
    #[serde(default)]
    korean: bool,
    /// Traditional and Simplified spellings were one word.
    pub(crate) fold: bool,
    skip_hapax: bool,
    /// History ids of the books counted, in the order of `words.book_known`.
    pub(crate) ids: Vec<String>,
    /// What counted as known ("Anki + HSK 1–5"); `None`: nothing.
    pub(crate) source: Option<String>,
    pub(crate) words: plan::stats::LibStats,
    pub(crate) chars: plan::stats::CharStats,
}

impl Counted {
    fn path(korean: bool) -> PathBuf {
        hanstat::models::app_dir().join(if korean {
            "library-stats-ko.json"
        } else {
            "library-stats.json"
        })
    }

    fn load(korean: bool) -> Option<Counted> {
        let c: Counted = serde_json::from_slice(&std::fs::read(Self::path(korean)).ok()?).ok()?;
        let format = if korean { KOREAN_FORMAT } else { FORMAT };
        (c.format == format && c.korean == korean).then_some(c)
    }

    /// Write under a temporary name, then rename.
    fn save(&self) -> Result<(), String> {
        let path = Self::path(self.korean);
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        serde_json::to_vec(self)
            .map_err(|e| e.to_string())
            .and_then(|b| std::fs::write(&tmp, b).map_err(|e| e.to_string()))
            .and_then(|_| std::fs::rename(&tmp, &path).map_err(|e| e.to_string()))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                format!("Cannot save {}: {e}", path.display())
            })
    }
}

pub(crate) struct Done {
    counted: Counted,
    lib: (LibKey, Arc<plan::Library>),
    saved: Result<(), String>,
}

/// The Library's vocabulary stats, kept up to date in the background
/// whatever the window shows. The last count is shown until a newer one is
/// ready.
#[derive(Default)]
pub(crate) struct StatsState {
    shown: [Option<Counted>; 2],
    /// The library and the known words (`Arc` address; 0: none) of the
    /// running job, or of the last count.
    inputs: [Option<(LibKey, usize)>; 2],
    job: Option<(bool, Receiver<Done>)>,
    /// The library last built, for the next count to reuse.
    lib: Option<(LibKey, Arc<plan::Library>)>,
    error: [Option<String>; 2],
}

impl StatsState {
    /// The counts saved by the last run.
    pub(crate) fn load() -> StatsState {
        StatsState {
            shown: [Counted::load(false), Counted::load(true)],
            ..Default::default()
        }
    }

    pub(crate) fn shown(&self, korean: bool) -> Option<&Counted> {
        self.shown[usize::from(korean)].as_ref()
    }
}

fn known_source(k: &Knowledge) -> String {
    match (k.from_anki, k.listed.source.is_empty()) {
        (true, true) => "Anki".to_owned(),
        (true, false) => format!("Anki + {}", k.listed.source),
        (false, _) => k.listed.source.clone(),
    }
}

#[derive(Debug, PartialEq)]
struct Collection<'a> {
    books: usize,
    analysed: usize,
    read: usize,
    han: u64,
    words: u64,
    minutes: f64,
    known: Option<f64>,
    longest: Option<&'a str>,
    longest_len: u64,
}

fn collection<'a>(
    history: &'a history::History,
    read: &[hanstat::known::ReadBook],
    korean: bool,
    speed: f64,
) -> Collection<'a> {
    let rows = history.rows(korean);
    let read_ids: std::collections::HashSet<_> = read.iter().map(|b| b.id.as_str()).collect();
    let read = rows
        .iter()
        .filter(|e| read_ids.contains(e.id.as_str()))
        .count();
    let mut totals = Collection {
        books: rows.len(),
        analysed: 0,
        read,
        han: 0,
        words: 0,
        minutes: 0.0,
        known: None,
        longest: None,
        longest_len: 0,
    };
    let (mut known_of, mut known) = (0.0, 0.0);
    for e in rows.iter().filter(|e| !e.stats.segmenter.is_empty()) {
        let s = &e.stats;
        totals.analysed += 1;
        totals.han += s.han_total;
        totals.words += s.words_total;
        totals.minutes += reading_minutes(s, speed);
        if totals.longest_len <= length(s) {
            totals.longest = Some(&e.title);
            totals.longest_len = length(s);
        }
        if let Some(k) = &s.known {
            let weight = if korean {
                k.running_total.unwrap_or(s.words_total)
            } else {
                s.words_total
            };
            known_of += weight as f64;
            known += weight as f64 * k.running_words / 100.0;
        }
    }
    totals.known = (known_of > 0.0).then(|| known * 100.0 / known_of);
    totals
}

impl App {
    /// Count the Library's vocabulary again when its books, their
    /// word data or the known words have changed: one count at a time, and
    /// not while the known words are still loading (that would replace the
    /// saved count with one against nothing known) or books are being
    /// analysed one after another.
    pub(crate) fn refresh_stats(&mut self, ctx: &egui::Context) {
        if self.stats.job.is_some()
            || self.anki.rx.is_some()
            || self.anki.dirty
            || self.batch.is_some()
        {
            return;
        }
        let have = self.plan_have();
        let key = self.lib_key(have);
        let korean = key.korean;
        let slot = usize::from(korean);
        let k = self.library_knowledge().cloned();
        let knowledge = k.as_ref().map_or(0, |k| Arc::as_ptr(k) as usize);
        if self.stats.inputs[slot]
            .as_ref()
            .is_some_and(|(lk, kn)| *lk == key && *kn == knowledge)
        {
            return;
        }
        self.stats.inputs[slot] = Some((key.clone(), knowledge));
        if key.ids.is_empty() {
            self.stats.shown[slot] = None;
            self.stats.error[slot] = None;
            let _ = std::fs::remove_file(Counted::path(korean));
            return;
        }
        let cached = [
            self.stats.lib.as_ref().map(|(k, l)| (k, l)),
            self.plan.lib.as_ref().map(|p| (&p.key, &p.lib)),
        ]
        .into_iter()
        .flatten()
        .find(|(lk, _)| **lk == key)
        .map(|(_, l)| l.clone());
        let titles: HashMap<&str, &str> = self
            .history
            .rows(korean)
            .iter()
            .map(|e| (e.id.as_str(), e.title.as_str()))
            .collect();
        let files: Vec<(String, PathBuf)> = key
            .ids
            .iter()
            .map(|id| {
                (
                    titles.get(id.as_str()).unwrap_or(&"?").to_string(),
                    self.history.profile(id),
                )
            })
            .collect();
        let source = k.as_deref().map(known_source).filter(|s| !s.is_empty());
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut titles = Vec::with_capacity(files.len());
            let mut profiles = Vec::with_capacity(files.len());
            for (t, p) in files {
                if let Some(p) = Profile::load(&p) {
                    titles.push(t);
                    profiles.push(p);
                }
            }
            let chars = if korean {
                plan::stats::hangul_stats(&profiles, k.as_deref())
            } else {
                plan::stats::char_stats(&profiles, k.as_deref(), key.fold)
            };
            let lib = cached.unwrap_or_else(|| {
                let books: Vec<(String, Profile)> = titles.into_iter().zip(profiles).collect();
                Arc::new(plan::Library::build(key.fold, key.skip_hapax, books))
            });
            let words = lib.stats(&lib.known(k.as_deref()), WIDESPREAD);
            let counted = Counted {
                format: if korean { KOREAN_FORMAT } else { FORMAT },
                korean,
                fold: lib.fold,
                skip_hapax: key.skip_hapax,
                ids: lib.books.iter().map(|b| b.id.clone()).collect(),
                source,
                words,
                chars,
            };
            let saved = counted.save();
            let _ = tx.send(Done {
                counted,
                lib: (key, lib),
                saved,
            });
            ctx.request_repaint();
        });
        self.stats.job = Some((korean, rx));
    }

    pub(crate) fn poll_stats(&mut self, ctx: &egui::Context) {
        let Some((korean, rx)) = &self.stats.job else {
            return;
        };
        let slot = usize::from(*korean);
        match rx.try_recv() {
            Ok(d) => {
                // Not for the reading path, which needs where words occur
                // (this library is built without them).
                self.stats.lib = Some(d.lib);
                self.stats.error[slot] = d.saved.err();
                self.stats.shown[slot] = Some(d.counted);
                self.stats.job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(_) => self.stats.job = None,
        }
    }

    pub(crate) fn stats_view(&mut self, ui: &mut egui::Ui) {
        if self.history.rows(self.settings.library_korean).is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(if crate::drop_works() {
                        "No books analysed yet. Open or drop an .epub or .txt file."
                    } else {
                        "No books analysed yet. Open an .epub or .txt file."
                    })
                    .size(22.0)
                    .weak(),
                );
            });
            return;
        }
        use crate::Statistics;
        ui.horizontal_wrapped(|ui| {
            for (page, name) in [
                (Statistics::Collection, "Collection"),
                (Statistics::Reading, "Reading activity"),
                (Statistics::Vocabulary, "Vocabulary"),
            ] {
                ui.selectable_value(&mut self.statistics, page, name);
            }
        });
        let mut toggle = None;
        egui::ScrollArea::vertical()
            .id_salt(self.statistics)
            .auto_shrink(false)
            .show(ui, |ui| {
                // Keep clear of the scroll bar, which floats over the content.
                ui.set_max_width(ui.available_width() - 10.0);
                match self.statistics {
                    Statistics::Collection => self.library_totals(ui),
                    Statistics::Reading => self.reading_section(ui),
                    Statistics::Vocabulary => toggle = self.vocabulary_stats(ui),
                }
            });
        // As + and − in the Words tab: the word joins the marked words, and
        // leaves the list when the stats are next counted, a moment later.
        if let Some((w, shown, on)) = toggle
            && if self.settings.library_korean {
                self.known.settings.mark_korean(&w, on)
            } else {
                self.known.settings.set_marked(&w, on)
            }
        {
            let msg = if on {
                format!("Marked {shown} as known")
            } else {
                format!("Unmarked {shown}")
            };
            self.toast = Some((msg, ui.input(|i| i.time) + 3.0));
            self.known_changed(ui.ctx());
        }
    }

    /// Every book, from the History.
    fn library_totals(&self, ui: &mut egui::Ui) {
        let korean = self.settings.library_korean;
        let speeds = if korean {
            f64::from(self.ko_cpm())
        } else {
            self.speeds()
        };
        let Collection {
            books,
            analysed,
            read,
            han,
            words,
            minutes,
            known,
            longest,
            longest_len,
        } = collection(&self.history, &self.known.settings.read, korean, speeds);

        ui.label(
            RichText::new(if korean {
                "Korean collection"
            } else {
                "Chinese collection"
            })
            .size(18.0)
            .strong(),
        );
        if books > analysed {
            ui.weak(crate::plural((books - analysed) as u64, "book") + " awaiting analysis");
        }
        ui.add_space(4.0);
        let mut tiles = vec![
            Tile::new(
                "Books",
                RichText::new(fmt_int(books as u64)),
                if read > 0 {
                    format!("{} marked read", fmt_int(read as u64))
                } else {
                    "none marked read".to_owned()
                },
            ),
            Tile::new(
                if korean {
                    "Hangul syllables"
                } else {
                    "Characters"
                },
                RichText::new(fmt_int(han)),
                format!(
                    "{} per analysed book",
                    fmt_int(han / analysed.max(1) as u64)
                ),
            )
            .hover(if korean {
                "Hangul syllables in the included sections of analysed Korean books."
            } else {
                "Han characters in the included sections of analysed Chinese books."
            }),
            Tile::new(
                "Words",
                RichText::new(fmt_int(words)),
                "total words, including repeats".to_owned(),
            ),
            Tile::new(
                "Reading time",
                RichText::new(fmt_time(minutes)),
                format!(
                    "{} at 1 h a day",
                    crate::plural((minutes / 60.0).round() as u64, "day")
                ),
            )
            .hover(
                "At your speed measured in the reader (unless set by hand in Settings, \u{e270})",
            ),
        ];
        if let Some(p) = known {
            let d = Difficulty::from_percent(p);
            tiles.push(
                Tile::new(
                    "Known",
                    RichText::new(format!("{p:.1}%")).color(difficulty_color(d)),
                    if korean { format!("{} · provisional", d.label()) } else { d.label().to_owned() },
                )
                .hover("Share of words known at each book's last analysis. Longer books count more. Names are excluded."),
            );
        }
        if let Some(title) = longest {
            tiles.push(
                Tile::new(
                    "Longest book",
                    RichText::new(title),
                    crate::plural(
                        longest_len,
                        if korean {
                            "Hangul syllable"
                        } else {
                            "character"
                        },
                    ),
                )
                .hover(title),
            );
        }
        tile_grid(ui, tiles);
    }

    /// The books against what is known now. Returns a word to mark known or
    /// unmark.
    fn vocabulary_stats(&self, ui: &mut egui::Ui) -> Option<Toggle> {
        let korean = self.settings.library_korean;
        let slot = usize::from(korean);
        let counting = self
            .stats
            .job
            .as_ref()
            .is_some_and(|(lang, _)| *lang == korean);
        let entries: Vec<_> = self.history.rows(korean).iter().collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Vocabulary").size(18.0).strong());
            if counting {
                crate::palette::spinner(ui).on_hover_text(
                    "Counting again; the figures shown are from the last count until it is done",
                );
            }
        });
        if let Some(e) = &self.stats.error[slot] {
            ui.label(icons::rich(
                ui,
                RichText::new(format!("{WARNING} {e}")).color(crate::palette::warn()),
            ));
        }
        // The last count, until a newer one is ready.
        let res = self.stats.shown(korean).filter(|result| {
            result
                .ids
                .iter()
                .all(|id| entries.iter().any(|entry| &entry.id == id))
        });
        let source = res.and_then(|r| r.source.as_ref());
        let profiled = res.map_or(0, |r| r.ids.len());
        if profiled == 0 && !counting {
            ui.label(RichText::new("Vocabulary statistics need word data. Use Reading path to reanalyse books without it.").weak());
        } else if res.is_some() && profiled < entries.len() {
            ui.label(
                RichText::new(format!(
                    "Vocabulary covers {} of {}. Use Reading path to reanalyse books without word data.",
                    fmt_int(profiled as u64),
                    crate::plural(entries.len() as u64, "book")
                ))
                .weak(),
            );
        }
        ui.add_space(4.0);

        // Known now, by History id, for the books with word data.
        let known_now: std::collections::HashMap<&str, f64> = match (res, source.is_some()) {
            (Some(r), true) => r
                .ids
                .iter()
                .zip(&r.words.book_known)
                .map(|(id, &p)| (id.as_str(), p))
                .collect(),
            _ => Default::default(),
        };

        if let Some(r) = res {
            if r.skip_hapax {
                ui.label(
                    RichText::new(
                        "Word statistics leave out words that occur only once in each book.",
                    )
                    .weak(),
                );
            }
            let w = &r.words;
            let c = &r.chars;
            let n = r.ids.len();
            let only_one = fmt_int(w.spread.first().copied().unwrap_or(0) as u64);
            let in_all = fmt_int(w.spread.last().copied().unwrap_or(0) as u64);
            let sub = if n >= 3 {
                format!("{in_all} in every book")
            } else {
                format!("{only_one} in one book only")
            };
            let mut tiles = vec![
                Tile::new(
                    "Unique words",
                    RichText::new(fmt_int(w.vocab as u64)),
                    sub,
                )
                .hover(&format!(
                    "{} counted once{}.\nIn one book only: {only_one}. In every book: {in_all}.",
                    if r.skip_hapax {
                        "Words occurring more than once in at least one book,"
                    } else {
                        "Every word used in these books,"
                    },
                    if r.fold {
                        ", with Traditional and Simplified spellings combined"
                    } else {
                        ""
                    }
                )),
            ];
            tiles.push(
                Tile::new(
                    if korean { "Unique Hangul syllables" } else { "Unique characters" },
                    RichText::new(fmt_int(c.unique as u64)),
                    format!("{} in all", fmt_int(c.total)),
                )
                .hover(if korean {
                    "Hangul syllables in the analysed books' text, including particles and endings"
                } else if r.fold {
                    "Characters of the books' words; Traditional and Simplified forms are one character, as for your known words"
                } else {
                    "Characters of the books' words, as written"
                }),
            );
            tiles.push(
                Tile::new(
                    "Words for 98%",
                    RichText::new(fmt_int(w.cover_at[3] as u64)),
                    format!("{} for 95%", fmt_int(w.cover_at[2] as u64)),
                )
                .hover("The most frequent words of the whole library that make up 98% (95%) of its text"),
            );
            if let Some(src) = &source {
                let p = w.known_running;
                let d = Difficulty::from_percent(p);
                tiles.push(
                    Tile::new(
                        "Words known (with repeats)",
                        RichText::new(format!("{p:.1}%")).color(difficulty_color(d)),
                        if korean {
                            format!("{} · provisional", d.label())
                        } else {
                            format!("{}, across every book", d.label())
                        },
                    )
                    .hover(&format!(
                        "From {src}, now; names are left out, as on the Overview"
                    )),
                );
                tiles.push(
                    Tile::new(
                        "Words known",
                        RichText::new(format!("{:.1}%", pct(w.known_words, w.vocab))),
                        format!(
                            "{} of {} unique words",
                            fmt_int(w.known_words as u64),
                            fmt_int(w.vocab as u64)
                        ),
                    )
                    .hover(&format!("From {src}, now")),
                );
                tiles.push(
                    Tile::new(
                        if korean {
                            "Hangul syllables known"
                        } else {
                            "Characters known"
                        },
                        RichText::new(format!("{:.1}%", pct(c.known, c.unique))),
                        format!(
                            "{} of {}",
                            fmt_int(c.known as u64),
                            fmt_int(c.unique as u64)
                        ),
                    )
                    .hover("A character is known when a known word contains it"),
                );
            }
            tile_grid(ui, tiles);
            ui.add_space(6.0);
            if source.is_some() && n > 0 {
                let mut counts = [0usize; 5];
                for (id, &p) in r.ids.iter().zip(&w.book_known) {
                    counts[Difficulty::from_percent(p - self.style_offset(id)) as usize] += 1;
                }
                let parts: Vec<(usize, Color32, String)> = [
                    Difficulty::Easy,
                    Difficulty::Moderate,
                    Difficulty::Challenging,
                    Difficulty::Hard,
                    Difficulty::VeryHard,
                ]
                .into_iter()
                .map(|d| (counts[d as usize], difficulty_fill(d), d.label().to_owned()))
                .collect();
                ui.label(
                    RichText::new(if korean {
                        "Difficulty now (provisional)"
                    } else {
                        "Difficulty now"
                    })
                    .weak(),
                );
                charts::stacked_bar(ui, &parts);
                ui.add_space(8.0);
            }
        } else if counting || self.anki.rx.is_some() || self.batch.is_some() {
            ui.label(RichText::new("Counting the vocabulary…").weak());
        }

        let wide = ui.available_width() > 980.0;
        let charts_left = |ui: &mut egui::Ui| {
            self.length_chart(ui, &entries, &known_now);
            if let Some(r) = res {
                self.coverage_chart(ui, r, source.is_some());
            }
        };
        let charts_right = |ui: &mut egui::Ui| {
            if !known_now.is_empty() {
                self.scatter_chart(ui, &entries, &known_now);
            }
            if let Some(r) = res {
                spread_chart(ui, r);
            }
        };
        if wide {
            ui.columns(2, |cols| {
                charts_left(&mut cols[0]);
                charts_right(&mut cols[1]);
            });
        } else {
            charts_left(ui);
            charts_right(ui);
        }
        self.read_section(ui, &entries);
        let mut toggle = None;
        if let Some(r) = res
            && source.is_some()
        {
            let marked = |w: &str| {
                if korean {
                    self.known.korean_marked.contains(w)
                } else {
                    self.known.settings.is_marked(w)
                }
            };
            toggle = widespread_table(ui, r, &marked);
        }
        toggle
    }

    fn length_chart(
        &self,
        ui: &mut egui::Ui,
        entries: &[&history::Entry],
        known_now: &std::collections::HashMap<&str, f64>,
    ) {
        let korean = self.settings.library_korean;
        let unit = if korean {
            "Hangul syllable"
        } else {
            "character"
        };
        let mut rows: Vec<&&history::Entry> = entries
            .iter()
            .filter(|e| !e.stats.segmenter.is_empty())
            .collect();
        rows.sort_by_key(|e| std::cmp::Reverse(length(&e.stats)));
        let bars: Vec<Bar> = rows
            .iter()
            .map(|e| {
                let len = length(&e.stats);
                let now = known_now.get(e.id.as_str()).copied();
                let mut hover = format!("{}\n{}", e.title, crate::plural(len, unit));
                let color = match now {
                    Some(p) => {
                        let offset = self.style_offset(&e.id);
                        let d = Difficulty::from_percent(p - offset);
                        hover.push_str(&format!("\n{}", coverage_hover(p, offset)));
                        difficulty_fill(d)
                    }
                    None => crate::palette::accent(),
                };
                Bar {
                    value: len as f64,
                    color,
                    hover,
                }
            })
            .collect();
        let sub = if known_now.is_empty() {
            "Longest first".to_owned()
        } else {
            "Longest first, coloured by how hard each is now".to_owned()
        };
        card(
            ui,
            if korean {
                "Book lengths (Hangul syllables)"
            } else {
                "Book lengths (characters)"
            },
            &sub,
            |ui| {
                charts::columns(ui, &bars, None, CHART_HEIGHT, &charts::compact);
            },
        );
    }

    fn scatter_chart(
        &self,
        ui: &mut egui::Ui,
        entries: &[&history::Entry],
        known_now: &std::collections::HashMap<&str, f64>,
    ) {
        let korean = self.settings.library_korean;
        let unit = if korean {
            "Hangul syllable"
        } else {
            "character"
        };
        let points: Vec<Point> = entries
            .iter()
            .filter_map(|e| {
                let p = *known_now.get(e.id.as_str())?;
                let len = length(&e.stats);
                let offset = self.style_offset(&e.id);
                let adjusted = p - offset;
                let d = Difficulty::from_percent(adjusted);
                Some(Point {
                    x: len.max(1) as f64,
                    y: adjusted.clamp(0.0, 100.0),
                    color: difficulty_fill(d),
                    hover: format!(
                        "{}\n{} · {}",
                        e.title,
                        crate::plural(len, unit),
                        coverage_hover(p, offset)
                    ),
                })
            })
            .collect();
        let lowest = points.iter().map(|p| p.y).fold(100.0, f64::min);
        let y_lo = ((lowest - 2.0).min(78.0) / 5.0).floor().max(0.0) * 5.0;
        let mut bands = Vec::new();
        let mut hi = 100.0;
        for (lo, d) in Difficulty::BANDS {
            bands.push(Band {
                lo,
                hi,
                color: difficulty_fill(d),
                label: d.label(),
            });
            hi = lo;
        }
        bands.push(Band {
            lo: 0.0,
            hi,
            color: difficulty_fill(Difficulty::VeryHard),
            label: Difficulty::VeryHard.label(),
        });
        card(
            ui,
            "Length and difficulty",
            if self.style_on() {
                "Share of words you know now, adjusted for writing style, by book length in characters (log scale)"
            } else {
                if korean {
                    "Share of words you know now by book length in Hangul syllables (log scale)"
                } else {
                    "Share of words you know now by book length in characters (log scale)"
                }
            },
            |ui| charts::scatter(ui, &points, &bands, (y_lo, 100.0), CHART_HEIGHT),
        );
    }

    fn coverage_chart(&self, ui: &mut egui::Ui, r: &Counted, known: bool) {
        let w = &r.words;
        let marks: Vec<(f64, usize)> = plan::stats::COVER_AT
            .iter()
            .copied()
            .zip(w.cover_at)
            .filter(|(p, _)| *p >= 90.0)
            .collect();
        let level = known.then(|| {
            (
                w.known_running,
                format!(
                    "You know {:.1}% of the words, counting repeats",
                    w.known_running
                ),
            )
        });
        card(
            ui,
            "Vocabulary coverage",
            "How much of the whole library its most frequent words make up (log scale)",
            |ui| {
                charts::coverage_curve(
                    ui,
                    &w.coverage,
                    &marks,
                    level,
                    crate::palette::accent(),
                    "words",
                    CHART_HEIGHT,
                )
            },
        );
    }
}

fn spread_chart(ui: &mut egui::Ui, r: &Counted) {
    let w = &r.words;
    let buckets = spread_buckets(&w.spread);
    let n = w.spread.len();
    let bars: Vec<Bar> = buckets
        .iter()
        .map(|(label, lo, hi, count)| Bar {
            value: *count as f64,
            color: crate::palette::accent(),
            hover: format!(
                "{} ({:.1}%) in {} of the {}",
                crate::plural(*count as u64, "word"),
                pct(*count, w.vocab),
                if lo == hi {
                    label.clone()
                } else {
                    format!("{} to {}", fmt_int(*lo as u64), fmt_int(*hi as u64))
                },
                crate::plural(n as u64, "book"),
            ),
        })
        .collect();
    let labels: Vec<String> = buckets.into_iter().map(|b| b.0).collect();
    card(
        ui,
        "How widely words are shared",
        "Unique words by the number of books they appear in",
        |ui| charts::columns(ui, &bars, Some(&labels), CHART_HEIGHT, &charts::compact),
    );
}

/// The unknown words found in the most books, each with + to mark it known
/// (− unmarks one marked since the last count).
fn widespread_table(
    ui: &mut egui::Ui,
    r: &Counted,
    is_marked: &dyn Fn(&str) -> bool,
) -> Option<Toggle> {
    let w = &r.words;
    if w.widespread.is_empty() {
        return None;
    }
    let n = r.ids.len();
    let mut toggle = None;
    card(
        ui,
        "Unknown words in the most books",
        "These unknown words appear in the most books, so learning them may help across your library. Names are excluded. Click + to mark a word as known.",
        |ui| {
            ui.scope(|ui| {
                    // Side by side in as many groups as fit, so a wide
                    // window shows more of the list.
                    const GROUP: f32 = 380.0;
                    let groups = ((ui.available_width() / GROUP).floor() as usize).max(1);
                    let per = w.widespread.len().div_ceil(groups);
                    ui.horizontal_top(|ui| {
                        for (g, chunk) in w.widespread.chunks(per).enumerate() {
                            ui.allocate_ui(egui::vec2(GROUP - 16.0, 0.0), |ui| {
                                egui::Grid::new(("stats_widespread_grid", g))
                                    .striped(true)
                                    .spacing([16.0, 4.0])
                                    // The default minimum (a button's width) spreads
                                    // out the rank and + columns.
                                    .min_col_width(0.0)
                                    .show(ui, |ui| {
                                        ui.strong("#");
                                        ui.label("");
                                        ui.strong("Word");
                                        ui.strong("Books");
                                        ui.strong("Occurrences");
                                        ui.end_row();
                                        for (i, x) in chunk.iter().enumerate() {
                                            let rank = g * per + i + 1;
                                            ui.label(RichText::new(rank.to_string()).weak());
                                            let marked = is_marked(&x.word);
                                            if marked {
                                                if ui
                                                    .small_button("−")
                                                    .on_hover_text("You marked this word known. Click to unmark it.")
                                                    .clicked()
                                                {
                                                    toggle = Some((x.word.clone(), x.shown.clone(), false));
                                                }
                                            } else if ui
                                                .small_button("+")
                                                .on_hover_text(
                                                    "Mark as known (added to your known words, kept between runs)",
                                                )
                                                .clicked()
                                            {
                                                toggle = Some((x.word.clone(), x.shown.clone(), true));
                                            }
                                            let mut text = RichText::new(&x.shown).size(16.0);
                                            if marked {
                                                text = text.weak().strikethrough();
                                            }
                                            let l = ui.label(text);
                                            if x.shown != x.word {
                                                l.on_hover_text(format!(
                                                    "Counted as {}, which merges its spellings and forms",
                                                    x.word
                                                ));
                                            }
                                            ui.label(format!("{} of {n}", x.books));
                                            ui.label(fmt_int(x.count));
                                            ui.end_row();
                                        }
                                    });
                            });
                            ui.add_space(16.0);
                        }
                    });
                });
        },
    );
    toggle
}

fn coverage_hover(raw: f64, offset: f64) -> String {
    let adjusted = raw - offset;
    let difficulty = Difficulty::from_percent(adjusted).label();
    if offset.abs() >= 0.05 {
        format!(
            "{raw:.1}% of words known, counting repeats · Writing style {:+.1} points → {adjusted:.1}% · {difficulty}",
            -offset
        )
    } else {
        format!("{raw:.1}% of words known, counting repeats · {difficulty}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_cover_every_book_count() {
        let spread = vec![10, 5, 3, 2, 1, 1, 0];
        let b = spread_buckets(&spread);
        let labels: Vec<&str> = b.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(labels, ["1", "2", "3–4", "5–7"]);
        assert_eq!(b.iter().map(|x| x.3).sum::<usize>(), 22);
        assert_eq!(b[2].3, 5);
    }

    /// A saved count reads back, including an empty library's (no NaN).
    #[test]
    fn counted_round_trips() {
        let lib = plan::Library::build(false, false, Vec::new());
        let c = Counted {
            format: KOREAN_FORMAT,
            korean: true,
            fold: false,
            skip_hapax: false,
            ids: Vec::new(),
            source: Some("Anki".into()),
            words: lib.stats(&lib.known(None), WIDESPREAD),
            chars: plan::stats::char_stats(&[], None, false),
        };
        let back: Counted = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert!(back.korean);
        assert_eq!(back.source.as_deref(), Some("Anki"));
        assert_eq!(back.words.known_running, 100.0);
    }

    #[test]
    fn mixing_collections_preserves_each_language_and_excludes_pending_lengths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let (mut h, warning) = history::History::load_from(path.clone());
        assert!(warning.is_none());
        let make = |id: &str, korean: bool, known: f64, han: u64, words: u64, eligible| {
            let mut stats = history::Stats::korean("TXT");
            if !korean {
                stats.language = Default::default();
            }
            if han > 0 {
                stats.segmenter = if korean { "Kiwi CoNg" } else { "jieba" }.into();
                stats.han_total = han;
                stats.words_total = words;
                stats.known = Some(history::Known {
                    source: "Fixture".into(),
                    running_words: known,
                    running_total: Some(eligible),
                    unique_words: known,
                    unique_chars: known,
                    unknown_words: 1,
                });
            }
            history::Entry {
                id: id.into(),
                path: dir.path().join(format!("{id}.txt")),
                title: id.into(),
                analysed: 1,
                stats,
                sections: None,
                inputs: String::new(),
            }
        };
        let marked = [
            hanstat::known::ReadBook {
                id: "first zh".into(),
                ..Default::default()
            },
            hanstat::known::ReadBook {
                id: "long ko".into(),
                korean: true,
                ..Default::default()
            },
        ];
        h.record(make("first zh", false, 93.0, 900, 600, 500), true)
            .unwrap();
        let zh = collection(&h, &marked, false, 300.0);
        assert_eq!(
            (zh.books, zh.read, zh.han, zh.words, zh.minutes, zh.known),
            (1, 1, 900, 600, 3.0, Some(93.0))
        );
        h.record(make("long ko", true, 80.0, 3000, 2000, 1500), true)
            .unwrap();
        h.record(make("short ko", true, 100.0, 500, 300, 100), true)
            .unwrap();
        h.record(make("pending ko", true, 0.0, 0, 0, 0), true)
            .unwrap();
        let ko = collection(&h, &marked, true, 500.0);
        assert_eq!(
            (
                ko.books,
                ko.analysed,
                ko.read,
                ko.han,
                ko.words,
                ko.minutes,
                ko.known,
                ko.longest
            ),
            (3, 2, 1, 3500, 2300, 7.0, Some(81.25), Some("long ko"))
        );
        assert_eq!(
            collection(&h, &marked, false, 300.0).longest,
            Some("first zh")
        );
        let (reopened, warning) = history::History::load_from(path);
        assert!(warning.is_none());
        let expected = collection(&reopened, &marked, true, 500.0);
        assert_eq!(expected, ko);
        h.record(make("another zh", false, 98.0, 3200, 2500, 2000), true)
            .unwrap();
        assert_eq!(collection(&h, &marked, true, 500.0), expected);
    }
}
