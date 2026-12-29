//! Background adapter. The tracker is never written through this module.
use crate::reading_stats as rs;
use hanstat_progress::history::{Result, Store};
use serde_json::{Value, json};
use std::sync::{Mutex, OnceLock, mpsc};

pub static DETAIL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static GOAL_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
#[test]
#[ignore = "explicit synthetic long-book measurement with external watchdog"]
fn progress_long_book() {
    use hanstat_analysis::{reader_words::ChineseCutter, script::Variant, segment::SegmenterKind};
    let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
    store.apply(json!({"op":"settings","detail":true})).unwrap();
    let start = std::time::Instant::now();
    let cutter = ChineseCutter::new(
        SegmenterKind::Jieba,
        &[],
        &[],
        None,
        &[],
        Variant::Simplified,
    )
    .unwrap();
    let para = "天色渐渐暗了下来，街上亮起了灯。他打开书，翻到昨天读完的地方。".repeat(12);
    let n = para.chars().count();
    println!("Processing 1000 paragraphs, {} characters", 1000 * n);
    for i in 0..1000 {
        let v = json!({"op":"event","kind":"span","lang":"zh","book":"b","session":"s","clock":{"at":10000+i},"extra":{"units":n,"paragraph":i}});
        store
            .span(v, &para, |s| {
                hanstat_analysis::encounters::words(
                    s,
                    hanstat_reading_core::lang::Lang::Zh,
                    Some(&cutter),
                    None,
                    |_| None,
                )
            })
            .unwrap();
        if i % 100 == 99 {
            println!(
                "{}/1000, {}%, elapsed {:?}, ETA {:?}",
                i + 1,
                (i + 1) / 10,
                start.elapsed(),
                start.elapsed().mul_f64((999 - i) as f64 / (i + 1) as f64)
            );
        }
    }
    let status = store.apply(json!({"op":"status","lang":"zh"})).unwrap();
    assert_eq!(status["events"], 2000);
    println!(
        "{} characters in {:?}, {} bytes",
        1000 * n,
        start.elapsed(),
        status["bytes"]
    );
}
pub fn path() -> std::path::PathBuf {
    // `cfg!(test)` is off here while the desktop binary's own tests run, and
    // those must never open the user's history. Cargo names such a program
    // `hanstat-<16 hex digits>`.
    static TEST: OnceLock<bool> = OnceLock::new();
    let test = *TEST.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| Some(p.file_stem()?.to_str()?.rsplit_once('-')?.1.to_owned()))
            .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    let own = ["HANSTAT_PAIR_TEST", "HANSTAT_CHART_FIXTURE"];
    if test && own.iter().all(|k| std::env::var_os(k).is_none()) {
        return std::env::temp_dir()
            .join(format!("hanstat-tests-{}", std::process::id()))
            .join("progress.sqlite");
    }
    crate::models::app_dir().join("progress.sqlite")
}
pub fn request(v: Value) -> Result<Value> {
    view(v, None)
}
/// Reusable SQLite handle for multi-page Progress sync exchanges so we don't
/// reopen `progress.sqlite`, re-run PRAGMAs, and force a WAL checkpoint on
/// every 256-row chunk.
pub struct Session {
    store: Store,
    incoming: bool,
}
impl Session {
    pub fn open() -> Result<Self> {
        let p = path();
        std::fs::create_dir_all(p.parent().unwrap())?;
        Ok(Self {
            store: Store::open(&p)?,
            incoming: false,
        })
    }
    pub fn request(&mut self, v: Value) -> Result<Value> {
        let incoming = v["op"] == "receive" && matches!(v["category"].as_u64(), Some(1 | 4 | 8));
        let result = self.store.view(v, None)?;
        if incoming {
            self.incoming = true;
        }
        Ok(result)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.incoming {
            GOAL_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if let Ok(detail) = self.store.detail() {
            DETAIL.store(detail, std::sync::atomic::Ordering::Relaxed);
        }
    }
}
/// A request that can use the Library's saved analysis.
pub fn view(v: Value, shelf: Option<&hanstat_progress::history::shelf::Shelf>) -> Result<Value> {
    let p = path();
    std::fs::create_dir_all(p.parent().unwrap())?;
    let mut store = Store::open(&p)?;
    let incoming = v["op"] == "receive" && matches!(v["category"].as_u64(), Some(1 | 4 | 8));
    let result = store.view(v, shelf)?;
    if incoming {
        GOAL_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    DETAIL.store(store.detail()?, std::sync::atomic::Ordering::Relaxed);
    Ok(result)
}
type Job = Box<dyn FnOnce() -> Result<()> + Send>;
static QUEUE: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
static ERROR: Mutex<Option<String>> = Mutex::new(None);
pub fn error() -> Option<String> {
    ERROR.lock().ok()?.clone()
}
pub fn enqueue(f: impl FnOnce() -> Result<()> + Send + 'static) {
    if cfg!(test) {
        return;
    }
    let q = QUEUE.get_or_init(|| {
        let (send, recv) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("progress-history".into())
            .spawn(move || {
                for job in recv {
                    if let Err(e) = job() {
                        eprintln!("Progress: {e}");
                        *ERROR.lock().unwrap() = Some(e.to_string());
                    }
                }
            })
            .expect("progress worker");
        send
    });
    let _ = q.send(Box::new(f));
}
pub fn retry() {
    *ERROR.lock().unwrap() = None;
    reconcile(None);
}
pub fn flush() {
    if QUEUE.get().is_none() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    enqueue(move || {
        let _ = tx.send(());
        Ok(())
    });
    // A data-directory move must not strand the tail of a long scan in the old path.
    let _ = rx.recv();
}
/// Outcome of one [`tidy_step`] pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tidy {
    /// Still cleaning; value is percent done (0..=100).
    More(u64),
    /// Nothing left to clean.
    Done,
    /// Could not run a step (e.g., DB busy); retry on the next sync rather than
    /// sending untidied entries.
    Retry,
}

/// Remove what older versions of the phone app recorded by mistake
/// (`history::sync::tidy`). A small step, so that others can write between
/// them.
pub fn tidy_step() -> Tidy {
    let run = || -> Result<Value> { Store::open(&path())?.apply(json!({"op":"tidy"})) };
    match run() {
        Ok(v) if v["more"] == true => Tidy::More(v["percent"].as_u64().unwrap_or(0)),
        Ok(_) => Tidy::Done,
        Err(e) => {
            eprintln!("Progress: {e}");
            Tidy::Retry
        }
    }
}
/// The same before a sync, for as long as it can wait. `step` runs one, and
/// `say` shows how far it is. True only if all of it is done.
pub fn tidy_first<E>(
    mut step: impl FnMut() -> std::result::Result<Tidy, E>,
    mut say: impl FnMut(&str, u64, u64),
) -> std::result::Result<bool, E> {
    let start = std::time::Instant::now();
    loop {
        match step()? {
            Tidy::Done => return Ok(true),
            Tidy::Retry => return Ok(false),
            Tidy::More(percent) => {
                say(
                    &format!("Cleaning up progress history, only this once: {percent}%"),
                    percent,
                    100,
                );
                if start.elapsed() > TIDY_WAIT {
                    return Ok(false);
                }
            }
        }
    }
}
/// The same in the background, once at the start of the app.
pub fn tidy_later() {
    enqueue(|| {
        if matches!(tidy_step(), Tidy::More(_)) {
            tidy_later()
        }
        Ok(())
    })
}
/// Said instead of sending what is about to be removed.
pub const NOT_TIDY: &str = "The progress history of this computer is being cleaned up. That happens only once and can take a few minutes. It is sent with the next sync.";
/// How long a sync waits for the rest of it.
const TIDY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(test)]
#[test]
fn tidy_first_stops_sending_on_retry() {
    let mut seen = Vec::new();
    let ok = tidy_first::<()>(
        || Ok(Tidy::Retry),
        |msg, done, total| seen.push((msg.to_owned(), done, total)),
    )
    .unwrap();
    assert!(!ok);
    assert!(seen.is_empty());

    let mut steps = [Tidy::More(40), Tidy::Done].into_iter();
    let ok = tidy_first::<()>(
        || Ok(steps.next().unwrap()),
        |msg, done, total| seen.push((msg.to_owned(), done, total)),
    )
    .unwrap();
    assert!(ok);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1, 40);
}
pub fn send(v: Value) {
    enqueue(move || {
        request(v)?;
        Ok(())
    })
}
pub fn stamp() -> Value {
    let ms = (rs::now() * 1000.) as i64;
    let hour = rs::with(|s| s.settings.day_start_hour);
    json!({"at":ms,"offset":rs::utc_offset(ms/1000),"hour":hour})
}
pub fn event(kind: &str, lang: &str, word: &str, book: &str, session: &str, extra: Value) {
    if cfg!(test) {
        return;
    }
    send(
        json!({"op":"event","kind":kind,"lang":lang,"word":word,"book":book,"session":session,"clock":stamp(),"extra":extra}),
    )
}

