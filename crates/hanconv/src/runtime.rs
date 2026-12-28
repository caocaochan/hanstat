//! End-to-end conversion of arbitrary text: OpenCC proposal, model windows, V3.1 decisions.
//!
//! The source text is never modified. Paragraphs are split at `\n`, as in training. A paragraph whose
//! OpenCC output changes length or alignment keeps OpenCC's output and is counted in the statistics.
//! Characters outside the BMP become U+0001 for the model only and are copied through unchanged.
use std::path::Path;

use rayon::prelude::*;

use crate::bundle::Bundle;
use crate::lexicon::Lexicon;
use crate::model::{Model, Prediction, TokenCache};
use crate::opencc::{OpenCC, Span};
use crate::policy::{Policy, Record, book_names, infer, source_hints};
use crate::{Direction, Error, LENGTH};

pub struct Converter {
    pub model: Model,
    /// Optional lexicon check after the model (s2tw); see `with_lexicon`.
    pub lexicon: Option<Lexicon>,
    opencc: [OpenCC; 2],
    policy: [Policy; 2],
}

/// Spelling of Taiwan free variants in Simplified→Traditional output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    /// Fold variants to their common covering form (臺→台, 祕→秘, 週→周 …; data/variants.tsv).
    #[default]
    Common,
    /// Leave the model's and OpenCC's choices as they are (mostly the MOE standard forms).
    Model,
}

const VARIANTS: &str = include_str!("../data/variants.tsv");

/// The one-way fold table from data/variants.tsv: (variant, covering form).
pub fn variants() -> Vec<(char, char)> {
    VARIANTS
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('\t');
            let v = f.next().and_then(|s| s.chars().next()).expect("variant");
            let c = f
                .next()
                .and_then(|s| s.chars().next())
                .expect("covering form");
            (v, c)
        })
        .collect()
}

const WORDS: &str = include_str!("../data/words.tsv");

static TABLE: std::sync::LazyLock<std::collections::HashMap<char, char>> =
    std::sync::LazyLock::new(|| variants().into_iter().collect());

/// The character part of `fold`.
pub fn fold_char(c: char) -> char {
    *TABLE.get(&c).unwrap_or(&c)
}

/// The word rules from data/words.tsv, longest first: (variant word, common word), equal lengths.
pub fn variant_words() -> Vec<(Vec<char>, Vec<char>)> {
    let mut words: Vec<(Vec<char>, Vec<char>)> = WORDS
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('\t');
            let v: Vec<char> = f.next().expect("variant word").chars().collect();
            let c: Vec<char> = f.next().expect("common word").chars().collect();
            assert_eq!(v.len(), c.len(), "words.tsv: {l}");
            (v, c)
        })
        .collect();
    words.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
    words
}

/// The common-forms style for Simplified→Traditional output (`variants.fold_text` in Python):
/// characters first, then words left to right, longest match first. One character for one character.
/// Never apply it to Simplified output, where 着 is a real decision.
pub fn fold(text: &str) -> String {
    static RULES: std::sync::LazyLock<Vec<(Vec<char>, Vec<char>)>> =
        std::sync::LazyLock::new(variant_words);
    let mut chars: Vec<char> = text.chars().map(fold_char).collect();
    let mut i = 0;
    while i < chars.len() {
        match RULES.iter().find(|(v, _)| chars[i..].starts_with(v)) {
            Some((v, c)) => {
                chars[i..i + v.len()].copy_from_slice(c);
                i += v.len();
            }
            None => i += 1,
        }
    }
    chars.into_iter().collect()
}

