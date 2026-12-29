use super::cmp_marked_read;
use crate::store::BookRow;
use std::path::PathBuf;

fn sample_book(title: &str, marked_read: bool, marked_read_at: Option<u64>) -> BookRow {
    BookRow {
        id: title.to_owned(),
        title: title.to_owned(),
        author: String::new(),
        path: PathBuf::new(),
        lang: hanstat_reading_core::lang::Lang::Zh,
        variant: String::new(),
        format: "EPUB".to_owned(),
        segmenter: String::new(),
        han_total: 1000,
        han_unique: 100,
        words_total: 500,
        words_unique: 100,
        words_for_98: 90,
        known_pct: None,
        unique_known_pct: None,
        unknown_words: None,
        difficulty: None,
        analysed: 0,
        last_read: None,
        read_secs: 0.0,
        read_chars: 0,
        finished: false,
        marked_read,
        marked_read_at,
        progress: 0.0,
        est_minutes_left: 0.0,
        extra: Default::default(),
    }
}

#[test]
fn legacy_mark_uses_library_length_and_keeps_real_finish_separate() {
    use hanstat::{known::ReadBook, reading_stats as rs};
    let book = sample_book("Read", true, Some(1));
    let m = ReadBook {
        id: book.id.clone(),
        started: Some(2),
        finished: Some(3),
        ..Default::default()
    };
    let mut summary = rs::Summary {
        today: 10,
        ..Default::default()
    };
    let d = rs::Day {
        read_chars: 200,
        listen_chars: 100,
        ..Default::default()
    };
    summary.books.push((
        book.id.clone(),
        rs::BookRow {
            totals: d,
            finished: Some(1),
            ..Default::default()
        },
    ));
    let settings = rs::TrackerSettings {
        goal_listening: true,
        ..Default::default()
    };
    // Started in another app and never finished: a row with a date, no characters, not read.
    let begun = sample_book("Begun", false, None);
    let books = [book, begun.clone()];
    let activity = super::Activity::new(
        summary,
        settings,
        std::iter::once(&m),
        &books,
        books.iter().map(|b| (b, 5)),
    );
    assert_eq!(activity.started.len(), 1);
    assert_eq!(activity.started.get(&begun.id), Some(&5));
    let row = &activity.summary.books[1].1;
    assert_eq!(row.title, begun.title);
    assert_eq!(activity.finish_day(&begun.id, row), None);
    assert_eq!(activity.summary.books_finished, 1);
    assert_eq!(activity.manual_in(None, &None), 700);
    assert_eq!(
        activity.finish_day("Read", &activity.summary.books[0].1),
        Some(3)
    );
}

#[test]
fn marked_read_sort_groups_read_status_and_orders_timestamps() {
    let mut books = [
        sample_book("Unread B", false, None),
        sample_book("Read Older", true, Some(100)),
        sample_book("Unread A", false, None),
        sample_book("Read Newer", true, Some(200)),
    ];

    // Descending (default first click): marked-read books first, newest marked first,
    // then unread books A–Z.
    books.sort_by(|a, b| cmp_marked_read(a, b, false));
    let desc_titles: Vec<&str> = books.iter().map(|b| b.title.as_str()).collect();
    assert_eq!(
        desc_titles,
        vec!["Read Newer", "Read Older", "Unread A", "Unread B"]
    );

    // Ascending (second click): unread books first A–Z, then marked-read oldest to newest.
    books.sort_by(|a, b| cmp_marked_read(a, b, true));
    let asc_titles: Vec<&str> = books.iter().map(|b| b.title.as_str()).collect();
    assert_eq!(
        asc_titles,
        vec!["Unread A", "Unread B", "Read Older", "Read Newer"]
    );
}
