//! Hybrid local-LLM segmentation review.
//!
//! Uses the shared local `Qwen3.5-4B` model ([`crate::llm`], [`models::STYLE_LLM`])
//! at the two exact leverage points where statistical/neural segmenters lack
//! semantic context, while keeping runtime to a few seconds per book on a GPU:
//!
//! 1. **Pre-segmentation name/term confirmation ([`confirm_names`]):**
//!    Reviews relaxed raw-text pre-discovery candidates ([`crate::discover::pre_discover_candidates`])
//!    with short context snippets from the book. Confirms missed character names,
//!    titles, places, organizations, and book-specific terms (`尚藥局`, `鈴麗公主`,
//!    `芙蓉公主`, `高侍衛`) *before* LTP runs, and vetoes statistical false
//!    positives (`谢谢观阅`, `话音未落`, `臉上浮現`).
//! 2. **Post-segmentation OOV cleanup ([`review`]):**
//!    Reviews surviving non-dictionary Han words (skipping user words, known
//!    words, and already-confirmed `auto_names`). Uses independent 1-token
//!    `A/B/C` logprob triage (zero autoregressive batch contagion) followed by
//!    independent single-word splitting of high-confidence non-words only.
//!    Every split is strictly validated (`pieces.concat() == original_token`),
//!    preserving Traditional script losslessly with zero risk of text corruption.

use crate::chars;
use crate::discover::PreCandidates;
use crate::lexicon;
use crate::llm::{self, PoolCall, Server, Task};
use crate::models::{LLAMA_CPP, STYLE_LLM};
use crate::script::{self, Variant};
use crate::style::Log;
use aho_corasick::AhoCorasick;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Bumped whenever the prompt, threshold, candidate selection, or parsing
/// changes so cached LLM-reviewed analyses are recomputed.
pub const VERSION: u32 = 3;

/// Maximum strict pre-discovered names checked for false-positive vetoing.
const MAX_STRICT_PRE: usize = 40;

/// Maximum relaxed pre-discovery candidates checked for proper-name confirmation.
const MAX_EXTRA_PRE: usize = 60;

/// Maximum surviving post-segmentation OOV tokens reviewed per book (after
/// skipping user words, known words, and already-confirmed `auto_names`).
pub const MAX_POST_CANDIDATES: usize = 150;

/// Minimum calibrated probability `P(C)` required to split a post-segmentation
/// OOV token (or veto a strict pre-discovered name).
const SPLIT_THRESHOLD: f64 = 0.65;

/// Minimum `P(A)` required to confirm a relaxed pre-discovery candidate as a
/// proper name / title / place / organization (which is added to `auto_names`
/// and therefore excluded from vocabulary difficulty).
const CONFIRM_PROPER_THRESHOLD: f64 = 0.65;

/// Items processed per pool lease so interactive Reader translations can
/// preempt between short (~0.3s) slices.
const LEASE_CHUNK: usize = 20;

/// Context characters kept on each side of a candidate in its snippet.
const SNIPPET_RADIUS: usize = 12;

/// Identifier hashed into the analysis cache key when LLM review is enabled.
pub fn method() -> &'static str {
    static METHOD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    METHOD.get_or_init(|| format!("{}/v{VERSION}", STYLE_LLM.id))
}

/// Whether `llama.cpp` has a build for this platform.
pub fn supported() -> bool {
    llm::supported()
}

/// Bytes still to download (`llama.cpp` + `Qwen3.5-4B`), or 0 if both are cached.
pub fn download_size() -> u64 {
    Task::Style.download_size()
}

/// Whether both `llama.cpp` and `Qwen3.5-4B` are already cached on disk.
pub fn models_ready() -> bool {
    LLAMA_CPP.is_cached() && STYLE_LLM.is_cached()
}

/// Download `llama.cpp` and `Qwen3.5-4B` if missing, reporting cumulative
/// `(done_bytes, total_bytes)`.
pub fn ensure_models(progress: &(dyn Fn(u64, u64) + Sync)) -> Result<(), String> {
    if download_size() == 0 {
        return Ok(());
    }
    Task::Style.download(progress)
}

