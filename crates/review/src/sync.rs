//! Sync for Review cards, decks, note types, review history, and media across
//! LAN and Dropbox.
//!
//! Design guarantees:
//! - Reviews are append-only (union by id, respecting `gone` tombstones for
//!   undone answers) and leave the device in closed, zstd-compressed packs so a
//!   day's study sends kilobytes instead of the whole history.
//! - After merging reviews or parameters, every affected card's FSRS-7 memory
//!   is replayed from the merged review log (`Model::replay`, Rule 9) while
//!   keeping the synced `due_day` (so floating-point differences between CPUs
//!   never cause dates to drift).
//! - Notes, decks, and rules merge per-field by newest timestamp with
//!   deterministic tie-breaking; joining two offline devices in either order
//!   yields the exact same state.
//! - Any undo step touching a row modified by sync is dropped so Undo can never
//!   revert a synced change.

use crate::day::DAY;
use crate::desk::Places;
use crate::memory::{self, Models};
use crate::rules::Rules;
use crate::store::{
    Act, Card, Deck, How, Kind, Look, Memory, Note, Params, Phase, Review, Role, Source, Store,
    Template, get, lang as read_lang, made_at, now_ms,
};
use crate::{Error, Result, media, said, search, today, undo};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::salvage;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

pub const SYNC_VERSION: u32 = 1;
pub const DEFAULT_REVIEWS_PER_PACK: usize = 5_000;
const MAX_STATE_UNPACK_BYTES: u64 = 128 * 1024 * 1024;
const MAX_REVIEWS_UNPACK_BYTES: u64 = 64 * 1024 * 1024;
const BUCKET_DAYS: i32 = 30;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatePack {
    pub version: u32,
    pub device: String,
    pub sent_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<Rules>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rules_times: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decks: Vec<SyncDeck>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<SyncKind>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<SyncNote>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<SyncCard>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<SyncParams>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<SyncGone>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncDeck {
    pub id: i64,
    pub parent: Option<i64>,
    pub name: String,
    pub lang: Option<String>,
    pub options: serde_json::Map<String, Value>,
    pub place: i64,
    pub paused: bool,
    #[serde(default)]
    pub times: BTreeMap<String, i64>,
    pub changed: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncKind {
    pub id: i64,
    pub name: String,
    pub cloze: bool,
    pub fields: Vec<String>,
    pub roles: Vec<Role>,
    pub templates: Vec<Template>,
    pub css: String,
    pub look: Look,
    pub original: Value,
    pub changed: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncNote {
    pub id: i64,
    pub guid: String,
    pub kind: i64,
    pub lang: Option<String>,
    pub fields: Vec<String>,
    pub tags: Vec<String>,
    pub media: BTreeMap<String, String>,
    pub source: Option<Source>,
    pub imported: Option<i64>,
    pub taken: Option<i64>,
    #[serde(default)]
    pub times: BTreeMap<String, i64>,
    pub changed: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncMemory {
    pub stability: f64,
    pub difficulty: f64,
    pub stability_fast: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncCard {
    pub id: i64,
    pub note: i64,
    pub ord: u32,
    pub deck: i64,
    pub place: i64,
    pub due_day: Option<i32>,
    pub due_at: Option<i64>,
    pub last_at: Option<i64>,
    pub days: f64,
    pub memory: Option<SyncMemory>,
    pub reps: u32,
    pub lapses: u32,
    pub paused: bool,
    pub hidden: Option<i32>,
    pub flag: u8,
    pub changed: i64,
    #[serde(default)]
    pub phase: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncParams {
    pub lang: Option<String>,
    pub weights: Vec<f32>,
    pub fitted: i64,
    pub reviews: u32,
    pub before: f64,
    pub after: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncGone {
    pub id: i64,
    pub what: String,
    pub at: i64,
    pub lang: Option<String>,
}

/// Compact wire form of one review log row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncReview(
    pub i64,         // id
    pub i64,         // card
    pub i32,         // day
    pub u8,          // how
    pub u8,          // rating
    pub u32,         // took_ms
    pub f64,         // days_before
    pub f64,         // days_after
    pub Option<i32>, // due_day
);

impl From<&Review> for SyncReview {
    fn from(r: &Review) -> Self {
        Self(
            r.id,
            r.card,
            r.day,
            r.how as u8,
            r.rating,
            r.took_ms,
            r.days_before,
            r.days_after,
            r.due_day,
        )
    }
}

impl From<&SyncReview> for Review {
    fn from(r: &SyncReview) -> Self {
        Self {
            id: r.0,
            card: r.1,
            day: r.2,
            how: How::read(r.3),
            rating: r.4,
            took_ms: r.5,
            days_before: r.6,
            days_after: r.7,
            due_day: r.8,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewPack {
    pub version: u32,
    pub device: String,
    pub reviews: Vec<SyncReview>,
}

/// Order-independent digest of one 30-day review bucket (used for fast LAN diff).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewBucket {
    pub bucket: i32,
    pub count: u32,
    /// At most `i64::MAX`: JSON on Android has no larger whole numbers, and
    /// phones up to 2026.12.28.00 pass this through it.
    pub xor_hash: u64,
    pub sum_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    pub hash: String,
    pub ending: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeStats {
    pub decks: usize,
    pub kinds: usize,
    pub notes: usize,
    pub cards: usize,
    pub reviews: usize,
    pub params: usize,
    pub deleted: usize,
    pub undo_dropped: usize,
}

impl MergeStats {
    fn add(&mut self, o: Self) {
        self.decks += o.decks;
        self.kinds += o.kinds;
        self.notes += o.notes;
        self.cards += o.cards;
        self.reviews += o.reviews;
        self.params += o.params;
        self.deleted += o.deleted;
        self.undo_dropped += o.undo_dropped;
    }

    pub fn any(&self) -> bool {
        self.decks > 0
            || self.kinds > 0
            || self.notes > 0
            || self.cards > 0
            || self.reviews > 0
            || self.params > 0
            || self.deleted > 0
    }
}

/// Returns or generates the stable 16-hex sync device ID stored in `meta`.
pub fn device_id(store: &mut Store) -> Result<String> {
    if let Some(id) = get(store, "sync.device_id")?
        && is_device_id(&id)
    {
        return Ok(id);
    }
    let mut raw = [0u8; 8];
    let _ = getrandom::fill(&mut raw);
    let id: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let out = id.clone();
    store.write(|act| act.set("sync.device_id", &id))?;
    Ok(out)
}

pub fn read_device_id(db: &Connection) -> Result<Option<String>> {
    Ok(get(db, "sync.device_id")?.filter(|s| is_device_id(s)))
}

fn is_device_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_valid_media_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const HASH_BITS: u64 = i64::MAX as u64;

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub fn encode_state(pack: &StatePack) -> Result<Vec<u8>> {
    let raw = serde_json::to_vec(pack)?;
    let mut out = Vec::new();
    zstd::stream::copy_encode(&raw[..], &mut out, 3)?;
    Ok(out)
}

/// The pack, and how many entries of it can't be read and were left out.
pub fn decode_state(bytes: &[u8]) -> Result<(StatePack, usize)> {
    let raw = decode_zstd_bounded(bytes, MAX_STATE_UNPACK_BYTES)?;
    Ok(salvage::read(&raw)?)
}

pub fn encode_reviews(pack: &ReviewPack) -> Result<Vec<u8>> {
    let raw = serde_json::to_vec(pack)?;
    let mut out = Vec::new();
    zstd::stream::copy_encode(&raw[..], &mut out, 3)?;
    Ok(out)
}

/// The pack, and how many entries of it can't be read and were left out.
pub fn decode_reviews(bytes: &[u8]) -> Result<(ReviewPack, usize)> {
    let raw = decode_zstd_bounded(bytes, MAX_REVIEWS_UNPACK_BYTES)?;
    Ok(salvage::read(&raw)?)
}

fn decode_zstd_bounded(bytes: &[u8], limit: u64) -> Result<Vec<u8>> {
    let dec = zstd::stream::Decoder::new(bytes).map_err(|_| Error::Damaged)?;
    let mut out = Vec::new();
    dec.take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|_| Error::Damaged)?;
    if out.len() as u64 > limit {
        return said("The synced review data is too large.");
    }
    Ok(out)
}

/// Content fingerprint of a state pack (ignoring `sent_at` and `device`), so
/// Dropbox skips re-uploading `state-<device>.zst` when nothing changed.
pub fn state_fingerprint(pack: &StatePack) -> Result<String> {
    let mut canonical = pack.clone();
    canonical.sent_at = 0;
    canonical.device.clear();
    let raw = serde_json::to_vec(&canonical)?;
    Ok(sha256_hex(&raw))
}

pub fn export_state(db: &Connection, device: &str) -> Result<StatePack> {
    let rules = Rules::read(db)?;
    let rules_times = Rules::read_times(db)?;
    let mut decks: Vec<SyncDeck> = Deck::all(db)?
        .into_iter()
        .map(|d| SyncDeck {
            id: d.id,
            parent: d.parent,
            name: d.name,
            lang: d.lang.map(|l| l.tag().to_owned()),
            options: d.options,
            place: d.place,
            paused: d.paused,
            times: d.times,
            changed: d.changed,
        })
        .collect();
    decks.sort_by_key(|d| d.id);

    let mut kinds: Vec<SyncKind> = Kind::all(db)?
        .into_iter()
        .map(|k| SyncKind {
            id: k.id,
            name: k.name,
            cloze: k.cloze,
            fields: k.fields,
            roles: k.roles,
            templates: k.templates,
            css: k.css,
            look: k.look,
            original: k.original,
            changed: k.changed,
        })
        .collect();
    kinds.sort_by_key(|k| k.id);

    let notes: Vec<SyncNote> = Note::all(db)?
        .into_iter()
        .map(|n| SyncNote {
            id: n.id,
            guid: n.guid,
            kind: n.kind,
            lang: n.lang.map(|l| l.tag().to_owned()),
            fields: n.fields,
            tags: n.tags,
            media: n.media,
            source: n.source,
            imported: n.imported,
            taken: n.taken,
            times: n.times,
            changed: n.changed,
        })
        .collect();

    let cards: Vec<SyncCard> = Card::all(db)?
        .into_iter()
        .map(|c| SyncCard {
            id: c.id,
            note: c.note,
            ord: c.ord,
            deck: c.deck,
            place: c.place,
            due_day: c.due_day,
            due_at: c.due_at,
            last_at: c.last_at,
            days: c.days,
            memory: c.memory.map(|m| SyncMemory {
                stability: m.stability,
                difficulty: m.difficulty,
                stability_fast: m.stability_fast,
            }),
            reps: c.reps,
            lapses: c.lapses,
            paused: c.paused,
            hidden: c.hidden,
            flag: c.flag,
            changed: c.changed,
            phase: c.phase.number(),
        })
        .collect();

    let mut params_out = Vec::new();
    for lang in Lang::ALL.into_iter().map(Some).chain([None]) {
        if let Some(p) = Params::read(db, lang)? {
            params_out.push(SyncParams {
                lang: p.lang.map(|l| l.tag().to_owned()),
                weights: p.weights,
                fitted: p.fitted,
                reviews: p.reviews,
                before: p.before,
                after: p.after,
            });
        }
    }

    let mut gone = Vec::new();
    {
        let mut q = db.prepare(
            "SELECT id,what,at,lang FROM gone
             WHERE what IN ('deck','kind','note','card','review')
             ORDER BY what,id",
        )?;
        let rows = q.query_map([], |r| {
            Ok(SyncGone {
                id: r.get(0)?,
                what: r.get(1)?,
                at: r.get(2)?,
                lang: r.get(3)?,
            })
        })?;
        for row in rows {
            gone.push(row?);
        }
    }

    Ok(StatePack {
        version: SYNC_VERSION,
        device: device.to_owned(),
        sent_at: now_ms(),
        rules: Some(rules),
        rules_times,
        decks,
        kinds,
        notes,
        cards,
        params: params_out,
        gone,
    })
}

/// Computes per-30-day-bucket digests of the review table for fast LAN diff.
pub fn review_buckets(db: &Connection) -> Result<Vec<ReviewBucket>> {
    let mut map: BTreeMap<i32, ReviewBucket> = BTreeMap::new();
    let mut q = db.prepare("SELECT day,id FROM reviews ORDER BY day,id")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let day: i32 = r.get(0)?;
        let id: i64 = r.get(1)?;
        let bucket = day.div_euclid(BUCKET_DAYS);
        let entry = map.entry(bucket).or_insert(ReviewBucket {
            bucket,
            count: 0,
            xor_hash: 0,
            sum_id: 0,
        });
        entry.count = entry.count.saturating_add(1);
        entry.xor_hash ^= splitmix64(id as u64) & HASH_BITS;
        entry.sum_id = entry.sum_id.wrapping_add(id);
    }
    Ok(map.into_values().collect())
}

/// Returns buckets that exist in `local` and differ from (or are absent in) `remote`.
pub fn diff_buckets(local: &[ReviewBucket], remote: &[ReviewBucket]) -> Vec<i32> {
    // Versions up to 2026.12.28.00 send all 64 bits of the hash.
    let same_bits = |b: &ReviewBucket| ReviewBucket {
        xor_hash: b.xor_hash & HASH_BITS,
        ..*b
    };
    let remote_map: HashMap<i32, ReviewBucket> =
        remote.iter().map(|b| (b.bucket, same_bits(b))).collect();
    local
        .iter()
        .filter(|b| remote_map.get(&b.bucket) != Some(&same_bits(b)))
        .map(|b| b.bucket)
        .collect()
}

/// Exports reviews belonging to `buckets` in chunks of `max_per_pack`.
pub fn export_reviews_in_buckets(
    db: &Connection,
    device: &str,
    buckets: &[i32],
    max_per_pack: usize,
) -> Result<Vec<ReviewPack>> {
    if buckets.is_empty() {
        return Ok(vec![]);
    }
    let want: HashSet<i32> = buckets.iter().copied().collect();
    let max_per_pack = max_per_pack.max(1);
    let mut packs = Vec::new();
    let mut current = Vec::new();
    let mut q = db.prepare("SELECT * FROM reviews ORDER BY id")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let rev = Review::row(r)?;
        if !want.contains(&rev.day.div_euclid(BUCKET_DAYS)) {
            continue;
        }
        current.push(SyncReview::from(&rev));
        if current.len() >= max_per_pack {
            packs.push(ReviewPack {
                version: SYNC_VERSION,
                device: device.to_owned(),
                reviews: std::mem::take(&mut current),
            });
        }
    }
    if !current.is_empty() {
        packs.push(ReviewPack {
            version: SYNC_VERSION,
            device: device.to_owned(),
            reviews: current,
        });
    }
    Ok(packs)
}

/// One closed, compressed review pack ready to upload to Dropbox.
pub struct ClosedReviewPack {
    pub name: String,
    pub bytes: Vec<u8>,
    pub review_ids: Vec<i64>,
}

/// Packs only reviews in `sync_unpacked` into closed, zstd-compressed packs.
pub fn build_unpacked_review_packs(
    db: &Connection,
    device: &str,
    max_per_pack: usize,
) -> Result<Vec<ClosedReviewPack>> {
    let max_per_pack = max_per_pack.max(1);
    let mut all = Vec::new();
    {
        let mut q = db.prepare(
            "SELECT r.* FROM reviews r
             JOIN sync_unpacked u ON u.id=r.id
             ORDER BY r.id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            all.push(Review::row(r)?);
        }
    }
    let mut out = Vec::new();
    for chunk in all.chunks(max_per_pack) {
        let first_id = chunk.first().map_or(0, |r| r.id);
        let last_id = chunk.last().map_or(0, |r| r.id);
        let pack = ReviewPack {
            version: SYNC_VERSION,
            device: device.to_owned(),
            reviews: chunk.iter().map(SyncReview::from).collect(),
        };
        let bytes = encode_reviews(&pack)?;
        let hash = &sha256_hex(&bytes)[..16];
        let name = format!("rev-{device}-{first_id:x}-{last_id:x}-{hash}.zst");
        out.push(ClosedReviewPack {
            name,
            bytes,
            review_ids: chunk.iter().map(|r| r.id).collect(),
        });
    }
    Ok(out)
}

/// Records an uploaded Dropbox review pack and clears its ids from `sync_unpacked`.
pub fn mark_pack_uploaded(
    store: &mut Store,
    name: &str,
    device: &str,
    review_ids: &[i64],
) -> Result<()> {
    store.write(|act| {
        act.execute(
            "INSERT OR REPLACE INTO sync_packs VALUES(?1,?2,?3,?4)",
            params![name, device, review_ids.len() as i64, now_ms()],
        )?;
        let mut del = act.prepare_cached("DELETE FROM sync_unpacked WHERE id=?1")?;
        for &id in review_ids {
            del.execute([id])?;
        }
        Ok(())
    })
}

/// Names of Dropbox review packs already uploaded or applied locally.
pub fn seen_packs(db: &Connection) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    let mut q = db.prepare("SELECT name FROM sync_packs")?;
    for row in q.query_map([], |r| r.get::<_, String>(0))? {
        out.insert(row?);
    }
    Ok(out)
}

/// Last uploaded state fingerprint (to avoid redundant Dropbox uploads).
pub fn last_state_fingerprint(db: &Connection) -> Result<Option<String>> {
    get(db, "sync.state_fp")
}

pub fn set_last_state_fingerprint(store: &mut Store, fp: &str) -> Result<()> {
    store.write(|act| act.set("sync.state_fp", fp))
}

/// Lists all intact local media files.
pub fn list_media(db: &Connection, dir: &Path) -> Result<Vec<MediaItem>> {
    let mut out = Vec::new();
    let mut q = db.prepare("SELECT hash,ending,size FROM media ORDER BY hash")?;
    let rows = q.query_map([], |r| {
        Ok(MediaItem {
            hash: r.get(0)?,
            ending: r.get(1)?,
            size: r.get(2)?,
        })
    })?;
    for item in rows {
        let item = item?;
        if !is_valid_media_hash(&item.hash) {
            continue;
        }
        let path = dir.join(&item.hash[..2]).join(&item.hash);
        if std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == item.size) {
            out.push(item);
        }
    }
    Ok(out)
}

/// Media hashes referenced by notes or note-type templates that are missing on disk.
pub fn needed_media(db: &Connection, dir: &Path) -> Result<Vec<String>> {
    let mut referenced = BTreeSet::new();
    for sql in [
        "SELECT DISTINCT m.value FROM notes n, json_each(n.media) m",
        "SELECT DISTINCT m.value FROM kinds k, json_each(k.original,'$.media') m",
    ] {
        let mut q = db.prepare(sql)?;
        for row in q.query_map([], |r| r.get::<_, String>(0))? {
            let h = row?;
            if is_valid_media_hash(&h) {
                referenced.insert(h);
            }
        }
    }
    let mut db_media: HashMap<String, u64> = HashMap::new();
    {
        let mut q = db.prepare("SELECT hash, size FROM media")?;
        for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?)))? {
            let (h, sz) = row?;
            db_media.insert(h, sz);
        }
    }
    let mut missing = Vec::new();
    for h in referenced {
        let Some(&expected_size) = db_media.get(&h) else {
            missing.push(h);
            continue;
        };
        let path = dir.join(&h[..2]).join(&h);
        let ok = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == expected_size);
        if !ok {
            missing.push(h);
        }
    }
    Ok(missing)
}

