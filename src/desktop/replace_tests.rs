//! A replaced file takes along everything that was kept for the old one.

use crate::presets::ReaderPresetsStore;
use crate::reader_state::{BookDisplayOverride, ReaderPrefs};
use crate::replace::{Kept, Moved, compare};
use crate::store::YeduStore;
use hanstat::android_lan_core::{saved, tombstones::LocalSyncTombstones};
use hanstat::library_columns::{FieldType, Value};
use hanstat::reading_stats as rs;
use hanstat_reading_core::lang::Lang;
use hanstat_sync::lan::{self, SavedItem};
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn nothing_is_left_with_the_old_file() {
    let home = tempfile::tempdir().unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "replace_tests::in_its_own_profile"])
        .args(["--nocapture"])
        .env("HANSTAT_NO_SYNC", "1")
        .env("HANSTAT_DATA_DIR", home.path())
        .env("LOCALAPPDATA", home.path())
        .env("APPDATA", home.path())
        .env("HANSTAT_REPLACE_TEST", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let ran = String::from_utf8_lossy(&out.stdout).contains("1 passed");
    assert!(out.status.success() && ran, "{said}");
}

/// A made-up novel. `bad`: a chapter with private characters in its text, and
/// one without its first lines.
pub(crate) fn novel(bad: bool) -> String {
    let mut out = String::new();
    if !bad {
        out += "新版说明\n\n这是修订后的版本，补上了缺少的文字。\n\n";
    }
    for chapter in 1..=12 {
        out += &format!("第{chapter}章 旅途\n\n");
        for line in 0..60 {
            if bad && chapter == 5 && line < 3 {
                continue;
            }
            let text = |i: usize| {
                let seed = chapter * 100_003 + line * 211 + i * i * 17 + i;
                char::from_u32(0x4E00 + (seed * 7919 % 12_000) as u32).unwrap()
            };
            let mut text: String = (0..24).map(text).collect();
            if bad && chapter == 7 {
                text = text
                    .char_indices()
                    .map(|(i, c)| if i % 9 == 0 { '\u{E0AA}' } else { c })
                    .collect();
            }
            out += &format!("　　{text}。\n");
        }
        out += "\n";
    }
    out
}

fn everything(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        out.push(e.path());
        if e.path().is_dir() {
            everything(&e.path(), out)
        }
    }
}

/// Files and rows that still name book `id`.
fn left_over(home: &Path, id: &str) -> Vec<String> {
    let mut files = vec![];
    everything(home, &mut files);
    let mut found = vec![];
    for file in files {
        let name = file
            .strip_prefix(home)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        // The mark that tells other devices, and the history, where the old
        // id leads to the new one.
        if name.contains("sync-tombstones") || name.contains("progress.sqlite") {
            continue;
        }
        if name.contains(&id[..16]) {
            found.push(name.clone())
        }
        if file.extension().is_some_and(|e| e == "sqlite" || e == "db") {
            let db = rusqlite::Connection::open(&file).unwrap();
            let list = |sql: &str| -> Vec<String> {
                let mut q = db.prepare(sql).unwrap();
                let rows = q.query_map([], |r| r.get(0)).unwrap();
                rows.map(Result::unwrap).collect()
            };
            for table in list("SELECT name FROM sqlite_master WHERE type='table'") {
                for col in list(&format!("SELECT name FROM pragma_table_info('{table}')")) {
                    let sql = format!(
                        "SELECT count(*) FROM \"{table}\" WHERE CAST(\"{col}\" AS TEXT) LIKE ?1"
                    );
                    let n: u32 = db
                        .query_row(&sql, [format!("%{id}%")], |r| r.get(0))
                        .unwrap();
                    if n > 0 {
                        found.push(format!("{name}: {table}.{col}"))
                    }
                }
            }
        } else if file.is_file()
            && !name.ends_with("-wal")
            && String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains(id)
        {
            found.push(name)
        }
    }
    found
}