pub struct Options {
    /// 128 reproduces the training layout. Smaller strides overlap windows and take each decision from
    /// the window where the character sits furthest from an edge.
    pub stride: usize,
    /// Source-script names locked to a target spelling of the same length.
    pub glossary: Vec<(String, String)>,
    /// Variant spelling for Simplified→Traditional output.
    pub style: Style,
    /// Run the lexicon check when the converter has one.
    pub lexicon: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            stride: 64,
            glossary: Vec::new(),
            style: Style::Common,
            lexicon: true,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub paragraphs: usize,
    pub opencc_only_paragraphs: usize,
    pub windows: usize,
    pub candidates: usize,
    pub changed_from_opencc: usize,
    pub lexicon_changes: usize,
}

pub struct Output {
    pub text: String,
    /// For each output character, the source character range `[start, end)` it came from.
    pub spans: Vec<Span>,
    pub stats: Stats,
}

fn code(c: char) -> u16 {
    if (c as u32) < 0x10000 { c as u16 } else { 1 }
}

struct Paragraph {
    start: usize,
    src: Vec<char>,
    base: Vec<char>,
    spans: Vec<Span>,
    modelled: bool,
    flat: usize,
}

impl Converter {
    pub fn load(model: &Path, dictionaries: &Path) -> Result<Converter, Error> {
        let opencc = [
            OpenCC::load(dictionaries, Direction::S2tw)?,
            OpenCC::load(dictionaries, Direction::Tw2s)?,
        ];
        Converter::from_parts(Model::load(model)?, opencc)
    }

    /// The converter from a bundle (`bundle::pack`): model, OpenCC dictionaries and lexicon check.
    pub fn from_bundle(compressed: &[u8]) -> Result<Converter, Error> {
        let b = Bundle::unpack(compressed)?;
        let read = |name: &str| -> Result<String, Error> {
            Ok(b.text(&format!("opencc/{name}.txt"))?.to_owned())
        };
        let opencc = [
            OpenCC::from_texts(&read, Direction::S2tw)?,
            OpenCC::from_texts(&read, Direction::Tw2s)?,
        ];
        let model = Model::from_npz(b.get("model-int8.npz").ok_or("bundle lacks the model")?)?;
        let mut c = Converter::from_parts(model, opencc)?;
        if let Ok(colloc) = b.text("lexicon-colloc.tsv") {
            let words = b.text("lexicon-words.txt").unwrap_or("");
            c.lexicon = Some(Lexicon::from_texts(words, colloc)?);
        }
        Ok(c)
    }

    /// The converter compiled into the app (data/converter.bin.zst).
    #[cfg(feature = "embedded")]
    pub fn embedded() -> Result<Converter, Error> {
        Converter::from_bundle(crate::EMBEDDED)
    }

