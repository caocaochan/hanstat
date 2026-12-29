//! English, German, and French book analysis shared by desktop and Android:
//!
//! - Language-aware UAX #29 tokenization (French elisions & enclitics, German
//!   prefix ellipsis, English contractions).
//! - Pure-Rust int8 averaged-perceptron POS tagger (`PosModel`, `.hpos.gz` format
//!   trained on Universal Dependencies treebanks via `training/train_ud_pos.py`),
//!   with a fast morphological/contextual fallback when no weight file is loaded.
//! - POS-conditioned lemmatization + German clause-level separable verb pairing
//!   (`ruft … an` → single `anrufen` lemma spanning both tokens).
//! - German-aware proper-noun discovery (rejects common nouns & compounds).
//! - Fast book readability metrics (Flesch–Kincaid, Flesch Reading Ease,
//!   Flesch–Amstad, Wiener Sachtextformel WSTF 1, Kandel–Moles, LIX).

use crate::analyze::{SectionStats, class_index};
use flate2::read::GzDecoder;
use hanstat_reading_core::chars::{self, Class};
use hanstat_reading_core::extract::Book;
use hanstat_reading_core::lang::{Lang, PerLang};
use hanstat_reading_core::typeset_latin::count_syllables;
use hanstat_reading_core::{de, de_compound, de_split, en, es, eu_morph, fr, id};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

/// Universal Dependencies v2 coarse POS tagset (17 tags).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Upos {
    Noun = 0,
    Propn = 1,
    Verb = 2,
    Aux = 3,
    Adj = 4,
    Adv = 5,
    Pron = 6,
    Det = 7,
    Adp = 8,
    Cconj = 9,
    Sconj = 10,
    Num = 11,
    Part = 12,
    Intj = 13,
    Punct = 14,
    Sym = 15,
    X = 16,
}

impl Upos {
    pub const COUNT: usize = 17;

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Noun,
            1 => Self::Propn,
            2 => Self::Verb,
            3 => Self::Aux,
            4 => Self::Adj,
            5 => Self::Adv,
            6 => Self::Pron,
            7 => Self::Det,
            8 => Self::Adp,
            9 => Self::Cconj,
            10 => Self::Sconj,
            11 => Self::Num,
            12 => Self::Part,
            13 => Self::Intj,
            14 => Self::Punct,
            15 => Self::Sym,
            _ => Self::X,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Noun => "NOUN",
            Self::Propn => "PROPN",
            Self::Verb => "VERB",
            Self::Aux => "AUX",
            Self::Adj => "ADJ",
            Self::Adv => "ADV",
            Self::Pron => "PRON",
            Self::Det => "DET",
            Self::Adp => "ADP",
            Self::Cconj => "CCONJ",
            Self::Sconj => "SCONJ",
            Self::Num => "NUM",
            Self::Part => "PART",
            Self::Intj => "INTJ",
            Self::Punct => "PUNCT",
            Self::Sym => "SYM",
            Self::X => "X",
        }
    }

    pub const fn is_closed_class(self) -> bool {
        matches!(
            self,
            Self::Aux | Self::Pron | Self::Det | Self::Adp | Self::Cconj | Self::Sconj | Self::Part
        )
    }

    pub const fn to_morph_mask(self) -> u16 {
        match self {
            Self::Verb | Self::Aux => eu_morph::pos::VERB,
            Self::Noun | Self::Propn => eu_morph::pos::NOUN,
            Self::Adj => eu_morph::pos::ADJ,
            Self::Adv => eu_morph::pos::ADV,
            Self::Pron => eu_morph::pos::PRON,
            Self::Det => eu_morph::pos::DET,
            Self::Adp => eu_morph::pos::PREP,
            Self::Cconj | Self::Sconj => eu_morph::pos::CONJ,
            Self::Num => eu_morph::pos::NOUN | eu_morph::pos::ADJ,
            _ => eu_morph::pos::ANY,
        }
    }
}

/// Pure-Rust quantized int8 averaged-perceptron POS tagger (`HPOS` v1 binary format).
///
/// Format (raw or gzip-compressed `.hpos.gz`):
/// - Magic: `b"HPOS"` (4 bytes)
/// - Version: `1u32` LE
/// - `num_buckets: u32` LE (power of two, feature hash modulo `num_buckets`)
/// - `weights`: `num_buckets * Upos::COUNT` signed `i8` bytes
pub struct PosModel {
    mask: usize,
    weights: Vec<i8>,
}

impl PosModel {
    /// Load a `.hpos` or `.hpos.gz` model file from disk.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data = if raw.starts_with(&[0x1f, 0x8b]) {
            let mut dec = GzDecoder::new(&raw[..]);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| format!("{}: gzip decode failed: {e}", path.display()))?;
            out
        } else {
            raw
        };
        Self::from_bytes(&data)
    }

    /// Parse raw or gzip-compressed `HPOS` bytes.
    pub fn from_gzip_or_raw(raw: &[u8]) -> Result<Self, String> {
        if raw.starts_with(&[0x1f, 0x8b]) {
            let mut dec = GzDecoder::new(raw);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| format!("gzip decode failed: {e}"))?;
            Self::from_bytes(&out)
        } else {
            Self::from_bytes(raw)
        }
    }

    /// Parse raw uncompressed `HPOS` bytes.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        if data.len() < 12 || &data[0..4] != b"HPOS" {
            return Err("invalid HPOS magic".into());
        }
        let ver = u32::from_le_bytes(data[4..8].try_into().unwrap());
        if ver != 1 {
            return Err(format!("unsupported HPOS version {ver}"));
        }
        let buckets = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        if buckets == 0 || !buckets.is_power_of_two() {
            return Err(format!("invalid HPOS bucket count {buckets}"));
        }
        let expected = 12 + buckets * Upos::COUNT;
        if data.len() != expected {
            return Err(format!(
                "HPOS payload size mismatch: got {}, expected {expected}",
                data.len()
            ));
        }
        let weights: Vec<i8> = data[12..].iter().map(|&b| b as i8).collect();
        Ok(Self {
            mask: buckets - 1,
            weights,
        })
    }

    #[inline]
    fn add_feature(&self, scores: &mut [i32; Upos::COUNT], hash: u64) {
        let b = (hash as usize) & self.mask;
        let base = b * Upos::COUNT;
        let row = &self.weights[base..base + Upos::COUNT];
        for (s, &w) in scores.iter_mut().zip(row.iter()) {
            *s += i32::from(w);
        }
    }

    /// Greedy left-to-right tagger matching `training/train_ud_pos.py` feature templates byte-for-byte.
    pub fn tag(&self, tokens: &[&str]) -> Vec<Upos> {
        let n = tokens.len();
        if n == 0 {
            return Vec::new();
        }
        let lowers: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
        let shapes: Vec<&'static str> = tokens
            .iter()
            .enumerate()
            .map(|(i, w)| word_shape(w, i))
            .collect();
        let mut out = Vec::with_capacity(n);
        let mut prev1 = "<s>";
        let mut prev2 = "<s2>";

        let mut buf = String::with_capacity(16);
        for i in 0..n {
            let w = tokens[i];
            let wl = lowers[i].as_str();
            let pw = if i > 0 { lowers[i - 1].as_str() } else { "<s>" };
            let nw = if i + 1 < n {
                lowers[i + 1].as_str()
            } else {
                "</s>"
            };
            let p2w = if i > 1 {
                lowers[i - 2].as_str()
            } else {
                "<s2>"
            };
            let n2w = if i + 2 < n {
                lowers[i + 2].as_str()
            } else {
                "</s2>"
            };
            let sh = shapes[i];
            let psh = if i > 0 { shapes[i - 1] } else { "<s>" };
            let nsh = if i + 1 < n { shapes[i + 1] } else { "</s>" };
            let ws3 = suf3(wl);

            let mut scores = [0i32; Upos::COUNT];
            self.add_feature(&mut scores, feat_hash(0, "", ""));
            self.add_feature(&mut scores, feat_hash(1, wl, ""));
            self.add_feature(&mut scores, feat_hash(2, pw, ""));
            self.add_feature(&mut scores, feat_hash(3, nw, ""));
            self.add_feature(&mut scores, feat_hash(4, p2w, ""));
            self.add_feature(&mut scores, feat_hash(5, n2w, ""));
            self.add_feature(&mut scores, feat_hash(6, prev1, ""));
            self.add_feature(&mut scores, feat_hash(7, prev2, prev1));
            self.add_feature(&mut scores, feat_hash(8, prev1, wl));
            self.add_feature(&mut scores, feat_hash(9, pw, wl));
            self.add_feature(&mut scores, feat_hash(10, wl, nw));
            self.add_feature(&mut scores, feat_hash(30, sh, prev1));
            self.add_feature(&mut scores, feat_hash(31, w, ""));
            self.add_feature(&mut scores, feat_hash(32, prev1, nw));
            self.add_feature(&mut scores, feat_hash(33, prev1, ws3));
            self.add_feature(&mut scores, feat_hash(34, suf3(pw), ""));
            self.add_feature(&mut scores, feat_hash(35, suf3(nw), ""));
            self.add_feature(&mut scores, feat_hash(36, sh, ""));
            self.add_feature(&mut scores, feat_hash(37, sh, pw));
            self.add_feature(&mut scores, feat_hash(38, sh, nw));
            self.add_feature(&mut scores, feat_hash(39, psh, sh));
            self.add_feature(&mut scores, feat_hash(40, sh, nsh));
            self.add_feature(&mut scores, feat_hash(41, prev2, wl));

            // Prefixes & suffixes (1..=4 chars)
            let chars: Vec<char> = wl.chars().collect();
            let clen = chars.len();
            for k in 1..=4.min(clen) {
                buf.clear();
                for &c in &chars[..k] {
                    buf.push(c);
                }
                self.add_feature(&mut scores, feat_hash(10 + k as u8, &buf, ""));
                buf.clear();
                for &c in &chars[clen - k..] {
                    buf.push(c);
                }
                self.add_feature(&mut scores, feat_hash(20 + k as u8, &buf, ""));
            }

            let mut best = 0usize;
            for t in 1..Upos::COUNT {
                if scores[t] > scores[best] {
                    best = t;
                }
            }
            let tag = Upos::from_u8(best as u8);
            prev2 = prev1;
            prev1 = tag.as_str();
            out.push(tag);
        }
        out
    }
}

#[inline]
fn word_shape(w: &str, i: usize) -> &'static str {
    let first_upper = w.chars().next().is_some_and(char::is_uppercase);
    let all_upper = w.chars().all(|c| !c.is_lowercase());
    let has_digit = w.chars().any(char::is_numeric);
    let has_hyphen = w.contains('-');
    if has_digit {
        "D"
    } else if i == 0 && first_upper && !all_upper && !has_hyphen {
        "SU"
    } else if i > 0 && first_upper && !all_upper && !has_hyphen {
        "MU"
    } else if all_upper {
        "AU"
    } else if has_hyphen {
        "HY"
    } else {
        "LO"
    }
}

#[inline]
fn suf3(s: &str) -> &str {
    let mut iter = s.char_indices().rev();
    let _ = iter.next();
    let _ = iter.next();
    match iter.next() {
        Some((idx, _)) => &s[idx..],
        None => s,
    }
}

/// FNV-1a 64-bit feature hash (exact match with `training/train_ud_pos.py`).
#[inline]
fn feat_hash(kind: u8, a: &str, b: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    h ^= u64::from(kind);
    h = h.wrapping_mul(0x100000001b3);
    for &byte in a.as_bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x100000001b3);
    }
    if !b.is_empty() {
        h ^= 0x1f;
        h = h.wrapping_mul(0x100000001b3);
        for &byte in b.as_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Bundled compact inflection form-table supplements (`CC BY-SA 4.0`: Kaikki/Wiktionary + Lexique 3.83),
/// decompressed lazily per language so opening one language never unpacks the others.
static BUNDLED_EN_FORMS_GZ: &[u8] = include_bytes!("../../../data/en-forms.tsv.gz");
static BUNDLED_DE_FORMS_GZ: &[u8] = include_bytes!("../../../data/de-forms.tsv.gz");
static BUNDLED_FR_FORMS_GZ: &[u8] = include_bytes!("../../../data/fr-forms.tsv.gz");
static BUNDLED_ES_FORMS_GZ: &[u8] = include_bytes!("../../../data/es-forms.tsv.gz");

type BundledFormsSlot = OnceLock<Option<FxHashMap<String, String>>>;
static BUNDLED_FORMS: OnceLock<PerLang<BundledFormsSlot>> = OnceLock::new();

fn bundled_forms_for(lang: Lang) -> Option<&'static FxHashMap<String, String>> {
    let table = BUNDLED_FORMS.get_or_init(|| PerLang::from_fn(|_| OnceLock::new()));
    table[lang]
        .get_or_init(|| {
            let gz = match lang {
                Lang::En => BUNDLED_EN_FORMS_GZ,
                Lang::De => BUNDLED_DE_FORMS_GZ,
                Lang::Fr => BUNDLED_FR_FORMS_GZ,
                Lang::Es => BUNDLED_ES_FORMS_GZ,
                _ => return None,
            };
            let mut map = FxHashMap::default();
            let mut dec = GzDecoder::new(gz);
            let mut text = String::new();
            if dec.read_to_string(&mut text).is_ok() {
                for line in text.lines() {
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let mut parts = line.split('\t');
                    let (Some(surf), Some(lem)) = (parts.next(), parts.next()) else {
                        continue;
                    };
                    map.insert(surf.to_owned(), lem.to_owned());
                }
            }
            Some(map)
        })
        .as_ref()
}

/// Whether `word` is a dictionary form: one the form table leads to, or a
/// word of the CEFR lists. The deinflection rules propose every form the
/// spelling allows, so what they give is a guess until it is found here.
fn is_attested_lemma(lang: Lang, word: &str) -> bool {
    use hanstat_reading_core::vocab::{Curriculum, curriculum_words, word_level};
    if !lang.is_latin() {
        return false;
    }
    static LEMMAS: OnceLock<PerLang<OnceLock<FxHashSet<&'static str>>>> = OnceLock::new();
    let table = LEMMAS.get_or_init(|| PerLang::from_fn(|_| OnceLock::new()));
    let list = Curriculum::for_european(lang);
    table[lang]
        .get_or_init(|| {
            let forms = bundled_forms_for(lang).into_iter().flat_map(|t| t.values());
            forms
                .map(String::as_str)
                .chain(
                    list.into_iter()
                        .flat_map(|c| (1..=6).flat_map(move |l| curriculum_words(c, l))),
                )
                .collect()
        })
        .contains(word)
        // Not for German, where a capital makes another word (`Tagen`, no
        // form of `tagen`).
        || (lang != Lang::De && list.is_some_and(|c| word_level(c, word).is_some()))
}