/// Verifies `bytes` against `expected_hash`, writes atomically into `review-media`,
/// and registers it in the `media` table. Returns `true` if newly stored.
pub fn store_media_bytes(
    store: &mut Store,
    dir: &Path,
    expected_hash: &str,
    ending: &str,
    bytes: &[u8],
) -> Result<bool> {
    if !is_valid_media_hash(expected_hash) {
        return said("Invalid review media hash.");
    }
    if bytes.len() as u64 > media::LARGEST {
        return said("Review media file exceeds 50 MB limit.");
    }
    if sha256_hex(bytes) != expected_hash {
        return said("Review media checksum mismatch.");
    }
    let clean_ending: String = ending
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(5)
        .collect::<String>()
        .to_ascii_lowercase();
    let name = if clean_ending.is_empty() {
        expected_hash.to_owned()
    } else {
        format!("{expected_hash}.{clean_ending}")
    };
    let stored = media::write(dir, &name, bytes)?;
    store.write(|act| {
        let existed = media::find(act, &stored.hash)?.is_some();
        media::add(act, &stored)?;
        Ok(!existed)
    })
}

/// Reads the raw bytes of one local review media file by content hash.
pub fn read_media_bytes(dir: &Path, hash: &str) -> Result<Option<Vec<u8>>> {
    if !is_valid_media_hash(hash) {
        return Ok(None);
    }
    let path = dir.join(&hash[..2]).join(hash);
    match std::fs::read(&path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Deterministic comparison when two timestamps are equal so both devices pick
/// the exact same winning value regardless of sync order.
fn incoming_wins_value(
    local_time: i64,
    incoming_time: i64,
    local_val: &Value,
    incoming_val: &Value,
) -> bool {
    if incoming_time != local_time {
        return incoming_time > local_time;
    }
    if local_val == incoming_val {
        return false;
    }
    let a = serde_json::to_string(local_val).unwrap_or_default();
    let b = serde_json::to_string(incoming_val).unwrap_or_default();
    b > a
}

fn pick_part<T: Serialize + Clone + PartialEq>(
    local_time: i64,
    incoming_time: i64,
    local: &T,
    incoming: &T,
) -> (T, i64, bool) {
    if local == incoming {
        return (local.clone(), local_time.max(incoming_time), false);
    }
    let lv = serde_json::to_value(local).unwrap_or(Value::Null);
    let iv = serde_json::to_value(incoming).unwrap_or(Value::Null);
    if incoming_wins_value(local_time, incoming_time, &lv, &iv) {
        (incoming.clone(), incoming_time, true)
    } else {
        (local.clone(), local_time, false)
    }
}

/// Merges one or more remote `StatePack`s and `ReviewPack`s into `store` in one
/// atomic transaction.
///
/// - `review_packs`: `(optional_cloud_pack_name, pack)`. When `Some(name)` is
///   given, the pack is recorded in `sync_packs` and its review IDs are removed
///   from `sync_unpacked`. When `None` (LAN sync), newly received reviews are
///   added to `sync_unpacked` so a device that also uses Dropbox propagates them.
pub fn merge_all(
    store: &mut Store,
    states: &[StatePack],
    review_packs: &[(Option<&str>, &ReviewPack)],
) -> Result<MergeStats> {
    store.quietly(|act| merge_in_act(act, states, review_packs))
}

/// Packs from another device as they came: states, and reviews with their name
/// if they are from Dropbox.
#[derive(Default)]
pub struct Received {
    pub states: Vec<Vec<u8>>,
    pub reviews: Vec<(Option<String>, Vec<u8>)>,
}

/// Merge all that can be read. What can't is told in `problems`. Reviews from
/// Dropbox that did not all arrive are asked for again next time.
pub fn merge_received(
    store: &mut Store,
    received: &Received,
    problems: &mut Vec<String>,
) -> MergeStats {
    let mut left_out = 0;
    let mut states = Vec::new();
    for bytes in &received.states {
        match decode_state(bytes) {
            Ok((pack, bad)) => {
                left_out += bad;
                states.push(pack);
            }
            Err(e) => tell(problems, format!("The cards could not be read: {e}")),
        }
    }
    let mut packs: Vec<(Option<&str>, ReviewPack)> = Vec::new();
    let mut again = Vec::new();
    for (name, bytes) in &received.reviews {
        match decode_reviews(bytes) {
            Ok((pack, bad)) => {
                left_out += bad;
                if bad > 0 {
                    again.extend(name.as_deref());
                }
                packs.push((name.as_deref(), pack));
            }
            Err(e) => tell(problems, format!("Some reviews could not be read: {e}")),
        }
    }
    if left_out > 0 {
        tell(
            problems,
            format!("{left_out} entries could not be read and were left out."),
        );
    }
    if states.is_empty() && packs.is_empty() {
        return MergeStats::default();
    }
    let refs: Vec<(Option<&str>, &ReviewPack)> = packs.iter().map(|(n, p)| (*n, p)).collect();
    let stats = merge_all(store, &states, &refs).unwrap_or_else(|_| {
        // Find what doesn't fit, so that the rest arrives.
        let mut stats = MergeStats::default();
        for state in &states {
            match merge_state(store, state) {
                Ok(s) => stats.add(s),
                Err(e) => tell(problems, format!("Some cards could not be saved: {e}")),
            }
        }
        for (name, pack) in &refs {
            match merge_reviews(store, pack, *name) {
                Ok(s) => stats.add(s),
                Err(e) => tell(problems, format!("Some reviews could not be saved: {e}")),
            }
        }
        stats
    });
    if !again.is_empty() {
        let forgotten = store.write(|act| {
            for name in again {
                act.execute("DELETE FROM sync_packs WHERE name=?1", [name])?;
            }
            Ok(())
        });
        if let Err(e) = forgotten {
            tell(problems, e.to_string());
        }
    }
    stats
}

/// The same problem is told once.
fn tell(problems: &mut Vec<String>, problem: String) {
    if !problems.contains(&problem) {
        problems.push(problem);
    }
}

/// Merges a single `StatePack`.
pub fn merge_state(store: &mut Store, pack: &StatePack) -> Result<MergeStats> {
    merge_all(store, std::slice::from_ref(pack), &[])
}

/// Merges a single `ReviewPack`.
pub fn merge_reviews(
    store: &mut Store,
    pack: &ReviewPack,
    cloud_pack_name: Option<&str>,
) -> Result<MergeStats> {
    merge_all(store, &[], &[(cloud_pack_name, pack)])
}

/// Merges another open SQLite `review.db` into `store` (used by `.yedubak` Merge restore).
pub fn merge_from_db(store: &mut Store, other: &Connection) -> Result<MergeStats> {
    let state = export_state(other, "backup")?;
    let mut reviews = Vec::new();
    {
        let mut q = other.prepare("SELECT * FROM reviews ORDER BY id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            reviews.push(SyncReview::from(&Review::row(r)?));
        }
    }
    let mut media_rows: Vec<(String, String, u64, i64)> = Vec::new();
    {
        let mut q = other.prepare("SELECT hash, ending, size, added FROM media")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            media_rows.push((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
        }
    }
    let pack = ReviewPack {
        version: SYNC_VERSION,
        device: "backup".into(),
        reviews,
    };
    let stats = merge_all(store, &[state], &[(None, &pack)])?;
    if !media_rows.is_empty() {
        store.quietly(|act| {
            let mut put = act.prepare_cached("INSERT OR IGNORE INTO media VALUES(?1,?2,?3,?4)")?;
            for (hash, ending, size, added) in &media_rows {
                if is_valid_media_hash(hash) {
                    put.execute(params![hash, ending, size, added])?;
                }
            }
            Ok(())
        })?;
    }
    Ok(stats)
}

fn merge_in_act(
    act: &Act,
    states: &[StatePack],
    review_packs: &[(Option<&str>, &ReviewPack)],
) -> Result<MergeStats> {
    act.pragma_update(None, "defer_foreign_keys", true)?;

    let mut stats = MergeStats::default();
    let mut touched_decks = Vec::<i64>::new();
    let mut touched_kinds = Vec::<i64>::new();
    let mut touched_notes = Vec::<i64>::new();
    let mut touched_cards = Vec::<i64>::new();
    let mut touched_reviews = Vec::<i64>::new();
    let mut reindex_notes = BTreeSet::<i64>::new();
    let mut rebuild_kinds = BTreeSet::<i64>::new();
    let mut params_langs_changed = HashSet::<Option<Lang>>::new();
    let mut cards_to_rebuild = BTreeSet::<i64>::new();

    // 1. Merge `gone` tombstones first (keep max `at` per (id, what)).
    let mut gone: HashMap<(i64, String), (i64, Option<String>)> = HashMap::new();
    {
        let mut q = act.prepare(
            "SELECT id,what,at,lang FROM gone WHERE what IN ('deck','kind','note','card','review')",
        )?;
        for row in q.query_map([], |r| {
            Ok((
                (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                (r.get::<_, i64>(2)?, r.get::<_, Option<String>>(3)?),
            ))
        })? {
            let (k, v) = row?;
            gone.insert(k, v);
        }
    }
    for state in states {
        for g in &state.gone {
            if !matches!(
                g.what.as_str(),
                "deck" | "kind" | "note" | "card" | "review"
            ) {
                continue;
            }
            let key = (g.id, g.what.clone());
            let entry = gone.entry(key).or_insert((g.at, g.lang.clone()));
            if g.at > entry.0 {
                entry.0 = g.at;
            }
            if entry.1.is_none() && g.lang.is_some() {
                entry.1 = g.lang.clone();
            }
        }
    }
    {
        let mut put_gone = act.prepare_cached(
            "INSERT INTO gone VALUES(?1,?2,?3,?4)
             ON CONFLICT(id,what) DO UPDATE SET
               at=max(gone.at, excluded.at),
               lang=coalesce(gone.lang, excluded.lang)",
        )?;
        for ((id, what), (at, lang)) in &gone {
            put_gone.execute(params![id, what, at, lang])?;
        }
    }
    let is_gone = |id: i64, what: &str, changed: i64| -> bool {
        gone.get(&(id, what.to_owned()))
            .is_some_and(|(at, _)| *at >= changed)
    };

    // 2. Merge Rules per-field with deterministic tie-breaking.
    let prev_rules = Rules::read(act)?;
    let prev_day_starts = prev_rules.day_starts;
    let mut rules_val = serde_json::to_value(prev_rules)?;
    let mut rules_times = Rules::read_times(act)?;
    let mut rules_changed = false;
    for state in states {
        let Some(inc_rules) = &state.rules else {
            continue;
        };
        let inc_val = serde_json::to_value(inc_rules)?;
        if let (Value::Object(local_obj), Value::Object(inc_obj)) = (&mut rules_val, &inc_val) {
            let keys: BTreeSet<String> = local_obj.keys().chain(inc_obj.keys()).cloned().collect();
            for k in keys {
                if k == "plus_decks" {
                    let lt_all = rules_times.get("plus_decks").copied().unwrap_or(0);
                    let it_all = state.rules_times.get("plus_decks").copied().unwrap_or(0);
                    let mut lmap = local_obj
                        .get("plus_decks")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let imap = inc_obj
                        .get("plus_decks")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let local_has_per_lang =
                        rules_times.keys().any(|k| k.starts_with("plus_decks."));
                    let inc_has_per_lang = state
                        .rules_times
                        .keys()
                        .any(|k| k.starts_with("plus_decks."));
                    let lt_fallback = if local_has_per_lang { 0 } else { lt_all };
                    let it_fallback = if inc_has_per_lang { 0 } else { it_all };
                    let lang_keys: BTreeSet<String> =
                        lmap.keys().chain(imap.keys()).cloned().collect();
                    let mut map_changed = false;
                    for lk in lang_keys {
                        let tk = format!("plus_decks.{lk}");
                        let lv = lmap.get(&lk).cloned().unwrap_or(Value::Null);
                        let iv = imap.get(&lk).cloned().unwrap_or(Value::Null);
                        let lt = rules_times.get(&tk).copied().unwrap_or(lt_fallback);
                        let it = state.rules_times.get(&tk).copied().unwrap_or(it_fallback);
                        if lv == iv {
                            let best = lt.max(it);
                            if best > 0 {
                                rules_times.insert(tk, best);
                            }
                            continue;
                        }
                        if incoming_wins_value(lt, it, &lv, &iv) {
                            if iv.is_null() {
                                lmap.remove(&lk);
                            } else {
                                lmap.insert(lk, iv);
                            }
                            rules_times.insert(tk, it);
                            map_changed = true;
                        }
                    }
                    if map_changed {
                        if lmap.is_empty() {
                            local_obj.remove("plus_decks");
                        } else {
                            local_obj.insert("plus_decks".into(), Value::Object(lmap));
                        }
                        rules_times.insert("plus_decks".into(), lt_all.max(it_all));
                        rules_changed = true;
                    }
                    continue;
                }
                let lv = local_obj.get(&k).cloned().unwrap_or(Value::Null);
                let iv = inc_obj.get(&k).cloned().unwrap_or(Value::Null);
                let lt = rules_times.get(&k).copied().unwrap_or(0);
                let it = state.rules_times.get(&k).copied().unwrap_or(0);
                if lv == iv {
                    let best = lt.max(it);
                    if best > 0 {
                        rules_times.insert(k, best);
                    }
                    continue;
                }
                if incoming_wins_value(lt, it, &lv, &iv) {
                    if iv.is_null() {
                        local_obj.remove(&k);
                    } else {
                        local_obj.insert(k.clone(), iv);
                    }
                    rules_times.insert(k, it);
                    rules_changed = true;
                }
            }
        }
    }
    let mut day_starts_after = prev_day_starts;
    if rules_changed {
        let merged_rules: Rules = serde_json::from_value(rules_val)?;
        day_starts_after = merged_rules.day_starts;
        merged_rules.save_raw(act, &rules_times)?;
        if day_starts_after != prev_day_starts {
            today::mark_rebucket(act)?;
        }
    }
    let peer_had_other_day_starts = states.iter().any(|s| {
        s.rules
            .as_ref()
            .is_some_and(|r| r.day_starts != day_starts_after)
    });

    // 3. Merge FSRS-7 Params (newest fit wins).
    for state in states {
        for p in &state.params {
            if p.weights.len() != 34 || p.weights.iter().any(|w| !w.is_finite()) {
                continue;
            }
            let lang = p.lang.as_deref().and_then(Lang::from_code);
            let local = Params::read(act, lang)?;
            let take = match &local {
                None => true,
                Some(cur) => {
                    if p.fitted != cur.fitted {
                        p.fitted > cur.fitted
                    } else if p.reviews != cur.reviews {
                        p.reviews > cur.reviews
                    } else {
                        serde_json::to_string(&p.weights).unwrap_or_default()
                            > serde_json::to_string(&cur.weights).unwrap_or_default()
                    }
                }
            };
            if take {
                act.put_params(&Params {
                    lang,
                    weights: p.weights.clone(),
                    fitted: p.fitted,
                    reviews: p.reviews,
                    before: p.before,
                    after: p.after,
                })?;
                params_langs_changed.insert(lang);
                stats.params += 1;
            }
        }
    }

    // Decks, notes and kinds referenced by any surviving card (local or incoming)
    // must be kept or brought back even if marked `gone` earlier, so both devices
    // converge to the same state regardless of merge direction.
    let local_cards_before = Card::all(act)?;
    let local_notes_before = Note::all(act)?;
    let mut needed_decks: HashSet<i64> = HashSet::new();
    let mut needed_notes: HashSet<i64> = HashSet::new();
    for c in &local_cards_before {
        if !is_gone(c.id, "card", c.changed) {
            needed_decks.insert(c.deck);
            needed_notes.insert(c.note);
        }
    }
    for state in states {
        for c in &state.cards {
            if !is_gone(c.id, "card", c.changed) {
                needed_decks.insert(c.deck);
                needed_notes.insert(c.note);
            }
        }
    }
    let mut needed_kinds: HashSet<i64> = HashSet::new();
    for n in &local_notes_before {
        if !is_gone(n.id, "note", n.changed) || needed_notes.contains(&n.id) {
            needed_kinds.insert(n.kind);
        }
    }
    for state in states {
        for n in &state.notes {
            if !is_gone(n.id, "note", n.changed) || needed_notes.contains(&n.id) {
                needed_kinds.insert(n.kind);
            }
        }
    }

    // 4. Merge Decks (per-part LWW via `times`).
    let mut decks: BTreeMap<i64, Deck> = Deck::all(act)?.into_iter().map(|d| (d.id, d)).collect();
    for state in states {
        for inc in &state.decks {
            if is_gone(inc.id, "deck", inc.changed) && !needed_decks.contains(&inc.id) {
                continue;
            }
            let inc_deck = Deck {
                id: inc.id,
                parent: inc.parent,
                name: inc.name.clone(),
                lang: inc.lang.as_deref().and_then(Lang::from_code),
                options: inc.options.clone(),
                place: inc.place,
                paused: inc.paused,
                times: inc.times.clone(),
                changed: inc.changed,
            };
            match decks.get(&inc.id) {
                None => {
                    write_deck_raw(act, &inc_deck)?;
                    decks.insert(inc.id, inc_deck);
                    touched_decks.push(inc.id);
                    stats.decks += 1;
                }
                Some(cur) => {
                    let (merged, changed) = merge_deck(cur, &inc_deck);
                    if changed {
                        write_deck_raw(act, &merged)?;
                        decks.insert(inc.id, merged);
                        touched_decks.push(inc.id);
                        stats.decks += 1;
                    }
                }
            }
        }
    }

    // 5. Merge Kinds (newest `changed` wins).
    let mut kinds: BTreeMap<i64, Kind> = Kind::all(act)?.into_iter().map(|k| (k.id, k)).collect();
    for state in states {
        for inc in &state.kinds {
            if (is_gone(inc.id, "kind", inc.changed) && !needed_kinds.contains(&inc.id))
                || inc.fields.is_empty()
                || inc.fields.len() != inc.roles.len()
            {
                continue;
            }
            let inc_kind = Kind {
                id: inc.id,
                name: inc.name.clone(),
                cloze: inc.cloze,
                fields: inc.fields.clone(),
                roles: inc.roles.clone(),
                templates: inc.templates.clone(),
                css: inc.css.clone(),
                look: inc.look,
                original: inc.original.clone(),
                changed: inc.changed,
            };
            match kinds.get(&inc.id) {
                None => {
                    write_kind_raw(act, &inc_kind)?;
                    kinds.insert(inc.id, inc_kind);
                    touched_kinds.push(inc.id);
                    stats.kinds += 1;
                }
                Some(cur) => {
                    if cur == &inc_kind {
                        continue;
                    }
                    let take = if inc_kind.changed != cur.changed {
                        inc_kind.changed > cur.changed
                    } else {
                        serde_json::to_string(&inc).unwrap_or_default()
                            > serde_json::to_string(&SyncKind {
                                id: cur.id,
                                name: cur.name.clone(),
                                cloze: cur.cloze,
                                fields: cur.fields.clone(),
                                roles: cur.roles.clone(),
                                templates: cur.templates.clone(),
                                css: cur.css.clone(),
                                look: cur.look,
                                original: cur.original.clone(),
                                changed: cur.changed,
                            })
                            .unwrap_or_default()
                    };
                    if take {
                        if cur.roles != inc_kind.roles {
                            rebuild_kinds.insert(inc.id);
                        }
                        write_kind_raw(act, &inc_kind)?;
                        kinds.insert(inc.id, inc_kind);
                        touched_kinds.push(inc.id);
                        stats.kinds += 1;
                    }
                }
            }
        }
    }

    // 6. Merge Notes (per-part LWW via `times`).
    let mut notes_by_id: BTreeMap<i64, Note> =
        local_notes_before.into_iter().map(|n| (n.id, n)).collect();
    let mut id_by_guid: HashMap<String, i64> = notes_by_id
        .values()
        .map(|n| (n.guid.clone(), n.id))
        .collect();
    let mut note_id_remap: HashMap<i64, i64> = HashMap::new();
    for state in states {
        for inc in &state.notes {
            if (is_gone(inc.id, "note", inc.changed) && !needed_notes.contains(&inc.id))
                || !kinds.contains_key(&inc.kind)
            {
                continue;
            }
            let inc_note = Note {
                id: inc.id,
                guid: inc.guid.clone(),
                kind: inc.kind,
                lang: inc.lang.as_deref().and_then(Lang::from_code),
                fields: inc.fields.clone(),
                tags: inc.tags.clone(),
                media: inc.media.clone(),
                source: inc.source.clone(),
                imported: inc.imported,
                taken: inc.taken,
                times: inc.times.clone(),
                changed: inc.changed,
            };
            // Avoid UNIQUE(guid) collision if same guid exists under another id.
            let target_id = if notes_by_id.contains_key(&inc.id) {
                inc.id
            } else if let Some(&existing_id) = id_by_guid.get(&inc.guid) {
                note_id_remap.insert(inc.id, existing_id);
                existing_id
            } else {
                inc.id
            };
            match notes_by_id.get(&target_id) {
                None => {
                    write_note_raw(act, &inc_note)?;
                    id_by_guid.insert(inc_note.guid.clone(), inc_note.id);
                    notes_by_id.insert(inc_note.id, inc_note);
                    touched_notes.push(inc.id);
                    reindex_notes.insert(inc.id);
                    stats.notes += 1;
                }
                Some(cur) => {
                    let (mut merged, changed) = merge_note(cur, &inc_note);
                    merged.id = target_id;
                    if changed {
                        write_note_raw(act, &merged)?;
                        id_by_guid.insert(merged.guid.clone(), merged.id);
                        notes_by_id.insert(target_id, merged);
                        touched_notes.push(target_id);
                        reindex_notes.insert(target_id);
                        stats.notes += 1;
                    }
                }
            }
        }
    }

    // 7. Merge Cards (structural LWW + temporary scheduling before review replay).
    let mut cards_by_id: BTreeMap<i64, Card> =
        local_cards_before.into_iter().map(|c| (c.id, c)).collect();
    let mut card_by_note_ord: HashMap<(i64, u32), i64> = cards_by_id
        .values()
        .map(|c| ((c.note, c.ord), c.id))
        .collect();
    let mut card_id_remap: HashMap<i64, i64> = HashMap::new();
    for state in states {
        for inc in &state.cards {
            let target_note = note_id_remap.get(&inc.note).copied().unwrap_or(inc.note);
            if is_gone(inc.id, "card", inc.changed)
                || !notes_by_id.contains_key(&target_note)
                || !decks.contains_key(&inc.deck)
            {
                continue;
            }
            let target_card_id = if cards_by_id.contains_key(&inc.id) {
                inc.id
            } else if let Some(&existing_id) = card_by_note_ord.get(&(target_note, inc.ord)) {
                card_id_remap.insert(inc.id, existing_id);
                existing_id
            } else {
                inc.id
            };
            let inc_card = Card {
                id: target_card_id,
                note: target_note,
                ord: inc.ord,
                deck: inc.deck,
                place: inc.place,
                due_day: inc.due_day,
                due_at: inc.due_at,
                last_at: inc.last_at,
                days: inc.days,
                memory: inc.memory.as_ref().map(|m| Memory {
                    stability: m.stability,
                    difficulty: m.difficulty,
                    stability_fast: m.stability_fast,
                }),
                reps: inc.reps,
                lapses: inc.lapses,
                paused: inc.paused,
                hidden: inc.hidden,
                flag: inc.flag,
                changed: inc.changed,
                phase: Phase::read(inc.phase),
            };
            match cards_by_id.get(&target_card_id) {
                None => {
                    write_card_raw(act, &inc_card)?;
                    card_by_note_ord.insert((inc_card.note, inc_card.ord), inc_card.id);
                    cards_by_id.insert(inc_card.id, inc_card);
                    touched_cards.push(target_card_id);
                    cards_to_rebuild.insert(target_card_id);
                    stats.cards += 1;
                }
                Some(cur) => {
                    let (merged, changed) = merge_card(cur, &inc_card);
                    if changed {
                        write_card_raw(act, &merged)?;
                        cards_by_id.insert(target_card_id, merged);
                        touched_cards.push(target_card_id);
                        cards_to_rebuild.insert(target_card_id);
                        stats.cards += 1;
                    }
                }
            }
        }
    }

    // 8. Apply `gone` deletions to cards, notes, decks, kinds, and reviews.
    // Re-stamp the exact merged `gone` timestamp after each DELETE so SQLite's
    // `*_gone` trigger doesn't replace the synced timestamp with local wall clock.
    let mut restored_gone: Vec<(i64, &'static str)> = Vec::new();

    let del_cards: Vec<i64> = cards_by_id
        .values()
        .filter(|c| is_gone(c.id, "card", c.changed))
        .map(|c| c.id)
        .collect();
    for id in del_cards {
        act.execute("DELETE FROM cards WHERE id=?1", [id])?;
        restored_gone.push((id, "card"));
        cards_by_id.remove(&id);
        cards_to_rebuild.remove(&id);
        touched_cards.push(id);
        stats.deleted += 1;
    }

    // Delete notes marked gone (only if no surviving card references them).
    let used_notes: HashSet<i64> = cards_by_id.values().map(|c| c.note).collect();
    let del_notes: Vec<i64> = notes_by_id
        .values()
        .filter(|n| is_gone(n.id, "note", n.changed) && !used_notes.contains(&n.id))
        .map(|n| n.id)
        .collect();
    for id in del_notes {
        act.execute("DELETE FROM notes WHERE id=?1", [id])?;
        restored_gone.push((id, "note"));
        notes_by_id.remove(&id);
        touched_notes.push(id);
        reindex_notes.insert(id);
        stats.deleted += 1;
    }

    // Delete decks marked gone (only if no surviving card references them).
    let used_decks: HashSet<i64> = cards_by_id.values().map(|c| c.deck).collect();
    let del_decks: Vec<i64> = decks
        .values()
        .filter(|d| is_gone(d.id, "deck", d.changed) && !used_decks.contains(&d.id))
        .map(|d| d.id)
        .collect();
    for id in del_decks {
        // Detach surviving children first so foreign keys stay clean.
        act.execute("UPDATE decks SET parent=NULL WHERE parent=?1", [id])?;
        for d in decks.values_mut() {
            if d.parent == Some(id) {
                d.parent = None;
            }
        }
        act.execute("DELETE FROM decks WHERE id=?1", [id])?;
        restored_gone.push((id, "deck"));
        decks.remove(&id);
        touched_decks.push(id);
        stats.deleted += 1;
    }

    // Break any deck parent cycle or dangling parent created by concurrent moves.
    let deck_ids: Vec<i64> = decks.keys().copied().collect();
    for id in deck_ids {
        let mut cur = decks.get(&id).and_then(|d| d.parent);
        let mut seen = HashSet::new();
        seen.insert(id);
        let mut bad = false;
        while let Some(p) = cur {
            if !decks.contains_key(&p) || !seen.insert(p) {
                bad = true;
                break;
            }
            cur = decks.get(&p).and_then(|d| d.parent);
        }
        if bad && let Some(d) = decks.get_mut(&id) {
            d.parent = None;
            write_deck_raw(act, d)?;
            touched_decks.push(id);
        }
    }

    // Delete kinds marked gone if no surviving note uses them.
    let used_kinds: HashSet<i64> = notes_by_id.values().map(|n| n.kind).collect();
    let del_kinds: Vec<i64> = kinds
        .values()
        .filter(|k| is_gone(k.id, "kind", k.changed) && !used_kinds.contains(&k.id))
        .map(|k| k.id)
        .collect();
    for id in del_kinds {
        act.execute("DELETE FROM kinds WHERE id=?1", [id])?;
        restored_gone.push((id, "kind"));
        kinds.remove(&id);
        touched_kinds.push(id);
        stats.deleted += 1;
    }

    // Delete local reviews marked gone (e.g. undone on another device).
    // Reviews are immutable and never recreated with the same ID, so honour
    // review tombstones regardless of clock skew between devices.
    let mut min_recount_day: Option<i32> = None;
    let mut deleted_review_cards: HashSet<i64> = HashSet::new();
    for (id, what) in gone.keys() {
        if what == "review" {
            let existing: Option<(i64, i32)> = act
                .prepare_cached("SELECT card,day FROM reviews WHERE id=?1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if let Some((card_id, day)) = existing {
                act.execute("DELETE FROM reviews WHERE id=?1", [id])?;
                act.execute("DELETE FROM sync_unpacked WHERE id=?1", [id])?;
                restored_gone.push((*id, "review"));
                min_recount_day = Some(min_recount_day.map_or(day, |d| d.min(day)));
                touched_reviews.push(*id);
                cards_to_rebuild.insert(card_id);
                deleted_review_cards.insert(card_id);
                stats.deleted += 1;
            }
        }
    }
    if !restored_gone.is_empty() {
        let mut fix_gone = act.prepare_cached("INSERT OR REPLACE INTO gone VALUES(?1,?2,?3,?4)")?;
        for (id, what) in restored_gone {
            if let Some((at, lang)) = gone.get(&(id, what.to_owned())) {
                fix_gone.execute(params![id, what, at, lang])?;
            }
        }
    }
    // Keep `gone` free of tombstones for rows that survived the merge (whether
    // kept locally or restored from a peer), matching the `*_back` triggers on
    // insert so both merge directions converge identically.
    act.execute_batch(
        "DELETE FROM gone WHERE what='deck' AND id IN (SELECT id FROM decks);
         DELETE FROM gone WHERE what='kind' AND id IN (SELECT id FROM kinds);
         DELETE FROM gone WHERE what='note' AND id IN (SELECT id FROM notes);
         DELETE FROM gone WHERE what='card' AND id IN (SELECT id FROM cards);",
    )?;

    // 9. Merge Reviews from all packs (batch `put_reviews_inner`).
    for (cloud_pack_name, pack) in review_packs {
        let mut filtered: Vec<Review> = Vec::with_capacity(pack.reviews.len());
        for sr in &pack.reviews {
            let mut r = Review::from(sr);
            if gone.contains_key(&(r.id, "review".to_owned())) {
                continue;
            }
            if let Some(&mapped) = card_id_remap.get(&r.card) {
                r.card = mapped;
            }
            filtered.push(r);
        }
        // Check which reviews are genuinely new so we know exactly which cards changed.
        let mut new_reviews = Vec::new();
        {
            let mut exists_q = act.prepare_cached("SELECT 1 FROM reviews WHERE id=?1")?;
            for r in filtered {
                if !exists_q.exists([r.id])? {
                    new_reviews.push(r);
                }
            }
        }
        let track_unpacked = cloud_pack_name.is_none();
        if !new_reviews.is_empty() {
            let added = act.put_reviews_inner(&new_reviews, track_unpacked)?;
            stats.reviews += added;
            for r in &new_reviews {
                touched_reviews.push(r.id);
                cards_to_rebuild.insert(r.card);
            }
        } else if !track_unpacked && !pack.reviews.is_empty() {
            // Even if we already had these reviews (e.g. via LAN), mark them
            // cleared from `sync_unpacked` so Dropbox doesn't re-upload them.
            let mut del = act.prepare_cached("DELETE FROM sync_unpacked WHERE id=?1")?;
            for sr in &pack.reviews {
                del.execute([sr.0])?;
            }
        }
        if let Some(name) = cloud_pack_name {
            act.execute(
                "INSERT OR REPLACE INTO sync_packs VALUES(?1,?2,?3,?4)",
                params![name, pack.device, pack.reviews.len() as i64, now_ms()],
            )?;
        }
    }
    if stats.reviews > 0 && peer_had_other_day_starts {
        today::mark_rebucket(act)?;
    }
    if let Some(day) = min_recount_day {
        today::recount(act, day)?;
    }

    // 10. Rebuild FSRS-7 memory & scheduling state for every affected card.
    if !params_langs_changed.is_empty() {
        let mut q = act.prepare(
            "SELECT c.id, n.lang FROM cards c JOIN notes n ON n.id=c.note WHERE c.last_at IS NOT NULL",
        )?;
        let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, read_lang(r)?)))?;
        for row in rows {
            let (cid, l) = row?;
            if params_langs_changed.contains(&l) {
                cards_to_rebuild.insert(cid);
            }
        }
    }
    if !cards_to_rebuild.is_empty() {
        let models = Models::read(act)?;
        let deck_rules = crate::rules::Decks::read(act)?;
        for cid in cards_to_rebuild {
            let Some(mut card) = Card::read(act, cid)? else {
                continue;
            };
            let before = card.clone();
            let lang = notes_by_id
                .get(&card.note)
                .and_then(|n| n.lang)
                .or_else(|| deck_rules.path(card.deck).find_map(|d| d.lang));
            let reviews = Review::of_card(act, cid)?;
            let had_deleted = deleted_review_cards.contains(&cid);
            rebuild_card_from_reviews(&mut card, &reviews, models.of(lang), had_deleted)?;
            if card != before {
                write_card_raw(act, &card)?;
                touched_cards.push(cid);
            }
        }
    }

    // 11. Re-index search for touched notes / kinds.
    for kid in rebuild_kinds {
        search::rebuild(act, Some(kid))?;
    }
    for nid in reindex_notes {
        let note = Note::read(act, nid)?;
        search::index(act, nid, note.as_ref())?;
    }

    // 12. Drop any Undo step touching rows changed by sync (M10 requirement).
    stats.undo_dropped = undo::drop_touching(
        act,
        &[
            ("decks", &touched_decks),
            ("kinds", &touched_kinds),
            ("notes", &touched_notes),
            ("cards", &touched_cards),
            ("reviews", &touched_reviews),
        ],
    )?;

    Ok(stats)
}

fn put_time(times: &mut BTreeMap<String, i64>, k: &str, t: i64) {
    if t > 0 {
        times.insert(k.to_owned(), t);
    }
}

fn merge_deck(local: &Deck, incoming: &Deck) -> (Deck, bool) {
    // Untouched parts aren't in `times`: treat them as timestamp 0 (creation),
    // never `changed`, so editing one part never clobbers another part's edit.
    let lt = |k: &str| local.times.get(k).copied().unwrap_or(0);
    let it = |k: &str| incoming.times.get(k).copied().unwrap_or(0);
    let mut times = local.times.clone();
    let mut changed = false;

    let (name, t, c) = pick_part(lt("name"), it("name"), &local.name, &incoming.name);
    put_time(&mut times, "name", t);
    changed |= c;

    let (parent, t, c) = pick_part(lt("parent"), it("parent"), &local.parent, &incoming.parent);
    put_time(&mut times, "parent", t);
    changed |= c;

    let (lang, t, c) = pick_part(
        lt("lang"),
        it("lang"),
        &local.lang.map(Lang::tag),
        &incoming.lang.map(Lang::tag),
    );
    put_time(&mut times, "lang", t);
    changed |= c;

    let (place, t, c) = pick_part(lt("place"), it("place"), &local.place, &incoming.place);
    put_time(&mut times, "place", t);
    changed |= c;

    let (paused, t, c) = pick_part(lt("paused"), it("paused"), &local.paused, &incoming.paused);
    put_time(&mut times, "paused", t);
    changed |= c;

    let mut options = serde_json::Map::new();
    let opt_keys: BTreeSet<&String> = local
        .options
        .keys()
        .chain(incoming.options.keys())
        .collect();
    for k in opt_keys {
        let tk = format!("options.{k}");
        let lv = local.options.get(k).cloned().unwrap_or(Value::Null);
        let iv = incoming.options.get(k).cloned().unwrap_or(Value::Null);
        let (val, t, c) = pick_part(lt(&tk), it(&tk), &lv, &iv);
        put_time(&mut times, &tk, t);
        if !val.is_null() {
            options.insert(k.clone(), val);
        }
        changed |= c;
    }

    let max_changed = local.changed.max(incoming.changed);
    changed |= times != local.times || max_changed != local.changed;
    (
        Deck {
            id: local.id,
            parent,
            name,
            lang: lang.and_then(Lang::from_code),
            options,
            place,
            paused,
            times,
            changed: max_changed,
        },
        changed,
    )
}

fn merge_note(local: &Note, incoming: &Note) -> (Note, bool) {
    let lt = |k: &str| local.times.get(k).copied().unwrap_or(0);
    let it = |k: &str| incoming.times.get(k).copied().unwrap_or(0);
    let mut times = local.times.clone();
    let mut changed = false;

    let count = local.fields.len().max(incoming.fields.len());
    let mut fields = Vec::with_capacity(count);
    let mut media_map = local.media.clone();
    // Union unknown media hashes first so nothing is lost.
    for (name, hash) in &incoming.media {
        media_map
            .entry(name.clone())
            .or_insert_with(|| hash.clone());
    }
    for i in 0..count {
        let k = i.to_string();
        let lf = local.fields.get(i).cloned().unwrap_or_default();
        let rf = incoming.fields.get(i).cloned().unwrap_or_default();
        let (val, t, c) = pick_part(lt(&k), it(&k), &lf, &rf);
        put_time(&mut times, &k, t);
        if c {
            // If incoming won this field, prefer its hash for any media referenced in it.
            for mname in media::names(&val) {
                if let Some(h) = incoming.media.get(&mname) {
                    media_map.insert(mname, h.clone());
                }
            }
        }
        fields.push(val);
        changed |= c;
    }

    let (tags, t, c) = pick_part(lt("tags"), it("tags"), &local.tags, &incoming.tags);
    put_time(&mut times, "tags", t);
    changed |= c;

    let (kind, t, c) = pick_part(lt("kind"), it("kind"), &local.kind, &incoming.kind);
    put_time(&mut times, "kind", t);
    changed |= c;

    let (lang, t, c) = pick_part(
        lt("lang"),
        it("lang"),
        &local.lang.map(Lang::tag),
        &incoming.lang.map(Lang::tag),
    );
    put_time(&mut times, "lang", t);
    changed |= c;

    let (source, t, c) = pick_part(lt("source"), it("source"), &local.source, &incoming.source);
    put_time(&mut times, "source", t);
    changed |= c;

    let imported = match (local.imported, incoming.imported) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let taken = match (local.taken, incoming.taken) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let max_changed = local.changed.max(incoming.changed);
    changed |= media_map != local.media
        || times != local.times
        || max_changed != local.changed
        || imported != local.imported
        || taken != local.taken;

    (
        Note {
            id: local.id,
            guid: local.guid.clone(),
            kind,
            lang: lang.and_then(Lang::from_code),
            fields,
            tags,
            media: media_map,
            source,
            imported,
            taken,
            times,
            changed: max_changed,
        },
        changed,
    )
}

fn merge_card(local: &Card, incoming: &Card) -> (Card, bool) {
    if local == incoming {
        return (local.clone(), false);
    }
    let meta_inc = if incoming.changed != local.changed {
        incoming.changed > local.changed
    } else {
        (
            incoming.deck,
            incoming.place,
            incoming.paused,
            incoming.hidden,
            incoming.flag,
        ) > (
            local.deck,
            local.place,
            local.paused,
            local.hidden,
            local.flag,
        )
    };
    let sched_inc = match (local.last_at, incoming.last_at) {
        // When one side undid a card's sole review back to New (`last_at == None`, `reps == 0`)
        // with a strictly newer `changed` timestamp, let that newer change win.
        (Some(_), None) if incoming.reps == 0 && incoming.changed > local.changed => true,
        (None, Some(_)) if local.reps == 0 && local.changed > incoming.changed => false,
        (a, b) if a != b => b > a,
        _ if incoming.changed != local.changed => incoming.changed > local.changed,
        _ => {
            (incoming.due_day, incoming.due_at, incoming.reps)
                > (local.due_day, local.due_at, local.reps)
        }
    };

    let meta = if meta_inc { incoming } else { local };
    let sched = if sched_inc { incoming } else { local };
    let merged = Card {
        id: local.id,
        note: local.note,
        ord: local.ord,
        deck: meta.deck,
        place: meta.place,
        paused: meta.paused,
        hidden: meta.hidden,
        flag: meta.flag,
        due_day: sched.due_day,
        due_at: sched.due_at,
        last_at: sched.last_at,
        days: sched.days,
        memory: sched.memory,
        reps: sched.reps,
        lapses: sched.lapses,
        phase: sched.phase,
        changed: local.changed.max(incoming.changed),
    };
    let changed = merged != *local;
    (merged, changed)
}

/// Rebuilds a card's memory, reps, lapses, and scheduling fields deterministically
/// from its full sorted review log (and official FSRS-7 `Model::replay`).
fn rebuild_card_from_reviews(
    card: &mut Card,
    reviews: &[Review],
    model: &memory::Model,
    had_review_deleted: bool,
) -> Result<()> {
    if reviews.is_empty() {
        if had_review_deleted {
            // The card's sole review(s) were undone on another device: reset to New.
            card.due_day = None;
            card.due_at = None;
            card.last_at = None;
            card.days = 0.0;
            card.memory = None;
            card.reps = 0;
            card.lapses = 0;
            card.phase = Phase::Review;
        }
        return Ok(());
    }
    let reset_idx = reviews.iter().rposition(|r| r.how == How::Reset);
    let tail = match reset_idx {
        Some(idx) => &reviews[idx + 1..],
        None => reviews,
    };
    let last_answer = tail.iter().rev().find(|r| memory::counts(r));
    let Some(last) = last_answer else {
        if reset_idx.is_some() || had_review_deleted {
            // Card was explicitly reset (or all graded reviews were undone) and has no newer answers.
            card.due_day = None;
            card.due_at = None;
            card.last_at = None;
            card.days = 0.0;
            card.memory = None;
            card.reps = 0;
            card.lapses = 0;
            card.phase = Phase::Review;
        }
        return Ok(());
    };

    let last_ms = made_at(last.id);
    let memory = model.replay(reviews)?;
    let reps = tail.iter().filter(|r| memory::counts(r)).count() as u32;
    let lapses = tail
        .iter()
        .filter(|r| r.how == How::Review && r.rating == 1)
        .count() as u32;

    // If a manual schedule action (Reschedule / Catch up / Postpone) moved the
    // card AFTER its last review, keep those manual dates while updating memory.
    let manual_move_after_last = card.last_at == Some(last_ms) && card.changed > last_ms;

    card.memory = memory;
    card.reps = reps;
    card.lapses = lapses;
    if !manual_move_after_last {
        let same_last = card.last_at == Some(last_ms);
        card.last_at = Some(last_ms);
        card.days = last.days_after;
        // Preserve existing `due_day` when `last` is an Anki-imported review (`due_day == None`).
        if let Some(d) = last.due_day {
            card.due_day = Some(d);
        }
        if last.days_after < 1.0 {
            if !same_last || card.due_at.is_none() {
                card.due_at = Some(last_ms + (last.days_after * DAY as f64) as i64);
            }
            if !same_last || card.phase == Phase::Review {
                card.phase = if lapses == 0 {
                    Phase::Learning(0)
                } else {
                    Phase::Relearning(0)
                };
            }
        } else {
            card.due_at = None;
            if !same_last {
                card.phase = if last.rating == 1 && last.days_after <= 1.0 {
                    if lapses == 0 {
                        Phase::Learning(0)
                    } else {
                        Phase::Relearning(0)
                    }
                } else {
                    Phase::Review
                };
            }
        }
        card.changed = card.changed.max(last_ms);
    }
    Ok(())
}

fn write_deck_raw(act: &Act, d: &Deck) -> Result<()> {
    act.prepare_cached(
        "INSERT INTO decks VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET
         parent=excluded.parent,name=excluded.name,lang=excluded.lang,options=excluded.options,
         place=excluded.place,paused=excluded.paused,times=excluded.times,changed=excluded.changed",
    )?
    .execute(params![
        d.id,
        d.parent,
        d.name,
        d.lang.map(Lang::tag),
        serde_json::to_string(&d.options)?,
        d.place,
        d.paused,
        serde_json::to_string(&d.times)?,
        d.changed
    ])?;
    Ok(())
}

fn write_kind_raw(act: &Act, k: &Kind) -> Result<()> {
    act.prepare_cached(
        "INSERT INTO kinds VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(id) DO UPDATE SET
         name=excluded.name,cloze=excluded.cloze,fields=excluded.fields,roles=excluded.roles,
         templates=excluded.templates,css=excluded.css,look=excluded.look,original=excluded.original,
         changed=excluded.changed",
    )?
    .execute(params![
        k.id,
        k.name,
        k.cloze,
        serde_json::to_string(&k.fields)?,
        serde_json::to_string(&k.roles)?,
        serde_json::to_string(&k.templates)?,
        k.css,
        serde_json::to_string(&k.look)?,
        serde_json::to_string(&k.original)?,
        k.changed
    ])?;
    Ok(())
}

fn write_note_raw(act: &Act, n: &Note) -> Result<()> {
    act.prepare_cached(
        "INSERT INTO notes VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET
         guid=excluded.guid,kind=excluded.kind,lang=excluded.lang,fields=excluded.fields,
         tags=excluded.tags,media=excluded.media,source=excluded.source,imported=excluded.imported,
         taken=excluded.taken,times=excluded.times,changed=excluded.changed",
    )?
    .execute(params![
        n.id,
        n.guid,
        n.kind,
        n.lang.map(Lang::tag),
        serde_json::to_string(&n.fields)?,
        n.tags.join(" "),
        serde_json::to_string(&n.media)?,
        n.source.as_ref().map(serde_json::to_string).transpose()?,
        n.imported,
        n.taken,
        serde_json::to_string(&n.times)?,
        n.changed
    ])?;
    Ok(())
}

fn write_card_raw(act: &Act, c: &Card) -> Result<()> {
    let m = c.memory;
    act.prepare_cached(
        "INSERT INTO cards VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
         ON CONFLICT(id) DO UPDATE SET note=excluded.note,ord=excluded.ord,deck=excluded.deck,
         place=excluded.place,due_day=excluded.due_day,due_at=excluded.due_at,last_at=excluded.last_at,
         days=excluded.days,stability=excluded.stability,difficulty=excluded.difficulty,
         stability_fast=excluded.stability_fast,reps=excluded.reps,lapses=excluded.lapses,
         paused=excluded.paused,hidden=excluded.hidden,flag=excluded.flag,
         changed=excluded.changed,phase=excluded.phase",
    )?
    .execute(params![
        c.id,
        c.note,
        c.ord,
        c.deck,
        c.place,
        c.due_day,
        c.due_at,
        c.last_at,
        c.days,
        m.map(|m| m.stability),
        m.map(|m| m.difficulty),
        m.map(|m| m.stability_fast),
        c.reps,
        c.lapses,
        c.paused,
        c.hidden,
        c.flag,
        c.changed,
        c.phase.number()
    ])?;
    Ok(())
}

/// Summary of a cloud (Dropbox) or LAN Review sync.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOutcome {
    pub merged: MergeStats,
    pub uploaded_state: bool,
    pub uploaded_packs: usize,
    pub media_downloaded: usize,
    pub media_uploaded: usize,
    /// What was left out. All the rest was synced.
    pub problems: Vec<String>,
}

impl SyncOutcome {
    pub fn total_items(&self) -> u32 {
        (self.merged.decks
            + self.merged.kinds
            + self.merged.notes
            + self.merged.cards
            + self.merged.reviews
            + self.merged.params
            + self.merged.deleted) as u32
    }

    pub fn any(&self) -> bool {
        self.merged.any()
            || self.uploaded_state
            || self.uploaded_packs > 0
            || self.media_downloaded > 0
            || self.media_uploaded > 0
    }
}

/// Extracts a 64-hex content hash and optional ending from a cloud media filename
/// (`<64hex>` or `<64hex>.<ext>`).
pub fn parse_media_filename(name: &str) -> Option<(String, String)> {
    let lower = name.to_ascii_lowercase();
    let (stem, ext) = match lower.split_once('.') {
        Some((s, e)) => (s, e),
        None => (lower.as_str(), ""),
    };
    is_valid_media_hash(stem).then(|| (stem.to_owned(), ext.to_owned()))
}

/// Runs a full bidirectional cloud (Dropbox) Review sync using caller-provided
/// storage callbacks (`list`, `get`, `put`).
///
/// - `review_dir`: e.g. `"/review-v1"`
/// - `media_dir_cloud`: e.g. `"/review-media"`
/// - `sync_media`: whether to also sync pictures & audio (`prefs.review_media`)
#[allow(clippy::too_many_arguments)]
pub fn sync_cloud_with(
    store: &mut Store,
    local_media_dir: &Path,
    review_dir: &str,
    media_dir_cloud: &str,
    sync_media: bool,
    mut list: impl FnMut(&str) -> std::result::Result<Vec<String>, String>,
    mut get: impl FnMut(&str, u64) -> std::result::Result<Vec<u8>, String>,
    mut put: impl FnMut(&str, &[u8]) -> std::result::Result<(), String>,
) -> std::result::Result<SyncOutcome, String> {
    let dev = device_id(store).map_err(|e| e.to_string())?;
    let mut outcome = SyncOutcome::default();

    let entries = list(review_dir)?;
    let my_state_name = format!("state-{dev}.zst");
    let mut own_state_exists = false;
    let seen = seen_packs(store).map_err(|e| e.to_string())?;

    let mut received = Received::default();
    for path in entries {
        let Some(name) = path.rsplit('/').next() else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower == my_state_name {
            own_state_exists = true;
            continue;
        }
        let state = lower.starts_with("state-") && lower.ends_with(".zst");
        let reviews = lower.starts_with("rev-")
            && lower.ends_with(".zst")
            && !seen.contains(name)
            && !seen.contains(&lower);
        let limit = match (state, reviews) {
            (true, _) => MAX_STATE_UNPACK_BYTES,
            (_, true) => MAX_REVIEWS_UNPACK_BYTES,
            _ => continue,
        };
        match get(&path, limit) {
            Ok(bytes) if state => received.states.push(bytes),
            Ok(bytes) => received.reviews.push((Some(name.to_owned()), bytes)),
            Err(e) => tell(&mut outcome.problems, format!("{name}: {e}")),
        }
    }
    outcome.merged = merge_received(store, &received, &mut outcome.problems);
    drop(received);

    // Upload closed review packs BEFORE state snapshot so an interrupted upload
    // never leaves peers with a state referencing missing reviews.
    let outgoing = build_unpacked_review_packs(store, &dev, DEFAULT_REVIEWS_PER_PACK)
        .map_err(|e| e.to_string())?;
    for pack in outgoing {
        put(&format!("{review_dir}/{}", pack.name), &pack.bytes)?;
        mark_pack_uploaded(store, &pack.name, &dev, &pack.review_ids).map_err(|e| e.to_string())?;
        outcome.uploaded_packs += 1;
    }

    // Upload local state snapshot only when changed (or missing remotely).
    let local_state = export_state(store, &dev).map_err(|e| e.to_string())?;
    let fp = state_fingerprint(&local_state).map_err(|e| e.to_string())?;
    let prev_fp = last_state_fingerprint(store).map_err(|e| e.to_string())?;
    if !own_state_exists || prev_fp.as_deref() != Some(fp.as_str()) {
        let encoded = encode_state(&local_state).map_err(|e| e.to_string())?;
        put(&format!("{review_dir}/{my_state_name}"), &encoded)?;
        set_last_state_fingerprint(store, &fp).map_err(|e| e.to_string())?;
        outcome.uploaded_state = true;
    }

    if sync_media {
        let cloud_entries = list(media_dir_cloud)?;
        let mut cloud_by_hash: HashMap<String, (String, String)> = HashMap::new();
        for path in cloud_entries {
            if let Some(name) = path.rsplit('/').next()
                && let Some((hash, ext)) = parse_media_filename(name)
            {
                cloud_by_hash.insert(hash, (path, ext));
            }
        }
        // Download missing referenced media (skip individual missing/corrupt files
        // instead of aborting the whole sync).
        for hash in needed_media(store, local_media_dir).map_err(|e| e.to_string())? {
            if let Some((path, ext)) = cloud_by_hash.get(&hash)
                && let Ok(bytes) = get(path, media::LARGEST)
                && store_media_bytes(store, local_media_dir, &hash, ext, &bytes).unwrap_or(false)
            {
                outcome.media_downloaded += 1;
            }
        }
        // Upload local media missing from cloud.
        for item in list_media(store, local_media_dir).map_err(|e| e.to_string())? {
            if cloud_by_hash.contains_key(&item.hash) {
                continue;
            }
            if let Ok(Some(bytes)) = read_media_bytes(local_media_dir, &item.hash) {
                let fname = if item.ending.is_empty() {
                    item.hash.clone()
                } else {
                    format!("{}.{}", item.hash, item.ending)
                };
                if put(&format!("{media_dir_cloud}/{fname}"), &bytes).is_ok() {
                    outcome.media_uploaded += 1;
                }
            }
        }
    }

    Ok(outcome)
}

// --- LAN exchange of the review cards, the same code on both devices ---

const LAN_MAX_JSON_FRAME: usize = 64 << 20;
const LAN_BLOB_CHUNK: usize = 1 << 20;

/// How often the desktop says that it is still at work.
const LAN_BUSY_EVERY: Duration = if cfg!(test) {
    Duration::from_millis(1)
} else {
    Duration::from_secs(5)
};

/// One message, with the bytes that belong to it. It is flushed once: until
/// then the phone's connection keeps other messages out.
fn lan_write(
    stream: &mut (impl Write + ?Sized),
    message: &Value,
    blob: Option<&[u8]>,
) -> io::Result<()> {
    let raw = serde_json::to_vec(message).map_err(io::Error::other)?;
    if raw.len() > LAN_MAX_JSON_FRAME {
        return Err(io::Error::other("Review sync message is too large."));
    }
    stream.write_all(&(raw.len() as u32).to_be_bytes())?;
    stream.write_all(&raw)?;
    if let Some(blob) = blob {
        for chunk in blob.chunks(LAN_BLOB_CHUNK) {
            stream.write_all(&(chunk.len() as u32).to_be_bytes())?;
            stream.write_all(chunk)?;
        }
        stream.write_all(&0u32.to_be_bytes())?;
    }
    stream.flush()
}

/// Run `work` on another thread, and tell the phone meanwhile that it takes
/// longer. The phone does that by itself.
fn lan_working<T: Send>(
    stream: &mut impl Write,
    server: bool,
    store: &mut Store,
    work: impl FnOnce(&mut Store) -> T + Send,
) -> io::Result<T> {
    std::thread::scope(|threads| {
        let (send, done) = mpsc::channel();
        threads.spawn(move || {
            let _ = send.send(work(store));
        });
        loop {
            match done.recv_timeout(LAN_BUSY_EVERY) {
                Ok(v) => return Ok(v),
                Err(mpsc::RecvTimeoutError::Timeout) if server => {
                    lan_write(stream, &json!({"busy": "desktop"}), None)?;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::other("The review sync stopped."));
                }
            }
        }
    })
}

