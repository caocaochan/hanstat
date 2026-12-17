//! Word segmentation back-ends.
//!
//! * LTP legacy (HIT-SCIR averaged perceptron, PKU-style standard) — the default.
//! * jieba (dictionary DAG + max-probability path, HMM off).
//!
//! Every back-end gets whitespace-free chunks of the *original* text and returns
//! slices of it. Traditional text is folded to Simplified for the model inside,
//! character-for-character, so counts never see it.
//! A user dictionary is applied to every back-end the same way: each match
//! (leftmost-longest) on the original text becomes exactly one token.
//! Known words (word lists, marked words) are applied more gently: a match
//! only joins tokens the model split, and never cuts through a model token
//! (see [`Segmenter::with_known`]).
//! Before both, every idiom (`data/chengyu.txt`, either script) becomes one
//! token, like a user-dictionary word: models cut idioms apart (若/有所思) and
//! glue names to them (白柳若/有所思 → 白柳/若有所思).
//! First of all, a token that mixes Han with other letters or digits is cut
//! where the script changes (LTP glues a Latin name to the next character:
//! Myself嗯 → Myself/嗯), unless the whole token is a dictionary word (AA制,
//! B超, 4S店); a user or known word spanning the cut joins it again.
//!
//! The LTP model is loaded by the platform ([`load_ltp_file`]): the desktop
//! downloads it to its model folder, Android to its private files.

use hanstat_reading_core::script::{self, Variant};
use serde::Serialize;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

// Only successful loads are memoised, so a failed one can be retried.
static LTP_MODEL: OnceLock<ltp::CWSModel> = OnceLock::new();
static LTP_LOADING: Mutex<()> = Mutex::new(());

/// The LTP model, if [`load_ltp_file`] has loaded it.
pub fn loaded_ltp() -> Option<&'static ltp::CWSModel> {
    LTP_MODEL.get()
}

/// Load (once) the LTP model from `cws_model.bin` (Avro, Deflate). Loading
/// takes a second or two and briefly needs several hundred MB: call it from
/// a background thread. Concurrent callers wait for the first load.
pub fn load_ltp_file(path: &Path) -> Result<&'static ltp::CWSModel, String> {
    if let Some(m) = LTP_MODEL.get() {
        return Ok(m);
    }
    let _guard = LTP_LOADING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = LTP_MODEL.get() {
        return Ok(m);
    }
    let f = std::fs::File::open(path).map_err(|e| format!("LTP model: {e}"))?;
    let m: ltp::CWSModel =
        ltp::ModelSerde::load(BufReader::new(f), ltp::Format::AVRO(ltp::Codec::Deflate))
            .map_err(|e| format!("Failed to load LTP model: {e}"))?;
    Ok(LTP_MODEL.get_or_init(|| m))
}

/// Whether a concrete segmenter folds text in `variant` to Simplified.
fn folds_t2s(kind: SegmenterKind, variant: Variant) -> bool {
    !matches!(
        kind,
        SegmenterKind::Kiwi | SegmenterKind::Sudachi | SegmenterKind::European
    ) && matches!(variant, Variant::Traditional | Variant::Mixed)
}

/// Human-readable description of the script folding `kind` does for text in
/// `variant`, if any.
pub fn folding_note(kind: SegmenterKind, variant: Variant) -> Option<&'static str> {
    folds_t2s(kind.resolve(variant), variant).then_some(
        "Text is Traditional/Mixed: it was folded character-by-character to Simplified for the segmenter only (LTP/jieba are trained on Simplified). Counts and word lists keep the original characters.",
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize)]
pub enum SegmenterKind {
    /// The default Chinese segmenter: LTP, for either script.
    #[default]
    Auto,
    Ltp,
    Jieba,
    Kiwi,
    /// Japanese: Sudachi with SudachiDict core ([`crate::japanese`]).
    Sudachi,
    /// English, German, and French: UAX #29 tokenizer + POS/lemmatizer.
    European,
}

