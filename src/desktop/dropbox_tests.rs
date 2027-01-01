//! Dropbox syncs of whole profiles, each in a process of its own, through a
//! Dropbox in memory that answers over HTTP on this computer.
use super::*;
use hanstat::dict::dropbox_client::{Answer, Host, Request};
use hanstat::history::{Entry, History, Stats};
use hanstat_dict::testing::FakeDropbox;
use hanstat_sync::sync_assets::dict_mark_names;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::Command;

/// The requests for Dropbox go to a port of this computer.
pub(super) struct Local(pub u16);

impl Host for Local {
    fn post(&self, r: &Request) -> Result<Answer, String> {
        let (_, path) = r.url.split_once(".com/").unwrap();
        let mut head = format!(
            "POST /{path} HTTP/1.1\r\nContent-Length: {}\r\n",
            r.body.len()
        );
        for (name, value) in &r.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        let ask = || {
            let mut socket = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, self.0))?;
            socket.write_all(format!("{head}\r\n").as_bytes())?;
            socket.write_all(r.body)?;
            let mut all = Vec::new();
            socket.read_to_end(&mut all).map(|_| all)
        };
        let all = ask().map_err(|e: std::io::Error| {
            eprintln!("{path}: {e}");
            e.to_string()
        })?;
        let end = all.windows(4).position(|w| w == b"\r\n\r\n");
        let end = end.ok_or("no answer")?;
        let status = std::str::from_utf8(&all[9..12]).unwrap().parse().unwrap();
        Ok(Answer {
            status,
            body: all[end + 4..].to_vec(),
            ..Answer::default()
        })
    }

    fn sleep(&self, _: Duration) {}
}

pub(super) fn add_to_library(path: &Path, title: &str) -> String {
    let (mut shelf, _) = History::load();
    let books = hanstat::books::dir_in(&History::path());
    let kept = hanstat::books::import(&books, path, None).unwrap();
    shelf
        .record_uncounted(Entry {
            id: kept.id.clone(),
            title: title.to_owned(),
            path: kept.path,
            stats: Stats::uncounted(hanstat_reading_core::lang::Lang::Zh, "TXT"),
            analysed: 0,
            sections: None,
            inputs: String::new(),
        })
        .unwrap();
    kept.id
}

/// A dictionary that can't be made smaller.
pub(super) fn add_dictionary(root: &Path, id: &str, title: &str, bytes: usize) {
    let dir = root.join("dictionaries").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let mut n = bytes as u64;
    let data: Vec<u8> = std::iter::repeat_with(|| {
        n = n.wrapping_mul(6364136223846793005).wrapping_add(1);
        (n >> 33) as u8
    })
    .take(bytes)
    .collect();
    std::fs::write(dir.join("gloss.bin"), data).unwrap();
    let meta = json!({"version":1,"title":title,"revision":"1"});
    std::fs::write(dir.join("meta.json"), meta.to_string()).unwrap();
    let list = root.join("dictionaries/dictionaries.json");
    let mut all: Value = std::fs::read(&list)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({"dicts":[]}));
    let rows = all["dicts"].as_array_mut().unwrap();
    rows.push(json!({"id":id,"enabled":true}));
    std::fs::write(list, all.to_string()).unwrap();
}

