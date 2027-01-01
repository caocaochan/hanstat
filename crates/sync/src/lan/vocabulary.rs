//! Word marks, word lists, read books and lookups.

use super::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VocabWordStatus {
    #[default]
    Known,
    Unknown,
    Removed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabWordMark {
    pub status: VocabWordStatus,
    pub at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabularyListSync {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    #[serde(default)]
    pub words: Vec<String>,
    /// Stable list identifier so renames update in-place without duplication.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Unix milliseconds when this list's name/metadata was last modified (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
    /// word -> Unix ms when added to this list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_added: BTreeMap<String, u64>,
    /// word -> Unix ms when removed from this list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_removed: BTreeMap<String, u64>,
}

/// Per-language vocabulary bucket for non-Chinese/non-Korean languages (`"ja"`, `"en"`, `"de"`, `"fr"`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabLangSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marked: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_back: Vec<String>,
}

impl VocabLangSync {
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
            && self.marked.is_empty()
            && self.unknown.is_empty()
            && self.names.is_empty()
            && self.taken_back.is_empty()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct VocabularyConfig {
    #[serde(default)]
    pub hsk2025: Vec<u8>,
    #[serde(default)]
    pub hsk2021: Vec<u8>,
    #[serde(default)]
    pub hsk2: Vec<u8>,
    #[serde(default)]
    pub tocfl: Vec<u8>,
    #[serde(default)]
    pub korean_levels: Vec<u8>,
    #[serde(default)]
    pub marked_zh: Vec<String>,
    #[serde(default)]
    pub unknown_zh: Vec<String>,
    #[serde(default)]
    pub names_zh: Vec<String>,
    #[serde(default)]
    pub marked_ko: Vec<String>,
    #[serde(default)]
    pub unknown_ko: Vec<String>,
    #[serde(default)]
    pub names_ko: Vec<String>,
    /// Additional per-language vocabulary buckets keyed by BCP-47 tag (`"ja"`, `"en"`, `"de"`, `"fr"`).
    /// Chinese and Korean stay in the top-level fields above for backward compatibility with older peers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub langs: BTreeMap<String, VocabLangSync>,
    #[serde(default)]
    pub lists: Vec<VocabularyListSync>,
    /// Books marked read and the words each made known (desktop `known::ReadBook`).
    /// Merged by book id; the later mark wins. Unmarking stays local.
    #[serde(default)]
    pub read_books: Vec<ReadBookSync>,
    /// Derived words travel with the read marks, including marks for books
    /// no longer on the shelf. Absent on older peers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub across: BTreeMap<String, AcrossSync>,
    /// Words taken back from the books read. Merged as a union.
    #[serde(default)]
    pub taken_back_zh: Vec<String>,
    #[serde(default)]
    pub taken_back_ko: Vec<String>,
    /// Popup lookup counts. Merged per word: the larger count, the earliest first
    /// and the latest last lookup, so a repeated sync changes nothing.
    #[serde(default)]
    pub lookups: Vec<LookupSync>,
    /// Per-level LWW timestamps: key e.g. `"hsk2025:3"`, `"tocfl:2"`, `"ko:1"`, `"ja:5"`.
    /// Positive = enabled at `ts` ms; negative = unchecked at `-ts` ms.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub level_states: BTreeMap<String, i64>,
    /// Per-language word LWW states (`lang_tag -> word -> { status, at }`), enabling
    /// `Unknown -> Known` transitions and removals to propagate cleanly.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_states: BTreeMap<String, BTreeMap<String, VocabWordMark>>,
    /// Per-language name LWW states (`lang_tag -> name -> signed_ms`; >0 added, <0 removed).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_states: BTreeMap<String, BTreeMap<String, i64>>,
    /// Per-language taken-back LWW states (`lang_tag -> word -> signed_ms`; >0 taken back, <0 restored).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub taken_back_states: BTreeMap<String, BTreeMap<String, i64>>,
    /// Deleted vocabulary lists keyed by stable `id` or legacy `"<lang_tag>|<name>"` -> Unix ms.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted_lists: BTreeMap<String, u64>,
    /// Forgotten popup lookups keyed by [`lookup_key`] -> Unix ms when forgotten.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lookup_removed: BTreeMap<String, u64>,
}

/// One book marked read.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReadBookSync {
    /// The book's SHA-256 id.
    pub id: String,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    #[serde(default)]
    pub title: String,
    /// When it was marked read, Unix seconds.
    #[serde(default)]
    pub read: u64,
    #[serde(default)]
    pub percent: u8,
    #[serde(default)]
    pub min_count: u32,
    /// The words it made known, as its profile keys them, most frequent first.
    #[serde(default)]
    pub words: Vec<String>,
    /// Read, but none of its words count as known.
    #[serde(default)]
    pub no_words: bool,
    /// Reading dates given by hand, days since 1970-01-01.
    #[serde(default)]
    pub started: Option<i32>,
    #[serde(default)]
    pub finished: Option<i32>,
    /// Its Chinese characters when it was marked (0: not kept).
    #[serde(default)]
    pub han: u64,
}

/// How often a word was looked up in the popup.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct LookupSync {
    /// As the book wrote it, the last time.
    pub word: String,
    #[serde(default)]
    pub korean: bool,
    /// The language, from builds that know more than Chinese and Korean;
    /// `korean` is still written for older ones ([`Self::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    pub count: u32,
    /// Unix seconds.
    pub first: u64,
    pub last: u64,
    /// The book id, the last time.
    #[serde(default)]
    pub book: String,
}

