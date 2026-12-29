//! Clean-room Indonesian (*Bahasa Indonesia*) morphological analyser and
//! deinflector, shared by the desktop and Android readers, analysers,
//! dictionary popups, lemma search, and EYD V hyphenator.
//!
//! Policy (`docs/indonesian-plan.md` §5.1):
//! - **Same word (forms together):** active (`meN-`), passive (`di-`), bare
//!   transitive, proclitic (`ku-`, `kau-`), enclitic (`-ku`, `-mu`, `-nya`),
//!   particles (`-lah`, `-kah`, `-tah`, `-pun`), and plain reduplication
//!   (`buku-bukunya` → `buku`). `membaca`, `dibaca`, `kubaca`, `bacalah`,
//!   `membacanya` → `membaca`.
//! - **Different words (derivations apart):** `pembaca`, `bacaan`, `terbaca`,
//!   `membacakan` stay separate lemmas while sharing their attested root
//!   (`baca`) in the popup.
//! - **Never invent a root:** every candidate root must be attested in the
//!   bundled table (`data/id-morph.tsv.gz`: MALINDO Morph 2024 CC BY 4.0 +
//!   Wiktionary/Kaikki CC BY-SA 4.0).

use crate::eu_morph::{Candidate, dedup_candidates, normalize_apostrophes, pos};
use flate2::read::GzDecoder;
use rustc_hash::FxHashMap;
use std::io::Read;
use std::sync::OnceLock;

/// Bundled Indonesian root & exception table (`data/id-morph.tsv.gz`, ~180 KB),
/// decompressed lazily on first Indonesian operation.
static BUNDLED_ID_MORPH_GZ: &[u8] = include_bytes!("../../../data/id-morph.tsv.gz");

/// The 14 fixed `pun` conjunctions written solid per EYD V II.E.3.
pub const FIXED_PUN_14: &[&str] = &[
    "adapun",
    "andaipun",
    "ataupun",
    "bagaimanapun",
    "biarpun",
    "jikapun",
    "kalaupun",
    "kendatipun",
    "maupun",
    "meskipun",
    "sekalipun",
    "sementangpun",
    "sungguhpun",
    "walaupun",
];

/// Frozen / lexicalised reduplicated words that stay whole as dictionary headwords.
pub const FROZEN_DOUBLES: &[&str] = &[
    "kupu-kupu",
    "laki-laki",
    "anai-anai",
    "kura-kura",
    "laba-laba",
    "lumba-lumba",
    "paru-paru",
    "pura-pura",
    "tiba-tiba",
    "sia-sia",
    "rata-rata",
    "kira-kira",
    "masing-masing",
    "kadang-kadang",
    "hati-hati",
    "oleh-oleh",
    "biri-biri",
    "cumi-cumi",
    "gado-gado",
    "kanak-kanak",
    "mata-mata",
    "onde-onde",
    "samar-samar",
    "undang-undang",
    "warna-warni",
    "sayur-mayur",
    "lauk-pauk",
    "ramah-tamah",
    "gerak-gerik",
    "bolak-balik",
    "mondar-mandir",
    "gotong-royong",
    "hiruk-pikuk",
    "porak-poranda",
    "serba-serbi",
    "teka-teki",
    "seluk-beluk",
    "simpang-siur",
    "pontang-panting",
    "kocar-kacir",
    "compang-camping",
    "tunggang-langgang",
];

/// Indonesian title & honorific cues preceding proper names (§2 Names).
pub const NAME_CUES: &[&str] = &[
    "pak", "bapak", "bu", "ibu", "bang", "abang", "mbak", "mas", "tuan", "nyonya", "haji",
    "hajjah", "si", "sang", "kak", "kakak", "dik", "adik", "om", "tante", "eyang", "mbah", "kyai",
    "kiai", "ustaz", "ustadz", "ustazah", "dokter", "profesor", "insinyur", "raden", "sultan",
    "raja", "ratu", "pangeran", "putri", "datuk", "engku", "sdr", "tn", "ny", "bpk",
];

#[derive(Clone, Debug)]
struct RootInfo {
    tier: u8,
    freq_x100: u16,
    active_men: Option<String>,
}

#[derive(Clone, Debug)]
struct ExceptionEntry {
    root: String,
    lemma: String,
    affix_split: String,
}

struct MorphTable {
    roots: FxHashMap<String, RootInfo>,
    /// Reverse map: active `meN-` lemma (e.g. `"membaca"`) → bare root (`"baca"`).
    men_to_root: FxHashMap<String, String>,
    exceptions: FxHashMap<String, Vec<ExceptionEntry>>,
}

static MORPH_TABLE: OnceLock<MorphTable> = OnceLock::new();

fn morph_table() -> &'static MorphTable {
    MORPH_TABLE.get_or_init(|| {
        let mut roots: FxHashMap<String, RootInfo> = FxHashMap::default();
        let mut men_to_root: FxHashMap<String, String> = FxHashMap::default();
        let mut exceptions: FxHashMap<String, Vec<ExceptionEntry>> = FxHashMap::default();

        let mut dec = GzDecoder::new(BUNDLED_ID_MORPH_GZ);
        let mut text = String::new();
        if dec.read_to_string(&mut text).is_ok() {
            for line in text.lines() {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let mut cols = line.split('\t');
                match cols.next() {
                    Some("R") => {
                        let (Some(root), Some(tier_s), Some(freq_s), men_opt) =
                            (cols.next(), cols.next(), cols.next(), cols.next())
                        else {
                            continue;
                        };
                        let tier = tier_s.parse::<u8>().unwrap_or(1);
                        let freq_x100 = freq_s.parse::<u16>().unwrap_or(0);
                        let active_men = men_opt.filter(|s| !s.is_empty()).map(str::to_owned);
                        if let Some(ref m) = active_men {
                            men_to_root
                                .entry(m.clone())
                                .or_insert_with(|| root.to_owned());
                        }
                        roots.insert(
                            root.to_owned(),
                            RootInfo {
                                tier,
                                freq_x100,
                                active_men,
                            },
                        );
                    }
                    Some("E") => {
                        let (Some(surf), Some(root), Some(lemma), split_opt) =
                            (cols.next(), cols.next(), cols.next(), cols.next())
                        else {
                            continue;
                        };
                        exceptions
                            .entry(surf.to_owned())
                            .or_default()
                            .push(ExceptionEntry {
                                root: root.to_owned(),
                                lemma: lemma.to_owned(),
                                affix_split: split_opt.unwrap_or("").to_owned(),
                            });
                    }
                    _ => {}
                }
            }
        }
        MorphTable {
            roots,
            men_to_root,
            exceptions,
        }
    })
}

/// One attested morphological parse of an Indonesian word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdParse {
    /// Canonical dictionary lemma per §5.1 (forms together, derivations apart).
    pub lemma: String,
    /// Attested root (`akar`).
    pub root: String,
    /// Outermost-first human-readable trace chips for the popup.
    pub trace: Vec<&'static str>,
    /// Byte offsets inside lowercase `word` where EYD V II.C.2.a divides at
    /// affix boundaries (empty when root initial assimilated per II.C.2.b).
    pub affix_breaks: Vec<usize>,
    /// Allowed dictionary POS mask.
    pub pos_mask: u16,
    /// True for colloquial / old-spelling fallbacks.
    pub fallback: bool,
}

/// True if `word` (lowercased) is an attested Indonesian root in the bundled table.
pub fn is_attested_root(word: &str) -> bool {
    morph_table().roots.contains_key(&word.to_lowercase())
}

/// Return the canonical active `meN-` verb lemma for a transitive bare root (e.g. `baca` → `membaca`).
pub fn active_men_lemma(root: &str) -> Option<&'static str> {
    morph_table()
        .roots
        .get(&root.to_lowercase())
        .and_then(|r| r.active_men.as_deref())
}

/// Return the bare root for an active `meN-` verb lemma (e.g. `membaca` → `baca`).
pub fn bare_root_for_men(men_lemma: &str) -> Option<&'static str> {
    morph_table()
        .men_to_root
        .get(&men_lemma.to_lowercase())
        .map(String::as_str)
}

/// Vocabulary crediting equivalents (§5.1: `baca` and `membaca` in Anki or a
/// word list credit each other).
pub fn credit_equivalents(word: &str) -> Vec<String> {
    let lower = normalize_apostrophes(word.trim()).to_lowercase();
    if lower.is_empty() {
        return Vec::new();
    }
    let mut out = vec![lower.clone()];
    if let Some(men) = active_men_lemma(&lower)
        && !out.iter().any(|w| w == men)
    {
        out.push(men.to_owned());
    }
    if let Some(root) = bare_root_for_men(&lower)
        && !out.iter().any(|w| w == root)
    {
        out.push(root.to_owned());
    }
    out
}

