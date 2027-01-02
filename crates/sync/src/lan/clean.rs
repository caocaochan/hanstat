//! Repair what another device, or this one, wants to sync. One thing that is
//! damaged, too long or too much is corrected or left out, so that it can't
//! stop the rest. What is valid is not touched.

use super::*;

fn plain(text: &str, max: usize) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    truncate_utf8_bytes(&text, max).to_owned()
}

fn is_plain(text: &str, max: usize) -> bool {
    text.len() <= max && !text.chars().any(char::is_control)
}

fn is_item_id(id: &str) -> bool {
    !id.trim().is_empty() && is_plain(id, 64)
}

/// The entries of a map that were changed last.
pub(super) fn keep_newest<V>(map: &mut BTreeMap<String, V>, max: usize, at: impl Fn(&V) -> u64) {
    if map.len() <= max {
        return;
    }
    let mut times: Vec<u64> = map.values().map(&at).collect();
    times.sort_unstable_by(|a, b| b.cmp(a));
    let oldest = times[max.saturating_sub(1)];
    let newer = times.iter().filter(|t| **t > oldest).count();
    let mut same = max - newer;
    map.retain(|_, v| match at(v).cmp(&oldest) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            let keep = same > 0;
            same = same.saturating_sub(1);
            keep
        }
    });
}

pub fn clean_filename(name: &str, id: &str, format: BookFormat) -> String {
    let name: String = name
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':'))
        .collect();
    match plain(name.trim(), 255) {
        name if name.trim().is_empty() => {
            format!("{}.{}", id.get(..12).unwrap_or("book"), format.extension())
        }
        name => name,
    }
}

pub fn clean_title(title: &mut String, max: usize) {
    if !is_plain(title, max) {
        *title = plain(title, max);
    }
}

pub fn clean_shelf(shelf: &mut ShelfMeta) {
    if let Some(t) = &mut shelf.title {
        clean_title(t, 1024);
    }
    if let Some(s) = &mut shelf.series {
        clean_title(s, 512);
    }
    if let Some(i) = &mut shelf.series_index_tenths {
        *i = (*i).min(100_000);
    }
    if let Some(a) = &mut shelf.author {
        clean_title(a, 1024);
    }
    shelf.cover.take_if(|c| !c.is_valid());
}

pub fn clean_saved_items(items: &mut Vec<SavedItem>) {
    items.retain(|i| is_item_id(&i.id) && i.end >= i.start);
    items.truncate(MAX_SAVED_ITEMS_PER_BOOK);
    for i in items {
        if let Some(p) = &mut i.passage {
            p.truncate(truncate_utf8_bytes(p, MAX_TEXT_BYTES).len());
        }
        i.note
            .truncate(truncate_utf8_bytes(&i.note, MAX_TEXT_BYTES).len());
    }
}

/// A place without a valid revision can't be compared and is left out.
pub fn clean_place(place: &mut Option<Place>) {
    let Some(p) = place else {
        return;
    };
    if !is_book_id(&p.revision) {
        *place = None;
        return;
    }
    p.base.take_if(|b| !is_book_id(b));
    p.history.retain(|h| is_book_id(h));
    let old = p.history.len().saturating_sub(MAX_PLACE_HISTORY);
    p.history.drain(..old);
    p.passage.take_if(|t| {
        t.chapter.len() > 1024
            || t.excerpt.len() > 512
            || t.encoding.as_ref().is_some_and(|e| e.len() > 64)
    });
    p.progress_bps.take_if(|bps| *bps > 10_000);
}

pub fn clean_offer(offer: &mut Offer) {
    clean_title(&mut offer.title, 1024);
    offer.filename = clean_filename(&offer.filename, &offer.id, offer.format);
    let max = offer.format.max_bytes();
    offer.bytes.take_if(|n| *n == 0 || *n > max);
    clean_place(&mut offer.place);
    if let Some(shelf) = &mut offer.shelf {
        clean_shelf(shelf);
    }
    if let Some(items) = &mut offer.saved_items {
        clean_saved_items(items);
    }
    let mut seen = BTreeSet::new();
    offer.audio_files.retain(|f| {
        is_valid_audio_rel_path(&f.path)
            && f.bytes > 0
            && f.bytes <= MAX_AUDIO_FILE_BYTES
            && seen.insert(f.path.clone())
    });
    offer.audio_files.truncate(MAX_AUDIO_FILES_PER_BOOK);
    offer
        .analysis
        .take_if(|a| !crate::analysis::is_valid_analysis_meta(a));
}

