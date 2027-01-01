//! Synced Anki known words across devices.
//!
//! Each device that has a live Anki/AnkiDroid collection exports its already-extracted,
//! normalized/lemmatized words grouped by language and Anki card status (`mature`,
//! `young`, `learning`, `new_words`), tagged with the analyzer `quality_tier` and
//! `updated_at` timestamp. Devices without Anki (such as E-Ink readers or secondary PCs)
//! never author empty overwrites; they apply and transitively relay the synced snapshot.

use super::*;
use hanstat_reading_core::analysis_quality::{AnalyzerKind, TIER_FALLBACK};

pub const MAX_ANKI_KNOWN_LANGS: usize = 16;
pub const MAX_ANKI_KNOWN_WORDS_PER_LANG: usize = 250_000;
pub const MAX_ANKI_KNOWN_TOTAL_WORDS: usize = 600_000;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiLangKnownSync {
    /// Unix milliseconds when this language's Anki collection was last read on the authoring device.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
    /// Analyzer quality tier used to extract/lemmatize these Anki fields
    /// (30 = Kiwi/LTP/Sudachi/European, 10 = Jieba/KoreanFallback/JapaneseFallback).
    #[serde(default)]
    pub quality_tier: u8,
    /// Canonical analyzer id (`"kiwi"`, `"ltp"`, `"sudachi"`, `"european"`, `"jieba"`, `"ko_fallback"`, ...).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub analyzer: String,
    /// Device ID that read this snapshot from a live Anki collection.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_device: String,
    /// Human-readable device name shown in UI (e.g. `"My PC"`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_name: String,
    /// True ONLY when an authoring device with Anki enabled & connected explicitly had
    /// 0 words for this language (e.g. unchecked all decks). Devices without Anki never set this.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cleared: bool,
    /// Already-normalized/lemmatized words, disjoint (each word only in its highest status).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mature: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub young: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub learning: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_words: Vec<String>,
}

impl AnkiLangKnownSync {
    pub fn total_words(&self) -> usize {
        self.mature.len() + self.young.len() + self.learning.len() + self.new_words.len()
    }

    pub fn known_words_count(&self) -> usize {
        self.mature.len() + self.young.len()
    }

    pub fn is_empty(&self) -> bool {
        self.total_words() == 0
    }

    fn is_from_other(&self, device: &str) -> bool {
        !self.is_empty() && self.source_device != device
    }

    pub fn has_signal(&self) -> bool {
        !self.is_empty() || self.cleared
    }

