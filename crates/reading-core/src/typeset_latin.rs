//! Print-grade Latin paragraph composition for English, German, French, and
//! Spanish, shared by the desktop (GPUI) and Android readers.
//!
//! Specifications (local copies in `docs/specs/`):
//! - W3C *Requirements for Latin Text Layout and Pagination* (`latinreq.html`
//!   §4.1 Hyphenation, §4.2 Justification, §6 Paragraphs and indentation)
//! - W3C *Latin Script Gap Analysis* (`latn-gap.html` §6.2 Quotes, §7.1 German
//!   compound hyphenation, §7.3 issue #43 French punctuation spacing)
//! - W3C *CSS Text Module Level 4* (`css-text-4.html` §6.3 Hyphenation limits,
//!   §7.5 `text-justify`, §8.4 `text-autospace`, §9.2.1 `hanging-punctuation`)
//! - Unicode *UAX #14* (`uax14.html`) line breaking

use crate::lang::Lang;
use crate::typeset::{Align, Cell, Composed, Fit, HyphenationMode, LatinOpts, Line, Opts};
use crate::uax50;
use std::ops::Range;

/// How a candidate line break behaves when chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BreakKind {
    /// Start or hard end of a segment (no hyphen drawn).
    Edge,
    /// Inter-word space (`U+0020`), explicit hyphen/dash/slash, or CJK boundary.
    Normal,
    /// Automatic (`hypher`) or explicit soft-hyphen (`U+00AD`) word split:
    /// draws a visual hyphen glyph at line end without mutating UTF-8 text.
    Hyphen,
}

#[derive(Clone, Copy, Debug)]
struct BreakPoint {
    idx: usize,
    kind: BreakKind,
}

/// Opening quotation marks that may hang into the start margin (CSS Text 4 §9.2.1)
/// and must not end a line (UAX #14 + `latn-gap` §6.2).
fn is_opening_quote(ch: char, lang: Lang) -> bool {
    match lang {
        Lang::De => matches!(ch, '„' | '‚' | '»' | '›' | '“' | '‘'),
        Lang::Fr | Lang::Es => matches!(ch, '«' | '‹' | '“' | '‘'),
        _ => matches!(ch, '“' | '‘' | '«' | '„'),
    }
}

/// Closing quotation marks that may hang into the end margin (CSS Text 4 §9.2.1)
/// and must not start a line (UAX #14 + `latn-gap` §6.2).
fn is_closing_quote(ch: char, lang: Lang) -> bool {
    match lang {
        Lang::De => matches!(ch, '“' | '‘' | '”' | '’' | '«' | '‹'),
        Lang::Fr | Lang::Es => matches!(ch, '»' | '›' | '”' | '’'),
        _ => matches!(ch, '”' | '’' | '»'),
    }
}

/// Optical margin left overhang for a line's first visible glyph (CSS Text 4 §9.2.1).
fn left_hang(cell: &Cell, lang: Lang, optical: bool) -> f32 {
    if !optical {
        return 0.0;
    }
    if is_opening_quote(cell.ch, lang) || matches!(cell.ch, '"' | '\'') {
        cell.w * 0.55
    } else if lang.is_es() && matches!(cell.ch, '¿' | '¡') {
        cell.w * 0.35
    } else {
        0.0
    }
}

/// Optical margin right overhang for a line's last visible glyph (or trailing hyphen).
fn right_hang(cell: &Cell, hyphenated: bool, hyphen_w: f32, lang: Lang, optical: bool) -> f32 {
    if !optical {
        return 0.0;
    }
    if hyphenated {
        return hyphen_w * 0.72;
    }
    match cell.ch {
        '-' | '\u{2010}' => cell.w * 0.72,
        '.' | ',' => cell.w * 0.55,
        ';' | ':' => cell.w * 0.30,
        c if is_closing_quote(c, lang) || matches!(c, '"' | '\'') => cell.w * 0.45,
        _ => 0.0,
    }
}

/// True when `ch` must never start a Latin line (UAX #14 + language quotes).
fn latin_no_start(ch: char, lang: Lang) -> bool {
    matches!(
        ch,
        '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '…' | '%' | '‰' | '°' | '’' | '”'
    ) || is_closing_quote(ch, lang)
        || (lang.is_id() && ch == '—')
}

/// True when `ch` must never end a Latin line (UAX #14 + language quotes).
fn latin_no_end(ch: char, lang: Lang) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '€' | '$' | '£' | '¥' | '§' | '№' | '¡' | '¿'
    ) || is_opening_quote(ch, lang)
}

fn hypher_lang(lang: Lang) -> Option<hypher::Lang> {
    match lang {
        Lang::En => Some(hypher::Lang::English),
        Lang::De => Some(hypher::Lang::German),
        Lang::Fr => Some(hypher::Lang::French),
        Lang::Es => Some(hypher::Lang::Spanish),
        _ => None,
    }
}

/// True if `word` at cell range `word_start..word_end` may be automatically
/// hyphenated under `latinreq` §4.1 / CSS Text 4 §6.3.4.
fn may_auto_hyphenate(cells: &[Cell], word_start: usize, word_end: usize, lang: Lang) -> bool {
    let char_len = word_end - word_start;
    if char_len < 6 {
        return false;
    }
    // Skip ALL-CAPS acronyms (`UNESCO`, `BUNDESBANK`).
    if cells[word_start..word_end]
        .iter()
        .all(|c| !c.ch.is_lowercase())
    {
        return false;
    }
    // In German, capitalized words are normal nouns and long compounds — always hyphenate them.
    if lang.is_de() {
        return true;
    }
    // In English & French, avoid hyphenating mid-sentence capitalized proper nouns
    // (sentence-initial capitalized words ARE eligible).
    if cells[word_start].ch.is_uppercase() {
        let mut prev = word_start;
        while prev > 0
            && (cells[prev - 1].ch.is_whitespace()
                || is_opening_quote(cells[prev - 1].ch, lang)
                || matches!(cells[prev - 1].ch, '"' | '\'' | '(' | '—' | '–' | '¿' | '¡'))
        {
            prev -= 1;
        }
        if prev == 0 {
            return true;
        }
        return matches!(cells[prev - 1].ch, '.' | '!' | '?' | '…' | '\n');
    }
    true
}