/// The language of a synced record: its `lang`, or its `korean` flag from
/// an older build.
macro_rules! sync_lang {
    ($($t:ty),*) => {$(
        impl $t {
            pub fn lang(&self) -> Lang {
                self.lang.unwrap_or(Lang::from_korean(self.korean))
            }

            /// Sets both fields, for new and old builds.
            pub fn set_lang(&mut self, lang: Lang) {
                self.korean = lang.is_ko();
                self.lang = Some(lang);
            }
        }
    )*};
}

sync_lang!(VocabularyListSync, ReadBookSync, LookupSync, SyncSession);

/// Zero profiles denotes an existing installation whose stored result
/// predates provenance tracking. Never infer completeness from file existence.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(default)]
pub struct AcrossMeta {
    pub profiles: usize,
    pub min_count: u32,
    pub fold: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AcrossSync {
    #[serde(flatten)]
    pub meta: AcrossMeta,
    pub words: Vec<String>,
}

impl AcrossSync {
    /// Prefer a complete calculation. When upgrading two old installations
    /// neither has a profile count, so recover the richer stored result.
    /// Final ties are independent of which device initiates the transfer.
    pub fn prefers(&self, other: &Self, active: usize) -> bool {
        let rank = |s: &Self| {
            (
                (s.meta.profiles == active && active >= 2)
                    || (s.meta.min_count == 0 && !s.words.is_empty()),
                s.words.len(),
                s.meta.profiles,
            )
        };
        (rank(self), &self.words, self.meta) > (rank(other), &other.words, other.meta)
    }

