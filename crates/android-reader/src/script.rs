//! 简/繁 switch for the Android reader: the whole book is converted on the
//! first click, kept for the session and cached on disk. The converter keeps
//! one character per character with the same UTF-8 (and so UTF-16) length, so
//! every offset (pages, positions, ruby, search hits, read aloud) stays valid.
//! Lookups, word marks and counts read the original text (`ChapterSource::original`).

use crate::{ReaderBook, ReaderError};
use hanconv::{Direction, Style};
use hanstat_reading_core::tree::{self, SheetCache};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The script a book is shown in after the click (never its own script).
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ScriptTarget {
    Simplified,
    Traditional,
}

impl ScriptTarget {
    fn of(d: Direction) -> Self {
        match d {
            Direction::S2tw => Self::Traditional,
            Direction::Tw2s => Self::Simplified,
        }
    }
}

pub(crate) struct BookScript {
    pub(crate) official: bool,
    /// Converted text per spine chapter, NULs kept, the same length as the original.
    pub(crate) chapters: Vec<String>,
    /// Contents labels, original to converted.
    pub(crate) labels: std::collections::HashMap<String, String>,
}

#[derive(Default)]
pub(crate) struct ScriptSlot {
    pub(crate) conversion: Option<Arc<BookScript>>,
    pub(crate) shown: bool,
    /// The book's own script, once known (`None` inside: too little Chinese text).
    pub(crate) direction: Option<Option<Direction>>,
}

/// Simplified-only against Traditional-only characters over the first 200,000 bytes.
fn direction_of<'a>(texts: impl Iterator<Item = &'a str>) -> Option<Direction> {
    hanstat_reading_core::script::detect_direction(texts).map(|d| match d {
        hanstat_reading_core::script::ScriptDirection::S2tw => Direction::S2tw,
        hanstat_reading_core::script::ScriptDirection::Tw2s => Direction::Tw2s,
    })
}

fn to_core_dir(d: Direction) -> hanstat_reading_core::script::ScriptDirection {
    match d {
        Direction::S2tw => hanstat_reading_core::script::ScriptDirection::S2tw,
        Direction::Tw2s => hanstat_reading_core::script::ScriptDirection::Tw2s,
    }
}

fn style(official: bool) -> Style {
    if official {
        Style::Model
    } else {
        Style::Common
    }
}

fn cache_path(dir: &Path, key: &str, d: Direction, official: bool) -> PathBuf {
    dir.join(hanstat_reading_core::script::cache_filename(
        key,
        to_core_dir(d),
        official,
        hanconv::version(),
    ))
}

fn read_cache(path: &Path, originals: &[String]) -> Option<Vec<String>> {
    let bytes = std::fs::read(path).ok()?;
    let json = zstd::decode_all(&bytes[..]).ok()?;
    let chapters: Vec<String> = serde_json::from_slice(&json).ok()?;
    let fits = chapters.len() == originals.len()
        && chapters
            .iter()
            .zip(originals)
            .all(|(c, o)| c.len() == o.len() && c.chars().count() == o.chars().count());
    fits.then_some(chapters)
}

fn write_cache(dir: &Path, key: &str, path: &Path, chapters: &[String]) {
    let Ok(json) = serde_json::to_vec(chapters) else {
        return;
    };
    let Ok(packed) = zstd::encode_all(&json[..], 3) else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Other directions, forms or converter versions of this book are stale now.
    hanstat_reading_core::script::prune_stale_cache(dir, key, path);
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, packed).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Valid cache keys are file-name safe: the app's book ids (hex).
fn safe_key(key: &str) -> bool {
    hanstat_reading_core::script::is_safe_cache_key(key)
}

impl ReaderBook {
    fn chapter_texts(&self) -> Vec<String> {
        let mut sheets = SheetCache::default();
        self.epub_ref()
            .spine
            .iter()
            .map(|path| {
                tree::build(self.epub_ref(), path, &mut sheets)
                    .chars
                    .iter()
                    .collect()
            })
            .collect()
    }

    fn known_direction(&self) -> Option<Option<Direction>> {
        self.script.lock().ok().and_then(|s| s.direction)
    }

    /// `text` in the script shown, while that is not the book's own.
    pub(crate) fn in_shown_script(&self, text: &str) -> Option<String> {
        let (direction, official) = {
            let slot = self.script.lock().ok()?;
            let shown = slot.conversion.as_ref().filter(|_| slot.shown)?;
            (slot.direction??, shown.official)
        };
        let conv = hanconv::Converter::embedded_shared().ok()?;
        let lines: Vec<&str> = text.lines().collect();
        let shown =
            hanconv::reader::convert_lines(conv, &lines, direction, style(official)).join("\n");
        (shown.chars().count() == text.chars().count()).then_some(shown)
    }

    /// The converted text of one chapter while the other script is shown.
    pub(crate) fn shown_text(&self, spine: u32, original_chars: usize) -> Option<String> {
        let slot = self.script.lock().ok()?;
        if !slot.shown {
            return None;
        }
        let text = slot.conversion.as_ref()?.chapters.get(spine as usize)?;
        (text.chars().count() == original_chars).then(|| text.clone())
    }
}