fn lan_read_json(stream: &mut (impl Read + ?Sized)) -> io::Result<Value> {
    serde_json::from_slice(&lan_read(stream)?).map_err(io::Error::other)
}

fn lan_read(stream: &mut (impl Read + ?Sized)) -> io::Result<Vec<u8>> {
    loop {
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf)?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > LAN_MAX_JSON_FRAME {
            return Err(io::Error::other("Invalid review sync message size."));
        }
        let mut buf = vec![0u8; len];
        stream.read_exact(&mut buf)?;
        if buf.starts_with(b"{\"busy\":") {
            continue;
        }
        return Ok(buf);
    }
}

fn lan_read_blob(stream: &mut (impl Read + ?Sized), max_bytes: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf)?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 {
            return Ok(out);
        }
        if len > 4 << 20 || (out.len() as u64 + len as u64) > max_bytes {
            return Err(io::Error::other("Review sync payload exceeded size limit."));
        }
        let start = out.len();
        out.resize(start + len, 0);
        stream.read_exact(&mut out[start..])?;
    }
}

/// What a device says first. Whatever of it can't be read counts as not there:
/// then more is sent than needed.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LanHello {
    kind: String,
    device: String,
    buckets: Vec<ReviewBucket>,
    media: Vec<MediaItem>,
}

