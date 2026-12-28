//! The messages and files of a LAN sync ([`lan_wire`], [`transfer`]) for the
//! phone, whose connection is in Kotlin.

use crate::dict::DictError;
use hanstat_dict::transfer::{self, Part, Sink, Source};
use hanstat_reading_core::salvage;
use hanstat_sync::lan::{AssetOffer, Manifest, PeerSyncPrefs, Proposal, TransferPlan};
use hanstat_sync::lan_wire::{self, LeftOut, Limits, Parts, SharedPrefs};
use hanstat_sync::sync_choices;
use hanstat_sync::sync_report;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

type Result<T> = std::result::Result<T, DictError>;

fn parse<T: DeserializeOwned>(json: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| DictError::from(e.to_string()))
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| DictError::from(e.to_string()))
}

fn join<T: Parts>(parts: Vec<String>) -> Result<(T, usize)> {
    let parts = parts.into_iter().map(String::into_bytes);
    lan_wire::join(parts).map_err(|e| DictError::from(e.to_string()))
}

/// The computer's list from its messages. Entries that are not valid are left
/// out and mentioned in `notes`.
#[uniffi::export]
pub fn sync_join_manifest(parts: Vec<String>) -> Result<String> {
    let (mut m, entries): (Manifest, _) = join(parts)?;
    let mut left_out = LeftOut {
        entries,
        ..Default::default()
    };
    lan_wire::clean_manifest(&mut m, Limits::of(lan_wire::WIRE), &mut left_out);
    m.notes.extend(left_out.notes(" from the computer"));
    to_json(&m)
}

#[uniffi::export]
pub fn sync_join_plan(parts: Vec<String>) -> Result<String> {
    to_json(&join::<TransferPlan>(parts)?.0)
}

#[derive(uniffi::Record)]
pub struct SyncProposal {
    pub parts: Vec<String>,
    /// What this phone has left out, for the user.
    pub notes: Vec<String>,
}

/// The messages with this phone's answer to the computer's list. `wire`: the
/// version of the computer.
#[uniffi::export]
pub fn sync_split_proposal(json: String, wire: u32) -> Result<SyncProposal> {
    let read = salvage::read(json.as_bytes()).map_err(|e| DictError::from(e.to_string()));
    let (mut p, entries): (Proposal, _) = read?;
    let mut left_out = LeftOut {
        entries,
        ..Default::default()
    };
    lan_wire::clean_uploads(&mut p, Limits::of(wire), &mut left_out);
    let parts = if wire >= lan_wire::WIRE {
        p.into_parts()
    } else {
        vec![p]
    };
    Ok(SyncProposal {
        parts: parts.iter().map(to_json).collect::<Result<_>>()?,
        notes: left_out.notes(" on this phone"),
    })
}

/// The version of these messages.
#[uniffi::export]
pub fn sync_wire() -> u32 {
    lan_wire::WIRE
}

/// Tells one version of a file from another when a transfer goes on.
#[uniffi::export]
pub fn sync_file_stamp(offer: String) -> Result<String> {
    Ok(lan_wire::asset_stamp(&parse::<AssetOffer>(&offer)?))
}

/// What a new pair of devices syncs.
#[uniffi::export]
pub fn sync_new_pair_prefs() -> Result<String> {
    to_json(&PeerSyncPrefs::for_new_pair())
}

