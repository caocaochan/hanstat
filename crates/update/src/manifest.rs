use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MANIFEST_NAME: &str = "yedu-updates.json";

/// An app that finds another number downloads the zip or the APK instead.
const FORMAT: u32 = 1;

/// No file of the app is near this. Keeps a wrong manifest from filling the disk.
const MAX_FILE: u64 = 1 << 30;

/// The pack of a target, e.g. `yedu-windows-x64.pack`.
pub fn pack_name(target: &str) -> String {
    format!("yedu-{target}.pack")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// The release this belongs to, e.g. `2026.12.31.00`.
    pub tag: String,
    /// By name: `windows-x64`, `android-arm64`, `ereader-arm64`…
    pub targets: BTreeMap<String, Target>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub pack_size: u64,
    /// The new release's files.
    pub files: Vec<File>,
    /// All of them compressed, for any installed version.
    pub full: Section,
    /// From older releases, newest first.
    pub patches: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// Inside the install folder or bundle, with `/`.
    pub path: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable: bool,
}

/// A range of the pack that turns one installed version into the new one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// The release it starts from; none for the full files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub offset: u64,
    pub length: u64,
    pub sha256: String,
    /// One for each of [`Target::files`], in their order.
    pub parts: Vec<Part>,
}

/// How to get one new file. Offsets count from the start of the section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "lowercase")]
pub enum Part {
    /// The installed file `old` is the new one already.
    Keep { old: String },
    /// Compressed whole.
    Whole { offset: u64, length: u64 },
    /// Changes to the installed file `old`.
    Patch {
        offset: u64,
        length: u64,
        old: String,
        old_sha256: String,
    },
}

/// Read a release's manifest. Everything in it is checked here, so the rest
/// of the crate can rely on its paths, sizes and ranges.
pub fn parse(json: &str, tag: &str) -> Result<Manifest, String> {
    #[derive(Deserialize)]
    struct Head {
        format: u32,
    }
    let bad = |e: serde_json::Error| format!("Unexpected update manifest: {e}");
    // The number first: another format may look different altogether.
    let head: Head = serde_json::from_str(json).map_err(bad)?;
    if head.format != FORMAT {
        return Err(format!("Unknown update manifest format {}", head.format));
    }
    let m: Manifest = serde_json::from_str(json).map_err(bad)?;
    if m.tag != tag {
        return Err(format!("The update manifest of {tag} is for {}", m.tag));
    }
    for (name, t) in &m.targets {
        t.check()
            .map_err(|e| format!("Bad update manifest for {name}: {e}"))?;
    }
    Ok(m)
}

impl Manifest {
    pub fn new(tag: &str) -> Self {
        Self {
            format: FORMAT,
            tag: tag.to_owned(),
            targets: BTreeMap::new(),
        }
    }
}

impl Target {
    /// The patch from release `tag`, if there is one.
    pub fn patch_from(&self, tag: &str) -> Option<&Section> {
        self.patches.iter().find(|s| s.from.as_deref() == Some(tag))
    }

