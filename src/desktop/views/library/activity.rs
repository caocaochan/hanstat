//! Display-only projection. Never persist estimates as reader sessions or use them
//! to infer reading time, speed, streaks or goal achievements.
use crate::store::BookRow;
use hanstat::{known::ReadBook, reading_stats as rs};
use std::collections::{BTreeMap, HashMap};

pub(in crate::views) struct Mark {
    pub start: i32,
    pub end: i32,
    pub extra: u64,
}

impl Mark {
    // Allocate whole characters, with the remainder on the earliest days.
    fn through(&self, exclusive: i32) -> u64 {
        hanstat_stats::stats::dated_book_through(self.start, self.end, self.extra, exclusive)
    }
}

pub(in crate::views) struct Activity {
    pub summary: rs::Summary,
    pub settings: rs::TrackerSettings,
    pub marks: HashMap<String, Mark>,
    /// Start days given by hand for books not marked read. They bring no characters.
    pub started: HashMap<String, i32>,
    /// What the clock measured in books, for reading speed.
    pub timed_days: BTreeMap<i32, rs::Day>,
    pub day_books: BTreeMap<i32, Vec<(String, f64, u64)>>,
}

impl Activity {
    pub fn new<'a>(
        mut summary: rs::Summary,
        settings: rs::TrackerSettings,
        read: impl Iterator<Item = &'a ReadBook>,
        library: &[BookRow],
        begun: impl Iterator<Item = (&'a BookRow, i32)>,
    ) -> Self {
        let timed_days = summary.prose.clone();
        let mut marks = HashMap::new();
        let mut indices: HashMap<_, _> = summary
            .books
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (id.clone(), i))
            .collect();
        let lengths: HashMap<_, _> = library
            .iter()
            .map(|b| (b.id.as_str(), b.han_total))
            .collect();
        for m in read {
            if marks.contains_key(&m.id) {
                continue;
            }
            let marked = rs::day_of(m.read, &settings);
            let end = m.finished.unwrap_or(marked);
            let start = m.started.unwrap_or(end);
            // Bound imported ranges before iterating. A missing timestamp has no date.
            if (m.finished.is_none() && m.read == 0)
                || start < -25567
                || end > summary.today
                || start > end
            {
                continue;
            }
            let index = *indices.entry(m.id.clone()).or_insert_with(|| {
                summary.books.push((
                    m.id.clone(),
                    rs::BookRow {
                        lang: m.lang(),
                        ..Default::default()
                    },
                ));
                summary.books.len() - 1
            });
            let b = &mut summary.books[index].1;
            if b.title.trim().is_empty() {
                b.title.clone_from(&m.title);
            }
            let length = if m.han > 0 {
                m.han
            } else {
                lengths.get(m.id.as_str()).copied().unwrap_or_default()
            };
            let extra = length.saturating_sub(settings.goal_day(&b.totals).read_chars);
            let mark = Mark { start, end, extra };
            if extra > 0 {
                for day in start..=end {
                    let share = mark.through(day + 1) - mark.through(day);
                    if share == 0 {
                        break;
                    }
                    b.days.entry(day).or_default().read_chars += share;
                    summary.days.entry(day).or_default().read_chars += share;
                }
                b.totals.read_chars += extra;
                summary.totals.read_chars += extra;
            }
            marks.insert(m.id.clone(), mark);
        }
        let mut started = HashMap::new();
        for (book, day) in begun {
            if marks.contains_key(&book.id) || day > summary.today {
                continue;
            }
            if !indices.contains_key(&book.id) {
                let row = rs::BookRow {
                    title: book.title.clone(),
                    lang: book.lang,
                    ..Default::default()
                };
                summary.books.push((book.id.clone(), row));
            }
            started.insert(book.id.clone(), day);
        }
        let mut day_books = BTreeMap::<_, Vec<_>>::new();
        for (_, book) in &summary.books {
            for (&day, d) in &book.days {
                let counted = settings.goal_day(d);
                if counted.read_secs >= 1.0 || counted.read_chars > 0 {
                    day_books.entry(day).or_default().push((
                        book.title.clone(),
                        counted.read_secs,
                        counted.read_chars,
                    ));
                }
            }
        }
        for list in day_books.values_mut() {
            list.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        }
        summary.books_finished = summary
            .books
            .iter()
            .filter(|(id, b)| b.finished.is_some() || marks.contains_key(id))
            .count();
        Self {
            summary,
            settings,
            marks,
            started,
            timed_days,
            day_books,
        }
    }

    pub fn finish_day(&self, id: &str, b: &rs::BookRow) -> Option<i32> {
        self.marks
            .get(id)
            .map(|m| m.end)
            .or_else(|| b.finished.map(|ts| rs::day_of(ts, &self.settings)))
    }

    pub fn manual_in(&self, id: Option<&str>, bounds: &Option<(i32, i32, String)>) -> u64 {
        let count = |m: &Mark| match bounds {
            Some((s, e, _)) => m.through(*e) - m.through(*s),
            None => m.extra,
        };
        match id {
            Some(id) => self.marks.get(id).map_or(0, count),
            None => self.marks.values().map(count).sum(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backfill_preserves_timing_and_allocates_once_before_period_filtering() {
        let d = rs::Day {
            read_chars: 30,
            read_secs: 120.0,
            ..Default::default()
        };
        let days = BTreeMap::from([(1, d)]);
        let summary = rs::Summary {
            today: 10,
            days: days.clone(),
            prose: days.clone(),
            totals: d,
            books: vec![(
                "a".into(),
                rs::BookRow {
                    days,
                    totals: d,
                    ..Default::default()
                },
            )],
            ..Default::default()
        };
        let m = ReadBook {
            id: "a".into(),
            han: 101,
            started: Some(2),
            finished: Some(4),
            ..Default::default()
        };
        let a = Activity::new(
            summary,
            Default::default(),
            [&m, &m].into_iter(),
            &[],
            [].into_iter(),
        );
        assert_eq!(a.summary.totals.read_chars, 101);
        assert_eq!(a.summary.totals.read_secs, 120.0);
        assert_eq!(a.timed_days.len(), 1);
        assert_eq!(a.summary.days[&2].read_chars, 24);
        assert_eq!(a.manual_in(Some("a"), &Some((3, 5, String::new()))), 47);
        assert_eq!(a.summary.books.len(), 1);
    }
    #[test]
    fn undated_marks_use_tracker_day_and_edits_move_the_credit() {
        let s = rs::TrackerSettings::default();
        let mut m = ReadBook {
            id: "a".into(),
            read: 864000,
            han: 7,
            ..Default::default()
        };
        let day = rs::day_of(m.read, &s);
        let build = |m: &ReadBook| {
            Activity::new(
                rs::Summary {
                    today: 20,
                    ..Default::default()
                },
                s.clone(),
                std::iter::once(m),
                &[],
                std::iter::empty(),
            )
        };
        assert_eq!(build(&m).summary.days[&day].read_chars, 7);
        m.finished = Some(3);
        let a = build(&m);
        assert_eq!(a.summary.days.len(), 1);
        assert_eq!(a.day_books[&3][0].2, 7);
        m.started = Some(i32::MIN);
        assert!(build(&m).summary.days.is_empty());
    }
}