/// Summary persisted in the analysis cache so `Report::notes` stays accurate on
/// cache hits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewStats {
    #[serde(default)]
    pub names_added: u32,
    #[serde(default)]
    pub names_vetoed: u32,
    pub reviewed: u32,
    pub split: u32,
}

const REVIEWED: &str = "Local AI segmentation review (Qwen3.5-4B): ";

/// Whether a book's `llm_note` tells of a review that was done, not of one
/// that was skipped.
pub fn was_reviewed(note: Option<&str>) -> bool {
    note.is_some_and(|n| n.starts_with(REVIEWED))
}

impl ReviewStats {
    pub fn note(self) -> String {
        let mut parts = Vec::new();
        if self.names_added > 0 {
            parts.push(format!("confirmed {} extra names/terms", self.names_added));
        }
        if self.names_vetoed > 0 {
            parts.push(format!("vetoed {} non-names", self.names_vetoed));
        }
        parts.push(format!("split {} glued phrases/fragments", self.split));
        format!(
            "{REVIEWED}{} ({} candidates checked).",
            parts.join(", "),
            self.reviewed
        )
    }
}

/// Result of pre-segmentation name/term confirmation ([`confirm_names`]).
#[derive(Clone, Debug, Default)]
pub struct ConfirmOutcome {
    pub names: Vec<String>,
    pub added: u32,
    pub vetoed: u32,
    pub reviewed: u32,
    pub applied: bool,
    pub note: Option<String>,
}

/// Result of post-segmentation OOV review ([`review`]).
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// Original token → validated replacement pieces (2+ non-empty pieces whose
    /// concatenation equals the original token character-for-character).
    pub pieces: HashMap<String, Vec<String>>,
    /// Counts for `Report::notes` and the analysis cache.
    pub stats: ReviewStats,
    /// `true` if the review completed (even when 0 words were split); `false`
    /// if skipped due to missing model, low memory, or server failure.
    pub applied: bool,
    /// Human-readable note for `Report::notes`.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    orig: String,
    folded: String,
    count: u32,
    snippet: String,
}

/// Fold Traditional → Simplified 1-char-to-1-char for the LLM prompt (matching
/// `style::in_simplified`, including `著` → `着` for Traditional books).
fn fold_for_llm(s: &str, traditional: bool) -> String {
    if !traditional {
        return s.to_owned();
    }
    let folded = script::fold_t2s(s);
    if folded.contains('著') {
        folded.replace('著', "着")
    } else {
        folded
    }
}

fn attach_snippets(
    picked: Vec<(String, u32)>,
    text: &[String],
    variant: Variant,
) -> Vec<Candidate> {
    if picked.is_empty() {
        return Vec::new();
    }
    let traditional = variant == Variant::Traditional;
    let snippets = extract_snippets(&picked, text);
    picked
        .into_iter()
        .zip(snippets)
        .map(|((orig, count), snippet)| {
            let folded = fold_for_llm(&orig, traditional);
            let snippet = fold_for_llm(&snippet, traditional);
            Candidate {
                orig,
                folded,
                count,
                snippet,
            }
        })
        .collect()
}

/// Select non-dictionary Han words worth reviewing after baseline segmentation
/// and attach one short context snippet per word from `text`.
fn select_post_candidates(
    counts: &HashMap<String, u32>,
    skip_folded: &HashSet<String>,
    text: &[String],
    variant: Variant,
) -> Vec<Candidate> {
    let mut picked: Vec<(String, u32)> = counts
        .iter()
        .filter_map(|(w, &n)| {
            let len = w.chars().count();
            if !(2..=8).contains(&len) || !w.chars().all(chars::is_han) {
                return None;
            }
            let folded_key = script::fold_t2s(w);
            if skip_folded.contains(&folded_key) {
                return None;
            }
            if lexicon::is_dictionary_word(w) {
                return None;
            }
            Some((w.clone(), n))
        })
        .collect();

    // Highest frequency first among remaining non-auto-name OOVs so the most
    // impactful glued phrases and fragments are reviewed first.
    picked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    picked.truncate(MAX_POST_CANDIDATES);
    attach_snippets(picked, text, variant)
}