/// Capture each successful manual edit, even if a subsequent edit supersedes
/// a background library calculation before it publishes.
pub fn edited(k: &crate::known::Settings) {
    if cfg!(test) {
        return;
    }
    let k = k.clone();
    let clock = stamp();
    enqueue(move || {
        let mut store = Store::open(&path())?;
        let fold = crate::anki::Settings::load().0.match_across_scripts;
        for lang in hanstat_reading_core::lang::Lang::ALL {
            for v in local_sources(&k, lang, fold, clock.clone()) {
                store.apply(v)?;
            }
        }
        Ok(())
    })
}

pub fn knowledge(
    k: &crate::known::Settings,
    l: hanstat_reading_core::lang::Lang,
    a: &crate::anki::Knowledge,
    settings: &crate::anki::Settings,
) {
    use hanstat_progress::history::{anki_groups, digest, vocabulary};
    let clock = stamp();
    let mut requests = local_sources(k, l, a.fold, clock.clone());
    if settings.enabled {
        let name = format!(
            "anki:{}",
            digest(
                settings
                    .collection
                    .as_deref()
                    .unwrap_or(std::path::Path::new(""))
                    .to_string_lossy()
                    .as_bytes()
            )
        );
        let groups = if a.from_anki {
            anki_groups(a.words.iter())
        } else {
            Value::Null
        };
        let mut scan = vocabulary(l.tag(), a.fold, clock, vec![(&name, groups)])
            .pop()
            .unwrap();
        scan["threshold"] = json!([settings.mature_by_stability, settings.mature_stability_days]);
        scan["selection"] = json!([json!(settings.source(l)), json!(settings.include_suspended)]);
        scan["segmentation"] = json!(format!("{:?}", a.summary.segmenter));
        scan["clear_other_anki"] = json!(true);
        requests.push(scan);
    } else {
        requests.push(
            vocabulary(l.tag(), a.fold, clock, vec![("anki", json!([]))])
                .pop()
                .unwrap(),
        );
    }
    let inputs = k.clone();
    enqueue(move || {
        let (current, error) = crate::known::Settings::load();
        if error.is_some() || current != inputs {
            return Ok(());
        }
        let mut store = Store::open(&path())?;
        for v in requests {
            store.apply(v)?;
        }
        Ok(())
    })
}