fn bundled_form_lemma(lang: Lang, lower: &str) -> Option<&'static str> {
    bundled_forms_for(lang)?.get(lower).map(String::as_str)
}

/// Bundled UD-trained int8 POS models (CC BY-SA 4.0), decompressed lazily per
/// language on first Latin analysis so non-Latin users pay zero cost.
static BUNDLED_EN_POS_GZ: &[u8] = include_bytes!("../../../data/en-pos-v1.hpos.gz");
static BUNDLED_DE_POS_GZ: &[u8] = include_bytes!("../../../data/de-pos-v1.hpos.gz");
static BUNDLED_FR_POS_GZ: &[u8] = include_bytes!("../../../data/fr-pos-v1.hpos.gz");
static BUNDLED_ES_POS_GZ: &[u8] = include_bytes!("../../../data/es-pos-v1.hpos.gz");
static BUNDLED_ID_POS_GZ: &[u8] = include_bytes!("../../../data/id-pos-v1.hpos.gz");

static BUNDLED_POS: OnceLock<PerLang<OnceLock<Option<PosModel>>>> = OnceLock::new();

pub fn bundled_pos_model(lang: Lang) -> Option<&'static PosModel> {
    let table = BUNDLED_POS.get_or_init(|| PerLang::from_fn(|_| OnceLock::new()));
    table[lang]
        .get_or_init(|| {
            let gz = match lang {
                Lang::En => BUNDLED_EN_POS_GZ,
                Lang::De => BUNDLED_DE_POS_GZ,
                Lang::Fr => BUNDLED_FR_POS_GZ,
                Lang::Es => BUNDLED_ES_POS_GZ,
                Lang::Id => BUNDLED_ID_POS_GZ,
                _ => return None,
            };
            PosModel::from_gzip_or_raw(gz).ok()
        })
        .as_ref()
}

/// Global optional overridden POS models per language.
static POS_MODELS: OnceLock<RwLock<PerLang<Option<PosModel>>>> = OnceLock::new();

/// Load a custom UD-trained `.hpos.gz` model override for `lang` (desktop & Android).
pub fn load_pos_model(lang: Lang, path: &Path) -> Result<(), String> {
    if !lang.is_latin() {
        return Err("POS model only supported for Latin-script languages".into());
    }
    let model = PosModel::load(path)?;
    let lock = POS_MODELS.get_or_init(|| RwLock::new(PerLang::from_fn(|_| None)));
    let mut guard = lock.write().unwrap_or_else(|e| e.into_inner());
    guard[lang] = Some(model);
    Ok(())
}

/// Fast POS-tagger lookup hint (`eu_morph::pos::VERB`, `NOUN`, `ADJ`, `ADV`, ...)
/// for the token enclosing `hover_byte` in `paragraph`, used to rank ambiguous
/// dictionary homographs (`I saw the saw`, `Il est à l'est`) on Desktop & Android.
pub fn pos_hint_at_byte(lang: Lang, paragraph: &str, hover_byte: usize) -> Option<u16> {
    if !lang.is_latin() || paragraph.is_empty() {
        return None;
    }
    let tok_spans = tokenize_european(lang, paragraph);
    let tok_idx = tok_spans
        .iter()
        .position(|(r, _)| r.start <= hover_byte && hover_byte < r.end)
        .or_else(|| tok_spans.iter().position(|(r, _)| r.start >= hover_byte))?;
    let override_tags = POS_MODELS
        .get()
        .and_then(|lock| lock.read().ok())
        .and_then(|g| {
            g[lang]
                .as_ref()
                .map(|m| tag_with_punct(m, paragraph, &tok_spans))
        });
    let tags = override_tags
        .or_else(|| bundled_pos_model(lang).map(|m| tag_with_punct(m, paragraph, &tok_spans)))?;
    let mask = tags.get(tok_idx)?.to_morph_mask();
    (mask != eu_morph::pos::ANY).then_some(mask)
}

