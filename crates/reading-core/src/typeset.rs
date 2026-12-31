//! East Asian paragraph composition (CLREQ / JLREQ / KLREQ / UAX #50), shared by
//! the desktop and Android readers. Each platform measures its cells (advance,
//! and for punctuation the blank half its font leaves) and draws the result;
//! everything between is here:
//!
//! - an optimal backward dynamic-programming line composer (Knuth–Plass
//!   style) balancing gentle punctuation compression against stretch, with
//!   Korean mid-word penalties and no one-character last line;
//! - kinsoku (`NO_START`, `NO_END`), grapheme-cluster protection (UAX #50 §3.2.1),
//!   pairs never split (`——`, `……`, `〳〵`, `〴〵`, digits of one number, currency/sign
//!   prefixes), Korean word / syllable breaks (KLREQ §7.1) in three modes, and
//!   `keep` ranges (a group ruby's base, JLREQ §3.3.6);
//! - adjacent punctuation squeeze including two-sided centered marks (JLREQ §3.1.4,
//!   CLREQ §6.3.2.2, KLREQ §7.3.3), optical alignment of opening brackets at a
//!   wrapped line's start and full-blank `1/2=0` line-end closing mark trimming
//!   (JLREQ §3.1.9, CLREQ §6.3.2.3);
//! - quarter-em CJK–Latin spacing (JLREQ §3.2.6, CLREQ §6.3.3), dropped at line start;
//! - tiered justification (JLREQ §3.8.4, CLREQ §6.2.2.4, KLREQ §7.2) respecting
//!   inseparable boundaries and `keep` ranges;
//! - start, centred or end alignment;
//! - UAX #50 vertical runs (tate-chu-yoko per JLREQ §3.2.5 and sideways runs per
//!   JLREQ §3.2.3 / UAX #50 §3.1–§3.2) and language-aware vertical presentation forms.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::{chars, hangul, uax50};

/// Shared characters that may not start a line (CLREQ §6.1.1 / JLREQ App. A / KLREQ §7.1.2).
///
/// Note: `…`, `‥`, `⋯`, `—`, `―`, `⸺` are handled per-language in `no_start_for` because
/// JLREQ §3.1.7 / App. A.8 explicitly allows cl-08 (`…`, `‥`, `—`, `―`) at line start in
/// Japanese, whereas CLREQ §6.1.1 strict forbids them in Chinese and KLREQ §7.1.2 forbids
/// dashes (`—`, `―`) in Korean.
pub const NO_START: &str = "、。，．,.：:；;？?！!‼⁇⁈⁉）)］]｝}〕〉》」』】〙〗〟〞’”｠⦆»ヽヾゝゞーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ々〻〃‐゠–〜～-~・·‧•/／％%‰℃℉°′″｡､";
/// Additional line-start prohibited marks in Chinese (CLREQ §6.1.1 strict).
const ZH_EXTRA_NO_START: &str = "…‥⋯—―⸺";
/// Additional line-start prohibited dashes in Korean (KLREQ §7.1.2 cl5).
const KO_EXTRA_NO_START: &str = "—―";
/// Characters that may not end a line (CLREQ §6.1.1, JLREQ cl-01 & cl-12, KLREQ cl1/cl3/cl13).
pub const NO_END: &str = "（(［[｛{〔〈《「『【〘〖〝‘“｟⦅«￥¥＄$￡£€₩￦＃№";
/// Opening marks whose blank (left/top) half can be squeezed.
pub const OPEN_PUNCT: &str = "「『（《【〔〈‘“［｛〖〘〝｟⦅";
/// Closing marks whose blank (right/bottom) half can be squeezed.
pub const CLOSE_PUNCT: &str = "」』）》】〕〉’”］｝〗〙〟｠⦆。，、；：．！？｡､";
/// Marks that may have symmetric two-sided blanks in a font (JLREQ cl-05 middle dots,
/// CLREQ interpuncts, JP centered `：；`, Traditional/HK centered `，。、；：`).
pub const CENTERED_PUNCT: &str = "・·‧•：；，。、";
/// JLREQ cl-04 dividing punctuation (full-width in Japanese; trailing `　` never wraps to line head).
const CL04_DIVIDING: &str = "！!？?‼⁇⁈⁉";
/// Full-width Korean opening brackets/quotes (KLREQ §7.3.3 cl1 — never ASCII `([{`).
const KO_OPEN: &str = "（｛［〔《「『〈【〖〘‘“";
/// Full-width Korean closing brackets/quotes (KLREQ §7.3.3 cl2 — never ASCII `)]}`).
const KO_CLOSE: &str = "）｝］〕》」』〉】〗〙’”";
/// Korean middle dots / colons / semicolons (KLREQ §7.3.3 cl7).
const KO_MIDDLE: &str = "·・:;：；";
/// Marks after which a double closing bracket should not insert extra Korean spacing.
const KO_STOP_COMMA: &str = ".,!?。，、；：？！";
/// Connector marks and solidi next to which expansion is forbidden (CLREQ §6.2.2.4 exception 2).
const CONNECTOR_OR_SOLIDUS: &str = "～〜—―–-／/";
/// Prefix currency symbols that bind to a following number (JLREQ cl-12, CLREQ §6.1.2.2, KLREQ cl13).
const CURRENCY_PREFIX: &str = "￥¥＄$￡£€₩￦";
/// Sign prefixes that bind to a following digit (`-5`, `+5`, `±5`, `－5`, `＋5`).
const SIGN_PREFIX: &str = "+-−±＋－";
/// Opening brackets that drop Japanese default 1 em indent (JLREQ §3.1.5 Pattern ③).
pub const JA_OPEN_INDENT_EXEMPT: &str = "「『（〔［｛〈《【〘〖〝｟⦅“‘([{«―—…‥";

/// Preferred extra justification spacing per legal gap in DP cost estimation, in ems.
pub const MAX_GAP: f32 = 0.125;
/// Hard ceiling for Tier 3 inter-character justification (JLREQ §3.8.4: 0.25 em; emergency cap 0.5 em).
const MAX_INTERCHAR_GAP: f32 = 0.25;
const MAX_EMERGENCY_GAP: f32 = 0.5;
/// Korean mid-word break penalties (`KoBreaks::Auto`).
const MID_WORD: f64 = 0.5;
const MID_WORD_AGAIN: f64 = 1.5;

/// Squeezable blank room on the start (left/top) and end (right/bottom) sides of a punctuation cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PunctRoom {
    pub left: f32,
    pub right: f32,
}

impl PunctRoom {
    /// Opening mark with squeezable start (left/top) blank.
    #[inline]
    pub const fn open(room: f32) -> Self {
        Self {
            left: room,
            right: 0.0,
        }
    }

    /// Closing mark with squeezable end (right/bottom) blank.
    #[inline]
    pub const fn close(room: f32) -> Self {
        Self {
            left: 0.0,
            right: room,
        }
    }

    /// Centered mark (middle dot, interpunct, Taiwan/HK centered `，。、；：`) with two-sided blanks.
    #[inline]
    pub const fn centered(left: f32, right: f32) -> Self {
        Self { left, right }
    }

    #[inline]
    pub fn is_open(self) -> bool {
        self.left > 0.0 && self.right <= 0.0
    }

    #[inline]
    pub fn is_close(self) -> bool {
        self.right > 0.0 && self.left <= 0.0
    }

    #[inline]
    pub fn is_centered(self) -> bool {
        self.left > 0.0 && self.right > 0.0
    }
}

/// A punctuation mark's squeezable blank(s).
pub type PunctClass = Option<PunctRoom>;

/// Where Korean lines may break (KLREQ §7.1).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum KoBreaks {
    /// Between words only.
    #[serde(alias = "Words")]
    Words,
    /// Between words, inside a word when that sets much better.
    #[default]
    #[serde(alias = "Auto")]
    Auto,
    /// Between any two syllables.
    #[serde(alias = "Syllables")]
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
    #[serde(alias = "None")]
    None,
    /// Indent 1 em on paragraphs following another paragraph (not after a heading).
    #[serde(alias = "AfterHeading")]
    AfterHeading,
    /// Indent 1 em on every body paragraph.
    #[serde(alias = "EveryParagraph")]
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

/// Script/language variant for shared indentation & vertical presentation form rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptLang {
    ZhHans,
    ZhHant,
    Ja,
    Ko,
    Latin,
}

impl ScriptLang {
    pub const fn is_zh(self) -> bool {
        matches!(self, Self::ZhHans | Self::ZhHant)
    }
}

/// Shared first-line paragraph indent (in ems) for desktop & Android, horizontal & vertical
/// (JLREQ §3.5.1 / §3.1.5, CLREQ §6.2.1.1, KLREQ §7.2.3.1).
///
/// - When `own_indent` is `true`, the book's own `indent_em` (including `0.0` or negative hanging
///   indents) is honored.
/// - For Japanese books without explicit indents (`!has_indents`), defaults to `1.0 em`, except
///   `0.0 em` for paragraphs opening with a bracket/dash (Pattern ③).
/// - For Chinese books, defaults to `2.0 em` (kept even when starting with `“`/`「` per CLREQ §6.2.1.1).
/// - For Korean books, follows `ko_indent` (`0.0` / `1.0` after heading / `1.0` every paragraph).
/// - Leading `U+3000` (ideographic space) suppresses automatic indent so books aren't double-indented.
#[allow(clippy::too_many_arguments)]
pub fn para_indent_em(
    lang: ScriptLang,
    align: Align,
    own_indent: bool,
    indent_em: f32,
    has_indents: bool,
    first_char: Option<char>,
    ko_indent: KoIndent,
    prev_is_body_para: bool,
) -> f32 {
    if align != Align::Start {
        return 0.0;
    }
    if first_char == Some('\u{3000}') && (!own_indent || indent_em >= 0.0) {
        return 0.0;
    }
    match lang {
        ScriptLang::Ja => {
            if own_indent || has_indents {
                return indent_em;
            }
            match first_char {
                Some(c) if JA_OPEN_INDENT_EXEMPT.contains(c) => 0.0,
                Some(_) => 1.0,
                None => 0.0,
            }
        }
        ScriptLang::ZhHans | ScriptLang::ZhHant => {
            if own_indent {
                indent_em
            } else {
                2.0
            }
        }
        ScriptLang::Ko => {
            if own_indent {
                return indent_em;
            }
            match ko_indent {
                KoIndent::None => 0.0,
                KoIndent::EveryParagraph => 1.0,
                KoIndent::AfterHeading => {
                    if prev_is_body_para {
                        1.0
                    } else {
                        0.0
                    }
                }
            }
        }
        ScriptLang::Latin => {
            // `latinreq` §6: honor book CSS `text-indent`; otherwise indent body
            // paragraphs following another body paragraph (1.25 em), 0 after headings/breaks.
            if own_indent {
                indent_em
            } else if prev_is_body_para {
                1.25
            } else {
                0.0
            }
        }
    }
}

/// Hyphenation control for Latin-script books (`latinreq` §4.1, CSS Text 4 §6.3.1).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum HyphenationMode {
    #[default]
    Auto,
    Manual,
    Off,
}

impl HyphenationMode {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Manual, Self::Off];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Manual => "Manual",
            Self::Off => "Off",
        }
    }
}

/// Options for Latin-script (`En`/`De`/`Fr`) paragraph composition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LatinOpts {
    pub lang: crate::lang::Lang,
    pub hyphenate: HyphenationMode,
    pub optical_margins: bool,
    /// `fr-CA` omits narrow spaces before `; ! ?` (`latn-gap` §7.3 issue #43).
    pub fr_canadian: bool,
    /// Measured advance of `-` / `U+2010` in the active font (0.0 falls back to `0.34 * em`).
    pub hyphen_w: f32,
}

