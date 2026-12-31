//! One call per refresh, no callback across the bridge for each day.
use crate::ReaderError;
use hanstat_progress::{ProgressScope, Snapshot};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};

fn error(e: impl ToString) -> ReaderError {
    ReaderError::Open {
        detail: e.to_string(),
    }
}

type StoreTask =
    Box<dyn FnOnce(&mut hanstat_progress::history::Store) -> Result<(), ReaderError> + Send>;

/// One reusable Progress worker thread (4 MB stack) holding a persistent
/// SQLite `Store` connection so requests never spawn 16 MB stacks or reopen
/// `progress.sqlite` and rebuild its page cache on every call.
enum WorkerMsg {
    Run(PathBuf, StoreTask),
    Trim(mpsc::Sender<()>),
}

fn worker() -> &'static mpsc::Sender<WorkerMsg> {
    static WORKER: OnceLock<mpsc::Sender<WorkerMsg>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        std::thread::Builder::new()
            .name("progress-worker".into())
            .stack_size(4 << 20)
            .spawn(move || {
                let mut open: Option<(PathBuf, hanstat_progress::history::Store)> = None;
                for msg in rx {
                    match msg {
                        WorkerMsg::Trim(done) => {
                            if let Some((_, store)) = open.take() {
                                store.shrink_memory();
                                drop(store);
                            }
                            hanstat_progress::history::trim_memory();
                            let _ = done.send(());
                        }
                        WorkerMsg::Run(path, job) => {
                            let need_open = open.as_ref().is_none_or(|(p, _)| *p != path);
                            if need_open {
                                open = None;
                                match hanstat_progress::history::Store::open(&path) {
                                    Ok(store) => open = Some((path.clone(), store)),
                                    Err(e) => {
                                        // Let the caller receive the open error cleanly by
                                        // running a dummy pathless handler? No — signal via panic-safe closure below.
                                        // Handled in `with_store` via Result channel.
                                        let _ = (e, job);
                                        continue;
                                    }
                                }
                            }
                            if let Some((_, store)) = open.as_mut()
                                && job(store).is_err()
                            {
                                // Drop cached handle on error so next call opens cleanly.
                                open = None;
                            }
                        }
                    }
                }
            })
            .expect("progress worker thread");
        tx
    })
}

/// Run `work` on the reusable Progress worker thread with a persistent `Store`.
fn with_store<T: Send + 'static>(
    directory: &str,
    work: impl FnOnce(&mut hanstat_progress::history::Store) -> Result<T, ReaderError> + Send + 'static,
) -> Result<T, ReaderError> {
    let path = Path::new(directory).join("progress.sqlite");
    let (res_tx, res_rx) = mpsc::channel::<Result<T, ReaderError>>();
    let path_for_err = path.clone();
    worker()
        .send(WorkerMsg::Run(
            path,
            Box::new(move |store| {
                let out = work(store);
                let ok = out.is_ok();
                let _ = res_tx.send(out);
                if ok { Ok(()) } else { Err(error("reset")) }
            }),
        ))
        .map_err(error)?;
    match res_rx.recv() {
        Ok(res) => res,
        Err(_) => {
            // Opening the store failed on the worker thread; open directly to surface the exact error.
            hanstat_progress::history::Store::open(&path_for_err).map_err(error)?;
            Err(error("This page could not be worked out"))
        }
    }
}

/// Dedicated 4 MB stack scope for non-SQLite heavy work (`ProgressShelf::new`)
/// so it does not block SQLite writes on `progress-worker` or reserve 16 MB.
fn roomy<T: Send>(work: impl FnOnce() -> Result<T, ReaderError> + Send) -> Result<T, ReaderError> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("progress-shelf".into())
            .stack_size(4 << 20)
            .spawn_scoped(s, work)
            .map_err(error)?
            .join()
            .unwrap_or_else(|_| Err(error("This page could not be worked out")))
    })
}