fn is_vowel(b: u8) -> bool {
    matches!(b, b'a' | b'i' | b'u' | b'e' | b'o')
}

fn approx_syllables(s: &str) -> usize {
    let mut c = 0usize;
    let mut prev_v = false;
    for b in s.bytes() {
        let v = is_vowel(b);
        if v && !prev_v {
            c += 1;
        }
        prev_v = v;
    }
    c.max(1)
}

/// Expand digit-2 reduplication shorthand (`anak2` → `anak-anak`, `anak2nya` → `anak-anaknya`,
/// `berlari2` → `berlari-lari`) per §5.4.
pub fn expand_digit_redup(w: &str) -> Option<String> {
    let pos2 = w.find('2')?;
    if pos2 < 2 {
        return None;
    }
    let before = &w[..pos2];
    let after = &w[pos2 + 1..];
    if !before.chars().all(|c| c.is_ascii_alphabetic())
        || (!after.is_empty() && !after.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return None;
    }
    // Check if `before` carries a prefix (`berlari2` → `berlari-lari`)
    for pre in [
        "ber", "ter", "men", "mem", "meng", "meny", "me", "di", "se", "ke",
    ] {
        if let Some(stem) = before.strip_prefix(pre)
            && stem.len() >= 3
            && is_attested_root(stem)
        {
            return Some(format!("{before}-{stem}{after}"));
        }
    }
    Some(format!("{before}-{before}{after}"))
}

/// Old spelling (Ejaan Van Ophuijsen / Republik) → modern EYD fallback (§5.4).
/// Applied ONLY as a fallback when modern spelling yields no attested parse.
pub fn normalize_old_spelling(w: &str) -> Vec<String> {
    let mut out = Vec::new();
    let s1 = w
        .replace("oe", "u")
        .replace("tj", "c")
        .replace("dj", "j")
        .replace("nj", "ny")
        .replace("sj", "sy")
        .replace("ch", "kh");
    if s1 != w {
        out.push(s1.clone());
    }
    // Old `j` → modern `y` (e.g. `jang` → `yang`, `saja` → `saya`, `jaitoe` → `yaitu`)
    if s1.contains('j') {
        let s2 = s1.replace('j', "y");
        if s2 != w && !out.contains(&s2) {
            out.push(s2);
        }
    }
    out
}

fn split_str_to_breaks(surf: &str, split_str: &str) -> Vec<usize> {
    if split_str.is_empty() {
        return Vec::new();
    }
    let mut breaks = Vec::new();
    let mut off = 0usize;
    let parts: Vec<&str> = split_str.split('-').collect();
    if parts.len() <= 1 {
        return Vec::new();
    }
    for (idx, part) in parts.iter().enumerate() {
        if !surf[off..].starts_with(part) {
            return Vec::new();
        }
        off += part.len();
        if idx + 1 < parts.len() {
            breaks.push(off);
        }
    }
    if off == surf.len() {
        breaks
    } else {
        Vec::new()
    }
}

/// Split a fused compound stem (`jualbeli` → `jual` + `beli`, `tanggungjawab` → `tanggung` + `jawab`)
/// into two attested Tier-2 roots with Zipf ≥ 1.0 (used for affixed compounds like
/// `diperjualbelikan` and EYD V II.C.2.a compound breaks like `mem-per-tanggung-jawab-kan`).
fn split_compound_root<'a>(tbl: &MorphTable, stem: &'a str) -> Option<(&'a str, &'a str)> {
    if stem.len() < 8 || !stem.is_ascii() {
        return None;
    }
    let mut best: Option<(&'a str, &'a str, u16, u32)> = None;
    for cut in 4..=stem.len() - 4 {
        let left = &stem[..cut];
        let right = &stem[cut..];
        if matches!(
            left,
            "meng" | "meny" | "peng" | "peny" | "tidak" | "pasca" | "antar" | "multi"
        ) {
            continue;
        }
        let (Some(li), Some(ri)) = (tbl.roots.get(left), tbl.roots.get(right)) else {
            continue;
        };
        if li.tier == 2 && ri.tier == 2 && li.freq_x100 >= 250 && ri.freq_x100 >= 250 {
            let min_f = li.freq_x100.min(ri.freq_x100);
            let sum_f = u32::from(li.freq_x100) + u32::from(ri.freq_x100);
            let better = best.is_none_or(|(_, _, bm, bs)| (min_f, sum_f) > (bm, bs));
            if better {
                best = Some((left, right, min_f, sum_f));
            }
        }
    }
    best.map(|(l, r, _, _)| (l, r))
}

/// Compute EYD V II.C.2.a affix split byte offsets when `root` appears verbatim
/// inside `surf` (non-assimilated); returns empty when assimilated (II.C.2.b).
fn compute_affix_breaks(tbl: &MorphTable, surf: &str, root: &str) -> Vec<usize> {
    if surf == root || surf.contains('-') || root.is_empty() {
        return Vec::new();
    }
    let Some(idx) = surf.find(root) else {
        return Vec::new();
    };
    let end = idx + root.len();
    let mut breaks = Vec::new();
    let left = &surf[..idx];
    if !left.is_empty() {
        for &(p1, p2) in &[
            ("mem", "per"),
            ("di", "per"),
            ("ter", "per"),
            ("ke", "ber"),
            ("ke", "ter"),
            ("pem", "ber"),
            ("ber", "ke"),
            ("ber", "se"),
            ("me", "nye"),
            ("ke", "tidak"),
        ] {
            if left.len() == p1.len() + p2.len() && left.starts_with(p1) && left.ends_with(p2) {
                breaks.push(p1.len());
                break;
            }
        }
        breaks.push(idx);
    }
    if let Some((cl, _cr)) = split_compound_root(tbl, root) {
        breaks.push(idx + cl.len());
    }
    let right = &surf[end..];
    if !right.is_empty() {
        breaks.push(end);
        // Split stacked suffixes (`-kan-nya`, `-an-nya`, `-kan-lah`, `-an-ku`, etc.)
        let mut rem_end = surf.len();
        let mut suffix_breaks = Vec::new();
        for tail in ["lah", "kah", "tah", "pun"] {
            if surf[end..rem_end].ends_with(tail) && rem_end - end > tail.len() {
                rem_end -= tail.len();
                suffix_breaks.push(rem_end);
                break;
            }
        }
        for tail in ["nya", "ku", "mu"] {
            if surf[end..rem_end].ends_with(tail) && rem_end - end > tail.len() {
                rem_end -= tail.len();
                suffix_breaks.push(rem_end);
                break;
            }
        }
        suffix_breaks.reverse();
        breaks.extend(suffix_breaks);
    }
    breaks.sort_unstable();
    breaks.dedup();
    breaks
}

fn strip_particles(w: &str) -> Vec<(&str, Option<&'static str>)> {
    let mut out = vec![(w, None)];
    if FIXED_PUN_14.contains(&w) {
        return out;
    }
    for (p, label) in [
        ("lah", "-lah"),
        ("kah", "-kah"),
        ("tah", "-tah"),
        ("pun", "-pun"),
    ] {
        if let Some(stem) = w.strip_suffix(p) {
            let stem = stem.strip_suffix('-').unwrap_or(stem);
            if stem.len() >= 3 {
                out.push((stem, Some(label)));
            }
        }
    }
    out
}

fn strip_enclitics(w: &str) -> Vec<(&str, Option<&'static str>)> {
    let mut out = vec![(w, None)];
    for (e, label) in [("nya", "-nya"), ("ku", "-ku"), ("mu", "-mu")] {
        if let Some(stem) = w.strip_suffix(e) {
            let stem = stem.strip_suffix('-').unwrap_or(stem);
            if stem.len() >= 3 {
                out.push((stem, Some(label)));
            }
        }
    }
    out
}

fn strip_proclitics(w: &str) -> Vec<(&str, Option<&'static str>)> {
    let mut out = vec![(w, None)];
    for (p, label) in [("kau", "kau-"), ("ku", "ku-")] {
        if let Some(stem) = w.strip_prefix(p) {
            let stem = stem.strip_prefix('-').unwrap_or(stem);
            if stem.len() >= 3 {
                out.push((stem, Some(label)));
            }
        }
    }
    out
}