pub fn clean_session(s: &mut SyncSession) {
    clean_title(&mut s.book_title, 512);
    s.read_secs = s.read_secs.min(86_400 * 7);
    s.listen_secs = s.listen_secs.min(86_400 * 7);
    s.read_chars = s.read_chars.min(50_000_000);
    s.listen_chars = s.listen_chars.min(50_000_000);
    s.audio_secs_ms = s.audio_secs_ms.min(86_400_000 * 7);
    s.audio_chars = s.audio_chars.min(50_000_000);
    s.start_progress_bps = s.start_progress_bps.map(|p| p.min(10_000));
    s.end_progress_bps = s.end_progress_bps.map(|p| p.min(10_000));
}

pub fn clean_tombstones(t: &mut SyncTombstones) {
    let book = |id: &String| is_book_id(id);
    t.deleted_books.retain(|id, _| book(id));
    t.book_resets.retain(|id, _| book(id));
    t.unmarked_read.retain(|id, _| book(id));
    t.deleted_voices.retain(|id, _| is_voice_id(id));
    t.deleted_sessions.retain(|id, _| is_item_id(id));
    t.rekeyed_books
        .retain(|old, to| book(old) && is_book_id(&to.new_id) && *old != to.new_id);
    t.deleted_saved_items.retain(|id, items| {
        items.retain(|k, _| is_item_id(k));
        book(id) && !items.is_empty()
    });
    t.deleted_audio.retain(|id, files| {
        files.retain(|f, _| f == "*" || is_valid_audio_rel_path(f));
        book(id) && !files.is_empty()
    });
    t.prune_to_limit();
}

/// How many words and ratings a device takes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WordLimits {
    pub vocabulary: usize,
    /// All read books' words together.
    pub read: usize,
    pub ratings: usize,
}

impl WordLimits {
    pub const NOW: Self = Self {
        vocabulary: MAX_VOCAB_WORDS,
        read: MAX_READ_WORDS,
        ratings: MAX_STYLE_RATINGS,
    };
    /// Versions up to 2026.12.28.00 refuse all of a device that has more.
    pub const OLD: Self = Self {
        vocabulary: 250_000,
        read: 500_000,
        ratings: 500,
    };

    fn hold(self, s: &PortableSettings) -> bool {
        let words = s.vocabulary.as_ref().is_none_or(|v| {
            vocabulary_words(v) <= self.vocabulary
                && v.read_books.iter().map(|b| b.words.len()).sum::<usize>() <= self.read
                && v.across.values().map(|s| s.words.len()).sum::<usize>() <= self.read
        });
        let ratings = s.book_style_ratings.as_ref();
        words && ratings.is_none_or(|r| r.books.len() <= self.ratings)
    }
}

/// The words of its lists and marks, as they count for the limit.
pub(super) fn vocabulary_words(v: &VocabularyConfig) -> usize {
    v.lists.iter().map(|l| l.words.len()).sum::<usize>()
        + [&v.marked_zh, &v.unknown_zh, &v.names_zh]
            .iter()
            .chain(&[&v.marked_ko, &v.unknown_ko, &v.names_ko])
            .map(|w| w.len())
            .sum::<usize>()
        + v.langs
            .values()
            .map(|b| b.marked.len() + b.unknown.len() + b.names.len())
            .sum::<usize>()
}

