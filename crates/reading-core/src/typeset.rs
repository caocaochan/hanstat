//! East Asian paragraph composition (CLREQ / JLREQ / KLREQ), shared by the
//! desktop and Android readers. Each platform measures its cells (advance,
//! and for punctuation the blank half its font leaves) and draws the result;
//! everything between is here:
//!
//! - an optimal backward dynamic-programming line composer (Knuth–Plass
//!   style) balancing gentle punctuation compression against stretch, with
//!   Korean mid-word penalties and no one-character last line;
//! - kinsoku (`NO_START`, `NO_END`), pairs never split (`——`, `……`, the
//!   digits of one number), Korean word / syllable breaks (KLREQ §7.1) in
//!   three modes, and `keep` ranges (a group ruby's base, JLREQ 3.3.4);
//! - adjacent punctuation squeeze (CLREQ §6.3.2.2, KLREQ §7.3.3), optical
//!   alignment of an opening bracket at a wrapped line's start and of a
//!   closing mark at a justified line's end (CLREQ §6.3.2.4);
//! - quarter-em CJK–Latin spacing (CLREQ §6.3.3), dropped at line start;
//! - justification (at most `MAX_GAP` em a gap, never inside Latin words or
//!   squeezed pairs) and KLREQ §7.2 Korean justification;
//! - start, centred or end alignment.
//!
//! Vertical text uses the same composer: cells are measured along the
//! column, and an upright run (tate-chu-yoko) is one ideographic cell.

use std::ops::Range;

use crate::{chars, hangul};

/// Characters that may not start a line (CLREQ / JLREQ / KLREQ 避头).
pub const NO_START: &str = "、。，．,.：:；;？?！!）)］]｝}〕〉》」』】〙〗〟’”｠»ヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖ々〻‐゠–〜～・…‥％%℃°′″";
/// Characters that may not end a line (CLREQ / JLREQ / KLREQ 避尾).
pub const NO_END: &str = "（(［[｛{〔〈《「『【〘〖〝‘“｟«";
/// Opening marks whose blank (left) half can be squeezed.
pub const OPEN_PUNCT: &str = "「『（《【〔〈‘“［｛〖〘";
/// Closing marks whose blank (right) half can be squeezed.
pub const CLOSE_PUNCT: &str = "」』）》】〕〉’”］｝〗〙。，、；：．！？";
const KO_OPEN: &str = "（｛［〔《「『〈【‘“([{";
const KO_CLOSE: &str = "）｝］〕》」』〉】’”)]}";
const KO_MIDDLE: &str = "·:;：；";

/// Maximum extra justification spacing per legal gap, in ems.
pub const MAX_GAP: f32 = 0.125;
/// Korean mid-word break penalties (`KoBreaks::Auto`).
const MID_WORD: f64 = 0.5;
const MID_WORD_AGAIN: f64 = 1.5;

/// A punctuation mark's squeezable blank: `(is_opening, blank)`.
pub type PunctClass = Option<(bool, f32)>;

/// Where Korean lines may break (KLREQ §7.1).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum KoBreaks {
    /// Between words only.
    Words,
    /// Between words, inside a word when that sets much better.
    #[default]
    Auto,
    /// Between any two syllables.
    Syllables,
}

impl KoBreaks {
    pub const ALL: [KoBreaks; 3] = [KoBreaks::Auto, KoBreaks::Syllables, KoBreaks::Words];

    pub fn title(self) -> &'static str {
        match self {
            KoBreaks::Auto => "Auto",
            KoBreaks::Syllables => "Syllables (음절)",
            KoBreaks::Words => "Words (어절)",
        }
    }

    fn syllables(self) -> bool {
        self != KoBreaks::Words
    }
}

/// First-line indentation for Korean body paragraphs (KLREQ §7.2).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum KoIndent {
    /// No automatic first-line indent.
    #[default]
    None,
    /// Indent 1 em on paragraphs following another paragraph (not after a heading).
    AfterHeading,
    /// Indent 1 em on every body paragraph.
    EveryParagraph,
}

impl KoIndent {
    pub const ALL: [KoIndent; 3] = [
        KoIndent::None,
        KoIndent::AfterHeading,
        KoIndent::EveryParagraph,
    ];

    pub fn title(self) -> &'static str {
        match self {
            KoIndent::None => "None",
            KoIndent::AfterHeading => "After heading",
            KoIndent::EveryParagraph => "Every paragraph",
        }
    }
}

/// Where a line sits when it is shorter than the measure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Start,
    Center,
    /// Flush to the end (地付き, `text-align: end`).
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Opts {
    /// A Korean paragraph, and where its lines may break.
    pub korean: Option<KoBreaks>,
    /// A Japanese paragraph: a full stop keeps its blank mid-line (JLREQ §3.8.3).
    pub japanese: bool,
    pub squeeze_punct: bool,
    pub latin_gap: bool,
    pub justify: bool,
    pub align: Align,
}

/// One character (or one upright run) as measured by the platform.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// The character; an upright run passes an ideograph (`'一'`).
    pub ch: char,
    /// Its advance along the line (along the column in vertical text).
    pub w: f32,
    /// Its font size: the CJK–Latin gap is a quarter of it.
    pub em: f32,
    /// For punctuation: the blank half the font leaves, when it can be squeezed.
    pub punct: PunctClass,
}

/// How a cell is set on its line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    /// Where its glyph is drawn, from the line's start (indent and
    /// alignment included; already moved back by `sq_l`).
    pub x: f32,
    /// Blank taken off its start and end.
    pub sq_l: f32,
    pub sq_r: f32,
    /// Space before it (CJK–Latin or Korean punctuation spacing; 0 at line start).
    pub space: f32,
    /// Justification space after it.
    pub gap: f32,
}