impl SegmenterKind {
    /// The Chinese segmenters the user can choose from.
    pub const ALL: [SegmenterKind; 3] = [Self::Auto, Self::Ltp, Self::Jieba];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (LTP)",
            Self::Ltp => "LTP perceptron",
            Self::Jieba => "jieba",
            Self::Kiwi => "Kiwi CoNg",
            Self::Sudachi => "Sudachi",
            Self::European => "European morphology",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Auto => {
                "LTP for both scripts (Traditional text is folded to Simplified for it): accurate and a few seconds per novel."
            }
            Self::Ltp => {
                "HIT-SCIR LTP averaged perceptron, PKU-style granularity (三/个, 吃/掉). Best on Simplified text (SIGHAN F1 88–95); a few seconds per novel."
            }
            Self::Jieba => {
                "jieba dictionary segmentation (HMM off). Fastest, least accurate (SIGHAN F1 81–84); merges many compounds."
            }
            Self::Kiwi => "Korean morphology and dictionary forms with Kiwi 0.24.1 CoNg.",
            Self::Sudachi => {
                "Japanese morphology with Sudachi 0.7.0 and SudachiDict core: dictionary-sized words, normalized spellings."
            }
            Self::European => {
                "English, German, and French tokenization, POS tagging, lemmatization, and German separable-verb pairing."
            }
        }
    }
    /// The concrete model `Auto` stands for. (The script no longer matters:
    /// it chose CKIP for Traditional text before CKIP was removed.)
    pub fn resolve(self, _variant: Variant) -> SegmenterKind {
        match self {
            Self::Auto => Self::Ltp,
            k => k,
        }
    }

    pub fn for_book(self, book: &hanstat_reading_core::extract::Book, variant: Variant) -> Self {
        match book.lang {
            hanstat_reading_core::lang::Lang::Ko => Self::Kiwi,
            hanstat_reading_core::lang::Lang::Ja => Self::Sudachi,
            hanstat_reading_core::lang::Lang::Zh => self.resolve(variant),
            hanstat_reading_core::lang::Lang::En
            | hanstat_reading_core::lang::Lang::De
            | hanstat_reading_core::lang::Lang::Fr
            | hanstat_reading_core::lang::Lang::Es => Self::European,
        }
    }

    pub fn is_korean(self) -> bool {
        self == Self::Kiwi
    }

    /// The language this segmenter analyses.
    pub fn lang(self) -> hanstat_reading_core::lang::Lang {
        use hanstat_reading_core::lang::Lang;
        match self {
            Self::Kiwi => Lang::Ko,
            Self::Sudachi => Lang::Ja,
            Self::European => Lang::En,
            Self::Auto | Self::Ltp | Self::Jieba => Lang::Zh,
        }
    }
}

