//! What the Library's Books table shows in each column: a book's value
//! ([`ColCtx::val`]), what rows sort by ([`ColCtx::key`]) and the text of
//! the plain cells ([`ColCtx::cell`]). The cells with their own look (Known,
//! Difficulty, Style, Progress, user columns, Read) are drawn by
//! `render_books_tab`.

use crate::stats_engine::LibraryVocabStats;
use crate::store::{BookRow, fmt_duration, fmt_int};
use hanstat::anki::Difficulty as Band;
use hanstat::library_columns::{self as lc, Columns, FieldType, HistCol, Key, Val, Value};
use hanstat::series;
use std::collections::HashMap;
use std::rc::Rc;

/// A book's series name and volume number (tenths, outermost first).
pub(super) type SeriesMap = HashMap<String, (String, Vec<u32>)>;

/// How a plain cell's text is coloured.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Normal,
    Muted,
    Good,
}

pub(super) struct Cell {
    pub text: String,
    pub tip: Option<String>,
    pub tone: Tone,
}

impl Cell {
    fn dash() -> Cell {
        Cell {
            text: "—".to_owned(),
            tip: None,
            tone: Tone::Muted,
        }
    }

    fn plain(text: String) -> Cell {
        Cell {
            text,
            tip: None,
            tone: Tone::Normal,
        }
    }
}

/// What the column values are worked out from, made once per frame.
pub(super) struct ColCtx<'a> {
    pub columns: &'a Columns,
    pub vocab: Option<&'a LibraryVocabStats>,
    pub style_on: bool,
    pub series: Rc<SeriesMap>,
    /// Unix time, for "3 days ago".
    pub now: u64,
    /// Today's local day number in the reading stats.
    pub today: i32,
}

/// The header's label for a column.
pub(super) fn header(c: HistCol, columns: &Columns) -> String {
    use HistCol::*;
    match c {
        Title => "BOOK",
        Language => "LANGUAGE",
        Chars => "CHARACTERS",
        Words => "WORDS",
        Unique => "UNIQUE",
        Known => "KNOWN",
        Difficulty => "DIFFICULTY",
        Style => "STYLE",
        Time => "EST. TIME",
        Analysed => "ANALYSED",
        Read => "READ",
        Progress => "PROGRESS",
        UniqueChars => "UNIQUE CHARS",
        Words98 => "WORDS 98%",
        KnownUnique => "KNOWN UNIQUE",
        Unknown => "UNKNOWN",
        KnownChars => "KNOWN CHARS",
        Segmenter => "SEGMENTER",
        Format => "FORMAT",
        Sections => "SECTIONS",
        TimeRead => "TIME READ",
        Speed => "SPEED",
        FirstRead => "FIRST READ",
        LastRead => "LAST READ",
        Finished => "FINISHED",
        Author => "AUTHOR",
        Series => "SERIES",
        TimeLeft => "TIME LEFT",
        ReadChars => "CHARS READ",
        Listened => "LISTENED",
        Sessions => "SESSIONS",
        DaysRead => "DAYS READ",
        DateRead => "DATE READ",
        UnknownDensity => "UNKNOWN / 1K",
        Field(_) => return columns.name(c).to_uppercase(),
    }
    .to_owned()
}

/// The header's hover text for a column.
pub(super) fn header_tip(c: HistCol, columns: &Columns) -> String {
    match c {
        HistCol::Field(id) => match columns.field(id) {
            Some(f) => format!("Your own {} column", f.ty.label().to_lowercase()),
            None => String::new(),
        },
        c => lc::hover(c).to_owned(),
    }
}

/// Numbers and dates line up on the right; text, bars, pills and the
/// user's own (editable) columns on the left.
pub(super) fn right_aligned(c: HistCol) -> bool {
    use HistCol::*;
    !matches!(
        c,
        Title
            | Language
            | Known
            | Difficulty
            | Segmenter
            | Format
            | Author
            | Series
            | Read
            | Field(_)
    )
}

