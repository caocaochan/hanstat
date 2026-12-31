//! Desktop persistence, extraction, and merging of synced Anki known words.
//!
//! Stored in `<app_dir>/anki-known-sync.json.zst`. Whenever Desktop reads a live
//! Anki collection for a language, it updates that language's snapshot (with its
//! analyzer quality tier and timestamp). On devices where Anki is not configured or
//! not installed, Desktop reads the synced snapshot so Anki known words count across
//! all devices.

use hanstat::anki::{Collection, Knowledge, SegConfig, Settings as AnkiSettings, Status};
use hanstat::known;
use hanstat::segment::{self, SegmenterKind};
use hanstat_reading_core::analysis_quality::AnalyzerKind;
use hanstat_reading_core::lang::Lang;
use hanstat_sync::lan::{self, AnkiKnownSync, AnkiLangKnownSync};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static STORE_LOCK: Mutex<()> = Mutex::new(());

pub fn anki_known_store_path() -> PathBuf {
    hanstat::models::app_dir().join("anki-known-sync.json.zst")
}

fn load_at(path: &Path) -> AnkiKnownSync {
    let Ok(bytes) = std::fs::read(path) else {
        return AnkiKnownSync::default();
    };
    let Ok(json) = zstd::stream::decode_all(bytes.as_slice()) else {
        return AnkiKnownSync::default();
    };
    serde_json::from_slice(&json).unwrap_or_default()
}

