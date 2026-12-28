use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

fn main() {
    main_stack();
    icon();
    reed_icons();
    font_previews();
    analysis_fingerprint();
}

// Windows gives the main thread 1 MB, Linux and macOS 8 MB. The views of the
// GUI build deep trees: in dev builds, Reader appearance needs more than 1 MB.
fn main_stack() {
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") == "windows" && var("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}

// The same SVG filenames define the Android Glyph enum. No hand-maintained
// registry or font codepoints. Only older Progress keys need aliases.
fn reed_icons() {
    let dir = Path::new("assets/icons/reed");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names = BTreeSet::new();
    let mut entries = String::new();
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|x| x == "svg") {
            names.insert(path.file_stem().unwrap().to_str().unwrap().to_owned());
        }
    }
    let mut aliases = std::collections::BTreeMap::new();
    for line in std::fs::read_to_string(dir.join("aliases.txt"))
        .unwrap()
        .lines()
    {
        let (alias, name) = line.split_once(' ').unwrap();
        assert!(
            names.contains(name) && !names.contains(alias),
            "bad Reed alias {line}"
        );
        assert!(aliases.insert(alias.to_owned(), name.to_owned()).is_none());
    }
    for name in &names {
        let variant: String = name
            .split('-')
            .map(|word| {
                assert!(
                    !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()),
                    "invalid icon name {name}"
                );
                word[..1].to_ascii_uppercase() + &word[1..]
            })
            .collect();
        entries.push_str(&format!("    {variant} => {name:?}"));
        for (alias, target) in &aliases {
            if target == name {
                entries.push_str(&format!(" | {alias:?}"));
            }
        }
        entries.push_str(",\n");
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("reed.rs"), format!("reed! {{\n{entries}}}\n")).unwrap();
}

// Share the wizard's offline glyph samples with Android, even before a font is installed.
fn font_previews() {
    let dir = "android/app/src/main/assets/font-previews";
    println!("cargo:rerun-if-changed={dir}");
    let mut files = Vec::new();
    walk(Path::new(dir), &mut files);
    files.sort();
    let mut table = String::from("&[\n");
    for path in files
        .iter()
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
    {
        let id = path.file_stem().unwrap().to_string_lossy();
        table.push_str(&format!("({id:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{dir}/{id}.png\")) as &[u8]),\n"));
    }
    table.push(']');
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("font_previews.rs"), table).unwrap();
}

// Embeds the app icons as icon resources. ID 1, the first, is the default design
// (assets/icons/default): Explorer, shortcuts and the window class use it. The
// other designs, for the Appearance setting, follow in `AppIcon::ALL` order;
// src/desktop/app_icon.rs loads them by these IDs, so keep both lists in step.
const WINDOWS_ICONS: &[(&str, &str)] = &[
    ("assets/icons/default/icon.ico", "1"),
    ("assets/icons/moonrise/icon.ico", "2"),
    ("assets/icons/echo/icon.ico", "3"),
    ("assets/icons/rooftop/icon.ico", "4"),
    ("assets/icons/blossom-lake/icon.ico", "5"),
];

fn icon() {
    for (path, _) in WINDOWS_ICONS {
        println!("cargo:rerun-if-changed={path}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        for (path, id) in WINDOWS_ICONS {
            res.set_icon_with_id(path, id);
        }
        res
            // The shown name; Task Manager and "Open with" read FileDescription.
            .set("ProductName", "夜读")
            .set("FileDescription", "夜读")
            .compile()
            .expect("failed to compile the Windows icon resource");
    }
}

/// Explicit allowlist of sources and embedded tables that can change what
/// `analyze::analyze_book` counts for a given text, segmenter, model and word
/// lists. Using an allowlist (rather than excluding non-analysis files) ensures
/// newly added UI, sync, TTS, catalogue or settings modules cannot accidentally
/// invalidate every user's Library cache.
///
/// Not here:
/// * `src/seg_llm.rs` — versioned by `seg_llm::method()` in the cache key, so
///   prompt/parser tweaks only invalidate LLM-reviewed entries.
/// * `src/cache.rs` — versioned by its own `FORMAT` constant in the cache key.
/// * Vocabulary level lists (`data/HSK*.tsv`, `data/TOCFL-*.tsv`,
///   `data/Korean-curriculum-*.tsv`) — applied after counting.
const ANALYSIS_SOURCES: &[&str] = &[
    "src/analyze.rs",
    "src/segment.rs",
    "src/korean.rs",
    "crates/analysis/Cargo.toml",
    "crates/analysis/src",
    "crates/reading-core/src/chars.rs",
    "crates/reading-core/src/script.rs",
    "data/CEDICT-words.txt",
    "data/chengyu.txt",
    "data/extra-words.txt",
    "data/normative-words.txt",
    "data/STCharacters.txt",
    "data/STPhrases.txt",
    "data/TSCharacters.txt",
];