enum Backend {
    Ltp(&'static ltp::CWSModel),
    Jieba(&'static jieba_rs::Jieba),
}

pub struct Segmenter {
    pub kind: SegmenterKind,
    backend: Backend,
    /// User dictionary, matched leftmost-longest on the original text.
    forced: Option<aho_corasick::AhoCorasick>,
    /// Known words, matched overlapping; see [`Segmenter::with_known`].
    known: Option<aho_corasick::AhoCorasick>,
    /// Fold Traditional → Simplified for the model.
    fold_t2s: bool,
}

impl Segmenter {
    /// `user_words` must be NFC-normalised (same form as the analysed text).
    /// LTP must have been loaded ([`load_ltp_file`]).
    pub fn new(
        kind: SegmenterKind,
        user_words: &[String],
        variant: Variant,
    ) -> Result<Self, String> {
        let kind = kind.resolve(variant);
        let fold_t2s = folds_t2s(kind, variant);
        let backend = match kind {
            SegmenterKind::Ltp | SegmenterKind::Auto => {
                Backend::Ltp(loaded_ltp().ok_or_else(|| "The LTP model is not loaded".to_owned())?)
            }
            SegmenterKind::Jieba => Backend::Jieba(crate::lexicon::jieba()),
            SegmenterKind::Kiwi => return Err("Korean requires the morphology analyzer".into()),
            SegmenterKind::Sudachi => {
                return Err("Japanese requires the morphology analyzer".into());
            }
            SegmenterKind::European => {
                return Err("European languages use the European morphology analyzer".into());
            }
        };
        let words: Vec<&str> = user_words
            .iter()
            .map(String::as_str)
            .filter(|w| !w.is_empty())
            .collect();
        let forced = if words.is_empty() {
            None
        } else {
            Some(
                aho_corasick::AhoCorasick::builder()
                    .match_kind(aho_corasick::MatchKind::LeftmostLongest)
                    .build(&words)
                    .map_err(|e| format!("User dictionary: {e}"))?,
            )
        };
        Ok(Segmenter {
            kind,
            backend,
            forced,
            known: None,
            fold_t2s,
        })
    }

    /// Words the reader knows (NFC-normalised). Where the model split one into
    /// several tokens, they are joined back into one, but only if the word
    /// starts and ends on the model's own boundaries: 想/到 becomes 想到, while
    /// 研究/生命 stays as it is although 研究生 is known. Each word is also
    /// matched in its other script (T↔S), as known words are elsewhere.
    pub fn with_known(mut self, words: &[String]) -> Result<Self, String> {
        let mut pats: Vec<String> = words
            .iter()
            .filter(|w| w.chars().count() > 1)
            .flat_map(|w| [w.clone(), script::fold_t2s(w), script::fold_s2t(w)])
            .collect();
        pats.sort_unstable();
        pats.dedup();
        self.known = if pats.is_empty() {
            None
        } else {
            Some(aho_corasick::AhoCorasick::new(&pats).map_err(|e| format!("Known words: {e}"))?)
        };
        Ok(self)
    }

    /// Join model tokens that together spell a known word (see [`Self::with_known`]).
    /// A word inside a longer one gives way to it (一口气 over 口气). Two that
    /// partly overlap are both left alone, as the split there is ambiguous:
    /// 地/点/头 with 地点 and 点头 known stays as the model cut it.
    fn merge_known<'a>(&self, s: &'a str, toks: Vec<&'a str>) -> Vec<&'a str> {
        let Some(ac) = &self.known else { return toks };
        if toks.len() < 2 {
            return toks;
        }
        let mut matches = ac.find_overlapping_iter(s).peekable();
        if matches.peek().is_none() {
            return toks;
        }
        let base = s.as_ptr() as usize;
        let mut cut = vec![false; s.len() + 1];
        for t in &toks {
            cut[t.as_ptr() as usize - base] = true;
        }
        cut[s.len()] = true;
        // Known words on model boundaries that span more than one token.
        let mut cands: Vec<(usize, usize)> = matches
            .map(|m| (m.start(), m.end()))
            .filter(|&(a, b)| cut[a] && cut[b] && cut[a + 1..b].iter().any(|&c| c))
            .collect();
        if cands.is_empty() {
            return toks;
        }
        // Keep the maximal ones (not inside another): sorted by start, then
        // longest first, a candidate is maximal iff it ends past all before it.
        cands.sort_unstable_by(|x, y| x.0.cmp(&y.0).then(y.1.cmp(&x.1)));
        let mut maximal: Vec<(usize, usize)> = Vec::new();
        for c in cands {
            if maximal.last().is_none_or(|m| c.1 > m.1) {
                maximal.push(c);
            }
        }
        // Maximal ones have increasing starts and ends: only neighbours can overlap.
        let mut best = vec![0usize; s.len() + 1];
        let mut any = false;
        for (i, &(a, b)) in maximal.iter().enumerate() {
            let clash_prev = i > 0 && maximal[i - 1].1 > a;
            let clash_next = maximal.get(i + 1).is_some_and(|n| n.0 < b);
            if !clash_prev && !clash_next {
                best[a] = b;
                any = true;
            }
        }
        if !any {
            return toks;
        }
        let mut out = Vec::with_capacity(toks.len());
        let mut start = 0;
        for t in toks {
            let a = t.as_ptr() as usize - base;
            if a < start {
                continue; // inside a merged word
            }
            let b = if best[a] > 0 { best[a] } else { a + t.len() };
            out.push(&s[a..b]);
            start = b;
        }
        out
    }

    /// Enforce user-dictionary words: each match becomes exactly one token
    /// (boundaries forced at its edges, removed inside it).
    fn force<'a>(&self, s: &'a str, toks: Vec<&'a str>) -> Vec<&'a str> {
        let Some(ac) = &self.forced else { return toks };
        make_tokens(s, toks, ac.find_iter(s).map(|m| (m.start(), m.end())))
    }

    /// Make every idiom one token (see the module docs). Matched leftmost-longest
    /// on the text folded to Simplified, which keeps the characters in place.
    #[cfg(test)]
    fn idioms<'a>(&self, s: &'a str, toks: Vec<&'a str>) -> Vec<&'a str> {
        self.idioms_with(s, toks, None)
    }

    fn idioms_with<'a>(
        &self,
        s: &'a str,
        toks: Vec<&'a str>,
        pre_folded: Option<&str>,
    ) -> Vec<&'a str> {
        if s.chars().nth(3).is_none() {
            return toks;
        }
        let (folded, is_orig): (std::borrow::Cow<'_, str>, bool) = match pre_folded {
            Some(f) => (std::borrow::Cow::Borrowed(f), false),
            None => {
                let t2s = &script::TABLES.t2s;
                if s.chars().any(|c| t2s.contains_key(&c)) {
                    (std::borrow::Cow::Owned(script::fold_t2s(s)), false)
                } else {
                    (std::borrow::Cow::Borrowed(s), true)
                }
            }
        };
        let same_offsets = is_orig
            || (folded.len() == s.len()
                && s.char_indices()
                    .map(|(i, _)| i)
                    .eq(folded.char_indices().map(|(i, _)| i)));
        if same_offsets {
            make_tokens(
                s,
                toks,
                idiom_matcher()
                    .find_iter(folded.as_ref())
                    .map(|m| (m.start(), m.end())),
            )
        } else {
            // A character changed its UTF-8 length when folded: go by character index.
            let so: Vec<usize> = s.char_indices().map(|(i, _)| i).chain([s.len()]).collect();
            let fo: Vec<usize> = folded
                .char_indices()
                .map(|(i, _)| i)
                .chain([folded.len()])
                .collect();
            let ci = |b: usize| fo.binary_search(&b).ok();
            let spans: Vec<(usize, usize)> = idiom_matcher()
                .find_iter(folded.as_ref())
                .filter_map(|m| Some((so[ci(m.start())?], so[ci(m.end())?])))
                .collect();
            make_tokens(s, toks, spans.into_iter())
        }
    }