impl Fit {
    /// Its visible cell: start and width (hit testing and highlights).
    pub fn visible(&self, cell: &Cell) -> (f32, f32) {
        (
            self.x + self.sq_l,
            (cell.w - self.sq_l - self.sq_r).max(0.0),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its cells (`end` excludes a hard break `\n`).
    pub start: usize,
    pub end: usize,
    /// Where the next line starts (past a hard break).
    pub next: usize,
    /// Indent plus the alignment offset: where its first cell starts.
    pub x0: f32,
    /// Its natural width with the cells set (no trailing ASCII spaces).
    pub width: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Composed {
    pub lines: Vec<Line>,
    /// One per input cell.
    pub fits: Vec<Fit>,
}

/// Compose `cells` into lines `width` wide, the first indented by `indent`
/// (not when it starts with an ideographic space). `em` is the paragraph's
/// font size. `keep`: cell ranges never broken inside, unless longer than
/// half a line.
pub fn compose(
    cells: &[Cell],
    width: f32,
    indent: f32,
    em: f32,
    opts: Opts,
    keep: &[Range<usize>],
) -> Composed {
    let n = cells.len();
    if n == 0 {
        return Composed::default();
    }
    let em = em.max(1.0);
    let width = width.max(em * 2.0);
    let mut fits = vec![Fit::default(); n];
    let mut classes: Vec<PunctClass> = if opts.squeeze_punct {
        cells
            .iter()
            .map(|c| {
                c.punct
                    .filter(|_| !(opts.korean.is_some() && western_mark(c.ch)))
            })
            .collect()
    } else {
        vec![None; n]
    };

    // Adjacent punctuation squeeze (CLREQ §6.3.2.2 / KLREQ §7.3.3).
    if opts.korean.is_some() {
        if opts.squeeze_punct {
            ko_punctuation(cells, &classes, &mut fits, em);
        }
        classes.fill(None);
    } else {
        for i in 1..n {
            let (Some(ca), Some(cb)) = (classes[i - 1], classes[i]) else {
                continue;
            };
            if !ca.0 && fits[i - 1].sq_r == 0.0 {
                fits[i - 1].sq_r = ca.1;
            } else if cb.0 && fits[i].sq_l == 0.0 {
                fits[i].sq_l = cb.1;
            }
        }
    }

    // Quarter-em CJK–Latin spacing (CLREQ §6.3.3); dropped at line start.
    if opts.latin_gap && opts.korean.is_none() {
        for i in 1..n {
            let (a, b) = (cells[i - 1].ch, cells[i].ch);
            if (ideograph(a) && latin_alnum(b)) || (latin_alnum(a) && ideograph(b)) {
                fits[i].space += cells[i].em * 0.25;
            }
        }
    }

    let indent = if cells[0].ch == '\u{3000}' {
        0.0
    } else {
        indent
    };
    let justify = opts.justify
        && opts.align == Align::Start
        && (opts.korean.is_some() || cells.iter().any(|c| cjk(c.ch)));
    let half = width / 2.0;
    let keep: Vec<Range<usize>> = keep
        .iter()
        .filter(|r| r.end <= n && cells[r.start..r.end].iter().map(|c| c.w).sum::<f32>() <= half)
        .cloned()
        .collect();
    let set = Set {
        cells,
        classes: &classes,
        fits: &fits,
        width,
        indent,
        em,
        justify,
        korean: opts.korean,
        japanese: opts.japanese,
    };
    let plan = set.plan(|at| {
        !keep.iter().any(|r| r.start < at && at < r.end)
            && match opts.korean {
                Some(k) => ko_break_ok(cells[at - 1].ch, cells[at].ch, k.syllables()),
                None => break_ok(cells[at - 1].ch, cells[at].ch),
            }
    });

    let mut lines = Vec::with_capacity(plan.len());
    for (line_no, lp) in plan.into_iter().enumerate() {
        let (start, end) = (lp.start, lp.end);
        let last_line = lp.next >= n;
        let forced = lp.end != lp.next;
        let line_indent = if line_no == 0 { indent } else { 0.0 };
        let avail = (width - line_indent).max(em);
        let lc = &cells[start..end];
        let lclass = &classes[start..end];
        let lf = &mut fits[start..end];
        if let Some(f) = lf.first_mut() {
            f.space = 0.0;
        }

        // An opening bracket starting a wrapped line sits flush with the
        // margin (CLREQ §6.3.2.4).
        let mut lead_saved = 0.0;
        if opts.squeeze_punct
            && opts.korean.is_none()
            && line_no > 0
            && let (Some(first), Some(Some((true, room)))) = (lf.first_mut(), lclass.first())
            && first.sq_l == 0.0
        {
            first.sq_l = *room;
            lead_saved = *room;
        }

        let need = (lp.shrink - lead_saved).max(0.0);
        if need > 0.0 {
            if opts.korean == Some(KoBreaks::Words) {
                let room: f32 = (0..lc.len())
                    .filter(|&i| ko_space(lc, i))
                    .map(|i| lc[i].w)
                    .sum();
                if room > 0.0 {
                    let ratio = (need / room).min(0.2);
                    for i in 0..lc.len() {
                        if ko_space(lc, i) {
                            lf[i].sq_r = lc[i].w * ratio;
                        }
                    }
                }
            } else {
                compress(lc, lf, lclass, opts.japanese, need);
            }
        }

        // Trailing ASCII spaces hang outside the measure.
        let visible = lc.iter().rposition(|c| c.ch != ' ').map_or(0, |i| i + 1);
        let justify_ok = !(last_line || forced);
        let advance = |c: &Cell, f: &Fit| f.space + c.w - f.sq_l - f.sq_r;

        // A closing mark ending a justified line gives up half its blank
        // so its ink lines up with the ideographs above and below.
        if opts.squeeze_punct
            && opts.korean.is_none()
            && justify
            && justify_ok
            && visible > 2
            && let Some((false, room)) = lclass[visible - 1]
            && lf[visible - 1].sq_r == 0.0
        {
            let trim = room * 0.5;
            let natural: f32 = (0..visible).map(|i| advance(&lc[i], &lf[i])).sum();
            let open = (0..visible - 1)
                .filter(|&i| gap_opens(lc[i].ch, lc[i + 1].ch, &lf[i], &lf[i + 1]))
                .count();
            if open > 0 && (avail - (natural - trim)) <= open as f32 * MAX_GAP * em {
                lf[visible - 1].sq_r = trim;
            }
        }

        let natural: f32 = (0..visible).map(|i| advance(&lc[i], &lf[i])).sum();
        let room = avail - natural;
        if justify && justify_ok && visible > 1 && room > 0.0 {
            if let Some(k) = opts.korean {
                spread_korean(&lc[..visible], k.syllables(), em, room, &mut lf[..visible]);
            } else {
                let open: Vec<usize> = (0..visible - 1)
                    .filter(|&i| gap_opens(lc[i].ch, lc[i + 1].ch, &lf[i], &lf[i + 1]))
                    .collect();
                if !open.is_empty() {
                    let each = room / open.len() as f32;
                    if each <= MAX_GAP * em {
                        for i in open {
                            lf[i].gap = each;
                        }
                    }
                }
            }
        }

        let x0 = line_indent
            + match opts.align {
                Align::Start => 0.0,
                Align::Center => room.max(0.0) * 0.5,
                Align::End => room.max(0.0),
            };
        let mut x = x0;
        for (i, (c, f)) in lc.iter().zip(lf.iter_mut()).enumerate() {
            x += -f.sq_l + if i == 0 { 0.0 } else { f.space };
            f.x = x;
            x += c.w - f.sq_r + f.gap;
        }
        let width_set = (0..visible)
            .map(|i| advance(&lc[i], &lf[i]) + lf[i].gap)
            .sum();
        lines.push(Line {
            start,
            end,
            next: lp.next,
            x0,
            width: width_set,
        });
    }
    Composed { lines, fits }
}

/// How a run of characters is set in vertical text, when not one to a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalRun {
    /// Across in one upright cell (tate-chu-yoko, 縦中横): two half-width
    /// digits, or two of `!?` (JLREQ 3.4).
    Across,
    /// Turned a quarter clockwise at the letters' own advances (JLREQ 3.2.3,
    /// CLREQ): any other run of two or more printable ASCII characters, word
    /// spaces inside. One letter alone stays upright in its cell.
    Sideways,
}

/// The runs of `chars` (character indices) set across or sideways in vertical
/// text; shared by the desktop and Android readers.
pub fn vertical_runs(chars: &[char]) -> Vec<(Range<usize>, VerticalRun)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !matches!(chars[i], '!'..='~') {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && matches!(chars[j], ' '..='~') {
            j += 1;
        }
        let mut end = j;
        while chars[end - 1] == ' ' {
            end -= 1;
        }
        let run = &chars[i..end];
        if run.len() == 2
            && (run.iter().all(char::is_ascii_digit) || run.iter().all(|c| matches!(c, '!' | '?')))
        {
            out.push((i..end, VerticalRun::Across));
        } else if run.iter().filter(|c| **c != ' ').count() >= 2 {
            out.push((i..end, VerticalRun::Sideways));
        }
        i = j;
    }
    out
}

/// A wide (CJK) character or East Asian punctuation.
pub fn cjk(c: char) -> bool {
    chars::is_wide(c)
        || matches!(
            c,
            '\u{3000}'..='\u{303F}'
                | '\u{31F0}'..='\u{31FF}'
                | '\u{FF00}'..='\u{FFEF}'
                | '\u{2014}'
                | '\u{2026}'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

fn ideograph(c: char) -> bool {
    chars::is_han(c) || matches!(c, '\u{3040}'..='\u{30FF}')
}

fn latin_alnum(c: char) -> bool {
    c.is_alphanumeric() && !chars::is_wide(c) && !hangul::is_hangul(c)
}

fn ko_letter(c: char) -> bool {
    hangul::is_syllable(c) || chars::is_han(c)
}

fn western_mark(c: char) -> bool {
    matches!(c, '\u{2018}'..='\u{201F}' | '\u{2026}' | '\u{2014}')
}

/// Pairs never split across lines: doubled dashes and leaders (JLREQ cl-08),
/// and digits of one number, half or full width (２０２６ is one word).
pub fn paired_chars(a: char, b: char) -> bool {
    let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
    (a == b && matches!(a, '—' | '…' | '‥' | '─' | '―' | '⋯')) || (digit(a) && digit(b))
}

fn mid_word(a: char, b: char) -> bool {
    ko_letter(a) && ko_letter(b) && (hangul::is_syllable(a) || hangul::is_syllable(b))
}

/// May a line break between `a` and `b` (Chinese / Japanese)?
pub fn break_ok(a: char, b: char) -> bool {
    if b == ' ' {
        return false;
    }
    if a == ' ' || a == '\u{3000}' {
        return true;
    }
    if NO_START.contains(b) || NO_END.contains(a) || paired_chars(a, b) {
        return false;
    }
    if cjk(a) || cjk(b) {
        return true;
    }
    a == '-' && b.is_alphanumeric()
}

/// May a Korean line break between `a` and `b`?
pub fn ko_break_ok(a: char, b: char, syllables: bool) -> bool {
    if b == ' ' {
        return false;
    }
    if a == ' ' || a == '\u{3000}' {
        return true;
    }
    if NO_START.contains(b) || NO_END.contains(a) || b == '·' || paired_chars(a, b) {
        return false;
    }
    if ko_letter(a) && ko_letter(b) {
        return syllables;
    }
    let cjk_mark = |c: char| cjk(c) && !western_mark(c) && !ko_letter(c);
    if cjk_mark(a) || cjk_mark(b) {
        return true;
    }
    a == '-' && b.is_alphanumeric()
}

fn gap_opens(a: char, b: char, fa: &Fit, fb: &Fit) -> bool {
    if paired_chars(a, b) || fa.sq_r > 0.0 || fb.sq_l > 0.0 {
        return false;
    }
    a == ' ' || cjk(a) || cjk(b)
}

fn ko_space(cells: &[Cell], i: usize) -> bool {
    let word = |c: &Cell| c.ch.is_alphanumeric() || ko_letter(c.ch);
    i > 0
        && cells[i].ch == ' '
        && cells[i].w > 0.0
        && word(&cells[i - 1])
        && cells.get(i + 1).is_some_and(word)
}

fn ko_letter_gap(a: char, b: char) -> bool {
    !paired_chars(a, b) && mid_word(a, b)
}

fn punct_room(f: &Fit, class: PunctClass) -> f32 {
    match class {
        Some((true, room)) if f.sq_l == 0.0 => room,
        Some((false, room)) if f.sq_r == 0.0 => room,
        _ => 0.0,
    }
}

/// KLREQ §7.3.3 Korean punctuation spacing and squeezing.
fn ko_punctuation(cells: &[Cell], classes: &[PunctClass], fits: &mut [Fit], em: f32) {
    let mark = |c: char, set: &str| set.contains(c);
    for i in 1..cells.len() {
        let (a, b) = (cells[i - 1].ch, cells[i].ch);
        if a.is_whitespace() || b.is_whitespace() {
            continue;
        }
        let closing = mark(a, KO_CLOSE);
        let opening = mark(b, KO_OPEN);
        if !closing && !opening {
            continue;
        }
        let after = classes[i - 1].filter(|c| !c.0).map_or(0.0, |c| c.1);
        let before = classes[i].filter(|c| c.0).map_or(0.0, |c| c.1);
        if (closing && opening)
            || (closing && mark(b, KO_MIDDLE))
            || (mark(a, KO_MIDDLE) && opening)
        {
            fits[i - 1].sq_r = after;
            fits[i].sq_l = before;
            fits[i].space = em * if closing && opening { 0.5 } else { 0.25 };
        } else if opening && mark(a, KO_OPEN) {
            fits[i].sq_l = before;
        } else if closing && mark(b, KO_CLOSE) {
            fits[i - 1].sq_r = after;
        } else if opening && cells.get(i + 1).is_some_and(|c| mark(c.ch, KO_OPEN)) {
            fits[i].space = (em * 0.5 - before).max(0.0);
        } else if closing && i >= 2 && mark(cells[i - 2].ch, KO_CLOSE) {
            fits[i].space = (em * 0.5 - after).max(0.0);
        }
    }
}

/// Line shrinking tiers, in order (JLREQ §3.8.3, CLREQ §6.2.2.3): Western
/// word spaces to a quarter em, bracket blanks, pause-mark blanks (，、；：),
/// the CJK–Latin gap to an eighth em, and last full stops (。？！; never in
/// Japanese mid-line, where the stop's blank separates sentences).
const TIER_WORD: u8 = 0;
const TIER_BRACKET: u8 = 1;
const TIER_PAUSE: u8 = 2;
const TIER_GAP: u8 = 3;
const TIER_STOP: u8 = 4;
const PAUSE_MARKS: &str = "，、；：､";
const STOP_MARKS: &str = "。．！？｡";

/// What a cell can still give up when its line is too long, and in which
/// tier; the CJK–Latin gap (`Fit::space`) is reduced apart.
fn reducible(
    c: &Cell,
    f: &Fit,
    class: PunctClass,
    korean: bool,
    japanese: bool,
) -> Option<(u8, f32)> {
    if c.ch == ' ' {
        let room = if korean {
            0.0
        } else {
            c.w - f.sq_r - c.em * 0.25
        };
        return (room > 0.0).then_some((TIER_WORD, room));
    }
    let room = punct_room(f, class);
    if room <= 0.0 {
        return None;
    }
    let tier = if STOP_MARKS.contains(c.ch) {
        if japanese {
            return None;
        }
        TIER_STOP
    } else if PAUSE_MARKS.contains(c.ch) {
        TIER_PAUSE
    } else {
        TIER_BRACKET
    };
    Some((tier, room))
}

/// Shrinks a line by `need`, tier by tier, each tier shared out equally in
/// proportion to what its cells can give (JLREQ §3.8.3: no one mark looks
/// half-width beside full ones).
fn compress(
    cells: &[Cell],
    line: &mut [Fit],
    classes: &[PunctClass],
    japanese: bool,
    mut need: f32,
) {
    for tier in [TIER_WORD, TIER_BRACKET, TIER_PAUSE, TIER_GAP, TIER_STOP] {
        if tier == TIER_GAP {
            let spaces: f32 = line.iter().skip(1).map(|f| f.space).sum();
            if spaces > 0.0 {
                let take = need.min(spaces * 0.5);
                let scale = 1.0 - take / spaces;
                for f in line.iter_mut().skip(1) {
                    f.space *= scale;
                }
                need -= take;
            }
        } else {
            let room_of = |i: usize, f: &Fit| {
                reducible(&cells[i], f, classes[i], false, japanese)
                    .filter(|&(t, _)| t == tier)
                    .map_or(0.0, |(_, r)| r)
            };
            let total: f32 = line.iter().enumerate().map(|(i, f)| room_of(i, f)).sum();
            if total > 0.0 {
                let share = (need / total).min(1.0);
                for i in 0..line.len() {
                    let take = room_of(i, &line[i]) * share;
                    match classes[i] {
                        Some((true, _)) => line[i].sq_l += take,
                        _ => line[i].sq_r += take,
                    }
                }
                need -= total * share;
            }
        }
        if need <= 0.001 {
            return;
        }
    }
}

/// KLREQ §7.2 Korean justification.
fn spread_korean(cells: &[Cell], syllables: bool, em: f32, room: f32, fits: &mut [Fit]) {
    let mut left = room;
    let cap = if syllables { 0.5 } else { 1.0 };
    let space_room: f32 = (0..cells.len())
        .filter(|&i| ko_space(cells, i))
        .map(|i| cells[i].w)
        .sum::<f32>()
        * cap;
    if space_room > 0.0 {
        let k = (left / space_room).min(1.0);
        for i in 0..cells.len() {
            if ko_space(cells, i) {
                fits[i].gap = cells[i].w * cap * k;
            }
        }
        left -= space_room * k;
    }
    if left > 0.01 {
        let count = cells
            .windows(2)
            .filter(|w| ko_letter_gap(w[0].ch, w[1].ch))
            .count();
        let each =
            (left / count.max(1) as f32).min(if syllables { MAX_GAP * em } else { 0.03 * em });
        for (i, w) in cells.windows(2).enumerate() {
            if ko_letter_gap(w[0].ch, w[1].ch) {
                fits[i].gap += each;
            }
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct LinePlan {
    start: usize,
    end: usize,
    next: usize,
    shrink: f32,
}

struct Set<'a> {
    cells: &'a [Cell],
    classes: &'a [PunctClass],
    fits: &'a [Fit],
    width: f32,
    indent: f32,
    em: f32,
    justify: bool,
    korean: Option<KoBreaks>,
    japanese: bool,
}

impl Set<'_> {
    /// The optimal backward DP line plan; `can_break(i)`: between cells `i - 1` and `i`.
    fn plan(&self, can_break: impl Fn(usize) -> bool) -> Vec<LinePlan> {
        #[derive(Default, Clone, Copy)]
        struct Sums {
            natural: f64,
            min: f64,
            gaps: usize,
            stretch: f64,
            letters: usize,
            visible: usize,
        }
        let (cells, fits, em, justify) = (self.cells, self.fits, self.em, self.justify);
        let syllables = self.korean.map(KoBreaks::syllables);
        let mut sums = Vec::with_capacity(cells.len() + 1);
        let mut m = Sums::default();
        sums.push(m);
        for (i, c) in cells.iter().enumerate() {
            let f = &fits[i];
            let advance = f64::from(f.space + c.w - f.sq_l - f.sq_r);
            if c.ch != ' ' {
                m.visible = i + 1;
            }
            m.natural += advance;
            match syllables {
                None => {
                    let room =
                        reducible(c, f, self.classes[i], false, self.japanese).map_or(0.0, |r| r.1);
                    m.min += advance - f64::from(room + f.space * 0.5);
                    m.gaps +=
                        usize::from(i > 0 && gap_opens(cells[i - 1].ch, c.ch, &fits[i - 1], f));
                    m.letters += usize::from(c.ch.is_alphanumeric());
                }
                Some(syl) => {
                    let space = ko_space(cells, i);
                    m.min += advance
                        - if justify && !syl && space {
                            f64::from(c.w) * 0.2
                        } else {
                            0.0
                        };
                    if space {
                        m.stretch += f64::from(c.w) * if syl { 0.5 } else { 1.0 };
                    }
                    m.gaps += usize::from(i > 0 && ko_letter_gap(cells[i - 1].ch, c.ch));
                    m.letters += usize::from(hangul::is_syllable(c.ch));
                }
            }
            sums.push(m);
        }
        let (mid_word_pen, again_pen) = match self.korean {
            Some(KoBreaks::Auto) => (MID_WORD, MID_WORD_AGAIN),
            _ => (0.0, 0.0),
        };

        let mut lines = Vec::new();
        let mut start = 0;
        while start < cells.len() {
            let end = cells[start..]
                .iter()
                .position(|c| c.ch == '\n')
                .map_or(cells.len(), |k| start + k);
            let next = end + usize::from(end < cells.len());
            let measure = |i: usize| self.width - if i == 0 { self.indent } else { 0.0 };
            let visible = |i: usize, j: usize| sums[j].visible.max(i);
            let natural = |i: usize, j: usize| {
                (sums[visible(i, j)].natural - sums[i].natural) as f32 - fits[i].space
            };
            if start == end || natural(start, end) <= measure(start) + 0.01 {
                lines.push(LinePlan {
                    start,
                    end,
                    next,
                    shrink: 0.0,
                });
                start = next;
                continue;
            }

            let mut breaks = vec![start];
            breaks.extend((start + 1..end).filter(|&i| can_break(i)));
            breaks.push(end);

            let mut cost = vec![0.0f64; breaks.len()];
            let mut choices: Vec<Option<usize>> = vec![None; breaks.len()];
            for k in (0..breaks.len() - 1).rev() {
                let i = breaks[k];
                let avail = measure(i);
                let leading = fits[i].space * if syllables.is_some() { 1.0 } else { 0.5 };
                let count = breaks[k + 1..].partition_point(|&j| {
                    (sums[visible(i, j)].min - sums[i].min) as f32 - leading <= avail + 0.01
                });
                let mut best = f64::INFINITY;
                for b in (k + 1..=k + count).rev().take(8) {
                    let j = breaks[b];
                    let room = avail - natural(i, j);
                    let gaps = sums[visible(i, j)].gaps.saturating_sub(sums[i + 1].gaps);
                    let stretch = match syllables {
                        None => gaps as f32 * em * MAX_GAP,
                        Some(syl) => {
                            (sums[visible(i, j)].stretch - sums[i].stretch) as f32
                                + gaps as f32 * em * if syl { MAX_GAP } else { 0.03 }
                        }
                    };
                    let badness = if j == end
                        && i != start
                        && sums[j].letters - sums[i].letters == 1
                        && (justify || syllables.is_some())
                    {
                        // No lonely one-character last line.
                        100.0
                    } else if room < -0.01 {
                        // Gentle punctuation compression before stretching the line.
                        0.35 * (room / em).powi(2)
                    } else if j == end || !justify {
                        0.0
                    } else if room <= stretch + 0.01 {
                        let floor = if syllables.is_some() {
                            0.01
                        } else {
                            em * MAX_GAP
                        };
                        (room / stretch.max(floor)).powi(2)
                    } else {
                        2.0 + (room / em).powi(2)
                    };
                    let inside = |at: usize| {
                        syllables.is_some()
                            && at > start
                            && at < end
                            && mid_word(cells[at - 1].ch, cells[at].ch)
                    };
                    let words = match (inside(i), inside(j)) {
                        (true, true) => mid_word_pen + again_pen,
                        (_, true) => mid_word_pen,
                        _ => 0.0,
                    };
                    let score = cost[b] + 1.0 + f64::from(badness) + words;
                    if score < best {
                        best = score;
                        choices[k] = Some(b);
                    }
                    if !justify && syllables.is_none() {
                        break;
                    }
                }
                cost[k] = if best.is_finite() {
                    best
                } else {
                    cost[k + 1] + 1000.0
                };
            }

            let mut i = start;
            while i < end {
                let k = breaks.partition_point(|&b| b < i);
                let j = if breaks.get(k) == Some(&i)
                    && let Some(b) = choices[k]
                {
                    breaks[b]
                } else {
                    // Emergency break: an unbreakable run wider than the measure.
                    // A leader or dash run longer than the line breaks between
                    // its pairs (…… | ……) rather than overflow.
                    let between_pairs = |j: usize| {
                        let c = cells[j].ch;
                        !c.is_ascii_digit() && !('０'..='９').contains(&c) && {
                            let run = cells[i..j].iter().rev().take_while(|x| x.ch == c).count();
                            run >= 2 && run % 2 == 0
                        }
                    };
                    let mut j = i + 1;
                    while j < end
                        && ((paired_chars(cells[j - 1].ch, cells[j].ch)
                            && !(between_pairs(j) && natural(i, j + 1) > measure(i) + 0.01))
                            || natural(i, j + 1) <= measure(i) + 0.01)
                    {
                        j += 1;
                    }
                    let legal = breaks.partition_point(|&b| b <= j);
                    if breaks[legal - 1] > i {
                        breaks[legal - 1]
                    } else {
                        j
                    }
                };
                lines.push(LinePlan {
                    start: i,
                    end: j,
                    next: if j == end { next } else { j },
                    shrink: (natural(i, j) - measure(i)).max(0.0),
                });
                i = j;
            }
            start = next;
        }
        lines
    }
}

/// Canonical vertical presentation form for punctuation and brackets in vertical
/// text (union of desktop reader, quote export, and Android vertical forms).
///
/// Pass `include_stops = false` when the renderer applies the OpenType `vert`
/// feature (so regional `，、。：；！？` placement comes from the font), and
/// `include_stops = true` when drawing without `vert` (Android Canvas, quote
/// export).
pub fn vertical_punct_form(ch: char, include_stops: bool) -> Option<char> {
    Some(match ch {
        '「' | '“' => '﹁',
        '」' | '”' => '﹂',
        '『' | '‘' => '﹃',
        '』' | '’' => '﹄',
        '《' => '︽',
        '》' => '︾',
        '〈' => '︿',
        '〉' => '﹀',
        '（' | '(' => '︵',
        '）' | ')' => '︶',
        '【' | '[' => '︻',
        '】' | ']' => '︼',
        '〔' => '︹',
        '〕' => '︺',
        '〖' => '︗',
        '〗' => '︘',
        '｛' => '︷',
        '｝' => '︸',
        '［' => '﹇',
        '］' => '﹈',
        '—' | '─' => '︱',
        '…' => '︙',
        '‥' => '︰',
        '，' if include_stops => '︐',
        '、' if include_stops => '︑',
        '。' if include_stops => '︒',
        '：' if include_stops => '︓',
        '；' if include_stops => '︔',
        '！' if include_stops => '︕',
        '？' if include_stops => '︖',
        _ => return None,
    })
}

/// Whether `ch` is a corner-placed CJK stop/comma whose vertical presentation
/// form should be skipped when the font's regional glyph already centres it
/// (e.g. Traditional Chinese Taiwan fonts).
pub fn is_corner_vertical_punct(ch: char) -> bool {
    matches!(ch, '，' | '、' | '。' | '：' | '；')
}

/// Characters that receive a CSS `text-emphasis` mark (skipping spaces and
/// punctuation except iteration/prolonged marks `々`, `〆`, `ー`).
pub fn takes_emphasis(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '々' | '〆' | 'ー')
}

/// Shared punctuation ink-bound probe heuristic: decides how much squeeze room
/// a fullwidth opening or closing punctuation glyph has from its measured cell
/// width and ink `[ink_lo, ink_hi]` span.
pub fn probe_punct_room(
    open: bool,
    cell: f32,
    font_px: f32,
    ink_lo: f32,
    ink_hi: f32,
) -> Option<(bool, f32)> {
    if cell < font_px * 0.8 {
        return None;
    }
    let half = cell * 0.5;
    let candidate = if open && ink_lo >= cell * 0.42 {
        Some((true, ink_lo.min(half)))
    } else if !open && ink_hi <= cell * 0.58 {
        Some((false, (cell - ink_hi).min(half)))
    } else {
        None
    };
    candidate.filter(|(_, room)| *room > font_px * 0.2)
}

/// JLREQ ruby font size (half the base font size, capped to fit the inter-line
/// gap with 2px breathing room; `None` when smaller than 7px).
pub fn ruby_size(font_size: f32, gap: f32) -> Option<f32> {
    let size = (font_size * 0.5).min(gap - 2.0);
    (size >= 7.0).then_some(size)
}

/// Splits `text` into whole-character pieces in proportion to `widths` (a ruby
/// annotation whose base wraps across lines).
pub fn split_ruby(text: &str, widths: &[f32]) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let total: f32 = widths.iter().sum::<f32>().max(1.0);
    let mut out = Vec::with_capacity(widths.len());
    let mut at = 0usize;
    let mut acc = 0.0f32;
    for (i, w) in widths.iter().enumerate() {
        acc += w;
        let end = if i + 1 == widths.len() {
            chars.len()
        } else {
            ((acc / total) * chars.len() as f32).round() as usize
        }
        .clamp(at, chars.len());
        out.push(chars[at..end].iter().collect());
        at = end;
    }
    out
}

/// One ruby run along a line (or column): base span `[b0, b1]` and advances of
/// its reading's characters.
#[derive(Clone, Debug, PartialEq)]
pub struct RubyRun {
    pub b0: f32,
    pub b1: f32,
    pub advances: Vec<f32>,
}

/// JLREQ 1:2:1 ruby placement along an axis without moving base text:
/// - Reading shorter than base: spread evenly with half-space at ends (1:2:1).
/// - Reading longer than base: centred with overhang.
/// - Adjacent colliding runs are pushed apart (forward, then pulled back from `hi`).
pub fn place_ruby(runs: &[RubyRun], lo: f32, hi: f32) -> Vec<Vec<f32>> {
    let mut starts = Vec::with_capacity(runs.len());
    let mut spans = Vec::with_capacity(runs.len());
    let mut extras = Vec::with_capacity(runs.len());
    for r in runs {
        let len: f32 = r.advances.iter().sum();
        let base = r.b1 - r.b0;
        let n = r.advances.len().max(1) as f32;
        let (start, extra) = if len < base {
            let gap = (base - len) / n;
            (r.b0 + gap * 0.5, gap)
        } else {
            ((r.b0 + r.b1 - len) * 0.5, 0.0)
        };
        starts.push(start);
        spans.push(len + extra * (n - 1.0));
        extras.push(extra);
    }
    let mut prev_end = lo;
    for i in 0..runs.len() {
        starts[i] = starts[i].max(prev_end);
        prev_end = starts[i] + spans[i];
    }
    let mut next_start = hi;
    for i in (0..runs.len()).rev() {
        if starts[i] + spans[i] > next_start {
            starts[i] = (next_start - spans[i]).max(lo);
        }
        next_start = starts[i];
    }
    runs.iter()
        .enumerate()
        .map(|(i, r)| {
            let mut at = starts[i];
            r.advances
                .iter()
                .map(|a| {
                    let p = at;
                    at += a + extras[i];
                    p
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cells as a font with full-width CJK and half-blank brackets measures them.
    fn cells(s: &str, em: f32) -> Vec<Cell> {
        s.chars()
            .map(|ch| Cell {
                ch,
                w: if ch == '\n' {
                    0.0
                } else if cjk(ch) || hangul::is_syllable(ch) {
                    em
                } else {
                    em * 0.55
                },
                em,
                punct: if OPEN_PUNCT.contains(ch) {
                    Some((true, em * 0.5))
                } else if CLOSE_PUNCT.contains(ch) {
                    Some((false, em * 0.5))
                } else {
                    None
                },
            })
            .collect()
    }

    fn zh() -> Opts {
        Opts {
            korean: None,
            japanese: false,
            squeeze_punct: true,
            latin_gap: true,
            justify: true,
            align: Align::Start,
        }
    }

    #[test]
    fn never_hangs_period_at_line_start() {
        let text = "池唐抬眼看了她一眼，没有动弹，连到了她该下车的那一站她也没动，等到那大妈下车了，她才跟着下车，然后甩着包慢吞吞往回走，走了两个站回去。";
        let em = 20.0;
        let cs = cells(text, em);
        for cols in 10..=40 {
            let out = compose(&cs, cols as f32 * em, em * 2.0, em, zh(), &[]);
            for l in &out.lines {
                assert!(
                    !NO_START.contains(cs[l.start].ch),
                    "{cols}em: {}",
                    cs[l.start].ch
                );
                assert!(
                    !NO_END.contains(cs[l.end - 1].ch),
                    "{cols}em: {}",
                    cs[l.end - 1].ch
                );
            }
        }
    }

    #[test]
    fn never_splits_pairs_or_numbers() {
        let em = 20.0;
        for text in [
            "他停下来看了很久——然后才说……「算了吧。」",
            "それは２０２６年１２月１５日、午後12時のことだった。",
        ] {
            let cs = cells(text, em);
            for cols in 4..=16 {
                let out = compose(&cs, cols as f32 * em, 0.0, em, zh(), &[]);
                for w in out.lines.windows(2) {
                    let (a, b) = (cs[w[0].end - 1].ch, cs[w[1].start].ch);
                    assert!(!paired_chars(a, b), "{cols}em split {a}{b}");
                }
            }
        }
    }

    #[test]
    fn justified_lines_fill_the_measure() {
        let em = 20.0;
        let text = "温柔的春风吹过湖面仔细听见门外的脚步声莫名其妙地笑了起来见了一面就走了";
        let cs = cells(text, em);
        let width = 9.0 * em + 7.0;
        let out = compose(&cs, width, 0.0, em, zh(), &[]);
        assert!(out.lines.len() > 2);
        for l in &out.lines[..out.lines.len() - 1] {
            assert!((l.width - width).abs() < 0.5, "{} vs {width}", l.width);
            // Positions only grow along a line.
            let xs: Vec<f32> = (l.start..l.end)
                .map(|i| out.fits[i].visible(&cs[i]).0)
                .collect();
            assert!(xs.windows(2).all(|w| w[1] >= w[0]));
        }
    }

    #[test]
    fn keep_ranges_stay_on_one_line_and_alignment_moves_lines() {
        let em = 10.0;
        let cs = cells("一二三四五六七八九十", em);
        // Without keep, 6 columns break after 六; keeping 五六七 moves 五 down.
        let free = compose(&cs, 6.0 * em, 0.0, em, zh(), &[]);
        assert_eq!(free.lines[0].end, 6);
        let kept = compose(&cs, 6.0 * em, 0.0, em, zh(), std::slice::from_ref(&(4..7)));
        assert_eq!(kept.lines[0].end, 4);
        let centred = compose(
            &cells("一二", em),
            6.0 * em,
            0.0,
            em,
            Opts {
                align: Align::Center,
                ..zh()
            },
            &[],
        );
        assert_eq!(centred.lines[0].x0, 2.0 * em);
        let end = compose(
            &cells("一二", em),
            6.0 * em,
            0.0,
            em,
            Opts {
                align: Align::End,
                ..zh()
            },
            &[],
        );
        assert_eq!(end.fits[0].x, 4.0 * em);
    }

    #[test]
    fn squeezes_adjacent_punctuation_and_spaces_latin() {
        let em = 20.0;
        let cs = cells("他说：「好。」用Rust写", em);
        let out = compose(
            &cs,
            40.0 * em,
            0.0,
            em,
            Opts {
                justify: false,
                ..zh()
            },
            &[],
        );
        // ：「 share one blank; 。」 too.
        assert_eq!(out.fits[2].sq_r, em * 0.5);
        assert_eq!(out.fits[5].sq_r, em * 0.5);
        // Quarter-em before and after "Rust".
        assert_eq!(out.fits[8].space, em * 0.25);
        assert_eq!(out.fits[12].space, em * 0.25);
    }

    #[test]
    fn compression_is_shared_equally() {
        let em = 10.0;
        // 12 cells and two commas in an 11.5-cell line: each comma gives a quarter.
        let cs = cells("一二三，四五六，七八九十", em);
        let out = compose(&cs, 11.5 * em, 0.0, em, zh(), &[]);
        assert_eq!(out.lines.len(), 1);
        assert!(
            (out.fits[3].sq_r - 2.5).abs() < 1e-4,
            "{}",
            out.fits[3].sq_r
        );
        assert!(
            (out.fits[7].sq_r - 2.5).abs() < 1e-4,
            "{}",
            out.fits[7].sq_r
        );
    }

    #[test]
    fn shrinks_tier_by_tier() {
        let em = 10.0;
        let line = |s: &str, width: f32, japanese: bool| {
            let cs = cells(s, em);
            let out = compose(&cs, width, 0.0, em, Opts { japanese, ..zh() }, &[]);
            assert_eq!(out.lines.len(), 1, "{s}");
            (cs, out.fits)
        };
        // Brackets give before commas: 8 cells, three half blanks.
        let (_, f) = line("一（二）三，四五", 7.6 * em, false);
        assert!(
            f[1].sq_l > 0.0 && f[3].sq_r > 0.0 && f[5].sq_r == 0.0,
            "{f:?}"
        );
        // Then commas; a full stop only when nothing else is left, never in Japanese.
        let (_, f) = line("一二，三四。五六", 7.6 * em, false);
        assert!((f[2].sq_r - 4.0).abs() < 1e-4 && f[5].sq_r == 0.0, "{f:?}");
        let (_, f) = line("一二，三四。五六", 7.2 * em, false);
        assert!(
            (f[2].sq_r - 5.0).abs() < 1e-4 && (f[5].sq_r - 3.0).abs() < 1e-4,
            "{f:?}"
        );
        // Western word spaces first, to a quarter em.
        let (cs, f) = line("用ab cd写，好", 6.5 * em, false);
        let sp = cs.iter().position(|c| c.ch == ' ').unwrap();
        assert!(f[sp].sq_r > 0.0, "{f:?}");
        assert!(f[sp].sq_r <= cs[sp].w - em * 0.25 + 1e-4);
        let comma = cs.iter().position(|c| c.ch == '，').unwrap();
        assert!(f[comma].sq_r == 0.0 || f[sp].sq_r >= cs[sp].w - em * 0.25 - 1e-4);
        // Japanese: the full stop keeps its blank; the line breaks instead.
        let cs = cells("一二三四。五六", em);
        let out = compose(
            &cs,
            6.6 * em,
            0.0,
            em,
            Opts {
                japanese: true,
                ..zh()
            },
            &[],
        );
        assert!(
            out.lines.len() > 1 || out.fits[4].sq_r == 0.0,
            "{:?}",
            out.fits
        );
    }

    #[test]
    fn korean_modes() {
        let em = 10.0;
        let text = "대한민국의 수도는 서울이고 가장 큰 도시이기도 하다";
        let cs = cells(text, em);
        let ko = |k| Opts {
            korean: Some(k),
            japanese: false,
            squeeze_punct: true,
            latin_gap: false,
            justify: true,
            align: Align::Start,
        };
        let mut mid_word_breaks = 0;
        for cols in 6..=14 {
            let w = cols as f32 * em;
            // Words: every line break is at a space.
            let words = compose(&cs, w, 0.0, em, ko(KoBreaks::Words), &[]);
            for l in &words.lines[1..] {
                assert!(cs[l.start - 1].ch == ' ' || cs[l.start].ch == ' ', "{cols}");
            }
            let syl = compose(&cs, w, 0.0, em, ko(KoBreaks::Syllables), &[]);
            mid_word_breaks += syl.lines[1..]
                .iter()
                .filter(|l| cs[l.start - 1].ch != ' ' && cs[l.start].ch != ' ')
                .count();
            compose(&cs, w, 0.0, em, ko(KoBreaks::Auto), &[]);
        }
        // Syllables mode does break inside words.
        assert!(mid_word_breaks > 0);
    }

    #[test]
    fn vertical_runs_across_and_sideways() {
        let chars: Vec<char> = "午後5時と12時、2024年に!?と、iPhone 15 Pro。A級"
            .chars()
            .collect();
        let runs: Vec<(String, VerticalRun)> = vertical_runs(&chars)
            .into_iter()
            .map(|(r, k)| (chars[r].iter().collect(), k))
            .collect();
        assert_eq!(
            runs,
            [
                ("12".into(), VerticalRun::Across),
                ("2024".into(), VerticalRun::Sideways),
                ("!?".into(), VerticalRun::Across),
                ("iPhone 15 Pro".into(), VerticalRun::Sideways),
            ]
        );
    }

    #[test]
    fn hard_breaks_and_empty_input() {
        let em = 10.0;
        assert!(compose(&[], 100.0, 0.0, em, zh(), &[]).lines.is_empty());
        let cs = cells("一二\n三", em);
        let out = compose(&cs, 100.0, 0.0, em, zh(), &[]);
        assert_eq!(out.lines.len(), 2);
        assert_eq!(
            (out.lines[0].start, out.lines[0].end, out.lines[0].next),
            (0, 2, 3)
        );
        assert_eq!(out.fits.len(), cs.len());
    }
}