    /// An ordinary cache refresh must not replace a synced result with a
    /// calculation over fewer books. Callers discard the previous result
    /// when a selection changes or a book is unmarked.
    pub fn refresh(self, previous: Self, active: usize) -> Self {
        if active < 2 {
            return Self::default();
        }
        // A receiving device can have different local preferences while
        // settings sync is off or still in flight. Only apply a new rule to
        // unchanged selections once all its input profiles are available.
        if self.meta.profiles == active
            && previous.meta.min_count != 0
            && (self.meta.min_count != previous.meta.min_count
                || self.meta.fold != previous.meta.fold)
        {
            return self;
        }
        if previous.prefers(&self, active) {
            previous
        } else {
            self
        }
    }
}

/// The enclosing read_books is the basis of each snapshot. Dates, title and
/// order do not affect it. Reject results based on a superseded selection.
fn merge_reading(local: &mut VocabularyConfig, incoming: &VocabularyConfig) -> bool {
    if local.across.is_empty() && incoming.across.is_empty() {
        return ReadBookSync::merge(&mut local.read_books, &incoming.read_books);
    }
    let before = std::mem::take(&mut local.read_books);
    let mut books = before.clone();
    let changed = ReadBookSync::merge(&mut books, &incoming.read_books);
    let mut merged = BTreeMap::new();
    let by_id: BTreeMap<_, _> = books.iter().map(|b| (&b.id, b)).collect();
    for lang in Lang::ALL {
        let tag = lang.tag();
        let active = books
            .iter()
            .filter(|b| b.lang() == lang && !b.no_words)
            .count();
        if active < 2 {
            continue;
        }
        let compatible = |source: &[ReadBookSync]| {
            let mut n = 0;
            for b in source.iter().filter(|b| b.lang() == lang && !b.no_words) {
                let next = by_id.get(&b.id)?;
                if next.lang() != lang
                    || next.no_words
                    || next.percent != b.percent
                    || next.min_count != b.min_count
                    || next.words != b.words
                {
                    return None;
                }
                n += 1;
            }
            (n >= 2).then_some(n)
        };
        let a = local
            .across
            .get(tag)
            .and_then(|s| Some((s, compatible(&before)?)));
        let b = incoming
            .across
            .get(tag)
            .and_then(|s| Some((s, compatible(&incoming.read_books)?)));
        let winner = match (a, b) {
            // Different books finished offline. Neither side knows the full
            // selection yet. Extra books cannot undo previous meetings.
            (Some((a, n)), Some((b, m)))
                if n < active
                    && m < active
                    && a.meta.min_count == b.meta.min_count
                    && a.meta.fold == b.meta.fold =>
            {
                let words = a
                    .words
                    .iter()
                    .chain(&b.words)
                    .cloned()
                    .collect::<BTreeSet<_>>();
                merged.insert(
                    tag.to_owned(),
                    AcrossSync {
                        words: words.into_iter().collect(),
                        meta: a.meta.max(b.meta),
                    },
                );
                continue;
            }
            (Some((a, _)), Some((b, _))) if b.prefers(a, active) => b,
            (Some((a, _)), _) => a,
            (None, Some((b, _))) => b,
            _ => continue,
        };
        merged.insert(tag.to_owned(), winner.clone());
    }
    local.read_books = books;
    let across_changed = local.across != merged;
    local.across = merged;
    changed || across_changed
}

impl ReadBookSync {
    /// Old shelf-only flags carried the receiver's current time. Even those
    /// must yield to real marks. Break same-second ties in both directions
    /// identically, preferring a selection over a legacy empty placeholder.
    fn priority(&self) -> impl Ord + '_ {
        let placeholder =
            self.no_words && self.percent == 0 && self.min_count == 0 && self.words.is_empty();
        (
            !placeholder,
            self.read,
            !self.no_words,
            self.percent,
            self.min_count,
            self.lang(),
            &self.words,
            &self.title,
            self.started,
            self.finished,
            self.han,
        )
    }