    /// Segment many whitespace-free chunks; result `i` tiles `chunks[i]`.
    pub fn cut_many<'a>(&self, chunks: &[&'a str]) -> Vec<Vec<&'a str>> {
        chunks
            .iter()
            .map(|c| {
                let (toks, folded) = self.cut_one(c);
                let toks = split_scripts(toks);
                self.force(
                    c,
                    self.merge_known(c, self.idioms_with(c, toks, folded.as_deref())),
                )
            })
            .collect()
    }

    fn cut_one<'a>(&self, orig: &'a str) -> (Vec<&'a str>, Option<String>) {
        if !self.fold_t2s {
            return (self.model_cut(orig), None);
        }
        let folded = script::fold_t2s(orig);
        let toks = self.model_cut(&folded);
        // byte offset in folded -> char index -> byte offset in orig (char counts are equal)
        let offs: Vec<usize> = orig
            .char_indices()
            .map(|(i, _)| i)
            .chain([orig.len()])
            .collect();
        let mut out = Vec::with_capacity(toks.len());
        let mut ci = 0usize;
        for t in toks {
            let n = t.chars().count();
            let end = (ci + n).min(offs.len() - 1);
            out.push(&orig[offs[ci]..offs[end]]);
            ci = end;
        }
        (out, Some(folded))
    }

    /// Model output on text already in model script. Result tiles `s`.
    fn model_cut<'a>(&self, s: &'a str) -> Vec<&'a str> {
        let toks: Vec<&'a str> = match &self.backend {
            Backend::Ltp(m) => m
                .predict(s)
                .unwrap_or_else(|_| s.split_inclusive(|_| true).collect()),
            Backend::Jieba(j) => j.cut(s, false).into_iter().map(|t| t.word).collect(),
        };
        if covers(s, &toks) {
            toks
        } else {
            s.split_inclusive(|_| true).collect()
        }
    }
}

/// `toks` with each token that mixes Han and other characters cut where the
/// script changes (Myself嗯 → Myself/嗯, 3天 → 3/天), unless it is a
/// dictionary word (AA制, B超). A combining mark stays with the character
/// before it. Still slices of the same text, in order.
fn split_scripts(toks: Vec<&str>) -> Vec<&str> {
    let mixed = |t: &str| {
        let mut han = t.chars().map(hanstat_reading_core::chars::is_han);
        let first = han.next().unwrap_or(false);
        han.any(|h| h != first)
    };
    if !toks.iter().any(|t| mixed(t)) {
        return toks;
    }
    let mut out = Vec::with_capacity(toks.len() + 1);
    for t in toks {
        if !mixed(t) || crate::lexicon::is_dictionary_word(t) {
            out.push(t);
            continue;
        }
        let mut start = 0;
        let mut prev: Option<bool> = None;
        for (i, c) in t.char_indices() {
            let mark = matches!(
                unicode_general_category::get_general_category(c),
                unicode_general_category::GeneralCategory::NonspacingMark
                    | unicode_general_category::GeneralCategory::SpacingMark
                    | unicode_general_category::GeneralCategory::EnclosingMark
            );
            let han = if mark {
                prev.unwrap_or(false)
            } else {
                hanstat_reading_core::chars::is_han(c)
            };
            if prev.is_some_and(|p| p != han) {
                out.push(&t[start..i]);
                start = i;
            }
            prev = Some(han);
        }
        out.push(&t[start..]);
    }
    out
}

