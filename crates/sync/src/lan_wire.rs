//! The second version of the LAN messages, used when both devices say so in
//! [`Hello::wire`]: long lists in parts, "still working" messages, a reason for
//! a refusal, and files that can go on where they stopped. The objects are the
//! ones of the first version, so an old device reads the first part it gets as
//! a whole message and is only ever sent one.

use crate::lan::{
    self, AssetOffer, Hello, Manifest, Offer, PeerSyncPrefs, Proposal, SyncSession, TransferPlan,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;
use std::io::{self, Read, Write};

/// This version. Old apps send none, which reads as 0.
pub const WIRE: u32 = 2;
/// One message, also with a very large word list.
pub const MAX_FRAME: usize = 64 << 20;
/// Lists are cut into parts of about this size.
const PART: usize = 2 << 20;
/// More in one list than any library has.
const MAX_PARTS: usize = 1_000;

/// How much one sync may list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub books: usize,
    pub sessions: usize,
    pub assets: usize,
    pub asset_bytes: u64,
}

impl Limits {
    pub fn of(wire: u32) -> Self {
        if wire >= WIRE {
            Self {
                books: 20_000,
                sessions: 200_000,
                assets: 2_000,
                asset_bytes: u64::MAX,
            }
        } else {
            Self {
                books: lan::MAX_BOOKS,
                sessions: lan::MAX_SYNC_SESSIONS,
                assets: lan::MAX_LAN_ASSETS,
                asset_bytes: lan::MAX_LAN_ASSET_BYTES,
            }
        }
    }
}

/// Why a device was refused ([`Manifest::rejected`]).
pub mod reason {
    /// The clocks differ by more than the 5 minutes a sign-in is valid.
    pub const CLOCK: &str = "clock";
    /// This phone is not paired here.
    pub const UNKNOWN: &str = "unknown";
    pub const VERSION: &str = "version";
    /// Another sync did not end in time.
    pub const BUSY: &str = "busy";
}

/// Whether the clocks of two devices differ too much to compare times.
pub fn clocks_differ(here_ms: u64, there_ms: u64) -> bool {
    there_ms != 0 && here_ms.abs_diff(there_ms) > 300_000
}

/// The head of one file. `error` instead of `files` means it can't be sent.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct FileHead {
    pub key: String,
    /// Where the bytes begin: what the receiver has, or 0.
    pub offset: u64,
    pub files: Vec<FilePart>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct FilePart {
    pub name: String,
    pub bytes: u64,
}

/// What follows the bytes of one file.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct FileEnd {
    pub sha256: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// The name of a book's file or one of its recordings in [`FileHead::key`].
pub fn book_key(id: &str) -> String {
    format!("book/{id}")
}

pub fn audio_key(id: &str, path: &str) -> String {
    format!("audio/{id}/{path}")
}

/// Tells one version of an offered file from another.
pub fn asset_stamp(o: &AssetOffer) -> String {
    format!("{}|{}|{}|{}", o.bytes, o.hash, o.revision, o.modified_at)
}

fn read_raw(input: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 || len > max {
        return Err(io::Error::other("The sync message has a wrong size."));
    }
    let mut frame = Vec::new();
    input.take(len as u64).read_to_end(&mut frame)?;
    if frame.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(frame)
}

/// Read the next message, past any that only say the other device is at work.
pub fn read<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<T> {
    loop {
        let frame = read_raw(input, MAX_FRAME)?;
        if !frame.starts_with(b"{\"busy\":") {
            return serde_json::from_slice(&frame).map_err(io::Error::other);
        }
    }
}

pub fn write(output: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let frame = serde_json::to_vec(value).map_err(io::Error::other)?;
    if frame.len() > MAX_FRAME {
        return Err(io::Error::other("The sync message is too large."));
    }
    output.write_all(&(frame.len() as u32).to_be_bytes())?;
    output.write_all(&frame)?;
    output.flush()
}

/// Say that this device is at work, so that the other one goes on waiting.
pub fn write_busy(output: &mut impl Write, what: &str) -> io::Result<()> {
    write(output, &serde_json::json!({ "busy": what }))
}

/// Send bytes of a file, all of them with one or more calls and then none.
pub fn write_chunk(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    output.write_all(&(bytes.len() as u32).to_be_bytes())?;
    output.write_all(bytes)
}

/// Read the next bytes of a file into `buf`. 0 is the end.
pub fn read_chunk(input: &mut impl Read, buf: &mut Vec<u8>) -> io::Result<usize> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > 4 << 20 {
        return Err(io::Error::other("The sync message has a wrong size."));
    }
    buf.resize(len, 0);
    input.read_exact(buf)?;
    Ok(len)
}