/// Tag word spans using `model`, feeding sentence boundaries and intervening
/// punctuation tokens so the perceptron sees UD-style context.
fn tag_with_punct(model: &PosModel, text: &str, tok_spans: &[(Range<usize>, bool)]) -> Vec<Upos> {
    let mut out = vec![Upos::X; tok_spans.len()];
    let mut sent_toks: Vec<&str> = Vec::with_capacity(32);
    let mut sent_map: Vec<Option<usize>> = Vec::with_capacity(32);

    let flush = |sent_toks: &mut Vec<&str>, sent_map: &mut Vec<Option<usize>>, out: &mut [Upos]| {
        if sent_toks.is_empty() {
            return;
        }
        let tags = model.tag(sent_toks);
        for (slot, tag) in sent_map.iter().zip(tags) {
            if let Some(wi) = *slot {
                out[wi] = tag;
            }
        }
        sent_toks.clear();
        sent_map.clear();
    };

    let mut cursor = 0usize;
    for (wi, (span, is_sent_start)) in tok_spans.iter().enumerate() {
        let gap = &text[cursor..span.start];
        let mut flushed = false;
        let mut chars = gap.char_indices().peekable();
        while let Some((off, ch)) = chars.next() {
            if matches!(ch, '\n' | '\r' | '\0') {
                if !sent_toks.is_empty() {
                    flush(&mut sent_toks, &mut sent_map, &mut out);
                }
                flushed = true;
            } else if matches!(ch, '.' | '!' | '?' | '…') {
                sent_toks.push(&gap[off..off + ch.len_utf8()]);
                sent_map.push(None);
                if *is_sent_start {
                    // Attach immediately following closing punctuation (e.g. `."`, `. »`, `!)`)
                    // to the ending sentence before flushing.
                    while let Some(&(next_off, next_ch)) = chars.peek() {
                        if matches!(next_ch, '»' | '”' | '"' | ')' | ']') {
                            sent_toks.push(&gap[next_off..next_off + next_ch.len_utf8()]);
                            sent_map.push(None);
                            chars.next();
                        } else if matches!(next_ch, ' ' | '\u{00A0}' | '\u{202F}')
                            && gap[next_off + next_ch.len_utf8()..].starts_with('»')
                        {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    flush(&mut sent_toks, &mut sent_map, &mut out);
                    flushed = true;
                }
            } else if matches!(ch, '«' | '„' | '“' | '¿' | '¡' | '—') {
                if *is_sent_start && !flushed && !sent_toks.is_empty() {
                    flush(&mut sent_toks, &mut sent_map, &mut out);
                    flushed = true;
                }
                sent_toks.push(&gap[off..off + ch.len_utf8()]);
                sent_map.push(None);
            } else if matches!(
                ch,
                ',' | ';' | ':' | '(' | ')' | '[' | ']' | '"' | '»' | '”' | '–'
            ) {
                sent_toks.push(&gap[off..off + ch.len_utf8()]);
                sent_map.push(None);
            }
        }
        if *is_sent_start && !flushed && !sent_toks.is_empty() {
            flush(&mut sent_toks, &mut sent_map, &mut out);
        }
        sent_toks.push(&text[span.clone()]);
        sent_map.push(Some(wi));
        cursor = span.end;
    }
    let tail = &text[cursor..];
    for (off, ch) in tail.char_indices() {
        if matches!(
            ch,
            '.' | '!' | '?' | '…' | ',' | ';' | ':' | '"' | '»' | '“' | '”'
        ) {
            sent_toks.push(&tail[off..off + ch.len_utf8()]);
            sent_map.push(None);
        }
    }
    flush(&mut sent_toks, &mut sent_map, &mut out);
    out
}

/// One analyzed European lexical item in a paragraph (may cover 2 spans for a
/// German separable verb `ruft … an`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EuropeanToken {
    /// Source UTF-8 byte spans in the paragraph (1 span normally; 2 spans for German split verbs).
    pub spans: Vec<Range<usize>>,
    /// Canonical lemma key (lowercase for EN/FR; case-preserving for DE: `Haus` vs `gehen`).
    pub lemma: String,
    /// Surface string (joined with ` … ` for split verbs).
    pub surface: String,
    pub upos: Upos,
    pub is_proper_name: bool,
    pub is_function_word: bool,
}

/// High-frequency function words (closed-class) for EN / DE / FR so heuristic POS &
/// capitalization work accurately even before downloading a `.hpos.gz` model.
const EN_CLOSED: &[&str] = &[
    "the", "a", "an", "and", "or", "but", "nor", "for", "yet", "so", "in", "on", "at", "to", "of",
    "with", "by", "from", "up", "about", "into", "over", "after", "under", "between", "through",
    "during", "before", "without", "within", "along", "across", "behind", "beyond", "i", "you",
    "he", "she", "it", "we", "they", "me", "him", "her", "us", "them", "my", "your", "his", "its",
    "our", "their", "this", "that", "these", "those", "who", "whom", "whose", "which", "what",
    "if", "because", "although", "while", "when", "where", "since", "unless", "until", "as",
    "than", "not", "no", "is", "am", "are", "was", "were", "be", "been", "being", "have", "has",
    "had", "do", "does", "did", "will", "would", "shall", "should", "can", "could", "may", "might",
    "must",
];

const DE_CLOSED: &[&str] = &[
    "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "eines",
    "kein", "keine", "keinen", "keinem", "keiner", "keines", "und", "oder", "aber", "denn",
    "sondern", "doch", "weil", "dass", "daß", "ob", "wenn", "als", "wie", "während", "obwohl",
    "bevor", "nachdem", "damit", "sodass", "falls", "in", "im", "ins", "an", "am", "ans", "auf",
    "aufs", "aus", "bei", "beim", "für", "fürs", "gegen", "mit", "nach", "ohne", "seit", "über",
    "um", "ums", "unter", "von", "vom", "vor", "zu", "zum", "zur", "zwischen", "durch", "ich",
    "du", "er", "sie", "es", "wir", "ihr", "man", "mich", "mir", "dich", "dir", "ihn", "ihm",
    "uns", "euch", "ihnen", "sich", "mein", "meine", "dein", "deine", "sein", "seine", "unser",
    "unsere", "euer", "eure", "dieser", "diese", "dieses", "diesen", "diesem", "nicht", "auch",
    "noch", "schon", "nur", "sehr", "hier", "dort", "dann", "jetzt", "immer", "nie", "bin", "bist",
    "ist", "sind", "seid", "war", "waren", "wäre", "habe", "hast", "hat", "haben", "hatte", "wird",
    "werden", "wurde", "würde", "kann", "kannst", "können", "konnte", "muss", "muß", "müssen",
    "musste", "will", "wollen", "wollte", "soll", "sollen", "sollte", "darf", "dürfen", "durfte",
    "mag", "mögen", "mochte",
];

const FR_CLOSED: &[&str] = &[
    "le", "la", "les", "l'", "un", "une", "des", "du", "au", "aux", "de", "d'", "à", "en", "dans",
    "sur", "sous", "avec", "sans", "pour", "par", "vers", "chez", "entre", "contre", "depuis",
    "pendant", "avant", "après", "et", "ou", "mais", "donc", "or", "ni", "car", "que", "qu'",
    "qui", "quoi", "dont", "où", "si", "s'", "comme", "quand", "lorsque", "puisque", "parce", "je",
    "j'", "tu", "il", "elle", "on", "nous", "vous", "ils", "elles", "me", "m'", "te", "t'", "se",
    "lui", "leur", "moi", "toi", "eux", "ce", "c'", "cet", "cette", "ces", "cela", "ça", "mon",
    "ma", "mes", "ton", "ta", "tes", "son", "sa", "ses", "notre", "nos", "votre", "vos", "leurs",
    "ne", "n'", "pas", "plus", "jamais", "rien", "guère", "point", "est", "suis", "es", "sommes",
    "êtes", "sont", "était", "étaient", "fut", "furent", "être", "ai", "as", "a", "avons", "avez",
    "ont", "avait", "avaient", "eut", "eurent", "avoir",
];

const ES_CLOSED: &[&str] = &[
    "el",
    "la",
    "los",
    "las",
    "un",
    "una",
    "unos",
    "unas",
    "lo",
    "de",
    "del",
    "a",
    "al",
    "en",
    "con",
    "sin",
    "por",
    "para",
    "sobre",
    "entre",
    "desde",
    "hacia",
    "hasta",
    "según",
    "contra",
    "durante",
    "bajo",
    "ante",
    "tras",
    "y",
    "e",
    "o",
    "u",
    "pero",
    "sino",
    "mas",
    "ni",
    "que",
    "porque",
    "aunque",
    "mientras",
    "cuando",
    "donde",
    "como",
    "si",
    "pues",
    "yo",
    "tú",
    "vos",
    "él",
    "ella",
    "ello",
    "nosotros",
    "nosotras",
    "vosotros",
    "vosotras",
    "ellos",
    "ellas",
    "usted",
    "ustedes",
    "me",
    "te",
    "se",
    "nos",
    "os",
    "le",
    "les",
    "mi",
    "mis",
    "tu",
    "tus",
    "su",
    "sus",
    "nuestro",
    "nuestra",
    "nuestros",
    "nuestras",
    "este",
    "esta",
    "estos",
    "estas",
    "esto",
    "ese",
    "esa",
    "esos",
    "esas",
    "eso",
    "aquel",
    "aquella",
    "aquellos",
    "aquellas",
    "aquello",
    "quien",
    "quienes",
    "cuyo",
    "cuya",
    "cuyos",
    "cuyas",
    "no",
    "sí",
    "ya",
    "muy",
    "más",
    "menos",
    "también",
    "tampoco",
    "ser",
    "soy",
    "eres",
    "sos",
    "es",
    "somos",
    "sois",
    "son",
    "era",
    "eras",
    "éramos",
    "eran",
    "fui",
    "fuiste",
    "fue",
    "fuimos",
    "fueron",
    "estar",
    "estoy",
    "estás",
    "está",
    "estamos",
    "estáis",
    "están",
    "estaba",
    "estaban",
    "estuvo",
    "estuvieron",
    "haber",
    "he",
    "has",
    "ha",
    "hay",
    "hemos",
    "habéis",
    "han",
    "había",
    "habían",
    "hubo",
    "hubieron",
];

/// Built-in core attested German separable verbs used by the analyzer even when no
/// external lexicon is loaded (supplemented by any user-known German verbs).
const CORE_DE_SEPARABLE_VERBS: &[&str] = &[
    "abfahren",
    "abgeben",
    "abgehen",
    "abholen",
    "ablehnen",
    "abnehmen",
    "absagen",
    "abschließen",
    "absehen",
    "absetzen",
    "abstellen",
    "abwarten",
    "abweichen",
    "abziehen",
    "anbieten",
    "anfangen",
    "angeben",
    "angehen",
    "angreifen",
    "anhalten",
    "anhören",
    "ankommen",
    "anlegen",
    "anmachen",
    "annehmen",
    "anpassen",
    "anrufen",
    "anschauen",
    "ansehen",
    "ansprechen",
    "anstellen",
    "antreten",
    "anwenden",
    "anziehen",
    "anzünden",
    "aufbauen",
    "auffallen",
    "auffordern",
    "aufgeben",
    "aufgehen",
    "aufhalten",
    "aufheben",
    "aufhören",
    "aufklären",
    "aufkommen",
    "auflösen",
    "aufmachen",
    "aufnehmen",
    "aufpassen",
    "aufräumen",
    "aufregen",
    "aufrufen",
    "aufschlagen",
    "aufschreiben",
    "aufsetzen",
    "aufstehen",
    "aufstellen",
    "auftauchen",
    "auftreten",
    "aufwachen",
    "aufwachsen",
    "ausbilden",
    "ausbrechen",
    "ausdenken",
    "ausdrücken",
    "ausfallen",
    "ausführen",
    "ausfüllen",
    "ausgeben",
    "ausgehen",
    "aushalten",
    "auskommen",
    "auslegen",
    "ausleihen",
    "auslösen",
    "ausmachen",
    "ausnutzen",
    "ausprobieren",
    "ausreichen",
    "ausrichten",
    "ausruhen",
    "aussagen",
    "ausschalten",
    "ausschließen",
    "aussehen",
    "aussetzen",
    "aussprechen",
    "aussteigen",
    "ausstellen",
    "aussuchen",
    "ausüben",
    "auswählen",
    "ausweichen",
    "auswirken",
    "ausziehen",
    "beibringen",
    "beitragen",
    "beitreten",
    "darstellen",
    "durchführen",
    "durchhalten",
    "durchkommen",
    "durchlaufen",
    "durchsetzen",
    "einbauen",
    "einbeziehen",
    "einbrechen",
    "einbringen",
    "eindringen",
    "einfallen",
    "einführen",
    "eingeben",
    "eingehen",
    "einhalten",
    "einkaufen",
    "einladen",
    "einlegen",
    "einleiten",
    "einnehmen",
    "einrichten",
    "einschalten",
    "einschätzen",
    "einschlafen",
    "einschlagen",
    "einschließen",
    "einschränken",
    "einsehen",
    "einsetzen",
    "einsteigen",
    "einstellen",
    "eintreffen",
    "eintreten",
    "einwenden",
    "einziehen",
    "entgegenkommen",
    "entgegennehmen",
    "entgegenwirken",
    "festlegen",
    "festnehmen",
    "festsetzen",
    "feststehen",
    "feststellen",
    "fortfahren",
    "fortführen",
    "fortsetzen",
    "freigeben",
    "freilassen",
    "freisetzen",
    "freisprechen",
    "heimgehen",
    "heimkehren",
    "heimkommen",
    "herausfinden",
    "herausgeben",
    "herauskommen",
    "herausnehmen",
    "herausstellen",
    "hereinbringen",
    "hereinkommen",
    "hereinlassen",
    "herstellen",
    "herumgehen",
    "herumlaufen",
    "herumsitzen",
    "herumstehen",
    "herunterfallen",
    "herunterkommen",
    "herunterladen",
    "hervorbringen",
    "hervorgehen",
    "hervorheben",
    "hervorrufen",
    "hinaufgehen",
    "hinaufsteigen",
    "hinausgehen",
    "hinauslaufen",
    "hinauswerfen",
    "hineingehen",
    "hineinkommen",
    "hineinlegen",
    "hinnehmen",
    "hinsehen",
    "hinsetzen",
    "hinstellen",
    "hinuntergehen",
    "hinweisen",
    "hinzufügen",
    "hinzukommen",
    "hinziehen",
    "hochfahren",
    "hochgehen",
    "hochhalten",
    "hochheben",
    "hochkommen",
    "hochziehen",
    "klarkommen",
    "klarstellen",
    "losfahren",
    "losgehen",
    "loskommen",
    "loslassen",
    "loslaufen",
    "loslegen",
    "losmachen",
    "loswerden",
    "mitarbeiten",
    "mitbekommen",
    "mitbringen",
    "mitfahren",
    "mitfühlen",
    "mitgeben",
    "mitgehen",
    "mithalten",
    "mithelfen",
    "mitkommen",
    "mitmachen",
    "mitnehmen",
    "mitreden",
    "mitschreiben",
    "mitspielen",
    "mitteilen",
    "mitwirken",
    "nachdenken",
    "nachfragen",
    "nachgeben",
    "nachgehen",
    "nachholen",
    "nachkommen",
    "nachlassen",
    "nachlesen",
    "nachmachen",
    "nachprüfen",
    "nachschauen",
    "nachschlagen",
    "nachsehen",
    "nachweisen",
    "nachziehen",
    "nahebringen",
    "nahelegen",
    "nahestehen",
    "niederlegen",
    "niederschlagen",
    "niedersetzen",
    "preisgeben",
    "stattfinden",
    "stattgeben",
    "stillhalten",
    "stilllegen",
    "stillsitzen",
    "stillstehen",
    "teilhaben",
    "teilnehmen",
    "übergehen",
    "überlaufen",
    "übernehmen",
    "umarmen",
    "umbauen",
    "umbringen",
    "umdrehen",
    "umfallen",
    "umgehen",
    "umkehren",
    "umkommen",
    "umschalten",
    "umschauen",
    "umsehen",
    "umsetzen",
    "umsteigen",
    "umstellen",
    "umstoßen",
    "umziehen",
    "unterbringen",
    "untergehen",
    "unterkommen",
    "untertauchen",
    "vorankommen",
    "vorantreiben",
    "vorausgehen",
    "voraussehen",
    "voraussetzen",
    "vorbeigehen",
    "vorbeikommen",
    "vorbeischauen",
    "vorbeiziehen",
    "vorbereiten",
    "vorbringen",
    "vorgeben",
    "vorgehen",
    "vorhaben",
    "vorhalten",
    "vorkommen",
    "vorlegen",
    "vorlesen",
    "vormachen",
    "vornehmen",
    "vorschlagen",
    "vorschreiben",
    "vorsehen",
    "vorsetzen",
    "vorspielen",
    "vorsprechen",
    "vorstehen",
    "vorstellen",
    "vortragen",
    "vorwerfen",
    "vorziehen",
    "wahrnehmen",
    "wegbleiben",
    "wegbringen",
    "wegfahren",
    "wegfallen",
    "wegfliegen",
    "weggeben",
    "weggehen",
    "wegkommen",
    "weglassen",
    "weglaufen",
    "weglegen",
    "wegmachen",
    "wegnehmen",
    "wegschaffen",
    "wegschauen",
    "wegschicken",
    "wegschmeißen",
    "wegsehen",
    "wegsetzen",
    "wegstellen",
    "wegwerfen",
    "wegziehen",
    "weiterarbeiten",
    "weiterbilden",
    "weiterbringen",
    "weiterentwickeln",
    "weitererzählen",
    "weiterfahren",
    "weiterführen",
    "weitergeben",
    "weitergehen",
    "weiterhelfen",
    "weiterkommen",
    "weiterlaufen",
    "weiterleben",
    "weiterleiten",
    "weiterlesen",
    "weitermachen",
    "weiterreden",
    "weitersagen",
    "weiterschicken",
    "weiterschreiben",
    "weiterspielen",
    "weitersprechen",
    "weitertragen",
    "weiterverarbeiten",
    "weiterverkaufen",
    "weitervermitteln",
    "weiterziehen",
    "wiederaufbauen",
    "wiederaufnehmen",
    "wiederbekommen",
    "wiederbeleben",
    "wiederbringen",
    "wiedererkennen",
    "wiederfinden",
    "wiedergeben",
    "wiederherstellen",
    "wiederholen",
    "wiederkehren",
    "wiederkommen",
    "wiedersehen",
    "wiedervereinigen",
    "zubereiten",
    "zubringen",
    "zudrehen",
    "zuerkennen",
    "zufallen",
    "zufliegen",
    "zufügen",
    "zuführen",
    "zugeben",
    "zugehen",
    "zugreifen",
    "zuhalten",
    "zuhören",
    "zukommen",
    "zulassen",
    "zulegen",
    "zumachen",
    "zumuten",
    "zunehmen",
    "zuordnen",
    "zureden",
    "zurechtfinden",
    "zurechtkommen",
    "zurechtmachen",
    "zurückbleiben",
    "zurückbringen",
    "zurückdenken",
    "zurückdrängen",
    "zurückerhalten",
    "zurückfahren",
    "zurückfallen",
    "zurückfinden",
    "zurückfliegen",
    "zurückfordern",
    "zurückführen",
    "zurückgeben",
    "zurückgehen",
    "zurückgreifen",
    "zurückhalten",
    "zurückkehren",
    "zurückkommen",
    "zurücklassen",
    "zurücklaufen",
    "zurücklegen",
    "zurücknehmen",
    "zurückrufen",
    "zurückschauen",
    "zurückschicken",
    "zurückschlagen",
    "zurückschrecken",
    "zurücksehen",
    "zurücksetzen",
    "zurückspringen",
    "zurückstecken",
    "zurückstehen",
    "zurückstellen",
    "zurückstoßen",
    "zurücktreten",
    "zurückverlangen",
    "zurückweichen",
    "zurückweisen",
    "zurückwerfen",
    "zurückzahlen",
    "zurückziehen",
    "zusagen",
    "zusammenarbeiten",
    "zusammenbauen",
    "zusammenbleiben",
    "zusammenbrechen",
    "zusammenbringen",
    "zusammenfallen",
    "zusammenfassen",
    "zusammenfinden",
    "zusammenfügen",
    "zusammenführen",
    "zusammengehören",
    "zusammenhalten",
    "zusammenhängen",
    "zusammenkommen",
    "zusammenlaufen",
    "zusammenleben",
    "zusammenlegen",
    "zusammennehmen",
    "zusammenpacken",
    "zusammenpassen",
    "zusammenrechnen",
    "zusammenreißen",
    "zusammenrufen",
    "zusammenschließen",
    "zusammensetzen",
    "zusammensitzen",
    "zusammenstehen",
    "zusammenstellen",
    "zusammenstoßen",
    "zusammenstürzen",
    "zusammentragen",
    "zusammentreffen",
    "zusammentun",
    "zusammenwachsen",
    "zusammenwirken",
    "zusammenzählen",
    "zusammenziehen",
    "zuschauen",
    "zuschicken",
    "zuschlagen",
    "zuschließen",
    "zuschneiden",
    "zuschreiben",
    "zusehen",
    "zusenden",
    "zusetzen",
    "zusichern",
    "zusperren",
    "zuspielen",
    "zuspitzen",
    "zusprechen",
    "zustande kommen",
    "zustehen",
    "zusteigen",
    "zustellen",
    "zustimmen",
    "zustoßen",
    "zuströmen",
    "zuteilen",
    "zutragen",
    "zutrauen",
    "zutreffen",
    "zutrinken",
    "zuvorkommen",
    "zuwachsen",
    "zuwandern",
    "zuweisen",
    "zuwenden",
    "zuwerfen",
    "zuwinken",
    "zuziehen",
];

fn core_de_separable_set() -> &'static FxHashSet<&'static str> {
    static SET: OnceLock<FxHashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| CORE_DE_SEPARABLE_VERBS.iter().copied().collect())
}

/// German titles & reporting verbs that strongly cue a following capitalized token as a proper name.
const DE_NAME_CUES: &[&str] = &[
    "herr",
    "herrn",
    "frau",
    "fräulein",
    "doktor",
    "dr",
    "professor",
    "prof",
    "könig",
    "königin",
    "prinz",
    "prinzessin",
    "graf",
    "gräfin",
    "baron",
    "kaiser",
    "meister",
    "onkel",
    "tante",
    "bruder",
    "schwester",
    "kommissar",
    "inspektor",
    "hauptmann",
    "general",
    "sagte",
    "fragte",
    "rief",
    "antwortete",
    "flüsterte",
    "erwiderte",
    "lächelte",
    "nickte",
    "lachte",
    "dachte",
];

/// Split `text` into language-aware word spans `(range, is_sentence_start)`.
pub fn tokenize_european(lang: Lang, text: &str) -> Vec<(Range<usize>, bool)> {
    let raw_spans = eu_morph::tokenize_latin_spans(text);
    let mut out = Vec::with_capacity(raw_spans.len() + 8);
    let mut prev_end = 0usize;

    for (idx, span) in raw_spans.into_iter().enumerate() {
        let between = &text[prev_end..span.start];
        let is_sent_start = idx == 0
            || between.chars().any(|c| {
                matches!(
                    c,
                    '.' | '!' | '?' | '…' | '\n' | '\r' | '\0' | '«' | '„' | '“' | '—' | '¿' | '¡'
                )
            });
        prev_end = span.end;

        let tok = &text[span.clone()];
        if lang == Lang::Fr {
            // Split non-lexicalized French elisions (`l'homme` → `l'` + `homme`)
            if let Some((_pref, _rest)) = fr::split_elision(tok)
                && let Some((i, ch)) = tok
                    .char_indices()
                    .find(|&(_, c)| matches!(c, '\'' | '\u{2019}' | '\u{02BC}'))
            {
                let split_at = span.start + i + ch.len_utf8();
                if split_at < span.end {
                    out.push((span.start..split_at, is_sent_start));
                    out.push((split_at..span.end, false));
                    continue;
                }
            }
            // Split non-lexicalized French enclitics (`dit-il` → `dit` + `-il`, `parle-t-elle` → `parle` + `-t-elle`)
            let norm_lower = eu_morph::normalize_apostrophes(tok).to_lowercase();
            if let Some(stem) = fr::strip_enclitics(&norm_lower) {
                let stem_chars = stem.chars().count();
                if let Some((b_idx, _)) = tok.char_indices().nth(stem_chars) {
                    let split_at = span.start + b_idx;
                    if split_at > span.start && split_at < span.end {
                        out.push((span.start..split_at, is_sent_start));
                        continue;
                    }
                }
            }
        }
        out.push((span, is_sent_start));
    }
    out
}