/// Sources and manifest that can change what text and chapters are extracted
/// from an EPUB or TXT file.
const EXTRACTION_SOURCES: &[&str] = &[
    "src/extract",
    "crates/reading-core/src/extract",
    "crates/reading-core/Cargo.toml",
];

/// Sources outside [`ANALYSIS_SOURCES`] that still change a Library row's
/// counts or word data for the same book and settings.
///
/// Not here: the known words (`known.rs`, the vocabulary lists, Anki), which
/// reach a row as content, the words themselves being hashed with its inputs
/// (`lang_inputs_digest`); and the coverage, in [`COVERAGE_SOURCES`].
const LIBRARY_SOURCES: &[&str] = &[
    "src/extract",
    "crates/reading-core/src/extract",
    "crates/reading-core/Cargo.toml",
    "src/history/row.rs",
    "src/profile.rs",
];

/// What turns a row's word data and the known words into its known-word
/// shares (`BookCoverage::compute`, `history::Known`).
const COVERAGE_SOURCES: &[&str] = &["src/anki.rs", "src/history/coverage.rs"];

/// What `hanstat_reading_core::tree::build` reads a chapter's text with.
const READER_TEXT_SOURCES: &[&str] = &[
    "crates/reading-core/src/tree.rs",
    "crates/reading-core/src/css.rs",
    "crates/reading-core/src/style.rs",
    "crates/reading-core/src/epub.rs",
];

/// `HANSTAT_ANALYSIS_FINGERPRINT`: a hash of the analysis sources, the tables
/// they embed, and the resolved dependency graph of `hanstat-analysis` in
/// `Cargo.lock`. The analysis cache (`src/cache.rs`) puts it in every key, so
/// results saved by a build whose analysis differs are never read, while
/// releases touching UI, sync, TTS, dictionaries, or unrelated dependencies in
/// the root `Cargo.toml` / `Cargo.lock` keep the cache and Library intact.
fn analysis_fingerprint() {
    let mut watched = BTreeSet::from(["build.rs", "Cargo.lock"]);
    for list in [
        ANALYSIS_SOURCES,
        EXTRACTION_SOURCES,
        LIBRARY_SOURCES,
        COVERAGE_SOURCES,
        READER_TEXT_SOURCES,
    ] {
        watched.extend(list.iter().copied());
    }
    for p in watched {
        println!("cargo:rerun-if-changed={p}");
    }

    let lock = parse_lockfile(&read("Cargo.lock"));

    let mut analysis = Fnv::new();
    hash_files(&mut analysis, ANALYSIS_SOURCES);
    hash_lock_closure(&mut analysis, &lock, "hanstat-analysis");
    println!(
        "cargo:rustc-env=HANSTAT_ANALYSIS_FINGERPRINT={:016x}",
        analysis.0
    );

    // `HANSTAT_LIBRARY_FINGERPRINT`: the analysis plus what turns it into a
    // Library row (the text, discovered names, the row and its word data).
    // A Library row recorded by a build with another one is analysed again
    // in the background.
    let mut lib = Fnv::new();
    lib.item(format!("{:016x}", analysis.0).as_bytes());
    hash_files(&mut lib, LIBRARY_SOURCES);
    println!("cargo:rustc-env=HANSTAT_LIBRARY_FINGERPRINT={:016x}", lib.0);

    let mut extraction = Fnv::new();
    hash_files(&mut extraction, EXTRACTION_SOURCES);
    hash_lock_closure(&mut extraction, &lock, "hanstat-reading-core");
    println!(
        "cargo:rustc-env=HANSTAT_EXTRACTION_FINGERPRINT={:016x}",
        extraction.0
    );

    // `HANSTAT_COVERAGE_FINGERPRINT`: how a row's known-word shares are
    // worked out from its word data. A row recorded by a build with another
    // one is updated from its saved word data, without analysing the book.
    let mut cov = Fnv::new();
    hash_files(&mut cov, COVERAGE_SOURCES);
    println!(
        "cargo:rustc-env=HANSTAT_COVERAGE_FINGERPRINT={:016x}",
        cov.0
    );

    // `HANSTAT_READER_TEXT_FINGERPRINT`: how the reader counts a chapter's
    // characters (its places are offsets in them). Chapter lengths saved by
    // a build with another one are worked out again (`chapter_lengths.rs`).
    let mut text = Fnv::new();
    hash_files(&mut text, READER_TEXT_SOURCES);
    println!(
        "cargo:rustc-env=HANSTAT_READER_TEXT_FINGERPRINT={:016x}",
        text.0
    );
}

#[derive(Default)]
struct LockPackage {
    name: String,
    version: String,
    source: String,
    checksum: String,
    deps: Vec<String>,
}