#[uniffi::export]
impl ReaderBook {
    /// The script the 简/繁 button switches to; `None` when the book has too
    /// little Chinese text (or is Korean). Reads chapters until it knows: call off the main thread.
    pub fn script_target(&self) -> Option<ScriptTarget> {
        if !self.epub_ref().lang.is_zh() {
            return None;
        }
        if let Some(known) = self.known_direction() {
            return known.map(ScriptTarget::of);
        }
        let mut sheets = SheetCache::default();
        let mut texts = Vec::new();
        let mut seen = 0usize;
        for path in &self.epub_ref().spine {
            let text: String = tree::build(self.epub_ref(), path, &mut sheets)
                .chars
                .iter()
                .collect();
            seen += text.len();
            texts.push(text);
            if seen > 200_000 {
                break;
            }
        }
        let direction = direction_of(texts.iter().map(String::as_str));
        if let Ok(mut slot) = self.script.lock() {
            slot.direction = Some(direction);
        }
        direction.map(ScriptTarget::of)
    }

    /// Converts the whole book (or reads it from `cache_dir`) so the other
    /// script can be shown; does not show it. `key` names the cache files
    /// (the app's book id). Returns the target, `None` when there is nothing to convert.
    pub fn convert_script(
        &self,
        official: bool,
        cache_dir: String,
        key: String,
    ) -> Result<Option<ScriptTarget>, ReaderError> {
        if !self.epub_ref().lang.is_zh() {
            return Ok(None);
        }
        if let Ok(slot) = self.script.lock()
            && let (Some(c), Some(Some(d))) = (&slot.conversion, slot.direction)
            && c.official == official
        {
            return Ok(Some(ScriptTarget::of(d)));
        }
        let started = std::time::Instant::now();
        let mut originals = self.chapter_texts();
        let spine_count = originals.len();
        // Contents labels go through the same pass (and the same cache) after the chapters.
        let mut label_set: Vec<String> = self
            .epub_ref()
            .toc
            .iter()
            .map(|e| e.label.clone())
            .collect();
        label_set.sort();
        label_set.dedup();
        originals.extend(label_set.iter().cloned());
        let direction = match self.known_direction() {
            Some(known) => known,
            None => direction_of(originals[..spine_count].iter().map(String::as_str)),
        };
        let Some(direction) = direction else {
            if let Ok(mut slot) = self.script.lock() {
                slot.direction = Some(None);
            }
            return Ok(None);
        };
        let dir = PathBuf::from(cache_dir);
        let path = safe_key(&key).then(|| cache_path(&dir, &key, direction, official));
        let mut chapters = match path.as_deref().and_then(|p| read_cache(p, &originals)) {
            Some(chapters) => chapters,
            None => {
                let conv =
                    hanconv::Converter::embedded_shared().map_err(|e| ReaderError::Open {
                        detail: format!("Could not load the script converter: {e}"),
                    })?;
                let converted =
                    hanconv::reader::convert_lines(conv, &originals, direction, style(official));
                if let Some(path) = &path {
                    write_cache(&dir, &key, path, &converted);
                }
                eprintln!(
                    "script: converted {} chapters ({}) in {:.2}s",
                    spine_count,
                    direction.name(),
                    started.elapsed().as_secs_f32()
                );
                converted
            }
        };
        let mut slot = self
            .script
            .lock()
            .map_err(|_| ReaderError::ChapterUnavailable)?;
        slot.direction = Some(Some(direction));
        let labels = label_set
            .into_iter()
            .zip(chapters.drain(spine_count..))
            .collect();
        slot.conversion = Some(Arc::new(BookScript {
            official,
            chapters,
            labels,
        }));
        Ok(Some(ScriptTarget::of(direction)))
    }

    /// Shows the converted text (after `convert_script`) or the original.
    /// Chapters fetched afterwards follow it; the app drops the ones it holds.
    pub fn set_script_shown(&self, shown: bool) -> bool {
        let Ok(mut slot) = self.script.lock() else {
            return false;
        };
        slot.shown = shown && slot.conversion.is_some();
        slot.shown
    }

    pub fn script_shown(&self) -> bool {
        self.script.lock().is_ok_and(|s| s.shown)
    }

    /// Contents labels as shown (original to converted); empty while the original is shown.
    pub fn script_labels(&self) -> std::collections::HashMap<String, String> {
        self.script
            .lock()
            .ok()
            .filter(|s| s.shown)
            .and_then(|s| s.conversion.as_ref().map(|c| c.labels.clone()))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_needs_evidence() {
        assert_eq!(direction_of(["他說了話。"].into_iter()), None);
        let trad = "這個問題會讓們說話後來覺得".repeat(3);
        assert_eq!(
            direction_of([trad.as_str()].into_iter()),
            Some(Direction::Tw2s)
        );
        let simp = "这个问题会让们说话后来觉得".repeat(3);
        assert_eq!(
            direction_of([simp.as_str()].into_iter()),
            Some(Direction::S2tw)
        );
    }

    #[test]
    fn cache_round_trip_checks_lengths() {
        let dir = std::env::temp_dir().join(format!("hanconv-script-{}", std::process::id()));
        let originals = vec!["後來\0他說".to_owned(), String::new()];
        let converted = vec!["后来\0他说".to_owned(), String::new()];
        let path = cache_path(&dir, "abc", Direction::Tw2s, false);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("abc-s2tw-common-0.json.zst"), b"old").unwrap();
        write_cache(&dir, "abc", &path, &converted);
        assert_eq!(read_cache(&path, &originals), Some(converted));
        assert!(!dir.join("abc-s2tw-common-0.json.zst").exists());
        // A book whose text changed does not take the old cache.
        assert_eq!(read_cache(&path, &["後來".to_owned(), String::new()]), None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!safe_key("../x") && safe_key("16f8b75b"));
    }
}
