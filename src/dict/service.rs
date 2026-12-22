//! The lookup worker: one thread owns every opened dictionary, so lookups
//! never wait on the UI thread nor it on them, and a dictionary can be
//! dropped (its maps closed) before its folder is replaced or deleted.
//!
//! Requests are taken in order, except lookups: only the newest waiting one
//! is done (the pointer has moved on from the others).

use super::lookup::{DictInfo, Engine, Lookup};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The word of the book around the pointer, as its segmenter cut it.
pub struct BookWord {
    /// The text from the word's first character (as [`Service::lookup`]
    /// takes it).
    pub text: String,
    /// Its characters.
    pub len: usize,
    /// Characters from its start to the one looked up (the pointer's).
    pub back: usize,
    /// Contextual Korean dictionary form, when morphology has run.
    pub lemma: Option<String>,
}

/// Where the book's words end in the text looked up (in characters from
/// its start): words written apart are looked for with them
/// ([`super::split`]).
pub type WordEnds = Vec<usize>;

enum Request {
    Lookup {
        id: u64,
        text: String,
        word: Option<BookWord>,
        ends: Option<WordEnds>,
    },
    Reload {
        freq_sort: Option<String>,
    },
    Refresh,
    Unload {
        ids: Vec<String>,
        done: Sender<()>,
    },
}

#[derive(Clone)]
pub enum Reply {
    Lookup {
        id: u64,
        result: Arc<Lookup>,
        micros: u64,
        /// The lookup started at the analyzed word, which can precede the pointer.
        at_word_start: bool,
    },
    /// The dictionaries now loaded (after start, a reload or an unload).
    Loaded {
        dicts: Vec<DictInfo>,
        /// Characters a Chinese lookup reads.
        scan_len: usize,
        /// Characters a Korean lookup reads (0: no Korean dictionary).
        ko_scan_len: usize,
        errors: Vec<String>,
    },
}

pub struct Service {
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    ready: Arc<(Mutex<bool>, Condvar)>,
    next_id: u64,
}