/// Parse `[[package]]` entries from `Cargo.lock` (lockfile v3/v4) without
/// adding a build dependency.
fn parse_lockfile(contents: &str) -> Vec<LockPackage> {
    let mut packages = Vec::new();
    let mut cur: Option<LockPackage> = None;
    let mut in_deps = false;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line == "[[package]]" {
            if let Some(pkg) = cur.take() {
                packages.push(pkg);
            }
            cur = Some(LockPackage::default());
            in_deps = false;
            continue;
        }
        let Some(pkg) = cur.as_mut() else {
            continue;
        };
        if in_deps {
            if line == "]" {
                in_deps = false;
            } else if let Some(dep) = parse_quoted(line.trim_end_matches(',').trim()) {
                pkg.deps.push(dep);
            }
            continue;
        }
        if let Some(v) = line.strip_prefix("name = ").and_then(parse_quoted) {
            pkg.name = v;
        } else if let Some(v) = line.strip_prefix("version = ").and_then(parse_quoted) {
            pkg.version = v;
        } else if let Some(v) = line.strip_prefix("source = ").and_then(parse_quoted) {
            pkg.source = v;
        } else if let Some(v) = line.strip_prefix("checksum = ").and_then(parse_quoted) {
            pkg.checksum = v;
        } else if line == "dependencies = [" {
            in_deps = true;
        }
    }
    if let Some(pkg) = cur {
        packages.push(pkg);
    }
    packages
}

fn parse_quoted(s: &str) -> Option<String> {
    s.strip_prefix('"')?.strip_suffix('"').map(str::to_owned)
}

/// Hash the canonical `(name, version, source, checksum)` of `root_name` and
/// every package reachable from it in `Cargo.lock`.
///
/// Hashing resolved package tuples instead of raw lockfile text ensures that
/// unrelated crates added to the workspace (even if they introduce a second
/// version of a shared crate and cause Cargo to append version disambiguators
/// to `dependencies = [...]`) do not change the fingerprint.
fn hash_lock_closure(h: &mut Fnv, packages: &[LockPackage], root_name: &str) {
    let roots: Vec<usize> = packages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| (p.name == root_name).then_some(i))
        .collect();
    assert_eq!(
        roots.len(),
        1,
        "expected exactly one `{root_name}` package in Cargo.lock, found {}",
        roots.len()
    );

    let mut visited = vec![false; packages.len()];
    let mut queue = VecDeque::new();
    visited[roots[0]] = true;
    queue.push_back(roots[0]);

    while let Some(idx) = queue.pop_front() {
        for spec in &packages[idx].deps {
            let mut parts = spec.splitn(3, ' ');
            let dep_name = parts.next().expect("non-empty Cargo.lock dependency");
            let dep_ver = parts.next();
            let dep_src = parts
                .next()
                .map(|s| s.trim_start_matches('(').trim_end_matches(')'));

            let mut matched = false;
            for (cand_idx, cand) in packages.iter().enumerate() {
                if cand.name != dep_name {
                    continue;
                }
                if let Some(ver) = dep_ver
                    && cand.version != ver
                {
                    continue;
                }
                if let Some(src) = dep_src
                    && cand.source != src
                {
                    continue;
                }
                matched = true;
                if !visited[cand_idx] {
                    visited[cand_idx] = true;
                    queue.push_back(cand_idx);
                }
            }
            assert!(
                matched,
                "Cargo.lock dependency `{spec}` of `{}` did not match any [[package]]",
                packages[idx].name
            );
        }
    }

    let mut resolved: Vec<(&str, &str, &str, &str)> = packages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            visited[i].then_some((
                p.name.as_str(),
                p.version.as_str(),
                p.source.as_str(),
                p.checksum.as_str(),
            ))
        })
        .collect();
    resolved.sort_unstable();
    assert!(
        resolved.len() > 1,
        "lockfile closure for `{root_name}` unexpectedly empty"
    );

    for (name, version, source, checksum) in resolved {
        h.item(name.as_bytes());
        h.item(version.as_bytes());
        h.item(source.as_bytes());
        h.item(checksum.as_bytes());
    }
}

/// Hash these files (directories: every file under them), in name order.
fn hash_files(h: &mut Fnv, paths: &[&str]) {
    let mut files = Vec::new();
    for p in paths {
        let p = Path::new(p);
        if p.is_dir() {
            walk(p, &mut files);
        } else {
            files.push(p.to_path_buf());
        }
    }
    let mut files: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|p| (p.to_string_lossy().replace('\\', "/"), p))
        .collect();
    files.sort();
    for (name, path) in &files {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{name}: {e}"));
        h.item(name.as_bytes());
        h.item(&bytes);
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let p = e.expect("directory entry").path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// 64-bit FNV-1a: stable across toolchains (unlike `DefaultHasher`) and needs
/// no build dependency. It only has to tell successive versions of the
/// sources apart; the cache key itself is SHA-256.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    /// One length-prefixed item. Carriage returns are skipped, so a checkout
    /// with CRLF line endings gives the same fingerprint.
    fn item(&mut self, bytes: &[u8]) {
        let text = || bytes.iter().copied().filter(|b| *b != b'\r');
        for b in (text().count() as u64)
            .to_le_bytes()
            .into_iter()
            .chain(text())
        {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}
