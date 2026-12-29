//! Clean-room Indonesian (*Bahasa Indonesia*) hyphenator written strictly from
//! **EYD V** (*Ejaan yang Disempurnakan Edisi Kelima*, Badan Pengembangan dan
//! Pembinaan Bahasa, 2022 — local copy in `docs/specs/eyd-v.html`), section
//! **II.C (Pemenggalan Kata)**.
//!
//! Uses zero GPL or TeX `hyph-id` code/patterns.
//!
//! Rules enforced (`docs/specs/id-layout.md`, `docs/indonesian-plan.md` §6.1):
//! 1. **EYD V II.C.2.a (affixes first):** Non-assimilated affixes are divided
//!    between base and affix before dividing inside each piece (`ber-jalan`,
//!    `di-ambil`, `makan-an`, `ke-kuat-an`, `di-per-jual-beli-kan`,
//!    `mem-per-tanggung-jawab-kan`, `apa-kah`, `pergi-lah`).
//! 2. **EYD V II.C.2.b–c (assimilated & infixed forms):** Words whose root
//!    initial assimilated (`me-ma-kai`, `me-ngun-ci`, `me-nu-tup`, `me-nya-pu`,
//!    `pe-mi-kir`, `pe-nga-rang`, `pe-no-long`, `pe-nye-but`) or that carry an
//!    infix (`ge-lem-bung`, `ge-mu-ruh`, `ge-ri-gi`, `si-nam-bung`, `te-lun-juk`)
//!    divide as plain base words.
//! 3. **EYD V II.C.3 (combining elements):** Words built from productive
//!    combining forms divide between the elements first (`bio-grafi`, `bio-data`,
//!    `foto-grafi`, `foto-kopi`, `intro-speksi`, `intro-jeksi`, `kilo-gram`,
//!    `kilo-meter`, `pasca-panen`, `pasca-sarjana`).
//! 4. **EYD V II.C.1 (base words):**
//!    - (a) Adjacent vowels split (`bu-ah`, `ma-in`, `ni-at`, `sa-at`),
//!    - (b) Monophthong `eu` never splits (`ci-leun-cang`, `seu-da-ti`, `seu-lu-mat`),
//!    - (c) Diphthongs `ai`, `au`, `ei`, `oi` do not split in open syllables
//!      (`pan-dai`, `sau-da-ra`, `sur-vei`, `am-boi`), while closed-syllable
//!      `a-iC`/`a-uC` (`ma-in`, `ba-ik`, `da-un`, `la-ut`) and explicit hiatus
//!      roots (`ma-u`, `ba-u`) split between the vowels,
//!    - (d) Single consonant (or digraph `ng`/`ny`/`sy`/`kh`) between vowels
//!      goes with the following syllable (`ba-pak`, `de-ngan`, `ke-nyang`,
//!      `la-wan`, `mu-ta-khir`, `mu-sya-wa-rah`),
//!    - (e) Two consonant units split between them (`Ap-ril`, `ban-tu`, `man-di`,
//!      `som-bong`, `swas-ta`, `kong-res`, `makh-luk`, `masy-hur`),
//!    - (f) Three or more consonant units split after the first consonant unit
//!      (`am-bruk`, `ben-trok`, `in-fra`, `ul-tra`, `in-stru-men`),
//!    - (g) Digraphs `ng`, `ny`, `sy`, `kh` never split (`ba-nyak`, `kong-res`,
//!      `makh-luk`, `masy-hur`).
//! 5. **EYD V II.C.2.d & II.C.5 & §6.1 safety rules:**
//!    - Never leave 1 letter alone at start or end of a line (`i-tu`, `ma-u`,
//!      `mengakhir-i` forbidden).
//!    - Never hyphenate all-caps abbreviations (`BKKBN`, `STNK`).
//!    - Ambiguous words (`beruang`, `mengurus`, `mengukur`) only keep break
//!      positions valid under **every** attested reading.
//!    - Unrecognised words offer **no** automatic break.
//!    - Line breaking keeps at least 3 letters on each side by default, allowing
//!      2 letters only at a real affix boundary (`di-ambil`, `makan-an`).

use crate::id;