fn save_at(path: &Path, store: &AnkiKnownSync) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create anki-known dir: {e}"))?;
    }
    let json = serde_json::to_vec(store).map_err(|e| format!("Encode anki-known: {e}"))?;
    let compressed =
        zstd::bulk::compress(&json, 3).map_err(|e| format!("Compress anki-known: {e}"))?;
    let tmp = path.with_extension("zst.tmp");
    std::fs::write(&tmp, &compressed).map_err(|e| format!("Write temp anki-known: {e}"))?;
    if std::fs::rename(&tmp, path).is_err() {
        std::fs::write(path, &compressed).map_err(|e| format!("Write anki-known: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

/// Load the persisted desktop + synced Anki known-word store.
pub fn load_anki_known_store() -> AnkiKnownSync {
    let _g = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_at(&anki_known_store_path())
}

/// Current local analyzer kind used when Desktop extracts Anki fields for `lang`.
pub fn desktop_anki_analyzer(lang: Lang) -> AnalyzerKind {
    match lang {
        Lang::Ko => {
            if hanstat::models::KIWI
                .as_ref()
                .is_some_and(|m| m.is_cached())
            {
                AnalyzerKind::Kiwi
            } else {
                AnalyzerKind::KoreanFallback
            }
        }
        Lang::Ja => {
            if hanstat::models::SUDACHI.is_cached() {
                AnalyzerKind::Sudachi
            } else {
                AnalyzerKind::JapaneseFallback
            }
        }
        Lang::Zh => {
            if segment::model_for(SegmenterKind::Ltp).is_some_and(|m| m.is_cached()) {
                AnalyzerKind::Ltp
            } else {
                AnalyzerKind::Jieba
            }
        }
        l if l.is_latin() => AnalyzerKind::European,
        _ => AnalyzerKind::Fallback,
    }
}

/// Build an [`AnkiLangKnownSync`] bucket from a Desktop Anki-only [`Knowledge`] table.
pub fn snapshot_from_knowledge(
    knowledge: &Knowledge,
    analyzer: AnalyzerKind,
    source_device: &str,
    source_name: &str,
    updated_at: u64,
    cleared: bool,
) -> AnkiLangKnownSync {
    let mut mature = Vec::new();
    let mut young = Vec::new();
    let mut learning = Vec::new();
    let mut new_words = Vec::new();
    for (w, &st) in &knowledge.words {
        if w.trim().is_empty() {
            continue;
        }
        match st {
            Status::Mature => mature.push(w.clone()),
            Status::Young => young.push(w.clone()),
            Status::Learning => learning.push(w.clone()),
            Status::New => new_words.push(w.clone()),
            Status::Listed | Status::NotInAnki => {}
        }
    }
    mature.sort_unstable();
    young.sort_unstable();
    learning.sort_unstable();
    new_words.sort_unstable();
    let empty =
        mature.is_empty() && young.is_empty() && learning.is_empty() && new_words.is_empty();
    AnkiLangKnownSync {
        updated_at,
        quality_tier: analyzer.quality_tier(),
        analyzer: analyzer.id().to_owned(),
        source_device: source_device.to_owned(),
        source_name: source_name.to_owned(),
        cleared: cleared && empty,
        mature,
        young,
        learning,
        new_words,
    }
}

/// Record words freshly read from Desktop's local Anki collection for `lang`.
/// Only overwrites an existing entry if it improves quality or updates words/timestamps
/// cleanly (never lets a fallback extraction downgrade a synced Kiwi/LTP/Sudachi snapshot).
pub fn record_local_anki_knowledge(lang: Lang, knowledge: &Knowledge, analyzer: AnalyzerKind) {
    if cfg!(test) {
        return;
    }
    let identity = DesktopIdentity::load_or_create().ok();
    let dev_id = identity
        .as_ref()
        .map(|i| i.device_id.clone())
        .unwrap_or_else(|| "desktop".to_owned());
    let dev_name = identity
        .as_ref()
        .map(|i| i.device_name.clone())
        .unwrap_or_else(|| "Desktop".to_owned());
    let now_ms = crate::sync_backend::now_unix_ms();
    let incoming = snapshot_from_knowledge(knowledge, analyzer, &dev_id, &dev_name, now_ms, true);
    let _g = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = anki_known_store_path();
    let mut store = load_at(&path);
    let tag = lang.tag().to_owned();
    let same_words = store.by_lang.get(&tag).is_some_and(|cur| {
        cur.mature == incoming.mature
            && cur.young == incoming.young
            && cur.learning == incoming.learning
            && cur.new_words == incoming.new_words
            && cur.cleared == incoming.cleared
            && cur.effective_tier() == incoming.effective_tier()
    });
    if same_words {
        return;
    }
    if lan::should_replace_anki_lang(store.by_lang.get(&tag), &incoming) {
        store.by_lang.insert(tag, incoming);
        let _ = save_at(&path, &store);
    }
}

/// Apply synced Anki words for `lang` into `knowledge`, taking `Status::max` per word.
pub fn merge_synced_into_knowledge(knowledge: &mut Knowledge, bucket: &AnkiLangKnownSync) {
    for w in &bucket.mature {
        knowledge.table.add(w, Status::Mature);
    }
    for w in &bucket.young {
        knowledge.table.add(w, Status::Young);
    }
    for w in &bucket.learning {
        knowledge.table.add(w, Status::Learning);
    }
    for w in &bucket.new_words {
        knowledge.table.add(w, Status::New);
    }
}

/// Look up the stored synced Anki snapshot for `lang`, if non-empty.
pub fn synced_anki_for_lang(lang: Lang) -> Option<AnkiLangKnownSync> {
    if cfg!(test) {
        return None;
    }
    let store = load_anki_known_store();
    store
        .by_lang
        .get(lang.tag())
        .filter(|b| !b.is_empty())
        .cloned()
}

/// Merge an incoming `AnkiKnownSync` received via LAN, Dropbox, or backup.
pub fn merge_remote_anki_known(incoming: &AnkiKnownSync) -> bool {
    if !incoming.any() {
        return false;
    }
    let mut clean = incoming.clone();
    lan::sanitize_anki_known(&mut clean);
    let _g = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = anki_known_store_path();
    let mut store = load_at(&path);
    if lan::merge_anki_known(&mut store, &clean) {
        let _ = save_at(&path, &store);
        true
    } else {
        false
    }
}

/// Clear all stored synced Anki known words (user action from Settings).
pub fn clear_synced_anki_known() {
    let _g = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_file(anki_known_store_path());
}

/// Export Desktop's current `AnkiKnownSync` for LAN, Dropbox, or backup.
/// Refreshes any locally configured Anki languages from the live collection first
/// (so even languages the user hasn't opened in the Library tab this session export
/// fresh words), while preserving higher-quality or relayed snapshots from other peers.
pub fn export_desktop_anki_known(known_settings: &known::Settings) -> Option<AnkiKnownSync> {
    let (mut anki_settings, _) = AnkiSettings::load();
    if anki_settings.enabled
        && let Some(col_path) = anki_settings.collection.clone()
        && col_path.is_file()
        && let Ok(col) = Collection::open(&col_path)
    {
        col.sort_sources(&mut anki_settings);
        let identity = DesktopIdentity::load_or_create().ok();
        let dev_id = identity
            .as_ref()
            .map(|i| i.device_id.clone())
            .unwrap_or_else(|| "desktop".to_owned());
        let dev_name = identity
            .as_ref()
            .map(|i| i.device_name.clone())
            .unwrap_or_else(|| "Desktop".to_owned());
        let now_ms = crate::sync_backend::now_unix_ms();

        let _g = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let path = anki_known_store_path();
        let mut store = load_at(&path);
        let mut dirty = false;

        for lang in Lang::ALL {
            let has_source = anki_settings.sources.is_none() || anki_settings.source(lang).is_some();
            let analyzer = desktop_anki_analyzer(lang);
            let seg_kind = match analyzer {
                AnalyzerKind::Kiwi | AnalyzerKind::KoreanFallback => SegmenterKind::Kiwi,
                AnalyzerKind::Sudachi | AnalyzerKind::JapaneseFallback => SegmenterKind::Sudachi,
                AnalyzerKind::European => SegmenterKind::European,
                AnalyzerKind::Ltp | AnalyzerKind::LtpLlm => SegmenterKind::Ltp,
                AnalyzerKind::Jieba | AnalyzerKind::Fallback => SegmenterKind::Jieba,
            };
            let snap = if has_source {
                let seg_words = crate::stats_engine::user_words_for(lang, known_settings);
                let seg = SegConfig::for_lang(seg_kind, lang, &seg_words);
                match col.knowledge(&anki_settings, &seg) {
                    Ok(ak) => {
                        snapshot_from_knowledge(&ak, analyzer, &dev_id, &dev_name, now_ms, true)
                    }
                    Err(_) => continue,
                }
            } else {
                // Language has no Anki source selected on this live Anki desktop.
                // Only clear if this same device previously authored this language.
                let tag = lang.tag();
                if store
                    .by_lang
                    .get(tag)
                    .is_some_and(|cur| cur.source_device == dev_id && !cur.is_empty())
                {
                    AnkiLangKnownSync {
                        updated_at: now_ms,
                        quality_tier: analyzer.quality_tier(),
                        analyzer: analyzer.id().to_owned(),
                        source_device: dev_id.clone(),
                        source_name: dev_name.clone(),
                        cleared: true,
                        ..Default::default()
                    }
                } else {
                    continue;
                }
            };
            let tag = lang.tag().to_owned();
            let same_words = store.by_lang.get(&tag).is_some_and(|cur| {
                cur.mature == snap.mature
                    && cur.young == snap.young
                    && cur.learning == snap.learning
                    && cur.new_words == snap.new_words
                    && cur.cleared == snap.cleared
                    && cur.effective_tier() == snap.effective_tier()
            });
            if !same_words && lan::should_replace_anki_lang(store.by_lang.get(&tag), &snap) {
                store.by_lang.insert(tag, snap);
                dirty = true;
            }
        }
        if dirty {
            let _ = save_at(&path, &store);
        }
        lan::sanitize_anki_known(&mut store);
        return store.any().then_some(store);
    }

    let mut store = load_anki_known_store();
    lan::sanitize_anki_known(&mut store);
    store.any().then_some(store)
}

use hanstat::android_lan_core::peers::DesktopIdentity;