#[test]
#[ignore = "Child process of nothing_is_left_with_the_old_file only"]
fn in_its_own_profile() {
    if std::env::var_os("HANSTAT_REPLACE_TEST").is_none() {
        return;
    }
    let home = PathBuf::from(std::env::var_os("HANSTAT_DATA_DIR").unwrap());
    let outside = tempfile::tempdir().unwrap();
    let books = hanstat::books::dir_in(&hanstat::history::History::path());
    let add = |name: &str, bad: bool| {
        let path = outside.path().join(name);
        std::fs::write(&path, novel(bad)).unwrap();
        hanstat::books::import(&books, &path, None).unwrap()
    };
    let (was, is) = (add("旅途.txt", true), add("旅途 修订.txt", false));
    let (old, new) = (was.id.as_str(), is.id.as_str());
    let entry = |id: &str, path: &Path| {
        let mut e = crate::edit_book_tests::entry("a", "旅途");
        (e.id, e.path) = (id.to_owned(), path.to_owned());
        e
    };
    let mut store = YeduStore::load();
    store.record_analysed(entry(old, &was.path)).unwrap();
    store.rename(old, "我的旅途", 5).unwrap();

    // The seventh chapter, whose characters are damaged, and its text in both.
    let open = |p: &Path| {
        hanstat_reading_core::epub::Epub::open(p, Default::default(), Default::default()).unwrap()
    };
    let chars = |p: &Path, spine: usize| -> Vec<char> {
        let book = open(p);
        let mut sheets = Default::default();
        hanstat_reading_core::tree::build(&book, &book.spine[spine], &mut sheets).chars
    };
    let spine_of = |p: &Path, title: &str| {
        let toc = open(p).toc;
        toc.iter().find(|t| t.label.contains(title)).unwrap().spine
    };
    let from = spine_of(&was.path, "第9章");
    let text = chars(&was.path, from);
    let passage: String = text[400..430].iter().collect();
    let utf16 = |t: &[char]| t.iter().map(|c| c.len_utf16() as u32).sum::<u32>();

    // Everything that keeps something per book.
    rs::set_left_at_progress(old, from, 0, Some(400), Some(0.7));
    rs::hide_recent(old);
    rs::set_started(&[old.to_owned()], Some(20_000));
    rs::edit(|s| {
        let book = s.books.entry(old.to_owned()).or_default();
        book.title = "旅途".into();
        book.finished = Some(1_760_000_000);
        book.han_total = 5;
        let marks = &mut s.sync_meta.finished_updated_at;
        marks.insert(old.to_owned(), 1_760_000_000_000);
    });
    rs::save().unwrap();
    let item = |id: &str, passage: Option<&str>, start: u32, end: u32| SavedItem {
        id: id.into(),
        spine: from as u32,
        start,
        end,
        passage: passage.map(str::to_owned),
        note: "注".into(),
        updated_at: 7,
    };
    let start = utf16(&text[..400]);
    let end = utf16(&text[..430]);
    let items = [
        item("1", Some(&passage), start, end),
        item("2", None, start, start),
    ];
    saved::write_book(old, &items).unwrap();
    let word = lan::SavedWordSync {
        word: "旅途".into(),
        book_id: old.to_owned(),
        fields_json: "{}".into(),
        updated_at: 7,
    };
    let words = lan::SavedWordsSync {
        items: vec![word],
        ..Default::default()
    };
    crate::saved_words::merge_sync(&words).unwrap();
    crate::script_view::SavedState::default().set(old, true);
    let field = store.columns.add_field("Mood", FieldType::Text);
    let mood = Some(Value::Text("good".into()));
    store.columns.set_value(old, field, mood);
    store.columns.save().unwrap();
    store.known.set_read(hanstat::known::ReadBook {
        id: old.to_owned(),
        title: "旅途".into(),
        words: vec!["旅途".into()],
        read: 5,
        ..Default::default()
    });
    store.known.save().unwrap();
    let series = hanstat::settings::BookSeriesOverride {
        series: Some("旅途三部曲".into()),
        ..Default::default()
    };
    store.settings.book_series.insert(old.to_owned(), series);
    let input = hanstat::extract::InputOptions {
        language: hanstat_reading_core::extract::LanguageChoice::Chinese,
        ..Default::default()
    };
    store.settings.set_inputs_for(old, input);
    let jieba = Some(hanstat::segment::SegmenterKind::Jieba);
    store.settings.set_segmenter_for(old, jieba);
    store.settings.save().unwrap();
    // A chapter was left out on another device.
    let choice = lan::BookAnalysisOverrideSync {
        language: "zh".into(),
        segmenter: "jieba".into(),
        excluded_sections: vec![from as u32],
        updated_at: 7,
        ..Default::default()
    };
    let choices = lan::AnalysisOverridesSync {
        books: [(old.to_owned(), choice)].into(),
    };
    crate::sync_backend::merge_desktop_analysis_overrides(&mut store.settings, &choices);
    store.settings.set_segmenter_for(old, jieba);
    store.left_out.insert(old.to_owned());
    let mut plan = hanstat::plan::Settings::default();
    store.save_left_out(&mut plan);
    plan.set_manual_order(Lang::Zh, vec!["f".repeat(64), old.to_owned()]);
    plan.save().unwrap();
    let mut presets = ReaderPresetsStore::load();
    presets.set_book_preset(old, Some("night".into())).unwrap();
    let mut prefs = ReaderPrefs::default();
    let own = BookDisplayOverride {
        size: Some(30.0),
        ..Default::default()
    };
    prefs.book_overrides.insert(old.to_owned(), own);
    prefs
        .vn
        .book_backgrounds
        .insert(old.to_owned(), "moon".into());
    prefs.vn.gate_positions.insert(format!("{old}:moon"), 0.7);
    prefs.save();
    let (mut styles, _) = hanstat::style::Store::load();
    let rating = hanstat::style::Rating {
        score: 5.5,
        samples: vec![5.5],
        method: hanstat::style::method_for(Lang::Zh).to_owned(),
        rated: 1,
    };
    styles.insert(old.to_owned(), rating);
    styles.save().unwrap();
    let audio = crate::tts_engine::book_audio_cache_dir;
    std::fs::create_dir_all(audio(old).join("native")).unwrap();
    std::fs::write(audio(old).join("0123456789abcdef.opus"), "clip").unwrap();
    let damaged = spine_of(&was.path, "第7章");
    for spine in [from, damaged] {
        std::fs::write(audio(old).join(format!("native/{spine}.mp3")), "said").unwrap();
    }
    rs::flush();
    hanstat::saver::flush();
    assert!(
        left_over(&home, old).len() > 14,
        "{:?}",
        left_over(&home, old)
    );

    store.record_analysed(entry(new, &is.path)).unwrap();
    let same = compare(
        (&was.path, Default::default()),
        (&is.path, Default::default()),
    );
    let same = same.unwrap();
    assert!(same.shared > 0.93, "{}", same.shared);
    let mut kept = Kept {
        store: &mut store,
        prefs: &mut prefs,
        behind_preset: None,
        presets: &mut presets,
        plan: &mut plan,
    };
    // It was only looked at: that is no place.
    rs::set_left_at_progress(new, 0, 0, Some(0), Some(0.0));
    let looked = rs::left_at(new).unwrap();
    kept.move_book(old, new, Moved::Text(&same));
    assert!(rs::left_at(new).unwrap().saved_ms_eff() > looked.saved_ms_eff());
    rs::save().unwrap();
    rs::flush();
    hanstat::saver::flush();
    // Other devices are told that the old book lost its preset.
    let mark = presets.data.book_presets.remove(old).unwrap();
    assert!(mark.preset_id.is_none() && mark.at > 7);
    presets.save().unwrap();
    hanstat::saver::flush();
    assert_eq!(left_over(&home, old), Vec::<String>::new());

    // And all of it is with the new one.
    let to = spine_of(&is.path, "第9章");
    let now = chars(&is.path, to);
    let place = rs::left_at(new).unwrap();
    assert_eq!(place.spine as usize, to);
    assert_eq!(now[place.source.unwrap() as usize], text[400]);
    assert!(place.progress.unwrap() > 0.6 && place.progress.unwrap() < 0.8);
    let items = saved::load_book(new);
    assert_eq!(items.len(), 2);
    let whole: Vec<u16> = now.iter().collect::<String>().encode_utf16().collect();
    let shown = &whole[items[0].start as usize..items[0].end as usize];
    let letters = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    assert_eq!(
        letters(&String::from_utf16(shown).unwrap()),
        letters(&passage)
    );
    assert!(audio(new).join("0123456789abcdef.opus").is_file());
    assert!(audio(new).join(format!("native/{to}.mp3")).is_file());
    // The recording of a chapter whose text changed would not fit it.
    assert_eq!(
        std::fs::read_dir(audio(new).join("native"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(
        presets.data.book_presets[new].preset_id.as_deref(),
        Some("night")
    );
    assert_eq!(prefs.book_overrides[new].size, Some(30.0));
    assert_eq!(prefs.vn.gate_positions[&format!("{new}:moon")], 0.7);
    assert_eq!(plan.manual_order(Lang::Zh).unwrap()[1], new);
    assert!(hanstat::style::Store::load().0.get(new).is_some());
    let store = YeduStore::load();
    let books: Vec<_> = store.history.all().map(|e| e.id.clone()).collect();
    assert_eq!(books, [new]);
    assert_eq!(store.history.find(new).unwrap().title, "我的旅途");
    assert_eq!(store.known.read_book(new).unwrap().words, ["旅途"]);
    assert!(store.left_out.contains(new) && store.columns.value(new, field).is_some());
    assert!(store.settings.book_series.contains_key(new));
    assert_eq!(store.settings.book_segmenter_override(new), jieba);
    // The chapter left out is the one with the same text.
    let input = store.settings.inputs_for(&is.path, Some(new));
    let counted = crate::sync_backend::synced_sections(new, &is.path, input, None).unwrap();
    let left_out: Vec<_> = (0..counted.len()).filter(|&i| !counted[i]).collect();
    let book = hanstat::extract::InputOptions::load(input, &is.path, None).unwrap();
    assert_eq!(left_out.len(), 1);
    assert!(book.sections[left_out[0]].label.contains("第9章"));
    assert!(crate::script_view::SavedState::load().shown(new));
    rs::with(|s| {
        assert!(s.hidden_recent.contains(new) && s.started_day(new).is_some());
        assert_eq!(s.books[new].finished, Some(1_760_000_000));
        // What the statistics say of the book is of the new file.
        assert_eq!(s.books[new].title, "我的旅途");
        assert_ne!(s.books[new].han_total, 5);
        assert!(s.sync_meta.finished_updated_at.contains_key(new));
    });
    let marks = LocalSyncTombstones::load();
    assert_eq!(marks.replaced_by(old), Some(new));
    assert!(is.path.is_file() && !was.path.exists());

    // The first file again.
    let back = add("旅途.txt", true);
    assert_eq!(back.id, old);
    let mut store = YeduStore::load();
    store.record_analysed(entry(old, &back.path)).unwrap();
    let mut kept = Kept {
        store: &mut store,
        prefs: &mut prefs,
        behind_preset: None,
        presets: &mut presets,
        plan: &mut plan,
    };
    kept.move_book(new, old, Moved::Chapters(&[]));
    let marks = LocalSyncTombstones::load();
    assert_eq!(marks.replaced_by(old), None);
    assert_eq!(marks.replaced_by(new), Some(old));
    assert!(!marks.should_delete_local_book(old) && back.path.is_file());
}