/// Compose a Latin-script paragraph (`En`, `De`, `Fr`) with Knuth–Plass optimal
/// inter-word justification, `hypher` hyphenation with ladder & last-line limits,
/// French narrow no-break punctuation spacing, and optical margin hanging.
pub fn compose_latin(
    cells: &[Cell],
    width: f32,
    indent: f32,
    em: f32,
    opts: Opts,
    latin: LatinOpts,
    keep: &[Range<usize>],
) -> Composed {
    let n = cells.len();
    if n == 0 {
        return Composed::default();
    }
    let em = em.max(1.0);
    let width = width.max(em * 2.0);
    let hyphen_w = if latin.hyphen_w > 0.0 {
        latin.hyphen_w
    } else {
        em * 0.34
    };
    let mut fits = vec![Fit::default(); n];

    // Non-breaking & non-stretching space markers (for U+00A0, U+202F, and
    // virtual French punctuation spaces per `latn-gap` §7.3 issue #43).
    let mut fixed_space = vec![false; n];
    for i in 0..n {
        let ch = cells[i].ch;
        // Soft hyphen (U+00AD) has zero visual advance unless broken on.
        if ch == '\u{00AD}' {
            fits[i].sq_r = cells[i].w;
            continue;
        }
        if matches!(ch, '\u{00A0}' | '\u{202F}' | '\u{2009}' | '\u{200A}') {
            fixed_space[i] = true;
            // Normalize overly wide NBSP before French high punctuation to a clean narrow gap.
            if latin.lang.is_fr() && ch == '\u{00A0}' {
                let prev = i.checked_sub(1).map(|k| cells[k].ch);
                let next = cells.get(i + 1).map(|c| c.ch);
                let narrow_target =
                    if prev == Some('«') || matches!(next, Some(';' | '!' | '?' | '»')) {
                        Some(em * 0.20)
                    } else if next == Some(':') {
                        Some(em * 0.24)
                    } else {
                        None
                    };
                if let Some(target) = narrow_target
                    && cells[i].w > target
                {
                    fits[i].sq_r = cells[i].w - target;
                }
            }
            continue;
        }
        if latin.lang.is_fr() && ch == ' ' {
            let prev = i.checked_sub(1).map(|k| cells[k].ch);
            let next = cells.get(i + 1).map(|c| c.ch);
            // `latn-gap` #43 / CSS Text 4 §8.4: turn ordinary ASCII space adjacent to
            // French high punctuation / guillemets into a non-breaking narrow space.
            let is_fr_narrow = prev == Some('«')
                || next == Some('»')
                || next == Some(':')
                || (!latin.fr_canadian && matches!(next, Some(';' | '!' | '?')));
            let is_dialogue_dash = i == 1 && matches!(prev, Some('—' | '–'));
            if is_fr_narrow {
                fixed_space[i] = true;
                let target = if next == Some(':') {
                    em * 0.24
                } else {
                    em * 0.20
                };
                if cells[i].w > target {
                    fits[i].sq_r = cells[i].w - target;
                }
            } else if is_dialogue_dash {
                fixed_space[i] = true;
            }
        } else if latin.lang.is_id() && ch == ' ' && id_space_is_nonbreaking(cells, i) {
            fixed_space[i] = true;
        }
    }

    let is_word_space =
        |i: usize| -> bool { cells[i].ch == ' ' && !fixed_space[i] && cells[i].w > 0.0 };

    let in_keep = |at: usize| -> bool { keep.iter().any(|r| r.start < at && at < r.end) };

    // Collect break opportunities per hard-line segment.
    let mut all_lines = Vec::new();
    let mut seg_start = 0;
    while seg_start < n {
        let seg_end = cells[seg_start..]
            .iter()
            .position(|c| c.ch == '\n')
            .map_or(n, |k| seg_start + k);
        let seg_next = seg_end + usize::from(seg_end < n);

        let breaks = collect_latin_breaks(cells, seg_start, seg_end, &fixed_space, latin, &in_keep);

        let plan = plan_latin_segment(
            cells,
            &fits,
            &breaks,
            &is_word_space,
            seg_start,
            seg_end,
            seg_next,
            width,
            if seg_start == 0 { indent } else { 0.0 },
            em,
            hyphen_w,
            opts,
            latin,
        );

        // Apply line justification, shrinkage, and optical margin placement.
        for (idx_in_seg, lp) in plan.into_iter().enumerate() {
            let line_no = all_lines.len();
            let (start, end) = (lp.start, lp.end);
            let last_line = lp.next >= seg_end && lp.end == seg_end;
            let forced = lp.end != lp.next;
            let line_indent = if line_no == 0 { indent } else { 0.0 };
            let lc = &cells[start..end];
            let lf = &mut fits[start..end];

            // Trailing breakable spaces hang outside the measure.
            let visible = lc
                .iter()
                .enumerate()
                .rposition(|(k, c)| c.ch != '\u{00AD}' && !(c.ch == ' ' && !fixed_space[start + k]))
                .map_or(0, |k| k + 1);

            let h_left = if visible > 0 && line_indent == 0.0 {
                left_hang(&lc[0], latin.lang, latin.optical_margins)
            } else {
                0.0
            };
            let h_right = if visible > 0 {
                right_hang(
                    &lc[visible - 1],
                    lp.hyphenated,
                    hyphen_w,
                    latin.lang,
                    latin.optical_margins,
                )
            } else {
                0.0
            };
            let avail = (width - line_indent + h_left + h_right).max(em * 2.0);
            let hyph_extra = if lp.hyphenated { hyphen_w } else { 0.0 };

            let advance = |c: &Cell, f: &Fit| f.space + c.w - f.sq_l - f.sq_r;
            let natural: f32 =
                (0..visible).map(|i| advance(&lc[i], &lf[i])).sum::<f32>() + hyph_extra;

            let justify_ok = opts.justify && opts.align == Align::Start && !(last_line || forced);
            let delta = avail - natural;

            // Count flexible inter-word spaces on this line (strictly excluding fixed French/NBSP spaces).
            let flex_spaces: Vec<usize> =
                (0..visible).filter(|&i| is_word_space(start + i)).collect();
            let shrink_of = |i: usize| space_shrink(lc[i].w - lf[i].sq_r, em);
            let max_shrink: f32 = flex_spaces.iter().map(|&i| shrink_of(i)).sum();

            if delta < -0.01 && max_shrink > 0.0 {
                // Gentle inter-word shrink (`latinreq` §4.2).
                let ratio = (-delta).min(max_shrink) / max_shrink;
                let by: Vec<f32> = flex_spaces.iter().map(|&i| shrink_of(i) * ratio).collect();
                for (&i, by) in flex_spaces.iter().zip(by) {
                    lf[i].sq_r += by;
                }
            } else if justify_ok && delta > 0.01 && !flex_spaces.is_empty() {
                // Inter-word justification ONLY — never letter-space inside Latin words!
                // A line is either flush or, when that would tear holes in it (a huge URL
                // comes next), ragged at its natural spacing: never wide and short.
                let each = delta / flex_spaces.len() as f32;
                if each <= em * MAX_SPACE_STRETCH_EM {
                    for &i in &flex_spaces {
                        lf[i].gap += each;
                    }
                }
            }

            let width_set: f32 = (0..visible)
                .map(|i| advance(&lc[i], &lf[i]) + lf[i].gap)
                .sum::<f32>()
                + hyph_extra;
            let room = (width - line_indent - width_set + h_left + h_right).max(0.0);
            let x0 = line_indent - h_left
                + match opts.align {
                    Align::Start => 0.0,
                    Align::Center => room * 0.5,
                    Align::End => room,
                };
            let mut x = x0;
            for (c, f) in lc.iter().zip(lf.iter_mut()) {
                x += -f.sq_l + f.space;
                f.x = x;
                x += c.w - f.sq_r + f.gap;
            }
            all_lines.push(Line {
                start,
                end,
                next: lp.next,
                x0,
                width: width_set,
                hyphenated: lp.hyphenated,
                hang_left: h_left,
                hang_right: h_right,
            });
            let _ = idx_in_seg;
        }

        seg_start = seg_next;
    }

    Composed {
        lines: all_lines,
        fits,
    }
}