#[derive(uniffi::Record)]
pub struct SyncChoicePart {
    pub key: String,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct SyncChoice {
    pub id: String,
    pub group: String,
    pub name: String,
    pub about: String,
    pub parts: Vec<SyncChoicePart>,
}

/// What a sync can include, as both apps show it.
#[uniffi::export]
pub fn sync_choices() -> Vec<SyncChoice> {
    let part = |p: &sync_choices::Part| SyncChoicePart {
        key: p.key.to_owned(),
        name: p.name.to_owned(),
    };
    let choice = |c: &sync_choices::Choice| SyncChoice {
        id: c.id.to_owned(),
        group: c.group.to_owned(),
        name: c.name.to_owned(),
        about: c.about.to_owned(),
        parts: c.parts.iter().map(part).collect(),
    };
    sync_choices::CHOICES.iter().map(choice).collect()
}

/// The parts that are on.
#[uniffi::export]
pub fn sync_choice_parts(prefs: String) -> Result<Vec<String>> {
    let on = sync_choices::on_parts(parse(&prefs)?);
    Ok(on.into_iter().map(str::to_owned).collect())
}

#[derive(uniffi::Enum)]
pub enum SyncChoiceState {
    Off,
    Some,
    On,
}

/// How much of each choice is on, by its id. `hidden`: parts this app doesn't have.
#[uniffi::export]
pub fn sync_choice_states(
    prefs: String,
    hidden: Vec<String>,
) -> Result<HashMap<String, SyncChoiceState>> {
    let on = sync_choices::on_parts(parse(&prefs)?);
    let hidden: Vec<&str> = hidden.iter().map(String::as_str).collect();
    let state = |c: &sync_choices::Choice| match c.state(&on, &hidden) {
        sync_choices::State::Off => SyncChoiceState::Off,
        sync_choices::State::Some => SyncChoiceState::Some,
        sync_choices::State::On => SyncChoiceState::On,
    };
    let states = sync_choices::CHOICES.iter();
    Ok(states.map(|c| (c.id.to_owned(), state(c))).collect())
}

/// Switch a whole choice on, or off if it was.
#[uniffi::export]
pub fn sync_choice_toggle(prefs: String, id: String, hidden: Vec<String>) -> Result<String> {
    let prefs: PeerSyncPrefs = parse(&prefs)?;
    let hidden: Vec<&str> = hidden.iter().map(String::as_str).collect();
    to_json(&sync_choices::choice(&id).map_or(prefs, |c| c.toggle(prefs, &hidden)))
}

#[uniffi::export]
pub fn sync_choice_set_part(prefs: String, key: String, on: bool) -> Result<String> {
    to_json(&sync_choices::set_part(parse(&prefs)?, &key, on))
}

/// The names of what is on in `other` but not in `prefs`, and both together.
#[derive(uniffi::Record)]
pub struct SyncMissing {
    pub names: Vec<String>,
    pub both: String,
}

#[uniffi::export]
pub fn sync_choices_missing(prefs: String, other: String) -> Result<SyncMissing> {
    let (here, other): (PeerSyncPrefs, PeerSyncPrefs) = (parse(&prefs)?, parse(&other)?);
    let names = sync_choices::missing(here, other);
    Ok(SyncMissing {
        names: names.into_iter().map(str::to_owned).collect(),
        both: to_json(&here.or(other))?,
    })
}

/// The text of "Copy sync report" from a [`sync_report::Report`].
#[uniffi::export]
pub fn sync_report_text(report: String, now_ms: u64) -> Result<String> {
    Ok(sync_report::text(&parse(&report)?, now_ms))
}

/// The choices of a pair after a sync: `{prefs, at, differed?}`.
#[uniffi::export]
pub fn sync_share_prefs(
    here: String,
    here_at: u64,
    there: String,
    there_at: u64,
) -> Result<String> {
    let (here, there): (PeerSyncPrefs, PeerSyncPrefs) = (parse(&here)?, parse(&there)?);
    let (both, differed) = lan_wire::share_prefs(
        SharedPrefs {
            prefs: here,
            at: here_at,
        },
        SharedPrefs {
            prefs: there,
            at: there_at,
        },
    );
    to_json(&serde_json::json!({
        "prefs": both.prefs,
        "at": both.at,
        "differed": differed.then(|| here.or(there)),
    }))
}

/// How much of a file is in `root` from a sync that broke off.
#[uniffi::export]
pub fn sync_file_have(root: String, key: String, stamp: String) -> u64 {
    transfer::have(Path::new(&root), &key, &stamp)
}

#[uniffi::export]
pub fn sync_file_clear(root: String, key: String) {
    transfer::clear(Path::new(&root), &key);
}

/// Delete what syncs left more than two weeks ago.
#[uniffi::export]
pub fn sync_files_prune(root: String) {
    transfer::prune(Path::new(&root));
}

/// Whether the disk has room for `bytes` more and still some to spare.
#[uniffi::export]
pub fn sync_files_fit(root: String, bytes: u64) -> bool {
    transfer::fits(Path::new(&root), bytes)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SyncFilePart {
    pub name: String,
    pub bytes: u64,
}

fn ended() -> DictError {
    DictError::from("This file is already done.".to_owned())
}

/// A file, or a dictionary's folder, on its way out.
#[derive(uniffi::Object)]
pub struct SyncSource(Mutex<Option<Source>>);

#[uniffi::export]
impl SyncSource {
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Self> {
        let source = Source::open(Path::new(&path)).map_err(|e| DictError::from(e.to_string()))?;
        Ok(Self(Mutex::new(Some(source))))
    }

    pub fn parts(&self) -> Vec<SyncFilePart> {
        let source = self.0.lock().unwrap();
        let parts = source.as_ref().map_or(&[][..], |s| s.parts());
        parts
            .iter()
            .map(|p| SyncFilePart {
                name: p.name.clone(),
                bytes: p.bytes,
            })
            .collect()
    }

    pub fn bytes(&self) -> u64 {
        self.0.lock().unwrap().as_ref().map_or(0, Source::bytes)
    }

    /// Go past what the other device has.
    pub fn skip(&self, bytes: u64) -> Result<()> {
        let mut source = self.0.lock().unwrap();
        source
            .as_mut()
            .ok_or_else(ended)?
            .skip(bytes)
            .map_err(|e| DictError::from(e.to_string()))
    }

    /// The next piece. Empty at the end.
    pub fn read(&self) -> Result<Vec<u8>> {
        let mut source = self.0.lock().unwrap();
        let mut buf = vec![0; transfer::CHUNK];
        let n = source
            .as_mut()
            .ok_or_else(ended)?
            .read(&mut buf)
            .map_err(|e| DictError::from(e.to_string()))?;
        buf.truncate(n);
        Ok(buf)
    }

    /// The hash of everything, once it is read.
    pub fn finish(&self) -> Result<String> {
        let source = self.0.lock().unwrap().take().ok_or_else(ended)?;
        Ok(source.finish())
    }
}

/// A file, or a dictionary's folder, on its way in.
#[derive(uniffi::Object)]
pub struct SyncSink(Mutex<Option<Sink>>);

#[uniffi::export]
impl SyncSink {
    #[uniffi::constructor]
    pub fn open(
        root: String,
        key: String,
        stamp: String,
        parts: Vec<SyncFilePart>,
        offset: u64,
    ) -> Self {
        let parts = parts
            .into_iter()
            .map(|p| Part {
                name: p.name,
                bytes: p.bytes,
            })
            .collect();
        let sink = Sink::open(Path::new(&root), &key, &stamp, parts, offset);
        Self(Mutex::new(Some(sink)))
    }

    /// An error is kept for [`Self::finish`]: the rest must still be read.
    pub fn write(&self, bytes: Vec<u8>) {
        if let Some(sink) = self.0.lock().unwrap().as_mut() {
            sink.write(&bytes);
        }
    }

    /// The path of what arrived, to be moved to its place.
    pub fn finish(&self, sha256: String) -> Result<String> {
        let sink = self.0.lock().unwrap().take().ok_or_else(ended)?;
        let path = sink.finish(&sha256).map_err(DictError::from)?;
        Ok(path.to_string_lossy().into_owned())
    }
}