/// Take out what there is too much of and say what. Nothing here reads a
/// missing entry as a deleted one: deletions have marks of their own.
fn fit(s: &mut PortableSettings, limits: WordLimits) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(v) = &mut s.vocabulary {
        // Whole lists and books: a part of one would look like a changed one.
        let mut words = vocabulary_words(v);
        while words > limits.vocabulary {
            let sizes = v.lists.iter().map(|l| l.words.len()).enumerate();
            let Some((longest, n)) = sizes.max_by_key(|(_, n)| *n).filter(|(_, n)| *n > 0) else {
                break;
            };
            let list = v.lists.remove(longest);
            out.push(format!("the word list “{}” (too many words)", list.name));
            words -= n;
        }
        let mut words: usize = v.read_books.iter().map(|b| b.words.len()).sum();
        if words > limits.read {
            v.read_books.sort_by_key(|b| std::cmp::Reverse(b.read));
            let all = v.read_books.len();
            while words > limits.read
                && let Some(oldest) = v.read_books.pop()
            {
                words -= oldest.words.len();
                v.across.remove(oldest.lang().tag());
            }
            out.push(format!(
                "the words of the {} books read longest ago (too many words)",
                all - v.read_books.len()
            ));
        }
        if v.across.values().map(|s| s.words.len()).sum::<usize>() > limits.read {
            v.across.clear();
        }
    }
    if let Some(l) = &mut s.lastingtales {
        keep_newest(&mut l.links, MAX_LASTINGTALES_LINKS, |l| l.updated_at);
        keep_newest(&mut l.removed, MAX_LASTINGTALES_LINKS, |at| *at);
        l.post_mode
            .take_if(|m| !matches!(m.as_str(), "manual" | "on_book_close" | "on_chapter_finish"));
    }
    if let Some(t) = &mut s.custom_themes {
        keep_newest(&mut t.deleted, MAX_CUSTOM_THEMES * 4, |at| *at);
    }
    if let Some(rp) = &mut s.reader_presets {
        use hanstat_reading_core::presets::{MAX_BOOK_PRESET_LINKS, MAX_READER_PRESETS};
        if rp.presets.len() > MAX_READER_PRESETS {
            rp.presets.sort_by_key(|p| std::cmp::Reverse(p.updated_at));
            rp.presets.truncate(MAX_READER_PRESETS);
        }
        keep_newest(&mut rp.deleted, MAX_READER_PRESETS * 4, |at| *at);
        keep_newest(&mut rp.book_presets, MAX_BOOK_PRESET_LINKS, |m| m.at);
    }
    if let Some(w) = &mut s.saved_words {
        if w.items.len() > MAX_SAVED_WORDS {
            w.items.sort_by_key(|i| std::cmp::Reverse(i.updated_at));
            w.items.truncate(MAX_SAVED_WORDS);
        }
        keep_newest(&mut w.deleted, MAX_SAVED_WORDS, |at| *at);
    }
    if let Some(c) = &mut s.catalogues {
        keep_newest(&mut c.entries, MAX_CATALOGUE_ENTRIES, |e| e.updated_at);
    }
    if let Some(o) = &mut s.analysis_overrides {
        keep_newest(&mut o.books, MAX_ANALYSIS_OVERRIDES, |o| o.updated_at);
    }
    if let Some(r) = &mut s.book_style_ratings {
        keep_newest(&mut r.books, limits.ratings, |r| r.updated_at);
    }
    out
}

macro_rules! each_setting {
    ($settings:ident, $left_out:ident, $($field:ident),+) => {
        // Names every field, so that a new one can't be forgotten here.
        let PortableSettings { $($field,)+ form_factor, layout_by_form, updated_at } =
            std::mem::take($settings);
        $({
            let one = PortableSettings { $field, ..Default::default() };
            if validate_settings(&one).is_ok() {
                $settings.$field = one.$field;
            } else {
                $left_out.push(stringify!($field).replace('_', " "));
            }
        })+
        let known = |f: &str| matches!(f, "desktop" | "mobile" | "ereader");
        $settings.form_factor = form_factor.filter(|f| known(f));
        let one = PortableSettings { layout_by_form, ..Default::default() };
        if validate_settings(&one).is_ok() {
            $settings.layout_by_form = one.layout_by_form;
        }
        let one = PortableSettings { updated_at, ..Default::default() };
        if validate_settings(&one).is_ok() {
            $settings.updated_at = one.updated_at;
        }
    };
}

