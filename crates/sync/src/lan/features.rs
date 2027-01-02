//! The synced data of single features.

use super::*;

// A clock can collide across devices or during two edits in one millisecond.
// Break ties on the portable payload, never on which peer happened to receive it.
fn wins<T: Serialize + Eq>(at: u64, next: &T, previous: u64, current: &T) -> bool {
    at > previous
        || (at == previous
            && next != current
            && serde_json::to_vec(next).ok() > serde_json::to_vec(current).ok())
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LastingTalesLinkSync {
    pub media_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey_id: Option<String>,
    pub title: String,
    /// `"book"` or `"web_novel"`.
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_posted_progress: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_total: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_chapter_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_chapter_count: Option<u32>,
    pub chapter_offset: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_suggestion_id: Option<String>,
    /// Unix milliseconds when this link was last modified.
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LastingTalesSync {
    /// Book SHA-256 id -> LastingTales link state.
    pub links: BTreeMap<String, LastingTalesLinkSync>,
    /// Tombstones: book SHA-256 id -> Unix ms when unlinked.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, u64>,
    /// `"manual"`, `"on_book_close"`, or `"on_chapter_finish"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_journeys_on_start: Option<bool>,
    #[serde(default)]
    pub settings_updated_at: u64,
}

impl LastingTalesSync {
    pub fn any(&self) -> bool {
        !self.links.is_empty()
            || !self.removed.is_empty()
            || self.post_mode.is_some()
            || self.fetch_journeys_on_start.is_some()
    }

    /// Merge `incoming` LastingTales links, unlink tombstones, and sync settings
    /// into `self` (LWW by `updated_at`, preserving the higher
    /// `last_posted_progress` on identical journeys). Returns `true` if anything
    /// changed.
    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, &del_ts) in &incoming.removed {
            if !is_book_id(book_id) {
                continue;
            }
            let prev_del = self.removed.get(book_id).copied().unwrap_or(0);
            if del_ts > prev_del {
                self.removed.insert(book_id.clone(), del_ts);
                changed = true;
            }
            if let Some(local) = self.links.get(book_id)
                && local.updated_at <= del_ts
            {
                self.links.remove(book_id);
                changed = true;
            }
        }
        for (book_id, inc) in &incoming.links {
            if !is_book_id(book_id) {
                continue;
            }
            if let Some(&del_ts) = self.removed.get(book_id)
                && del_ts >= inc.updated_at
            {
                continue;
            }
            match self.links.get_mut(book_id) {
                None => {
                    self.links.insert(book_id.clone(), inc.clone());
                    changed = true;
                }
                Some(local) => {
                    let same_journey =
                        local.journey_id.is_some() && local.journey_id == inc.journey_id;
                    let max_progress = match (local.last_posted_progress, inc.last_posted_progress)
                    {
                        (Some(a), Some(b)) if same_journey => Some(a.max(b)),
                        (Some(a), None) if same_journey => Some(a),
                        (None, Some(b)) => Some(b),
                        (_, b) => b,
                    };
                    let adopt_incoming = inc.updated_at > local.updated_at
                        || (inc.updated_at == local.updated_at
                            && ((inc.journey_id.is_some() && local.journey_id.is_none())
                                || (inc.journey_id.is_some() == local.journey_id.is_some()
                                    && wins(inc.updated_at, inc, local.updated_at, local))));
                    if adopt_incoming {
                        let mut next = inc.clone();
                        if same_journey {
                            next.last_posted_progress = max_progress;
                        }
                        if *local != next {
                            *local = next;
                            changed = true;
                        }
                    } else if same_journey && local.last_posted_progress != max_progress {
                        local.last_posted_progress = max_progress;
                        changed = true;
                    }
                }
            }
        }
        if incoming.settings_updated_at > self.settings_updated_at {
            changed = true;
            if incoming.post_mode.is_some() && incoming.post_mode != self.post_mode {
                self.post_mode = incoming.post_mode.clone();
                changed = true;
            }
            if incoming.fetch_journeys_on_start.is_some()
                && incoming.fetch_journeys_on_start != self.fetch_journeys_on_start
            {
                self.fetch_journeys_on_start = incoming.fetch_journeys_on_start;
                changed = true;
            }
            self.settings_updated_at = incoming.settings_updated_at;
        } else {
            // Older or untimestamped snapshot: fill missing fields individually
            // without ever overwriting an already-set newer field.
            if incoming.post_mode.is_some()
                && (self.post_mode.is_none()
                    || (incoming.settings_updated_at == self.settings_updated_at
                        && incoming.post_mode > self.post_mode))
            {
                self.post_mode = incoming.post_mode.clone();
                changed = true;
            }
            if incoming.fetch_journeys_on_start.is_some()
                && (self.fetch_journeys_on_start.is_none()
                    || (incoming.settings_updated_at == self.settings_updated_at
                        && incoming.fetch_journeys_on_start > self.fetch_journeys_on_start))
            {
                self.fetch_journeys_on_start = incoming.fetch_journeys_on_start;
                changed = true;
            }
        }
        changed
    }
}