/// Release all in-memory Progress caches and drop the cached SQLite connection.
#[uniffi::export]
pub fn progress_trim_memory() {
    let (tx, rx) = mpsc::channel();
    if worker().send(WorkerMsg::Trim(tx)).is_ok() {
        let _ = rx.recv();
    } else {
        hanstat_progress::history::trim_memory();
    }
}
#[uniffi::export]
pub fn progress_overview(
    snapshot: String,
    book: Option<String>,
    start: i32,
    end: i32,
) -> Result<String, ReaderError> {
    let data: Snapshot = serde_json::from_str(&snapshot).map_err(error)?;
    let overview = data
        .overview(&ProgressScope {
            range: Some((start, end)),
            book,
        })
        .map_err(error)?;
    serde_json::to_string(&overview).map_err(error)
}
#[uniffi::export]
pub fn progress_range(
    today: i32,
    start: i32,
    end: i32,
    action: String,
) -> Result<Vec<i32>, ReaderError> {
    let (s, e) = ProgressScope {
        range: Some((start, end)),
        book: None,
    }
    .move_range(today, &action)
    .map_err(error)?;
    Ok(vec![s, e])
}
/// Only called on Android's IO worker. Keep the private DB out of native tracker storage.
#[uniffi::export]
pub fn progress_history(directory: String, request: String) -> Result<String, ReaderError> {
    with_store(&directory, move |store| {
        let input = serde_json::from_str(&request).map_err(error)?;
        Ok(store.apply(input).map_err(error)?.to_string())
    })
}

/// Shows how far the history of a sync is.
#[uniffi::export(with_foreign)]
pub trait HistoryProgress: Send + Sync {
    fn moved(&self, what: String, done: u64, total: u64);
}

/// The phone's side of the history with a computer. `held` is what the computer
/// says it has, empty for an older one. Returns what was left out. An error: the
/// connection is broken. The entries never pass through Kotlin, where the long
/// texts took most of the time.
#[uniffi::export]
pub fn progress_sync_lan(
    directory: String,
    mask: u8,
    held: String,
    send: bool,
    pipe: std::sync::Arc<dyn crate::review_sync::LanPipe>,
    progress: std::sync::Arc<dyn HistoryProgress>,
) -> Result<Vec<String>, ReaderError> {
    use hanstat_progress::exchange::{exchange, moving};
    let held = serde_json::from_str(&held).unwrap_or_default();
    let mut stream = crate::review_sync::Stream {
        pipe: &*pipe,
        out: Vec::new(),
    };
    exchange(
        &mut stream,
        false,
        mask,
        &held,
        send,
        |v| {
            with_store(&directory, move |store| store.apply(v).map_err(error))
                .map_err(|e| e.to_string())
        },
        |sends, done, total| progress.moved(moving(sends, done, total), done, total),
    )
    .map_err(error)
}

/// A pinned number of words leads the Overview, as on the desktop.
#[uniffi::export]
pub fn progress_lead(board: String, goals: String) -> Result<String, ReaderError> {
    let mut board = serde_json::from_str(&board).map_err(error)?;
    let goals = serde_json::from_str(&goals).map_err(error)?;
    hanstat_progress::history::lead(&mut board, &goals);
    Ok(board.to_string())
}
/// The sections of Progress and their pages, for the rail of a wide screen.
#[uniffi::export]
pub fn progress_directory(lang: String) -> Result<String, ReaderError> {
    let lang = hanstat_reading_core::lang::Lang::from_code(&lang)
        .ok_or_else(|| error("Unknown language"))?;
    Ok(hanstat_progress::directory::describe_all(lang).to_string())
}