/// Find one tight context snippet (±[`SNIPPET_RADIUS`] chars) for each
/// candidate in a single overlapping Aho-Corasick pass over `text`.
fn extract_snippets(picked: &[(String, u32)], text: &[String]) -> Vec<String> {
    let mut snippets = vec![String::new(); picked.len()];
    let patterns: Vec<&str> = picked.iter().map(|(w, _)| w.as_str()).collect();
    let Ok(ac) = AhoCorasick::new(&patterns) else {
        return snippets;
    };
    let mut remaining = picked.len();
    for para in text {
        if remaining == 0 {
            break;
        }
        for m in ac.find_overlapping_iter(para) {
            let idx = m.pattern().as_usize();
            if !snippets[idx].is_empty() {
                continue;
            }
            snippets[idx] = clip_snippet(para, m.start(), m.end());
            remaining -= 1;
            if remaining == 0 {
                break;
            }
        }
    }
    snippets
}

/// Extract up to [`SNIPPET_RADIUS`] characters before `start` and after `end`,
/// collapsing internal whitespace and newlines.
fn clip_snippet(para: &str, start: usize, end: usize) -> String {
    let prefix: String = para[..start]
        .chars()
        .rev()
        .take(SNIPPET_RADIUS)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let suffix: String = para[end..].chars().take(SNIPPET_RADIUS).collect();
    let raw = format!("{prefix}{}{suffix}", &para[start..end]);
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

const TRIAGE_SYSTEM: &str = "\
你是中文小说分词复核助手。给定一个候选词和它在书中的上下文，请将它归为以下三类之一，只输出一个大写字母（A、B 或 C）：

A（专有名词，保留）：人名、姓氏加称谓/职务、昵称、外号、地名、机构、学校、建筑、书名、作品专有设定词。
例：池唐、柯老师、赵律师、梁志兴、副队、高侍卫、铃丽公主、四夫人、育奋、南湾、燕公大、致远楼、尚药局、翡翠宫、画册计划、魔虫人间。

B（独立词条，保留）：真实自然的汉语词、成语、四字格、叠词/拟声词、具体事物或固定复合词。
例：奶茶渍、拇指琴、储物间、证物袋、压迫感、升学率、羽毛球拍、烟草叶、杂粮粥、坏心眼、试毒、小丫头、故技重施、不堪重负、面无表情、老老实实、点点头、哒哒。

C（应拆分的非词，拆分）：
1. 切坏的残缺片段或半截成语（如：怀好意、左突右、鹅毛大、题册、忍笑忍、身乏术）；
2. 临时组合的动宾/动补/偏正短语、动词+到/上/进、动作描写句段、作者套话（如：板起脸、垂下眼、眯起眼、闭上眼、皱起眉、余光瞥、敲桌子、一摊手、一棒子、大尾巴、脸上浮现、叹了口气、低头致意、附带一提、分配到、危害到、衣带上、扔进、谢谢观阅、不瞒你说）；
3. 人名或代词与周围词粘连（如：池唐笑、他爸、你大爷、嘿嘿笑）。

只输出 A、B 或 C，不要输出任何其他字符。";

const SPLIT_SYSTEM: &str = "\
你是中文分词拆分助手。给定的词条是一个切坏的片段、粘连词或临时短语，请用斜杠 / 将它拆成自然合理的词语。
规则：
- 只输出拆分结果（如“板起/脸”），不要解释或多余文字。
- 各部分拼起来必须与原词逐字完全一致，不得增删改字。
- 尽量保留其中的真实双字词，不要把完整词语拆成单字（除非本身就是单字词或残缺片段）。

示例：
怀好意 -> 怀/好意
左突右 -> 左/突/右
板起脸 -> 板起/脸
垂下眼 -> 垂下/眼
余光瞥 -> 余光/瞥
分配到 -> 分配/到
衣带上 -> 衣带/上
一摊手 -> 一/摊手
谢谢观阅 -> 谢谢/观阅
不瞒你说 -> 不瞒/你说";

fn triage_request(c: &Candidate) -> serde_json::Value {
    let user = if c.snippet.is_empty() {
        format!("词：{}\n分类：", c.folded)
    } else {
        format!("词：{}\n上下文：{}\n分类：", c.folded, c.snippet)
    };
    serde_json::json!({
        "messages": [
            {"role": "system", "content": TRIAGE_SYSTEM},
            {"role": "user", "content": user},
        ],
        "max_tokens": 1,
        "temperature": 0.0,
        "logprobs": true,
        "top_logprobs": 10,
        "cache_prompt": true,
        "chat_template_kwargs": {"enable_thinking": false},
    })
}

fn split_request(c: &Candidate) -> serde_json::Value {
    let user = if c.snippet.is_empty() {
        format!("词：{}\n拆分：", c.folded)
    } else {
        format!("词：{}\n上下文：{}\n拆分：", c.folded, c.snippet)
    };
    serde_json::json!({
        "messages": [
            {"role": "system", "content": SPLIT_SYSTEM},
            {"role": "user", "content": user},
        ],
        "max_tokens": 24,
        "temperature": 0.0,
        "cache_prompt": true,
        "chat_template_kwargs": {"enable_thinking": false},
    })
}

/// Extract normalized `(p_a, p_b, p_c)` from a single-token logprobs response.
/// Returns `None` if the `A`/`B`/`C` probability mass is below 0.5.
fn parse_triage_probs(resp: &serde_json::Value) -> Option<(f64, f64, f64)> {
    let top = resp["choices"][0]["logprobs"]["content"][0]["top_logprobs"].as_array()?;
    let (mut pa, mut pb, mut pc) = (0.0f64, 0.0f64, 0.0f64);
    for t in top {
        let (Some(tok), Some(lp)) = (t["token"].as_str(), t["logprob"].as_f64()) else {
            continue;
        };
        let p = lp.exp();
        match tok.trim() {
            "A" | "a" => pa += p,
            "B" | "b" => pb += p,
            "C" | "c" => pc += p,
            _ => {}
        }
    }
    let mass = pa + pb + pc;
    if mass < 0.5 {
        return None;
    }
    Some((pa / mass, pb / mass, pc / mass))
}

/// Map validated Simplified `folded_pieces` back onto the original candidate's
/// characters (preserving Traditional script losslessly).
fn map_to_original(orig: &str, folded_pieces: &[&str]) -> Option<Vec<String>> {
    let chars: Vec<char> = orig.chars().collect();
    let mut out = Vec::with_capacity(folded_pieces.len());
    let mut at = 0;
    for p in folded_pieces {
        let n = p.chars().count();
        if n == 0 || at + n > chars.len() {
            return None;
        }
        out.push(chars[at..at + n].iter().collect());
        at += n;
    }
    if at == chars.len() && out.len() >= 2 {
        Some(out)
    } else {
        None
    }
}

/// Parse one candidate's split reply (e.g. `"板起/脸"` or `"板起脸 -> 板起/脸"`).
/// Returns `Some(pieces)` only if 2+ non-empty all-Han pieces strictly tile the
/// original candidate character-for-character.
fn parse_single_split(raw: &str, cand: &Candidate) -> Option<Vec<String>> {
    let first = raw.lines().find(|l| !l.trim().is_empty())?.trim();
    let rhs = first
        .rsplit_once("->")
        .or_else(|| first.rsplit_once('→'))
        .or_else(|| first.rsplit_once('='))
        .or_else(|| first.rsplit_once('＝'))
        .or_else(|| first.rsplit_once(':'))
        .or_else(|| first.rsplit_once('：'))
        .map_or(first, |(_, r)| r)
        .trim();
    if rhs.is_empty() || rhs.eq_ignore_ascii_case("KEEP") || rhs == cand.folded {
        return None;
    }
    let pieces: Vec<&str> = rhs
        .split(['/', '／', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if pieces.len() < 2 || !pieces.iter().all(|p| p.chars().all(chars::is_han)) {
        return None;
    }
    if pieces.concat() != cand.folded {
        return None;
    }
    map_to_original(&cand.orig, &pieces)
}

fn triage_chunk(
    server: &Server,
    chunk: &[Candidate],
    cancel: &AtomicBool,
) -> Result<Vec<(usize, f64, f64, f64)>, String> {
    let mut out = Vec::with_capacity(chunk.len());
    for (i, c) in chunk.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let v = server.chat_json(&triage_request(c))?;
        let (pa, pb, pc) = parse_triage_probs(&v).unwrap_or((0.0, 1.0, 0.0));
        out.push((i, pa, pb, pc));
    }
    Ok(out)
}

fn split_chunk(
    server: &Server,
    chunk: &[&Candidate],
    cancel: &AtomicBool,
) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut out = Vec::new();
    for c in chunk {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let v = server.chat_json(&split_request(c))?;
        if let Some(content) = v["choices"][0]["message"]["content"].as_str()
            && let Some(ps) = parse_single_split(content, c)
        {
            out.push((c.orig.clone(), ps));
        }
    }
    Ok(out)
}

fn precheck_unavailable() -> Option<String> {
    if !supported() {
        return Some(
            "Local AI segmentation review skipped: llama.cpp has no build for this platform."
                .to_owned(),
        );
    }
    if !models_ready() {
        return Some(
            "Local AI segmentation review skipped: Qwen3.5-4B model is not downloaded yet."
                .to_owned(),
        );
    }
    None
}

enum TriageRun {
    Done(Vec<(f64, f64, f64)>, String),
    Skipped(String),
}

/// Run 1-token A/B/C triage over `candidates` in short pool leases.
fn run_triage(
    candidates: &[Candidate],
    cancel: &AtomicBool,
    on_starting: &(dyn Fn() + Sync),
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<TriageRun, String> {
    let total = candidates.len();
    let log = Log::default();
    let mut scores = Vec::with_capacity(total);
    let mut placement = String::new();
    let mut done = 0usize;
    on_progress(0, total);

    for chunk in candidates.chunks(LEASE_CHUNK) {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::analyze::CANCELLED.to_owned());
        }
        let call = llm::with_shared_server(
            Task::Style,
            cancel,
            &log,
            on_starting,
            |_| {},
            |server| triage_chunk(server, chunk, cancel),
        );
        match call {
            PoolCall::Ok(res, info) => {
                if placement.is_empty() {
                    placement = info.placement.unwrap_or_else(|| "CPU".to_owned());
                }
                for (_, pa, pb, pc) in res {
                    scores.push((pa, pb, pc));
                }
            }
            PoolCall::Cancelled => return Err(crate::analyze::CANCELLED.to_owned()),
            PoolCall::InsufficientMemory(why) => {
                return Ok(TriageRun::Skipped(format!(
                    "Local AI segmentation review skipped (not enough free memory: {why}); showing baseline segmentation."
                )));
            }
            PoolCall::ServerFailed(e) | PoolCall::AppErr(e) => {
                let brief = e.lines().next().unwrap_or(&e);
                return Ok(TriageRun::Skipped(format!(
                    "Local AI segmentation review skipped ({brief}); showing baseline segmentation."
                )));
            }
        }
        done += chunk.len();
        on_progress(done, total);
    }
    Ok(TriageRun::Done(scores, placement))
}