    pub fn effective_tier(&self) -> u8 {
        if self.quality_tier > 0 {
            self.quality_tier
        } else {
            AnalyzerKind::from_id(&self.analyzer)
                .map(AnalyzerKind::quality_tier)
                .unwrap_or(TIER_FALLBACK)
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AnkiKnownSync {
    /// Per-language Anki known-word snapshots keyed by BCP-47 tag (`"zh"`, `"ko"`, `"ja"`, `"en"`, ...).
    pub by_lang: BTreeMap<String, AnkiLangKnownSync>,
    /// When the user cleared the words of other devices here, by language (Unix
    /// ms). Older ones are not taken back. Stays on this device.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dismissed: BTreeMap<String, u64>,
}

impl AnkiKnownSync {
    pub fn any(&self) -> bool {
        self.by_lang.values().any(AnkiLangKnownSync::has_signal)
    }

    pub fn total_words(&self) -> usize {
        self.by_lang
            .values()
            .map(AnkiLangKnownSync::total_words)
            .sum()
    }

    /// Another device's words for `lang`, when they count here: this device has
    /// no Anki words of its own for it (`local_tier` is `None`), or a lesser
    /// analyzer read them. A live collection otherwise speaks for itself, so
    /// cards forgotten or deleted there don't stay known through a copy.
    pub fn to_apply(
        &self,
        lang: &str,
        device: &str,
        local_tier: Option<u8>,
    ) -> Option<&AnkiLangKnownSync> {
        self.by_lang.get(lang).filter(|b| {
            b.is_from_other(device) && local_tier.is_none_or(|t| b.effective_tier() > t)
        })
    }

    /// The languages whose words another device than `device` read.
    pub fn from_others<'a>(
        &'a self,
        device: &'a str,
    ) -> impl Iterator<Item = (&'a String, &'a AnkiLangKnownSync)> {
        self.by_lang
            .iter()
            .filter(move |(_, b)| b.is_from_other(device))
    }

    /// Forget the words of other devices, also those that a sync would bring
    /// back. What they read from Anki after this counts again.
    pub fn dismiss_others(&mut self, device: &str, now_ms: u64) {
        let langs: Vec<String> = self.from_others(device).map(|(l, _)| l.clone()).collect();
        for lang in langs {
            self.by_lang.remove(&lang);
            self.dismissed.insert(lang, now_ms);
        }
    }

    /// As other devices get it.
    pub fn for_sync(mut self) -> Option<Self> {
        self.dismissed.clear();
        sanitize_anki_known(&mut self);
        self.any().then_some(self)
    }

    /// Store what this device (`read.source_device`) just read from its own
    /// Anki. No words only clears what the same device wrote earlier: a
    /// language without decks here says nothing about another device's.
    pub fn record_own(&mut self, lang: &str, mut read: AnkiLangKnownSync) -> bool {
        let stored = self.by_lang.get(lang);
        read.cleared = read.is_empty();
        if read.cleared
            && !stored.is_some_and(|s| s.source_device == read.source_device && !s.is_empty())
        {
            return false;
        }
        let same = stored.is_some_and(|s| {
            s.mature == read.mature
                && s.young == read.young
                && s.learning == read.learning
                && s.new_words == read.new_words
                && s.effective_tier() == read.effective_tier()
        });
        if same || !should_replace_anki_lang(stored, &read) {
            return false;
        }
        self.by_lang.insert(lang.to_owned(), read);
        true
    }
}

/// A list this much older than another is out of date, whichever analyzer made it.
const STALE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Decide whether `incoming` should replace `stored` for one language.
///
/// Rules:
/// 1. A non-cleared empty snapshot never replaces a non-empty snapshot.
/// 2. An authoritative clear (`cleared == true`) from a live Anki device wins iff
///    `incoming.updated_at > stored.updated_at`.
/// 3. A list newer by more than 30 days wins: the device with the better analyzer is no
///    longer used with Anki. (If it is, it writes a new list the next time it reads Anki.)
/// 4. Otherwise, higher `quality_tier` wins (Kiwi/LTP/Sudachi never downgraded by fallback).
/// 5. At equal `quality_tier`, newer `updated_at` wins.
pub fn should_replace_anki_lang(
    stored: Option<&AnkiLangKnownSync>,
    incoming: &AnkiLangKnownSync,
) -> bool {
    if !incoming.has_signal() {
        return false;
    }
    let Some(stored) = stored else {
        return true;
    };
    if !stored.has_signal() {
        return true;
    }
    let cleared = |s: &AnkiLangKnownSync| s.cleared && s.is_empty();
    if cleared(incoming) || cleared(stored) {
        return (
            incoming.updated_at,
            cleared(incoming),
            &incoming.source_device,
        ) > (stored.updated_at, cleared(stored), &stored.source_device);
    }
    if incoming.updated_at.abs_diff(stored.updated_at) > STALE_MS {
        return incoming.updated_at > stored.updated_at;
    }
    match incoming.effective_tier().cmp(&stored.effective_tier()) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            (incoming.updated_at, &incoming.source_device)
                > (stored.updated_at, &stored.source_device)
                || (incoming.updated_at == stored.updated_at
                    && incoming.source_device == stored.source_device
                    && incoming != stored
                    && serde_json::to_vec(incoming).ok() > serde_json::to_vec(stored).ok())
        }
    }
}

/// Merge `incoming` into `local` in-place, returning `true` if any language changed.
pub fn merge_anki_known(local: &mut AnkiKnownSync, incoming: &AnkiKnownSync) -> bool {
    let mut changed = false;
    for (lang, inc) in &incoming.by_lang {
        if local
            .dismissed
            .get(lang)
            .is_some_and(|&at| inc.updated_at <= at)
        {
            continue;
        }
        if should_replace_anki_lang(local.by_lang.get(lang), inc) {
            local.by_lang.insert(lang.clone(), inc.clone());
            local.dismissed.remove(lang);
            changed = true;
        }
    }
    changed
}