#[uniffi::export]
pub fn progress_vocabulary(
    directory: String,
    input: crate::vocab::VocabSnapshotInput,
    clock: String,
    anki: String,
    books: String,
) -> Result<(), ReaderError> {
    use hanstat_progress::history::{anki_groups, vocabulary};
    use hanstat_reading_core::lang::{Lang, PerLang};
    use serde_json::{Value, json};
    with_store(&directory, move |store| {
        let clock: Value = serde_json::from_str(&clock).map_err(error)?;
        let books: Value = serde_json::from_str(&books).map_err(error)?;
        let mut per = PerLang::default();
        let mut active_langs = Vec::new();
        for bucket in &input.per_lang {
            if let Some(l) = Lang::from_code(&bucket.lang) {
                per[l] = bucket.clone();
                if !active_langs.contains(&l) {
                    active_langs.push(l);
                }
            }
        }
        let anki_words = (anki == "ready").then(|| crate::vocab::anki_words(&per));
        for l in active_langs {
            let b = &per[l];
            let levels = if l.is_zh() {
                vec![
                    ("hsk", &input.hsk2025_levels),
                    ("2021", &input.hsk2021_levels),
                    ("hsk2", &input.hsk2_levels),
                    ("tocfl", &input.tocfl_levels),
                ]
            } else {
                vec![(l.tag(), &b.curriculum_levels)]
            };
            let mut sources = vec![
                ("manual", json!([{"status":"Listed","words":b.marked_known},{"status":"Unknown","words":b.marked_unknown}])),
                ("levels", Value::Array(levels.into_iter().map(|(code, levels)| json!({"status":"Listed","curriculum":code,"levels":levels})).collect())),
                ("lists", books[l.tag()]["lists"].clone()),
                ("books", books[l.tag()]["books"].clone()),
                ("across", json!([{"status":"Listed","words":books[l.tag()]["across"]}])),
                ("taken_back", json!([{"status":"Excluded","words":b.taken_back}])),
            ];
            if anki == "clear" {
                sources.push(("anki", json!([])));
            } else if anki != "off" {
                sources.push((
                    "anki:ankidroid",
                    anki_words
                        .as_ref()
                        .map(|w| anki_groups(w[l].iter().map(|(k, s)| (k, s))))
                        .unwrap_or_default(),
                ));
            }
            for mut v in vocabulary(l.tag(), input.match_script_variants, clock.clone(), sources) {
                if v["source"] == "anki:ankidroid" {
                    v["threshold"] = clock["threshold"].clone();
                    v["selection"] = clock["selections"][l.tag()].clone();
                }
                store.apply(v).map_err(error)?;
            }
        }
        Ok(())
    })
}

#[uniffi::export]
pub fn progress_span(
    directory: String,
    request: String,
    text: String,
    cutter: Option<std::sync::Arc<crate::cut::ChineseCutter>>,
) -> Result<(), ReaderError> {
    progress_spans(directory, vec![request], vec![text], cutter)
}

/// Batch all paragraphs of a page turn into one FFI call and one SQLite transaction.
#[uniffi::export]
pub fn progress_spans(
    directory: String,
    requests: Vec<String>,
    texts: Vec<String>,
    cutter: Option<std::sync::Arc<crate::cut::ChineseCutter>>,
) -> Result<(), ReaderError> {
    if requests.is_empty() || requests.len() != texts.len() {
        return Ok(());
    }
    let items: Vec<(serde_json::Value, String)> = requests
        .into_iter()
        .zip(texts)
        .map(|(req, text)| Ok((serde_json::from_str(&req).map_err(error)?, text)))
        .collect::<Result<_, ReaderError>>()?;
    let lang = hanstat_reading_core::lang::Lang::from_code(
        items[0].0["lang"].as_str().unwrap_or_default(),
    )
    .ok_or_else(|| error("Unknown language"))?;
    with_store(&directory, move |store| {
        let ja = lang.is_ja().then(crate::japanese::analyzer).flatten();
        store
            .spans(items, |t| {
                hanstat_analysis::encounters::words(
                    t,
                    lang,
                    cutter.as_ref().map(|z| &z.0),
                    ja.as_deref(),
                    |t| {
                        let mut items =
                            crate::korean::analyzer(crate::korean::morphology()?, &[])(&[
                                t.to_owned()
                            ])
                            .ok()?;
                        items.pop()
                    },
                )
            })
            .map_err(error)
    })
}