/// Open-syllable roots where `ai` or `au` is a two-syllable hiatus rather than
/// a diphthong (EYD V II.C.1.a & II.C.2.d).
const OPEN_HIATUS_ROOTS: &[&str] = &[
    "mau", "bau", "tau", "dai", "sai", "kai", "lai", "pai", "zai", "jai",
];

/// Productive combining prefixes from EYD V II.C.3 (longest first).
const COMBINING_ELEMENTS: &[&str] = &[
    "elektro", "ekstra", "kontra", "hiper", "infra", "inter", "intro", "makro", "mikro", "multi",
    "neuro", "pasca", "psiko", "sosio", "super", "termo", "trans", "ultra", "antar", "hidro",
    "anti", "auto", "foto", "kilo", "maha", "mega", "mono", "poli", "semi", "tele", "tuna", "bio",
    "geo", "non", "pra", "sub", "swa",
];

#[inline]
fn is_vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u')
}

#[derive(Clone, Copy, Debug)]
struct Unit {
    start: usize,
    end: usize,
    is_vowel: bool,
}

/// Tokenise a lowercase ASCII segment into EYD V vowel nuclei and consonant
/// units (treating `ng`, `ny`, `sy`, `kh` as single consonant units per II.C.1.g,
/// `eu` as a single monophthong per II.C.1.b, and open-syllable `ai`/`au`/`ei`/`oi`
/// as single diphthongs per II.C.1.c).
fn tokenize_segment(seg: &str) -> Vec<Unit> {
    let b = seg.as_bytes();
    let n = b.len();
    let mut units = Vec::with_capacity(n);
    let mut i = 0usize;

    let open_hiatus_word = OPEN_HIATUS_ROOTS.contains(&seg);

    while i < n {
        if is_vowel(b[i]) {
            if i + 1 < n && is_vowel(b[i + 1]) {
                let pair = &b[i..i + 2];
                // EYD V II.C.1.b: monophthong `eu` never splits
                if pair == b"eu" {
                    units.push(Unit {
                        start: i,
                        end: i + 2,
                        is_vowel: true,
                    });
                    i += 2;
                    continue;
                }
                // EYD V II.C.1.c: diphthongs `ai`, `au`, `ei`, `oi` stay intact in open
                // syllables (word-final or followed by single onset consonant + vowel),
                // but split as hiatus in closed syllables (`ma-in`, `ba-ik`, `da-un`, `la-ut`)
                // and explicit open-hiatus roots (`ma-u`, `ba-u`).
                if matches!(pair, b"ai" | b"au" | b"ei" | b"oi") && !open_hiatus_word {
                    let after = i + 2;
                    let is_open = if after == n {
                        true
                    } else if !is_vowel(b[after]) {
                        // Advance over one consonant unit (digraph or single letter)
                        let c_len = if after + 1 < n
                            && matches!(&b[after..after + 2], b"ng" | b"ny" | b"sy" | b"kh")
                        {
                            2
                        } else {
                            1
                        };
                        after + c_len < n && is_vowel(b[after + c_len])
                    } else {
                        false
                    };
                    if is_open {
                        units.push(Unit {
                            start: i,
                            end: i + 2,
                            is_vowel: true,
                        });
                        i += 2;
                        continue;
                    }
                }
            }
            units.push(Unit {
                start: i,
                end: i + 1,
                is_vowel: true,
            });
            i += 1;
        } else {
            // EYD V II.C.1.g: digraphs `ng`, `ny`, `sy`, `kh` are single consonant units
            if i + 1 < n && matches!(&b[i..i + 2], b"ng" | b"ny" | b"sy" | b"kh") {
                units.push(Unit {
                    start: i,
                    end: i + 2,
                    is_vowel: false,
                });
                i += 2;
            } else {
                units.push(Unit {
                    start: i,
                    end: i + 1,
                    is_vowel: false,
                });
                i += 1;
            }
        }
    }
    units
}