pub(super) fn dictionary_titles(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(root.join("dictionaries"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|d| std::fs::read(d.path().join("meta.json")).ok())
        .map(|b| serde_json::from_slice::<Value>(&b).unwrap())
        .map(|v| v["title"].as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

pub(super) fn delete_dictionary(root: &Path, title: &str, everywhere: bool) {
    let list = root.join("dictionaries/dictionaries.json");
    let mut all: Value = serde_json::from_slice(&std::fs::read(&list).unwrap()).unwrap();
    all["dicts"].as_array_mut().unwrap().retain(|d| {
        let dir = root.join("dictionaries").join(d["id"].as_str().unwrap());
        let meta: Value =
            serde_json::from_slice(&std::fs::read(dir.join("meta.json")).unwrap()).unwrap();
        let other = meta["title"] != title;
        if !other {
            std::fs::remove_dir_all(dir).unwrap();
        }
        other
    });
    std::fs::write(list, all.to_string()).unwrap();
    LocalSyncTombstones::update(|t| {
        let names = dict_mark_names(title);
        if everywhere {
            t.record_asset_deleted_all("dict", &names, now_unix_ms());
        } else {
            t.record_asset_deleted_local("dict", &names);
        }
    })
    .unwrap();
}

pub(super) fn reader() -> LanReaderState {
    let prefs = crate::reader_state::ReaderPrefs::load();
    LanReaderState {
        layout: ReaderLayoutMode::SinglePage,
        theme_id: prefs.theme.clone(),
        font_size: prefs.size,
        line_height: prefs.line_spacing,
        prefs,
    }
}

fn apply_test_reader_settings(applied: Option<&(PortableSettings, SettingsChoice)>) {
    let Some((incoming, choice)) = applied else {
        return;
    };
    if choice.reader_prefs
        && let Some(rp) = &incoming.reader_prefs
    {
        let mut prefs = crate::reader_state::ReaderPrefs::load();
        apply_reader_learning_to_prefs(&mut prefs, rp);
        prefs.save();
    }
}

/// What the window does for a Dropbox sync, without the window.
pub(super) fn dropbox_sync(port: u16, prefs: PeerSyncPrefs) -> Result<DropboxSyncOutcome, String> {
    let store = YeduStore::load();
    let books: Vec<_> = store
        .books
        .iter()
        .map(|b| (b.id.clone(), b.title.clone(), b.path.clone()))
        .collect();
    let input = DropboxSyncInput {
        expected_places: books
            .iter()
            .map(|b| (b.0.clone(), reading_stats::left_at(&b.0)))
            .collect(),
        books,
        reader: reader(),
        known: store.known.clone(),
        columns: store.columns.clone(),
        settings: store.settings.clone(),
        prefs,
        manual: true,
        active_reader_book_id: None,
        pending_delete_ids: HashSet::new(),
    };
    let client = Client::new(Arc::new(Local(port)), "refresh");
    let outcome = sync_dropbox_with(input, &client, &|_, _, _| ())?;
    apply_test_reader_settings(outcome.applied_reader_settings.as_ref());
    for path in &outcome.import_paths {
        let title = path.file_stem().unwrap().to_string_lossy().into_owned();
        add_to_library(path, &title);
    }
    let (mut shelf, _) = History::load();
    let gone = &outcome.deleted_book_ids;
    shelf.take_matching(|e| gone.contains(&e.id)).unwrap();
    Ok(outcome)
}

/// Give the book `old` the file of `new`, as the app does.
fn replace(old: &str, new: &str) {
    use crate::replace::{Kept, Moved, compare};
    let mut store = YeduStore::load();
    let path = |id: &str| store.history.find(id).unwrap().path.clone();
    let (a, b) = (path(old), path(new));
    let same = compare((&a, Default::default()), (&b, Default::default())).unwrap();
    let mut kept = Kept {
        store: &mut store,
        prefs: &mut crate::reader_state::ReaderPrefs::load(),
        behind_preset: None,
        presets: &mut crate::presets::ReaderPresetsStore::load(),
        plan: &mut hanstat::plan::Settings::load().0,
    };
    kept.move_book(old, new, Moved::Text(&same));
}

/// Ids, places and notes of the books here.
fn kept_here() -> Value {
    let (shelf, _) = History::load();
    let book = |e: &Entry| {
        let notes = hanstat::android_lan_core::saved::load_book(&e.id);
        let notes: Vec<_> = notes.iter().map(|n| (n.spine, n.note.clone())).collect();
        let place = reading_stats::left_at(&e.id).map(|p| p.spine);
        (e.id.clone(), json!({"place": place, "notes": notes}))
    };
    shelf
        .all()
        .map(book)
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// A comic read to `page`, from 0; one that is new gets a file's name only.
fn read_comic(id: &str, page: u32) {
    use hanstat::comics::{Comic, shelf};
    let mut store = shelf().store().unwrap();
    let comic = Comic {
        id: id.into(),
        title: format!("Comic {}", &id[..4]),
        pages: 20,
        kind: "zip".into(),
        location: format!("C:/{id}.cbz"),
        ..Comic::default()
    };
    store.add(&comic).unwrap();
    store.set_place(id, page, 0.0).unwrap();
}

/// Pages by comic, with those whose file is elsewhere, and the bookmarks.
fn comics_here() -> Value {
    let store = hanstat::comics::shelf().store().unwrap();
    let pages = |all: Vec<hanstat::comics::Comic>| -> serde_json::Map<_, _> {
        all.into_iter().map(|c| (c.id, json!(c.page))).collect()
    };
    let bookmarks = store.bookmarks().unwrap();
    let bookmarks: Vec<_> = bookmarks.into_iter().map(|b| b.url).collect();
    json!({
        "here": pages(store.list().unwrap()),
        "elsewhere": pages(store.elsewhere().unwrap()),
        "bookmarks": bookmarks,
    })
}

fn step(home: &Path, port: u16, todo: Value) -> Value {
    step_of(&std::env::current_exe().unwrap(), home, port, todo)
}

/// `exe`: the tests of this version, or of an older one.
fn step_of(exe: &Path, home: &Path, port: u16, todo: Value) -> Value {
    std::fs::create_dir_all(home).unwrap();
    let out = Command::new(exe)
        .args([
            "--ignored",
            "--exact",
            "sync_backend::dropbox_tests::dropbox_step",
            "--nocapture",
        ])
        .env("HANSTAT_NO_SYNC", "1")
        .env("HANSTAT_DATA_DIR", home)
        .env("LOCALAPPDATA", home)
        .env("APPDATA", home)
        .env("HANSTAT_PAIR_TEST", home)
        .env("HANSTAT_PROFILE_STEP", todo.to_string())
        .env("HANSTAT_DROPBOX_PORT", port.to_string())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{todo}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    eprint!("{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&std::fs::read(home.join("step.json")).unwrap()).unwrap()
}

#[test]
#[ignore = "Child process of the tests here only"]
fn dropbox_step() {
    let home = PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(hanstat::models::app_dir(), home);
    let port = std::env::var("HANSTAT_DROPBOX_PORT").unwrap();
    let port = port.parse().unwrap();
    let todo = std::env::var("HANSTAT_PROFILE_STEP").unwrap();
    let todo: Value = serde_json::from_str(&todo).unwrap();
    let mut said = Value::Null;
    for row in todo.as_array().unwrap() {
        let arg = |n: usize| row[n].as_str().unwrap();
        match arg(0) {
            "book" => {
                let txt = home.join(format!("{}.txt", arg(1)));
                std::fs::write(&txt, format!("第一章\n{}旧事。\n", arg(1)).repeat(500)).unwrap();
                add_to_library(&txt, arg(1));
            }
            "dictionary" => {
                add_dictionary(&home, arg(1), arg(2), row[3].as_u64().unwrap() as usize);
            }
            "delete dictionary" => delete_dictionary(&home, arg(1), row[2] == true),
            "novel" => {
                let txt = home.join(format!("{}.txt", arg(1)));
                let bad = row[2] == true;
                std::fs::write(&txt, crate::replace_tests::novel(bad)).unwrap();
                add_to_library(&txt, arg(1));
            }
            "note" => {
                let (shelf, _) = History::load();
                let id = &shelf.all().find(|e| e.title == arg(1)).unwrap().id;
                let note = hanstat_sync::lan::SavedItem {
                    id: arg(3).into(),
                    spine: row[2].as_u64().unwrap() as u32,
                    start: 400,
                    end: 400,
                    passage: None,
                    note: arg(3).into(),
                    updated_at: hanstat::android_lan_core::transport::now_ms(),
                };
                hanstat::android_lan_core::saved::merge_book(id, &[note]).unwrap();
            }
            "replace" => {
                let (shelf, _) = History::load();
                let id = |title| shelf.all().find(|e| e.title == title).unwrap().id.clone();
                replace(&id(arg(1)), &id(arg(2)));
            }
            // As the app does after a sync.
            "follow" => {
                let marks = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
                for (old, new) in marks.replaced_books() {
                    let (shelf, _) = History::load();
                    if shelf.find(old).is_some() && shelf.find(new).is_some() {
                        replace(old, new);
                    }
                }
            }
            "comic" => read_comic(arg(1), row[2].as_u64().unwrap() as u32),
            "place" => {
                let (shelf, _) = History::load();
                let id = &shelf.all().find(|e| e.title == arg(1)).unwrap().id;
                let spine = row[2].as_u64().unwrap() as usize;
                let progress = row[3].as_f64().map(|p| p as f32);
                reading_stats::set_left_at_progress(id, spine, 0, Some(0), progress);
                reading_stats::save().unwrap();
            }
            "bookmark" => {
                let store = hanstat::comics::shelf().store().unwrap();
                store.bookmark(arg(1), row[2].as_str()).unwrap();
            }
            "sync" => {
                let prefs = PeerSyncPrefs {
                    dict_bundles: row[1] != false,
                    ..PeerSyncPrefs::default()
                };
                said = match dropbox_sync(port, prefs) {
                    Ok(o) => json!({"said": o.summary, "warnings": o.warnings,
                        "ask": o.ask_space.is_some()}),
                    Err(e) => json!({"error": e}),
                };
            }
            other => panic!("{other}"),
        }
    }
    reading_stats::flush();
    hanstat::saver::flush();
    let (shelf, _) = History::load();
    let mut books: Vec<_> = shelf.all().map(|e| e.title.clone()).collect();
    books.sort();
    said["books"] = json!(books);
    let at_end = |id: &str| reading_stats::left_at(id).is_some_and(|p| p.is_finished());
    let finished = shelf.all().filter(|e| at_end(&e.id));
    let finished: Vec<_> = finished.map(|e| e.title.clone()).collect();
    said["finished"] = json!(finished);
    said["dictionaries"] = json!(dictionary_titles(&home));
    said["comics"] = comics_here();
    said["kept"] = kept_here();
    std::fs::write(home.join("step.json"), said.to_string()).unwrap();
}

/// What both sides look at in the test with a phone.
fn profile(root: &Path, fake: &FakeDropbox, result: Value) -> Value {
    let (shelf, _) = History::load();
    let books: serde_json::Map<_, _> = shelf
        .all()
        .map(|b| {
            let place = reading_stats::left_at(&b.id).map(|p| p.spine);
            let secs =
                reading_stats::with(|s| s.books.get(&b.id).map_or(0.0, |b| b.totals().read_secs));
            let secs = secs.round() as u64;
            let notes: Vec<String> = hanstat::android_lan_core::saved::load_book(&b.id)
                .into_iter()
                .map(|n| n.note)
                .collect();
            (
                b.title.clone(),
                json!({"id": b.id, "chapter": place, "seconds": secs, "notes": notes}),
            )
        })
        .collect();
    let mut moved = fake.moved();
    moved.retain(|m| {
        let list = ["/devices/", "/progress-v1/", ".zip.json"];
        !list.iter().any(|l| m.contains(l))
    });
    let rprefs = crate::reader_state::ReaderPrefs::load();
    let tts = crate::tts_engine::TtsConfig::load();
    json!({
        "result": result,
        "books": books,
        "dictionaries": dictionary_titles(root),
        "goal": reading_stats::export_tracker_sync_settings().daily_goal_minutes,
        "comics": comics_here(),
        "moved": moved,
        "cloud": fake.paths(),
        "tts_zh_speed": (tts.playback_speed * 100.0).round() as i64,
        "vn_style": format!("{:?}", rprefs.vn.style),
        "bottom_bar_goal": rprefs.bottom_bar.goal_bar,
    })
}

/// The phone has LAN and Dropbox sync on, and this computer too. Needs the
/// scratch app on a phone on USB (`HANSTAT_TEST_ADB`).
#[test]
#[ignore = "Needs a phone on USB"]
fn lan_and_dropbox_with_phone() {
    let scratch = tempfile::tempdir().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "sync_backend::dropbox_tests::lan_and_dropbox_peer",
            "--nocapture",
        ])
        .env("HANSTAT_NO_SYNC", "1")
        .env("HANSTAT_DATA_DIR", scratch.path())
        .env("LOCALAPPDATA", scratch.path())
        .env("APPDATA", scratch.path())
        .env("HANSTAT_PAIR_TEST", scratch.path())
        .status()
        .unwrap();
    assert!(status.success() && scratch.path().join("passed").exists());
}

/// Does what the phone's test (`BothSyncTest`) asks for, one line of JSON at a
/// time, while the server runs.
#[test]
#[ignore = "Child process of lan_and_dropbox_with_phone only"]
fn lan_and_dropbox_peer() {
    use super::progress_sync_tests::{forward, phone_server, run_on_phone};
    use std::io::{BufRead, BufReader};
    let root = PathBuf::from(std::env::var_os("HANSTAT_PAIR_TEST").unwrap());
    assert_eq!(hanstat::models::app_dir(), root);
    let run = format!("both{}", now_unix_ms());
    let book = {
        let (root, run) = (root.clone(), run.clone());
        move |name: &str| {
            let txt = root.join(format!("{run} {name}.txt"));
            let text: String = (1..=8)
                .map(|n| {
                    format!("第{n}章 {name}\n") + &format!("灯塔旧事，{run}{name}。\n").repeat(60)
                })
                .collect();
            std::fs::write(&txt, text).unwrap();
            add_to_library(&txt, &format!("{run} {name}"));
        }
    };
    book("one");
    add_dictionary(&root, "d1", &format!("{run} big"), 9_000_000);

    let fake = Arc::new(FakeDropbox::default());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let dropbox = listener.local_addr().unwrap().port();
    fake.serve(listener);
    let control = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let control_port = control.local_addr().unwrap().port();
    let (tell, asked) = mpsc::channel::<(Value, std::net::TcpStream)>();
    std::thread::spawn(move || {
        for socket in control.incoming().flatten() {
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            tell.send((serde_json::from_str(&line).unwrap(), socket))
                .unwrap();
        }
    });
    let answer = |mut socket: std::net::TcpStream, v: Value| {
        socket.write_all(format!("{v}\n").as_bytes()).unwrap();
        let _ = socket.shutdown(std::net::Shutdown::Write);
        let _ = socket.read(&mut [0]);
    };

    let (mut srv, _forwards, code) = phone_server();
    let _more = [forward(dropbox), forward(control_port)];
    let mut args = code.to_vec();
    args.extend([
        ("run", run.clone()),
        ("dropbox", dropbox.to_string()),
        ("control", control_port.to_string()),
    ]);
    let instrument = std::thread::spawn(move || run_on_phone("BothSyncTest", &args));
    let started = Instant::now();
    let mut store = YeduStore::load();
    let mut said = String::new();
    let prefs = PeerSyncPrefs {
        dict_bundles: true,
        ..PeerSyncPrefs::default()
    };
    while !instrument.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(280), "{said}");
        let out = srv.poll(&mut store, reader);
        apply_test_reader_settings(out.applied_reader_settings.as_ref());
        for path in &out.import_paths {
            let title = path.file_stem().unwrap().to_string_lossy().into_owned();
            add_to_library(path, &title);
        }
        if out.changed {
            store = YeduStore::load();
        }
        let text = srv.status_text();
        if text != said {
            eprintln!("{:>6} ms  {text}", started.elapsed().as_millis());
            said = text;
        }
        for (ask, socket) in asked.try_iter() {
            eprintln!("{:>6} ms  {ask}", started.elapsed().as_millis());
            let arg = |n: usize| ask[n].as_str().unwrap();
            match arg(0) {
                "book" => book(arg(1)),
                "dictionary" => {
                    add_dictionary(&root, arg(1), &format!("{run} {}", arg(1)), 400_000);
                }
                "delete dictionary" => {
                    delete_dictionary(&root, &format!("{run} {}", arg(1)), true);
                }
                "place" => {
                    reading_stats::set_left_at(
                        arg(1),
                        ask[2].as_u64().unwrap() as usize,
                        0,
                        Some(0),
                    );
                    reading_stats::save().unwrap();
                }
                "note" => {
                    let note = hanstat_sync::lan::SavedItem {
                        id: format!("pc-note-{}", now_unix_ms()),
                        spine: ask[2].as_u64().unwrap() as u32,
                        start: 100,
                        end: 100,
                        passage: None,
                        note: arg(3).into(),
                        updated_at: hanstat::android_lan_core::transport::now_ms(),
                    };
                    hanstat::android_lan_core::saved::merge_book(arg(1), &[note]).unwrap();
                }
                "tts_speed" => {
                    let mut cfg = crate::tts_engine::TtsConfig::load();
                    cfg.playback_speed = (ask[1].as_f64().unwrap() / 100.0) as f32;
                    cfg.save();
                }
                "vn_style" => {
                    let mut p = crate::reader_state::ReaderPrefs::load();
                    p.vn.style = match arg(1) {
                        "Afterglow" => crate::vn::VnStyle::Afterglow,
                        "MoonGate" => crate::vn::VnStyle::MoonGate,
                        _ => crate::vn::VnStyle::Wisteria,
                    };
                    p.save();
                    touch_sync_settings(&["reader_prefs"]);
                }
                "bottom_bar" => {
                    let mut p = crate::reader_state::ReaderPrefs::load();
                    p.bottom_bar.goal_bar = ask[1].as_bool().unwrap();
                    p.save();
                    touch_sync_settings(&["reader_prefs"]);
                }
                "dropbox" => {
                    let (root, fake) = (root.clone(), Arc::clone(&fake));
                    std::thread::spawn(move || {
                        let turn = crate::dropbox_link::wait_dropbox_turn().unwrap();
                        let r = match dropbox_sync(dropbox, prefs) {
                            Ok(o) => json!({"said": o.summary, "warnings": o.warnings,
                                "conflicts": o.conflicts.len()}),
                            Err(e) => json!({"error": e}),
                        };
                        let v = profile(&root, &fake, r);
                        eprintln!("          {v}");
                        drop(turn);
                        answer(socket, v);
                    });
                    continue;
                }
                "comic" => read_comic(arg(1), ask[2].as_u64().unwrap() as u32),
                "look" => {}
                other => panic!("{other}"),
            }
            store = YeduStore::load();
            answer(socket, profile(&root, &fake, Value::Null));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let output = instrument.join().unwrap();
    assert!(output.contains("OK (1 test)"), "{output}");
    std::fs::write(root.join("passed"), []).unwrap();
}

#[test]
fn the_list_of_books_needs_no_account_name() {
    let fake = Arc::new(FakeDropbox::default());
    fake.set(|f| f.no_account_info = true);
    let client = Client::new(fake.clone(), "refresh");
    let here = HashMap::from([("a".repeat(64), "雾渡".to_owned())]);
    assert_eq!(client.account(), None);
    assert!(cloud_books(&client, &here).unwrap().is_empty());
    for id in ["a", "b"] {
        let path = format!("/books/{}.epub", id.repeat(64));
        client.put(&path, b"book").unwrap();
    }
    let books = cloud_books(&client, &here).unwrap();
    let rows: Vec<_> = books
        .iter()
        .map(|b| (b.title.as_str(), b.local_present))
        .collect();
    assert_eq!(rows, [("bbbbbbbbbbbb.epub", false), ("雾渡", true)]);

    fake.set(|f| (f.token, f.signed_out) = (1, true));
    let error = cloud_books(&client, &here).unwrap_err();
    assert_eq!(error, hanstat::dict::dropbox_client::End::SignIn.text());
}

#[test]
fn what_the_user_changes_during_a_sync_stays() {
    let mut out = super::DropboxSyncOutcome {
        applied_skip_hapax: Some(true),
        applied_studied_languages: Some(Vec::new()),
        ..Default::default()
    };
    out.settings_at.touch_at("skip_hapax", 50);
    out.settings_at.touch_at("studied_languages", 60);
    let mut now = out.settings_at.clone();
    now.touch_at("skip_hapax", 70);
    out.keep_newer_settings(&now);
    assert_eq!(out.applied_skip_hapax, None);
    assert!(out.applied_studied_languages.is_some());
}

/// `HANSTAT_TEST_OLD`: the desktop tests of a version without comics in the
/// sync, for the computer between the other two.
#[test]
fn comics_between_computers() {
    let root = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDropbox::default());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    fake.serve(listener);
    let at = |name: &str| root.path().join(name);
    let old = std::env::var_os("HANSTAT_TEST_OLD").map(PathBuf::from);
    let between = || {
        let Some(exe) = &old else { return };
        let r = step_of(exe, &at("old"), port, json!([["sync"]]));
        assert_eq!(r["warnings"], json!([]), "{r}");
        assert_eq!(r["books"], json!(["山"]));
    };
    let (x, y) = ("a".repeat(64), "b".repeat(64));
    let url = "https://a.example/1";

    let todo = json!([
        ["book", "山"],
        ["comic", x, 4],
        ["bookmark", url, "One"],
        ["sync"]
    ]);
    let r = step(&at("a"), port, todo);
    assert_eq!(r["warnings"], json!([]), "{r}");
    between();
    let r = step(&at("b"), port, json!([["comic", y, 2], ["sync"]]));
    assert_eq!(r["comics"]["elsewhere"], json!({ x.as_str(): 4 }), "{r}");
    assert_eq!(r["comics"]["bookmarks"], json!([url]));
    // Its file is added, read on, and the bookmark goes.
    let todo = json!([["comic", x, 7], ["bookmark", url, null], ["sync"]]);
    step(&at("b"), port, todo);
    between();
    let r = step(&at("a"), port, json!([["sync"]]));
    assert_eq!(r["comics"]["here"], json!({ x.as_str(): 7 }), "{r}");
    assert_eq!(r["comics"]["elsewhere"], json!({ y.as_str(): 2 }));
    assert_eq!(r["comics"]["bookmarks"], json!([]));
    between();
    for name in ["b", "a"] {
        let r = step(&at(name), port, json!([["sync"]]));
        assert_eq!(r["comics"]["bookmarks"], json!([]), "{r}");
        assert_eq!(r["said"], "Everything is up to date.");
    }
}

#[test]
fn the_end_of_a_book_reaches_the_other_computer() {
    let root = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDropbox::default());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    fake.serve(listener);
    let (a, b) = (root.path().join("a"), root.path().join("b"));

    let todo = json!([["book", "山"], ["place", "山", 3, 0.5], ["sync"]]);
    let r = step(&a, port, todo);
    assert_eq!(r["warnings"], json!([]), "{r}");
    let r = step(&b, port, json!([["book", "山"], ["sync"]]));
    assert_eq!(r["finished"], json!([]), "{r}");
    // The last page begins at the place both know already.
    step(&a, port, json!([["place", "山", 3, 1.0], ["sync"]]));
    let r = step(&b, port, json!([["sync"]]));
    assert_eq!(r["warnings"], json!([]), "{r}");
    assert_eq!(r["finished"], json!(["山"]), "{r}");
    for home in [&a, &b] {
        let r = step(home, port, json!([["sync"]]));
        assert_eq!(r["finished"], json!(["山"]), "{r}");
        assert_eq!(r["said"], "Everything is up to date.");
    }
}

#[test]
fn a_replaced_file_reaches_the_other_computer() {
    let root = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDropbox::default());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    fake.serve(listener);
    let (a, b) = (root.path().join("a"), root.path().join("b"));
    let only = |r: &Value| {
        let kept = r["kept"].as_object().unwrap();
        assert_eq!(kept.len(), 1, "{r}");
        let (id, kept) = kept.iter().next().unwrap();
        (id.clone(), kept.clone())
    };

    let todo = json!([["novel", "旧", true], ["place", "旧", 8, 0.7], ["sync"]]);
    let (old, _) = only(&step(&a, port, todo));
    let (id, kept) = only(&step(&b, port, json!([["sync"]])));
    assert_eq!((id, &kept["place"]), (old.clone(), &json!(8)));

    // Replaced on one computer while the other has a note of its own.
    let todo = json!([["novel", "新", false], ["replace", "旧", "新"], ["sync"]]);
    let (new, kept) = only(&step(&a, port, todo));
    assert_ne!(new, old);
    assert_eq!(kept["place"], 9, "a chapter more at the front");
    let todo = json!([["note", "旧", 5, "乙"], ["sync"], ["follow"], ["sync"]]);
    let there = only(&step(&b, port, todo));
    let expected = json!({"place": 9, "notes": [[6, "乙"]]});
    assert_eq!(there, (new.clone(), expected.clone()));
    let r = step(&a, port, json!([["sync"], ["follow"], ["sync"]]));
    assert_eq!(only(&r), (new.clone(), expected.clone()));
    // The old file is not kept in Dropbox, and nothing brings it back.
    assert!(!fake.paths().iter().any(|p| p.contains(&old)));
    for home in [&b, &a] {
        let r = step(home, port, json!([["sync"], ["follow"]]));
        assert_eq!(only(&r), (new.clone(), expected.clone()));
    }

    // And back to the first file, on the other computer. A moment later:
    // of two marks the later one counts.
    std::thread::sleep(Duration::from_millis(20));
    let title = step(&b, port, json!([]))["books"][0].clone();
    let todo = json!([
        ["novel", "again", true],
        ["replace", title, "again"],
        ["sync"]
    ]);
    let expected = json!({"place": 8, "notes": [[5, "乙"]]});
    assert_eq!(only(&step(&b, port, todo)), (old.clone(), expected.clone()));
    for home in [&a, &b, &a] {
        let r = step(home, port, json!([["sync"], ["follow"], ["sync"]]));
        assert_eq!(only(&r), (old.clone(), expected.clone()), "{r}");
    }
}