impl LatinOpts {
    pub const fn new(lang: crate::lang::Lang) -> Self {
        Self {
            lang,
            hyphenate: HyphenationMode::Auto,
            optical_margins: true,
            fr_canadian: false,
            hyphen_w: 0.0,
        }
    }
}

impl Eq for LatinOpts {}

impl std::hash::Hash for LatinOpts {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.lang.hash(state);
        self.hyphenate.hash(state);
        self.optical_margins.hash(state);
        self.fr_canadian.hash(state);
        (self.hyphen_w * 100.0).round().to_bits().hash(state);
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
    /// A Japanese paragraph: mid-line full stops keep their blank (JLREQ §3.8.3),
    /// cl-08 `…‥—―` may start lines (JLREQ §3.1.7), and cl-04 `！？` stay full-width.
    pub japanese: bool,
    /// A Latin-script paragraph (`En`, `De`, `Fr`): uses Knuth–Plass inter-word
    /// justification, `hypher` hyphenation, French punctuation spacing, and optical margins.
    pub latin: Option<LatinOpts>,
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
    /// For punctuation: the squeezable blank(s) the font leaves.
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
    /// True when the line ended at an automatic or soft-hyphen word split:
    /// the renderer paints a visual hyphen glyph at the line end without
    /// modifying source UTF-8 bytes.
    pub hyphenated: bool,
    /// Optical margin overhang at line start (opening quotes).
    pub hang_left: f32,
    /// Optical margin overhang at line end (hyphens, periods, commas, closing quotes).
    pub hang_right: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Composed {
    pub lines: Vec<Line>,
    /// One per input cell.
    pub fits: Vec<Fit>,
}

/// The font size of an initial over `lines` lines, and its baseline below the top of
/// the first. An ideograph fills them from the top of the first line's characters to
/// the bottom of the last one's; a letter goes from the first line's capital height
/// to the last one's baseline (CSS Inline 3 §6, `initial-letter-align`).
/// `baseline`: that of the first line.
pub fn drop_cap(
    ideographic: bool,
    lines: usize,
    line_h: f32,
    em: f32,
    baseline: f32,
) -> (f32, f32) {
    let below = lines.saturating_sub(1) as f32 * line_h;
    if ideographic {
        let size = below + em;
        (size, (line_h - em) / 2.0 + size * 0.88)
    } else {
        (below / 0.7 + em, baseline + below)
    }
}

/// A cell that is no character but a small picture in the line. It stays with what is
/// before it, so that a note's mark or a rare character drawn as a picture never begins
/// a line, unless a space parts them.
pub const OBJECT: char = '\u{FFFC}';

/// How many of the remaining lines of a paragraph go on a page (or columns of vertical
/// text) with room for `fit`. `hyphens`: for each line, whether it ends in a hyphen.
/// Not one line alone on either page (CSS `orphans: 2; widows: 2`, CLREQ §7.1.2), and no
/// hyphen before the page is turned (`latinreq` §5.5) where one line less avoids it.
/// `first`: the paragraph begins with them. `together`: lines at its start that stay on
/// one page. `0`: none, the next page takes them.
pub fn lines_for_page(
    hyphens: &[bool],
    fit: usize,
    first: bool,
    together: usize,
    page_empty: bool,
) -> usize {
    if hyphens.len() <= fit {
        return hyphens.len();
    }
    let mut k = fit;
    if hyphens.len() - k == 1 {
        k = k.saturating_sub(1);
    }
    let least = if first { together.max(2) } else { 1 };
    if k > least && hyphens[k - 1] && !hyphens[k - 2] {
        k -= 1;
    }
    if k < least {
        k = 0;
    }
    if page_empty {
        k.max(fit.min(1)).max(1)
    } else {
        k
    }
}

/// Compose `cells` into lines `width` wide, the first indented by `indent`
/// (not when it starts with an ideographic space and `indent >= 0`). `em` is
/// the paragraph's font size. `keep`: cell ranges never broken or stretched
/// inside, unless longer than half a line.
pub fn compose(
    cells: &[Cell],
    width: f32,
    indent: f32,
    em: f32,
    opts: Opts,
    keep: &[Range<usize>],
) -> Composed {
    if let Some(latin) = opts.latin {
        return crate::typeset_latin::compose_latin(cells, width, indent, em, opts, latin, keep);
    }
    let n = cells.len();
    if n == 0 {
        return Composed::default();
    }
    let em = em.max(1.0);
    let width = width.max(em * 2.0);
    let mut fits = vec![Fit::default(); n];
    // For Japanese, JLREQ §3.1.6 keeps cl-04 (`！？`) full-width even under SC fallback fonts.
    let classes: Vec<PunctClass> = if opts.squeeze_punct {
        cells
            .iter()
            .map(|c| {
                c.punct
                    .filter(|_| !(opts.japanese && CL04_DIVIDING.contains(c.ch)))
            })
            .collect()
    } else {
        vec![None; n]
    };

    // Track adjacent-pair right-squeezes so they can be restored if a line break
    // separates the pair (JLREQ §3.1.9).
    let mut pre_sq_r = vec![0.0f32; n];

    // Adjacent punctuation squeeze (JLREQ §3.1.4, CLREQ §6.3.2.2, KLREQ §7.3.3).
    if opts.korean.is_some() {
        if opts.squeeze_punct {
            ko_punctuation(cells, &classes, &mut fits, em);
        }
    } else if opts.squeeze_punct {
        for i in 1..n {
            let (ca, cb) = (classes[i - 1], classes[i]);
            match (ca, cb) {
                (Some(a), Some(b)) if a.is_close() && b.is_open() => {
                    // JLREQ §3.1.4 / §3.8.3 Note 1: for Japanese mid-line `。「`, squeeze `「`
                    // rather than `。` so `。` retains its protected TIER_STOP blank.
                    if opts.japanese && STOP_MARKS.contains(cells[i - 1].ch) {
                        if fits[i].sq_l == 0.0 {
                            fits[i].sq_l = b.left;
                        }
                    } else if fits[i - 1].sq_r == 0.0 {
                        fits[i - 1].sq_r = a.right;
                        pre_sq_r[i - 1] = a.right;
                    }
                }
                (Some(a), Some(b)) if a.is_close() && b.is_close() => {
                    if fits[i - 1].sq_r == 0.0 {
                        fits[i - 1].sq_r = a.right;
                        pre_sq_r[i - 1] = a.right;
                    }
                }
                (Some(a), Some(b)) if a.is_open() && b.is_open() => {
                    if fits[i].sq_l == 0.0 {
                        fits[i].sq_l = b.left;
                    }
                }
                // Centered mark (Traditional `，。、；：`, JP/ZH middle dot `・`/`·`) next to a bracket:
                // squeeze the bracket's blank half (CLREQ §6.3.2.2, JLREQ §3.1.4 ⑦).
                (Some(a), Some(b)) if a.is_centered() && b.is_open() => {
                    if fits[i].sq_l == 0.0 {
                        fits[i].sq_l = b.left;
                    }
                }
                (Some(a), Some(b)) if a.is_close() && b.is_centered() => {
                    if fits[i - 1].sq_r == 0.0 {
                        fits[i - 1].sq_r = a.right;
                        pre_sq_r[i - 1] = a.right;
                    }
                }
                // Even if a Traditional centered stop/comma wasn't probed as centered (e.g. tight font),
                // still squeeze an adjacent bracket against `，。、；：・` per CLREQ §6.3.2.2.
                (None, Some(b)) if b.is_open() && CENTERED_PUNCT.contains(cells[i - 1].ch) => {
                    if fits[i].sq_l == 0.0 {
                        fits[i].sq_l = b.left;
                    }
                }
                (Some(a), None)
                    if a.is_close()
                        && CENTERED_PUNCT.contains(cells[i].ch)
                        && fits[i - 1].sq_r == 0.0 =>
                {
                    fits[i - 1].sq_r = a.right;
                    pre_sq_r[i - 1] = a.right;
                }
                _ => {}
            }
        }
        // Fullwidth decimal point between digits (`３．１４`): trim its trailing stop blank
        // so it sits tight like a decimal point rather than a sentence-ending full stop.
        for i in 1..n.saturating_sub(1) {
            if cells[i].ch == '．'
                && is_digit(cells[i - 1].ch)
                && is_digit(cells[i + 1].ch)
                && let Some(a) = classes[i]
                && a.is_close()
                && fits[i].sq_r == 0.0
            {
                fits[i].sq_r = a.right;
                pre_sq_r[i] = a.right;
            }
        }
    }

    // Quarter-em CJK–Latin spacing (JLREQ §3.2.6, CLREQ §6.3.3); dropped at line start.
    // Disabled for Korean (KLREQ §5.2, §7.3.2).
    if opts.latin_gap && opts.korean.is_none() {
        for i in 1..n {
            let (a, b) = (cells[i - 1].ch, cells[i].ch);
            let a_cjk = ideograph(a);
            let b_cjk = ideograph(b);
            let a_west = latin_alnum(a)
                || (latin_suffix_symbol(a) && i >= 2 && latin_alnum(cells[i - 2].ch));
            let b_west = latin_alnum(b)
                || (latin_prefix_symbol(b) && i + 1 < n && latin_alnum(cells[i + 1].ch));
            if (a_cjk && b_west) || (a_west && b_cjk) {
                // JLREQ App. B.1: quarter of the Japanese/CJK character's em.
                let ref_em = if a_cjk { cells[i - 1].em } else { cells[i].em };
                fits[i].space += ref_em * 0.25;
            }
        }
    }

    let indent = if cells[0].ch == '\u{3000}' && indent >= 0.0 {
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
        pre_sq_r: &pre_sq_r,
        width,
        indent,
        em,
        justify,
        opts,
        keep: &keep,
    };
    let plan = set.plan();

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

        // Trailing ASCII spaces hang outside the measure.
        let visible = lc.iter().rposition(|c| c.ch != ' ').map_or(0, |i| i + 1);

        // If a line break split an adjacent punctuation pair, restore the line-end
        // mark's pre-squeezed trailing blank before line-end compression runs (JLREQ §3.1.9).
        if visible > 0 && end < n && pre_sq_r[start + visible - 1] > 0.0 {
            lf[visible - 1].sq_r = (lf[visible - 1].sq_r - pre_sq_r[start + visible - 1]).max(0.0);
        }

        // An opening bracket starting a wrapped line sits flush with the margin
        // (JLREQ §3.1.5, CLREQ §6.3.2.3, KLREQ §4.1.2).
        if opts.squeeze_punct
            && line_no > 0
            && let (Some(first), Some(Some(room))) = (lf.first_mut(), lclass.first())
            && room.is_open()
            && first.sq_l == 0.0
        {
            first.sq_l = room.left;
        }

        let advance = |c: &Cell, f: &Fit| f.space + c.w - f.sq_l - f.sq_r;
        let current_natural: f32 = (0..visible).map(|i| advance(&lc[i], &lf[i])).sum();
        let need = (current_natural - avail).max(0.0);

        if need > 0.001 {
            if opts.korean.is_some() {
                // KLREQ §7.1.1 #3: shrink inter-word spaces up to 20% in ALL Korean modes.
                let room: f32 = (0..visible)
                    .filter(|&i| ko_space(lc, i))
                    .map(|i| lc[i].w)
                    .sum();
                if room > 0.0 {
                    let ratio = (need / room).min(0.2);
                    for i in 0..visible {
                        if ko_space(lc, i) {
                            lf[i].sq_r += lc[i].w * ratio;
                        }
                    }
                }
            } else {
                compress(lc, lf, lclass, visible, opts.japanese, need);
            }
        }

        let justify_ok = !(last_line || forced);

        // Line-end closing mark full-blank trim (`1/2=0`, CLREQ §6.3.2.3(3) GB/T 15834 SHALL,
        // JLREQ §3.1.9 solid-or-half only — never quarter-em).
        if opts.squeeze_punct
            && opts.korean.is_none()
            && justify
            && justify_ok
            && visible > 2
            && let Some(room) = lclass[visible - 1]
            && room.is_close()
            && lf[visible - 1].sq_r == 0.0
        {
            let trim = room.right;
            let natural_after = (0..visible).map(|i| advance(&lc[i], &lf[i])).sum::<f32>() - trim;
            let extra_needed = avail - natural_after;
            let max_stretch = cjk_max_stretch(cells, start, visible, lf, opts, &keep, em);
            if extra_needed <= max_stretch + 0.01 {
                lf[visible - 1].sq_r = trim;
            }
        }

        let natural: f32 = (0..visible).map(|i| advance(&lc[i], &lf[i])).sum();
        let room = avail - natural;
        if justify && justify_ok && visible > 1 && room > 0.001 {
            if let Some(k) = opts.korean {
                spread_korean(&lc[..visible], k.syllables(), em, room, &mut lf[..visible]);
            } else {
                spread_cjk(cells, start, visible, em, room, opts, &keep, lf);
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
            hyphenated: false,
            hang_left: 0.0,
            hang_right: 0.0,
        });
    }
    Composed { lines, fits }
}

