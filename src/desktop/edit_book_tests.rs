//! What the user typed about a book, and the cover they chose, stay when the
//! book is read again or replaced.

use crate::store::YeduStore;
use hanstat::covers::{self, CoverMark, Wanted};
use hanstat::history::Entry;
use hanstat::settings::BookAuthor;
use std::process::Command;

pub fn entry(id: &str, title: &str) -> Entry {
    Entry {
        id: id.repeat(64),
        path: format!("{id}.epub").into(),
        title: title.into(),
        analysed: 1,
        stats: hanstat::history::Stats {
            format: "EPUB".into(),
            language: Default::default(),
            variant: "Simplified".into(),
            segmenter: "LTP perceptron".into(),
            sections_included: 1,
            sections_total: 1,
            han_total: 1,
            han_unique: 1,
            words_total: 1,
            words_unique: 1,
            words_for_98: 1,
            known: None,
        },
        sections: None,
        inputs: String::new(),
    }
}

#[test]
fn what_was_chosen_for_a_book_stays() {
    let home = tempfile::tempdir().unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "edit_book_tests::in_its_own_profile",
        ])
        .args(["--nocapture"])
        .env("HANSTAT_NO_SYNC", "1")
        .env("HANSTAT_DATA_DIR", home.path())
        .env("LOCALAPPDATA", home.path())
        .env("APPDATA", home.path())
        .env("HANSTAT_EDIT_TEST", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
}

#[test]
#[ignore = "Child process of what_was_chosen_for_a_book_stays only"]
fn in_its_own_profile() {
    if std::env::var_os("HANSTAT_EDIT_TEST").is_none() {
        return;
    }
    let (old, new) = ("a".repeat(64), "b".repeat(64));
    let title = |s: &YeduStore, id: &str| s.history.find(id).unwrap().title.clone();
    let mut store = YeduStore::load();
    store.record_analysed(entry("a", "三体（全集）")).unwrap();
    store.rename(&old, "三体", 5).unwrap();
    let author = BookAuthor {
        author: String::new(),
        updated_at: 5,
    };
    store.settings.book_authors.insert(old.clone(), author);
    store.file_authors.insert(old.clone(), "某网站".into());
    store.settings.save().unwrap();
    covers::store()
        .choose(&old, CoverMark::title_card(5))
        .unwrap();

    // Analysed again: the file still says its own title.
    store.refresh_analysed(entry("a", "三体（全集）")).unwrap();
    store.record_analysed(entry("a", "三体（全集）")).unwrap();
    assert_eq!(title(&store, &old), "三体");
    assert_eq!(store.file_title(&old), Some("三体（全集）"));
    store.rebuild_books_from_history();
    // An author taken away does not come back from the file.
    assert_eq!(store.author(&old), "");

    // A cover from an analysis does not replace the title card.
    let mut png = Vec::new();
    image::RgbaImage::new(40, 60)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    covers::keep_own(&old, &png);
    assert!(!hanstat::history::cover_path(&old).exists());

    // A new edition, with its own title.
    store
        .record_analysed(entry("b", "三体（全集）二版"))
        .unwrap();
    store.rekey_book(&old, &new, crate::replace::Moved::Chapters(&[]));
    let store = YeduStore::load();
    assert_eq!(title(&store, &new), "三体");
    assert_eq!(store.file_title(&new), Some("三体（全集）二版"));
    assert!(store.settings.book_authors.contains_key(&new));
    assert!(!store.settings.book_authors.contains_key(&old));
    assert_eq!(covers::store().wanted(&new), Wanted::Card);
    assert_eq!(covers::store().wanted(&old), Wanted::Own);
}