/// A message that can come in parts.
pub trait Parts: Sized + Serialize + DeserializeOwned {
    fn more(&self) -> bool;
    fn into_parts(self) -> Vec<Self>;
    fn absorb(&mut self, next: Self);
}

pub fn write_parts<T: Parts>(output: &mut impl Write, message: T) -> io::Result<()> {
    message
        .into_parts()
        .iter()
        .try_for_each(|part| write(output, part))
}

pub fn read_parts<T: Parts>(input: &mut impl Read) -> io::Result<T> {
    let mut whole: T = read(input)?;
    let mut more = whole.more();
    for _ in 0..MAX_PARTS {
        if !more {
            return Ok(whole);
        }
        let next: T = read(input)?;
        more = next.more();
        whole.absorb(next);
    }
    Err(io::Error::other("The sync list does not end."))
}

fn cut<T: Serialize>(items: Vec<T>) -> Vec<Vec<T>> {
    let (mut out, mut size) = (Vec::<Vec<T>>::new(), PART);
    for item in items {
        let bytes = serde_json::to_vec(&item).map_or(0, |v| v.len() + 1);
        if size + bytes > PART {
            out.push(Vec::new());
            size = 0;
        }
        size += bytes;
        out.last_mut().unwrap().push(item);
    }
    out
}

macro_rules! parts {
    ($type:ty, $($list:ident),+) => {
        impl Parts for $type {
            fn more(&self) -> bool {
                self.more
            }

            fn into_parts(mut self) -> Vec<Self> {
                let mut out = Vec::new();
                $(for items in cut(std::mem::take(&mut self.$list)) {
                    out.push(Self { $list: items, more: true, ..Default::default() });
                })+
                self.more = true;
                out.insert(0, self);
                out.last_mut().unwrap().more = false;
                out
            }

            fn absorb(&mut self, next: Self) {
                $(self.$list.extend(next.$list);)+
            }
        }
    };
}

parts!(Manifest, offers, sessions, assets);
parts!(Proposal, download, upload, upload_sessions, upload_assets);
parts!(TransferPlan, download, upload);

/// The valid entries of a list from another device, at most `max`, and how many
/// were left out. One bad entry doesn't stop the sync.
pub fn valid_offers(offers: Vec<Offer>, max: usize) -> (Vec<Offer>, usize) {
    let mut ids = BTreeSet::new();
    keep(offers, max, |o| {
        lan::validate_offers(std::slice::from_ref(o)).is_ok() && ids.insert(o.id.clone())
    })
}

pub fn valid_sessions(sessions: Vec<SyncSession>, max: usize) -> (Vec<SyncSession>, usize) {
    let mut ids = BTreeSet::new();
    keep(sessions, max, |s| {
        lan::validate_sessions(std::slice::from_ref(s)).is_ok() && ids.insert(s.id.clone())
    })
}

pub fn valid_assets(assets: Vec<AssetOffer>, limits: Limits) -> (Vec<AssetOffer>, usize) {
    let mut keys = BTreeSet::new();
    keep(assets, limits.assets, |a| {
        a.bytes <= limits.asset_bytes && lan::is_safe_asset_offer(a) && keys.insert(a.key())
    })
}

fn keep<T>(mut items: Vec<T>, max: usize, ok: impl FnMut(&T) -> bool) -> (Vec<T>, usize) {
    let all = items.len();
    items.retain(ok);
    items.truncate(max);
    let left_out = all - items.len();
    (items, left_out)
}

/// What a computer and a phone sync with each other, and when it was last
/// changed (Unix ms). 0: never since both know that it is shared.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct SharedPrefs {
    pub prefs: PeerSyncPrefs,
    pub at: u64,
}

/// One set of choices from the two of a pair: the later change, or what is on
/// at both ends if they were never shared. Also says whether they differed then.
pub fn share_prefs(a: SharedPrefs, b: SharedPrefs) -> (SharedPrefs, bool) {
    if a.at != b.at {
        return (if a.at > b.at { a } else { b }, false);
    }
    let both = SharedPrefs {
        prefs: a.prefs.and(b.prefs),
        at: a.at.max(1),
    };
    (both, a.at == 0 && a.prefs != b.prefs)
}