const ID_CLOSED: &[&str] = &[
    "yang",
    "dan",
    "di",
    "ke",
    "dari",
    "untuk",
    "dengan",
    "pada",
    "dalam",
    "tidak",
    "ini",
    "itu",
    "adalah",
    "akan",
    "juga",
    "atau",
    "sudah",
    "saya",
    "aku",
    "kamu",
    "engkau",
    "anda",
    "dia",
    "ia",
    "beliau",
    "mereka",
    "kami",
    "kita",
    "kalian",
    "ada",
    "bisa",
    "dapat",
    "oleh",
    "sebagai",
    "karena",
    "tetapi",
    "tapi",
    "namun",
    "bahwa",
    "jika",
    "kalau",
    "bila",
    "ketika",
    "saat",
    "seperti",
    "lagi",
    "hanya",
    "saja",
    "masih",
    "belum",
    "pernah",
    "sedang",
    "telah",
    "harus",
    "mau",
    "ingin",
    "sangat",
    "lebih",
    "paling",
    "semua",
    "setiap",
    "beberapa",
    "para",
    "sang",
    "si",
    "pun",
    "apa",
    "siapa",
    "mana",
    "bagaimana",
    "mengapa",
    "kenapa",
    "berapa",
    "kapan",
    "lalu",
    "kemudian",
    "sebelum",
    "sesudah",
    "setelah",
    "hingga",
    "sampai",
    "tanpa",
    "tentang",
    "terhadap",
    "antara",
    "sambil",
    "selama",
    "agar",
    "supaya",
    "meskipun",
    "walaupun",
    "sehingga",
    "kecuali",
    "melainkan",
    "bukan",
    "jangan",
    "sendiri",
    "sini",
    "situ",
    "sana",
    "begitu",
    "begini",
    "demikian",
    "padahal",
    "sedangkan",
    "memang",
    "sebuah",
    "suatu",
    "tiap",
];

fn is_closed_word(lang: Lang, lower: &str) -> bool {
    match lang {
        Lang::En => EN_CLOSED.contains(&lower),
        Lang::De => DE_CLOSED.contains(&lower),
        Lang::Fr => FR_CLOSED.contains(&lower),
        Lang::Es => ES_CLOSED.contains(&lower),
        Lang::Id => ID_CLOSED.contains(&lower),
        _ => false,
    }
}

/// Heuristic fallback POS tagger when no UD-trained `.hpos.gz` model is loaded.
fn heuristic_tag(lang: Lang, tokens: &[(&str, bool)], idx: usize) -> Upos {
    let (tok, is_sent_start) = tokens[idx];
    let norm = eu_morph::normalize_apostrophes(tok);
    let lower = norm.to_lowercase();

    if tok.chars().all(|c| c.is_ascii_digit()) {
        return Upos::Num;
    }
    if is_closed_word(lang, &lower) {
        return match lower.as_str() {
            "the" | "a" | "an" | "der" | "die" | "das" | "den" | "dem" | "des" | "ein" | "eine"
            | "einen" | "einem" | "einer" | "le" | "la" | "les" | "l'" | "un" | "une" | "el"
            | "los" | "las" | "una" | "unos" | "unas" => Upos::Det,
            "and" | "or" | "but" | "und" | "oder" | "aber" | "denn" | "et" | "ou" | "mais"
            | "y" | "e" | "o" | "u" | "pero" | "sino" => Upos::Cconj,
            "because" | "although" | "while" | "if" | "weil" | "dass" | "daß" | "ob" | "wenn"
            | "obwohl" | "que" | "qu'" | "quand" | "lorsque" | "porque" | "aunque" | "mientras"
            | "cuando" => Upos::Sconj,
            "is" | "am" | "are" | "was" | "were" | "be" | "been" | "have" | "has" | "had"
            | "will" | "would" | "can" | "could" | "must" | "should" | "ist" | "sind" | "war"
            | "hat" | "haben" | "wird" | "werden" | "kann" | "muss" | "est" | "sont" | "était"
            | "fut" | "ai" | "avons" | "ont" | "avait" | "es" | "son" | "era" | "fue"
            | "fueron" | "está" | "están" | "estaba" | "he" | "ha" | "han" | "había" | "hay" => {
                Upos::Aux
            }
            _ => Upos::Adp,
        };
    }

    let starts_upper = tok.chars().next().is_some_and(char::is_uppercase);
    match lang {
        l if l.is_latin() && !l.is_de() => {
            if starts_upper && !is_sent_start && tok.chars().count() >= 2 {
                return Upos::Propn;
            }
        }
        Lang::De if starts_upper && !is_sent_start => {
            // Check for German name cues (`Herr Müller`, `sagte Kafka`)
            if idx > 0 {
                let prev = eu_morph::normalize_apostrophes(tokens[idx - 1].0).to_lowercase();
                if DE_NAME_CUES.contains(&prev.as_str()) {
                    return Upos::Propn;
                }
            }
            return Upos::Noun;
        }
        _ => {}
    }

    // Morphological suffix cues
    match lang {
        Lang::En => {
            if lower.ends_with("ing") || lower.ends_with("ed") {
                Upos::Verb
            } else if lower.ends_with("ly") && lower.len() >= 5 {
                Upos::Adv
            } else {
                Upos::Noun
            }
        }
        Lang::De => {
            if starts_upper && !is_sent_start {
                Upos::Noun
            } else if lower.ends_with("en")
                || lower.ends_with("te")
                || lower.ends_with("ten")
                || lower.ends_with("st")
                || lower.ends_with("t")
            {
                Upos::Verb
            } else {
                Upos::Adj
            }
        }
        Lang::Fr => {
            if lower.ends_with("ment") && lower.len() >= 6 {
                Upos::Adv
            } else if lower.ends_with("ait")
                || lower.ends_with("aient")
                || lower.ends_with("èrent")
                || lower.ends_with("irent")
                || lower.ends_with("ons")
                || lower.ends_with("ez")
                || lower.ends_with("er")
                || lower.ends_with("ir")
                || fr::deinflect(&lower)
                    .iter()
                    .any(|c| !c.fallback && c.trace.first().copied() == Some("irregular verb"))
            {
                Upos::Verb
            } else {
                Upos::Noun
            }
        }
        Lang::Es => {
            if lower.ends_with("mente") && lower.len() >= 7 {
                Upos::Adv
            } else if lower.ends_with("ando")
                || lower.ends_with("iendo")
                || lower.ends_with("aron")
                || lower.ends_with("ieron")
                || lower.ends_with("aba")
                || lower.ends_with("aban")
                || lower.ends_with("ían")
                || lower.ends_with("ar")
                || lower.ends_with("er")
                || lower.ends_with("ir")
                || es::deinflect(&lower)
                    .iter()
                    .any(|c| !c.fallback && c.trace.first().copied() == Some("irregular verb"))
            {
                Upos::Verb
            } else {
                Upos::Noun
            }
        }
        Lang::Id => {
            if lower.starts_with("me")
                || lower.starts_with("di")
                || lower.starts_with("ber")
                || lower.starts_with("ter")
            {
                Upos::Verb
            } else {
                Upos::Noun
            }
        }
        _ => Upos::X,
    }
}

/// Choose the canonical lemma for a single European token given its UPOS tag.
fn lemmatize_token(
    lang: Lang,
    surface: &str,
    upos: Upos,
    is_sent_start: bool,
    known_lemmas: Option<&FxHashSet<String>>,
) -> String {
    let norm = eu_morph::normalize_apostrophes(surface);
    let lower = norm.to_lowercase();
    if is_closed_word(lang, &lower) {
        return match (lang, lower.as_str()) {
            (Lang::En, "am" | "is" | "are" | "was" | "were" | "been" | "being") => "be".into(),
            (Lang::En, "has" | "had") => "have".into(),
            (Lang::En, "does" | "did") => "do".into(),
            (Lang::De, "bin" | "bist" | "ist" | "sind" | "seid" | "war" | "waren" | "wäre") => {
                "sein".into()
            }
            (Lang::De, "habe" | "hast" | "hat" | "hatte") => "haben".into(),
            (Lang::De, "wird" | "wurde" | "würde") => "werden".into(),
            (Lang::De, "kann" | "kannst" | "konnte") => "können".into(),
            (Lang::De, "muss" | "muß" | "musste") => "müssen".into(),
            (Lang::De, "will" | "wollte") => "wollen".into(),
            (Lang::De, "soll" | "sollte") => "sollen".into(),
            (Lang::De, "darf" | "durfte") => "dürfen".into(),
            (Lang::De, "mag" | "mochte") => "mögen".into(),
            (
                Lang::Fr,
                "suis" | "es" | "est" | "sommes" | "êtes" | "sont" | "était" | "étaient" | "fut"
                | "furent",
            ) => "être".into(),
            (
                Lang::Fr,
                "ai" | "as" | "a" | "avons" | "avez" | "ont" | "avait" | "avaient" | "eut"
                | "eurent",
            ) => "avoir".into(),
            (Lang::Fr, "l'") => "le".into(),
            (Lang::Fr, "d'") => "de".into(),
            (Lang::Fr, "j'") => "je".into(),
            (Lang::Fr, "n'") => "ne".into(),
            (Lang::Fr, "s'") => "se".into(),
            (Lang::Fr, "c'") => "ce".into(),
            (Lang::Fr, "m'") => "me".into(),
            (Lang::Fr, "t'") => "te".into(),
            (Lang::Fr, "qu'") => "que".into(),
            (
                Lang::Es,
                "soy" | "eres" | "sos" | "es" | "somos" | "sois" | "son" | "era" | "eras"
                | "éramos" | "eran" | "fui" | "fuiste" | "fue" | "fuimos" | "fueron",
            ) => "ser".into(),
            (
                Lang::Es,
                "estoy" | "estás" | "está" | "estamos" | "estáis" | "están" | "estaba" | "estaban"
                | "estuvo" | "estuvieron",
            ) => "estar".into(),
            (
                Lang::Es,
                "he" | "has" | "ha" | "hay" | "hemos" | "habéis" | "han" | "había" | "habían"
                | "hubo" | "hubieron",
            ) => "haber".into(),
            (Lang::Es, "del") => "de".into(),
            (Lang::Es, "al") => "a".into(),
            _ => lower,
        };
    }

    let cands = match lang {
        Lang::En => en::deinflect(&norm),
        Lang::De => de::deinflect(&norm),
        Lang::Fr => fr::deinflect(&norm),
        Lang::Es => es::deinflect(&norm),
        Lang::Id => {
            return id::canonical_lemma(&norm, upos.to_morph_mask());
        }
        _ => Vec::new(),
    };

    let want_mask = upos.to_morph_mask();
    let known_mask = if upos == Upos::Propn {
        eu_morph::pos::ANY
    } else {
        want_mask
    };

    // 1. If a known-lemma set is provided, prefer the highest-ranked non-fallback candidate matching POS & set.
    if let Some(known) = known_lemmas {
        for c in &cands {
            if !c.fallback && (c.pos_mask & known_mask) != 0 && known.contains(&c.text) {
                return c.text.clone();
            }
        }
    }

    // 2. Otherwise pick the best morphological deinflection matching UPOS:
    //    - If an irregular/strong paradigm matched (first candidate with non-empty trace & matching POS), prefer it!
    //      One that is no dictionary form (`abwartest` → `absein`) only wins when the form table
    //      doesn't know the word either.
    let listed = bundled_form_lemma(lang, &lower);
    let real = |w: &str| is_attested_lemma(lang, w);
    for c in &cands {
        if !c.fallback && !c.trace.is_empty() && (c.pos_mask & want_mask) != 0 {
            let is_strong = c.trace.iter().any(|t| {
                matches!(
                    *t,
                    "irregular verb"
                        | "prefixed irregular verb"
                        | "irregular plural"
                        | "strong verb"
                        | "prefixed strong verb"
                        | "past participle"
                        | "zu-infinitive"
                        | "contraction"
                        | "passé simple"
                        | "imp. subj."
                        | "irregular"
                )
            });
            if is_strong && (listed.is_none() || real(&c.text)) {
                return c.text.clone();
            }
        }
    }

    // 2b. Compact attested Kaikki/Lexique3 form-table supplement (`data/eu-forms.tsv.gz`, CC BY-SA 4.0):
    //     handles irregular plurals, German umlaut plurals (`Häuser`→`Haus`, `Bücher`→`Buch`),
    //     comparatives, and inflected French/German/English forms cleanly.
    if let Some(lem) = listed {
        let lem_is_cap = lem.chars().next().is_some_and(char::is_uppercase);
        let ok = if lang == Lang::De {
            // Only map a German noun to a capitalized noun lemma, and non-nouns to lowercase lemmas
            // (accepting either when the tagger fell back to `Propn`).
            upos == Upos::Propn
                || (upos == Upos::Noun && lem_is_cap)
                || (upos != Upos::Noun && !lem_is_cap)
        } else if lang == Lang::Fr && !matches!(upos, Upos::Verb | Upos::Aux) {
            // `eu-forms.tsv.gz` is POS-less; don't overwrite French nouns/conjunctions like
            // `chapitre`→`chapitrer`, `puis`→`pouvoir`, `lit`→`lire`, `chambre`→`chambrer`
            // with verb infinitives when the token is not tagged as a verb (still allow
            // noun plurals like `cahiers`→`cahier` where `lower` starts with `lem`).
            // A form that is no word of its own (`envoya`) is the verb whatever its tag.
            let looks_like_verb_remap = (lem.ends_with("er")
                || lem.ends_with("ir")
                || lem.ends_with("re")
                || lem.ends_with("oir"))
                && !lower.starts_with(lem)
                && real(&lower);
            !looks_like_verb_remap
        } else {
            true
        };
        if ok {
            return lem.to_owned();
        }
    }

    // 3. For German, preserve noun capitalization (`Haus`) while lowercasing sentence-initial non-nouns.
    if lang == Lang::De {
        let starts_upper = norm.chars().next().is_some_and(char::is_uppercase);
        // Regular endings are not in the form table: `Straßen`, `neuen`, `Gläsern`.
        let noun = upos == Upos::Noun;
        if (noun || matches!(upos, Upos::Adj | Upos::Verb))
            && !real(if noun { &norm } else { &lower })
        {
            let stems = || {
                cands.iter().filter(|c| {
                    !c.fallback
                        && !c.trace.is_empty()
                        && (c.pos_mask & want_mask) != 0
                        && c.text.starts_with(char::is_uppercase) == noun
                })
            };
            // The lists write Swiss `Strasse`; of `Straße` and `Straß` the
            // longer one is the form's.
            let found = stems().find(|c| real(&c.text)).or_else(|| {
                stems()
                    .filter(|c| upos != Upos::Verb && real(&c.text.replace('ß', "ss")))
                    .max_by_key(|c| c.text.len())
            });
            if let Some(c) = found {
                return c.text.clone();
            }
        }
        if (upos == Upos::Noun || (upos == Upos::Propn && !is_sent_start)) && starts_upper {
            return norm;
        }
        if is_sent_start && upos != Upos::Noun {
            return lower;
        }
        return if upos == Upos::Noun { norm } else { lower };
    }

    // 4. For English/French/Spanish verbs & regular inflections, pick the first clean verb stem if clearly inflected.
    if matches!(upos, Upos::Verb | Upos::Aux) {
        let verb = |c: &&eu_morph::Candidate| {
            !c.fallback && !c.trace.is_empty() && (c.pos_mask & eu_morph::pos::VERB) != 0
        };
        let mut verbs = cands.iter().filter(verb);
        if let Some(c) = verbs
            .clone()
            .find(|c| real(&c.text))
            .or_else(|| verbs.next())
        {
            return c.text.clone();
        }
    }

    // 4b. Spanish accented enclitic verb forms (`diciéndoselo`, `hablándome`, `decírselo`,
    //     `dímelo`, `vámonos`) are often OOV to the UD perceptron tagger and tagged as NOUN/ADJ
    //     due to `-o`/`-a` clitic endings; resolve them to their bare verb infinitive when the
    //     surface itself is not a standalone CEFR headword.
    if lang == Lang::Es
        && lower
            .chars()
            .any(|c| matches!(c, 'á' | 'é' | 'í' | 'ó' | 'ú'))
        && hanstat_reading_core::vocab::word_level(
            hanstat_reading_core::vocab::Curriculum::CefrEs,
            &lower,
        )
        .is_none()
    {
        for c in &cands {
            if !c.fallback
                && (c.pos_mask & eu_morph::pos::VERB) != 0
                && c.trace.first() == Some(&"enclitic")
                && !c.text.ends_with("se")
                && matches!(
                    c.trace.get(1).copied(),
                    None | Some(
                        "irregular verb" | "prefixed irregular verb" | "gerund" | "imperative"
                    )
                )
            {
                return c.text.clone();
            }
        }
    }

    lower
}