/// The idioms of `data/chengyu.txt` (Simplified), built once.
fn idiom_matcher() -> &'static aho_corasick::AhoCorasick {
    static AC: OnceLock<aho_corasick::AhoCorasick> = OnceLock::new();
    AC.get_or_init(|| {
        aho_corasick::AhoCorasick::builder()
            .match_kind(aho_corasick::MatchKind::LeftmostLongest)
            .build(crate::lexicon::chengyu())
            .expect("idiom list")
    })
}

/// `toks` (tiling `s`) with each of `spans` (byte ranges of `s`, in order,
/// not overlapping) made exactly one token: boundaries forced at its edges,
/// removed inside it.
fn make_tokens<'a>(
    s: &'a str,
    toks: Vec<&'a str>,
    spans: impl Iterator<Item = (usize, usize)>,
) -> Vec<&'a str> {
    let mut spans = spans.peekable();
    if spans.peek().is_none() {
        return toks;
    }
    let base = s.as_ptr() as usize;
    let mut cut = vec![false; s.len() + 1];
    for t in &toks {
        cut[t.as_ptr() as usize - base] = true;
    }
    cut[s.len()] = true;
    for (a, b) in spans {
        cut[a + 1..b].iter_mut().for_each(|c| *c = false);
        cut[a] = true;
        cut[b] = true;
    }
    let mut out = Vec::with_capacity(toks.len());
    let mut start = 0;
    for i in 1..=s.len() {
        if cut[i] {
            out.push(&s[start..i]);
            start = i;
        }
    }
    out
}