/// What this device has. A part that can't be read is told in `problems`.
fn lan_local(
    store: &mut Store,
    media_dir: Option<&Path>,
    problems: &mut Vec<String>,
) -> (LanHello, Vec<u8>) {
    fn or_none<T: Default>(problems: &mut Vec<String>, what: &str, r: Result<T>) -> T {
        r.unwrap_or_else(|e| {
            tell(problems, format!("{what} could not be sent: {e}"));
            T::default()
        })
    }
    let device = or_none(problems, "The cards", device_id(store));
    let state = export_state(store, &device).and_then(|s| encode_state(&s));
    let state = state.unwrap_or_else(|e| {
        tell(problems, format!("The cards could not be sent: {e}"));
        // Nothing, in a way that every version can read.
        encode_state(&StatePack::default()).unwrap_or_default()
    });
    let buckets = or_none(problems, "The reviews", review_buckets(store));
    let media = media_dir.map_or(Ok(Vec::new()), |dir| list_media(store, dir));
    let media = or_none(problems, "Pictures and sounds", media);
    let hello = LanHello {
        kind: "review_hello".into(),
        device,
        buckets,
        media,
    };
    (hello, state)
}

/// [`exchange_lan`] with the cards in `places`. If they can't be opened, the
/// other device gets the answers of an empty store, and nothing is saved.
pub fn exchange_lan_at(
    places: &Places,
    mask: u8,
    server: bool,
    stream: &mut (impl Read + Write),
) -> io::Result<SyncOutcome> {
    if let Some(parent) = places.cards.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match Store::open(&places.cards) {
        Ok(mut store) => exchange_lan(&mut store, &places.media, mask, server, stream),
        Err(e) => {
            let mut store = Store::in_memory().map_err(io::Error::other)?;
            exchange(&mut store, None, mask, server, stream)?;
            let mut outcome = SyncOutcome::default();
            let why = format!("Review cards could not be opened: {e}");
            tell(&mut outcome.problems, why);
            Ok(outcome)
        }
    }
}