/// Build the series of the Library's books, honoring manual `book_series`
/// overrides from `settings.json` (Decision D6) before falling back to title-based grouping.
#[allow(dead_code)]
pub(super) fn series_of(books: &[BookRow]) -> SeriesMap {
    series_of_with_overrides(books, &std::collections::BTreeMap::new())
}

/// The series that titles tell, by the books' ids.
fn series_of_titles<'a>(books: impl Iterator<Item = (&'a str, &'a str)>) -> SeriesMap {
    let (ids, named): (Vec<_>, Vec<_>) = books
        .map(|(id, title)| (id, series::named(title, None)))
        .unzip();
    let (vols, shown): (Vec<_>, Vec<_>) = named.into_iter().unzip();
    let groups = series::group(&vols);
    let mut names: HashMap<u32, String> = HashMap::new();
    for (i, g) in groups.iter().enumerate() {
        if let Some((gid, _)) = g {
            names.entry(*gid).or_insert_with(|| shown[i].clone());
        }
    }
    let of = |(id, g): (&str, Option<(u32, Vec<u32>)>)| {
        let (gid, vol) = g?;
        Some((id.to_owned(), (names[&gid].clone(), vol)))
    };
    ids.into_iter().zip(groups).filter_map(of).collect()
}

/// The series name and volume that the titles of `books` give book `id`.
pub(crate) fn series_from_title<'a>(
    id: &str,
    books: impl Iterator<Item = (&'a str, &'a str)>,
) -> Option<(String, String)> {
    let (name, volume) = series_of_titles(books).remove(id)?;
    Some((name, series::volume_label(&volume)))
}

/// All series of the Library.
pub(crate) fn series_names(
    books: &[BookRow],
    settings: &hanstat::settings::Settings,
) -> Vec<String> {
    let map = series_of_with_overrides(books, &settings.book_series);
    map.into_values().map(|(name, _)| name).collect()
}

pub(super) fn series_of_with_overrides(
    books: &[BookRow],
    overrides: &std::collections::BTreeMap<String, hanstat::settings::BookSeriesOverride>,
) -> SeriesMap {
    let titles = books.iter().map(|b| (b.id.as_str(), b.title.as_str()));
    let mut map = series_of_titles(titles);
    for book in books {
        if let Some(ov) = overrides.get(&book.id) {
            match ov
                .series
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(name) => {
                    let vol = ov.series_index_tenths.filter(|&t| t > 0).unwrap_or(10);
                    map.insert(book.id.clone(), (name.to_owned(), vec![vol]));
                }
                None if ov.updated_at > 0 => {
                    map.remove(&book.id);
                }
                None => {}
            }
        }
    }
    map
}

/// Columns a Korean book with nothing counted has no value in.
fn counted_only(c: HistCol) -> bool {
    use HistCol::*;
    matches!(
        c,
        Chars
            | Words
            | Unique
            | Known
            | Difficulty
            | Style
            | UniqueChars
            | Words98
            | KnownUnique
            | Unknown
            | UnknownDensity
            | KnownChars
            | Segmenter
            | Sections
    )
}

fn date_of(t: u64) -> i32 {
    hanstat::reading_stats::local_day(t as f64, 0)
}

