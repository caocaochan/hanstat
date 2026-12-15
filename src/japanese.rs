//! Japanese analysis on the desktop: Sudachi ([`hanstat_analysis::japanese`])
//! with the SudachiDict core dictionary ([`models::SUDACHI`]), downloaded and
//! mapped on the first Japanese analysis only, then shared.

pub use hanstat_analysis::japanese::*;

use crate::models;
use std::sync::{Arc, Mutex};

/// The analyzer in use ([`shared`]).
static SHARED: Mutex<Option<Arc<Analyzer>>> = Mutex::new(None);

/// The analyzer with forced `names` (see [`Analyzer::load_with_names`]),
/// loading the dictionary (and downloading it) on first use. Kept while the
/// names stay the same.
pub fn shared(names: &[String]) -> Result<Arc<Analyzer>, String> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = &*shared
        && a.names() == clean_names(names)
    {
        return Ok(a.clone());
    }
    let dir = models::SUDACHI.ensure(&|_, _| {})?;
    let a = Arc::new(Analyzer::load_with_names(
        &dir.join("system_core.dic"),
        names,
    )?);
    *shared = Some(a.clone());
    Ok(a)
}

/// The shared analyzer whatever its names, or one without names if the
/// dictionary is already downloaded; `None` otherwise (never downloads).
fn shared_any() -> Option<Arc<Analyzer>> {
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

/// Paragraphs analysed for [`hint_at`], newest last.
const HINT_CACHE: usize = 32;

/// Sudachi's word at byte `at` of the paragraph `para`, for ranking the
/// popup's entries ([`crate::dict::lookup::JaHint`]). `None` when the
/// dictionary isn't downloaded or no word starts there. Analyses are kept
/// for the last few paragraphs.
pub fn hint_at(para: &str, at: usize) -> Option<crate::dict::lookup::JaHint> {
    type Cached = (u64, Arc<Vec<Token>>);
    static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());
    let key = crate::dict::xxh64::key(para);
    let hit = {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, t)| t.clone())
    };
    let tokens = match hit {
        Some(t) => t,
        None => {
            let t = Arc::new(shared_any()?.tokens(para).ok()?);
            let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if cache.len() >= HINT_CACHE {
                cache.remove(0);
            }
            cache.push((key, t.clone()));
            t
        }
    };
    let units = mode_b_units(&tokens);
    let (bytes, u, inner) = word_at(&units, at)?;
    let len = para.get(bytes.clone())?.chars().count();
    let mut forms = vec![u.dictionary_form.clone()];
    if !u.normalized_form.is_empty() && u.normalized_form != u.dictionary_form {
        forms.push(u.normalized_form.clone());
    }
    let plain = bytes.len() == u.bytes.len();
    let reading = if plain && u.surface == u.dictionary_form {
        hanstat_reading_core::ja::to_hiragana(&u.reading)
    } else {
        String::new()
    };
    Some(crate::dict::lookup::JaHint {
        len,
        forms,
        reading,
        inner,
        key: u.key().to_owned(),
        plain,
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