/// Runs the bidirectional LAN Review exchange over `stream`.
///
/// - `mask`: bit 1 = cards/reviews, bit 2 = media. `0` does nothing.
/// - `server`: `true` on Desktop (speaks first in each half-duplex step),
///   `false` on Android/client (receives first, then sends).
///
/// Books and files follow on the same connection. So the messages always go on
/// to their end, and what fails at one of the two devices is told in
/// [`SyncOutcome::problems`]. Only a broken connection is an error.
pub fn exchange_lan(
    store: &mut Store,
    media_dir: &Path,
    mask: u8,
    server: bool,
    stream: &mut (impl Read + Write),
) -> io::Result<SyncOutcome> {
    exchange(store, Some(media_dir), mask, server, stream)
}

/// `media_dir`: none if pictures and sounds can't be kept. Then none are
/// offered or asked for.
fn exchange(
    store: &mut Store,
    media_dir: Option<&Path>,
    mask: u8,
    server: bool,
    stream: &mut (impl Read + Write),
) -> io::Result<SyncOutcome> {
    let mut outcome = SyncOutcome::default();
    if mask & 1 == 0 {
        return Ok(outcome);
    }
    let problems = &mut outcome.problems;
    let sync_media = mask & 2 != 0;
    let (mine, state) = lan_working(stream, server, store, |store| {
        lan_local(store, media_dir.filter(|_| sync_media), problems)
    })?;
    let hello = serde_json::to_value(&mine).map_err(io::Error::other)?;
    if server {
        lan_write(stream, &hello, Some(&state))?;
    }
    let said = lan_read(stream)?;
    let mut received = Received::default();
    received
        .states
        .push(lan_read_blob(stream, MAX_STATE_UNPACK_BYTES)?);
    if !server {
        lan_write(stream, &hello, Some(&state))?;
    }
    drop(state);
    let peer: LanHello = salvage::read(&said).map_or_else(|_| LanHello::default(), |(h, _)| h);
    if peer.kind != "review_hello" {
        return Err(io::Error::other("Unexpected review sync handshake."));
    }

    let mut read_packs = |stream: &mut _| -> io::Result<()> {
        loop {
            match lan_read_json(stream)?["kind"].as_str() {
                Some("review_pack") => {
                    let pack = lan_read_blob(stream, MAX_REVIEWS_UNPACK_BYTES)?;
                    received.reviews.push((None, pack));
                }
                Some("review_packs_done") => return Ok(()),
                _ => return Err(io::Error::other("Unexpected review pack message.")),
            }
        }
    };
    if !server {
        read_packs(stream)?;
    }
    let packs = lan_working(stream, server, store, |store| {
        let differ = diff_buckets(&mine.buckets, &peer.buckets);
        let packs =
            export_reviews_in_buckets(store, &mine.device, &differ, DEFAULT_REVIEWS_PER_PACK);
        let packs = packs.and_then(|p| p.iter().map(encode_reviews).collect::<Result<Vec<_>>>());
        packs.unwrap_or_else(|e| {
            tell(problems, format!("The reviews could not be sent: {e}"));
            Vec::new()
        })
    })?;
    for pack in &packs {
        lan_write(stream, &json!({"kind": "review_pack"}), Some(pack))?;
    }
    lan_write(stream, &json!({"kind": "review_packs_done"}), None)?;
    outcome.uploaded_state = true;
    outcome.uploaded_packs = packs.len();
    drop(packs);
    if server {
        read_packs(stream)?;
    }

    outcome.merged = lan_working(stream, server, store, |store| {
        merge_received(store, &received, problems)
    })?;
    drop(received);
    if !sync_media {
        return Ok(outcome);
    }

    let offered: HashSet<&str> = peer.media.iter().map(|m| m.hash.as_str()).collect();
    let wants = media_dir.map_or(Ok(Vec::new()), |dir| needed_media(store, dir));
    let mut wants = wants.unwrap_or_else(|e| {
        tell(problems, format!("Pictures and sounds were left out: {e}"));
        Vec::new()
    });
    wants.retain(|h| offered.contains(h.as_str()));
    let want = json!({"kind": "review_media_want", "hashes": wants});
    if server {
        lan_write(stream, &want, None)?;
    }
    let peer_want = lan_read_json(stream)?;
    if !server {
        lan_write(stream, &want, None)?;
    }

    if !server {
        outcome.media_downloaded = lan_read_media(stream, store, media_dir, problems)?;
    }
    let endings: HashMap<&str, &str> = mine
        .media
        .iter()
        .map(|m| (m.hash.as_str(), m.ending.as_str()))
        .collect();
    for hash in peer_want["hashes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        // Only what was offered. A file that is gone or damaged is left out.
        let Some(ending) = endings.get(hash) else {
            continue;
        };
        let Some(Ok(Some(bytes))) = media_dir.map(|dir| read_media_bytes(dir, hash)) else {
            continue;
        };
        if bytes.len() as u64 > media::LARGEST {
            continue;
        }
        let head = json!({"kind": "review_media_file", "hash": hash, "ending": ending});
        lan_write(stream, &head, Some(&bytes))?;
        outcome.media_uploaded += 1;
    }
    lan_write(stream, &json!({"kind": "review_media_done"}), None)?;
    if server {
        outcome.media_downloaded = lan_read_media(stream, store, media_dir, problems)?;
    }
    Ok(outcome)
}

fn lan_read_media(
    stream: &mut impl Read,
    store: &mut Store,
    media_dir: Option<&Path>,
    problems: &mut Vec<String>,
) -> io::Result<usize> {
    let (mut got, mut failed) = (0, 0);
    loop {
        let message = lan_read_json(stream)?;
        match message["kind"].as_str() {
            Some("review_media_file") => {
                let hash = message["hash"].as_str().unwrap_or_default();
                let ending = message["ending"].as_str().unwrap_or_default();
                let bytes = lan_read_blob(stream, media::LARGEST)?;
                let Some(dir) = media_dir else {
                    continue;
                };
                match store_media_bytes(store, dir, hash, ending, &bytes) {
                    Ok(new) => got += usize::from(new),
                    Err(_) => failed += 1,
                }
            }
            Some("review_media_done") => {
                if failed > 0 {
                    tell(
                        problems,
                        format!("{failed} pictures or sounds could not be saved."),
                    );
                }
                return Ok(got);
            }
            _ => return Err(io::Error::other("Unexpected review media message.")),
        }
    }
}