fn collect_latin_breaks(
    cells: &[Cell],
    seg_start: usize,
    seg_end: usize,
    fixed_space: &[bool],
    latin: LatinOpts,
    in_keep: &impl Fn(usize) -> bool,
) -> Vec<BreakPoint> {
    let mut breaks = vec![BreakPoint {
        idx: seg_start,
        kind: BreakKind::Edge,
    }];
    if seg_start >= seg_end {
        return breaks;
    }

    // Track hyphenation opportunities from `hypher` (or EYD V `id_hyphen` for Indonesian)
    // inside alphabetic word runs.
    let mut hyph_points: Vec<usize> = Vec::new();
    if latin.hyphenate == HyphenationMode::Auto {
        let hl = hypher_lang(latin.lang);
        if hl.is_some() || latin.lang.is_id() {
            let mut i = seg_start;
            while i < seg_end {
                if !cells[i].ch.is_alphabetic() {
                    i += 1;
                    continue;
                }
                let ws = i;
                while i < seg_end && cells[i].ch.is_alphabetic() {
                    i += 1;
                }
                let we = i;
                if may_auto_hyphenate(cells, ws, we, latin.lang) {
                    let word: String = cells[ws..we].iter().map(|c| c.ch).collect();
                    if latin.lang.is_id() {
                        for acc_chars in crate::id_hyphen::line_break_points(&word) {
                            let bp = ws + acc_chars;
                            if bp < we
                                && !in_keep(bp)
                                && !uax50::is_cluster_continuation(cells[bp].ch)
                            {
                                hyph_points.push(bp);
                            }
                        }
                    } else if let Some(hl) = hl {
                        let min_left = 3usize;
                        let min_right = if latin.lang.is_de() && (we - ws) >= 10 {
                            2
                        } else {
                            3
                        };
                        let mut acc_chars = 0usize;
                        for piece in hypher::hyphenate(&word, hl) {
                            acc_chars += piece.chars().count();
                            if acc_chars >= min_left
                                && (we - ws).saturating_sub(acc_chars) >= min_right
                            {
                                let bp = ws + acc_chars;
                                if bp < we
                                    && !in_keep(bp)
                                    && !uax50::is_cluster_continuation(cells[bp].ch)
                                {
                                    hyph_points.push(bp);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut hyph_cursor = 0usize;

    for at in seg_start + 1..seg_end {
        while hyph_cursor < hyph_points.len() && hyph_points[hyph_cursor] < at {
            hyph_cursor += 1;
        }
        if in_keep(at) {
            continue;
        }
        let a = cells[at - 1].ch;
        let b = cells[at].ch;

        // Never break inside a grapheme cluster or around NBSP/NNBSP/WJ.
        if uax50::is_cluster_continuation(b)
            || matches!(a, '\u{00A0}' | '\u{202F}' | '\u{2060}' | '\u{FEFF}')
            || matches!(b, '\u{00A0}' | '\u{202F}' | '\u{2060}' | '\u{FEFF}')
        {
            continue;
        }

        // Explicit soft hyphen (U+00AD): honored in `Manual` and `Auto` modes.
        if a == '\u{00AD}' {
            if latin.hyphenate != HyphenationMode::Off {
                breaks.push(BreakPoint {
                    idx: at,
                    kind: BreakKind::Hyphen,
                });
            }
            continue;
        }

        // Breakable inter-word space (`U+0020`, never fixed French/dialogue space).
        if a == ' ' && !fixed_space[at - 1] && b != ' ' {
            if !latin_no_start(b, latin.lang) {
                breaks.push(BreakPoint {
                    idx: at,
                    kind: BreakKind::Normal,
                });
            }
            continue;
        }

        // Automatic hyphenation break from `hypher`.
        if hyph_cursor < hyph_points.len()
            && hyph_points[hyph_cursor] == at
            && compound_hyphen_cost(cells, seg_start..seg_end, at, latin.lang).is_some()
        {
            breaks.push(BreakPoint {
                idx: at,
                kind: BreakKind::Hyphen,
            });
            continue;
        }

        // Never break directly before space or forbidden line-start / after forbidden line-end.
        if b == ' ' || latin_no_start(b, latin.lang) || latin_no_end(a, latin.lang) {
            continue;
        }

        // Break after explicit hyphen, en-dash, em-dash, or slash (`latinreq` / UAX #14).
        let after_dash_ok = b.is_alphabetic()
            || is_opening_quote(b, latin.lang)
            || (latin.lang.is_id() && a == '—' && b.is_alphanumeric());
        if matches!(a, '-' | '\u{2010}' | '–' | '—' | '/')
            && !matches!(b, '-' | '\u{2010}' | '–' | '—' | '/')
            && after_dash_ok
        {
            // Keep leading hyphen of negative number or standalone dash attached.
            let leading_hyphen = a == '-' && (at == seg_start + 1 || cells[at - 2].ch == ' ');
            // In Spanish, an opening dialogue/parenthetical raya (`—Buenos`, ` —dijo`)
            // binds directly to the following word and must never be stranded at line end.
            let es_opening_raya = latin.lang.is_es()
                && matches!(a, '—' | '–')
                && (at == seg_start + 1
                    || cells[at - 2].ch.is_whitespace()
                    || is_opening_quote(cells[at - 2].ch, latin.lang));
            // In Indonesian, never break at `-` in short hyphenated affixes, clitics, or
            // number-hyphen forms (`ke-2`, `KTP-mu`, `ciptaan-Nya`, `se-Indonesia`, `di-SK-kan`).
            let id_short_hyphen = latin.lang.is_id()
                && matches!(a, '-' | '\u{2010}')
                && id_hyphen_break_blocked(cells, seg_start, seg_end, at);
            if !leading_hyphen && !es_opening_raya && !id_short_hyphen {
                breaks.push(BreakPoint {
                    idx: at,
                    kind: BreakKind::Normal,
                });
            }
        }
    }

    breaks.push(BreakPoint {
        idx: seg_end,
        kind: BreakKind::Edge,
    });
    breaks
}

/// How much narrower a word space `w` wide may get: to 0.72 of its width
/// (`latinreq` §4.2), but never below a fifth of an em, where words begin to run
/// together. A font whose own space is that narrow keeps it.
fn space_shrink(w: f32, em: f32) -> f32 {
    (w * 0.28).min(w - em * 0.20).max(0.0)
}

/// How far a word space may grow before a line looks loose, as a multiple of its
/// width. A narrow one counts as a quarter of an em.
const EASY_STRETCH: f64 = 0.80;
/// The upper limits, in ems, of word spaces that look tight, normal and loose; wider
/// ones are very loose.
const FITNESS: [f64; 3] = [0.23, 0.33, 0.45];
/// What it costs that the spaces of a line are two or three of these classes away
/// from those of the line above, as TeX's `\adjdemerits`: a squeezed line next to a
/// wide one shows more than either does alone.
const UNEVEN_COST: [f64; 4] = [0.0, 0.0, 1.0, 2.5];
/// How far a word space may grow, in ems, to set a line flush. A line that
/// needs more is left ragged.
const MAX_SPACE_STRETCH_EM: f32 = 2.5;
/// A third line in a row ending with a hyphen: only when nothing else is
/// possible (`latinreq` §4.1.1).
const LADDER_COST: f64 = 1e5;
/// A last line that is only the end of a hyphenated word (`latinreq` §5).
const STRANDED_FRAGMENT_COST: f64 = 5e3;
/// What a line left ragged costs, before its width.
const RAGGED_COST: f64 = 1.5e3;

const fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{2010}')
}

/// The extra cost of hyphenating at `at`, inside a word that has a hyphen of
/// its own (`well-known`, `mengangguk-angguk`), which is where it should break.
/// `None`: not at all. That is so for Indonesian doubled words (EYD V), whose
/// halves are short enough to stay whole.
fn compound_hyphen_cost(cells: &[Cell], seg: Range<usize>, at: usize, lang: Lang) -> Option<f64> {
    let mut ws = at;
    while ws > seg.start && cells[ws - 1].ch.is_alphabetic() {
        ws -= 1;
    }
    let mut we = at;
    while we < seg.end && cells[we].ch.is_alphabetic() {
        we += 1;
    }
    let joined =
        (ws > seg.start + 1 && is_hyphen(cells[ws - 1].ch) && cells[ws - 2].ch.is_alphanumeric())
            || (we + 1 < seg.end && is_hyphen(cells[we].ch) && cells[we + 1].ch.is_alphanumeric());
    match (joined, lang.is_id()) {
        (false, _) => Some(0.0),
        (true, false) => Some(30.0),
        (true, true) if we - ws < 12 => None,
        (true, true) => Some(200.0),
    }
}

#[derive(Clone, Copy, Debug)]
struct LatinLinePlan {
    start: usize,
    end: usize,
    next: usize,
    hyphenated: bool,
}

#[allow(clippy::too_many_arguments)]
fn plan_latin_segment(
    cells: &[Cell],
    fits: &[Fit],
    breaks: &[BreakPoint],
    is_word_space: &impl Fn(usize) -> bool,
    seg_start: usize,
    seg_end: usize,
    seg_next: usize,
    width: f32,
    first_indent: f32,
    em: f32,
    hyphen_w: f32,
    opts: Opts,
    latin: LatinOpts,
) -> Vec<LatinLinePlan> {
    if seg_start == seg_end {
        return vec![LatinLinePlan {
            start: seg_start,
            end: seg_end,
            next: seg_next,
            hyphenated: false,
        }];
    }

    let len = seg_end - seg_start;
    let mut pref_w = vec![0.0f64; len + 1];
    let mut pref_space_w = vec![0.0f64; len + 1];
    let mut pref_spaces = vec![0usize; len + 1];
    let mut pref_shrink = vec![0.0f64; len + 1];
    let mut pref_letters = vec![0usize; len + 1];
    let mut pref_vis = vec![seg_start; len + 1];

    for offset in 0..len {
        let i = seg_start + offset;
        let adv = f64::from(fits[i].space + cells[i].w - fits[i].sq_l - fits[i].sq_r);
        let ws = is_word_space(i);
        pref_w[offset + 1] = pref_w[offset] + adv;
        pref_space_w[offset + 1] = pref_space_w[offset] + if ws { adv } else { 0.0 };
        pref_spaces[offset + 1] = pref_spaces[offset] + usize::from(ws);
        let shrink = if ws {
            space_shrink(adv as f32, em)
        } else {
            0.0
        };
        pref_shrink[offset + 1] = pref_shrink[offset] + f64::from(shrink);
        pref_letters[offset + 1] =
            pref_letters[offset] + usize::from(cells[i].ch.is_alphanumeric());
        pref_vis[offset + 1] = if !ws && cells[i].ch != '\u{00AD}' {
            i + 1
        } else {
            pref_vis[offset]
        };
    }

    let vis_end = |i: usize, j: usize| -> usize { pref_vis[j - seg_start].max(i) };
    let line_metrics = |i: usize, j: usize, hyph: bool, is_first: bool| -> (f64, f64, f64, usize) {
        let v = vis_end(i, j);
        let indent_i = if is_first { first_indent } else { 0.0 };
        let h_left = if v > i && indent_i == 0.0 {
            left_hang(&cells[i], latin.lang, latin.optical_margins)
        } else {
            0.0
        };
        let h_right = if v > i {
            right_hang(
                &cells[v - 1],
                hyph,
                hyphen_w,
                latin.lang,
                latin.optical_margins,
            )
        } else {
            0.0
        };
        let avail = f64::from((width - indent_i + h_left + h_right).max(em * 2.0));
        let nat = (pref_w[v - seg_start] - pref_w[i - seg_start])
            + if hyph { f64::from(hyphen_w) } else { 0.0 };
        let sp_w = pref_space_w[v - seg_start] - pref_space_w[i - seg_start];
        let letters = pref_letters[v - seg_start] - pref_letters[i - seg_start];
        (avail, nat, sp_w, letters)
    };

    // Fast path: whole paragraph fits on one line.
    let (avail0, nat0, _, _) = line_metrics(seg_start, seg_end, false, true);
    if nat0 <= avail0 + 0.01 {
        return vec![LatinLinePlan {
            start: seg_start,
            end: seg_end,
            next: seg_next,
            hyphenated: false,
        }];
    }

    let compound: Vec<f64> = breaks
        .iter()
        .map(|b| match b.kind {
            BreakKind::Hyphen => {
                compound_hyphen_cost(cells, seg_start..seg_end, b.idx, latin.lang).unwrap_or(0.0)
            }
            _ => 0.0,
        })
        .collect();
    // The break before the last word: only a piece of it follows a later one.
    let last_word = breaks
        .iter()
        .rposition(|b| b.kind == BreakKind::Normal)
        .unwrap_or(0);
    // A line ending in a hyphen, its word's own (`anak-`) or an added one.
    let hyphen_end = |b: usize| {
        breaks[b].kind == BreakKind::Hyphen
            || (breaks[b].kind == BreakKind::Normal && is_hyphen(cells[breaks[b].idx - 1].ch))
    };

    // Backward DP. Its state: the consecutive hyphenated lines before a line
    // (`prev_h`: 0 = none, 1 = 1 in a row, 2 = 2+ in a row), and how wide the spaces
    // of the line above are (`prev_f`, a class of `FITNESS`).
    // Enforces `latinreq` §4.1 & CSS Text 4 §6.3.5 (no hyphen ladders, no penultimate hyphen).
    let m = breaks.len();
    let mut dp = vec![[[f64::INFINITY; 4]; 3]; m];
    let mut choice = vec![[[None::<(usize, usize)>; 4]; 3]; m];
    dp[m - 1] = [[0.0; 4]; 3];

    let justify = opts.justify && opts.align == Align::Start;

    let widest = f64::from(em * MAX_SPACE_STRETCH_EM);
    for k in (0..m - 1).rev() {
        let i = breaks[k].idx;
        let is_first = k == 0;
        let mut best = [[f64::INFINITY; 4]; 3];
        let mut best_b = [[None; 4]; 3];

        for b in k + 1..m {
            let j = breaks[b].idx;
            let hyph = breaks[b].kind == BreakKind::Hyphen;
            let is_last = b == m - 1;
            let (avail, nat, sp_w, letters) = line_metrics(i, j, hyph, is_first);
            let v = vis_end(i, j) - seg_start;
            let shrink = pref_shrink[v] - pref_shrink[i - seg_start];
            let spaces = (pref_spaces[v] - pref_spaces[i - seg_start]) as f64;
            let min_w = nat - shrink;

            // Stop once even shrunk width overflows (except always allow at least b = k + 1).
            if b > k + 1 && min_w > avail + 0.01 {
                break;
            }

            let room = avail - nat;
            let mut line_cost = if room < -0.01 {
                let over = -room;
                if over <= shrink + 0.01 {
                    // Gentle shrink, no further than spaces may get.
                    let r = over / shrink.max(1.0);
                    (r * r * r) * 1.4
                } else {
                    // Forced overflow (single huge unbreakable token).
                    1e7 + over * 100.0
                }
            } else if is_last {
                // Last line is never justified; penalize very short orphan stub (< 4 letters).

                if letters > 0 && letters < 4 {
                    18.0
                } else {
                    0.0
                }
            } else if justify {
                let short = room / f64::from(em);
                // Bounded, so that one line that cannot be good never
                // makes the lines around it bad.
                let ragged = RAGGED_COST + short * 2.0;
                if sp_w <= 0.001 {
                    // No spaces to stretch on a non-final justified line: heavy penalty.
                    (40.0 + short * short * 12.0).min(ragged)
                } else {
                    let stretch_cap = sp_w.max(spaces * f64::from(em) * 0.25) * EASY_STRETCH;
                    let r = room / stretch_cap;
                    if r <= 1.0 {
                        r * r * r
                    } else {
                        (1.0 + (r - 1.0).powi(3) * 10.0 + (r - 1.0) * 6.0).min(ragged)
                    }
                }
            } else {
                // Ragged right (`text-align: left`): minimize raggedness smoothly.
                let r = room / avail.max(1.0);
                r * r * 6.0
            };

            // Hyphenation penalties (`latinreq` §4.1, CSS Text 4 §6.3.5).
            if hyph {
                line_cost += if justify { 2.5 } else { 8.0 } + compound[b];
                // Penalize hyphenating the penultimate line onto the final line
                // (`hyphenate-limit-last`), all the more if nothing else follows there.
                if b >= last_word {
                    line_cost += STRANDED_FRAGMENT_COST;
                } else {
                    let (rest_avail, rest, _, _) = line_metrics(j, seg_end, false, false);
                    if rest <= rest_avail {
                        line_cost += 12.0;
                    }
                }
            } else if latin.lang.is_id() && hyphen_end(b) {
                // Mild cost for breaking an Indonesian doubled word (`anak-anak`) at its own hyphen:
                // prefers keeping it intact when easy, breaks cleanly without a second hyphen when helpful.
                line_cost += 0.8;
            }

            // How wide the spaces of this line are set.
            let fit = if spaces > 0.0 {
                let flush = justify && !is_last && room <= spaces * widest;
                let room = if flush { room } else { room.min(0.0) };
                let set = (sp_w + room.max(-shrink)) / spaces / f64::from(em);
                Some(FITNESS.iter().filter(|&&f| set > f).count())
            } else {
                None
            };

            for prev_h in 0..3usize {
                let (next_h, hyphens) = match (hyphen_end(b), prev_h) {
                    (false, _) => (0, 0.0),
                    (true, 0) => (1, 0.0),
                    (true, 1) => (2, 28.0),
                    (true, _) => (2, LADDER_COST),
                };
                for prev_f in 0..4usize {
                    // A single word says nothing: the lines around it compare.
                    let next_f = fit.unwrap_or(prev_f);
                    let uneven = if justify && !is_first {
                        UNEVEN_COST[next_f.abs_diff(prev_f)]
                    } else {
                        0.0
                    };
                    let total = line_cost + hyphens + uneven + dp[b][next_h][next_f];
                    if total < best[prev_h][prev_f] {
                        best[prev_h][prev_f] = total;
                        best_b[prev_h][prev_f] = Some((b, next_f));
                    }
                }
            }
        }
        dp[k] = best;
        choice[k] = best_b;
    }

    // Reconstruct optimal line list.
    let mut out = Vec::new();
    let mut k = 0usize;
    let (mut prev_h, mut prev_f) = (0usize, 1usize);
    while k < m - 1 {
        // One break is always taken, however far the line then sticks out.
        let (next_k, next_f) = choice[k][prev_h][prev_f].unwrap_or((k + 1, prev_f));
        prev_f = next_f;
        let hyph = breaks[next_k].kind == BreakKind::Hyphen;
        let is_seg_end = next_k == m - 1;
        out.push(LatinLinePlan {
            start: breaks[k].idx,
            end: breaks[next_k].idx,
            next: if is_seg_end {
                seg_next
            } else {
                breaks[next_k].idx
            },
            hyphenated: hyph,
        });
        prev_h = if hyphen_end(next_k) {
            (prev_h + 1).min(2)
        } else {
            0
        };
        k = next_k;
    }
    out
}

/// Estimate syllable count for an English, German, French, or Spanish word
/// using `hypher` TeX hyphenation patterns with a vowel-nucleus fallback for
/// short words (which TeX suppresses via left/right hyphenmin). Used by
/// readability formulas (Flesch–Kincaid, Amstad, Wiener Sachtextformel,
/// Kandel–Moles, Fernández–Huerta, Szigriszt–Pazos).
pub fn count_syllables(lang: Lang, word: &str) -> usize {
    let lower: String = word
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(|c| c.to_lowercase())
        .collect();
    if lower.is_empty() {
        return 0;
    }
    let hyph_lang = match lang {
        Lang::En => Some(hypher::Lang::English),
        Lang::De => Some(hypher::Lang::German),
        Lang::Fr => Some(hypher::Lang::French),
        Lang::Es => Some(hypher::Lang::Spanish),
        _ => None,
    };
    let hyph_parts = hyph_lang
        .map(|hl| hypher::hyphenate(&lower, hl).count())
        .unwrap_or(1);

    if lang == Lang::Id {
        return crate::id_hyphen::count_indonesian_syllables(&lower);
    }
    if lang == Lang::Es {
        return count_spanish_syllables(&lower).max(hyph_parts).max(1);
    }

    // Vowel-nucleus estimate (handles 2-syllable words shorter than TeX's min-len, e.g. "open", "über", "été").
    let is_vowel = |c: char| {
        matches!(
            c,
            'a' | 'e'
                | 'i'
                | 'o'
                | 'u'
                | 'y'
                | 'á'
                | 'í'
                | 'ó'
                | 'ú'
                | 'ä'
                | 'ö'
                | 'ü'
                | 'é'
                | 'è'
                | 'ê'
                | 'ë'
                | 'à'
                | 'â'
                | 'î'
                | 'ï'
                | 'ô'
                | 'ù'
                | 'û'
                | 'œ'
                | 'æ'
        )
    };
    let chars: Vec<char> = lower.chars().collect();
    let mut nuclei = 0usize;
    let mut prev_v = false;
    for &c in &chars {
        let v = is_vowel(c);
        if v && !prev_v {
            nuclei += 1;
        }
        prev_v = v;
    }
    // English & French silent trailing 'e' (unless "-le" after consonant in English like "table")
    if matches!(lang, Lang::En | Lang::Fr)
        && nuclei > 1
        && chars.last() == Some(&'e')
        && !chars.ends_with(&['l', 'e'])
        && !chars.ends_with(&['e', 'e'])
    {
        nuclei = nuclei.saturating_sub(1);
    }
    // German/French/English: prefer hypher count when it found multiple syllables, else vowel nuclei.
    hyph_parts.max(nuclei).max(1)
}

/// Spanish phonological syllable counter handling silent `u` in `que/qui/gue/gui`,
/// strong+strong hiatus (`po-e-ta`, `le-er`), and stressed weak-vowel hiatus
/// (`dí-a`, `pa-ís`, `a-ún`, `frí-o`).
fn count_spanish_syllables(lower: &str) -> usize {
    let chars: Vec<char> = lower.chars().collect();
    if chars.is_empty() {
        return 0;
    }
    let is_strong = |c: char| matches!(c, 'a' | 'e' | 'o' | 'á' | 'é' | 'ó');
    let is_stressed_weak = |c: char| matches!(c, 'í' | 'ú');
    let is_weak = |c: char| matches!(c, 'i' | 'u' | 'ü');
    let is_es_vowel = |c: char| is_strong(c) || is_stressed_weak(c) || is_weak(c);

    // Filter out silent 'u' in `que`/`qui`/`gue`/`gui` (but keep `ü` in `pingüino`)
    // and treat standalone/final 'y' (e.g. `y`, `rey`, `muy`) as vocalic when needed.
    let mut vowels_mask: Vec<Option<char>> = Vec::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == 'u'
            && i > 0
            && matches!(chars[i - 1], 'q' | 'g')
            && matches!(chars.get(i + 1), Some('e' | 'i' | 'é' | 'í'))
        {
            vowels_mask.push(None);
        } else if is_es_vowel(c) {
            vowels_mask.push(Some(c));
        } else if c == 'y'
            && (i == chars.len() - 1 || !chars.get(i + 1).is_some_and(|&n| is_es_vowel(n)))
        {
            vowels_mask.push(Some('i'));
        } else {
            vowels_mask.push(None);
        }
    }

    let mut syllables = 0usize;
    let mut prev: Option<char> = None;
    for v in vowels_mask {
        match (prev, v) {
            (None, Some(_)) => syllables += 1,
            (Some(a), Some(b)) => {
                // Hiatus splits into a new syllable when:
                // 1) both are strong vowels (`po-e-ta`, `ca-er`, `le-er`), or
                // 2) either is a stressed weak vowel (`dí-a`, `pa-ís`, `a-ún`, `frí-o`), or
                // 3) identical weak vowels (`chi-i-ta`).
                let hiatus = (is_strong(a) && is_strong(b))
                    || is_stressed_weak(a)
                    || is_stressed_weak(b)
                    || (a == b && is_weak(a));
                if hiatus {
                    syllables += 1;
                }
            }
            _ => {}
        }
        prev = v;
    }
    syllables.max(1)
}

/// True when an ASCII space at `i` in an Indonesian paragraph must stay
/// non-breaking (`Rp 50.000`, `50 kg`, `10 km`, `R. Ng.`, `K. H.`).
fn id_space_is_nonbreaking(cells: &[Cell], i: usize) -> bool {
    let n = cells.len();
    if i == 0 || i + 1 >= n {
        return false;
    }
    let next_ch = cells[i + 1].ch;
    // 1. `Rp 50.000`
    if i >= 2
        && cells[i - 2].ch == 'R'
        && cells[i - 1].ch == 'p'
        && (i == 2 || !cells[i - 3].ch.is_alphanumeric())
        && next_ch.is_ascii_digit()
    {
        return true;
    }
    // 2. Number + unit (`50 kg`, `10 km`, `100 %`, `12 jam`, `3 juta`)
    if cells[i - 1].ch.is_ascii_digit() {
        let mut end = i + 1;
        while end < n && (cells[end].ch.is_alphabetic() || matches!(cells[end].ch, '%' | '°')) {
            end += 1;
        }
        let unit: String = cells[i + 1..end].iter().map(|c| c.ch).collect();
        if matches!(
            unit.as_str(),
            "kg" | "g"
                | "mg"
                | "km"
                | "m"
                | "cm"
                | "mm"
                | "l"
                | "L"
                | "ml"
                | "mL"
                | "ha"
                | "jam"
                | "menit"
                | "detik"
                | "%"
                | "°C"
                | "°F"
                | "W"
                | "kW"
                | "V"
                | "Hz"
                | "MB"
                | "GB"
                | "TB"
                | "ribu"
                | "juta"
                | "miliar"
                | "triliun"
        ) {
            return true;
        }
    }
    // 3. Initialled Indonesian titles/degrees (`R. Ng.`, `K. H.`, `S. H.`, `M. Pd.`)
    if i >= 2
        && cells[i - 1].ch == '.'
        && cells[i - 2].ch.is_ascii_uppercase()
        && (i == 2 || cells[i - 3].ch.is_whitespace() || cells[i - 3].ch == '.')
        && next_ch.is_ascii_uppercase()
    {
        let mut end = i + 1;
        while end < n && end - (i + 1) <= 3 && cells[end].ch.is_ascii_alphabetic() {
            end += 1;
        }
        if end < n && cells[end].ch == '.' && end > i + 1 {
            return true;
        }
    }
    false
}

/// True when breaking right after `-` at `at` in Indonesian is disallowed
/// (`ke-2`, `KTP-mu`, `ciptaan-Nya`, `se-Indonesia`, `di-SK-kan`, `2000-an`, `S-1`).
fn id_hyphen_break_blocked(cells: &[Cell], seg_start: usize, seg_end: usize, at: usize) -> bool {
    // Measure left segment back to start/space/hyphen
    let mut ls = at - 1;
    while ls > seg_start && cells[ls - 1].ch.is_alphanumeric() {
        ls -= 1;
    }
    let left_len = (at - 1) - ls;
    let left_has_digit = cells[ls..at - 1].iter().any(|c| c.ch.is_ascii_digit());

    // Measure right segment forward to end/space/hyphen/punct
    let mut re = at;
    while re < seg_end && cells[re].ch.is_alphanumeric() {
        re += 1;
    }
    let right_len = re - at;
    let right_has_digit = cells[at..re].iter().any(|c| c.ch.is_ascii_digit());

    if left_len < 3 || right_len < 3 || left_has_digit || right_has_digit {
        return true;
    }
    // Keep hyphenated clitics/particles attached (`ciptaan-Nya`, `KTP-nya`, `rumah-lah`)
    let right_lower: String = cells[at..re]
        .iter()
        .map(|c| c.ch.to_ascii_lowercase())
        .collect();
    matches!(
        right_lower.as_str(),
        "nya" | "ku" | "mu" | "lah" | "kah" | "tah" | "pun" | "an"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typeset::compose;

    fn cells_of(text: &str, em: f32) -> Vec<Cell> {
        text.chars()
            .map(|ch| {
                let w = match ch {
                    ' ' => em * 0.28,
                    '\u{00A0}' => em * 0.28,
                    '\u{202F}' => em * 0.18,
                    '\u{00AD}' => 0.0,
                    'i' | 'l' | 't' | '.' | ',' | ':' | ';' | '!' | '?' | '\'' | '’' | '-' => {
                        em * 0.30
                    }
                    'm' | 'w' | 'M' | 'W' | '—' => em * 0.85,
                    _ => em * 0.54,
                };
                Cell {
                    ch,
                    w,
                    em,
                    punct: None,
                }
            })
            .collect()
    }

    fn line_strings(text: &str, composed: &Composed) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        composed
            .lines
            .iter()
            .map(|l| {
                let mut s: String = chars[l.start..l.end].iter().collect();
                s = s.trim_end_matches(' ').to_owned();
                if l.hyphenated {
                    s.push('-');
                }
                s
            })
            .collect()
    }

    #[test]
    fn a_word_of_any_length_is_counted_and_composed() {
        let word = format!("N{}n", "ei".repeat(40));
        assert!(count_syllables(Lang::De, &word) > 0);
        let text = format!("Er rief {word} und ging.");
        let em = 16.0;
        let c = compose(
            &cells_of(&text, em),
            200.0,
            0.0,
            em,
            Opts {
                justify: true,
                latin: Some(LatinOpts::new(Lang::De)),
                ..Default::default()
            },
            &[],
        );
        assert_eq!(c.lines.last().unwrap().end, text.chars().count());
    }

    #[test]
    fn french_ascii_spaces_before_high_punct_never_orphan_marks() {
        let text = "Il lui répondit avec calme : « Bonjour ! Comment allez-vous ? C'est extraordinaire ; vraiment ! »";
        let em = 16.0;
        let cells = cells_of(text, em);
        for width in [160.0, 185.0, 210.0, 240.0, 280.0] {
            let c = compose(
                &cells,
                width,
                0.0,
                em,
                Opts {
                    justify: true,
                    latin: Some(LatinOpts::new(Lang::Fr)),
                    ..Default::default()
                },
                &[],
            );
            let lines = line_strings(text, &c);
            for line in &lines {
                let first = line.chars().next().unwrap_or(' ');
                assert!(
                    !matches!(first, ':' | ';' | '!' | '?' | '»'),
                    "French mark orphaned at start of line at width {width}: {lines:?}"
                );
                let last = line.chars().last().unwrap_or(' ');
                assert_ne!(
                    last, '«',
                    "French opening guillemet stranded at line end at width {width}: {lines:?}"
                );
            }
        }
    }

    #[test]
    fn german_inward_guillemets_and_compound_hyphenation_work() {
        let text = "»Die Donaudampfschifffahrtsgesellschaft veranstaltet morgen eine wunderbare Veranstaltung« sagte er.";
        let em = 16.0;
        let cells = cells_of(text, em);
        let c = compose(
            &cells,
            210.0,
            0.0,
            em,
            Opts {
                justify: true,
                latin: Some(LatinOpts::new(Lang::De)),
                ..Default::default()
            },
            &[],
        );
        let lines = line_strings(text, &c);
        assert!(
            lines.iter().any(|l| l.ends_with('-')),
            "long German compound should hyphenate: {lines:?}"
        );
        for line in &lines {
            assert_ne!(
                line.chars().last(),
                Some('»'),
                "German opening » must not end a line: {lines:?}"
            );
            assert_ne!(
                line.chars().next(),
                Some('«'),
                "German closing « must not start a line: {lines:?}"
            );
        }
        // Optical margin hangs opening `»` into left margin.
        assert!(c.lines[0].hang_left > 0.0);
    }

    #[test]
    fn avoids_three_consecutive_hyphen_ladders_and_never_stretches_inside_words() {
        let text = "Extraordinary internationalization opportunities continually demonstrate sophisticated typographic composition requirements across contemporary digital publications and multi-column layouts.";
        let em = 16.0;
        let cells = cells_of(text, em);
        let c = compose(
            &cells,
            240.0,
            0.0,
            em,
            Opts {
                justify: true,
                latin: Some(LatinOpts::new(Lang::En)),
                ..Default::default()
            },
            &[],
        );
        // Never stretch inside words (gap only on space cells).
        for (i, f) in c.fits.iter().enumerate() {
            if f.gap > 0.001 {
                assert_eq!(
                    cells[i].ch, ' ',
                    "Latin justification must only stretch word spaces, not {:?}",
                    cells[i].ch
                );
            }
        }
        // No 3 consecutive hyphenated lines.
        let mut run = 0usize;
        for l in &c.lines {
            if l.hyphenated {
                run += 1;
                assert!(run < 3, "3+ hyphen ladder in {:?}", line_strings(text, &c));
            } else {
                run = 0;
            }
        }
    }

    #[test]
    fn spanish_dialogue_rayas_inverted_marks_and_syllables() {
        let text = "—Buenos días —dijo don Quijote—. ¿Cómo está usted? ¡Extraordinario encuentro en la Mancha!";
        let em = 16.0;
        let cells = cells_of(text, em);
        for width in [165.0, 190.0, 220.0, 260.0] {
            let c = compose(
                &cells,
                width,
                0.0,
                em,
                Opts {
                    justify: true,
                    latin: Some(LatinOpts::new(Lang::Es)),
                    ..Default::default()
                },
                &[],
            );
            let lines = line_strings(text, &c);
            for line in &lines {
                let last = line.chars().last().unwrap_or(' ');
                assert!(
                    !matches!(last, '¿' | '¡' | '«'),
                    "Spanish opening mark stranded at line end at width {width}: {lines:?}"
                );
                // Opening raya (`—` after space or at start) must never end a line.
                if line.ends_with('—') {
                    let before = line.chars().rev().nth(1);
                    assert!(
                        before.is_some_and(|ch| !ch.is_whitespace()),
                        "Spanish opening dialogue raya stranded at line end at width {width}: {lines:?}"
                    );
                }
            }
        }
        assert_eq!(count_syllables(Lang::Es, "país"), 2);
        assert_eq!(count_syllables(Lang::Es, "día"), 2);
        assert_eq!(count_syllables(Lang::Es, "poeta"), 3);
        assert_eq!(count_syllables(Lang::Es, "queso"), 2);
        assert_eq!(count_syllables(Lang::Es, "pingüino"), 3);
        assert_eq!(count_syllables(Lang::Es, "murciélago"), 4);
    }

    #[test]
    fn indonesian_line_breaking_rules() {
        let em = 16.0;
        // 1. Doubled word breaks at its own hyphen with NO second hyphen (`anak-anak`, `berlari-lari`)
        let doubled = "Pagi itu anak-anak berlari-lari di halaman sekolah dengan gembira.";
        let c = compose(
            &cells_of(doubled, em),
            120.0,
            0.0,
            em,
            Opts {
                justify: true,
                latin: Some(LatinOpts::new(Lang::Id)),
                ..Default::default()
            },
            &[],
        );
        let lines = line_strings(doubled, &c);
        for l in &lines {
            assert!(
                !l.ends_with("--"),
                "doubled word must not gain a second hyphen: {lines:?}"
            );
        }

        // 2. Short hyphenated affixes/clitics/numbers NEVER break after `-`,
        //    nor `Rp50.000`, `50 kg`, `R.Ng.`, nor before `—`, nor inside `....`
        let tricky = "Harga buku ke-2 itu Rp50.000 dengan berat 50 kg untuk KTP-mu dan ciptaan-Nya se-Indonesia pada 2019—2022 di Jakarta—Bandung menurut R.Ng. Ronggowarsito ....";
        let cells = cells_of(tricky, em);
        for width in [140.0, 175.0, 210.0, 260.0] {
            let c = compose(
                &cells,
                width,
                0.0,
                em,
                Opts {
                    justify: true,
                    latin: Some(LatinOpts::new(Lang::Id)),
                    ..Default::default()
                },
                &[],
            );
            let lines = line_strings(tricky, &c);
            for line in &lines {
                assert!(
                    !line.starts_with('—'),
                    "Indonesian em dash must never start a line at width {width}: {lines:?}"
                );
                assert!(
                    !line.ends_with("ke-")
                        && !line.ends_with("se-")
                        && !line.ends_with("KTP-")
                        && !line.ends_with("ciptaan-"),
                    "short Indonesian hyphenated affix/clitic must not break at width {width}: {lines:?}"
                );
                assert!(
                    !line.ends_with("Rp") && !line.ends_with("50") && !line.ends_with("R."),
                    "currency/number-unit/R.Ng. must not split at width {width}: {lines:?}"
                );
                assert!(
                    !line.starts_with('.'),
                    "ellipsis/dot must never start a line at width {width}: {lines:?}"
                );
            }
        }

        // 3. EYD V II.C.4–5: mid-sentence personal names and acronyms never hyphenated
        let names_text = "Pencetus nama bahasa Indonesia adalah Mohammad Tabrani yang bekerja di BKKBN bersama Sutan Takdir Alisjahbana.";
        for width in [150.0, 180.0, 210.0] {
            let c = compose(
                &cells_of(names_text, em),
                width,
                0.0,
                em,
                Opts {
                    justify: true,
                    latin: Some(LatinOpts::new(Lang::Id)),
                    ..Default::default()
                },
                &[],
            );
            let lines = line_strings(names_text, &c);
            for line in &lines {
                assert!(
                    !line.ends_with("BKK-")
                        && !line.ends_with("Alisjah-")
                        && !line.ends_with("Tabra-"),
                    "names/acronyms must not hyphenate at width {width}: {lines:?}"
                );
            }
        }
    }

    #[test]
    fn indonesian_layout_audit_and_spanish_spread_comparison() {
        let em = 16.0;
        let id_paras = [
            "Pagi itu angin berembus lembut dari arah laut ketika para nelayan mulai menyiapkan jaring dan perahu mereka di tepi pantai. Beberapa anak kecil berlari-lari di atas pasir basah sambil tertawa riang menyambut matahari terbit yang memancarkan cahaya keemasan di ufuk timur.",
            "Kemerdekaan bangsa itu—saya yakin akan tercapai—diperjuangkan oleh seluruh rakyat dengan keberanian, ketekunan, dan kerja sama yang tidak pernah surut meskipun berbagai rintangan berat terus menghadang di depan mata mereka.",
            "Di tengah kota tua yang ramai, perpustakaan daerah menyimpan ribuan naskah kesusastraan lama, catatan perjalanan, serta surat kabar dari masa lampau yang menjadi sumber pengetahuan berharga bagi para peneliti dan pelajar dari seluruh kepulauan Nusantara.",
        ];
        let es_paras = [
            "Aquella mañana la brisa soplaba suavemente desde el mar mientras los pescadores preparaban sus redes y barcas junto a la orilla. Varios niños corrían sobre la arena húmeda riendo alegres al recibir la salida del sol que iluminaba el horizonte oriental con luz dorada.",
            "La independencia de aquella nación—estoy convencido de alcanzarla—fue conquistada por todo el pueblo con valentía, constancia y colaboración inquebrantable a pesar de los numerosos obstáculos que se presentaban en su camino.",
            "En el corazón de la ciudad antigua, la biblioteca regional conserva miles de manuscritos literarios, diarios de viaje y periódicos de épocas pasadas que constituyen una fuente valiosa de conocimiento para investigadores y estudiantes de todo el archipiélago.",
        ];

        for width in [240.0f32, 520.0f32] {
            let measure = |lang: Lang, paras: &[&str]| -> (f32, f32, usize) {
                let mut max_ratio = 0.0f32;
                let mut ratios = Vec::new();
                let mut ladders = 0usize;
                for &p in paras {
                    let cells = cells_of(p, em);
                    let c = compose(
                        &cells,
                        width,
                        em * 1.5,
                        em,
                        Opts {
                            justify: true,
                            latin: Some(LatinOpts::new(lang)),
                            ..Default::default()
                        },
                        &[],
                    );
                    let mut run = 0usize;
                    for (li, line) in c.lines.iter().enumerate() {
                        if line.hyphenated {
                            run += 1;
                            if run >= 3 {
                                ladders += 1;
                            }
                        } else {
                            run = 0;
                        }
                        if li + 1 == c.lines.len() {
                            continue;
                        }
                        let mut sp_ratios = Vec::new();
                        for idx in line.start..line.end {
                            if cells[idx].ch == ' ' && cells[idx].w > 0.0 {
                                let eff = cells[idx].w - c.fits[idx].sq_r + c.fits[idx].gap;
                                sp_ratios.push(eff / cells[idx].w);
                            }
                        }
                        if !sp_ratios.is_empty() {
                            let line_max = sp_ratios.iter().copied().fold(0.0f32, f32::max);
                            max_ratio = max_ratio.max(line_max);
                            ratios.push(line_max);
                        }
                    }
                }
                let mean = ratios.iter().sum::<f32>() / ratios.len().max(1) as f32;
                (max_ratio, mean, ladders)
            };
            let (id_max, id_mean, id_ladders) = measure(Lang::Id, &id_paras);
            let (es_max, es_mean, es_ladders) = measure(Lang::Es, &es_paras);
            println!(
                "width={width:.0}px: ID max_space={id_max:.2}x mean={id_mean:.2}x ladders={id_ladders} | ES max_space={es_max:.2}x mean={es_mean:.2}x ladders={es_ladders}"
            );
            assert_eq!(id_ladders, 0, "Indonesian 3-hyphen ladder at width {width}");
            assert!(
                id_mean <= es_mean + 0.35,
                "Indonesian mean space spread ({id_mean:.2}x) noticeably worse than Spanish ({es_mean:.2}x) at width {width}"
            );
        }
    }

    /// Every justified line is flush or set at its natural spacing, no page
    /// width gives a hyphen ladder or a last line that is a piece of a word,
    /// and a doubled word breaks at its own hyphen.
    #[test]
    fn lines_are_flush_without_ladders_or_stranded_fragments() {
        let em = 16.0;
        let texts: [(Lang, &[&str]); 5] = [
            (
                Lang::Id,
                &[
                    "Para penumpang mengangguk-angguk mendengarkan penjelasan nakhoda, sementara kapal bersebelahan dengan dermaga dan penumpang-penumpangnya berjalan perlahan-lahan menuju ruang tunggu yang berwarna kehijau-hijauan.",
                    "Pemerintah mempertanggungjawabkan penyelenggaraan kepariwisataan berkelanjutan di kepulauan terluar, memperhitungkan ketidakseimbangan perekonomian masyarakat pesisir serta keterbatasan pengangkutan antarpulau.",
                    "Rumah itu berdiri di tepi sungai, dikelilingi pepohonan besar yang daunnya selalu menghijau.",
                ],
            ),
            (
                Lang::En,
                &[
                    "The well-known self-explanatory instructions demonstrated extraordinary responsibilities, notwithstanding the considerable administrative complications surrounding the internationally recognised environmental organisation.",
                    "He walked slowly along the river bank, thinking about everything that had happened since the previous summer, and wondered whether anybody would remember him.",
                ],
            ),
            (
                Lang::De,
                &[
                    "Die Bundesausbildungsförderungsgesetzgebung und die Geschwindigkeitsbegrenzungen auf den Autobahnen beschäftigten die Verwaltungsangestellten während der gesamten Donaudampfschifffahrtsversammlung.",
                    "Er ging langsam am Ufer entlang und dachte über alles nach, was seit dem vergangenen Sommer geschehen war.",
                ],
            ),
            (
                Lang::Fr,
                &[
                    "Les représentants gouvernementaux reconnaissaient l’extraordinaire complexité administrative des établissements d’enseignement supérieur, c’est-à-dire l’incompréhensible enchevêtrement réglementaire.",
                    "Il marchait lentement le long de la rivière en songeant à tout ce qui s’était passé depuis l’été précédent.",
                ],
            ),
            (
                Lang::Es,
                &[
                    "Los representantes gubernamentales reconocieron extraordinariamente la responsabilidad administrativa de las organizaciones internacionales comprometidas con el desarrollo socioeconómico latinoamericano.",
                    "Caminaba despacio por la orilla del río pensando en todo lo que había sucedido desde el verano anterior.",
                ],
            ),
        ];
        for (lang, paras) in texts {
            let (mut lines_total, mut ragged, mut wide, mut hyphens) = (0, 0, 0, 0);
            for width_em in [16.0f32, 18.0, 20.0, 22.0, 25.0, 30.0, 36.0, 42.0] {
                for text in paras {
                    let cells = cells_of(text, em);
                    let width = width_em * em;
                    let c = compose(
                        &cells,
                        width,
                        em * 1.5,
                        em,
                        Opts {
                            justify: true,
                            latin: Some(LatinOpts::new(lang)),
                            ..Default::default()
                        },
                        &[],
                    );
                    let shown = line_strings(text, &c);
                    let mut run = 0;
                    for (i, l) in c.lines.iter().enumerate() {
                        let own = is_hyphen(cells[l.end - 1].ch);
                        run = if l.hyphenated || own { run + 1 } else { 0 };
                        assert!(run < 3, "{lang:?} {width_em} em, ladder: {shown:#?}");
                        hyphens += usize::from(l.hyphenated);
                        if i + 1 == c.lines.len() {
                            break;
                        }
                        lines_total += 1;
                        let gap = c.fits[l.start..l.end]
                            .iter()
                            .map(|f| f.gap)
                            .fold(0.0f32, f32::max);
                        let indent = if i == 0 { em * 1.5 } else { 0.0 };
                        let short = width - indent + l.hang_left + l.hang_right - l.width;
                        assert!(
                            short < 0.5 || gap == 0.0,
                            "{lang:?} {width_em} em, wide and short: {shown:#?}"
                        );
                        for k in l.start..l.end {
                            let set = cells[k].w - c.fits[k].sq_r;
                            assert!(
                                cells[k].ch != ' ' || k + 1 >= l.end || set >= em * 0.1999,
                                "{lang:?} {width_em} em, squeezed: {shown:#?}"
                            );
                        }
                        ragged += usize::from(short >= 0.5 && width_em >= 22.0);
                        wide += usize::from(gap > em * 0.5);
                        let rest: String = text.chars().skip(l.next).collect();
                        let head = shown[i].rsplit(' ').next().unwrap_or("");
                        let tail = rest.split(' ').next().unwrap_or("");
                        // A word wider than a line has to be cut.
                        let fits_whole = (head.len() + tail.len()) as f32 * 0.6 < width_em;
                        assert!(
                            !l.hyphenated || rest.contains(' ') || !fits_whole,
                            "{lang:?} {width_em} em, only a piece of a word left: {shown:#?}"
                        );
                        if lang.is_id() && l.hyphenated {
                            assert!(
                                !(head.trim_end_matches('-').contains('-') || tail.contains('-'))
                                    || head.len() + tail.len() > 20,
                                "{width_em} em, doubled word cut: {shown:#?}"
                            );
                        }
                    }
                }
            }
            println!(
                "{lang:?}: {lines_total} lines, {hyphens} hyphens, {wide} wide, {ragged} ragged"
            );
            assert!(
                ragged <= 1,
                "{lang:?}: {ragged} ragged lines at reading widths"
            );
        }
    }

    /// A font with a narrow space keeps it, and lines next to each other are set
    /// with spaces of about the same width.
    #[test]
    fn narrow_spaces_stay_and_neighbouring_lines_match() {
        let em = 16.0;
        let text = "The nice upside of being born on reaping day is that you can sleep late on your birthday. It is pretty much downhill from there. A day off school hardly compensates for the terror of the name drawing. Even if you survive that, nobody feels like having cake after watching two kids being hauled off to the Capitol for slaughter. I roll over and pull the sheet over my head.";
        let mut cells = cells_of(text, em);
        for c in cells.iter_mut().filter(|c| c.ch == ' ') {
            c.w = em * 0.215;
        }
        let (mut worst, mut uneven, mut pairs) = (f32::MAX, 0, 0);
        for width_em in 20..44 {
            let opts = Opts {
                justify: true,
                latin: Some(LatinOpts::new(Lang::En)),
                ..Default::default()
            };
            let c = compose(&cells, width_em as f32 * em, em * 1.5, em, opts, &[]);
            let set: Vec<f32> = c.lines[..c.lines.len() - 1]
                .iter()
                .filter_map(|l| {
                    (l.start..l.end - 1)
                        .find(|&k| cells[k].ch == ' ')
                        .map(|k| (cells[k].w - c.fits[k].sq_r + c.fits[k].gap) / em)
                })
                .collect();
            worst = set.iter().copied().fold(worst, f32::min);
            pairs += set.len().saturating_sub(1);
            uneven += set
                .windows(2)
                .filter(|w| (w[0] - w[1]).abs() > 0.25)
                .count();
        }
        println!("narrowest {worst} em, {uneven} of {pairs} pairs uneven");
        assert!(worst >= 0.1999, "{worst}");
        assert!(uneven * 12 <= pairs, "{uneven} of {pairs}");
    }
}