/// One Library book, for the sections that need its analysis.
#[derive(Clone, uniffi::Record)]
pub struct ShelfBook {
    pub id: String,
    pub title: String,
    pub author: String,
    pub series: String,
    pub volume: Option<i32>,
    /// The series was never set by hand, so the file may name it.
    pub guess: bool,
    /// The user set the author, who may be nobody.
    pub author_set: bool,
    pub collections: Vec<String>,
    pub finished: Option<i32>,
    pub added: Option<i32>,
    pub settings: String,
    pub style: Option<f32>,
    pub document: String,
    pub profile: String,
}
/// The Library's saved analysis, read once and kept until it changes.
#[derive(uniffi::Object)]
pub struct ProgressShelf(std::sync::Arc<hanstat_progress::history::shelf::Shelf>);
#[uniffi::export]
impl ProgressShelf {
    #[uniffi::constructor]
    pub fn new(
        directory: String,
        books: Vec<ShelfBook>,
        lang: String,
        matcher: std::sync::Arc<crate::vocab::VocabMatcher>,
    ) -> Result<std::sync::Arc<Self>, ReaderError> {
        roomy(|| Self::read(directory, books, lang, matcher)).map(std::sync::Arc::new)
    }
    pub fn request(&self, directory: String, request: String) -> Result<String, ReaderError> {
        let shelf = self.0.clone();
        with_store(&directory, move |store| {
            let input = serde_json::from_str(&request).map_err(error)?;
            Ok(store.view(input, Some(&shelf)).map_err(error)?.to_string())
        })
    }
}
impl ProgressShelf {
    fn read(
        directory: String,
        books: Vec<ShelfBook>,
        lang: String,
        matcher: std::sync::Arc<crate::vocab::VocabMatcher>,
    ) -> Result<Self, ReaderError> {
        use hanstat_progress::history::shelf::{Authors, Edition, Places, Shelf, Unsaid};
        use rayon::prelude::*;
        let lang = hanstat_reading_core::lang::Lang::from_code(&lang)
            .ok_or_else(|| error("Unknown language"))?;
        let fold = lang.is_zh() && matcher.matches_script_variants();
        let mut authors =
            Authors::open(&std::path::Path::new(&directory).join("progress-books.json"));
        // A few books at once: a phone cannot hold a large Library as a whole.
        #[cfg(target_pointer_width = "32")]
        const CHUNK: usize = 1;
        #[cfg(not(target_pointer_width = "32"))]
        const CHUNK: usize = 2;
        let mut loaded = std::collections::VecDeque::new();
        let mut shelf = Shelf::in_folder(std::path::Path::new(&directory));
        for (i, b) in books.iter().enumerate() {
            if i % CHUNK == 0 {
                loaded = books[i..books.len().min(i + CHUNK)]
                    .par_iter()
                    .map(|b| {
                        let path = std::path::PathBuf::from(&b.profile);
                        let profile = crate::library::load_profile(&path)?;
                        Some((profile, crate::library::load_positions(&path)))
                    })
                    .collect::<Vec<_>>()
                    .into();
                // What was read from the files so far outlives a closed app.
                if i % (CHUNK * 8) == 0 {
                    authors.save()
                }
            }
            let book = loaded.pop_front().flatten();
            let b = b.clone();
            let mut info = Edition {
                id: b.id,
                title: b.title,
                author: b.author,
                series: b.series,
                volume: b.volume,
                collections: b.collections,
                finished: b.finished,
                added: b.added,
                settings: b.settings,
                style: b.style,
                ..Default::default()
            };
            let unsaid = Unsaid {
                author: !b.author_set,
                series: b.guess,
            };
            authors.fill(&mut info, std::path::Path::new(&b.document), unsaid);
            let Some((profile, places)) = book else {
                shelf.missing(info);
                continue;
            };
            let names = matcher.book_names(profile.names.iter().map(String::as_str), lang);
            let sections = places
                .iter()
                .flat_map(|p| p.sections.iter().map(|s| (s.start, s.words)))
                .collect::<Vec<_>>();
            let ko_fallback = profile.analyzer
                == hanstat_reading_core::analysis_quality::AnalyzerKind::KoreanFallback;
            shelf.add(
                info,
                lang,
                fold,
                matcher.skip_hapax,
                &profile.words,
                places.as_ref().map(|p| Places {
                    sections: &sections,
                    hits: &p.words,
                }),
                |w| {
                    (
                        matcher
                            .status_for_analysis(w, lang, ko_fallback)
                            .is_known(),
                        names.marks(w),
                    )
                },
            );
        }
        authors.save();
        Ok(Self(std::sync::Arc::new(shelf)))
    }
}

#[cfg(test)]
impl ProgressShelf {
    pub(crate) fn coverage(&self, id: &str) -> Option<(u64, u64)> {
        self.0.coverage(id)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_fixture_roundtrip() {
        let input = include_str!("../../progress/src/fixture.json");
        let value: serde_json::Value =
            serde_json::from_str(&progress_overview(input.into(), None, 19994, 20000).unwrap())
                .unwrap();
        let f: serde_json::Value = serde_json::from_str(input).unwrap();
        assert_eq!(value["week"]["ms"], f["expected_week_ms"]);
        assert_eq!(value["today"]["ms"], f["expected_today_ms"]);
        assert_eq!(value["lifetime"]["ms"], f["expected_lifetime_ms"]);
        assert_eq!(value["as_of_ms"], f["as_of_ms"]);
        assert_eq!(
            progress_range(20000, 19994, 20000, "previous".into()).unwrap(),
            [19987, 19993]
        );
    }
}