/// Whether the letter at `span` is an initial or part of an abbreviation
/// written with points (`J. K. Rowling`, `K.H.`, `U.S.`), and no word.
fn is_initial(text: &str, span: &Range<usize>) -> bool {
    let one_capital = |s: &str| {
        let mut chars = s.chars();
        chars.next().is_some_and(char::is_uppercase) && chars.next().is_none()
    };
    let token = &text[span.clone()];
    if !one_capital(token) {
        return false;
    }
    let (before, after) = (&text[..span.start], &text[span.end..]);
    let pointed_before = before
        .trim_end_matches(' ')
        .strip_suffix('.')
        .is_some_and(|s| {
            let word = s
                .rsplit(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or_default();
            one_capital(word)
        });
    let Some(rest) = after.strip_prefix('.') else {
        // The last letter of `K.H` without its point.
        return pointed_before && before.ends_with('.');
    };
    let next = rest.trim_start_matches(' ');
    let pointed_after =
        next.chars().next().is_some_and(char::is_uppercase) && next.chars().nth(1) == Some('.');
    // "So am I." ends with a word.
    let is_word = matches!(token, "A" | "E" | "I" | "O" | "U" | "Y" | "À" | "Ó" | "Ô");
    pointed_before || pointed_after || !is_word
}

/// Analyze a single paragraph into lemmatized [`EuropeanToken`]s (with German
/// separable verbs merged into single 2-span tokens!).
pub fn analyze_paragraph(
    lang: Lang,
    text: &str,
    forced_names: &FxHashSet<String>,
    known_lemmas: Option<&FxHashSet<String>>,
) -> Vec<EuropeanToken> {
    let tok_spans = tokenize_european(lang, text);
    if tok_spans.is_empty() {
        return Vec::new();
    }

    // Tag via custom override or bundled UD `.hpos.gz` model if available, else heuristic tagger.
    let tags: Vec<Upos> = {
        let override_tags = POS_MODELS
            .get()
            .and_then(|lock| lock.read().ok())
            .and_then(|g| {
                g[lang]
                    .as_ref()
                    .map(|m| tag_with_punct(m, text, &tok_spans))
            });
        match override_tags
            .or_else(|| bundled_pos_model(lang).map(|m| tag_with_punct(m, text, &tok_spans)))
        {
            Some(t) => t,
            None => {
                let pairs: Vec<(&str, bool)> = tok_spans
                    .iter()
                    .map(|(r, ss)| (&text[r.clone()], *ss))
                    .collect();
                (0..pairs.len())
                    .map(|i| heuristic_tag(lang, &pairs, i))
                    .collect()
            }
        }
    };

    // German separable verb pairing (`ruft … an` → single `anrufen` with 2 spans!)
    let mut skip_spans: FxHashSet<usize> = FxHashSet::default();
    let mut merged_at: FxHashMap<usize, de_split::SeparableVerbMatch> = FxHashMap::default();
    if lang == Lang::De {
        let core_sep = core_de_separable_set();
        let sep_matches = de_split::find_separable_verbs(text, |w| {
            core_sep.contains(w) || known_lemmas.is_some_and(|k| k.contains(w))
        });
        for m in sep_matches {
            let vi = tok_spans
                .iter()
                .position(|(r, _)| r.start == m.verb_span.start && r.end == m.verb_span.end);
            let pi = tok_spans.iter().position(|(r, _)| {
                r.start == m.particle_span.start && r.end == m.particle_span.end
            });
            if let (Some(vi), Some(pi)) = (vi, pi)
                && !skip_spans.contains(&vi)
                && !skip_spans.contains(&pi)
            {
                let keep = vi.min(pi);
                let drop = vi.max(pi);
                skip_spans.insert(drop);
                merged_at.insert(keep, m);
            }
        }
    }

    let mut out = Vec::with_capacity(tok_spans.len());
    for (i, (span, is_sent_start)) in tok_spans.into_iter().enumerate() {
        if skip_spans.contains(&i) {
            continue;
        }
        if let Some(m) = merged_at.remove(&i) {
            let mut spans = vec![m.verb_span.clone(), m.particle_span.clone()];
            spans.sort_by_key(|r| r.start);
            let surf = format!(
                "{} … {}",
                &text[m.verb_span.clone()],
                &text[m.particle_span.clone()]
            );
            out.push(EuropeanToken {
                spans,
                lemma: m.lemma,
                surface: surf,
                upos: Upos::Verb,
                is_proper_name: false,
                is_function_word: false,
            });
            continue;
        }

        if is_initial(text, &span) {
            continue;
        }
        let surf = &text[span.clone()];
        let upos = tags[i];
        let is_forced_name =
            forced_names.contains(surf) || forced_names.contains(&surf.to_lowercase());
        let lemma = if is_forced_name {
            eu_morph::normalize_apostrophes(surf)
        } else {
            lemmatize_token(lang, surf, upos, is_sent_start, known_lemmas)
        };
        let is_func = upos.is_closed_class() || is_closed_word(lang, &lemma.to_lowercase());
        out.push(EuropeanToken {
            spans: vec![span],
            lemma,
            surface: surf.to_owned(),
            upos: if is_forced_name { Upos::Propn } else { upos },
            is_proper_name: is_forced_name,
            is_function_word: is_func,
        });
    }

    out
}

/// Discover recurring proper names across a European book (≥ 3 occurrences).
///
/// - English / French: mid-sentence capitalized tokens & multi-word capitalized
///   runs (`Sherlock Holmes`, `Jean Valjean`) that do not appear lowercased as
///   common words in the book.
/// - German (where all nouns are capitalized!): requires title/reporting-verb
///   cues (`Herr/Frau/Dr./König/sagte/fragte X`) OR `Vorname Nachname` pairs AND
///   rejects known German compound nouns via `de_compound::split_compound`.
pub fn discover_european_names(book: &Book, known_common: &FxHashSet<String>) -> Vec<String> {
    let mut mid_cap_counts: FxHashMap<String, u32> = FxHashMap::default();
    let mut lower_seen: FxHashSet<String> = FxHashSet::default();
    let mut multi_cap_counts: FxHashMap<String, u32> = FxHashMap::default();
    let mut de_cued_counts: FxHashMap<String, u32> = FxHashMap::default();
    let mut id_cued_counts: FxHashMap<String, u32> = FxHashMap::default();

    for sec in &book.sections {
        for para in &sec.paragraphs {
            let toks = tokenize_european(book.lang, para);
            let mut i = 0;
            while i < toks.len() {
                let (ref r, is_ss) = toks[i];
                let w = &para[r.clone()];
                let wl = eu_morph::normalize_apostrophes(w).to_lowercase();
                let starts_upper = w.chars().next().is_some_and(char::is_uppercase);
                if !starts_upper {
                    lower_seen.insert(wl.clone());
                } else if !is_ss && w.chars().count() >= 2 && !is_closed_word(book.lang, &wl) {
                    *mid_cap_counts.entry(w.to_owned()).or_default() += 1;
                    // Multi-word capitalized run (`Sherlock Holmes`, `Jean Valjean`, `Gregor Samsa`)
                    if i + 1 < toks.len() && !toks[i + 1].1 {
                        let w2 = &para[toks[i + 1].0.clone()];
                        let between = &para[r.end..toks[i + 1].0.start];
                        if between.trim().is_empty()
                            && w2.chars().next().is_some_and(char::is_uppercase)
                            && w2.chars().count() >= 2
                            && !is_closed_word(
                                book.lang,
                                &eu_morph::normalize_apostrophes(w2).to_lowercase(),
                            )
                        {
                            let pair = format!("{w} {w2}");
                            *multi_cap_counts.entry(pair).or_default() += 1;
                        }
                    }
                    // German title/reporting-verb context cue
                    if book.lang == Lang::De && i > 0 {
                        let prev = eu_morph::normalize_apostrophes(&para[toks[i - 1].0.clone()])
                            .to_lowercase();
                        if DE_NAME_CUES.contains(&prev.as_str()) {
                            *de_cued_counts.entry(w.to_owned()).or_default() += 1;
                        }
                    }
                    // Indonesian title/honorific cue (`Pak Budi`, `Bu Sari`, `si Kancil`, `sang Raja`)
                    if book.lang == Lang::Id && i > 0 {
                        let prev = eu_morph::normalize_apostrophes(&para[toks[i - 1].0.clone()])
                            .to_lowercase();
                        if id::NAME_CUES.contains(&prev.as_str()) {
                            *id_cued_counts.entry(w.to_owned()).or_default() += 1;
                        }
                    }
                }
                i += 1;
            }
        }
    }

    let mut names: Vec<(String, u32)> = Vec::new();
    for (pair, count) in multi_cap_counts {
        if count >= 3 {
            names.push((pair, count));
        }
    }
    if book.lang == Lang::De {
        for (name, count) in de_cued_counts {
            let total = mid_cap_counts.get(&name).copied().unwrap_or(count);
            if total >= 3
                && !known_common.contains(&name)
                && de_compound::split_compound(&name, |p| known_common.contains(p)).is_none()
            {
                names.push((name, total));
            }
        }
    } else {
        for (name, count) in &mid_cap_counts {
            let lower = name.to_lowercase();
            if *count >= 3
                && !lower_seen.contains(&lower)
                && !known_common.contains(&lower)
                && !is_closed_word(book.lang, &lower)
            {
                names.push((name.clone(), *count));
            }
        }
        if book.lang == Lang::Id {
            for (name, count) in id_cued_counts {
                let total = mid_cap_counts.get(&name).copied().unwrap_or(count);
                if (count >= 2 || total >= 3) && !names.iter().any(|(n, _)| n == &name) {
                    names.push((name, total));
                }
            }
        }
    }
    names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    names.into_iter().map(|(n, _)| n).collect()
}

/// What the analysis takes for names: the user's, the ones found in the book
/// (`auto_names`) and their parts.
pub fn forced_names(lang: Lang, user_words: &[String], auto_names: &[String]) -> FxHashSet<String> {
    let mut names: FxHashSet<String> = user_words.iter().cloned().collect();
    for n in auto_names {
        names.insert(n.clone());
        for part in n.split_whitespace() {
            if part.chars().count() >= 2 && !is_closed_word(lang, &part.to_lowercase()) {
                names.insert(part.to_owned());
            }
        }
    }
    names
}

/// Analyze an English, German, or French book in parallel, returning per-section
/// [`SectionStats`] and auto-discovered proper names.
#[allow(clippy::type_complexity)]
pub fn analyze_european(
    book: &Book,
    user_words: &[String],
    known_words: &[String],
    progress: &(dyn Fn(usize, usize) + Sync),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Option<(Vec<SectionStats>, Vec<String>)>, String> {
    let known_set: FxHashSet<String> = known_words
        .iter()
        .map(|w| {
            if book.lang == Lang::De {
                w.clone()
            } else {
                w.to_lowercase()
            }
        })
        .collect();
    let auto_names = discover_european_names(book, &known_set);
    let forced_names = forced_names(book.lang, user_words, &auto_names);

    let total: usize = book.sections.iter().map(|s| s.paragraphs.len()).sum();
    let done = std::sync::atomic::AtomicUsize::new(0);

    let sections: Result<Vec<SectionStats>, ()> = book
        .sections
        .par_iter()
        .map(|sec| {
            if cancelled() {
                return Err(());
            }
            let mut st = SectionStats::default();
            for para in &sec.paragraphs {
                if cancelled() {
                    return Err(());
                }
                let norm = chars::normalize(para, &mut st.norm);
                st.paragraphs += 1;
                for c in norm.chars() {
                    // The first class is for what the language counts: words here.
                    let cls = match chars::classify(c) {
                        Class::Han => Class::Letter,
                        cls => cls,
                    };
                    st.class_counts[class_index(cls)] += 1;
                    if matches!(cls, Class::Digit) {
                        st.numbers += 1;
                    }
                }
                st.class_counts[0] +=
                    hanstat_reading_core::tree::count_units(book.lang, &norm) as u64;
                let chars_vec: Vec<char> = norm.chars().collect();
                let sents = hanstat_reading_core::tts_split::split_sentences_chars_for_lang(
                    &chars_vec, book.lang,
                );
                st.sentences += sents.len().max(usize::from(!norm.trim().is_empty())) as u64;

                let toks = analyze_paragraph(book.lang, &norm, &forced_names, Some(&known_set));
                for tok in toks {
                    if !tok.surface.chars().any(char::is_alphabetic) {
                        continue;
                    }
                    if tok.is_proper_name {
                        *st.proper_names.entry(tok.lemma).or_default() += 1;
                        continue;
                    }
                    if tok.is_function_word {
                        *st.grammar.entry(tok.lemma.clone()).or_default() += 1;
                    }
                    // Running-word coverage includes all alphabetic lexical words (including
                    // spelled-out numbers; excluding explicit/discovered book names).
                    *st.words.entry(tok.lemma).or_default() += 1;
                }
                let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if d.is_multiple_of(64) || d == total {
                    progress(d, total);
                }
            }
            Ok(st)
        })
        .collect();

    match sections {
        Ok(stats) => {
            progress(total, total);
            Ok(Some((stats, auto_names)))
        }
        Err(()) => Ok(None),
    }
}

/// Fast language-specific readability scores for Book Overview & CLI (E5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadabilityMetrics {
    pub lang: Option<Lang>,
    pub words: u64,
    pub sentences: u64,
    pub avg_sentence_len: f64,
    pub avg_syllables_per_word: f64,
    /// LIX (universal European readability index: <30 very easy, 30–40 easy, 40–50 medium, 50–60 hard, >60 very hard).
    pub lix: f64,
    /// Primary language-specific formula name & score:
    /// - EN: `"Flesch–Kincaid Grade"`
    /// - DE: `"Flesch–Amstad"`
    /// - FR: `"Kandel–Moles"`
    pub primary_name: &'static str,
    pub primary_score: f64,
    /// Secondary formula name & score:
    /// - EN: `"Flesch Reading Ease"`
    /// - DE: `"Wiener Sachtextformel (WSTF 1)"`
    /// - FR: `"LIX"`
    pub secondary_name: &'static str,
    pub secondary_score: f64,
}

/// Compute E5 readability scores across a European book (or text slice).
pub fn compute_readability(lang: Lang, paragraphs: &[&str]) -> ReadabilityMetrics {
    let mut words = 0u64;
    let mut units = 0u64; // words as the report counts them, numbers too
    let mut sentences = 0u64;
    let mut syllables = 0u64;
    let mut long_words_gt6 = 0u64; // > 6 letters (for LIX & WSTF IW)
    let mut words_3plus_syl = 0u64; // >= 3 syllables (WSTF MS)
    let mut words_1_syl = 0u64; // == 1 syllable (WSTF ES)

    for &para in paragraphs {
        if para.trim().is_empty() {
            continue;
        }
        let chars_vec: Vec<char> = para.chars().collect();
        let sents =
            hanstat_reading_core::tts_split::split_sentences_chars_for_lang(&chars_vec, lang);
        sentences += sents.len().max(1) as u64;
        units += hanstat_reading_core::tree::count_units(lang, para) as u64;
        for (span, _) in tokenize_european(lang, para) {
            let w = &para[span];
            let letters = w.chars().filter(|c| c.is_alphabetic()).count();
            if letters == 0 {
                continue;
            }
            words += 1;
            let syl = count_syllables(lang, w) as u64;
            syllables += syl;
            if letters > 6 {
                long_words_gt6 += 1;
            }
            if syl >= 3 {
                words_3plus_syl += 1;
            } else if syl == 1 {
                words_1_syl += 1;
            }
        }
    }

    if words == 0 {
        return ReadabilityMetrics {
            lang: Some(lang),
            ..Default::default()
        };
    }

    let s = sentences.max(1) as f64;
    let w = words as f64;
    let asl = units.max(words) as f64 / s;
    let asw = syllables as f64 / w;
    let lix = asl + (long_words_gt6 as f64 * 100.0) / w;

    let (primary_name, primary_score, secondary_name, secondary_score) = match lang {
        Lang::En => {
            let fk_grade = 0.39 * asl + 11.8 * asw - 15.59;
            let fre = 206.835 - 1.015 * asl - 84.6 * asw;
            ("Flesch–Kincaid Grade", fk_grade, "Flesch Reading Ease", fre)
        }
        Lang::De => {
            // Amstad (1978): 180 - ASL - 58.5 * ASW
            let amstad = 180.0 - asl - 58.5 * asw;
            // Wiener Sachtextformel 1 (Bamberger & Vanecek 1984):
            // 0.1935 * MS + 0.1672 * SL + 0.1297 * IW - 0.0327 * ES - 0.875
            let ms = (words_3plus_syl as f64 * 100.0) / w;
            let iw = (long_words_gt6 as f64 * 100.0) / w;
            let es = (words_1_syl as f64 * 100.0) / w;
            let wstf1 = 0.1935 * ms + 0.1672 * asl + 0.1297 * iw - 0.0327 * es - 0.875;
            ("Flesch–Amstad", amstad, "Wiener Sachtextformel", wstf1)
        }
        Lang::Fr => {
            // Kandel & Moles (1958): 207 - 1.015 * ASL - 73.6 * ASW
            let km = 207.0 - 1.015 * asl - 73.6 * asw;
            ("Kandel–Moles", km, "LIX", lix)
        }
        Lang::Es => {
            // Fernández-Huerta (1959): 206.84 - 60 * ASW - 1.02 * ASL
            let fh = 206.84 - 60.0 * asw - 1.02 * asl;
            // Szigriszt-Pazos / INFLESZ (1993): 206.835 - 62.3 * ASW - ASL
            let sp = 206.835 - 62.3 * asw - asl;
            ("Fernández-Huerta", fh, "Szigriszt-Pazos (INFLESZ)", sp)
        }
        Lang::Id => ("LIX", lix, "", 0.0),
        _ => ("LIX", lix, "", 0.0),
    };

    ReadabilityMetrics {
        lang: Some(lang),
        words,
        sentences,
        avg_sentence_len: asl,
        avg_syllables_per_word: asw,
        lix,
        primary_name,
        primary_score,
        secondary_name,
        secondary_score,
    }
}

/// Convenience wrapper over a [`Book`]'s included sections.
pub fn book_readability(book: &Book) -> ReadabilityMetrics {
    let paras: Vec<&str> = book
        .sections
        .iter()
        .filter(|s| s.default_included())
        .flat_map(|s| s.paragraphs.iter().map(String::as_str))
        .collect();
    compute_readability(book.lang, &paras)
}

/// Extract European vocabulary keys from one cleaned Anki field, shared between
/// desktop (`src/anki.rs`) and Android (`crates/android-reader/src/vocab.rs`).
///
/// - 1–4 word entries are preserved as normalized words/phrases (stripping
///   leading articles/particles via `normalize_european_list_entry` and folding
///   UK↔US spelling variants for English).
/// - Longer fields (>4 words) are treated as sentences and lemmatized via
///   [`analyze_paragraph`], skipping detected proper names.
///
/// Returns `(keys, is_sentence)`.
pub fn anki_field_keys(lang: Lang, text: &str) -> (Vec<String>, bool) {
    if !lang.is_latin() {
        return (Vec::new(), false);
    }
    let trimmed = text.trim();
    // A field in another script holds none of this language's words.
    if trimmed.chars().any(|c| {
        use hanstat_reading_core::chars::{is_han, is_hangul_syllable, is_kana};
        is_han(c) || is_kana(c) || is_hangul_syllable(c)
    }) || !trimmed.chars().any(char::is_alphabetic)
    {
        return (Vec::new(), false);
    }
    let word_count = trimmed.split_whitespace().count();
    let mut out = Vec::new();
    if word_count > 0 && word_count <= 4 {
        let key = hanstat_reading_core::vocab::normalize_european_list_entry(lang, trimmed);
        if !key.is_empty() {
            out.push(key.clone());
            if lang == Lang::En {
                let folded = hanstat_reading_core::en::canonical_spelling_key(&key);
                if folded != key {
                    out.push(folded);
                }
            } else if lang == Lang::Id {
                for eq in id::credit_equivalents(&key) {
                    if !out.contains(&eq) {
                        out.push(eq);
                    }
                }
            }
        }
        (out, false)
    } else if word_count > 4 {
        let forced = FxHashSet::default();
        let toks = analyze_paragraph(lang, trimmed, &forced, None);
        if toks.is_empty() {
            return (out, false);
        }
        for tok in toks {
            if !tok.is_proper_name {
                out.push(tok.lemma.clone());
                if lang == Lang::En {
                    let folded = hanstat_reading_core::en::canonical_spelling_key(&tok.lemma);
                    if folded != tok.lemma {
                        out.push(folded);
                    }
                } else if lang == Lang::Id {
                    for eq in id::credit_equivalents(&tok.lemma) {
                        if !out.contains(&eq) {
                            out.push(eq);
                        }
                    }
                }
            }
        }
        (out, true)
    } else {
        (out, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_and_pointed_abbreviations_are_no_words() {
        let words = |lang, text: &str| -> Vec<String> {
            analyze_paragraph(lang, text, &Default::default(), None)
                .into_iter()
                .map(|t| t.surface)
                .collect()
        };
        assert_eq!(
            words(
                Lang::Id,
                "Pesantren K.H. Hasyim dan Dr. Sutomo, S.H. datang."
            ),
            ["Pesantren", "Hasyim", "dan", "Dr", "Sutomo", "datang"]
        );
        assert_eq!(
            words(Lang::En, "J. K. Rowling left the U.S. So did I."),
            ["Rowling", "left", "the", "So", "did", "I"]
        );
        assert_eq!(
            words(Lang::Es, "Uno u otro. Y tú."),
            ["Uno", "u", "otro", "Y", "tú"]
        );
    }

    #[test]
    fn latin_books_are_counted_in_words() {
        let book = Book {
            title: None,
            format: "txt",
            lang: Lang::Id,
            locale: None,
            cover: None,
            sections: vec![Section {
                label: String::new(),
                href: None,
                kind: SectionKind::Body,
                paragraphs: vec!["Anak itu membaca buku 漢.".into()],
            }],
            notes: Vec::new(),
        };
        let (sections, _) = analyze_european(&book, &[], &[], &|_, _| {}, &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(sections[0].class_counts[0], 5);
        assert!(sections[0].han.is_empty());
    }
    use hanstat_reading_core::extract::{Section, SectionKind};

    #[test]
    fn anki_field_keys_handles_phrases_uk_us_and_sentences() {
        let (uk, is_sent) = anki_field_keys(Lang::En, "colour");
        assert!(!is_sent);
        assert!(uk.contains(&"colour".to_owned()));
        assert!(uk.contains(&"color".to_owned()));

        let (phrase, is_sent) = anki_field_keys(Lang::En, "give up");
        assert!(!is_sent);
        assert_eq!(phrase, vec!["give up".to_owned()]);

        let (sent, is_sent) = anki_field_keys(
            Lang::En,
            "Yesterday Elizabeth walked quickly through the colourful gardens.",
        );
        assert!(is_sent);
        assert!(
            sent.contains(&"walk".to_owned()),
            "expected lemma walk in {sent:?}"
        );
        assert!(
            sent.contains(&"garden".to_owned()),
            "expected lemma garden in {sent:?}"
        );
        assert!(
            !sent.contains(&"Elizabeth".to_owned()),
            "proper name must be skipped: {sent:?}"
        );
    }

    #[test]
    fn german_analysis_merges_separable_verbs_and_preserves_noun_case() {
        let forced = FxHashSet::default();
        let toks = analyze_paragraph(
            Lang::De,
            "Er ruft seine Mutter am Abend an. Der Weg ist weit und alles ist weg.",
            &forced,
            None,
        );
        let lemmas: Vec<&str> = toks.iter().map(|t| t.lemma.as_str()).collect();
        assert!(
            lemmas.contains(&"anrufen"),
            "expected anrufen in {lemmas:?}"
        );
        assert!(!lemmas.contains(&"rufen"), "ruft must merge into anrufen");
        // Verify 2 spans emitted for `ruft … an`
        let anrufen = toks.iter().find(|t| t.lemma == "anrufen").unwrap();
        assert_eq!(anrufen.spans.len(), 2);
        // Capitalized German noun `Weg` stays distinct from lowercase `weg`!
        assert!(
            lemmas.contains(&"Weg"),
            "expected capitalized Weg in {lemmas:?}"
        );
        assert!(
            lemmas.contains(&"weg"),
            "expected lowercase weg in {lemmas:?}"
        );
    }

    #[test]
    fn french_elisions_enclitics_and_passe_simple_lemmatize() {
        let forced = FxHashSet::default();
        let toks = analyze_paragraph(
            Lang::Fr,
            "« Bonjour ! » dit-il à l’homme. Ils parlèrent longtemps et il fut heureux.",
            &forced,
            None,
        );
        let lemmas: Vec<&str> = toks.iter().map(|t| t.lemma.as_str()).collect();
        assert!(lemmas.contains(&"dire"), "expected dire in {lemmas:?}");
        assert!(lemmas.contains(&"homme"), "expected homme in {lemmas:?}");
        assert!(lemmas.contains(&"parler"), "expected parler in {lemmas:?}");
        assert!(lemmas.contains(&"être"), "expected être in {lemmas:?}");
    }

    #[test]
    fn german_name_discovery_finds_characters_and_rejects_compounds() {
        let book = Book {
            title: Some("Test".into()),
            format: "txt",
            lang: Lang::De,
            locale: Some("de-DE".into()),
            notes: Vec::new(),
            cover: None,
            sections: vec![Section {
                label: "Kapitel 1".into(),
                href: None,
                kind: SectionKind::Body,
                paragraphs: vec![
                    "Herr Samsa trat ein. Der Krankenhausaufenthalt war lang.".into(),
                    "Dann sagte Samsa etwas über den Krankenhausaufenthalt.".into(),
                    "Später fragte Samsa nach dem Krankenhausaufenthalt.".into(),
                ],
            }],
        };
        let mut common = FxHashSet::default();
        common.insert("Krankenhaus".into());
        common.insert("Aufenthalt".into());
        let names = discover_european_names(&book, &common);
        assert!(
            names.contains(&"Samsa".to_owned()),
            "expected Samsa in {names:?}"
        );
        assert!(
            !names.contains(&"Krankenhausaufenthalt".to_owned()),
            "compound noun must NOT be classified as a character name: {names:?}"
        );
    }

    #[test]
    fn readability_orders_easy_below_literary_in_en_de_fr() {
        let en_easy = compute_readability(
            Lang::En,
            &["The cat sat on the mat. The dog ran fast. It was a good day."],
        );
        let en_hard = compute_readability(
            Lang::En,
            &[
                "Nevertheless, the extraordinary philosophical ramifications of contemporary epistemological investigations remain fundamentally incomprehensible without substantial interdisciplinary deliberation.",
            ],
        );
        assert!(en_easy.primary_score < en_hard.primary_score);
        assert!(en_easy.lix < en_hard.lix);

        let de_easy = compute_readability(
            Lang::De,
            &["Der Hund lief im Hof. Das Kind sah ihn an. Es war warm."],
        );
        let de_hard = compute_readability(
            Lang::De,
            &[
                "Ungeachtet der außerordentlichen verfassungsrechtlichen Schwierigkeiten erforderte die zwischenstaatliche Verhandlungsführung eine bemerkenswerte Zurückhaltung.",
            ],
        );
        // Amstad is higher for easier text; WSTF 1 & LIX are higher for harder text.
        assert!(de_easy.primary_score > de_hard.primary_score);
        assert!(de_easy.secondary_score < de_hard.secondary_score);
        assert!(de_easy.lix < de_hard.lix);

        let fr_easy = compute_readability(
            Lang::Fr,
            &["Le chat dort sur le lit. Le soleil brille. Il fait beau."],
        );
        let fr_hard = compute_readability(
            Lang::Fr,
            &[
                "Nonobstant les considérations philosophiques particulièrement complexes, l’interprétation méthodologique demeure extraordinairement délicate.",
            ],
        );
        // Kandel-Moles is higher for easier text; LIX is higher for harder text.
        assert!(fr_easy.primary_score > fr_hard.primary_score);
        assert!(fr_easy.lix < fr_hard.lix);

        let es_easy = compute_readability(
            Lang::Es,
            &["El gato duerme en la cama. El sol brilla hoy. Es un buen día."],
        );
        let es_hard = compute_readability(
            Lang::Es,
            &[
                "No obstante las extraordinarias consideraciones epistemológicas contemporáneas, la interpretación metodológica interdisciplinaria resulta fundamentalmente incomprensible.",
            ],
        );
        // Fernández-Huerta & Szigriszt-Pazos are higher for easier text; LIX is higher for harder text.
        assert!(es_easy.primary_score > es_hard.primary_score);
        assert!(es_easy.secondary_score > es_hard.secondary_score);
        assert!(es_easy.lix < es_hard.lix);
    }

    #[test]
    fn hpos_binary_round_trip_loads_and_tags() {
        let buckets: u32 = 16;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"HPOS");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&buckets.to_le_bytes());
        // Bias every bucket slightly toward VERB (index 2).
        for _ in 0..buckets {
            for t in 0..Upos::COUNT {
                bytes.push(if t == Upos::Verb as usize { 10u8 } else { 0u8 });
            }
        }
        let model = PosModel::from_bytes(&bytes).expect("valid HPOS");
        let tags = model.tag(&["She", "ran", "fast"]);
        assert_eq!(tags, vec![Upos::Verb, Upos::Verb, Upos::Verb]);
    }

    #[test]
    fn bundled_ud_pos_models_load_and_disambiguate_en_de_fr() {
        let en = bundled_pos_model(Lang::En).expect("bundled EN POS model");
        let en_tags = en.tag(&["I", "saw", "the", "saw", "on", "the", "table", "."]);
        assert_eq!(
            en_tags[1],
            Upos::Verb,
            "first 'saw' should be VERB: {en_tags:?}"
        );
        assert_eq!(
            en_tags[3],
            Upos::Noun,
            "second 'saw' should be NOUN: {en_tags:?}"
        );

        let de = bundled_pos_model(Lang::De).expect("bundled DE POS model");
        let de_tags = de.tag(&[
            "Das", "Essen", "ist", "gut", ",", "sie", "essen", "schnell", ".",
        ]);
        assert_eq!(
            de_tags[1],
            Upos::Noun,
            "'Essen' should be NOUN: {de_tags:?}"
        );
        assert_eq!(
            de_tags[6],
            Upos::Verb,
            "'essen' should be VERB: {de_tags:?}"
        );

        let fr = bundled_pos_model(Lang::Fr).expect("bundled FR POS model");
        let fr_tags = fr.tag(&["Le", "chat", "mange", "la", "souris", "."]);
        assert_eq!(fr_tags[1], Upos::Noun, "'chat' should be NOUN: {fr_tags:?}");
        assert_eq!(
            fr_tags[2],
            Upos::Verb,
            "'mange' should be VERB: {fr_tags:?}"
        );

        let es = bundled_pos_model(Lang::Es).expect("bundled ES POS model");
        let es_tags = es.tag(&["El", "vino", "bueno", "vino", "ayer", "."]);
        assert_eq!(
            es_tags[1],
            Upos::Noun,
            "first 'vino' should be NOUN: {es_tags:?}"
        );
        assert_eq!(
            es_tags[3],
            Upos::Verb,
            "second 'vino' should be VERB: {es_tags:?}"
        );
    }

    #[test]
    #[ignore = "runs against external public-domain EN/DE/FR books in HANSTAT_EU_TEST_BOOKS"]
    fn audit_real_european_books_typography_analysis_and_readability() {
        use hanstat_reading_core::extract::{EncodingChoice, load};
        use hanstat_reading_core::typeset::{self, Cell, HyphenationMode, LatinOpts, Opts};
        use std::time::Instant;

        let dir_str = std::env::var("HANSTAT_EU_TEST_BOOKS")
            .expect("set HANSTAT_EU_TEST_BOOKS to scratch/eu_data/books");
        let dir = Path::new(&dir_str);
        let entries: Vec<_> = std::fs::read_dir(dir)
            .expect("read books dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    e.eq_ignore_ascii_case("epub") || e.eq_ignore_ascii_case("txt")
                })
            })
            .collect();
        assert!(!entries.is_empty(), "no books found in {}", dir.display());

        let mut total_words = 0usize;
        let mut total_analysis_secs = 0.0f64;

        for path in entries {
            let book = load(&path, EncodingChoice::Auto)
                .unwrap_or_else(|e| panic!("extract {}: {e}", path.display()));
            assert!(
                book.lang.is_latin(),
                "expected Latin lang for {}, got {:?}",
                path.display(),
                book.lang
            );

            // 1. E3 Analysis throughput & output check
            let t0 = Instant::now();
            let (stats, _names) = analyze_european(&book, &[], &[], &|_, _| {}, &|| false)
                .expect("ok")
                .expect("not cancelled");
            let dt = t0.elapsed().as_secs_f64();
            let words: usize = stats
                .iter()
                .flat_map(|s| s.words.values().map(|&n| n as usize))
                .sum();
            total_words += words;
            total_analysis_secs += dt;
            let read = book_readability(&book);
            println!(
                "BOOK {:40} lang={:?} words={:7} analysis={:.3}s ({:.0} w/s) {}: {:.1} LIX={:.1}",
                path.file_name().unwrap().to_string_lossy(),
                book.lang,
                words,
                dt,
                words as f64 / dt.max(1e-6),
                read.primary_name,
                read.primary_score,
                read.lix
            );

            // 2. E1 §4.7 Typography audit across desktop (560px) & phone (320px) widths
            let mut checked_paras = 0usize;
            let mut forbidden_start = 0usize;
            let mut forbidden_end = 0usize;
            let mut fr_orphaned_high = 0usize;
            let mut ladders_ge3 = 0usize;
            let mut max_space_ratio = 1.0f32;
            let em = 18.0f32;

            for sec in &book.sections {
                for para in &sec.paragraphs {
                    if para.len() < 80 || checked_paras >= 60 {
                        continue;
                    }
                    checked_paras += 1;
                    let chars: Vec<char> = para.chars().collect();
                    let cells: Vec<Cell> = chars
                        .iter()
                        .map(|&ch| {
                            let width = if ch == ' ' {
                                em * 0.28
                            } else if matches!(
                                ch,
                                'i' | 'l'
                                    | 't'
                                    | 'f'
                                    | 'r'
                                    | '.'
                                    | ','
                                    | ':'
                                    | ';'
                                    | '!'
                                    | '\''
                                    | '’'
                            ) {
                                em * 0.30
                            } else if matches!(ch, 'm' | 'w' | 'M' | 'W' | '—') {
                                em * 0.80
                            } else {
                                em * 0.50
                            };
                            Cell {
                                ch,
                                w: width,
                                em,
                                punct: None,
                            }
                        })
                        .collect();
                    for &width in &[560.0f32, 320.0f32] {
                        let opts = Opts {
                            justify: true,
                            latin: Some(LatinOpts {
                                lang: book.lang,
                                hyphenate: HyphenationMode::Auto,
                                optical_margins: true,
                                hyphen_w: em * 0.34,
                                fr_canadian: false,
                            }),
                            ..Default::default()
                        };
                        let para_out = typeset::compose(&cells, width, em * 1.25, em, opts, &[]);
                        let mut streak = 0usize;
                        for line in &para_out.lines {
                            if line.hyphenated {
                                streak += 1;
                                if streak >= 3 {
                                    ladders_ge3 += 1;
                                }
                            } else {
                                streak = 0;
                            }
                            if line.start < line.end {
                                let first = chars[line.start];
                                let last = chars[line.end - 1];
                                if matches!(first, '!' | '?' | ';' | ':' | ',' | '.') {
                                    forbidden_start += 1;
                                }
                                if book.lang == Lang::Fr
                                    && matches!(first, '»' | '!' | '?' | ';' | ':')
                                {
                                    fr_orphaned_high += 1;
                                }
                                if book.lang == Lang::De && first == '«' {
                                    forbidden_start += 1;
                                }
                                if (book.lang == Lang::En && last == '“')
                                    || (book.lang == Lang::Fr && last == '«')
                                    || (book.lang == Lang::De && matches!(last, '„' | '»'))
                                    || (book.lang == Lang::Es && matches!(last, '«' | '¿' | '¡'))
                                {
                                    forbidden_end += 1;
                                }
                                if book.lang == Lang::Es && last == '—' {
                                    let prev_ch = line
                                        .end
                                        .checked_sub(2)
                                        .filter(|&k| k >= line.start)
                                        .map(|k| chars[k]);
                                    if prev_ch.is_none_or(char::is_whitespace) {
                                        forbidden_end += 1;
                                    }
                                }
                                for c_idx in line.start..line.end {
                                    if chars[c_idx] == ' ' {
                                        let ratio = (cells[c_idx].w + para_out.fits[c_idx].space)
                                            / cells[c_idx].w;
                                        if ratio > max_space_ratio {
                                            max_space_ratio = ratio;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            println!(
                "  TYPO paras={} forbidden_start={} forbidden_end={} fr_orphan={} ladders>=3={} max_sp_ratio={:.2}",
                checked_paras,
                forbidden_start,
                forbidden_end,
                fr_orphaned_high,
                ladders_ge3,
                max_space_ratio
            );
            assert_eq!(
                fr_orphaned_high,
                0,
                "French orphaned high punct in {}",
                path.display()
            );
            assert_eq!(
                forbidden_end,
                0,
                "Forbidden opening quote at line end in {}",
                path.display()
            );
        }
        let secs_per_100k = total_analysis_secs * (100_000.0 / total_words.max(1) as f64);
        println!(
            "TOTAL: {} words in {:.3}s ({:.3}s per 100k words)",
            total_words, total_analysis_secs, secs_per_100k
        );
    }

    #[test]
    fn bundled_eu_forms_and_pos_hint_work() {
        assert_eq!(bundled_form_lemma(Lang::De, "häuser"), Some("Haus"));
        assert_eq!(bundled_form_lemma(Lang::De, "bücher"), Some("Buch"));
        assert_eq!(bundled_form_lemma(Lang::Fr, "chevaux"), Some("cheval"));
        assert_eq!(bundled_form_lemma(Lang::Es, "dijeron"), Some("decir"));
        assert_eq!(bundled_form_lemma(Lang::Es, "hicieron"), Some("hacer"));

        let es_toks = analyze_paragraph(
            Lang::Es,
            "Ella estaba diciéndoselo en las casas mientras ellos dijeron la verdad.",
            &FxHashSet::default(),
            None,
        );
        let es_lemmas: Vec<&str> = es_toks.iter().map(|t| t.lemma.as_str()).collect();
        assert!(
            es_lemmas.contains(&"decir"),
            "expected decir in {es_lemmas:?}"
        );
        assert!(
            es_lemmas.contains(&"casa"),
            "expected casa in {es_lemmas:?}"
        );

        let s = "I saw the saw.";
        let first_saw = s.find("saw").unwrap();
        let second_saw = s.rfind("saw").unwrap();
        assert_eq!(
            pos_hint_at_byte(Lang::En, s, first_saw),
            Some(hanstat_reading_core::eu_morph::pos::VERB)
        );
        assert_eq!(
            pos_hint_at_byte(Lang::En, s, second_saw),
            Some(hanstat_reading_core::eu_morph::pos::NOUN)
        );
    }

    #[test]
    fn nul_paragraph_breaks_and_propn_num_do_not_drop_french_words() {
        // Multi-paragraph text separated by `\0` (Android chapter format):
        // paragraph-initial `Puis`, `Alors`, `Chapitre`, `Soudain` must not flip to proper names,
        // and spelled-out numbers (`deux`, `six`, `trois`) + `voix` must stay in `words`.
        let nul_text = [
            "« Oui, nous venons, » répondent les autres. Chapitre_15",
            "Puis, Yvonne appelle Paul et Louise, et tous les six vont dans le jardin. Chapitre_15",
            "« Nous avons le temps de jouer trois quarts d'heure, » dit Nicole. Chapitre_15",
            "Alors, il entend une voix. Soudain, Maisons sont là.",
        ]
        .join("\0");
        let toks = analyze_paragraph(Lang::Fr, &nul_text, &FxHashSet::default(), None);
        assert!(
            toks.iter().all(|t| !t.is_proper_name),
            "without forced_names, no token should be marked proper_name: {:?}",
            toks.iter()
                .filter(|t| t.is_proper_name)
                .map(|t| (&t.surface, t.upos))
                .collect::<Vec<_>>()
        );
        let puis = toks.iter().find(|t| t.surface == "Puis").unwrap();
        assert_eq!(
            puis.upos,
            Upos::Cconj,
            "Puis after \\0 must start a fresh sentence"
        );
        let alors = toks.iter().find(|t| t.surface == "Alors").unwrap();
        assert_eq!(
            alors.upos,
            Upos::Adv,
            "Alors after \\0 must start a fresh sentence"
        );
        let soudain = toks.iter().find(|t| t.surface == "Soudain").unwrap();
        assert_eq!(
            soudain.lemma, "soudain",
            "sentence-start Soudain must lowercase"
        );
        let maisons = toks.iter().find(|t| t.surface == "Maisons").unwrap();
        assert_eq!(
            maisons.lemma, "maison",
            "sentence-start Maisons must lemmatize"
        );

        // In `analyze_european`, spelled-out numbers (`deux`, `six`, `trois`), `voix`, and
        // sentence-initial common words (`Soudain`, `Alors`, `Puis`) are counted in `words`,
        // while only explicit `user_words` or book-level `discover_european_names` go to `proper_names`.
        let book = Book {
            title: Some("Fr Test".into()),
            format: "txt",
            lang: Lang::Fr,
            locale: Some("fr-FR".into()),
            notes: Vec::new(),
            cover: None,
            sections: vec![Section {
                label: "Ch 1".into(),
                href: None,
                kind: SectionKind::Body,
                paragraphs: vec![
                    "Jean et Henri sont deux (2) garçons. Chapitre_1".into(),
                    "Puis, ils entendent une voix et trois cris. Chapitre_1".into(),
                    "Alors, Soudain, six oiseaux arrivent. Chapitre_1".into(),
                ],
            }],
        };
        let (stats, _auto) = analyze_european(&book, &["Henri".into()], &[], &|_, _| {}, &|| false)
            .expect("ok")
            .expect("not cancelled");
        let words = &stats[0].words;
        let pnames = &stats[0].proper_names;
        for expected in [
            "deux", "trois", "six", "voix", "puis", "alors", "soudain", "chapitre", "jean",
        ] {
            assert!(
                words.contains_key(expected),
                "expected {expected:?} in words; words={words:?}, proper_names={pnames:?}"
            );
        }
        assert!(
            pnames.contains_key("Henri") && !words.contains_key("henri"),
            "explicit user name Henri should go to proper_names: words={words:?}, proper_names={pnames:?}"
        );
    }

    #[test]
    fn indonesian_analysis_pos_names_and_credit() {
        let model = bundled_pos_model(Lang::Id).expect("bundled ID POS model");
        let tags = model.tag(&["Saya", "membaca", "buku", "baru", "di", "rumah", "."]);
        assert_eq!(tags[0], Upos::Pron);
        assert_eq!(tags[1], Upos::Verb);
        assert_eq!(tags[2], Upos::Noun);

        let toks = analyze_paragraph(
            Lang::Id,
            "Buku-bukunya dibaca oleh pembaca di rumah, lalu kubaca suratnya.",
            &FxHashSet::default(),
            None,
        );
        let lemmas: Vec<&str> = toks.iter().map(|t| t.lemma.as_str()).collect();
        assert!(lemmas.contains(&"buku"), "{lemmas:?}");
        assert!(lemmas.contains(&"membaca"), "{lemmas:?}");
        assert!(lemmas.contains(&"pembaca"), "{lemmas:?}");
        assert!(lemmas.contains(&"surat"), "{lemmas:?}");

        let (keys, is_sent) = anki_field_keys(Lang::Id, "baca (v)");
        assert!(!is_sent);
        assert!(keys.contains(&"baca".to_owned()), "{keys:?}");
        assert!(keys.contains(&"membaca".to_owned()), "{keys:?}");

        let book = Book {
            title: Some("ID Test".into()),
            format: "txt",
            lang: Lang::Id,
            locale: Some("id-ID".into()),
            notes: Vec::new(),
            cover: None,
            sections: vec![Section {
                label: "Bab 1".into(),
                href: None,
                kind: SectionKind::Body,
                paragraphs: vec![
                    "Pagi itu Pak Budi bertemu Bu Sari dan si Kancil di pasar.".into(),
                    "Kemudian Pak Budi menyapa Bu Sari lagi, sementara si Kancil tertawa.".into(),
                    "Akhirnya Pak Budi dan Bu Sari pulang ke rumah.".into(),
                ],
            }],
        };
        let names = discover_european_names(&book, &FxHashSet::default());
        assert!(names.iter().any(|n| n.contains("Budi")), "names={names:?}");
        assert!(names.iter().any(|n| n.contains("Sari")), "names={names:?}");
        assert!(
            names.iter().any(|n| n.contains("Kancil")),
            "names={names:?}"
        );
    }

    #[test]
    #[ignore = "evaluates bundled Indonesian POS model against UD test treebanks in HANSTAT_ID_ORACLE"]
    fn evaluate_indonesian_ud_pos() {
        let dir = std::env::var("HANSTAT_ID_ORACLE").expect("set HANSTAT_ID_ORACLE");
        let base = std::path::Path::new(&dir);
        let model = bundled_pos_model(Lang::Id).expect("bundled ID POS model");

        let mut comb_ok = 0usize;
        let mut comb_tot = 0usize;
        for (name, rel, in_combined) in [
            ("UD_Indonesian-GSD test", "ud/id_gsd-ud-test.conllu", true),
            ("UD_Indonesian-CSUI test", "ud/id_csui-ud-test.conllu", true),
            ("UD_Indonesian-PUD test", "ud/id_pud-ud-test.conllu", false),
        ] {
            let text = std::fs::read_to_string(base.join(rel)).expect("read conllu");
            let mut ok = 0usize;
            let mut tot = 0usize;
            let mut sent_forms: Vec<String> = Vec::new();
            let mut sent_gold: Vec<String> = Vec::new();
            let mut mwt_start = 0usize;
            let mut mwt_end = 0usize;
            let mut mwt_form = String::new();
            let mut mwt_subs: Vec<(usize, String, i32)> = Vec::new();

            let flush_mwt = |forms: &mut Vec<String>,
                             gold: &mut Vec<String>,
                             ms: &mut usize,
                             me: &mut usize,
                             mf: &mut String,
                             subs: &mut Vec<(usize, String, i32)>| {
                if *me == 0 {
                    return;
                }
                let s_id = *ms as i32;
                let e_id = *me as i32;
                let ext: Vec<&(usize, String, i32)> = subs
                    .iter()
                    .filter(|(_, _, h)| *h == 0 || *h < s_id || *h > e_id)
                    .collect();
                let pool: Vec<&(usize, String, i32)> = if ext.is_empty() {
                    subs.iter().collect()
                } else {
                    ext
                };
                let prio = |u: &str| match u {
                    "VERB" => 10,
                    "NOUN" => 9,
                    "PROPN" => 8,
                    "ADJ" => 7,
                    "ADV" => 6,
                    "NUM" => 5,
                    "AUX" => 4,
                    "PRON" => 3,
                    "ADP" => 2,
                    "DET" | "CCONJ" | "SCONJ" => 1,
                    _ => 0,
                };
                if let Some(best) = pool.into_iter().max_by_key(|(_, u, _)| prio(u)) {
                    forms.push(mf.clone());
                    gold.push(best.1.clone());
                }
                *ms = 0;
                *me = 0;
                mf.clear();
                subs.clear();
            };

            let flush = |forms: &mut Vec<String>,
                         gold: &mut Vec<String>,
                         ok: &mut usize,
                         tot: &mut usize| {
                if forms.is_empty() {
                    return;
                }
                let refs: Vec<&str> = forms.iter().map(String::as_str).collect();
                let pred = model.tag(&refs);
                for (p, g) in pred.iter().zip(gold.iter()) {
                    *tot += 1;
                    if p.as_str() == g.as_str() {
                        *ok += 1;
                    }
                }
                forms.clear();
                gold.clear();
            };

            for line in text.lines() {
                if line.is_empty() {
                    flush_mwt(
                        &mut sent_forms,
                        &mut sent_gold,
                        &mut mwt_start,
                        &mut mwt_end,
                        &mut mwt_form,
                        &mut mwt_subs,
                    );
                    flush(&mut sent_forms, &mut sent_gold, &mut ok, &mut tot);
                    continue;
                }
                if line.starts_with('#') {
                    continue;
                }
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() < 4 || cols[0].contains('.') {
                    continue;
                }
                if let Some((a, b)) = cols[0].split_once('-') {
                    flush_mwt(
                        &mut sent_forms,
                        &mut sent_gold,
                        &mut mwt_start,
                        &mut mwt_end,
                        &mut mwt_form,
                        &mut mwt_subs,
                    );
                    mwt_start = a.parse().unwrap_or(0);
                    mwt_end = b.parse().unwrap_or(0);
                    mwt_form = cols[1].to_owned();
                    continue;
                }
                let tid: usize = cols[0].parse().unwrap_or(0);
                if mwt_end > 0 && tid >= mwt_start && tid <= mwt_end {
                    let head: i32 = cols.get(6).and_then(|s| s.parse().ok()).unwrap_or(-1);
                    mwt_subs.push((tid, cols[3].to_owned(), head));
                    if tid == mwt_end {
                        flush_mwt(
                            &mut sent_forms,
                            &mut sent_gold,
                            &mut mwt_start,
                            &mut mwt_end,
                            &mut mwt_form,
                            &mut mwt_subs,
                        );
                    }
                } else {
                    flush_mwt(
                        &mut sent_forms,
                        &mut sent_gold,
                        &mut mwt_start,
                        &mut mwt_end,
                        &mut mwt_form,
                        &mut mwt_subs,
                    );
                    sent_forms.push(cols[1].to_owned());
                    sent_gold.push(cols[3].to_owned());
                }
            }
            flush_mwt(
                &mut sent_forms,
                &mut sent_gold,
                &mut mwt_start,
                &mut mwt_end,
                &mut mwt_form,
                &mut mwt_subs,
            );
            flush(&mut sent_forms, &mut sent_gold, &mut ok, &mut tot);
            let pct = 100.0 * ok as f64 / tot.max(1) as f64;
            println!("{name} (Rust POS): {ok}/{tot} ({pct:.2}%)");
            if in_combined {
                comb_ok += ok;
                comb_tot += tot;
            }
        }
        let comb_pct = 100.0 * comb_ok as f64 / comb_tot.max(1) as f64;
        println!("Combined GSD+CSUI test (Rust POS): {comb_ok}/{comb_tot} ({comb_pct:.2}%)");
        assert!(comb_pct >= 94.0, "Combined UPOS below 94%: {comb_pct:.2}%");
    }

    /// The rules guess a dictionary form for what the form table lacks; a
    /// guess must be a word (no `regardait` → `regardare`).
    #[test]
    fn lemmas_are_words() {
        for (lang, gz) in [
            (Lang::En, BUNDLED_EN_FORMS_GZ),
            (Lang::De, BUNDLED_DE_FORMS_GZ),
            (Lang::Fr, BUNDLED_FR_FORMS_GZ),
            (Lang::Es, BUNDLED_ES_FORMS_GZ),
        ] {
            let mut text = String::new();
            GzDecoder::new(gz).read_to_string(&mut text).unwrap();
            let rows: Vec<(&str, &str)> = text
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .filter_map(|l| {
                    let mut p = l.split('\t');
                    Some((p.next()?, p.next()?))
                })
                .collect();
            let lemmas: FxHashSet<&str> = rows.iter().map(|r| r.1).collect();
            for upos in [Upos::Verb, Upos::Noun, Upos::Adj] {
                let invented: Vec<String> = rows
                    .iter()
                    .step_by(23)
                    .filter_map(|(form, lemma)| {
                        let got = lemmatize_token(lang, form, upos, false, None);
                        (got != *form && !lemmas.contains(got.as_str()))
                            .then(|| format!("{form} -> {got} ({lemma})"))
                    })
                    .collect();
                assert!(invented.is_empty(), "{} {upos:?}: {invented:?}", lang.tag());
            }
        }
        for (lang, form, lemma) in [
            (Lang::Fr, "regardait", "regarder"),
            (Lang::Fr, "devenait", "devenir"),
            (Lang::Fr, "envoya", "envoyer"),
            (Lang::En, "went", "go"),
            (Lang::Es, "hablaron", "hablar"),
            (Lang::De, "gingen", "gehen"),
        ] {
            assert_eq!(lemmatize_token(lang, form, Upos::Verb, false, None), lemma);
        }
        for (form, upos, lemma) in [
            ("Straßen", Upos::Noun, "Straße"),
            ("Gläsern", Upos::Noun, "Glas"),
            ("Tagen", Upos::Noun, "Tag"),
            ("neuen", Upos::Adj, "neu"),
            ("größeres", Upos::Adj, "groß"),
            ("Fenster", Upos::Noun, "Fenster"),
        ] {
            assert_eq!(lemmatize_token(Lang::De, form, upos, false, None), lemma);
        }
    }
}