    /// Merges `incoming` into `local` by book id: a book not here is added; for one marked
    /// on both, the later mark wins, keeping the other's reading dates if it has none.
    pub fn merge(local: &mut Vec<ReadBookSync>, incoming: &[ReadBookSync]) -> bool {
        let mut changed = false;
        for b in incoming.iter().filter(|b| !b.id.is_empty()) {
            match local.iter_mut().find(|l| l.id == b.id) {
                None => {
                    local.push(b.clone());
                    changed = true;
                }
                Some(l) => {
                    let take = b.priority() > l.priority();
                    if !take
                        && (l.started.is_some()
                            || l.finished.is_some()
                            || (b.started.is_none() && b.finished.is_none()))
                        && (l.han != 0 || b.han == 0)
                    {
                        continue;
                    }
                    let mut next = if take { b.clone() } else { l.clone() };
                    let other = if take { &*l } else { b };
                    if next.started.is_none() && next.finished.is_none() {
                        next.started = other.started;
                        next.finished = other.finished;
                    }
                    if next.han == 0 {
                        next.han = other.han;
                    }
                    if *l != next {
                        *l = next;
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

/// Canonical lookup map key for `(word, lang)`: Chinese folds T→S, other
/// languages carry a `\0<lang_tag>:` prefix.
pub fn lookup_key(word: &str, lang: Lang) -> String {
    let w = word.trim();
    if w.is_empty() {
        return String::new();
    }
    match lang {
        Lang::Zh => hanstat_reading_core::script::fold_t2s(w),
        _ => format!("\0{}:{w}", lang.tag()),
    }
}

/// Language of a key produced by [`lookup_key`].
pub fn lookup_key_lang(key: &str) -> Lang {
    key.strip_prefix('\0')
        .and_then(|k| k.split_once(':'))
        .and_then(|(tag, _)| Lang::from_code(tag))
        .unwrap_or(Lang::Zh)
}

impl LookupSync {
    /// Canonical deduplication key for this lookup record.
    pub fn key(&self) -> String {
        lookup_key(&self.word, self.lang())
    }

    /// The merged record of two counts of the same word: idempotent and order-free.
    pub fn merged(&self, other: &LookupSync) -> LookupSync {
        let newer = if other.last > self.last { other } else { self };
        let lang = self.lang.or(other.lang);
        LookupSync {
            word: newer.word.clone(),
            korean: lang.map_or(self.korean, Lang::is_ko),
            lang,
            count: self.count.max(other.count),
            first: match (self.first, other.first) {
                (0, b) => b,
                (a, 0) => a,
                (a, b) => a.min(b),
            },
            last: self.last.max(other.last),
            book: newer.book.clone(),
        }
    }
}

/// Merge `incoming` lookup records into `local` idempotently by [`LookupSync::key`].
/// Returns the number of records inserted or updated.
pub fn merge_lookups(local: &mut Vec<LookupSync>, incoming: &[LookupSync]) -> usize {
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for (i, item) in local.iter().enumerate() {
        let k = item.key();
        if !k.is_empty() {
            index.entry(k).or_insert(i);
        }
    }
    let mut changed = 0usize;
    for inc in incoming {
        if inc.count == 0 {
            continue;
        }
        let k = inc.key();
        if k.is_empty() {
            continue;
        }
        if let Some(&pos) = index.get(&k) {
            let next = local[pos].merged(inc);
            if next != local[pos] {
                local[pos] = next;
                changed += 1;
            }
        } else {
            let pos = local.len();
            local.push(inc.clone());
            index.insert(k, pos);
            changed += 1;
        }
    }
    changed
}

impl VocabularyConfig {
    pub fn any(&self) -> bool {
        !self.hsk2025.is_empty()
            || !self.hsk2021.is_empty()
            || !self.hsk2.is_empty()
            || !self.tocfl.is_empty()
            || !self.korean_levels.is_empty()
            || !self.marked_zh.is_empty()
            || !self.unknown_zh.is_empty()
            || !self.names_zh.is_empty()
            || !self.marked_ko.is_empty()
            || !self.unknown_ko.is_empty()
            || !self.names_ko.is_empty()
            || self.langs.values().any(|l| !l.is_empty())
            || !self.lists.is_empty()
            || !self.read_books.is_empty()
            || !self.taken_back_zh.is_empty()
            || !self.taken_back_ko.is_empty()
            || !self.lookups.is_empty()
            || !self.level_states.is_empty()
            || !self.word_states.is_empty()
            || !self.name_states.is_empty()
            || !self.taken_back_states.is_empty()
            || !self.deleted_lists.is_empty()
            || !self.lookup_removed.is_empty()
    }

    /// Merge `incoming` vocabulary sets, imported word lists, read books,
    /// taken-back words, lookups, and LWW removal tombstones into `self`.
    /// Falls back cleanly to additive union for legacy peers that omit timestamps.
    /// Returns `true` if anything changed.
    pub fn merge(&mut self, incoming: &Self) -> bool {
        fn union_u8(dst: &mut Vec<u8>, src: &[u8]) -> bool {
            let mut changed = false;
            for &v in src {
                if !dst.contains(&v) {
                    dst.push(v);
                    changed = true;
                }
            }
            if changed {
                dst.sort_unstable();
            }
            changed
        }
        fn union_str(dst: &mut Vec<String>, src: &[String]) -> bool {
            let mut seen: BTreeSet<String> = dst.iter().cloned().collect();
            let mut changed = false;
            for w in src {
                let t = w.trim();
                if !t.is_empty() && seen.insert(t.to_owned()) {
                    dst.push(t.to_owned());
                    changed = true;
                }
            }
            changed
        }
        fn merge_signed_map(dst: &mut BTreeMap<String, i64>, src: &BTreeMap<String, i64>) -> bool {
            let mut changed = false;
            for (k, &v) in src {
                if k.trim().is_empty() || v == 0 {
                    continue;
                }
                let entry = dst.entry(k.clone()).or_insert(0);
                if (v.unsigned_abs(), std::cmp::Reverse(v))
                    > (entry.unsigned_abs(), std::cmp::Reverse(*entry))
                {
                    *entry = v;
                    changed = true;
                }
            }
            changed
        }
        fn apply_level_states(
            dst: &mut Vec<u8>,
            prefix: &str,
            states: &BTreeMap<String, i64>,
        ) -> bool {
            let mut changed = false;
            let pfx = format!("{prefix}:");
            for (k, &ts) in states {
                let Some(rest) = k.strip_prefix(&pfx) else {
                    continue;
                };
                let Ok(lvl) = rest.parse::<u8>() else {
                    continue;
                };
                if ts > 0 {
                    if !dst.contains(&lvl) {
                        dst.push(lvl);
                        dst.sort_unstable();
                        changed = true;
                    }
                } else if ts < 0 {
                    let before = dst.len();
                    dst.retain(|&x| x != lvl);
                    if dst.len() != before {
                        changed = true;
                    }
                }
            }
            changed
        }
        fn apply_word_states(
            marked: &mut Vec<String>,
            unknown: &mut Vec<String>,
            states: Option<&BTreeMap<String, VocabWordMark>>,
        ) -> bool {
            let mut changed = false;
            let mut marked_set: BTreeSet<String> = marked.iter().cloned().collect();
            let mut unknown_set: BTreeSet<String> = unknown.iter().cloned().collect();
            if let Some(map) = states {
                for (word, mark) in map {
                    let w = word.trim();
                    if w.is_empty() || mark.at == 0 {
                        continue;
                    }
                    match mark.status {
                        VocabWordStatus::Known => {
                            if marked_set.insert(w.to_owned()) {
                                marked.push(w.to_owned());
                                changed = true;
                            }
                            if unknown_set.remove(w) {
                                unknown.retain(|x| x != w);
                                changed = true;
                            }
                        }
                        VocabWordStatus::Unknown => {
                            if unknown_set.insert(w.to_owned()) {
                                unknown.push(w.to_owned());
                                changed = true;
                            }
                            if marked_set.remove(w) {
                                marked.retain(|x| x != w);
                                changed = true;
                            }
                        }
                        VocabWordStatus::Removed => {
                            if marked_set.remove(w) {
                                marked.retain(|x| x != w);
                                changed = true;
                            }
                            if unknown_set.remove(w) {
                                unknown.retain(|x| x != w);
                                changed = true;
                            }
                        }
                    }
                }
            }
            // Legacy words without an explicit word_state keep the historical
            // invariant that unknown beats marked.
            let before = marked.len();
            marked.retain(|w| {
                let has_known_state = states
                    .and_then(|m| m.get(w))
                    .is_some_and(|mark| mark.at > 0 && mark.status == VocabWordStatus::Known);
                has_known_state || !unknown_set.contains(w)
            });
            if marked.len() != before {
                changed = true;
            }
            changed
        }
        fn apply_signed_str_states(
            dst: &mut Vec<String>,
            states: Option<&BTreeMap<String, i64>>,
        ) -> bool {
            let Some(map) = states else {
                return false;
            };
            let mut changed = false;
            let mut set: BTreeSet<String> = dst.iter().cloned().collect();
            for (word, &ts) in map {
                let w = word.trim();
                if w.is_empty() || ts == 0 {
                    continue;
                }
                if ts > 0 {
                    if set.insert(w.to_owned()) {
                        dst.push(w.to_owned());
                        changed = true;
                    }
                } else if set.remove(w) {
                    dst.retain(|x| x != w);
                    changed = true;
                }
            }
            changed
        }

        let mut changed = false;

        // 1. Merge LWW state maps first so they govern reconciliation below.
        changed |= merge_signed_map(&mut self.level_states, &incoming.level_states);
        for (lang_tag, inc_map) in &incoming.word_states {
            let target = self.word_states.entry(lang_tag.clone()).or_default();
            for (word, &mark) in inc_map {
                let w = word.trim();
                if w.is_empty() || mark.at == 0 {
                    continue;
                }
                match target.get_mut(w) {
                    Some(cur) if (mark.at, mark.status as u8) > (cur.at, cur.status as u8) => {
                        *cur = mark;
                        changed = true;
                    }
                    None => {
                        target.insert(w.to_owned(), mark);
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        for (lang_tag, inc_map) in &incoming.name_states {
            let target = self.name_states.entry(lang_tag.clone()).or_default();
            changed |= merge_signed_map(target, inc_map);
        }
        for (lang_tag, inc_map) in &incoming.taken_back_states {
            let target = self.taken_back_states.entry(lang_tag.clone()).or_default();
            changed |= merge_signed_map(target, inc_map);
        }
        for (k, &ts) in &incoming.deleted_lists {
            if k.trim().is_empty() || ts == 0 {
                continue;
            }
            let entry = self.deleted_lists.entry(k.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }
        for (k, &ts) in &incoming.lookup_removed {
            if k.is_empty() || ts == 0 {
                continue;
            }
            let entry = self.lookup_removed.entry(k.clone()).or_insert(0);
            if ts > *entry {
                *entry = ts;
                changed = true;
            }
        }

        // 2. Union legacy level vectors, then apply LWW level_states.
        changed |= union_u8(&mut self.hsk2025, &incoming.hsk2025);
        changed |= union_u8(&mut self.hsk2021, &incoming.hsk2021);
        changed |= union_u8(&mut self.hsk2, &incoming.hsk2);
        changed |= union_u8(&mut self.tocfl, &incoming.tocfl);
        changed |= union_u8(&mut self.korean_levels, &incoming.korean_levels);
        changed |= apply_level_states(&mut self.hsk2025, "hsk2025", &self.level_states);
        changed |= apply_level_states(&mut self.hsk2021, "hsk2021", &self.level_states);
        changed |= apply_level_states(&mut self.hsk2, "hsk2", &self.level_states);
        changed |= apply_level_states(&mut self.tocfl, "tocfl", &self.level_states);
        changed |= apply_level_states(&mut self.korean_levels, "ko", &self.level_states);

        // 3. Union legacy word/name/taken_back vectors, then reconcile with LWW states.
        changed |= union_str(&mut self.unknown_zh, &incoming.unknown_zh);
        changed |= union_str(&mut self.marked_zh, &incoming.marked_zh);
        changed |= apply_word_states(
            &mut self.marked_zh,
            &mut self.unknown_zh,
            self.word_states.get("zh"),
        );
        changed |= union_str(&mut self.names_zh, &incoming.names_zh);
        changed |= apply_signed_str_states(&mut self.names_zh, self.name_states.get("zh"));

        changed |= union_str(&mut self.unknown_ko, &incoming.unknown_ko);
        changed |= union_str(&mut self.marked_ko, &incoming.marked_ko);
        changed |= apply_word_states(
            &mut self.marked_ko,
            &mut self.unknown_ko,
            self.word_states.get("ko"),
        );
        changed |= union_str(&mut self.names_ko, &incoming.names_ko);
        changed |= apply_signed_str_states(&mut self.names_ko, self.name_states.get("ko"));

        changed |= union_str(&mut self.taken_back_zh, &incoming.taken_back_zh);
        changed |=
            apply_signed_str_states(&mut self.taken_back_zh, self.taken_back_states.get("zh"));
        changed |= union_str(&mut self.taken_back_ko, &incoming.taken_back_ko);
        changed |=
            apply_signed_str_states(&mut self.taken_back_ko, self.taken_back_states.get("ko"));

        // Non-zh/ko languages: iterate over both incoming.langs and any language present in LWW maps.
        let mut extra_tags: BTreeSet<String> = BTreeSet::new();
        for tag in incoming.langs.keys().chain(self.langs.keys()) {
            if let Some(l) = Lang::from_code(tag).filter(|l| !l.is_zh() && !l.is_ko()) {
                extra_tags.insert(l.tag().to_owned());
            }
        }
        for tag in self
            .word_states
            .keys()
            .chain(self.name_states.keys())
            .chain(self.taken_back_states.keys())
        {
            if let Some(l) = Lang::from_code(tag).filter(|l| !l.is_zh() && !l.is_ko()) {
                extra_tags.insert(l.tag().to_owned());
            }
        }
        for tag in extra_tags {
            let inc_bucket = incoming.langs.get(&tag);
            let has_states = self.word_states.contains_key(&tag)
                || self.name_states.contains_key(&tag)
                || self.taken_back_states.contains_key(&tag)
                || self
                    .level_states
                    .keys()
                    .any(|k| k.starts_with(&format!("{tag}:")));
            if inc_bucket.is_none_or(VocabLangSync::is_empty)
                && !self.langs.contains_key(&tag)
                && !has_states
            {
                continue;
            }
            let entry = self.langs.entry(tag.clone()).or_default();
            if let Some(inc) = inc_bucket {
                changed |= union_u8(&mut entry.levels, &inc.levels);
                changed |= union_str(&mut entry.unknown, &inc.unknown);
                changed |= union_str(&mut entry.marked, &inc.marked);
                changed |= union_str(&mut entry.names, &inc.names);
                changed |= union_str(&mut entry.taken_back, &inc.taken_back);
            }
            changed |= apply_level_states(&mut entry.levels, &tag, &self.level_states);
            changed |= apply_word_states(
                &mut entry.marked,
                &mut entry.unknown,
                self.word_states.get(&tag),
            );
            changed |= apply_signed_str_states(&mut entry.names, self.name_states.get(&tag));
            changed |=
                apply_signed_str_states(&mut entry.taken_back, self.taken_back_states.get(&tag));
        }
        // Keep empty buckets until the adapter has applied the last removal.

        // 4. Merge vocabulary lists (matching by stable `id` first so renames don't duplicate,
        //    applying `deleted_lists` and per-list `word_removed`).
        let is_list_deleted = |list: &VocabularyListSync, del: &BTreeMap<String, u64>| -> bool {
            let legacy_key = format!("{}|{}", list.lang().tag(), list.name.trim());
            let by_id = !list.id.is_empty()
                && del
                    .get(&list.id)
                    .copied()
                    .is_some_and(|ts| ts > 0 && ts >= list.updated_at);
            let android_key = format!("{}:{}", list.lang().tag(), list.name.trim());
            let by_name = [legacy_key, android_key].iter().any(|key| {
                del.get(key)
                    .is_some_and(|&ts| ts > 0 && ts >= list.updated_at)
            });
            by_id || by_name
        };

        let before_lists = self.lists.len();
        self.lists
            .retain(|l| !is_list_deleted(l, &self.deleted_lists));
        if self.lists.len() != before_lists {
            changed = true;
        }

        for list in &incoming.lists {
            if is_list_deleted(list, &self.deleted_lists) {
                continue;
            }
            let inc_lang = list.lang();
            let existing = if !list.id.is_empty() {
                self.lists
                    .iter_mut()
                    .find(|l| !l.id.is_empty() && l.id == list.id)
            } else {
                None
            };
            let existing = match existing {
                Some(e) => Some(e),
                None => self
                    .lists
                    .iter_mut()
                    .find(|l| l.name == list.name && l.lang() == inc_lang),
            };
            if let Some(existing) = existing {
                if existing.lang.is_none() && list.lang.is_some() {
                    existing.set_lang(inc_lang);
                    changed = true;
                }
                if existing.id.is_empty() && !list.id.is_empty() {
                    existing.id = list.id.clone();
                    changed = true;
                }
                if list.enabled.is_some()
                    && (existing.enabled.is_none()
                        || list.updated_at > existing.updated_at
                        || (list.updated_at == existing.updated_at
                            && list.enabled < existing.enabled))
                    && list.enabled != existing.enabled
                {
                    existing.enabled = list.enabled;
                    changed = true;
                }
                if (list.updated_at, &list.name) > (existing.updated_at, &existing.name) {
                    if existing.name != list.name {
                        existing.name = list.name.clone();
                    }
                    existing.updated_at = list.updated_at;
                    changed = true;
                }
                for (w, &ts) in &list.word_added {
                    let e = existing.word_added.entry(w.clone()).or_insert(0);
                    if ts > *e {
                        *e = ts;
                        changed = true;
                    }
                }
                for (w, &ts) in &list.word_removed {
                    let e = existing.word_removed.entry(w.clone()).or_insert(0);
                    if ts > *e {
                        *e = ts;
                        changed = true;
                    }
                }
                changed |= union_str(&mut existing.words, &list.words);
                let before_w = existing.words.len();
                existing.words.retain(|w| {
                    let rem = existing.word_removed.get(w).copied().unwrap_or(0);
                    let add = existing.word_added.get(w).copied().unwrap_or(0);
                    !(rem > 0 && rem >= add)
                });
                if existing.words.len() != before_w {
                    changed = true;
                }
            } else {
                let mut words = Vec::new();
                union_str(&mut words, &list.words);
                words.retain(|w| {
                    let rem = list.word_removed.get(w).copied().unwrap_or(0);
                    let add = list.word_added.get(w).copied().unwrap_or(0);
                    !(rem > 0 && rem >= add)
                });
                self.lists.push(VocabularyListSync {
                    enabled: list.enabled,
                    lang: list.lang.or(Some(inc_lang)),
                    name: list.name.clone(),
                    korean: inc_lang.is_ko(),
                    words,
                    id: list.id.clone(),
                    updated_at: list.updated_at,
                    word_added: list.word_added.clone(),
                    word_removed: list.word_removed.clone(),
                });
                changed = true;
            }
        }

        // 5. Merge read books and lookups (respecting lookup_removed tombstones).
        if merge_reading(self, incoming) {
            changed = true;
        }
        let lookup_is_removed = |l: &LookupSync, removed: &BTreeMap<String, u64>| -> bool {
            let k = l.key();
            removed
                .get(&k)
                .copied()
                .is_some_and(|rem_ms| rem_ms > 0 && rem_ms >= l.last.saturating_mul(1000))
        };
        if !self.lookup_removed.is_empty() {
            let before = self.lookups.len();
            self.lookups
                .retain(|l| !lookup_is_removed(l, &self.lookup_removed));
            if self.lookups.len() != before {
                changed = true;
            }
        }
        let surviving_incoming: Vec<LookupSync> = incoming
            .lookups
            .iter()
            .filter(|l| !lookup_is_removed(l, &self.lookup_removed))
            .cloned()
            .collect();
        if merge_lookups(&mut self.lookups, &surviving_incoming) > 0 {
            changed = true;
        }
        changed
    }
}