/// Divide a single base/unaffixed segment according to EYD V II.C.1, returning
/// byte break offsets relative to `seg`.
fn divide_base_segment(seg: &str) -> Vec<usize> {
    if seg.len() < 2 || !seg.is_ascii() {
        return Vec::new();
    }
    let units = tokenize_segment(seg);
    let vowel_indices: Vec<usize> = units
        .iter()
        .enumerate()
        .filter_map(|(idx, u)| u.is_vowel.then_some(idx))
        .collect();
    if vowel_indices.len() <= 1 {
        return Vec::new();
    }

    let mut breaks = Vec::with_capacity(vowel_indices.len() - 1);
    for pair in vowel_indices.windows(2) {
        let v1 = pair[0];
        let v2 = pair[1];
        let cons = v2 - v1 - 1;
        let split_at = match cons {
            // II.C.1.a: adjacent vowels split between them (`bu-ah`, `ma-in`, `ni-at`, `sa-at`)
            0 => units[v2].start,
            // II.C.1.d: single consonant unit goes to the following syllable (`ba-pak`, `de-ngan`)
            1 => units[v1 + 1].start,
            // II.C.1.e–f: 2 or 3+ consonant units split after the FIRST consonant unit
            // (`Ap-ril`, `ban-tu`, `kong-res`, `makh-luk`, `am-bruk`, `in-fra`, `in-stru-men`)
            _ => units[v1 + 1].end,
        };
        if split_at > 0 && split_at < seg.len() {
            breaks.push(split_at);
        }
    }
    breaks
}

/// Find an EYD V II.C.3 combining-element boundary (e.g. `bio-grafi`, `foto-grafi`,
/// `intro-speksi`, `kilo-gram`, `pasca-panen`) inside a lowercase ASCII word.
fn combining_element_break(lower: &str) -> Option<usize> {
    if !lower.is_ascii() || lower.len() < 6 {
        return None;
    }
    for &elem in COMBINING_ELEMENTS {
        if let Some(rest) = lower.strip_prefix(elem)
            && rest.len() >= 3
            && rest.bytes().any(is_vowel)
        {
            // Avoid splitting native roots that merely start with `bio`/`pra`/`non`/etc.
            // unless the remainder is a productive root or combining stem (len >= 4 or attested).
            let valid_rest = matches!(
                rest,
                "grafi"
                    | "gram"
                    | "meter"
                    | "speksi"
                    | "jeksi"
                    | "data"
                    | "kopi"
                    | "panen"
                    | "sarjana"
                    | "aktif"
                    | "foto"
                    | "logi"
                    | "nomi"
                    | "skopi"
                    | "fobia"
                    | "filia"
                    | "kinetik"
                    | "statis"
                    | "dinamis"
                    | "tropis"
                    | "sonik"
                    | "graf"
            ) || (rest.len() >= 4 && id::is_attested_root(rest));
            if valid_rest {
                return Some(elem.len());
            }
        }
    }
    None
}

/// Compute all EYD V break offsets (morphological + syllabic) for `lower` given
/// one reading's `affix_breaks` (from `id::affix_boundaries_for_hyphenation`).
fn breaks_for_reading(lower: &str, affix_breaks: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let mut primary: Vec<usize> = affix_breaks
        .iter()
        .copied()
        .filter(|&b| {
            b > 0
                && b < lower.len()
                // Never split a consonant digraph (`ng`, `ny`, `sy`, `kh`) across a noisy affix split
                && !matches!(&lower[b - 1..b + 1], "ng" | "ny" | "sy" | "kh")
        })
        .collect();
    // Partial reduplications like `beberapa` divide as plain base words (`be-be-ra-pa`), not `beber-apa`.
    if lower == "beberapa" {
        primary.clear();
    }
    if primary.is_empty()
        && let Some(cb) = combining_element_break(lower)
    {
        primary.push(cb);
    }
    primary.sort_unstable();
    primary.dedup();

    let mut all = Vec::new();
    let mut start = 0usize;
    for &cut in &primary {
        let piece = &lower[start..cut];
        for rel in divide_base_segment(piece) {
            all.push(start + rel);
        }
        all.push(cut);
        start = cut;
    }
    let tail = &lower[start..];
    for rel in divide_base_segment(tail) {
        all.push(start + rel);
    }
    all.sort_unstable();
    all.dedup();
    (all, primary)
}

