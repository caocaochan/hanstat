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
    // The old names of the program files, in patches from older releases.
    ("crates/update/src/make.rs", "hanstat"),
    // Vulkan's application name.
    ("src/gpu.rs", "hanstat"),
    // The field of an AnkiConnect test.
    ("src/anki_connect.rs", "hanstat"),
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
    (
        "src/desktop/gongzicp_backend.rs",
        "hanstat gongzicp session",
    ),
    ("src/desktop/gongzicp_backend.rs", "hanstat: Gongzicp"),
    (
        "src/desktop/gongzicp_backend.rs",
        "hanstat: Gongzicp session",
    ),
    ("src/desktop/myrics_backend.rs", "hanstat myrics session"),
    ("src/desktop/myrics_backend.rs", "hanstat: Myrics"),
    ("src/desktop/myrics_backend.rs", "hanstat: Myrics session"),
    ("src/desktop/tts_engine.rs", "hanstat azure speech key"),
    ("src/desktop/tts_engine.rs", "hanstat: Azure Speech"),
    ("src/desktop/tts_engine.rs", "hanstat: Azure Speech key"),
    ("src/reader/tts/key.rs", "hanstat azure speech key"),
    ("src/reader/tts/key.rs", "hanstat: Azure Speech"),
    ("src/reader/tts/key.rs", "hanstat: Azure Speech key"),
    // The vendor written into Opus files.
    ("src/reader/tts/opus.rs", "hanstat (libopus {})"),
    ("crates/media/src/audio.rs", "hanstat"),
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

fn files_with_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries {
        let p = e.unwrap().path();
        if p.is_dir() {
            files_with_ext(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

/// The string literals of Kotlin source (including triple-quoted raw strings),
/// without those in comments.
fn kotlin_literals(src: &str) -> Vec<String> {
    let c: Vec<char> = src.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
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
            '\'' if at(i + 1) == '\\' => {
                i += 3;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '\'' if at(i + 2) == '\'' => i += 3,
            '"' if at(i + 1) == '"' && at(i + 2) == '"' => {
                let start = i + 3;
                i = start;
                while i < c.len() && !(c[i] == '"' && at(i + 1) == '"' && at(i + 2) == '"') {
                    i += 1;
                }
                out.push(c[start..i.min(c.len())].iter().collect());
                i += 3;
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

/// Text segments and attribute values from an XML file, skipping `<!-- … -->` comments.
fn xml_texts(src: &str) -> Vec<String> {
    let mut stripped = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("<!--") {
        stripped.push_str(&rest[..start]);
        match rest[start + 4..].find("-->") {
            Some(end) => rest = &rest[start + 4 + end + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    stripped.push_str(rest);

    let mut out = Vec::new();
    let mut in_tag = false;
    let mut in_quote: Option<char> = None;
    let mut buf = String::new();
    for ch in stripped.chars() {
        if let Some(q) = in_quote {
            if ch == q {
                if !buf.trim().is_empty() {
                    out.push(std::mem::take(&mut buf));
                } else {
                    buf.clear();
                }
                in_quote = None;
            } else {
                buf.push(ch);
            }
        } else if in_tag {
            if ch == '"' || ch == '\'' {
                in_quote = Some(ch);
                buf.clear();
            } else if ch == '>' {
                in_tag = false;
                buf.clear();
            }
        } else if ch == '<' {
            if !buf.trim().is_empty() {
                out.push(std::mem::take(&mut buf));
            } else {
                buf.clear();
            }
            in_tag = true;
        } else {
            buf.push(ch);
        }
    }
    if !buf.trim().is_empty() {
        out.push(buf);
    }
    out
}

#[test]
fn the_shown_name_is_yedu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut rust = Vec::new();
    files_with_ext(&root.join("src"), "rs", &mut rust);
    files_with_ext(&root.join("crates"), "rs", &mut rust);
    rust.sort();

    let mut kotlin = Vec::new();
    files_with_ext(&root.join("android/app/src/main/java"), "kt", &mut kotlin);
    kotlin.sort();

    let mut xml = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join("android/app/src")) {
        for e in entries.flatten() {
            let res = e.path().join("res");
            if res.is_dir() {
                files_with_ext(&res, "xml", &mut xml);
            }
        }
    }
    xml.sort();

    let mut wrong = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    let mut check_literals = |f: &Path, items: Vec<String>| {
        let name = f.strip_prefix(root).unwrap().to_string_lossy();
        let name = name.replace('\\', "/");
        for s in items {
            if !is_word(&s) {
                continue;
            }
            match ALLOWED.iter().position(|a| *a == (&*name, &*s)) {
                Some(i) => used[i] = true,
                None => wrong.push(format!("{name}: {s:?}")),
            }
        }
    };

    for f in &rust {
        check_literals(f, literals(&std::fs::read_to_string(f).unwrap()));
    }
    for f in &kotlin {
        check_literals(f, kotlin_literals(&std::fs::read_to_string(f).unwrap()));
    }
    for f in &xml {
        check_literals(f, xml_texts(&std::fs::read_to_string(f).unwrap()));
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

    let kt = r####"
        // "comment"
        /* /* nested */ "also comment" */
        val a = "from Hanstat?"
        val b = """raw "Hanstat" text"""
        val c = '"'
    "####;
    assert_eq!(
        kotlin_literals(kt),
        ["from Hanstat?", "raw \"Hanstat\" text"]
    );

    let xml = r#"<!-- Hanstat comment --><resources><string name="app_name">夜读</string><item label="Hanstat"/></resources>"#;
    assert_eq!(xml_texts(xml), ["app_name", "夜读", "Hanstat"]);
}