impl ColCtx<'_> {
    /// Share of running words known now (the live figure, else the analysis').
    pub fn known(&self, b: &BookRow) -> Option<f64> {
        self.vocab
            .and_then(|s| s.book_known_now.get(&b.id).copied())
            .or(b.known_pct)
    }

    /// The difficulty band, counting the writing style when it is on.
    pub fn difficulty(&self, b: &BookRow) -> Option<Band> {
        let p = self.known(b)?;
        Some(Band::from_percent(p - self.style_offset(b)))
    }

    pub fn style_offset(&self, b: &BookRow) -> f64 {
        if self.style_on {
            self.vocab
                .and_then(|s| s.style_offsets.get(&b.id).copied())
                .unwrap_or(0.0)
        } else {
            0.0
        }
    }

    pub fn style(&self, b: &BookRow) -> Option<f32> {
        self.vocab.and_then(|s| s.style_scores.get(&b.id).copied())
    }

    /// Progress through the book, 0–100.
    pub fn progress(&self, b: &BookRow) -> Option<f64> {
        if b.is_completed() {
            Some(100.0)
        } else if b.progress > 0.0 {
            Some(b.progress as f64 * 100.0)
        } else {
            None
        }
    }

    /// A row's value in a column, in the column's unit.
    pub fn val(&self, c: HistCol, b: &BookRow) -> Val {
        use HistCol::*;
        let x = &b.extra;
        let num = |n: u64| Val::Num(n as f64);
        let pos = |n: u64| if n > 0 { Val::Num(n as f64) } else { Val::None };
        let opt = |n: Option<f64>| n.map_or(Val::None, Val::Num);
        let secs = |s: f64| if s >= 30.0 { Val::Num(s) } else { Val::None };
        if !b.lang.is_zh() && b.segmenter.is_empty() && counted_only(c) {
            return Val::None;
        }
        match c {
            Title => Val::Text(b.title.clone()),
            Language => match (b.lang.is_zh(), b.variant.as_str()) {
                (false, _) => Val::Choice(b.lang.name().to_owned(), 0.0),
                (true, "") => Val::None,
                (true, v) => Val::Choice(v.to_owned(), 0.0),
            },
            UniqueChars | KnownChars if b.lang.is_latin() => Val::None,
            // In characters, syllables or words, names too.
            Chars => num(b.han_total),
            Words => num(b.words_total),
            Unique => num(b.words_unique),
            Known => opt(self.known(b)),
            Difficulty => match self.known(b) {
                Some(k) => {
                    let counted = k - self.style_offset(b);
                    // Harder first when descending.
                    Val::Choice(
                        Band::from_percent(counted).label().to_owned(),
                        100.0 - counted,
                    )
                }
                None => Val::None,
            },
            Style => opt(self.style(b).map(f64::from)),
            Time => {
                if x.est_minutes_total > 0.0 {
                    Val::Num(x.est_minutes_total)
                } else {
                    Val::None
                }
            }
            Analysed => {
                if b.analysed > 0 {
                    Val::Time(b.analysed as f64)
                } else {
                    Val::None
                }
            }
            Read => b.marked_read_at.map_or(Val::None, |t| Val::Time(t as f64)),
            Progress => opt(self.progress(b)),
            UniqueChars => num(b.han_unique),
            Words98 => pos(b.words_for_98),
            KnownUnique => opt(b.unique_known_pct),
            Unknown => b.unknown_words.map_or(Val::None, num),
            KnownChars => opt(x.unique_chars_known_pct),
            Segmenter if b.segmenter.is_empty() => Val::None,
            Segmenter => Val::Choice(b.segmenter.clone(), 0.0),
            Format if b.format.is_empty() => Val::None,
            Format => Val::Choice(b.format.clone(), 0.0),
            Sections => {
                if x.sections_total > 0 {
                    num(x.sections_included as u64)
                } else {
                    Val::None
                }
            }
            TimeRead => secs(x.time_read_secs),
            Speed => opt(x.speed),
            FirstRead => x.first_read.map_or(Val::None, |t| Val::Time(t as f64)),
            LastRead => x.last_read_day.map_or(Val::None, Val::Day),
            Finished => x.finished_at.map_or(Val::None, |t| Val::Time(t as f64)),
            Author if b.author.is_empty() => Val::None,
            Author => Val::Text(b.author.clone()),
            Series => match self.series.get(&b.id) {
                Some((name, vol)) => Val::Text(format!("{name} · {}", series::volume_label(vol))),
                None => Val::None,
            },
            TimeLeft => {
                if b.is_completed() || b.est_minutes_left <= 0.0 {
                    Val::None
                } else {
                    Val::Num(b.est_minutes_left)
                }
            }
            ReadChars => pos(x.chars_read),
            Listened => secs(x.listen_secs),
            Sessions => pos(x.sessions as u64),
            DaysRead => pos(x.days_read as u64),
            DateRead => x.read_day.map_or(Val::None, Val::Day),
            UnknownDensity => match b.unknown_words {
                Some(u) if b.han_total > 0 => Val::Num(u as f64 * 1000.0 / b.han_total as f64),
                _ => Val::None,
            },
            Field(id) => {
                let ty = self.columns.field(id).map(|f| f.ty);
                match (ty, self.columns.value(&b.id, id)) {
                    (Some(FieldType::YesNo), v) => {
                        let yes = matches!(v, Some(Value::Yes(true)));
                        Val::Choice(if yes { "Yes" } else { "No" }.to_owned(), yes as u8 as f64)
                    }
                    (_, Some(Value::Text(t))) if !t.is_empty() => Val::Text(t.clone()),
                    (_, Some(Value::Number(n))) => Val::Num(*n),
                    (_, Some(Value::Stars(n))) => Val::Num(*n as f64),
                    (_, Some(Value::Date(d))) => Val::Day(*d),
                    _ => Val::None,
                }
            }
        }
    }

    /// What rows sort by in a column.
    pub fn key(&self, c: HistCol, b: &BookRow) -> Key {
        match c {
            // By series, then volume: the volume as fixed-width numbers.
            HistCol::Series => match self.series.get(&b.id) {
                Some((name, vol)) => {
                    let mut k = name.to_lowercase();
                    k.push('\0');
                    for n in vol {
                        k.push_str(&format!("{n:010}"));
                    }
                    Key::Text(k)
                }
                None => Key::None,
            },
            _ => self.val(c, b).key(),
        }
    }

    /// The text of a plain cell (every column but the ones with their own look).
    pub fn cell(&self, c: HistCol, b: &BookRow) -> Cell {
        use HistCol::*;
        let v = self.val(c, b);
        let x = &b.extra;
        let n = match &v {
            Val::None => return Cell::dash(),
            Val::Num(n) => *n,
            _ => 0.0,
        };
        let pct = |n: f64| Cell::plain(format!("{n:.1}%"));
        let when = |t: u64| Cell {
            text: hanstat::history::age(t, self.now),
            tip: Some(lc::date_label(date_of(t))),
            tone: Tone::Normal,
        };
        let day = |d: i32| {
            let ago = self.today - d;
            Cell {
                text: lc::date_label(d),
                tip: Some(match ago {
                    0 => "Today".to_owned(),
                    1 => "Yesterday".to_owned(),
                    n if n < 0 => format!("In {} days", -n),
                    n => format!("{n} days ago"),
                }),
                tone: Tone::Normal,
            }
        };
        match c {
            Time | TimeLeft => Cell::plain(fmt_duration(n * 60.0)),
            TimeRead | Listened => Cell::plain(fmt_duration(n)),
            KnownUnique | KnownChars => pct(n),
            Speed => Cell::plain(format!(
                "{n:.0} {}",
                b.lang.spec().count_unit.speed_short().to_lowercase()
            )),
            UnknownDensity => Cell::plain(format!("{n:.1}")),
            Sections => Cell {
                text: format!("{} / {}", x.sections_included, x.sections_total),
                tip: None,
                tone: Tone::Normal,
            },
            Analysed => when(b.analysed),
            FirstRead => x.first_read.map_or_else(Cell::dash, when),
            Finished => x.finished_at.map_or_else(Cell::dash, |t| Cell {
                tone: Tone::Good,
                ..when(t)
            }),
            LastRead => x.last_read_day.map_or_else(Cell::dash, day),
            DateRead => x.read_day.map_or_else(Cell::dash, |d| Cell {
                tone: Tone::Good,
                ..day(d)
            }),
            Author | Series => match &v {
                Val::Text(t) => Cell {
                    text: t.clone(),
                    tip: Some(t.clone()),
                    tone: Tone::Normal,
                },
                _ => Cell::dash(),
            },
            _ => match v {
                Val::Num(n) => Cell::plain(fmt_int(n.max(0.0).round() as u64)),
                Val::Text(t) | Val::Choice(t, _) => Cell::plain(t),
                Val::Time(t) => when(t as u64),
                Val::Day(d) => day(d),
                Val::None => Cell::dash(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(id: &str, title: &str) -> BookRow {
        BookRow {
            id: id.to_owned(),
            title: title.to_owned(),
            author: String::new(),
            path: Default::default(),
            lang: hanstat_reading_core::lang::Lang::Zh,
            variant: "Simplified".to_owned(),
            format: "EPUB".to_owned(),
            segmenter: "jieba".to_owned(),
            han_total: 10_000,
            han_unique: 1_000,
            words_total: 6_000,
            words_unique: 2_000,
            words_for_98: 1_500,
            known_pct: Some(96.0),
            unique_known_pct: Some(80.0),
            unknown_words: Some(250),
            difficulty: None,
            analysed: 0,
            last_read: None,
            read_secs: 0.0,
            read_chars: 0,
            finished: false,
            marked_read: false,
            marked_read_at: None,
            progress: 0.0,
            est_minutes_left: 0.0,
            extra: Default::default(),
        }
    }

    fn ctx(columns: &Columns, series: SeriesMap) -> ColCtx<'_> {
        ColCtx {
            columns,
            vocab: None,
            style_on: false,
            series: Rc::new(series),
            now: 0,
            today: 0,
        }
    }

    #[test]
    fn series_needs_two_books_and_sorts_by_volume() {
        let books = [
            book("a", "三体2"),
            book("b", "三体"),
            book("c", "三体3"),
            book("d", "球状闪电"),
        ];
        let map = series_of(&books);
        assert!(!map.contains_key("d"));
        assert_eq!(map.len(), 3);
        let cols = Columns::default();
        let cx = ctx(&cols, map);
        let mut order: Vec<&BookRow> = books.iter().filter(|b| b.id != "d").collect();
        order.sort_by_key(|b| cx.key(HistCol::Series, b));
        let ids: Vec<&str> = order.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["b", "a", "c"]);
    }

    #[test]
    fn values_and_cells() {
        let cols = Columns::default();
        let cx = ctx(&cols, SeriesMap::new());
        let mut b = book("a", "x");
        assert_eq!(cx.val(HistCol::UnknownDensity, &b), Val::Num(25.0));
        assert_eq!(cx.cell(HistCol::UnknownDensity, &b).text, "25.0");
        assert_eq!(cx.cell(HistCol::Words, &b).text, "6,000");
        assert_eq!(cx.cell(HistCol::Language, &b).text, "Simplified");
        assert_eq!(cx.val(HistCol::TimeLeft, &b), Val::None);
        b.est_minutes_left = 90.0;
        assert_eq!(cx.cell(HistCol::TimeLeft, &b).text, "1 h 30 min");
        b.marked_read = true;
        assert_eq!(cx.val(HistCol::TimeLeft, &b), Val::None);
        assert_eq!(cx.val(HistCol::Progress, &b), Val::Num(100.0));
        b.extra.sections_included = 3;
        b.extra.sections_total = 5;
        assert_eq!(cx.cell(HistCol::Sections, &b).text, "3 / 5");
        // A Korean book with nothing counted has no analysis values.
        let mut k = book("k", "책");
        k.lang = hanstat_reading_core::lang::Lang::Ko;
        k.segmenter.clear();
        assert_eq!(cx.val(HistCol::Words, &k), Val::None);
        assert_eq!(cx.cell(HistCol::Language, &k).text, "Korean");
    }
}
