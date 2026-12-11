//! The shown name is 夜读; `hanstat` stays only as an identifier (files,
//! folders, the repository, keys, formats, commands). This finds string
//! literals that use hanstat as a word, which is how a user would see it.

use std::path::{Path, PathBuf};

/// Literals that hold hanstat as a word and are not the shown name: the file
/// and the text. Identifiers such as `hanstat-cli`, `hanstat.exe` or
/// `urn:hanstat:…` need no entry (see [`is_word`]).
const ALLOWED: &[(&str, &str)] = &[
    // The app folders.
    ("src/data_dir.rs", "hanstat"),
    ("src/books.rs", "hanstat"),
    // Vulkan's application name.
    ("src/gpu.rs", "hanstat"),
    // The tag on cards made from the popup, and the field of a test.
    ("src/anki_connect.rs", "hanstat"),
    ("src/desktop/dict_popup.rs", "hanstat"),
    // What the cache and the stored secrets are found by.
    ("src/cache.rs", "hanstat analysis"),
    ("src/secret.rs", "hanstat"),
    ("src/secret.rs", "hanstat test secret"),
    (
        "src/desktop/catalogues_backend.rs",
        "hanstat duchinese session",
    ),
    ("src/desktop/catalogues_backend.rs", "hanstat: DuChinese"),
    (
        "src/desktop/catalogues_backend.rs",
        "hanstat: DuChinese session",
    ),
    ("src/desktop/catalogues_backend.rs", "hanstat jjwxc session"),
    ("src/desktop/catalogues_backend.rs", "hanstat: JJWXC"),
    (
        "src/desktop/catalogues_backend.rs",
        "hanstat: JJWXC session",
    ),
    ("src/desktop/tts_engine.rs", "hanstat azure speech key"),
    ("src/desktop/tts_engine.rs", "hanstat: Azure Speech"),
    ("src/desktop/tts_engine.rs", "hanstat: Azure Speech key"),
    ("src/reader/tts/key.rs", "hanstat azure speech key"),
    ("src/reader/tts/key.rs", "hanstat: Azure Speech"),
    ("src/reader/tts/key.rs", "hanstat: Azure Speech key"),
    // The vendor written into Opus files.
    ("src/reader/tts/opus.rs", "hanstat (libopus {})"),
];

/// The string literals of Rust source (escapes left as written), without
/// those in comments.
fn literals(src: &str) -> Vec<String> {
    let c: Vec<char> = src.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '/' if at(i + 1) == '/' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if at(i + 1) == '*' => {
                let mut depth = 1;
                i += 2;
                while i < c.len() && depth > 0 {
                    match (c[i], at(i + 1)) {
                        ('/', '*') => (depth, i) = (depth + 1, i + 2),
                        ('*', '/') => (depth, i) = (depth - 1, i + 2),
                        _ => i += 1,
                    }
                }
            }
            // A character, not a lifetime: '"' and '\'' must not open anything.
            '\'' if at(i + 1) == '\\' => {
                i += 3;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '\'' if at(i + 2) == '\'' => i += 3,
            // r"…", r#"…"#, br"…", cr"…" (but not a name ending in r).
            'r' if (at(i + 1) == '"' || at(i + 1) == '#')
                && (i == 0
                    || !ident(c[i - 1])
                    || (matches!(c[i - 1], 'b' | 'c') && (i == 1 || !ident(c[i - 2])))) =>
            {
                let mut j = i + 1;
                while at(j) == '#' {
                    j += 1;
                }
                let hashes = j - i - 1;
                // r#name is an identifier.
                if at(j) != '"' {
                    i = j;
                    continue;
                }
                let start = j + 1;
                j = start;
                while j < c.len() && !(c[j] == '"' && (1..=hashes).all(|k| at(j + k) == '#')) {
                    j += 1;
                }
                out.push(c[start..j.min(c.len())].iter().collect());
                i = j + 1 + hashes;
            }
            '"' => {
                let start = i + 1;
                i = start;
                while i < c.len() && c[i] != '"' {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                out.push(c[start..i.min(c.len())].iter().collect());
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// Whether `s` has hanstat as a word of its own, rather than inside a file
/// name, path, URL, id or command.
fn is_word(s: &str) -> bool {
    let lower = s.to_lowercase();
    lower.match_indices("hanstat").any(|(i, m)| {
        let before = lower[..i].chars().next_back();
        let mut rest = lower[i + m.len()..].chars();
        let (after, next) = (rest.next(), rest.next());
        let joins = |c: char| c.is_alphanumeric() || "-_/\\".contains(c);
        let before_ok = before.is_none_or(|c| !joins(c) && c != '.' && c != ':' && c != '<');
        // `hanstat.exe` and `hanstat:x` are ids; "hanstat." and "hanstat: x" are not.
        let after_ok = match after {
            None => true,
            Some('.' | ':') => next.is_none_or(|n| !n.is_alphanumeric()),
            Some(c) => !joins(c),
        };
        before_ok && after_ok
    })
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn the_shown_name_is_yedu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    files.sort();
    let mut wrong = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for f in files {
        let name = f.strip_prefix(root).unwrap().to_string_lossy();
        let name = name.replace('\\', "/");
        for s in literals(&std::fs::read_to_string(&f).unwrap()) {
            if !is_word(&s) {
                continue;
            }
            match ALLOWED.iter().position(|a| *a == (&*name, &*s)) {
                Some(i) => used[i] = true,
                None => wrong.push(format!("{name}: {s:?}")),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "shown as hanstat, not 夜读:\n{}",
        wrong.join("\n")
    );
    let unused: Vec<_> = ALLOWED
        .iter()
        .zip(used)
        .filter(|(_, u)| !u)
        .map(|(a, _)| a)
        .collect();
    assert!(unused.is_empty(), "no longer in the source: {unused:?}");
}

#[test]
fn finds_the_name_as_a_word() {
    for s in [
        "hanstat",
        "Hanstat library",
        "hanstat's copy",
        "hanstat’s PATH",
        "until hanstat closes.",
        "a newer hanstat",
        "in hanstat.",
        "hanstat: ready",
        "kept \\\n   hanstat reads",
    ] {
        assert!(is_word(s), "{s:?}");
    }
    for s in [
        "hanstat-cli",
        "hanstat.exe",
        "Move hanstat.app to Applications",
        "share/hanstat/fonts",
        "urn:hanstat:duchinese:",
        "io.github.caocaochan.hanstat",
        "hanstat/",
        "hanstat_ab.mp3",
        "HANSTAT_NO_UPDATE is set",
        "caocaochan/hanstat",
    ] {
        assert!(!is_word(s), "{s:?}");
    }
    let src = r####"
        // "in a comment"
        /* "also /* nested */ here" */
        let a = "one \"two\""; let q = '"'; let e = '\''; let l: &'static str = r#"raw "x""#;
        for r in [b"bytes", br"more"] {}
    "####;
    assert_eq!(
        literals(src),
        ["one \\\"two\\\"", "raw \"x\"", "bytes", "more"]
    );
}