/// Whether a relaxed pre-discovery candidate should be confirmed as a forced
/// proper name / place / title / organization before segmentation runs.
/// Only proper nouns (`A`) are promoted so general vocabulary (`B`) is never
/// accidentally excluded from learner difficulty counts.
fn should_confirm_extra(pa: f64, pc: f64) -> bool {
    pa >= CONFIRM_PROPER_THRESHOLD && pc <= 0.15
}

/// Pass 1 (pre-segmentation): confirm missed book names/titles/places/terms
/// from `pre.extra` and veto statistical false positives in `pre.strict`.
///
/// On runtime unavailability (missing model, low memory, server failure),
/// returns `applied = false` with `names = pre.strict` (baseline behavior).
#[allow(clippy::too_many_arguments)]
pub fn confirm_names(
    pre: &PreCandidates,
    text: &[String],
    variant: Variant,
    cancel: &AtomicBool,
    on_starting: &(dyn Fn() + Sync),
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<ConfirmOutcome, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::analyze::CANCELLED.to_owned());
    }
    let fallback_names: Vec<String> = pre.strict.iter().map(|(w, _)| w.clone()).collect();
    if let Some(note) = precheck_unavailable() {
        return Ok(ConfirmOutcome {
            names: fallback_names,
            applied: false,
            note: Some(note),
            ..ConfirmOutcome::default()
        });
    }

    let strict_check_n = pre.strict.len().min(MAX_STRICT_PRE);
    let extra_check_n = pre.extra.len().min(MAX_EXTRA_PRE);
    if strict_check_n == 0 && extra_check_n == 0 {
        return Ok(ConfirmOutcome {
            names: fallback_names,
            applied: true,
            ..ConfirmOutcome::default()
        });
    }

    let mut to_check: Vec<(String, u32)> = Vec::with_capacity(strict_check_n + extra_check_n);
    to_check.extend(pre.strict.iter().take(strict_check_n).cloned());
    to_check.extend(pre.extra.iter().take(extra_check_n).cloned());
    let candidates = attach_snippets(to_check, text, variant);

    let debug = std::env::var_os("HANSTAT_SEG_LLM_DEBUG").is_some();
    let t0 = Instant::now();
    let (scores, placement) = match run_triage(&candidates, cancel, on_starting, on_progress)? {
        TriageRun::Done(s, p) => (s, p),
        TriageRun::Skipped(skip_note) => {
            return Ok(ConfirmOutcome {
                names: fallback_names,
                applied: false,
                note: Some(skip_note),
                ..ConfirmOutcome::default()
            });
        }
    };

    let mut names = Vec::with_capacity(pre.strict.len() + extra_check_n);
    let mut vetoed = 0u32;
    let mut added = 0u32;

    for (i, ((pa, pb, pc), c)) in scores.iter().zip(&candidates).enumerate() {
        if i < strict_check_n {
            if *pc >= SPLIT_THRESHOLD {
                vetoed += 1;
                if debug {
                    eprintln!(
                        "  [pre] VETO  (c={:>3} A={:.2} B={:.2} C={:.2}) {}   [{}]",
                        c.count, pa, pb, pc, c.orig, c.snippet
                    );
                }
            } else {
                names.push(c.orig.clone());
            }
        } else if should_confirm_extra(*pa, *pc) {
            added += 1;
            names.push(c.orig.clone());
            if debug {
                eprintln!(
                    "  [pre] ADD   (c={:>3} A={:.2} B={:.2} C={:.2}) {}   [{}]",
                    c.count, pa, pb, pc, c.orig, c.snippet
                );
            }
        } else if debug && *pa >= 0.40 {
            eprintln!(
                "  [pre] SKIP  (c={:>3} A={:.2} B={:.2} C={:.2}) {}   [{}]",
                c.count, pa, pb, pc, c.orig, c.snippet
            );
        }
    }
    // Keep any strict names beyond MAX_STRICT_PRE untouched.
    for (w, _) in pre.strict.iter().skip(strict_check_n) {
        names.push(w.clone());
    }

    if debug {
        eprintln!(
            "[seg_llm:pre] ({placement}): checked {} ({strict_check_n} strict, {extra_check_n} extra), added {added}, vetoed {vetoed} in {:.2}s",
            candidates.len(),
            t0.elapsed().as_secs_f64()
        );
    }

    Ok(ConfirmOutcome {
        names,
        added,
        vetoed,
        reviewed: candidates.len() as u32,
        applied: true,
        note: None,
    })
}