    /// Bytes of all new files together.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    fn check(&self) -> Result<(), String> {
        if self.files.is_empty() {
            return Err("no files".into());
        }
        for (i, f) in self.files.iter().enumerate() {
            if !safe_path(&f.path) {
                return Err(format!("unsafe path {:?}", f.path));
            }
            if self.files[..i]
                .iter()
                .any(|g| g.path.eq_ignore_ascii_case(&f.path))
            {
                return Err(format!("{:?} is there twice", f.path));
            }
            if f.size > MAX_FILE || !is_sha256(&f.sha256) {
                return Err(format!("bad size or hash of {:?}", f.path));
            }
        }
        for s in self.patches.iter().chain([&self.full]) {
            self.check_section(s)?;
        }
        if self.full.from.is_some()
            || !self
                .full
                .parts
                .iter()
                .all(|p| matches!(p, Part::Whole { .. }))
        {
            return Err("the full files need an installed version".into());
        }
        Ok(())
    }

    fn check_section(&self, s: &Section) -> Result<(), String> {
        let what = s.from.as_deref().unwrap_or("full");
        let inside = |offset: u64, length: u64, end: u64| {
            offset.checked_add(length).is_some_and(|e| e <= end)
        };
        if !inside(s.offset, s.length, self.pack_size) || !is_sha256(&s.sha256) {
            return Err(format!("bad range or hash of {what}"));
        }
        if s.parts.len() != self.files.len() {
            return Err(format!("{what} has {} parts", s.parts.len()));
        }
        for p in &s.parts {
            let (range, old) = match p {
                Part::Keep { old } => (None, Some(old)),
                Part::Whole { offset, length } => (Some((*offset, *length)), None),
                Part::Patch {
                    offset,
                    length,
                    old,
                    old_sha256,
                } => {
                    if !is_sha256(old_sha256) {
                        return Err(format!("bad hash of {old:?} in {what}"));
                    }
                    (Some((*offset, *length)), Some(old))
                }
            };
            if old.is_some_and(|p| !safe_path(p)) {
                return Err(format!("unsafe path in {what}"));
            }
            if range.is_some_and(|(o, l)| !inside(o, l, s.length)) {
                return Err(format!("bad range in {what}"));
            }
        }
        Ok(())
    }
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A relative path that stays inside the folder it is joined to, on Windows
/// and Unix.
pub(crate) fn safe_path(path: &str) -> bool {
    path.split('/').all(|p| {
        !p.is_empty()
            && !p.ends_with(['.', ' '])
            && !p.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            && !p.chars().any(char::is_control)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        let whole = Part::Whole {
            offset: 0,
            length: 10,
        };
        let section = |from: Option<&str>, offset, part| Section {
            from: from.map(str::to_owned),
            offset,
            length: 10,
            sha256: "a".repeat(64),
            parts: vec![part],
        };
        Target {
            pack_size: 20,
            files: vec![File {
                path: "yedu.exe".into(),
                size: 100,
                sha256: "b".repeat(64),
                executable: true,
            }],
            full: section(None, 10, whole.clone()),
            patches: vec![section(Some("2026.12.30.00"), 0, whole)],
        }
    }

    fn read(t: Target) -> Result<Manifest, String> {
        let mut m = Manifest::new("2026.12.31.00");
        m.targets.insert("windows-x64".into(), t);
        parse(&serde_json::to_string(&m).unwrap(), "2026.12.31.00")
    }

    #[test]
    fn a_good_manifest_is_read() {
        let m = read(target()).unwrap();
        let t = &m.targets["windows-x64"];
        assert_eq!(*t, target());
        assert_eq!(t.size(), 100);
        assert!(t.patch_from("2026.12.30.00").is_some());
        assert!(t.patch_from("2026.12.29.00").is_none());
    }

    #[test]
    fn other_formats_and_releases_are_refused() {
        assert!(parse(r#"{"format":2,"new":"things"}"#, "2026.12.31.00").is_err());
        assert!(parse("<html>", "2026.12.31.00").is_err());
        let json = serde_json::to_string(&Manifest::new("2026.12.31.00")).unwrap();
        assert!(parse(&json, "2026.12.31.00").is_ok());
        assert!(parse(&json, "2026.12.31.01").is_err());
    }

    #[test]
    fn values_that_lie_are_refused() {
        type Change = fn(&mut Target);
        let changes: [Change; 14] = [
            |t| t.files.clear(),
            |t| t.files[0].path = "../yedu.exe".into(),
            |t| t.files[0].path = "C:/yedu.exe".into(),
            |t| t.files[0].path = "/yedu.exe".into(),
            |t| t.files[0].size = u64::MAX,
            |t| t.files[0].sha256 = "short".into(),
            |t| t.full.offset = 11,
            |t| t.full.offset = u64::MAX,
            |t| t.full.sha256 = "A".repeat(64),
            |t| t.full.parts.clear(),
            |t| t.full.parts[0] = Part::Keep { old: "a".into() },
            |t| {
                t.patches[0].parts[0] = Part::Whole {
                    offset: 1,
                    length: 10,
                }
            },
            |t| t.patches[0].parts[0] = Part::Keep { old: "..".into() },
            |t| {
                t.files.push(t.files[0].clone());
                for s in [&mut t.full, &mut t.patches[0]] {
                    s.parts.push(s.parts[0].clone());
                }
            },
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut t = target();
            change(&mut t);
            assert!(read(t).is_err(), "change {i}");
        }
    }

    #[test]
    fn paths() {
        for p in ["yedu.exe", "Contents/MacOS/yedu", "LICENSE-MIT", "夜读.txt"] {
            assert!(safe_path(p), "{p:?}");
        }
        for p in [
            "", "/a", "a/", "a//b", ".", "..", "a/../b", "a\\b", "a:b", "a.", "a ", "a\0b",
        ] {
            assert!(!safe_path(p), "{p:?}");
        }
    }
}