#[test]
fn dropbox_between_two_computers() {
    let root = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeDropbox::default());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    fake.serve(listener);
    let (a, b) = (root.path().join("a"), root.path().join("b"));
    // Everything but the devices' own states.
    let moved = || {
        let mut all = fake.moved();
        all.retain(|m| !m.contains("/devices/") && !m.contains("/progress-v1/"));
        all
    };

    let r = step(
        &a,
        port,
        json!([
            ["book", "山"],
            ["book", "海"],
            ["dictionary", "d1", "Big", 20_000_000],
            ["sync"]
        ]),
    );
    assert_eq!(r["warnings"], json!([]), "{r}");
    assert_eq!(r["said"], "Synced: 2 books sent, 1 file");
    let sent = moved();
    let session = |m: &&String| m.contains("upload_session/append");
    assert_eq!(sent.iter().filter(session).count(), 2, "{sent:#?}");

    let r = step(&b, port, json!([["sync"]]));
    assert_eq!(r["books"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["dictionaries"], json!(["Big"]));
    assert!(moved().iter().all(|m| m.starts_with("files/download")));
    // Nothing goes a second time. One looks up what the dictionary is, once.
    for expected in [1, 0] {
        for home in [&b, &a] {
            let r = step(home, port, json!([["sync"]]));
            assert_eq!(r["said"], "Everything is up to date.", "{r}");
        }
        assert_eq!(moved().len(), expected);
    }

    // A folder that can't be listed is left alone, and so is what was in it.
    fake.set(|f| f.refuse = Some("/books".into()));
    let r = step(&a, port, json!([["book", "河"], ["sync"]]));
    assert!(
        r["warnings"][0]
            .as_str()
            .unwrap()
            .starts_with("Books were not synced"),
        "{r}"
    );
    fake.set(|f| f.refuse = None);
    let r = step(&a, port, json!([["sync"]]));
    assert_eq!(r["said"], "Synced: 1 book sent");
    assert_eq!(moved().len(), 1);

    // Deleted on all devices, and it stays away.
    step(
        &a,
        port,
        json!([["dictionary", "d3", "Small", 100_000], ["sync"]]),
    );
    let r = step(&b, port, json!([["sync"]]));
    assert_eq!(r["dictionaries"], json!(["Big", "Small"]));
    step(
        &a,
        port,
        json!([["delete dictionary", "Small", true], ["sync"]]),
    );
    for home in [&b, &a, &b] {
        let r = step(home, port, json!([["sync"]]));
        assert_eq!(r["dictionaries"], json!(["Big"]));
    }
    // Deleted on one device only: the other keeps it, and it isn't sent back.
    step(
        &b,
        port,
        json!([["delete dictionary", "Big", false], ["sync"]]),
    );
    for (home, there) in [(&a, json!(["Big"])), (&b, json!([]))] {
        let r = step(home, port, json!([["sync"]]));
        assert_eq!(r["dictionaries"], there);
    }
    // Off: neither deleted nor sent.
    step(
        &b,
        port,
        json!([["dictionary", "d4", "Mine", 100_000], ["sync", false]]),
    );
    step(
        &a,
        port,
        json!([["delete dictionary", "Big", true], ["sync"]]),
    );
    let r = step(&b, port, json!([["sync", false]]));
    assert_eq!(r["dictionaries"], json!(["Mine"]));
    assert!(!fake.paths().iter().any(|p| p.contains("/dicts/")));

    // More than half of what is free: ask.
    fake.set(|f| f.free = Some(3_000_000));
    let r = step(
        &a,
        port,
        json!([["dictionary", "d2", "New", 2_000_000], ["sync"]]),
    );
    assert_eq!(r["ask"], true);
    fake.set(|f| f.offline = true);
    let r = step(&a, port, json!([["sync"]]));
    assert!(r["error"].as_str().unwrap().contains("reached"), "{r}");
}
