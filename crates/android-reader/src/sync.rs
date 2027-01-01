use crate::ReaderError;
use hanstat_sync::dropbox::{self, CloudAudioPack, DeviceCloudState};
use hanstat_sync::lan::{
    self, AnalysisOverridesSync, BookFormat, BookStyleRatingsSync, CatalogueRegistrySync,
    CustomColumnsSync, CustomThemesSync, GoalHistorySync, HiddenRecentSync, LastingTalesSync,
    LocalSyncTombstones, LookupSync, Place, PlaceChange, ReadBookSync, ReaderPresetsSync,
    ReadingPlanSync, SavedItem, SavedWordsSync, SyncTombstones, UserDictOverridesSync,
    VocabularyConfig,
};
use hanstat_sync::pake::{self, ClientHandshake};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncMergeJson {
    pub json: String,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncRekeyPair {
    pub old_book_id: String,
    pub new_book_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncCatalogueMergeJson {
    pub json: String,
    pub changed: bool,
    pub rekeys: Vec<SyncRekeyPair>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SyncPlaceChange {
    Apply,
    Same,
    Older,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PakeMacPair {
    pub client_mac: String,
    pub server_mac: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LanPairingUriInfo {
    pub host: String,
    pub port: u16,
    pub cert_hex: String,
    pub token: String,
    pub expires: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DropboxPkcePair {
    pub verifier: String,
    pub challenge: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DropboxAudioPackFileInput {
    pub rel_path: String,
    pub file_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DropboxBuiltAudioPack {
    pub hash: String,
    pub bytes: u64,
    pub files: Vec<String>,
    pub zip_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DropboxConstants {
    pub app_key: String,
    pub android_redirect_uri: String,
    pub oauth_authorize_url: String,
    pub oauth_token_url: String,
    pub oauth_scopes: String,
    pub state_version: u32,
    pub devices_folder: String,
    pub books_folder: String,
    pub analysis_folder: String,
    pub audio_folder: String,
    pub voices_folder: String,
    pub assets_fonts_folder: String,
    pub assets_vn_bg_folder: String,
    pub assets_goal_sound_folder: String,
    pub assets_dicts_folder: String,
    pub legacy_android_dicts_folder: String,
    pub max_state_bytes: u64,
    pub default_audio_pack_max_bytes: u64,
    pub max_cloud_audio_pack_bytes: u64,
    pub max_audio_packs_per_book: u32,
    pub auto_audio_batch_min_files: u32,
    pub auto_audio_quiet_secs: u64,
    pub audio_pack_compact_threshold: u32,
}

/// Client-side RFC 3526 Group 14 SPEKE handshake object shared with desktop.
#[derive(uniffi::Object)]
pub struct LanPakeClient {
    inner: ClientHandshake,
}

#[uniffi::export]
impl LanPakeClient {
    #[uniffi::constructor]
    pub fn start(canonical_code: String) -> Result<Self, ReaderError> {
        let inner = ClientHandshake::start(&canonical_code)
            .map_err(|detail| ReaderError::Open { detail })?;
        Ok(Self { inner })
    }

    #[uniffi::constructor]
    pub fn start_with_exponent_hex(
        canonical_code: String,
        exp_hex: String,
    ) -> Result<Self, ReaderError> {
        let inner = ClientHandshake::start_with_exponent_hex(&canonical_code, &exp_hex).map_err(
            |detail| ReaderError::Open {
                detail: detail.to_owned(),
            },
        )?;
        Ok(Self { inner })
    }

    pub fn client_pub_hex(&self) -> String {
        self.inner.client_pub_hex.clone()
    }

    pub fn finish(
        &self,
        cert_fp_hex: String,
        server_pub_hex: String,
    ) -> Result<PakeMacPair, ReaderError> {
        let (client_mac, server_mac) =
            self.inner
                .finish(&cert_fp_hex, &server_pub_hex)
                .map_err(|detail| ReaderError::Open {
                    detail: detail.to_owned(),
                })?;
        Ok(PakeMacPair {
            client_mac,
            server_mac,
        })
    }
}

fn json_err(err: serde_json::Error) -> ReaderError {
    ReaderError::Open {
        detail: err.to_string(),
    }
}

fn str_err(detail: &str) -> ReaderError {
    ReaderError::Open {
        detail: detail.to_owned(),
    }
}

#[uniffi::export]
pub fn pake_derive_generator_hex(canonical_code: String) -> String {
    pake::derive_generator_hex(&canonical_code)
}

#[uniffi::export]
pub fn pake_is_valid_public_hex(hex_str: String) -> bool {
    pake::is_valid_public_hex(&hex_str)
}

#[uniffi::export]
pub fn pake_derive_macs(
    cert_fp_hex: String,
    client_pub_hex: String,
    server_pub_hex: String,
    shared_hex: String,
) -> PakeMacPair {
    let (client_mac, server_mac) =
        pake::derive_macs(&cert_fp_hex, &client_pub_hex, &server_pub_hex, &shared_hex);
    PakeMacPair {
        client_mac,
        server_mac,
    }
}

#[uniffi::export]
pub fn pake_constant_time_eq(a: String, b: String) -> bool {
    pake::constant_time_eq_str(&a, &b)
}

#[uniffi::export]
pub fn sync_persistent_auth_message(
    action: String,
    peer_id: String,
    desktop_id: String,
    timestamp: u64,
    nonce: String,
) -> String {
    lan::persistent_auth_message(&action, &peer_id, &desktop_id, timestamp, &nonce)
}

#[uniffi::export]
pub fn sync_hmac_sha256_hex(secret: String, message: String) -> String {
    pake::hmac_sha256_hex(secret.as_bytes(), message.as_bytes())
}

#[uniffi::export]
pub fn sync_is_private_ipv4(address: String) -> bool {
    lan::is_private_ipv4(&address)
}

#[uniffi::export]
pub fn sync_parse_pairing_uri(
    text: String,
    now_unix_secs: u64,
) -> Result<LanPairingUriInfo, ReaderError> {
    let parsed = lan::parse_pairing_uri(&text, now_unix_secs).map_err(str_err)?;
    Ok(LanPairingUriInfo {
        host: parsed.host,
        port: parsed.port,
        cert_hex: parsed.cert_hex,
        token: parsed.token,
        expires: parsed.expires,
    })
}

#[uniffi::export]
pub fn sync_canonical_column_key(kind: String, name: String) -> String {
    lan::canonical_column_key(&kind, &name)
}

#[uniffi::export]
pub fn sync_dict_title_key(title: String) -> String {
    lan::dict_title_key(&title).to_owned()
}

#[uniffi::export]
pub fn sync_is_valid_audio_rel_path(path: String) -> bool {
    lan::is_valid_audio_rel_path(&path)
}

#[uniffi::export]
pub fn sync_lookup_key(word: String, lang: String) -> String {
    let lang = hanstat_reading_core::lang::Lang::from_code(&lang)
        .unwrap_or(hanstat_reading_core::lang::Lang::Zh);
    lan::lookup_key(&word, lang)
}

#[uniffi::export]
pub fn sync_danmei_words() -> Vec<String> {
    lan::DANMEI_WORDS.iter().map(|&w| w.to_owned()).collect()
}

#[uniffi::export]
pub fn sync_danmei_split_tokens(input: String) -> Vec<String> {
    lan::split_danmei_tokens(&input)
}

#[uniffi::export]
pub fn sync_parse_danmei_code(input: String) -> Result<String, ReaderError> {
    lan::parse_danmei_code(&input).map_err(|detail| ReaderError::Open { detail })
}

#[uniffi::export]
pub fn sync_danmei_suggestions(input: String, limit: u32) -> Vec<String> {
    lan::danmei_suggestions(&input, limit as usize)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

#[uniffi::export]
pub fn sync_danmei_apply_suggestion(input: String, chosen: String) -> String {
    lan::apply_danmei_suggestion(&input, &chosen)
}

#[uniffi::export]
pub fn sync_danmei_closest_word(word: String) -> Option<String> {
    lan::closest_danmei_word(&word).map(str::to_owned)
}

#[uniffi::export]
pub fn sync_place_push_history(mut history: Vec<String>, rev: String) -> Vec<String> {
    Place::push_history(&mut history, &rev);
    history
}

#[uniffi::export]
pub fn sync_should_apply_scalar_setting(local_ts: u64, incoming_ts: u64) -> bool {
    lan::should_apply_scalar_setting(local_ts, incoming_ts)
}

#[uniffi::export]
pub fn sync_compare_places_json(
    local_json: Option<String>,
    incoming_json: String,
) -> Result<SyncPlaceChange, ReaderError> {
    let local: Option<Place> = match local_json {
        Some(raw) => Some(serde_json::from_str(&raw).map_err(json_err)?),
        None => None,
    };
    let incoming: Place = serde_json::from_str(&incoming_json).map_err(json_err)?;
    Ok(match lan::compare_places(local.as_ref(), &incoming) {
        PlaceChange::Apply => SyncPlaceChange::Apply,
        PlaceChange::Same => SyncPlaceChange::Same,
        PlaceChange::Older => SyncPlaceChange::Older,
        PlaceChange::Conflict => SyncPlaceChange::Conflict,
    })
}

#[uniffi::export]
pub fn sync_merge_tombstones_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: SyncTombstones = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: SyncTombstones = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

/// The names a file's marks go under: a dictionary is named by its title.
fn asset_names(kind: &str, name: String) -> Vec<String> {
    match kind {
        "dict" => hanstat_sync::sync_assets::dict_mark_names(&name),
        _ => vec![name],
    }
}

/// Apply one mutation to a serialized `LocalSyncTombstones` JSON blob using the shared state machine.
/// Supported actions: `"book_deleted_all"`, `"book_deleted_local"`, `"book_added_manual"`,
/// `"book_synced_import"`, `"book_reset"`, `"stats_reset"`, `"saved_item_deleted"`,
/// `"read_unmarked"`, `"voice_added_manual"`, `"voice_synced_import"`, `"voice_deleted"`,
/// `"asset_added"`, `"asset_deleted_all"`, `"asset_deleted_local"`, `"asset_forget"` (kind and file
/// name, or for `dict` the title), `"assets_received"` (offers), `"absorb"` (the state after a sync).
#[uniffi::export]
pub fn sync_local_tombstones_mutate_json(
    state_json: String,
    action: String,
    arg1: String,
    arg2: String,
    ts_ms: u64,
) -> Result<SyncMergeJson, ReaderError> {
    let mut state: LocalSyncTombstones = if state_json.trim().is_empty() {
        LocalSyncTombstones::default()
    } else {
        serde_json::from_str(&state_json).map_err(json_err)?
    };
    let before = state.clone();
    match action.as_str() {
        "book_deleted_all" => state.record_book_deleted_all(&arg1, ts_ms),
        "book_deleted_local" => state.record_book_deleted_local(&arg1),
        "book_added_manual" => state.record_book_added_manual(&arg1, ts_ms),
        "book_synced_import" => state.record_book_synced_import(&arg1, ts_ms),
        "book_reset" => state.record_book_reset(&arg1, ts_ms),
        "stats_reset" => state.record_stats_reset(ts_ms),
        "saved_item_deleted" => state.record_saved_item_deleted(&arg1, &arg2, ts_ms),
        "saved_item_deleted_item" => {
            let item: SavedItem = serde_json::from_str(&arg2).map_err(json_err)?;
            state.record_saved_item_deleted_item(&arg1, &item, ts_ms);
        }
        "read_unmarked" => state.record_read_unmarked(&arg1, ts_ms),
        "voice_added_manual" => state.record_voice_added_manual(&arg1, ts_ms),
        "voice_synced_import" => state.record_voice_synced_import(&arg1, ts_ms),
        "voice_deleted" => state.record_voice_deleted(&arg1, ts_ms),
        "session_deleted" => state.record_session_deleted(&arg1, ts_ms),
        "audio_deleted" => state.record_audio_deleted(&arg1, &arg2, ts_ms),
        "asset_added" => state.record_asset_added(&arg1, &asset_names(&arg1, arg2), ts_ms),
        "asset_deleted_all" => {
            state.record_asset_deleted_all(&arg1, &asset_names(&arg1, arg2), ts_ms);
        }
        "asset_deleted_local" => {
            state.record_asset_deleted_local(&arg1, &asset_names(&arg1, arg2));
        }
        "asset_forget" => state.forget_asset(&arg1, &asset_names(&arg1, arg2)),
        "assets_received" => {
            let got: Vec<lan::AssetOffer> = serde_json::from_str(&arg1).map_err(json_err)?;
            hanstat_dict::sync_files::note_received(&mut state, &got);
        }
        "absorb" => {
            let synced: LocalSyncTombstones = serde_json::from_str(&arg1).map_err(json_err)?;
            state.absorb(&synced);
        }
        "book_rekeyed" => state.record_book_rekeyed(&arg1, &arg2, ts_ms),
        other => return Err(str_err(&format!("Unknown tombstone action: {other}"))),
    }
    let changed = state != before;
    let json = serde_json::to_string(&state).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_saved_items_json(
    existing_json: String,
    incoming_json: String,
    deleted_json: Option<String>,
) -> Result<SyncMergeJson, ReaderError> {
    let mut existing: Vec<SavedItem> = serde_json::from_str(&existing_json).map_err(json_err)?;
    let incoming: Vec<SavedItem> = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let deleted: Option<BTreeMap<String, u64>> = match deleted_json {
        Some(raw) => Some(serde_json::from_str(&raw).map_err(json_err)?),
        None => None,
    };
    let changed = lan::merge_saved_items(&mut existing, &incoming, deleted.as_ref());
    let json = serde_json::to_string(&existing).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_read_books_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: Vec<ReadBookSync> = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: Vec<ReadBookSync> = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = ReadBookSync::merge(&mut local, &incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_vocabulary_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: VocabularyConfig = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: VocabularyConfig = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_lookups_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: Vec<LookupSync> = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: Vec<LookupSync> = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = lan::merge_lookups(&mut local, &incoming) > 0;
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_custom_columns_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: CustomColumnsSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: CustomColumnsSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_lastingtales_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: LastingTalesSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: LastingTalesSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_reading_plan_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: ReadingPlanSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: ReadingPlanSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

/// The Reading Path order of one language. `days` is 0 for an order made by hand.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SyncedOrder {
    pub books: Vec<String>,
    pub days: u32,
    pub floor: u8,
    pub at: u64,
}

/// `marks_json` with this device's order. `book_langs` names each book's language.
#[uniffi::export]
pub fn sync_set_order_json(
    marks_json: String,
    lang: String,
    order: SyncedOrder,
    book_langs: std::collections::HashMap<String, String>,
) -> Result<String, ReaderError> {
    let mut marks: ReadingPlanSync = serde_json::from_str(&marks_json).map_err(json_err)?;
    let mark = hanstat_sync::lan::ReinforceMark {
        days: order.days,
        floor: order.floor,
        at: order.at,
    };
    marks.set_order(&lang, &order.books, mark, |id| book_langs.get(id).cloned());
    serde_json::to_string(&marks).map_err(json_err)
}

#[uniffi::export]
pub fn sync_order_of(
    marks_json: String,
    lang: String,
    book_langs: std::collections::HashMap<String, String>,
) -> Result<Option<SyncedOrder>, ReaderError> {
    let marks: ReadingPlanSync = serde_json::from_str(&marks_json).map_err(json_err)?;
    Ok(marks
        .order(&lang, |id| book_langs.get(id).cloned())
        .map(|(books, m)| SyncedOrder {
            books,
            days: m.days,
            floor: m.floor,
            at: m.at,
        }))
}

#[uniffi::export]
pub fn sync_merge_analysis_overrides_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: AnalysisOverridesSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: AnalysisOverridesSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_hidden_recent_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: HiddenRecentSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: HiddenRecentSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_goal_history_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: GoalHistorySync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: GoalHistorySync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_custom_themes_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: CustomThemesSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: CustomThemesSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_reader_presets_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: ReaderPresetsSync = if local_json.trim().is_empty() {
        ReaderPresetsSync::default()
    } else {
        serde_json::from_str(&local_json).map_err(json_err)?
    };
    let incoming: ReaderPresetsSync = if incoming_json.trim().is_empty() {
        ReaderPresetsSync::default()
    } else {
        serde_json::from_str(&incoming_json).map_err(json_err)?
    };
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn reader_preset_make_id(existing_ids: Vec<String>, name: String, fallback_ts: u64) -> String {
    let refs: Vec<&str> = existing_ids.iter().map(String::as_str).collect();
    hanstat_reading_core::presets::make_preset_id(&refs, &name, fallback_ts)
}

#[uniffi::export]
pub fn reader_preset_sanitize_json(preset_json: String) -> Result<String, ReaderError> {
    let mut preset: hanstat_reading_core::presets::ReaderPreset =
        serde_json::from_str(&preset_json).map_err(json_err)?;
    hanstat_reading_core::presets::sanitize_preset(&mut preset);
    serde_json::to_string(&preset).map_err(json_err)
}

#[uniffi::export]
pub fn reader_preset_matches_json(
    preset_json: String,
    active_json: String,
    ignore_theme: bool,
) -> bool {
    let Ok(preset) =
        serde_json::from_str::<hanstat_reading_core::presets::ReaderPreset>(&preset_json)
    else {
        return false;
    };
    let Ok(active) =
        serde_json::from_str::<hanstat_reading_core::presets::ActiveReaderSnapshot>(&active_json)
    else {
        return false;
    };
    hanstat_reading_core::presets::preset_matches_snapshot(&preset, &active, ignore_theme)
}

#[uniffi::export]
pub fn reader_preset_summary(preset_json: String, theme_name: Option<String>) -> String {
    let Ok(preset) =
        serde_json::from_str::<hanstat_reading_core::presets::ReaderPreset>(&preset_json)
    else {
        return String::new();
    };
    hanstat_reading_core::presets::preset_summary_line(&preset, theme_name.as_deref())
}

#[uniffi::export]
pub fn sync_merge_catalogues_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncCatalogueMergeJson, ReaderError> {
    let mut local: CatalogueRegistrySync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: CatalogueRegistrySync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let (changed, rekeys) = local.merge_with_rekeys(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncCatalogueMergeJson {
        json,
        changed,
        rekeys: rekeys
            .into_iter()
            .map(|(old_book_id, new_book_id)| SyncRekeyPair {
                old_book_id,
                new_book_id,
            })
            .collect(),
    })
}

#[uniffi::export]
pub fn sync_merge_saved_words_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: SavedWordsSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: SavedWordsSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_book_style_ratings_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: BookStyleRatingsSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: BookStyleRatingsSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn sync_merge_user_dict_overrides_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: UserDictOverridesSync = serde_json::from_str(&local_json).map_err(json_err)?;
    let incoming: UserDictOverridesSync = serde_json::from_str(&incoming_json).map_err(json_err)?;
    let changed = local.merge(&incoming);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

#[uniffi::export]
pub fn dropbox_constants() -> DropboxConstants {
    DropboxConstants {
        app_key: dropbox::APP_KEY.to_owned(),
        android_redirect_uri: dropbox::ANDROID_REDIRECT_URI.to_owned(),
        oauth_authorize_url: dropbox::OAUTH_AUTHORIZE_URL.to_owned(),
        oauth_token_url: dropbox::OAUTH_TOKEN_URL.to_owned(),
        oauth_scopes: dropbox::OAUTH_SCOPES.to_owned(),
        state_version: dropbox::STATE_VERSION,
        devices_folder: dropbox::DEVICES_FOLDER.to_owned(),
        books_folder: dropbox::BOOKS_FOLDER.to_owned(),
        analysis_folder: dropbox::ANALYSIS_FOLDER.to_owned(),
        audio_folder: dropbox::AUDIO_FOLDER.to_owned(),
        voices_folder: dropbox::VOICES_FOLDER.to_owned(),
        assets_fonts_folder: dropbox::ASSETS_FONTS_FOLDER.to_owned(),
        assets_vn_bg_folder: dropbox::ASSETS_VN_BG_FOLDER.to_owned(),
        assets_goal_sound_folder: dropbox::ASSETS_GOAL_SOUND_FOLDER.to_owned(),
        assets_dicts_folder: dropbox::ASSETS_DICTS_FOLDER.to_owned(),
        legacy_android_dicts_folder: dropbox::LEGACY_ANDROID_DICTS_FOLDER.to_owned(),
        max_state_bytes: dropbox::MAX_STATE_BYTES,
        default_audio_pack_max_bytes: dropbox::DEFAULT_AUDIO_PACK_MAX_BYTES,
        max_cloud_audio_pack_bytes: dropbox::MAX_CLOUD_AUDIO_PACK_BYTES,
        max_audio_packs_per_book: dropbox::MAX_AUDIO_PACKS_PER_BOOK as u32,
        auto_audio_batch_min_files: dropbox::AUTO_AUDIO_BATCH_MIN_FILES as u32,
        auto_audio_quiet_secs: dropbox::AUTO_AUDIO_QUIET_SECS,
        audio_pack_compact_threshold: dropbox::AUDIO_PACK_COMPACT_THRESHOLD as u32,
    }
}

#[uniffi::export]
pub fn dropbox_device_state_path(device_id: String) -> String {
    dropbox::device_state_path(&device_id)
}

#[uniffi::export]
pub fn dropbox_cloud_book_path(book_id: String, format_ext: String) -> String {
    let fmt = if format_ext.eq_ignore_ascii_case("txt") {
        BookFormat::Txt
    } else {
        BookFormat::Epub
    };
    dropbox::cloud_book_path(&book_id, fmt)
}

#[uniffi::export]
pub fn dropbox_cloud_audio_pack_path(book_id: String, pack_hash: String) -> String {
    dropbox::cloud_audio_pack_path(&book_id, &pack_hash)
}

#[uniffi::export]
pub fn dropbox_cloud_analysis_path(book_id: String, hash: String) -> String {
    dropbox::cloud_analysis_path(&book_id, &hash)
}

/// Merge an incoming `AnkiKnownSync` JSON payload into the stored local JSON using
/// the shared quality-ranked merge rules (higher analyzer tier always wins; empty
/// non-Anki devices never clobber).
#[uniffi::export]
pub fn sync_merge_anki_known_json(
    local_json: String,
    incoming_json: String,
) -> Result<SyncMergeJson, ReaderError> {
    let mut local: lan::AnkiKnownSync = if local_json.trim().is_empty() {
        lan::AnkiKnownSync::default()
    } else {
        serde_json::from_str(&local_json).map_err(json_err)?
    };
    let mut incoming: lan::AnkiKnownSync = if incoming_json.trim().is_empty() {
        lan::AnkiKnownSync::default()
    } else {
        serde_json::from_str(&incoming_json).map_err(json_err)?
    };
    lan::sanitize_anki_known(&mut incoming);
    let changed = lan::merge_anki_known(&mut local, &incoming);
    lan::sanitize_anki_known(&mut local);
    let json = serde_json::to_string(&local).map_err(json_err)?;
    Ok(SyncMergeJson { json, changed })
}

/// Extract Android's local AnkiDroid words using the same `anki_words` pipeline as
/// `VocabMatcher`, tag each language with Android's true local analyzer quality tier,
/// and store them in `existing_json` (`AnkiKnownSync::record_own`): a language whose
/// decks are no longer chosen is cleared if this device wrote it, and a non-Kiwi device
/// never downgrades a synced PC Kiwi snapshot.
#[uniffi::export]
pub fn sync_build_local_anki_known_json(
    input: crate::vocab::VocabSnapshotInput,
    device_id: String,
    device_name: String,
    updated_at: u64,
    existing_json: String,
) -> Result<String, ReaderError> {
    use hanstat_reading_core::knowledge::Status;
    use hanstat_reading_core::lang::{Lang, PerLang};

    let mut per_lang: PerLang<crate::vocab::LangVocabInput> = PerLang::default();
    for bucket in &input.per_lang {
        let lang = Lang::from_code(&bucket.lang).unwrap_or(Lang::Zh);
        let dst = &mut per_lang[lang];
        dst.lang = lang.tag().to_owned();
        dst.names.extend(bucket.names.iter().cloned());
        dst.anki_new.extend(bucket.anki_new.iter().cloned());
        dst.anki_learning
            .extend(bucket.anki_learning.iter().cloned());
        dst.anki_young.extend(bucket.anki_young.iter().cloned());
        dst.anki_mature.extend(bucket.anki_mature.iter().cloned());
    }
    let extracted = crate::vocab::anki_words(&per_lang);

    let mut store: lan::AnkiKnownSync = if existing_json.trim().is_empty() {
        lan::AnkiKnownSync::default()
    } else {
        serde_json::from_str(&existing_json).unwrap_or_default()
    };

    for lang in Lang::ALL {
        let entries = &extracted[lang];
        let mut best: BTreeMap<String, Status> = BTreeMap::new();
        for (w, st) in entries {
            let trimmed = w.trim();
            if trimmed.is_empty() {
                continue;
            }
            best.entry(trimmed.to_owned())
                .and_modify(|cur| *cur = (*cur).max(*st))
                .or_insert(*st);
        }
        let mut mature = Vec::new();
        let mut young = Vec::new();
        let mut learning = Vec::new();
        let mut new_words = Vec::new();
        for (w, st) in best {
            match st {
                Status::Mature => mature.push(w),
                Status::Young => young.push(w),
                Status::Learning => learning.push(w),
                Status::New => new_words.push(w),
                _ => {}
            }
        }
        let (analyzer, _) = crate::analysis::local_analyzer_kind(lang, None);
        let candidate = lan::AnkiLangKnownSync {
            updated_at,
            quality_tier: analyzer.quality_tier(),
            analyzer: analyzer.id().to_owned(),
            source_device: device_id.clone(),
            source_name: device_name.clone(),
            cleared: false,
            mature,
            young,
            learning,
            new_words,
        };
        store.record_own(lang.tag(), candidate);
    }
    lan::sanitize_anki_known(&mut store);
    serde_json::to_string(&store).map_err(json_err)
}

/// The languages whose synced Anki words count here, by the shared rule
/// (`AnkiKnownSync::to_apply`). `own_langs`: those this device has Anki words for.
#[uniffi::export]
pub fn sync_anki_known_langs_to_apply(
    store_json: String,
    device_id: String,
    own_langs: Vec<String>,
) -> Vec<String> {
    use hanstat_reading_core::lang::Lang;
    let store: lan::AnkiKnownSync = serde_json::from_str(&store_json).unwrap_or_default();
    Lang::ALL
        .into_iter()
        .filter(|l| {
            let own = own_langs.iter().any(|o| o == l.tag());
            let tier = own.then(|| {
                crate::analysis::local_analyzer_kind(*l, None)
                    .0
                    .quality_tier()
            });
            store.to_apply(l.tag(), &device_id, tier).is_some()
        })
        .map(|l| l.tag().to_owned())
        .collect()
}

/// Forget the Anki words of other devices (`AnkiKnownSync::dismiss_others`).
#[uniffi::export]
pub fn sync_dismiss_anki_known_json(store_json: String, device_id: String, now_ms: u64) -> String {
    let mut store: lan::AnkiKnownSync = serde_json::from_str(&store_json).unwrap_or_default();
    store.dismiss_others(&device_id, now_ms);
    serde_json::to_string(&store).unwrap_or_default()
}

/// The stored words as other devices get them, or nothing.
#[uniffi::export]
pub fn sync_anki_known_for_sync_json(store_json: String) -> Option<String> {
    let store: lan::AnkiKnownSync = serde_json::from_str(&store_json).ok()?;
    serde_json::to_string(&store.for_sync()?).ok()
}

/// The analyses on Dropbox that no device names any more
/// (`analysis::obsolete_analysis_paths`). `listed_ms`: when each was uploaded.
#[uniffi::export]
pub fn dropbox_obsolete_analysis_paths(
    listed: Vec<String>,
    listed_ms: Vec<u64>,
    kept: Vec<String>,
    now_ms: u64,
) -> Vec<String> {
    let listed: Vec<(String, u64)> = listed.into_iter().zip(listed_ms).collect();
    hanstat_sync::analysis::obsolete_analysis_paths(&listed, &kept, now_ms)
}

/// Compare two `AnalysisMeta` JSON strings using the shared quality-wins precedence rule.
#[uniffi::export]
pub fn sync_analysis_meta_beats(incoming_json: String, current_json: Option<String>) -> bool {
    let Ok(incoming) = serde_json::from_str::<hanstat_sync::analysis::AnalysisMeta>(&incoming_json)
    else {
        return false;
    };
    if !hanstat_sync::analysis::is_valid_analysis_meta(&incoming) {
        return false;
    }
    let current = current_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<hanstat_sync::analysis::AnalysisMeta>(s).ok());
    incoming.beats_opt(current.as_ref())
}

#[uniffi::export]
pub fn dropbox_base64url_no_pad(bytes: Vec<u8>) -> String {
    dropbox::base64url_no_pad(&bytes)
}

#[uniffi::export]
pub fn dropbox_pkce_challenge(verifier: String) -> String {
    dropbox::pkce_challenge(&verifier)
}

#[uniffi::export]
pub fn dropbox_generate_pkce_pair() -> Result<DropboxPkcePair, ReaderError> {
    let (verifier, challenge) =
        dropbox::generate_pkce_pair().map_err(|detail| ReaderError::Open { detail })?;
    Ok(DropboxPkcePair {
        verifier,
        challenge,
    })
}

#[uniffi::export]
pub fn dropbox_authorize_url(
    redirect_uri: String,
    code_challenge: String,
    state: String,
) -> String {
    dropbox::authorize_url(&redirect_uri, &code_challenge, &state)
}

#[uniffi::export]
pub fn dropbox_api_arg_header(raw_json: String) -> String {
    dropbox::api_arg_header(&raw_json)
}

#[derive(uniffi::Record)]
pub struct DropboxDeviceState {
    pub json: String,
    /// What was left out, for the user.
    pub notes: Vec<String>,
}

/// What a device wrote for the others. `extra`: its second file.
#[uniffi::export]
pub fn dropbox_read_device_state(
    json: Vec<u8>,
    extra: Option<Vec<u8>>,
) -> Result<DropboxDeviceState, ReaderError> {
    let read = dropbox::read_device_state(&json, extra.as_deref());
    let (state, notes) = read.map_err(|detail| ReaderError::Open { detail })?;
    let json = serde_json::to_string(&state).map_err(json_err)?;
    Ok(DropboxDeviceState { json, notes })
}

#[derive(uniffi::Record)]
pub struct DropboxUpload {
    pub main: Vec<u8>,
    pub extra: Option<Vec<u8>>,
    pub left_out: Vec<String>,
}

#[uniffi::export]
pub fn dropbox_device_upload(raw_json: String) -> Result<DropboxUpload, ReaderError> {
    let read = hanstat_reading_core::salvage::read(raw_json.as_bytes());
    let (mut state, _): (DeviceCloudState, _) = read.map_err(json_err)?;
    dropbox::sanitize_device_state(&mut state);
    dropbox::validate_device_state(&state).map_err(str_err)?;
    let upload =
        dropbox::device_upload(&mut state).map_err(|detail| ReaderError::Open { detail })?;
    Ok(DropboxUpload {
        main: upload.main,
        extra: upload.extra,
        left_out: upload.left_out,
    })
}

#[uniffi::export]
pub fn dropbox_obsolete_audio_pack_paths(
    book_id: String,
    old_packs_json: String,
    new_packs_json: String,
    other_device_packs_json: String,
) -> Result<Vec<String>, ReaderError> {
    let old_packs: Vec<CloudAudioPack> = serde_json::from_str(&old_packs_json).map_err(json_err)?;
    let new_packs: Vec<CloudAudioPack> = serde_json::from_str(&new_packs_json).map_err(json_err)?;
    let other_packs: Vec<CloudAudioPack> =
        serde_json::from_str(&other_device_packs_json).map_err(json_err)?;
    Ok(dropbox::obsolete_audio_pack_paths(
        &book_id,
        &old_packs,
        &new_packs,
        &other_packs,
    ))
}

#[uniffi::export]
pub fn dropbox_should_upload_audio_batch(
    manual: bool,
    is_active_reader_book: bool,
    missing_rel_paths: Vec<String>,
    newest_mtime_secs: Option<u64>,
    now_secs: u64,
) -> bool {
    let refs: Vec<&str> = missing_rel_paths.iter().map(String::as_str).collect();
    dropbox::should_upload_audio_batch(
        manual,
        is_active_reader_book,
        &refs,
        newest_mtime_secs,
        now_secs,
    )
}

#[uniffi::export]
pub fn dropbox_build_audio_pack_zips(
    files: Vec<DropboxAudioPackFileInput>,
    staging_dir: String,
    max_pack_bytes: u64,
) -> Result<Vec<DropboxBuiltAudioPack>, ReaderError> {
    let pairs: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|f| (f.rel_path, PathBuf::from(f.file_path)))
        .collect();
    let built: Vec<(CloudAudioPack, PathBuf)> =
        dropbox::build_audio_pack_zips_to_dir(&pairs, Path::new(&staging_dir), max_pack_bytes)
            .map_err(|detail| ReaderError::Open { detail })?;
    Ok(built
        .into_iter()
        .map(|(meta, path)| DropboxBuiltAudioPack {
            hash: meta.hash,
            bytes: meta.bytes,
            files: meta.files,
            zip_path: path.to_string_lossy().into_owned(),
        })
        .collect())
}

#[uniffi::export]
pub fn dropbox_extract_audio_pack_zip(
    zip_path: String,
    expected_hash: String,
    target_dir: String,
) -> Result<u32, ReaderError> {
    let n = dropbox::extract_audio_pack_zip_to_dir(
        Path::new(&zip_path),
        &expected_hash,
        Path::new(&target_dir),
    )
    .map_err(|detail| ReaderError::Open { detail })?;
    Ok(n as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tombstones_and_saved_items_round_trip_json() {
        let book = "ab".repeat(32);
        let merged = sync_merge_tombstones_json(
            format!(r#"{{"unmarked_read":{{"{book}":10000}}}}"#),
            format!(r#"{{"unmarked_read":{{"{book}":40000}}}}"#),
        )
        .unwrap();
        assert!(merged.changed);
        assert!(merged.json.contains("40000"));

        let saved = sync_merge_saved_items_json(
            r#"[{"id":"1","spine":0,"start":5,"end":10,"passage":"渡口","note":"","updated_at":100}]"#.into(),
            r#"[{"id":"1","spine":0,"start":5,"end":10,"passage":"渡口","note":"ferry","updated_at":200}]"#.into(),
            None,
        )
        .unwrap();
        assert!(saved.changed);
        assert!(saved.json.contains("ferry"));

        let mut_res = sync_local_tombstones_mutate_json(
            String::new(),
            "book_deleted_all".into(),
            book.clone(),
            String::new(),
            5000,
        )
        .unwrap();
        assert!(mut_res.changed);
        assert!(mut_res.json.contains(&book));
    }

    #[test]
    fn pake_client_bridge_matches_vector() {
        let code = "jade-lotus-shizun".to_owned();
        let cert = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned();
        let client =
            LanPakeClient::start_with_exponent_hex(code.clone(), "123456789abcdef0".into())
                .unwrap();
        let server = pake::ServerHandshake::respond_with_exponent(
            &code,
            &cert,
            &client.client_pub_hex(),
            &pake::ClientHandshake::start_with_exponent_hex(&code, "fedcba9876543210")
                .map(|_| 0xfedc_ba98_7654_3210u64)
                .unwrap()
                .into(),
        )
        .unwrap();
        let macs = client.finish(cert, server.server_pub_hex).unwrap();
        assert_eq!(
            macs.client_mac,
            "f0365a751ca3c990e1c53d922457a0863dac4c334abc0a24b80d8a3c3eb7020b"
        );
        assert_eq!(
            macs.server_mac,
            "23e81442707bdc0954347458e0a2df459fc258256181fbb4eee487d4371deb6d"
        );
    }

    #[test]
    fn reader_presets_uniffi_helpers_round_trip() {
        let id = reader_preset_make_id(vec!["preset-novel".into()], "Novel".into(), 100);
        assert_eq!(id, "preset-novel-2");

        let raw = r#"{"id":"preset-novel","name":"Night Novel","typography":{"font_size":22,"line_spacing_hundredths":180,"margins_h_hundredths":100,"margins_v_hundredths":100},"layout":{"mode":"single_page"},"theme":{"id":"catppuccin-mocha","follow_app_theme":false},"updated_at":1000}"#;
        let clean = reader_preset_sanitize_json(raw.into()).unwrap();
        assert_eq!(
            reader_preset_summary(clean.clone(), Some("Mocha".into())),
            "Serif · 22 · 1.8× · 1 Pg · Mocha"
        );
        let active = r#"{"typography":{"font_size":22,"line_spacing_hundredths":180,"margins_h_hundredths":100,"margins_v_hundredths":100},"layout":{"mode":"single_page"},"theme":{"id":"paper","follow_app_theme":false}}"#;
        assert!(!reader_preset_matches_json(
            clean.clone(),
            active.into(),
            false
        ));
        assert!(reader_preset_matches_json(clean, active.into(), true));

        let merged =
            sync_merge_reader_presets_json(String::new(), format!(r#"{{"presets":[{raw}]}}"#))
                .unwrap();
        assert!(merged.changed);
        assert!(merged.json.contains("preset-novel"));
    }
}