    /// Process-wide cached instance of [`Converter::embedded`], avoiding
    /// repeated zstd decompression and GRU weight parsing (~95 ms desktop /
    /// ~250–350 ms mobile per call).
    #[cfg(feature = "embedded")]
    pub fn embedded_shared() -> Result<&'static Converter, Error> {
        static SHARED: std::sync::OnceLock<Converter> = std::sync::OnceLock::new();
        if let Some(conv) = SHARED.get() {
            return Ok(conv);
        }
        let built = Converter::embedded()?;
        Ok(SHARED.get_or_init(|| built))
    }

    fn from_parts(model: Model, opencc: [OpenCC; 2]) -> Result<Converter, Error> {
        let policy = [
            Policy::from_json(&model.config["policy"]["s2tw"])?,
            Policy::from_json(&model.config["policy"]["tw2s"])?,
        ];
        Ok(Converter {
            opencc,
            policy,
            model,
            lexicon: None,
        })
    }

    /// Adds the lexicon check (files from `lexicon_check.py --export`).
    pub fn with_lexicon(mut self, dir: &Path) -> Result<Converter, Error> {
        self.lexicon = Some(Lexicon::load(dir)?);
        Ok(self)
    }

    /// Lexicon check over one paragraph's candidates `(index, score)`, ascending, in folded text.
    fn check_paragraph(&self, lexicon: &Lexicon, p: &mut Paragraph, at: &[(usize, f32)]) -> usize {
        let mut folded: Vec<char> = fold(&p.base.iter().collect::<String>()).chars().collect();
        let mut changes = 0;
        for &(i, score) in at {
            if score > lexicon.max_score {
                continue;
            }
            let raw: Vec<char> = self
                .model
                .options(Direction::S2tw, code(p.src[i]))
                .iter()
                .filter(|&&o| o != 0)
                .filter_map(|&o| char::from_u32(o as u32))
                .collect();
            let mut options: Vec<char> = Vec::new();
            for &o in &raw {
                let f = fold_char(o);
                if !options.contains(&f) {
                    options.push(f);
                }
            }
            if options.len() < 2 {
                continue;
            }
            if let Some(w) = lexicon.check(&folded, i, folded[i], &options, p.src[i]) {
                folded[i] = w;
                p.base[i] = raw
                    .iter()
                    .copied()
                    .find(|&o| o == w)
                    .or_else(|| raw.iter().copied().find(|&o| fold_char(o) == w))
                    .unwrap_or(w);
                changes += 1;
            }
        }
        changes
    }

    pub fn opencc(&self, d: Direction) -> &OpenCC {
        &self.opencc[d as usize]
    }

    pub fn policy(&self, d: Direction) -> &Policy {
        &self.policy[d as usize]
    }

    /// Model outputs for one window of source and OpenCC codes at the given offsets (ascending).
    fn window(
        &self,
        d: Direction,
        cache: &TokenCache,
        src: &[u16; LENGTH],
        base: &[u16; LENGTH],
        names: &[bool; LENGTH],
        at: &[usize],
    ) -> Vec<Prediction> {
        let (logits, gates) = self.model.forward_fast(src, d, cache, *at.last().unwrap());
        at.iter()
            .map(|&t| {
                self.model
                    .predict(d, src[t], base[t], names[t], logits[t], gates[t])
            })
            .collect()
    }

    pub fn convert(&self, text: &str, d: Direction, options: &Options) -> Output {
        let chars: Vec<char> = text.chars().collect();
        let mut stats = Stats::default();
        let mut paragraphs = Vec::new();
        let mut flat = 0;
        let mut start = 0;
        for piece in chars.split(|&c| c == '\n') {
            let (base, spans) = self.opencc[d as usize].convert_aligned(piece);
            let modelled = base.len() == piece.len()
                && spans
                    .iter()
                    .enumerate()
                    .all(|(i, s)| *s == (i as u32, i as u32 + 1));
            stats.paragraphs += 1;
            stats.opencc_only_paragraphs += usize::from(!modelled && !piece.is_empty());
            paragraphs.push(Paragraph {
                start,
                src: piece.to_vec(),
                base,
                spans,
                modelled,
                flat,
            });
            if modelled {
                flat += piece.len().div_ceil(LENGTH) * LENGTH;
            }
            start += piece.len() + 1;
        }
        // Book-level evidence uses the training layout: non-overlapping windows per paragraph.
        let mut src_flat = vec![0u16; flat];
        for p in paragraphs.iter().filter(|p| p.modelled) {
            for (i, &c) in p.src.iter().enumerate() {
                src_flat[p.flat + i] = code(c);
            }
        }
        let keys: Vec<String> = options.glossary.iter().map(|(k, _)| k.clone()).collect();
        let names = book_names(&src_flat, &keys);
        let hints = source_hints(&src_flat, LENGTH, d);
        let locked = lock(&src_flat, &options.glossary);

        // Assign every candidate to a window, then run the windows in parallel.
        let stride = options.stride.clamp(1, LENGTH);
        let mut jobs: Vec<(usize, usize, Vec<usize>)> = Vec::new(); // (paragraph, window start, offsets)
        let mut order: Vec<(usize, usize)> = Vec::new(); // (paragraph, char index) in book order
        for (pi, p) in paragraphs.iter().enumerate().filter(|(_, p)| p.modelled) {
            let len = p.src.len();
            let mut starts = vec![0];
            while starts.last().unwrap() + LENGTH < len {
                starts.push(starts.last().unwrap() + stride);
            }
            let first = jobs.len();
            jobs.extend(starts.iter().map(|&s| (pi, s, Vec::new())));
            for (i, &ch) in p.src.iter().enumerate() {
                if !self.model.is_candidate(d, code(ch)) {
                    continue;
                }
                let best = starts
                    .iter()
                    .enumerate()
                    .filter(|&(_, &s)| s <= i && i < s + LENGTH)
                    .max_by_key(|&(k, &s)| ((i - s).min(s + LENGTH - 1 - i), std::cmp::Reverse(k)))
                    .map(|(k, _)| k)
                    .unwrap();
                jobs[first + best].2.push(i);
                order.push((pi, i));
            }
        }
        jobs.retain(|j| !j.2.is_empty());
        stats.windows = jobs.len();
        let cache = self.model.token_cache(chars.iter().map(|&c| code(c)));
        let results: Vec<Vec<Prediction>> = jobs
            .par_iter()
            .map(|(pi, s, at)| {
                let p = &paragraphs[*pi];
                let (mut src, mut base, mut named) =
                    ([0u16; LENGTH], [0u16; LENGTH], [false; LENGTH]);
                for t in 0..LENGTH.min(p.src.len() - s) {
                    src[t] = code(p.src[s + t]);
                    base[t] = code(p.base[s + t]);
                    named[t] = names[p.flat + s + t] != 0;
                }
                let local: Vec<usize> = at.iter().map(|i| i - s).collect();
                self.window(d, &cache, &src, &base, &named, &local)
            })
            .collect();
        let mut found = std::collections::HashMap::new();
        for ((pi, _, at), preds) in jobs.iter().zip(results) {
            for (&i, pred) in at.iter().zip(preds) {
                found.insert((*pi, i), pred);
            }
        }
        let mut records = Vec::with_capacity(order.len());
        let (mut record_hints, mut record_locks) = (Vec::new(), Vec::new());
        for &(pi, i) in &order {
            let p = &paragraphs[pi];
            let k = p.flat + i;
            let pred = found[&(pi, i)];
            records.push(Record {
                book: 0,
                name: names[k],
                source: code(p.src[i]),
                base: code(p.base[i]),
                pred: pred.pred,
                score: pred.score,
                gate: pred.gate,
                supported: pred.supported,
            });
            record_hints.push(hints[k]);
            record_locks.push(locked[k]);
        }
        let decisions = infer(
            &records,
            &self.policy[d as usize],
            Some(&record_hints),
            Some(&record_locks),
        );
        stats.candidates = records.len();
        let mut checks: Vec<Vec<(usize, f32)>> = vec![Vec::new(); paragraphs.len()];
        for (&(pi, i), r) in order.iter().zip(&records) {
            checks[pi].push((i, r.score));
        }
        for ((pi, i), out) in order.into_iter().zip(decisions) {
            let p = &mut paragraphs[pi];
            if out != code(p.base[i]) {
                stats.changed_from_opencc += 1;
                p.base[i] = char::from_u32(out as u32).unwrap_or(p.base[i]);
            }
        }
        if let (Direction::S2tw, true, Some(lexicon)) = (d, options.lexicon, &self.lexicon) {
            for (p, at) in paragraphs.iter_mut().zip(&checks) {
                if !at.is_empty() {
                    stats.lexicon_changes += self.check_paragraph(lexicon, p, at);
                }
            }
        }
        if d == Direction::Tw2s {
            for p in paragraphs.iter_mut().filter(|p| !p.modelled) {
                keep_zhu(p);
            }
        }
        let (mut text, mut spans) = (
            String::with_capacity(chars.len() * 3),
            Vec::with_capacity(chars.len()),
        );
        for (n, p) in paragraphs.iter().enumerate() {
            if n > 0 {
                text.push('\n');
                spans.push((p.start as u32 - 1, p.start as u32));
            }
            text.extend(&p.base);
            spans.extend(
                p.spans
                    .iter()
                    .map(|&(a, b)| (a + p.start as u32, b + p.start as u32)),
            );
        }
        // One character for one character, so spans stay valid.
        let text = if d == Direction::S2tw && options.style == Style::Common {
            fold(&text)
        } else {
            text
        };
        Output { text, spans, stats }
    }
}

