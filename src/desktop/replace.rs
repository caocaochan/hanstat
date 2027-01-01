//! A book of the Library gets another file: everything kept for the old one
//! goes to the new one.
//!
//! A new store that keeps something per book belongs in [`Kept::move_book`];
//! `replace_tests` fails when an old id is left anywhere.

use crate::presets::ReaderPresetsStore;
use crate::reader_state::ReaderPrefs;
use crate::store::YeduStore;
use hanstat::extract::InputOptions;
use hanstat::reading_stats::LeftAt;
use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::presets::BookPresetMark;
use hanstat_reading_core::realign::Realign;
use hanstat_sync::lan::SavedItem;
use std::path::Path;

/// Where the text of the old file is in the new one.
#[derive(Clone, Copy)]
pub enum Moved<'a> {
    /// The new number of each chapter, with the same text. Chapters behind the
    /// end keep theirs.
    Chapters(&'a [u32]),
    /// Two files that were compared.
    Text(&'a Realign),
}

impl<'a> Moved<'a> {
    /// Without a comparison (a file could not be read) the chapter numbers stay.
    pub fn of(text: Option<&'a Realign>) -> Self {
        text.map_or(Self::Chapters(&[]), Self::Text)
    }

    pub fn chapter(self, spine: u32) -> Option<u32> {
        match self {
            Self::Chapters(map) => Some(map.get(spine as usize).copied().unwrap_or(spine)),
            Self::Text(text) => text.same_chapter(spine),
        }
    }

    pub fn place(self, mut p: LeftAt) -> LeftAt {
        let text = match self {
            Self::Text(text) => text,
            Self::Chapters(_) => {
                p.spine = self.chapter(p.spine).unwrap_or(p.spine);
                (p.source, p.progress) = (None, None);
                return p;
            }
        };
        let now = match p.source {
            Some(source) => text.place(p.spine, source),
            None => text.counted_place(p.spine, p.offset),
        };
        let finished = p.is_finished() && text.same_end();
        (p.spine, p.source, p.offset) = (now.spine, Some(now.source), now.offset.into());
        p.progress = Some(if finished { 1. } else { now.progress.min(0.99) });
        p
    }

    pub fn items(self, items: &mut [SavedItem]) {
        let text = match self {
            Self::Text(text) => text,
            Self::Chapters(_) => {
                for item in items {
                    item.spine = self.chapter(item.spine).unwrap_or(item.spine)
                }
                return;
            }
        };
        let now = hanstat::android_lan_core::tombstones::now_unix_ms();
        let old = items.iter();
        let moved = text.passages(old.map(|i| (i.spine, i.start, i.end, i.passage.as_deref())));
        for (item, m) in items.iter_mut().zip(moved) {
            if (item.spine, item.start, item.end) != (m.spine, m.start, m.end) {
                (item.spine, item.start, item.end) = (m.spine, m.start, m.end);
                item.updated_at = now
            }
        }
    }
}

/// Compare the texts of two files, off the UI thread.
pub fn compare(old: (&Path, InputOptions), new: (&Path, InputOptions)) -> Result<Realign, String> {
    let open = |(path, o): (&Path, InputOptions)| Epub::open(path, o.encoding, o.language);
    Ok(Realign::of(&open(old)?, &open(new)?))
}

/// Everything that keeps something per book.
pub struct Kept<'a> {
    pub store: &'a mut YeduStore,
    pub prefs: &'a mut ReaderPrefs,
    /// The reader's own settings while a book with a preset is open.
    pub behind_preset: Option<&'a mut ReaderPrefs>,
    pub presets: &'a mut ReaderPresetsStore,
    pub plan: &'a mut hanstat::plan::Settings,
}

impl Kept<'_> {
    pub fn move_book(&mut self, old: &str, new: &str, moved: Moved<'_>) {
        if old.is_empty() || new.is_empty() || old == new {
            return;
        }
        // First in memory: moving the files may take a moment.
        let mut changed = move_prefs(self.prefs, old, new);
        if let Some(prefs) = &mut self.behind_preset {
            changed |= move_prefs(prefs, old, new);
        }
        if changed {
            self.behind_preset.as_deref().unwrap_or(self.prefs).save()
        }
        if self.presets.rekey(old, new) {
            let _ = self.presets.save();
        }
        if self.store.left_out.remove(old) {
            self.store.left_out.insert(new.to_owned());
        }
        if self.plan.rekey(old, new) {
            let _ = self.plan.save();
        }
        let (mut styles, _) = hanstat::style::Store::load();
        let alike = match moved {
            Moved::Text(text) => text.shared >= 0.9,
            Moved::Chapters(map) => map.is_empty(),
        };
        if styles.rekey(old, new, alike) {
            let _ = styles.save();
            crate::views::modals::invalidate_style_store_cache();
        }
        let chapter = |spine: usize| {
            let now = moved.chapter(u32::try_from(spine).ok()?)?;
            Some(now as usize)
        };
        let audio = crate::tts_engine::book_audio_cache_dir;
        if let Err(e) = hanstat_media::audio::move_book_audio(&audio(old), &audio(new), chapter) {
            eprintln!("Read-aloud audio not moved: {e}")
        }
        self.store.rekey_book(old, new, moved);
    }
}

fn move_prefs(prefs: &mut ReaderPrefs, old: &str, new: &str) -> bool {
    let mut changed = false;
    if let Some(own) = prefs.book_overrides.remove(old) {
        prefs.book_overrides.entry(new.to_owned()).or_insert(own);
        changed = true
    }
    let vn = &mut prefs.vn;
    if let Some(picture) = vn.book_backgrounds.remove(old) {
        vn.book_backgrounds.entry(new.to_owned()).or_insert(picture);
        changed = true
    }
    let of_old = |key: &String| key.split_once(':').is_some_and(|(id, _)| id == old);
    let gates: Vec<_> = vn
        .gate_positions
        .keys()
        .filter(|k| of_old(k))
        .cloned()
        .collect();
    for key in gates {
        if let (Some(at), Some((_, picture))) =
            (vn.gate_positions.remove(&key), key.split_once(':'))
        {
            let key = format!("{new}:{picture}");
            vn.gate_positions.entry(key).or_insert(at);
        }
        changed = true
    }
    // From before the places had a store of their own.
    if let Some(places) = prefs
        .extra
        .get_mut("positions")
        .and_then(|v| v.as_object_mut())
    {
        changed |= places.remove(old).is_some()
    }
    changed
}

impl ReaderPresetsStore {
    fn rekey(&mut self, old: &str, new: &str) -> bool {
        let marks = &mut self.data.book_presets;
        let Some(mark) = marks.get_mut(old).filter(|m| m.preset_id.is_some()) else {
            return marks.remove(old).is_some();
        };
        let at = hanstat::android_lan_core::tombstones::now_unix_ms().max(mark.at + 1);
        let preset_id = mark.preset_id.take();
        // Taken from the old book on other devices too.
        mark.at = at;
        let now = marks.entry(new.to_owned()).or_default();
        if now.preset_id.is_none() {
            *now = BookPresetMark { preset_id, at }
        }
        true
    }
}