/// How a run of characters is set in vertical text, when not one upright character to a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalRun {
    /// Across in one upright cell (tate-chu-yoko, 縦中横): two ASCII digits,
    /// or two of `!?` (JLREQ §3.2.5 / cl-30).
    Across,
    /// Turned 90° clockwise at the letters' own advances (UAX #50 §3.1 `R`,
    /// JLREQ §3.2.3, CLREQ §2.1.2): multi-character rotated runs (including accented
    /// Latin, Greek, Cyrillic, internal spaces and Western quotes like `don’t`),
    /// and lone rotated punctuation/symbols (`-`, `/`, `=`, `→`, `«`, `–`, etc.).
    /// A single ASCII letter or digit (`A級`, `5時`) stays upright.
    Sideways,
}

/// Byte ranges and orientations for vertical runs over `text`, respecting UAX #29
/// grapheme clusters and UAX #50 `Vertical_Orientation` (§3.1–§3.2.1).
pub fn vertical_runs_bytes(text: &str) -> Vec<(Range<usize>, VerticalRun)> {
    let clusters: Vec<(usize, usize, &str)> = text
        .grapheme_indices(true)
        .map(|(s, g)| (s, s + g.len(), g))
        .collect();
    if clusters.is_empty() {
        return Vec::new();
    }
    let is_curly_quote = |g: &str| matches!(g, "‘" | "’" | "“" | "”");
    let is_ascii_digit = |g: &str| g.len() == 1 && g.as_bytes()[0].is_ascii_digit();
    let is_ascii_bang_q = |g: &str| matches!(g, "!" | "?");
    let is_fullwidth_bang_q = |g: &str| matches!(g, "！" | "？");
    let is_lone_upright_candidate = |g: &str| {
        if g.len() == 1 {
            let b = g.as_bytes()[0];
            b.is_ascii_alphanumeric() || b == b'!' || b == b'?'
        } else {
            false
        }
    };
    let is_rotated_dash_or_leader = |g: &str| matches!(g, "—" | "―" | "…" | "‥" | "─" | "⸺");
    let is_r_cluster = |g: &str| {
        g != " "
            && g != "\n"
            && g != "\r"
            && !is_curly_quote(g)
            && !is_rotated_dash_or_leader(g)
            && uax50::cluster_vo(g) == uax50::Vo::R
    };
    let is_western_letter_or_digit = |g: &str| {
        g.chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() && uax50::vo(c) == uax50::Vo::R)
    };

    let mut out = Vec::new();
    let n = clusters.len();
    let mut i = 0;
    while i < n {
        let g = clusters[i].2;
        // Combined fullwidth `！？`/`？！`/`！！`/`？？` 1-em TCY pair (CLREQ §5.1.1.3, JLREQ):
        // exact pair only (3+ marks like `！！！` stay individual vertical cells).
        if is_fullwidth_bang_q(g)
            && i + 1 < n
            && is_fullwidth_bang_q(clusters[i + 1].2)
            && (i == 0 || !is_fullwidth_bang_q(clusters[i - 1].2))
            && (i + 2 >= n || !is_fullwidth_bang_q(clusters[i + 2].2))
        {
            out.push((clusters[i].0..clusters[i + 1].1, VerticalRun::Across));
            i += 2;
            continue;
        }
        if !is_r_cluster(g) {
            i += 1;
            continue;
        }
        // Tate-chu-yoko (JLREQ §3.2.5, CLREQ §2.1.3): exact pair of ASCII digits (`12`, not
        // `123` or `a12`), or exact pair of `!?` (`!?`, `!!`, `??`, not `!!!`). Don't let
        // trailing sentence punctuation like `12!` swallow a 2-digit TCY, but DO keep
        // decimal/thousands/percent numbers (`49.50`, `12.5%`, `75%`, `12,345`) as one
        // cohesive sideways run instead of splitting the leading 2 digits into TCY.
        let after_digit = |k: usize| k > 0 && is_ascii_digit(clusters[k - 1].2);
        let part_of_compound_number =
            (i > 0 && matches!(clusters[i - 1].2, "." | ",") && after_digit(i - 1))
                || (i + 2 < n && matches!(clusters[i + 2].2, "%" | "‰"))
                || (i + 3 < n
                    && matches!(clusters[i + 2].2, "." | ",")
                    && is_ascii_digit(clusters[i + 3].2));
        if is_ascii_digit(g)
            && i + 1 < n
            && is_ascii_digit(clusters[i + 1].2)
            && !part_of_compound_number
            && (i == 0 || !is_western_letter_or_digit(clusters[i - 1].2))
            && (i + 2 >= n || !is_western_letter_or_digit(clusters[i + 2].2))
        {
            out.push((clusters[i].0..clusters[i + 1].1, VerticalRun::Across));
            i += 2;
            continue;
        }
        if is_ascii_bang_q(g)
            && i + 1 < n
            && is_ascii_bang_q(clusters[i + 1].2)
            && (i == 0 || !is_ascii_bang_q(clusters[i - 1].2))
            && (i + 2 >= n || !is_ascii_bang_q(clusters[i + 2].2))
        {
            out.push((clusters[i].0..clusters[i + 1].1, VerticalRun::Across));
            i += 2;
            continue;
        }

        // Punctuation right before a number, with no digit on its other side (`好,12月`), is
        // no part of it.
        if matches!(g, "." | ",")
            && !after_digit(i)
            && i + 1 < n
            && is_ascii_digit(clusters[i + 1].2)
            && (i == 0 || !is_western_letter_or_digit(clusters[i - 1].2))
        {
            out.push((clusters[i].0..clusters[i].1, VerticalRun::Sideways));
            i += 1;
            continue;
        }

        // Collect a contiguous sideways run of UAX #50 `R` clusters, keeping internal spaces
        // and Western curly quotes/apostrophes (`don’t`, `“Hello”`) inside the sideways run.
        let mut j = i + 1;
        while j < n {
            let cur = clusters[j].2;
            if is_r_cluster(cur) {
                j += 1;
            } else if cur == " " {
                // Keep internal space only if followed by another `R` cluster (and not a 2-digit TCY
                // preceded by CJK — inside an active Western run like `iPhone 15 Pro`, keep `15` sideways!).
                let mut k = j + 1;
                while k < n && clusters[k].2 == " " {
                    k += 1;
                }
                if k < n && (is_r_cluster(clusters[k].2) || is_curly_quote(clusters[k].2)) {
                    j = k;
                } else {
                    break;
                }
            } else if is_curly_quote(cur) {
                // Keep curly apostrophe/quote inside a Western run (e.g. `don’t`, `it’s`, `“Hi”`)
                // when adjacent to a Western letter/digit.
                let prev_west = is_western_letter_or_digit(clusters[j - 1].2);
                let next_west = j + 1 < n && is_western_letter_or_digit(clusters[j + 1].2);
                if prev_west && next_west {
                    j += 1;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let mut end = j;
        while end > i && clusters[end - 1].2 == " " {
            end -= 1;
        }
        let run_len = end - i;
        if run_len == 1 && is_lone_upright_candidate(clusters[i].2) {
            // Single ASCII letter/digit (`A級`, `5時`) or lone `!`/`?` stays upright.
        } else if run_len >= 1 {
            out.push((clusters[i].0..clusters[end - 1].1, VerticalRun::Sideways));
        }
        i = end;
    }
    out
}

/// The runs of `chars` (character indices) set across or sideways in vertical
/// text; shared by the desktop and Android readers.
pub fn vertical_runs(chars: &[char]) -> Vec<(Range<usize>, VerticalRun)> {
    if chars.is_empty() {
        return Vec::new();
    }
    let text: String = chars.iter().collect();
    let byte_starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let to_char_idx = |byte_off: usize| {
        if byte_off >= text.len() {
            chars.len()
        } else {
            byte_starts.partition_point(|&b| b < byte_off)
        }
    };
    vertical_runs_bytes(&text)
        .into_iter()
        .map(|(r, kind)| (to_char_idx(r.start)..to_char_idx(r.end), kind))
        .collect()
}

/// A wide (CJK) character or East Asian punctuation.
pub fn cjk(c: char) -> bool {
    chars::is_wide(c)
        || matches!(
            c,
            '\u{3000}'..='\u{303F}'
                | '\u{31F0}'..='\u{31FF}'
                | '\u{FE10}'..='\u{FE1F}'
                | '\u{FF00}'..='\u{FFEF}'
                | '\u{2014}'
                | '\u{2015}'
                | '\u{2026}'
                | '\u{22EF}'
                | '\u{2E3A}'
                | '\u{203C}'
                | '\u{2047}'..='\u{2049}'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
}

/// Characters receiving a 1/4-em gap against Western alphanumerics (JLREQ §3.2.6, CLREQ §6.3.3).
/// Excludes `・` (U+30FB, cl-05), `゠` (U+30A0, cl-03), and combining voicing marks `U+3099..=U+309C`.
fn ideograph(c: char) -> bool {
    chars::is_han(c)
        || matches!(
            c,
            '\u{3041}'..='\u{3096}'
                | '\u{309D}'..='\u{309F}'
                | '\u{30A1}'..='\u{30FA}'
                | '\u{30FC}'..='\u{30FF}'
                | '\u{31F0}'..='\u{31FF}'
                | '〆'
                | '〻'
        )
}

fn latin_alnum(c: char) -> bool {
    c.is_alphanumeric() && !chars::is_wide(c) && !hangul::is_hangul(c)
}

/// Narrow Western prefix symbols that attach to a following Latin/digit (`$100`, `¥99`,
/// `-5`, `−5`, `±2`, `#1`) so CJK–Latin spacing stays symmetric (CLREQ §6.3.3).
fn latin_prefix_symbol(c: char) -> bool {
    matches!(c, '$' | '€' | '£' | '¥' | '+' | '-' | '−' | '±' | '#')
}

/// Narrow Western suffix symbols that attach to a preceding Latin/digit (`75%`, `12‰`,
/// `5℃`, `98℉`, `C++`) so CJK–Latin spacing stays symmetric (CLREQ §6.3.3).
fn latin_suffix_symbol(c: char) -> bool {
    matches!(c, '%' | '‰' | '℃' | '℉' | '°' | '+' | '-')
}

fn ko_letter(c: char) -> bool {
    hangul::is_hangul(c) || chars::is_han(c)
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || ('０'..='９').contains(&c)
}

fn no_start_for(ch: char, opts: Opts) -> bool {
    if NO_START.contains(ch) {
        return true;
    }
    if opts.korean.is_some() {
        KO_EXTRA_NO_START.contains(ch)
    } else if !opts.japanese {
        ZH_EXTRA_NO_START.contains(ch)
    } else {
        false
    }
}

/// Pairs never split across lines: doubled dashes and leaders (JLREQ cl-08),
/// Japanese `くの字点` (`〳〵`, `〴〵`), and digits of one number, half or full width.
pub fn paired_chars(a: char, b: char) -> bool {
    (a == b && matches!(a, '—' | '…' | '‥' | '─' | '―' | '⋯'))
        || (matches!(a, '〳' | '〴') && b == '〵')
        || (is_digit(a) && is_digit(b))
}

fn mid_word(a: char, b: char) -> bool {
    (ko_letter(a) && ko_letter(b))
        || (ko_letter(a) && latin_alnum(b))
        || (latin_alnum(a) && ko_letter(b))
}

/// Context-aware line-break legality between `cells[at - 1]` and `cells[at]`.
fn can_break_at(cells: &[Cell], at: usize, opts: Opts, keep: &[Range<usize>]) -> bool {
    if at == 0 || at >= cells.len() {
        return false;
    }
    if keep.iter().any(|r| r.start < at && at < r.end) {
        return false;
    }
    let a = cells[at - 1].ch;
    let b = cells[at].ch;
    // Never break inside a UAX #29 grapheme cluster (combining marks, IVS, ZWJ/ZWNJ).
    if uax50::is_cluster_continuation(b) {
        return false;
    }
    if b == ' ' {
        return false;
    }
    // JLREQ §3.1.6: trailing ideographic space after `！`/`？` stays with it (never wraps to line head).
    if CL04_DIVIDING.contains(a) && b == '\u{3000}' {
        return false;
    }
    if a == ' ' || a == '\u{3000}' {
        return true;
    }
    if no_start_for(b, opts) || NO_END.contains(a) || b == OBJECT {
        return false;
    }
    if a == OBJECT {
        let words_only = opts.korean.is_some_and(|ko| !ko.syllables());
        return !words_only && (cjk(b) || at >= 2 && cjk(cells[at - 2].ch));
    }
    // Currency prefix before digit/Hanja (JLREQ cl-12, CLREQ §6.1.2.2, KLREQ cl13).
    if CURRENCY_PREFIX.contains(a) && (is_digit(b) || chars::is_han(b)) {
        return false;
    }
    // Sign prefix before digit (`-5`, `+5`, `±5`, `－5`, `＋5`).
    if SIGN_PREFIX.contains(a) && is_digit(b) && (at < 2 || !cells[at - 2].ch.is_alphanumeric()) {
        return false;
    }
    // Fullwidth decimal or thousands separator inside a number (`３．１４`, `１，０００`).
    if matches!(a, '．' | '，') && at >= 2 && is_digit(cells[at - 2].ch) && is_digit(b) {
        return false;
    }
    // Paired dashes/ellipses: keep pairs together, but allow splitting between even pairs
    // (`————` -> `—— | ——`, `…………` -> `…… | ……`, CLREQ §6.1.2.1).
    if paired_chars(a, b) {
        if !is_digit(a) && !matches!(a, '〳' | '〴') && a == b {
            let run_before = cells[..at].iter().rev().take_while(|c| c.ch == a).count();
            let run_after = cells[at..].iter().take_while(|c| c.ch == a).count();
            if run_before >= 2 && run_before.is_multiple_of(2) && run_after >= 2 {
                return true;
            }
        }
        return false;
    }

    match opts.korean {
        Some(ko) => {
            if !ko.syllables() {
                // KLREQ §7.1 Words (어절) mode: break only at whitespace (handled above)
                // or Latin hyphenation — never split `「한글」은` or `2026년`.
                a == '-' && b.is_ascii_alphabetic()
            } else {
                // KLREQ §7.1 Syllables / Auto mode: break between syllables/Hanja, across
                // Hangul–Latin/digit boundaries (penalized in Auto), and at punctuation boundaries.
                if ko_letter(a) || ko_letter(b) {
                    return true;
                }
                if cjk(a)
                    || cjk(b)
                    || matches!(a, ')' | ']' | '}' | '”' | '’' | '·' | ',' | '.' | ';' | ':')
                    || matches!(b, '(' | '[' | '{' | '“' | '‘')
                {
                    return true;
                }
                a == '-' && b.is_ascii_alphabetic()
            }
        }
        None => {
            if cjk(a) || cjk(b) {
                return true;
            }
            a == '-' && b.is_ascii_alphabetic()
        }
    }
}

/// May a line break between `a` and `b` (Chinese / Japanese)?
pub fn break_ok(a: char, b: char) -> bool {
    if uax50::is_cluster_continuation(b) || b == ' ' {
        return false;
    }
    if CL04_DIVIDING.contains(a) && b == '\u{3000}' {
        return false;
    }
    if a == ' ' || a == '\u{3000}' {
        return true;
    }
    if NO_START.contains(b) || NO_END.contains(a) || paired_chars(a, b) {
        return false;
    }
    if SIGN_PREFIX.contains(a) && is_digit(b) {
        return false;
    }
    if cjk(a) || cjk(b) {
        return true;
    }
    a == '-' && b.is_ascii_alphabetic()
}

/// May a Korean line break between `a` and `b`?
pub fn ko_break_ok(a: char, b: char, syllables: bool) -> bool {
    if uax50::is_cluster_continuation(b) || b == ' ' {
        return false;
    }
    if a == ' ' || a == '\u{3000}' {
        return true;
    }
    if NO_START.contains(b)
        || KO_EXTRA_NO_START.contains(b)
        || NO_END.contains(a)
        || paired_chars(a, b)
    {
        return false;
    }
    if SIGN_PREFIX.contains(a) && is_digit(b) {
        return false;
    }
    if !syllables {
        return a == '-' && b.is_ascii_alphabetic();
    }
    if ko_letter(a) || ko_letter(b) {
        return true;
    }
    if cjk(a)
        || cjk(b)
        || matches!(a, ')' | ']' | '}' | '”' | '’' | '·' | ',' | '.' | ';' | ':')
        || matches!(b, '(' | '[' | '{' | '“' | '‘')
    {
        return true;
    }
    a == '-' && b.is_ascii_alphabetic()
}

/// Whether an inter-character justification gap (Tier 3) may open between `cells[i]` and `cells[i + 1]`.
///
/// Obeys JLREQ §3.1.11, §3.3.6, App. E and CLREQ §6.2.2.4 exceptions:
/// never stretches where line breaking is forbidden (opening/closing brackets, stops/commas,
/// small kana, prolonged/iteration marks, `keep` ruby bases, currency/unit pairs, paired marks),
/// never around `　`, never inside squeezed pairs, and never next to connectors or solidi.
fn gap_opens_at(
    cells: &[Cell],
    i: usize,
    fa: &Fit,
    fb: &Fit,
    opts: Opts,
    keep: &[Range<usize>],
) -> bool {
    if i + 1 >= cells.len() {
        return false;
    }
    let a = cells[i].ch;
    let b = cells[i + 1].ch;
    if a == ' ' || b == ' ' || a == '\u{3000}' || b == '\u{3000}' {
        return false;
    }
    if fa.sq_r > 0.0 || fb.sq_l > 0.0 {
        return false;
    }
    if CONNECTOR_OR_SOLIDUS.contains(a) || CONNECTOR_OR_SOLIDUS.contains(b) {
        return false;
    }
    if !can_break_at(cells, i + 1, opts, keep) {
        return false;
    }
    cjk(a) || cjk(b)
}

/// Korean inter-word space (KLREQ §7.2): any ASCII space not adjacent to another space,
/// ideographic space, or newline (includes spaces after `.`, `,`, `”`, `)` and before `“`, `(`).
fn ko_space(cells: &[Cell], i: usize) -> bool {
    i > 0
        && cells[i].ch == ' '
        && cells[i].w > 0.0
        && !matches!(cells[i - 1].ch, ' ' | '\u{3000}' | '\n')
        && cells
            .get(i + 1)
            .is_some_and(|c| !matches!(c.ch, ' ' | '\u{3000}' | '\n'))
}

fn ko_letter_gap(a: char, b: char) -> bool {
    !paired_chars(a, b) && !uax50::is_cluster_continuation(b) && (ko_letter(a) && ko_letter(b))
}

/// KLREQ §7.3.3 Korean full-width punctuation spacing and squeezing.
///
/// Applies to full-width Korean brackets/quotes (`KO_OPEN`, `KO_CLOSE`, including full-width
/// `‘’“”`) and middle dots (`KO_MIDDLE`). ASCII parentheses `([{)]}` are excluded so Latin
/// parentheticals do not receive extraneous half-em gaps.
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
        let after = classes[i - 1].map_or(0.0, |c| c.right);
        let before = classes[i].map_or(0.0, |c| c.left);
        if (closing && opening)
            || (closing && mark(b, KO_MIDDLE))
            || (mark(a, KO_MIDDLE) && opening)
        {
            fits[i - 1].sq_r = after;
            fits[i].sq_l = before;
            let middle_side = if closing && mark(b, KO_MIDDLE) {
                classes[i].map_or(0.0, |c| c.left)
            } else if mark(a, KO_MIDDLE) && opening {
                classes[i - 1].map_or(0.0, |c| c.right)
            } else {
                0.0
            };
            let target = em * if closing && opening { 0.5 } else { 0.25 };
            fits[i].space = (target - middle_side).max(0.0);
        } else if opening && mark(a, KO_OPEN) {
            fits[i].sq_l = before;
        } else if closing && mark(b, KO_CLOSE) {
            fits[i - 1].sq_r = after;
        } else if opening && cells.get(i + 1).is_some_and(|c| mark(c.ch, KO_OPEN)) {
            fits[i].space = (em * 0.5 - before).max(0.0);
        } else if closing && !KO_STOP_COMMA.contains(b) && i >= 2 && mark(cells[i - 2].ch, KO_CLOSE)
        {
            fits[i].space = (em * 0.5 - after).max(0.0);
        }
    }
}

/// Line shrinking tiers, in order (JLREQ §3.8.3, CLREQ §6.2.2.3):
/// 0. Line-end closing mark full blank (`1/2=0`, including line-end `。` in Japanese!)
/// 1. Western word spaces to a quarter em
/// 2. Middle dots / interpuncts (`・`, `·`, centered `：；` — both sides equally)
/// 3. Brackets
/// 4. Pause marks (`，、；：`)
/// 5. CJK–Latin gap to an eighth em
/// 6. Mid-line full stops (`。．！？`; never in Japanese mid-line)
const TIER_LINE_END: u8 = 0;
const TIER_WORD: u8 = 1;
const TIER_MIDDLE: u8 = 2;
const TIER_BRACKET: u8 = 3;
const TIER_PAUSE: u8 = 4;
const TIER_GAP: u8 = 5;
const TIER_STOP: u8 = 6;
const PAUSE_MARKS: &str = "，、；：､";
const STOP_MARKS: &str = "。．！？｡";

fn remaining_room(f: &Fit, class: PunctClass) -> (f32, f32) {
    match class {
        Some(r) => ((r.left - f.sq_l).max(0.0), (r.right - f.sq_r).max(0.0)),
        None => (0.0, 0.0),
    }
}

/// What a cell can still give up mid-line when its line is too long, and in which tier.
fn reducible_midline(c: &Cell, f: &Fit, class: PunctClass, japanese: bool) -> Option<(u8, f32)> {
    if c.ch == ' ' {
        let room = c.w - f.sq_r - c.em * 0.25;
        return (room > 0.0).then_some((TIER_WORD, room));
    }
    let cl = class?;
    let (rl, rr) = remaining_room(f, class);
    let room = rl + rr;
    if room <= 0.001 {
        return None;
    }
    if cl.is_centered() {
        let tier = if STOP_MARKS.contains(c.ch) {
            if japanese {
                return None;
            }
            TIER_STOP
        } else if PAUSE_MARKS.contains(c.ch) && !matches!(c.ch, '：' | '；') {
            TIER_PAUSE
        } else {
            TIER_MIDDLE
        };
        return Some((tier, room));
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
/// proportion to what its cells can give (JLREQ §3.8.3, CLREQ §6.2.2.3).
fn compress(
    cells: &[Cell],
    line: &mut [Fit],
    classes: &[PunctClass],
    visible: usize,
    japanese: bool,
    mut need: f32,
) {
    if visible == 0 || need <= 0.001 {
        return;
    }
    // Tier 0: Line-end closing mark drops its full trailing blank first
    // (CLREQ §6.2.2.3(a), JLREQ §3.8.3 Priority 2 — including line-end `。` in Japanese!).
    let last = visible - 1;
    if let Some(cl) = classes[last]
        && cl.is_close()
    {
        let rr = (cl.right - line[last].sq_r).max(0.0);
        if rr > 0.001 {
            // JLREQ §3.1.9 & CLREQ §6.3.2.3(3): full-blank `1/2=0` solid reduction at line end.
            line[last].sq_r += rr;
            need -= rr;
            if need <= 0.001 {
                return;
            }
        }
    }

    for tier in [
        TIER_WORD,
        TIER_MIDDLE,
        TIER_BRACKET,
        TIER_PAUSE,
        TIER_GAP,
        TIER_STOP,
    ] {
        if tier == TIER_GAP {
            let spaces: f32 = line[..visible].iter().skip(1).map(|f| f.space).sum();
            if spaces > 0.0 {
                let take = need.min(spaces * 0.5);
                let scale = 1.0 - take / spaces;
                for f in line[..visible].iter_mut().skip(1) {
                    f.space *= scale;
                }
                need -= take;
            }
        } else {
            let room_of = |i: usize, f: &Fit| {
                reducible_midline(&cells[i], f, classes[i], japanese)
                    .filter(|&(t, _)| t == tier)
                    .map_or(0.0, |(_, r)| r)
            };
            let total: f32 = (0..visible).map(|i| room_of(i, &line[i])).sum();
            if total > 0.0 {
                let share = (need / total).min(1.0);
                for i in 0..visible {
                    let avail_r = room_of(i, &line[i]);
                    if avail_r <= 0.0 {
                        continue;
                    }
                    let take = avail_r * share;
                    if cells[i].ch == ' ' {
                        line[i].sq_r += take;
                    } else if let Some(cl) = classes[i] {
                        let (rl, rr) = remaining_room(&line[i], Some(cl));
                        let tot = (rl + rr).max(1e-6);
                        line[i].sq_l += take * (rl / tot);
                        line[i].sq_r += take * (rr / tot);
                    }
                }
                need -= total * share;
            }
        }
        if need <= 0.001 {
            return;
        }
    }
    let _ = TIER_LINE_END;
}

/// Maximum stretch capacity of a CJK line across all three expansion tiers.
fn cjk_max_stretch(
    cells: &[Cell],
    start: usize,
    visible: usize,
    lf: &[Fit],
    opts: Opts,
    keep: &[Range<usize>],
    em: f32,
) -> f32 {
    if visible <= 1 {
        return 0.0;
    }
    let mut cap = 0.0f32;
    for i in 0..visible - 1 {
        let gi = start + i;
        if cells[gi].ch == ' ' {
            cap += (em * 0.5 - cells[gi].w + lf[i].sq_r).max(0.0);
        } else if lf[i + 1].space > 0.0 {
            cap += (em * 0.5 - lf[i + 1].space).max(0.0);
        } else if gap_opens_at(cells, gi, &lf[i], &lf[i + 1], opts, keep) {
            cap += em * MAX_INTERCHAR_GAP;
        }
    }
    cap
}

/// Tiered CJK justification expansion (JLREQ §3.8.4, CLREQ §6.2.2.4):
/// 1. Western word spaces up to 0.5 em total width
/// 2. CJK–Latin quarter-em gaps up to 0.5 em total gap
/// 3. Legal inter-character gaps up to 0.25 em (falling back to emergency 0.5 em
///    equalization so justified lines never silently drop to ragged-right).
#[allow(clippy::too_many_arguments)]
fn spread_cjk(
    cells: &[Cell],
    start: usize,
    visible: usize,
    em: f32,
    mut left: f32,
    opts: Opts,
    keep: &[Range<usize>],
    lf: &mut [Fit],
) {
    if visible <= 1 || left <= 0.001 {
        return;
    }
    // Tier 1: Western word spaces up to 0.5 em.
    let word_spaces: Vec<(usize, f32)> = (0..visible - 1)
        .filter_map(|i| {
            let c = &cells[start + i];
            if c.ch == ' ' {
                let cap = (em * 0.5 - (c.w - lf[i].sq_r)).max(0.0);
                (cap > 0.001).then_some((i, cap))
            } else {
                None
            }
        })
        .collect();
    let word_cap: f32 = word_spaces.iter().map(|(_, c)| *c).sum();
    if word_cap > 0.001 {
        let share = (left / word_cap).min(1.0);
        for &(i, cap) in &word_spaces {
            lf[i].gap += cap * share;
        }
        left -= word_cap * share;
        if left <= 0.001 {
            return;
        }
    }

    // Tier 2: CJK–Latin spacing up to 0.5 em total.
    let latin_gaps: Vec<(usize, f32)> = (0..visible - 1)
        .filter_map(|i| {
            if lf[i + 1].space > 0.0 && cells[start + i].ch != ' ' {
                let cap = (em * 0.5 - lf[i + 1].space).max(0.0);
                (cap > 0.001).then_some((i, cap))
            } else {
                None
            }
        })
        .collect();
    let latin_cap: f32 = latin_gaps.iter().map(|(_, c)| *c).sum();
    if latin_cap > 0.001 {
        let share = (left / latin_cap).min(1.0);
        for &(i, cap) in &latin_gaps {
            lf[i].gap += cap * share;
        }
        left -= latin_cap * share;
        if left <= 0.001 {
            return;
        }
    }

    // Tier 3: Legal inter-character gaps (up to 0.25 em, then emergency up to 0.5 em).
    let open: Vec<usize> = (0..visible - 1)
        .filter(|&i| {
            lf[i + 1].space == 0.0 && gap_opens_at(cells, start + i, &lf[i], &lf[i + 1], opts, keep)
        })
        .collect();
    if !open.is_empty() {
        let each = (left / open.len() as f32).min(em * MAX_INTERCHAR_GAP);
        for &i in &open {
            lf[i].gap += each;
        }
        left -= each * open.len() as f32;
    }

    // Emergency equalization (JLREQ §3.8.4 step 4): distribute remaining shortfall across
    // all legal gaps + word spaces + CJK–Latin gaps up to a safe 0.5 em ceiling so justified
    // CJK lines never collapse to ragged-right.
    if left > 0.01 {
        let all_legal: Vec<usize> = (0..visible - 1)
            .filter(|&i| {
                cells[start + i].ch == ' '
                    || lf[i + 1].space > 0.0
                    || gap_opens_at(cells, start + i, &lf[i], &lf[i + 1], opts, keep)
            })
            .collect();
        if !all_legal.is_empty() {
            let each = (left / all_legal.len() as f32).min(em * MAX_EMERGENCY_GAP);
            if each <= em * MAX_EMERGENCY_GAP {
                for &i in &all_legal {
                    lf[i].gap += each;
                }
            }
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
        if count > 0 {
            let each = (left / count as f32).min(if syllables { MAX_GAP * em } else { 0.03 * em });
            for (i, w) in cells.windows(2).enumerate() {
                if ko_letter_gap(w[0].ch, w[1].ch) {
                    fits[i].gap += each;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct LinePlan {
    start: usize,
    end: usize,
    next: usize,
}

struct Set<'a> {
    cells: &'a [Cell],
    classes: &'a [PunctClass],
    fits: &'a [Fit],
    pre_sq_r: &'a [f32],
    width: f32,
    indent: f32,
    em: f32,
    justify: bool,
    opts: Opts,
    keep: &'a [Range<usize>],
}

impl Set<'_> {
    /// The optimal backward DP line plan.
    fn plan(&self) -> Vec<LinePlan> {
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
        let syllables = self.opts.korean.map(KoBreaks::syllables);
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
            m.letters += usize::from(c.ch.is_alphanumeric());
            match syllables {
                None => {
                    let room = reducible_midline(c, f, self.classes[i], self.opts.japanese)
                        .map_or(0.0, |r| r.1);
                    m.min += advance - f64::from(room + f.space * 0.5);
                    if c.ch == ' ' {
                        m.stretch += f64::from((em * 0.5 - c.w).max(0.0));
                    } else if i > 0 && f.space > 0.0 {
                        m.stretch += f64::from((em * 0.5 - f.space).max(0.0));
                    }
                    m.gaps += usize::from(
                        i > 0 && gap_opens_at(cells, i - 1, &fits[i - 1], f, self.opts, self.keep),
                    );
                }
                Some(syl) => {
                    let space = ko_space(cells, i);
                    // KLREQ §7.1.1 #3: 20% word-space shrinking in ALL Korean modes.
                    m.min += advance - if space { f64::from(c.w) * 0.2 } else { 0.0 };
                    if space {
                        m.stretch += f64::from(c.w) * if syl { 0.5 } else { 1.0 };
                    }
                    m.gaps += usize::from(i > 0 && ko_letter_gap(cells[i - 1].ch, c.ch));
                }
            }
            sums.push(m);
        }
        let (mid_word_pen, again_pen) = match self.opts.korean {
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

            // Free opening-bracket trim on wrapped lines (`i > 0`, JLREQ §3.1.5 / CLREQ §6.3.2.3 / KLREQ §4.1.2).
            let lead_saved = |i: usize| -> f32 {
                if self.opts.squeeze_punct
                    && i > 0
                    && let Some(r) = self.classes[i]
                    && r.is_open()
                    && fits[i].sq_l == 0.0
                {
                    r.left
                } else {
                    0.0
                }
            };
            // Pre-squeezed trailing blank restored when a break splits the pair (`j < end`).
            let restored_end = |i: usize, j: usize| -> f32 {
                let vis = visible(i, j);
                if vis > i && j < cells.len() {
                    self.pre_sq_r[vis - 1]
                } else {
                    0.0
                }
            };
            // Line-end closing mark's full-blank room (Tier 0, incl. line-end `。` in Japanese).
            let end_close_room = |i: usize, j: usize| -> f32 {
                let vis = visible(i, j);
                if self.opts.squeeze_punct
                    && self.opts.korean.is_none()
                    && vis > i
                    && let Some(r) = self.classes[vis - 1]
                    && r.is_close()
                {
                    let sq_r = (fits[vis - 1].sq_r - restored_end(i, j)).max(0.0);
                    (r.right - sq_r).max(0.0)
                } else {
                    0.0
                }
            };

            let natural = |i: usize, j: usize| -> f32 {
                let vis = visible(i, j);
                (sums[vis].natural - sums[i].natural) as f32 - fits[i].space - lead_saved(i)
                    + restored_end(i, j)
            };
            let min_width = |i: usize, j: usize| -> f32 {
                let vis = visible(i, j);
                let leading_space = fits[i].space * if syllables.is_some() { 1.0 } else { 0.5 };
                let lead_s = lead_saved(i);
                // If `lead_s` was already counted in `sums.min` via `reducible_midline`, avoid double-counting.
                let lead_already_in_min = if syllables.is_none() && lead_s > 0.0 {
                    reducible_midline(&cells[i], &fits[i], self.classes[i], self.opts.japanese)
                        .map_or(0.0, |r| r.1)
                } else {
                    0.0
                };
                // Similarly, for line-end closing mark (esp. Japanese `。` whose mid-line reducible is 0):
                let end_r = end_close_room(i, j);
                let end_already_in_min = if syllables.is_none() && vis > i && end_r > 0.0 {
                    reducible_midline(
                        &cells[vis - 1],
                        &fits[vis - 1],
                        self.classes[vis - 1],
                        self.opts.japanese,
                    )
                    .map_or(0.0, |r| r.1)
                } else {
                    0.0
                };
                (sums[vis].min - sums[i].min) as f32
                    - leading_space
                    - (lead_s - lead_already_in_min)
                    + restored_end(i, j)
                    - (end_r - end_already_in_min)
            };

            if start == end || natural(start, end) <= measure(start) + 0.01 {
                lines.push(LinePlan { start, end, next });
                start = next;
                continue;
            }

            let mut breaks = vec![start];
            breaks
                .extend((start + 1..end).filter(|&i| can_break_at(cells, i, self.opts, self.keep)));
            breaks.push(end);

            let mut cost = vec![0.0f64; breaks.len()];
            let mut choices: Vec<Option<usize>> = vec![None; breaks.len()];
            for k in (0..breaks.len() - 1).rev() {
                let i = breaks[k];
                let avail = measure(i);
                let count = breaks[k + 1..].partition_point(|&j| min_width(i, j) <= avail + 0.01);
                let mut best = f64::INFINITY;
                for b in (k + 1..=k + count).rev().take(8) {
                    let j = breaks[b];
                    let vis = visible(i, j);
                    let nat = natural(i, j);
                    let room = avail - nat;
                    let gaps = sums[vis].gaps.saturating_sub(sums[i + 1].gaps);
                    let stretch = match syllables {
                        None => {
                            (sums[vis].stretch - sums[i].stretch) as f32
                                + gaps as f32 * em * MAX_GAP
                        }
                        Some(syl) => {
                            (sums[vis].stretch - sums[i].stretch) as f32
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
                        // Line-end closing mark compression is virtually free; mid-line compression
                        // carries a gentle quadratic penalty.
                        let mid_shrink = ((-room) - end_close_room(i, j)).max(0.0);
                        0.05 * (room / em).powi(2) + 0.35 * (mid_shrink / em).powi(2)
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
                    let between_pairs = |j: usize| {
                        let c = cells[j].ch;
                        !is_digit(c) && {
                            let run = cells[i..j].iter().rev().take_while(|x| x.ch == c).count();
                            run >= 2 && run.is_multiple_of(2)
                        }
                    };
                    let mut j = i + 1;
                    while j < end
                        && (uax50::is_cluster_continuation(cells[j].ch)
                            || (paired_chars(cells[j - 1].ch, cells[j].ch)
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
                });
                i = j;
            }
            start = next;
        }
        lines
    }
}

/// Language-aware vertical presentation form fallback for punctuation and brackets
/// in vertical text (UAX #50 §3.2.4, §4; CLREQ App. A; KLREQ §6.1.2–§6.1.3).
///
/// - Never maps ASCII `(`, `)`, `[`, `]` (those are UAX #50 `R`, rotated 90° CW).
/// - Maps curly quotes `‘’“”` **only** for Simplified Chinese (`ScriptLang::ZhHans`)
///   following UAX #50 §3.2.4 Table 2 (`‘’` → `﹁﹂`, `“”` → `﹃﹄`).
/// - Maps Korean horizontal `.`/`,` to `︒`/`︑` when `lang == ScriptLang::Ko` and `include_stops`.
/// - Pass `include_stops = false` when the renderer applies OpenType `vert` natively;
///   pass `include_stops = true` as a fallback when `vert` is unavailable.
pub fn vertical_punct_form_for(ch: char, lang: ScriptLang, include_stops: bool) -> Option<char> {
    Some(match ch {
        '「' => '﹁',
        '」' => '﹂',
        '『' => '﹃',
        '』' => '﹄',
        // UAX #50 §3.2.4 Table 2 (Vertical—Hans): single ‘’ -> 「」 (﹁﹂), double “” -> 『』 (﹃﹄).
        '‘' if lang == ScriptLang::ZhHans => '﹁',
        '’' if lang == ScriptLang::ZhHans => '﹂',
        '“' if lang == ScriptLang::ZhHans => '﹃',
        '”' if lang == ScriptLang::ZhHans => '﹄',
        '《' => '︽',
        '》' => '︾',
        '〈' => '︿',
        '〉' => '﹀',
        '（' => '︵',
        '）' => '︶',
        '【' => '︻',
        '】' => '︼',
        '〔' => '︹',
        '〕' => '︺',
        '〖' => '︗',
        '〗' => '︘',
        '｛' => '︷',
        '｝' => '︸',
        '［' => '﹇',
        '］' => '﹈',
        '—' | '―' => '︱',
        '…' => '︙',
        '‥' => '︰',
        '，' if include_stops => '︐',
        '、' if include_stops => '︑',
        '。' if include_stops => '︒',
        '：' if include_stops && lang != ScriptLang::Ja => '︓',
        '；' if include_stops && lang != ScriptLang::Ja => '︔',
        '！' if include_stops => '︕',
        '？' if include_stops => '︖',
        '.' if include_stops && lang == ScriptLang::Ko => '︒',
        ',' if include_stops && lang == ScriptLang::Ko => '︑',
        _ => return None,
    })
}

/// Single-glyph Unicode 1-em ligature and halfwidth fallback for a paired `!?`/`！？` TCY run
/// (CLREQ §5.1.1.3, JLREQ). Returns `Some((ligature, halfwidth_pair))` when `raw` is a 2-mark pair.
pub fn tcy_bang_question_forms(raw: &str) -> Option<(char, &'static str)> {
    match raw {
        "！！" | "!!" => Some(('‼', "!!")),
        "？？" | "??" => Some(('⁇', "??")),
        "？！" | "?!" => Some(('⁈', "?!")),
        "！？" | "!?" => Some(('⁉', "!?")),
        _ => None,
    }
}

/// Convenience wrapper for [`vertical_punct_form_for`] using `ScriptLang::Ja` (no Hans quote swap).
pub fn vertical_punct_form(ch: char, include_stops: bool) -> Option<char> {
    vertical_punct_form_for(ch, ScriptLang::Ja, include_stops)
}

/// Whether `ch` is a corner-placed CJK stop/comma (`，、。`) whose vertical presentation
/// form should be skipped when the font's regional glyph already centres it
/// (Traditional Chinese Taiwan/HK fonts).
///
/// Note: `：` and `；` are UAX #50 `Tr` (not `Tu` corner stops), so they are NOT in this set
/// (otherwise Japanese fonts that center `：；` horizontally would leave them upright on Android).
pub fn is_corner_vertical_punct(ch: char) -> bool {
    matches!(ch, '，' | '、' | '。')
}

/// Characters that receive a CSS `text-emphasis` mark (skipping spaces and
/// punctuation except iteration/prolonged marks `々`, `〆`, `ー`, `ゝ`, `ゞ`, `ヽ`,
/// `ヾ`, `〻`, `〳`, `〴`, `〵`, `〃`; JLREQ §3.3.9, CLREQ §5.3.1, KLREQ §6.3).
pub fn takes_emphasis(ch: char) -> bool {
    ch.is_alphanumeric()
        || matches!(
            ch,
            '々' | '〆' | 'ー' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' | '〻' | '〳' | '〴' | '〵' | '〃'
        )
}

/// Shared punctuation ink-bound probe heuristic supporting opening, closing,
/// and symmetric centered marks (`・`, `·`, centered `：；`, Traditional `，。、；：`).
pub fn probe_punct_room_2d(
    ch: char,
    cell: f32,
    font_px: f32,
    ink_lo: f32,
    ink_hi: f32,
) -> Option<PunctRoom> {
    if cell < font_px * 0.8 || ink_hi <= ink_lo {
        return None;
    }
    let half = cell * 0.5;
    if OPEN_PUNCT.contains(ch) && ink_lo >= cell * 0.42 {
        let room = ink_lo.min(half);
        if room > font_px * 0.2 {
            return Some(PunctRoom::open(room));
        }
    }
    if CLOSE_PUNCT.contains(ch) && ink_hi <= cell * 0.58 {
        let room = (cell - ink_hi).min(half);
        if room > font_px * 0.2 {
            return Some(PunctRoom::close(room));
        }
    }
    if CENTERED_PUNCT.contains(ch) {
        let left = ink_lo.max(0.0);
        let right = (cell - ink_hi).max(0.0);
        if left >= cell * 0.18 && right >= cell * 0.18 && (ink_hi - ink_lo) <= cell * 0.64 {
            let cap = cell * 0.25;
            return Some(PunctRoom::centered(left.min(cap), right.min(cap)));
        }
    }
    None
}

/// One-sided compatibility wrapper around [`probe_punct_room_2d`].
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

/// JLREQ §3.3.3 ruby font size (half the base font size, capped to fit the inter-line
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
    /// True for Pinyin / Latin readings (CLREQ §5.5.4.1 / §5.5.6.1): set solid and centered
    /// (never 1:2:1 stretched) with >= 0.25 em inter-run separation.
    pub solid: bool,
    /// Optional maximum overhang before `b0` / after `b1` (JLREQ §3.3.8: `0.0` against kanji,
    /// `0.5 * base_em` against kana/punctuation; `f32::INFINITY` when unspecified).
    pub max_overhang_l: f32,
    pub max_overhang_r: f32,
}

impl RubyRun {
    pub fn kana(b0: f32, b1: f32, advances: Vec<f32>) -> Self {
        Self {
            b0,
            b1,
            advances,
            solid: false,
            max_overhang_l: f32::INFINITY,
            max_overhang_r: f32::INFINITY,
        }
    }

    pub fn pinyin(b0: f32, b1: f32, advances: Vec<f32>) -> Self {
        Self {
            b0,
            b1,
            advances,
            solid: true,
            max_overhang_l: f32::INFINITY,
            max_overhang_r: f32::INFINITY,
        }
    }
}

/// Whether a ruby reading string is Latin/Pinyin (should be set solid and centered per CLREQ §5.5.4.1).
pub fn is_pinyin_reading(reading: &str) -> bool {
    reading
        .chars()
        .any(|c| c.is_alphabetic() && !chars::is_wide(c) && !hangul::is_hangul(c))
}

/// JLREQ §3.3.5–§3.3.8 & CLREQ §5.5.4.1 ruby placement along an axis without moving base text:
/// - Japanese kana reading shorter than base: 1:2:1 spacing (capped so end gap <= 1 ruby em per
///   JLREQ §3.3.6 Note 2).
/// - Pinyin / Latin reading (`solid = true`): set solid and centered (no letter stretching).
/// - Reading longer than base: centered with overhang clamped by `max_overhang_l`/`max_overhang_r`.
/// - Adjacent colliding runs are separated with a minimum gap (`>= 0.25 em` for Pinyin per CLREQ
///   §5.5.4.1, `>= 0.15 em` for colliding kana runs per JLREQ §3.3.8 Fig. 137–138) when room permits,
///   then clamped to `[lo, hi]`.
pub fn place_ruby(runs: &[RubyRun], lo: f32, hi: f32) -> Vec<Vec<f32>> {
    let mut starts = Vec::with_capacity(runs.len());
    let mut spans = Vec::with_capacity(runs.len());
    let mut extras = Vec::with_capacity(runs.len());
    let mut min_gaps = Vec::with_capacity(runs.len());
    for r in runs {
        let len: f32 = r.advances.iter().sum();
        let base = (r.b1 - r.b0).max(0.0);
        let n = r.advances.len().max(1) as f32;
        let ruby_em = (len / n).max(1.0);
        let (start, extra) = if r.solid {
            ((r.b0 + r.b1 - len) * 0.5, 0.0)
        } else if len < base {
            // JLREQ §3.3.6 Note 2: cap extreme 1:2:1 gaps so leading/trailing gap <= 1 ruby em.
            let raw_gap = (base - len) / n;
            let gap = raw_gap.min(ruby_em * 2.0);
            let span = len + gap * (n - 1.0);
            ((r.b0 + r.b1 - span) * 0.5, gap)
        } else {
            let ideal = (r.b0 + r.b1 - len) * 0.5;
            let min_s = r.b0 - r.max_overhang_l.max(0.0);
            let max_s = (r.b1 + r.max_overhang_r.max(0.0) - len).max(min_s);
            (ideal.clamp(min_s, max_s), 0.0)
        };
        starts.push(start);
        spans.push(len + extra * (n - 1.0));
        extras.push(extra);
        let max_adv = r.advances.iter().copied().fold(ruby_em, f32::max);
        min_gaps.push(if r.solid {
            (ruby_em * 0.5).max(max_adv * 0.45)
        } else {
            0.0
        });
    }
    let mut prev_end = lo;
    for i in 0..runs.len() {
        let sep = if i == 0 {
            0.0
        } else {
            min_gaps[i - 1].max(min_gaps[i])
        };
        if i == 0 {
            starts[i] = starts[i].max(lo);
        } else if starts[i] < prev_end + sep {
            starts[i] = prev_end + sep;
        }
        prev_end = starts[i] + spans[i];
    }
    let mut next_start = hi;
    for i in (0..runs.len()).rev() {
        let sep = if i + 1 == runs.len() {
            0.0
        } else {
            min_gaps[i].max(min_gaps[i + 1])
        };
        let limit = next_start - sep;
        if starts[i] + spans[i] > limit {
            starts[i] = (limit - spans[i]).max(lo);
        }
        next_start = starts[i];
    }
    // Final forward clamp in case total spans + gaps exceed (hi - lo): relax gaps to 0 before overlapping.
    if runs.len() > 1
        && starts.last().copied().unwrap_or(lo) + spans.last().copied().unwrap_or(0.0) > hi + 0.01
    {
        let mut p = lo;
        for i in 0..runs.len() {
            starts[i] = starts[i].max(p);
            p = starts[i] + spans[i];
        }
        let mut ns = hi;
        for i in (0..runs.len()).rev() {
            if starts[i] + spans[i] > ns {
                starts[i] = (ns - spans[i]).max(lo);
            }
            ns = starts[i];
        }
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
                } else if cjk(ch) || hangul::is_hangul(ch) {
                    em
                } else {
                    em * 0.55
                },
                em,
                punct: if OPEN_PUNCT.contains(ch) {
                    Some(PunctRoom::open(em * 0.5))
                } else if CLOSE_PUNCT.contains(ch) {
                    Some(PunctRoom::close(em * 0.5))
                } else if ch == '・' || ch == '·' {
                    Some(PunctRoom::centered(em * 0.25, em * 0.25))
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
            latin: None,
            squeeze_punct: true,
            latin_gap: true,
            justify: true,
            align: Align::Start,
        }
    }

    fn ja() -> Opts {
        Opts {
            japanese: true,
            ..zh()
        }
    }

    fn ko(k: KoBreaks) -> Opts {
        Opts {
            korean: Some(k),
            japanese: false,
            latin: None,
            squeeze_punct: true,
            latin_gap: false,
            justify: true,
            align: Align::Start,
        }
    }

    #[test]
    fn a_picture_stays_with_the_character_before_it() {
        let text = "他说\u{FFFC}这句话之后就走了\u{FFFC}。";
        let cells: Vec<Cell> = (text.chars())
            .map(|ch| Cell {
                ch,
                w: 10.0,
                em: 10.0,
                punct: None,
            })
            .collect();
        for width in 3..9 {
            let c = compose(&cells, width as f32 * 10.0, 0.0, 10.0, Opts::default(), &[]);
            for l in &c.lines {
                assert_ne!(cells[l.start].ch, OBJECT, "{width}: {:?}", c.lines);
            }
        }
        // It breaks after a picture as after a character.
        let c = compose(&cells, 30.0, 0.0, 10.0, Opts::default(), &[]);
        assert_eq!(c.lines[1].start, 3);
    }

    #[test]
    fn a_page_leaves_no_line_alone() {
        let lines = |marks: &str| marks.chars().map(|c| c == '-').collect::<Vec<bool>>();
        // All of it fits.
        assert_eq!(lines_for_page(&lines("..-."), 4, true, 0, false), 4);
        // Not one line alone on the next page, nor on this one.
        assert_eq!(lines_for_page(&lines("....."), 4, true, 0, false), 3);
        assert_eq!(lines_for_page(&lines("....."), 1, true, 0, false), 0);
        assert_eq!(lines_for_page(&lines("..."), 2, true, 0, false), 0);
        // The rest of a paragraph from the page before may be one line.
        assert_eq!(lines_for_page(&lines("....."), 1, false, 0, true), 1);
        // The page does not end on a hyphen where a line less avoids it.
        assert_eq!(lines_for_page(&lines("..-.."), 3, true, 0, false), 2);
        assert_eq!(lines_for_page(&lines(".-..."), 2, true, 0, false), 2);
        // An empty page always takes something.
        assert_eq!(lines_for_page(&lines("..."), 0, true, 0, true), 1);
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
    fn never_splits_pairs_numbers_currency_signs_or_kunoji() {
        let em = 20.0;
        for text in [
            "他停下来看了很久——然后才说……「算了吧。」",
            "それは２０２６年１２月１５日、午後12時のことだった。",
            "价格是￥100元，气温-5℃，比例３．１４％，名字叫达·芬奇。",
            "ああ〳〵そうだ〴〵！！本当に？　そうだよ。",
        ] {
            let cs = cells(text, em);
            for cols in 5..=16 {
                let out = compose(&cs, cols as f32 * em, 0.0, em, zh(), &[]);
                for w in out.lines.windows(2) {
                    let (a, b) = (cs[w[0].end - 1].ch, cs[w[1].start].ch);
                    assert!(!paired_chars(a, b), "{cols}em split {a}{b}");
                    assert!(b != '·', "{cols}em started with ·");
                    assert!(!(a == '￥' && b == '1'), "{cols}em split ￥100");
                    assert!(!(a == '-' && b == '5'), "{cols}em split -5");
                    assert!(!(a == '．' && b == '１'), "{cols}em split ３．１４");
                    assert!(
                        !(a == '？' && b == '\u{3000}'),
                        "{cols}em carried 　 after ？"
                    );
                }
            }
        }
    }

    #[test]
    fn japanese_allows_cl08_at_line_start_and_protects_period_before_bracket() {
        let em = 10.0;
        // JLREQ §3.1.7: `…` is cl-08, NOT line-start prohibited in Japanese.
        let cs = cells("一二三四……五六", em);
        assert!(can_break_at(&cs, 4, ja(), &[]));
        // JLREQ §3.8.3 Note 1: `。「` keeps `。`'s protected blank when shrinking.
        let cs = cells("一二三。「四五", em);
        let out = compose(&cs, 6.4 * em, 0.0, em, ja(), &[]);
        // Should break rather than crush `。`'s mid-line blank to solid!
        assert!(
            out.lines.len() > 1 || out.fits[3].sq_r == 0.0,
            "{:?}",
            out.fits
        );
    }

    #[test]
    fn justification_never_stretches_forbidden_pairs_or_keep_ranges() {
        let em = 20.0;
        let text = "「頭文字」は面白い。そして次の行へ続く長い文章です。";
        let cs = cells(text, em);
        let keep = std::slice::from_ref(&(1..4)); // 頭文字 (group ruby base)
        let out = compose(&cs, 9.4 * em, 0.0, em, ja(), keep);
        assert!(out.lines.len() >= 2);
        let l0 = &out.lines[0];
        for i in l0.start..l0.end - 1 {
            let (a, b) = (cs[i].ch, cs[i + 1].ch);
            if a == '「'
                || b == '」'
                || b == '。'
                || (1..4).contains(&i) && (1..4).contains(&(i + 1))
            {
                assert_eq!(out.fits[i].gap, 0.0, "stretched forbidden gap {a}|{b}");
            }
        }
    }

    #[test]
    fn line_end_closing_mark_trims_full_blank_not_quarter_em() {
        let em = 20.0;
        // Line ends with `。` on a justified line: full 0.5 em blank trimmed (10.0), not 5.0!
        let cs = cells("一二三四五六七八。九十十一十二十三十四", em);
        let out = compose(&cs, 9.0 * em, 0.0, em, zh(), &[]);
        assert!(out.lines.len() >= 2);
        let end_i = out.lines[0].end - 1;
        assert_eq!(cs[end_i].ch, '。');
        assert!(
            (out.fits[end_i].sq_r - em * 0.5).abs() < 1e-3,
            "got {}",
            out.fits[end_i].sq_r
        );
    }

    #[test]
    fn traditional_centered_punct_still_squeezes_adjacent_brackets() {
        let em = 20.0;
        let mut cs = cells("他說，「好。」", em);
        // Simulate Taiwan/HK font where `，` and `。` are centered (two-sided 0.25 em blanks).
        cs[2].punct = Some(PunctRoom::centered(em * 0.25, em * 0.25));
        cs[5].punct = Some(PunctRoom::centered(em * 0.25, em * 0.25));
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
        // `，「`: `「` gives up its left 0.5 em blank!
        assert_eq!(out.fits[3].sq_l, em * 0.5);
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
        assert_eq!(out.fits[2].sq_r, em * 0.5);
        assert_eq!(out.fits[5].sq_r, em * 0.5);
        assert_eq!(out.fits[8].space, em * 0.25);
        assert_eq!(out.fits[12].space, em * 0.25);
    }

    #[test]
    fn compression_is_shared_equally() {
        let em = 10.0;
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
        let (_, f) = line("一（二）三，四五", 7.6 * em, false);
        assert!(
            f[1].sq_l > 0.0 && f[3].sq_r > 0.0 && f[5].sq_r == 0.0,
            "{f:?}"
        );
        let (_, f) = line("一二，三四。五六", 7.6 * em, false);
        assert!((f[2].sq_r - 4.0).abs() < 1e-4 && f[5].sq_r == 0.0, "{f:?}");
        let (_, f) = line("一二，三四。五六", 7.2 * em, false);
        assert!(
            (f[2].sq_r - 5.0).abs() < 1e-4 && (f[5].sq_r - 3.0).abs() < 1e-4,
            "{f:?}"
        );
        let (cs, f) = line("用ab cd写，好", 6.5 * em, false);
        let sp = cs.iter().position(|c| c.ch == ' ').unwrap();
        assert!(f[sp].sq_r > 0.0, "{f:?}");
        assert!(f[sp].sq_r <= cs[sp].w - em * 0.25 + 1e-4);
        let comma = cs.iter().position(|c| c.ch == '，').unwrap();
        assert!(f[comma].sq_r == 0.0 || f[sp].sq_r >= cs[sp].w - em * 0.25 - 1e-4);
        let cs = cells("一二三四。五六", em);
        let out = compose(&cs, 6.6 * em, 0.0, em, ja(), &[]);
        assert!(
            out.lines.len() > 1 || out.fits[4].sq_r == 0.0,
            "{:?}",
            out.fits
        );
    }

    #[test]
    fn korean_modes_spaces_and_punctuation() {
        let em = 10.0;
        let text = "대한민국의 수도는 서울이고 가장 큰 도시이기도 하다";
        let cs = cells(text, em);
        let mut mid_word_breaks = 0;
        for cols in 6..=14 {
            let w = cols as f32 * em;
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
        assert!(mid_word_breaks > 0);

        // KLREQ §7.2: spaces after punctuation (`다. 그`) MUST be stretched/shrunk as word spaces!
        let punct_sp = cells("말했다. “그때”", em);
        assert!(ko_space(&punct_sp, 4));

        // KLREQ §7.1: Words mode must NOT split `「한글」은`; Syllables mode CAN break `말했다……그때`.
        let eojeol = cells("「한글」은 좋다", em);
        assert!(!can_break_at(&eojeol, 4, ko(KoBreaks::Words), &[]));
        let ellip = cells("말했다……그때", em);
        assert!(can_break_at(&ellip, 5, ko(KoBreaks::Syllables), &[]));

        // KLREQ §7.3.3: ASCII `((1)).` must NOT get +0.5em spaces injected before `.`!
        let ascii_p = cells("((1)).", em);
        let out = compose(&ascii_p, 20.0 * em, 0.0, em, ko(KoBreaks::Auto), &[]);
        assert_eq!(out.fits[5].space, 0.0);

        // KLREQ §7.3.3: Full-width curly quotes `”“` squeeze to 0.5 em gap (not 1.5 em!).
        let quotes = cells("가”“나", em);
        let out = compose(
            &quotes,
            20.0 * em,
            0.0,
            em,
            Opts {
                justify: false,
                ..ko(KoBreaks::Auto)
            },
            &[],
        );
        assert_eq!(out.fits[1].sq_r, em * 0.5);
        assert_eq!(out.fits[2].sq_l, em * 0.5);
        assert_eq!(out.fits[2].space, em * 0.5);
    }

    #[test]
    fn vertical_runs_uax50_across_and_sideways() {
        let chars: Vec<char> =
            "午後5時と12時、2024年に!?と、iPhone 15 Pro。A級caféとdon’tと東京-大阪"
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
                ("café".into(), VerticalRun::Sideways),
                ("don’t".into(), VerticalRun::Sideways),
                ("-".into(), VerticalRun::Sideways),
            ]
        );
        // 2-digit TCY isn't swallowed by adjacent `!`
        let runs2: Vec<(String, VerticalRun)> = vertical_runs(&"12!".chars().collect::<Vec<_>>())
            .into_iter()
            .map(|(r, k)| ("12!".chars().skip(r.start).take(r.len()).collect(), k))
            .collect();
        assert_eq!(runs2, [("12".into(), VerticalRun::Across)]);
        let text: Vec<char> = "好,12月".chars().collect();
        assert_eq!(
            vertical_runs(&text),
            [(1..2, VerticalRun::Sideways), (2..4, VerticalRun::Across)]
        );
        // Fullwidth `！？` and `！！` pair into 1-em TCY; 3+ marks `！！！` stay individual cells.
        let fw: Vec<char> = "「真的吗！？」！！！！！".chars().collect();
        let fw_runs: Vec<(String, VerticalRun)> = vertical_runs(&fw)
            .into_iter()
            .map(|(r, k)| (fw[r].iter().collect(), k))
            .collect();
        assert_eq!(fw_runs, [("！？".into(), VerticalRun::Across)]);
        assert_eq!(tcy_bang_question_forms("！？"), Some(('⁉', "!?")));
        assert_eq!(tcy_bang_question_forms("！！"), Some(('‼', "!!")));
        assert_eq!(tcy_bang_question_forms("？！"), Some(('⁈', "?!")));
        assert_eq!(tcy_bang_question_forms("？？"), Some(('⁇', "??")));
        assert_eq!(tcy_bang_question_forms("12"), None);
        // Compound numbers (decimals, thousands, percentages) stay cohesive sideways runs
        // instead of splitting their leading 2 digits into TCY (CLREQ §2.1.3).
        let num_chars: Vec<char> = "￥49.50和12.5%和75%和¥99和12月25日".chars().collect();
        let num_runs: Vec<(String, VerticalRun)> = vertical_runs(&num_chars)
            .into_iter()
            .map(|(r, k)| (num_chars[r].iter().collect(), k))
            .collect();
        assert_eq!(
            num_runs,
            [
                ("49.50".into(), VerticalRun::Sideways),
                ("12.5%".into(), VerticalRun::Sideways),
                ("75%".into(), VerticalRun::Sideways),
                ("¥99".into(), VerticalRun::Sideways),
                ("12".into(), VerticalRun::Across),
                ("25".into(), VerticalRun::Across),
            ]
        );
    }

    #[test]
    fn symmetric_cjk_latin_spacing_around_currency_signs_units_and_fullwidth_decimal() {
        let em = 20.0;
        let opts = Opts {
            justify: false,
            ..zh()
        };
        let cs = cells("价格从¥99涨到+3℃和−5℃还剩75%看", em);
        let out = compose(&cs, 40.0 * em, 0.0, em, opts, &[]);
        // Symmetric quarter-em gaps on both sides of `¥99`, `+3℃`, `−5℃`, `75%`.
        let idx = |ch: char| cs.iter().position(|c| c.ch == ch).unwrap();
        assert_eq!(out.fits[idx('¥')].space, em * 0.25);
        assert_eq!(out.fits[idx('涨')].space, em * 0.25);
        assert_eq!(out.fits[idx('+')].space, em * 0.25);
        assert_eq!(out.fits[idx('和')].space, em * 0.25);
        assert_eq!(out.fits[idx('−')].space, em * 0.25);
        assert_eq!(out.fits[idx('还')].space, em * 0.25);
        assert_eq!(out.fits[idx('7')].space, em * 0.25);
        assert_eq!(out.fits[idx('看')].space, em * 0.25);

        // Fullwidth decimal `３．１４％`: `．` trims its trailing stop blank.
        let dec = cells("３．１４％", em);
        let dec_out = compose(&dec, 20.0 * em, 0.0, em, opts, &[]);
        assert_eq!(dec_out.fits[1].sq_r, em * 0.5);
    }

    #[test]
    fn vertical_punct_form_respects_uax50_and_script() {
        // ASCII ()[] are vo=R, NEVER mapped to fullwidth ︵︶︻︼!
        for c in ['(', ')', '[', ']'] {
            assert_eq!(vertical_punct_form_for(c, ScriptLang::ZhHans, true), None);
            assert_eq!(vertical_punct_form_for(c, ScriptLang::Ja, true), None);
        }
        // Horizontal bar U+2015 mapped to ︱
        assert_eq!(
            vertical_punct_form_for('―', ScriptLang::Ja, false),
            Some('︱')
        );
        // UAX #50 §3.2.4 Table 2: ZhHans maps ‘’ -> ﹁﹂ and “” -> ﹃﹄; Ja does NOT.
        assert_eq!(
            vertical_punct_form_for('‘', ScriptLang::ZhHans, true),
            Some('﹁')
        );
        assert_eq!(
            vertical_punct_form_for('“', ScriptLang::ZhHans, true),
            Some('﹃')
        );
        assert_eq!(vertical_punct_form_for('“', ScriptLang::Ja, true), None);
        assert_eq!(vertical_punct_form_for('’', ScriptLang::Ja, true), None);
        // Korean vertical . / ,
        assert_eq!(
            vertical_punct_form_for('.', ScriptLang::Ko, true),
            Some('︒')
        );
        assert_eq!(
            vertical_punct_form_for(',', ScriptLang::Ko, true),
            Some('︑')
        );
    }

    #[test]
    fn takes_emphasis_includes_japanese_iteration_marks() {
        for c in [
            '漢', 'あ', '한', '々', '〆', 'ー', 'ゝ', 'ゞ', 'ヽ', 'ヾ', '〻', '〳', '〴', '〵',
            '〃',
        ] {
            assert!(takes_emphasis(c), "{c:?}");
        }
        for c in [' ', '　', '。', '、', '「', '」'] {
            assert!(!takes_emphasis(c), "{c:?}");
        }
    }

    #[test]
    fn pinyin_ruby_stays_solid_with_inter_run_gap() {
        let r1 = RubyRun::pinyin(0.0, 40.0, vec![6.0, 6.0, 6.0]); // āyí (18px over 40px base)
        let r2 = RubyRun::pinyin(40.0, 50.0, vec![8.0, 8.0, 8.0, 8.0]); // wider than base
        let placed = place_ruby(&[r1, r2], 0.0, 200.0);
        // r1 is solid: 6px step between letters, centered at (40-18)/2 = 11.0
        assert_eq!(placed[0], vec![11.0, 17.0, 23.0]);
        // r2 does not touch r1 (has separation gap)
        assert!(placed[1][0] >= placed[0][2] + 6.0);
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

    #[test]
    fn ko_breaks_and_indent_accept_legacy_pascal_case_and_canonical_names() {
        for (raw, expected) in [
            ("\"auto\"", KoBreaks::Auto),
            ("\"Auto\"", KoBreaks::Auto),
            ("\"syllables\"", KoBreaks::Syllables),
            ("\"Syllables\"", KoBreaks::Syllables),
            ("\"words\"", KoBreaks::Words),
            ("\"Words\"", KoBreaks::Words),
        ] {
            assert_eq!(serde_json::from_str::<KoBreaks>(raw).unwrap(), expected);
        }
        for (raw, expected) in [
            ("\"none\"", KoIndent::None),
            ("\"None\"", KoIndent::None),
            ("\"after_heading\"", KoIndent::AfterHeading),
            ("\"AfterHeading\"", KoIndent::AfterHeading),
            ("\"every_paragraph\"", KoIndent::EveryParagraph),
            ("\"EveryParagraph\"", KoIndent::EveryParagraph),
        ] {
            assert_eq!(serde_json::from_str::<KoIndent>(raw).unwrap(), expected);
        }
        assert_eq!(serde_json::to_string(&KoBreaks::Auto).unwrap(), "\"auto\"");
        assert_eq!(
            serde_json::to_string(&KoIndent::EveryParagraph).unwrap(),
            "\"every_paragraph\""
        );
    }
}