/// Form-factor-scoped reader layout settings (`font_size`, `margins`, `spread`,
/// line/paragraph spacing, continuous scroll) so desktop, mobile, and e-reader
/// devices don't clobber each other's screen-appropriate typography.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "FormFactorLayoutWire", into = "FormFactorLayoutWire")]
pub struct FormFactorLayoutSettings {
    pub font_size: u16,
    pub margins_hundredths: u16,
    pub spread: bool,
    pub line_spacing_hundredths: u16,
    pub paragraph_spacing_hundredths: Option<u16>,
    pub continuous_scroll: bool,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct FormFactorLayoutWire {
    font_size: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_size: Option<u16>,
    margins_hundredths: u16,
    spread: bool,
    line_spacing_hundredths: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    paragraph_spacing_hundredths: Option<u16>,
    continuous_scroll: bool,
}

impl From<FormFactorLayoutWire> for FormFactorLayoutSettings {
    fn from(w: FormFactorLayoutWire) -> Self {
        Self {
            font_size: w.text_size.unwrap_or(w.font_size),
            margins_hundredths: w.margins_hundredths,
            spread: w.spread,
            line_spacing_hundredths: w.line_spacing_hundredths,
            paragraph_spacing_hundredths: w.paragraph_spacing_hundredths,
            continuous_scroll: w.continuous_scroll,
        }
    }
}

impl From<FormFactorLayoutSettings> for FormFactorLayoutWire {
    fn from(l: FormFactorLayoutSettings) -> Self {
        let (font_size, text_size) = super::text_size_to_wire(l.font_size);
        Self {
            font_size,
            text_size,
            margins_hundredths: l.margins_hundredths,
            spread: l.spread,
            line_spacing_hundredths: l.line_spacing_hundredths,
            paragraph_spacing_hundredths: l.paragraph_spacing_hundredths,
            continuous_scroll: l.continuous_scroll,
        }
    }
}

/// Timestamped boolean mark for per-book toggles (excluded from Reading Path, hidden from Recent).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct BookBoolMark {
    pub value: bool,
    pub at: u64,
}

/// Timestamped manual order rank for Reading Path.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ManualOrderMark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    pub at: u64,
}

/// When the order of a language was last set, and from which recently learned
/// words. Zero days: by hand, or cleared.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReinforceMark {
    pub days: u32,
    pub floor: u8,
    pub at: u64,
}

/// Synced Reading Path plan settings, exclusions, and manual book ordering.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReadingPlanSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub objective: String,
    pub fixed_books: u32,
    pub target_pct_tenths: u16,
    pub learn_words: u32,
    pub incidental: bool,
    pub lookahead: u32,
    pub read_percent: u8,
    pub read_min_count: u32,
    pub keep_series: bool,
    pub duchinese_out: bool,
    /// "nothing", "articles" or "all"; `duchinese_out` is for older versions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duchinese_out_mode: String,
    /// The numbers are what was set, zeros too, and `lookahead` is in tenths.
    /// Without it a zero may only mean that the device doesn't know.
    #[serde(default, skip_serializing_if = "is_false")]
    pub exact: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub settings_updated_at: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub excluded: BTreeMap<String, BookBoolMark>,
    /// Language-scoped excluded books (`lang tag` -> `book_id` -> `BookBoolMark`).
    /// Supersedes legacy flat `excluded` so JA/KO/EU exclusions never collide with ZH.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub excluded_by_lang: BTreeMap<String, BTreeMap<String, BookBoolMark>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub manual_order: BTreeMap<String, ManualOrderMark>,
    /// By language tag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reinforce: BTreeMap<String, ReinforceMark>,
}

impl ReadingPlanSync {
    pub fn any(&self) -> bool {
        self.settings_updated_at > 0
            || !self.mode.is_empty()
            || !self.excluded.is_empty()
            || !self.excluded_by_lang.is_empty()
            || !self.manual_order.is_empty()
            || !self.reinforce.is_empty()
    }

    /// The order this device uses for `lang`, set at `mark.at`. Books of the
    /// language that it leaves out lose their place. Later marks stay.
    pub fn set_order(
        &mut self,
        lang: &str,
        order: &[String],
        mark: ReinforceMark,
        lang_of: impl Fn(&str) -> Option<String>,
    ) {
        let at = mark.at;
        for (id, m) in &mut self.manual_order {
            if m.at < at && !order.contains(id) && lang_of(id).as_deref() == Some(lang) {
                *m = ManualOrderMark { rank: None, at }
            }
        }
        for (i, id) in order.iter().filter(|id| is_book_id(id)).enumerate() {
            let m = self.manual_order.entry(id.clone()).or_default();
            if m.at < at {
                *m = ManualOrderMark {
                    rank: Some(i as u32),
                    at,
                }
            }
        }
        let r = self.reinforce.entry(lang.to_owned()).or_default();
        if r.at < at {
            *r = mark
        }
    }

