use super::*;
use crate::patch::check_file;
use std::path::PathBuf;

/// Bytes that don't compress, the same for the same seed.
fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

/// A program and the next version of it: bytes changed, put in, taken out and moved.
fn versions() -> (Vec<u8>, Vec<u8>) {
    let old = noise(7, 3 << 20);
    let mut new = old.clone();
    for i in (0..new.len()).step_by(5000) {
        new[i] = new[i].wrapping_add(3);
    }
    let moved: Vec<u8> = new.drain(100_000..400_000).collect();
    new.extend_from_slice(&moved);
    new.splice(2_000_000..2_000_000, noise(9, 70_000));
    (old, new)
}

struct Case {
    dir: tempfile::TempDir,
    target: Target,
    old: Vec<u8>,
}

impl Case {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = versions();
        let library = noise(11, 2 << 20);
        let release = |exe: &[u8], text: &[u8]| {
            Release::from([
                ("yedu.exe".into(), (exe.to_vec(), true)),
                ("same.dll".into(), (library.clone(), false)),
                ("README.md".into(), (text.to_vec(), false)),
            ])
        };
        let (before, after) = (release(&old, b"old text"), release(&new, b"new text"));
        let mut pack = Vec::new();
        let mut packer = Packer::new(&after, &mut pack).unwrap();
        let patch = packer.patch(&before).unwrap();
        packer.add("2026.12.30.00", patch).unwrap();
        let target = packer.finish().unwrap();
        std::fs::write(dir.path().join("pack"), &pack).unwrap();
        for (path, (data, _)) in &before {
            std::fs::write(dir.path().join(path), data).unwrap();
        }
        std::fs::create_dir(dir.path().join("new")).unwrap();
        Self { dir, target, old }
    }

    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn section(&self) -> &Section {
        &self.target.patches[0]
    }

    /// The section as if downloaded.
    fn download(&self, section: &Section) -> Vec<u8> {
        let pack = std::fs::read(self.path("pack")).unwrap();
        pack[section.offset as usize..][..section.length as usize].to_vec()
    }

    fn rebuild(&self, section: &Section, data: &[u8]) -> Result<(), String> {
        std::fs::write(self.path("section"), data).unwrap();
        rebuild(
            &self.target,
            section,
            &self.path("section"),
            &|p| self.path(p),
            &|f| self.path("new").join(&f.path),
            &mut |_| true,
        )
    }
}

#[test]
fn a_patch_and_the_full_files_rebuild_the_release() {
    let c = Case::new();
    // README whole, the library unchanged, the program patched.
    assert!(matches!(
        c.section().parts[..],
        [Part::Whole { .. }, Part::Keep { .. }, Part::Patch { .. }]
    ));
    assert!(c.section().length < 400_000, "{}", c.section().length);
    assert!(is_installed(&c.target, c.section(), &|p| c.path(p)));
    for section in [c.section(), &c.target.full] {
        c.rebuild(section, &c.download(section)).unwrap();
        for f in &c.target.files {
            assert!(check_file(&c.path("new").join(&f.path), f.size, &f.sha256));
        }
    }
    // As the release workflow checks it.
    let try_dir = c.path("try");
    let old = Release::from(
        ["yedu.exe", "same.dll"]
            .map(|p| (p.to_owned(), (std::fs::read(c.path(p)).unwrap(), false))),
    );
    try_out(
        &c.target,
        c.section(),
        &c.path("pack"),
        Some(&old),
        &try_dir,
    )
    .unwrap();
}

#[test]
fn edited_texts_do_not_matter_but_edited_programs_do() {
    let c = Case::new();
    std::fs::remove_file(c.path("README.md")).unwrap();
    assert!(is_installed(&c.target, c.section(), &|p| c.path(p)));
    for file in ["yedu.exe", "same.dll"] {
        let mut data = std::fs::read(c.path(file)).unwrap();
        data[1000] ^= 1;
        std::fs::write(c.path(file), &data).unwrap();
        assert!(!is_installed(&c.target, c.section(), &|p| c.path(p)));
        data[1000] ^= 1;
        std::fs::write(c.path(file), &data).unwrap();
        assert!(is_installed(&c.target, c.section(), &|p| c.path(p)));
    }
    std::fs::remove_file(c.path("same.dll")).unwrap();
    assert!(!is_installed(&c.target, c.section(), &|p| c.path(p)));
    assert!(is_installed(&c.target, &c.target.full, &|p| c.path(p)));
}