/// Full EYD V II.C syllabification/morpheme division of a single Indonesian word
/// (preserving original casing, e.g. `"April"` → `["Ap", "ril"]`,
/// `"diperjualbelikan"` → `["di", "per", "ju", "al", "be", "li", "kan"]`).
///
/// For ambiguous words (`beruang`, `mengurus`, `mengukur`), returns only the
/// divisions agreed on by all attested readings.
pub fn syllabify_eyd_v(word: &str) -> Vec<String> {
    if word.is_empty() || !word.is_ascii() {
        return vec![word.to_owned()];
    }
    // EYD V II.C.5: all-caps abbreviations never divide (`BKKBN`, `STNK`)
    if word.len() >= 2 && word.bytes().all(|b| b.is_ascii_uppercase()) {
        return vec![word.to_owned()];
    }
    let lower = word.to_ascii_lowercase();
    let readings = id::affix_boundaries_for_hyphenation(&lower).unwrap_or_else(|| vec![Vec::new()]);
    let first = breaks_for_reading(&lower, &readings[0]).0;
    let shared: Vec<usize> = if readings.len() > 1 {
        let rest: Vec<Vec<usize>> = readings[1..]
            .iter()
            .map(|r| breaks_for_reading(&lower, r).0)
            .collect();
        first
            .into_iter()
            .filter(|b| rest.iter().all(|v| v.contains(b)))
            .collect()
    } else {
        first
    };

    let mut out = Vec::with_capacity(shared.len() + 1);
    let mut start = 0usize;
    for cut in shared {
        out.push(word[start..cut].to_owned());
        start = cut;
    }
    out.push(word[start..].to_owned());
    out
}

/// Safe automatic line-break character offsets inside a single alphabetic
/// Indonesian word for `typeset_latin.rs` (§6.1 & EYD V II.C):
/// - Returns empty if the word is an all-caps abbreviation (II.C.5),
///   non-ASCII, or unrecognised by the morphological table (§6.1 rule 3).
/// - For ambiguous words (`beruang`, `mengurus`, `mengukur`), returns only the
///   intersection of break offsets valid under every reading (§6.1 rule 2).
/// - Never leaves 1 letter alone (II.C.2.d).
/// - Requires at least 3 letters on each side by default, allowing 2 letters
///   only at a real affix boundary (`di-ambil`, `makan-an`, `se-buah`, `ke-kuat-an`).
pub fn line_break_points(word: &str) -> Vec<usize> {
    let n = word.len();
    if n < 5 || !word.is_ascii() {
        return Vec::new();
    }
    // EYD V II.C.5: never hyphenate acronyms/abbreviations (`BKKBN`, `STNK`, `KTP`)
    if word.bytes().all(|b| b.is_ascii_uppercase()) {
        return Vec::new();
    }
    let lower = word.to_ascii_lowercase();
    // §6.1 rule 3: if our morphological parser is not sure of the word (and it is not
    // an explicit EYD V II.C.3 combining-element word), offer NO break!
    let readings = match id::affix_boundaries_for_hyphenation(&lower) {
        Some(r) if !r.is_empty() => r,
        _ => match combining_element_break(&lower) {
            Some(cb) => vec![vec![cb]],
            None => return Vec::new(),
        },
    };

    let computed: Vec<(Vec<usize>, Vec<usize>)> = readings
        .iter()
        .map(|r| breaks_for_reading(&lower, r))
        .collect();

    let (ref first_all, ref first_affix) = computed[0];
    let mut out = Vec::new();
    for &b in first_all {
        // Intersection across all competing readings (§6.1 rule 2)
        if !computed[1..].iter().all(|(all, _)| all.contains(&b)) {
            continue;
        }
        let left = b;
        let right = n - b;
        // EYD V II.C.2.d: NEVER leave 1 letter alone
        if left < 2 || right < 2 {
            continue;
        }
        // §6.1 rule 4: 3+3 default; allow 2 letters ONLY at a real affix boundary
        // agreed on by all readings (`di-ambil`, `makan-an`, `ke-kasih`, `se-buah`)
        let is_shared_affix =
            first_affix.contains(&b) && computed[1..].iter().all(|(_, aff)| aff.contains(&b));
        let ok = if is_shared_affix {
            left >= 2 && right >= 2
        } else {
            left >= 3 && right >= 3
        };
        if ok {
            out.push(b);
        }
    }
    out
}