    /// The newest order of `lang`, or `None` if no device ever set one.
    pub fn order(
        &self,
        lang: &str,
        lang_of: impl Fn(&str) -> Option<String>,
    ) -> Option<(Vec<String>, ReinforceMark)> {
        let mine = self
            .manual_order
            .iter()
            .filter(|(id, _)| lang_of(id).as_deref() == Some(lang))
            .collect::<Vec<_>>();
        let at = mine.iter().map(|(_, m)| m.at).max()?;
        let mut v = mine
            .iter()
            .filter_map(|(id, m)| Some((m.rank?, *id)))
            .collect::<Vec<_>>();
        v.sort_unstable();
        let mark = self.reinforce.get(lang).copied().filter(|m| m.at >= at);
        Some((
            v.into_iter().map(|(_, id)| id.clone()).collect(),
            mark.unwrap_or(ReinforceMark {
                at,
                ..Default::default()
            }),
        ))
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (lang, &mark) in &incoming.reinforce {
            if hanstat_reading_core::lang::Lang::from_code(lang).is_some()
                && mark.at > 0
                && self
                    .reinforce
                    .get(lang)
                    .is_none_or(|m| wins(mark.at, &mark, m.at, m))
            {
                self.reinforce.insert(lang.clone(), mark);
                changed = true
            }
        }
        let settings = |p: &Self| {
            (
                p.mode.clone(),
                p.objective.clone(),
                p.fixed_books,
                p.target_pct_tenths,
                p.learn_words,
                p.incidental,
                p.lookahead,
                p.read_percent,
                p.read_min_count,
                p.keep_series,
                p.duchinese_out,
                // Last: an older version may have passed the rest on without these.
                (p.exact, p.duchinese_out_mode.clone()),
            )
        };
        let should_take = incoming.settings_updated_at > self.settings_updated_at
            || (incoming.settings_updated_at == self.settings_updated_at
                && !incoming.mode.is_empty()
                && settings(incoming) > settings(self));
        if should_take
            && (self.mode != incoming.mode
                || self.objective != incoming.objective
                || self.fixed_books != incoming.fixed_books
                || self.target_pct_tenths != incoming.target_pct_tenths
                || self.learn_words != incoming.learn_words
                || self.incidental != incoming.incidental
                || self.lookahead != incoming.lookahead
                || self.read_percent != incoming.read_percent
                || self.read_min_count != incoming.read_min_count
                || self.keep_series != incoming.keep_series
                || self.duchinese_out != incoming.duchinese_out
                || self.duchinese_out_mode != incoming.duchinese_out_mode
                || self.exact != incoming.exact
                || self.settings_updated_at != incoming.settings_updated_at)
        {
            self.mode = incoming.mode.clone();
            self.objective = incoming.objective.clone();
            self.fixed_books = incoming.fixed_books;
            self.target_pct_tenths = incoming.target_pct_tenths;
            self.learn_words = incoming.learn_words;
            self.incidental = incoming.incidental;
            self.lookahead = incoming.lookahead;
            self.read_percent = incoming.read_percent;
            self.read_min_count = incoming.read_min_count;
            self.keep_series = incoming.keep_series;
            self.duchinese_out = incoming.duchinese_out;
            self.duchinese_out_mode
                .clone_from(&incoming.duchinese_out_mode);
            self.exact = incoming.exact;
            self.settings_updated_at = incoming.settings_updated_at;
            changed = true;
        }
        for (book_id, &mark) in &incoming.excluded {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            match self.excluded.get_mut(book_id) {
                Some(cur) if (mark.at, !mark.value) > (cur.at, !cur.value) => {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.excluded.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        for (lang, books) in &incoming.excluded_by_lang {
            let clean_lang = lang.trim();
            if clean_lang.is_empty() || clean_lang.len() > 16 {
                continue;
            }
            let target = self
                .excluded_by_lang
                .entry(clean_lang.to_owned())
                .or_default();
            for (book_id, &mark) in books {
                if !is_book_id(book_id) || mark.at == 0 {
                    continue;
                }
                match target.get_mut(book_id) {
                    Some(cur) if (mark.at, !mark.value) > (cur.at, !cur.value) => {
                        *cur = mark;
                        changed = true;
                    }
                    None => {
                        target.insert(book_id.clone(), mark);
                        changed = true;
                    }
                    _ => {}
                }
            }
            if target.is_empty() {
                self.excluded_by_lang.remove(clean_lang);
            }
        }
        for (book_id, &mark) in &incoming.manual_order {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            match self.manual_order.get_mut(book_id) {
                Some(cur)
                    if (mark.at, mark.rank.is_none(), mark.rank)
                        > (cur.at, cur.rank.is_none(), cur.rank) =>
                {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.manual_order.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

/// Per-book analysis overrides (excluded chapters/sections, segmenter, language, encoding).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookAnalysisOverrideSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub segmenter: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub encoding: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_sections: Vec<u32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnalysisOverridesSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, BookAnalysisOverrideSync>,
}

impl AnalysisOverridesSync {
    pub fn any(&self) -> bool {
        !self.books.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, ov) in &incoming.books {
            if !is_book_id(book_id) {
                continue;
            }
            match self.books.get_mut(book_id) {
                Some(cur) if wins(ov.updated_at, ov, cur.updated_at, cur) => {
                    *cur = ov.clone();
                    changed = true;
                }
                None => {
                    self.books.insert(book_id.clone(), ov.clone());
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

/// Per-book hidden-from-recently-read state (LWW).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct HiddenRecentSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, BookBoolMark>,
}

impl HiddenRecentSync {
    pub fn any(&self) -> bool {
        !self.books.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, &mark) in &incoming.books {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            match self.books.get_mut(book_id) {
                Some(cur) if (mark.at, !mark.value) > (cur.at, !cur.value) => {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.books.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct GoalHistoryEntrySync {
    pub from_day: i32,
    pub minutes: u32,
    pub chars: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookFinishedMark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: u64,
}

/// The day the user says a book was started, for one not marked read (that mark
/// has its own dates). No day: taken away again.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookStartedMark {
    /// Days since 1970-01-01.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<i32>,
    /// Unix milliseconds of the change; the latest wins. A day that tracking set is only
    /// one more than what it replaced (1 for none), so any the user gives wins over it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: u64,
}

impl BookStartedMark {
    /// Whether this one replaces `cur`. Of two days set by tracking the earlier one counts.
    fn beats(&self, cur: &Self) -> bool {
        self.at > cur.at || (self.at == cur.at && self.day < cur.day)
    }
}

/// Dated daily-goal history, per-book finished timestamps and start days.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct GoalHistorySync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub goals: Vec<GoalHistoryEntrySync>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_finished: BTreeMap<String, BookFinishedMark>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_started: BTreeMap<String, BookStartedMark>,
}

impl GoalHistorySync {
    pub fn any(&self) -> bool {
        !self.goals.is_empty() || !self.book_finished.is_empty() || !self.book_started.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for inc in &incoming.goals {
            if let Some(cur) = self.goals.iter_mut().find(|g| g.from_day == inc.from_day) {
                if (inc.updated_at, inc.minutes, inc.chars)
                    > (cur.updated_at, cur.minutes, cur.chars)
                {
                    *cur = *inc;
                    changed = true;
                }
            } else {
                self.goals.push(*inc);
                changed = true;
            }
        }
        if changed {
            self.goals.sort_by_key(|g| g.from_day);
        }
        for (book_id, &mark) in &incoming.book_finished {
            if !is_book_id(book_id) {
                continue;
            }
            match self.book_finished.get_mut(book_id) {
                Some(cur)
                    if (
                        mark.at,
                        mark.at > 0 && mark.finished_secs.is_none(),
                        mark.finished_secs,
                    ) > (
                        cur.at,
                        cur.at > 0 && cur.finished_secs.is_none(),
                        cur.finished_secs,
                    ) =>
                {
                    *cur = mark;
                    changed = true;
                }
                None => {
                    self.book_finished.insert(book_id.clone(), mark);
                    changed = true;
                }
                _ => {}
            }
        }
        for (book_id, &mark) in &incoming.book_started {
            if is_book_id(book_id)
                && self
                    .book_started
                    .get(book_id)
                    .is_none_or(|cur| mark.beats(cur))
            {
                self.book_started.insert(book_id.clone(), mark);
                changed = true;
            }
        }
        changed
    }
}

/// One user-created custom reader theme.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomThemeSync {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub page: String,
    pub desk: String,
    pub bar: String,
    pub ink: String,
    pub text: String,
    pub subtle: String,
    pub muted: String,
    pub accent: String,
    pub yellow: String,
    pub cyan: String,
    pub red: String,
    pub orange: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomThemesSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<CustomThemeSync>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted: BTreeMap<String, u64>,
}

impl CustomThemesSync {
    pub fn any(&self) -> bool {
        !self.themes.is_empty() || !self.deleted.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (id, &ts) in &incoming.deleted {
            if id.trim().is_empty() || ts == 0 {
                continue;
            }
            let e = self.deleted.entry(id.clone()).or_insert(0);
            if ts > *e {
                *e = ts;
                changed = true;
            }
        }
        let before = self.themes.len();
        self.themes.retain(|t| {
            !self
                .deleted
                .get(&t.id)
                .copied()
                .is_some_and(|del| del > 0 && del >= t.updated_at)
        });
        if self.themes.len() != before {
            changed = true;
        }
        for inc in incoming.themes.iter().take(MAX_CUSTOM_THEMES) {
            if inc.id.trim().is_empty() {
                continue;
            }
            if self
                .deleted
                .get(&inc.id)
                .copied()
                .is_some_and(|del| del > 0 && del >= inc.updated_at)
            {
                continue;
            }
            if let Some(cur) = self.themes.iter_mut().find(|t| t.id == inc.id) {
                if wins(inc.updated_at, inc, cur.updated_at, cur) {
                    *cur = inc.clone();
                    changed = true;
                }
            } else if self.themes.len() < MAX_CUSTOM_THEMES {
                self.themes.push(inc.clone());
                changed = true;
            }
        }
        changed
    }
}

/// Synced user-created reader settings presets and per-book preset assignments.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReaderPresetsSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<hanstat_reading_core::presets::ReaderPreset>,
    /// Deletion tombstones: preset_id -> Unix ms when deleted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted: BTreeMap<String, u64>,
    /// Per-book preset bindings: book SHA-256 id -> BookPresetMark (LWW by `at`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub book_presets: BTreeMap<String, hanstat_reading_core::presets::BookPresetMark>,
}

impl ReaderPresetsSync {
    pub fn any(&self) -> bool {
        !self.presets.is_empty() || !self.deleted.is_empty() || !self.book_presets.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        use hanstat_reading_core::presets::{
            MAX_BOOK_PRESET_LINKS, MAX_READER_PRESETS, sanitize_preset, sort_presets,
        };
        let mut changed = false;

        for (id, &ts) in &incoming.deleted {
            let clean = id.trim();
            if clean.is_empty()
                || clean.len() > 64
                || clean.chars().any(char::is_control)
                || ts == 0
            {
                continue;
            }
            let e = self.deleted.entry(clean.to_owned()).or_insert(0);
            if ts > *e {
                *e = ts;
                changed = true;
            }
        }

        let before = self.presets.len();
        self.presets.retain(|p| {
            !self
                .deleted
                .get(&p.id)
                .copied()
                .is_some_and(|del| del > 0 && del >= p.updated_at)
        });
        if self.presets.len() != before {
            changed = true;
        }

        for raw_inc in incoming.presets.iter().take(MAX_READER_PRESETS) {
            let mut inc = raw_inc.clone();
            sanitize_preset(&mut inc);
            if inc.id.is_empty() || inc.name.is_empty() {
                continue;
            }
            if self
                .deleted
                .get(&inc.id)
                .copied()
                .is_some_and(|del| del > 0 && del >= inc.updated_at)
            {
                continue;
            }
            if let Some(cur) = self.presets.iter_mut().find(|p| p.id == inc.id) {
                if wins(inc.updated_at, &inc, cur.updated_at, cur) {
                    *cur = inc;
                    changed = true;
                }
            } else if self.presets.len() < MAX_READER_PRESETS {
                self.presets.push(inc);
                changed = true;
            }
        }

        for (book_id, mark) in &incoming.book_presets {
            if !is_book_id(book_id) || mark.at == 0 {
                continue;
            }
            let mut clean_mark = mark.clone();
            if let Some(pid) = &mut clean_mark.preset_id {
                let t = pid.trim();
                if t.is_empty() || t.len() > 64 || t.chars().any(char::is_control) {
                    clean_mark.preset_id = None;
                } else {
                    *pid = t.to_owned();
                }
            }
            if let Some(cur) = self.book_presets.get_mut(book_id) {
                if (
                    clean_mark.at,
                    clean_mark.preset_id.is_none(),
                    &clean_mark.preset_id,
                ) > (cur.at, cur.preset_id.is_none(), &cur.preset_id)
                {
                    *cur = clean_mark;
                    changed = true;
                }
            } else if self.book_presets.len() < MAX_BOOK_PRESET_LINKS {
                self.book_presets.insert(book_id.clone(), clean_mark);
                changed = true;
            }
        }

        if changed {
            sort_presets(&mut self.presets);
        }
        changed
    }
}

/// Canonical catalogue edition entry (DuChinese / JJWXC / Slow Chinese / Duru)
/// used to deterministically auto-merge independently downloaded editions.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CatalogueEntrySync {
    pub book_id: String,
    pub chapter_count: u32,
    pub has_audio: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub options_json: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DuChinesePrefsSync {
    pub include_audio: bool,
    pub include_english: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CatalogueRegistrySync {
    /// Canonical key (e.g. `"duchinese:1234"`, `"jjwxc:567890"`, `"slowchinese:42"`, `"duru:99"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, CatalogueEntrySync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duchinese_prefs: Option<DuChinesePrefsSync>,
}

/// Deterministic winner selection for two editions of the same catalogue work:
/// returns `true` if `incoming` beats `local` (more chapters, tie-break newer
/// `updated_at`, tie-break lexicographically larger `book_id`).
pub fn catalogue_entry_beats(local: &CatalogueEntrySync, incoming: &CatalogueEntrySync) -> bool {
    (
        incoming.chapter_count,
        incoming.updated_at,
        incoming.book_id.as_str(),
    ) > (
        local.chapter_count,
        local.updated_at,
        local.book_id.as_str(),
    )
}

impl CatalogueRegistrySync {
    pub fn any(&self) -> bool {
        !self.entries.is_empty() || self.duchinese_prefs.is_some()
    }

    /// Merge `incoming` catalogue entries and return `(changed, rekey_pairs)` where each
    /// `(loser_book_id, winner_book_id)` indicates two independently downloaded editions
    /// of the same catalogue work that should be auto-merged via `rekeyed_books`.
    pub fn merge_with_rekeys(&mut self, incoming: &Self) -> (bool, Vec<(String, String)>) {
        let mut changed = false;
        let mut rekeys = Vec::new();
        for (key, inc) in &incoming.entries {
            if key.trim().is_empty() || !is_book_id(&inc.book_id) {
                continue;
            }
            match self.entries.get_mut(key) {
                None => {
                    if self.entries.len() < MAX_CATALOGUE_ENTRIES {
                        self.entries.insert(key.clone(), inc.clone());
                        changed = true;
                    }
                }
                Some(cur) => {
                    if cur.book_id == inc.book_id {
                        let before = cur.clone();
                        cur.chapter_count = cur.chapter_count.max(inc.chapter_count);
                        cur.has_audio |= inc.has_audio;
                        if (inc.updated_at, &inc.options_json) > (cur.updated_at, &cur.options_json)
                        {
                            cur.options_json.clone_from(&inc.options_json);
                            cur.updated_at = inc.updated_at;
                        }
                        changed |= *cur != before;
                    } else if catalogue_entry_beats(cur, inc) {
                        rekeys.push((cur.book_id.clone(), inc.book_id.clone()));
                        *cur = inc.clone();
                        changed = true;
                    } else {
                        rekeys.push((inc.book_id.clone(), cur.book_id.clone()));
                    }
                }
            }
        }
        if let Some(inc_p) = incoming.duchinese_prefs {
            match self.duchinese_prefs {
                None => {
                    self.duchinese_prefs = Some(inc_p);
                    changed = true;
                }
                Some(cur_p) if wins(inc_p.updated_at, &inc_p, cur_p.updated_at, &cur_p) => {
                    self.duchinese_prefs = Some(inc_p);
                    changed = true;
                }
                _ => {}
            }
        }
        (changed, rekeys)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiNoteTypeScanSync {
    pub note_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiCardProfileSync {
    pub deck_name: String,
    pub model_name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duplicate_scope: String,
}

/// One language's decks and note types that count as known words.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiSourceSync {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decks: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub note_types: Vec<AnkiNoteTypeScanSync>,
}

/// Synced Anki scan config and card export templates (strictly excluding local
/// AnkiConnect URL and API key).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiSyncConfig {
    /// By language tag. `None` from a device that has one choice for all
    /// languages (before 2026-12-22) or hasn't divided it yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<BTreeMap<String, AnkiSourceSync>>,
    /// The decks and note types of all languages together, which is what
    /// older versions read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scan_decks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scan_note_types: Vec<AnkiNoteTypeScanSync>,
    pub include_suspended: bool,
    pub match_across_scripts: bool,
    pub mature_by_stability: bool,
    pub mature_stability_days: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, AnkiCardProfileSync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Synced dictionary popup display settings.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PopupSyncSettings {
    pub show_counts: bool,
    pub show_lookups: bool,
    pub show_levels: bool,
    pub show_dict_names: bool,
    pub show_freq: bool,
    pub show_pitch: bool,
    pub show_kanji: bool,
    /// Words no dictionary has get an entry. Absent from versions without the setting: leave it
    /// as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_unlisted: Option<bool>,
    pub harmonic_freq: bool,
    pub tone_colors: bool,
    // Absent on older peers. An explicit empty palette restores theme colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_rgb: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_colors_word: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_colors_word: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender_colors_word: Option<bool>,
    pub pitch_colors: bool,
    pub gender_colors: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gender_palette: String,
    /// "theme", "pastel" or "bright", as `gender_palette`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pitch_palette: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub popup_theme_id: String,
    // Empty values clear a previous selection on Android.
    pub freq_sort_dict: String,
    pub collapsed_dicts: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Synced reader learning & display preferences.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReaderLearningSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ja_furigana: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub word_highlights: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bottom_bar: String,
    pub official_forms: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub translation_target: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layout_ja: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vn_settings_json: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lang_fonts: BTreeMap<String, String>,
    /// The slots of `lang_fonts` that use the built-in font. One in neither is
    /// not known to the device that wrote this.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_fonts: Vec<String>,
    /// "auto", "manual" or "off"; `latin_hyphenation` is for older versions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hyphenation: String,
    pub latin_hyphenation: bool,
    pub latin_optical_margins: bool,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ko_breaks: String,
    pub ko_indent: bool,
    /// "none", "after_heading" or "every_paragraph"; `ko_indent` is for older
    /// versions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ko_indent_mode: String,
    // Absent from versions that don't sync them: leave them as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_ruby: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_paragraph_indent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_underline: Option<bool>,
    /// What "Anki" highlights mark: "unseen", "new", "learning", "young", "mature".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_statuses: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<QuoteSync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// How pictures of quotes look.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct QuoteSync {
    /// "square", "portrait" or "landscape".
    pub layout: String,
    /// "follow", "vertical" or "horizontal".
    pub direction: String,
    /// "follow" or the id of a reader theme.
    pub theme: String,
    /// Empty: the reader's font.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub quote_font: String,
    /// Empty: the default; [`QUOTE_TITLE_SAME`]: as the quote.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title_font: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_author: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_chapter: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_date: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_seal: Option<bool>,
}

pub const QUOTE_TITLE_SAME: &str = "__same__";

/// The synced name of each status that "Anki" highlights can mark.
pub const HIGHLIGHT_STATUSES: [&str; 5] = ["unseen", "new", "learning", "young", "mature"];

/// Synced manual reading speeds & vocabulary matching/read-mark rules.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ReadingSpeedsSync {
    /// BCP-47 lang tag -> manual reading speed (CPM/WPM; 0 = auto).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub speeds: BTreeMap<String, u32>,
    /// BCP-47 lang tags explicitly reset back to Auto (speed = 0), so peers clear
    /// previous manual overrides instead of treating omitted keys as unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleared_speeds: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub writing_style: String,
    pub style_weight_hundredths: u16,
    pub match_script_variants: bool,
    /// Every form of a known word is known. Absent from versions without the
    /// setting: leave it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_word_forms: Option<bool>,
    pub read_mark_percent: u8,
    pub read_mark_min_count: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// One entry in the Saved Words notebook (`saved-words.sqlite3`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SavedWordSync {
    pub word: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub book_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fields_json: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SavedWordsSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<SavedWordSync>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deleted: BTreeMap<String, u64>,
}

impl SavedWordsSync {
    pub fn any(&self) -> bool {
        !self.items.is_empty() || !self.deleted.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (word, &ts) in &incoming.deleted {
            let w = word.trim();
            if w.is_empty() || ts == 0 {
                continue;
            }
            let e = self.deleted.entry(w.to_owned()).or_insert(0);
            if ts > *e {
                *e = ts;
                changed = true;
            }
        }
        let is_deleted = |item: &SavedWordSync, del: &BTreeMap<String, u64>| -> bool {
            del.get(item.word.trim())
                .copied()
                .is_some_and(|d| d > 0 && d >= item.updated_at)
        };
        let before = self.items.len();
        self.items.retain(|it| !is_deleted(it, &self.deleted));
        if self.items.len() != before {
            changed = true;
        }
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        for (i, it) in self.items.iter().enumerate() {
            index.entry(it.word.trim().to_owned()).or_insert(i);
        }
        for inc in incoming.items.iter().take(MAX_SAVED_WORDS) {
            let w = inc.word.trim();
            if w.is_empty() || is_deleted(inc, &self.deleted) {
                continue;
            }
            if let Some(&pos) = index.get(w) {
                let cur = &mut self.items[pos];
                if (
                    inc.updated_at,
                    inc.fields_json.len(),
                    &inc.fields_json,
                    &inc.book_id,
                ) > (
                    cur.updated_at,
                    cur.fields_json.len(),
                    &cur.fields_json,
                    &cur.book_id,
                ) {
                    *cur = inc.clone();
                    changed = true;
                }
            } else if self.items.len() < MAX_SAVED_WORDS {
                let pos = self.items.len();
                self.items.push(inc.clone());
                index.insert(w.to_owned(), pos);
                changed = true;
            }
        }
        changed
    }
}

/// Opt-in mascot & goal celebration sound settings.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct MascotSyncSettings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub design: String,
    pub shuffle: bool,
    pub in_reader: bool,
    pub night_start_hour: u8,
    pub night_end_hour: u8,
    /// Minutes of the day; the hours are for older versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub night_start_mins: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub night_end_mins: Option<u16>,
    /// Minutes between two designs when they change at random.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle_every: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal_sound_name: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Opt-in library column visibility & order.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ColumnLayoutSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_order: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Opt-in keyboard shortcuts, platform-scoped so Desktop and Android never clobber
/// each other's bindings while still preserving legacy `shortcuts`/`reader_shortcuts`.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ShortcutsSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reader_shortcuts: BTreeMap<String, String>,
    /// Desktop global app shortcuts (`action` -> keystroke).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_shortcuts: Option<BTreeMap<String, String>>,
    /// Desktop reader shortcuts (`action` -> keystroke).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_reader_shortcuts: Option<BTreeMap<String, String>>,
    /// Android reader/workspace shortcuts (`android:<Cmd>` -> `keyCode:mods`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_reader_shortcuts: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub desktop_updated_at: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub android_updated_at: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

pub type DesktopShortcutsView<'a> = (
    &'a BTreeMap<String, String>,
    &'a BTreeMap<String, String>,
    u64,
);

impl ShortcutsSync {
    /// Extract Desktop shortcuts from this payload, safely ignoring Android-only
    /// `"android:..."` payloads from older Android clients.
    pub fn effective_desktop(&self) -> Option<DesktopShortcutsView<'_>> {
        if let (Some(g), Some(r)) = (&self.desktop_shortcuts, &self.desktop_reader_shortcuts) {
            return Some((g, r, self.desktop_updated_at.max(self.updated_at)));
        }
        let is_legacy_android_only = self.shortcuts.is_empty()
            && !self.reader_shortcuts.is_empty()
            && self
                .reader_shortcuts
                .keys()
                .all(|k| k.starts_with("android:"));
        if is_legacy_android_only || (self.shortcuts.is_empty() && self.reader_shortcuts.is_empty())
        {
            return None;
        }
        Some((&self.shortcuts, &self.reader_shortcuts, self.updated_at))
    }

    /// Extract Android shortcuts from this payload, safely ignoring Desktop-only payloads.
    pub fn effective_android(&self) -> Option<(&BTreeMap<String, String>, u64)> {
        if let Some(a) = &self.android_reader_shortcuts {
            return Some((a, self.android_updated_at.max(self.updated_at)));
        }
        let has_android = self
            .reader_shortcuts
            .keys()
            .any(|k| k.starts_with("android:"));
        if has_android {
            Some((&self.reader_shortcuts, self.updated_at))
        } else {
            None
        }
    }
}

/// Portable per-language TTS playback preferences (excludes API keys, local engine
/// selection, and OS-specific voice names so Desktop and Android keep device engines).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TtsLangPrefsSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub azure_voice: String,
    /// Playback speed in hundredths (50..=250 -> 0.50x..=2.50x; 0 = unset).
    #[serde(default)]
    pub playback_speed_hundredths: u16,
    /// Azure SSML synthesis rate percent (-50..=100).
    #[serde(default)]
    pub azure_rate: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_for_popup: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_duchinese_audio: Option<bool>,
}

/// Portable TTS preferences across all language slots (`zh-Hans`, `zh-Hant`, `ko`, `ja`,
/// `en`, `de`, `fr`, `es`). Never carries Azure API keys, regions, or local/OS engines.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TtsPrefsSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub langs: BTreeMap<String, TtsLangPrefsSync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Opt-in (default OFF) app UI appearance, seasonal toggle, and mascot placement/schedule.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AppAppearanceSync {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_theme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seasonal_effects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_pos_x_tenths: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_pos_y_tenths: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_scale_hundredths: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_night_mins: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascot_night_end_mins: Option<u16>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

/// Cached AI writing-style rating (produced on Desktop by Qwen3.5-4B) synced per book
/// so Android displays identical style-adjusted difficulty pills and Reading Path.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookStyleRatingSync {
    /// Writing-style rating on 1.00..=9.00 scale stored as hundredths (100..=900).
    pub score_hundredths: u16,
    /// Computed difficulty style offset in percentage points * 100 (signed).
    pub style_offset_hundredths: i16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BookStyleRatingsSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub books: BTreeMap<String, BookStyleRatingSync>,
}

impl BookStyleRatingsSync {
    pub fn any(&self) -> bool {
        !self.books.is_empty()
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (book_id, &inc) in &incoming.books {
            if !is_book_id(book_id) || inc.score_hundredths == 0 {
                continue;
            }
            if let Some(cur) = self.books.get_mut(book_id) {
                if wins(inc.updated_at, &inc, cur.updated_at, cur) {
                    *cur = inc;
                    changed = true;
                }
            } else if self.books.len() < MAX_STYLE_RATINGS {
                self.books.insert(book_id.clone(), inc);
                changed = true;
            }
        }
        changed
    }
}

/// Custom user-dictionary segmentation overrides (`lang` -> `word` -> `BookBoolMark` LWW).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct UserDictOverridesSync {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, BTreeMap<String, BookBoolMark>>,
}

impl UserDictOverridesSync {
    pub fn any(&self) -> bool {
        self.entries.values().any(|m| !m.is_empty())
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;
        for (lang, words) in &incoming.entries {
            let clean_lang = lang.trim();
            if clean_lang.is_empty() || clean_lang.len() > 16 {
                continue;
            }
            let target = self.entries.entry(clean_lang.to_owned()).or_default();
            for (word, &mark) in words {
                let w = word.trim();
                if w.is_empty() || w.len() > 128 || w.chars().any(char::is_control) || mark.at == 0
                {
                    continue;
                }
                if let Some(cur) = target.get_mut(w) {
                    if (mark.at, !mark.value) > (cur.at, !cur.value) {
                        *cur = mark;
                        changed = true;
                    }
                } else if target.len() < MAX_VOCAB_WORDS {
                    target.insert(w.to_owned(), mark);
                    changed = true;
                }
            }
            if target.is_empty() {
                self.entries.remove(clean_lang);
            }
        }
        changed
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DictManifestEntrySync {
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub update_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

/// Opt-in Yomitan dictionary manifest (for cross-device comparison / LAN bundle sync).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct DictManifestSync {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<DictManifestEntrySync>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}
