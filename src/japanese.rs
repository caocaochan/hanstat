//! Japanese analysis on the desktop: Sudachi ([`hanstat_analysis::japanese`])
//! with the SudachiDict core dictionary ([`models::SUDACHI`]), downloaded and
//! mapped on the first Japanese analysis only, then shared.

pub use hanstat_analysis::japanese::*;

use crate::models;
use std::sync::{Arc, Condvar, Mutex};

/// Paragraphs analysed and cached for reader highlights, generated furigana,
/// popup hints, and page search, newest last.
const TOKEN_CACHE_CAP: usize = 128;

type CachedTokens = (u64, usize, Arc<Vec<Token>>);
static TOKEN_CACHE: Mutex<Vec<CachedTokens>> = Mutex::new(Vec::new());

struct SharedState {
    analyzer: Option<Arc<Analyzer>>,
    busy: bool,
}

/// The analyzer in use ([`shared`]).
static SHARED: Mutex<SharedState> = Mutex::new(SharedState {
    analyzer: None,
    busy: false,
});
static SHARED_READY: Condvar = Condvar::new();

struct BusyGuard(bool);

impl BusyGuard {
    fn disarm(&mut self, st: &mut SharedState) {
        st.busy = false;
        self.0 = false;
        SHARED_READY.notify_all();
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if self.0 {
            let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
            st.busy = false;
            SHARED_READY.notify_all();
        }
    }
}

/// The analyzer with forced `names` (see [`Analyzer::load_with_names`]),
/// loading the cached dictionary. Never downloads automatically.
pub fn shared(names: &[String]) -> Result<Arc<Analyzer>, String> {
    let clean = clean_names(names);
    let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    while st.busy {
        st = SHARED_READY.wait(st).unwrap_or_else(|e| e.into_inner());
    }
    if let Some(a) = &st.analyzer
        && a.names() == clean.as_slice()
    {
        return Ok(a.clone());
    }
    if !models::SUDACHI.is_cached() {
        return Err(
            "SudachiDict Japanese analysis model is not downloaded. Download it from Settings → Storage or the Setup Wizard."
                .to_owned(),
        );
    }
    st.busy = true;
    let mut guard = BusyGuard(true);
    let old = st.analyzer.take();
    drop(st);
    // Drop the previous mmap before mapping the replacement.
    drop(old);
    let dir = models::SUDACHI.dir();
    let a = Arc::new(Analyzer::load_with_names(
        &dir.join("system_core.dic"),
        &clean,
    )?);
    TOKEN_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    st.analyzer = Some(a.clone());
    guard.disarm(&mut st);
    Ok(a)
}

/// The shared analyzer whatever its names, or one without names if the
/// dictionary is already downloaded; `None` otherwise (never downloads).
pub fn shared_any() -> Option<Arc<Analyzer>> {
    let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    while st.busy {
        st = SHARED_READY.wait(st).unwrap_or_else(|e| e.into_inner());
    }
    if let Some(a) = &st.analyzer {
        return Some(a.clone());
    }
    if !models::SUDACHI.is_cached() {
        return None;
    }
    st.busy = true;
    let mut guard = BusyGuard(true);
    drop(st);
    let a = Arc::new(Analyzer::load(&models::SUDACHI.dir().join("system_core.dic")).ok()?);
    let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    st.analyzer = Some(a.clone());
    guard.disarm(&mut st);
    Some(a)
}

/// Whether the Sudachi dictionary is currently mapped in memory.
pub fn is_loaded() -> bool {
    SHARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .analyzer
        .is_some()
}

/// Unmap the resident Sudachi dictionary and clear cached tokens (call before
/// deleting or moving the model directory or shutting down).
pub fn unload() {
    let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    while st.busy {
        st = SHARED_READY.wait(st).unwrap_or_else(|e| e.into_inner());
    }
    st.busy = true;
    let mut guard = BusyGuard(true);
    let old = st.analyzer.take();
    drop(st);
    drop(old);
    TOKEN_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    let mut st = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    guard.disarm(&mut st);
}

/// Load the cached Sudachi dictionary into memory if already downloaded
/// (never downloads). Safe to call on a background thread when opening a
/// Japanese book so the first rendered page does not stall.
pub fn prewarm() {
    let _ = shared_any();
}

/// Tokenize `para` with the cached Sudachi analyzer (never downloads),
/// sharing a 128-paragraph ring cache across hover hints, word highlights,
/// and generated furigana.
pub fn tokens_cached(para: &str) -> Option<Arc<Vec<Token>>> {
    if para.is_empty() {
        return Some(Arc::new(Vec::new()));
    }
    let key = crate::dict::xxh64::key(para);
    let len = para.len();
    {
        let cache = TOKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, t)) = cache.iter().find(|(k, l, _)| *k == key && *l == len) {
            return Some(t.clone());
        }
    }
    let t = Arc::new(shared_any()?.tokens(para).ok()?);
    let mut cache = TOKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if !cache.iter().any(|(k, l, _)| *k == key && *l == len) {
        if cache.len() >= TOKEN_CACHE_CAP {
            cache.remove(0);
        }
        cache.push((key, len, t.clone()));
    }
    Some(t)
}

/// Sudachi's word at byte `at` of the paragraph `para`, for ranking the
/// popup's entries ([`crate::dict::lookup::JaHint`]). `None` when the
/// dictionary isn't downloaded or no word starts there. Analyses are kept
/// for the last few paragraphs.
pub fn hint_at(para: &str, at: usize) -> Option<crate::dict::lookup::JaHint> {
    let tokens = tokens_cached(para)?;
    let h = word_hint_at(para, &tokens, at)?;
    Some(crate::dict::lookup::JaHint {
        len: h.len,
        forms: h.forms,
        reading: h.reading,
        inner: h.inner,
        key: h.key,
        plain: h.plain,
    })
}

/// The analysis key of `word` when Sudachi reads it as one word (分かった →
/// 分かる, いる → いる), so a dictionary headword is marked known under the
/// key the book's counts use. `None` for several words (一緒に) or when the
/// dictionary isn't downloaded.
pub fn word_key(word: &str) -> Option<String> {
    hanstat_analysis::japanese::word_key(&*shared_any()?, word)
}