/// Phonologically constrained Indonesian prefix stripping (§5.3).
/// Returns `(remaining_stem, prefix_label, assimilated)`.
fn gen_prefix_strips(w: &str) -> Vec<(String, &'static str, bool)> {
    let mut out = Vec::new();
    let b = w.as_bytes();
    let n = b.len();

    // meN- allomorphs
    if let Some(rest) = w.strip_prefix("menge")
        && n > 6
    {
        if approx_syllables(rest) == 1 || rest.len() <= 4 {
            out.push((rest.to_owned(), "meN-", false));
        }
        out.push((format!("k{rest}"), "meN-", true));
        out.push((format!("e{rest}"), "meN-", false));
    }
    if let Some(rest) = w.strip_prefix("meny")
        && n > 5
        && is_vowel(b[4])
    {
        out.push((format!("s{rest}"), "meN-", true));
        out.push((format!("ny{rest}"), "meN-", false));
    }
    if let Some(rest) = w.strip_prefix("meng")
        && n > 5
    {
        let c0 = rest.as_bytes()[0];
        if is_vowel(c0) || matches!(c0, b'g' | b'h' | b'k' | b'q') || rest.starts_with("kh") {
            out.push((rest.to_owned(), "meN-", false));
        }
        if is_vowel(c0) {
            out.push((format!("k{rest}"), "meN-", true));
            out.push((format!("ng{rest}"), "meN-", false));
        } else if matches!(c0, b'l' | b'r' | b'w' | b'y') {
            out.push((format!("k{rest}"), "meN-", true));
            out.push((rest.to_owned(), "meN-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("men")
        && n > 4
    {
        let c0 = rest.as_bytes()[0];
        if matches!(c0, b'c' | b'd' | b'j' | b'z' | b's' | b't') {
            out.push((rest.to_owned(), "meN-", false));
        }
        if is_vowel(c0) || c0 == b'r' {
            out.push((format!("t{rest}"), "meN-", true));
        }
        if is_vowel(c0) {
            out.push((format!("n{rest}"), "meN-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("mem")
        && n > 4
    {
        let c0 = rest.as_bytes()[0];
        if matches!(c0, b'b' | b'f' | b'v' | b'p') {
            out.push((rest.to_owned(), "meN-", false));
        }
        if is_vowel(c0) || matches!(c0, b'l' | b'r') {
            out.push((format!("p{rest}"), "meN-", true));
        }
        if is_vowel(c0) {
            out.push((format!("m{rest}"), "meN-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("me")
        && n > 4
    {
        let c0 = rest.as_bytes()[0];
        if matches!(c0, b'l' | b'm' | b'n' | b'r' | b'w' | b'y')
            || rest.starts_with("ng")
            || rest.starts_with("ny")
        {
            out.push((rest.to_owned(), "meN-", false));
        }
    }

    // peN- allomorphs
    if let Some(rest) = w.strip_prefix("penge")
        && n > 6
    {
        if approx_syllables(rest) == 1 || rest.len() <= 4 {
            out.push((rest.to_owned(), "peN-", false));
        }
        out.push((format!("k{rest}"), "peN-", true));
        out.push((format!("e{rest}"), "peN-", false));
    }
    if let Some(rest) = w.strip_prefix("peny")
        && n > 5
        && is_vowel(b[4])
    {
        out.push((format!("s{rest}"), "peN-", true));
        out.push((format!("ny{rest}"), "peN-", false));
    }
    if let Some(rest) = w.strip_prefix("peng")
        && n > 5
    {
        let c0 = rest.as_bytes()[0];
        if is_vowel(c0) || matches!(c0, b'g' | b'h' | b'k' | b'q') || rest.starts_with("kh") {
            out.push((rest.to_owned(), "peN-", false));
        }
        if is_vowel(c0) {
            out.push((format!("k{rest}"), "peN-", true));
            out.push((format!("ng{rest}"), "peN-", false));
        } else if matches!(c0, b'l' | b'r' | b'w' | b'y') {
            out.push((format!("k{rest}"), "peN-", true));
            out.push((rest.to_owned(), "peN-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("pen")
        && n > 4
    {
        let c0 = rest.as_bytes()[0];
        if matches!(c0, b'c' | b'd' | b'j' | b'z' | b's' | b't') {
            out.push((rest.to_owned(), "peN-", false));
        }
        if is_vowel(c0) || c0 == b'r' {
            out.push((format!("t{rest}"), "peN-", true));
        }
        if is_vowel(c0) {
            out.push((format!("n{rest}"), "peN-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("pem")
        && n > 4
    {
        let c0 = rest.as_bytes()[0];
        if matches!(c0, b'b' | b'f' | b'v' | b'p') {
            out.push((rest.to_owned(), "peN-", false));
        }
        if is_vowel(c0) || matches!(c0, b'l' | b'r') {
            out.push((format!("p{rest}"), "peN-", true));
        }
        if is_vowel(c0) {
            out.push((format!("m{rest}"), "peN-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("per")
        && n > 4
    {
        out.push((rest.to_owned(), "per-", false));
        if is_vowel(rest.as_bytes()[0]) {
            out.push((format!("r{rest}"), "per-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("pel")
        && n > 5
        && is_vowel(b[3])
    {
        out.push((rest.to_owned(), "per-", false));
    }
    if let Some(rest) = w.strip_prefix("pe")
        && n > 4
    {
        let c0 = rest.as_bytes()[0];
        if !is_vowel(c0) {
            out.push((rest.to_owned(), "pe-", false));
        }
    }

    // ber- / be- / bel-
    if let Some(rest) = w.strip_prefix("ber")
        && n > 4
    {
        out.push((rest.to_owned(), "ber-", false));
        if is_vowel(rest.as_bytes()[0]) {
            out.push((format!("r{rest}"), "ber-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("bel")
        && n > 5
        && is_vowel(b[3])
    {
        out.push((rest.to_owned(), "ber-", false));
    }
    if let Some(rest) = w.strip_prefix("be")
        && n > 4
    {
        let rb = rest.as_bytes();
        if rb[0] == b'r' || (rb.len() >= 4 && &rb[1..3] == b"er") {
            out.push((rest.to_owned(), "ber-", false));
        }
    }

    // ter- / te-
    if let Some(rest) = w.strip_prefix("ter")
        && n > 4
    {
        out.push((rest.to_owned(), "ter-", false));
        if is_vowel(rest.as_bytes()[0]) {
            out.push((format!("r{rest}"), "ter-", false));
        }
    }
    if let Some(rest) = w.strip_prefix("te")
        && n > 4
    {
        let rb = rest.as_bytes();
        if rb[0] == b'r' || (rb.len() >= 4 && &rb[1..3] == b"er") {
            out.push((rest.to_owned(), "ter-", false));
        }
    }

    // di-, ke-, se-
    if let Some(rest) = w.strip_prefix("di")
        && n > 3
    {
        out.push((rest.to_owned(), "di-", false));
    }
    if let Some(rest) = w.strip_prefix("ke")
        && n > 3
    {
        out.push((rest.to_owned(), "ke-", false));
    }
    if let Some(rest) = w.strip_prefix("se")
        && n > 3
    {
        out.push((rest.to_owned(), "se-", false));
    }

    // Bound / loan prefixes
    for (lp, label) in [
        ("ketidak", "ketidak-"),
        ("pasca", "pasca-"),
        ("antar", "antar-"),
        ("multi", "multi-"),
        ("tidak", "tidak-"),
        ("non", "non-"),
        ("swa", "swa-"),
        ("pra", "pra-"),
        ("sub", "sub-"),
        ("tak", "tak-"),
        ("tuna", "tuna-"),
        ("maha", "maha-"),
        ("panca", "panca-"),
        ("dwi", "dwi-"),
        ("tri", "tri-"),
        ("eka", "eka-"),
        ("adi", "adi-"),
        ("anti", "anti-"),
        ("pro", "pro-"),
        ("semi", "semi-"),
        ("super", "super-"),
        ("ultra", "ultra-"),
    ] {
        if let Some(rest) = w.strip_prefix(lp)
            && rest.len() > 2
        {
            let rest = rest.strip_prefix('-').unwrap_or(rest);
            if rest.len() > 2 {
                out.push((rest.to_owned(), label, false));
            }
        }
    }

    // Colloquial N- (low priority)
    if let Some(rest) = w.strip_prefix("nge")
        && n > 5
    {
        out.push((rest.to_owned(), "N-", false));
    }
    if let Some(rest) = w.strip_prefix("ny")
        && n > 4
        && is_vowel(b[2])
    {
        out.push((format!("s{rest}"), "N-", true));
        out.push((format!("c{rest}"), "N-", true));
    }
    if let Some(rest) = w.strip_prefix("ng")
        && n > 4
    {
        out.push((rest.to_owned(), "N-", false));
        if is_vowel(rest.as_bytes()[0]) {
            out.push((format!("k{rest}"), "N-", true));
        }
    }
    if let Some(rest) = w.strip_prefix('n')
        && n > 4
        && is_vowel(b[1])
    {
        out.push((format!("t{rest}"), "N-", true));
    }
    if let Some(rest) = w.strip_prefix('m')
        && n > 4
        && is_vowel(b[1])
    {
        out.push((format!("p{rest}"), "N-", true));
    }

    out
}

fn gen_suffix_strips(w: &str) -> Vec<(&str, &'static str)> {
    let mut out = Vec::new();
    for (suf, label) in [("kan", "-kan"), ("an", "-an"), ("in", "-in"), ("i", "-i")] {
        if let Some(stem) = w.strip_suffix(suf)
            && stem.len() > 2
        {
            out.push((stem, label));
        }
    }
    out
}

/// Derive the canonical §5.1 lemma from the stripped core, root, and affixes.
/// - Active `meN-`, passive `di-`, bare transitive (`ku-`/`kau-`/imperative), clitics,
///   and plain doubling map to the SAME canonical lemma (`membaca`, `buku`).
/// - Derivations (`peN-`, `-an`, `ter-`, `ber-`, `-kan`, `-i`, `ke--an`, `peN--an`, `per--an`)
///   stay separate lemmas (`pembaca`, `bacaan`, `terbaca`, `membacakan`), while carrying
///   their shared root (`baca`).
fn canonical_lemma_for(
    tbl: &MorphTable,
    core_after_clitics: &str,
    root: &str,
    prefixes: &[&'static str],
    suffixes: &[&'static str],
    is_plain_redup: bool,
) -> (String, u16) {
    if is_plain_redup {
        return (root.to_owned(), pos::NOUN | pos::ADJ | pos::ADV);
    }

    // Check if the core has only voice/clitic inflection (no derivational affixes)
    let has_deriv_prefix = prefixes
        .iter()
        .any(|p| !matches!(*p, "meN-" | "di-" | "N-"));
    let has_deriv_suffix = suffixes
        .iter()
        .any(|s| matches!(*s, "-kan" | "-i" | "-an" | "-in"));

    if !has_deriv_prefix && !has_deriv_suffix {
        if prefixes.contains(&"di-") {
            // Passive `di-` + root → active `meN-` canonical lemma if attested, else root
            let lem = tbl
                .roots
                .get(root)
                .and_then(|r| r.active_men.clone())
                .unwrap_or_else(|| root.to_owned());
            return (lem, pos::VERB);
        }
        if prefixes.contains(&"meN-") || prefixes.contains(&"N-") {
            let lem = tbl
                .roots
                .get(root)
                .and_then(|r| r.active_men.clone())
                .unwrap_or_else(|| core_after_clitics.to_owned());
            return (lem, pos::VERB);
        }
        // Bare root (possibly after stripping ku-/kau-/-ku/-mu/-nya/-lah/-kah/-tah)
        return (root.to_owned(), pos::ANY);
    }

    // Derived verb passive `di-X-kan` / `di-X-i` → active `meN-X-kan` / `meN-X-i`!
    // E.g. `dibacakan` → `membacakan`, `diberikan` → `memberikan`, `diperbaiki` → `memperbaiki`!
    if core_after_clitics.starts_with("di")
        && prefixes.first().copied() == Some("di-")
        && has_deriv_suffix
    {
        let rest = &core_after_clitics[2..];
        if let Some(active) = build_active_men_from_stem(rest) {
            return (active, pos::VERB);
        }
    }

    // Otherwise keep the derived stem (without clitics/particles) as its own lemma!
    let mask = if prefixes
        .iter()
        .any(|p| matches!(*p, "meN-" | "ber-" | "ter-" | "di-"))
    {
        pos::VERB
    } else if prefixes
        .iter()
        .any(|p| matches!(*p, "peN-" | "pe-" | "per-" | "ke-"))
        || suffixes.contains(&"-an")
    {
        pos::NOUN
    } else {
        pos::ANY
    };
    (core_after_clitics.to_owned(), mask)
}

/// Construct active `meN-` form from a passive `di-` stem (`bacakan` → `membacakan`,
/// `perbaiki` → `memperbaiki`, `tuliskan` → `menuliskan`, `kuncii` → `menguncii`).
fn build_active_men_from_stem(stem: &str) -> Option<String> {
    let b = stem.as_bytes();
    if b.len() < 3 {
        return None;
    }
    let c0 = b[0];
    let c1 = b[1];
    let s = if stem.starts_with("per") {
        format!("mem{stem}")
    } else if matches!(c0, b'l' | b'm' | b'n' | b'r' | b'w' | b'y')
        || stem.starts_with("ng")
        || stem.starts_with("ny")
    {
        format!("me{stem}")
    } else if matches!(c0, b'b' | b'f' | b'v') {
        format!("mem{stem}")
    } else if c0 == b'p' && is_vowel(c1) {
        format!("mem{}", &stem[1..])
    } else if c0 == b'p' {
        format!("mem{stem}")
    } else if matches!(c0, b'c' | b'd' | b'j' | b'z') {
        format!("men{stem}")
    } else if c0 == b't' && is_vowel(c1) {
        format!("men{}", &stem[1..])
    } else if c0 == b't' {
        format!("men{stem}")
    } else if c0 == b's' && is_vowel(c1) {
        format!("meny{}", &stem[1..])
    } else if c0 == b's' {
        format!("men{stem}")
    } else if c0 == b'k' && is_vowel(c1) {
        format!("meng{}", &stem[1..])
    } else if is_vowel(c0) || matches!(c0, b'g' | b'h' | b'k') {
        format!("meng{stem}")
    } else {
        return None;
    };
    Some(s)
}

#[derive(Clone)]
struct ScoredParse {
    pen_x100: i32,
    neg_freq: i32,
    neg_root_len: i32,
    parse: IdParse,
}

fn parse_modern(w: &str, tbl: &MorphTable) -> Vec<IdParse> {
    let mut results: Vec<IdParse> = Vec::new();

    // 1. Fixed exceptions: 14 solid `pun` words & frozen doubles
    if FIXED_PUN_14.contains(&w) || FROZEN_DOUBLES.contains(&w) {
        results.push(IdParse {
            lemma: w.to_owned(),
            root: w.to_owned(),
            trace: Vec::new(),
            affix_breaks: Vec::new(),
            pos_mask: pos::ANY,
            fallback: false,
        });
        return results;
    }

    // 2. Digit-2 reduplication shorthand (`anak2`, `anak2nya`, `berlari2`)
    if w.contains('2')
        && let Some(expanded) = expand_digit_redup(w)
    {
        let mut sub = parse_modern(&expanded, tbl);
        for p in &mut sub {
            p.trace.insert(0, "doubled (2)");
            p.affix_breaks.clear();
        }
        if !sub.is_empty() {
            return sub;
        }
    }

    // 3. Exact exception / ambiguous / colloquial table hits
    if let Some(excs) = tbl.exceptions.get(w) {
        for ex in excs {
            let mut trace = Vec::new();
            if ex.lemma != w {
                trace.push("form");
            }
            let breaks = if !ex.affix_split.is_empty() {
                split_str_to_breaks(w, &ex.affix_split)
            } else {
                compute_affix_breaks(tbl, w, &ex.root)
            };
            results.push(IdParse {
                lemma: ex.lemma.clone(),
                root: ex.root.clone(),
                trace,
                affix_breaks: breaks,
                pos_mask: pos::ANY,
                fallback: false,
            });
        }
        return results;
    }

    // 4. Primary Tier-2 bare root shortcut (e.g. `buku`, `kamu`, `ilmu`, `tanya`, `hanya`, `sekolah`, `masalah`)
    if let Some(info) = tbl.roots.get(w)
        && info.tier == 2
    {
        results.push(IdParse {
            lemma: w.to_owned(),
            root: w.to_owned(),
            trace: Vec::new(),
            affix_breaks: Vec::new(),
            pos_mask: pos::ANY,
            fallback: false,
        });
        // If this bare root also has an active `meN-` lemma (e.g. `baca` → `membaca`),
        // offer it as a secondary verb-context parse!
        if let Some(ref men) = info.active_men
            && men != w
        {
            results.push(IdParse {
                lemma: men.clone(),
                root: w.to_owned(),
                trace: vec!["bare verb"],
                affix_breaks: Vec::new(),
                pos_mask: pos::VERB,
                fallback: false,
            });
        }
        return results;
    }

    // 5. Rule-based candidate search (never invents an unattested root!)
    let mut scored: Vec<ScoredParse> = Vec::new();

    let push_cand = |scored: &mut Vec<ScoredParse>,
                     root: &str,
                     pen: f32,
                     core: &str,
                     outer_trace: &[&'static str],
                     prefixes: &[&'static str],
                     suffixes: &[&'static str],
                     is_plain_redup: bool,
                     assimilated: bool| {
        let Some(info) = tbl.roots.get(root) else {
            return;
        };
        let eff_pen = pen + if info.tier == 2 { 0.0 } else { 1.8 };
        let (lemma, pos_mask) =
            canonical_lemma_for(tbl, core, root, prefixes, suffixes, is_plain_redup);
        let mut trace = outer_trace.to_vec();
        if prefixes.contains(&"di-") {
            trace.push("passive");
        } else if prefixes.contains(&"meN-") {
            trace.push("active");
        } else if prefixes.contains(&"N-") {
            trace.push("colloquial");
        } else {
            for &p in prefixes {
                trace.push(p);
            }
        }
        for &s in suffixes {
            trace.push(s);
        }
        if is_plain_redup {
            trace.push("doubled");
        }
        let affix_breaks = if assimilated {
            Vec::new()
        } else {
            compute_affix_breaks(tbl, w, root)
        };
        scored.push(ScoredParse {
            pen_x100: (eff_pen * 100.0).round() as i32,
            neg_freq: -(info.freq_x100 as i32),
            neg_root_len: -(root.len() as i32),
            parse: IdParse {
                lemma,
                root: root.to_owned(),
                trace,
                affix_breaks,
                pos_mask,
                fallback: prefixes.contains(&"N-") || suffixes.contains(&"-in"),
            },
        });
    };

    // Tier-1 bare root
    if tbl.roots.contains_key(w) {
        push_cand(&mut scored, w, 0.0, w, &[], &[], &[], false, false);
    }

    // Hyphenated / reduplicated words (`anak-anaknya`, `berlari-lari`, `tolong-menolong`,
    // `sebaik-baiknya`, `kemerah-merahan`, `se-Indonesia`, `ciptaan-Nya`, `KTP-mu`)
    if w.contains('-') {
        for (s1, tr1) in strip_particles(w) {
            for (s2, tr2) in strip_enclitics(s1) {
                let mut outer = Vec::new();
                if let Some(t) = tr1 {
                    outer.push(t);
                }
                if let Some(t) = tr2 {
                    outer.push(t);
                }
                let base_p = 0.5 * outer.len() as f32;
                if tbl.roots.contains_key(s2) {
                    push_cand(&mut scored, s2, base_p, s2, &outer, &[], &[], false, false);
                }
                if let Some((left, right)) = s2.split_once('-')
                    && !right.contains('-')
                {
                    // Plain doubling: `anak-anak`, `buku-bukunya`, and doubled derived nouns
                    // (`tulisan-tulisannya` → `tulisan`, root `tulis`; `kejutan-kejutan` → `kejutan`)
                    if left == right {
                        if tbl.roots.contains_key(left) {
                            push_cand(
                                &mut scored,
                                left,
                                base_p + 0.3,
                                s2,
                                &outer,
                                &[],
                                &[],
                                true,
                                false,
                            );
                        } else if !left.contains('-') {
                            let sub = parse_modern(left, tbl);
                            if let Some(best_sub) = sub.first()
                                && !best_sub.fallback
                            {
                                let mut tr = outer.clone();
                                tr.push("doubled");
                                let freq = tbl.roots.get(&best_sub.root).map_or(0, |r| r.freq_x100);
                                scored.push(ScoredParse {
                                    pen_x100: ((base_p + 0.4) * 100.0).round() as i32,
                                    neg_freq: -(freq as i32),
                                    neg_root_len: -(best_sub.root.len() as i32),
                                    parse: IdParse {
                                        lemma: best_sub.lemma.clone(),
                                        root: best_sub.root.clone(),
                                        trace: tr,
                                        affix_breaks: Vec::new(),
                                        pos_mask: best_sub.pos_mask,
                                        fallback: false,
                                    },
                                });
                            }
                        }
                    }
                    // `se-X-X-nya`: `sebaik-baiknya` → derived adverb `sebaik-baiknya`, root `baik`
                    if tr2 == Some("-nya")
                        && let Some(l_base) = left.strip_prefix("se")
                        && l_base == right
                        && tbl.roots.contains_key(right)
                    {
                        scored.push(ScoredParse {
                            pen_x100: ((base_p + 0.2) * 100.0).round() as i32,
                            neg_freq: -(tbl.roots[right].freq_x100 as i32),
                            neg_root_len: -(right.len() as i32),
                            parse: IdParse {
                                lemma: s1.to_owned(),
                                root: right.to_owned(),
                                trace: vec!["se-…-nya", "doubled"],
                                affix_breaks: Vec::new(),
                                pos_mask: pos::ADV,
                                fallback: false,
                            },
                        });
                    }
                    // `berlari-lari`, `berjalan-jalan`, `mengorek-ngorek`: prefixed-X-X
                    if tbl.roots.contains_key(right) {
                        for (pstem, plab, _) in gen_prefix_strips(left) {
                            if pstem == right {
                                push_cand(
                                    &mut scored,
                                    right,
                                    base_p + 0.4,
                                    s2,
                                    &outer,
                                    &[plab],
                                    &[],
                                    false,
                                    false,
                                );
                            }
                        }
                    }
                    // `tolong-menolong`, `tarik-menarik`: X-meN-X
                    if tbl.roots.contains_key(left) {
                        for (pstem, plab, _) in gen_prefix_strips(right) {
                            if pstem == left {
                                push_cand(
                                    &mut scored,
                                    left,
                                    base_p + 0.4,
                                    s2,
                                    &outer,
                                    &[plab],
                                    &[],
                                    false,
                                    false,
                                );
                            }
                        }
                    }
                    // `mengorek-ngorek`, `memukul-mukul`: assimilated nasal on both halves
                    for (pstem, plab, _) in gen_prefix_strips(left) {
                        if tbl.roots.contains_key(&pstem) {
                            for (rstem, _, _) in gen_prefix_strips(right) {
                                if rstem == pstem {
                                    push_cand(
                                        &mut scored,
                                        &pstem,
                                        base_p + 0.6,
                                        s2,
                                        &outer,
                                        &[plab],
                                        &[],
                                        false,
                                        false,
                                    );
                                }
                            }
                        }
                    }
                    // `kemerah-merahan`, `buah-buahan`, `memberai-beraikan`: (pre-)X-X-(suf)
                    for (rbase, slab) in gen_suffix_strips(right) {
                        if rbase == left && tbl.roots.contains_key(rbase) {
                            push_cand(
                                &mut scored,
                                rbase,
                                base_p + 0.5,
                                s2,
                                &outer,
                                &[],
                                &[slab],
                                false,
                                false,
                            );
                        } else if tbl.roots.contains_key(rbase) {
                            for (pstem, plab, _) in gen_prefix_strips(left) {
                                if pstem == rbase {
                                    push_cand(
                                        &mut scored,
                                        rbase,
                                        base_p + 0.5,
                                        s2,
                                        &outer,
                                        &[plab],
                                        &[slab],
                                        false,
                                        false,
                                    );
                                }
                            }
                        }
                    }
                    // Hyphenated prefix + root (`se-indonesia`, `ber-ktp`, `non-aktif`)
                    if matches!(
                        left,
                        "se" | "ke"
                            | "di"
                            | "ber"
                            | "ter"
                            | "me"
                            | "mem"
                            | "men"
                            | "meng"
                            | "meny"
                            | "pe"
                            | "pem"
                            | "pen"
                            | "peng"
                            | "peny"
                            | "non"
                            | "pasca"
                            | "pra"
                            | "anti"
                            | "ku"
                            | "kau"
                    ) {
                        if tbl.roots.contains_key(right) {
                            push_cand(
                                &mut scored,
                                right,
                                base_p + 0.6,
                                s2,
                                &outer,
                                &[],
                                &[],
                                false,
                                false,
                            );
                        }
                        for (rbase, slab) in gen_suffix_strips(right) {
                            if tbl.roots.contains_key(rbase) {
                                push_cand(
                                    &mut scored,
                                    rbase,
                                    base_p + 1.0,
                                    s2,
                                    &outer,
                                    &[],
                                    &[slab],
                                    false,
                                    false,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    // Regular clitic → prefix/circumfix/suffix stripping (depth up to 3 prefixes)
    #[allow(clippy::too_many_arguments)]
    fn try_core(
        tbl: &MorphTable,
        w: &str,
        core_full: &str,
        cur: &str,
        base_pen: f32,
        outer: &[&'static str],
        prefixes: &mut Vec<&'static str>,
        assimilated: bool,
        depth: usize,
        skip_self: bool,
        scored: &mut Vec<ScoredParse>,
    ) {
        let emit = |scored: &mut Vec<ScoredParse>,
                    root: &str,
                    pen: f32,
                    prefs: &[&'static str],
                    sufs: &[&'static str],
                    assim: bool| {
            let Some(info) = tbl.roots.get(root) else {
                return;
            };
            let eff_pen = pen + if info.tier == 2 { 0.0 } else { 1.8 };
            let (lemma, pos_mask) = canonical_lemma_for(tbl, core_full, root, prefs, sufs, false);
            let mut trace = outer.to_vec();
            if prefs.contains(&"di-") {
                trace.push("passive");
            } else if prefs.contains(&"meN-") {
                trace.push("active");
            } else if prefs.contains(&"N-") {
                trace.push("colloquial");
            } else {
                for &p in prefs {
                    trace.push(p);
                }
            }
            for &s in sufs {
                trace.push(s);
            }
            let affix_breaks = if assim {
                Vec::new()
            } else {
                compute_affix_breaks(tbl, w, root)
            };
            scored.push(ScoredParse {
                pen_x100: (eff_pen * 100.0).round() as i32,
                neg_freq: -(info.freq_x100 as i32),
                neg_root_len: -(root.len() as i32),
                parse: IdParse {
                    lemma,
                    root: root.to_owned(),
                    trace,
                    affix_breaks,
                    pos_mask,
                    fallback: prefs.contains(&"N-") || sufs.contains(&"-in"),
                },
            });
        };

        if !skip_self && tbl.roots.contains_key(cur) {
            emit(scored, cur, base_pen, prefixes, &[], assimilated);
        }
        if depth >= 3 {
            return;
        }
        // Partial reduplication (`lelaki`, `dedaunan`, `pepohonan`, `bebauan`, `sesama`)
        let cb = cur.as_bytes();
        if cb.len() >= 5 && cb[1] == b'e' && cb[0] == cb[2] && !is_vowel(cb[0]) {
            let rest = &cur[2..];
            if tbl.roots.contains_key(rest) {
                emit(scored, rest, base_pen + 1.4, prefixes, &[], false);
            }
            for (sstem, slab) in gen_suffix_strips(rest) {
                if tbl.roots.contains_key(sstem) {
                    emit(scored, sstem, base_pen + 1.9, prefixes, &[slab], false);
                }
            }
        }

        for (stem, plab, assim) in gen_prefix_strips(cur) {
            let is_loan = !matches!(
                plab,
                "meN-" | "peN-" | "per-" | "pe-" | "ber-" | "ter-" | "di-" | "ke-" | "se-" | "N-"
            );
            let p = base_pen
                + if plab == "N-" {
                    3.2
                } else if is_loan {
                    2.0
                } else {
                    1.0
                }
                + if assim { 0.2 } else { 0.0 };
            let next_assim = assimilated || assim;
            let stem_is_deriv = (matches!(plab, "peN-" | "pe-" | "ke-" | "per-")
                && stem.ends_with("an")
                && stem.len() > 4
                && tbl
                    .roots
                    .get(&stem[..stem.len() - 2])
                    .is_some_and(|r| r.tier == 2))
                || (tbl.roots.get(&stem).is_none_or(|r| r.tier < 2)
                    && ((matches!(plab, "meN-" | "di-")
                        && stem.ends_with("kan")
                        && stem.len() > 5
                        && tbl.roots.contains_key(&stem[..stem.len() - 3]))
                        || (matches!(plab, "meN-" | "di-")
                            && stem.ends_with('i')
                            && stem.len() > 3
                            && tbl.roots.contains_key(&stem[..stem.len() - 1]))));

            prefixes.push(plab);
            if tbl.roots.contains_key(&stem) && !stem_is_deriv {
                emit(scored, &stem, p, prefixes, &[], next_assim);
            }
            for (sstem, slab) in gen_suffix_strips(&stem) {
                if plab == "ke-" && slab == "-kan" {
                    continue;
                }
                let circumfix = (matches!(plab, "ke-" | "peN-" | "per-" | "pe-" | "ber-")
                    && slab == "-an")
                    || (matches!(plab, "meN-" | "di-" | "ter-" | "ber-" | "per-")
                        && matches!(slab, "-kan" | "-i"));
                let sp = p + if circumfix {
                    0.4
                } else if slab == "-in" {
                    3.2
                } else {
                    1.0
                };
                if tbl.roots.contains_key(sstem) {
                    emit(scored, sstem, sp, prefixes, &[slab], next_assim);
                } else if !prefixes.is_empty()
                    && let Some((cl, cr)) = split_compound_root(tbl, sstem)
                {
                    let (lemma, pos_mask) =
                        canonical_lemma_for(tbl, core_full, sstem, prefixes, &[slab], false);
                    let mut trace = outer.to_vec();
                    if prefixes.contains(&"di-") {
                        trace.push("passive");
                    } else if prefixes.contains(&"meN-") {
                        trace.push("active");
                    } else {
                        for &pr in prefixes.iter() {
                            trace.push(pr);
                        }
                    }
                    trace.push(slab);
                    let affix_breaks = if next_assim {
                        Vec::new()
                    } else {
                        compute_affix_breaks(tbl, w, sstem)
                    };
                    let min_f = tbl.roots[cl].freq_x100.min(tbl.roots[cr].freq_x100);
                    scored.push(ScoredParse {
                        pen_x100: ((sp + 3.0) * 100.0).round() as i32,
                        neg_freq: -(min_f as i32),
                        neg_root_len: -(sstem.len() as i32),
                        parse: IdParse {
                            lemma,
                            root: sstem.to_owned(),
                            trace,
                            affix_breaks,
                            pos_mask,
                            fallback: false,
                        },
                    });
                }
            }
            if depth < 2 && stem.len() >= 5 {
                try_core(
                    tbl,
                    w,
                    core_full,
                    &stem,
                    p,
                    outer,
                    prefixes,
                    next_assim,
                    depth + 1,
                    stem_is_deriv,
                    scored,
                );
            }
            prefixes.pop();
        }

        if depth == 0 {
            for (sstem, slab) in gen_suffix_strips(cur) {
                let sp = base_pen
                    + if slab == "-in" {
                        3.2
                    } else if slab == "-kan" {
                        1.3
                    } else {
                        1.0
                    };
                if tbl.roots.contains_key(sstem) {
                    emit(scored, sstem, sp, &[], &[slab], false);
                }
                let sb = sstem.as_bytes();
                if sb.len() >= 5 && sb[1] == b'e' && sb[0] == sb[2] && !is_vowel(sb[0]) {
                    let rest = &sstem[2..];
                    if tbl.roots.contains_key(rest) {
                        emit(scored, rest, sp + 1.0, &[], &[slab], false);
                    }
                }
                if sstem.len() >= 5 {
                    for (pstem, plab, assim) in gen_prefix_strips(sstem) {
                        if plab == "ke-" && slab == "-kan" {
                            continue;
                        }
                        let pp = sp
                            + if plab == "N-" { 3.2 } else { 1.0 }
                            + if assim { 0.2 } else { 0.0 };
                        if tbl.roots.contains_key(&pstem) {
                            emit(scored, &pstem, pp, &[plab], &[slab], assim);
                        }
                        if pstem.len() >= 5 {
                            for (p2, plab2, a2) in gen_prefix_strips(&pstem) {
                                if tbl.roots.contains_key(&p2) {
                                    emit(
                                        scored,
                                        &p2,
                                        pp + 1.0 + if a2 { 0.2 } else { 0.0 },
                                        &[plab, plab2],
                                        &[slab],
                                        assim || a2,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    for (s1, tr1) in strip_particles(w) {
        let p_pen = match tr1 {
            None => 0.0,
            Some("-pun") => 2.4,
            Some(_) => 2.0,
        };
        for (s2, tr2) in strip_enclitics(s1) {
            let e_pen = if tr2.is_some() { 1.1 } else { 0.0 };
            for (s3, tr3) in strip_proclitics(s2) {
                let pr_pen = if tr3.is_some() { 1.4 } else { 0.0 };
                let mut outer = Vec::new();
                if let Some(t) = tr1 {
                    outer.push(t);
                }
                if let Some(t) = tr2 {
                    outer.push(t);
                }
                if let Some(t) = tr3 {
                    outer.push(t);
                }
                let mut prefixes = Vec::new();
                try_core(
                    tbl,
                    w,
                    s3,
                    s3,
                    p_pen + e_pen + pr_pen,
                    &outer,
                    &mut prefixes,
                    false,
                    0,
                    false,
                    &mut scored,
                );
            }
        }
    }

    // Infixes (`-el-`, `-em-`, `-er-`, `-in-` per EYD V II.C.2.c) when nothing else matched
    if scored.is_empty() && w.len() >= 6 && w.is_ascii() {
        let wb = w.as_bytes();
        for inf in [b"el", b"em", b"er", b"in"] {
            if &wb[1..3] == inf {
                let cand = format!("{}{}", wb[0] as char, &w[3..]);
                if tbl.roots.contains_key(&cand) {
                    push_cand(
                        &mut scored,
                        &cand,
                        2.5,
                        w,
                        &["infix"],
                        &[],
                        &[],
                        false,
                        true,
                    );
                }
            }
        }
    }

    scored.sort_by_key(|s| (s.pen_x100, s.neg_freq, s.neg_root_len));
    // Deduplicate by `(lemma, root)` preserving best score
    for s in scored {
        if !results
            .iter()
            .any(|r| r.lemma == s.parse.lemma && r.root == s.parse.root)
        {
            results.push(s.parse);
        }
    }

    // Promote active `meN-` lemma for proclitic/particle transitive bare forms
    // (`kubaca` → `membaca`, `bacalah` → `membaca`, `kaulihat` → `melihat`) per §5.1!
    for p in &mut results {
        let has_verb_clitic = p
            .trace
            .iter()
            .any(|t| matches!(*t, "ku-" | "kau-" | "-lah"));
        if has_verb_clitic
            && p.lemma == p.root
            && let Some(men) = tbl.roots.get(&p.root).and_then(|r| r.active_men.as_ref())
        {
            p.lemma = men.clone();
            p.pos_mask = pos::VERB;
        }
    }

    results
}

/// Analyse an Indonesian word into all attested morphological parses, ranked best-first.
/// Returns an empty `Vec` only if no attested root/form matches (callers fall back to
/// the written surface form — never inventing a root).
pub fn parse(word: &str) -> Vec<IdParse> {
    let norm = normalize_apostrophes(word.trim()).to_lowercase();
    if norm.is_empty() {
        return Vec::new();
    }
    let tbl = morph_table();
    let modern = parse_modern(&norm, tbl);
    let is_zero_freq_old_spelling = modern.len() == 1
        && modern[0].lemma == norm
        && modern[0].trace.is_empty()
        && tbl.roots.get(&norm).is_some_and(|r| r.freq_x100 == 0)
        && (norm.contains("oe")
            || norm.contains("dj")
            || norm.contains("tj")
            || norm.contains("nj")
            || norm.contains("sj")
            || norm.contains("ch"));
    if !modern.is_empty() && !is_zero_freq_old_spelling {
        return modern;
    }
    // Fallback ONLY: old Van Ophuijsen / Republik spelling (§5.4)
    for alt in normalize_old_spelling(&norm) {
        let mut alt_parses = parse_modern(&alt, tbl);
        if !alt_parses.is_empty()
            && (!is_zero_freq_old_spelling
                || tbl
                    .roots
                    .get(&alt_parses[0].root)
                    .is_some_and(|r| r.freq_x100 > 0))
        {
            for p in &mut alt_parses {
                p.trace.insert(0, "old spelling");
                p.fallback = true;
                p.affix_breaks.clear();
            }
            return alt_parses;
        }
    }
    modern
}

/// Choose the best canonical §5.1 lemma for `word` given an optional POS bitmask
/// from the tagger (`eu_morph::pos::*`). Never invents a root.
pub fn canonical_lemma(word: &str, pos_mask: u16) -> String {
    let lower = normalize_apostrophes(word.trim()).to_lowercase();
    if lower.is_empty() {
        return lower;
    }
    let parses = parse(&lower);
    if parses.is_empty() {
        return lower;
    }
    // If POS hint specifically asks for VERB (e.g. bare `baca` or `gunting` as verb),
    // prefer a VERB-compatible parse; if NOUN/ADJ, prefer a non-active-verb parse!
    if pos_mask != pos::ANY {
        if (pos_mask & pos::VERB) != 0
            && (pos_mask & pos::NOUN) == 0
            && let Some(v) = parses
                .iter()
                .find(|p| (p.pos_mask & pos::VERB) != 0 && p.lemma != p.root)
        {
            return v.lemma.clone();
        }
        if let Some(m) = parses.iter().find(|p| (p.pos_mask & pos_mask) != 0) {
            return m.lemma.clone();
        }
    }
    parses[0].lemma.clone()
}

/// Produce dictionary lookup & search [`Candidate`]s for an Indonesian word:
/// written form → canonical lemma → shared root (`root: baca` chip) → old spelling fallback.
pub fn deinflect(word: &str) -> Vec<Candidate> {
    let norm = normalize_apostrophes(word.trim()).to_lowercase();
    if norm.is_empty() {
        return Vec::new();
    }
    let mut raw = vec![Candidate::exact(norm.clone())];
    for p in parse(&norm) {
        if p.lemma != norm {
            let mut tr = p.trace.clone();
            if tr.is_empty() {
                tr.push("lemma");
            }
            let mut c = Candidate::with_trace(p.lemma.clone(), tr, p.pos_mask);
            c.fallback = p.fallback;
            raw.push(c);
        }
        if p.root != norm && p.root != p.lemma {
            let mut tr = p.trace.clone();
            tr.push("root");
            let mut c = Candidate::with_trace(p.root.clone(), tr.clone(), pos::ANY);
            c.fallback = p.fallback;
            raw.push(c);
            // Fused compound roots (`tandatangan`, `tanggungjawab`, `jualbeli`, `budidaya`)
            // are often listed with a space in Wiktionary (`tanda tangan`, `tanggung jawab`).
            if let Some((cl, cr)) = split_compound_root(morph_table(), &p.root) {
                let mut cs = Candidate::with_trace(format!("{cl} {cr}"), tr, pos::ANY);
                cs.fallback = p.fallback;
                raw.push(cs);
            }
        }
    }
    dedup_candidates(raw, false)
}

/// Affix split boundaries for the EYD V hyphenator (`id_hyphen.rs`).
/// - Returns `None` if the word is NOT attested/recognized (§6.1 rule 3: offer no break).
/// - Returns `Some(vec_of_break_lists)` with one entry per attested reading so
///   ambiguous words (`beruang`, `mengurus`, `mengukur`) only keep breaks shared
///   by all readings (§6.1 rule 2).
pub fn affix_boundaries_for_hyphenation(word: &str) -> Option<Vec<Vec<usize>>> {
    let lower = word.to_lowercase();
    let parses = parse(&lower);
    if parses.is_empty() || parses.iter().all(|p| p.fallback) {
        return None;
    }
    // Check if there are multiple genuinely competing parses (same top score or explicit ambiguity)
    let tbl = morph_table();
    if let Some(excs) = tbl.exceptions.get(&lower)
        && excs.len() > 1
    {
        let mut all = Vec::with_capacity(excs.len());
        for ex in excs {
            let br = if !ex.affix_split.is_empty() {
                split_str_to_breaks(&lower, &ex.affix_split)
            } else {
                Vec::new()
            };
            all.push(br);
        }
        return Some(all);
    }
    Some(vec![parses[0].affix_breaks.clone()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_forms_together_derivations_apart() {
        // §5.1: active, passive, bare+clitic, particle → same lemma (`membaca`)
        for form in ["membaca", "dibaca", "kubaca", "bacalah", "membacanya"] {
            let p = parse(form);
            assert!(!p.is_empty(), "{form} failed to parse");
            assert_eq!(p[0].lemma, "membaca", "{form} -> {:?}", p[0]);
            assert_eq!(p[0].root, "baca", "{form} -> {:?}", p[0]);
        }
        // Plain doubling + enclitic → base noun (`buku`)
        let bb = parse("buku-bukunya");
        assert_eq!(bb[0].lemma, "buku");
        assert_eq!(bb[0].root, "buku");
        assert_eq!(parse("anak-anaknya")[0].lemma, "anak");

        // Derivations stay separate lemmas while sharing root `baca`
        for deriv in ["pembaca", "bacaan", "terbaca", "membacakan"] {
            let p = parse(deriv);
            assert_eq!(
                p[0].lemma, deriv,
                "{deriv} should stay its own lemma: {:?}",
                p[0]
            );
            assert_eq!(
                p[0].root, "baca",
                "{deriv} should share root baca: {:?}",
                p[0]
            );
        }

        // `baca` and `membaca` credit each other
        assert!(credit_equivalents("baca").contains(&"membaca".to_owned()));
        assert!(credit_equivalents("membaca").contains(&"baca".to_owned()));
    }

    #[test]
    fn prefix_assimilation_rules_section_5_3() {
        for (form, root) in [
            ("melihat", "lihat"),
            ("membantu", "bantu"),
            ("memakai", "pakai"),
            ("mendengar", "dengar"),
            ("menulis", "tulis"),
            ("mengambil", "ambil"),
            ("mengunci", "kunci"),
            ("menyapu", "sapu"),
            ("mengecat", "cat"),
            ("pemikir", "pikir"),
            ("pengarang", "karang"),
            ("penolong", "tolong"),
            ("penyebut", "sebut"),
            ("mempertanggungjawabkan", "tanggungjawab"),
            ("diperjualbelikan", "jualbeli"),
        ] {
            let p = parse(form);
            assert!(!p.is_empty(), "{form} did not parse");
            assert_eq!(p[0].root, root, "{form} -> {:?}", p[0]);
        }
    }

    #[test]
    fn traps_section_5_4_and_eyd_v_examples() {
        // Real endings that look like clitics/particles must stay intact
        for intact in [
            "buku", "kamu", "ilmu", "tanya", "hanya", "sekolah", "masalah",
        ] {
            let p = parse(intact);
            assert_eq!(p[0].lemma, intact, "trap word {intact} broken: {:?}", p[0]);
            assert_eq!(
                p[0].root, intact,
                "trap word {intact} root broken: {:?}",
                p[0]
            );
        }
        // All 14 solid EYD V `pun` words stay intact
        for &pun in FIXED_PUN_14 {
            let p = parse(pun);
            assert_eq!(p[0].lemma, pun, "fixed pun word {pun} broken");
        }
        // Frozen doubles stay whole
        for &fd in &["kupu-kupu", "laki-laki", "sayur-mayur"] {
            let p = parse(fd);
            assert_eq!(p[0].lemma, fd, "frozen double {fd} broken");
        }
        // Ambiguous words carry multiple readings
        let beruang = parse("beruang");
        assert!(beruang.iter().any(|p| p.root == "beruang"));
        assert!(beruang.iter().any(|p| p.root == "uang"));
        let mengurus = parse("mengurus");
        assert!(mengurus.iter().any(|p| p.root == "urus"));
        assert!(mengurus.iter().any(|p| p.root == "kurus"));

        // Doubling & digit-2 shorthand
        assert_eq!(parse("berlari-lari")[0].root, "lari");
        assert_eq!(parse("tolong-menolong")[0].root, "tolong");
        assert_eq!(parse("sebaik-baiknya")[0].root, "baik");
        assert_eq!(parse("sebaik-baiknya")[0].lemma, "sebaik-baiknya");
        assert_eq!(parse("anak2")[0].lemma, "anak");
        assert_eq!(parse("anak2nya")[0].lemma, "anak");

        // Colloquial / everyday speech in novels
        for (slang, expect_lemma) in [
            ("nggak", "tidak"),
            ("gue", "saya"),
            ("lo", "kamu"),
            ("ngopi", "mengopi"),
            ("nyari", "mencari"),
            ("bikinin", "membikinkan"),
            ("yg", "yang"),
        ] {
            let p = parse(slang);
            assert_eq!(p[0].lemma, expect_lemma, "colloquial {slang} -> {:?}", p);
        }

        // Old spelling fallback ONLY
        assert_eq!(parse("djalan")[0].lemma, "jalan");
        assert!(parse("djalan")[0].fallback);
        assert_eq!(parse("boekoekoe")[0].root, "buku");
        assert_eq!(parse("tjakap")[0].root, "cakap");
        assert_eq!(parse("njata")[0].root, "nyata");
        assert_eq!(parse("sjarat")[0].root, "syarat");
        assert_eq!(parse("achir")[0].root, "akhir");
        assert_eq!(parse("jaitoe")[0].lemma, "yaitu");
        // Modern word `saja` must NOT be overwritten by old-spelling `j → y`
        assert_eq!(parse("saja")[0].lemma, "saja");

        // Never invent a root for nonsense words!
        for fake in ["membxqzkan", "pengzxqvian", "diblrpnya", "keqxzpan"] {
            assert!(
                parse(fake).is_empty(),
                "invented root for {fake}: {:?}",
                parse(fake)
            );
            assert_eq!(canonical_lemma(fake, pos::ANY), fake);
        }
    }

    #[test]
    #[ignore = "evaluates Indonesian parser against MALINDO + UD test sets in HANSTAT_ID_ORACLE"]
    fn evaluate_indonesian_oracle() {
        let dir = std::env::var("HANSTAT_ID_ORACLE").expect("set HANSTAT_ID_ORACLE");
        let base = std::path::Path::new(&dir);

        // 1. MALINDO Morph 2024 checked entries
        let malindo = std::fs::read_to_string(base.join("malindo/malindo_dic_2024.tsv"))
            .expect("read malindo_dic_2024.tsv");
        let mut by_surf: FxHashMap<String, Vec<String>> = FxHashMap::default();
        for line in malindo.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 10 {
                continue;
            }
            let mid = cols[0].trim();
            if !mid.starts_with("cc-") {
                continue;
            }
            let root = cols[1].trim().to_lowercase();
            let surf = cols[2].trim().to_lowercase();
            if surf.is_empty()
                || root.is_empty()
                || surf.contains(' ')
                || root.contains(' ')
                || !surf.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
            {
                continue;
            }
            by_surf.entry(surf).or_default().push(root);
        }
        let tbl = morph_table();
        let mut mal_ok = 0usize;
        let mut mal_tot = 0usize;
        let mut mal_misses: Vec<(String, Vec<String>, String)> = Vec::new();
        for (surf, gold_roots) in &by_surf {
            if !gold_roots.iter().any(|r| tbl.roots.contains_key(r)) {
                continue;
            }
            mal_tot += 1;
            let p = parse(surf);
            if p.first().is_some_and(|x| gold_roots.contains(&x.root)) {
                mal_ok += 1;
            } else if mal_misses.len() < 30 {
                let got = p
                    .first()
                    .map(|x| format!("root={} lem={} tr={:?}", x.root, x.lemma, x.trace))
                    .unwrap_or_else(|| "NONE".into());
                mal_misses.push((surf.clone(), gold_roots.clone(), got));
            }
        }
        let mal_pct = 100.0 * mal_ok as f64 / mal_tot.max(1) as f64;
        println!(
            "MALINDO checked (Rust parse, attested roots): {mal_ok}/{mal_tot} ({mal_pct:.2}%)"
        );
        for (s, g, got) in &mal_misses {
            println!("  mal_miss: {s} gold={g:?} got={got}");
        }
        assert!(mal_pct >= 99.0, "MALINDO checked below 99%: {mal_pct:.2}%");

        // 2. UD test sets (PUD kept completely unseen during development!)
        for (name, rel) in [
            ("UD_Indonesian-PUD (unseen)", "ud/id_pud-ud-test.conllu"),
            ("UD_Indonesian-GSD test", "ud/id_gsd-ud-test.conllu"),
            ("UD_Indonesian-CSUI test", "ud/id_csui-ud-test.conllu"),
        ] {
            let text = std::fs::read_to_string(base.join(rel)).expect("read conllu");
            let mut ok = 0usize;
            let mut tot = 0usize;
            let mut misses: Vec<(String, String, String)> = Vec::new();
            let mut mwt_end = 0usize;
            let mut mwt_form = String::new();
            let mut mwt_head_lemma = String::new();
            let mut mwt_head_pos = String::new();
            for line in text.lines() {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() < 4 {
                    continue;
                }
                let id = cols[0];
                if id.contains('.') {
                    continue;
                }
                if let Some((a, b)) = id.split_once('-') {
                    let _a: usize = a.parse().unwrap_or(0);
                    mwt_end = b.parse().unwrap_or(0);
                    mwt_form = cols[1].to_lowercase();
                    mwt_head_lemma.clear();
                    mwt_head_pos.clear();
                    continue;
                }
                let tid: usize = id.parse().unwrap_or(0);
                let (form, gold_lem, upos) = if mwt_end > 0 && tid <= mwt_end {
                    if mwt_head_lemma.is_empty() {
                        mwt_head_lemma = cols[2].to_lowercase();
                        mwt_head_pos = cols[3].to_owned();
                    }
                    if tid < mwt_end {
                        continue;
                    }
                    mwt_end = 0;
                    (
                        mwt_form.clone(),
                        mwt_head_lemma.clone(),
                        mwt_head_pos.clone(),
                    )
                } else {
                    (
                        cols[1].to_lowercase(),
                        cols[2].to_lowercase(),
                        cols[3].to_owned(),
                    )
                };
                if matches!(upos.as_str(), "PROPN" | "PUNCT" | "NUM" | "SYM" | "X") {
                    continue;
                }
                if !form.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
                    || form.len() < 2
                    || gold_lem == "_"
                {
                    continue;
                }
                // Check UD gold root against our attested root (note: UD lemmas use root or meN- form)
                tot += 1;
                let p = parse(&form);
                let got_root = p.first().map(|x| x.root.as_str()).unwrap_or(&form);
                let got_lem = p.first().map(|x| x.lemma.as_str()).unwrap_or(&form);
                let gold_root = parse(&gold_lem)
                    .first()
                    .map(|x| x.root.clone())
                    .unwrap_or_else(|| gold_lem.clone());
                if got_root == gold_lem
                    || got_lem == gold_lem
                    || got_root == gold_root
                    || p.iter().any(|x| x.root == gold_lem || x.lemma == gold_lem)
                {
                    ok += 1;
                } else if misses.len() < 25 {
                    let msg = format!("{got_lem} (root={got_root})");
                    misses.push((form, gold_lem, msg));
                }
            }
            let pct = 100.0 * ok as f64 / tot.max(1) as f64;
            println!("{name} (Rust parse): {ok}/{tot} ({pct:.2}%)");
            for (f, g, got) in &misses[..misses.len().min(10)] {
                println!("  miss: {f} gold={g} got={got}");
            }
            assert!(pct >= 98.0, "{name} below 98%: {pct:.2}%");
        }
    }
}
