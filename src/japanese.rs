//! Japanese analysis on the desktop: Sudachi ([`hanstat_analysis::japanese`])
//! with the SudachiDict core dictionary ([`models::SUDACHI`]), downloaded and
//! mapped on the first Japanese analysis only, then shared.

pub use hanstat_analysis::japanese::*;

use crate::models;
use std::sync::{Arc, Mutex};

/// Paragraphs analysed and cached for reader highlights, generated furigana,
/// popup hints, and page search, newest last.
const TOKEN_CACHE_CAP: usize = 128;

type CachedTokens = (u64, usize, Arc<Vec<Token>>);
static TOKEN_CACHE: Mutex<Vec<CachedTokens>> = Mutex::new(Vec::new());

/// The analyzer in use ([`shared`]).
static SHARED: Mutex<Option<Arc<Analyzer>>> = Mutex::new(None);

/// The analyzer with forced `names` (see [`Analyzer::load_with_names`]),
/// loading the cached dictionary. Never downloads automatically.
pub fn shared(names: &[String]) -> Result<Arc<Analyzer>, String> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = &*shared
        && a.names() == clean_names(names)
    {
        return Ok(a.clone());
    }
    if !models::SUDACHI.is_cached() {
        return Err(
            "SudachiDict Japanese analysis model is not downloaded. Download it from Settings → Storage or the Setup Wizard."
                .to_owned(),
        );
    }
    let dir = models::SUDACHI.dir();
    let a = Arc::new(Analyzer::load_with_names(
        &dir.join("system_core.dic"),
        names,
    )?);
    *shared = Some(a.clone());
    TOKEN_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    Ok(a)
}

/// The shared analyzer whatever its names, or one without names if the
/// dictionary is already downloaded; `None` otherwise (never downloads).
pub fn shared_any() -> Option<Arc<Analyzer>> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = &*shared {
        return Some(a.clone());
    }
    if !models::SUDACHI.is_cached() {
        return None;
    }
    let a = Arc::new(Analyzer::load(&models::SUDACHI.dir().join("system_core.dic")).ok()?);
    *shared = Some(a.clone());
    Some(a)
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
    let tokens = shared_any()?.tokens(word).ok()?;
    let units = mode_b_units(&tokens);
    match units.as_slice() {
        [u] if matches!(u.kind(), Kind::Word | Kind::Name) => Some(u.key().to_owned()),
        _ => None,
    }
}