pub fn validate_anki_known(ak: &AnkiKnownSync) -> Result<(), &'static str> {
    if ak.by_lang.len() > MAX_ANKI_KNOWN_LANGS {
        return Err("Too many Anki languages in this transfer.");
    }
    let mut total = 0usize;
    for (lang, bucket) in &ak.by_lang {
        if lang.trim().is_empty() || lang.len() > 16 || lang.chars().any(char::is_control) {
            return Err("Invalid language tag in synced Anki words.");
        }
        if bucket.analyzer.len() > 64
            || bucket.analyzer.chars().any(char::is_control)
            || bucket.source_device.len() > 128
            || bucket.source_device.chars().any(char::is_control)
            || bucket.source_name.len() > 256
            || bucket.source_name.chars().any(char::is_control)
        {
            return Err("Invalid metadata in synced Anki words.");
        }
        let n = bucket.total_words();
        if n > MAX_ANKI_KNOWN_WORDS_PER_LANG {
            return Err("Too many Anki words for one language in this transfer.");
        }
        total = total.saturating_add(n);
        if total > MAX_ANKI_KNOWN_TOTAL_WORDS {
            return Err("Too many synced Anki words in this transfer.");
        }
        for w in bucket
            .mature
            .iter()
            .chain(&bucket.young)
            .chain(&bucket.learning)
            .chain(&bucket.new_words)
        {
            if w.trim().is_empty() || w.len() > 128 || w.chars().any(char::is_control) {
                return Err("Invalid word in synced Anki words.");
            }
        }
    }
    Ok(())
}