/// Both devices can use the messages of this file.
pub fn is_new(hello: &Hello) -> bool {
    hello.wire >= WIRE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lan::{BookFormat, Choice};

    fn offer(n: usize) -> Offer {
        Offer {
            id: format!("{n:064x}"),
            title: format!("Book {n}"),
            filename: "b.epub".into(),
            format: BookFormat::Epub,
            bytes: Some(10),
            place: None,
            options: None,
            shelf: None,
            saved_items: None,
            audio_files: Vec::new(),
            added_at: 0,
        }
    }

    #[test]
    fn long_lists_go_in_parts_and_busy_messages_are_passed_over() {
        let manifest = Manifest {
            offers: (0..15_000).map(offer).collect(),
            app: "2026.12.23.00".into(),
            ..Default::default()
        };
        let mut wire = Vec::new();
        write_busy(&mut wire, "preparing").unwrap();
        let parts = manifest.clone().into_parts();
        assert!(parts.len() > 2);
        for part in &parts {
            write_busy(&mut wire, "preparing").unwrap();
            write(&mut wire, part).unwrap();
        }
        write_parts(&mut wire, TransferPlan::default()).unwrap();
        let mut input = wire.as_slice();
        let got: Manifest = read_parts(&mut input).unwrap();
        assert_eq!(got.offers.len(), 15_000);
        assert_eq!(got.offers[14_999].id, manifest.offers[14_999].id);
        assert_eq!(got.app, "2026.12.23.00");
        assert!(!read_parts::<TransferPlan>(&mut input).unwrap().more);
        assert!(input.is_empty());
    }

    #[test]
    fn an_old_device_sees_the_messages_it_knows() {
        let json = serde_json::to_value(Manifest::default()).unwrap();
        for new in [
            "more", "rejected", "prefs", "wire", "notes", "sent_at", "app",
        ] {
            assert!(json.get(new).is_none(), "{new}");
        }
        let hello: Hello = serde_json::from_str(r#"{"version":1,"token":"x"}"#).unwrap();
        assert!(!is_new(&hello));
        assert_eq!(Limits::of(hello.wire).books, 500);
    }

    #[test]
    fn one_bad_entry_is_left_out() {
        let mut offers: Vec<Offer> = (0..4).map(offer).collect();
        offers[1].filename = "../x".into();
        offers[2].id = offers[0].id.clone();
        let (kept, left_out) = valid_offers(offers, 10);
        assert_eq!((kept.len(), left_out), (2, 2));
        assert_eq!(valid_offers((0..9).map(offer).collect(), 5).1, 4);
        let big = AssetOffer {
            kind: "dict_bundle".into(),
            name: "x.zip".into(),
            bytes: 700 << 20,
            ..Default::default()
        };
        assert_eq!(valid_assets(vec![big.clone()], Limits::of(WIRE)).1, 0);
        assert_eq!(valid_assets(vec![big], Limits::of(0)).1, 1);
    }

    #[test]
    fn the_later_choice_counts_for_both() {
        let on = PeerSyncPrefs {
            dict_bundles: true,
            progress: 5,
            ..Default::default()
        };
        let off = PeerSyncPrefs {
            audio: false,
            progress: 4,
            ..Default::default()
        };
        let set = |prefs, at| SharedPrefs { prefs, at };
        let (first, differed) = share_prefs(set(on, 0), set(off, 0));
        assert!(differed);
        assert!(!first.prefs.dict_bundles && !first.prefs.audio && first.prefs.places);
        assert_eq!((first.prefs.progress, first.at), (4, 1));
        // From then on both have the same, and a change wins.
        assert_eq!(share_prefs(first, first), (first, false));
        assert_eq!(share_prefs(first, set(on, 9)), (set(on, 9), false));
        assert_eq!(share_prefs(set(on, 9), first), (set(on, 9), false));
    }

    #[test]
    fn choices_go_in_parts_too() {
        let plan = TransferPlan {
            download: (0..3)
                .map(|n| Choice {
                    id: format!("{n:064x}"),
                    file: false,
                    place: false,
                    options: false,
                    shelf: false,
                    saved_items: false,
                    audio_files: (0..10_000).map(|i| format!("native/{i:090}.mp3")).collect(),
                })
                .collect(),
            ..Default::default()
        };
        let mut wire = Vec::new();
        write_parts(&mut wire, plan.clone()).unwrap();
        let got: TransferPlan = read_parts(&mut wire.as_slice()).unwrap();
        let files = |p: &TransferPlan| {
            p.download
                .iter()
                .map(|c| c.audio_files.len())
                .sum::<usize>()
        };
        assert_eq!((got.download.len(), files(&got)), (3, files(&plan)));
    }
}