/// Whatever is wrong, the result is an error and no file under the new name.
#[test]
fn damage_is_always_noticed() {
    let c = Case::new();
    let good = c.download(c.section());
    let exe = c.path("new").join("yedu.exe");
    let fails = |data: &[u8], what: &str| {
        assert!(c.rebuild(c.section(), data).is_err(), "{what}");
        assert!(!exe.exists(), "{what}");
    };
    let Part::Patch { offset, length, .. } = c.section().parts[2] else {
        panic!()
    };
    let (start, end) = (offset as usize, (offset + length) as usize);
    // The whole header, then bytes all over the streams.
    for i in (start..start + 32).chain((start + 32..end).step_by(9973)) {
        let mut data = good.clone();
        data[i] ^= 0x40;
        fails(&data, &format!("byte {i}"));
    }
    for len in [start, start + 10, start + 32, start + 40, end - 1] {
        fails(&good[..len], &format!("cut at {len}"));
    }
    // Numbers in the header that lie.
    for field in 1..4 {
        for value in [0, 1, u64::MAX, u64::MAX / 2, length] {
            let mut data = good.clone();
            data[start + field * 8..start + field * 8 + 8].copy_from_slice(&value.to_le_bytes());
            fails(&data, &format!("field {field} = {value}"));
        }
    }
    fails(b"<html>Not found</html>", "a web page");
    // A wrong and a cut off old file.
    let mut other = c.old.clone();
    other[5] ^= 1;
    std::fs::write(c.path("yedu.exe"), &other).unwrap();
    fails(&good, "another old file");
    std::fs::write(c.path("yedu.exe"), &c.old[..c.old.len() / 2]).unwrap();
    fails(&good, "half an old file");
    std::fs::remove_file(c.path("yedu.exe")).unwrap();
    fails(&good, "no old file");
}

#[test]
fn a_file_never_gets_longer_than_the_manifest_says() {
    let mut c = Case::new();
    c.target.files[2].size -= 1;
    let good = c.download(c.section());
    assert!(c.rebuild(c.section(), &good).is_err());
    let good = c.download(&c.target.full);
    assert!(c.rebuild(&c.target.full, &good).is_err());
    assert!(!c.path("new").join("yedu.exe").exists());
}

#[test]
fn it_reports_progress_and_can_be_stopped() {
    let c = Case::new();
    std::fs::write(c.path("section"), c.download(c.section())).unwrap();
    let run = |progress: &mut dyn FnMut(u64) -> bool| {
        rebuild(
            &c.target,
            c.section(),
            &c.path("section"),
            &|p| c.path(p),
            &|f| c.path("new").join(&f.path),
            progress,
        )
    };
    let mut last = 0;
    run(&mut |n| {
        assert!(n > last && n <= c.target.size());
        last = n;
        true
    })
    .unwrap();
    assert!(last > c.target.size() / 2);
    std::fs::remove_file(c.path("new").join("yedu.exe")).unwrap();
    assert!(run(&mut |n| n < 3 << 20).is_err());
    assert!(!c.path("new").join("yedu.exe").exists());
}

#[test]
fn small_and_odd_files() {
    for (old, new) in [
        (&b""[..], &b""[..]),
        (b"", b"new"),
        (b"old", b""),
        (b"a", b"a"),
        (b"abc", b"abcabcabcabc"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        let patch = make_patch(old, new).unwrap();
        std::fs::write(p("old"), old).unwrap();
        std::fs::write(p("section"), &patch).unwrap();
        let section = Section {
            from: Some("1".into()),
            offset: 0,
            length: patch.len() as u64,
            sha256: sha256(&patch),
            parts: vec![Part::Patch {
                offset: 0,
                length: patch.len() as u64,
                old: "old".into(),
                old_sha256: sha256(old),
            }],
        };
        let target = Target {
            pack_size: patch.len() as u64,
            files: vec![File {
                path: "new".into(),
                size: new.len() as u64,
                sha256: sha256(new),
                executable: false,
            }],
            full: section.clone(),
            patches: vec![],
        };
        rebuild(
            &target,
            &section,
            &p("section"),
            &p,
            &|f| p(&f.path),
            &mut |_| true,
        )
        .unwrap();
        assert_eq!(std::fs::read(p("new")).unwrap(), new);
    }
}

#[test]
fn archives_are_read_like_the_app_reads_them() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, entries: &[(&str, u32)]| {
        let path = dir.path().join(name);
        let mut w = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (entry, mode) in entries {
            let o = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            w.start_file(*entry, o).unwrap();
            w.write_all(entry.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        path
    };
    let files = |p: &Path| -> Vec<(String, bool)> {
        read_release(p)
            .unwrap()
            .into_iter()
            .map(|(p, (_, x))| (p, x))
            .collect()
    };
    let win = write(
        "w.zip",
        &[
            ("hanstat\\hanstat.exe", 0o644),
            ("hanstat/README.md", 0o644),
        ],
    );
    assert_eq!(
        files(&win),
        [("README.md".into(), false), ("hanstat.exe".into(), false)]
    );
    let mac = write(
        "m.zip",
        &[
            ("Yedu.app/Contents/Info.plist", 0o644),
            ("Yedu.app/Contents/MacOS/yedu", 0o644),
            ("Yedu.app/Contents/MacOS/._yedu", 0o644),
            ("__MACOSX/Yedu.app/._Contents", 0o644),
        ],
    );
    assert_eq!(
        files(&mac),
        [
            ("Contents/Info.plist".into(), false),
            ("Contents/MacOS/yedu".into(), true)
        ]
    );
    assert!(read_release(&write("bad.zip", &[("a/../../b", 0o644)])).is_err());
    // A program that still has the app's former name is found.
    let old = read_release(&win).unwrap();
    assert_eq!(older(&old, "yedu.exe").unwrap().0, "hanstat.exe");
    assert!(older(&old, "yedu-cli.exe").is_none());

    let apk = write("app.apk", &[("classes.dex", 0o644)]);
    assert_eq!(files(&apk), [("yedu.apk".into(), false)]);
}
