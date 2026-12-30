//! Updates by patch, for the desktop app and Android.
//!
//! A release has one `yedu-updates.json` (the [`Manifest`]) and one
//! `yedu-<target>.pack` per platform. A pack holds [`Section`]s one after the
//! other: a patch from each of the last releases, then the new files in full,
//! compressed with zstd. The app asks for the bytes of the one section it
//! needs, checks them with [`check_file`] and lets [`rebuild`] make the new
//! files from the section and the installed files. Nothing installed is
//! touched here: the new files are written where the caller says.
//!
//! The release workflow makes the packs with `yedu-packs` (feature `make`).

mod manifest;
mod patch;

#[cfg(feature = "make")]
pub mod make;

pub use manifest::{File, MANIFEST_NAME, Manifest, Part, Section, Target, pack_name, parse};
pub use patch::{check_file, hash_file, is_installed, rebuild};