/// Pass 2 (post-segmentation): review surviving non-dictionary Han tokens
/// (excluding `user_words`, `known_words`, and already-confirmed `auto_names`)
/// and split high-confidence fragments/glued phrases.
#[allow(clippy::too_many_arguments)]
pub fn review(
    counts: &HashMap<String, u32>,
    user_words: &[String],
    known_words: &[String],
    auto_names: &[String],
    text: &[String],
    variant: Variant,
    pre_stats: (u32, u32, u32),
    cancel: &AtomicBool,
    on_starting: &(dyn Fn() + Sync),
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Outcome, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::analyze::CANCELLED.to_owned());
    }
    if let Some(note) = precheck_unavailable() {
        return Ok(Outcome {
            applied: false,
            note: Some(note),
            ..Outcome::default()
        });
    }

    let skip_folded: HashSet<String> = user_words
        .iter()
        .chain(known_words)
        .chain(auto_names)
        .map(|w| script::fold_t2s(w))
        .collect();
    let candidates = select_post_candidates(counts, &skip_folded, text, variant);
    let total = candidates.len();
    let (names_added, names_vetoed, pre_reviewed) = pre_stats;
    if total == 0 {
        let stats = ReviewStats {
            names_added,
            names_vetoed,
            reviewed: pre_reviewed,
            split: 0,
        };
        return Ok(Outcome {
            pieces: HashMap::new(),
            stats,
            applied: true,
            note: Some(stats.note()),
        });
    }

    let debug = std::env::var_os("HANSTAT_SEG_LLM_DEBUG").is_some();
    let t_all = Instant::now();
    let (scores, placement) = match run_triage(&candidates, cancel, on_starting, on_progress)? {
        TriageRun::Done(s, p) => (s, p),
        TriageRun::Skipped(skip_note) => {
            return Ok(Outcome {
                applied: false,
                note: Some(skip_note),
                ..Outcome::default()
            });
        }
    };

    let mut flagged: Vec<&Candidate> = Vec::new();
    for ((pa, pb, pc), c) in scores.iter().zip(&candidates) {
        if *pc >= SPLIT_THRESHOLD {
            flagged.push(c);
            if debug {
                eprintln!(
                    "  [post] FLAG  (c={:>3} A={:.2} B={:.2} C={:.2}) {}   [{}]",
                    c.count, pa, pb, pc, c.orig, c.snippet
                );
            }
        } else if debug && *pc >= 0.35 {
            eprintln!(
                "  [post] HOLD  (c={:>3} A={:.2} B={:.2} C={:.2}) {}   [{}]",
                c.count, pa, pb, pc, c.orig, c.snippet
            );
        }
    }

    let t_triage = t_all.elapsed();
    let mut pieces = HashMap::new();
    let log = Log::default();

    // Split only the high-confidence flagged candidates, independently.
    for chunk in flagged.chunks(LEASE_CHUNK) {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::analyze::CANCELLED.to_owned());
        }
        let call = llm::with_shared_server(
            Task::Style,
            cancel,
            &log,
            on_starting,
            |_| {},
            |server| split_chunk(server, chunk, cancel),
        );
        match call {
            PoolCall::Ok(splits, _) => {
                for (orig, ps) in splits {
                    if debug {
                        eprintln!("  [post] SPLIT {orig} -> {}", ps.join("/"));
                    }
                    pieces.insert(orig, ps);
                }
            }
            PoolCall::Cancelled => return Err(crate::analyze::CANCELLED.to_owned()),
            PoolCall::InsufficientMemory(why) => {
                return Ok(Outcome {
                    applied: false,
                    note: Some(format!(
                        "Local AI segmentation review skipped (not enough free memory: {why}); showing baseline segmentation."
                    )),
                    ..Outcome::default()
                });
            }
            PoolCall::ServerFailed(e) | PoolCall::AppErr(e) => {
                let brief = e.lines().next().unwrap_or(&e);
                return Ok(Outcome {
                    applied: false,
                    note: Some(format!(
                        "Local AI segmentation review skipped ({brief}); showing baseline segmentation."
                    )),
                    ..Outcome::default()
                });
            }
        }
    }

    if debug {
        eprintln!(
            "[seg_llm:post] ({placement}): reviewed {total}, flagged {}, split {} in {:.2}s (triage {:.2}s, split {:.2}s)",
            flagged.len(),
            pieces.len(),
            t_all.elapsed().as_secs_f64(),
            t_triage.as_secs_f64(),
            (t_all.elapsed() - t_triage).as_secs_f64(),
        );
    }

    let stats = ReviewStats {
        names_added,
        names_vetoed,
        reviewed: pre_reviewed + total as u32,
        split: pieces.len() as u32,
    };
    Ok(Outcome {
        pieces,
        stats,
        applied: true,
        note: Some(stats.note()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(orig: &str, traditional: bool) -> Candidate {
        Candidate {
            orig: orig.into(),
            folded: fold_for_llm(orig, traditional),
            count: 3,
            snippet: String::new(),
        }
    }

    #[test]
    fn parses_triage_logprobs() {
        let v = serde_json::json!({"choices": [{"logprobs": {"content": [{"top_logprobs": [
            {"token": "C", "logprob": (0.85f64).ln()},
            {"token": "B", "logprob": (0.10f64).ln()},
            {"token": "A", "logprob": (0.05f64).ln()},
        ]}]}}]});
        let (pa, pb, pc) = parse_triage_probs(&v).unwrap();
        assert!((pc - 0.85).abs() < 1e-5);
        assert!((pb - 0.10).abs() < 1e-5);
        assert!((pa - 0.05).abs() < 1e-5);

        let bad = serde_json::json!({"choices": [{"logprobs": {"content": [{"top_logprobs": [
            {"token": "X", "logprob": (0.9f64).ln()},
        ]}]}}]});
        assert!(parse_triage_probs(&bad).is_none());
    }

    #[test]
    fn confirm_extra_accepts_only_proper_names_and_rejects_vocab_or_phrases() {
        assert!(should_confirm_extra(0.92, 0.02)); // 鈴麗公主
        assert!(should_confirm_extra(0.70, 0.00)); // 晨晨
        assert!(!should_confirm_extra(0.13, 0.01)); // 角落里 / 审讯室 (general vocab B)
        assert!(!should_confirm_extra(0.02, 0.88)); // 臉上浮現 (phrase C)
    }

    #[test]
    fn parses_single_split_and_rejects_corrupted_output() {
        let c = cand("板起脸", false);
        assert_eq!(
            parse_single_split("板起/脸", &c),
            Some(vec!["板起".into(), "脸".into()])
        );
        assert_eq!(
            parse_single_split("板起脸 -> 板/起/脸", &c),
            Some(vec!["板".into(), "起".into(), "脸".into()])
        );
        assert_eq!(parse_single_split("板起/来了", &c), None);
        assert_eq!(parse_single_split("板起脸", &c), None);
        assert_eq!(parse_single_split("KEEP", &c), None);
    }

    #[test]
    fn maps_traditional_splits_losslessly_back_to_original_script() {
        let c1 = cand("板著臉", true);
        assert_eq!(c1.folded, "板着脸");
        assert_eq!(
            parse_single_split("板着/脸", &c1),
            Some(vec!["板著".into(), "臉".into()])
        );
        let c2 = cand("衣帶上", true);
        assert_eq!(
            parse_single_split("衣带/上", &c2),
            Some(vec!["衣帶".into(), "上".into()])
        );
    }

    #[test]
    fn select_post_candidates_skips_dict_and_confirmed_names_and_finds_overlapping_snippets() {
        let mut counts = HashMap::new();
        counts.insert("朋友".into(), 50); // normative dictionary -> skip
        counts.insert("张东".into(), 30); // OOV -> keep
        counts.insert("张东来".into(), 10); // overlapping OOV -> also gets snippet!
        counts.insert("自定义词".into(), 10); // user/auto_name -> skip
        counts.insert("啊".into(), 100); // 1 char -> skip
        counts.insert("A股".into(), 5); // non-Han -> skip

        let mut skip = HashSet::new();
        skip.insert("自定义词".into());
        let text = vec!["是他的狐朋狗友之一，张东来。".to_owned()];
        let cands = select_post_candidates(&counts, &skip, &text, Variant::Simplified);
        assert_eq!(cands.len(), 2);
        assert_eq!(cands[0].orig, "张东");
        assert!(cands[0].snippet.contains("张东"));
        assert_eq!(cands[1].orig, "张东来");
        assert!(cands[1].snippet.contains("张东来"));
    }
}