pub fn sanitize_anki_known(ak: &mut AnkiKnownSync) {
    fn strip_ctrl(s: &str) -> String {
        s.chars().filter(|c| !c.is_control()).collect()
    }
    ak.by_lang
        .retain(|k, _| !k.trim().is_empty() && k.len() <= 16 && !k.chars().any(char::is_control));
    while ak.by_lang.len() > MAX_ANKI_KNOWN_LANGS {
        if let Some(k) = ak.by_lang.keys().next_back().cloned() {
            ak.by_lang.remove(&k);
        }
    }
    let mut remaining_total = MAX_ANKI_KNOWN_TOTAL_WORDS;
    for bucket in ak.by_lang.values_mut() {
        bucket.analyzer = truncate_utf8_bytes(&strip_ctrl(&bucket.analyzer), 64).to_owned();
        bucket.source_device =
            truncate_utf8_bytes(&strip_ctrl(&bucket.source_device), 128).to_owned();
        bucket.source_name = truncate_utf8_bytes(&strip_ctrl(&bucket.source_name), 256).to_owned();
        let mut seen = BTreeSet::new();
        let mut lang_budget = MAX_ANKI_KNOWN_WORDS_PER_LANG.min(remaining_total);
        let mut clean_bucket = |list: &mut Vec<String>| {
            let mut next = Vec::with_capacity(list.len().min(lang_budget));
            for raw in list.drain(..) {
                if lang_budget == 0 {
                    break;
                }
                let w = truncate_utf8_bytes(&strip_ctrl(raw.trim()), 128).to_owned();
                if !w.is_empty() && seen.insert(w.clone()) {
                    next.push(w);
                    lang_budget -= 1;
                }
            }
            next.sort_unstable();
            *list = next;
        };
        // Highest status first so a word is kept only in its highest Anki status.
        clean_bucket(&mut bucket.mature);
        clean_bucket(&mut bucket.young);
        clean_bucket(&mut bucket.learning);
        clean_bucket(&mut bucket.new_words);
        remaining_total = remaining_total.saturating_sub(bucket.total_words());
    }
    ak.by_lang.retain(|_, b| b.has_signal());
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_reading_core::analysis_quality::{TIER_FALLBACK, TIER_FULL};

    fn lang_snap(tier: u8, at: u64, mature: &[&str]) -> AnkiLangKnownSync {
        AnkiLangKnownSync {
            updated_at: at,
            quality_tier: tier,
            analyzer: if tier >= TIER_FULL {
                "kiwi"
            } else {
                "ko_fallback"
            }
            .into(),
            source_device: "dev".into(),
            source_name: "PC".into(),
            cleared: false,
            mature: mature.iter().map(|s| (*s).to_owned()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn higher_quality_wins_and_empty_never_clobbers() {
        let mut local = AnkiKnownSync::default();
        local
            .by_lang
            .insert("ko".into(), lang_snap(TIER_FULL, 1000, &["죽이다", "아이"]));

        // Empty non-cleared from an E-Ink device never clobbers PC.
        let mut eink = AnkiKnownSync::default();
        eink.by_lang
            .insert("ko".into(), AnkiLangKnownSync::default());
        assert!(!merge_anki_known(&mut local, &eink));
        assert_eq!(local.by_lang["ko"].mature.len(), 2);

        // Newer fallback from a phone without Kiwi never downgrades Kiwi.
        let mut fallback = AnkiKnownSync::default();
        fallback
            .by_lang
            .insert("ko".into(), lang_snap(TIER_FALLBACK, 5000, &["죽이고"]));
        assert!(!merge_anki_known(&mut local, &fallback));
        assert_eq!(local.by_lang["ko"].analyzer, "kiwi");

        // Newer Kiwi update wins.
        let mut newer_kiwi = AnkiKnownSync::default();
        newer_kiwi.by_lang.insert(
            "ko".into(),
            lang_snap(TIER_FULL, 2000, &["죽이다", "아이", "싶다"]),
        );
        assert!(merge_anki_known(&mut local, &newer_kiwi));
        assert_eq!(local.by_lang["ko"].mature.len(), 3);

        // Authoritative newer clear wins.
        let mut cleared = AnkiKnownSync::default();
        cleared.by_lang.insert(
            "ko".into(),
            AnkiLangKnownSync {
                updated_at: 3000,
                cleared: true,
                ..Default::default()
            },
        );
        assert!(merge_anki_known(&mut local, &cleared));
        assert!(local.by_lang["ko"].is_empty());
        assert!(local.by_lang["ko"].cleared);
    }

    #[test]
    fn a_language_without_decks_clears_only_its_own_words() {
        let mut store = AnkiKnownSync::default();
        store
            .by_lang
            .insert("ko".into(), lang_snap(TIER_FULL, 1000, &["아이"]));
        let none = |device: &str| AnkiLangKnownSync {
            updated_at: 2000,
            quality_tier: TIER_FULL,
            source_device: device.into(),
            ..Default::default()
        };
        assert!(!store.record_own("ko", none("other")));
        assert!(!store.record_own("ja", none("other")));
        assert_eq!(store.total_words(), 1);
        assert!(store.record_own("ko", none("dev")));
        assert!(store.by_lang["ko"].cleared);
        assert!(!store.record_own("ko", none("dev")));
    }

    #[test]
    fn dismissed_words_stay_away_until_read_anew() {
        let mut theirs = AnkiKnownSync::default();
        theirs
            .by_lang
            .insert("ko".into(), lang_snap(TIER_FULL, 1000, &["아이"]));
        let mut store = theirs.clone();
        store.dismiss_others("dev", 1500);
        assert_eq!(store.total_words(), 1, "its own words stay");
        store.dismiss_others("me", 1500);
        assert_eq!(store.total_words(), 0);
        assert!(!merge_anki_known(&mut store, &theirs));
        assert!(store.clone().for_sync().is_none());
        theirs.by_lang.get_mut("ko").unwrap().updated_at = 2000;
        assert!(merge_anki_known(&mut store, &theirs));
        assert!(store.dismissed.is_empty());
    }

    #[test]
    fn synced_words_count_without_own_or_with_a_better_analyzer() {
        let mut store = AnkiKnownSync::default();
        store
            .by_lang
            .insert("ko".into(), lang_snap(TIER_FULL, 1000, &["아이"]));
        assert!(store.to_apply("ko", "me", None).is_some());
        assert!(store.to_apply("ko", "me", Some(TIER_FALLBACK)).is_some());
        assert!(store.to_apply("ko", "me", Some(TIER_FULL)).is_none());
        assert!(store.to_apply("ko", "dev", None).is_none());
        // A month on, a simpler analyzer's list is the better one.
        let late = lang_snap(TIER_FALLBACK, 1001 + STALE_MS, &["책"]);
        assert!(should_replace_anki_lang(store.by_lang.get("ko"), &late));
        assert!(!should_replace_anki_lang(Some(&late), &store.by_lang["ko"]));
    }

    #[test]
    fn sanitize_keeps_highest_status_only() {
        let mut ak = AnkiKnownSync::default();
        ak.by_lang.insert(
            "ko".into(),
            AnkiLangKnownSync {
                updated_at: 100,
                quality_tier: TIER_FULL,
                mature: vec!["아이".into()],
                young: vec!["아이".into(), "책".into()],
                learning: vec!["책".into(), "물".into()],
                new_words: vec!["물".into(), "집".into()],
                ..Default::default()
            },
        );
        sanitize_anki_known(&mut ak);
        let ko = &ak.by_lang["ko"];
        assert_eq!(ko.mature, vec!["아이"]);
        assert_eq!(ko.young, vec!["책"]);
        assert_eq!(ko.learning, vec!["물"]);
        assert_eq!(ko.new_words, vec!["집"]);
    }
}