impl Service {
    /// Start the worker on `root`; `wake` is called when a reply is ready
    /// (to repaint the window).
    pub fn start(
        root: PathBuf,
        freq_sort: Option<String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Service {
        let (tx, rx_req) = channel::<Request>();
        let (tx_rep, rx) = channel::<Reply>();
        let ready = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_ready = Arc::clone(&ready);
        std::thread::Builder::new()
            .name("dict-lookup".into())
            .spawn(move || worker(root, freq_sort, worker_ready, rx_req, tx_rep, wake))
            .expect("dictionary thread");
        Service {
            tx,
            rx,
            ready,
            next_id: 0,
        }
    }

    /// Ask for a lookup; its reply carries the returned id.
    pub fn lookup(&mut self, text: String) -> u64 {
        self.lookup_word(text, None, None)
    }

    /// Ask for a lookup of `text`, or of `word` if no dictionary has it and
    /// the pointer is at its first character (see [`Engine::lookup_unlisted`]),
    /// with the words written apart from its first character if `ends` are
    /// given (see [`Engine::with_split`]); its reply carries the returned id.
    pub fn lookup_word(
        &mut self,
        text: String,
        word: Option<BookWord>,
        ends: Option<WordEnds>,
    ) -> u64 {
        self.next_id += 1;
        let _ = self.tx.send(Request::Lookup {
            id: self.next_id,
            text,
            word,
            ends,
        });
        self.next_id
    }

    /// Open the dictionaries again from the list (after a change to it).
    pub fn reload(&self, freq_sort: Option<String>) {
        let _ = self.tx.send(Request::Reload { freq_sort });
    }

    /// A handle that can unload from another thread (an import or update
    /// putting its files in place).
    pub fn unloader(&self) -> Unloader {
        Unloader {
            tx: self.tx.clone(),
            ready: Arc::clone(&self.ready),
        }
    }

    pub fn try_recv(&self) -> Option<Reply> {
        self.rx.try_recv().ok()
    }
}

#[derive(Clone)]
pub struct Unloader {
    tx: Sender<Request>,
    ready: Arc<(Mutex<bool>, Condvar)>,
}

impl Unloader {
    /// Wait until startup crash recovery on the lookup worker has finished,
    /// so a new `.tmp-` or `.download-` is never removed by it.
    pub(crate) fn wait_ready(&self) {
        let (lock, cvar) = &*self.ready;
        let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !*done {
            done = cvar.wait(done).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Reopen the dictionaries after a job finishes putting files in place.
    pub fn refresh(&self) {
        let _ = self.tx.send(Request::Refresh);
    }

    pub fn unload(&self, ids: Vec<String>) -> Result<(), String> {
        let (done, wait) = channel();
        self.tx
            .send(Request::Unload { ids, done })
            .map_err(|_| "the dictionary thread stopped".to_string())?;
        wait.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "the dictionary thread didn't answer".to_string())
    }
}

fn worker(
    root: PathBuf,
    freq_sort: Option<String>,
    ready: Arc<(Mutex<bool>, Condvar)>,
    rx: Receiver<Request>,
    tx: Sender<Reply>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    struct MarkReady(Arc<(Mutex<bool>, Condvar)>);
    impl Drop for MarkReady {
        fn drop(&mut self) {
            let (lock, cvar) = &*self.0;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cvar.notify_all();
        }
    }
    // Recovery deletes unfinished imports and downloads before opening the
    // dictionaries (run on this thread so startup never blocks the UI thread).
    {
        let _mark = MarkReady(ready);
        super::manage::recover(&root);
    }
    let mut freq_sort = freq_sort;
    let loaded = |e: &Engine, errors: Vec<String>| Reply::Loaded {
        dicts: e.dicts.clone(),
        scan_len: e.scan_len(),
        ko_scan_len: e.ko_scan_len(),
        errors,
    };
    // The prefetch stops when this thread does (the dictionaries dropped).
    struct StopPrefetch;
    impl Drop for StopPrefetch {
        fn drop(&mut self) {
            stop_prefetch();
        }
    }
    let _stop = StopPrefetch;
    let (mut engine, errors) = Engine::load(&root, freq_sort.as_deref());
    prefetch(&engine);
    if tx.send(loaded(&engine, errors)).is_err() {
        return;
    }
    wake();
    while let Ok(first) = rx.recv() {
        // Everything waiting, in order; only the newest lookup is done.
        let mut batch = vec![first];
        while let Ok(r) = rx.try_recv() {
            batch.push(r);
        }
        let newest = batch
            .iter()
            .rposition(|r| matches!(r, Request::Lookup { .. }));
        for (i, r) in batch.into_iter().enumerate() {
            let reply = match r {
                Request::Lookup {
                    id,
                    text,
                    word,
                    ends,
                } => {
                    if Some(i) != newest {
                        continue;
                    }
                    let t = std::time::Instant::now();
                    if let Some(word) = word.as_ref()
                        && let Some(lemma) = word.lemma.as_deref()
                    {
                        let (result, at_word_start) = match engine.lookup_korean_lemma(
                            &word.text,
                            lemma,
                            word.len,
                            word.back == 0,
                            usize::MAX,
                            false,
                        ) {
                            (result, true) => (result, true),
                            (_, false) => (engine.lookup(&text), false),
                        };
                        if tx
                            .send(Reply::Lookup {
                                id,
                                result,
                                micros: t.elapsed().as_micros() as u64,
                                at_word_start,
                            })
                            .is_err()
                        {
                            return;
                        }
                        wake();
                        continue;
                    }
                    // At an unlisted word's start, offer the whole word for
                    // Anki. Farther inside it, look up the character pointed
                    // at, just as for a word a dictionary has.
                    let unlisted = word
                        .filter(|w| w.back == 0)
                        .and_then(|w| engine.lookup_unlisted(&w.text, w.len));
                    let (mut result, unlisted) = match unlisted {
                        Some(r) => (r, true),
                        None => (engine.lookup(&text), false),
                    };
                    if let Some(ends) = ends {
                        result = engine.with_split(result, &text, &ends);
                    }
                    Reply::Lookup {
                        id,
                        result,
                        micros: t.elapsed().as_micros() as u64,
                        at_word_start: unlisted,
                    }
                }
                Request::Reload { .. } | Request::Refresh => {
                    if let Request::Reload { freq_sort: wanted } = r {
                        freq_sort = wanted;
                    }
                    // Drop the old maps before opening the files again.
                    stop_prefetch();
                    drop(std::mem::replace(&mut engine, Engine::empty()));
                    let (e, errors) = Engine::load(&root, freq_sort.as_deref());
                    engine = e;
                    prefetch(&engine);
                    loaded(&engine, errors)
                }
                Request::Unload { ids, done } => {
                    // No file of theirs open here once they are unloaded.
                    stop_prefetch();
                    engine.unload(&ids);
                    let _ = done.send(());
                    loaded(&engine, Vec::new())
                }
            };
            if tx.send(reply).is_err() {
                return;
            }
            wake();
        }
    }
}

/// Which prefetch may go on (a newer one, or none, stops the others).
static PREFETCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Held while the prefetch has a file open.
static PREFETCH_FILE: Mutex<()> = Mutex::new(());

pub fn prefetch_engine(engine: &Engine) {
    prefetch(engine);
}

pub fn stop_prefetch_threads() {
    stop_prefetch();
}

/// Read the headword and frequency indexes of every dictionary once, on a
/// thread of background priority, so the OS has them cached: a lookup
/// binary-searches them, and with them on disk only, the first lookups
/// after a start took 7 ms (up to 48 ms) instead of 0.1 ms. Nothing is
/// kept in memory here; the pages go to the OS file cache, where the
/// lookup's mapped views find them.
fn prefetch(engine: &Engine) {
    use std::sync::atomic::Ordering;
    let files: Vec<PathBuf> = engine
        .dicts
        .iter()
        .flat_map(|d| {
            [
                d.dir.join(super::format::KEYS),
                d.dir.join(super::format::FREQ_IDX),
            ]
        })
        .collect();
    let mine = PREFETCH.fetch_add(1, Ordering::AcqRel) + 1;
    let _ = std::thread::Builder::new()
        .name("dict-prefetch".into())
        .spawn(move || {
            use std::io::{Read, Seek, SeekFrom};
            background_priority();
            let mut buf = vec![0u8; 1 << 20];
            for path in files {
                let mut at = 0u64;
                loop {
                    // Opened for each piece, so no file stays open while a
                    // dictionary is unloaded to be replaced or deleted.
                    let _open = PREFETCH_FILE.lock().unwrap_or_else(|e| e.into_inner());
                    if PREFETCH.load(Ordering::Acquire) != mine {
                        return;
                    }
                    let Ok(mut f) = std::fs::File::open(&path) else {
                        break;
                    };
                    let n = f
                        .seek(SeekFrom::Start(at))
                        .and_then(|_| f.read(&mut buf))
                        .unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    at += n as u64;
                }
            }
        });
}

/// This thread's CPU and I/O priority lowered (Windows).
#[cfg(windows)]
fn background_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    // SAFETY: the pseudo-handle of the calling thread, always valid.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(not(windows))]
fn background_priority() {}

/// Stop any prefetch, and wait until it has no file open.
fn stop_prefetch() {
    PREFETCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    drop(PREFETCH_FILE.lock().unwrap_or_else(|e| e.into_inner()));
}