/// Make the settings valid. Returns the names of what had to be left out.
pub fn clean_settings(s: &mut PortableSettings) -> Vec<String> {
    clean_settings_for(s, WordLimits::NOW)
}

/// [`clean_settings`] for a device that takes `limits`.
pub fn clean_settings_for(s: &mut PortableSettings, limits: WordLimits) -> Vec<String> {
    let mut left_out = Vec::new();
    if limits.hold(s) && validate_settings(s).is_ok() {
        return left_out;
    }
    let theme = s.theme.is_some();
    sanitize_settings(s);
    if theme && s.theme.is_none() {
        left_out.push("theme".to_owned());
    }
    left_out.extend(fit(s, limits));
    if validate_settings(s).is_err() {
        each_setting!(
            s,
            left_out,
            direction,
            typography,
            theme,
            dictionaries,
            vocabulary,
            tracker,
            custom_columns,
            skip_hapax,
            lastingtales,
            studied_languages,
            reading_plan,
            analysis_overrides,
            hidden_recent,
            goal_history,
            custom_themes,
            reader_presets,
            catalogues,
            anki_config,
            anki_known,
            popup_settings,
            reader_prefs,
            reading_speeds,
            saved_words,
            comics,
            mascot_sound,
            column_layout,
            shortcuts,
            dict_manifest,
            tts_prefs,
            book_style_ratings,
            user_dict_overrides,
            app_appearance
        );
    }
    left_out
}

/// What was asked for, without anything that is not in the offer.
pub fn clean_picks(offers: &[Offer], picks: Vec<Choice>) -> Vec<Choice> {
    let by_id: BTreeMap<&str, &Offer> = offers.iter().map(|o| (o.id.as_str(), o)).collect();
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(picks.len());
    for mut pick in picks {
        let Some(offer) = by_id.get(pick.id.as_str()) else {
            continue;
        };
        pick.file &= offer.bytes.is_some();
        pick.place &= offer.place.is_some();
        pick.options &= offer.options.is_some();
        pick.shelf &= offer.shelf.is_some();
        pick.saved_items &= offer.saved_items.is_some();
        pick.analysis &= offer.analysis.is_some();
        if !pick.audio_files.is_empty() {
            let mut audio: BTreeSet<&str> =
                offer.audio_files.iter().map(|f| f.path.as_str()).collect();
            pick.audio_files.retain(|p| audio.remove(p.as_str()));
        }
        if pick.selected() && seen.insert(pick.id.clone()) {
            kept.push(pick);
        }
    }
    kept
}

/// What a receipt says about the things that were agreed on. It only counts
/// and marks: a wrong one must not undo a sync that is done.
pub fn clean_receipt(
    r: &mut Receipt,
    agreed: &[Choice],
    agreed_settings: SettingsChoice,
    agreed_sessions: usize,
) {
    fn only(ids: &mut Vec<String>, agreed: &[Choice], what: impl Fn(&Choice) -> bool) {
        let picks = agreed.iter().filter(|p| what(p));
        let mut open: BTreeSet<&str> = picks.map(|p| p.id.as_str()).collect();
        ids.retain(|id| open.remove(id.as_str()));
    }
    only(&mut r.stored, agreed, |p| p.file);
    only(&mut r.places, agreed, |p| p.place);
    only(&mut r.options, agreed, |p| p.options);
    only(&mut r.shelf, agreed, |p| p.shelf);
    only(&mut r.saved_items, agreed, |p| p.saved_items);
    r.settings = r.settings.and(agreed_settings);
    let at_most = |n: u32, max: usize| n.min(u32::try_from(max).unwrap_or(u32::MAX));
    r.sessions = at_most(r.sessions, agreed_sessions);
    r.audio_files = at_most(
        r.audio_files,
        agreed.iter().map(|p| p.audio_files.len()).sum(),
    );
    r.analyses = at_most(r.analyses, agreed.iter().filter(|p| p.analysis).count());
    r.assets = r.assets.min(20_000);
    r.errors.truncate(200_000);
}
