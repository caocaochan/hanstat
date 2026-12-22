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
    let width = width.max(em * 4.0);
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
            let space_sum: f32 = flex_spaces.iter().map(|&i| lc[i].w - lf[i].sq_r).sum();

            if delta < -0.01 && space_sum > 0.0 {
                // Gentle inter-word shrink (down to 0.72× natural space, `latinreq` §4.2).
                let need = -delta;
                let max_shrink = space_sum * 0.28;
                let take = need.min(max_shrink);
                let ratio = take / space_sum;
                for &i in &flex_spaces {
                    lf[i].sq_r += (lc[i].w - lf[i].sq_r) * ratio;
                }
            } else if justify_ok && delta > 0.01 && !flex_spaces.is_empty() {
                // Inter-word justification ONLY — never letter-space inside Latin words!
                let max_extra = space_sum * 2.2;
                if delta <= max_extra {
                    let each = delta / flex_spaces.len() as f32;
                    for &i in &flex_spaces {
                        lf[i].gap += each;
                    }
                } else {
                    // Extreme river guard (e.g. single huge URL on a line): cap stretch at 2.2×
                    // rather than creating unreadable gaps.
                    let each = max_extra / flex_spaces.len() as f32;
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

    // Track hyphenation opportunities from `hypher` inside alphabetic word runs.
    let mut hyph_points: Vec<usize> = Vec::new();
    if latin.hyphenate == HyphenationMode::Auto
        && let Some(hl) = hypher_lang(latin.lang)
    {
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
                let min_left = 3usize;
                let min_right = if latin.lang.is_de() && (we - ws) >= 10 {
                    2
                } else {
                    3
                };
                let mut acc_chars = 0usize;
                for piece in hypher::hyphenate(&word, hl) {
                    acc_chars += piece.chars().count();
                    if acc_chars >= min_left && (we - ws).saturating_sub(acc_chars) >= min_right {
                        let bp = ws + acc_chars;
                        if bp < we && !in_keep(bp) && !uax50::is_cluster_continuation(cells[bp].ch)
                        {
                            hyph_points.push(bp);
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
        if hyph_cursor < hyph_points.len() && hyph_points[hyph_cursor] == at {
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
        if matches!(a, '-' | '\u{2010}' | '–' | '—' | '/')
            && !matches!(b, '-' | '\u{2010}' | '–' | '—' | '/')
            && (b.is_alphabetic() || is_opening_quote(b, latin.lang))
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
            if !leading_hyphen && !es_opening_raya {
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
    let mut pref_letters = vec![0usize; len + 1];
    let mut pref_vis = vec![seg_start; len + 1];

    for offset in 0..len {
        let i = seg_start + offset;
        let adv = f64::from(fits[i].space + cells[i].w - fits[i].sq_l - fits[i].sq_r);
        let ws = is_word_space(i);
        pref_w[offset + 1] = pref_w[offset] + adv;
        pref_space_w[offset + 1] = pref_space_w[offset] + if ws { adv } else { 0.0 };
        pref_spaces[offset + 1] = pref_spaces[offset] + usize::from(ws);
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

    // 3-state backward DP tracking consecutive trailing hyphenated lines
    // (`prev_hyphs`: 0 = none, 1 = 1 in a row, 2 = 2+ in a row).
    // Enforces `latinreq` §4.1 & CSS Text 4 §6.3.5 (no hyphen ladders, no penultimate hyphen).
    let m = breaks.len();
    let mut dp = vec![[f64::INFINITY; 3]; m];
    let mut choice: Vec<[Option<usize>; 3]> = vec![[None; 3]; m];
    dp[m - 1] = [0.0, 0.0, 0.0];

    let justify = opts.justify && opts.align == Align::Start;

    for k in (0..m - 1).rev() {
        let i = breaks[k].idx;
        let is_first = k == 0;

        for prev_h in 0..3usize {
            let mut best = f64::INFINITY;
            let mut best_b = None;

            for b in k + 1..m {
                let j = breaks[b].idx;
                let hyph = breaks[b].kind == BreakKind::Hyphen;
                let is_last = b == m - 1;
                let (avail, nat, sp_w, letters) = line_metrics(i, j, hyph, is_first);
                let min_w = nat - sp_w * 0.28;

                // Stop once even shrunk width overflows (except always allow at least b = k + 1).
                if b > k + 1 && min_w > avail + 0.01 {
                    break;
                }

                let room = avail - nat;
                let mut line_cost = if room < -0.01 {
                    let over = -room;
                    if over <= sp_w * 0.28 + 0.01 {
                        // Gentle shrink inside 28% tolerance.
                        let r = over / (sp_w * 0.28).max(1.0);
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
                    if sp_w <= 0.001 {
                        // No spaces to stretch on a non-final justified line: heavy penalty.
                        let r = room / f64::from(em).max(1.0);
                        40.0 + r * r * 12.0
                    } else {
                        // Preferred stretch: up to +80% of natural word space (1.8× total).
                        let stretch_cap = sp_w * 0.80;
                        let r = room / stretch_cap;
                        if r <= 1.0 {
                            r * r * r
                        } else {
                            1.0 + (r - 1.0).powi(3) * 10.0 + (r - 1.0) * 6.0
                        }
                    }
                } else {
                    // Ragged right (`text-align: left`): minimize raggedness smoothly.
                    let r = room / avail.max(1.0);
                    r * r * 6.0
                };

                // Hyphenation penalties (`latinreq` §4.1, CSS Text 4 §6.3.5).
                if hyph {
                    line_cost += if justify { 2.5 } else { 8.0 };
                    if prev_h == 1 {
                        line_cost += 28.0; // Discourage 2 consecutive hyphens.
                    } else if prev_h >= 2 {
                        line_cost += 400.0; // Effectively forbid 3+ hyphen ladders.
                    }
                    // Penalize hyphenating the penultimate line onto the final line (`hyphenate-limit-last`).
                    if b + 1 == m - 1 {
                        line_cost += 35.0;
                    }
                }

                let next_h = if hyph { (prev_h + 1).min(2) } else { 0 };
                let total = line_cost + dp[b][next_h];
                if total < best {
                    best = total;
                    best_b = Some(b);
                }
            }

            if best_b.is_none() && k + 1 < m {
                best_b = Some(k + 1);
                best = 1e8 + dp[k + 1][0];
            }
            dp[k][prev_h] = best;
            choice[k][prev_h] = best_b;
        }
    }

    // Reconstruct optimal line list.
    let mut out = Vec::new();
    let mut k = 0usize;
    let mut prev_h = 0usize;
    while k < m - 1 {
        let next_k = choice[k][prev_h].unwrap_or(k + 1).max(k + 1).min(m - 1);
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
        prev_h = if hyph { (prev_h + 1).min(2) } else { 0 };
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
}