fn local_sources(
    k: &crate::known::Settings,
    l: hanstat_reading_core::lang::Lang,
    fold: bool,
    clock: Value,
) -> Vec<Value> {
    use hanstat_progress::history::vocabulary;
    let lw = k.lang_words_or_empty(l);
    let (marked, unknown, across, back, lists) = if l.is_zh() {
        (&k.marked, &k.unknown, &k.across, &k.taken_back, &k.lists)
    } else {
        (
            &lw.marked,
            &lw.unknown,
            &lw.across,
            &lw.taken_back,
            &lw.lists,
        )
    };
    let levels = if l.is_zh() {
        vec![
            ("hsk", &k.levels),
            ("2021", &k.hsk2021),
            ("hsk2", &k.hsk2),
            ("tocfl", &k.tocfl),
        ]
    } else {
        vec![(l.tag(), &lw.levels)]
    };
    let sources=vec![
 ("manual",json!([{"status":"Listed","words":marked},{"status":"Unknown","words":unknown}])),
 ("levels",Value::Array(levels.into_iter().map(|(code,levels)|json!({"status":"Listed","curriculum":code,"levels":levels})).collect())),
 ("lists",Value::Array(lists.iter().filter(|x|x.enabled).map(|x|json!({"id":if x.id.is_empty(){&x.name}else{&x.id},"status":"Listed","words":x.words})).collect())),
 ("books",Value::Array(k.read.iter().filter(|b|b.lang()==l && !b.no_words).map(|x|json!({"id":x.id,"status":"Listed","words":x.words})).collect())),
 ("across",json!([{"status":"Listed","words":across}])),("taken_back",json!([{"status":"Excluded","words":back}]))];
    vocabulary(l.tag(), fold, clock, sources)
}