/// True if `toks` are consecutive slices that exactly tile `s`.
fn covers(s: &str, toks: &[&str]) -> bool {
    let base = s.as_ptr() as usize;
    let mut pos = 0usize;
    for t in toks {
        if t.as_ptr() as usize != base + pos {
            return false;
        }
        pos += t.len();
    }
    pos == s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Byte offsets where `toks` (slices of `s`) start, plus the end.
    fn cuts(s: &str, toks: &[&str]) -> Vec<usize> {
        let base = s.as_ptr() as usize;
        let mut v: Vec<usize> = toks.iter().map(|t| t.as_ptr() as usize - base).collect();
        v.push(s.len());
        v
    }

    #[test]
    fn known_words_only_join_model_tokens() {
        let s = "我们今天下午一起去图书馆看书，然后研究生命的起源问题。";
        let plain = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified).unwrap();
        let base = plain.cut_many(&[s]).pop().unwrap();
        let i = base.iter().position(|t| t.chars().count() > 1).unwrap();
        // Two adjacent model tokens spell a known word: joined.
        let joined = format!("{}{}", base[i], base[i + 1]);
        // A word that crosses a model boundary in the middle of a token: ignored.
        let crossing = format!(
            "{}{}",
            base[i].chars().last().unwrap(),
            base[i + 1].chars().next().unwrap()
        );
        let seg = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified)
            .unwrap()
            .with_known(&[joined.clone(), crossing.clone()])
            .unwrap();
        let out = seg.cut_many(&[s]).pop().unwrap();
        assert!(covers(s, &out));
        assert!(out.contains(&joined.as_str()), "{out:?}");
        let (b, o) = (cuts(s, &base), cuts(s, &out));
        assert!(
            o.iter().all(|c| b.contains(c)),
            "new boundary: {base:?} -> {out:?}"
        );
        assert_eq!(out.len(), base.len() - 1);
    }

    #[test]
    fn overlapping_known_words_keep_model_split() {
        let s = "我们今天下午一起去图书馆看书";
        let plain = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified).unwrap();
        let base = plain.cut_many(&[s]).pop().unwrap();
        assert!(base.len() >= 4, "{base:?}");
        let (x, y, z) = (base[1], base[2], base[3]);
        let seg = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified)
            .unwrap()
            .with_known(&[
                format!("{x}{y}"),
                format!("{y}{z}"),
                format!("{}{}", base[0], x),
            ])
            .unwrap();
        // 0+1 and 1+2 clash, 1+2 and 2+3 clash: nothing joins.
        assert_eq!(seg.cut_many(&[s]).pop().unwrap(), base);
        // A word containing both wins over them.
        let seg = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified)
            .unwrap()
            .with_known(&[format!("{x}{y}"), format!("{y}{z}"), format!("{x}{y}{z}")])
            .unwrap();
        let out = seg.cut_many(&[s]).pop().unwrap();
        assert!(out.contains(&format!("{x}{y}{z}").as_str()), "{out:?}");
    }

    /// `s` cut into tokens of the given character lengths.
    fn tokens<'a>(s: &'a str, lens: &[usize]) -> Vec<&'a str> {
        let offs: Vec<usize> = s.char_indices().map(|(i, _)| i).chain([s.len()]).collect();
        let mut i = 0;
        lens.iter()
            .map(|n| {
                let t = &s[offs[i]..offs[i + n]];
                i += n;
                t
            })
            .collect()
    }

    #[test]
    fn idioms_become_one_token() {
        let seg = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified).unwrap();
        // A name glued to the idiom's first character (LTP: 白柳若/有所思/地/看).
        let s = "白柳若有所思地看";
        assert_eq!(
            seg.idioms(s, tokens(s, &[3, 3, 1, 1])),
            ["白柳", "若有所思", "地", "看"]
        );
        // Traditional text matches the Simplified list; tokens stay slices of the original.
        let s = "張傀聲嘶力竭地大吼";
        assert_eq!(
            seg.idioms(s, tokens(s, &[3, 3, 1, 1, 1])),
            ["張傀", "聲嘶力竭", "地", "大", "吼"]
        );
        // No idiom: unchanged.
        let s = "他妈凭什么";
        assert_eq!(seg.idioms(s, tokens(s, &[1, 2, 2])), ["他", "妈凭", "什么"]);
    }

    #[test]
    fn user_words_override_idioms() {
        let s = "白柳若有所思地看";
        let seg = Segmenter::new(
            SegmenterKind::Jieba,
            &["柳若".to_owned()],
            Variant::Simplified,
        )
        .unwrap();
        let out = seg.cut_many(&[s]).pop().unwrap();
        assert!(out.contains(&"柳若"), "{out:?}");
    }

    #[test]
    fn mixed_script_tokens_split_unless_words() {
        // LTP glues a Latin name to the next character.
        let s = "Myself嗯好吧";
        assert_eq!(
            split_scripts(tokens(s, &[7, 1, 1])),
            ["Myself", "嗯", "好", "吧"]
        );
        // Digits likewise; kana too.
        let s = "3天后の家";
        assert_eq!(
            split_scripts(tokens(s, &[2, 1, 2])),
            ["3", "天", "后", "の", "家"]
        );
        // Dictionary words that mix scripts stay whole.
        let s = "AA制B超4S店";
        assert_eq!(
            split_scripts(tokens(s, &[3, 2, 3])),
            ["AA制", "B超", "4S店"]
        );
        // A mark stays with the character before it.
        let s = "e\u{301}好";
        assert_eq!(split_scripts(tokens(s, &[3])), ["e\u{301}", "好"]);
        // Through the whole pipeline: a user word across the cut joins it again.
        let s = "我上B站看";
        let seg = Segmenter::new(
            SegmenterKind::Jieba,
            &["B站".to_owned()],
            Variant::Simplified,
        )
        .unwrap();
        let out = seg.cut_many(&[s]).pop().unwrap();
        assert!(out.contains(&"B站"), "{out:?}");
        let plain = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified).unwrap();
        let out = plain.cut_many(&["Myself嗯"]).pop().unwrap();
        assert!(out.iter().all(|t| *t != "Myself嗯"), "{out:?}");
    }

    #[test]
    fn known_words_match_other_script() {
        let s = "她只看了一瞬间就走了";
        let plain = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified).unwrap();
        let base = plain.cut_many(&[s]).pop().unwrap();
        let seg = Segmenter::new(SegmenterKind::Jieba, &[], Variant::Simplified)
            .unwrap()
            .with_known(&["一瞬間".to_owned()])
            .unwrap();
        let out = seg.cut_many(&[s]).pop().unwrap();
        // Joined when jieba split it along its own boundaries.
        let starts = cuts(s, &base);
        let a = s.find("一瞬间").unwrap();
        if starts.contains(&a) && starts.contains(&(a + "一瞬间".len())) {
            assert!(out.contains(&"一瞬间"), "{base:?} -> {out:?}");
        }
    }
}