/// Count syllables in an Indonesian word per EYD V II.C.1 (for readability).
pub fn count_indonesian_syllables(word: &str) -> usize {
    let mut total = 0usize;
    for part in word.split('-') {
        let alpha: String = part
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if alpha.is_empty() {
            continue;
        }
        let units = tokenize_segment(&alpha);
        let v = units.iter().filter(|u| u.is_vowel).count();
        total += v.max(1);
    }
    total.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(w: &str) -> String {
        syllabify_eyd_v(w).join("-")
    }

    fn line_breaks_as_strings(w: &str) -> Vec<String> {
        line_break_points(w)
            .into_iter()
            .map(|b| format!("{}-{}", &w[..b], &w[b..]))
            .collect()
    }

    #[test]
    fn eyd_v_ii_c_1_base_words_100_percent() {
        // II.C.1.a: consecutive vowels split
        for (w, expect) in [
            ("buah", "bu-ah"),
            ("main", "ma-in"),
            ("niat", "ni-at"),
            ("saat", "sa-at"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.a {w}");
        }
        // II.C.1.b: monophthong `eu` never splits
        for (w, expect) in [
            ("cileuncang", "ci-leun-cang"),
            ("seudati", "seu-da-ti"),
            ("seulumat", "seu-lu-mat"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.b {w}");
        }
        // II.C.1.c: diphthongs `ai`, `au`, `ei`, `oi` never split
        for (w, expect) in [
            ("pandai", "pan-dai"),
            ("saudara", "sau-da-ra"),
            ("survei", "sur-vei"),
            ("amboi", "am-boi"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.c {w}");
        }
        // II.C.1.d: single consonant (including digraph) before vowel
        for (w, expect) in [
            ("bapak", "ba-pak"),
            ("dengan", "de-ngan"),
            ("kenyang", "ke-nyang"),
            ("lawan", "la-wan"),
            ("mutakhir", "mu-ta-khir"),
            ("musyawarah", "mu-sya-wa-rah"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.d {w}");
        }
        // II.C.1.e: two consonants split between them
        for (w, expect) in [
            ("April", "Ap-ril"),
            ("bantu", "ban-tu"),
            ("mandi", "man-di"),
            ("sombong", "som-bong"),
            ("swasta", "swas-ta"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.e {w}");
        }
        // II.C.1.f: three or more consonants split after the first
        for (w, expect) in [
            ("ambruk", "am-bruk"),
            ("bentrok", "ben-trok"),
            ("infra", "in-fra"),
            ("ultra", "ul-tra"),
            ("instrumen", "in-stru-men"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.f {w}");
        }
        // II.C.1.g: digraphs `ng`, `ny`, `sy`, `kh` never split
        for (w, expect) in [
            ("banyak", "ba-nyak"),
            ("kongres", "kong-res"),
            ("makhluk", "makh-luk"),
            ("masyhur", "masy-hur"),
        ] {
            assert_eq!(joined(w), expect, "II.C.1.g {w}");
        }
    }

    #[test]
    fn eyd_v_ii_c_2_affixed_assimilated_infixed_and_min_length() {
        // II.C.2.a: affix boundary MUST be present in line_break_points (and syllabification)
        for (w, required_break) in [
            ("berjalan", "ber-jalan"),
            ("diambil", "di-ambil"),
            ("kekasih", "ke-kasih"),
            ("membantu", "mem-bantu"),
            ("pengintai", "peng-intai"),
            ("perbuat", "per-buat"),
            ("sebuah", "se-buah"),
            ("terbawa", "ter-bawa"),
            ("letakkan", "letak-kan"),
            ("makanan", "makan-an"),
            ("kekuatan", "ke-kuatan"),
            ("kekuatan", "kekuat-an"),
            ("merasakan", "me-rasakan"),
            ("merasakan", "merasa-kan"),
            ("perbuatan", "per-buatan"),
            ("perbuatan", "perbuat-an"),
            ("diperjualbelikan", "di-perjualbelikan"),
            ("diperjualbelikan", "diper-jualbelikan"),
            ("diperjualbelikan", "diperjual-belikan"),
            ("diperjualbelikan", "diperjualbeli-kan"),
            ("pertanggungjawabkan", "per-tanggungjawabkan"),
            ("pertanggungjawabkan", "pertanggung-jawabkan"),
            ("pertanggungjawabkan", "pertanggungjawab-kan"),
            ("mempertanggungjawabkan", "mem-pertanggungjawabkan"),
            ("mempertanggungjawabkan", "memper-tanggungjawabkan"),
            ("mempertanggungjawabkan", "mempertanggung-jawabkan"),
            ("mempertanggungjawabkan", "mempertanggungjawab-kan"),
            ("nonaktif", "non-aktif"),
            ("swafoto", "swa-foto"),
            ("apakah", "apa-kah"),
            ("apatah", "apa-tah"),
            ("pergilah", "pergi-lah"),
        ] {
            let pts = line_breaks_as_strings(w);
            assert!(
                pts.contains(&required_break.to_owned()),
                "II.C.2.a {w}: expected {required_break} in {pts:?} (syl={})",
                joined(w)
            );
        }

        // II.C.2.b: assimilated root divides as plain base word
        for (w, expect) in [
            ("memakai", "me-ma-kai"),
            ("mengunci", "me-ngun-ci"),
            ("menutup", "me-nu-tup"),
            ("menyapu", "me-nya-pu"),
            ("pemikir", "pe-mi-kir"),
            ("pengarang", "pe-nga-rang"),
            ("penolong", "pe-no-long"),
            ("penyebut", "pe-nye-but"),
        ] {
            assert_eq!(joined(w), expect, "II.C.2.b {w}");
        }

        // II.C.2.c: infixed words divide as plain base words
        for (w, expect) in [
            ("gelembung", "ge-lem-bung"),
            ("gemuruh", "ge-mu-ruh"),
            ("gerigi", "ge-ri-gi"),
            ("sinambung", "si-nam-bung"),
            ("telunjuk", "te-lun-juk"),
        ] {
            assert_eq!(joined(w), expect, "II.C.2.c {w}");
        }

        // II.C.2.d: NEVER leave 1 letter alone (`i-tu`, `ma-u`, `mengakhir-i`)
        assert!(line_break_points("itu").is_empty());
        assert!(line_break_points("mau").is_empty());
        let mengakhiri = line_breaks_as_strings("mengakhiri");
        assert!(
            !mengakhiri.contains(&"mengakhir-i".to_owned()),
            "must never leave 1 letter: {mengakhiri:?}"
        );
        assert!(
            mengakhiri.contains(&"meng-akhiri".to_owned()),
            "should allow meng-akhiri: {mengakhiri:?}"
        );
    }

    #[test]
    fn eyd_v_ii_c_3_combining_elements_and_ii_c_5_acronyms() {
        for (w, required_break) in [
            ("biografi", "bio-grafi"),
            ("biodata", "bio-data"),
            ("fotografi", "foto-grafi"),
            ("fotokopi", "foto-kopi"),
            ("introspeksi", "intro-speksi"),
            ("introjeksi", "intro-jeksi"),
            ("kilogram", "kilo-gram"),
            ("kilometer", "kilo-meter"),
            ("pascapanen", "pasca-panen"),
            ("pascasarjana", "pasca-sarjana"),
        ] {
            let pts = line_breaks_as_strings(w);
            assert!(
                pts.contains(&required_break.to_owned()),
                "II.C.3 {w}: expected {required_break} in {pts:?} (syl={})",
                joined(w)
            );
        }

        // II.C.5: abbreviations never break
        assert!(line_break_points("BKKBN").is_empty());
        assert!(line_break_points("STNK").is_empty());
        assert_eq!(syllabify_eyd_v("BKKBN"), vec!["BKKBN"]);
    }

    #[test]
    fn ambiguous_and_unrecognized_words_stay_safe() {
        // §6.1 rule 2: ambiguous words ONLY offer breaks valid under ALL readings!
        let beruang = line_breaks_as_strings("beruang");
        assert!(!beruang.contains(&"ber-uang".to_owned()), "{beruang:?}");
        assert!(!beruang.contains(&"be-ruang".to_owned()), "{beruang:?}");
        assert!(beruang.contains(&"beru-ang".to_owned()), "{beruang:?}");

        let mengurus = line_breaks_as_strings("mengurus");
        assert!(!mengurus.contains(&"meng-urus".to_owned()), "{mengurus:?}");
        assert!(!mengurus.contains(&"me-ngurus".to_owned()), "{mengurus:?}");
        assert!(mengurus.contains(&"mengu-rus".to_owned()), "{mengurus:?}");

        let mengukur = line_breaks_as_strings("mengukur");
        assert!(!mengukur.contains(&"meng-ukur".to_owned()), "{mengukur:?}");
        assert!(!mengukur.contains(&"me-ngukur".to_owned()), "{mengukur:?}");
        assert!(mengukur.contains(&"mengu-kur".to_owned()), "{mengukur:?}");

        // §6.1 rule 3: unrecognised words offer NO break
        assert!(line_break_points("membxqzkan").is_empty());
        assert!(line_break_points("zxqvkjhgf").is_empty());
    }

    #[test]
    #[ignore = "audits top 5,000 >=3-syllable Indonesian words (§6.3) against EYD V invariants"]
    fn audit_top_5000_indonesian_words() {
        let dir = std::env::var("HANSTAT_ID_ORACLE").expect("set HANSTAT_ID_ORACLE");
        let text = std::fs::read_to_string(std::path::Path::new(&dir).join("freq/id_50k.txt"))
            .expect("read id_50k.txt");

        let mut checked = 0usize;
        let mut with_breaks = 0usize;
        let mut no_breaks = Vec::new();
        let mut bad_digraph = Vec::new();
        let mut bad_one_letter = Vec::new();
        let mut samples = Vec::new();

        for line in text.lines() {
            if checked >= 5000 {
                break;
            }
            let Some(w) = line.split_whitespace().next() else {
                continue;
            };
            if w.len() < 6 || !w.is_ascii() || !w.bytes().all(|b| b.is_ascii_lowercase()) {
                continue;
            }
            if count_indonesian_syllables(w) < 3 {
                continue;
            }
            if !id::parse(w).first().is_some_and(|p| !p.fallback) {
                continue;
            }
            checked += 1;
            let pts = line_break_points(w);
            if pts.is_empty() {
                if no_breaks.len() < 30 {
                    no_breaks.push(w.to_owned());
                }
            } else {
                with_breaks += 1;
            }
            for &b in &pts {
                if b < 2 || w.len() - b < 2 {
                    bad_one_letter.push((w.to_owned(), b));
                }
                let pair = &w[b - 1..b + 1];
                // Consonant digraphs `ng/ny/sy/kh` must NEVER split; `eu` must never split
                // inside a base word (prefix `ke-` + `u...` like `ke-untung-an`, `ke-uang-an`
                // IS a valid EYD V II.C.2.a affix split, not a monophthong).
                let is_ke_u_affix = pair == "eu" && b == 2 && w.starts_with("keu");
                if matches!(pair, "ng" | "ny" | "sy" | "kh") || (pair == "eu" && !is_ke_u_affix) {
                    bad_digraph.push((w.to_owned(), b, pair.to_owned()));
                }
            }
            if samples.len() < 40 {
                let syl = syllabify_eyd_v(w).join("-");
                let brs: Vec<String> = pts
                    .iter()
                    .map(|&b| format!("{}-{}", &w[..b], &w[b..]))
                    .collect();
                samples.push(format!("{w} => {syl} | breaks: {}", brs.join(", ")));
            }
        }
        println!(
            "Top {checked} >=3-syllable attested words: {with_breaks} have line breaks ({:.2}%), {} none",
            100.0 * with_breaks as f64 / checked.max(1) as f64,
            checked - with_breaks
        );
        println!(
            "Digraph/eu splits: {} {:?}",
            bad_digraph.len(),
            &bad_digraph[..bad_digraph.len().min(10)]
        );
        println!(
            "One-letter orphans: {} {:?}",
            bad_one_letter.len(),
            &bad_one_letter[..bad_one_letter.len().min(10)]
        );
        println!(
            "No-break samples: {:?}",
            &no_breaks[..no_breaks.len().min(20)]
        );
        println!("First 30 samples:");
        for s in &samples[..samples.len().min(30)] {
            println!("  {s}");
        }
        assert_eq!(bad_digraph.len(), 0);
        assert_eq!(bad_one_letter.len(), 0);
    }
}