pub(crate) fn snapshot(id: &str, b: &rs::BookStats, hour: u32) -> Value {
    let mut rows = Vec::new();
    for (day, d) in &b.days {
        rows.push(json!({"day":day,"ms":(d.read_secs*1000.).round() as u64,"listening":(d.listen_secs*1000.).round() as u64,"units":d.read_chars,"heard":d.listen_chars}));
    }
    for (i, s) in b.sessions.iter().enumerate() {
        let sid =
            s.id.clone()
                .unwrap_or_else(|| format!("legacy-{id}-{}-{i}", s.start));
        let mut day =
            s.id.as_deref()
                .and_then(|id| id.rsplit_once("-d"))
                .and_then(|(_, d)| d.parse::<i32>().ok())
                .unwrap_or_else(|| rs::local_day(s.start as f64, hour));
        if !b.days.contains_key(&day) {
            let end_day = rs::local_day(s.end.max(s.start) as f64, hour);
            if b.days.contains_key(&end_day) {
                day = end_day;
            } else if b.days.contains_key(&(day + 1)) {
                day += 1;
            }
        }
        rows.push(json!({"day":day,"session":sid,"started":s.start.saturating_mul(1000),"ended":s.end.max(s.start).saturating_mul(1000),"ms":(s.totals.read_secs*1000.).round() as u64,"listening":(s.totals.listen_secs*1000.).round() as u64,"units":s.totals.read_chars,"heard":s.totals.listen_chars}));
    }
    let mut out = json!({"op":"native","book":id,"lang":b.lang.tag(),"rows":rows});
    if hanstat_stats::stats::is_comic(id) {
        out["title"] = json!(b.title)
    }
    out
}
pub fn reconcile(ids: Option<Vec<String>>) {
    enqueue(move || {
        let all = ids.is_none();
        let ids = ids.unwrap_or_else(|| rs::with(|s| s.books.keys().cloned().collect()));
        if rs::problem().is_some() {
            return Ok(());
        }
        std::fs::create_dir_all(crate::models::app_dir())?;
        let mut store = Store::open(&path())?;
        DETAIL.store(store.detail()?, std::sync::atomic::Ordering::Relaxed);
        for id in &ids {
            let (book, hour) = rs::with(|s| {
                (
                    s.books.get(id).cloned().unwrap_or_default(),
                    s.settings.day_start_hour,
                )
            });
            store.apply(snapshot(id, &book, hour))?;
        }
        if all {
            store.apply(json!({"op":"retain","books":ids}))?;
        }
        Ok(())
    })
}