/// OpenCC 1.4.2 tw2s writes 着 in 土著, 卓著 and 原著, which the model gets right (unseen: 81/81) but
/// paragraphs that skip the model would keep. Only those three: 編著 (編著辮子), 譯著 (翻譯著) and 著有
/// (隨著有, 46 of 47 on unseen) are 着 too often to fix by rule, and 還原著/復原著 are 着.
fn keep_zhu(p: &mut Paragraph) {
    for (j, &(a, b)) in p.spans.iter().enumerate() {
        let s = a as usize;
        if p.base[j] != '着' || b != a + 1 || s == 0 || p.src[s] != '著' {
            continue;
        }
        let before = p.src[s - 1];
        let restored =
            before == '原' && s >= 2 && matches!(p.src[s - 2], '還' | '还' | '復' | '复');
        if matches!(before, '土' | '卓' | '原') && !restored {
            p.base[j] = '著';
        }
    }
}

/// `evaluate_v2.names_and_overrides` glossary locks over the flattened source.
fn lock(src: &[u16], glossary: &[(String, String)]) -> Vec<u16> {
    let mut locked = vec![0u16; src.len()];
    let mut entries: Vec<&(String, String)> = glossary
        .iter()
        .filter(|(k, v)| !k.is_empty() && k.chars().count() == v.chars().count())
        .collect();
    if entries.is_empty() {
        return locked;
    }
    entries.sort_by_key(|(k, _)| std::cmp::Reverse(k.chars().count()));
    let text: Vec<char> = src
        .iter()
        .map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
        .collect();
    let mut i = 0;
    while i < text.len() {
        let hit = entries.iter().find(|(k, _)| {
            let k: Vec<char> = k.chars().collect();
            text[i..].starts_with(&k)
        });
        match hit {
            Some((k, v)) => {
                for (j, c) in v.chars().enumerate() {
                    locked[i + j] = code(c);
                }
                i += k.chars().count();
            }
            None => i += 1,
        }
    }
    locked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(src: &str, base: &str) -> String {
        let src: Vec<char> = src.chars().collect();
        let base: Vec<char> = base.chars().collect();
        let spans = (0..src.len() as u32).map(|i| (i, i + 1)).collect();
        let mut p = Paragraph {
            start: 0,
            src,
            base,
            spans,
            modelled: false,
            flat: 0,
        };
        keep_zhu(&mut p);
        p.base.into_iter().collect()
    }

    #[test]
    fn zhu_words_in_opencc_paragraphs() {
        assert_eq!(fixed("土著與原著卓著", "土着与原着卓着"), "土著与原著卓著");
        assert_eq!(
            fixed(
                "還原著現場，編著辮子，隨著有人",
                "还原着现场，编着辫子，随着有人"
            ),
            "还原着现场，编着辫子，随着有人"
        );
    }

    #[test]
    fn variants_fold_one_way() {
        assert_eq!(fold("臺灣週末祕密佈置周圍台風"), "台灣周末秘密布置周圍台風");
        assert_eq!(
            fold(
                "臺灣的計劃與規畫，我瞭解了，一目瞭然；傢俱櫃檯。舉手表示多重覆蓋國家俱樂部說明了"
            ),
            "台灣的計畫與規劃，我了解了，一目了然；家具櫃台。舉手表示多重覆蓋國家俱樂部說明了"
        );
        assert!(
            variants()
                .iter()
                .all(|&(v, c)| v != c && !variants().iter().any(|&(w, _)| w == c))
        );
    }
}
